//! FAVELA (20/12/2026): what the player's benchmark (`larp_hle::bench`,
//! `LARP_BENCH_PRODUTO=1`) shows over the game: its panel while it runs
//! ([`Live`]: the scene, the time measured, the processor, the card, the
//! memory and the real frame rate) and its last screen ([`Final`]).
//!
//! The picture costs the frame a copy and nothing else, the same one every
//! frame: the benchmark's own thread draws it with the system's text, lays it
//! out for the swap chain's format in an upload buffer of its own and leaves
//! it here ([`show_live`], once a second); the present copies that buffer
//! into the back buffer (`crate::overlay`). Its size and place never change
//! for an output, so it costs every PC and every scene the same.
//! `LARP_BENCH_PAINEL=0` leaves the panel out, to measure that cost.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::Win32::Graphics::Gdi::*;
use windows::core::PCWSTR;

use crate::overlay::{Picture, encode, texel};

/// The panel's version, in the result: another look may cost something else.
pub const VERSION: u32 = 1;

const GROUND: [u8; 3] = [0x12, 0x13, 0x16];
const TILE: [u8; 3] = [0x1d, 0x1f, 0x24];
const EDGE: [u8; 3] = [0x3a, 0x3d, 0x46];
const TRACK: [u8; 3] = [0x33, 0x36, 0x3e];
const TEXT: [u8; 3] = [0xff, 0xf2, 0xe9];
const SOFT: [u8; 3] = [0xc9, 0xc4, 0xc6];
const DIM: [u8; 3] = [0x97, 0x98, 0xa3];
const AMBER: [u8; 3] = [0xf3, 0xa5, 0x6c];
const ROSE: [u8; 3] = [0xd6, 0x73, 0x7c];
const GOOD: [u8; 3] = [0x8f, 0xd0, 0x9f];

/// What the benchmark is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Opening,
    Preparing,
    Measuring,
    /// The window is not in front: the scene waits for it.
    Focus,
    Cancelling,
    Ending,
}

/// The panel's content.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub step: Step,
    /// The scene's name, its number and how many there are.
    pub name: String,
    pub scene: usize,
    pub scenes: usize,
    /// The scene is measured a second time.
    pub again: bool,
    pub measured_s: f64,
    pub total_s: f64,
    /// Where each scene but the last ends, in seconds measured.
    pub marks: Vec<f64>,
    /// About how much longer, preparations included.
    pub left_s: Option<f64>,
    pub cpu: Option<f32>,
    pub card: Option<f32>,
    pub memory: Option<u64>,
    /// The process's use of the card's memory, and the card's whole.
    pub video: Option<(u64, u64)>,
    pub fps: Option<f64>,
    /// Seconds really gone by since the run began (the wall clock, always moving).
    pub elapsed_s: f64,
    /// FAVELA (26/12): the picture in words: output, upscaler and render size ([`crate::overlay::perf::image_now`]).
    pub image: Option<String>,
    /// Frame generation, in words, if it is on.
    pub generation: Option<String>,
}

/// A frame time in milliseconds from the rate it was averaged to (none: no rate yet).
pub fn frame_ms(fps: f64) -> Option<f64> {
    (fps.is_finite() && fps > 0.0).then(|| 1000.0 / fps)
}

/// A scene's line on the last screen: its name and its real rate (none: it does not count).
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub name: String,
    pub fps: Option<f64>,
    pub low: Option<f64>,
}

/// The last screen's content, its numbers already words.
#[derive(Debug, Clone, PartialEq)]
pub struct Final {
    /// Every scene counts.
    pub whole: bool,
    pub title: String,
    pub about: String,
    /// The large figures and the small ones: what, how much.
    pub large: Vec<(String, String)>,
    pub small: Vec<(String, String)>,
    pub scenes: Vec<Line>,
    /// The picture's settings, then what the reader must know.
    pub notes: Vec<String>,
    pub foot: String,
}

/// `pt` in Portuguese, else `en`.
pub fn said<'a>(pt: &'a str, en: &'a str) -> &'a str {
    if larp_core::i18n::language().starts_with("pt") { pt } else { en }
}

/// `v` with `places` decimals, with the language's mark.
pub fn number(v: f64, places: usize) -> String {
    let t = format!("{v:.places$}");
    if larp_core::i18n::language().starts_with("pt") { t.replace('.', ",") } else { t }
}

