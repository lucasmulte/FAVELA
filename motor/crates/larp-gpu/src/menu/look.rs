//! A screen of the menu laid out and turned into triangles, on the CPU.
//!
//! The menu has no pointer and its layout is fixed, so it is painted shape
//! by shape; egui gives the text, the round corners and the triangles.
//! One point is one pixel of a picture 1080 high: the menu grows with the
//! output's height, up to three times.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{
    Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect, Stroke, StrokeKind, TextureId,
    pos2, vec2,
};

use super::{Compact, Hint, ICON_STAND_IN, ICONS, Icon, Screen, Shown, Toast};
use crate::overlay::Tone;

/// The kit's colours.
mod colour {
    use egui::Color32;
    // (the launcher's of 0.6.2: graphite, warm white, amber)
    pub(super) const AMBER: Color32 = Color32::from_rgb(0xe8, 0xa0, 0x4a);
    pub(super) const GROUND: Color32 = Color32::from_rgb(0x0e, 0x0f, 0x11);
    pub(super) const SURFACE: Color32 = Color32::from_rgb(0x17, 0x18, 0x1b);
    pub(super) const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf0, 0xec);
    pub(super) const TEXT_2: Color32 = Color32::from_rgb(0xb4, 0xb1, 0xab);
    pub(super) const OUTLINE: Color32 = Color32::from_rgb(0x3a, 0x3b, 0x40);
    pub(super) const WARNING: Color32 = Color32::from_rgb(0xf2, 0xc4, 0x8a);
    pub(super) const OK: Color32 = Color32::from_rgb(0xa9, 0xd7, 0xb5);
    pub(super) const FOCUS: Color32 = Color32::from_rgb(0xf4, 0xbf, 0x7c);
}

fn of(tone: Tone) -> Color32 {
    match tone {
        Tone::Heading | Tone::Text => colour::TEXT,
        Tone::Dim => colour::TEXT_2,
        Tone::Value => colour::AMBER,
        Tone::Now => colour::OK,
        Tone::Fixed | Tone::Later => colour::WARNING,
        Tone::Rgb([r, g, b]) => Color32::from_rgb(r, g, b),
    }
}

/// The pictures' places (and the numbers of their textures): the panel in
/// nine slices, the logo, then the icons in [`Icon`]'s order.
const PANEL: usize = 0;
const LOGO: usize = 1;
const FIRST_ICON: usize = 2;
/// FAVELA (13/12): the marks of whose an option is, after the icons.
const FIRST_MARK: usize = FIRST_ICON + ICONS.len();
pub(super) const PICTURES: usize = FIRST_MARK + super::MARKS.len();

/// The kit's type; behind it the system's, for what it lacks.
const KIT_TYPE: &str = "Manrope-Variable.ttf";
const SYSTEM_TYPES: [&str; 2] = ["segoeui.ttf", "seguisym.ttf"];

/// The largest side of a picture and the largest file read.
const MOST_SIDE: u32 = 4096;
const MOST_FILE: u64 = 16 << 20;

/// A picture's size and its pixels, RGBA with the alpha multiplied in.
pub(super) struct Picture {
    pub(super) size: (u32, u32),
    pub(super) rgba: Vec<u8>,
}

/// What was read for the look.
pub(super) struct Art {
    types: Vec<Vec<u8>>,
    pub(super) pictures: [Option<Picture>; PICTURES],
}

pub(super) fn file(path: &Path) -> Option<Vec<u8>> {
    let size = std::fs::metadata(path).ok()?.len();
    (size <= MOST_FILE).then(|| std::fs::read(path).ok()).flatten()
}

pub(super) fn png(bytes: Vec<u8>) -> Option<Picture> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = reader.info().size();
    if width == 0 || height == 0 || width > MOST_SIDE || height > MOST_SIDE {
        return None;
    }
    let mut buffer = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let pixels = info.width as usize * info.height as usize;
    let mut rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => buffer.get(..pixels * 4)?.to_vec(),
        png::ColorType::Rgb => buffer.get(..pixels * 3)?.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        _ => return None,
    };
    for p in rgba.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        for c in &mut p[..3] {
            *c = ((u32::from(*c) * a + 127) / 255) as u8;
        }
    }
    Some(Picture { size: (info.width, info.height), rgba })
}

