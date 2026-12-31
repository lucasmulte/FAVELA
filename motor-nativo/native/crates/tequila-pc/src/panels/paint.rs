//! A page as texels. Windows draws the words (GDI, in the letters of the FAVELA's kit, or in those of its own windows where the kit is not there:
//! [`arte`]); the rest is done here.
use std::cell::RefCell;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;

use super::arte;
use super::passos::{self, Letra};
use super::page::{Colour, Frame, How, Mark, Page, Photo, Side};

/// Words of one line that are longer than their room are made smaller, down to this much of their size, before they are cut off.
const SMALLER: f32 = 0.82;

/// Texels with room for words of Windows'.
pub(super) struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    texels: *mut u32,
    size: [usize; 2],
    /// The letters used so far: which, their height, whether they are bold.
    fonts: Vec<(&'static str, i32, bool, HFONT)>,
}

impl Canvas {
    pub(super) fn new(size: [usize; 2]) -> Result<Canvas, String> {
        // SAFETY: plain creations; whatever one of them made goes with the canvas.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut canvas = Canvas { dc, bitmap: null_mut(), before: null_mut(), texels: null_mut(), size, fonts: Vec::new() };
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size[0] as i32,
                // (Upside down for Windows: the first row is the top one.)
                biHeight: -(size[1] as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut at = null_mut();
            canvas.bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut at, null_mut(), 0);
            if dc.is_null() || canvas.bitmap.is_null() || at.is_null() {
                return Err(format!("Windows has no room for a panel of {}x{}", size[0], size[1]));
            }
            canvas.texels = at.cast();
            canvas.before = SelectObject(dc, canvas.bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Ok(canvas)
        }
    }

    /// What Windows calls it.
    pub(super) fn dc(&self) -> HDC {
        self.dc
    }