fn clock(s: f64) -> String {
    let s = s.max(0.0).floor() as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

pub fn gigabytes(bytes: u64) -> String {
    number(bytes as f64 / f64::from(1 << 30), 1)
}

/// `LARP_BENCH_PAINEL=0`: no panel while it runs.
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_BENCH_PAINEL").is_ok_and(|v| v.trim() == "0"))
}

/// A picture laid out for an output, waiting to be copied.
struct Ready {
    output: (u32, u32, i32),
    buffer: ID3D12Resource,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    at: [u32; 2],
}

static READY: Mutex<Option<Ready>> = Mutex::new(None);
static SHOWN: AtomicBool = AtomicBool::new(false);

/// Whether a picture of ours is to be copied over the frame: one load.
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// The picture laid out for `output` (width, height, format), if it is the one there is.
pub(crate) fn ready(output: (u32, u32, i32)) -> Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT, [u32; 2])> {
    if !shown() {
        return None;
    }
    let ready = READY.lock().unwrap_or_else(|e| e.into_inner());
    let r = ready.as_ref().filter(|r| r.output == output)?;
    Some((r.buffer.clone(), r.footprint, r.at))
}

/// Takes the picture away.
pub fn hide() {
    SHOWN.store(false, Ordering::Release);
    *READY.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The panel from the next frame on (nothing with `LARP_BENCH_PAINEL=0`, or before the first frame).
pub fn show_live(live: &Live) {
    if wanted() {
        put(|output| draw_live(live, output), Where::Top);
    }
}

/// The last screen from the next frame on; whether it could be drawn.
pub fn show_final(last: &Final) -> bool {
    put(|output| draw_final(last, output), Where::Middle)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Where {
    Top,
    Middle,
}

fn place(of: Where, output: (u32, u32), size: (u32, u32)) -> Option<[u32; 2]> {
    let x = output.0.checked_sub(size.0)? / 2;
    let room = output.1.checked_sub(size.1)?;
    Some([x, if of == Where::Top { (unit(output) * 18.0).round() as u32 } else { room / 2 }.min(room)])
}

/// Draws a picture and leaves it for the presents. On the caller's thread, never a title's.
fn put(draw: impl FnOnce((u32, u32)) -> Option<Picture>, of: Where) -> bool {
    let (output, format) = crate::splash::output_and_format();
    let Some(texel) = texel(DXGI_FORMAT(format)).filter(|_| output.0 != 0 && output.1 != 0) else { return false };
    let Some(host) = crate::host::host_if_made() else { return false };
    let Some(picture) = draw(output) else { return false };
    let Some(at) = place(of, output, (picture.width, picture.height)) else { return false };
    let pitch = (picture.width as u64 * texel.bytes() as u64).next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
    let Some((buffer, data)) = host.upload_buffer(crate::hostmem::Pool::Upload, pitch * u64::from(picture.height)) else { return false };
    // SAFETY: a new buffer, mapped, of `pitch` bytes a row for the picture's rows; nothing reads it yet.
    unsafe { encode(&picture, texel, data, pitch as usize) };
    let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
        Offset: 0,
        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
            Format: DXGI_FORMAT(format),
            Width: picture.width,
            Height: picture.height,
            Depth: 1,
            RowPitch: pitch as u32,
        },
    };
    *READY.lock().unwrap_or_else(|e| e.into_inner()) = Some(Ready { output: (output.0, output.1, format), buffer, footprint, at });
    SHOWN.store(true, Ordering::Release);
    true
}

/// The least pixels for one of the layout's, where the output has room: under it the small
/// letters are no longer easy to read.
const LEAST: f32 = 0.85;

/// Pixels for one of the layout's, which is made for 1920 by 1080.
fn unit(output: (u32, u32)) -> f32 {
    (output.1 as f32 / 1080.0).min(output.0 as f32 / 1920.0).clamp(LEAST, 6.0)
}

/// [`unit`], smaller where a picture of `size` (the layout's lengths) would not fit.
fn fitted(output: (u32, u32), size: (f32, f32)) -> f32 {
    unit(output).min(output.0 as f32 * 0.96 / size.0).min(output.1 as f32 * 0.96 / size.1)
}

/// A memory device over pixels of ours, and what is drawn on it, in the layout's lengths.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
    unit: f32,
    fonts: Vec<((u32, i32), HFONT)>,
    /// Texts that did not fit where they go.
    cut: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Middle,
}

