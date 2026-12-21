//! FAVELA (20/12/2026): the pictures of the loading screen, one after
//! another, each with its tip in the lower right corner (`super::super::telas`
//! has ours, the tips and the times). Only where the screen is the loading
//! screen of a whole monitor (`Layout::tab`): the small square one keeps its
//! one picture.
//!
//! Whose: the player's wide ones, if there are any (`LARP_SPLASH_IMAGE_WIDE`
//! or `tela-de-carga.png`, and every PNG in the folder `telas` of the menu's
//! art), and then only them; else ours, with the picture the launcher names
//! (`LARP_SPLASH_IMAGE`) first where it is large enough for the screen, and
//! last where it is not (blown up it is soft).
//!
//! A picture is made ready for the screen's size on a thread of its own
//! before its turn: the screen's thread goes on with the bar and Esc. Giving
//! way is a few whole paints every [`telas::EACH`], never a steady motion:
//! the processor is the pipelines'.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;

use super::super::telas;
use super::{Frame, Picture, background, channels, measure, mix, pack, text, tint};

/// Where a picture is read from.
#[derive(Debug, Clone, PartialEq)]
enum Origin {
    File(PathBuf),
    /// One of ours, by its place in [`telas::OURS`].
    Ours(usize),
}

impl Origin {
    fn name(&self) -> String {
        match self {
            Origin::File(p) => p.display().to_string(),
            Origin::Ours(n) => format!("FAVELA: {}", telas::OURS[*n].0),
        }
    }

    fn read(&self) -> Option<Picture> {
        let ((width, height), rgba) = match self {
            Origin::File(p) => crate::menu::picture(p)?,
            Origin::Ours(n) => crate::menu::picture_of(telas::OURS[*n].1)?,
        };
        Some(Picture { width, height, rgba })
    }
}

/// The PNGs in the folder `telas` of the menu's art `folder`, by their names.
fn in_folder(folder: &Path) -> Vec<PathBuf> {
    const MOST: usize = 24;
    let Ok(all) = std::fs::read_dir(folder.join("telas")) else { return Vec::new() };
    let png = |p: &PathBuf| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
    let mut all: Vec<PathBuf> = all.filter_map(|e| Some(e.ok()?.path())).filter(png).collect();
    all.sort();
    all.truncate(MOST);
    all
}

/// The pictures to go through on a screen `height` high: `wide`, the
/// player's; `named`, the launcher's with how high it is.
fn order(wide: Vec<PathBuf>, named: Option<(PathBuf, u32)>, height: u32) -> Vec<Origin> {
    if !wide.is_empty() {
        return wide.into_iter().map(Origin::File).collect();
    }
    let mut all: Vec<Origin> = (0..telas::OURS.len()).map(Origin::Ours).collect();
    if let Some((path, high)) = named {
        let at = if high * 3 >= height * 2 { 0 } else { all.len() };
        all.insert(at, Origin::File(path));
    }
    all
}

type Pixels = Arc<Vec<u32>>;

/// The pictures of one screen, or of the card.
pub(super) struct Slides {
    face: &'static str,
    steps: u32,
    /// None until the first is made, for the size it is made for.
    of: Option<((i32, i32), Vec<Origin>)>,
    /// The picture shown (the how manieth), since when, and the next.
    now: Option<(usize, Pixels, Instant)>,
    next: Option<(usize, Pixels)>,
    making: Option<(usize, Receiver<Option<Vec<u32>>>)>,
    /// Since when it gives way, and how far it was drawn.
    giving: Option<(Instant, u32)>,
}

impl Slides {
    /// None with the switch off or the square screen asked for.
    pub(super) fn new(face: &'static str, steps: u32) -> Option<Slides> {
        (super::super::loading_style() && telas::on(std::env::var("LARP_SPLASH_TELAS").ok().as_deref())).then_some(Slides {
            face,
            steps,
            of: None,
            now: None,
            next: None,
            making: None,
            giving: None,
        })
    }