    /// Its texels, once Windows has drawn what it was asked for.
    pub(super) fn texels(&mut self) -> &mut [u32] {
        // SAFETY: the bitmap's own memory, four bytes a texel; nobody else has it.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.texels, self.size[0] * self.size[1])
        }
    }

    fn font(&mut self, name: &'static str, height: i32, bold: bool) -> HFONT {
        if let Some(&(.., font)) = self.fonts.iter().find(|f| (f.0, f.1, f.2) == (name, height, bold)) {
            return font;
        }
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let weight = if bold { FW_BOLD } else { FW_NORMAL } as i32;
        // SAFETY: a plain creation; the name ends with a nought.
        let font = unsafe {
            let (set, precision, clip) = (DEFAULT_CHARSET as u32, OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32);
            CreateFontW(-height, 0, 0, 0, weight, 0, 0, 0, set, precision, clip, ANTIALIASED_QUALITY as u32, u32::from(DEFAULT_PITCH), wide.as_ptr())
        };
        self.fonts.push((name, height, bold, font));
        font
    }

    /// How wide `text` is in one line, in texels.
    fn width(&mut self, text: &str, height: f32, bold: bool) -> f32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        if wide.is_empty() {
            return 0.0;
        }
        let font = self.font(arte::letra_de(text, bold), whole(height), bold);
        let name = arte::letra_de(text, bold);
        if let Some(width) = with_letters(name, bold, |letra| passos::larga(letra, whole(height), &wide)) {
            return width as f32;
        }
        self.measure(font, &wide).cx as f32
    }

    /// What Windows itself says a text takes in one line.
    fn measure(&mut self, font: HFONT, wide: &[u16]) -> SIZE {
        let mut size = SIZE { cx: 0, cy: 0 };
        // SAFETY: the canvas's own; the text is as long as is said, and there is room for the answer.
        unsafe {
            let before = SelectObject(self.dc, font);
            GetTextExtentPoint32W(self.dc, wide.as_ptr(), wide.len() as i32, &mut size);
            SelectObject(self.dc, before);
        }
        size
    }

    /// How high a line of these letters is.
    fn line(&mut self, name: &'static str, height: f32, bold: bool) -> f32 {
        let font = self.font(name, whole(height), bold);
        (self.measure(font, &[u16::from(b'H')]).cy as f32).max(1.0)
    }

    /// The text in lines no longer than `most`.
    fn lines(&mut self, text: &str, height: f32, bold: bool, most: f32) -> Vec<String> {
        passos::linhas(text, |line| self.width(line.trim_end(), height, bold) <= most.max(1.0))
    }

    /// How much room `text` takes where a line may be `most` texels long.
    fn room(&mut self, text: &str, height: f32, bold: bool, most: f32) -> [f32; 2] {
        if text.is_empty() {
            return [0.0; 2];
        }
        let lines = self.lines(text, height, bold, most.floor());
        let wide = lines.iter().map(|line| self.width(line, height, bold)).fold(0.0, f32::max);
        [wide, lines.len() as f32 * self.line(arte::letra_de(text, bold), height, bold)]
    }

    /// Writes white on black in the room from one corner to the other. What of the canvas that is: left, top, right, bottom.
    fn words(&mut self, from: [f32; 2], to: [f32; 2], text: &str, height: f32, how: &How) -> Option<[usize; 4]> {
        if text.is_empty() {
            return None;
        }
        let room = RECT { left: from[0].round() as i32, top: from[1].round() as i32, right: to[0].round() as i32, bottom: to[1].round() as i32 };
        let of = |v: i32, most: usize| v.clamp(0, most as i32) as usize;
        let [w, h] = self.size;
        let on = [of(room.left, w), of(room.top, h), of(room.right, w), of(room.bottom, h)];
        if on[0] >= on[2] || on[1] >= on[3] {
            return None;
        }
        for row in self.texels().chunks_exact_mut(w).take(on[3]).skip(on[1]) {
            row[on[0]..on[2]].fill(0);
        }
        let mut height = height;
        if !how.wrap {
            let (long, there) = (self.width(text, height, how.bold), to[0].round() - from[0].round());
            if long > there {
                let least = height * SMALLER;
                height = (height * there / long).floor().max(least);
                while height - 1.0 >= least && self.width(text, height, how.bold) > there {
                    height -= 1.0;
                }
            }
        }
        // (One face for all of it, whichever of its letters are in a line.)
        let name = arte::letra_de(text, how.bold);
        let (there, high) = ((room.right - room.left) as f32, (room.bottom - room.top) as f32);
        let line_high = self.line(name, height, how.bold);
        let (lines, top) = if how.wrap {
            let mut lines = self.lines(text, height, how.bold, there);
            // (A line of which all but an edge has room is there.)
            let fit = ((high + 0.2 * line_high) / line_high).max(1.0) as usize;
            if lines.len() > fit {
                lines.truncate(fit);
                lines[fit - 1].push('\u{2026}');
            }
            (lines, room.top)
        } else {
            (vec![text.to_owned()], room.top + ((high - line_high) / 2.0).floor() as i32)
        };
        let font = self.font(name, whole(height), how.bold);
        for (n, line) in lines.iter().enumerate() {
            let line = self.cut(line, height, how.bold, there);
            let long = self.width(&line, height, how.bold) as i32;
            let x = match how.side {
                Side::Left => room.left,
                Side::Middle => room.left + (there as i32 - long) / 2,
                Side::Right => room.right - long,
            };
            let y = top + (n as f32 * line_high) as i32;
            let wide: Vec<u16> = line.encode_utf16().collect();
            // SAFETY: the canvas's own, with this name's font chosen; Windows keeps to the room.
            unsafe {
                let before = SelectObject(self.dc, font);
                SetTextColor(self.dc, 0x00ff_ffff);
                IntersectClipRect(self.dc, on[0] as i32, on[1] as i32, on[2] as i32, on[3] as i32);
                with_letters(name, how.bold, |letra| passos::escreve(self.dc, letra, whole(height), [x, y], &wide));
                SelectClipRgn(self.dc, null_mut());
                SelectObject(self.dc, before);
            }
        }
        Some(on)
    }

    /// The line as it is where it is no longer than `most`, else what of it is, with "\u{2026}".
    fn cut(&mut self, line: &str, height: f32, bold: bool, most: f32) -> String {
        if self.width(line, height, bold) <= most {
            return line.to_owned();
        }
        let line = line.trim_end_matches('\u{2026}');
        let ends = line.char_indices().map(|(at, _)| at).rev();
        let cut = |at: usize| format!("{}\u{2026}", line[..at].trim_end());
        ends.map(cut).find(|short| self.width(short, height, bold) <= most).unwrap_or_default()
    }
}

