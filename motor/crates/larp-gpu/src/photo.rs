//! Photos of the picture the title presents: the photo of a save, a small JPEG
//! taken when a save is confirmed, for the launcher to show beside the slot;
//! and the photos the title takes itself (its photo mode's "save photo",
//! `XAppCaptureTakeScreenshot`), the whole picture, for the launcher's gallery.
//!
//! The saves' module (`larp-hle`, `xgamesave`) asks with [`request`], the
//! capture module (`display`) with [`request_with`] and [`Options::GALLERY`];
//! the next frame presented is copied on the card into a readback buffer, as a
//! frame saved for `LARP_CAPTURE` is (`crate::capture`; frame generation steps
//! aside for that one frame and it is presented the old way), and the rest is
//! done by a thread of its own: the rows are mapped, made small (480 wide, the
//! shape of the picture kept) unless the whole picture is asked for, encoded
//! ([`jpeg`]) and written to a temporary file renamed into place. The title
//! waits for none of it. One frame serves every request waiting for it.
//!
//! FAVELA (22/12): with `LARP_PHOTO_ASYNC=1` ([`flies`]) the present does not
//! wait for the card either: the copy goes on the present's list, sent ahead
//! as on any other frame, and the photo's thread reads the buffer once that
//! submission has finished ([`take`]). The same frame, the same picture.
//! The readback buffer is then kept from one photo to the next and made ahead
//! off the present ([`warm`]): the present of a photo's frame makes none.
//!
//! No request outlives [`GIVE_UP`]: if no frame comes (a menu with no present,
//! a picture in a format not read) the photo is not taken, and the log says so.
//!
//! A save's photo whose frame shows no picture of the game (one flat colour or
//! black: the title's own save screen, when the player saves from the pause
//! menu) is not kept: it is asked again for a later frame, at most once every
//! [`AGAIN_EVERY`] (a frame read back is one frame generation steps aside for),
//! for up to [`AGAIN_FOR`]. Something stands in for it at once, on the first
//! such frame, so that the save has a photo whatever comes after (the engine
//! ended or killed while the menu is up): the last good photo of a save this
//! process wrote, its `.json` saying `"de_antes":true`, or with none the frame
//! found, as it was. A later frame with a picture of the game is written over
//! it; if none comes in that time, the stand-in stays. A save's photo asked
//! again is dropped once a newer save's photo is asked for, waiting or being
//! written; only the newest is asked again.
//!
//! FAVELA (30/12): com o HDR ligado o quadro vem em PQ e BT.2020 (HDR10), e a foto é uma imagem comum:
//! cada cor é convertida ([`hdr10`]), senão a foto sai cinza e apagada. Só a foto passa por isso; o
//! quadro que vai para a tela não é tocado.

mod hdr10;
mod jpeg;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

/// A request not served by a frame in this time is dropped.
const GIVE_UP: Duration = Duration::from_secs(20);
/// The picture's width: 480 (480 by 270 for a 16 by 9 picture).
const WIDTH: u32 = 480;
/// How many photos stay in a folder: the newest by name's version number.
const KEPT: usize = 40;
/// A save's photo that found no picture of the game is read again no sooner than this.
const AGAIN_EVERY: Duration = Duration::from_secs(2);
/// A save's photo that found no picture of the game is asked again for this
/// long after it was first asked for; then its stand-in stays.
const AGAIN_FOR: Duration = Duration::from_secs(10 * 60);
/// A pixel this near the picture's mean colour, on each of red, green and
/// blue, is of that colour.
const NEAR: i32 = 12;
/// The share (in hundredths) of the pixels of one colour that makes a picture flat.
const ONE_COLOUR: usize = 97;
/// A picture whose brightness (luma, 0 to 255) varies less than this (its
/// standard deviation) is flat.
const EVEN: f64 = 6.0;
/// A pixel this bright (luma) or less is black.
const DARK: u32 = 16;
/// The share (in hundredths) of black pixels that makes a picture black.
const BLACK: usize = 98;

/// How a photo is made and kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// The picture at its own size, not made [`WIDTH`] wide.
    pub full_size: bool,
    /// The folder keeps only its [`KEPT`] newest photos (`v<N>.jpg`) after this one is written.
    pub trimmed: bool,
    /// A request with these options replaces one with the same options still waiting.
    pub replaces: bool,
    /// The JPEG's quality, 1 to 100.
    pub quality: u32,
    /// What the photo is of, for the log.
    pub of: &'static str,
    /// A frame showing no picture of the game (one flat colour, or black) is
    /// not kept: something stands in for it, and the photo is asked again for
    /// a later frame (see the module's notes).
    pub needs_game: bool,
    /// FAVELA (13/12, the launcher's previews): written as a PNG, not a JPEG
    /// (`quality` unused): every pixel as it was, for the previews' crops.
    pub png: bool,
}

impl Options {
    /// The photo of a save: 480 wide, quality 85, its folder trimmed to the
    /// newest; a new one replaces one still waiting; taken again while the
    /// frame shows no picture of the game.
    pub const SAVE: Options = Options { full_size: false, trimmed: true, replaces: true, quality: 85, of: "the save", needs_game: true, png: false };
    /// A photo the title takes: the whole picture, quality 92, never removed;
    /// each one asked for is taken, of whatever frame comes.
    pub const GALLERY: Options = Options { full_size: true, trimmed: false, replaces: false, quality: 92, of: "the game", needs_game: false, png: false };
    /// A preview of an option (`larp_hle::preview_capture`): the whole picture
    /// as a PNG, never removed, of whatever frame comes.
    pub const PREVIEW: Options = Options { full_size: true, trimmed: false, replaces: false, quality: 100, of: "a preview", needs_game: false, png: true };
}

/// The one line of JSON kept beside a photo, made when the photo's size
/// (width, height, in pixels) is known: made again for a save's photo written
/// over its stand-in.
pub type Describe = Box<dyn Fn(u32, u32) -> String + Send>;

/// A photo made: the JPEG, its width and height.
type Made = (Vec<u8>, u32, u32);

/// A photo asked for and not yet taken.
struct Pending {
    path: PathBuf,
    asked: Instant,
    meta: Option<Describe>,
    options: Options,
    /// Once a frame showing no picture of the game was read for it (and its
    /// stand-in written): when a frame may be read for it again.
    again: Option<Instant>,
    /// Its number among the requests that replace ([`NEWEST`]); 0 for the others.
    number: u64,
}

impl Pending {
    fn new(path: PathBuf, meta: Option<Describe>, options: Options) -> Pending {
        Pending { path, asked: Instant::now(), meta, options, again: None, number: 0 }
    }
}

static WANT: AtomicBool = AtomicBool::new(false);
/// The number of the newest request that replaces (a save's photo): one asked
/// again with an older number is dropped, whether the newer one waits or is
/// being written.
static NEWEST: AtomicU64 = AtomicU64::new(0);
static PENDING: Mutex<Vec<Pending>> = Mutex::new(Vec::new());
/// The photos whose frame was read back and whose files are not yet written.
static WRITING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// The last good photo of a save this process wrote: its path, width and height.
static LAST_GOOD: Mutex<Option<(PathBuf, u32, u32)>> = Mutex::new(None);

fn pending() -> std::sync::MutexGuard<'static, Vec<Pending>> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner())
}

fn writing() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    WRITING.lock().unwrap_or_else(|e| e.into_inner())
}

fn last_good() -> std::sync::MutexGuard<'static, Option<(PathBuf, u32, u32)>> {
    LAST_GOOD.lock().unwrap_or_else(|e| e.into_inner())
}

/// The photo at `path` is not being written any more (once, if it was).
fn done_with(path: &Path) {
    let mut writing = writing();
    if let Some(at) = writing.iter().position(|w| w == path) {
        writing.remove(at);
    }
}

/// A photo of the next frame presented is to be saved at `path` (a `.jpg`; its
/// folder is made), and `meta` (one line of JSON) beside it as `<name>.json`,
/// the same name with the extension changed: what the launcher matches the photo
/// to the save by. A save's photo still waiting is replaced by this one.
pub fn request(path: PathBuf, meta: Option<String>) {
    request_with(path, meta.map(|m| Box::new(move |_, _| m.clone()) as Describe), Options::SAVE);
}

/// As [`request`], made and kept as `options` say, the `.json` (if any) made
/// by `meta` from the photo's size.
pub fn request_with(path: PathBuf, meta: Option<Describe>, options: Options) {
    let mut waiting = pending();
    let mut p = Pending::new(path, meta, options);
    if options.replaces {
        waiting.retain(|p| p.options != options);
        // Under the requests' lock: numbered in the order they wait.
        p.number = NEWEST.fetch_add(1, Ordering::AcqRel) + 1;
    }
    waiting.push(p);
    WANT.store(true, Ordering::Release);
}

