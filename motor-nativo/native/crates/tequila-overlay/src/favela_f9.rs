//! The FAVELA's F9 panel, as its older engine draws it (`larp-gpu/src/overlay.rs` and `overlay/perf.rs` there, GPL-3.0-or-later): a night-blue plate
//! with round corners and an amber edge, in the kit's type (Manrope), and the same rows in the same order. The key goes round none, the rate alone
//! (bare over the game), a summary and all of it. Beside the processor's share are the milliseconds of it a frame takes on the thread
//! that ends it, as the older engine has those a frame took to prepare.
//!
//! The figures are those of the shared sampler ([`PerfSnapshot`]); only the last twelve seconds of frames are counted here ([`frame`]), and nothing is
//! while the panel is hidden. It is painted on that sampler's thread, never on the one that shows pictures.
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Instant;

use super::advisor::{self, Diagnosis};
use super::tequila_perf::{HudMode, PerfSnapshot, VramInfo};
use super::{perf, tr};

type Rgb = [u8; 3];

// The kit's colours.
const PLATE: Rgb = [30, 31, 46];
const EDGE: Rgb = [226, 150, 96];
const RULE: Rgb = [56, 57, 80];
const MARK: Rgb = [255, 242, 233];
const GRAPH_MARK: Rgb = [74, 76, 104];
const HEADING: Rgb = [255, 242, 233];
const TEXT: Rgb = [236, 226, 220];
const DIM: Rgb = [160, 156, 178];
const VALUE: Rgb = [248, 236, 227];
const LONG: Rgb = [255, 206, 146];
const AMBER: Rgb = [243, 165, 108];
const BAR: Rgb = [196, 138, 92];
const ALERT: Rgb = [214, 115, 124];
/// The title's own rate beside the one on the screen, and nothing else.
const OWN_RATE: Rgb = [169, 215, 181];

// Lengths before scaling.
const MARGIN: f32 = 16.0;
const ROW: f32 = 24.0;
const RADIUS: f32 = 11.0;
const EM: f32 = 17.0;
/// Between the labels' left and the values' right edge, and the least between a label and its value.
const WIDE: f32 = 360.0;
const BETWEEN: f32 = 14.0;
pub(crate) const INSET: f32 = 16.0;

const LABEL_WEIGHT: i32 = 500;
const VALUE_WEIGHT: i32 = 600;
const HEAD_WEIGHT: i32 = 700;

// ---- The last twelve seconds -------------------------------------------------------------------------------------------------------------

const SPAN_MS: f64 = 12_000.0;
const SLOTS: usize = 120;
const SLOT_MS: f64 = SPAN_MS / SLOTS as f64;
/// A frame longer than this is a stutter.
const STUTTER_MS: f32 = 100.0;

struct Frames {
    last: Option<Instant>,
    times: VecDeque<f32>,
    ms: f64,
    /// All the time since the panel shows: the graph's slots stand still on it as it scrolls.
    clock: f64,
}

static FRAMES: Mutex<Frames> = Mutex::new(Frames { last: None, times: VecDeque::new(), ms: 0.0, clock: 0.0 });
static COUNTING: AtomicBool = AtomicBool::new(false);

impl Frames {
    fn note(&mut self, now: Instant) {
        if let Some(last) = self.last.replace(now) {
            let ms = now.duration_since(last).as_secs_f32() * 1000.0;
            self.times.push_back(ms);
            self.ms += f64::from(ms);
            self.clock += f64::from(ms);
            while self.times.len() > 1 && self.ms - f64::from(self.times[0]) >= SPAN_MS {
                self.ms -= f64::from(self.times.pop_front().unwrap_or(0.0));
            }
        }
    }
}

/// One of the game's frames was given to the window. Hidden, this is a look at one number.
pub(crate) fn frame() {
    if !perf::panel_open() {
        if COUNTING.swap(false, Relaxed) {
            *FRAMES.lock().unwrap_or_else(PoisonError::into_inner) = Frames { last: None, times: VecDeque::new(), ms: 0.0, clock: 0.0 };
        }
        return;
    }
    COUNTING.store(true, Relaxed);
    FRAMES.lock().unwrap_or_else(PoisonError::into_inner).note(Instant::now());
}