fn colour([r, g, b]: [u8; 3]) -> COLORREF {
    COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16)
}

fn pack([r, g, b]: [u8; 3]) -> u32 {
    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}

impl Canvas {
    /// `width` by `height` of the layout's lengths, filled with the ground and its edge.
    fn new(width: f32, height: f32, unit: f32) -> Option<Canvas> {
        let (w, h) = ((width * unit).round() as i32, (height * unit).round() as i32);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: a description of plain values; the bitmap's pixels are ours while it lives.
        let (dc, bitmap, old) = unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bitmap.into());
            SetBkMode(dc, TRANSPARENT);
            (dc, bitmap, old)
        };
        let mut c = Canvas { dc, bitmap, old, bits: bits.cast(), width: w, height: h, unit, fonts: Vec::new(), cut: Vec::new() };
        c.pixels().fill(pack(EDGE));
        let line = (1.0 / unit).max(1.0);
        c.fill(line, line, width - line, height - line, GROUND);
        Some(c)
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the bitmap's pixels, its size, alive with it; GDI's work on them is done first.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize)
        }
    }

    fn fill(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: [u8; 3]) {
        let (unit, width, height) = (self.unit, self.width, self.height);
        let at = |v: f32, most: i32| ((v * unit).round() as i32).clamp(0, most) as usize;
        let (x0, x1, y0, y1) = (at(x0, width), at(x1, width), at(y0, height), at(y1, height));
        let px = self.pixels();
        for y in y0..y1 {
            px[y * width as usize..][x0..x1.max(x0)].fill(pack(c));
        }
    }

    /// A rectangle with round corners of radius `r`, going from `left`'s colour to `right`'s
    /// between `from` and `to`; its edges are smooth.
    fn round(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, (left, right, from, to): ([u8; 3], [u8; 3], f32, f32)) {
        let u = self.unit;
        let (x0, y0, x1, y1, from, to) = (x0 * u, y0 * u, x1 * u, y1 * u, from * u, to * u);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let r = (r * u).min((x1 - x0) * 0.5).min((y1 - y0) * 0.5);
        let (width, height) = (self.width, self.height);
        let px = self.pixels();
        for y in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(height) {
            for x in (x0.floor() as i32).max(0)..(x1.ceil() as i32).min(width) {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let dx = (x0 + r - fx).max(fx - (x1 - r)).max(0.0);
                let dy = (y0 + r - fy).max(fy - (y1 - r)).max(0.0);
                let cover = (r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                if cover > 0.0 {
                    let t = ((fx - from) / (to - from).max(1.0)).clamp(0.0, 1.0);
                    let i = (y * width + x) as usize;
                    let under = [px[i] >> 16, px[i] >> 8, px[i]].map(|v| (v & 0xff) as f32);
                    px[i] = pack(std::array::from_fn(|k| {
                        let over = f32::from(left[k]) + (f32::from(right[k]) - f32::from(left[k])) * t;
                        (under[k] + (over - under[k]) * cover).round().clamp(0.0, 255.0) as u8
                    }));
                }
            }
        }
    }

    fn font(&mut self, size: f32, weight: i32) -> HFONT {
        let height = (size * self.unit).round().max(7.0) as u32;
        if let Some((_, f)) = self.fonts.iter().find(|(k, _)| *k == (height, weight)) {
            return *f;
        }
        let face: Vec<u16> = "Segoe UI".encode_utf16().chain(Some(0)).collect();
        // SAFETY: a description of plain values and a name ending in a zero.
        let made = unsafe {
            CreateFontW(
                -(height as i32),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                PCWSTR(face.as_ptr()),
            )
        };
        self.fonts.push(((height, weight), made));
        made
    }

    /// How wide `s` is, in the layout's lengths.
    fn measure(&mut self, s: &str, size: f32, weight: i32) -> f32 {
        let font = self.font(size, weight);
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut room = windows::Win32::Foundation::SIZE::default();
        if !wide.is_empty() {
            // SAFETY: our device and font, a text of its length, our structure.
            unsafe {
                let old = SelectObject(self.dc, font.into());
                let _ = GetTextExtentPoint32W(self.dc, &wide, &mut room);
                SelectObject(self.dc, old);
            }
        }
        room.cx as f32 / self.unit
    }

    /// `s` in one line from `x0` to `x1`, its middle at `y`; what does not fit ends in dots.
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, s: &str, x0: f32, x1: f32, y: f32, size: f32, weight: i32, c: [u8; 3], side: Side) {
        if s.is_empty() {
            return;
        }
        if self.measure(s, size, weight) > x1 - x0 + 0.5 {
            self.cut.push(s.to_owned());
        }
        let font = self.font(size, weight);
        let at = |v: f32| (v * self.unit).round() as i32;
        let mut r = RECT { left: at(x0), top: at(y - size), right: at(x1), bottom: at(y + size) };
        let mut wide: Vec<u16> = s.encode_utf16().collect();
        let side = match side {
            Side::Left => DT_LEFT,
            Side::Right => DT_RIGHT,
            Side::Middle => DT_CENTER,
        };
        // SAFETY: our device and font, a text of its length.
        unsafe {
            let old = SelectObject(self.dc, font.into());
            SetTextColor(self.dc, colour(c));
            DrawTextW(self.dc, &mut wide, &mut r, side | DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER | DT_END_ELLIPSIS);
            SelectObject(self.dc, old);
        }
    }

    fn picture(&mut self) -> Picture {
        let pixels = self.pixels().iter().map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8]).collect();
        Picture { width: self.width as u32, height: self.height as u32, pixels }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: ours, made in `new` and `font`.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
            for (_, f) in &self.fonts {
                let _ = DeleteObject((*f).into());
            }
        }
    }
}