    /// The first picture, with its tip, for a screen of `size`, into `back`
    /// (a new frame's background); a frame made anew for another size starts
    /// from the picture it was on. False (nothing done) where the screen is
    /// no loading screen.
    pub(super) fn begin(&mut self, size: (i32, i32), back: &mut Vec<u32>) -> bool {
        if !super::super::layout(size.0, size.1).tab {
            return false;
        }
        if self.of.as_ref().is_none_or(|(s, _)| *s != size) {
            let wide: Vec<PathBuf> = super::wide_picture().into_iter().chain(crate::menu::draw::art_folder().map(|d| in_folder(&d)).unwrap_or_default()).collect();
            let named = std::env::var_os("LARP_SPLASH_IMAGE").filter(|v| !v.is_empty()).map(PathBuf::from);
            let named = named.and_then(|p| Some((crate::menu::picture(&p)?.0.1, p))).map(|(high, p)| (p, high));
            let all = order(wide, named, size.1.max(0) as u32);
            let names: Vec<String> = all.iter().map(Origin::name).collect();
            tracing::info!(target: "larp_gpu::host", pictures = names.join("; "), "splash: the loading screen's pictures, one after another (LARP_SPLASH_TELAS=0: one alone)");
            self.of = Some((size, all));
            (self.next, self.making, self.giving) = (None, None, None);
        }
        let n = self.now.as_ref().map_or(0, |(n, _, _)| *n);
        let Some((_, all)) = &self.of else { return false };
        // (One that cannot be read: the next of them.)
        let cold = super::super::COLD.load(std::sync::atomic::Ordering::Relaxed);
        let made = (n..n + all.len()).find_map(|n| Some((n, make(&all[n % all.len()], size, self.face, telas::tip(n, cold))?)));
        let Some((n, px)) = made else { return false };
        *back = px.clone();
        self.now = Some((n, Arc::new(px), Instant::now()));
        true
    }