/// The longest frame of each slot up to `clock`, oldest first (0: no frame yet). A frame longer than a slot is in every slot it went through.
fn slots(times: impl DoubleEndedIterator<Item = f32>, clock: f64) -> Vec<f32> {
    let last = (clock / SLOT_MS).ceil() as i64;
    let first = last - SLOTS as i64;
    let mut out = vec![0.0f32; SLOTS];
    let mut end = clock;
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

/// The last frames one by one, as many as there are bars.
fn last_frames(times: &VecDeque<f32>) -> Vec<f32> {
    times.iter().skip(times.len().saturating_sub(SLOTS)).copied().collect()
}

// ---- What it says ------------------------------------------------------------------------------------------------------------------------

/// What the panel is painted from.
pub(crate) struct Says<'a> {
    snap: &'a PerfSnapshot,
    /// What the graph shows: the slots, the last frames, or nothing.
    graph: perf::Graph,
    slots: Vec<f32>,
    stutters: usize,
    limit: Option<Diagnosis>,
    own: Own,
}

/// What the figures' sampler does not know, asked for when the whole panel is painted.
#[derive(Clone, Debug, Default)]
pub struct Own {
    /// This engine's ("0.7.0"), or nothing.
    pub version: String,
    /// The graphics preset the player has, as the menu names it.
    pub preset: Option<String>,
    /// How many pictures are generated follows the game.
    pub dynamic: bool,
    /// Milliseconds of the processor a frame takes on the thread that ends it.
    pub prep_ms: Option<f32>,
}

static ASKED: OnceLock<fn() -> Own> = OnceLock::new();

/// Who knows [`Own`].
pub fn asks(whom: fn() -> Own) {
    let _ = ASKED.set(whom);
}

/// `FAVELA_F9=0`: the panel this one took the place of, for a comparison.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::optimization("FAVELA_F9"))
}

