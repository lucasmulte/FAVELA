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
//! made.
//!
//! FAVELA (20/12, the owner's order): F9 (`larp_hle`'s gameinput) goes round
//! four views: none, the simple one (the rate on the screen and, in green,
//! the title's own), the detailed one (with the frame's time, the 1% low and
//! how busy the card and the processor are) and the full one (everything
//! above, and what generates frames, the sizes drawn and shown, the upscaler
//! and its mode). The view is the settings' `fps_counter`: kept for the next
//! start, none from the factory. `LARP_PERF_OVERLAY` says the view of a start
//! whose settings name none, and its `0` starts with none whatever they say
//! (the measurements'). Green is the title's own rate's alone.
//! Leaving the generated rate out while the generator stands aside: the idea
//! is skuza-oss/vodka's and recompdev/tequila's panel (GPL-3.0); code ours.
//! The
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

/// What shows ([`HIDDEN`] to [`FULL`], the numbers of the settings' choices);
/// [`UNREAD`] until the environment was read.
static VIEW: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;
/// How often the panel went from hidden to shown: its samples start anew.
static SESSIONS: AtomicU32 = AtomicU32::new(0);

const HIDDEN: u32 = 0;
const SIMPLE: u32 = 1;
const DETAILED: u32 = 2;
const FULL: u32 = 3;
const VIEWS: u32 = 4;

/// What `LARP_PERF_OVERLAY` asks for, if it asks: `0` (`off`) none, `1` the
/// simple view, `detailed` and `full` (`2`, its number before) the others.
fn asked_by(value: Option<&str>) -> Option<u32> {
    match value.map(|v| v.trim().to_ascii_lowercase())?.as_str() {
        "" => None,
        "0" | "off" => Some(HIDDEN),
        "detailed" => Some(DETAILED),
        "full" | "2" => Some(FULL),
        _ => Some(SIMPLE),
    }
}

/// What a choice of the settings shows ([`set`]): `view`, else what `env`
/// (`LARP_PERF_OVERLAY`) asks for, else none.
fn chosen(view: Option<u32>, env: Option<&str>) -> u32 {
    view.filter(|&v| v < VIEWS).or_else(|| asked_by(env)).unwrap_or(HIDDEN)
}

/// What the start shows ([`start`]): as [`chosen`], but none where `env` says
/// none, whatever the settings keep: a run being measured.
fn at_start(view: Option<u32>, env: Option<&str>) -> u32 {
    if asked_by(env) == Some(HIDDEN) { HIDDEN } else { chosen(view, env) }
}

/// What F9 shows after `view`: simple, detailed, full, none.
pub const fn after(view: u32) -> u32 {
    (view + 1) % VIEWS
}

fn env() -> Option<String> {
    std::env::var("LARP_PERF_OVERLAY").ok()
}

/// What shows now, as the settings' numbers have it.
pub fn view() -> u32 {
    let v = VIEW.load(Ordering::Acquire);
    if v != UNREAD {
        return v;
    }
    let _ = VIEW.compare_exchange(UNREAD, chosen(None, env().as_deref()), Ordering::AcqRel, Ordering::Acquire);
    VIEW.load(Ordering::Acquire)
}

fn show_view(next: u32) {
    let was = view();
    // Under the sampler's lock, so that a panel being made as it is hidden
    // is not shown after.
    let mut sampler = sampler::lock();
    if was == HIDDEN && next != HIDDEN {
        SESSIONS.fetch_add(1, Ordering::AcqRel);
    }
    VIEW.store(next, Ordering::Release);
    if next == HIDDEN {
        super::hide_corner();
    } else if let Some(s) = sampler.as_mut() {
        s.due();
    }
    drop(sampler);
    if was != next {
        const WORDS: [&str; VIEWS as usize] = ["off", "simple", "detailed", "full"];
        tracing::info!(
            target: "larp_gpu::host",
            view = WORDS[next as usize],
            was = WORDS[was as usize],
            upscaler = crate::dlss::word_now(),
            "overlay: the frame counter's view (F9, fps_counter)"
        );
    }
}

/// Shows what the settings' choice `view` comes to from now on ([`chosen`]).
pub fn set(view: Option<u32>) {
    show_view(chosen(view, env().as_deref()));
}

/// [`set`], of the settings file read at the start ([`at_start`]).
pub fn start(view: Option<u32>) {
    show_view(at_start(view, env().as_deref()));
}

/// FAVELA (19/12): the whole panel's graph, the settings' `overlay_graph`:
/// [`GRAPH_SPAN`] the last twelve seconds (a bar for each tenth of a second,
/// its longest frame), [`GRAPH_FRAMES`] the last 120 frames a bar each (as
/// before), [`GRAPH_OFF`] none.
static GRAPH_ASKED: AtomicU32 = AtomicU32::new(GRAPH_SPAN);
const GRAPH_OFF: u32 = 0;
const GRAPH_SPAN: u32 = 1;
const GRAPH_FRAMES: u32 = 2;

pub fn ask_graph(which: u32) {
    let which = if matches!(which, GRAPH_OFF | GRAPH_FRAMES) { which } else { GRAPH_SPAN };
    if GRAPH_ASKED.swap(which, Ordering::Relaxed) != which {
        tracing::info!(target: "larp_gpu::host", which, "overlay: the F9 panel's graph (overlay_graph: 0 none, 1 the last 12 s, 2 the last 120 frames)");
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

/// FAVELA (20/12): the graphics preset the settings keep ("High com ray tracing",
/// Personalizado...), for the full view's `Preset` row. Set once by the runtime
/// (`larp_hle::settings`); none until it is.
static PRESET_SOURCE: std::sync::OnceLock<fn() -> Option<String>> = std::sync::OnceLock::new();

pub fn set_preset_source(source: fn() -> Option<String>) {
    let _ = PRESET_SOURCE.set(source);
}

/// `LARP_PERF_TECHNICAL=1`: the full view keeps the engine's own rows too (the pools of the
/// card's memory, the estimate, the trims, the stream budget, the pipelines' counts, DRED).
fn technical() -> bool {
    static ASKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| std::env::var("LARP_PERF_TECHNICAL").is_ok_and(|v| v.trim() == "1"))
}

/// The engine's version from `VERSAO.txt` beside the program (`favela-0.6.19-37`: "0.6.19"), read
/// once a run; none without it.
fn engine_version() -> Option<&'static str> {
    static VERSION: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    VERSION
        .get_or_init(|| {
            let path = std::env::current_exe().ok()?.parent()?.join("VERSAO.txt");
            let bytes = std::fs::read(path).ok()?;
            version_of(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').lines().next()?)
        })
        .as_deref()
}

fn version_of(first: &str) -> Option<String> {
    let rest = first.trim().strip_prefix("favela-").or_else(|| first.trim().strip_prefix("FAVELA-"))?;
    let version = rest.split(['-', ' ']).next()?;
    let ok = !version.is_empty() && version.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    ok.then(|| version.to_owned())
}

/// FAVELA (20/12): the title's frames so far, counted with the panel hidden too.
static FRAMES: AtomicU64 = AtomicU64::new(0);

/// The title's frames and the pictures shown so far (frame generation's are
/// among these alone): the swap chain's presents and, as the panel counts
/// them, what Streamline's or XeSS's reported besides ([`SHOWN_BESIDES`]).
/// The menu's head and [`super::marca`] make their rates of it.
pub fn counts() -> (u64, u64) {
    (FRAMES.load(Ordering::Relaxed), PRESENTS.load(Ordering::Relaxed) + SHOWN_BESIDES.load(Ordering::Relaxed))
}

/// The card's busy share in percent and the milliseconds a frame's
/// submissions took to prepare, of the last second counted (none before it).
pub(super) fn last_second() -> [Option<f32>; 2] {
    [&BUSY, &PREP_MS].map(|v| Some(f32::from_bits(v.load(Ordering::Relaxed))).filter(|v| v.is_finite()))
}

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// FAVELA (20/12): the pictures a present showed beyond the one it was given,
/// as Streamline's or XeSS's swap chain reported them after it.
static SHOWN_BESIDES: AtomicU64 = AtomicU64::new(0);

/// `shown` pictures reached the screen with the last present (its own among
/// them). A report of more than any generator makes (what it counted while
/// nobody asked) is not of one present.
pub(crate) fn reported_shown(shown: u32) {
    if (2..=8).contains(&shown) {
        SHOWN_BESIDES.fetch_add(u64::from(shown - 1), Ordering::Relaxed);
    }
}

/// The frame line's figures of its last second, as f32 bits (NaN before
/// the first): the card's busy share in percent, the megabytes of title
/// memory a frame copied, and the milliseconds a frame's submissions took
/// to prepare.
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);
static COPIED: AtomicU32 = AtomicU32::new(u32::MAX);
static PREP_MS: AtomicU32 = AtomicU32::new(u32::MAX);

