//! 22/12: the player's own pad, or keyboard and mouse, drawn over the lines
//! of the "Meu controle" tab, with a line from each button to what it does.
//! The drawings are our own (made by code, no maker's picture or logo), the
//! very files the launcher has: a folder for each model with `base.png`,
//! `acesa/PART.png` (that part lit), `uso/PART.png` (a quieter light, the
//! keys') and `pecas.json` (where each part is, in fractions of the picture).
//!
//! `larp-hle` says what each part does and which are lit ([`Drawing`]); this
//! module places it, paints it and says what is under the pointer
//! ([`super::Hit::Part`]). With no [`Drawing`] nothing here runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};

use super::look::{self, Ink, Picture, colour};
use super::{Hit, Screen};

/// How a part is lit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Light {
    #[default]
    Off,
    /// It does something (the keys').
    Used,
    /// Chosen, or held down on the pad now.
    On,
}

/// A part of what is drawn: a button, a key.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Part {
    /// Its drawing, by its place in [`Drawing::boards`].
    pub board: usize,
    /// Its name in `pecas.json`.
    pub part: String,
    /// What is printed on it, and what it does.
    pub name: String,
    pub does: String,
    pub light: Light,
    /// The player may choose it.
    pub pick: bool,
    /// Its label's turn for a place, the lowest first; `None`: no label.
    pub rank: Option<usize>,
}

/// What is drawn: one pad, or a keyboard and a mouse beside it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drawing {
    pub boards: Vec<String>,
    pub parts: Vec<Part>,
    /// The part chosen, by its place in `parts`.
    pub chosen: Option<usize>,
}

impl Drawing {
    /// Whether every part and label is where `other` has it (only lights
    /// differ): what was under the pointer still is.
    pub(super) fn same_places(&self, other: &Drawing) -> bool {
        self.boards == other.boards
            && self.chosen == other.chosen
            && self.parts.len() == other.parts.len()
            && self.parts.iter().zip(&other.parts).all(|(a, b)| {
                (a.board, &a.part, &a.name, &a.does, a.pick, a.rank) == (b.board, &b.part, &b.name, &b.does, b.pick, b.rank)
            })
    }
}

/// Where a part is, in fractions of its drawing.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub part: String,
    /// The part's own area, and its lit picture's: x, y, width, height.
    pub area: [f32; 4],
    pub picture: [f32; 4],
    /// Its second area, where the part is in two places (both Enters).
    pub also: Option<[f32; 4]>,
    /// Where its line touches it, and the bend before, where it has one.
    pub anchor: Option<[f32; 2]>,
    pub bend: Option<[f32; 2]>,
    /// The side of its label (true: the left), and its height there.
    pub left: Option<bool>,
    pub label_y: f32,
}

/// A drawing's measures.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub dir: PathBuf,
    /// Its height over its width.
    pub ratio: f32,
    pub places: Vec<Place>,
}

impl Model {
    pub fn place(&self, part: &str) -> Option<&Place> {
        self.places.iter().find(|p| p.part == part)
    }
}

/// The drawings' folder: `LARP_CONTROLE_ART`, else `controle` in the menu's.
fn folder() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LARP_CONTROLE_ART").filter(|v| !v.is_empty()) {
        return Some(dir.into());
    }
    Some(super::draw::art_folder()?.join("controle"))
}

/// The drawing `name`, read once; `None` where its files are not there or
/// not right (the tab then has its lines alone).
pub fn model(name: &str) -> Option<Arc<Model>> {
    static READ: LazyLock<Mutex<HashMap<String, Option<Arc<Model>>>>> = LazyLock::new(Default::default);
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(was) = read.get(name) {
        return was.clone();
    }
    let made = folder().and_then(|f| {
        let found = read_model(&f.join(name));
        if found.is_none() {
            tracing::warn!(folder = %f.display(), name, "menu: a pad's drawing is not there or cannot be read");
        }
        found
    });
    let made = made.map(Arc::new);
    read.insert(name.to_owned(), made.clone());
    made
}