/// `ask` with the letters of this name.
fn with_letters<T>(name: &'static str, bold: bool, ask: impl FnOnce(Letra<'_>) -> T) -> T {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    ask(Letra { nome: name, de_windows: &wide, forte: bold })
}

/// The height of letters Windows takes.
fn whole(height: f32) -> i32 {
    (height.round() as i32).max(1)
}

thread_local! {
    static RULER: RefCell<Option<Canvas>> = const { RefCell::new(None) };
}

fn ruled<T: Default>(ask: impl FnOnce(&mut Canvas) -> T) -> T {
    RULER.with_borrow_mut(|ruler| {
        if ruler.is_none() {
            *ruler = Canvas::new([1, 1]).ok();
        }
        // (Sizes come and go with the picture's.)
        if let Some(canvas) = ruler.as_mut().filter(|c| c.fonts.len() > 64) {
            canvas.fonts.drain(..).for_each(|(.., font)| {
                // SAFETY: a font of the canvas's own that is not chosen.
                unsafe { DeleteObject(font) };
            });
        }
        ruler.as_mut().map(ask).unwrap_or_default()
    })
}

/// How wide `text` will be with letters `em` high, in one line; and what a text takes that goes on in the next line after `most`. All in texels.
pub(super) fn width(text: &str, em: f32, bold: bool) -> f32 {
    ruled(|canvas| canvas.width(text, em, bold))
}

pub(super) fn room(text: &str, em: f32, bold: bool, most: f32) -> [f32; 2] {
    ruled(|canvas| canvas.room(text, em, bold, most))
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: what it made, once; nothing of it is chosen any more when it goes.
        unsafe {
            if !self.before.is_null() {
                SelectObject(self.dc, self.before);
            }
            self.fonts.iter().for_each(|&(.., font)| _ = DeleteObject(font));
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            if !self.dc.is_null() {
                DeleteDC(self.dc);
            }
        }
    }
}

/// A colour that covers so much, as [`super::Pane`] has it.
fn texel(colour: Colour, covers: f32) -> u32 {
    let [r, g, b] = colour.map(|c| (f32::from(c) * covers).round() as u32);
    ((covers * 255.0).round() as u32) << 24 | r << 16 | g << 8 | b
}

/// All four of a texel's parts, each made another.
fn each(t: u32, of: impl Fn(u32, f32) -> f32) -> u32 {
    [24, 16, 8, 0].into_iter().fold(0, |all, shift| all | (of(shift, (t >> shift & 255) as f32).round().clamp(0.0, 255.0) as u32) << shift)
}

/// Lays `colour` over a texel, `hides` of it.
fn over(t: &mut u32, colour: Colour, hides: f32) {
    if hides <= 0.0 {
        return;
    }
    let new = texel(colour, 1.0);
    *t = if hides >= 1.0 { new } else { each(*t, |shift, old| old + ((new >> shift & 255) as f32 - old) * hides) };
}

/// Lays a texel that is multiplied already over another, `part` of it.
fn over_with(t: &mut u32, new: u32, part: f32) {
    let left = 1.0 - (new >> 24) as f32 / 255.0 * part;
    *t = each(*t, |shift, old| old * left + (new >> shift & 255) as f32 * part);
}

