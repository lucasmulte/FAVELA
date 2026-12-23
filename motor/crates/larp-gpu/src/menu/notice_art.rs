//! The picture of an achievement's notice ([`super::toast`]): read from the
//! player's own copy on this PC, off the title's threads, and made ready
//! before the notice comes in; or a picture of our own in its place.
//!
//! FAVELA (20/12/2026), our own code (GPL-3.0-or-later, as the rest of the
//! engine). No official picture is part of the engine: the launcher keeps
//! them beside the names file (`icones/<id>.png`), fetched with the player's
//! own account. Without one, the notice shows [`scene`], a dusk drawn here.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use super::look::{self, Picture};

/// The picture's size in the notice, in points.
pub(super) const POINTS: (u32, u32) = (128, 72);
/// A sheet holds the picture at one, two and three pixels a point (1080p, 4K,
/// and the most a screen is scaled), so that none is drawn much reduced: the
/// card samples without smaller levels.
const LEVELS: [u32; 3] = [1, 2, 3];
/// The sheet's pixels: level three at the top, two and one under it. Always
/// the same, so that the next notice's picture goes into the same texture.
pub(super) const SHEET: (u32, u32) = (3 * POINTS.0, 5 * POINTS.1);
/// The most the notice waits for its picture once it is its turn.
pub(super) const MOST_WAIT: Duration = Duration::from_millis(1500);

/// A picture ready to draw: every level in one sheet, RGBA with the alpha
/// multiplied in. Two are the same only if they are the same one: what is
/// shown is compared at every step.
#[derive(Clone)]
pub(crate) struct Art(Arc<Vec<u8>>);

impl PartialEq for Art {
    fn eq(&self, other: &Art) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for Art {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Art({:p})", Arc::as_ptr(&self.0))
    }
}

/// Where level `k` (1 to 3) is in the sheet: its corner, in pixels.
fn corner(k: u32) -> (u32, u32) {
    match k {
        3 => (0, 0),
        2 => (0, 3 * POINTS.1),
        _ => (2 * POINTS.0, 3 * POINTS.1),
    }
}

impl Art {
    /// The sheet of `p`, which has the notice's shape at level three.
    fn of(p: &Picture) -> Art {
        let mut rgba = vec![0u8; (SHEET.0 * SHEET.1 * 4) as usize];
        for k in LEVELS {
            let (w, h) = (k * POINTS.0, k * POINTS.1);
            let level = look::resized(p, w, h);
            let (x, y) = corner(k);
            for row in 0..h {
                let from = (row * w * 4) as usize;
                let to = (((y + row) * SHEET.0 + x) * 4) as usize;
                rgba[to..to + (w * 4) as usize].copy_from_slice(&level.rgba[from..from + (w * 4) as usize]);
            }
        }
        Art(Arc::new(rgba))
    }

    /// No picture: of a notice that shows none.
    pub(super) fn none() -> Art {
        Art(Arc::new(Vec::new()))
    }

    pub(super) fn rgba(&self) -> &[u8] {
        &self.0
    }

    /// The part of the sheet (0 to 1) to draw at `scale` pixels a point: the
    /// smallest level with a pixel for each, half a pixel in (a neighbour
    /// never bleeds in).
    pub(super) fn part(scale: f32) -> egui::Rect {
        let k = LEVELS.into_iter().find(|&k| k as f32 + 0.01 >= scale).unwrap_or(3);
        let (x, y) = corner(k);
        let at = |px: f32, py: f32| egui::pos2(px / SHEET.0 as f32, py / SHEET.1 as f32);
        egui::Rect::from_min_max(
            at(x as f32 + 0.5, y as f32 + 0.5),
            at((x + k * POINTS.0) as f32 - 0.5, (y + k * POINTS.1) as f32 - 0.5),
        )
    }
}

/// How the picture of a notice was had (the log's word for it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Had {
    /// The achievement's own picture.
    Own,
    /// No such file (never fetched, or no account).
    Missing,
    /// A file that is no PNG, cut short or past the limits.
    Unreadable,
    /// Not read in [`MOST_WAIT`].
    Late,
}