impl Art {
    /// The kit's files in `dir`, and the system's types.
    pub(super) fn read(dir: Option<&Path>) -> Art {
        let mut types: Vec<_> = dir.and_then(|d| file(&d.join(KIT_TYPE))).into_iter().collect();
        if let Some(fonts) = std::env::var_os("WINDIR").map(|w| PathBuf::from(w).join("Fonts")) {
            types.extend(SYSTEM_TYPES.iter().filter_map(|name| file(&fonts.join(name))));
        }
        let name = |at: usize| match at {
            PANEL => "painel-9slice.png",
            LOGO => "logo-menu.png",
            icon => ICONS[icon - FIRST_ICON],
        };
        // (An icon the kit does not have: its stand-in's file.)
        let stand_in = |at: usize| ICON_STAND_IN.iter().find(|(i, _)| icon(*i) == at).map(|(_, name)| *name);
        let read = |d: &Path, at: usize| file(&d.join(name(at))).or_else(|| stand_in(at).and_then(|n| file(&d.join(n))));
        // (The marks are in the program: never missing.)
        let pictures = std::array::from_fn(|at| match at.checked_sub(FIRST_MARK) {
            Some(mark) => png(super::MARKS[mark].to_vec()),
            None => dir.and_then(|d| read(d, at)).and_then(png),
        });
        Art { types, pictures }
    }

    fn fonts(&self) -> Option<FontDefinitions> {
        if self.types.is_empty() {
            return None;
        }
        let mut fonts = FontDefinitions::empty();
        let mut names = Vec::new();
        for (at, bytes) in self.types.iter().enumerate() {
            let name = format!("menu-{at}");
            let mut data = FontData::from_owned(bytes.clone());
            // A type of variable weight opens at its lightest, too thin over the game.
            data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 560.0)]);
            fonts.font_data.insert(name.clone(), Arc::new(data));
            names.push(name);
        }
        fonts.families.insert(FontFamily::Proportional, names.clone());
        fonts.families.insert(FontFamily::Monospace, names);
        Some(fonts)
    }
}

/// A screen as triangles, with egui's changes to its textures (each
/// texture's in order) and the textures it lets go. Taken out of egui's own
/// `TexturesDelta`, which panics when it is dropped with changes in it.
pub(super) struct Frame {
    pub(super) primitives: Vec<egui::ClippedPrimitive>,
    pub(super) set: Vec<(TextureId, Vec<egui::epaint::ImageDelta>)>,
    pub(super) free: Vec<TextureId>,
    /// Pixels a point.
    pub(super) scale: f32,
}

/// The layout: egui's context and which pictures there are.
pub(super) struct Look {
    ctx: egui::Context,
    has: [Option<(u32, u32)>; PICTURES],
}

impl Look {
    /// None without a type to write with.
    pub(super) fn new(art: &Art) -> Option<Look> {
        let ctx = egui::Context::default();
        ctx.set_fonts(art.fonts()?);
        Some(Look { ctx, has: std::array::from_fn(|at| art.pictures[at].as_ref().map(|p| p.size)) })
    }

    /// `shown` for a picture of `size` pixels, at `time` seconds.
    pub(super) fn frame(&mut self, shown: &Shown, size: (u32, u32), time: f64) -> Frame {
        let scale = scale(size.1);
        let points = vec2(size.0 as f32 / scale, size.1 as f32 / scale);
        let mut input =
            egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, points)), time: Some(time), ..Default::default() };
        if let Some(viewport) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            viewport.native_pixels_per_point = Some(scale);
        }
        let has = self.has;
        let output = self.ctx.run_pass(input, |ctx| match shown {
            Shown::Menu(screen) => paint(ctx, screen, points, &has),
            Shown::Hint(hint) => paint_hint(ctx, hint, points),
            Shown::Toast(toast) => paint_toast(ctx, toast, points),
            Shown::Compact(compact) => paint_compact(ctx, compact, points),
        });
        let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let mut delta = output.textures_delta;
        let set = delta.set.drain().map(|(id, deltas)| (id, deltas.into_iter().collect())).collect();
        let free = delta.free.drain().collect();
        Frame { primitives, set, free, scale: output.pixels_per_point }
    }
}

fn scale(height: u32) -> f32 {
    (height as f32 / 1080.0).clamp(1.0, 3.0)
}

/// The panel's place in a screen of `points`: in the middle, never past the
/// edges.
fn panel_in(points: egui::Vec2) -> Rect {
    let size = vec2(1040.0f32.min(points.x - 32.0).max(1.0), 800.0f32.min(points.y - 32.0).max(1.0));
    Rect::from_center_size(pos2(points.x / 2.0, points.y / 2.0), size)
}

/// The tabs' rows in a column `room` points high for `n` tabs: the step from one to the next
/// (50 points where all fit, else less) and a row's height (6 points less, 24 at the least).
fn tab_rows(room: f32, n: usize) -> (f32, f32) {
    let step = (room / n.max(1) as f32).clamp(30.0, 50.0);
    (step, step - 6.0)
}