impl<'a> Says<'a> {
    pub(crate) fn now(snap: &'a PerfSnapshot) -> Says<'a> {
        let full = snap.mode == HudMode::Full;
        let (slots, stutters) = if full {
            let f = FRAMES.lock().unwrap_or_else(PoisonError::into_inner);
            let of = match snap.graph {
                perf::Graph::Off => Vec::new(),
                perf::Graph::Span => slots(f.times.iter().copied(), f.clock),
                perf::Graph::Frames => last_frames(&f.times),
            };
            (of, f.times.iter().filter(|&&ms| ms > STUTTER_MS).count())
        } else {
            (Vec::new(), 0)
        };
        Says {
            snap,
            graph: snap.graph,
            slots,
            stutters,
            limit: advisor::panel_diagnosis().filter(|_| full),
            own: ASKED.get().filter(|_| full).map_or_else(Own::default, |ask| ask()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    /// The rate on the screen, large; the title's own after it, in green; the time of a frame at the right.
    Head { rate: String, own: Option<String>, time: Option<String> },
    Line { label: String, label_colour: Rgb, value: String, colour: Rgb },
    /// Bars from the left to the right edge, and lines across: parts of the height.
    Graph { bars: Vec<(f32, Rgb)>, marks: Vec<f32> },
    /// A part of a thin bar, and a mark on it.
    Meter { part: f32, mark: f32, colour: Rgb },
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Head { .. } => 2.0 * ROW,
            Row::Line { .. } => ROW,
            Row::Graph { .. } => 3.0 * ROW,
            Row::Meter { .. } => 7.0,
        }
    }
}

fn line(label: &str, value: impl Into<String>, colour: Rgb) -> Row {
    Row::Line { label: label.to_owned(), label_colour: DIM, value: value.into(), colour }
}

/// A dash for what is not known.
fn or_dash(label: &str, value: Option<String>, colour: Rgb) -> Row {
    match value {
        Some(value) => line(label, value, colour),
        None => line(label, "-", DIM),
    }
}

fn rate_and_time(ms: f32) -> String {
    let time = if ms < 99.95 { format!("{ms:.1}") } else { format!("{ms:.0}") };
    format!("{:>3.0} fps {time:>6} ms", 1000.0 / ms.max(0.001))
}

fn gb(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1u32 << 30)
}

/// The rate on the screen, if pictures are being generated now: while the generator stands aside the two rates are the same.
fn generated(snap: &PerfSnapshot) -> Option<f32> {
    let real = snap.fps.filter(|fps| *fps > 0.0)?;
    snap.fg_shown_fps.filter(|shown| shown.is_finite() && *shown > real * 1.1)
}

fn head(snap: &PerfSnapshot) -> Row {
    let Some(fps) = snap.fps else { return Row::Head { rate: "-".into(), own: None, time: None } };
    let (rate, own) = match generated(snap) {
        Some(shown) => (format!("{shown:.0}"), Some(format!("({fps:.0})"))),
        None => (format!("{fps:.0}"), None),
    };
    let time = snap.frame_ms.filter(|_| snap.mode != HudMode::Mini).map(|ms| format!("{ms:.1} ms"));
    Row::Head { rate, own, time }
}

/// The upscaler and its mode, as the settings name them.
fn upscaler(snap: &PerfSnapshot) -> String {
    const MODES: [(f32, &str, &str); 7] = [
        (0.85, "f9.mode.high_quality", "High Quality"),
        (0.77, "f9.mode.ultra_quality", "Ultra Quality"),
        (0.72, "f9.mode.fine_quality", "Fine Quality"),
        (2.0 / 3.0, "f9.mode.quality", "Quality"),
        (0.58, "f9.mode.balanced", "Balanced"),
        (0.5, "f9.mode.performance", "Performance"),
        (1.0 / 3.0, "f9.mode.ultra_performance", "Ultra Perf."),
    ];
    let scale = match (snap.render_size, snap.output_size) {
        (Some(render), Some(output)) if output.0 > 0 => Some(render.0 as f32 / output.0 as f32),
        _ => None,
    };
    let part = |name: &str| scale.map_or_else(|| name.to_owned(), |s| format!("{name} {:.0}%", s * 100.0));
    // (With its version: "FSR 4.1".)
    let Some(name) = snap.upscaler.as_deref() else { return part(tr("f9.own_taa", "the game's TAA")) };
    match scale {
        Some(s) if s >= 0.999 => if name == "DLSS" { "DLAA".into() } else { format!("{name} Native AA") },
        Some(s) => match MODES.iter().find(|(mode, ..)| (mode - s).abs() < 0.005) {
            Some((_, key, english)) => format!("{name} {}", tr(key, english)),
            None => part(name),
        },
        None => name.to_owned(),
    }
}

fn graph(of: perf::Graph, slots: &[f32]) -> Vec<Row> {
    let label = match of {
        perf::Graph::Off => return Vec::new(),
        perf::Graph::Span => tr("f9.graph", "12 s, longest"),
        perf::Graph::Frames => tr("favela.value.frames", "last frames"),
    };
    let mut sorted: Vec<f32> = slots.iter().copied().filter(|&ms| ms > 0.0).collect();
    sorted.sort_by(f32::total_cmp);
    let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
    let longest = sorted.last().copied().unwrap_or(0.0);
    // (A hitch is cut off at three times the usual frame, or it would flatten the rest: its length is in the line below.)
    let top = longest.min(3.0 * median).max(1000.0 / 30.0);
    let high = |ms: f32| (ms / top).clamp(0.0, 1.0);
    let colour = |ms: f32| if ms > 3.0 * median { ALERT } else if ms > 1.5 * median { LONG } else { BAR };
    let bars = slots.iter().map(|&ms| (high(ms), colour(ms))).collect();
    let marks = [1000.0 / 60.0, 1000.0 / 30.0].into_iter().filter(|&ms| ms <= top).map(high).collect();
    let said = if longest > 0.0 { format!("{longest:.1} ms") } else { "-".to_owned() };
    vec![Row::Graph { bars, marks }, line(label, said, if longest > 3.0 * median { ALERT } else { DIM })]
}

fn limit(of: Option<&Diagnosis>) -> (String, Rgb) {
    match of {
        Some(Diagnosis::GpuBound { .. }) => ("GPU".into(), AMBER),
        Some(Diagnosis::CpuBound { .. }) => ("CPU".into(), AMBER),
        Some(Diagnosis::VramFull { .. }) => ("VRAM".into(), ALERT),
        Some(Diagnosis::LowMemory { .. }) => ("RAM".into(), ALERT),
        Some(Diagnosis::CompilingShaders { .. }) => (tr("f9.shaders", "shaders").into(), LONG),
        Some(Diagnosis::FrameCap { .. }) => (tr("f9.limit.cap", "FPS cap").into(), VALUE),
        Some(Diagnosis::IdleSaver { .. }) => (tr("f9.limit.idle", "idle saver").into(), VALUE),
        Some(Diagnosis::Fine { .. }) => (tr("f9.limit.none", "none").into(), VALUE),
        Some(Diagnosis::Measuring) | None => ("-".into(), DIM),
    }
}

fn memory(rows: &mut Vec<Row>, vram: Option<&VramInfo>) {
    let Some(v) = vram else { return rows.push(or_dash("VRAM", None, VALUE)) };
    let over = |used: u64, room: u64| if used > room { LONG } else { VALUE };
    let target = v.target_bytes.unwrap_or(v.budget_bytes);
    rows.push(line("VRAM", format!("{:.1} / {:.1} / {:.1} GB", gb(v.used_bytes), gb(target), gb(v.budget_bytes)), over(v.used_bytes, v.budget_bytes)));
    let scale = v.used_bytes.max(v.budget_bytes).max(1) as f64;
    let of = |bytes: u64| (bytes as f64 / scale) as f32;
    let colour = if v.used_bytes > v.budget_bytes { ALERT } else { AMBER };
    rows.push(Row::Meter { part: of(v.used_bytes), mark: of(v.budget_bytes), colour });
    if v.shared_used_bytes >= 1 << 29 {
        let said = format!("{:.1} / {:.1} GB", gb(v.shared_used_bytes), gb(v.shared_budget_bytes));
        rows.push(line(tr("f9.shared", "shared"), said, over(v.shared_used_bytes, v.shared_budget_bytes)));
    }
}

/// The processor's share, and the milliseconds of a frame where they are known; either alone.
fn processor(share: Option<String>, ms: Option<f32>) -> Option<String> {
    let ms = ms.filter(|ms| ms.is_finite() && *ms >= 0.0).map(|ms| format!("{ms:.1} ms"));
    match (share, ms) {
        (Some(share), Some(ms)) => Some(format!("{share}  {ms}")),
        (share, ms) => share.or(ms),
    }
}

fn rows(says: &Says) -> Vec<Row> {
    let snap = says.snap;
    let share = |v: Option<f32>| v.filter(|v| v.is_finite()).map(|v| format!("{v:.0}%"));
    let low = |ms: Option<f32>| ms.map(rate_and_time);
    let (low_1, gpu, cpu) = (
        or_dash(tr("f9.low_1", "1% low"), low(snap.low_1pct_ms), VALUE),
        or_dash("GPU", share(snap.gpu_busy_pct), VALUE),
        or_dash("CPU", processor(share(snap.cpu_game_pct), says.own.prep_ms), VALUE),
    );
    match snap.mode {
        HudMode::Mini => return vec![head(snap)],
        HudMode::Simple => return vec![head(snap), low_1, gpu, cpu],
        HudMode::Full => {}
    }
    let (on, off) = (tr("f9.on", "on"), tr("f9.off", "off"));
    let mut rows = vec![Row::Line { label: "FAVELA".into(), label_colour: AMBER, value: says.own.version.clone(), colour: DIM }, head(snap)];
    if let Some(preset) = &says.own.preset {
        rows.push(line(tr("f9.preset", "Preset"), preset, TEXT));
    }
    rows.push(if snap.rt_active { line("Ray tracing", "RT Cores", VALUE) } else { line("Ray tracing", off, DIM) });
    let generation = tr("f9.generation", "Generation");
    rows.push(match (&snap.fg_backend, generated(snap)) {
        (Some(by), Some(_)) => {
            let times = format!("{:.0}x  {by}", snap.fg_multiplier.unwrap_or(2.0).round().max(2.0));
            line(generation, if says.own.dynamic { tr("f9.generation.dynamic", "dynamic, {0}").replace("{0}", &times) } else { times }, VALUE)
        }
        (Some(_), None) => line(generation, tr("f9.generation.waits", "on, idle now"), LONG),
        (None, _) => line(generation, off, DIM),
    });
    let by = |s: (u32, u32)| format!("{}x{}", s.0, s.1);
    rows.push(or_dash(tr("f9.picture", "Picture"), snap.output_size.map(|out| snap.render_size.map_or_else(|| by(out), |r| format!("{} \u{2192} {}", by(r), by(out)))), TEXT));
    rows.push(line("Upscaler", upscaler(snap), TEXT));
    rows.push(match (snap.upscaler.as_deref(), snap.ray_reconstruction) {
        (Some("DLSS"), true) => line("Ray Reconstruction", on, VALUE),
        (Some("DLSS"), false) => line("Ray Reconstruction", off, DIM),
        _ => or_dash("Ray Reconstruction", None, DIM),
    });
    rows.extend(graph(says.graph, &says.slots));
    rows.push(low_1);
    rows.push(or_dash(tr("f9.low_01", "0.1% low"), low(snap.low_01pct_ms), VALUE));
    rows.push(or_dash(tr("f9.longest", "longest"), low(snap.longest_ms), DIM));
    rows.push(line(tr("f9.stutters", "stutters, 12 s"), says.stutters.to_string(), if says.stutters > 0 { ALERT } else { VALUE }));
    let (limit, colour) = limit(says.limit.as_ref());
    rows.push(line(tr("f9.limit", "Limit"), limit, colour));
    rows.push(cpu);
    rows.push(gpu);
    rows.push(or_dash("RAM", snap.ram_used_gb.map(|gb| format!("{gb:.1} GB")), VALUE));
    memory(&mut rows, snap.vram.as_ref());
    let left = snap.pipelines_making + snap.pipelines_queued;
    let shaders = tr("f9.shaders", "shaders");
    rows.push(if left > 0 { line(shaders, tr("f9.shaders.left", "{0} left").replace("{0}", &left.to_string()), LONG) } else { line(shaders, tr("f9.shaders.ready", "ready"), VALUE) });
    rows
}

// ---- Letters -----------------------------------------------------------------------------------------------------------------------------

/// A letter as Windows draws it: its cell is `advance` wide and `pad` more on either side; the letter stands `ascent` under the cell's top.
struct Glyph {
    advance: i32,
    ascent: i32,
    pad: i32,
    size: [i32; 2],
    alpha: Vec<u8>,
}

/// Manrope is there for this process.
static OURS: AtomicBool = AtomicBool::new(false);

/// The kit's letters were given to Windows for this process: the panel has them from now on. (Else it has Windows' own.)
pub fn has_type() {
    OURS.store(true, Relaxed);
}

fn glyph(c: char, px: i32, weight: i32) -> Option<Arc<Glyph>> {
    if px < 4 || c.len_utf16() != 1 {
        return None;
    }
    type Key = (char, i32, i32, bool);
    static KEPT: Mutex<Option<HashMap<Key, Option<Arc<Glyph>>>>> = Mutex::new(None);
    let key = (c, px, weight, OURS.load(Relaxed));
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = kept.get_or_insert_default();
    if let Some(there) = kept.get(&key) {
        return there.clone();
    }
    if kept.len() > 4096 {
        kept.clear();
    }
    let face = if u32::from(c) >= 0x2E80 { "Microsoft YaHei UI" } else if key.3 { "Manrope" } else { "Segoe UI" };
    let made = draw(c, px, weight, face).map(Arc::new);
    kept.insert(key, made.clone());
    made
}

fn draw(c: char, px: i32, weight: i32, face: &str) -> Option<Glyph> {
    use windows_sys::Win32::Foundation::SIZE;
    use windows_sys::Win32::Graphics::Gdi::*;
    let face: Vec<u16> = face.encode_utf16().chain([0]).collect();
    let unit = [c as u16];
    // SAFETY: a device context, a font and a picture of our own, all given back before the end; the picture's bits are read while it is there.
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let font = CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, u32::from(ANTIALIASED_QUALITY), 0, face.as_ptr());
        let mut out = None;
        if !font.is_null() {
            let font_before = SelectObject(dc, font);
            let (mut extent, mut metrics) = (SIZE { cx: 0, cy: 0 }, std::mem::zeroed::<TEXTMETRICW>());
            GetTextExtentPoint32W(dc, unit.as_ptr(), 1, &mut extent);
            GetTextMetricsW(dc, &mut metrics);
            let pad = px / 4 + 1;
            let size = [(extent.cx + 2 * pad).max(1), metrics.tmHeight.max(1)];
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (size[0], -size[1]);
            (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
            let mut bits: *mut c_void = std::ptr::null_mut();
            let picture = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if !picture.is_null() && !bits.is_null() {
                let picture_before = SelectObject(dc, picture);
                let all = (size[0] * size[1]) as usize;
                std::ptr::write_bytes(bits.cast::<u32>(), 0, all);
                SetBkMode(dc, TRANSPARENT as _);
                SetTextColor(dc, 0x00FF_FFFF);
                TextOutW(dc, pad, 0, unit.as_ptr(), 1);
                GdiFlush();
                let cover = |p: &u32| (((p >> 16 & 0xFF) + 2 * (p >> 8 & 0xFF) + (p & 0xFF)) / 4) as u8;
                let alpha = std::slice::from_raw_parts(bits.cast::<u32>(), all).iter().map(cover).collect();
                out = Some(Glyph { advance: extent.cx, ascent: metrics.tmAscent, pad, size, alpha });
                SelectObject(dc, picture_before);
            }
            if !picture.is_null() {
                DeleteObject(picture);
            }
            SelectObject(dc, font_before);
            DeleteObject(font);
        }
        DeleteDC(dc);
        out
    }
}