/// The frame line's figures of the second just counted (`host`'s meter).
/// Whether the detailed or the full view (F9) is what shows: they read
/// the card's busy share ([`second`]; the simple one stops at the rate).
/// FAVELA (17/12, vodka-async G2): the card's clock runs only for it.
pub(crate) fn whole_shown() -> bool {
    matches!(view(), DETAILED | FULL) && super::shown()
}

/// FAVELA (20/12): the card's busy share of the last second, in %, while its clock runs.
pub(crate) fn busy_now() -> Option<f32> {
    Some(f32::from_bits(BUSY.load(Ordering::Relaxed))).filter(|b| b.is_finite())
}

pub(crate) fn second(busy_percent: f64, copied_mb: f64, prep_ms: f64) {
    BUSY.store((busy_percent as f32).to_bits(), Ordering::Relaxed);
    COPIED.store((copied_mb as f32).to_bits(), Ordering::Relaxed);
    PREP_MS.store((prep_ms as f32).to_bits(), Ordering::Relaxed);
}

pub(crate) use sampler::{frame, limit_now};
pub use sampler::image_now;

mod sampler {
    use std::collections::VecDeque;
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use super::super::{Band, Panel, Row, Span, Tone};
    use crate::hostmem::{Place, Pool};
    use super::{BUSY, COPIED, FULL, GRAPH_ASKED, GRAPH_FRAMES, GRAPH_SPAN, HIDDEN, Ordering, PREP_MS, PRESENTS, PRESET_SOURCE, SESSIONS, SHOWN_BESIDES, SIMPLE, VIEW, view};
    use larp_core::i18n::text;

    /// The panel's width in characters. The graph has a bar for each three
    /// pixels of it before scaling ([`GRAPH`] frames).
    const COLUMNS: u16 = 30;
    const GRAPH: usize = COLUMNS as usize * 4;
    /// How often the panel is made anew.
    const REFRESH: Duration = Duration::from_millis(250);
    /// The frames the rate and the time are of: the last second's.
    const RATE_OVER_MS: f32 = 1000.0;
    /// The frames the lows and the longest frame are of: the last minute's.
    const LOWS_OVER_MS: f64 = 60_000.0;
    /// The lows have a figure from this many frames on, the benchmark's
    /// (`larp_hle::bench::stats::FOR_LOW_1`); as many are kept, however long
    /// they took.
    const LOWS_LEAST: usize = 1000;
    /// FAVELA (19/12): the time the graph shows, and how much of it a bar
    /// stands for, milliseconds (a bar three pixels wide before scaling).
    const SPAN_MS: f64 = 12_000.0;
    const SLOT_MS: f64 = SPAN_MS / GRAPH as f64;
    /// The samples of the presents' count the presented rate is over (the
    /// last second's, at [`REFRESH`]).
    const PRESENT_SAMPLES: usize = 5;

    /// What the panel is made from, kept while it shows.
    pub(super) struct Sampler {
        /// The showing it was started for ([`SESSIONS`]): shown again after
        /// being hidden, it starts anew.
        session: u32,
        last: Instant,
        /// The last frames' times, milliseconds, oldest first.
        times: VecDeque<f32>,
        /// The times of the last [`LOWS_OVER_MS`] of frames, oldest first,
        /// and their sum.
        minute: VecDeque<f32>,
        minute_ms: f64,
        /// All the time sampled since the panel shows, milliseconds: the
        /// graph's slots stand still on it as it scrolls.
        clock_ms: f64,
        refreshed: Option<Instant>,
        /// The presents' count at the last refreshes, oldest first.
        presents: VecDeque<(Instant, u64)>,
        cpu: CpuMeter,
        waits: WaitMeter,
        /// Another view was asked for: the panel is made at the next frame.
        due: bool,
        /// The panel as last shown: the same again is not drawn again.
        shown: Option<(bool, Panel)>,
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
        super::FRAMES.fetch_add(1, Ordering::Relaxed);
        if view() == HIDDEN {
            return;
        }
        let mut held = lock();
        let v = VIEW.load(Ordering::Acquire);
        if v == HIDDEN {
            return;
        }
        let now = Instant::now();
        let session = SESSIONS.load(Ordering::Acquire);
        if held.as_ref().is_none_or(|s| s.session != session) {
            *held = Some(Sampler::new(session, now));
        }
        let s = held.as_mut().expect("made above");
        if s.refreshed.is_some() {
            s.record(now.duration_since(s.last).as_secs_f32() * 1000.0);
        }
        s.last = now;
        if !s.due && s.refreshed.is_some_and(|at| now.duration_since(at) < REFRESH) {
            return;
        }
        s.due = false;
        s.refreshed = Some(now);
        s.presents.push_back((now, PRESENTS.load(Ordering::Relaxed) + SHOWN_BESIDES.load(Ordering::Relaxed)));
        if s.presents.len() > PRESENT_SAMPLES {
            s.presents.pop_front();
        }
        // FAVELA: the simple view is its numbers alone over the game
        // (`LARP_FPS_BACKDROP=1`: on its ground, as before); the others
        // keep their panel.
        let panel = (v == SIMPLE, s.panel(v, now));
        if s.shown.as_ref() != Some(&panel) {
            super::super::corner_bare(panel.0);
            super::super::show_in_corner(panel.1.clone());
            s.shown = Some(panel);
        }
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

    /// A value of the panel, or a dash where there is none.
    fn line_or_dash(label: &str, value: Option<String>, tone: Tone) -> Row {
        match value {
            Some(value) => line(label, value, tone),
            None => line(label, "-", Tone::Dim),
        }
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

    /// A pool's colour: tones of the one palette (the kit's ambers and
    /// greys, FAVELA 20/12), each lighter or darker than its neighbours', on
    /// the panel's night-blue plate.
    fn colour(pool: Pool) -> [u8; 3] {
        match pool {
            Pool::Streamed => [243, 165, 108],
            Pool::Textures => [255, 214, 160],
            Pool::Copies => [186, 112, 70],
            Pool::FedHeap => [232, 200, 170],
            Pool::Geometry => [176, 174, 192],
            Pool::RayTracing => [255, 232, 206],
            Pool::Bind => [128, 126, 148],
            Pool::FrameGen => [206, 134, 84],
            Pool::Sharpen => [152, 150, 170],
            Pool::RayReconstruction => [244, 186, 136],
            Pool::Upload => [150, 128, 112],
            Pool::ReadBack => [206, 198, 192],
            Pool::Diagnostics => [112, 110, 134],
            Pool::AliasPool => [222, 176, 132],
        }
    }

    /// The title's own rate beside the one on the screen: the kit's green, as
    /// in the menu's head (23/12, the owner's words: "do lado, em VERDE, o FPS
    /// real"; since the panel had FAVELA's colours it was amber).
    const OWN_RATE: [u8; 3] = [169, 215, 181];
    /// What is in use, within its budget: the kit's amber.
    const REAL: [u8; 3] = [243, 165, 108];

    /// A warning, quiet: the kit's rose (a spike in the graph, the card's
    /// memory short).
    const ALERT: [u8; 3] = [214, 115, 124];

    /// The free space of the layer's heaps, what is under [`ROW_LEAST`]
    /// together, and the card's memory no pool names.
    const FREE: [u8; 3] = [120, 122, 152];
    const OTHER: [u8; 3] = [140, 138, 158];
    const UNNAMED: [u8; 3] = [72, 74, 98];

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
            return ("VRAM!", Tone::Rgb(ALERT));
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
            ("GPU", Tone::Later)
        } else if input.gpu_busy < CPU_BUSY {
            ("CPU", Tone::Value)
        } else {
            ("GPU/CPU", Tone::Text)
        }
    }