/// What is painted on.
struct Sheet {
    size: [usize; 2],
    texels: Vec<u32>,
}

/// How far inside a box with round corners a place lies (below nought: outside).
fn inside([x, y]: [f32; 2], from: [f32; 2], to: [f32; 2], round: f32) -> f32 {
    let round = round.min((to[0] - from[0]) / 2.0).min((to[1] - from[1]) / 2.0).max(0.0);
    let (across, down) = ((x - from[0]).min(to[0] - x), (y - from[1]).min(to[1] - y));
    if across < round && down < round { round - (round - across).hypot(round - down) } else { across.min(down) }
}

impl Sheet {
    /// `of` for every texel in and around the box from one corner to the other, with the middle of that texel.
    fn around(&mut self, from: [f32; 2], to: [f32; 2], mut of: impl FnMut(&mut u32, [f32; 2])) {
        let [w, h] = self.size;
        let span = |a: f32, b: f32, most: usize| (a.floor() - 1.0).max(0.0) as usize..((b.ceil() + 1.0).max(0.0) as usize).min(most);
        let (xs, ys) = (span(from[0], to[0], w), span(from[1], to[1], h));
        for y in ys {
            for x in xs.clone() {
                of(&mut self.texels[y * w + x], [x as f32 + 0.5, y as f32 + 0.5]);
            }
        }
    }

    /// Fills what of a box lies on the sheet; from one corner to the other.
    fn fill(&mut self, from: [f32; 2], to: [f32; 2], new: u32) {
        let size = self.size;
        let span = |i: usize| {
            let n = size[i];
            let [a, b] = [from[i], to[i]].map(|v| v.round().clamp(0.0, n as f32) as usize);
            // (However thin it is, it is seen.)
            (a.min(n.saturating_sub(1)), if b > a { b } else { (a + 1).min(n) })
        };
        let ((left, right), (top, bottom)) = (span(0), span(1));
        for row in self.texels.chunks_exact_mut(size[0]).take(bottom).skip(top) {
            row[left..right].fill(new);
        }
    }

    fn stroke(&mut self, [a, b]: [[f32; 2]; 2], wide: f32, colour: Colour) {
        let half = wide / 2.0;
        let (from, to) = ([a[0].min(b[0]) - half, a[1].min(b[1]) - half], [a[0].max(b[0]) + half, a[1].max(b[1]) + half]);
        let along = [b[0] - a[0], b[1] - a[1]];
        let long = (along[0] * along[0] + along[1] * along[1]).max(f32::EPSILON);
        self.around(from, to, |t, [x, y]| {
            let part = (((x - a[0]) * along[0] + (y - a[1]) * along[1]) / long).clamp(0.0, 1.0);
            let far = (x - a[0] - along[0] * part).hypot(y - a[1] - along[1] * part);
            over(t, colour, (half - far + 0.5).clamp(0.0, 1.0));
        });
    }

    fn icon(&mut self, at: [f32; 2], side: f32, name: &'static str) {
        let px = side.round().max(1.0) as u32;
        let Some(icon) = arte::figura(name, px) else { return };
        let [w, h] = self.size.map(|n| n as i32);
        let [x0, y0] = at.map(|v| v.round() as i32);
        for (i, &new) in icon.iter().enumerate() {
            let (x, y) = (x0 + i as i32 % px as i32, y0 + i as i32 / px as i32);
            if new >> 24 != 0 && (0..w).contains(&x) && (0..h).contains(&y) {
                over_with(&mut self.texels[(y * w + x) as usize], new, 1.0);
            }
        }
    }