/// The first of rows of `heights` to draw (with `gap` between them) so that
/// row `at` shows in `room`: from the top while it fits, else the fewest
/// dropped from the top.
fn first_shown(heights: &[f32], gap: f32, at: usize, room: f32) -> usize {
    if at >= heights.len() {
        return 0;
    }
    let takes = |from: usize| heights[from..=at].iter().sum::<f32>() + gap * (at - from) as f32;
    (0..=at).find(|&from| takes(from) <= room).unwrap_or(at)
}

/// A picture cut in nine, so that its corners keep their shape: each
/// piece's place in the panel `to` (corners of `corner` points) and in the
/// picture (0 to 1; corners of `cut` of its `size` pixels).
fn nine(to: Rect, corner: f32, size: (u32, u32), cut: f32) -> [(Rect, Rect); 9] {
    let xs = [to.min.x, to.min.x + corner, to.max.x - corner, to.max.x];
    let ys = [to.min.y, to.min.y + corner, to.max.y - corner, to.max.y];
    let (w, h) = (size.0 as f32, size.1 as f32);
    let us = [0.0, cut / w, 1.0 - cut / w, 1.0];
    let vs = [0.0, cut / h, 1.0 - cut / h, 1.0];
    std::array::from_fn(|at| {
        let (x, y) = (at % 3, at / 3);
        (
            Rect::from_min_max(pos2(xs[x], ys[y]), pos2(xs[x + 1], ys[y + 1])),
            Rect::from_min_max(pos2(us[x], vs[y]), pos2(us[x + 1], vs[y + 1])),
        )
    })
}

