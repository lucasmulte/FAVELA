//! 23/12: the column at the right of the list: what the chosen option does,
//! in larger words, under the picture of the level it is on now (the
//! launcher's comparison pictures: one scene from one camera, a picture for
//! each level). Another level, or another option, comes in over the one
//! before.
//!
//! The pictures are the very files the launcher has, `name-level.jpg` (or
//! `.png`) in `ajudas` of the menu's folder of art; what each option shows is
//! `larp-hle`'s to say ([`Side`]). None is read, decoded or made to size by
//! who draws the frame: a thread of ours does it, one picture asked for at a
//! time, and is gone a few seconds after the menu closes. The card has one
//! texture, with a place for the picture shown and one for the picture
//! before. Without the files the column has its words alone.
//!
//! Our own code (GPL-3.0-or-later).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};

use super::look::{self, Ink, Picture, colour};
use super::{Icon, Screen, jpeg};

/// What the column says besides the chosen line's own words.
#[derive(Debug, Clone, PartialEq)]
pub struct Side {
    /// The tab's own picture, over the words of an option with no photo.
    pub icon: Icon,
    pub photo: Option<Photo>,
}

/// The comparison picture of the chosen option.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Photo {
    /// Its set of pictures, by their files' name before the level.
    pub set: String,
    /// The levels there are, from the least to the most: each one's file
    /// name and its word on the screen.
    pub levels: Vec<(String, String)>,
    /// The level shown.
    pub at: usize,
    /// The option is on it (else the level is only an example: the game's own
    /// value is not known, or it is no level of a scale).
    pub known: bool,
    /// Where the picture is from.
    pub note: String,
}

impl Photo {
    fn file(&self, level: usize) -> Option<String> {
        self.levels.get(level).map(|(name, _)| format!("{}-{name}", self.set))
    }
}

/// The pictures' folder: `LARP_AJUDAS_ART`, else `ajudas` in the menu's.
fn folder() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LARP_AJUDAS_ART").filter(|v| !v.is_empty()) {
        return Some(dir.into());
    }
    Some(super::draw::art_folder()?.join("ajudas"))
}

/// The pictures there are, by their files' names without the ending: the
/// folder is looked at once a run.
static THERE: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let names = |dir: PathBuf| -> HashSet<String> {
        let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
        files
            .filter_map(|f| {
                let name = f.file_name().into_string().ok()?;
                let name = name.strip_suffix(".jpg").or_else(|| name.strip_suffix(".png"))?;
                Some(name.to_owned())
            })
            .collect()
    };
    folder().map(names).unwrap_or_default()
});

/// Whether the set has the picture of every level (one with a level missing
/// is not shown: there would be nothing to compare).
pub fn whole<'a>(set: &str, levels: impl IntoIterator<Item = &'a str>) -> bool {
    levels.into_iter().all(|level| THERE.contains(&format!("{set}-{level}")))
}

/// Where the set is from, by the list beside the pictures (`origem.tsv`:
/// `criada`, made to explain, or `jogo`, of the game).
pub fn origin(set: &str) -> Option<&'static str> {
    static LIST: LazyLock<String> =
        LazyLock::new(|| folder().and_then(|f| std::fs::read_to_string(f.join("origem.tsv")).ok()).unwrap_or_default());
    LIST.trim_start_matches('\u{FEFF}').lines().find_map(|l| {
        let mut words = l.split('\t');
        (words.next() == Some(set)).then(|| words.next()).flatten().map(str::trim)
    })
}