    /// A picture whole in its room, and the colour of its corner beside it.
    fn photo(&mut self, from: [f32; 2], to: [f32; 2], round: f32, Photo(photo): &Photo) {
        const TIMES: usize = 3;
        let [pw, ph] = photo.size.map(|n| n as usize);
        if pw == 0 || ph == 0 || photo.pixels.len() != pw * ph {
            return;
        }
        let of = |x: usize, y: usize| photo.pixels[y * pw + x].map(f32::from);
        let times = ((to[0] - from[0]) / pw as f32).min((to[1] - from[1]) / ph as f32).max(f32::EPSILON);
        let begins = [(from[0] + to[0] - pw as f32 * times) / 2.0, (from[1] + to[1] - ph as f32 * times) / 2.0];
        self.around(from, to, |t, [x, y]| {
            let part = (inside([x, y], from, to, round) + 0.5).clamp(0.0, 1.0);
            if part <= 0.0 {
                return;
            }
            let mut sum = [0.0f32; 4];
            for n in 0..TIMES * TIMES {
                let step = |k: usize| (k as f32 + 0.5) / TIMES as f32 - 0.5;
                let [u, v] = [(x + step(n % TIMES) - begins[0]) / times, (y + step(n / TIMES) - begins[1]) / times];
                let texel = if (0.0..pw as f32).contains(&u) && (0.0..ph as f32).contains(&v) { of(u as usize, v as usize) } else { of(0, 0) };
                sum.iter_mut().zip(texel).for_each(|(s, c)| *s += c);
            }
            let [r, g, b, a] = sum.map(|s| (s / (TIMES * TIMES) as f32).round().min(255.0) as u32);
            over_with(t, a << 24 | r << 16 | g << 8 | b, part);
        });
    }

    /// The line along the edge, and nothing outside.
    fn frame(&mut self, em: f32, frame: &Frame) {
        let [w, h] = self.size;
        let (round, wide) = (frame.round * em, (frame.wide * em).max(1.0));
        let (round, middle) = (round.min(w.min(h) as f32 / 2.0), round.max(wide) + 1.0);
        let far = [w as f32, h as f32];
        for y in 0..h {
            let down = (y as f32 + 0.5).min(far[1] - y as f32 - 0.5);
            for x in 0..w {
                let across = (x as f32 + 0.5).min(far[0] - x as f32 - 0.5);
                if across > middle && down > middle {
                    continue;
                }
                let inside = inside([x as f32 + 0.5, y as f32 + 0.5], [0.0; 2], far, round);
                let t = &mut self.texels[y * w + x];
                over(t, frame.colour, (wide + 0.5 - inside).clamp(0.0, 1.0) * frame.hides);
                let there = (inside + 0.5).clamp(0.0, 1.0);
                if there < 1.0 {
                    *t = each(*t, |_, old| old * there);
                }
            }
        }
    }
}