/// Where a photo still to come stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Asked for: waiting for a frame to be presented (by the title's thread
    /// that presents, which a caller waiting for it may be holding up).
    Asked,
    /// Its frame read back: the file being written, on a thread of its own.
    Writing,
}

/// Where the photo at `path` stands; none if it is not still to come (written,
/// given up, or never asked for).
pub fn stage(path: &Path) -> Option<Stage> {
    let waiting = pending();
    if waiting.iter().any(|p| p.path == path) {
        return Some(Stage::Asked);
    }
    // Looked at under the requests' lock: `take` moves a photo from them to
    // these under it, so a photo is never seen in neither.
    writing().iter().any(|p| p == path).then_some(Stage::Writing)
}

/// Whether the frame being presented is to be read back for a photo. Called
/// once for a frame, the answer kept (a request may arrive meanwhile).
pub(crate) fn wanted() -> bool {
    if !WANT.load(Ordering::Acquire) {
        return false;
    }
    let now = Instant::now();
    let mut waiting = pending();
    let mut read = false;
    for p in std::mem::take(&mut *waiting) {
        match turn(p.asked, p.again, now) {
            Turn::Read => {
                read = true;
                waiting.push(p);
            }
            Turn::Wait => waiting.push(p),
            Turn::Over if p.again.is_some() => {
                tracing::info!(
                    path = %p.path.display(),
                    "photo: no frame with a picture of the game came for the save in {} s: its stand-in stays",
                    AGAIN_FOR.as_secs()
                );
            }
            Turn::Over => {
                tracing::warn!(path = %p.path.display(), "photo: no frame came in {} s: no photo of {}", GIVE_UP.as_secs(), p.options.of);
            }
        }
    }
    if waiting.is_empty() {
        WANT.store(false, Ordering::Release);
    }
    read
}

/// What a photo waiting is to do on a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    /// The frame is read back for it.
    Read,
    /// Not this frame: a frame showing no picture of the game was read for it
    /// less than [`AGAIN_EVERY`] ago.
    Wait,
    /// Its time is over: [`GIVE_UP`] with no frame, or [`AGAIN_FOR`] with
    /// frames showing no picture of the game.
    Over,
}

/// The turn at `now` of a photo asked for at `asked`, to be read again from
/// `again` if a frame showing no picture of the game was read for it.
fn turn(asked: Instant, again: Option<Instant>, now: Instant) -> Turn {
    let age = now.saturating_duration_since(asked);
    match again {
        None if age < GIVE_UP => Turn::Read,
        None => Turn::Over,
        Some(_) if age >= AGAIN_FOR => Turn::Over,
        Some(at) if now >= at => Turn::Read,
        Some(_) => Turn::Wait,
    }
}

/// When a photo asked for at `asked`, whose frame read at `now` showed no
/// picture of the game, may be read again: none if its time is over.
fn again_at(asked: Instant, now: Instant) -> Option<Instant> {
    (now.saturating_duration_since(asked) < AGAIN_FOR).then(|| now + AGAIN_EVERY)
}

/// What became of a save's photo whose frame showed no picture of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Requeued {
    /// Waiting again, to be read [`AGAIN_EVERY`] later.
    Again,
    /// Dropped: a newer one that replaces it was asked for.
    Newer,
    /// Dropped: its time is over.
    Over,
}

/// Puts `p`, whose frame read at `now` showed no picture of the game, back
/// among the `waiting`, unless a newer one that replaces it was asked for
/// (`newest` is the number of the newest, [`NEWEST`]; waiting or being written
/// alike) or its time is over.
fn requeue(waiting: &mut Vec<Pending>, mut p: Pending, now: Instant, newest: u64) -> Requeued {
    if p.options.replaces && p.number != newest {
        return Requeued::Newer;
    }
    match again_at(p.asked, now) {
        Some(at) => {
            p.again = Some(at);
            waiting.push(p);
            Requeued::Again
        }
        None => Requeued::Over,
    }
}

/// Whether `rgb` (8-bit red, green, blue) shows no picture of the game: nearly
/// all of it one colour (the title's flat save screen), its brightness nearly
/// even, or nearly all of it black.
fn no_picture(rgb: &[u8]) -> bool {
    let n = rgb.len() / 3;
    if n == 0 {
        return false;
    }
    let luma = |p: &[u8]| (77 * u32::from(p[0]) + 150 * u32::from(p[1]) + 29 * u32::from(p[2])) >> 8;
    let (mut sum, mut luma_sum, mut luma_squares, mut dark) = ([0u64; 3], 0u64, 0u64, 0usize);
    for p in rgb.chunks_exact(3) {
        for (s, &c) in sum.iter_mut().zip(p) {
            *s += u64::from(c);
        }
        let y = luma(p);
        luma_sum += u64::from(y);
        luma_squares += u64::from(y * y);
        dark += usize::from(y <= DARK);
    }
    let mean = sum.map(|s| ((s + n as u64 / 2) / n as u64) as i32);
    let near = rgb.chunks_exact(3).filter(|p| p.iter().zip(mean).all(|(&c, m)| (i32::from(c) - m).abs() <= NEAR)).count();
    let mean_luma = luma_sum as f64 / n as f64;
    let deviation = (luma_squares as f64 / n as f64 - mean_luma * mean_luma).max(0.0).sqrt();
    near * 100 >= n * ONE_COLOUR || deviation < EVEN || dark * 100 >= n * BLACK
}

/// How the pixels of a readback row are laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pixels {
    Rgba8,
    Bgra8,
    Rgb10A2,
    /// 10 bits por cor em HDR10 (PQ, BT.2020), com o branco da interface em nits.
    Hdr10 { paper_white: f32 },
    Half4,
}

impl Pixels {
    /// By DXGI format number: the families `swap_format` presents. `hdr`: o branco da interface, em
    /// nits, se a tela está em HDR10 (só os 10 bits por cor levam PQ, `crate::hdr::apply_swap_chain`).
    fn of(format: i32, hdr: Option<f32>) -> Option<Pixels> {
        Some(match format {
            27..=32 => Pixels::Rgba8,
            87 | 90 | 91 => Pixels::Bgra8,
            23..=25 => hdr.map_or(Pixels::Rgb10A2, |paper_white| Pixels::Hdr10 { paper_white }),
            9..=14 => Pixels::Half4,
            _ => return None,
        })
    }

    fn bytes(self) -> usize {
        if self == Pixels::Half4 { 8 } else { 4 }
    }

    /// The pixel at `p` as 8-bit red, green, blue.
    fn rgb(self, p: &[u8]) -> [u8; 3] {
        match self {
            Pixels::Rgba8 => [p[0], p[1], p[2]],
            Pixels::Bgra8 => [p[2], p[1], p[0]],
            Pixels::Rgb10A2 => {
                let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                [(v & 0x3ff) as u32, (v >> 10 & 0x3ff) as u32, (v >> 20 & 0x3ff) as u32].map(|c| (c >> 2) as u8)
            }
            Pixels::Hdr10 { paper_white } => {
                let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                hdr10::to_srgb([v & 0x3ff, v >> 10 & 0x3ff, v >> 20 & 0x3ff], paper_white)
            }
            Pixels::Half4 => [0, 2, 4].map(|i| {
                let v = half(u16::from_le_bytes([p[i], p[i + 1]])).clamp(0.0, 1.0);
                (v.powf(1.0 / 2.2) * 255.0 + 0.5) as u8
            }),
        }
    }
}

/// A half-precision float as a single.
fn half(h: u16) -> f32 {
    let (sign, exp, frac) = (u32::from(h >> 15), u32::from(h >> 10 & 0x1f), u32::from(h & 0x3ff));
    let bits = match (exp, frac) {
        (0, 0) => sign << 31,
        (0, f) => {
            // A subnormal: normalised.
            let shift = f.leading_zeros() - 21;
            sign << 31 | (127 - 15 + 1 - shift) << 23 | ((f << shift) & 0x3ff) << 13
        }
        (31, f) => sign << 31 | 0xff << 23 | f << 13,
        (e, f) => sign << 31 | (e + 127 - 15) << 23 | f << 13,
    };
    f32::from_bits(bits)
}