/// `p` made `w` by `h`: the mean of what each pixel covers, or a smooth
/// larger one.
fn to_size(p: &Picture, w: u32, h: u32) -> Picture {
    if p.size.0 >= w && p.size.1 >= h {
        return look::resized(p, w, h);
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let place = |at: u32, of: u32, from: u32| {
        let x = ((at as f32 + 0.5) * from as f32 / of as f32 - 0.5).clamp(0.0, (from - 1) as f32);
        (x as u32, (x as u32 + 1).min(from - 1), x.fract())
    };
    let texel = |x: u32, y: u32, c: usize| f32::from(p.rgba[((y * p.size.0 + x) * 4) as usize + c]);
    for y in 0..h {
        let (y0, y1, fy) = place(y, h, p.size.1);
        for x in 0..w {
            let (x0, x1, fx) = place(x, w, p.size.0);
            for c in 0..4 {
                let row = |y: u32| texel(x0, y, c) * (1.0 - fx) + texel(x1, y, c) * fx;
                rgba.push((row(y0) * (1.0 - fy) + row(y1) * fy).round() as u8);
            }
        }
    }
    Picture { size: (w, h), rgba }
}

/// The picture `name` of the folder, `size` pixels; `None`: it cannot be read.
fn read(dir: &Path, name: &str, size: (u32, u32)) -> Option<Picture> {
    let whole = match look::file(&dir.join(format!("{name}.jpg"))) {
        Some(bytes) => jpeg::read(&bytes),
        None => look::file(&dir.join(format!("{name}.png"))).and_then(look::png),
    };
    if whole.is_none() {
        tracing::warn!(folder = %dir.display(), name, "menu: a comparison picture cannot be read");
    }
    whole.map(|p| to_size(&p, size.0, size.1))
}

/// A picture asked for: its name, its size, and those it may be changed for
/// next (the option's other levels), read once it is given.
#[derive(Debug, Clone, PartialEq, Default)]
struct Ask {
    name: String,
    size: (u32, u32),
    next: Vec<String>,
}

type Made = Option<Arc<egui::ColorImage>>;

/// What the frame's side and the thread's hand each other.
#[derive(Default)]
struct Desk {
    slots: Mutex<Slots>,
    called: Condvar,
    /// A picture is ready to be taken ([`Photos::arrived`]).
    ready: AtomicBool,
}

#[derive(Default)]
struct Slots {
    ask: Option<Ask>,
    made: Option<(String, (u32, u32), Made)>,
    working: bool,
}

/// The thread is gone after this long with nothing asked.
const IDLE: Duration = Duration::from_secs(4);
/// How many pictures it keeps ready meanwhile.
const KEPT: usize = 8;

fn work(desk: &Desk, dir: &Path) {
    let mut kept: Vec<(String, (u32, u32), Made)> = Vec::new();
    let mut get = |name: &str, size: (u32, u32)| -> Made {
        if let Some(at) = kept.iter().position(|k| k.0 == name && k.1 == size) {
            let k = kept.remove(at);
            kept.push(k);
        } else {
            let image = |p: Picture| egui::ColorImage::from_rgba_premultiplied([p.size.0 as usize, p.size.1 as usize], &p.rgba);
            let made = read(dir, name, size).map(|p| Arc::new(image(p)));
            if kept.len() >= KEPT {
                kept.remove(0);
            }
            kept.push((name.to_owned(), size, made));
        }
        kept.last().and_then(|k| k.2.clone())
    };
    loop {
        let ask = {
            let slots = desk.slots.lock().unwrap_or_else(|e| e.into_inner());
            let (mut slots, late) = desk.called.wait_timeout_while(slots, IDLE, |s| s.ask.is_none()).unwrap_or_else(|e| e.into_inner());
            match slots.ask.take() {
                Some(ask) => ask,
                None => {
                    debug_assert!(late.timed_out());
                    slots.working = false;
                    return;
                }
            }
        };
        let made = get(&ask.name, ask.size);
        desk.slots.lock().unwrap_or_else(|e| e.into_inner()).made = Some((ask.name, ask.size, made));
        desk.ready.store(true, Relaxed);
        for name in &ask.next {
            if desk.slots.lock().unwrap_or_else(|e| e.into_inner()).ask.is_some() {
                break;
            }
            get(name, ask.size);
        }
    }
}

/// The picture's corners.
const CORNER: CornerRadius = CornerRadius::same(8);
/// How long a picture takes to come in over the one before, in seconds.
const COMES_IN: f64 = 0.22;
/// Clear pixels between the texture's two places, so that neither is seen in the other's edge.
const BETWEEN: u32 = 2;

/// The column's pictures: what is on the card and what is on its way.
#[derive(Default)]
pub(super) struct Photos {
    desk: Arc<Desk>,
    /// The texture, and how large each of its two places is: the column's
    /// whole width, so that it is made once for a screen's size.
    texture: Option<(egui::TextureHandle, (u32, u32))>,
    most: (u32, u32),
    /// Which picture is in each of the texture's places, and the one shown.
    places: [Option<(String, (u32, u32))>; 2],
    front: usize,
    since: f64,
    asked: Option<Ask>,
    coming: bool,
}

impl std::fmt::Debug for Photos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Photos").field("places", &self.places).field("asked", &self.asked).finish()
    }
}