    /// Goes on at `now`: true if `back` changed (all of it is to be painted).
    pub(super) fn go_on(&mut self, now: Instant, back: &mut [u32]) -> bool {
        let Some((size, all)) = &self.of else { return false };
        let Some((n, shown, since)) = &self.now else { return false };
        if shown.len() != back.len() {
            return false;
        }
        if let Some((at, so_far)) = &mut self.giving {
            let Some((next, px)) = &self.next else {
                self.giving = None;
                return false;
            };
            let calm = super::super::CALM.load(std::sync::atomic::Ordering::Relaxed);
            let far = telas::far(now.duration_since(*at), self.steps, calm);
            if far == *so_far {
                return false;
            }
            *so_far = far;
            telas::between(shown, px, far, back);
            if far >= 256 {
                self.now = Some((*next, px.clone(), now));
                (self.next, self.giving) = (None, None);
            }
            return true;
        }
        let stayed = now.duration_since(*since);
        if self.next.is_none() && self.making.is_none() && stayed + telas::AHEAD >= telas::EACH {
            let (next, size, face) = (n + 1, *size, self.face);
            let from = all[next % all.len()].clone();
            let tip = telas::tip(next, super::super::COLD.load(std::sync::atomic::Ordering::Relaxed));
            let (tell, told) = channel();
            let made = std::thread::Builder::new().name("larp-splash-tela".into()).spawn(move || {
                let _ = tell.send(make(&from, size, face, tip));
            });
            if made.is_ok() {
                self.making = Some((next, told));
            }
        }
        if let Some((next, told)) = &self.making {
            match told.try_recv() {
                Ok(Some(px)) if px.len() == back.len() => {
                    self.next = Some((*next, Arc::new(px)));
                    self.making = None;
                }
                // (Not to be read, or made for another size: this one stays another turn.)
                Ok(_) | Err(TryRecvError::Disconnected) => {
                    let again = *next;
                    self.making = None;
                    if let Some((n, _, since)) = &mut self.now {
                        (*n, *since) = (again, now);
                    }
                    return false;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if stayed >= telas::EACH && self.next.is_some() {
            // (Its first step is nothing of the next one yet.)
            self.giving = Some((now, 0));
        }
        false
    }
}

/// The picture of `from` filling a screen of `size`, with the shade and the
/// tab's ground of its layout and `tip` (a key of the locales) on it.
fn make(from: &Origin, size: (i32, i32), face: &str, tip: &str) -> Option<Vec<u32>> {
    let picture = from.read()?;
    let mut frame = Frame::with(size.0, size.1, face, background(size.0, size.1, Some(&picture)))?;
    let back = std::mem::take(&mut frame.back);
    frame.pixels().copy_from_slice(&back);
    drop(back);
    draw_tip(&mut frame, larp_core::i18n::text("splash.tip"), larp_core::i18n::text(tip));
    Some(frame.pixels().to_vec())
}

/// The tip's lines are this wide at the most, its room round them, in units.
const WIDE: f32 = 420.0;
const ROOM: [f32; 2] = [18.0, 12.0];

/// `tip` under its small word `head`, on a dark ground in the lower right
/// corner, its foot in line with the tab's. Its ground (left, top, right, bottom).
fn draw_tip(frame: &mut Frame, head: &str, tip: &str) -> [i32; 4] {
    let (w, h) = (frame.width, frame.height);
    let lay = super::super::layout(w, h);
    let u = lay.unit;
    let dc = frame.dc;
    let head_high = (16.0 * u).round() as i32;
    let mut lines = RECT { left: 0, top: 0, right: (WIDE * u) as i32, bottom: 0 };
    let mut wide: Vec<u16> = tip.encode_utf16().collect();
    // SAFETY: our memory device and font, a text of its length, our rectangle.
    unsafe {
        let old = SelectObject(dc, frame.fonts.tip.into());
        DrawTextW(dc, &mut wide, &mut lines, DT_WORDBREAK | DT_NOPREFIX | DT_CALCRECT);
        SelectObject(dc, old);
    }
    let words = (lines.right.max(measure(dc, frame.fonts.small, head)), lines.bottom);
    let (rx, ry) = ((ROOM[0] * u) as i32, (ROOM[1] * u) as i32);
    let foot = lay.ground()[3].round() as i32;
    let right = w - (36.0 * u).round() as i32;
    let ground = [right - words.0 - 2 * rx, foot - words.1 - head_high - 2 * ry, right, foot];
    let [l, t, r, b] = ground;
    let px = frame.pixels();
    for y in t.max(0)..b.min(h) {
        for q in &mut px[(y * w + l.max(0)) as usize..(y * w + r.min(w)) as usize] {
            *q = pack(mix(channels(*q), tint::GROUND, 0.72));
        }
    }
    // The amber line at its right, as the tab has at its left.
    let amber = r - (3.0 * u).max(2.0).round() as i32;
    for y in t.max(0)..b.min(h) {
        for q in &mut px[(y * w + amber.max(0)) as usize..(y * w + r.min(w)) as usize] {
            *q = pack(tint::AMBER.map(f32::from));
        }
    }
    text(dc, frame.fonts.small, tint::AMBER, head, RECT { left: l + rx, top: t + ry, right: r - rx, bottom: t + ry + head_high }, DT_LEFT);
    let mut at = RECT { left: l + rx, top: t + ry + head_high, right: r - rx + 2, bottom: b };
    // SAFETY: as above.
    unsafe {
        let old = SelectObject(dc, frame.fonts.tip.into());
        SetTextColor(dc, super::colour(tint::TEXT));
        DrawTextW(dc, &mut wide, &mut at, DT_WORDBREAK | DT_NOPREFIX);
        SelectObject(dc, old);
        let _ = GdiFlush();
    }
    ground
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_players_pictures_come_alone_and_a_small_one_last() {
        let file = |n: &str| Origin::File(PathBuf::from(n));
        let mine = vec![PathBuf::from("a.png"), PathBuf::from("b.png")];
        assert_eq!(order(mine, Some(("c.png".into(), 2160)), 1080), [file("a.png"), file("b.png")]);
        let ours: Vec<Origin> = (0..telas::OURS.len()).map(Origin::Ours).collect();
        assert_eq!(order(Vec::new(), None, 1080), ours);
        assert_eq!(order(Vec::new(), Some(("c.png".into(), 1080)), 1440)[0], file("c.png"));
        assert_eq!(*order(Vec::new(), Some(("c.png".into(), 480)), 1080).last().unwrap(), file("c.png"), "blown up it is soft");
    }

    /// A picture stays, gives way in its steps to the next (made meanwhile on
    /// its thread), and that one stays.
    #[test]
    fn a_picture_stays_then_gives_way_to_the_next() {
        let t0 = Instant::now();
        let size = (4, 2);
        let mut s = Slides {
            face: "Segoe UI",
            steps: telas::STEPS_CARD,
            of: Some((size, vec![Origin::Ours(0), Origin::Ours(1)])),
            now: Some((0, Arc::new(vec![0x0000_0000; 8]), t0)),
            next: Some((1, Arc::new(vec![0x00ff_ffff; 8]))),
            making: None,
            giving: None,
        };
        let mut back = vec![0u32; 8];
        assert!(!s.go_on(t0 + Duration::from_secs(13), &mut back));
        let begins = t0 + telas::EACH;
        assert!(!s.go_on(begins, &mut back), "it only begins");
        let mut paints = 0;
        for ms in (0..1200).step_by(16) {
            if s.go_on(begins + Duration::from_millis(ms), &mut back) {
                paints += 1;
            }
            if s.next.is_none() {
                break;
            }
        }
        assert_eq!(paints, telas::STEPS_CARD, "a paint for each step");
        assert_eq!(back, vec![0x00ff_ffff; 8]);
        assert_eq!(s.now.as_ref().map(|n| n.0), Some(1));
        assert!(!s.go_on(begins + Duration::from_secs(3), &mut back), "and stays");
    }

    /// The tip is in its corner, clear of the tab, at every size, whatever
    /// its words (the longest of each language).
    #[test]
    fn the_tip_is_clear_of_the_tab() {
        for (w, h) in [(1280, 720), (1280, 800), (1920, 1080), (3440, 1440), (3840, 2160)] {
            let lay = super::super::super::Layout::of(w, h, true);
            assert!(lay.tab);
            let most = (WIDE + 2.0 * ROOM[0]) * lay.unit;
            let left = w as f32 - 36.0 * lay.unit - most;
            assert!(left > lay.ground()[2] + 8.0 * lay.unit, "{w}x{h}: {left} {}", lay.ground()[2]);
        }
    }

    /// The loading screen's pictures with their tips and what it says as it
    /// loads, and one giving way, to `LARP_SPLASH_PNG_DIR`.
    #[test]
    #[ignore = "draws with GDI into memory; writes PNGs; no title"]
    fn the_loading_screen_is_drawn_off_screen() {
        let Some(dir) = std::env::var_os("LARP_SPLASH_PNG_DIR").map(PathBuf::from) else { return };
        std::fs::create_dir_all(&dir).unwrap();
        let (_font, face) = super::super::face();
        let save = |name: &str, (w, h): (i32, i32), px: &[u32]| {
            let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            let file = std::fs::File::create(dir.join(name)).unwrap();
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&rgb).unwrap();
        };
        let view = |part: &'static str, cold: bool| super::super::super::View {
            said: larp_core::i18n::text(part),
            count: "21.108 / 60.621".into(),
            bar: super::super::super::Bar::Share(21_108, 60_621),
            times: Some(format!("{} · {}", super::super::super::says_left(Some(212)), super::super::super::says_elapsed(95))),
            skip: Some(larp_core::i18n::text("splash.esc_background")),
            note: Some(larp_core::i18n::text(if cold { "splash.reason_cold" } else { "splash.reason_newdriver" }).into()),
            cpu: Some(super::super::super::says_cpu(100)),
            linha: None,
        };
        for (tag, size, first) in [("pt-BR", (1920, 1080), 0), ("en", (1920, 1080), 1), ("pt-BR", (1280, 720), 2), ("pt-BR", (3440, 1440), 0), ("pt-BR", (3840, 2160), 1)] {
            larp_core::i18n::set_language(Some(tag));
            let mut made = Vec::new();
            for n in 0..3usize {
                let k = (first + n) % 3;
                let began = Instant::now();
                let px = make(&Origin::Ours(k), size, face, telas::tip(n, true)).expect("drawn");
                println!("TELA\t{tag}\t{}x{}\t{}\tfeita em {} ms", size.0, size.1, telas::OURS[k].0, began.elapsed().as_millis());
                let mut frame = Frame::with(size.0, size.1, face, px.clone()).unwrap();
                super::super::draw(&mut frame, &view("splash.part1", true), [0, 0, size.0, size.1]);
                if n == 0 || size == (1920, 1080) {
                    save(&format!("{tag}-{}x{}-{}.png", size.0, size.1, telas::OURS[k].0), size, frame.pixels());
                }
                made.push(px);
            }
            if size == (1920, 1080) {
                let mut mid = vec![0u32; made[0].len()];
                telas::between(&made[0], &made[1], 128, &mut mid);
                let mut frame = Frame::with(size.0, size.1, face, mid).unwrap();
                super::super::draw(&mut frame, &view("splash.part2", false), [0, 0, size.0, size.1]);
                save(&format!("{tag}-transicao.png"), size, frame.pixels());
            }
        }
        larp_core::i18n::set_language(Some("en"));
    }
}