/// `rows` (`pitch` bytes apart, `width` by `height` pixels of `kind`) made
/// `out_w` by `out_h` 8-bit RGB: each pixel the mean of a few samples taken
/// across the block of the picture it stands for.
fn small(rows: &[u8], pitch: usize, width: usize, height: usize, kind: Pixels, out_w: usize, out_h: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(out_w * out_h * 3);
    let step = kind.bytes();
    for oy in 0..out_h {
        let (y0, y1) = (oy * height / out_h, ((oy + 1) * height / out_h).max(oy * height / out_h + 1).min(height));
        for ox in 0..out_w {
            let (x0, x1) = (ox * width / out_w, ((ox + 1) * width / out_w).max(ox * width / out_w + 1).min(width));
            let (nx, ny) = ((x1 - x0).min(4), (y1 - y0).min(4));
            let mut sum = [0u32; 3];
            for j in 0..ny {
                let y = y0 + (y1 - y0) * (2 * j + 1) / (2 * ny);
                for i in 0..nx {
                    let x = x0 + (x1 - x0) * (2 * i + 1) / (2 * nx);
                    let at = y * pitch + x * step;
                    for (s, c) in sum.iter_mut().zip(kind.rgb(&rows[at..at + step])) {
                        *s += u32::from(c);
                    }
                }
            }
            let n = (nx * ny) as u32;
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    out
}

/// The picture (`width` by `height`, rows `pitch` apart) as the JPEG of a photo
/// made as `options` say, with the photo's width and height: none for a size
/// of zero. (The frame's thread makes it in two steps, [`picture_of`] then
/// [`encode`], to look at the pixels between them.)
#[cfg(test)]
fn photo_of(rows: &[u8], pitch: usize, width: u32, height: u32, kind: Pixels, options: &Options) -> Option<Made> {
    let (rgb, out_w, out_h) = picture_of(rows, pitch, width, height, kind, options)?;
    encode(&rgb, out_w, out_h, options)
}

/// The pixels of the photo as [`photo_of`] makes it, before it is encoded:
/// 8-bit RGB, with its width and height.
fn picture_of(rows: &[u8], pitch: usize, width: u32, height: u32, kind: Pixels, options: &Options) -> Option<Made> {
    if width == 0 || height == 0 || rows.len() < pitch * (height as usize - 1) + width as usize * kind.bytes() {
        return None;
    }
    let (out_w, out_h) = if options.full_size {
        (width, height)
    } else {
        let out_w = WIDTH.min(width);
        (out_w, ((u64::from(out_w) * u64::from(height) / u64::from(width)) as u32).max(1))
    };
    let rgb = if (out_w, out_h) == (width, height) {
        whole(rows, pitch, width as usize, height as usize, kind)
    } else {
        small(rows, pitch, width as usize, height as usize, kind, out_w as usize, out_h as usize)
    };
    Some((rgb, out_w, out_h))
}

/// `rgb` (`width` by `height`) as the JPEG of a photo made as `options` say
/// (a PNG for [`Options::png`]).
fn encode(rgb: &[u8], width: u32, height: u32, options: &Options) -> Option<Made> {
    if options.png {
        let png = png_of(rgb, width, height);
        return (!png.is_empty()).then_some((png, width, height));
    }
    let jpeg = jpeg::encode(rgb, width, height, options.quality);
    (!jpeg.is_empty()).then_some((jpeg, width, height))
}

/// `rgb` (8-bit, `width` by `height`) as a PNG; empty if it could not be made.
pub fn png_of(rgb: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let written = encoder.write_header().and_then(|mut w| w.write_image_data(rgb));
        if written.is_err() {
            return Vec::new();
        }
    }
    out
}

/// `rgb` (8-bit, `width` by `height`) as a JPEG of `quality` (1 to 100).
pub fn jpeg_of(rgb: &[u8], width: u32, height: u32, quality: u32) -> Vec<u8> {
    jpeg::encode(rgb, width, height, quality)
}

/// `rows` (`pitch` bytes apart, `width` by `height` pixels of `kind`) as 8-bit
/// RGB at their own size.
fn whole(rows: &[u8], pitch: usize, width: usize, height: usize, kind: Pixels) -> Vec<u8> {
    let step = kind.bytes();
    let mut out = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for p in rows[y * pitch..][..width * step].chunks_exact(step) {
            out.extend(kind.rgb(p));
        }
    }
    out
}

/// Writes `bytes` to `path`: a temporary beside it, then a rename.
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_as(path, "jpg.new", bytes)
}

/// As [`write`], the temporary's extension `temporary`.
fn write_as(path: &Path, temporary: &str, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension(temporary);
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path)
}

/// The version number of a photo's file name (`v<N>.jpg`).
fn number_of(name: &str) -> Option<u64> {
    name.strip_prefix('v')?.strip_suffix(".jpg")?.parse().ok()
}

/// Removes the photos of `folder` past the [`KEPT`] newest (the highest numbers).
fn prune(folder: &Path) {
    let mut photos: Vec<(u64, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((number_of(&e.file_name().to_string_lossy())?, e.path())))
        .collect();
    photos.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    for (_, old) in photos.into_iter().skip(KEPT) {
        let _ = std::fs::remove_file(old.with_extension("json"));
        let _ = std::fs::remove_file(old);
    }
}

/// FAVELA (22/12, `LARP_PHOTO_ASYNC`, off by default): a photo's frame is
/// copied into its readback buffer on the present's own list, sent ahead as
/// any other frame's, and the photo's thread reads the buffer once that
/// submission has finished; the present does not wait for the card. The same
/// frame and the same picture as without it; only when the file is written
/// moves, by the few milliseconds the card takes. Read once.
pub(crate) fn flies() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = flies_in(std::env::var_os("LARP_PHOTO_ASYNC").as_deref());
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                presenting_thread = ?std::thread::current().id(),
                "LARP_PHOTO_ASYNC=1: a photo's frame is copied on the present's own list and read once that list has run; \
                 the present does not wait for the card"
            );
        }
        on
    })
}

/// [`flies`] of the variable's value: on only for an on word.
fn flies_in(value: Option<&std::ffi::OsStr>) -> bool {
    larp_core::switch::asked_in("LARP_PHOTO_ASYNC", value).unwrap_or(false)
}

/// What the present of a frame does about its being read back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reading {
    /// The layer's own frame generation steps aside for the frame (it is
    /// presented the old way): a frame read back, at once or not.
    pub plain: bool,
    /// The present's list is waited for before the present: what reads the
    /// frame reads it at once.
    pub now: bool,
}

/// The [`Reading`] of a frame: `held` if a saved or listed frame
/// (`crate::capture`) reads it at once, `photo` if a photo is taken of it,
/// `flies` as [`flies`] says. A photo alone waits for nothing with `flies`.
pub(crate) fn reading(held: bool, photo: bool, flies: bool) -> Reading {
    Reading { plain: held || photo, now: held || (photo && !flies) }
}

/// One thing kept for the next use that needs as many bytes: the photos'
/// readback buffer, between one photo and the next ([`SPARE`]).
struct Kept<T>(Option<(u64, T)>);

impl<T> Kept<T> {
    /// What is kept, if it has `total` bytes; one of another size is let go
    /// (the picture changed its size or format).
    fn take(&mut self, total: u64) -> Option<T> {
        let (has, kept) = self.0.take()?;
        (has == total).then_some(kept)
    }

    /// Keeps `thing` (`total` bytes), unless one of that size is kept
    /// already. Whether it was kept.
    fn put(&mut self, total: u64, thing: T) -> bool {
        if self.0.as_ref().is_some_and(|(has, _)| *has == total) {
            return false;
        }
        self.0 = Some((total, thing));
        true
    }
}

/// With [`flies`]: the photos' readback buffer, kept from one photo to the
/// next and made ahead by a thread of its own ([`warm`]), so that the present
/// of a photo's frame makes none (33 MB at 4K, 66 MB in HDR: some 8 ms of
/// the frame's thread, 22/12). Out of here while a photo is read from it.
static SPARE: Mutex<Kept<ID3D12Resource>> = Mutex::new(Kept(None));