impl Photos {
    /// The frame must be laid out again though the screen is the same: a
    /// picture has come, or is coming in.
    pub(super) fn busy(&self) -> bool {
        self.coming || self.desk.ready.load(Relaxed)
    }

    /// Whether what was asked for last has not come yet.
    #[cfg(any(test, feature = "render-check"))]
    pub(super) fn waiting(&self) -> bool {
        let there = |a: &Ask| self.places[self.front].as_ref().is_some_and(|p| p.0 == a.name && p.1 == a.size);
        self.asked.as_ref().is_some_and(|a| !there(a)) && self.desk.slots.lock().unwrap().working
    }

    /// `name` asked of the thread, which is begun if it is not there.
    fn ask(&mut self, ask: Ask) {
        let Some(dir) = folder() else { return };
        self.asked = Some(ask.clone());
        let mut slots = self.desk.slots.lock().unwrap_or_else(|e| e.into_inner());
        slots.ask = Some(ask);
        if !slots.working {
            let desk = self.desk.clone();
            let begun = std::thread::Builder::new().name("larp-menu-fotos".into()).spawn(move || {
                // SAFETY: this thread's own priority: the game's go before the menu's pictures.
                unsafe {
                    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                }
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&desk, &dir)));
                if done.is_err() {
                    desk.slots.lock().unwrap_or_else(|e| e.into_inner()).working = false;
                }
            });
            slots.working = begun.is_ok();
        }
        drop(slots);
        self.desk.called.notify_one();
    }

    /// A frame of the menu begins, at `now` seconds: what has come is taken, painted or not.
    pub(super) fn begin(&mut self, ctx: &egui::Context, now: f64) {
        self.coming = false;
        self.take(ctx, now);
    }

    /// What the thread has ready goes to the card, if it is still what is wanted.
    fn take(&mut self, ctx: &egui::Context, now: f64) {
        if !self.desk.ready.swap(false, Relaxed) {
            return;
        }
        let made = self.desk.slots.lock().unwrap_or_else(|e| e.into_inner()).made.take();
        let Some((name, size, made)) = made else { return };
        if !self.asked.as_ref().is_some_and(|a| a.name == name && a.size == size) {
            return;
        }
        let Some(image) = made else {
            // (Not to be read: the one before does not stay as if it were this one's.)
            self.places = [None, None];
            return;
        };
        let most = (self.most.0.max(size.0), self.most.1.max(size.1));
        let fresh = !matches!(&self.texture, Some((_, s)) if *s == most);
        if fresh {
            let whole = egui::ColorImage::filled([most.0 as usize, (2 * most.1 + BETWEEN) as usize], Color32::TRANSPARENT);
            match &mut self.texture {
                Some((texture, s)) => {
                    texture.set(whole, egui::TextureOptions::LINEAR);
                    *s = most;
                }
                None => self.texture = Some((ctx.load_texture("favela-fotos", whole, egui::TextureOptions::LINEAR), most)),
            }
            self.places = [None, None];
        }
        let to = 1 - self.front;
        if let Some((texture, _)) = &mut self.texture {
            texture.set_partial([0, to * (most.1 + BETWEEN) as usize], egui::ImageData::Color(image), egui::TextureOptions::LINEAR);
        }
        self.places[to] = Some((name, size));
        self.front = to;
        self.since = now;
    }

    /// `photo` in `to`, as far in as `now` (seconds) has it; none is painted
    /// larger than `most` points here.
    fn paint(&mut self, ink: &Ink, photo: &Photo, to: Rect, most: Vec2, now: f64, calm: bool) {
        let pixels = |s: Vec2| ((s.x * ink.ppp).round().max(1.0) as u32, (s.y * ink.ppp).round().max(1.0) as u32);
        let size = pixels(to.size());
        self.most = pixels(most);
        if let Some(name) = photo.file(photo.at)
            && self.asked.as_ref().is_none_or(|a| a.name != name || a.size != size)
        {
            let next = (0..photo.levels.len()).filter(|&n| n != photo.at).filter_map(|n| photo.file(n)).collect();
            self.ask(Ask { name, size, next });
        }
        let rounded = |to: Rect, tone: Color32| egui::epaint::RectShape::filled(to, CORNER, tone);
        ink.p.add(rounded(to, colour::GROUND));
        let t = if calm { 1.0 } else { ((now - self.since) / COMES_IN).clamp(0.0, 1.0) as f32 };
        self.coming = t < 1.0;
        if let Some((texture, (w, h))) = &self.texture {
            let (h_place, wide, high) = (*h, *w as f32, (2 * h + BETWEEN) as f32);
            let part = |place: usize, (w, h): (u32, u32)| {
                let top = (place as u32 * (h_place + BETWEEN)) as f32;
                Rect::from_min_max(pos2(0.0, top / high), pos2(w as f32 / wide, (top + h as f32) / high))
            };
            // (On whole pixels: the picture is made at just that size.)
            let min = pos2((to.min.x * ink.ppp).round() / ink.ppp, (to.min.y * ink.ppp).round() / ink.ppp);
            let on = Rect::from_min_size(min, vec2(size.0 as f32, size.1 as f32) / ink.ppp);
            let back = 1 - self.front;
            if self.coming && let Some((_, size)) = self.places[back] {
                ink.p.add(rounded(on, Color32::WHITE).with_texture(texture.id(), part(back, size)));
            }
            if let Some((_, size)) = self.places[self.front] {
                ink.p.add(rounded(on, Color32::WHITE.gamma_multiply(t)).with_texture(texture.id(), part(self.front, size)));
            }
        }
        ink.p.rect_stroke(to, CORNER, Stroke::new(1.0, colour::OUTLINE), StrokeKind::Outside);
    }
}