pub(super) fn read_model(dir: &Path) -> Option<Model> {
    let text = std::fs::read_to_string(dir.join("pecas.json")).ok()?;
    if !dir.join("base.png").is_file() {
        return None;
    }
    let json = Json::read(&text)?;
    let (wide, high) = (json.get("largura")?.number()?, json.get("altura")?.number()?);
    if !(wide > 0.0 && high > 0.0) {
        return None;
    }
    let Json::Map(parts) = json.get("pecas")? else { return None };
    let places = parts
        .iter()
        // (A part's name is also its picture's file.)
        .filter(|(name, _)| name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .map(|(name, p)| {
            Some(Place {
                part: name.clone(),
                area: p.get("area")?.numbers()?,
                picture: p.get("imagem")?.numbers()?,
                also: p.get("area2").and_then(Json::numbers),
                anchor: p.get("ancora").and_then(Json::numbers),
                bend: p.get("dobra").and_then(Json::numbers),
                left: match p.get("lado") {
                    Some(Json::Text(side)) => Some(side == "E"),
                    _ => None,
                },
                label_y: p.get("rotulo_y").and_then(Json::number).unwrap_or(0.0),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (!places.is_empty()).then(|| Model { dir: dir.to_path_buf(), ratio: high / wide, places })
}

/// As much of JSON as `pecas.json` has.
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Number(f32),
    Text(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
    /// true, false, null.
    Word,
}

impl Json {
    fn read(text: &str) -> Option<Json> {
        let mut rest = text.trim_start_matches('\u{FEFF}');
        let json = Json::value(&mut rest, 0)?;
        rest.trim().is_empty().then_some(json)
    }

    fn value(rest: &mut &str, deep: usize) -> Option<Json> {
        *rest = rest.trim_start();
        let first = rest.chars().next().filter(|_| deep < 8)?;
        match first {
            '{' | '[' => {
                *rest = &rest[1..];
                let end = if first == '{' { '}' } else { ']' };
                let (mut map, mut list) = (Vec::new(), Vec::new());
                loop {
                    *rest = rest.trim_start();
                    if let Some(after) = rest.strip_prefix(end) {
                        *rest = after;
                        break;
                    }
                    if first == '{' {
                        let Json::Text(name) = Json::value(rest, deep + 1)? else { return None };
                        *rest = rest.trim_start().strip_prefix(':')?;
                        map.push((name, Json::value(rest, deep + 1)?));
                    } else {
                        list.push(Json::value(rest, deep + 1)?);
                    }
                    *rest = rest.trim_start();
                    match rest.strip_prefix(',') {
                        Some(after) => *rest = after,
                        None if rest.starts_with(end) => {}
                        None => return None,
                    }
                }
                Some(if first == '{' { Json::Map(map) } else { Json::List(list) })
            }
            // (Its words are plain names: one with an escape is not read.)
            '"' => {
                let (word, after) = rest[1..].split_once('"')?;
                *rest = after;
                (!word.contains('\\')).then(|| Json::Text(word.to_owned()))
            }
            _ => {
                let end = rest.find([',', '}', ']', ' ', '\n', '\r', '\t']).unwrap_or(rest.len());
                let (word, after) = rest.split_at(end);
                *rest = after;
                match word {
                    "true" | "false" | "null" => Some(Json::Word),
                    _ => word.parse().ok().filter(|n: &f32| n.is_finite()).map(Json::Number),
                }
            }
        }
    }

    fn get(&self, name: &str) -> Option<&Json> {
        match self {
            Json::Map(map) => map.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }

    fn number(&self) -> Option<f32> {
        match self {
            Json::Number(n) => Some(*n),
            _ => None,
        }
    }

    fn numbers<const N: usize>(&self) -> Option<[f32; N]> {
        let Json::List(list) = self else { return None };
        let all: Vec<f32> = list.iter().map(Json::number).collect::<Option<_>>()?;
        all.try_into().ok()
    }
}

/// The drawings as they were painted last: each model's picture at the size
/// it has on the screen (made by the mean of what each pixel covers, so that
/// it is sharp at any size), with the lit parts in it, in one texture.
#[derive(Default)]
pub(super) struct Boards {
    made: Vec<Board>,
    /// The models whose picture cannot be read: said once, not tried at each frame.
    broken: Vec<String>,
}

impl std::fmt::Debug for Boards {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Boards").field("made", &self.made.len()).finish()
    }
}

struct Board {
    model: String,
    size: (u32, u32),
    base: Picture,
    /// The lit pictures read so far, by the part and its light, with where
    /// each goes; `None`: not there.
    lit: HashMap<(String, bool), Option<((u32, u32), Picture)>>,
    shown: Vec<(String, Light)>,
    texture: egui::TextureHandle,
}

/// How many models' pictures are kept (a pad, or a keyboard and a mouse).
const KEPT: usize = 3;

impl Boards {
    /// The texture of `model` with `lights` on, `size` pixels.
    fn texture(&mut self, ctx: &egui::Context, name: &str, model: &Model, size: (u32, u32), lights: &[(String, Light)]) -> Option<egui::TextureId> {
        if self.broken.iter().any(|b| b == name) {
            return None;
        }
        let at = match self.made.iter().position(|b| b.model == name) {
            Some(at) if self.made[at].size == size => at,
            was => {
                let Some(whole) = std::fs::read(model.dir.join("base.png")).ok().and_then(look::png) else {
                    tracing::warn!(folder = %model.dir.display(), "menu: a pad's picture cannot be read");
                    self.broken.push(name.to_owned());
                    return None;
                };
                let base = look::resized(&whole, size.0, size.1);
                let image = image(&base);
                match was {
                    // (Another size: the same texture made anew, so that its
                    // place in the card's heap is taken once for each change.)
                    Some(at) => {
                        let b = &mut self.made[at];
                        b.texture.set(image, egui::TextureOptions::LINEAR);
                        (b.size, b.base, b.lit, b.shown) = (size, base, HashMap::new(), Vec::new());
                        at
                    }
                    None => {
                        if self.made.len() >= KEPT {
                            self.made.remove(0);
                        }
                        let texture = ctx.load_texture(format!("favela-controle-{name}"), image, egui::TextureOptions::LINEAR);
                        self.made.push(Board { model: name.to_owned(), size, base, lit: HashMap::new(), shown: Vec::new(), texture });
                        self.made.len() - 1
                    }
                }
            }
        };
        let board = &mut self.made[at];
        if board.shown != lights {
            let mut whole = board.base.clone();
            for (part, light) in lights {
                let key = (part.clone(), *light == Light::On);
                let lit = board.lit.entry(key).or_insert_with(|| lit_picture(model, part, *light, size));
                if let Some((to, picture)) = lit {
                    over(&mut whole, picture, *to);
                }
            }
            board.texture.set(image(&whole), egui::TextureOptions::LINEAR);
            board.shown = lights.to_vec();
        }
        Some(board.texture.id())
    }
}

fn image(p: &Picture) -> egui::ColorImage {
    egui::ColorImage::from_rgba_premultiplied([p.size.0 as usize, p.size.1 as usize], &p.rgba)
}

/// `part`'s lit picture, at the size it has in a drawing of `size`, and where.
fn lit_picture(model: &Model, part: &str, light: Light, size: (u32, u32)) -> Option<((u32, u32), Picture)> {
    let file = format!("{part}.png");
    let quiet = model.dir.join("uso").join(&file);
    let from = if light == Light::Used && quiet.is_file() { quiet } else { model.dir.join("acesa").join(&file) };
    let picture = look::png(std::fs::read(from).ok()?)?;
    let [x, y, w, h] = model.place(part)?.picture;
    let (wide, high) = (size.0 as f32, size.1 as f32);
    let edge = |v: f32, most: f32| v.round().clamp(0.0, most) as u32;
    let (x0, y0) = (edge(x * wide, wide), edge(y * high, high));
    let (x1, y1) = (edge((x + w) * wide, wide), edge((y + h) * high, high));
    (x1 > x0 && y1 > y0).then(|| ((x0, y0), look::resized(&picture, x1 - x0, y1 - y0)))
}

/// `p` over `whole` at `to` (both with the alpha multiplied in).
fn over(whole: &mut Picture, p: &Picture, to: (u32, u32)) {
    let (w, h) = (p.size.0.min(whole.size.0.saturating_sub(to.0)), p.size.1.min(whole.size.1.saturating_sub(to.1)));
    for y in 0..h {
        for x in 0..w {
            let from = ((y * p.size.0 + x) * 4) as usize;
            let at = (((y + to.1) * whole.size.0 + x + to.0) * 4) as usize;
            let rest = 255 - u32::from(p.rgba[from + 3]);
            for c in 0..4 {
                let under = (u32::from(whole.rgba[at + c]) * rest + 127) / 255;
                whole.rgba[at + c] = (u32::from(p.rgba[from + c]) + under).min(255) as u8;
            }
        }
    }
}

/// The panel's place with a drawing: wider and higher than the menu's own,
/// where the screen has the room.
pub(super) fn panel_in(points: Vec2) -> Rect {
    let size = vec2(1480.0f32.min(points.x - 32.0).max(1.0), 960.0f32.min(points.y - 32.0).max(1.0));
    Rect::from_center_size(pos2(points.x / 2.0, points.y / 2.0), size)
}

/// How high the drawing is in a list `room` points high: the lines under it
/// keep the rest (23/12: six of them on 1080p, so that whose drawing it is,
/// the presets and the button are all in sight as the tab opens).
pub(super) fn height_in(room: f32) -> f32 {
    (room * 0.56).min(560.0).max(1.0)
}

/// The labels' words: a button's name, and what it does.
const NAME: f32 = 12.5;
const DOES: f32 = 14.0;
/// The label's inner margin, and the most it is high.
const PAD: f32 = 8.0;
const LABEL: f32 = 28.0;

/// Where a label goes, and the points of its line from it to the part.
struct Label {
    n: usize,
    rect: Rect,
    line: Vec<Pos2>,
    name: Arc<egui::Galley>,
    does: Arc<egui::Galley>,
    /// The name after what it does (the left column's, nearest the drawing).
    name_last: bool,
}

/// The drawing painted in `area`: where each part and each label is, for the
/// pointer (a label before the parts, the smaller part before the larger).
pub(super) fn paint(ink: &mut Ink, d: &Drawing, screen: &Screen, area: Rect, boards: &mut Boards) -> Vec<(usize, Rect)> {
    let models: Vec<Arc<Model>> = match d.boards.iter().map(|b| model(b)).collect::<Option<Vec<_>>>() {
        Some(m) => m,
        None => return Vec::new(),
    };
    let (at, labels) = match &models[..] {
        [pad] => {
            let (r, labels) = pad_layout(ink, d, pad, area);
            (vec![r], labels)
        }
        [keyboard, mouse] => keys_layout(ink, d, keyboard, mouse, area),
        _ => return Vec::new(),
    };
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let ctx = ink.p.ctx().clone();
    for (b, (name, model)) in d.boards.iter().zip(&models).enumerate() {
        // (Used first: a chosen key's stronger light is over its neighbours'.)
        let mut lights: Vec<(String, Light)> =
            d.parts.iter().filter(|p| p.board == b && p.light != Light::Off).map(|p| (p.part.clone(), p.light)).collect();
        lights.sort_by_key(|(_, l)| *l == Light::On);
        let size = ((at[b].width() * ink.ppp).round().max(1.0) as u32, (at[b].height() * ink.ppp).round().max(1.0) as u32);
        if let Some(texture) = boards.texture(&ctx, name, model, size, &lights) {
            // (On whole pixels: the picture is made at just that size.)
            let min = pos2((at[b].min.x * ink.ppp).round() / ink.ppp, (at[b].min.y * ink.ppp).round() / ink.ppp);
            ink.p.image(texture, Rect::from_min_size(min, vec2(size.0 as f32, size.1 as f32) / ink.ppp), whole, Color32::WHITE);
        }
    }

    let mut parts: Vec<(usize, Rect)> = Vec::new();
    for (n, p) in d.parts.iter().enumerate().filter(|(_, p)| p.pick) {
        let Some(place) = models.get(p.board).and_then(|m| m.place(&p.part)) else { continue };
        let on = at[p.board];
        for [x, y, w, h] in std::iter::once(place.area).chain(place.also) {
            let r = Rect::from_min_size(on.min + vec2(x, y) * on.size(), vec2(w, h) * on.size());
            if screen.hover == Some(Hit::Part(n)) || d.chosen == Some(n) {
                let tone = if d.chosen == Some(n) { colour::FOCUS } else { colour::TEXT };
                ink.p.rect_stroke(r.expand(2.0), CornerRadius::same(6), Stroke::new(1.5, tone), StrokeKind::Outside);
            }
            parts.push((n, r));
        }
    }
    parts.sort_by(|a, b| a.1.area().total_cmp(&b.1.area()));

    // The lines first, each over a dark edge so that it reads on any part of
    // the drawing; the chosen one's last.
    for strong in [false, true] {
        for l in labels.iter().filter(|l| (d.chosen == Some(l.n)) == strong) {
            let tone = if strong { colour::AMBER } else { colour::TEXT_2.gamma_multiply(0.8) };
            let wide = if strong { 2.0 } else { 1.2 };
            ink.p.add(egui::Shape::line(l.line.clone(), Stroke::new(wide + 2.0, colour::SURFACE.gamma_multiply(0.7))));
            ink.p.add(egui::Shape::line(l.line.clone(), Stroke::new(wide, tone)));
            if let Some(&end) = l.line.last() {
                ink.p.circle(end, 3.5, tone, Stroke::new(1.0, colour::SURFACE));
            }
        }
    }
    let mut hits = Vec::new();
    for l in labels {
        let (chosen, over) = (d.chosen == Some(l.n), screen.hover == Some(Hit::Part(l.n)));
        let round = CornerRadius::same(6);
        ink.p.rect_filled(l.rect, round, if over { colour::OUTLINE } else { colour::GROUND });
        ink.p.rect_stroke(l.rect, round, Stroke::new(if chosen { 1.5 } else { 1.0 }, if chosen { colour::AMBER } else { colour::OUTLINE }), StrokeKind::Inside);
        let middle = l.rect.center().y;
        let mut x = l.rect.min.x + PAD;
        let (name, does) = ((l.name, colour::TEXT_2), (l.does, colour::TEXT));
        for (g, tone) in if l.name_last { [does, name] } else { [name, does] } {
            let wide = g.size().x;
            ink.galley(pos2(x, middle - g.size().y / 2.0), g, tone);
            x += wide + PAD;
        }
        hits.push((l.n, l.rect));
    }
    hits.extend(parts);
    hits
}

/// A label's words, at most `most` wide with its margins, and its size.
fn words(ink: &Ink, p: &Part, most: f32) -> (Arc<egui::Galley>, Arc<egui::Galley>, f32) {
    let name = ink.line(&p.name, NAME, colour::TEXT_2, most * 0.45);
    let does = ink.line(&p.does, DOES, colour::TEXT, most - name.size().x - 3.0 * PAD);
    let wide = name.size().x + does.size().x + 3.0 * PAD;
    (name, does, wide)
}

/// A pad in the middle of `area`, its labels in a column at each side.
fn pad_layout(ink: &Ink, d: &Drawing, model: &Model, area: Rect) -> (Rect, Vec<Label>) {
    let column = (area.width() * 0.27).clamp(60.0, 320.0);
    let wide = (area.width() - 2.0 * column - 60.0).min(area.height() * 0.97 / model.ratio).max(1.0);
    let r = Rect::from_center_size(area.center(), vec2(wide, wide * model.ratio));
    let node = |f: [f32; 2]| r.min + vec2(f[0], f[1]) * r.size();
    let mut labels = Vec::new();
    for left in [true, false] {
        let mut side: Vec<(usize, &Part, &Place)> = d
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.rank.is_some())
            .filter_map(|(n, p)| Some((n, p, model.place(&p.part)?)))
            .filter(|(_, _, place)| place.left == Some(left) && place.anchor.is_some())
            .collect();
        side.sort_by(|a, b| a.2.label_y.total_cmp(&b.2.label_y));
        // (Every label has its own row, also where the drawing is small.)
        let step = area.height() / side.len().max(1) as f32;
        let high = LABEL.min(step - 2.0).max(1.0);
        for (row, (n, p, place)) in side.into_iter().enumerate() {
            let (name, does, w) = words(ink, p, column);
            let y = area.min.y + (row as f32 + 0.5) * step;
            let edge = if left { r.min.x - 26.0 } else { r.max.x + 26.0 };
            let rect = Rect::from_min_size(pos2(if left { edge - w } else { edge }, y - high / 2.0), vec2(w, high));
            let mut line = vec![pos2(edge, y), pos2(edge + if left { 14.0 } else { -14.0 }, y)];
            line.extend(place.bend.map(node));
            line.extend(place.anchor.map(node));
            labels.push(Label { n, rect, line, name, does, name_last: left });
        }
    }
    (r, labels)
}

/// The keyboard and the mouse beside each other, their labels in a row over
/// and a row under them; the mouse's, whose names are the longest, one over
/// the other (23/12: side by side they were cut).
fn keys_layout(ink: &Ink, d: &Drawing, keyboard: &Model, mouse: &Model, area: Rect) -> (Vec<Rect>, Vec<Label>) {
    let row = LABEL + 18.0;
    let room = (area.height() - 2.0 * row).max(1.0);
    const BETWEEN: f32 = 36.0;
    /// From a mouse's label to the one over it.
    const STEP: f32 = LABEL + 4.0;
    let mouse_high = (room - 2.0 * (STEP - 8.0)).max(1.0).min(area.width() * 0.16 * mouse.ratio);
    let mouse_wide = mouse_high / mouse.ratio;
    let wide = (area.width() - mouse_wide - BETWEEN).min(room / keyboard.ratio).max(1.0);
    // (The pair in the middle, where the height is what binds.)
    let x = area.min.x + (area.width() - wide - BETWEEN - mouse_wide) / 2.0;
    let middle = area.center().y;
    let k = Rect::from_min_size(pos2(x, middle - wide * keyboard.ratio / 2.0), vec2(wide, wide * keyboard.ratio));
    let m = Rect::from_min_size(pos2(k.max.x + BETWEEN, middle - mouse_high / 2.0), vec2(mouse_wide, mouse_high));
    // (The mouse's labels are wider than the mouse: they take the end of the row.)
    let cut = area.max.x - mouse_wide.max(area.width() * 0.3);
    let mut labels = Vec::new();
    for (board, model, r, from, to) in [(0, keyboard, k, area.min.x, cut - 10.0), (1, mouse, m, cut, area.max.x)] {
        let mut asked: Vec<(usize, usize, &Part, &Place)> = d
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.board == board)
            .filter_map(|(n, p)| Some((p.rank?, n, p, model.place(&p.part)?)))
            .collect();
        asked.sort_by_key(|a| a.0);
        for top in [true, false] {
            // As many as fit, by their turn; then in the keys' own order.
            let mut fit = Vec::new();
            let mut used = 0.0;
            for &(_, n, p, place) in &asked {
                let [x, y, w, h] = place.area;
                let above = if board == 1 { matches!(p.part.as_str(), "Mouse1" | "Mouse2") } else { y + h / 2.0 < 0.5 };
                if above != top {
                    continue;
                }
                let (name, does, wide) = words(ink, p, if board == 1 { to - from - 48.0 } else { 300.0 });
                let full = if board == 1 { fit.len() == 2 } else { used + wide + 8.0 > to - from };
                if full {
                    continue;
                }
                used += wide + 8.0;
                let [ax, ay] = place.anchor.unwrap_or([x + w / 2.0, y + h * if top { 0.16 } else { 0.84 }]);
                fit.push((n, name, does, wide, r.min + vec2(ax, ay) * r.size()));
            }
            fit.sort_by(|a, b| a.4.x.total_cmp(&b.4.x));
            if board == 1 {
                // The left part's outside, from the left; the other nearer the
                // mouse, from the right: the first's line goes down beside it.
                let two = fit.len() == 2;
                for (at, (n, name, does, wide, end)) in fit.into_iter().enumerate() {
                    let outer = two && at == 0;
                    let row = at as f32 * STEP;
                    let y = if top { area.min.y + row } else { area.max.y - LABEL - row };
                    let rect = Rect::from_min_size(pos2(if outer { from } else { to - wide }, y), vec2(wide, LABEL));
                    let edge = if top { rect.max.y } else { rect.min.y };
                    let x = if outer { from + 24.0 } else { rect.center().x };
                    let mut line = vec![pos2(x, edge)];
                    if outer {
                        line.push(pos2(x, edge + if top { STEP + 2.0 } else { -STEP - 2.0 }));
                    }
                    line.push(end);
                    labels.push(Label { n, rect, line, name, does, name_last: false });
                }
                continue;
            }
            let xs = spread(&fit.iter().map(|f| (f.4.x, f.3)).collect::<Vec<_>>(), from, to);
            for (&x, (n, name, does, wide, end)) in xs.iter().zip(fit) {
                let y = if top { area.min.y } else { area.max.y - LABEL };
                let rect = Rect::from_min_size(pos2(x - wide / 2.0, y), vec2(wide, LABEL));
                let start = pos2(x, if top { rect.max.y } else { rect.min.y });
                labels.push(Label { n, rect, line: vec![start, end], name, does, name_last: false });
            }
        }
    }
    (vec![k, m], labels)
}

/// The labels' middles (each asks for one, and is so wide), as near what they
/// ask for as they can be between `from` and `to` with none over another.
fn spread(asked: &[(f32, f32)], from: f32, to: f32) -> Vec<f32> {
    let mut x = Vec::with_capacity(asked.len());
    let mut end = from;
    for &(at, wide) in asked {
        x.push(at.max(end + wide / 2.0));
        end = x[x.len() - 1] + wide / 2.0 + 8.0;
    }
    end = to;
    for (x, &(_, wide)) in x.iter_mut().zip(asked).rev() {
        *x = x.min(end - wide / 2.0);
        end = *x - wide / 2.0 - 8.0;
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_of_the_parts_is_read_and_a_broken_one_is_not() {
        let j = Json::read("\u{FEFF}{\"a\": [1, -2.5e-1], \"b\": {\"c\": \"E\"}, \"d\": null, \"e\": []}").unwrap();
        assert_eq!(j.get("a").unwrap().numbers::<2>(), Some([1.0, -0.25]));
        assert_eq!(j.get("a").unwrap().numbers::<3>(), None);
        assert_eq!(j.get("b").unwrap().get("c"), Some(&Json::Text("E".to_owned())));
        for bad in ["", "{", "{\"a\" 1}", "[1 2]", "{\"a\": 1} x", "[NaN]", "{a: 1}", "[[[[[[[[[[1]]]]]]]]]]", "\"a"] {
            assert_eq!(Json::read(bad), None, "{bad}");
        }
    }

    #[test]
    fn labels_never_cover_one_another() {
        for asked in [vec![(10.0, 80.0), (12.0, 60.0), (300.0, 100.0)], vec![(390.0, 100.0), (395.0, 100.0), (399.0, 100.0)], vec![]] {
            let x = spread(&asked, 0.0, 400.0);
            for n in 0..x.len() {
                assert!(x[n] - asked[n].1 / 2.0 >= -0.01 && x[n] + asked[n].1 / 2.0 <= 400.01, "{x:?}");
                assert!(n == 0 || x[n] - asked[n].1 / 2.0 >= x[n - 1] + asked[n - 1].1 / 2.0 + 7.9, "{x:?}");
            }
        }
    }

    #[test]
    fn a_lit_part_goes_over_the_drawing_within_it() {
        let mut whole = Picture { size: (2, 2), rgba: vec![100, 100, 100, 255].repeat(4) };
        let half = Picture { size: (2, 2), rgba: vec![128, 0, 0, 128].repeat(4) };
        over(&mut whole, &half, (1, 1));
        assert_eq!(&whole.rgba[..4], &[100, 100, 100, 255], "not where it is not");
        assert_eq!(&whole.rgba[12..], &[178, 50, 50, 255]);
    }

    #[test]
    fn only_lights_leave_the_places_as_they_were() {
        let part = |light| Part { part: "A".to_owned(), light, ..Default::default() };
        let d = |light| Drawing { boards: vec!["xbox".to_owned()], parts: vec![part(light)], chosen: None };
        assert!(d(Light::Off).same_places(&d(Light::On)));
        assert!(!d(Light::Off).same_places(&Drawing { chosen: Some(0), ..d(Light::Off) }));
    }
}