const LIVE: (f32, f32) = (1000.0, 192.0);

fn draw_live(live: &Live, output: (u32, u32)) -> Option<Picture> {
    Some(live_canvas(live, fitted(output, LIVE))?.picture())
}

fn live_canvas(live: &Live, unit: f32) -> Option<Canvas> {
    let (w, h) = LIVE;
    let mut c = Canvas::new(w, h, unit)?;
    let (l, r) = (24.0, w - 24.0);
    // What it is, the scene, what is being done.
    c.text("BENCHMARK", l, 170.0, 26.0, 17.0, 700, AMBER, Side::Left);
    let (doing, tint) = match live.step {
        Step::Opening => (said("Abrindo o mundo", "Opening the world"), SOFT),
        Step::Preparing => (said("Preparando a cena", "Preparing the scene"), SOFT),
        Step::Measuring => (said("Medindo", "Measuring"), GOOD),
        Step::Focus => (said("Volte para esta janela", "Come back to this window"), ROSE),
        Step::Cancelling => (said("Cancelando", "Cancelling"), ROSE),
        Step::Ending => (said("Terminando", "Finishing"), SOFT),
    };
    if live.scene > 0 && live.step != Step::Opening {
        let again = if live.again { said(" (2ª vez)", " (2nd try)") } else { "" };
        let scene = format!("{} {} {}  ·  {}{again}", live.scene, said("de", "of"), live.scenes, live.name);
        c.text(&scene, 178.0, 700.0, 26.0, 18.0, 600, TEXT, Side::Left);
    }
    c.text(doing, 706.0, r, 26.0, 18.0, 600, tint, Side::Right);
    // The time measured: the bar moves with it alone.
    let share = if live.total_s > 0.0 { (live.measured_s / live.total_s).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let (b0, b1, y0, y1) = (l, 820.0, 49.0, 59.0);
    c.round(b0, y0, b1, y1, 5.0, (TRACK, TRACK, b0, b1));
    if share > 0.0 {
        c.round(b0, y0, b0 + ((b1 - b0) * share).max(10.0), y1, 5.0, (AMBER, ROSE, b0, b1));
    }
    for mark in live.marks.iter().filter(|m| live.total_s > 0.0 && **m < live.total_s) {
        let x = b0 + (b1 - b0) * (mark / live.total_s) as f32;
        c.fill(x - 0.75, y0, x + 0.75, y1, GROUND);
    }
    // FAVELA (26/12): the time really gone by and the time it comes to, the left going down.
    let clocks = match live.left_s {
        Some(left) => format!("{} / {}", clock(live.elapsed_s), clock(live.elapsed_s + left)),
        None => clock(live.elapsed_s),
    };
    c.text(&clocks, 830.0, r, 54.0, 18.0, 600, TEXT, Side::Right);
    // What is in use.
    let percent = |v: Option<f32>| v.map_or("--".into(), |v| format!("{v:.0}%"));
    let cells = [
        (said("FPS REAIS", "REAL FPS"), live.fps.map_or("--".into(), |f| number(f, 1)), None),
        (said("PROCESSADOR", "CPU"), percent(live.cpu), live.cpu.map(|v| v / 100.0)),
        (said("PLACA DE VÍDEO", "GPU"), percent(live.card), live.card.map(|v| v / 100.0)),
        (said("MEMÓRIA RAM", "RAM"), live.memory.map_or("--".into(), |b| format!("{} GB", gigabytes(b))), None),
        (
            said("MEMÓRIA DE VÍDEO", "VIDEO MEMORY"),
            live.video.map_or("--".into(), |(u, t)| format!("{} / {} GB", gigabytes(u), gigabytes(t))),
            live.video.filter(|v| v.1 > 0).map(|(u, t)| u as f32 / t as f32),
        ),
    ];
    let (gap, n) = (10.0, cells.len() as f32);
    let cell = (r - l - gap * (n - 1.0)) / n;
    for (i, (what, value, part)) in cells.iter().enumerate() {
        let x = l + (cell + gap) * i as f32;
        c.round(x, 74.0, x + cell, 134.0, 6.0, (TILE, TILE, x, x + cell));
        c.text(what, x + 12.0, x + cell - 8.0, 88.0, 12.0, 600, DIM, Side::Left);
        c.text(value, x + 12.0, x + cell - 8.0, 109.0, 22.0, 700, TEXT, Side::Left);
        if i == 0
            && let Some(ms) = live.fps.and_then(frame_ms)
        {
            c.text(&format!("{} ms", number(ms, 1)), x + 78.0, x + cell - 8.0, 111.0, 15.0, 600, SOFT, Side::Right);
        }
        if let Some(part) = part {
            let (x0, x1) = (x + 12.0, x + cell - 12.0);
            c.round(x0, 126.0, x1, 129.0, 1.5, (TRACK, TRACK, x0, x1));
            c.round(x0, 126.0, x0 + (x1 - x0) * part.clamp(0.0, 1.0), 129.0, 1.5, (AMBER, AMBER, x0, x1));
        }
    }
    let foot = said(
        "Teclado, mouse e controle estão desligados até o fim.  Alt+F4 cancela.",
        "Keyboard, mouse and controller are off until the end.  Alt+F4 cancels.",
    );
    c.text(foot, l, 640.0, 151.0, 14.0, 400, SOFT, Side::Left);
    if let Some(left) = live.left_s {
        let left = clock((left / 5.0).ceil() * 5.0);
        let text = format!("{} {left}{}", said("Faltam cerca de", "About"), said("", " left"));
        c.text(&text, 650.0, r, 151.0, 14.0, 400, SOFT, Side::Right);
    }
    // FAVELA (26/12): the picture, and frame generation if it is on.
    if let Some(image) = &live.image {
        let label = said("IMAGEM", "IMAGE");
        let wide = c.measure(label, 12.0, 600);
        c.text(label, l, l + 90.0, 174.0, 12.0, 600, DIM, Side::Left);
        let x = l + wide + 10.0;
        let end = if live.generation.is_some() { 700.0 } else { r };
        c.text(image, x, end, 174.0, 14.0, 400, SOFT, Side::Left);
        if let Some(generation) = &live.generation {
            let tag = said("GERAÇÃO", "GENERATION");
            let wide = c.measure(tag, 12.0, 600);
            c.text(tag, 706.0, 706.0 + wide + 4.0, 174.0, 12.0, 600, DIM, Side::Left);
            c.text(generation, 706.0 + wide + 10.0, r, 174.0, 14.0, 400, SOFT, Side::Left);
        }
    }
    Some(c)
}

fn draw_final(last: &Final, output: (u32, u32)) -> Option<Picture> {
    Some(final_canvas(last, fitted(output, (FINAL_W, final_height(last))))?.picture())
}

/// The scenes in one column, or two when they are many; and the lines of a column.
fn final_rows(last: &Final) -> (usize, usize) {
    let columns = if last.scenes.len() > 8 { 2 } else { 1 };
    (columns, last.scenes.len().div_ceil(columns))
}

const FINAL_W: f32 = 1180.0;

fn final_height(last: &Final) -> f32 {
    let (_, rows) = final_rows(last);
    let small = last.small.len().div_ceil(5) as f32;
    100.0 + 116.0 + small * 64.0 + rows as f32 * 27.0 + 30.0 + last.notes.len() as f32 * 23.0 + 46.0
}

fn final_canvas(last: &Final, unit: f32) -> Option<Canvas> {
    let (w, h) = (FINAL_W, final_height(last));
    let mut c = Canvas::new(w, h, unit)?;
    let (l, r) = (36.0, w - 36.0);
    let line = (1.0 / unit).max(1.0);
    c.round(line, line, w - line, 6.0, 0.0, (AMBER, ROSE, 0.0, w));
    c.text("FAVELA  ·  BENCHMARK", l, 400.0, 32.0, 15.0, 700, AMBER, Side::Left);
    c.text(&last.about, 410.0, r, 32.0, 15.0, 400, SOFT, Side::Right);
    c.text(&last.title, l, r, 64.0, 28.0, 700, if last.whole { TEXT } else { ROSE }, Side::Left);
    let gap = 12.0;
    let mut y = 100.0;
    let n = last.large.len().max(1) as f32;
    let cell = (r - l - gap * (n - 1.0)) / n;
    for (i, (what, value)) in last.large.iter().enumerate() {
        let x = l + (cell + gap) * i as f32;
        c.round(x, y, x + cell, y + 104.0, 8.0, (TILE, TILE, x, x + cell));
        c.text(what, x + 16.0, x + cell - 10.0, y + 24.0, 14.0, 600, DIM, Side::Left);
        c.text(value, x + 16.0, x + cell - 10.0, y + 66.0, 42.0, 700, if i == 0 { AMBER } else { TEXT }, Side::Left);
    }
    y += 116.0;
    for row in last.small.chunks(5) {
        let cell = (r - l - gap * 4.0) / 5.0;
        for (i, (what, value)) in row.iter().enumerate() {
            let x = l + (cell + gap) * i as f32;
            c.round(x, y, x + cell, y + 54.0, 6.0, (TILE, TILE, x, x + cell));
            c.text(what, x + 12.0, x + cell - 8.0, y + 15.0, 12.0, 600, DIM, Side::Left);
            c.text(value, x + 12.0, x + cell - 8.0, y + 36.0, 19.0, 600, TEXT, Side::Left);
        }
        y += 64.0;
    }
    y += 8.0;
    let (columns, rows) = final_rows(last);
    let top = last.scenes.iter().filter_map(|s| s.fps).fold(0.0, f64::max);
    let wide = (r - l - 28.0 * (columns as f32 - 1.0)) / columns as f32;
    for (i, s) in last.scenes.iter().enumerate() {
        let x = l + (wide + 28.0) * (i / rows.max(1)) as f32;
        let y = y + (i % rows.max(1)) as f32 * 27.0 + 12.0;
        let (name, room) = if columns == 1 { (340.0, 240.0) } else { (256.0, 84.0) };
        let said_at = x + wide - room;
        c.text(&s.name, x, x + name, y, if columns == 1 { 16.0 } else { 15.0 }, 400, if s.fps.is_some() { TEXT } else { DIM }, Side::Left);
        let (b0, b1) = (x + name + 8.0, said_at - 12.0);
        c.round(b0, y - 4.0, b1, y + 4.0, 4.0, (TRACK, TRACK, b0, b1));
        match s.fps {
            Some(fps) if top > 0.0 => {
                c.round(b0, y - 4.0, b0 + (b1 - b0) * (fps / top) as f32, y + 4.0, 4.0, (AMBER, ROSE, b0, b1));
                c.text(&format!("{} fps", number(fps, 1)), said_at, said_at + 84.0, y, 16.0, 600, TEXT, Side::Left);
                if columns == 1
                    && let Some(low) = s.low
                {
                    let text = format!("{} {}", said("1% mais lento", "1% low"), number(low, 1));
                    c.text(&text, said_at + 96.0, x + wide, y, 14.0, 400, SOFT, Side::Right);
                }
            }
            _ => c.text(said("não valeu", "not counted"), said_at, x + wide, y, 14.0, 400, ROSE, Side::Left),
        }
    }
    y += rows as f32 * 27.0 + 22.0;
    for (i, note) in last.notes.iter().enumerate() {
        c.text(note, l, r, y + i as f32 * 23.0, 15.0, 400, if i == 0 { SOFT } else { DIM }, Side::Left);
    }
    c.text(&last.foot, l, r, h - 26.0, 16.0, 600, AMBER, Side::Middle);
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(step: Step) -> Live {
        Live {
            step,
            // (The longest name of a route there is.)
            name: said("Parada de caminhões na estrada", "Moving down a shopping street").into(),
            scene: 22,
            scenes: 30,
            again: false,
            measured_s: 47.4,
            total_s: 120.0,
            marks: vec![20.0, 40.0, 60.0, 80.0, 100.0],
            left_s: Some(146.0),
            cpu: Some(41.2),
            card: Some(96.8),
            memory: Some(14_900_000_000),
            video: Some((10_600_000_000, 12_500_000_000)),
            fps: Some(27.9),
            elapsed_s: 612.0,
            image: Some("3840x2160 \u{b7} DLSS Equilibrado 2224x1248".into()),
            generation: Some("dinâmica, 2x  DLSS".into()),
        }
    }

    fn last(scenes: usize, whole: bool) -> Final {
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let names = if larp_core::i18n::language().starts_with("pt") {
            ["Varanda do motel", "Parada de caminhões na estrada", "Posto movimentado", "Sobrevoo rápido da cidade", "Cidade pequena vista do alto", "Rodovia à noite"]
        } else {
            ["Motel walkway", "Moving down a shopping street", "Busy gas station", "Moving along the expressway", "Diner neighbourhood", "Highway at night"]
        };
        Final {
            whole,
            title: if whole {
                said("Benchmark concluído", "Benchmark finished").into()
            } else {
                said("Resultado parcial: nem todas as cenas valeram", "Partial result: not every scene counts").into()
            },
            about: if whole {
                said("10 min medidos  ·  revisão 2-rc1  ·  284 pontos", "10 min measured  ·  revision 2-rc1  ·  284 points").into()
            } else {
                said("revisão 2-rc1", "revision 2-rc1").into()
            },
            large: if !whole { vec![
                pair(said("CENAS QUE VALERAM", "SCENES THAT COUNT"), said("29 de 30", "29 of 30")),
                pair(said("TEMPO VÁLIDO", "VALID TIME"), said("9 min 40 s de 10 min", "9 min 40 s of 10 min")),
            ] } else { vec![
                pair(said("QUADROS POR SEGUNDO", "FRAMES PER SECOND"), &number(27.9, 1)),
                pair(said("TEMPO DE QUADRO", "FRAME TIME"), &format!("{} ms", number(35.84, 1))),
                pair(said("1% MAIS LENTO", "1% LOW"), &number(22.1, 1)),
                pair(said("0,1% MAIS LENTO (ESTIMADO)", "0.1% LOW (ESTIMATE)"), &number(17.9, 1)),
            ] },
            small: if !whole { Vec::new() } else { vec![
                pair(said("MEDIANA", "MEDIAN"), "35,6 ms"),
                pair("P99", "44,1 ms"),
                pair(said("ENGASGOS", "HITCHES"), "4"),
                pair(said("COM QUADROS GERADOS", "WITH GENERATED"), "55,8 fps"),
                pair(said("TEMPERATURA DA PLACA", "GPU TEMPERATURE"), "71 °C"),
                pair(said("PROCESSADOR", "CPU"), "41%"),
                pair(said("PLACA DE VÍDEO", "GPU"), "97%"),
                pair(said("MEMÓRIA RAM", "RAM"), "14,2 GB"),
                pair(said("MEMÓRIA DE VÍDEO", "VIDEO MEMORY"), "10,1 / 12,0 GB"),
                pair(said("MEMÓRIA EM USO NO PC", "PC MEMORY IN USE"), "24,8 GB"),
            ] },
            scenes: (0..scenes)
                .map(|i| Line { name: names[i % 6].into(), fps: (whole || i != 3).then_some(24.0 + i as f64), low: Some(21.0) })
                .collect(),
            notes: vec![
                "3840 x 2160  ·  DLSS balanced (2227 x 1253)  ·  Ray Tracing on  ·  Frame Generation 2x".into(),
                "NVIDIA GeForce RTX 5090 Laptop GPU  ·  AMD Ryzen 9 9955HX3D 16-Core Processor  ·  64 GB".into(),
                said(
                    "Avisos: limite de quadros ligado; outros programas usando o processador.",
                    "Notices: frame limit on; other programs using the processor.",
                )
                .into(),
            ],
            foot: said(
                "Resultado salvo. O jogo fecha em instantes e o lançador mostra tudo.",
                "Result saved. The game closes in a moment and the launcher shows everything.",
            )
            .into(),
        }
    }

    /// The panels in both languages and at each kind of output: every text whole, the same size
    /// whatever they say, inside the output. `LARP_BENCH_PREVIEW_DIR`: pictures to look at.
    /// (One test alone changes the language here.)
    #[test]
    fn render_check_of_the_panels() {
        let _idioma = crate::splash::idioma_de_teste();
        let was = larp_core::i18n::language();
        let dir = std::env::var_os("LARP_BENCH_PREVIEW_DIR").map(std::path::PathBuf::from);
        for tag in ["pt-BR", "en"] {
            larp_core::i18n::set_language(Some(tag));
            for output in [(800u32, 600u32), (1280, 720), (1920, 1080), (3840, 2160), (3440, 1440), (1920, 1200)] {
                let mut sizes = Vec::new();
                for (k, step) in [Step::Opening, Step::Preparing, Step::Measuring, Step::Focus, Step::Cancelling, Step::Ending].into_iter().enumerate() {
                    let mut l = live(step);
                    l.again = k == 1;
                    if step == Step::Opening {
                        (l.cpu, l.card, l.fps, l.memory, l.video, l.left_s, l.measured_s) = (None, None, None, None, None, None, 0.0);
                    }
                    let mut c = live_canvas(&l, fitted(output, LIVE)).expect("a canvas");
                    assert!(c.cut.is_empty(), "{tag} {output:?} {step:?}: {:?}", c.cut);
                    let p = c.picture();
                    sizes.push((p.width, p.height));
                    let at = place(Where::Top, output, (p.width, p.height)).expect("inside the output");
                    assert!(at[0] + p.width <= output.0 && at[1] + p.height <= output.1);
                    save(dir.as_deref(), &format!("painel-{tag}-{}x{}-{k}", output.0, output.1), &p, output, at);
                }
                assert!(sizes.windows(2).all(|w| w[0] == w[1]), "the same cost whatever it says");
                for (scenes, whole) in [(6, true), (30, true), (6, false), (30, false)] {
                    let f = last(scenes, whole);
                    let p = draw_final(&f, output).expect("a picture");
                    let at = place(Where::Middle, output, (p.width, p.height)).expect("inside the output");
                    let c = final_canvas(&f, fitted(output, (FINAL_W, final_height(&f)))).expect("a canvas");
                    assert!(c.cut.is_empty(), "{tag} {output:?} {scenes}: {:?}", c.cut);
                    save(dir.as_deref(), &format!("fim-{tag}-{}x{}-{scenes}{}", output.0, output.1, if whole { "" } else { "-parcial" }), &p, output, at);
                }
            }
        }
        larp_core::i18n::set_language(Some(was));
    }

    /// `p` at `at` over a ground that is light above and dark below, as a PNG.
    fn save(dir: Option<&std::path::Path>, name: &str, p: &Picture, (w, h): (u32, u32), [ax, ay]: [u32; 2]) {
        let Some(dir) = dir else { return };
        std::fs::create_dir_all(dir).unwrap();
        let mut out = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                let inside = x >= ax && y >= ay && x < ax + p.width && y < ay + p.height;
                let under = if y < h / 2 { [150, 188, 226] } else { [64, 70, 62] };
                out.extend_from_slice(&if inside { p.pixels[((y - ay) * p.width + x - ax) as usize] } else { under });
            }
        }
        let file = std::fs::File::create(dir.join(format!("{name}.png"))).unwrap();
        let mut e = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&out).unwrap();
    }

    #[test]
    fn the_frame_time_is_the_rate_turned_over() {
        assert_eq!(frame_ms(27.9).map(|m| number(m, 1)), Some(number(35.842, 1)));
        assert_eq!(frame_ms(0.0), None);
        assert_eq!(frame_ms(f64::NAN), None);
        assert_eq!(number(frame_ms(60.0).unwrap(), 1), number(16.667, 1));
    }

    #[test]
    fn the_clock_is_in_minutes_and_seconds() {
        assert_eq!(clock(0.0), "00:00");
        assert_eq!(clock(119.99), "01:59");
        assert_eq!(clock(300.0), "05:00");
        assert_eq!(clock(-3.0), "00:00");
    }

    #[test]
    fn the_panel_has_its_place_on_every_output() {
        assert_eq!(place(Where::Top, (1920, 1080), (1000, 168)), Some([460, 18]));
        assert_eq!(place(Where::Middle, (1920, 1080), (1180, 700)), Some([370, 190]));
        assert_eq!(place(Where::Top, (800, 600), (1000, 168)), None);
    }
}
