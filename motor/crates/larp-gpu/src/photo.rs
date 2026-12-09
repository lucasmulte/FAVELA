//! The photo of a save: a small JPEG of the picture the title presents when a
//! save is confirmed, for the launcher to show beside the slot.
//!
//! The saves' module (`larp-hle`, `xgamesave`) asks with [`request`]; the next
//! frame presented is copied on the card into a readback buffer, as a frame
//! saved for `LARP_CAPTURE` is (`crate::capture`; frame generation steps aside
//! for that one frame and it is presented the old way), and the rest is done
//! by a thread of its own: the rows are mapped, made small (480 wide, the
//! shape of the picture kept), encoded ([`jpeg`]) and written to a temporary
//! file renamed into place. The title waits for none of it.
//!
//! No request outlives [`GIVE_UP`]: if no frame comes (a menu with no present,
//! a picture in a format not read) the photo is not taken, and the log says so.

mod jpeg;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

/// A request not served by a frame in this time is dropped.
const GIVE_UP: Duration = Duration::from_secs(20);
/// The picture's width: 480 (480 by 270 for a 16 by 9 picture).
const WIDTH: u32 = 480;
const QUALITY: u32 = 85;
/// How many photos stay in a folder: the newest by name's version number.
const KEPT: usize = 40;

static WANT: AtomicBool = AtomicBool::new(false);
/// The photo's place, when it was asked, and the text of the `.json` kept beside it (one line).
static PENDING: Mutex<Option<(PathBuf, Instant, Option<String>)>> = Mutex::new(None);

/// A photo of the next frame presented is to be saved at `path` (a `.jpg`; its
/// folder is made), and `meta` (one line of JSON) beside it as `<name>.json`,
/// the same name with the extension changed: what the launcher matches the photo
/// to the save by. A request still waiting is replaced by this one.
pub fn request(path: PathBuf, meta: Option<String>) {
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some((path, Instant::now(), meta));
    WANT.store(true, Ordering::Release);
}

/// Whether the frame being presented is to be read back for a photo. Called
/// once for a frame, the answer kept (a request may arrive meanwhile).
pub(crate) fn wanted() -> bool {
    if !WANT.load(Ordering::Acquire) {
        return false;
    }
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    match pending.as_ref() {
        Some((_, at, _)) if at.elapsed() < GIVE_UP => true,
        Some((path, ..)) => {
            tracing::warn!(path = %path.display(), "photo: no frame came in {} s: no photo of this save", GIVE_UP.as_secs());
            *pending = None;
            WANT.store(false, Ordering::Release);
            false
        }
        None => {
            WANT.store(false, Ordering::Release);
            false
        }
    }
}

/// How the pixels of a readback row are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pixels {
    Rgba8,
    Bgra8,
    Rgb10A2,
    Half4,
}