fn text(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

fn icon(icon: Icon) -> usize {
    FIRST_ICON + icon as usize
}

fn mark(mark: super::Mark) -> usize {
    FIRST_MARK + mark as usize
}

/// FAVELA (13/12): the colour a mark is drawn in: the menu's text, see-through.
fn mark_tint(strong: bool) -> Color32 {
    colour::TEXT.gamma_multiply(if strong { 0.78 } else { 0.55 })
}

/// FAVELA (14/12, design 042): the side of a mark beside a tab's name (the
/// design's smallest, 16) and beside an option's label (its list size, 18):
/// square, the 24 grid's margin in the picture, its middle on the text's.
const MARK_TAB: f32 = 16.0;
const MARK_LINE: f32 = 18.0;

/// Where mark `m` goes `high` points high with its left side at `x` and its
/// middle at `y`, if its picture is there: the rectangle (at its own shape).
fn mark_at(has: &[Option<(u32, u32)>; PICTURES], m: super::Mark, x: f32, y: f32, high: f32) -> Option<Rect> {
    let (w, h) = has[mark(m)]?;
    let wide = high * w as f32 / h.max(1) as f32;
    Some(Rect::from_min_size(pos2(x, y - high / 2.0), vec2(wide, high)))
}

const ROUND: CornerRadius = CornerRadius::same(10);

/// The notice of the menu's key: a small panel under the middle of the top
/// edge, the key drawn as one, and nothing else over the game.
fn paint_hint(ctx: &egui::Context, hint: &Hint, points: egui::Vec2) {
    let mut p = ctx.layer_painter(egui::LayerId::background());
    p.set_opacity(hint.opacity.clamp(0.0, 1.0));
    let most = (points.x * 0.6).max(1.0);
    let key = p.layout_no_wrap(hint.key.clone(), text(17.0), colour::GROUND);
    let says = p.layout(hint.says.clone(), text(17.0), colour::TEXT, most);
    let about = p.layout(hint.about.clone(), text(13.0), colour::TEXT_2, most);
    let cap = vec2(key.size().x + 20.0, key.size().y + 10.0);
    let words = vec2(says.size().x.max(about.size().x), says.size().y + 2.0 + about.size().y);
    let inner = vec2(cap.x + 14.0 + words.x, cap.y.max(words.y));
    let panel = Rect::from_center_size(pos2(points.x / 2.0, 96.0 + inner.y / 2.0), inner + vec2(32.0, 22.0));
    p.rect_filled(panel, CornerRadius::same(14), colour::GROUND.gamma_multiply(0.86));
    p.rect_stroke(panel, CornerRadius::same(14), Stroke::new(1.5, colour::OUTLINE), StrokeKind::Inside);
    let left = panel.min.x + 16.0;
    let cap = Rect::from_min_size(pos2(left, panel.center().y - cap.y / 2.0), cap);
    p.rect_filled(cap, CornerRadius::same(7), colour::AMBER);
    p.galley(cap.center() - key.size() / 2.0, key, colour::GROUND);
    let (x, y) = (cap.max.x + 14.0, panel.center().y - words.y / 2.0);
    let below = says.size().y + 2.0;
    p.galley(pos2(x, y), says, colour::TEXT);
    p.galley(pos2(x, y + below), about, colour::TEXT_2);
}

/// The notice of an achievement: a pill low in the middle, a round badge
/// with a cup drawn in it, "achievement unlocked" and the name; it rises a
/// little as it comes. Our own drawing (FAVELA, 09/12/2026).
fn paint_toast(ctx: &egui::Context, toast: &Toast, points: egui::Vec2) {
    let mut p = ctx.layer_painter(egui::LayerId::background());
    let opacity = toast.opacity.clamp(0.0, 1.0);
    p.set_opacity(opacity);
    let most = (points.x * 0.5).max(1.0);
    let says = p.layout_no_wrap(toast.says.clone(), text(14.0), colour::TEXT_2);
    let title = p.layout(toast.title.clone(), text(19.0), colour::TEXT, most);
    let badge = 52.0;
    let words = vec2(says.size().x.max(title.size().x), says.size().y + 2.0 + title.size().y);
    let inner = vec2(badge + 16.0 + words.x, badge.max(words.y));
    let size = inner + vec2(28.0, 20.0);
    let rise = (1.0 - opacity) * 18.0;
    let pill = Rect::from_center_size(pos2(points.x / 2.0, points.y - 120.0 - size.y / 2.0 + rise), size);
    let round = CornerRadius::same((size.y / 2.0).min(255.0) as u8);
    p.rect_filled(pill, round, colour::GROUND.gamma_multiply(0.9));
    p.rect_stroke(pill, round, Stroke::new(1.5, colour::AMBER.gamma_multiply(0.7)), StrokeKind::Inside);
    let centre = pos2(pill.min.x + 10.0 + badge / 2.0, pill.center().y);
    p.circle_filled(centre, badge / 2.0, colour::AMBER);
    p.circle_stroke(centre, badge / 2.0 - 3.0, Stroke::new(1.5, colour::GROUND.gamma_multiply(0.5)));
    // The cup: a bowl, two handles, a stem and a foot.
    let ink = colour::GROUND;
    let bowl = Rect::from_center_size(centre + vec2(0.0, -5.0), vec2(18.0, 14.0));
    p.rect_filled(bowl, CornerRadius { nw: 2, ne: 2, sw: 9, se: 9 }, ink);
    for side in [-1.0f32, 1.0] {
        p.circle_stroke(centre + vec2(side * 10.0, -6.0), 4.0, Stroke::new(2.0, ink));
    }
    p.rect_filled(Rect::from_center_size(centre + vec2(0.0, 5.0), vec2(4.0, 7.0)), CornerRadius::ZERO, ink);
    p.rect_filled(Rect::from_center_size(centre + vec2(0.0, 10.0), vec2(14.0, 3.5)), CornerRadius::same(1), ink);
    let (x, y) = (centre.x + badge / 2.0 + 16.0, pill.center().y - words.y / 2.0);
    let below = says.size().y + 2.0;
    p.galley(pos2(x, y), says, colour::TEXT_2);
    p.galley(pos2(x, y + below), title, colour::TEXT);
}

/// The small window's place in a screen of `points`: a narrow column at a
/// side, from under the top (where the game's own notices are) to above the
/// bottom third, never over the middle.
fn compact_in(points: egui::Vec2, right: bool) -> Rect {
    let width = 360.0f32.min(points.x * 0.3).max(1.0);
    let top = 120.0f32.min(points.y * 0.12);
    let height = (points.y * 0.62).max(1.0);
    let x = if right { points.x - 24.0 - width } else { 24.0 };
    Rect::from_min_size(pos2(x, top), vec2(width, height))
}

/// The small window of mods (FAVELA 2026-12-13): its name and how many
/// match, what is typed, the list (the chosen row marked while it takes the
/// input), what the last mod did and the keys. See-through, lighter still
/// while the game has the input.
fn paint_compact(ctx: &egui::Context, c: &Compact, points: egui::Vec2) {
    let p = ctx.layer_painter(egui::LayerId::background());
    let most = compact_in(points, c.right);
    // (As high as what it holds, up to its most: rows, name, field, the last lines.)
    let wanted = 12.0 + 24.0 + 34.0 + c.lines.len() as f32 * 25.0 + 70.0 + 12.0;
    let panel = Rect::from_min_size(most.min, vec2(most.width(), wanted.clamp(160.0, most.height())));
    let veil = if c.focused { 0.78 } else { 0.55 };
    p.rect_filled(panel, ROUND, colour::GROUND.gamma_multiply(veil));
    let edge = if c.focused { colour::AMBER.gamma_multiply(0.8) } else { colour::OUTLINE };
    p.rect_stroke(panel, ROUND, Stroke::new(1.5, edge), StrokeKind::Inside);
    let inner = panel.shrink2(vec2(14.0, 12.0));
    let mut y = inner.min.y;
    // The name and the count.
    p.text(pos2(inner.min.x, y), Align2::LEFT_TOP, &c.title, text(15.0), colour::AMBER);
    p.text(pos2(inner.max.x, y + 2.0), Align2::RIGHT_TOP, &c.count, text(12.0), colour::TEXT_2);
    y += 24.0;
    // What is typed.
    let field = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), 26.0));
    p.rect_filled(field, CornerRadius::same(6), colour::SURFACE.gamma_multiply(veil + 0.1));
    let typed = if c.search.is_empty() && !c.focused { "…".to_owned() } else { c.search.clone() };
    let cursor = if c.focused { "▏" } else { "" };
    p.text(pos2(field.min.x + 8.0, field.center().y), Align2::LEFT_CENTER, format!("⌕  {typed}{cursor}"), text(14.0), colour::TEXT);
    y = field.max.y + 8.0;
    // What the last mod did and the keys, at the bottom.
    let footer = p.layout(c.footer.clone(), text(11.5), colour::TEXT_2, inner.width());
    let status = c.status.as_ref().map(|(t, tone)| p.layout(t.clone(), text(13.0), of(*tone), inner.width()));
    let bottom_h = footer.size().y + status.as_ref().map_or(0.0, |s| s.size().y + 6.0) + 10.0;
    let list_room = (inner.max.y - bottom_h - y).max(0.0);
    // The list, rolled so that the chosen row shows.
    const ROW: f32 = 25.0;
    let heights: Vec<f32> = c.lines.iter().map(|_| ROW).collect();
    let from = first_shown(&heights, 0.0, c.at.min(c.lines.len().saturating_sub(1)), list_room);
    for (n, line) in c.lines.iter().enumerate().skip(from) {
        if y + ROW > inner.max.y - bottom_h + 0.5 {
            break;
        }
        let row = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), ROW));
        if line.header {
            p.text(pos2(row.min.x, row.center().y + 2.0), Align2::LEFT_CENTER, &line.label, text(12.0), colour::TEXT_2);
        } else {
            if c.focused && n == c.at {
                p.rect_filled(row, CornerRadius::same(5), colour::AMBER.gamma_multiply(0.18));
                p.rect_stroke(row, CornerRadius::same(5), Stroke::new(1.0, colour::FOCUS), StrokeKind::Inside);
            }
            let value = p.layout_no_wrap(line.value.clone(), text(13.0), of(line.tone));
            let room = (row.width() - value.size().x - 22.0).max(20.0);
            let label = p.layout(line.label.clone(), text(14.0), colour::TEXT, room);
            p.galley(pos2(row.min.x + 6.0, row.center().y - label.size().y.min(ROW) / 2.0), label, colour::TEXT);
            p.galley(pos2(row.max.x - 6.0 - value.size().x, row.center().y - value.size().y / 2.0), value, of(line.tone));
        }
        y += ROW;
    }
    let mut y = inner.max.y - bottom_h + 10.0;
    p.line_segment([pos2(inner.min.x, y - 6.0), pos2(inner.max.x, y - 6.0)], Stroke::new(1.0, colour::OUTLINE));
    if let Some(status) = status {
        let h = status.size().y;
        p.galley(pos2(inner.min.x, y), status, colour::TEXT);
        y += h + 6.0;
    }
    p.galley(pos2(inner.min.x, y), footer, colour::TEXT_2);
}