/// A text laid out: each letter and where it begins, and the width. The digits are all as wide as the nought, and so are the spaces that stand for a
/// missing one, so that the figures keep their places as they change.
struct Run {
    letters: Vec<(i32, Arc<Glyph>)>,
    width: i32,
}

fn run(text: &str, px: i32, weight: i32) -> Run {
    let nought = glyph('0', px, weight).map_or(px / 2, |g| g.advance);
    let chars: Vec<char> = text.chars().collect();
    let mut out = Run { letters: Vec::with_capacity(chars.len()), width: 0 };
    for (i, &c) in chars.iter().enumerate() {
        let Some(g) = glyph(c, px, weight) else { continue };
        let space = |at: Option<&char>| at == Some(&' ');
        let missing = c == ' ' && (i == 0 || space(chars.get(i + 1)) || space(chars.get(i - 1)));
        let cell = if c.is_ascii_digit() || missing { nought } else { g.advance };
        let nudge = if c.is_ascii_digit() { (cell - g.advance) / 2 } else { 0 };
        out.letters.push((out.width + nudge, g));
        out.width += cell;
    }
    out
}

// ---- The picture -------------------------------------------------------------------------------------------------------------------------

/// Pixels with how much each is covered; the colours have that multiplied in.
struct Sheet {
    size: [i32; 2],
    pixels: Vec<[f32; 4]>,
}