/// The page with text `em` texels high: its size, and its texels as [`super::Pane`] has them.
pub(super) fn paint(page: &Page, em: f32) -> Result<([u32; 2], Vec<u32>), String> {
    let size = page.size.map(|n| (n * em).ceil().clamp(1.0, 8192.0) as usize);
    let mut sheet = Sheet { size, texels: vec![texel(page.ground, page.covers); size[0] * size[1]] };
    let px = |at: [f32; 2]| at.map(|n| n * em);
    let far = |at: [f32; 2], size: [f32; 2]| [(at[0] + size[0]) * em, (at[1] + size[1]) * em];
    for mark in &page.marks {
        match *mark {
            Mark::Box { at, size, colour } => sheet.fill(px(at), far(at, size), texel(colour, page.covers)),
            Mark::Columns { at, size, ref numbers, top, ref lines, colour } => {
                let ([left, up], [right, down]) = (px(at), far(at, size));
                let height = |n: f32| (n / top).clamp(0.0, 1.0) * (down - up);
                let each = (right - left) / numbers.len().max(1) as f32;
                for (i, &n) in numbers.iter().enumerate() {
                    let x = left + each * i as f32;
                    sheet.fill([x, down - height(n)], [x + each, down], texel(colour(n), page.covers));
                }
                for &n in lines {
                    let y = down - height(n);
                    sheet.fill([left, y], [right, y], texel(super::page::EDGE, page.covers));
                }
            }
            Mark::Round { at, size, round, colour, hides, line } => {
                let (from, to, round) = (px(at), far(at, size), round * em);
                let line = line.map(|wide| (wide * em).max(1.0));
                sheet.around(from, to, |t, place| {
                    let inside = inside(place, from, to, round);
                    let of_line = line.map_or(1.0, |wide| (wide + 0.5 - inside).clamp(0.0, 1.0));
                    over(t, colour, (inside + 0.5).clamp(0.0, 1.0) * of_line * hides);
                });
            }
            Mark::Stroke { from, to, wide, colour } => sheet.stroke([px(from), px(to)], (wide * em).max(1.0), colour),
            Mark::Icon { at, side, name } => sheet.icon(px(at), side * em, name),
            Mark::Photo { at, size, round, ref photo } => sheet.photo(px(at), far(at, size), round * em, photo),
            Mark::Words { .. } => {}
        }
    }
    if page.marks.iter().any(|mark| matches!(mark, Mark::Words { .. })) {
        let mut canvas = Canvas::new(size)?;
        for mark in &page.marks {
            let Mark::Words { at, size: room, text, how } = mark else { continue };
            let Some([left, top, right, bottom]) = canvas.words(px(*at), far(*at, *room), text, em * how.em, how) else { continue };
            let written = canvas.texels();
            for y in top..bottom {
                for x in left..right {
                    let i = y * size[0] + x;
                    over(&mut sheet.texels[i], how.colour, (written[i] & 255) as f32 / 255.0);
                }
            }
        }
    }
    sheet.frame(em, &page.frame);
    Ok((size.map(|n| n as u32), sheet.texels))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::page::{ACCENT, EDGE, GOOD, GROUND, TEXT, WARN};

    #[test]
    fn a_page_becomes_texels_that_lie_over_a_picture() {
        let mut page = Page::wide(20.0);
        page.more(10.0);
        page.fill([1.0, 1.0], [4.0, 2.0], ACCENT);
        page.words([6.0, 1.0], [12.0, 2.0], "Settings", How::of(TEXT).em(1.5).bold());
        page.words([6.0, 5.0], [12.0, 1.0], "in the middle", How::of(TEXT).at(Side::Middle));
        let numbers = vec![1.0, 2.0, 4.0, 40.0];
        page.marks.push(Mark::Columns { at: [1.0, 5.0], size: [4.0, 4.0], numbers, top: 4.0, lines: vec![3.0], colour: |n| if n > 3.0 { WARN } else { GOOD } });
        let ([w, h], texels) = paint(&page, 10.0).unwrap();
        assert_eq!(([w, h], texels.len()), ([200, 100], 20_000));
        let at = |x: usize, y: usize| texels[y * 200 + x];
        let over = |c: Colour| texel(c, page.covers);
        assert_eq!(over([255, 255, 255]), 0xf0f0_f0f0, "the colours are multiplied by how much it covers");
        assert_eq!((at(100, 2), at(30, 20), at(9, 20), at(50, 20)), (over(GROUND), over(ACCENT), over(GROUND), over(GROUND)));
        // Columns: a quarter, a half, all, and no higher than all; the line lies over them.
        let column = |x: usize| (50..90).filter(|&y| at(x, y) != over(GROUND) && at(x, y) != over(EDGE)).count();
        assert_eq!([15, 25, 35, 45].map(column), [10, 20, 39, 39]);
        assert_eq!([at(15, 60), at(35, 60)], [over(EDGE); 2]);
        assert_eq!((at(15, 85), at(35, 85), at(45, 55)), (over(GOOD), over(WARN), over(WARN)));
        // The corner is round, with nothing outside and a line along the edge.
        assert_eq!((at(0, 0), at(199, 99)), (0, 0));
        assert!(at(100, 0) >> 24 > 240 && at(100, 2) >> 24 == 240);
        assert_ne!(at(100, 0), at(100, 2));
        // Words are drawn where they are to be, and nowhere else.
        let drawn = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| ys.flat_map(|y| xs.clone().map(move |x| (x, y))).filter(|&(x, y)| at(x, y) != over(GROUND)).count();
        assert!(drawn(60..180, 10..30) > 100);
        assert_eq!(drawn(60..180, 32..48), 0);
        let (left, right) = (drawn(60..80, 50..60), drawn(160..180, 50..60));
        assert!(drawn(80..160, 50..60) > 50 && left == 0 && right == 0, "{left} {right}");
    }

    #[test]
    fn a_text_of_no_letters_draws_nothing() {
        let with = |how: Option<How>| {
            let mut page = Page::wide(12.0);
            page.more(4.0);
            how.into_iter().for_each(|how| page.words([1.0, 1.0], [10.0, 2.0], "", how));
            paint(&page, 10.0).unwrap().1
        };
        for how in [How::of(TEXT), How::of(TEXT).wrap()] {
            assert_eq!(with(Some(how)), with(None));
        }
    }

    #[test]
    fn a_long_text_goes_on_in_the_next_line_or_is_cut_off() {
        let text = "a text that is far longer than the room there is for it on this panel";
        let rows = |how: How| {
            let mut page = Page::wide(12.0);
            page.more(8.0);
            page.words([1.0, 1.0], [10.0, 6.0], text, how);
            let ([w, _], texels) = paint(&page, 20.0).unwrap();
            let ground = texel(GROUND, page.covers);
            let ink: Vec<_> = texels.chunks(w as usize).map(|row| row[10..row.len() - 10].iter().any(|&t| t != ground)).collect();
            // (The edge above and below is a row of its own.)
            let from = 4;
            ink[from..ink.len() - 4].windows(2).filter(|w| !w[0] && w[1]).count()
        };
        assert_eq!(rows(How::of(TEXT)), 1);
        assert!(rows(How::of(TEXT).wrap()) >= 3);
    }

    #[test]
    fn what_is_measured_is_what_is_written() {
        let (short, long) = (width("mods", 20.0, false), width("mods mods", 20.0, false));
        assert!(short > 20.0 && long > 2.0 * short && width("", 20.0, true) == 0.0);
        let [w, h] = room("mods mods mods mods", 20.0, false, long + 2.0);
        assert!(w <= long + 2.0 && h >= 40.0, "{w} {h}");
        // A line that is a little too long gets smaller letters: its end is there.
        let last = |room: f32| {
            let mut page = Page::wide(400.0);
            page.more(40.0);
            page.words([20.0, 5.0], [room, 30.0], "mods mods", How::of(TEXT).em(20.0));
            let ([w, _], texels) = paint(&page, 1.0).unwrap();
            (20..380).rev().find(|x| (5..35).any(|y| texels[y * w as usize + x] != texel(GROUND, page.covers))).unwrap() as f32
        };
        assert!(last(long * 0.9) <= 20.0 + long * 0.9 && last(long * 0.9) > 20.0 + long * 0.75);
    }

    #[test]
    fn round_boxes_lines_and_strokes_lie_over_the_ground() {
        let mut page = Page::wide(60.0);
        page.more(60.0);
        page.round([10.0, 10.0], [20.0, 20.0], 10.0, ACCENT);
        page.ring([35.0, 10.0], [20.0, 20.0], 4.0, 2.0, GOOD);
        page.stroke([10.0, 45.0], [50.0, 45.0], 4.0, WARN);
        page.icon([0.0, 0.0], 16.0, "no-such-picture");
        let (_, texels) = paint(&page, 1.0).unwrap();
        let at = |x: usize, y: usize| texels[y * 60 + x];
        let (ground, whole) = (texel(GROUND, page.covers), |c| texel(c, 1.0));
        assert_eq!((at(20, 20), at(11, 11), at(35, 20), at(45, 20)), (whole(ACCENT), ground, whole(GOOD), ground));
        assert_eq!((at(30, 45), at(30, 49), at(7, 45)), (whole(WARN), ground, ground));
    }
}