    /// FAVELA (20/12): what limits the frame now, for the benchmark's result: at `fps` real frames a
    /// second, with title threads waiting for pipelines `waited` of the time and the presents held
    /// at `pace` a second, if they are. The same decision as the panel's `Limit` row.
    pub(crate) fn limit_now(fps: f32, waited: f32, pace: Option<f32>) -> Option<&'static str> {
        let vram = crate::host::host_if_made().and_then(|h| h.video_memory_groups());
        let target = vram.map(|g| crate::cardmem::figures().map_or(g[0][0], |f| f.target()));
        let cap_fps = match (crate::frame::cap_fps(), pace) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let (word, _) = classify_bottleneck(BottleneckInput {
            vram_used: vram.map_or(0, |g| g[0][1]),
            vram_target: target.unwrap_or(0),
            vram_budget: vram.map_or(0, |g| g[0][0]),
            shared_used: vram.map_or(0, |g| g[1][1]),
            pipeline_wait: waited,
            fps: Some(fps),
            cap_fps,
            gpu_busy: super::busy_now().unwrap_or(f32::NAN),
        });
        limit_word(word)
    }

    /// The result's word for the row's.
    fn limit_word(row: &str) -> Option<&'static str> {
        Some(match row {
            "VRAM!" => "vram",
            "Shaders" => "shaders",
            "FPS cap" => "ritmo",
            "GPU" => "gpu",
            "CPU" => "cpu",
            "GPU/CPU" => "misto",
            _ => return None,
        })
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

    /// FAVELA (19/12): the longest frame of each slot of [`SLOT_MS`] over the
    /// last [`SPAN_MS`] up to `clock_ms`, oldest first (0 where no frame was
    /// yet): the frames `times` (oldest first) end at `clock_ms`. A frame
    /// longer than a slot is in every slot it went through.
    fn slots(times: impl DoubleEndedIterator<Item = f32>, clock_ms: f64) -> Vec<f32> {
        let last = (clock_ms / SLOT_MS).ceil() as i64;
        let first = last - GRAPH as i64;
        let mut out = vec![0.0f32; GRAPH];
        let mut end = clock_ms;
        for ms in times.rev() {
            let begin = end - f64::from(ms);
            let (from, to) = ((begin / SLOT_MS).floor() as i64, (end / SLOT_MS).ceil() as i64);
            for slot in from.max(first)..to.min(last) {
                let at = (slot - first) as usize;
                out[at] = out[at].max(ms);
            }
            end = begin;
            if end <= first as f64 * SLOT_MS {
                break;
            }
        }
        out
    }

    /// The graph's row and the line under it, of the slots `of`: the top is
    /// the longest frame, but no more than three times the median one (a
    /// hitch is cut there, or it would flatten the rest; its length is in
    /// the line), nor less than 33.3 ms; the marks at 16.7 and 33.3 ms; a
    /// frame half again as long as the median in amber, one past three times
    /// it in red.
    fn graph_rows(of: &[f32]) -> [Row; 2] {
        const RED: Tone = Tone::Rgb(ALERT);
        let mut sorted: Vec<f32> = of.iter().copied().filter(|&ms| ms > 0.0).collect();
        sorted.sort_by(f32::total_cmp);
        let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
        let longest = sorted.last().copied().unwrap_or(0.0);
        let top = longest.min(3.0 * median).max(1000.0 / 30.0);
        let high = |ms: f32| (ms / top * 255.0).clamp(0.0, 255.0) as u8;
        let bars = of
            .iter()
            .map(|&ms| {
                let tone = if ms > 3.0 * median {
                    RED
                } else if ms > 1.5 * median {
                    Tone::Fixed
                } else {
                    Tone::Value
                };
                (high(ms), tone)
            })
            .collect();
        let marks = [1000.0 / 60.0, 1000.0 / 30.0].into_iter().filter(|&ms| ms <= top).map(high).collect();
        let said = if longest > 0.0 { format!("{longest:.1} ms") } else { "-".to_owned() };
        [
            Row { band: Band::Graph { bars, marks }, spans: Vec::new() },
            line(larp_core::i18n::text("perf.graph_12s"), said, if longest > 3.0 * median { RED } else { Tone::Dim }),
        ]
    }

    /// FAVELA (19/12): of `used` bytes of the card, what the game would go on
    /// with if the layer's caches (`kept`) and its heaps' free space (`free`)
    /// were given back: the estimate under the panel's `VRAM` row.
    fn needed(used: u64, kept: u64, free: u64) -> u64 {
        used.saturating_sub(kept.saturating_add(free))
    }

    /// The room left to the `budget`, or (with a minus) what `used` is past it.
    fn room(used: u64, budget: u64) -> String {
        if used > budget { format!("-{}", size(used - budget)) } else { format!("+{}", size(budget - used)) }
    }

    /// FAVELA (20/12): of `times`, the mean of the slowest `share` of them
    /// (a frame at least), the benchmark's method
    /// (`larp_hle::bench::stats`: ceil(share x N) frames, as a rate their
    /// count over the sum of their times); none under [`LOWS_LEAST`] frames.
    fn low(times: &mut [f32], share: f64) -> Option<f32> {
        let n = times.len();
        if n < LOWS_LEAST {
            return None;
        }
        let k = ((share * n as f64).ceil() as usize).clamp(1, n);
        times.select_nth_unstable_by(k - 1, |a, b| b.total_cmp(a));
        let sum: f64 = times[..k].iter().map(|&ms| f64::from(ms)).sum();
        (sum > 0.0).then(|| (sum / k as f64) as f32)
    }

    /// The rate on the screen, if frames are being generated: `shown` a
    /// second against the title's `real`. While the generator stands aside
    /// (a menu, no inputs) the two are the same, and there is none.
    fn generated_rate(shown: f64, real: f64) -> Option<f64> {
        (shown.is_finite() && real > 0.0 && shown > real * 1.1).then_some(shown)
    }

    /// FAVELA (20/12): the panel's head: the rate on the screen, large, and
    /// with frame generation the title's own after it, in green; in the
    /// simple view nothing else, in the others the title's frame time too.
    /// `real`: the title's rate and frame time. Its spans and their width.
    fn head(real: Option<(f32, f32)>, shown: Option<f64>, simple: bool) -> (Vec<Span>, u16) {
        let Some((fps, ms)) = real else {
            return (vec![span(0, "-", Tone::Dim), span(3, "fps", Tone::Dim)], if simple { 6 } else { COLUMNS });
        };
        let real = format!("{fps:.0}");
        // FAVELA 10/12 (the user's choice): the large number is what the
        // screen shows.
        let (big, own) = match shown.and_then(|s| generated_rate(s, f64::from(fps))) {
            Some(shown) => (format!("{shown:.0}"), Some(format!("({real})"))),
            None => (real, None),
        };
        let mut after = big.chars().count() as u16 * 2 + 1;
        let mut spans = vec![span(0, big, Tone::Heading)];
        if let Some(own) = own {
            let width = own.chars().count() as u16;
            spans.push(span(after, own, Tone::Rgb(OWN_RATE)));
            after += width + 1;
        }
        spans.push(span(after, "fps", Tone::Dim));
        if simple {
            return (spans, after + 3);
        }
        spans.push(right(format!("{ms:.1} ms"), Tone::Value));
        (spans, COLUMNS)
    }

    /// FAVELA (20/12): what the run draws with now, for the full view.
    #[derive(Debug, Clone, Copy, Default, PartialEq)]
    struct Session {
        /// Frame generation asked for, and whether it is a dynamic one.
        asked: bool,
        dynamic: bool,
        /// What generates and the pictures shown to each of the title's now
        /// (none: nothing is generated).
        generating: Option<(&'static str, u32)>,
        /// The size the title draws at, and the one on the screen.
        render: Option<(u32, u32)>,
        output: Option<(u32, u32)>,
        /// The upscaler that answers and the part of the output's side it
        /// renders.
        upscaler: Option<(u32, f32)>,
        /// Ray Reconstruction: asked for, and whether it made the last frame.
        rr: (bool, bool),
    }

    impl Session {
        fn now() -> Session {
            let reported = |shown: u32, by: &'static str| (shown > 1).then_some((by, shown));
            let generating = if crate::slfg::live() {
                reported(crate::slfg::shown_per_frame(), "DLSS")
            } else if crate::xefg::live() {
                reported(crate::xefg::shown_per_frame(), "XeSS")
            } else {
                crate::dlssfg::running().and_then(|g| reported(crate::dlssfg::generated_each() + 1, g.name()))
            };
            let output = crate::splash::output_now();
            Session {
                asked: crate::dlssfg::asked_any(),
                dynamic: crate::dlssfg::dynamic_asked(),
                generating,
                render: crate::dlss::render_now(output),
                output: (output.0 != 0 && output.1 != 0).then_some(output),
                upscaler: crate::dlss::mode_now(),
                rr: (crate::rr::asked(), crate::rr::made_the_last()),
            }
        }

        /// What the presents say of it: with no more pictures counted on the
        /// screen than the title drew, nothing generates now, whatever the
        /// generator last reported (XeSS keeps its last count while it waits).
        fn counted(mut self, shown: Option<f64>, real: Option<f32>) -> Session {
            if let (Some(shown), Some(real)) = (shown, real)
                && generated_rate(shown, f64::from(real)).is_none()
            {
                self.generating = None;
            }
            self
        }

        /// FAVELA (26/12): the benchmark's strip: the picture and what generates frames, in words
        /// (the same sources and words as the full view's rows). The picture: the output, then the
        /// upscaler and the size drawn, or "native"; none while the output is not known. The
        /// generation: none when it was not asked for.
        fn strip(&self) -> (Option<String>, Option<String>) {
            let by = |s: (u32, u32)| format!("{}x{}", s.0, s.1);
            let image = self.output.map(|output| match (self.upscaler, self.render) {
                (Some((which, scale)), Some(render)) if scale < 0.999 && render != output => {
                    format!("{} \u{b7} {} {}", by(output), upscaler_words(which, scale), by(render))
                }
                (Some((which, scale)), _) => format!("{} \u{b7} {}", by(output), upscaler_words(which, scale)),
                (None, _) => format!("{} \u{b7} {}", by(output), text("perf.native")),
            });
            let generation = match self.generating {
                Some((by, n)) if self.dynamic => Some(larp_core::i18n::format("perf.fg_dynamic", &[&n, &by])),
                Some((by, n)) => Some(format!("{n}x  {by}")),
                None if self.asked => Some(text("perf.fg_waits").to_owned()),
                None => None,
            };
            (image, generation)
        }

        /// The full view's rows of it.
        fn rows(&self) -> [Row; 4] {
            let generation = match self.generating {
                Some((by, n)) if self.dynamic => (larp_core::i18n::format("perf.fg_dynamic", &[&n, &by]), Tone::Value),
                Some((by, n)) => (format!("{n}x  {by}"), Tone::Value),
                None if self.asked => (text("perf.fg_waits").to_owned(), Tone::Fixed),
                None => (text("perf.off").to_owned(), Tone::Dim),
            };
            let by = |s: (u32, u32)| format!("{}x{}", s.0, s.1);
            let sizes = match (self.render, self.output) {
                (None, None) => None,
                (a, b) => Some(format!("{} \u{2192} {}", a.map_or("-".to_owned(), by), b.map_or("-".to_owned(), by))),
            };
            let rr = match (self.upscaler, self.rr) {
                (Some((crate::dlss::DLSS, _)), (true, true)) => Some(text("perf.on")),
                (Some((crate::dlss::DLSS, _)), (true, false)) => Some(text("perf.waits")),
                (Some((crate::dlss::DLSS, _)), (false, _)) => Some(text("perf.off")),
                _ => None,
            };
            [
                line(text("perf.generation"), generation.0, generation.1),
                line_or_dash(text("perf.picture"), sizes, Tone::Text),
                line_or_dash(text("perf.upscaler"), self.upscaler.map(|(which, scale)| upscaler_words(which, scale)), Tone::Text),
                line_or_dash("Ray Reconstruction", rr.map(str::to_owned), if self.rr == (true, true) { Tone::Value } else { Tone::Dim }),
            ]
        }
    }

    /// FAVELA (26/12): the picture and the frame generation as the benchmark's strip says them.
    pub fn image_now() -> (Option<String>, Option<String>) {
        Session::now().strip()
    }

    /// FAVELA (20/12): the full view's title, discreet, in amber, with the engine's version.
    fn title_row() -> Row {
        let mut spans = vec![span(0, "FAVELA", Tone::Later)];
        if let Some(version) = super::engine_version() {
            spans.push(right(version, Tone::Dim));
        }
        Row { band: Band::Plain, spans }
    }

    /// Ray tracing on the card's RT Cores or off (the emulated one is not offered).
    fn rt_row() -> Row {
        if crate::rt::asked() {
            line(text("perf.rt"), text("perf.rt_cores"), Tone::Value)
        } else {
            line(text("perf.rt"), text("perf.off"), Tone::Dim)
        }
    }

    /// The frames past 100 ms among `times` (oldest first) over the last twelve seconds.
    fn stutters(times: impl DoubleEndedIterator<Item = f32>) -> u32 {
        let (mut span, mut n) = (0.0f64, 0u32);
        for ms in times.rev() {
            if span >= SPAN_MS {
                break;
            }
            span += f64::from(ms);
            n += u32::from(ms > 100.0);
        }
        n
    }

    /// The card's memory in use against its budget: a bar, the budget marked.
    fn vram_bar(used: u64, budget: u64) -> Row {
        let scale = budget.max(used).max(1);
        let share = |bytes: u64| (u128::from(bytes) * u128::from(u16::MAX) / u128::from(scale)) as u16;
        let colour = if used > budget { ALERT } else { REAL };
        Row { band: Band::Meter { parts: vec![(share(used), colour)], mark: Some(share(budget)), thick: 4 }, spans: Vec::new() }
    }

    /// The upscaler and its mode, as the settings name them.
    fn upscaler_words(which: u32, scale: f32) -> String {
        const MODES: [(f32, &str); 7] = [
            (0.85, "perf.mode.high_quality"),
            (0.77, "perf.mode.ultra_quality"),
            (0.72, "perf.mode.fine_quality"),
            (2.0 / 3.0, "perf.mode.quality"),
            (0.58, "perf.mode.balanced"),
            (0.5, "perf.mode.performance"),
            (1.0 / 3.0, "perf.mode.ultra_performance"),
        ];
        let name = match which {
            crate::dlss::DLSS if scale >= 0.999 => return "DLAA".to_owned(),
            crate::dlss::DLSS => "DLSS",
            crate::dlss::FSR => "FSR",
            crate::dlss::XESS => "XeSS",
            // (The title's own has no modes: how much of the side it draws.)
            _ => return format!("{} {:.0}%", text("perf.own_taa"), scale * 100.0),
        };
        if scale >= 0.999 {
            return format!("{name} Native AA");
        }
        match MODES.iter().find(|(s, _)| (s - scale).abs() < 0.005) {
            Some((_, mode)) => format!("{name} {}", text(mode)),
            None => format!("{name} {:.0}%", scale * 100.0),
        }
    }

    /// The detailed view's rows under its head: the 1% low, the card's and
    /// the processor's share; a dash for what is not known yet.
    fn detailed_rows(low: Option<f32>, card: f32, cpu: Option<f32>) -> [Row; 3] {
        let share = |v: Option<f32>| v.filter(|v| v.is_finite()).map(|v| format!("{v:.0}%"));
        [
            line_or_dash(text("perf.1pct_low"), low.map(rate_and_time), Tone::Value),
            line_or_dash("GPU", share(Some(card)), Tone::Value),
            line_or_dash("CPU", share(cpu), Tone::Value),
        ]
    }

    impl Sampler {
        fn new(session: u32, now: Instant) -> Sampler {
            Sampler {
                session,
                last: now,
                times: VecDeque::with_capacity(GRAPH + 1),
                minute: VecDeque::new(),
                minute_ms: 0.0,
                clock_ms: 0.0,
                refreshed: None,
                presents: VecDeque::with_capacity(PRESENT_SAMPLES + 1),
                cpu: CpuMeter::new(),
                waits: WaitMeter::new(),
                due: false,
                shown: None,
            }
        }

        pub(super) fn due(&mut self) {
            self.due = true;
        }

        /// A frame of the title's took `ms`.
        fn record(&mut self, ms: f32) {
            self.times.push_back(ms);
            if self.times.len() > GRAPH {
                self.times.pop_front();
            }
            self.minute.push_back(ms);
            self.minute_ms += f64::from(ms);
            self.clock_ms += f64::from(ms);
            while self.minute.len() > LOWS_LEAST && self.minute_ms - f64::from(self.minute[0]) >= LOWS_OVER_MS {
                self.minute_ms -= f64::from(self.minute.pop_front().unwrap_or(0.0));
            }
        }

        fn panel(&mut self, view: u32, now: Instant) -> Panel {
            // The title's frames over the last second, and what the swap chain
            // showed in it, counted at the presents (with what Streamline's and
            // XeSS's reported besides, [`super::reported_shown`]). Under AMD's
            // swap chain (`crate::fsrfg::proxy`) only the title's own pictures
            // are presented by the layer and nothing reports the others: as
            // many as it was asked for.
            let each = crate::dlssfg::generated_each();
            let generating = each > 0 || crate::slfg::live() || crate::xefg::live();
            let shown = match (self.presents.front(), self.presents.back()) {
                (Some(&(t0, c0)), Some(&(t1, c1))) if generating && t1 > t0 => {
                    let rate = (c1 - c0) as f64 / t1.duration_since(t0).as_secs_f64();
                    let amd = crate::fsrfg::proxy() && crate::dlssfg::running() == Some(crate::dlssfg::Generator::Fsr);
                    Some(if amd { rate * f64::from(each + 1) } else { rate })
                }
                _ => None,
            };
            // (From the minute's: at a high rate a second is more frames than
            // the graph of frames keeps.)
            let (mut n, mut sum) = (0u32, 0.0f32);
            for &ms in self.minute.iter().rev() {
                if sum >= RATE_OVER_MS {
                    break;
                }
                (n, sum) = (n + 1, sum + ms);
            }
            let longest = self.times.iter().copied().fold(0.0f32, f32::max);
            let real = (n > 0 && sum > 0.0).then(|| (n as f32 * 1000.0 / sum, sum / n as f32));
            let (head, mut columns) = head(real, shown, view == SIMPLE);
            let mut rows = Vec::new();
            if view == FULL {
                rows.push(title_row());
            }
            rows.push(Row { band: Band::Head, spans: head });
            // FAVELA: the ping to the server, under the rate, in an online session with the switch on.
            if let Some((ping, tone)) = super::ping_row() {
                // (A good ping is green elsewhere; here green is the real rate's.)
                let tone = if tone == Tone::Now { Tone::Value } else { tone };
                columns = columns.max(larp_core::i18n::display_width(&ping) as u16);
                rows.push(Row { band: Band::Plain, spans: vec![span(0, ping, tone)] });
            }
            if view == SIMPLE {
                return Panel { columns, rows };
            }
            let mut minute: Vec<f32> = self.minute.iter().copied().collect();
            let low_1 = low(&mut minute, 0.01);
            if view != FULL {
                let busy = f32::from_bits(BUSY.load(Ordering::Relaxed));
                rows.extend(detailed_rows(low_1, busy, self.cpu.sample(now)));
                return Panel { columns, rows };
            }
            // FAVELA (20/12): what the player knows: the preset, the rays, then what generates and draws.
            if let Some(preset) = PRESET_SOURCE.get().and_then(|f| f()) {
                rows.push(line(text("perf.preset"), preset, Tone::Text));
            }
            rows.push(rt_row());
            rows.extend(Session::now().counted(shown, real.map(|r| r.0)).rows());
            // The frames' times, a bar each, the top of the graph the
            // longest (at least 33.3 ms, a frame at 30 fps); one more than
            // half again as long as the median is a hitch.
            // FAVELA (19/12): the last twelve seconds instead, unless the
            // settings ask for that one or for none (`overlay_graph`).
            let graph = GRAPH_ASKED.load(Ordering::Relaxed);
            if graph == GRAPH_SPAN {
                rows.extend(graph_rows(&slots(self.minute.iter().copied(), self.clock_ms)));
            } else if graph == GRAPH_FRAMES {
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
            }
            // The last minute's frames: the slowest hundredth and the
            // slowest thousandth of them, each as the mean of those
            // frames' times (at least one frame), and the longest.
            // FAVELA (20/12): from the benchmark's thousand frames on.
            rows.push(line_or_dash(text("perf.1pct_low"), low_1.map(rate_and_time), Tone::Value));
            rows.push(line_or_dash(text("perf.01pct_low"), low(&mut minute, 0.001).map(rate_and_time), Tone::Value));
            rows.push(line_or_dash(text("perf.longest"), minute.iter().copied().reduce(f32::max).map(rate_and_time), Tone::Dim));
            let hitches = stutters(self.minute.iter().copied());
            rows.push(line(text("perf.stutters"), hitches.to_string(), if hitches > 0 { Tone::Rgb(ALERT) } else { Tone::Value }));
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
            // (GPU, CPU and VRAM are said so in every language.)
            let limit = match limit {
                "FPS cap" => larp_core::i18n::text("perf.limit.cap"),
                "Shaders" => larp_core::i18n::text("perf.limit.shaders"),
                other => other,
            };
            rows.push(line(larp_core::i18n::text("perf.limit"), limit, limit_tone));
            // FAVELA: DRED turned on by the mark of the last removal (`LARP_D3D12_DRED=auto`)
            // names every draw; a run measured so is not comparable (`crate::host::dred_by_mark`).
            if super::technical() && crate::host::dred_by_mark() {
                rows.push(line("DRED", "on (mark)", Tone::Fixed));
            }
            rows.push(line_or_dash("CPU", format_cpu_value(self.cpu.sample(now), prep_ms), Tone::Value));
            rows.push(line_or_dash(
                "GPU",
                (!busy.is_nan()).then(|| if super::technical() { format!("{busy:.0}%  {copied:.0} MB/frame") } else { format!("{busy:.0}%") }),
                Tone::Value,
            ));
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
                // FAVELA (19/12): what of it the game would go on with (the
                // estimate: the use without the layer's caches and its heaps'
                // free space), and the room left to the budget, or what it is
                // past it; and the trims, once one has run.
                if super::technical() {
                    let free = crate::hostmem::now().free[Place::Card as usize];
                    let need = needed(g[0][1], crate::mips::kept_bytes(), free);
                    rows.push(line(
                        larp_core::i18n::text("perf.vram_need"),
                        format!("{:.1} GB  {}", gb(need), room(g[0][1], g[0][0])),
                        over(g[0]),
                    ));
                    if let Some((times, bytes)) = crate::cardmem::trimmed() {
                        rows.push(line(larp_core::i18n::text("perf.vram_trim"), format!("{times}x  {}", size(bytes)), Tone::Value));
                    }
                    memory(&mut rows, g[0][0], g[0][1]);
                } else {
                    rows.push(vram_bar(g[0][1], g[0][0]));
                }
                if g[1][1] >= 1 << 29 {
                    rows.push(line(
                        larp_core::i18n::text("perf.shared"),
                        format!("{:.1} / {:.1} GB", gb(g[1][1]), gb(g[1][0])),
                        over(g[1]),
                    ));
                }
            }
            if vram.is_none() {
                rows.push(line_or_dash("VRAM", None, Tone::Value));
            }
            if super::technical() {
                append_stream_row_with_stage(&mut rows, crate::pager::effective_budget(), crate::cardmem::texture_drop());
            }
            // Host pipelines made and loaded so far; and, while any is being
            // made, those being made now and those queued behind them (the
            // queue's count holds both).
            let [made, loaded, making, waiting] = crate::pipeline::host_counts();
            if super::technical() {
                rows.push(line(larp_core::i18n::text("perf.pipelines"), format!("{}", made + loaded), Tone::Value));
                if waiting > 0 {
                    let queued = waiting.saturating_sub(making);
                    rows.push(line(
                        larp_core::i18n::text("perf.compiling"),
                        larp_core::i18n::format("perf.compiling_detail", &[&making, &queued]),
                        Tone::Fixed,
                    ));
                }
            } else if waiting > 0 {
                rows.push(line(larp_core::i18n::text("perf.pipelines"), larp_core::i18n::format("perf.shaders_left", &[&waiting]), Tone::Fixed));
            } else {
                rows.push(line(larp_core::i18n::text("perf.pipelines"), text("perf.shaders_ready"), Tone::Value));
            }
            Panel { columns, rows }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::pager::{BudgetSource, format_stream_budget};

        /// FAVELA 19/12: the graph is of twelve seconds whatever the rate, and
        /// its slots stand still as it scrolls.
        #[test]
        fn the_graph_is_of_twelve_seconds_at_any_rate() {
            for ms in [8.0f32, 16.5, 33.5, 42.0, 250.0] {
                let n = (20_000.0 / ms) as usize;
                let s = slots(std::iter::repeat_n(ms, n), f64::from(ms) * n as f64);
                assert_eq!(s.len(), GRAPH);
                assert!(s.iter().all(|&v| v == ms), "{ms}: {s:?}");
            }
            // Four seconds so far: the older two thirds empty, the rest full.
            let s = slots(std::iter::repeat_n(40.0f32, 100), 4000.0);
            assert_eq!(s.iter().filter(|&&v| v > 0.0).count(), GRAPH / 3);
            assert!(s[..GRAPH * 2 / 3].iter().all(|&v| v == 0.0));
            // A hitch a second ago is at its place, and moves one slot for each slot of time.
            let at = |after: usize| {
                let mut times = vec![20.0f32; 600];
                times.push(90.0);
                times.extend(std::iter::repeat_n(20.0, after));
                let clock: f64 = times.iter().map(|&t| f64::from(t)).sum();
                let s = slots(times.into_iter(), clock);
                s.iter().position(|&v| v == 90.0).expect("the hitch is shown")
            };
            assert_eq!(at(50) - at(55), 1, "a tenth of a second is a slot");
            assert!(slots(std::iter::empty(), 0.0).iter().all(|&v| v == 0.0));
        }

        #[test]
        fn a_hitch_does_not_flatten_the_graph_and_its_length_is_said() {
            let mut of = vec![40.0f32; GRAPH];
            of[60] = 900.0;
            of[70] = 70.0;
            let [graph, under] = graph_rows(&of);
            let Band::Graph { bars, marks } = &graph.band else { panic!("a graph") };
            assert_eq!(bars.len(), GRAPH);
            assert!((84..=85).contains(&bars[0].0) && bars[0].1 == Tone::Value, "a third of the row: the top is three medians");
            assert_eq!((bars[60].0, bars[70].1), (255, Tone::Fixed));
            assert!(matches!(bars[60].1, Tone::Rgb(_)));
            assert_eq!(marks.len(), 2);
            assert_eq!(under.spans[1].text, "900.0 ms");
            let [_, under] = graph_rows(&[0.0; GRAPH]);
            assert_eq!(under.spans[1].text, "-");
        }

        #[test]
        fn the_estimate_is_the_use_without_what_can_be_given_back() {
            assert_eq!(needed(10, 3, 2), 5);
            assert_eq!(needed(4, 3, 2), 0);
            assert_eq!(room(5 << 30, 7 << 30), "+2.0 GB");
            assert_eq!(room(7 << 30, 6 << 30), "-1.0 GB");
        }

        fn spans(view: u32, real: Option<(f32, f32)>, shown: Option<f64>) -> Vec<(String, Tone)> {
            head(real, shown, view == SIMPLE).0.into_iter().map(|s| (s.text, s.tone)).collect()
        }

        /// 20/12: the simple view is the rate on the screen and, in green, the
        /// title's own; with no frame generated, the rate alone and nothing green.
        #[test]
        fn the_simple_view_is_the_rates_alone_and_green_is_the_titles_own() {
            let s = |text: &str, tone: Tone| (text.to_owned(), tone);
            let (at, own) = (Some((24.0, 41.7)), Tone::Rgb(OWN_RATE));
            assert_eq!(spans(SIMPLE, at, Some(71.8)), [s("72", Tone::Heading), s("(24)", own), s("fps", Tone::Dim)]);
            assert_eq!(spans(SIMPLE, at, None), [s("24", Tone::Heading), s("fps", Tone::Dim)]);
            // Asked for and standing aside: what is presented is the title's.
            assert_eq!(spans(SIMPLE, at, Some(24.6)), [s("24", Tone::Heading), s("fps", Tone::Dim)]);
            assert_eq!(spans(SIMPLE, at, Some(f64::NAN)).len(), 2);
            assert_eq!(spans(SIMPLE, None, None), [s("-", Tone::Dim), s("fps", Tone::Dim)]);
            // The others: with the title's frame time, never the generated one's.
            assert_eq!(spans(super::super::DETAILED, at, Some(71.8))[3], s("41.7 ms", Tone::Value));
            // Nothing of it is cut at its width.
            for (shown, real) in [(Some(999.0), 333.0), (None, 7.0), (Some(120.0), 60.0)] {
                for simple in [true, false] {
                    let (spans, columns) = head(Some((real, 1000.0 / real)), shown, simple);
                    let last = spans.last().unwrap();
                    assert_eq!(usize::from(last.column) + last.text.len(), usize::from(columns));
                    assert!(spans.windows(2).skip(1).all(|w| w[0].column as usize + w[0].text.len() < w[1].column as usize));
                }
            }
        }

        /// The benchmark's 1% low (`larp_hle::bench::stats`): the slowest
        /// ceil(1% of N), their count over the sum of their times, from a
        /// thousand frames on.
        #[test]
        fn the_low_is_the_benchmarks() {
            let mut t: Vec<f32> = vec![20.0; 985];
            assert_eq!(low(&mut t, 0.01), None, "too few");
            t.extend([100.0, 50.0, 60.0, 70.0, 80.0, 90.0, 40.0, 45.0, 55.0, 65.0, 30.0, 31.0, 32.0, 33.0, 34.0]);
            // 1000 frames: the ten slowest, 40 to 100 but for none under 40.
            let ten = [100.0, 90.0, 80.0, 70.0, 65.0, 60.0, 55.0, 50.0, 45.0, 40.0f32];
            assert!((low(&mut t, 0.01).unwrap() - ten.iter().sum::<f32>() / 10.0).abs() < 1e-3);
            t.push(20.0);
            assert!((low(&mut t, 0.01).unwrap() - (ten.iter().sum::<f32>() + 34.0) / 11.0).abs() < 1e-3, "1001: eleven");
            assert_eq!(low(&mut t, 0.001).map(f32::round), Some(95.0), "two");
        }

        /// A minute of frames is kept, but never fewer than the low needs.
        #[test]
        fn the_samples_are_a_minutes_and_at_least_a_thousand() {
            for (ms, kept) in [(8.0f32, 7500), (40.0, 1500), (100.0, LOWS_LEAST)] {
                let mut s = Sampler::new(0, Instant::now());
                (0..20_000).for_each(|_| s.record(ms));
                assert!(s.minute.len().abs_diff(kept) <= 1, "{ms}: {}", s.minute.len());
                let sum: f64 = s.minute.iter().map(|&m| f64::from(m)).sum();
                assert!((sum - s.minute_ms).abs() < 1.0);
            }
        }

        #[test]
        fn what_is_not_known_is_a_dash() {
            let said = |rows: &[Row]| rows.iter().map(|r| r.spans[1].text.clone()).collect::<Vec<_>>();
            assert_eq!(said(&detailed_rows(None, f32::NAN, None)), ["-", "-", "-"]);
            assert_eq!(said(&detailed_rows(Some(50.0), 97.4, Some(31.0))), [" 20 fps   50.0 ms", "97%", "31%"]);
            let none = Session::default().rows();
            assert_eq!(said(&none)[1..], ["-", "-", "-"]);
            let half = Session { output: Some((3840, 2160)), ..Session::default() }.rows();
            assert_eq!(half[1].spans[1].text, "- \u{2192} 3840x2160");
        }

        /// 26/12: the benchmark's strip: native, scaled, and with or without generation.
        #[test]
        fn the_benchmark_strip_says_the_picture() {
            use crate::dlss::{DLSS, OWN};
            let _idioma = crate::splash::idioma_de_teste();
            larp_core::i18n::set_language(Some("pt-BR"));
            let base = Session { output: Some((3840, 2160)), render: Some((2224, 1248)), upscaler: Some((DLSS, 0.58)), ..Session::default() };
            assert_eq!(base.strip(), (Some("3840x2160 \u{b7} DLSS Equilibrado 2224x1248".into()), None));
            let native = Session { upscaler: None, render: None, ..base };
            assert_eq!(native.strip().0.as_deref(), Some("3840x2160 \u{b7} nativa"));
            assert_eq!(Session { upscaler: Some((DLSS, 1.0)), ..base }.strip().0.as_deref(), Some("3840x2160 \u{b7} DLAA"));
            assert_eq!(Session { upscaler: Some((OWN, 2.0 / 3.0)), ..base }.strip().0.as_deref(), Some("3840x2160 \u{b7} TAA do jogo 67% 2224x1248"));
            assert_eq!(Session::default().strip(), (None, None));
            let fg = Session { asked: true, generating: Some(("DLSS", 2)), ..base };
            assert_eq!(fg.strip().1.as_deref(), Some("2x  DLSS"));
            assert_eq!(Session { dynamic: true, generating: Some(("DLSS", 6)), ..fg }.strip().1.as_deref(), Some("dinâmica, 6x  DLSS"));
            assert_eq!(Session { generating: None, ..fg }.strip().1.as_deref(), Some("ligada, parada agora"));
            larp_core::i18n::set_language(Some("en"));
            assert_eq!(native.strip().0.as_deref(), Some("3840x2160 \u{b7} native"));
        }

        /// 20/12: the full view's own rows, in both languages, whole within
        /// the panel and clear of their labels.
        #[test]
        fn the_session_rows_say_what_runs_and_fit() {
            use crate::dlss::{DLSS, FSR, OWN, XESS};
            let base = Session {
                asked: true,
                dynamic: false,
                generating: Some(("DLSS", 2)),
                render: Some((2224, 1248)),
                output: Some((3840, 2160)),
                upscaler: Some((DLSS, 0.58)),
                rr: (true, true),
            };
            let said = |s: Session| s.rows().map(|r| r.spans[1].text.clone());
            assert_eq!(said(base)[..2], ["2x  DLSS", "2224x1248 \u{2192} 3840x2160"]);
            assert_eq!(said(Session { upscaler: Some((OWN, 2.0 / 3.0)), ..base })[3], "-", "no Ray Reconstruction without DLSS");
            // The generator's last report against what the presents counted.
            assert_eq!(base.counted(Some(60.0), Some(30.0)), base);
            assert_eq!(base.counted(None, Some(30.0)), base, "not counted yet");
            assert_eq!(base.counted(Some(30.5), Some(30.0)), Session { generating: None, ..base }, "it waits");
            let sessions = [
                base,
                Session { dynamic: true, generating: Some(("DLSS", 6)), ..base },
                Session { generating: None, rr: (true, false), ..base },
                Session { asked: false, generating: None, rr: (false, true), ..base },
            ];
            for (language, words) in [
                ("pt-BR", ["DLSS Equilibrado", "DLSS Ultra Desemp.", "DLAA", "FSR Native AA", "TAA do jogo 67%", "XeSS 61%"]),
                ("en", ["DLSS Balanced", "DLSS Ultra Perf.", "DLAA", "FSR Native AA", "game TAA 67%", "XeSS 61%"]),
            ] {
                larp_core::i18n::set_language(Some(language));
                let modes = [(DLSS, 0.58), (DLSS, 1.0 / 3.0), (DLSS, 1.0), (FSR, 1.0), (OWN, 2.0 / 3.0), (XESS, 0.61)];
                assert_eq!(modes.map(|(w, s)| upscaler_words(w, s)), words);
                let scales = [0.85, 0.77, 0.72, 2.0 / 3.0, 0.58, 0.5, 1.0 / 3.0];
                let all = scales.iter().flat_map(|&s| [DLSS, XESS].map(|w| Session { upscaler: Some((w, s)), ..base }));
                for s in sessions.into_iter().chain(all) {
                    for row in s.rows() {
                        let [label, value] = &row.spans[..] else { panic!("two spans") };
                        let wide = |t: &str| larp_core::i18n::display_width(t) as u16;
                        assert!(value.column > wide(&label.text), "{language}: {} {}", label.text, value.text);
                        assert!(value.column + wide(&value.text) == COLUMNS);
                        assert!(!value.text.starts_with("perf."), "{}", value.text);
                    }
                }
            }
            larp_core::i18n::set_language(None);
        }

        #[test]
        fn the_hitches_are_the_frames_past_100_ms_of_the_last_twelve_seconds() {
            // (Newest last.) Old ones, outside the twelve seconds, do not count.
            let mut times = vec![150.0f32; 3];
            times.extend(std::iter::repeat_n(20.0, 600));
            assert_eq!(stutters(times.iter().copied()), 0);
            times.extend([101.0, 99.0, 400.0]);
            assert_eq!(stutters(times.iter().copied()), 2);
        }

        #[test]
        fn the_version_is_the_numbers_after_favela() {
            assert_eq!(super::super::version_of("favela-0.6.19-37").as_deref(), Some("0.6.19"));
            assert_eq!(super::super::version_of("FAVELA-0.6.19").as_deref(), Some("0.6.19"));
            assert_eq!(super::super::version_of("motor=FAVELA-37"), None);
            assert_eq!(super::super::version_of("favela-abc"), None);
        }

        /// FAVELA (20/12): nothing in the panel is rainbow: the memory's colours are
        /// ambers and greys; the one green is the title's own rate's (23/12).
        #[test]
        fn the_panel_is_ambers_and_greys() {
            let green = |[r, g, b]: [u8; 3]| i32::from(g) > i32::from(r) + 20 && i32::from(g) > i32::from(b) + 20;
            let warm_or_grey = |[r, g, b]: [u8; 3]| (r >= g && g >= b) || r.max(g).max(b) - r.min(g).min(b) <= 40;
            assert!(green(OWN_RATE), "the owner's word");
            assert!(!green(REAL) && warm_or_grey(REAL));
            assert!(r_over_b(ALERT), "the alert is a rose, not a red");
            for pool in crate::hostmem::POOLS {
                assert!(!green(colour(pool)) && warm_or_grey(colour(pool)), "{}", pool.name());
            }
            for c in [FREE, OTHER, UNNAMED] {
                assert!(!green(c) && warm_or_grey(c));
            }
        }

        fn r_over_b([r, _, b]: [u8; 3]) -> bool {
            r > b && r < 230
        }

        /// A view made of given figures by the same rows the game's are, its
        /// memory's being the test's own.
        fn pictured(view: u32, generated: bool) -> Panel {
            let real = Some((if generated { 36.2 } else { 41.0 }, if generated { 27.6f32 } else { 24.4 }));
            let (spans, columns) = head(real, generated.then_some(108.7), view == SIMPLE);
            let mut rows = vec![Row { band: Band::Head, spans }];
            if view == SIMPLE {
                return Panel { columns, rows };
            }
            if view != FULL {
                rows.extend(detailed_rows(Some(42.6), 93.0, Some(31.0)));
                return Panel { columns, rows };
            }
            rows.insert(0, title_row());
            rows.push(line(text("perf.preset"), "High com ray tracing", Tone::Text));
            rows.push(line(text("perf.rt"), text("perf.rt_cores"), Tone::Value));
            let session = Session {
                asked: generated,
                dynamic: generated,
                generating: generated.then_some(("DLSS", 3)),
                render: Some((2224, 1248)),
                output: Some((3840, 2160)),
                upscaler: Some((crate::dlss::DLSS, 0.58)),
                rr: (generated, generated),
            };
            rows.extend(session.rows());
            let of: Vec<f32> = (0..GRAPH)
                .map(|i| 27.0 + ((i * 7919) % 13) as f32 * 0.5 + if i % 47 == 30 { 19.0 } else { 0.0 } + if i == 88 { 110.0 } else { 0.0 })
                .collect();
            rows.extend(graph_rows(&of));
            rows.push(line_or_dash(text("perf.1pct_low"), Some(rate_and_time(42.6)), Tone::Value));
            rows.push(line_or_dash(text("perf.01pct_low"), Some(rate_and_time(96.0)), Tone::Value));
            rows.push(line_or_dash(text("perf.longest"), Some(rate_and_time(137.0)), Tone::Dim));
            rows.push(line(text("perf.stutters"), "2", Tone::Rgb(ALERT)));
            rows.push(line("Limit", "GPU", Tone::Later));
            rows.push(line_or_dash("CPU", format_cpu_value(Some(31.0), 6.4), Tone::Value));
            rows.push(line_or_dash("GPU", Some("93%".to_owned()), Tone::Value));
            rows.push(line("RAM", "11.3 GB", Tone::Value));
            rows.push(line("VRAM", "14.8 / 20.9 / 22.2 GB", Tone::Value));
            rows.push(vram_bar(15 << 30, 22 << 30));
            rows.push(line(text("perf.pipelines"), text("perf.shaders_ready"), Tone::Value));
            Panel { columns, rows }
        }

        /// How the card's corner is scaled at 96 dpi and, in 4K, at the 150 %
        /// Windows has there ([`super::super::super::copy`]'s `corner_scale`).
        const SCREENS: [(&str, u32, u32, f32); 2] = [("1080p", 1920, 1080, 0.75), ("4k", 3840, 2160, 1.125)];

        /// Every view in both languages, with and without frame generation, as
        /// the game draws it in the corner of a 1080p and a 4K output
        /// (`LARP_FPS_PREVIEW_DIR`): the same rows, letters and blending, the
        /// figures the test's own; and the time one drawing takes.
        #[test]
        #[ignore = "writes pictures for a person to look at"]
        fn preview_of_every_view() {
            use crate::overlay::{Look, bare_rgba, copy, raster, see_through_rgba};
            let dir = std::path::PathBuf::from(std::env::var_os("LARP_FPS_PREVIEW_DIR").expect("LARP_FPS_PREVIEW_DIR"));
            std::fs::create_dir_all(&dir).unwrap();
            for (language, tag) in [("pt-BR", "pt"), ("en", "en")] {
                larp_core::i18n::set_language(Some(language));
                for (screen, w, h, scale) in SCREENS {
                    for (view, name) in [(SIMPLE, "1-simples"), (super::super::DETAILED, "2-detalhado"), (FULL, "3-super")] {
                        for generated in [true, false] {
                            let panel = pictured(view, generated);
                            let look: Look = copy::fitted_look(&panel, scale, w, h).expect("it fits");
                            let began = Instant::now();
                            // (As the game draws them: the simple view bare, the others on their rounded plate.)
                            let (pw, ph, rgba) = if view == SIMPLE { bare_rgba(&panel, look) } else { see_through_rgba(&panel, look, 1.0) };
                            let _ = raster;
                            let took = began.elapsed();
                            // (The corner of the output: a light sky over a dark street.)
                            let inset = look.px(16);
                            let (cw, ch) = ((pw + 2 * inset).max(w / 3), (ph + 2 * inset).max(h / 6));
                            let mut out = Vec::with_capacity((cw * ch * 3) as usize);
                            for y in 0..ch {
                                for x in 0..cw {
                                    let under: [u8; 3] = if x < inset + pw / 2 { [(170 + y % 60) as u8, (200 + y % 40) as u8, 235] } else { [(14 + (x + y) % 18) as u8, (16 + x % 14) as u8, 22] };
                                    let c: [u8; 3] = if x >= inset && y >= inset && x < inset + pw && y < inset + ph {
                                        let at = (((y - inset) * pw + x - inset) * 4) as usize;
                                        let a = f32::from(rgba[at + 3]) / 255.0;
                                        std::array::from_fn(|n| (f32::from(rgba[at + n]) + f32::from(under[n]) * (1.0 - a)).round().min(255.0) as u8)
                                    } else {
                                        under
                                    };
                                    out.extend_from_slice(&c);
                                }
                            }
                            let file = format!("{name}-{}-{screen}-{tag}.png", if generated { "com-fg" } else { "sem-fg" });
                            let mut encoder = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(dir.join(&file)).unwrap()), cw, ch);
                            encoder.set_color(png::ColorType::Rgb);
                            encoder.set_depth(png::BitDepth::Eight);
                            encoder.write_header().unwrap().write_image_data(&out).unwrap();
                            println!("{file}: {pw}x{ph}, scale {}, drawn in {:.2} ms", look.scale, took.as_secs_f64() * 1e3);
                        }
                    }
                }
            }
            larp_core::i18n::set_language(None);
        }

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
            assert_eq!(classify_bottleneck(BottleneckInput { gpu_busy: 90.0, ..base }), ("GPU", Tone::Later));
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
        fn every_limit_the_row_says_has_the_results_word() {
            let of = |input: BottleneckInput| limit_word(classify_bottleneck(input).0);
            let base = BottleneckInput { gpu_busy: 97.0, fps: Some(28.0), cap_fps: Some(60.0), ..BottleneckInput::default() };
            assert_eq!(of(base), Some("gpu"));
            assert_eq!(of(BottleneckInput { gpu_busy: 40.0, ..base }), Some("cpu"));
            assert_eq!(of(BottleneckInput { gpu_busy: 87.0, ..base }), Some("misto"));
            assert_eq!(of(BottleneckInput { fps: Some(59.9), ..base }), Some("ritmo"));
            assert_eq!(of(BottleneckInput { pipeline_wait: 0.5, ..base }), Some("shaders"));
            assert_eq!(of(BottleneckInput { vram_used: 9, vram_budget: 8, ..base }), Some("vram"));
            assert_eq!(of(BottleneckInput { gpu_busy: f32::NAN, ..base }), None);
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
    fn the_environment_asks_for_a_view_and_its_zero_is_none_at_the_start_whatever_the_file_keeps() {
        for (said, is) in [
            (None, None),
            (Some(""), None),
            (Some("0"), Some(HIDDEN)),
            (Some("off"), Some(HIDDEN)),
            (Some("1"), Some(SIMPLE)),
            (Some("small"), Some(SIMPLE)),
            (Some("detailed"), Some(DETAILED)),
            (Some(" FULL "), Some(FULL)),
            (Some("2"), Some(FULL)),
        ] {
            assert_eq!(asked_by(said), is, "{said:?}");
        }
        // From the factory: none.
        assert_eq!((chosen(None, None), at_start(None, None)), (HIDDEN, HIDDEN));
        // The file's view, over a variable that asks for one.
        for v in [HIDDEN, SIMPLE, DETAILED, FULL] {
            assert_eq!((at_start(Some(v), None), at_start(Some(v), Some("1"))), (v, v));
            // A run being measured starts with none; a press shows one all the same.
            assert_eq!((at_start(Some(v), Some("0")), chosen(Some(v), Some("0"))), (HIDDEN, v));
        }
        assert_eq!((at_start(None, Some("1")), chosen(Some(9), None)), (SIMPLE, HIDDEN));
    }

    #[test]
    fn f9_goes_round_the_four_views() {
        let mut seen = vec![HIDDEN];
        (0..5).for_each(|_| seen.push(after(*seen.last().unwrap())));
        assert_eq!(seen, [HIDDEN, SIMPLE, DETAILED, FULL, HIDDEN, SIMPLE]);
    }

    /// Hidden and shown again, the samples start anew; from one view to
    /// another they go on.
    #[test]
    fn a_new_showing_starts_anew() {
        set(Some(HIDDEN));
        let sessions = || SESSIONS.load(Ordering::Acquire);
        let first = sessions();
        set(Some(SIMPLE));
        assert_eq!((view(), sessions()), (SIMPLE, first + 1));
        set(Some(FULL));
        assert_eq!((view(), sessions()), (FULL, first + 1));
        set(Some(HIDDEN));
        set(Some(DETAILED));
        assert_eq!((view(), sessions()), (DETAILED, first + 2));
        set(Some(HIDDEN));
    }

    #[test]
    fn a_report_counts_what_a_present_showed_besides_its_own() {
        let count = || SHOWN_BESIDES.load(Ordering::Relaxed);
        let before = count();
        let shown_before = counts().1;
        for shown in [0, 1, 2, 4, 300] {
            reported_shown(shown);
        }
        assert_eq!(count() - before, 1 + 3);
        // (The menu's head and the mark count them too; other tests may present meanwhile.)
        assert!(counts().1 - shown_before >= 1 + 3);
    }
}