/// How wide the column is in a menu `wide` points wide inside; `None`: there
/// is no room for it (large letters on a small screen), and the menu is as it
/// was, the words under the chosen line.
pub(super) fn wide_in(wide: f32) -> Option<f32> {
    // (On a small screen it gives way to the list: the options' names stay whole.)
    (wide >= 1000.0).then(|| (wide * 0.52 - 264.0).clamp(360.0, 480.0))
}

/// The words' sizes, in points.
const NAME: f32 = 20.0;
const ABOUT: f32 = 15.0;
const STATUS: f32 = 14.0;
const LEVEL: f32 = 14.0;
const NOTE: f32 = 12.0;
/// The picture is never lower than this: long words give way to it.
const LEAST: f32 = 120.0;

/// The column painted in `area`: the chosen line's picture, name and words.
pub(super) fn paint(ink: &mut Ink, side: &Side, screen: &Screen, area: Rect, photos: &mut Photos) {
    let p = ink.p.clone();
    let Some(line) = screen.lines.get(screen.at) else { return };
    p.rect_filled(area, CornerRadius::same(10), colour::SURFACE.gamma_multiply(0.45));
    let inner = area.shrink(14.0);
    let wide = inner.width();
    // The levels' names under the picture, and where it is from.
    const NAMES: f32 = 30.0;
    const PICTURE: f32 = 40.0;
    let photo = side.photo.as_ref().filter(|f| !f.levels.is_empty()).map(|f| {
        let note = look::wrapped(&p, f.note.clone(), NOTE, colour::TEXT_2.gamma_multiply(0.85), wide);
        let under = NAMES + note.size().y + 24.0;
        (f, note, under)
    });
    // The words, laid out first: the picture has what they leave. (The longest,
    // on a small screen, are a little smaller.)
    let words = |smaller: f32| {
        let mut words = vec![(look::wrapped(&p, line.label.clone(), NAME - smaller, colour::TEXT, wide), colour::TEXT, 8.0)];
        for (t, size, tone, gap) in [
            (&line.about, ABOUT, colour::TEXT_2, 8.0),
            (&line.status, STATUS, colour::FOCUS, 6.0),
            (&line.seal, STATUS - 1.0, look::of(line.tone), 0.0),
        ] {
            if !t.is_empty() {
                words.push((look::wrapped(&p, t.clone(), size - smaller, tone, wide), tone, gap));
            }
        }
        let high: f32 = words.iter().map(|(g, _, gap)| g.size().y + gap).sum();
        (words, high)
    };
    let most = inner.height() - photo.as_ref().map_or(PICTURE + 12.0, |f| LEAST + f.2);
    let (mut lines, mut words_high) = words(0.0);
    if words_high > most {
        (lines, words_high) = words(2.0);
    }
    let mut y = inner.min.y;
    if let Some((photo, note, under)) = photo {
        let left = inner.height() - words_high - under;
        let high = (wide * 9.0 / 16.0).min(left.max(LEAST));
        let to = Rect::from_min_size(pos2(inner.min.x + (wide - high * 16.0 / 9.0) / 2.0, y), vec2(high * 16.0 / 9.0, high));
        let now = p.ctx().input(|i| i.time);
        photos.paint(ink, photo, to, vec2(wide, wide * 9.0 / 16.0), now, screen.calm);
        y = to.max.y + 8.0;
        levels(ink, photo, Rect::from_min_size(pos2(inner.min.x, y), vec2(wide, NAMES)));
        y += NAMES + 4.0;
        y = ink.galley(pos2(inner.min.x, y), note, colour::TEXT_2.gamma_multiply(0.85)).max.y + 12.0;
    } else {
        let to = Rect::from_min_size(pos2(inner.min.x, y), Vec2::splat(PICTURE));
        if ink.picture(look::icon_entry(side.icon), to, 1.0).is_some() {
            y = to.max.y + 12.0;
        }
    }
    // (What does not fit under it is cut at the column's end, never past it.)
    let clip = ink.p.clone();
    ink.p.set_clip_rect(area.intersect(clip.clip_rect()));
    for (g, tone, gap) in lines {
        y = ink.galley(pos2(inner.min.x, y), g, tone).max.y + gap;
    }
    ink.p = clip;
}