impl Pixels {
    /// By DXGI format number: the families `swap_format` presents.
    fn of(format: i32) -> Option<Pixels> {
        Some(match format {
            27..=32 => Pixels::Rgba8,
            87 | 90 | 91 => Pixels::Bgra8,
            23..=25 => Pixels::Rgb10A2,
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

/// The picture (`width` by `height`, rows `pitch` apart) as the JPEG of a photo,
/// with its size: none for a size of zero.
fn photo_of(rows: &[u8], pitch: usize, width: u32, height: u32, kind: Pixels) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || rows.len() < pitch * (height as usize - 1) + width as usize * kind.bytes() {
        return None;
    }
    let out_w = WIDTH.min(width);
    let out_h = ((u64::from(out_w) * u64::from(height) / u64::from(width)) as u32).max(1);
    let rgb = small(rows, pitch, width as usize, height as usize, kind, out_w as usize, out_h as usize);
    let jpeg = jpeg::encode(&rgb, out_w, out_h, QUALITY);
    (!jpeg.is_empty()).then_some(jpeg)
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

/// The frame's readback (`buffer`, copied and finished: the submission is
/// waited for) is the photo asked for: taken in hand by a thread of its own.
pub(crate) fn take(buffer: &ID3D12Resource, footprint: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT) {
    let Some((path, asked, meta)) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    WANT.store(false, Ordering::Release);
    let f = footprint.Footprint;
    let Some(kind) = Pixels::of(f.Format.0) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::warn!(format = f.Format.0, "photo: no photo; the picture is in a format not read (said once)");
        }
        return;
    };
    let (buffer, f) = (buffer.clone(), f);
    let work = move || {
        let mut data = std::ptr::null_mut();
        // SAFETY: the copy finished before this was called; the mapping spans the footprint's rows.
        let jpeg = unsafe {
            if buffer.Map(0, None, Some(&mut data)).is_err() {
                tracing::warn!(path = %path.display(), "photo: the picture could not be read");
                return;
            }
            let len = f.RowPitch as usize * f.Height as usize;
            let rows = std::slice::from_raw_parts(data.cast::<u8>(), len);
            let jpeg = photo_of(rows, f.RowPitch as usize, f.Width, f.Height, kind);
            buffer.Unmap(0, None);
            jpeg
        };
        let Some(jpeg) = jpeg else {
            tracing::warn!(path = %path.display(), "photo: the picture could not be made small");
            return;
        };
        match write(&path, &jpeg) {
            Ok(()) => {
                // The `.json` after the picture, in the same way: whole or not there.
                if let Some(meta) = &meta
                    && let Err(e) = write_as(&path.with_extension("json"), "json.new", meta.as_bytes())
                {
                    tracing::warn!(path = %path.display(), %e, "photo: the .json beside it was not written");
                }
                tracing::info!(
                path = %path.display(),
                bytes = jpeg.len(),
                after_ms = asked.elapsed().as_millis() as u64,
                "photo: of the save"
                );
            }
            Err(e) => tracing::warn!(path = %path.display(), %e, "photo: not written"),
        }
        if let Some(folder) = path.parent() {
            prune(folder);
        }
    };
    if let Err(e) = std::thread::Builder::new().name("favela-photo".into()).spawn(work) {
        tracing::warn!(%e, "photo: no thread for it");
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
        assert_eq!(Pixels::of(28), Some(Pixels::Rgba8));
        assert_eq!(Pixels::of(87), Some(Pixels::Bgra8));
        assert_eq!(Pixels::of(24), Some(Pixels::Rgb10A2));
        assert_eq!(Pixels::of(10), Some(Pixels::Half4));
        assert_eq!(Pixels::of(2), None);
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
        let jpeg = photo_of(&rows, pitch, w as u32, h as u32, Pixels::Bgra8).unwrap();
        let at = jpeg.windows(2).position(|p| p == [0xff, 0xc0]).unwrap();
        assert_eq!(u16::from_be_bytes([jpeg[at + 5], jpeg[at + 6]]), 270);
        assert_eq!(u16::from_be_bytes([jpeg[at + 7], jpeg[at + 8]]), 480);
        let small = small(&rows, pitch, w, h, Pixels::Bgra8, 480, 270);
        assert_eq!(small.len(), 480 * 270 * 3);
        assert_eq!(&small[..3], &[0, 0, 0]);
        assert_eq!(&small[(479 * 3)..(479 * 3 + 3)], &[255, 255, 255]);
        assert!(photo_of(&rows[..100], pitch, w as u32, h as u32, Pixels::Bgra8).is_none());
        assert!(photo_of(&rows, pitch, 0, 10, Pixels::Bgra8).is_none());
    }

    #[test]
    fn a_small_picture_is_not_made_larger() {
        let rows = vec![200u8; 64 * 4 * 36];
        let jpeg = photo_of(&rows, 64 * 4, 64, 36, Pixels::Rgba8).unwrap();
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
        request(std::env::temp_dir().join("larp-photo-never.jpg"), None);
        assert!(wanted());
        assert!(wanted(), "the same answer until a frame takes it");
        *PENDING.lock().unwrap() = Some((std::env::temp_dir().join("old.jpg"), Instant::now().checked_sub(GIVE_UP + Duration::from_secs(1)).unwrap(), None));
        assert!(!wanted());
        assert!(PENDING.lock().unwrap().is_none());
    }
}