/// `p` in the notice's shape at level three. A wide picture fills it, what is
/// past the edges cut; a square one (FAVELA's own emblems) is kept whole, its
/// own ground's colour on both sides.
fn shaped(p: &Picture) -> Picture {
    let (w, h) = p.size;
    let (to_w, to_h) = (3 * POINTS.0, 3 * POINTS.1);
    let pixel = |x: u32, y: u32| ((y * w + x) * 4) as usize;
    if w * 10 >= h * 14 {
        // The middle part of the shape wanted.
        let (cut_w, cut_h) = if w * to_h >= h * to_w { ((h * to_w / to_h).max(1), h) } else { (w, (w * to_h / to_w).max(1)) };
        let (x0, y0) = ((w - cut_w) / 2, (h - cut_h) / 2);
        let mut rgba = Vec::with_capacity((cut_w * cut_h * 4) as usize);
        for y in y0..y0 + cut_h {
            rgba.extend_from_slice(&p.rgba[pixel(x0, y)..pixel(x0, y) + (cut_w * 4) as usize]);
        }
        return look::resized(&Picture { size: (cut_w, cut_h), rgba }, to_w, to_h);
    }
    let part_w = (to_h * w / h).clamp(1, to_w);
    let small = look::resized(p, part_w, to_h);
    let x0 = (to_w - part_w) / 2;
    // The ground: its corners' colour, into which its edges fade (the edge
    // itself repeated would draw stripes where the emblem touches it).
    const FADE: f32 = 14.0;
    let at = |x: u32, y: u32, c: usize| f32::from(small.rgba[((y * part_w + x) * 4) as usize + c]);
    let ground: [f32; 4] =
        std::array::from_fn(|c| (at(0, 0, c) + at(part_w - 1, 0, c) + at(0, to_h - 1, c) + at(part_w - 1, to_h - 1, c)) / 4.0);
    let mut rgba = Vec::with_capacity((to_w * to_h * 4) as usize);
    for y in 0..to_h {
        for x in 0..to_w {
            let inner = (i64::from(x) - i64::from(x0)).clamp(0, i64::from(part_w) - 1) as u32;
            // How far in from the picture's side edges; 0 past them.
            let past = x < x0 || x >= x0 + part_w;
            let deep = if past { 0.0 } else { (inner.min(part_w - 1 - inner) as f32 / FADE).min(1.0) };
            rgba.extend((0..4).map(|c| (ground[c] + (at(inner, y, c) - ground[c]) * deep).round() as u8));
        }
    }
    Picture { size: (to_w, to_h), rgba }
}

/// Whether `name` may be a picture's file name: letters, digits, dots in the
/// middle and hyphens (never a way out of the folder).
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.contains("..")
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// The picture `name` of `folder`, read and made ready here.
fn read(folder: &Path, name: &str) -> Result<Art, Had> {
    if !plain_name(name) {
        return Err(Had::Missing);
    }
    let path = folder.join(format!("{name}.png"));
    if !path.is_file() {
        return Err(Had::Missing);
    }
    look::file(&path).and_then(look::png).map(|p| Art::of(&shaped(&p))).ok_or(Had::Unreadable)
}

/// [`Reading::ready`] once, for a notice told once.
#[cfg(test)]
pub(super) fn ready(folder: Option<PathBuf>, name: &str, most: Duration) -> (Art, Had) {
    Reading::default().ready(folder, name, most)
}

/// The reading of one notice's picture. One that came late is kept: asked for
/// again (the notice waited for the menu, or was cut short by it), what it
/// read is there.
#[derive(Default)]
pub(super) struct Reading(Option<Receiver<Result<Art, Had>>>);

impl Reading {
    /// The picture of the notice of `name` in `folder`, ready to draw, and
    /// how it was had: the achievement's own, waited for at most `most`, else
    /// ours. Called on the notices' thread; the file is read on one of its
    /// own, so a slow disk delays the notice by `most` and no more.
    pub(super) fn ready(&mut self, folder: Option<PathBuf>, name: &str, most: Duration) -> (Art, Had) {
        let ours = if name == crate::achievements::PLATINUM { moonlit } else { scene };
        let Some(folder) = folder else { return (ours(), Had::Missing) };
        let name = name.to_owned();
        match self.within(most, move || read(&folder, &name)) {
            Ok(art) => (art, Had::Own),
            Err(why) => (ours(), why),
        }
    }

    /// What `read` (or the reading still going from before) gives in `most`,
    /// on a thread of its own.
    fn within(&mut self, most: Duration, read: impl FnOnce() -> Result<Art, Had> + Send + 'static) -> Result<Art, Had> {
        let rx = match self.0.take() {
            Some(rx) => rx,
            None => {
                let (tx, rx) = channel();
                let spawned = std::thread::Builder::new().name("favela-achievement-art".into()).spawn(move || {
                    let _ = tx.send(read());
                });
                if spawned.is_err() {
                    return Err(Had::Late);
                }
                rx
            }
        };
        match rx.recv_timeout(most) {
            Ok(got) => got,
            Err(RecvTimeoutError::Timeout) => {
                self.0 = Some(rx);
                Err(Had::Late)
            }
            // (The reader panicked: a file it could not take.)
            Err(RecvTimeoutError::Disconnected) => Err(Had::Unreadable),
        }
    }
}