fn kept() -> std::sync::MutexGuard<'static, Kept<ID3D12Resource>> {
    SPARE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The kept readback buffer, if it has `total` bytes (for
/// `crate::capture::read_back_with`); the caller makes one otherwise.
pub(crate) fn spare(total: u64) -> Option<ID3D12Resource> {
    kept().take(total)
}

/// `buffer` is read and its copy has run: kept for the next photo.
fn keep(buffer: ID3D12Resource) {
    // SAFETY: a plain query of a live buffer.
    let total = unsafe { buffer.GetDesc() }.Width;
    kept().put(total, buffer);
}

/// What tells one picture's size and format from another's ([`warm`]).
fn shape(width: u64, height: u32, format: i32) -> u64 {
    (width & 0xff_ffff) << 40 | u64::from(height & 0xff_ffff) << 16 | (format as u64 & 0xffff)
}

/// With [`flies`], at each present: a readback buffer for a photo of
/// `picture` (what a photo's frame is copied from) is made ahead by a thread
/// of its own, once for each size and format the picture has, and kept
/// ([`SPARE`]). Nothing but a query of the picture where one was made for it.
pub(crate) fn warm(device: &ID3D12Device, picture: &ID3D12Resource) {
    static FOR: AtomicU64 = AtomicU64::new(0);
    // SAFETY: a plain query of a live texture.
    let desc = unsafe { picture.GetDesc() };
    let shape = shape(desc.Width, desc.Height, desc.Format.0);
    if FOR.swap(shape, Ordering::AcqRel) == shape {
        return;
    }
    let (device, picture) = (device.clone(), picture.clone());
    let work = move || {
        let (_, total) = crate::capture::footprint_of(&device, &picture, 0);
        let from = Instant::now();
        let Some(buffer) = crate::capture::readback_buffer(&device, total) else {
            tracing::warn!(target: "larp_gpu::host", bytes = total, "photo: no readback buffer made ahead (LARP_PHOTO_ASYNC=1): the present of a photo's frame makes it");
            return;
        };
        let made_us = from.elapsed().as_micros() as u64;
        let kept = kept().put(total, buffer);
        tracing::info!(
            target: "larp_gpu::host",
            bytes = total,
            made_us,
            kept,
            "photo: a readback buffer made ahead, off the present (LARP_PHOTO_ASYNC=1)"
        );
    };
    if let Err(e) = std::thread::Builder::new().name("favela-photo-warm".into()).spawn(work) {
        tracing::warn!(target: "larp_gpu::host", %e, "photo: no thread to make the readback buffer ahead");
    }
}

/// A photo's thread gives a submission this long to finish ([`landed`]).
const LANDS_IN: Duration = Duration::from_secs(5);

/// Waits until `finished()` (the number up to which the host's submissions
/// have finished) reaches `flown`, looking every `nap`: how long it took, or
/// none if it had not in `most`. Nothing is waited for with `flown` 0 (the
/// submission was waited for where it was made).
fn landed(flown: u64, finished: impl Fn() -> u64, most: Duration, nap: Duration) -> Option<Duration> {
    let from = Instant::now();
    loop {
        if flown == 0 || finished() >= flown {
            return Some(from.elapsed());
        }
        if from.elapsed() >= most {
            return None;
        }
        std::thread::sleep(nap);
    }
}

/// The frame's readback (`buffer`) is the photo asked for: taken in hand by a
/// thread of its own. `flown` is 0 where the copy has finished (the
/// submission was waited for), else the host's submission the copy went on,
/// sent ahead and not waited for ([`flies`]): the requests are taken here all
/// the same, on the frame's thread (the photo is of this frame), and the
/// photo's thread reads the buffer once that submission has finished
/// ([`landed`]).
pub(crate) fn take(buffer: &ID3D12Resource, footprint: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT, flown: u64) {
    let asked: Vec<Pending> = {
        let mut waiting = pending();
        // Those whose turn it is not (asked again later, or over, for `wanted`) stay.
        let now = Instant::now();
        let (asked, later): (Vec<Pending>, Vec<Pending>) =
            std::mem::take(&mut *waiting).into_iter().partition(|p| turn(p.asked, p.again, now) == Turn::Read);
        *waiting = later;
        WANT.store(!waiting.is_empty(), Ordering::Release);
        writing().extend(asked.iter().map(|p| p.path.clone()));
        asked
    };
    if asked.is_empty() {
        return;
    }
    let f = footprint.Footprint;
    // (Lido aqui, na thread que apresenta: é o estado da tela deste quadro.)
    let hdr = crate::hdr::hdr_active().then(crate::hdr::paper_white);
    let Some(kind) = Pixels::of(f.Format.0, hdr) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        for p in &asked {
            // A save's photo is said once; each photo the title takes is.
            if !p.options.trimmed || !SAID.swap(true, Ordering::Relaxed) {
                tracing::warn!(path = %p.path.display(), format = f.Format.0, "photo: no photo of {}; the picture is in a format not read", p.options.of);
            }
        }
        done_writing(&asked);
        return;
    };
    let paths: Vec<PathBuf> = asked.iter().map(|p| p.path.clone()).collect();
    let (buffer, f) = (buffer.clone(), f);
    let work = move || {
        match landed(flown, || crate::host::submissions().1, LANDS_IN, Duration::from_micros(500)) {
            Some(_) if flown == 0 => {}
            Some(waited) => tracing::info!(
                target: "larp_gpu::host",
                submission = flown,
                waited_us = waited.as_micros() as u64,
                "photo: read behind the present's list (LARP_PHOTO_ASYNC=1), not at the present"
            ),
            None => {
                for p in &asked {
                    tracing::warn!(
                        target: "larp_gpu::host",
                        path = %p.path.display(),
                        submission = flown,
                        "photo: no photo of {}: the present's list had not run in {} s (LARP_PHOTO_ASYNC=1)",
                        p.options.of,
                        LANDS_IN.as_secs()
                    );
                }
                // (The buffer is let go by the frame's thread, once the list has run.)
                done_writing(&asked);
                return;
            }
        }
        let mut data = std::ptr::null_mut();
        // SAFETY: the copy finished before this was called; the mapping spans the footprint's rows.
        let pictures: Vec<Option<Made>> = unsafe {
            if buffer.Map(0, None, Some(&mut data)).is_err() {
                for p in &asked {
                    tracing::warn!(path = %p.path.display(), "photo: the picture could not be read");
                }
                done_writing(&asked);
                return;
            }
            let len = f.RowPitch as usize * f.Height as usize;
            let rows = std::slice::from_raw_parts(data.cast::<u8>(), len);
            let pictures = asked.iter().map(|p| picture_of(rows, f.RowPitch as usize, f.Width, f.Height, kind, &p.options)).collect();
            buffer.Unmap(0, None);
            pictures
        };
        if flown != 0 {
            // Read, and its copy has run: the next photo's ([`SPARE`]).
            keep(buffer);
        }
        for (p, picture) in asked.into_iter().zip(pictures) {
            let flat = p.options.needs_game && picture.as_ref().is_some_and(|(rgb, ..)| no_picture(rgb));
            let photo = picture.and_then(|(rgb, width, height)| encode(&rgb, width, height, &p.options));
            match photo {
                Some(photo) if flat => again(p, photo),
                photo => {
                    let path = p.path.clone();
                    save(p, photo);
                    done_with(&path);
                }
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("favela-photo".into()).spawn(work) {
        tracing::warn!(%e, "photo: no thread for it");
        writing().retain(|w| !paths.contains(w));
    }
}

/// The photos of `asked` are not being written any more.
fn done_writing(asked: &[Pending]) {
    writing().retain(|w| !asked.iter().any(|p| &p.path == w));
}

/// Writes the photo `p` asked for (`photo`: the JPEG and its size, none if it
/// could not be made), the `.json` beside it, and trims its folder if asked to.
fn save(p: Pending, photo: Option<Made>) {
    let Pending { path, asked, meta, options, .. } = p;
    let Some((jpeg, width, height)) = photo else {
        tracing::warn!(path = %path.display(), "photo: no photo of {}: the picture could not be made", options.of);
        return;
    };
    match put(&path, &jpeg, meta.map(|meta| meta(width, height))) {
        Ok(()) => {
            if options.needs_game {
                *last_good() = Some((path.clone(), width, height));
            }
            tracing::info!(
                path = %path.display(),
                bytes = jpeg.len(),
                width,
                height,
                after_ms = asked.elapsed().as_millis() as u64,
                "photo: of {}",
                options.of
            );
        }
        Err(e) => tracing::warn!(path = %path.display(), %e, "photo: not written"),
    }
    if options.trimmed
        && let Some(folder) = path.parent()
    {
        prune(folder);
    }
}

/// Writes `jpeg` at `path`, then `json` (if any) beside it, each whole or not there.
fn put(path: &Path, jpeg: &[u8], json: Option<String>) -> std::io::Result<()> {
    write(path, jpeg)?;
    // The `.json` after the picture, in the same way: whole or not there.
    if let Some(json) = json
        && let Err(e) = write_as(&path.with_extension("json"), "json.new", json.as_bytes())
    {
        tracing::warn!(path = %path.display(), %e, "photo: the .json beside it was not written");
    }
    Ok(())
}

/// A save's photo `p` whose frame showed no picture of the game (`photo`, made
/// of it): on the first such frame something stands in for it at once
/// ([`stand_in`]), so that the save has a photo whatever becomes of the
/// engine; then it is asked again for a later frame, unless a newer save's
/// photo was asked for or its time is over (the stand-in stays).
fn again(p: Pending, photo: Made) {
    let path = p.path.clone();
    if p.again.is_none() {
        stand_in(&p, &photo, last_good().clone());
    }
    let requeued = {
        let mut waiting = pending();
        // Read under the requests' lock, which `request_with` numbers them under.
        let requeued = requeue(&mut waiting, p, Instant::now(), NEWEST.load(Ordering::Acquire));
        if !waiting.is_empty() {
            WANT.store(true, Ordering::Release);
        }
        // Under the requests' lock, as in `take`: never seen in neither.
        done_with(&path);
        requeued
    };
    match requeued {
        Requeued::Again => {}
        Requeued::Newer => tracing::debug!(path = %path.display(), "photo: a newer save's photo was asked for: this one is not asked again; its stand-in stays"),
        Requeued::Over => tracing::info!(
            path = %path.display(),
            "photo: no frame with a picture of the game came for the save in {} s: its stand-in stays",
            AGAIN_FOR.as_secs()
        ),
    }
}

/// What stood in for a save's photo whose frame showed no picture of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StoodIn {
    /// The last good photo of a save, copied, its `.json` saying `"de_antes":true`.
    Before,
    /// The frame found, written as it was.
    Flat,
    /// Nothing written.
    Nothing,
}

/// Writes what stands in for `p`, a save's photo whose frame showed no picture
/// of the game (`flat`, made of it), until a frame with one comes: `before`
/// (the last good photo of a save, its path, width and height) copied to its
/// path, its `.json` saying `"de_antes":true`; if there is none (or it cannot
/// be read, or it is this very photo), `flat` as it was. Says which in one
/// line of the log.
fn stand_in(p: &Pending, flat: &Made, before: Option<(PathBuf, u32, u32)>) -> StoodIn {
    let path = &p.path;
    let from = before.filter(|(old, ..)| old != path).and_then(|(old, width, height)| Some((std::fs::read(&old).ok()?, old, width, height)));
    let stood = match from {
        Some((jpeg, old, width, height)) => {
            let json = p.meta.as_ref().map_or_else(|| from_before("{}"), |meta| from_before(&meta(width, height)));
            match put(path, &jpeg, Some(json)) {
                Ok(()) => {
                    tracing::info!(
                        path = %path.display(),
                        from = %old.display(),
                        "photo: the frame shows no picture of the game (a menu's screen?): the last good photo of a save stands in for the save's; asked again every {} s for up to {} s",
                        AGAIN_EVERY.as_secs(),
                        AGAIN_FOR.as_secs()
                    );
                    StoodIn::Before
                }
                Err(e) => {
                    tracing::warn!(path = %path.display(), %e, "photo: not written");
                    StoodIn::Nothing
                }
            }
        }
        None => {
            let (jpeg, width, height) = flat;
            match put(path, jpeg, p.meta.as_ref().map(|meta| meta(*width, *height))) {
                Ok(()) => {
                    tracing::info!(
                        path = %path.display(),
                        "photo: the frame shows no picture of the game (a menu's screen?), and no good photo of a save is from before it: the frame found stands in for the save's; asked again every {} s for up to {} s",
                        AGAIN_EVERY.as_secs(),
                        AGAIN_FOR.as_secs()
                    );
                    StoodIn::Flat
                }
                Err(e) => {
                    tracing::warn!(path = %path.display(), %e, "photo: not written");
                    StoodIn::Nothing
                }
            }
        }
    };
    if stood != StoodIn::Nothing
        && p.options.trimmed
        && let Some(folder) = path.parent()
    {
        prune(folder);
    }
    stood
}

/// `meta` (one JSON object) saying `"de_antes":true` too: the photo is one
/// from before the save. Anything not an object is replaced.
fn from_before(meta: &str) -> String {
    match meta.trim_end().strip_suffix('}').map(str::trim_end) {
        Some(head) if head.ends_with('{') => format!("{head}\"de_antes\":true}}"),
        Some(head) if head.trim_start().starts_with('{') => format!("{head}, \"de_antes\":true}}"),
        _ => "{\"de_antes\":true}".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_are_singles() {
        assert_eq!(half(0x3c00), 1.0);
        assert_eq!(half(0x0000), 0.0);
        assert_eq!(half(0xc000), -2.0);
        assert_eq!(half(0x3800), 0.5);
        assert!((half(0x0001) - 5.960_464_5e-8).abs() < 1e-12);
    }

    #[test]
    fn each_format_gives_its_colour() {
        assert_eq!(Pixels::Rgba8.rgb(&[1, 2, 3, 255]), [1, 2, 3]);
        assert_eq!(Pixels::Bgra8.rgb(&[3, 2, 1, 255]), [1, 2, 3]);
        // red 1023, green 512, blue 0 of 10 bits
        let v: u32 = 1023 | 512 << 10;
        assert_eq!(Pixels::Rgb10A2.rgb(&v.to_le_bytes()), [255, 128, 0]);
        let one = 0x3c00u16.to_le_bytes();
        let zero = 0u16.to_le_bytes();
        let p = [zero[0], zero[1], one[0], one[1], zero[0], zero[1], one[0], one[1]];
        assert_eq!(Pixels::Half4.rgb(&p), [0, 255, 0]);
        assert_eq!(Pixels::of(24, None), Some(Pixels::Rgb10A2));
        assert_eq!(Pixels::of(24, Some(150.0)), Some(Pixels::Hdr10 { paper_white: 150.0 }));
        // Os outros formatos não levam PQ: são lidos igual com o HDR ligado ou não.
        for hdr in [None, Some(150.0)] {
            assert_eq!(Pixels::of(28, hdr), Some(Pixels::Rgba8));
            assert_eq!(Pixels::of(87, hdr), Some(Pixels::Bgra8));
            assert_eq!(Pixels::of(10, hdr), Some(Pixels::Half4));
            assert_eq!(Pixels::of(2, hdr), None);
        }
    }

    /// A mesma cena de cores conhecidas numa tela comum e numa em HDR10 dá a mesma foto, no tamanho
    /// inteiro (galeria) e no pequeno (save). Antes a de HDR saía com o sinal cru, cinza e apagada.
    #[test]
    fn a_photo_in_hdr_has_the_colours_of_the_same_picture_in_sdr() {
        // Todas até metade do branco: dali para cima a luz é dobrada de propósito (`hdr10::roll_off`).
        let colours: [[u8; 3]; 6] = [[0, 0, 0], [118, 118, 118], [188, 188, 188], [170, 40, 30], [40, 150, 60], [30, 60, 170]];
        let (w, h) = (960usize, 540usize);
        let (mut sdr, mut hdr) = (Vec::new(), Vec::new());
        for _ in 0..h {
            for x in 0..w {
                let c = colours[x * colours.len() / w];
                sdr.extend([c[0], c[1], c[2], 255]);
                hdr.extend(hdr10::tests::signal(c, 150.0).to_le_bytes());
            }
        }
        for options in [Options::GALLERY, Options::SAVE] {
            let of = |rows: &[u8], hdr| {
                let kind = Pixels::of(if rows == sdr { 28 } else { 24 }, hdr).unwrap();
                picture_of(rows, w * 4, w as u32, h as u32, kind, &options).unwrap()
            };
            let (want, out_w, _) = of(&sdr, None);
            let far = |got: &[u8]| {
                // (Fora das emendas entre as faixas, onde a foto pequena mistura as duas.)
                let near_a_seam = |i: usize| (1..colours.len()).any(|n| (i % out_w as usize).abs_diff(n * out_w as usize / colours.len()) < 3);
                let pairs = got.chunks_exact(3).zip(want.chunks_exact(3)).enumerate().filter(|(i, _)| !near_a_seam(*i));
                pairs.flat_map(|(_, (a, b))| (0..3).map(|c| a[c].abs_diff(b[c]))).max().unwrap()
            };
            let (converted, ..) = of(&hdr, Some(150.0));
            assert!(far(&converted) <= 3, "{}: até {} de 255 de diferença", options.of, far(&converted));
            // O defeito antigo: os mesmos pontos lidos sem converter.
            let (raw, ..) = of(&hdr, None);
            assert!(far(&raw) > 40, "o sinal cru deveria destoar: {}", far(&raw));
        }
    }

    #[test]
    fn a_wide_picture_is_made_480_wide_with_its_shape() {
        // 3840 by 2160 of two halves: the left black, the right white (BGRA).
        let (w, h) = (3840usize, 2160usize);
        let pitch = w * 4 + 256;
        let mut rows = vec![0u8; pitch * h];
        for y in 0..h {
            for x in w / 2..w {
                rows[y * pitch + x * 4..][..4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let (jpeg, out_w, out_h) = photo_of(&rows, pitch, w as u32, h as u32, Pixels::Bgra8, &Options::SAVE).unwrap();
        assert_eq!((out_w, out_h), (480, 270));
        let at = jpeg.windows(2).position(|p| p == [0xff, 0xc0]).unwrap();
        assert_eq!(u16::from_be_bytes([jpeg[at + 5], jpeg[at + 6]]), 270);
        assert_eq!(u16::from_be_bytes([jpeg[at + 7], jpeg[at + 8]]), 480);
        let small = small(&rows, pitch, w, h, Pixels::Bgra8, 480, 270);
        assert_eq!(small.len(), 480 * 270 * 3);
        assert_eq!(&small[..3], &[0, 0, 0]);
        assert_eq!(&small[(479 * 3)..(479 * 3 + 3)], &[255, 255, 255]);
        assert!(photo_of(&rows[..100], pitch, w as u32, h as u32, Pixels::Bgra8, &Options::SAVE).is_none());
        assert!(photo_of(&rows, pitch, 0, 10, Pixels::Bgra8, &Options::SAVE).is_none());
    }

    #[test]
    fn a_photo_of_the_game_keeps_the_whole_picture() {
        // 1000 by 600 (BGRA, rows padded): the left half black, the right white.
        let (w, h) = (1000usize, 600usize);
        let pitch = w * 4 + 96;
        let mut rows = vec![0u8; pitch * h];
        for y in 0..h {
            for x in w / 2..w {
                rows[y * pitch + x * 4..][..4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let (jpeg, out_w, out_h) = photo_of(&rows, pitch, w as u32, h as u32, Pixels::Bgra8, &Options::GALLERY).unwrap();
        assert_eq!((out_w, out_h), (1000, 600), "no picture made small");
        let at = jpeg.windows(2).position(|p| p == [0xff, 0xc0]).unwrap();
        assert_eq!(u16::from_be_bytes([jpeg[at + 5], jpeg[at + 6]]), 600);
        assert_eq!(u16::from_be_bytes([jpeg[at + 7], jpeg[at + 8]]), 1000);
        let rgb = whole(&rows, pitch, w, h, Pixels::Bgra8);
        assert_eq!(rgb.len(), w * h * 3);
        assert_eq!(&rgb[..3], &[0, 0, 0]);
        assert_eq!(&rgb[(w - 1) * 3..w * 3], &[255, 255, 255]);
        assert_eq!(rgb, small(&rows, pitch, w, h, Pixels::Bgra8, w, h), "the same pixels as a picture made its own size");
        // The options of a save are what they were.
        assert_eq!((Options::SAVE.full_size, Options::SAVE.trimmed, Options::SAVE.replaces, Options::SAVE.quality), (false, true, true, 85));
        assert_eq!((Options::GALLERY.full_size, Options::GALLERY.trimmed, Options::GALLERY.replaces, Options::GALLERY.quality), (true, false, false, 92));
        assert!(Options::SAVE.needs_game && !Options::GALLERY.needs_game, "only a save's photo is taken again");
    }

    #[test]
    fn a_photo_of_the_game_is_written_with_its_json_and_nothing_is_removed() {
        let folder = std::env::temp_dir().join(format!("larp-photo-gallery-{}-{}", std::process::id(), Instant::now().elapsed().as_nanos()));
        for n in 1..=KEPT as u64 + 5 {
            write(&folder.join(format!("v{n}.jpg")), b"x").unwrap();
        }
        let path = folder.join("foto-20261209-153000.jpg");
        let meta: Describe = Box::new(|w, h| format!("{{\"largura\":{w},\"altura\":{h}}}"));
        save(Pending::new(path.clone(), Some(meta), Options::GALLERY), Some((b"jpeg".to_vec(), 1920, 1080)));
        assert_eq!(std::fs::read(&path).unwrap(), b"jpeg");
        assert_eq!(std::fs::read_to_string(path.with_extension("json")).unwrap(), "{\"largura\":1920,\"altura\":1080}");
        let names: Vec<String> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names.iter().filter(|n| n.starts_with('v')).count(), KEPT + 5, "no photo removed: {names:?}");
        assert!(!names.iter().any(|n| n.ends_with(".new")), "{names:?}");
        // None made: nothing written.
        let none = folder.join("foto-20261209-153001.jpg");
        save(Pending::new(none.clone(), None, Options::GALLERY), None);
        assert!(!none.exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_small_picture_is_not_made_larger() {
        let rows = vec![200u8; 64 * 4 * 36];
        let (jpeg, ..) = photo_of(&rows, 64 * 4, 64, 36, Pixels::Rgba8, &Options::SAVE).unwrap();
        let at = jpeg.windows(2).position(|p| p == [0xff, 0xc0]).unwrap();
        assert_eq!(u16::from_be_bytes([jpeg[at + 7], jpeg[at + 8]]), 64);
    }

    #[test]
    fn photos_are_written_whole_and_the_oldest_go() {
        let folder = std::env::temp_dir().join(format!("larp-photo-{}-{}", std::process::id(), Instant::now().elapsed().as_nanos()));
        for n in 1..=KEPT as u64 + 5 {
            write(&folder.join(format!("v{n}.jpg")), b"x").unwrap();
        }
        std::fs::write(folder.join("notes.txt"), b"keep").unwrap();
        std::fs::write(folder.join("v1.json"), b"{}").unwrap();
        write_as(&folder.join("v2.json"), "json.new", b"{}").unwrap();
        prune(&folder);
        let mut names: Vec<String> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names.iter().filter(|n| n.ends_with(".jpg")).count(), KEPT);
        assert!(!names.contains(&"v5.jpg".to_string()) && names.contains(&"v6.jpg".to_string()) && names.contains(&"notes.txt".to_string()));
        assert!(!names.iter().any(|n| n.ends_with(".new")), "{names:?}");
        assert!(!names.contains(&"v1.json".to_string()) && names.contains(&"v2.json".to_string()) == false, "a .json goes with its photo: {names:?}");
        assert_eq!(number_of("v12.jpg"), Some(12));
        assert_eq!(number_of("v12.png"), None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_request_is_asked_once_and_dropped_when_no_frame_comes() {
        // (One test with the statics: the others do not touch them.)
        assert!(!wanted());
        let (save_a, save_b) = (std::env::temp_dir().join("larp-photo-never.jpg"), std::env::temp_dir().join("larp-photo-never-2.jpg"));
        request(save_a.clone(), None);
        assert!(wanted());
        assert!(wanted(), "the same answer until a frame takes it");
        assert_eq!(stage(&save_a), Some(Stage::Asked));
        // A save's photo replaces the one waiting; the game's are each kept, beside it.
        request(save_b.clone(), Some("{}".into()));
        let (game_a, game_b) = (std::env::temp_dir().join("foto-a.jpg"), std::env::temp_dir().join("foto-b.jpg"));
        request_with(game_a.clone(), None, Options::GALLERY);
        request_with(game_b.clone(), None, Options::GALLERY);
        let paths: Vec<PathBuf> = pending().iter().map(|p| p.path.clone()).collect();
        assert_eq!(paths, [save_b.clone(), game_a.clone(), game_b.clone()]);
        assert_eq!([stage(&save_a), stage(&save_b), stage(&game_b)], [None, Some(Stage::Asked), Some(Stage::Asked)]);
        // Too old: dropped, all of them.
        for p in pending().iter_mut() {
            p.asked = Instant::now().checked_sub(GIVE_UP + Duration::from_secs(1)).unwrap();
        }
        assert!(!wanted());
        assert!(pending().is_empty());
        assert_eq!(stage(&game_a), None);
        // Read back: being written, until the file is.
        writing().push(game_a.clone());
        assert_eq!(stage(&game_a), Some(Stage::Writing));
        writing().retain(|w| w != &game_a);
        assert_eq!(stage(&game_a), None);
        // A save's photo asked again (its frame showed no picture of the game):
        // no frame read for it before its time, still waiting meanwhile.
        request(save_a.clone(), None);
        pending()[0].again = Some(Instant::now() + Duration::from_secs(60));
        assert!(!wanted(), "no frame read before its time");
        assert_eq!(stage(&save_a), Some(Stage::Asked), "still waiting");
        pending()[0].again = Some(Instant::now());
        assert!(wanted(), "read when its time comes");
        // A newer save's photo replaces it, as one waiting, and is the newest.
        let older = pending()[0].number;
        request(save_b.clone(), None);
        let paths: Vec<PathBuf> = pending().iter().map(|p| p.path.clone()).collect();
        assert_eq!(paths, [save_b.clone()]);
        assert_eq!(pending()[0].number, older + 1);
        assert_eq!(NEWEST.load(Ordering::Acquire), older + 1);
        request_with(game_a.clone(), None, Options::GALLERY);
        assert_eq!(pending()[1].number, 0, "a photo of the game is not numbered");
        assert_eq!(NEWEST.load(Ordering::Acquire), older + 1);
        pending().clear();
        assert!(!wanted());
    }

    #[test]
    fn the_async_switch_is_off_unless_asked_for() {
        use std::ffi::OsStr;
        assert!(!flies_in(None), "off by default");
        assert!(!flies_in(Some(OsStr::new(""))));
        assert!(!flies_in(Some(OsStr::new("0"))));
        assert!(flies_in(Some(OsStr::new("1"))));
        assert!(flies_in(Some(OsStr::new("on"))));
    }

    #[test]
    fn a_photo_alone_holds_the_present_only_without_the_switch() {
        // No frame read: nothing changes either way.
        for flies in [false, true] {
            assert_eq!(reading(false, false, flies), Reading { plain: false, now: false });
        }
        // Off: a photo is read at once, as before.
        assert_eq!(reading(false, true, false), Reading { plain: true, now: true });
        // On: the same plain present (frame generation of ours aside), no wait.
        assert_eq!(reading(false, true, true), Reading { plain: true, now: false });
        // A saved or listed frame (`LARP_CAPTURE`) is read at once whatever the switch says.
        for (photo, flies) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(reading(true, photo, flies), Reading { plain: true, now: true });
        }
    }

    #[test]
    fn the_readback_buffer_is_kept_for_the_next_photo_of_the_same_size() {
        let mut kept: Kept<&str> = Kept(None);
        assert_eq!(kept.take(100), None, "none kept yet: the present makes one");
        assert!(kept.put(100, "first"));
        // One of that size is kept already: the newcomer is let go.
        assert!(!kept.put(100, "second"));
        assert_eq!(kept.take(100), Some("first"));
        assert_eq!(kept.take(100), None, "out while a photo is read from it");
        // Back after the photo is read; another size or format lets it go.
        assert!(kept.put(100, "first"));
        assert_eq!(kept.take(200), None);
        assert_eq!(kept.take(100), None, "let go, not kept beside");
        // A buffer of another size takes the place of the one kept.
        assert!(kept.put(100, "small"));
        assert!(kept.put(200, "large"));
        assert_eq!(kept.take(200), Some("large"));
    }

    #[test]
    fn pictures_of_another_size_or_format_are_told_apart() {
        let base = shape(3840, 2160, 24);
        assert_eq!(base, shape(3840, 2160, 24));
        for other in [shape(2560, 2160, 24), shape(3840, 1440, 24), shape(3840, 2160, 10), shape(2160, 3840, 24)] {
            assert_ne!(base, other);
        }
    }

    #[test]
    fn a_flown_copy_is_read_only_once_its_submission_has_finished() {
        use std::sync::atomic::AtomicU64;
        let (most, nap) = (Duration::from_secs(5), Duration::from_micros(100));
        // Waited for where it was made (0): read at once, the count not looked at.
        assert!(landed(0, || panic!("not looked at"), most, nap).is_some());
        // Finished already.
        assert!(landed(7, || 7, most, nap).is_some());
        assert!(landed(7, || 9, most, nap).is_some());
        // Not yet: looked at again until it has, and not before.
        let (finished, looks) = (AtomicU64::new(4), AtomicU64::new(0));
        let took = landed(
            7,
            || {
                looks.fetch_add(1, Ordering::Relaxed);
                finished.fetch_add(1, Ordering::Relaxed)
            },
            most,
            nap,
        );
        assert!(took.is_some());
        assert_eq!(looks.load(Ordering::Relaxed), 4, "4, 5, 6 are not 7; the fourth look is");
        // Never: given up, not read.
        assert_eq!(landed(7, || 6, Duration::from_millis(20), nap), None);
    }

    /// `width` by `height` 8-bit RGB, each pixel `at(x, y)`.
    fn picture(width: usize, height: usize, at: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).flat_map(|(x, y)| at(x, y)).collect()
    }

    /// A number from 0 to 255 that looks random, the same for the same `x`, `y`, `seed`.
    fn noise(x: usize, y: usize, seed: usize) -> u8 {
        let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77) ^ (seed as u32).wrapping_mul(0xc2b2_ae3d);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 12;
        (h & 0xff) as u8
    }

    #[test]
    fn a_frame_with_no_picture_of_the_game_is_told_from_the_game() {
        // The thresholds against the photos of a real run: the title's save
        // screen (one purple, 67 43 79: every pixel near the mean, a deviation
        // of 0) and 44 photos of the street by day and night (a deviation of 21
        // or more, at most 38 in 100 pixels near the mean, at most 69 in 100 black).
        let (w, h) = (480, 270);
        let purple = |_, _| [67, 43, 79];
        assert!(no_picture(&picture(w, h, purple)), "the save screen");
        let grainy = |x, y| [67u8, 43, 79].map(|c| c + noise(x, y, 1) % 9 - 4);
        assert!(no_picture(&picture(w, h, grainy)), "the save screen, as a JPEG gives it back");
        let shaded = |x: usize, y: usize| {
            let edge = ((x as i32 - 240).abs() / 30 + (y as i32 - 135).abs() / 20) as u8;
            [67u8, 43, 79].map(|c| c - edge.min(10))
        };
        assert!(no_picture(&picture(w, h, shaded)), "a menu's screen darker at its edges");
        let spinner = |x: usize, y: usize| if (420..450).contains(&x) && (220..250).contains(&y) { [255, 255, 255] } else { [0, 0, 0] };
        assert!(no_picture(&picture(w, h, spinner)), "black, a small mark turning in a corner");
        let dim = |x, y| [noise(x, y, 2) % 12; 3];
        assert!(no_picture(&picture(w, h, dim)), "nearly black");
        // The street by day: a sky, walls of many colours, the road.
        let day = |x: usize, y: usize| match y {
            0..90 => [120 + (y / 3) as u8, 160 + (y / 4) as u8, 220 - (y / 5) as u8],
            90..200 => {
                let wall = x / 40 + y / 55 * 12;
                [noise(wall, 0, 3) / 2 + 60, noise(wall, 0, 4) / 2 + 50, noise(wall, 0, 5) / 2 + 40].map(|c| c.saturating_add(noise(x, y, 6) % 16))
            }
            _ => [70u8, 68, 66].map(|c| c + noise(x, y, 7) % 20),
        };
        assert!(!no_picture(&picture(w, h, day)), "the street by day");
        // The street by night (as the darkest photo of the run): most of it
        // nearly black, lamps and lit walls below.
        let night = |x: usize, y: usize| match y {
            0..185 => [4 + noise(x, y, 8) % 10, 3 + noise(x, y, 9) % 9, 2 + noise(x, y, 10) % 8],
            _ => {
                let lit = 40 + (x as u32 * 120 / 480) as u8;
                [lit, lit - 10, lit - 25].map(|c| c.saturating_add(noise(x, y, 11) % 30))
            }
        };
        assert!(!no_picture(&picture(w, h, night)), "the street by night");
        let half = |x: usize, _| if x < 240 { [10, 10, 10] } else { [200, 200, 200] };
        assert!(!no_picture(&picture(w, h, half)), "two halves");
        // The way a frame goes: 1920 by 1080 (BGRA) made 480 wide, then looked at.
        let (fw, fh) = (1920usize, 1080usize);
        let screen: Vec<u8> = (0..fw * fh).flat_map(|_| [79u8, 43, 67, 255]).collect();
        let (rgb, out_w, out_h) = picture_of(&screen, fw * 4, fw as u32, fh as u32, Pixels::Bgra8, &Options::SAVE).unwrap();
        assert_eq!((out_w, out_h), (480, 270));
        assert!(no_picture(&rgb));
        let street: Vec<u8> = (0..fh).flat_map(|y| (0..fw).map(move |x| (x, y))).flat_map(|(x, y)| {
            let [r, g, b] = day(x / 4, y / 4);
            [b, g, r, 255]
        }).collect();
        let (rgb, ..) = picture_of(&street, fw * 4, fw as u32, fh as u32, Pixels::Bgra8, &Options::SAVE).unwrap();
        assert!(!no_picture(&rgb));
        assert!(!no_picture(&[]), "no pixels: nothing to tell");
    }

    #[test]
    fn a_save_photo_is_asked_again_every_two_seconds_for_ten_minutes() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // Not yet served: read on the next frame, given up after `GIVE_UP`.
        assert_eq!(turn(t0, None, t0), Turn::Read);
        assert_eq!(turn(t0, None, t0 + GIVE_UP), Turn::Over);
        // A frame every 16 ms for 30 s, every one of them the save screen:
        // read once every 2 s, never more often.
        let (mut again, mut reads) = (None, Vec::new());
        for ms in (0..30_000).step_by(16) {
            match turn(t0, again, at(ms)) {
                Turn::Read => {
                    reads.push(ms);
                    again = again_at(t0, at(ms));
                }
                Turn::Wait => {}
                Turn::Over => panic!("over at {ms} ms"),
            }
        }
        assert_eq!(reads.len(), 15, "{reads:?}");
        assert!(reads.windows(2).all(|r| (2000..2016).contains(&(r[1] - r[0]))), "{reads:?}");
        // Asked again: not given up after `GIVE_UP`, but after `AGAIN_FOR`.
        assert_eq!(turn(t0, Some(at(30_000)), at(25_000)), Turn::Wait);
        assert_eq!(turn(t0, Some(at(599_000)), at(599_000)), Turn::Read);
        assert_eq!(turn(t0, Some(at(700_000)), t0 + AGAIN_FOR), Turn::Over);
        assert_eq!(turn(t0, Some(at(500_000)), t0 + AGAIN_FOR), Turn::Over);
        assert_eq!(again_at(t0, at(599_000)), Some(at(601_000)));
        assert_eq!(again_at(t0, t0 + AGAIN_FOR), None);
        // Put back: to be read again 2 s later.
        let now = Instant::now();
        let save = |name: &str, number: u64| {
            let mut p = Pending::new(name.into(), None, Options::SAVE);
            p.number = number;
            p
        };
        let paths = |waiting: &[Pending]| waiting.iter().map(|p| p.path.clone()).collect::<Vec<PathBuf>>();
        let mut waiting = Vec::new();
        assert_eq!(requeue(&mut waiting, save("v8.jpg", 1), now, 1), Requeued::Again);
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].again, Some(now + AGAIN_EVERY));
        // A newer save's photo asked for (waiting, or being written): this one dropped.
        let mut waiting = vec![save("v9.jpg", 2)];
        assert_eq!(requeue(&mut waiting, save("v8.jpg", 1), now, 2), Requeued::Newer);
        assert_eq!(paths(&waiting), [PathBuf::from("v9.jpg")]);
        let mut waiting = Vec::new();
        assert_eq!(requeue(&mut waiting, save("v8.jpg", 1), now, 2), Requeued::Newer);
        assert!(waiting.is_empty());
        // Both being written, their frames the save screen, put back in either
        // order: the newer one stays, never the older.
        for newer_first in [false, true] {
            let mut waiting = Vec::new();
            let (older, newer) = (save("v8.jpg", 1), save("v9.jpg", 2));
            let order = if newer_first { [newer, older] } else { [older, newer] };
            let ways: Vec<Requeued> = order.into_iter().map(|p| requeue(&mut waiting, p, now, 2)).collect();
            assert_eq!(paths(&waiting), [PathBuf::from("v9.jpg")], "newer first: {newer_first}");
            assert_eq!(ways, if newer_first { [Requeued::Again, Requeued::Newer] } else { [Requeued::Newer, Requeued::Again] });
        }
        // A photo of the game waiting does not replace it.
        let mut waiting = vec![Pending::new("foto.jpg".into(), None, Options::GALLERY)];
        assert_eq!(requeue(&mut waiting, save("v8.jpg", 1), now, 1), Requeued::Again);
        assert_eq!(waiting.len(), 2);
        // Its time over: dropped (its stand-in stays).
        let mut old = save("v8.jpg", 1);
        old.asked = now.checked_sub(AGAIN_FOR).unwrap();
        let mut waiting = Vec::new();
        assert_eq!(requeue(&mut waiting, old, now, 1), Requeued::Over);
        assert!(waiting.is_empty());
    }

    #[test]
    fn with_no_picture_of_the_game_the_last_good_photo_stands_in() {
        let folder = std::env::temp_dir().join(format!("larp-photo-before-{}-{}", std::process::id(), Instant::now().elapsed().as_nanos()));
        let meta = || -> Option<Describe> { Some(Box::new(|_, _| "{\"unix\": 1796747999, \"pct\": 10.89}".to_owned())) };
        let flat: Made = (b"flat".to_vec(), 480, 270);
        let asked = |path: &Path, meta: Option<Describe>| Pending::new(path.to_path_buf(), meta, Options::SAVE);
        // A good photo of a save, written: the one to stand in.
        let good = folder.join("SARC0015").join("v375.jpg");
        save(Pending::new(good.clone(), meta(), Options::SAVE), Some((b"street".to_vec(), 480, 270)));
        assert_eq!(*last_good(), Some((good.clone(), 480, 270)));
        let before = Some((good.clone(), 480, 270));
        let v8 = folder.join("SARC0000").join("v8.jpg");
        let p = asked(&v8, meta());
        assert_eq!(stand_in(&p, &flat, before.clone()), StoodIn::Before);
        assert_eq!(std::fs::read(&v8).unwrap(), b"street");
        assert_eq!(std::fs::read_to_string(v8.with_extension("json")).unwrap(), "{\"unix\": 1796747999, \"pct\": 10.89, \"de_antes\":true}");
        // Then a frame with a picture of the game: written over the stand-in,
        // its `.json` as any save's (the meta made again).
        save(p, Some((b"menu gone".to_vec(), 480, 270)));
        assert_eq!(std::fs::read(&v8).unwrap(), b"menu gone");
        assert_eq!(std::fs::read_to_string(v8.with_extension("json")).unwrap(), "{\"unix\": 1796747999, \"pct\": 10.89}");
        assert_eq!(*last_good(), Some((v8.clone(), 480, 270)));
        let v9 = folder.join("SARC0000").join("v9.jpg");
        assert_eq!(stand_in(&asked(&v9, None), &flat, before.clone()), StoodIn::Before);
        assert_eq!(std::fs::read_to_string(v9.with_extension("json")).unwrap(), "{\"de_antes\":true}");
        // None before: the frame found, as it was.
        let v10 = folder.join("SARC0000").join("v10.jpg");
        assert_eq!(stand_in(&asked(&v10, meta()), &flat, None), StoodIn::Flat);
        assert_eq!(std::fs::read(&v10).unwrap(), b"flat");
        assert_eq!(std::fs::read_to_string(v10.with_extension("json")).unwrap(), "{\"unix\": 1796747999, \"pct\": 10.89}");
        // The one before gone (trimmed away), or the very photo: the frame found.
        let v11 = folder.join("SARC0000").join("v11.jpg");
        assert_eq!(stand_in(&asked(&v11, None), &flat, Some((folder.join("gone.jpg"), 480, 270))), StoodIn::Flat);
        assert_eq!(std::fs::read(&v11).unwrap(), b"flat");
        assert_eq!(stand_in(&asked(&good, None), &flat, before.clone()), StoodIn::Flat);
        // Nowhere to write it: nothing.
        let blocked = folder.join("SARC0000").join("v8.jpg").join("v12.jpg");
        assert_eq!(stand_in(&asked(&blocked, None), &flat, None), StoodIn::Nothing);
        assert!(!blocked.exists());
        // A photo of the game is never one to stand in.
        save(Pending::new(folder.join("foto.jpg"), None, Options::GALLERY), Some((b"game".to_vec(), 1920, 1080)));
        assert_eq!(*last_good(), Some((v8.clone(), 480, 270)));
        let names: Vec<String> = std::fs::read_dir(folder.join("SARC0000")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(!names.iter().any(|n| n.ends_with(".new")), "{names:?}");
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(from_before("{}"), "{\"de_antes\":true}");
        assert_eq!(from_before("{\"unix\": 1}\n"), "{\"unix\": 1, \"de_antes\":true}");
        assert_eq!(from_before("not json"), "{\"de_antes\":true}");
    }
}