fn paint(ctx: &egui::Context, screen: &Screen, points: egui::Vec2, has: &[Option<(u32, u32)>; PICTURES]) {
    let p = ctx.layer_painter(egui::LayerId::background());
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    // A light veil over the game, then the panel, see-through.
    p.rect_filled(Rect::from_min_size(Pos2::ZERO, points), CornerRadius::ZERO, Color32::from_black_alpha(40));
    let panel = panel_in(points);
    match has[PANEL] {
        Some(size) => {
            for (to, from) in nine(panel.expand(12.0), 32.0, size, 96.0) {
                p.image(TextureId::User(PANEL as u64), to, from, Color32::WHITE.gamma_multiply(0.82));
            }
        }
        None => {
            p.rect_filled(panel, CornerRadius::same(16), colour::GROUND.gamma_multiply(0.78));
            p.rect_stroke(panel, CornerRadius::same(16), Stroke::new(1.5, colour::OUTLINE), StrokeKind::Inside);
        }
    }
    let inner = panel.shrink(24.0);

    // The head: the logo (or its name written) and what this is.
    let head = Rect::from_min_size(inner.min, vec2(inner.width(), 40.0));
    match has[LOGO] {
        Some((w, h)) => {
            let height = 36.0;
            let to = Rect::from_min_size(
                pos2(head.min.x, head.center().y - height / 2.0),
                vec2(height * w as f32 / h as f32, height),
            );
            p.image(TextureId::User(LOGO as u64), to, whole, Color32::WHITE);
        }
        None => {
            p.text(head.left_center(), Align2::LEFT_CENTER, "FAVELA", text(28.0), colour::AMBER);
        }
    }
    p.text(head.right_center(), Align2::RIGHT_CENTER, &screen.title, text(17.0), colour::TEXT_2);

    // The foot, laid out first to know its height.
    let hints = p.layout(screen.hints.clone(), text(13.0), colour::TEXT_2, inner.width());
    let note = screen.note.as_ref().map(|(note, tone)| p.layout(note.clone(), text(15.0), of(*tone), inner.width()));
    let note_height = note.as_ref().map_or(0.0, |n| n.size().y + 8.0);
    let foot = inner.max.y - hints.size().y - note_height;
    p.line_segment([pos2(inner.min.x, foot - 10.0), pos2(inner.max.x, foot - 10.0)], Stroke::new(1.0, colour::OUTLINE));
    if let Some(note) = note {
        p.galley(pos2(inner.min.x, foot), note, colour::TEXT);
    }
    p.galley(pos2(inner.min.x, foot + note_height), hints, colour::TEXT_2);

    let body = Rect::from_min_max(pos2(inner.min.x, head.max.y + 16.0), pos2(inner.max.x, foot - 22.0));

    // The tabs, down the left side: closer together where all do not fit at their size (FAVELA:
    // twelve since the Mecânicas tab, more than a short picture's panel holds at 50 points each).
    let side = 216.0f32.min(body.width() * 0.35);
    let (step, tall) = tab_rows(body.height(), screen.tabs.len());
    for (at, tab) in screen.tabs.iter().enumerate() {
        let row = Rect::from_min_size(pos2(body.min.x, body.min.y + at as f32 * step), vec2(side, tall));
        if row.max.y > body.max.y + 0.5 {
            break;
        }
        let here = at == screen.tab;
        if here {
            p.rect_filled(row, ROUND, colour::SURFACE);
            p.rect_stroke(row, ROUND, Stroke::new(1.5, colour::AMBER), StrokeKind::Inside);
        } else {
            p.rect_filled(row, ROUND, colour::SURFACE.gamma_multiply(0.45));
        }
        let mut x = row.min.x + 14.0;
        if has[icon(tab.icon)].is_some() {
            let side = 24.0f32.min(tall - 6.0).max(1.0);
            let to = Rect::from_min_size(pos2(x, row.center().y - side / 2.0), vec2(side, side));
            p.image(TextureId::User(icon(tab.icon) as u64), to, whole, Color32::WHITE.gamma_multiply(if here { 1.0 } else { 0.7 }));
            x += side + 10.0;
        }
        let tone = if here { colour::TEXT } else { colour::TEXT_2 };
        let name = p.text(pos2(x, row.center().y), Align2::LEFT_CENTER, &tab.name, text(if tall < 32.0 { 14.0 } else { 16.0 }), tone);
        // FAVELA (13/12): whose its options are, after the name where there is room.
        // (14/12, design 042: the marks are square on the 24 grid with its own
        // margin: 16 points, the smallest the design allows, beside the name.)
        let mut mx = name.max.x + 6.0;
        let high = MARK_TAB.min(tall - 8.0).max(1.0);
        for &m in &tab.marks {
            match mark_at(has, m, mx, row.center().y, high) {
                Some(to) if to.max.x <= row.max.x - 8.0 => {
                    p.image(TextureId::User(mark(m) as u64), to, whole, mark_tint(here));
                    mx = to.max.x + 4.0;
                }
                _ => break,
            }
        }
    }

    // The tab's options, rolling with the chosen one, which shows what it
    // does, how it stands and when a change takes effect.
    const GAP: f32 = 6.0;
    // (A group's name over its lines: lower than a line.)
    const HEADER: f32 = 28.0;
    let list = Rect::from_min_max(pos2(body.min.x + side + 18.0, body.min.y), body.max);
    let wide = list.width() - 12.0;
    let chosen = screen.lines.get(screen.at).map(|line| {
        let part = |t: &str, size: f32, tone: Color32| {
            (!t.is_empty()).then(|| p.layout(t.to_owned(), text(size), tone, wide - 32.0))
        };
        [part(&line.about, 14.0, colour::TEXT_2), part(&line.status, 14.0, colour::FOCUS), part(&line.seal, 13.0, of(line.tone))]
    });
    let more: f32 = chosen.iter().flatten().flatten().map(|g| g.size().y + 4.0).sum();
    let heights: Vec<f32> = screen
        .lines
        .iter()
        .enumerate()
        .map(|(at, line)| {
            if line.header {
                HEADER
            } else if at == screen.at && more > 0.0 {
                46.0 + more
            } else {
                40.0
            }
        })
        .collect();
    let first = first_shown(&heights, GAP, screen.at, list.height());
    let mut y = list.min.y;
    let mut last = first;
    for (at, line) in screen.lines.iter().enumerate().skip(first) {
        let row = Rect::from_min_size(pos2(list.min.x, y), vec2(wide, heights[at]));
        if row.max.y > list.max.y && at != screen.at {
            break;
        }
        last = at + 1;
        if line.header {
            // A group's name: in the kit's amber, no box, never chosen.
            p.text(pos2(row.min.x + 6.0, row.max.y - 9.0), Align2::LEFT_CENTER, &line.label, text(15.0), colour::AMBER);
            y += heights[at] + GAP;
            continue;
        }
        let here = at == screen.at;
        p.rect_filled(row, ROUND, if here { colour::SURFACE } else { colour::SURFACE.gamma_multiply(0.45) });
        if here {
            p.rect_stroke(row, ROUND, Stroke::new(2.0, colour::FOCUS), StrokeKind::Inside);
        }
        let label = p.text(pos2(row.min.x + 16.0, row.min.y + 20.0), Align2::LEFT_CENTER, &line.label, text(17.0), colour::TEXT);
        // FAVELA (13/12): whose the option is, after its label (the labels stay in line).
        if let Some(m) = line.mark
            && let Some(to) = mark_at(has, m, label.max.x + 8.0, row.min.y + 20.0, MARK_LINE)
        {
            p.image(TextureId::User(mark(m) as u64), to, whole, mark_tint(here));
        }
        let value = if here { format!("\u{2039}  {}  \u{203a}", line.value) } else { line.value.clone() };
        let tone = match (here, line.choosing) {
            (_, true) => colour::WARNING,
            (true, _) => colour::AMBER,
            _ => colour::TEXT_2,
        };
        p.text(pos2(row.max.x - 16.0, row.min.y + 20.0), Align2::RIGHT_CENTER, value, text(17.0), tone);
        if here {
            let mut below = row.min.y + 38.0;
            for part in chosen.iter().flatten().flatten() {
                p.galley(pos2(row.min.x + 16.0, below), part.clone(), colour::TEXT_2);
                below += part.size().y + 4.0;
            }
        }
        y += heights[at] + GAP;
    }
    // How far down the list this is, when not all of it shows.
    let count = screen.lines.len();
    if first > 0 || last < count {
        let track = Rect::from_min_max(pos2(list.max.x - 4.0, list.min.y), list.max);
        p.rect_filled(track, CornerRadius::same(2), colour::SURFACE);
        let along = |n: usize| track.min.y + track.height() * n as f32 / count as f32;
        let thumb = Rect::from_min_max(pos2(track.min.x, along(first)), pos2(track.max.x, along(last)));
        p.rect_filled(thumb, CornerRadius::same(2), colour::AMBER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_grows_with_the_picture_and_stays_on_it() {
        assert_eq!((scale(720), scale(1080), scale(2160), scale(8000)), (1.0, 1.0, 2.0, 3.0));
        for size in [vec2(1920.0, 1080.0), vec2(1280.0, 720.0), vec2(400.0, 300.0)] {
            let at = panel_in(size);
            assert!(at.min.x >= 0.0 && at.min.y >= 0.0 && at.max.x <= size.x && at.max.y <= size.y, "{size:?} {at:?}");
        }
    }

    #[test]
    fn every_tab_fits_down_the_side_where_there_is_room_for_it() {
        // A 1080p picture's column holds twelve tabs at their size; a 720p one, closer together.
        assert_eq!(tab_rows(640.0, 12), (50.0, 44.0));
        let (step, tall) = tab_rows(500.0, 12);
        assert!(step * 11.0 + tall <= 500.0 && tall >= 24.0, "{step} {tall}");
        // Never thinner than a line of text: what does not fit then is not drawn.
        assert_eq!(tab_rows(100.0, 12), (30.0, 24.0));
        assert_eq!(tab_rows(640.0, 0), (50.0, 44.0));
    }

    #[test]
    fn the_list_rolls_to_keep_the_chosen_row_in_sight() {
        let rows = [40.0, 40.0, 80.0, 40.0, 40.0];
        assert_eq!(first_shown(&rows, 6.0, 4, 1000.0), 0);
        assert_eq!(first_shown(&rows, 6.0, 1, 100.0), 0);
        assert_eq!(first_shown(&rows, 6.0, 2, 100.0), 2);
        assert_eq!(first_shown(&rows, 6.0, 4, 100.0), 3);
        // A row taller than the room shows all the same; no row, the top.
        assert_eq!(first_shown(&rows, 6.0, 2, 50.0), 2);
        assert_eq!(first_shown(&rows, 6.0, 9, 50.0), 0);
        assert_eq!(first_shown(&[], 6.0, 0, 50.0), 0);
    }

    #[test]
    fn a_picture_in_nine_keeps_its_corners() {
        let to = Rect::from_min_max(pos2(100.0, 50.0), pos2(1300.0, 750.0));
        let pieces = nine(to, 48.0, (1920, 1080), 96.0);
        assert_eq!(pieces[0].0, Rect::from_min_max(pos2(100.0, 50.0), pos2(148.0, 98.0)));
        assert_eq!(pieces[0].1, Rect::from_min_max(pos2(0.0, 0.0), pos2(0.05, 96.0 / 1080.0)));
        assert_eq!((pieces[8].0.max, pieces[8].1.max), (to.max, pos2(1.0, 1.0)));
    }

    #[test]
    fn what_is_no_picture_is_not_read() {
        assert!(png(b"not a picture".to_vec()).is_none() && png(Vec::new()).is_none());
        // (Without the kit's folder only the marks, which are in the program.)
        let art = Art::read(None);
        assert!(art.pictures[..FIRST_MARK].iter().all(Option::is_none));
        assert!(art.pictures[FIRST_MARK..].iter().all(Option::is_some));
    }

    /// With the system's type: a screen comes out as triangles, the letters'
    /// texture with the first, and a screen past the list's end too.
    #[test]
    fn a_screen_is_triangles() {
        let Some(mut look) = Look::new(&Art::read(None)) else {
            eprintln!("no type to write with on this machine: the menu's layout is not tried");
            return;
        };
        let menu = |n, at| Shown::Menu(super::super::tests::screen(n, at));
        let first = look.frame(&menu(40, 25), (3840, 2160), 0.0);
        assert!(!first.primitives.is_empty() && !first.set.is_empty());
        assert_eq!(first.scale, 2.0);
        assert!(!look.frame(&menu(0, 0), (3840, 2160), 0.1).primitives.is_empty());
        let hint = Hint { key: "F10".into(), says: "abre o menu avançado".into(), about: "Gráficos".into(), opacity: 1.0 };
        let hint = look.frame(&Shown::Hint(hint), (3840, 2160), 0.2);
        // All of it near the top, in the middle third.
        let mut all = egui::Rect::NOTHING;
        for part in &hint.primitives {
            if let egui::epaint::Primitive::Mesh(mesh) = &part.primitive {
                mesh.vertices.iter().for_each(|v| all.extend_with(v.pos));
            }
        }
        assert!(all.min.y > 80.0 && all.max.y < 220.0 && all.min.x > 640.0 && all.max.x < 1280.0, "{all:?}");
        // An achievement's notice: low in the middle.
        let toast = Toast { says: "Conquista desbloqueada".into(), title: "Primeira partida".into(), opacity: 1.0 };
        // The small window at either side: triangles, and never over the middle.
        for right in [false, true] {
            let small = look.frame(&Shown::Compact(super::super::tests::compact(right)), (3840, 2160), 0.4);
            assert!(!small.primitives.is_empty());
            let at = compact_in(vec2(3840.0 / 2.0, 2160.0 / 2.0), right);
            assert!(!at.contains(pos2(1920.0 / 2.0, 1080.0 / 2.0)) && at.width() <= 360.0);
        }
        let toast = look.frame(&Shown::Toast(toast), (3840, 2160), 0.3);
        let mut all = egui::Rect::NOTHING;
        for part in &toast.primitives {
            if let egui::epaint::Primitive::Mesh(mesh) = &part.primitive {
                mesh.vertices.iter().for_each(|v| all.extend_with(v.pos));
            }
        }
        assert!(all.min.y > 800.0 && all.max.y < 980.0 && all.min.x > 500.0 && all.max.x < 1420.0, "{all:?}");
    }
}