/// Our own picture for an achievement with none: a dusk over a hillside of
/// small houses with their windows lit (the cup is drawn over it by the
/// notice). Drawn once a run.
pub(super) fn scene() -> Art {
    static SCENE: OnceLock<Art> = OnceLock::new();
    SCENE.get_or_init(|| Art::of(&drawn())).clone()
}

/// Ours for the platinum with no picture beside: the same hillside by
/// moonlight. Drawn once a run.
pub(super) fn moonlit() -> Art {
    static MOONLIT: OnceLock<Art> = OnceLock::new();
    MOONLIT
        .get_or_init(|| {
            let mut p = drawn();
            for c in p.rgba.chunks_exact_mut(4) {
                let light = 0.3 * f32::from(c[0]) + 0.59 * f32::from(c[1]) + 0.11 * f32::from(c[2]);
                // (From night blue to near white, by how light it was.)
                for (to, (dark, bright)) in c.iter_mut().zip([(14.0, 226.0), (20.0, 236.0), (44.0, 252.0)]) {
                    *to = (dark + (bright - dark) * (light / 215.0).powf(1.25)).clamp(0.0, 255.0) as u8;
                }
            }
            Art::of(&p)
        })
        .clone()
}

/// [`scene`]'s picture, at level three.
fn drawn() -> Picture {
    const NIGHT: [f32; 3] = [38.0, 26.0, 52.0];
    const ROSE: [f32; 3] = [150.0, 74.0, 92.0];
    const AMBER: [f32; 3] = [243.0, 165.0, 108.0];
    const HILL_FAR: [f32; 3] = [74.0, 42.0, 66.0];
    const HILL: [f32; 3] = [34.0, 24.0, 40.0];
    const LIT: [f32; 3] = [255.0, 206.0, 146.0];
    let (w, h) = (3 * POINTS.0, 3 * POINTS.1);
    let (fw, fh) = (w as f32, h as f32);
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
        let t = t.clamp(0.0, 1.0);
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
    };
    let mut rgb = vec![[0.0f32; 3]; (w * h) as usize];
    let sun = (fw * 0.5, fh * 0.50);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let t = py / (fh * 0.78);
            let mut c = if t < 0.55 { mix(NIGHT, ROSE, t / 0.55) } else { mix(ROSE, AMBER, (t - 0.55) / 0.45) };
            let far = (px - sun.0).hypot(py - sun.1);
            c = mix(c, AMBER, 0.55 * (1.0 - far / (fh * 0.75)).clamp(0.0, 1.0));
            // The far hill.
            let top = fh * (0.66 - 0.10 * (px / fw * 5.2 + 0.6).sin() - 0.03 * (px / fw * 13.0).sin());
            c = mix(c, HILL_FAR, py - top);
            rgb[(y * w + x) as usize] = c;
        }
    }
    // The houses, in three rows down the slope, each a box and its window.
    for row in 0..3u32 {
        let size = 24.0 + row as f32 * 6.0;
        let shade = mix(HILL_FAR, HILL, 0.45 + row as f32 * 0.27);
        for n in 0..(fw / size) as u32 + 2 {
            let wobble = ((n * 37 + row * 53) % 11) as f32;
            let left = n as f32 * size - row as f32 * 9.0;
            let top = fh * (0.70 + row as f32 * 0.10) - wobble * 1.3 + 8.0 * (left / fw * 6.0 + 0.6).sin();
            let body = mix(shade, ROSE, if (n + row).is_multiple_of(3) { 0.22 } else { 0.06 });
            let window = (left + size * 0.34, top + size * 0.24, size * 0.26, size * 0.24);
            let lit = (n * 7 + row * 5) % 4 != 1;
            for y in top.max(0.0) as u32..h {
                for x in left.max(0.0) as u32..((left + size - 1.5).max(0.0) as u32).min(w) {
                    let (px, py) = (x as f32, y as f32);
                    let in_window = px >= window.0 && px < window.0 + window.2 && py >= window.1 && py < window.1 + window.3;
                    rgb[(y * w + x) as usize] = match (in_window, lit) {
                        (true, true) => LIT,
                        (true, false) => mix(body, NIGHT, 0.6),
                        _ => body,
                    };
                }
            }
        }
    }
    let rgba = rgb.iter().flat_map(|c| [c[0] as u8, c[1] as u8, c[2] as u8, 255]).collect();
    Picture { size: (w, h), rgba }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A made-up picture (none of the title's): rings of colour, `w` by `h`.
    pub(in crate::menu) fn made_up(path: &Path, w: u32, h: u32) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                let ring = ((u - 0.5).hypot((v - 0.5) * h as f32 / w as f32) * 18.0) as u32 % 2;
                let c = if ring == 0 { [(40.0 + 150.0 * u) as u8, 150, (90.0 + 150.0 * v) as u8] } else { [18, 40, 70] };
                rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
    }

    pub(in crate::menu) fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("favela-arte-{name}-{}", std::process::id()))
    }

    #[test]
    fn a_arte_da_conquista_vem_pronta_ou_a_nossa_entra_no_lugar() {
        let dir = folder("pronta");
        made_up(&dir.join("3.png"), 1920, 1080);
        made_up(&dir.join("favela.menu-do-motor.png"), 250, 250);
        std::fs::write(dir.join("4.png"), b"\x89PNG\r\n\x1a\ncortado").unwrap();
        let get = |name: &str| ready(Some(dir.clone()), name, Duration::from_secs(60));
        let (own, had) = get("3");
        assert_eq!(had, Had::Own);
        assert_eq!(own.rgba().len(), (SHEET.0 * SHEET.1 * 4) as usize);
        assert!(own != scene());
        assert_eq!(get("favela.menu-do-motor").1, Had::Own);
        // The platinum without its file: not the others' picture.
        let (art, had) = get(crate::achievements::PLATINUM);
        assert!(had == Had::Missing && art == moonlit() && art.rgba() != scene().rgba());
        // Never a hole: ours, and why.
        for (name, why) in [("13", Had::Missing), ("4", Had::Unreadable), ("../3", Had::Missing), ("", Had::Missing), ("a/b", Had::Missing)] {
            let (art, had) = get(name);
            assert_eq!((had, art == scene()), (why, true), "{name}");
        }
        assert_eq!(ready(None, "3", MOST_WAIT).1, Had::Missing);
        assert!(scene().rgba().chunks_exact(4).take((SHEET.0 * 3 * POINTS.1) as usize).all(|p| p[3] == 255), "ours has no hole");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_espera_pela_arte_e_limitada() {
        let began = std::time::Instant::now();
        let (hold, held) = channel::<()>();
        let mut reading = Reading::default();
        let got = reading.within(Duration::from_millis(50), move || {
            let _ = held.recv();
            Ok(Art(Arc::new(vec![1])))
        });
        assert_eq!(got.err(), Some(Had::Late));
        assert!(began.elapsed() < Duration::from_secs(20));
        drop(hold);
        // Asked for again: what was late is there, not read anew.
        let late = reading.within(Duration::from_secs(60), || Err(Had::Missing));
        assert_eq!(late.map(|art| art.rgba().to_vec()), Ok(vec![1]));
        assert_eq!(reading.within(Duration::from_secs(60), || panic!("de propósito")).err(), Some(Had::Unreadable));
    }

    /// `w` by `h`, red where `rim` says and blue elsewhere.
    fn flat(w: u32, h: u32, rim: impl Fn(u32, u32) -> bool) -> Picture {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(if rim(x, y) { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
            }
        }
        Picture { size: (w, h), rgba }
    }

    #[test]
    fn larga_preenche_e_quadrada_fica_inteira() {
        let (w, h) = (3 * POINTS.0, 3 * POINTS.1);
        let red = |p: &Picture, x: u32, y: u32| p.rgba[((y * w + x) * 4) as usize];
        // A square one: its red rim is still there at the top and the bottom.
        let square = shaped(&flat(100, 100, |_, y| !(10..90).contains(&y)));
        assert_eq!(square.size, (w, h));
        assert!(red(&square, w / 2, 2) == 255 && red(&square, w / 2, h - 3) == 255 && red(&square, w / 2, h / 2) == 0);
        // Its sides are one colour, the corners', with no stripe of its edges.
        let side = shaped(&flat(100, 100, |x, y| (x < 50) == (40..60).contains(&y)));
        assert!((1..h).all(|y| side.rgba[((y * w + 5) * 4) as usize..][..4] == side.rgba[5 * 4..][..4]));
        // One wider than the notice: filled, its sides cut.
        let wide = shaped(&flat(300, 100, |x, _| !(30..270).contains(&x)));
        assert_eq!(wide.size, (w, h));
        assert!(red(&wide, 1, h / 2) == 0 && red(&wide, w - 2, h / 2) == 0);
        // Each level is picked for its scale and stays in the sheet.
        for (scale, across) in [(1.0, 128.0), (1.34, 256.0), (2.0, 256.0), (3.0, 384.0)] {
            let part = Art::part(scale);
            assert!((part.width() * SHEET.0 as f32 - (across - 1.0)).abs() < 0.01, "{scale} {part:?}");
            assert!(part.min.x > 0.0 && part.min.y > 0.0 && part.max.x < 1.0 && part.max.y < 1.0);
        }
    }
}