/// The levels there are in a row, the one shown marked: in amber where the
/// option is on it, in outline where it is only an example.
fn levels(ink: &mut Ink, photo: &Photo, row: Rect) {
    const GAP: f32 = 4.0;
    // (Each as wide as its word asks, and what is left shared among them.)
    let n = photo.levels.len() as f32;
    let wide: Vec<f32> = photo.levels.iter().map(|(_, name)| ink.line(name, LEVEL, colour::TEXT, f32::INFINITY).size().x + 11.0).collect();
    let more = (row.width() - GAP * (n - 1.0) - wide.iter().sum::<f32>()) / n;
    let mut x = row.min.x;
    for (at, (_, name)) in photo.levels.iter().enumerate() {
        let each = wide[at] + more;
        let to = Rect::from_min_size(pos2(x, row.min.y), vec2(each, row.height()));
        x += each + GAP;
        let here = at == photo.at;
        let round = CornerRadius::same(7);
        let tone = if here { colour::TEXT } else { colour::TEXT_2 };
        ink.p.rect_filled(to, round, if here && photo.known { colour::AMBER.gamma_multiply(0.22) } else { colour::SURFACE.gamma_multiply(0.7) });
        if here {
            let edge = if photo.known { colour::AMBER } else { colour::TEXT_2 };
            ink.p.rect_stroke(to, round, Stroke::new(1.5, edge), StrokeKind::Inside);
        }
        let g = ink.line(name, LEVEL, tone, each - 10.0);
        let at: Pos2 = Align2::CENTER_CENTER.anchor_size(to.center(), g.size()).min;
        ink.galley(at, g, tone);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: u32, h: u32, shade: u8) -> Picture {
        Picture { size: (w, h), rgba: [shade, shade, shade, 255].repeat((w * h) as usize) }
    }

    #[test]
    fn a_picture_is_made_to_any_size() {
        for (w, h) in [(4, 2), (16, 9), (40, 23)] {
            let p = to_size(&flat(16, 9, 90), w, h);
            assert_eq!((p.size, p.rgba.len()), ((w, h), (w * h * 4) as usize));
            assert!(p.rgba.chunks_exact(4).all(|p| p == [90, 90, 90, 255]));
        }
        // Between two shades a larger one goes from one to the other, never past them.
        let two = Picture { size: (2, 1), rgba: vec![0, 0, 0, 255, 200, 200, 200, 255] };
        let row: Vec<u8> = to_size(&two, 8, 1).rgba.chunks_exact(4).map(|p| p[0]).collect();
        assert!(row.windows(2).all(|p| p[0] <= p[1]) && row[0] == 0 && row[7] == 200, "{row:?}");
    }

    #[test]
    fn the_column_is_there_only_with_room_for_the_list() {
        assert_eq!(wide_in(800.0), None);
        for wide in [1000.0, 1200.0, 1432.0, 2000.0] {
            let side = wide_in(wide).unwrap();
            assert!(wide - 216.0 - 36.0 - side >= 360.0, "{wide}: the list has {}", wide - 216.0 - 36.0 - side);
        }
    }

    /// The thread gives what is asked, says what cannot be read, and is gone
    /// once nothing is asked.
    #[test]
    fn a_picture_is_read_off_the_frame_and_the_thread_goes() {
        let dir = std::env::temp_dir().join(format!("larp-fotos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rgb: Vec<u8> = [200u8, 40, 40].repeat(64 * 36);
        std::fs::write(dir.join("agua-alto.jpg"), crate::photo::jpeg_of(&rgb, 64, 36, 90)).unwrap();
        std::fs::write(dir.join("agua-baixo.jpg"), b"nothing").unwrap();
        let desk = Arc::new(Desk::default());
        desk.slots.lock().unwrap().working = true;
        let (theirs, at) = (desk.clone(), dir.clone());
        let thread = std::thread::spawn(move || work(&theirs, &at));
        for (name, there) in [("agua-alto", true), ("agua-baixo", false), ("agua-medio", false), ("agua-alto", true)] {
            desk.slots.lock().unwrap().ask = Some(Ask { name: name.into(), size: (32, 18), next: vec!["agua-alto".into()] });
            desk.called.notify_one();
            for _ in 0..500 {
                if desk.ready.load(Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(desk.ready.swap(false, Relaxed), "{name}");
            let (got, size, made) = desk.slots.lock().unwrap().made.take().unwrap();
            assert_eq!((got.as_str(), size, made.is_some()), (name, (32, 18), there));
            if let Some(p) = made {
                assert!(p.size == [32, 18] && p.pixels[0].r().abs_diff(200) < 8 && p.pixels[0].g().abs_diff(40) < 8);
            }
        }
        thread.join().unwrap();
        assert!(!desk.slots.lock().unwrap().working);
        let _ = std::fs::remove_dir_all(dir);
    }
}