impl Sheet {
    fn new(size: [i32; 2]) -> Sheet {
        Sheet { size, pixels: vec![[0.0; 4]; (size[0] * size[1]) as usize] }
    }

    fn lay(&mut self, x: i32, y: i32, colour: Rgb, cover: f32) {
        if cover <= 0.0 || x < 0 || y < 0 || x >= self.size[0] || y >= self.size[1] {
            return;
        }
        let p = &mut self.pixels[(y * self.size[0] + x) as usize];
        for (n, c) in p.iter_mut().enumerate() {
            let over = if n < 3 { f32::from(colour[n]) } else { 1.0 };
            *c = over * cover + *c * (1.0 - cover);
        }
    }

    fn fill(&mut self, [x0, y0]: [i32; 2], [x1, y1]: [i32; 2], colour: Rgb) {
        for y in y0..y1 {
            for x in x0..x1 {
                self.lay(x, y, colour, 1.0);
            }
        }
    }

    fn text(&mut self, run: &Run, x: i32, baseline: i32, colour: Rgb) {
        for (at, g) in &run.letters {
            let (left, top) = (x + at - g.pad, baseline - g.ascent);
            for (i, &alpha) in g.alpha.iter().enumerate().filter(|(_, alpha)| **alpha > 0) {
                let i = i as i32;
                self.lay(left + i % g.size[0], top + i / g.size[0], colour, f32::from(alpha) / 255.0);
            }
        }
    }
}

/// The distance of the middle of a pixel from the edge of a rounded plate (negative inside).
fn from_edge(x: i32, y: i32, [w, h]: [i32; 2], radius: f32) -> f32 {
    let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
    let r = radius.min(hw).min(hh);
    let (qx, qy) = ((x as f32 + 0.5 - hw).abs() - (hw - r), (y as f32 + 0.5 - hh).abs() - (hh - r));
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// The panel painted at `scale`: its size, and its pixels as red, green, blue and cover, the cover multiplied in. `opacity`: of its ground.
pub(crate) fn paint(says: &Says, scale: f32, opacity: f32) -> ([u32; 2], Vec<[u8; 4]>) {
    let rows = rows(says);
    let bare = says.snap.mode == HudMode::Mini;
    let px = |v: f32| (v * scale).round() as i32;
    let one = px(1.0).max(1);
    // (Dim words would be lost over a light sky where the ground is thin.)
    let seen = |colour: Rgb| if colour == DIM && (bare || opacity < 0.95) { TEXT } else { colour };
    let em = (EM * scale).round() as i32;
    let big = (2.0 * EM * scale).round() as i32;
    let label = |text: &str| run(text, em, LABEL_WEIGHT);
    let value = |text: &str| run(text, em, VALUE_WEIGHT);

    let heads = |rate: &str, own: Option<&str>| {
        let gap = px(10.0);
        let rate = run(rate, big, HEAD_WEIGHT);
        let own = own.map(value);
        let fps = label("fps");
        let width = rate.width + own.as_ref().map_or(0, |own| gap + own.width) + gap + fps.width;
        (rate, own, fps, gap, width)
    };
    let wide = rows.iter().map(|row| match row {
        Row::Line { label: l, value: v, .. } => label(l).width + px(BETWEEN) + value(v).width,
        Row::Head { rate, own, .. } if bare => heads(rate, own.as_deref()).4,
        _ => 0,
    });
    let inner = wide.max().unwrap_or(0).max(if bare { 1 } else { px(WIDE) });
    let (left, right) = (px(MARGIN), px(MARGIN) + inner);
    let height = 2.0 * MARGIN + rows.iter().map(Row::height).sum::<f32>();
    let size = [right + px(MARGIN), px(height)];
    let mut sheet = Sheet::new(size);
    let mut y = MARGIN;
    for row in &rows {
        let (y0, y1) = (px(y), px(y + row.height()));
        // The capitals stand in the middle of the row.
        let baseline = |em: f32| (y0 as f32 + ((y1 - y0) as f32 + 0.72 * em * scale) / 2.0).round() as i32;
        match row {
            Row::Head { rate, own, time } => {
                let base = baseline(2.0 * EM);
                let (rate, green, fps, gap, _) = heads(rate, own.as_deref());
                sheet.text(&rate, left, base, HEADING);
                let mut x = left + rate.width + gap;
                if let Some(green) = green {
                    sheet.text(&green, x, base, OWN_RATE);
                    x += green.width + gap;
                }
                sheet.text(&fps, x, base, seen(DIM));
                if let Some(time) = time {
                    let time = value(time);
                    sheet.text(&time, right - time.width, base, VALUE);
                }
            }
            Row::Line { label: l, label_colour, value: v, colour } => {
                let (base, v) = (baseline(EM), value(v));
                sheet.text(&label(l), left, base, seen(*label_colour));
                sheet.text(&v, right - v.width, base, seen(*colour));
            }
            Row::Graph { bars, marks } => {
                let (top, base) = (y0 + one, px(y + row.height() - 2.0));
                let high = |part: f32| base - (part * (base - top) as f32).round() as i32;
                let along = |i: usize| left + (i as i32 * (right - left)) / bars.len().max(1) as i32;
                sheet.fill([left, base], [right, base + one], RULE);
                for (i, &(part, colour)) in bars.iter().enumerate().filter(|(_, bar)| bar.0 > 0.0) {
                    sheet.fill([along(i), high(part).min(base - one)], [along(i + 1), base], colour);
                }
                for &mark in marks {
                    sheet.fill([left, high(mark)], [right, high(mark) + one], GRAPH_MARK);
                }
            }
            Row::Meter { part, mark, colour } => {
                let (top, bottom) = (px(y + 1.0), px(y + 5.0).max(px(y + 1.0) + 1));
                let along = |part: f32| left + (part.clamp(0.0, 1.0) * (right - left) as f32).round() as i32;
                sheet.fill([left, top], [right, bottom], RULE);
                sheet.fill([left, top], [along(*part), bottom], *colour);
                let x = along(*mark).min(right - one);
                sheet.fill([x, y0], [x + one, y1], MARK);
            }
        }
        y += row.height();
    }
    let texels = if bare { outlined(&sheet, scale) } else { plated(sheet, scale, opacity) };
    (size.map(|v| v as u32), texels)
}

fn texel(p: [f32; 4]) -> [u8; 4] {
    let alpha = (p[3].clamp(0.0, 1.0) * 255.0).round() as u8;
    [0, 1, 2].map(|n| (p[n].round().max(0.0) as u8).min(alpha)).into_iter().chain([alpha]).collect::<Vec<u8>>().try_into().unwrap_or_default()
}

/// On the plate: its ground as opaque as asked, its edge and all that stands on it whole.
fn plated(mut sheet: Sheet, scale: f32, opacity: f32) -> Vec<[u8; 4]> {
    let size = sheet.size;
    let (radius, edge) = ((RADIUS * scale).round(), scale.round().max(1.0));
    for y in 0..size[1] {
        for x in 0..size[0] {
            let far = from_edge(x, y, size, radius);
            let ring = (0.5 - far).clamp(0.0, 1.0) * (far + edge + 0.5).clamp(0.0, 1.0);
            sheet.lay(x, y, EDGE, ring);
            let p = &mut sheet.pixels[(y * size[0] + x) as usize];
            let under = opacity.clamp(0.0, 1.0) * (0.5 - far).clamp(0.0, 1.0) * (1.0 - p[3]);
            for (n, c) in p.iter_mut().enumerate() {
                *c += under * if n < 3 { f32::from(PLATE[n]) } else { 1.0 };
            }
        }
    }
    sheet.pixels.into_iter().map(texel).collect()
}

/// On nothing: a dark line around the letters, so that they read over a light sky as over a dark street.
fn outlined(sheet: &Sheet, scale: f32) -> Vec<[u8; 4]> {
    const DARK: f32 = 0.85;
    let radius = (scale * 1.5).round().clamp(1.0, 3.0) as i32;
    let [w, h] = sheet.size;
    let cover = |x: i32, y: i32| if x < 0 || y < 0 || x >= w || y >= h { 0.0 } else { sheet.pixels[(y * w + x) as usize][3] };
    let pen: Vec<[i32; 2]> = (-radius..=radius).flat_map(|dy| (-radius..=radius).map(move |dx| [dx, dy])).filter(|[dx, dy]| dx * dx + dy * dy <= radius * radius + radius).collect();
    let mut out = Vec::with_capacity(sheet.pixels.len());
    for y in 0..h {
        for x in 0..w {
            let mut p = sheet.pixels[(y * w + x) as usize];
            let near = pen.iter().map(|[dx, dy]| cover(x + dx, y + dy)).fold(0.0f32, f32::max);
            p[3] += DARK * near * (1.0 - p[3]);
            out.push(texel(p));
        }
    }
    out
}

/// The panel for a picture of this size: at the scale asked for, or as much smaller as it takes to fit. None: there is no room for it.
pub(crate) fn fitted(says: &Says, scale: f32, [width, height]: [u32; 2], opacity: f32) -> Option<([u32; 2], Vec<[u8; 4]>, u32)> {
    let mut scale = scale;
    while scale >= 0.375 {
        let (size, texels) = paint(says, scale, opacity);
        let inset = (INSET * scale).round() as u32;
        if size[0] + 2 * inset <= width && size[1] + 2 * inset <= height {
            return Some((size, texels, inset));
        }
        // (At once near what fits, then by sixteenths.)
        let part = (width as f32 / (size[0] + 2 * inset) as f32).min(height as f32 / (size[1] + 2 * inset) as f32);
        scale = ((scale * part * 16.0).floor() / 16.0).min(scale - 1.0 / 16.0);
    }
    None
}

/// A panel with every row in it, painted, and its words: for a test.
#[doc(hidden)]
pub fn example(mode: u32, scale: f32) -> ([u32; 2], Vec<[u8; 4]>, Vec<String>) {
    let snap = PerfSnapshot {
        mode: [HudMode::Mini, HudMode::Simple, HudMode::Full][mode.min(2) as usize],
        fps: Some(36.2),
        frame_ms: Some(27.6),
        fg_shown_fps: Some(108.7),
        fg_backend: Some("DLSS".into()),
        fg_multiplier: Some(3.0),
        low_1pct_ms: Some(42.6),
        low_01pct_ms: Some(96.0),
        longest_ms: Some(137.0),
        render_size: Some((2224, 1248)),
        output_size: Some((3840, 2160)),
        upscaler: Some("DLSS".into()),
        ray_reconstruction: true,
        rt_active: true,
        gpu_busy_pct: Some(93.0),
        cpu_game_pct: Some(31.0),
        ram_used_gb: Some(11.3),
        vram: Some(VramInfo::from_live(15 << 30, Some(21 << 30), 22 << 30, 6 << 28, 46 << 30, Vec::new(), 0, 0)),
        ..PerfSnapshot::default()
    };
    let times: Vec<f32> = (0..440).map(|i| 25.0 + ((i * 7919) % 13) as f32 * 0.5 + if i % 47 == 30 { 19.0 } else { 0.0 } + if i == 300 { 110.0 } else { 0.0 }).collect();
    let clock = times.iter().map(|&ms| f64::from(ms)).sum();
    let says = Says {
        snap: &snap,
        graph: perf::Graph::Span,
        slots: slots(times.iter().copied(), clock),
        stutters: 1,
        limit: Some(Diagnosis::FrameCap { cap: 60 }),
        own: Own { version: "0.7.0".into(), preset: Some("Ultra".into()), dynamic: true, prep_ms: Some(8.44) },
    };
    let words = rows(&says)
        .into_iter()
        .flat_map(|row| match row {
            Row::Line { label, value, .. } => vec![label, value],
            Row::Head { rate, own, time } => [Some(rate), own, time].into_iter().flatten().collect(),
            _ => Vec::new(),
        })
        .collect();
    let (size, texels) = paint(&says, scale, 1.0);
    (size, texels, words)
}

/// For a test: the longest frame of each slot.
#[doc(hidden)]
pub fn example_slots(times: &[f32]) -> Vec<f32> {
    slots(times.iter().copied(), times.iter().map(|&ms| f64::from(ms)).sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_processors_row_says_what_is_known() {
        let share = || Some("31%".to_owned());
        assert_eq!(processor(share(), Some(8.44)).as_deref(), Some("31%  8.4 ms"));
        assert_eq!(processor(share(), None).as_deref(), Some("31%"));
        assert_eq!(processor(None, Some(8.44)).as_deref(), Some("8.4 ms"));
        assert_eq!((processor(None, None), processor(None, Some(f32::NAN))), (None, None));
    }

    #[test]
    fn the_graph_is_the_one_the_player_chose() {
        let times: VecDeque<f32> = (0..300).map(|n| n as f32).collect();
        let last = last_frames(&times);
        assert_eq!((last.len(), last[0], last[SLOTS - 1]), (SLOTS, 180.0, 299.0));
        assert!(graph(perf::Graph::Off, &last).is_empty());
        for (of, named) in [(perf::Graph::Span, "12 s, longest"), (perf::Graph::Frames, "last frames")] {
            let rows = graph(of, &last);
            let [Row::Graph { bars, .. }, Row::Line { label, .. }] = rows.as_slice() else { panic!() };
            assert_eq!((bars.len(), label.as_str()), (SLOTS, named));
        }
    }
}
