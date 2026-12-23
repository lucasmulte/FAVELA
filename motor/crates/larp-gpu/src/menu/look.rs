//! A screen of the menu laid out and turned into triangles, on the CPU.
//!
//! The layout is fixed, so it is painted shape by shape; egui gives the
//! text, the round corners and the triangles. One point is one pixel of a
//! picture 1080 high (times the player's size of the menu): the menu grows
//! with the output's height, up to three times. Where each thing went is
//! kept ([`super::layout`]): the pointer is answered from it.
//!
//! F10 art (17/12/2026, item A of `integ/F10-ARTE-CODEX-INTEGRAR.md`):
//! Codex's kit is drawn whole: its palette, the panel's glass apart from its
//! frame, the tabs' icons and every other picture (groups, seals, pads'
//! buttons, batteries) from two atlases, and the interaction states of
//! Codex's F10 delivery (pointer over, pressed, focus ring outside, the
//! drawn ‹ ›, the scroll bar, the dropdown), 90 ms apart unless calm.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::epaint::text::LayoutJob;
use egui::{
    Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Galley, Pos2, Rect, Stroke, StrokeKind,
    TextureId, Vec2, pos2, vec2,
};

use super::slide::{self, Card, Clock};
use super::layout::{CompactLayout, DropRects, Fig, LadderRects, Laid, Layout, RowRects, ScrollRects, TabRects};
use super::teclado::{self, CellKind, KeyPage, Keyboard};
use super::{
    Badge, Compact, CompactHit, CompactLine, Dropdown, Hint, HintPart, Hit, ICON_STAND_IN, ICONS, Icon, Line, Pic, Place, Screen,
    ScrollPart, Shown, Toast,
};
use crate::overlay::Tone;

/// The kit's colours (D1: Codex's F10 delivery and the kit's `ESTILO.md`;
/// its new pictures are painted in them, so the text must be too).
pub(super) mod colour {
    use egui::Color32;
    pub(crate) const AMBER: Color32 = Color32::from_rgb(0xf3, 0xa5, 0x6c);
    /// The platinum's notice, in the place of the amber.
    pub(crate) const PLATINUM: Color32 = Color32::from_rgb(0xd6, 0xe2, 0xf4);
    pub(crate) const GROUND: Color32 = Color32::from_rgb(0x15, 0x15, 0x1f);
    /// The glass (`#17181B`).
    pub(crate) const SURFACE: Color32 = Color32::from_rgb(0x17, 0x18, 0x1b);
    pub(crate) const TEXT: Color32 = Color32::from_rgb(0xff, 0xf2, 0xe9);
    pub(crate) const TEXT_2: Color32 = Color32::from_rgb(0xc7, 0xb4, 0xb2);
    pub(crate) const OUTLINE: Color32 = Color32::from_rgb(0x66, 0x50, 0x5d);
    pub(crate) const WARNING: Color32 = Color32::from_rgb(0xff, 0xce, 0x92);
    pub(crate) const OK: Color32 = Color32::from_rgb(0xa9, 0xd7, 0xb5);
    pub(crate) const FOCUS: Color32 = Color32::from_rgb(0xff, 0xd0, 0x9a);
    /// The risk's rose (the kit's `risco-extremo` is painted in it).
    #[allow(dead_code)]
    pub(crate) const ROSE: Color32 = Color32::from_rgb(0xd6, 0x73, 0x7c);
    /// Ink on amber (a pressed arrow).
    pub(crate) const DARK: Color32 = Color32::from_rgb(0x25, 0x18, 0x23);
    /// The kit's quiet outline, the small window's edge.
    pub(crate) const EDGE: Color32 = OUTLINE;
}

pub(super) fn of(tone: Tone) -> Color32 {
    match tone {
        Tone::Heading | Tone::Text => colour::TEXT,
        Tone::Dim => colour::TEXT_2,
        Tone::Value => colour::AMBER,
        Tone::Now => colour::OK,
        Tone::Fixed | Tone::Later => colour::WARNING,
        Tone::Rgb([r, g, b]) => Color32::from_rgb(r, g, b),
    }
}

/// The pictures' places (and the numbers of their textures): the panel's
/// frame and its glass, the logo, the two atlases (A1, D4), the marks and
/// the footer's keys.
pub(super) const PANEL_FRAME: usize = 0;
pub(super) const PANEL_GLASS: usize = 1;
const LOGO: usize = 2;
pub(super) const ATLAS_32: usize = 3;
pub(super) const ATLAS_64: usize = 4;
/// FAVELA (13/12): the marks of whose an option is.
const FIRST_MARK: usize = 5;
/// FAVELA (16/12): the footer's keys ([`Key`]), after the marks.
const FIRST_KEY: usize = FIRST_MARK + super::MARKS.len();
pub(super) const PICTURES: usize = FIRST_KEY + KEYS.len();

/// The atlases' entries: the tabs' icons in [`Icon`]'s order, then every
/// [`Pic`] in its order.
pub(super) const ENTRIES: usize = ICONS.len() + Pic::ALL.len();
/// The atlases' two sizes, the kit's `-32` and `-64`.
pub(super) const SIDES: [u32; 2] = [32, 64];
/// An atlas's columns, and the border copied around each picture so that
/// the linear filter never reads its neighbour's.
const COLUMNS: u32 = 12;
const GUTTER: u32 = 2;
/// The largest a picture is drawn (in pixels) from the `-32` atlas (D3).
const SMALL_MOST: f32 = 32.5;

pub(super) fn icon_entry(icon: Icon) -> usize {
    icon as usize
}

pub(super) fn pic_entry(pic: Pic) -> usize {
    ICONS.len() + pic as usize
}

/// An entry's folder in the kit and its file's name without the size.
pub(super) fn entry_file(entry: usize) -> (&'static str, &'static str) {
    match entry.checked_sub(ICONS.len()) {
        None => ("", ICONS[entry]),
        Some(pic) => Pic::ALL[pic].file(),
    }
}

/// An atlas of pictures `side` pixels square: its size.
pub(super) fn atlas_size(side: u32) -> (u32, u32) {
    let cell = side + 2 * GUTTER;
    (cell * COLUMNS, cell * (ENTRIES as u32).div_ceil(COLUMNS))
}

/// Where entry `entry` is in the atlas of `side` (0 to 1).
pub(super) fn atlas_uv(side: u32, entry: usize) -> Rect {
    let cell = side + 2 * GUTTER;
    let (w, h) = atlas_size(side);
    let (x, y) = ((entry as u32 % COLUMNS) * cell + GUTTER, (entry as u32 / COLUMNS) * cell + GUTTER);
    let (w, h) = (w as f32, h as f32);
    Rect::from_min_max(pos2(x as f32 / w, y as f32 / h), pos2((x + side) as f32 / w, (y + side) as f32 / h))
}

/// The atlas a picture drawn `side` points high at `ppp` pixels a point
/// comes from (D3): the `-32` up to 32.5 pixels, else the `-64`.
pub(super) fn atlas_for(side: f32, ppp: f32) -> u32 {
    if side * ppp <= SMALL_MOST { 32 } else { 64 }
}

/// A key of the footer drawn from the kit (Codex's second F10 delivery,
/// item 6). `Cap` is the frame of a key with one letter, drawn with it; the
/// others are their names alone, 128 by 64, put in the engine's own frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Key {
    Cap,
    Del,
    PageUp,
    PageDown,
    Esc,
    Ctrl,
    Alt,
}

/// The keys' files in the kit's folder, in [`Key`]'s order. Esc, Ctrl and
/// Alt are the kit's `-evenodd` drawings (item 3): one path filled even-odd,
/// which keeps the holes of their letters; the names without the suffix
/// stay the first drawings and are not read.
pub(super) const KEYS: [&str; 7] = [
    "teclas/tecla-tampa.png",
    "teclas/tecla-del.png",
    "teclas/tecla-pgup.png",
    "teclas/tecla-pgdn.png",
    "teclas/tecla-esc-evenodd.png",
    "teclas/tecla-ctrl-evenodd.png",
    "teclas/tecla-alt-evenodd.png",
];

/// The kit's type; behind it the system's, for what it lacks.
const KIT_TYPE: &str = "Manrope-Variable.ttf";
const SYSTEM_TYPES: [&str; 2] = ["segoeui.ttf", "seguisym.ttf"];

/// B09 (F10 input plan, 16/12): the system's Chinese types, last in the
/// family and only while the language is Chinese (else the menu's letters
/// came out as boxes): Microsoft YaHei for zh-CN, JhengHei for zh-TW (the
/// other where one is missing). Windows 10 and 11 have both.
const CJK_TYPES: [[&str; 2]; 2] = [["msyh.ttc", "msyh.ttf"], ["msjh.ttc", "msjh.ttf"]];
/// The largest Chinese type read (msyh.ttc is about 20 MB).
const MOST_CJK_FILE: u64 = 64 << 20;

/// B09: the Chinese type language `tag` asks for: 0 simplified, 1
/// traditional (Taiwan, Hong Kong, Macau, Hant); None for any other.
pub(super) fn cjk_for(tag: &str) -> Option<usize> {
    let tag = tag.trim().to_ascii_lowercase().replace('_', "-");
    if tag != "zh" && !tag.starts_with("zh-") {
        return None;
    }
    let traditional = ["-tw", "-hk", "-mo", "-hant"].iter().any(|t| tag.contains(t));
    Some(usize::from(traditional))
}

/// B09: the bytes of Chinese type `which` (or of the other, where it is
/// missing), read once a run and shared by every set of fonts made after.
fn cjk_type(which: usize) -> Option<Arc<Vec<u8>>> {
    static READ: [std::sync::OnceLock<Option<Arc<Vec<u8>>>>; 2] = [std::sync::OnceLock::new(), std::sync::OnceLock::new()];
    let read = |k: usize| {
        READ[k]
            .get_or_init(|| {
                let fonts = PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
                CJK_TYPES[k].iter().find_map(|name| {
                    let path = fonts.join(name);
                    let size = std::fs::metadata(&path).ok()?.len();
                    (size <= MOST_CJK_FILE).then(|| std::fs::read(&path).ok()).flatten().map(Arc::new)
                })
            })
            .clone()
    };
    read(which).or_else(|| read(1 - which))
}

/// `base` with Chinese type `cjk` last in both families (its first face,
/// index 0 of the collection), if there is one to read.
fn with_cjk(mut base: FontDefinitions, cjk: Option<usize>) -> FontDefinitions {
    if let Some(bytes) = cjk.and_then(cjk_type) {
        let name = "menu-cjk".to_owned();
        base.font_data.insert(name.clone(), Arc::new(FontData::from_blob(bytes, 0)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            base.families.entry(family).or_default().push(name.clone());
        }
    }
    base
}

/// The largest side of a picture and the largest file read.
const MOST_SIDE: u32 = 4096;
const MOST_FILE: u64 = 16 << 20;

/// A picture's size and its pixels, RGBA with the alpha multiplied in.
#[derive(Clone)]
pub(super) struct Picture {
    pub(super) size: (u32, u32),
    pub(super) rgba: Vec<u8>,
}

/// What was read for the look.
pub(super) struct Art {
    types: Vec<Vec<u8>>,
    pub(super) pictures: [Option<Picture>; PICTURES],
    /// Which entries of the atlases have a picture (their own, or a stand-in's).
    pub(super) entries: [bool; ENTRIES],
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
        png::ColorType::GrayscaleAlpha => buffer.get(..pixels * 2)?.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buffer.get(..pixels)?.iter().flat_map(|&g| [g, g, g, 255]).collect(),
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

/// `p` made `w` by `h` by a box filter: each pixel the mean of what it
/// covers (a larger picture's is the same, repeated).
pub(super) fn resized(p: &Picture, w: u32, h: u32) -> Picture {
    if p.size == (w, h) || w == 0 || h == 0 {
        return p.clone();
    }
    let (fx, fy) = (p.size.0 as f32 / w as f32, p.size.1 as f32 / h as f32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let (y0, y1) = (y as f32 * fy, (y + 1) as f32 * fy);
        for x in 0..w {
            let (x0, x1) = (x as f32 * fx, (x + 1) as f32 * fx);
            let (mut sum, mut area) = ([0.0f32; 4], 0.0f32);
            let mut sy = y0.floor() as u32;
            while (sy as f32) < y1 && sy < p.size.1 {
                let wy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
                let mut sx = x0.floor() as u32;
                while (sx as f32) < x1 && sx < p.size.0 {
                    let k = wy * (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
                    let at = ((sy * p.size.0 + sx) * 4) as usize;
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += f32::from(p.rgba[at + c]) * k;
                    }
                    area += k;
                    sx += 1;
                }
                sy += 1;
            }
            let at = ((y * w + x) * 4) as usize;
            for c in 0..4 {
                rgba[at + c] = (sum[c] / area.max(1e-6)).round().min(255.0) as u8;
            }
        }
    }
    Picture { size: (w, h), rgba }
}

/// The atlas of `side`: each entry's picture (`side` square) in its cell,
/// its edge copied into the cell's border.
fn atlas(side: u32, pictures: &[Option<Picture>]) -> Picture {
    let cell = side + 2 * GUTTER;
    let (w, h) = atlas_size(side);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for (entry, p) in pictures.iter().enumerate() {
        let Some(p) = p.as_ref().filter(|p| p.size == (side, side)) else { continue };
        let (cx, cy) = ((entry as u32 % COLUMNS) * cell, (entry as u32 / COLUMNS) * cell);
        for y in 0..cell {
            let sy = (y as i64 - i64::from(GUTTER)).clamp(0, i64::from(side) - 1) as u32;
            for x in 0..cell {
                let sx = (x as i64 - i64::from(GUTTER)).clamp(0, i64::from(side) - 1) as u32;
                let from = ((sy * side + sx) * 4) as usize;
                let to = (((cy + y) * w + cx + x) * 4) as usize;
                rgba[to..to + 4].copy_from_slice(&p.rgba[from..from + 4]);
            }
        }
    }
    Picture { size: (w, h), rgba }
}

/// The glass of the kit's panel (measured: alpha 194 inside, 198 on its
/// inner line; dark, unlike the amber edge's antialiasing).
const GLASS_ALPHA: std::ops::RangeInclusive<u8> = 188..=200;
const GLASS_TOP: f32 = 198.0;
/// What a glass pixel of 194 is once split (`194·255/198`): the tint of
/// the glass is the level wanted over it (A3), never past 1.
const GLASS_KEPT: f32 = 194.0 * 255.0 / GLASS_TOP;

/// The kit's panel in two (A3): its frame (the amber edge, the shadow, the
/// clear around) and its glass, the alpha of the glass made 255 at 198. No
/// glass in it (another picture): the frame alone, as it is.
pub(super) fn split_panel(p: &Picture) -> (Picture, Option<Picture>) {
    let mut frame = p.clone();
    let mut glass = Picture { size: p.size, rgba: vec![0; p.rgba.len()] };
    let mut any = false;
    for (f, g) in frame.rgba.chunks_exact_mut(4).zip(glass.rgba.chunks_exact_mut(4)) {
        if GLASS_ALPHA.contains(&f[3]) && f[0] < 90 {
            for c in 0..4 {
                g[c] = (f32::from(f[c]) * 255.0 / GLASS_TOP).round().min(255.0) as u8;
            }
            f.fill(0);
            any = true;
        }
    }
    (frame, any.then_some(glass))
}

/// The glass's three levels (D5): 60%, 76% (the kit's own and the default)
/// and 90%.
pub(super) const GLASS_LEVELS: [f32; 3] = [0.60, 0.76, 0.90];

/// The glass's level for an opacity the player chose: within 60% and 90%;
/// 1.0 (the menu as made, before the levels) and what is not a number,
/// 76%. Text, pictures, frame and focus never change with it.
pub(super) fn glass_level(opacity: f32) -> f32 {
    if !opacity.is_finite() || opacity >= 0.995 {
        return GLASS_LEVELS[1];
    }
    opacity.clamp(GLASS_LEVELS[0], GLASS_LEVELS[2])
}

/// The glass picture's tint for `level`.
fn glass_tint(level: f32) -> Color32 {
    Color32::WHITE.gamma_multiply((level * 255.0 / GLASS_KEPT).min(1.0))
}

/// The levels at or under which a band of the ground goes behind the
/// labels and values (A3: legible over a light scene).
const BAND_UNDER: f32 = 0.60 + 1e-3;

impl Art {
    /// The kit's files in `dir`, and the system's types.
    pub(super) fn read(dir: Option<&Path>) -> Art {
        let mut types: Vec<_> = dir.and_then(|d| file(&d.join(KIT_TYPE))).into_iter().collect();
        if let Some(fonts) = std::env::var_os("WINDIR").map(|w| PathBuf::from(w).join("Fonts")) {
            types.extend(SYSTEM_TYPES.iter().filter_map(|name| file(&fonts.join(name))));
        }
        let mut pictures: [Option<Picture>; PICTURES] = std::array::from_fn(|_| None);
        let mut entries = [false; ENTRIES];
        // (The marks are in the program: never missing.)
        for (at, bytes) in super::MARKS.iter().enumerate() {
            pictures[FIRST_MARK + at] = png(bytes.to_vec());
        }
        let Some(d) = dir else { return Art { types, pictures, entries } };
        if let Some(panel) = file(&d.join("painel-9slice.png")).and_then(png) {
            let (frame, glass) = split_panel(&panel);
            pictures[PANEL_FRAME] = Some(frame);
            pictures[PANEL_GLASS] = glass;
        }
        pictures[LOGO] = file(&d.join("logo-menu.png")).and_then(png);
        for (at, name) in KEYS.iter().enumerate() {
            pictures[FIRST_KEY + at] = file(&d.join(name)).and_then(png);
        }
        // A1: each size from its own file, else the other's made to size;
        // else the stand-in's (a folder copied before the kit had it).
        let read = |folder: &str, name: &str, side: u32| {
            let named = format!("{name}-{side}.png");
            file(&if folder.is_empty() { d.join(&named) } else { d.join(folder).join(&named) }).and_then(png)
        };
        let both = |folder: &str, name: &str| -> [Option<Picture>; 2] {
            let own = SIDES.map(|side| read(folder, name, side));
            std::array::from_fn(|k| own[k].as_ref().or(own[1 - k].as_ref()).map(|p| resized(p, SIDES[k], SIDES[k])))
        };
        let mut sets: [Vec<Option<Picture>>; 2] = [vec![None; ENTRIES], vec![None; ENTRIES]];
        for (entry, has) in entries.iter_mut().enumerate() {
            let (folder, name) = entry_file(entry);
            let mut got = both(folder, name);
            if got[0].is_none()
                && let Some((_, stand_in)) = ICON_STAND_IN.iter().find(|(i, _)| icon_entry(*i) == entry)
            {
                got = both("", *stand_in);
            }
            *has = got[0].is_some();
            let [small, big] = got;
            sets[0][entry] = small;
            sets[1][entry] = big;
        }
        if entries.iter().any(|&e| e) {
            pictures[ATLAS_32] = Some(atlas(SIDES[0], &sets[0]));
            pictures[ATLAS_64] = Some(atlas(SIDES[1], &sets[1]));
        }
        Art { types, pictures, entries }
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
    /// Where each thing of the menu or the small window went.
    pub(super) laid: Option<Laid>,
    /// The notice, if one is shown: drawn under the rest, moved.
    pub(super) notice: Option<Notice>,
}

/// A notice's triangles, laid out in its place at rest, and what says where
/// they are drawn at a moment ([`super::slide`]).
pub(super) struct Notice {
    pub(super) primitives: Vec<egui::ClippedPrimitive>,
    pub(super) card: Card,
    pub(super) clock: Clock,
}

/// What of a screen changes with a transition: where the focus is, what
/// the pointer is over and what it holds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Marks {
    /// 1 the menu, 2 the small window, 0 the rest.
    kind: u8,
    at: Option<usize>,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    small_hover: Option<CompactHit>,
    small_pressed: Option<CompactHit>,
}

impl Marks {
    fn of(shown: &Shown) -> Marks {
        match shown {
            Shown::Menu(s) => Marks { kind: 1, at: Some(s.at), hover: s.hover, pressed: s.pressed, ..Marks::default() },
            Shown::Compact(c) => Marks {
                kind: 2,
                at: c.focused.then_some(c.at),
                small_hover: c.hover,
                small_pressed: c.pressed,
                ..Marks::default()
            },
            Shown::Hint(_) | Shown::Toast(_) => Marks::default(),
        }
    }
}

/// How far a transition is (0 to 1) and the marks it comes from.
struct Fade {
    t: f32,
    was: Marks,
}

/// Something `was` and `now` on or off, `t` of the way from one to the other.
fn mix(t: f32, was: bool, now: bool) -> f32 {
    let (a, b) = (f32::from(u8::from(was)), f32::from(u8::from(now)));
    a + (b - a) * t
}

/// The transition between states (Codex's F10 delivery): 90 ms.
const TRANSITION: f64 = 0.09;

/// The layout: egui's context and which pictures there are.
pub(super) struct Look {
    ctx: egui::Context,
    pub(super) has: [Option<(u32, u32)>; PICTURES],
    pub(super) entries: [bool; ENTRIES],
    /// The last screen's marks, those before them and when they changed.
    marks: Option<Marks>,
    before: Marks,
    changed: f64,
    busy: bool,
    /// B09: the fonts without a Chinese type, and the Chinese type in them now.
    fonts: FontDefinitions,
    cjk: Option<usize>,
    /// M-F9 and B40: where each tab's list and the column of tabs rolled to.
    rolls: Rolls,
    /// The notice's picture: its texture (always of the same size, so that
    /// another picture goes into the same one) and which is in it.
    notice: Option<(egui::TextureHandle, super::notice_art::Art)>,
}

/// M-F9 (F10 input plan, 16/12): the first line shown of each tab's list
/// (each keeps its own), and B40: the first tab shown of the column.
#[derive(Debug, Default)]
pub(super) struct Rolls {
    lines: std::collections::HashMap<usize, usize>,
    tabs: usize,
    /// 22/12: the pads' drawings as painted last.
    boards: super::desenho::Boards,
    /// 23/12: the comparison picture beside the list.
    photos: super::fotos::Photos,
}

impl Look {
    /// None without a type to write with.
    pub(super) fn new(art: &Art) -> Option<Look> {
        let ctx = egui::Context::default();
        let fonts = art.fonts()?;
        let cjk = cjk_for(larp_core::i18n::language());
        ctx.set_fonts(with_cjk(fonts.clone(), cjk));
        Some(Look {
            ctx,
            has: std::array::from_fn(|at| art.pictures[at].as_ref().map(|p| p.size)),
            entries: art.entries,
            marks: None,
            before: Marks::default(),
            changed: f64::MIN,
            busy: false,
            fonts,
            cjk,
            rolls: Rolls::default(),
            notice: None,
        })
    }

    /// B09: the Chinese type follows the language (chosen in the menu
    /// itself: the next screen is laid out with it).
    fn follow_language(&mut self, tag: &str) {
        let cjk = cjk_for(tag);
        if cjk != self.cjk {
            self.cjk = cjk;
            self.ctx.set_fonts(with_cjk(self.fonts.clone(), cjk));
        }
    }

    /// Whether the last frame was in a transition: the next must be laid
    /// out again though the screen is the same.
    pub(super) fn busy(&self) -> bool {
        // (Of the menu alone: nothing else takes a picture that has come.)
        self.busy || self.marks.is_some_and(|m| m.kind == 1) && self.rolls.photos.busy()
    }

    /// Whether a comparison picture is still being read (the pictures drawn
    /// without a card wait for it).
    #[cfg(any(test, feature = "render-check"))]
    pub(super) fn waiting(&self) -> bool {
        self.rolls.photos.waiting()
    }

    /// The texture with the picture of `toast`'s notice, sent if it is not
    /// the one there.
    fn notice_texture(&mut self, toast: &Toast) -> TextureId {
        let side = super::notice_art::SHEET;
        let image = || egui::ColorImage::from_rgba_premultiplied([side.0 as usize, side.1 as usize], toast.art.rgba());
        match &mut self.notice {
            Some((texture, art)) => {
                if *art != toast.art {
                    texture.set(image(), egui::TextureOptions::LINEAR);
                    *art = toast.art.clone();
                }
                texture.id()
            }
            None => {
                let texture = self.ctx.load_texture("favela-notice", image(), egui::TextureOptions::LINEAR);
                let id = texture.id();
                self.notice = Some((texture, toast.art.clone()));
                id
            }
        }
    }

    /// `shown` for a picture of `size` pixels, at `time` seconds.
    pub(super) fn frame(&mut self, shown: &Shown, size: (u32, u32), time: f64) -> Frame {
        self.frame_over(shown, None, size, time)
    }

    /// As [`Look::frame`], with B37's notice of an achievement `over` the
    /// small window (drawn clear of it, at its own size; over anything else, not).
    pub(super) fn frame_over(&mut self, shown: &Shown, over: Option<&Toast>, size: (u32, u32), time: f64) -> Frame {
        self.follow_language(larp_core::i18n::language());
        // The menu's and the small window's own size (contract C8) is egui's
        // pixels a point: every measure below stays in points and is scaled
        // once, by the rasterising (Codex's second F10 delivery, items 4-5).
        let own = match shown {
            Shown::Menu(screen) => own_size(screen.ui_scale),
            Shown::Compact(compact) => own_size(compact.scale),
            Shown::Hint(_) | Shown::Toast(_) => 1.0,
        };
        let scale = scale(size.1) * own;
        let points = vec2(size.0 as f32 / scale, size.1 as f32 / scale);
        // The transition: from the marks before, unless the screen is new to
        // the look (or of another kind), calm, or done.
        let now = Marks::of(shown);
        match self.marks {
            Some(last) if last == now => {}
            Some(last) if last.kind == now.kind => (self.before, self.changed) = (last, time),
            _ => (self.before, self.changed) = (now, f64::MIN),
        }
        self.marks = Some(now);
        let calm = match shown {
            Shown::Menu(s) => s.calm,
            Shown::Compact(c) => c.calm,
            Shown::Hint(_) | Shown::Toast(_) => true,
        };
        let t = if calm { 1.0 } else { ((time - self.changed) / TRANSITION).clamp(0.0, 1.0) as f32 };
        self.busy = t < 1.0;
        let fade = Fade { t, was: if t < 1.0 { self.before } else { now } };
        let mut input =
            egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, points)), time: Some(time), ..Default::default() };
        if let Some(viewport) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            viewport.native_pixels_per_point = Some(scale);
        }
        let (has, entries) = (self.has, self.entries);
        let picture = match (shown, over) {
            (Shown::Toast(toast), _) | (Shown::Compact(_), Some(toast)) if toast.badge.is_none() => self.notice_texture(toast),
            _ => TextureId::default(),
        };
        let (mut laid, mut card) = (None, None);
        let rolls = &mut self.rolls;
        let output = self.ctx.run_pass(input, |ctx| {
            let p = ctx.layer_painter(egui::LayerId::background());
            let glass = match shown {
                Shown::Menu(s) => glass_level(s.ui_opacity),
                Shown::Compact(c) => glass_level(c.opacity),
                Shown::Hint(_) | Shown::Toast(_) => GLASS_LEVELS[1],
            };
            let mut ink = Ink { p, has: &has, entries: &entries, ppp: scale, glass, texts: Vec::new() };
            laid = match shown {
                Shown::Menu(screen) => Some(Laid::Menu(paint(&mut ink, screen, points, &fade, own, &mut *rolls))),
                Shown::Compact(compact) => {
                    let laid = paint_compact(&mut ink, compact, points, &fade, own);
                    // B37: the notice with it, at the size it has alone (the
                    // small window's own size is undone on its layer).
                    if let Some(toast) = over {
                        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("favela-toast-over"));
                        ctx.set_transform_layer(layer, egui::emath::TSTransform::from_scaling(1.0 / own));
                        let mut p = ctx.layer_painter(layer);
                        p.set_clip_rect(NOTICE_CLIP);
                        card = Some(paint_toast_on(p, toast, picture, points * own, scale / own));
                    }
                    Some(Laid::Compact(laid))
                }
                Shown::Hint(hint) => {
                    paint_hint(ctx, hint, points);
                    None
                }
                Shown::Toast(toast) => {
                    let mut p = ctx.layer_painter(egui::LayerId::background());
                    p.set_clip_rect(NOTICE_CLIP);
                    card = Some(paint_toast_on(p, toast, picture, points, scale));
                    None
                }
            };
        });
        // The notice's triangles apart: they are moved without the others.
        let (its, others): (Vec<_>, Vec<_>) = output.shapes.into_iter().partition(|s| s.clip_rect.min.x < FAR_OUT);
        let primitives = self.ctx.tessellate(others, output.pixels_per_point);
        let toast = match shown {
            Shown::Toast(toast) => Some(toast),
            _ => over,
        };
        let notice = card.zip(toast).map(|(rect, toast)| {
            let window = match &laid {
                Some(Laid::Compact(c)) => Some(pixels(c.panel, scale)),
                _ => None,
            };
            let scale = scale / own;
            let screen = vec2(size.0 as f32, size.1 as f32);
            Notice {
                primitives: self.ctx.tessellate(its, output.pixels_per_point),
                card: Card { rect: pixels(rect, scale), screen, scale, window },
                clock: toast.clock.clone(),
            }
        });
        let mut delta = output.textures_delta;
        let set = delta.set.drain().map(|(id, deltas)| (id, deltas.into_iter().collect())).collect();
        let free = delta.free.drain().collect();
        Frame { primitives, set, free, scale: output.pixels_per_point, laid, notice }
    }
}

/// The clip of the notice's shapes, by which they are told from the rest: past
/// every edge (it is moved over all the output).
const NOTICE_CLIP: Rect = Rect { min: pos2(-1.0e5, -1.0e5), max: pos2(1.0e5, 1.0e5) };
/// Farther left than any other clip.
const FAR_OUT: f32 = -1.0e4;

/// `r`, in points, in pixels.
fn pixels(r: Rect, scale: f32) -> Rect {
    Rect::from_min_max((r.min.to_vec2() * scale).to_pos2(), (r.max.to_vec2() * scale).to_pos2())
}

/// The card of a notice of `size` at rest in a screen of `points`, on whole
/// pixels.
fn notice_card(points: Vec2, size: Vec2, scale: f32) -> Rect {
    let whole = |v: f32| (v * scale).round() / scale;
    let r = slide::laid_at(points, size);
    Rect::from_min_max(pos2(whole(r.min.x), whole(r.min.y)), pos2(whole(r.max.x), whole(r.max.y)))
}

fn scale(height: u32) -> f32 {
    (height as f32 / 1080.0).clamp(1.0, 3.0)
}

/// A size the player chose for the menu or the small window (1.0: as made),
/// within 85% and 150% (D6: under 85% the 2 pixels of the focus and the
/// small window's 24 points of arrow do not fit); anything else, 1.0.
pub(super) fn own_size(size: f32) -> f32 {
    if size.is_finite() { size.clamp(0.85, 1.5) } else { 1.0 }
}

/// The F10 panel's picture in nine (Codex's second F10 delivery, item 5;
/// the 23:40 update over D7): the art's corners are cut 96 pixels a side (of
/// its 1920 by 1080, with about 31 of margin and a radius of 42) and drawn
/// 32 points a side, the picture 12 points past the panel. In points: the
/// menu's size scales them once (85%: 27.2 and 10.2; 150%: 48 and 18),
/// rounded only to pixels.
pub(super) const PANEL_CUT: f32 = 96.0;
pub(super) const PANEL_CORNER: f32 = 32.0;
pub(super) const PANEL_EXPAND: f32 = 12.0;
/// The veil over the game, under the menu.
const VEIL: u8 = 40;

/// The panel's place in a screen of `points`: in the middle, never past the
/// edges.
pub(super) fn panel_in(points: Vec2) -> Rect {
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

/// M-F9 (F10 input plan, 16/12): the first of rows of `heights` (with `gap`
/// between them) to draw in `room` so that row `at` shows with `margin`
/// rows of context above and below it where there are any, moving as
/// little as it can from `before` (the first shown last time): the list
/// rolls only at its edges, not by jumps. Where the room is too small for
/// the margin, a smaller one; a row taller than the room shows all the same.
fn rolled(heights: &[f32], gap: f32, at: usize, room: f32, margin: usize, before: usize) -> usize {
    let n = heights.len();
    if at >= n {
        return 0;
    }
    let takes = |from: usize, to: usize| heights[from..=to].iter().sum::<f32>() + gap * (to - from) as f32;
    // (Never past where the last row ends at the bottom: no empty room under the list.)
    let last_top = (0..n).find(|&f| takes(f, n - 1) <= room).unwrap_or(n - 1);
    for m in (0..=margin).rev() {
        let end = (at + m).min(n - 1);
        let high = at.saturating_sub(m);
        if let Some(low) = (0..=at).find(|&f| takes(f, end) <= room)
            && low <= high
        {
            return before.clamp(low, high.min(last_top).max(low));
        }
    }
    at
}

/// M-F5: "FAVELA 0.6.19" from the first line of the engine's `VERSAO.txt`
/// (`favela-0.6.19-37`: the build's number after the version is left out).
pub(super) fn version_line(first: &str) -> Option<String> {
    let rest = first.trim().strip_prefix("favela-").or_else(|| first.trim().strip_prefix("FAVELA-"))?;
    let version = rest.split(['-', ' ']).next()?;
    let ok = !version.is_empty() && version.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    ok.then(|| format!("FAVELA {version}"))
}

/// M-F5: the engine's version, from `VERSAO.txt` beside the program (read
/// once a run); None without it (a build run from its target folder).
fn engine_version() -> Option<&'static str> {
    static VERSION: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    VERSION
        .get_or_init(|| {
            let path = std::env::current_exe().ok()?.parent()?.join("VERSAO.txt");
            let bytes = file(&path)?;
            version_line(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').lines().next()?)
        })
        .as_deref()
}

/// M-F9: the lines of context kept around the chosen one.
const MARGIN_LINES: usize = 2;

/// B40: the first of `n` tabs `step` apart (each `tall`) to draw in `room`
/// so that tab `at` shows with one of context on each side, from `before`.
fn tabs_from(n: usize, step: f32, tall: f32, at: usize, room: f32, before: usize) -> usize {
    let heights = vec![tall; n];
    rolled(&heights, step - tall, at, room, 1, before)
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

pub(super) fn text(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// A line of type `size` points high takes a whole number of points, the
/// same at 1080p and at 4K (egui rounds a line's height to whole pixels: by
/// itself it is half a point off between the two, and the lines under it
/// move; F10 art §7 check 11). About the type's own height, so nothing moves.
fn pitch(size: f32) -> f32 {
    (size * 4.0 / 3.0).round()
}

/// `words` wrapped at `most` points, its lines `pitch(size)` apart.
pub(super) fn wrapped(p: &egui::Painter, words: String, size: f32, colour: Color32, most: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple(words, text(size), colour, most);
    for s in &mut job.sections {
        s.format.line_height = Some(pitch(size));
    }
    p.layout_job(job)
}

fn tex(place: usize) -> TextureId {
    TextureId::User(place as u64)
}

fn cr(radius: f32) -> CornerRadius {
    CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8)
}

fn mark(mark: super::Mark) -> usize {
    FIRST_MARK + mark as usize
}

pub(super) fn key(key: Key) -> usize {
    FIRST_KEY + key as usize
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

/// The measures of Codex's F10 delivery at 1920 by 1080, in points (§4.4).
/// Under the pointer: the text's colour at 9%, round 8, no outline.
const HOVER: f32 = 0.09;
const HOVER_ROUND: f32 = 8.0;
/// The chosen value of a list: amber at 16%, 22% where it is also focused
/// or under the pointer.
const CHOSEN: f32 = 0.16;
const CHOSEN_TOO: f32 = 0.22;
/// A ‹ or a › of the menu: 40 by 36; its chevron 8 by 14, 3 wide.
pub(super) const STEP: Vec2 = vec2(40.0, 36.0);
const CHEVRON: Vec2 = vec2(8.0, 14.0);
const CHEVRON_WIDTH: f32 = 3.0;
/// The scroll bar: 24 to point at, a track of 8 (round 4), a thumb of 32 at the least.
pub(super) const SCROLL_AREA: f32 = 24.0;
pub(super) const TRACK: f32 = 8.0;
pub(super) const THUMB_LEAST: f32 = 32.0;
/// The pictures beside a line's value (A5): 18 points in the menu, 16 in
/// the small window; a line's own (a pad's kind) 20, a group's 18 and 16.
const BADGE: f32 = 18.0;
const BADGE_GAP: f32 = 6.0;
const SMALL_BADGE: f32 = 16.0;
const SMALL_BADGE_GAP: f32 = 4.0;
const LEAD: f32 = 20.0;
const GROUP_LEAD: f32 = 18.0;
const SMALL_LEAD: f32 = 16.0;
/// The tabs' icons.
const TAB_ICON: f32 = 24.0;

/// The focus ring's width and its gap from what it rings, in points: 2
/// each, and never under 2 pixels (85% of a 1080 picture).
pub(super) fn ring_width(ppp: f32) -> f32 {
    2.0f32.max(2.0 / ppp)
}

/// The focus ring around `row` (round `radius`), outside it with its gap:
/// drawn last, over its neighbours. Its outer edge.
fn ring(p: &egui::Painter, row: Rect, radius: f32, ppp: f32, alpha: f32) -> Rect {
    let t = ring_width(ppp);
    if alpha > 0.0 {
        let middle = row.expand(t + t / 2.0);
        p.rect_stroke(middle, cr(radius + t * 1.5), Stroke::new(t, colour::FOCUS.gamma_multiply(alpha)), StrokeKind::Middle);
    }
    row.expand(2.0 * t)
}

/// B42: the most of a line's width its value takes (cut with "…" past it).
const VALUE_SHARE: f32 = 0.45;

/// B36 (F10 input plan, 16/12): a value's colour. "Being chosen, not set
/// yet" is the warning's only on the chosen line (a line the sender always
/// marks so, as a mod's Pick was, is no longer yellow all over the list);
/// the chosen line's value is amber, the others' quiet.
pub(super) fn value_tone(here: bool, choosing: bool) -> Color32 {
    match (here, choosing) {
        (true, true) => colour::WARNING,
        (true, false) => colour::AMBER,
        _ => colour::TEXT_2,
    }
}

/// A value without the ‹ › a sender may still write around it (they are drawn now).
pub(super) fn bare(value: &str) -> &str {
    value.trim_start_matches(['\u{2039}', '\u{ab}', ' ']).trim_end_matches(['\u{203a}', '\u{bb}', ' ']).trim()
}

/// A ‹ or a › as it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Normal,
    Over,
    Pressed,
    /// At the first or the last value, with no wrap around.
    Off,
}

fn step_state<T: PartialEq>(off: bool, target: T, hover: Option<T>, pressed: Option<T>) -> Step {
    if off {
        Step::Off
    } else if pressed.as_ref() == Some(&target) {
        Step::Pressed
    } else if hover.as_ref() == Some(&target) {
        Step::Over
    } else {
        Step::Normal
    }
}

/// A step's ground and ink.
fn step_colours(s: Step) -> (Color32, Color32) {
    match s {
        Step::Normal => (colour::TEXT.gamma_multiply(0.05), colour::TEXT),
        Step::Over => (colour::AMBER.gamma_multiply(0.20), colour::WARNING),
        Step::Pressed => (colour::AMBER, colour::DARK),
        Step::Off => (Color32::TRANSPARENT, colour::TEXT_2.gamma_multiply(0.4)),
    }
}

/// A ‹ (or a › if `right`) in `area` (its ground drawn in `ground`, the
/// row's part of it): `now`, `t` of the way from `was`. Pressed, the
/// chevron is a point lower.
fn paint_step(p: &egui::Painter, area: Rect, ground: Rect, right: bool, now: Step, was: Step, t: f32) {
    let (g0, i0) = step_colours(was);
    let (g1, i1) = step_colours(now);
    let (fill, ink) = (g0.lerp_to_gamma(g1, t), i0.lerp_to_gamma(i1, t));
    if fill.a() > 0 {
        p.rect_filled(ground, cr(HOVER_ROUND), fill);
    }
    let down = mix(t, was == Step::Pressed, now == Step::Pressed);
    let c = area.center() + vec2(0.0, down);
    let (hw, hh) = (CHEVRON.x / 2.0, CHEVRON.y / 2.0);
    let side = if right { 1.0 } else { -1.0 };
    let tip = c + vec2(side * hw, 0.0);
    let ends = [c + vec2(-side * hw, -hh), c + vec2(-side * hw, hh)];
    p.add(egui::Shape::line(vec![ends[0], tip, ends[1]], Stroke::new(CHEVRON_WIDTH, ink)));
    // (Round ends; not over a see-through ink, which would show twice.)
    if ink.a() >= 250 {
        for q in [ends[0], tip, ends[1]] {
            p.circle_filled(q, CHEVRON_WIDTH / 2.0, ink);
        }
    }
}

/// FAVELA (20/12, the owner's order): the steps under a value: how wide and
/// high they are, how far down the line, and how much higher the value's
/// words are for them.
const LADDER: Vec2 = vec2(112.0, 4.0);
const LADDER_TOP: f32 = 31.0;
const LADDER_LIFT: f32 = 4.0;
/// Between two steps, and the most steps drawn one by one: more are a bar.
const LADDER_GAP: f32 = 3.0;
const LADDER_MOST: usize = 12;

/// Where the steps of `l` are in `to`, in whole pixels (each as wide as the
/// next, together at its right end), or the whole bar; and the part of it
/// the value's own step is.
fn ladder_rects(l: super::Ladder, to: Rect, ppp: f32) -> LadderRects {
    let px = |v: f32| (v * ppp).round();
    let (right, top) = (px(to.max.x), px(to.min.y));
    let high = px(to.height()).max(2.0);
    let rect = |x: f32, wide: f32| Rect::from_min_size(pos2(x / ppp, top / ppp), vec2(wide / ppp, high / ppp));
    let n = l.steps.max(1) as f32;
    let at = l.at.map(|at| at.min(l.steps.max(1) - 1));
    if l.steps > LADDER_MOST {
        let wide = px(to.width());
        let end = |k: usize| (wide * k as f32 / n).round();
        // (The game's own point is never thinner than it is high, to be seen.)
        let point = at.map(|at| {
            let w = (end(at + 1) - end(at)).max(high * 1.5);
            rect(right - wide + (end(at + 1) - w).max(0.0), w)
        });
        let full = at.filter(|_| !l.outlined).map(|at| rect(right - wide, end(at + 1)));
        return LadderRects { steps: vec![rect(right - wide, wide)], full: full.into_iter().collect(), own: point.filter(|_| l.outlined) };
    }
    let gap = px(LADDER_GAP).max(1.0);
    let wide = ((to.width() * ppp - gap * (n - 1.0)) / n).floor().max(1.0);
    let from = right - (wide * n + gap * (n - 1.0));
    let steps: Vec<Rect> = (0..l.steps).map(|k| rect(from + k as f32 * (wide + gap), wide)).collect();
    let full = at.filter(|_| !l.outlined).map_or_else(Vec::new, |at| steps[..=at].to_vec());
    LadderRects { own: at.filter(|_| l.outlined).map(|at| steps[at]), full, steps }
}

/// The steps of a value: those up to it full, in the house's amber; the game's
/// own (with none chosen) in outline; the others empty.
fn paint_ladder(ink: &Ink, l: super::Ladder, to: Rect, here: bool) -> LadderRects {
    let r = ladder_rects(l, to, ink.ppp);
    let (p, pixel) = (&ink.p, 1.0 / ink.ppp);
    let round = cr(if ink.ppp >= 1.0 { 1.5 } else { 0.0 });
    let amber = colour::AMBER.gamma_multiply(if here { 1.0 } else { 0.8 });
    if let (Some(a), Some(b)) = (r.steps.first(), r.steps.last()) {
        ink.band(a.union(*b));
    }
    for s in &r.steps {
        p.rect_filled(*s, round, colour::TEXT.gamma_multiply(if here { 0.24 } else { 0.18 }));
    }
    for s in &r.full {
        p.rect_filled(*s, round, amber);
    }
    if let Some(s) = r.own {
        // (A pixel higher and lower than the others, so that it is seen hollow at 720 lines too.)
        let out = s.expand2(vec2(0.0, pixel));
        p.rect_filled(out, round, colour::GROUND);
        p.rect_stroke(out, round, Stroke::new((ink.ppp * 0.75).round().max(1.0) * pixel, amber), StrokeKind::Inside);
    }
    r
}

/// A scroll bar at `area` for a list `total` long of which `visible`
/// shows from `offset` (§4.4).
pub(super) fn scroll_rects(area: Rect, offset: f32, visible: f32, total: f32) -> ScrollRects {
    let track = Rect::from_center_size(area.center(), vec2(TRACK, area.height()));
    let len = (track.height() * visible / total.max(1e-3)).max(THUMB_LEAST).min(track.height());
    let k = if total > visible { (offset / (total - visible)).clamp(0.0, 1.0) } else { 0.0 };
    let top = track.min.y + (track.height() - len) * k;
    ScrollRects { area, track, thumb: Rect::from_min_size(pos2(track.min.x, top), vec2(TRACK, len)) }
}

/// The bar: the track at 12% of the text's colour; the thumb lighter under
/// the pointer (`over`) and amber held (`held`).
fn paint_scroll(p: &egui::Painter, s: &ScrollRects, over: f32, held: f32) {
    p.rect_filled(s.track, cr(4.0), colour::TEXT.gamma_multiply(0.12));
    let thumb = colour::TEXT_2.lerp_to_gamma(colour::FOCUS, over).lerp_to_gamma(colour::AMBER, held);
    p.rect_filled(s.thumb, cr(4.0), thumb);
}

/// The painter of a frame, with what it needs to draw the kit and where it
/// keeps each piece of text it writes.
pub(super) struct Ink<'a> {
    pub(super) p: egui::Painter,
    has: &'a [Option<(u32, u32)>; PICTURES],
    entries: &'a [bool; ENTRIES],
    /// Pixels a point.
    pub(super) ppp: f32,
    /// The glass's level.
    glass: f32,
    texts: Vec<(Rect, String)>,
}

impl Ink<'_> {
    pub(super) fn galley(&mut self, at: Pos2, g: Arc<Galley>, colour: Color32) -> Rect {
        let rect = Rect::from_min_size(at, g.size());
        if !g.is_empty() {
            // (One cut to fit says so, for the checks: the galley keeps it whole.)
            self.texts.push((rect, if g.elided { format!("{}\u{2026}", g.text()) } else { g.text().to_owned() }));
        }
        self.p.galley(at, g, colour);
        rect
    }

    pub(super) fn text(&mut self, at: Pos2, anchor: Align2, words: &str, font: FontId, colour: Color32) -> Rect {
        let g = self.p.layout_no_wrap(words.to_owned(), font, colour);
        let rect = anchor.anchor_size(at, g.size());
        self.galley(rect.min, g, colour)
    }

    /// `words` on one line at most `most` wide, cut with "…".
    pub(super) fn line(&self, words: &str, size: f32, colour: Color32, most: f32) -> Arc<Galley> {
        let mut job = LayoutJob::simple(words.to_owned(), text(size), colour, most.max(1.0));
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        for s in &mut job.sections {
            s.format.line_height = Some(pitch(size));
        }
        self.p.layout_job(job)
    }

    /// Where entry `entry` drawn `side` points high comes from, if it is there.
    fn fig(&self, entry: usize, side: f32) -> Option<(TextureId, Rect, Fig)> {
        if !self.entries.get(entry).copied().unwrap_or(false) {
            return None;
        }
        let atlas = atlas_for(side, self.ppp);
        let place = if atlas == 32 { ATLAS_32 } else { ATLAS_64 };
        self.has[place]?;
        Some((tex(place), atlas_uv(atlas, entry), Fig { atlas: atlas as u8, entry: entry as u16, name: entry_file(entry).1 }))
    }

    /// Entry `entry` in `to`, `alpha` opaque (D2: a white tint; the kit's
    /// pictures have their own colours).
    pub(super) fn picture(&self, entry: usize, to: Rect, alpha: f32) -> Option<Fig> {
        let (id, uv, fig) = self.fig(entry, to.height())?;
        self.p.image(id, to, uv, Color32::WHITE.gamma_multiply(alpha));
        Some(fig)
    }

    /// The band of the ground behind a label or a value at the lowest glass.
    fn band(&self, r: Rect) {
        if self.glass <= BAND_UNDER && r.width() > 0.0 {
            self.p.rect_filled(r.expand(4.0), cr(6.0), colour::GROUND.gamma_multiply(0.55));
        }
    }
}

/// A piece of the footer's hints: words, or a key drawn from the kit.
#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Words(String),
    Key(Key),
}

/// The key a word of the hints names, if the kit draws it.
fn key_named(word: &str) -> Option<Key> {
    match word {
        "Del" => Some(Key::Del),
        "PgUp" => Some(Key::PageUp),
        "PgDn" => Some(Key::PageDown),
        "Esc" => Some(Key::Esc),
        "Ctrl" => Some(Key::Ctrl),
        "Alt" => Some(Key::Alt),
        _ => None,
    }
}

/// The hints in their items (two spaces or more apart), each item in
/// pieces: the words that name a key `drawn` as that key, the rest as words.
fn hint_items(hints: &str, drawn: impl Fn(Key) -> bool) -> Vec<Vec<Piece>> {
    let pieces = |item: &str| {
        let mut out = Vec::new();
        let mut words = String::new();
        let mut rest = item;
        while let Some(first) = rest.chars().next() {
            let run = rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len());
            let (word, after) = rest.split_at(if run == 0 { first.len_utf8() } else { run });
            match key_named(word).filter(|&k| drawn(k)) {
                Some(key) => {
                    if !words.is_empty() {
                        out.push(Piece::Words(std::mem::take(&mut words)));
                    }
                    out.push(Piece::Key(key));
                }
                None => words.push_str(word),
            }
            rest = after;
        }
        if !words.is_empty() {
            out.push(Piece::Words(words));
        }
        out
    };
    hints.split("  ").map(str::trim).filter(|item| !item.is_empty()).map(pieces).collect()
}

/// Where items `widths` wide go in lines `room` wide, `gap` apart: each
/// one's line and its left side. One wider than the room has a line of its own.
fn flow(widths: &[f32], gap: f32, room: f32) -> Vec<(usize, f32)> {
    let mut at = Vec::with_capacity(widths.len());
    let (mut line, mut x) = (0usize, 0.0f32);
    for (n, &wide) in widths.iter().enumerate() {
        if n > 0 {
            if x + gap + wide > room + 0.5 {
                line += 1;
                x = 0.0;
            } else {
                x += gap;
            }
        }
        at.push((line, x));
        x += wide;
    }
    at
}

/// A key of the footer `high` points high: twice as wide (its picture's
/// 128 by 64) and this far from the words beside it.
const KEY_ASIDE: f32 = 3.0;

/// The footer laid out: its parts at their places from its top left, and
/// its height.
struct Footer {
    words: Vec<(egui::Vec2, Arc<egui::Galley>)>,
    keys: Vec<(Rect, Key)>,
    height: f32,
}

/// The hints with the kit's keys in them (Codex's second F10 delivery,
/// item 6), `wide` points wide; `None` where no key of theirs is drawn,
/// and the hints are written as they were.
fn footer(p: &egui::Painter, hints: &str, wide: f32, size: f32, has: &[Option<(u32, u32)>; PICTURES]) -> Option<Footer> {
    let items = hint_items(hints, |k| has[key(k)].is_some());
    if !items.iter().flatten().any(|piece| matches!(piece, Piece::Key(_))) {
        return None;
    }
    let high = p.layout_no_wrap("Ag".to_owned(), text(size), colour::TEXT_2).size().y;
    let gap = p.layout_no_wrap("    ".to_owned(), text(size), colour::TEXT_2).size().x;
    let cap = 2.0 * high + 2.0 * KEY_ASIDE;
    let laid: Vec<Vec<(f32, Option<Arc<egui::Galley>>, Option<Key>)>> = items
        .into_iter()
        .map(|item| {
            item.into_iter()
                .map(|piece| match piece {
                    Piece::Words(w) => {
                        let galley = p.layout_no_wrap(w, text(size), colour::TEXT_2);
                        (galley.size().x, Some(galley), None)
                    }
                    Piece::Key(k) => (cap, None, Some(k)),
                })
                .collect()
        })
        .collect();
    let widths: Vec<f32> = laid.iter().map(|item| item.iter().map(|part| part.0).sum()).collect();
    // An item wider than the footer would run past the panel (its parts
    // are not wrapped): the hints are written as they were, which wrap.
    if widths.iter().any(|&w| w > wide + 0.5) {
        return None;
    }
    let places = flow(&widths, gap, wide);
    let mut out = Footer { words: Vec::new(), keys: Vec::new(), height: 0.0 };
    for (item, (line, left)) in laid.into_iter().zip(places) {
        let y = line as f32 * high;
        let mut x = left;
        for (w, galley, k) in item {
            if let Some(galley) = galley {
                out.words.push((vec2(x, y), galley));
            }
            if let Some(k) = k {
                out.keys.push((Rect::from_min_size(pos2(x + KEY_ASIDE, y), vec2(2.0 * high, high)), k));
            }
            x += w;
        }
        out.height = out.height.max(y + high);
    }
    Some(out)
}

/// A footer's key as a figure of the layout (a picture of its own: atlas 0).
fn key_fig(k: Key) -> Fig {
    Fig { atlas: 0, entry: key(k) as u16, name: KEYS[k as usize] }
}

/// A kit's key (Del, PgUp...) in the engine's frame, in `to`.
fn paint_kit_key(p: &egui::Painter, k: Key, to: Rect, tint: Color32) {
    let round = cr((to.height() * 0.25).clamp(1.0, 255.0));
    p.rect_stroke(to, round, Stroke::new(1.0, tint.gamma_multiply(0.8)), StrokeKind::Inside);
    p.image(tex(key(k)), to, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
}

/// The footer drawn with its top left at `at`: the words, and each key's
/// name in the engine's frame, in the hints' colour. Its pieces.
fn paint_footer(ink: &mut Ink, f: Footer, at: Pos2) -> Vec<(Rect, Option<Fig>)> {
    let mut out = Vec::new();
    for (to, k) in f.keys {
        let to = to.translate(at.to_vec2());
        paint_kit_key(&ink.p, k, to, colour::TEXT_2);
        out.push((to, Some(key_fig(k))));
    }
    for (offset, galley) in f.words {
        let r = ink.galley(at + offset, galley, colour::TEXT_2);
        out.push((r, None));
    }
    out
}

/// The sizes of the hints in pieces (A5): the buttons' pictures, the
/// words, the words in a key drawn by the engine.
struct PartSize {
    button: f32,
    words: f32,
    cap_words: f32,
}
const HINTS_MENU: PartSize = PartSize { button: 18.0, words: 13.0, cap_words: 12.0 };
const HINTS_SMALL: PartSize = PartSize { button: 16.0, words: 11.5, cap_words: 11.0 };

/// A piece of the hints as it is drawn.
enum Bit {
    Words(Arc<Galley>),
    /// A pad's button: an entry of the atlases.
    Button(usize),
    /// A key the kit draws whole (Del, PgUp, PgDn, Esc, Ctrl, Alt).
    Kit(Key),
    /// One letter on the kit's cap (the cap is the frame).
    Letter(String),
    /// A key's name in a cap the engine draws (Enter, F12...).
    Cap(Arc<Galley>),
}

/// The hints in pieces laid out from their top left.
struct Parts {
    bits: Vec<(Rect, Bit)>,
    height: f32,
}

/// The words a pad's button is written as where its picture is not there.
fn button_words(pic: Pic) -> String {
    let (_, name) = pic.file();
    match pic {
        Pic::PsCruz => "\u{2715}".into(),
        Pic::PsCirculo => "\u{25cb}".into(),
        Pic::PsQuadrado => "\u{25a1}".into(),
        Pic::PsTriangulo => "\u{25b3}".into(),
        _ => name.trim_start_matches("pad-").trim_start_matches("ps-").to_uppercase(),
    }
}

/// `parts` laid out in lines `wide` points wide (B4/A5).
fn parts(ink: &Ink, parts: &[HintPart], wide: f32, size: &PartSize) -> Parts {
    let p = &ink.p;
    let line_high = size.button.max(p.layout_no_wrap("Ag".to_owned(), text(size.words), colour::TEXT_2).size().y) + 4.0;
    let aside = 2.0 * KEY_ASIDE;
    let cap = |words: String| {
        let g = p.layout_no_wrap(words, text(size.cap_words), colour::TEXT_2);
        (vec2(g.size().x.max(12.0) + 10.0 + aside, size.button), Bit::Cap(g))
    };
    let laid: Vec<(Vec2, Bit)> = parts
        .iter()
        .map(|part| match part {
            HintPart::Text(words) => {
                let g = p.layout_no_wrap(words.clone(), text(size.words), colour::TEXT_2);
                (g.size(), Bit::Words(g))
            }
            HintPart::Button(pic) if ink.fig(pic_entry(*pic), size.button).is_some() => {
                (vec2(size.button + aside, size.button), Bit::Button(pic_entry(*pic)))
            }
            HintPart::Button(pic) => cap(button_words(*pic)),
            HintPart::Key(name) => match key_named(name).filter(|k| ink.has[key(*k)].is_some()) {
                Some(k) => (vec2(2.0 * size.button + aside, size.button), Bit::Kit(k)),
                None if name.chars().count() == 1 && ink.has[key(Key::Cap)].is_some() => {
                    (vec2(size.button + aside, size.button), Bit::Letter(name.clone()))
                }
                None => cap(name.clone()),
            },
        })
        .collect();
    let (mut x, mut line) = (0.0f32, 0usize);
    let mut bits = Vec::with_capacity(laid.len());
    for (sz, bit) in laid {
        if x > 0.0 && x + sz.x > wide + 0.5 {
            line += 1;
            x = 0.0;
        }
        let top = line as f32 * line_high + (line_high - sz.y) / 2.0;
        bits.push((Rect::from_min_size(pos2(x, top), sz), bit));
        x += sz.x;
    }
    let height = if bits.is_empty() { 0.0 } else { (line + 1) as f32 * line_high };
    Parts { bits, height }
}

/// The hints in pieces drawn with their top left at `at`; each piece.
fn paint_parts(ink: &mut Ink, parts: Parts, at: Pos2) -> Vec<(Rect, Option<Fig>)> {
    let mut out = Vec::with_capacity(parts.bits.len());
    for (r, bit) in parts.bits {
        let r = r.translate(at.to_vec2());
        let inner = r.shrink2(vec2(KEY_ASIDE, 0.0));
        match bit {
            Bit::Words(g) => {
                let rect = ink.galley(pos2(r.min.x, r.center().y - g.size().y / 2.0), g, colour::TEXT_2);
                out.push((rect, None));
            }
            Bit::Button(entry) => out.push((inner, ink.picture(entry, inner, 1.0))),
            Bit::Kit(k) => {
                paint_kit_key(&ink.p, k, inner, colour::TEXT_2);
                out.push((inner, Some(key_fig(k))));
            }
            Bit::Letter(letter) => {
                letter_cap(&ink.p, ink.has, &letter, inner, colour::TEXT_2);
                ink.texts.push((inner, letter));
                out.push((inner, Some(key_fig(Key::Cap))));
            }
            Bit::Cap(g) => {
                ink.p.rect_stroke(inner, cr(4.0), Stroke::new(1.5, colour::TEXT_2), StrokeKind::Inside);
                let words = pos2(inner.center().x - g.size().x / 2.0, inner.center().y - g.size().y / 2.0);
                ink.galley(words, g, colour::TEXT_2);
                out.push((inner, None));
            }
        }
    }
    out
}

/// Where the letter goes on a key cap `to` (the kit's `tecla-tampa`, 64 by
/// 64 with its 3 of margin): its middle at (32, 31) and at most 38 wide.
fn letter_spot(to: Rect) -> (Pos2, f32) {
    let unit = to.width() / 64.0;
    (to.min + vec2(32.0, 31.0) * unit, 38.0 * unit)
}

/// A key with one letter on it in `to` (square): the kit's cap, which is
/// the frame (none drawn around it too), the letter in it; without the
/// cap's picture the engine's frame.
fn letter_cap(p: &egui::Painter, has: &[Option<(u32, u32)>; PICTURES], letter: &str, to: Rect, tint: Color32) {
    let (middle, most) = letter_spot(to);
    if has[key(Key::Cap)].is_some() {
        p.image(tex(key(Key::Cap)), to, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
    } else {
        let frame = to.shrink(to.width() * 3.0 / 64.0);
        p.rect_stroke(frame, cr(frame.width() * 0.2), Stroke::new(1.5, tint), StrokeKind::Inside);
    }
    // (The letter's ink is what is put in the middle and kept in the width,
    // not the line it is written on.)
    let mut size = to.height() * 0.5;
    let mut galley = p.layout_no_wrap(letter.to_owned(), text(size), tint);
    let ink = galley.mesh_bounds.width();
    if ink > most && ink > 0.0 {
        size *= most / ink;
        galley = p.layout_no_wrap(letter.to_owned(), text(size), tint);
    }
    p.galley(middle - galley.mesh_bounds.center().to_vec2(), galley, tint);
}

/// The notice of the menu's key: a small panel under the middle of the top
/// edge, the key drawn as one, and nothing else over the game.
fn paint_hint(ctx: &egui::Context, hint: &Hint, points: Vec2) {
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

/// The notice of an achievement with painter `p`, in a screen of `points`: a
/// panel at the right side with the achievement's picture (`art`, at `scale`
/// pixels a point), the cup on it, "achievement unlocked", the name and what
/// it was for: the panel's place, at rest. Our own drawing (FAVELA,
/// 09/12/2026; the picture, 20/12/2026). The platinum's (22/12/2026) is the
/// same panel in its own colour, with a second edge and sparks.
fn paint_toast_on(p: egui::Painter, toast: &Toast, art: TextureId, points: Vec2, scale: f32) -> Rect {
    if let Some(badge) = toast.badge {
        return paint_other(&p, toast, badge, points, scale);
    }
    const PAD: f32 = 12.0;
    const GAP: f32 = 18.0;
    let picture = vec2(super::notice_art::POINTS.0 as f32, super::notice_art::POINTS.1 as f32);
    let most = (points.x - picture.x - GAP - 2.0 * PAD - 32.0).clamp(1.0, 420.0);
    let lines = |words: &str, size: f32, colour: Color32, rows: usize| {
        let mut job = LayoutJob::simple(words.to_owned(), text(size), colour, most);
        job.wrap.max_rows = rows;
        p.layout_job(job)
    };
    let accent = if toast.special { colour::PLATINUM } else { colour::AMBER };
    let says = lines(&toast.says, 13.5, accent, 1);
    let title = lines(&toast.title, if toast.special { 23.0 } else { 20.0 }, colour::TEXT, 2);
    let about = (!toast.about.trim().is_empty()).then(|| lines(toast.about.trim(), 13.5, colour::TEXT_2, 2));
    let mut words = vec2(says.size().x.max(title.size().x), says.size().y + 3.0 + title.size().y);
    if let Some(about) = &about {
        words = vec2(words.x.max(about.size().x), words.y + 3.0 + about.size().y);
    }
    let size = vec2(picture.x + GAP + words.x + 2.0 * PAD + 10.0, picture.y.max(words.y) + 2.0 * PAD);
    let panel = notice_card(points, size, scale);
    p.rect_filled(panel, cr(18.0), colour::GROUND.gamma_multiply(0.93));
    p.rect_stroke(panel, cr(18.0), Stroke::new(if toast.special { 2.0 } else { 1.5 }, accent.gamma_multiply(0.7)), StrokeKind::Inside);
    if toast.special {
        p.rect_stroke(panel.shrink(5.0), cr(13.0), Stroke::new(1.0, accent.gamma_multiply(0.35)), StrokeKind::Inside);
        for (x, y, r) in [(-26.0, 22.0, 7.0), (-44.0, 15.0, 3.5), (-19.0, 40.0, 3.0)] {
            spark(&p, pos2(panel.max.x + x, panel.min.y + y), r, accent);
        }
    }
    let frame = Rect::from_min_size(pos2(panel.min.x + PAD, panel.center().y - picture.y / 2.0), picture);
    let part = super::notice_art::Art::part(scale);
    p.add(egui::epaint::RectShape::filled(frame, cr(9.0), Color32::WHITE).with_texture(art, part));
    p.rect_stroke(frame, cr(9.0), Stroke::new(1.0, accent.gamma_multiply(0.45)), StrokeKind::Inside);
    // The cup: on the picture's corner, large in the middle of ours. (The
    // platinum's own picture is of one.)
    match (toast.own, toast.special) {
        (true, true) => {}
        (true, false) => cup(&p, frame.max - vec2(10.0, 10.0), 34.0, accent),
        (false, _) => cup(&p, frame.center(), 52.0, accent),
    }
    let (x, mut y) = (frame.max.x + GAP, panel.center().y - words.y / 2.0);
    for (galley, colour) in [(Some(says), accent), (Some(title), colour::TEXT), (about, colour::TEXT_2)] {
        let Some(galley) = galley else { continue };
        let below = galley.size().y + 3.0;
        p.galley(pos2(x, y), galley, colour);
        y += below;
    }
    panel
}

/// A notice that is no achievement's, with painter `p`, in a screen of
/// `points`: a pill where the other is, a round badge, its small line and what
/// it says: the pill's place, at rest.
fn paint_other(p: &egui::Painter, toast: &Toast, badge: Badge, points: Vec2, scale: f32) -> Rect {
    let most = (points.x * 0.5).max(1.0);
    let says = p.layout_no_wrap(toast.says.clone(), text(14.0), colour::TEXT_2);
    let title = p.layout(toast.title.clone(), text(19.0), colour::TEXT, most);
    let across = 52.0;
    let words = vec2(says.size().x.max(title.size().x), says.size().y + 2.0 + title.size().y);
    let inner = vec2(across + 16.0 + words.x, across.max(words.y));
    let size = inner + vec2(28.0, 20.0);
    let pill = notice_card(points, size, scale);
    let round = CornerRadius::same((size.y / 2.0).min(255.0) as u8);
    p.rect_filled(pill, round, colour::GROUND.gamma_multiply(0.9));
    p.rect_stroke(pill, round, Stroke::new(1.5, colour::AMBER.gamma_multiply(0.7)), StrokeKind::Inside);
    let centre = pos2(pill.min.x + 10.0 + across / 2.0, pill.center().y);
    p.circle_filled(centre, across / 2.0, colour::AMBER);
    p.circle_stroke(centre, across / 2.0 - 3.0, Stroke::new(1.5, colour::GROUND.gamma_multiply(0.5)));
    paint_badge(p, badge, centre);
    let (x, y) = (centre.x + across / 2.0 + 16.0, pill.center().y - words.y / 2.0);
    let below = says.size().y + 2.0;
    p.galley(pos2(x, y), says, colour::TEXT_2);
    p.galley(pos2(x, y + below), title, colour::TEXT);
    pill
}

/// A spark of four points, `r` from its middle to each.
fn spark(p: &egui::Painter, centre: Pos2, r: f32, colour: Color32) {
    // (Two thin diamonds: the drawing fills only convex shapes.)
    for (x, y) in [(r, r * 0.24), (r * 0.24, r)] {
        let points = [vec2(-x, 0.0), vec2(0.0, -y), vec2(x, 0.0), vec2(0.0, y)].map(|v| centre + v);
        p.add(egui::Shape::convex_polygon(points.to_vec(), colour, Stroke::NONE));
    }
}

/// The notice's cup on its disc (amber, or the platinum's colour), `across`
/// points, about `centre`: a bowl, two handles, a stem and a foot.
fn cup(p: &egui::Painter, centre: Pos2, across: f32, disc: Color32) {
    let k = across / 52.0;
    let ink = colour::GROUND;
    p.circle_filled(centre, across / 2.0 + 2.5 * k, ink);
    p.circle_filled(centre, across / 2.0, disc);
    p.circle_stroke(centre, across / 2.0 - 3.0 * k, Stroke::new(1.5 * k, ink.gamma_multiply(0.5)));
    let bowl = Rect::from_center_size(centre + vec2(0.0, -5.0) * k, vec2(18.0, 14.0) * k);
    let (rim, round) = ((2.0 * k).round() as u8, (9.0 * k).round() as u8);
    p.rect_filled(bowl, CornerRadius { nw: rim, ne: rim, sw: round, se: round }, ink);
    for side in [-1.0f32, 1.0] {
        p.circle_stroke(centre + vec2(side * 10.0, -6.0) * k, 4.0 * k, Stroke::new(2.0 * k, ink));
    }
    p.rect_filled(Rect::from_center_size(centre + vec2(0.0, 5.0) * k, vec2(4.0, 7.0) * k), CornerRadius::ZERO, ink);
    p.rect_filled(Rect::from_center_size(centre + vec2(0.0, 10.0) * k, vec2(14.0, 3.5) * k), CornerRadius::same(1), ink);
}

/// What is drawn in the round badge of [`paint_other`], around `centre`.
fn paint_badge(p: &egui::Painter, badge: Badge, centre: Pos2) {
    let ink = colour::GROUND;
    match badge {
        // A flag on its pole.
        Badge::Flag => {
            p.rect_filled(Rect::from_min_size(centre + vec2(-9.0, -13.0), vec2(3.0, 26.0)), CornerRadius::same(1), ink);
            let cloth = [vec2(-6.0, -12.0), vec2(11.0, -6.0), vec2(-6.0, 1.0)].map(|v| centre + v);
            p.add(egui::Shape::convex_polygon(cloth.to_vec(), ink, Stroke::NONE));
        }
        // A battery with little in it.
        Badge::Battery => {
            let body = Rect::from_center_size(centre + vec2(-1.5, 0.0), vec2(25.0, 15.0));
            p.rect_stroke(body, CornerRadius::same(3), Stroke::new(2.0, ink), StrokeKind::Inside);
            p.rect_filled(Rect::from_min_size(pos2(body.max.x + 1.0, centre.y - 3.0), vec2(3.0, 6.0)), CornerRadius::same(1), ink);
            p.rect_filled(Rect::from_min_size(body.min + vec2(4.0, 4.0), vec2(5.0, 7.0)), CornerRadius::same(1), ink);
        }
    }
}

/// The sizes of a dropdown (§4.4): the menu's 464 wide (or what there is
/// less 24), a head of 56, eight items of 40 and 24 of air (400 high); the
/// small window's 336 wide with items of 32 (336 high).
pub(super) struct DropSize {
    pub(super) width: f32,
    pub(super) head: f32,
    pub(super) item: f32,
    pub(super) items: usize,
    pub(super) air: f32,
    words: f32,
}
pub(super) const DROP_MENU: DropSize = DropSize { width: 464.0, head: 56.0, item: 40.0, items: 8, air: 24.0, words: 16.0 };
pub(super) const DROP_SMALL: DropSize = DropSize { width: 336.0, head: 56.0, item: 32.0, items: 8, air: 24.0, words: 13.0 };
/// The field of what was typed: 80 by 36.
pub(super) const PREFIX: Vec2 = vec2(80.0, 36.0);
/// How far from the screen's edges a dropdown stays.
pub(super) const DROP_MARGIN: f32 = 16.0;

/// What of a dropdown the pointer is over and holds (absolute items).
struct DropMarks {
    over: Option<usize>,
    was_over: Option<usize>,
    bar_over: f32,
    bar_held: f32,
}

/// The dropdown `d` of the line named `title` (whose value is `value`)
/// over the screen `room`, `width` wide, its left side wanted at `left` and
/// its focused item's middle at `align_y` (pushed in by the edges).
#[allow(clippy::too_many_arguments)]
fn paint_dropdown(
    ink: &mut Ink,
    d: &Dropdown,
    title: &str,
    value: &str,
    room: Rect,
    width: f32,
    left: f32,
    align_y: f32,
    size: &DropSize,
    m: DropMarks,
    t: f32,
) -> DropRects {
    let p = ink.p.clone();
    let shown = d.items.len().min(size.items);
    let height = size.head + shown as f32 * size.item + size.air;
    let first = d.first.min(d.items.len().saturating_sub(shown));
    let k = d.chosen.saturating_sub(first).min(shown.saturating_sub(1));
    let want = align_y - (size.head + size.air / 2.0 + k as f32 * size.item + size.item / 2.0);
    let top = want.min(room.max.y - DROP_MARGIN - height).max(room.min.y + DROP_MARGIN);
    let left = left.min(room.max.x - DROP_MARGIN - width).max(room.min.x + DROP_MARGIN);
    let panel = Rect::from_min_size(pos2(left, top), vec2(width, height));
    p.rect_filled(panel.translate(vec2(0.0, 6.0)).expand(2.0), cr(14.0), Color32::from_black_alpha(70));
    p.rect_filled(panel, cr(12.0), colour::SURFACE.gamma_multiply(0.97));
    p.rect_stroke(panel, cr(12.0), Stroke::new(1.5, colour::OUTLINE), StrokeKind::Inside);
    let head = Rect::from_min_size(panel.min, vec2(width, size.head));
    let prefix = (!d.prefix.is_empty()).then(|| Rect::from_center_size(pos2(head.max.x - 16.0 - PREFIX.x / 2.0, head.center().y), PREFIX));
    let title_end = prefix.map_or(head.max.x - 16.0, |r| r.min.x - 8.0);
    let g = ink.line(title, 15.0, colour::AMBER, title_end - head.min.x - 16.0);
    ink.galley(pos2(head.min.x + 16.0, head.center().y - g.size().y / 2.0), g, colour::AMBER);
    if let Some(field) = prefix {
        p.rect_filled(field, cr(6.0), colour::GROUND);
        p.rect_stroke(field, cr(6.0), Stroke::new(1.5, colour::FOCUS), StrokeKind::Inside);
        let g = ink.line(&d.prefix, 14.0, colour::TEXT, PREFIX.x - 16.0);
        ink.galley(pos2(field.min.x + 8.0, field.center().y - g.size().y / 2.0), g, colour::TEXT);
    }
    p.line_segment([pos2(panel.min.x + 12.0, head.max.y), pos2(panel.max.x - 12.0, head.max.y)], Stroke::new(1.0, colour::OUTLINE));
    let scrolls = d.items.len() > shown;
    let list_top = head.max.y + size.air / 2.0;
    let item_right = panel.max.x - if scrolls { SCROLL_AREA + 4.0 } else { 8.0 };
    // The value it has now (marked) and the item the keys are on (ringed).
    let current = d.items.iter().position(|item| item == value);
    let (mut items, mut focus) = (Vec::with_capacity(shown), None);
    for (slot, n) in (first..first + shown).enumerate() {
        let y = list_top + slot as f32 * size.item;
        let r = Rect::from_min_max(pos2(panel.min.x + 8.0, y), pos2(item_right, y + size.item));
        let over = mix(t, m.was_over == Some(n), m.over == Some(n));
        if current == Some(n) {
            let strong = n == d.chosen || over > 0.5;
            p.rect_filled(r, cr(HOVER_ROUND), colour::AMBER.gamma_multiply(if strong { CHOSEN_TOO } else { CHOSEN }));
            let to = Rect::from_center_size(pos2(r.min.x + 16.0, r.center().y), vec2(16.0, 16.0));
            ink.picture(pic_entry(Pic::Ok), to, 1.0);
        } else if over > 0.0 {
            p.rect_filled(r, cr(HOVER_ROUND), colour::TEXT.gamma_multiply(HOVER * over));
        }
        let x = r.min.x + 32.0;
        let g = ink.line(&d.items[n], size.words, colour::TEXT, r.max.x - 8.0 - x);
        ink.galley(pos2(x, r.center().y - g.size().y / 2.0), g, colour::TEXT);
        if n == d.chosen {
            focus = Some(r);
        }
        items.push((n, r));
    }
    let scroll = scrolls.then(|| {
        let area = Rect::from_min_max(
            pos2(panel.max.x - SCROLL_AREA - 2.0, list_top),
            pos2(panel.max.x - 2.0, list_top + shown as f32 * size.item),
        );
        let s = scroll_rects(area, first as f32, shown as f32, d.items.len() as f32);
        paint_scroll(&p, &s, m.bar_over, m.bar_held);
        s
    });
    if let Some(r) = focus {
        ring(&p, r, HOVER_ROUND, ink.ppp, 1.0);
    }
    DropRects { panel, header: head, prefix, items, scroll }
}

/// The small window's place in a screen of `points`: a narrow column at a
/// side, never over the middle; at `Side` from under the top (where the
/// game's own notices are) to above the bottom third, at `Top` from the
/// top, at `Middle` around the middle of the side (contract C8, M-J3).
fn compact_in(points: Vec2, right: bool, place: Place) -> Rect {
    let width = 360.0f32.min(points.x * 0.3).max(1.0);
    let height = (points.y * 0.62).max(1.0);
    let top = match place {
        Place::Side => 120.0f32.min(points.y * 0.12),
        Place::Top => 24.0f32.min(points.y * 0.03),
        Place::Middle => (points.y - height) / 2.0,
    };
    let x = if right { points.x - 24.0 - width } else { 24.0 };
    Rect::from_min_size(pos2(x, top), vec2(width, height))
}

/// The small window's own rectangle (Codex's second F10 delivery, item 4;
/// never the big panel's picture, whose corner does not fit 360 points):
/// glass of the kit's surface at the glass's level (76% by default), an
/// inner edge of its quiet outline 1.5 points wide, 16 points round, what it
/// holds 16 points in, and nothing to point at less than 24 points high. In
/// points: the window's size scales them once (85%: a radius of 13.6; 150%: 24).
const COMPACT_EDGE: f32 = 1.5;
const COMPACT_ROUND: u8 = 16;
const COMPACT_INSET: f32 = 16.0;
pub(super) const COMPACT_MIN_HIT: f32 = 24.0;
/// A row of the list.
const COMPACT_ROW: f32 = 25.0;
/// The search field's height.
const COMPACT_FIELD: f32 = 26.0;
const _: () = assert!(COMPACT_ROW >= COMPACT_MIN_HIT && COMPACT_FIELD >= COMPACT_MIN_HIT);

/// A line of the small window in `row`; a ‹ › `side` points square.
fn compact_line(ink: &mut Ink, c: &Compact, n: usize, line: &CompactLine, row: Rect, side: f32, fade: &Fade) -> RowRects {
    let p = ink.p.clone();
    let cy = row.center().y;
    if line.header {
        let mut x = row.min.x;
        let at = Rect::from_center_size(pos2(x + SMALL_LEAD / 2.0, cy + 2.0), vec2(SMALL_LEAD, SMALL_LEAD));
        let lead = line.lead.and_then(|pic| ink.picture(pic_entry(pic), at, 1.0)).map(|f| (at, f));
        if lead.is_some() {
            x += SMALL_LEAD + 6.0;
        }
        let g = ink.line(&line.label, 12.0, colour::TEXT_2, row.max.x - x);
        let label = ink.galley(pos2(x, cy + 2.0 - g.size().y / 2.0), g, colour::TEXT_2);
        return RowRects { at: n, header: true, row, label, value: None, ladder: None, left: None, right: None, lead, badges: Vec::new(), ring: None };
    }
    let focus = c.focused && n == c.at;
    let hovered = |h: Option<CompactHit>| matches!(h, Some(CompactHit::Row(k) | CompactHit::StepLeft(k) | CompactHit::StepRight(k)) if k == n);
    let over = mix(fade.t, hovered(fade.was.small_hover), hovered(c.hover));
    if over > 0.0 {
        p.rect_filled(row, cr(6.0), colour::TEXT.gamma_multiply(HOVER * over));
    }
    let value = bare(&line.value);
    let right_area = Rect::from_center_size(pos2(row.max.x - side / 2.0, cy), vec2(side, side));
    // B42: the value on one line too, at most 45% of the line, cut with "…".
    let g = (!value.is_empty()).then(|| ink.line(value, 13.0, of(line.tone), row.width() * VALUE_SHARE));
    let (value_at, left_area) = match &g {
        Some(g) => {
            let v = Rect::from_min_size(pos2(right_area.min.x - 2.0 - g.size().x, cy - g.size().y / 2.0), g.size());
            (Some(v), Some(Rect::from_center_size(pos2(v.min.x - 2.0 - side / 2.0, cy), vec2(side, side))))
        }
        None => (None, None),
    };
    let mut end = left_area.map_or(row.max.x - 6.0, |l| l.min.x - 4.0);
    let mut badges = Vec::new();
    if !line.badges.is_empty() {
        let count = line.badges.len() as f32;
        let start = end - (count * SMALL_BADGE + (count - 1.0) * SMALL_BADGE_GAP);
        for (k, &pic) in line.badges.iter().enumerate() {
            let at = Rect::from_min_size(pos2(start + k as f32 * (SMALL_BADGE + SMALL_BADGE_GAP), cy - SMALL_BADGE / 2.0), Vec2::splat(SMALL_BADGE));
            if let Some(f) = ink.picture(pic_entry(pic), at, 1.0) {
                badges.push((at, f));
            }
        }
        end = start - 6.0;
    }
    let mut x = row.min.x + 6.0;
    let at = Rect::from_center_size(pos2(x + SMALL_LEAD / 2.0, cy), Vec2::splat(SMALL_LEAD));
    let lead = line.lead.and_then(|pic| ink.picture(pic_entry(pic), at, 1.0)).map(|f| (at, f));
    if lead.is_some() {
        x += SMALL_LEAD + 6.0;
    }
    // B42: a long label on one line, cut with "…" before the badges.
    let lg = ink.line(&line.label, 14.0, colour::TEXT, end - x);
    let label_at = pos2(x, cy - lg.size().y / 2.0);
    ink.band(Rect::from_min_size(label_at, lg.size()));
    let label = ink.galley(label_at, lg, colour::TEXT);
    if let (Some(g), Some(v)) = (g, value_at) {
        ink.band(v);
        ink.galley(v.min, g, of(line.tone));
    }
    // (Final review, 17/12: only where the value is chosen with them, on the
    // chosen line: a click on a line under the pointer only chooses it.)
    let arrows = value_at.is_some() && focus && line.steps;
    let (mut left, mut right) = (None, None);
    if let (true, Some(l)) = (arrows, left_area) {
        for (area, is_right, off) in [(l, false, line.at_first), (right_area, true, line.at_last)] {
            let target = if is_right { CompactHit::StepRight(n) } else { CompactHit::StepLeft(n) };
            let now = step_state(off, target, c.hover, c.pressed);
            let was = step_state(off, target, fade.was.small_hover, fade.was.small_pressed);
            paint_step(&p, area, area.intersect(row), is_right, now, was, fade.t);
        }
        (left, right) = (Some(l), Some(right_area));
    }
    RowRects {
        at: n,
        header: false,
        row,
        label,
        value: value_at,
        ladder: None,
        left,
        right,
        lead,
        badges,
        ring: focus.then(|| row.expand(2.0 * ring_width(ink.ppp))),
    }
}

/// The small window of mods (FAVELA 2026-12-13): its name and how many
/// match, what is typed, the list (the chosen row ringed while it takes the
/// input), what the last mod did and the keys. See-through, lighter still
/// while the game has the input.
fn paint_compact(ink: &mut Ink, c: &Compact, points: Vec2, fade: &Fade, own: f32) -> CompactLayout {
    let p = ink.p.clone();
    let most = compact_in(points, c.right, c.place);
    // (As high as what it holds, up to its most: rows, name, field, the last lines.)
    let wanted = COMPACT_INSET + 24.0 + COMPACT_FIELD + 8.0 + c.lines.len() as f32 * COMPACT_ROW + 70.0 + COMPACT_INSET;
    let size = vec2(most.width(), wanted.clamp(160.0, most.height()));
    let panel = match c.place {
        Place::Middle => Rect::from_center_size(most.center(), size),
        Place::Side | Place::Top => Rect::from_min_size(most.min, size),
    };
    // (While the game has the input, lighter: 70% of the glass.)
    let veil = (ink.glass * if c.focused { 1.0 } else { 0.7 }).min(1.0);
    let round = CornerRadius::same(COMPACT_ROUND);
    p.rect_filled(panel, round, colour::SURFACE.gamma_multiply(veil));
    p.rect_stroke(panel, round, Stroke::new(COMPACT_EDGE, colour::EDGE), StrokeKind::Inside);
    let inner = panel.shrink(COMPACT_INSET);
    let mut y = inner.min.y;
    // The name and the count.
    ink.text(pos2(inner.min.x, y), Align2::LEFT_TOP, &c.title, text(15.0), colour::AMBER);
    ink.text(pos2(inner.max.x, y + 2.0), Align2::RIGHT_TOP, &c.count, text(12.0), colour::TEXT_2);
    y += 24.0;
    // What is typed, after the kit's magnifier (A5; written where it is not there).
    let field = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), COMPACT_FIELD));
    p.rect_filled(field, CornerRadius::same(6), colour::GROUND.gamma_multiply((veil + 0.1).min(1.0)));
    let typed = if c.search.is_empty() && !c.focused { "…".to_owned() } else { c.search.clone() };
    let cursor = if c.focused { "▏" } else { "" };
    let icon_at = Rect::from_center_size(pos2(field.min.x + 8.0 + SMALL_LEAD / 2.0, field.center().y), Vec2::splat(SMALL_LEAD));
    let search_icon = ink.picture(pic_entry(Pic::Busca), icon_at, 1.0).map(|f| (icon_at, f));
    let (words, x) = match search_icon {
        Some(_) => (format!("{typed}{cursor}"), field.min.x + 30.0),
        None => (format!("⌕  {typed}{cursor}"), field.min.x + 8.0),
    };
    ink.text(pos2(x, field.center().y), Align2::LEFT_CENTER, &words, text(14.0), colour::TEXT);
    y = field.max.y + 8.0;
    // What the last mod did and the keys, at the bottom.
    let foot = if c.footer_parts.is_empty() {
        Err(p.layout(c.footer.clone(), text(11.5), colour::TEXT_2, inner.width()))
    } else {
        Ok(parts(ink, &c.footer_parts, inner.width(), &HINTS_SMALL))
    };
    let foot_high = match &foot {
        Ok(parts) => parts.height,
        Err(g) => g.size().y,
    };
    let status = c.status.as_ref().map(|(t, tone)| (p.layout(t.clone(), text(13.0), of(*tone), inner.width()), of(*tone)));
    let bottom_h = foot_high + status.as_ref().map_or(0.0, |s| s.0.size().y + 6.0) + 10.0;
    let list_top = y;
    let list_room = (inner.max.y - bottom_h - y).max(0.0);
    // The list, rolled so that the chosen row shows; the bar's 24 points
    // kept apart where it does not fit, so that it covers no seal.
    const ROW: f32 = COMPACT_ROW;
    let heights: Vec<f32> = c.lines.iter().map(|_| ROW).collect();
    let total = ROW * c.lines.len() as f32;
    let scrolls = total > list_room + 0.5;
    let wide = if scrolls { inner.width() - SCROLL_AREA - 4.0 } else { inner.width() };
    let from = first_shown(&heights, 0.0, c.at.min(c.lines.len().saturating_sub(1)), list_room);
    // (At least 24 points of a 1080 picture square, whatever the window's size.)
    let side = COMPACT_MIN_HIT.max(COMPACT_MIN_HIT / own);
    let mut rows = Vec::new();
    for (n, line) in c.lines.iter().enumerate().skip(from) {
        if y + ROW > inner.max.y - bottom_h + 0.5 {
            break;
        }
        let row = Rect::from_min_size(pos2(inner.min.x, y), vec2(wide, ROW));
        rows.push(compact_line(ink, c, n, line, row, side, fade));
        y += ROW;
    }
    // The focus, after every row (they touch).
    for r in rows.iter().filter(|r| !r.header) {
        let alpha = mix(fade.t, fade.was.at == Some(r.at), c.focused && r.at == c.at);
        if alpha > 0.0 {
            ring(&p, r.row, 6.0, ink.ppp, alpha);
        }
    }
    let scroll = scrolls.then(|| {
        let area = Rect::from_min_max(pos2(inner.max.x - SCROLL_AREA, list_top), pos2(inner.max.x, list_top + list_room));
        let s = scroll_rects(area, from as f32 * ROW, list_room, total);
        let thumb = CompactHit::Scroll(ScrollPart::Thumb);
        let over = mix(fade.t, fade.was.small_hover == Some(thumb), c.hover == Some(thumb));
        let held = mix(fade.t, fade.was.small_pressed == Some(thumb), c.pressed == Some(thumb));
        paint_scroll(&p, &s, over, held);
        s
    });
    let mut y = inner.max.y - bottom_h + 10.0;
    p.line_segment([pos2(inner.min.x, y - 6.0), pos2(inner.max.x, y - 6.0)], Stroke::new(1.0, colour::OUTLINE));
    if let Some((status, tone)) = status {
        let h = status.size().y;
        ink.galley(pos2(inner.min.x, y), status, tone);
        y += h + 6.0;
    }
    let footer = match foot {
        Ok(parts) => paint_parts(ink, parts, pos2(inner.min.x, y)),
        Err(g) => vec![(ink.galley(pos2(inner.min.x, y), g, colour::TEXT_2), None)],
    };
    let dropdown = match c.dropdown.as_ref() {
        None => None,
        Some(d) => {
            let anchor = rows.iter().find(|r| r.at == c.at).map_or(panel, |r| r.row);
            let line = c.lines.get(c.at);
            let width = DROP_SMALL.width.min(points.x - 2.0 * DROP_MARGIN);
            let m = DropMarks {
                over: match c.hover {
                    Some(CompactHit::List(n)) => Some(n),
                    _ => None,
                },
                was_over: match fade.was.small_hover {
                    Some(CompactHit::List(n)) => Some(n),
                    _ => None,
                },
                bar_over: 0.0,
                bar_held: 0.0,
            };
            let (title, value) = line.map_or(("", ""), |l| (l.label.as_str(), bare(&l.value)));
            let room = Rect::from_min_size(Pos2::ZERO, points);
            Some(paint_dropdown(ink, d, title, value, room, width, panel.center().x - width / 2.0, anchor.center().y, &DROP_SMALL, m, fade.t))
        }
    };
    CompactLayout {
        scale: ink.ppp,
        panel,
        search: field,
        search_icon,
        rows,
        scroll,
        dropdown,
        footer,
        texts: std::mem::take(&mut ink.texts),
    }
}

/// `words` on one line `most` wide: in a line's type, or a little smaller
/// where they do not fit in it, cut with "…" only where they do not fit in the least.
fn whole_or_smaller(ink: &Ink, words: &str, tone: Color32, most: f32) -> Arc<Galley> {
    let mut g = ink.line(words, 17.0, tone, most);
    for size in [15.0, 14.0, 13.0] {
        if !g.elided {
            break;
        }
        g = ink.line(words, size, tone, most);
    }
    g
}

/// A line of the F10 menu in `row` (§4.4, §4.5): its ground, the pointer's
/// light, a group's or a pad's picture, the label cut before the badges,
/// the value between its ‹ › (drawn on the chosen line and the one under
/// the pointer) and, on the chosen line, what it does.
fn menu_line(ink: &mut Ink, s: &Screen, at: usize, line: &Line, row: Rect, fade: &Fade, about: &[Arc<Galley>]) -> RowRects {
    let p = ink.p.clone();
    if line.header {
        // A group's name: in the kit's amber, no box, never chosen; its picture before it.
        let cy = row.max.y - 9.0;
        let mut x = row.min.x + 6.0;
        let to = Rect::from_center_size(pos2(x + GROUP_LEAD / 2.0, cy), Vec2::splat(GROUP_LEAD));
        let lead = line.lead.and_then(|pic| ink.picture(pic_entry(pic), to, 1.0)).map(|f| (to, f));
        if lead.is_some() {
            x += GROUP_LEAD + 8.0;
        }
        let g = ink.line(&line.label, 15.0, colour::AMBER, row.max.x - x);
        let label = ink.galley(pos2(x, cy - g.size().y / 2.0), g, colour::AMBER);
        return RowRects { at, header: true, row, label, value: None, ladder: None, left: None, right: None, lead, badges: Vec::new(), ring: None };
    }
    let here = at == s.at;
    // (With its steps under it, the value is a little higher, in a line as high as the others.)
    let scale = line.ladder.filter(|l| l.steps > 1 && !bare(&line.value).is_empty());
    let cy = row.min.y + 20.0;
    let value_cy = if scale.is_some() { cy - LADDER_LIFT } else { cy };
    let hovered = |h: Option<Hit>| matches!(h, Some(Hit::Row(n) | Hit::StepLeft(n) | Hit::StepRight(n)) if n == at);
    p.rect_filled(row, ROUND, if here { colour::SURFACE } else { colour::SURFACE.gamma_multiply(0.45) });
    if line.field.is_some() {
        let around = if here { colour::AMBER } else { colour::OUTLINE };
        p.rect_filled(row, ROUND, colour::GROUND.gamma_multiply(0.85));
        p.rect_stroke(row, ROUND, Stroke::new(1.5, around), StrokeKind::Inside);
    }
    let over = mix(fade.t, hovered(fade.was.hover), hovered(s.hover));
    if over > 0.0 {
        p.rect_filled(row, cr(HOVER_ROUND), colour::TEXT.gamma_multiply(HOVER * over));
    }
    let mut x = row.min.x + 16.0;
    let to = Rect::from_center_size(pos2(x + LEAD / 2.0, cy), Vec2::splat(LEAD));
    let lead = line.lead.and_then(|pic| ink.picture(pic_entry(pic), to, 1.0)).map(|f| (to, f));
    if lead.is_some() {
        x += LEAD + 8.0;
    }
    // The value, centred between its ‹ › (their room kept on every line, so
    // that it does not move when they show).
    let quiet = colour::TEXT_2.gamma_multiply(if here { 0.9 } else { 0.62 });
    let tone = if line.dim && !line.choosing { quiet } else { value_tone(here, line.choosing) };
    let value = bare(&line.value);
    let right_area = Rect::from_center_size(pos2(row.max.x - 8.0 - STEP.x / 2.0, cy), STEP);
    // (B36/B42: on one line, at most 45% of the line, or what a short label
    // leaves (23/12); smaller before it is cut with "…".)
    let marked = line.mark.filter(|m| ink.has[mark(*m)].is_some());
    let mark_room = if marked.is_some() { MARK_LINE + 8.0 } else { 0.0 };
    let g = (!value.is_empty()).then(|| {
        let label = ink.line(&line.label, 17.0, tone, f32::INFINITY).size().x;
        let badges = line.badges.len() as f32 * (BADGE + BADGE_GAP) + 8.0;
        let left = row.max.x - x - label - mark_room - badges - 2.0 * STEP.x - 40.0;
        whole_or_smaller(ink, value, tone, left.max(row.width() * VALUE_SHARE))
    });
    let (value_at, left_area) = match &g {
        Some(g) => {
            let v = Rect::from_min_size(pos2(right_area.min.x - 4.0 - g.size().x, value_cy - g.size().y / 2.0), g.size());
            // (The steps stay where they are as the value's words change, and the ‹ with them.)
            let from = if scale.is_some() { v.min.x.min(right_area.min.x - 4.0 - LADDER.x) } else { v.min.x };
            (Some(v), Some(Rect::from_center_size(pos2(from - 4.0 - STEP.x / 2.0, cy), STEP)))
        }
        None => (None, None),
    };
    let mut end = left_area.map_or(row.max.x - 16.0, |l| l.min.x - 6.0);
    // The badges, right before the value (whose words always stay).
    let mut badges = Vec::new();
    if !line.badges.is_empty() {
        let count = line.badges.len() as f32;
        let start = end - (count * BADGE + (count - 1.0) * BADGE_GAP);
        for (k, &pic) in line.badges.iter().enumerate() {
            let to = Rect::from_min_size(pos2(start + k as f32 * (BADGE + BADGE_GAP), cy - BADGE / 2.0), Vec2::splat(BADGE));
            if let Some(f) = ink.picture(pic_entry(pic), to, 1.0) {
                badges.push((to, f));
            }
        }
        end = start - 8.0;
    }
    // The label, cut before them and its mark (never under them).
    let mut room = end - x - mark_room;
    // (A field with nothing written: its example, quiet.)
    let label_ink = if line.field == Some(false) {
        colour::TEXT_2.gamma_multiply(0.75)
    } else if line.dim {
        quiet
    } else {
        colour::TEXT
    };
    // (23/12: where it would be cut, on a line with no ‹ it has that one's room too.)
    if let (Some(v), true) = (value_at, line.badges.is_empty() && !(here && line.steps)) {
        room = room.max(v.min.x - 14.0 - x - mark_room);
        end = end.max(v.min.x - 14.0);
    }
    let lg = whole_or_smaller(ink, &line.label, label_ink, room);
    let label_at = pos2(x, cy - lg.size().y / 2.0);
    ink.band(Rect::from_min_size(label_at, lg.size()));
    let label = ink.galley(label_at, lg, label_ink);
    if let (Some(written), true) = (line.field, here) {
        let at = if written { label.max.x + 2.0 } else { label.min.x - 3.0 };
        p.rect_filled(Rect::from_center_size(pos2(at, cy), vec2(2.0, 22.0)), CornerRadius::ZERO, colour::FOCUS);
    }
    // Where the option is kept, small, in what is left before the value.
    let after = label.max.x + if marked.is_some() { MARK_LINE + 20.0 } else { 14.0 };
    if !line.place.is_empty() && end - after >= 56.0 {
        let mut g = ink.line(&line.place, 13.0, colour::TEXT_2, end - after);
        // (23/12: cut, the tab's name alone says more than half of both.)
        if let (true, Some((_, tab))) = (g.elided, line.place.rsplit_once('\u{203A}')) {
            g = ink.line(tab.trim(), 13.0, colour::TEXT_2, end - after);
        }
        // (And half a name says nothing.)
        if !g.elided {
            ink.galley(pos2(after, cy - g.size().y / 2.0), g, colour::TEXT_2);
        }
    }
    // FAVELA (13/12): whose the option is, after its label (the labels stay in line).
    if let Some(m) = marked
        && let Some(to) = mark_at(ink.has, m, label.max.x + 8.0, cy, MARK_LINE)
    {
        p.image(tex(mark(m)), to, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), mark_tint(here));
    }
    if let (Some(g), Some(v)) = (g, value_at) {
        ink.band(v);
        ink.galley(v.min, g, tone);
    }
    let ladder = scale.map(|l| {
        let to = Rect::from_min_size(pos2(right_area.min.x - 4.0 - LADDER.x, row.min.y + LADDER_TOP), LADDER);
        paint_ladder(ink, l, to, here)
    });
    let (mut left, mut right) = (None, None);
    // (Final review, 17/12: only where the value is chosen with them, on the
    // chosen line: a click on a line under the pointer only chooses it, and
    // an action, a switch or a reading has none.)
    if let (true, Some(l)) = (here && line.steps, left_area) {
        for (area, is_right, off) in [(l, false, line.at_first), (right_area, true, line.at_last)] {
            let target = if is_right { Hit::StepRight(at) } else { Hit::StepLeft(at) };
            let now = step_state(off, target, s.hover, s.pressed);
            let was = step_state(off, target, fade.was.hover, fade.was.pressed);
            paint_step(&p, area, area, is_right, now, was, fade.t);
        }
        (left, right) = (Some(l), Some(right_area));
    }
    if here {
        let mut below = row.min.y + 38.0;
        for part in about {
            ink.galley(pos2(row.min.x + 16.0, below), part.clone(), colour::TEXT_2);
            below += part.size().y + 4.0;
        }
    }
    RowRects {
        at,
        header: false,
        row,
        label,
        value: value_at,
        ladder,
        left,
        right,
        lead,
        badges,
        ring: here.then(|| row.expand(2.0 * ring_width(ink.ppp))),
    }
}

/// The group the chosen tab is in, if the tabs are in groups.
fn current_group(screen: &Screen) -> Option<usize> {
    screen.groups.iter().position(|g| g.tabs.contains(&screen.tab))
}

/// The groups' bar: how high it is, and the room round a name.
const GROUP_HIGH: f32 = 38.0;
const GROUP_PAD: f32 = 18.0;

/// FAVELA (20/12): the bar of the groups, from `at`, `wide` points wide: the
/// pad's buttons that go through them at its ends, then each one's name, the
/// chosen one's in the text's colour over an amber line. Each one's place.
fn paint_groups(ink: &mut Ink, screen: &Screen, at: Pos2, wide: f32, fade: &Fade) -> Vec<Rect> {
    if screen.groups.is_empty() {
        return Vec::new();
    }
    let now = current_group(screen);
    let bar = Rect::from_min_size(at, vec2(wide, GROUP_HIGH));
    let end = if screen.group_keys.is_some() { 48.0 } else { 0.0 };
    if let Some((before, after)) = &screen.group_keys {
        for (key, x) in [(before, bar.min.x), (after, bar.max.x - 40.0)] {
            let laid = parts(ink, std::slice::from_ref(key), 40.0, &PartSize { button: 24.0, words: 13.0, cap_words: 12.0 });
            let high = laid.height;
            paint_parts(ink, laid, pos2(x, bar.center().y - high / 2.0));
        }
    }
    let room = bar.width() - 2.0 * end;
    // (Where a language's names do not fit at their size: smaller, closer, then cut.)
    let measure = |ink: &Ink, size: f32| -> Vec<f32> { screen.groups.iter().map(|g| ink.line(&g.name, size, colour::TEXT, f32::INFINITY).size().x).collect() };
    let (mut size, mut pad) = (17.0, GROUP_PAD);
    let mut widths = measure(ink, size);
    let total = |widths: &[f32], pad: f32| widths.iter().map(|w| w + 2.0 * pad).sum::<f32>();
    if total(&widths, pad) > room {
        (size, pad) = (14.0, 10.0);
        widths = measure(ink, size);
    }
    let most = room / screen.groups.len() as f32;
    let cut = total(&widths, pad) > room;
    let mut x = bar.min.x + end;
    let mut out = Vec::with_capacity(screen.groups.len());
    for (n, group) in screen.groups.iter().enumerate() {
        let w = if cut { most } else { widths[n] + 2.0 * pad };
        let r = Rect::from_min_size(pos2(x, bar.min.y), vec2(w, GROUP_HIGH));
        let here = now == Some(n);
        let over = mix(fade.t, fade.was.hover == Some(Hit::Group(n)), screen.hover == Some(Hit::Group(n)));
        if over > 0.0 {
            ink.p.rect_filled(r, cr(HOVER_ROUND), colour::TEXT.gamma_multiply(HOVER * over));
        }
        let tone = if here { colour::TEXT } else { colour::TEXT_2 };
        let g = ink.line(&group.name, size, tone, w - 2.0 * pad + 1.0);
        ink.galley(pos2(r.center().x - g.size().x / 2.0, r.center().y - g.size().y / 2.0 - 1.0), g, tone);
        if here {
            let line = Rect::from_min_max(pos2(r.min.x + pad * 0.5, r.max.y - 4.0), pos2(r.max.x - pad * 0.5, r.max.y - 1.0));
            ink.p.rect_filled(line, cr(1.5), colour::AMBER);
        }
        out.push(r);
        x += w;
    }
    ink.p.line_segment([pos2(bar.min.x, bar.max.y), pos2(bar.max.x, bar.max.y)], Stroke::new(1.0, colour::OUTLINE.gamma_multiply(0.7)));
    out
}

/// The virtual keyboard's own colours (Codex's design, 4.2.2).
const KEY_GROUND: Color32 = Color32::from_rgb(0x2b, 0x28, 0x2f);
const KEY_OVER: Color32 = Color32::from_rgb(0x42, 0x34, 0x37);
const KEY_OFF: Color32 = Color32::from_rgb(0x20, 0x1f, 0x24);

/// The virtual keyboard in `panel`: its panel and each key's place.
fn paint_keyboard(ink: &mut Ink, k: &Keyboard, panel: Rect, screen: &Screen, fade: &Fade) -> (Rect, Vec<Rect>) {
    use larp_core::i18n::text as said;
    ink.p.rect_filled(panel, cr(12.0), colour::SURFACE.gamma_multiply(0.97));
    ink.p.rect_stroke(panel, cr(12.0), Stroke::new(1.5, colour::OUTLINE), StrokeKind::Inside);
    let cells = teclado::cells(k.page);
    let rects: Vec<Rect> = cells.iter().map(|c| teclado::rect(c, panel.min)).collect();
    for (n, (cell, &r)) in cells.iter().zip(&rects).enumerate() {
        let off = cell.kind == CellKind::Erase && !k.can_erase;
        let held = !off && screen.pressed == Some(Hit::Key(n));
        let over = mix(fade.t, fade.was.hover == Some(Hit::Key(n)), screen.hover == Some(Hit::Key(n)));
        let (ground, tone) = if off {
            (KEY_OFF, colour::TEXT_2.gamma_multiply(0.6))
        } else if held {
            (colour::AMBER, colour::DARK)
        } else {
            (KEY_GROUND.lerp_to_gamma(KEY_OVER, over), colour::TEXT)
        };
        ink.p.rect_filled(r, cr(7.0), ground);
        let edge = if !off && over > 0.5 { colour::AMBER } else { colour::OUTLINE };
        ink.p.rect_stroke(r, cr(7.0), Stroke::new(1.0, edge), StrokeKind::Inside);
        let down = vec2(0.0, if held { 1.0 } else { 0.0 });
        let (words, picture) = match cell.kind {
            CellKind::Char(c) => (c.to_string(), None),
            CellKind::Page if k.page == KeyPage::Accents => ("ABC".to_owned(), None),
            CellKind::Page => (said("keyboard.accents").to_owned(), Some(Pic::TecladoAcentos)),
            CellKind::Space => (said("keyboard.space").to_owned(), Some(Pic::TecladoEspaco)),
            CellKind::Erase => (said("keyboard.erase").to_owned(), Some(Pic::TecladoApagar)),
            CellKind::Done => (said("keyboard.done").to_owned(), None),
        };
        let size = if matches!(cell.kind, CellKind::Char(_)) { 22.0 } else { 15.0 };
        let figure = picture.filter(|&p| ink.fig(pic_entry(p), 22.0).is_some());
        let side = if figure.is_some() { 22.0 + 8.0 } else { 0.0 };
        let g = ink.line(&words, size, tone, r.width() - 12.0 - side);
        let left = r.center().x - (side + g.size().x) / 2.0;
        if let Some(pic) = figure {
            let to = Rect::from_min_size(pos2(left, r.center().y - 11.0) + down, Vec2::splat(22.0));
            ink.picture(pic_entry(pic), to, if off { 0.4 } else { 1.0 });
        }
        ink.galley(pos2(left + side, r.center().y - g.size().y / 2.0) + down, g, tone);
    }
    if let Some(r) = rects.get(k.at) {
        ring(&ink.p, *r, 7.0, ink.ppp, 1.0);
    }
    (panel, rects)
}

/// The F10 menu.
fn paint(ink: &mut Ink, screen: &Screen, points: Vec2, fade: &Fade, own: f32, rolls: &mut Rolls) -> Layout {
    let p = ink.p.clone();
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    // A light veil over the game, then the panel: its glass at the level
    // chosen (A3, D5), its frame as made over it.
    p.rect_filled(Rect::from_min_size(Pos2::ZERO, points), CornerRadius::ZERO, Color32::from_black_alpha(VEIL));
    // 23/12: the column at the right of the list, where there is room for it
    // (the virtual keyboard has the whole width while it is up).
    rolls.photos.begin(p.ctx(), p.ctx().input(|i| i.time));
    // (As large as with the pad drawn: the menu keeps its size from tab to tab.)
    let wide = super::desenho::panel_in(points);
    let column = screen.side.as_ref().filter(|_| screen.drawing.is_none()).and_then(|s| Some((s, super::fotos::wide_in(wide.width() - 48.0)?)));
    let panel = match column {
        Some(_) => wide,
        None if screen.drawing.is_some() => super::desenho::panel_in(points),
        None => panel_in(points),
    };
    let column = column.filter(|_| screen.keyboard.is_none());
    let nine_at = match ink.has[PANEL_FRAME] {
        Some(size) => {
            let pieces = nine(panel.expand(PANEL_EXPAND), PANEL_CORNER, size, PANEL_CUT);
            if ink.has[PANEL_GLASS].is_some() {
                let tint = glass_tint(ink.glass);
                for (to, from) in pieces {
                    p.image(tex(PANEL_GLASS), to, from, tint);
                }
            }
            for (to, from) in pieces {
                p.image(tex(PANEL_FRAME), to, from, Color32::WHITE);
            }
            Some(pieces.map(|(to, _)| to))
        }
        None => {
            p.rect_filled(panel, cr(16.0), colour::SURFACE.gamma_multiply(ink.glass));
            p.rect_stroke(panel, cr(16.0), Stroke::new(1.5, colour::OUTLINE), StrokeKind::Inside);
            None
        }
    };
    let inner = panel.shrink(24.0);

    // The head: the logo (or its name written) and what this is.
    let head = Rect::from_min_size(inner.min, vec2(inner.width(), 40.0));
    let logo_end = match ink.has[LOGO] {
        Some((w, h)) => {
            let height = 36.0;
            let to = Rect::from_min_size(pos2(head.min.x, head.center().y - height / 2.0), vec2(height * w as f32 / h as f32, height));
            p.image(tex(LOGO), to, whole, Color32::WHITE);
            to.max.x
        }
        None => ink.text(head.left_center(), Align2::LEFT_CENTER, "FAVELA", text(28.0), colour::AMBER).max.x,
    };
    // M-F5 (F10 input plan, 16/12): the engine's version after the logo.
    if let Some(version) = engine_version() {
        ink.text(pos2(logo_end + 12.0, head.center().y), Align2::LEFT_CENTER, version, text(13.0), colour::TEXT_2);
    }
    let title = ink.text(head.right_center(), Align2::RIGHT_CENTER, &screen.title, text(17.0), colour::TEXT_2);
    if !screen.live.is_empty() {
        ink.text(pos2(title.min.x - 16.0, title.center().y), Align2::RIGHT_CENTER, &screen.live, text(15.0), colour::OK);
    }

    // The foot, laid out first to know its height: the hints in pieces
    // (the pad's buttons and the keys drawn), else with the kit's keys in
    // them where it has them, else written as they come.
    enum Foot {
        Parts(Parts),
        Keys(Footer),
        Words(Arc<Galley>),
    }
    let foot_kind = if !screen.hint_parts.is_empty() {
        Foot::Parts(parts(ink, &screen.hint_parts, inner.width(), &HINTS_MENU))
    } else {
        match footer(&p, &screen.hints, inner.width(), 13.0, ink.has) {
            Some(keys) => Foot::Keys(keys),
            None => Foot::Words(p.layout(screen.hints.clone(), text(13.0), colour::TEXT_2, inner.width())),
        }
    };
    let hints_height = match &foot_kind {
        Foot::Parts(parts) => parts.height,
        Foot::Keys(keys) => keys.height,
        Foot::Words(words) => words.size().y,
    };
    let note = screen.note.as_ref().map(|(note, tone)| (p.layout(note.clone(), text(15.0), of(*tone), inner.width()), of(*tone)));
    let note_height = note.as_ref().map_or(0.0, |n| n.0.size().y + 8.0);
    let foot = inner.max.y - hints_height - note_height;
    p.line_segment([pos2(inner.min.x, foot - 10.0), pos2(inner.max.x, foot - 10.0)], Stroke::new(1.0, colour::OUTLINE));
    if let Some((note, tone)) = note {
        ink.galley(pos2(inner.min.x, foot), note, tone);
    }
    let hints_at = pos2(inner.min.x, foot + note_height);
    let hints = match foot_kind {
        Foot::Parts(parts) => paint_parts(ink, parts, hints_at),
        Foot::Keys(keys) => paint_footer(ink, keys, hints_at),
        Foot::Words(words) => vec![(ink.galley(hints_at, words, colour::TEXT_2), None)],
    };

    // FAVELA (20/12): the groups of tabs, a bar under the head.
    let groups = paint_groups(ink, screen, pos2(inner.min.x, head.max.y + 10.0), inner.width(), fade);
    let top = groups.first().map_or(head.max.y + 16.0, |g| g.max.y + 14.0);
    let body = Rect::from_min_max(pos2(inner.min.x, top), pos2(inner.max.x, foot - 22.0));

    // The tabs, down the left side: closer together where all do not fit at their size (FAVELA:
    // twelve since the Mecânicas tab, more than a short picture's panel holds at 50 points each).
    let side = 216.0f32.min(body.width() * 0.35);
    // (With groups, the chosen one's alone.)
    let listed: Vec<usize> = match current_group(screen) {
        Some(g) => screen.groups[g].tabs.iter().copied().filter(|&t| t < screen.tabs.len()).collect(),
        None => (0..screen.tabs.len()).collect(),
    };
    let chosen = listed.iter().position(|&t| t == screen.tab).unwrap_or(0);
    let (step, tall) = tab_rows(body.height(), listed.len());
    // B40: the column rolls where they do not fit even so, the chosen one
    // always in sight (a tab rolled out keeps its place in the layout, with
    // no rectangle: `hit` answers tabs by their place).
    let first_tab = tabs_from(listed.len(), step, tall, chosen, body.height() + 0.5, rolls.tabs);
    rolls.tabs = first_tab;
    let gone = || TabRects { row: Rect::NOTHING, icon: None, name: Rect::NOTHING, marks: Vec::new() };
    let mut tabs: Vec<TabRects> = screen.tabs.iter().map(|_| gone()).collect();
    for (slot, &at) in listed.iter().enumerate().skip(first_tab) {
        let tab = &screen.tabs[at];
        let row = Rect::from_min_size(pos2(body.min.x, body.min.y + (slot - first_tab) as f32 * step), vec2(side, tall));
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
        let over = mix(fade.t, fade.was.hover == Some(Hit::Tab(at)), screen.hover == Some(Hit::Tab(at)));
        if over > 0.0 {
            p.rect_filled(row, cr(HOVER_ROUND), colour::TEXT.gamma_multiply(HOVER * over));
        }
        let mut x = row.min.x + 14.0;
        let high = TAB_ICON.min(tall - 6.0).max(1.0);
        let to = Rect::from_min_size(pos2(x, row.center().y - high / 2.0), vec2(high, high));
        // D2: the chosen tab's whole, the others' at 70%.
        let icon = ink.picture(icon_entry(tab.icon), to, if here { 1.0 } else { 0.7 }).map(|f| (to, f));
        if icon.is_some() {
            x += high + 10.0;
        }
        let tone = if here { colour::TEXT } else { colour::TEXT_2 };
        let name = ink.text(pos2(x, row.center().y), Align2::LEFT_CENTER, &tab.name, text(if tall < 32.0 { 14.0 } else { 16.0 }), tone);
        // FAVELA (13/12): whose its options are, after the name where there is room.
        // (14/12, design 042: the marks are square on the 24 grid with its own
        // margin: 16 points, the smallest the design allows, beside the name.)
        let mut mx = name.max.x + 6.0;
        let high = MARK_TAB.min(tall - 8.0).max(1.0);
        let mut marks = Vec::new();
        for &m in &tab.marks {
            match mark_at(ink.has, m, mx, row.center().y, high) {
                Some(to) if to.max.x <= row.max.x - 8.0 => {
                    p.image(tex(mark(m)), to, whole, mark_tint(here));
                    marks.push(to);
                    mx = to.max.x + 4.0;
                }
                _ => break,
            }
        }
        tabs[at] = TabRects { row, icon, name, marks };
    }

    // The tab's options, rolling with the chosen one, which shows what it
    // does, how it stands and when a change takes effect.
    const GAP: f32 = 6.0;
    // (A group's name over its lines: lower than a line.)
    const HEADER: f32 = 28.0;
    let mut list = Rect::from_min_max(pos2(body.min.x + side + 18.0, body.min.y), body.max);
    let column = column.map(|(side, wide)| {
        let area = Rect::from_min_max(pos2(list.max.x - wide, list.min.y), list.max);
        list.max.x = area.min.x - 18.0;
        (side, area)
    });
    // The virtual keyboard at the foot of the list, which is what is left over it.
    let keyboard = screen.keyboard.as_ref().map(|k| {
        let size = teclado::size();
        let at = pos2(list.center().x - size.x / 2.0, list.max.y - size.y);
        list.max.y = (at.y - 12.0).max(list.min.y + 46.0);
        paint_keyboard(ink, k, Rect::from_min_size(at, size), screen, fade)
    });
    // 22/12: the pad drawn at the head of the list, its lines under it.
    let parts = screen.drawing.as_ref().map_or_else(Vec::new, |d| {
        let area = Rect::from_min_size(list.min, vec2(list.width(), super::desenho::height_in(list.height())));
        list.min.y = area.max.y + 14.0;
        super::desenho::paint(ink, d, screen, area, &mut rolls.boards)
    });
    let about_wide = list.width() - SCROLL_AREA - 6.0 - 32.0;
    // (With the column the words are there, and every line keeps its height.)
    let about: Vec<Arc<Galley>> = screen.lines.get(screen.at).filter(|_| column.is_none()).map_or_else(Vec::new, |line| {
        let part = |t: &str, size: f32, tone: Color32| (!t.is_empty()).then(|| wrapped(&p, t.to_owned(), size, tone, about_wide));
        [part(&line.about, 14.0, colour::TEXT_2), part(&line.status, 14.0, colour::FOCUS), part(&line.seal, 13.0, of(line.tone))]
            .into_iter()
            .flatten()
            .collect()
    });
    let more: f32 = about.iter().map(|g| g.size().y + 4.0).sum();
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
    let total = heights.iter().sum::<f32>() + GAP * heights.len().saturating_sub(1) as f32;
    // (Not all of it fits: fewer lines, and the bar in its 24 points to the right.)
    let scrolls = total > list.height() + 0.5;
    let wide = if scrolls { list.width() - SCROLL_AREA - 6.0 } else { list.width() - 12.0 };
    // M-F9: two lines of context above and below the chosen one, each tab's
    // list where it was left.
    let before = rolls.lines.get(&screen.tab).copied().unwrap_or(0);
    let first = rolled(&heights, GAP, screen.at, list.height() + 0.5, MARGIN_LINES, before);
    rolls.lines.insert(screen.tab, first);
    let mut y = list.min.y;
    let mut rows = Vec::new();
    for (at, line) in screen.lines.iter().enumerate().skip(first) {
        let row = Rect::from_min_size(pos2(list.min.x, y), vec2(wide, heights[at]));
        if row.max.y > list.max.y + 0.5 && at != screen.at {
            break;
        }
        let about: &[Arc<Galley>] = if at == screen.at { &about } else { &[] };
        rows.push(menu_line(ink, screen, at, line, row, fade, about));
        y += heights[at] + GAP;
    }
    // The focus, last, outside its line with its gap (2 pixels at the least).
    // (With the keyboard up the focus is on its keys.)
    for r in rows.iter().filter(|r| !r.header && screen.keyboard.is_none()) {
        let alpha = mix(fade.t, fade.was.at == Some(r.at), r.at == screen.at);
        if alpha > 0.0 {
            ring(&p, r.row, 10.0, ink.ppp, alpha);
        }
    }
    let scroll = scrolls.then(|| {
        let area = Rect::from_min_max(pos2(list.max.x - SCROLL_AREA, list.min.y), list.max);
        let offset = heights[..first].iter().sum::<f32>() + GAP * first as f32;
        let s = scroll_rects(area, offset, list.height(), total);
        let thumb = Hit::Scroll(ScrollPart::Thumb);
        let over = mix(fade.t, fade.was.hover == Some(thumb), screen.hover == Some(thumb));
        let held = mix(fade.t, fade.was.pressed == Some(thumb), screen.pressed == Some(thumb));
        paint_scroll(&p, &s, over, held);
        s
    });
    if let Some((side, area)) = column {
        super::fotos::paint(ink, side, screen, area, &mut rolls.photos);
    }
    // An open list, over the chosen line.
    let dropdown = match screen.dropdown.as_ref() {
        None => None,
        Some(d) => {
            let anchor = rows.iter().find(|r| r.at == screen.at).map_or(list, |r| r.row);
            let line = screen.lines.get(screen.at);
            let width = DROP_MENU.width.min(list.width() - 24.0).max(1.0);
            let pick = |h: Option<Hit>| match h {
                Some(Hit::List(n)) => Some(n),
                _ => None,
            };
            let bar = Hit::ListScroll(ScrollPart::Thumb);
            let m = DropMarks {
                over: pick(screen.hover),
                was_over: pick(fade.was.hover),
                bar_over: mix(fade.t, fade.was.hover == Some(bar), screen.hover == Some(bar)),
                bar_held: mix(fade.t, fade.was.pressed == Some(bar), screen.pressed == Some(bar)),
            };
            let (title, value) = line.map_or(("", ""), |l| (l.label.as_str(), bare(&l.value)));
            // (23/12: beside the list's own lines, never over the menu's head,
            // where the list has the height for it whole.)
            let whole = Rect::from_min_size(Pos2::ZERO, points);
            let high = DROP_MENU.head + DROP_MENU.items as f32 * DROP_MENU.item + DROP_MENU.air;
            let room = if list.height() >= high {
                Rect::from_min_max(pos2(0.0, list.min.y - DROP_MARGIN), pos2(points.x, list.max.y + DROP_MARGIN))
            } else {
                whole
            };
            Some(paint_dropdown(ink, d, title, value, room, width, anchor.max.x - width, anchor.min.y + 20.0, &DROP_MENU, m, fade.t))
        }
    };
    Layout {
        scale: ink.ppp,
        ui_scale: own,
        panel,
        nine: nine_at,
        tabs,
        groups,
        keyboard,
        parts,
        rows,
        scroll,
        dropdown,
        hints,
        texts: std::mem::take(&mut ink.texts),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A look with the system's type and no picture; none on a machine without it.
    fn bare_look() -> Option<Look> {
        let look = Look::new(&Art::read(None));
        if look.is_none() {
            eprintln!("no type to write with on this machine: the menu's layout is not tried");
        }
        look
    }

    fn laid_menu(frame: &Frame) -> &Layout {
        match frame.laid.as_ref() {
            Some(Laid::Menu(l)) => l,
            _ => panic!("the menu's layout"),
        }
    }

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
        assert!(art.pictures[FIRST_MARK..FIRST_KEY].iter().all(Option::is_some));
        assert!(art.pictures[FIRST_KEY..].iter().all(Option::is_none));
        assert!(art.entries.iter().all(|&e| !e));
    }

    /// With the system's type: a screen comes out as triangles, the letters'
    /// texture with the first, and a screen past the list's end too.
    #[test]
    fn a_screen_is_triangles() {
        let Some(mut look) = bare_look() else { return };
        let menu = |n, at| Shown::Menu(super::super::tests::screen(n, at));
        let first = look.frame(&menu(40, 25), (3840, 2160), 0.0);
        assert!(!first.primitives.is_empty() && !first.set.is_empty());
        assert_eq!(first.scale, 2.0);
        assert!(!look.frame(&menu(0, 0), (3840, 2160), 0.1).primitives.is_empty());
        let hint = Hint { key: "F10".into(), says: "abre o menu avançado".into(), about: "Gráficos".into(), opacity: 1.0 };
        let hint = look.frame(&Shown::Hint(hint), (3840, 2160), 0.2);
        assert!(hint.laid.is_none());
        // All of it near the top, in the middle third.
        let mut all = egui::Rect::NOTHING;
        for part in &hint.primitives {
            if let egui::epaint::Primitive::Mesh(mesh) = &part.primitive {
                mesh.vertices.iter().for_each(|v| all.extend_with(v.pos));
            }
        }
        assert!(all.min.y > 80.0 && all.max.y < 220.0 && all.min.x > 640.0 && all.max.x < 1280.0, "{all:?}");
        // An achievement's notice: at the right side, in the upper part.
        let toast = super::super::tests::toast_of("Primeira partida");
        // The small window at either side: triangles, and never over the middle.
        for right in [false, true] {
            let small = look.frame(&Shown::Compact(super::super::tests::compact(right)), (3840, 2160), 0.4);
            assert!(!small.primitives.is_empty() && matches!(small.laid, Some(Laid::Compact(_))));
            for place in [Place::Side, Place::Top, Place::Middle] {
                let at = compact_in(vec2(3840.0 / 2.0, 2160.0 / 2.0), right, place);
                assert!(!at.contains(pos2(1920.0 / 2.0, 1080.0 / 2.0)) && at.width() <= 360.0);
                assert!(at.min.y >= 0.0 && at.max.y <= 1080.0, "{place:?} {at:?}");
            }
        }
        let toast = look.frame(&Shown::Toast(toast), (3840, 2160), 0.3);
        assert!(toast.primitives.is_empty(), "all of it is the notice's, moved as one");
        let all = notice_bounds(&toast);
        assert!(all.min.y > 100.0 && all.max.y < 300.0 && all.min.x > 1100.0 && all.max.x < 1896.0, "{all:?}");
    }

    /// A PNG of `side` by `side` pixels of one colour at `path`.
    fn write_png(path: &Path, side: u32) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, side, side);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&vec![255u8; (side * side * 4) as usize]).unwrap();
        writer.finish().unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("favela-menu-arte-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// Codex's second F10 delivery (16/12): the water's own icon (the
    /// mods' before it, still drawn where the folder lacks it) and the
    /// footer's keys, from the folder `teclas`; C13's tabs (17/12), each with
    /// its stand-in.
    #[test]
    fn the_second_delivery_s_pictures_are_read_by_their_names() {
        assert_eq!(ICONS[Icon::Water as usize], "ic-agua");
        let tabs = [Icon::Extreme, Icon::Online, Icon::Rede, Icon::KeyboardMouse, Icon::Som, Icon::Teclas].map(|i| ICONS[i as usize]);
        assert_eq!(tabs, ["ic-extremo", "ic-online", "ic-rede", "ic-teclado-mouse", "ic-som", "ic-teclas"]);
        assert!(tabs.iter().all(|t| ICON_STAND_IN.iter().any(|(i, _)| ICONS[*i as usize] == *t)), "each new tab has its stand-in");
        assert_eq!(&KEYS[..4], ["teclas/tecla-tampa.png", "teclas/tecla-del.png", "teclas/tecla-pgup.png", "teclas/tecla-pgdn.png"]);
        // Item 3: the even-odd drawings of Esc, Ctrl and Alt, not the first ones.
        let evenodd = [Key::Esc, Key::Ctrl, Key::Alt].map(|k| KEYS[k as usize]);
        assert_eq!(evenodd, ["teclas/tecla-esc-evenodd.png", "teclas/tecla-ctrl-evenodd.png", "teclas/tecla-alt-evenodd.png"]);
        // The extreme groups (Codex's second delivery) are atlas entries of their own.
        for (pic, name) in [(Pic::GrupoPersonagem, "grupo-personagem"), (Pic::GrupoJanela, "grupo-janela")] {
            assert_eq!(entry_file(pic_entry(pic)), ("", name));
        }
        let dir = temp_dir("second");
        write_png(&dir.join("ic-mods-64.png"), 2);
        let art = Art::read(Some(&dir));
        assert!(art.entries[icon_entry(Icon::Water)], "the mods' in its place");
        assert!(!art.entries[icon_entry(Icon::Rede)] && art.pictures[key(Key::Del)].is_none());
        write_png(&dir.join("ic-agua-64.png"), 3);
        write_png(&dir.join("ic-rede-32.png"), 4);
        write_png(&dir.join("grupo-janela-64.png"), 64);
        write_png(&dir.join("teclas").join("tecla-del.png"), 5);
        let art = Art::read(Some(&dir));
        assert!(art.entries[icon_entry(Icon::Water)] && art.entries[icon_entry(Icon::Rede)] && art.entries[pic_entry(Pic::GrupoJanela)]);
        assert!(!art.entries[pic_entry(Pic::GrupoPersonagem)]);
        assert_eq!(art.pictures[key(Key::Del)].as_ref().map(|p| p.size), Some((5, 5)));
        assert!(art.pictures[key(Key::PageUp)].is_none() && art.pictures[FIRST_MARK..FIRST_KEY].iter().all(Option::is_some));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// §4.8 `arte_antiga_ainda_serve`: a `menu-arte` of before the kit (the
    /// panel, the logo and the nine tab icons of 0.6.17, only at 64, no
    /// folders) still serves: every tab has its icon or its stand-in's, the
    /// 32 made from the 64, and no other picture.
    #[test]
    fn arte_antiga_ainda_serve() {
        let dir = temp_dir("old");
        let old = ["ic-upscaling", "ic-imagem", "ic-motores", "ic-preparar", "ic-mundo", "ic-mods", "ic-ray-tracing", "ic-desempenho", "ic-medidores"];
        for name in old {
            write_png(&dir.join(format!("{name}-64.png")), 64);
        }
        write_png(&dir.join("painel-9slice.png"), 8);
        write_png(&dir.join("logo-menu.png"), 4);
        let art = Art::read(Some(&dir));
        assert!((0..ICONS.len()).all(|e| art.entries[e]), "{:?}", &art.entries[..ICONS.len()]);
        assert!(art.entries[ICONS.len()..].iter().all(|&e| !e));
        assert_eq!(art.pictures[ATLAS_32].as_ref().map(|p| p.size), Some(atlas_size(32)));
        assert_eq!(art.pictures[ATLAS_64].as_ref().map(|p| p.size), Some(atlas_size(64)));
        // (A panel without the kit's glass: the frame alone.)
        assert!(art.pictures[PANEL_FRAME].is_some() && art.pictures[PANEL_GLASS].is_none() && art.pictures[LOGO].is_some());
        // The 32 of a 64 (white, opaque) is white and opaque in its cell, and its border too.
        let small = art.pictures[ATLAS_32].as_ref().unwrap();
        let uv = atlas_uv(32, icon_entry(Icon::Mods));
        let (x, y) = ((uv.min.x * small.size.0 as f32).round() as u32, (uv.min.y * small.size.1 as f32).round() as u32);
        for (px, py) in [(x, y), (x + 31, y + 31), (x - 2, y - 2), (x + 33, y + 33)] {
            let at = ((py * small.size.0 + px) * 4) as usize;
            assert_eq!(&small.rgba[at..at + 4], [255; 4], "({px}, {py})");
        }
        if let Some(mut look) = Look::new(&art) {
            let frame = look.frame(&Shown::Menu(super::super::tests::screen(3, 1)), (1920, 1080), 0.0);
            assert!(laid_menu(&frame).tabs.iter().all(|t| t.icon.is_some()));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The kit's folder for the tests: `LARP_F10_KIT`, else the launcher's.
    pub(in crate::menu) fn kit() -> Option<PathBuf> {
        let dir = std::env::var_os("LARP_F10_KIT").map_or_else(|| PathBuf::from(r"X:\favela\launcher\assets\ui"), PathBuf::from);
        dir.join("painel-9slice.png").is_file().then_some(dir)
    }

    /// §4.8 `atlas_tem_todas_as_figuras_do_kit`: every tab's icon and every
    /// `Pic` is in the kit at both sizes (its own files, not made from the
    /// other) and in both atlases; the panel splits into frame and glass;
    /// the footer's keys are there.
    #[test]
    fn atlas_tem_todas_as_figuras_do_kit() {
        let Some(dir) = kit() else {
            eprintln!("no kit (LARP_F10_KIT): skipped");
            return;
        };
        for entry in 0..ENTRIES {
            let (folder, name) = entry_file(entry);
            for side in SIDES {
                let path = dir.join(folder).join(format!("{name}-{side}.png"));
                assert!(path.is_file(), "{}", path.display());
            }
        }
        let art = Art::read(Some(&dir));
        assert!(art.entries.iter().all(|&e| e));
        assert!(art.pictures[PANEL_FRAME].is_some() && art.pictures[PANEL_GLASS].is_some() && art.pictures[LOGO].is_some());
        assert!(art.pictures[FIRST_KEY..].iter().all(Option::is_some), "the keys");
        assert!(!art.types.is_empty());
    }

    /// §4.8 `escolhe_32_ate_32px` (D3).
    #[test]
    fn escolhe_32_ate_32px() {
        assert_eq!(atlas_for(24.0, 1.0), 32);
        assert_eq!(atlas_for(24.0, 2.0), 64);
        assert_eq!(atlas_for(20.0, 1440.0 / 1080.0), 32);
        assert_eq!(atlas_for(24.0, 1.5), 64);
        assert_eq!(atlas_for(16.0, 2.0), 32);
    }

    /// §4.8 `mods_tem_icone_proprio`.
    #[test]
    fn mods_tem_icone_proprio() {
        assert_eq!(entry_file(icon_entry(Icon::Mods)), ("", "ic-mods"));
        assert!(!ICONS.contains(&"ic-trapacas"));
        assert!(ICON_STAND_IN.iter().all(|(_, n)| !n.ends_with(".png") && *n != "ic-trapacas"));
    }

    /// §4.8 `vidro_so_no_vidro`: split from the frame, the glass comes out
    /// at each level within 0.01, and the frame and the shadow as they were.
    #[test]
    fn vidro_so_no_vidro() {
        // A row of the kit's panel: clear, shadow, the amber edge, its inner line, the glass.
        let row: [[u8; 4]; 6] = [[0, 0, 0, 0], [0, 0, 19, 40], [211, 144, 111, 255], [135, 96, 82, 224], [50, 46, 55, 198], [35, 32, 43, 194]];
        let source = Picture { size: (6, 1), rgba: row.concat() };
        let (frame, glass) = split_panel(&source);
        let glass = glass.expect("the glass");
        assert_eq!(&frame.rgba[..16], &source.rgba[..16], "the frame and the shadow as they were");
        assert_eq!(&frame.rgba[16..], [0; 8], "no glass in the frame");
        assert_eq!(&glass.rgba[..16], [0; 16]);
        for level in GLASS_LEVELS {
            let tint = glass_tint(level);
            let drawn = f32::from(glass.rgba[23]) * f32::from(tint.a()) / 255.0 / 255.0;
            assert!((drawn - level).abs() <= 0.01, "{level}: {drawn}");
        }
        assert_eq!((glass_level(1.0), glass_level(f32::NAN), glass_level(0.5), glass_level(0.99)), (0.76, 0.76, 0.60, 0.90));
        assert_eq!(GLASS_LEVELS.map(glass_level), GLASS_LEVELS);
    }

    /// §4.8 `sem_seta_de_texto`: the ‹ › are drawn, never written (also
    /// where a sender still writes them around the value).
    #[test]
    fn sem_seta_de_texto() {
        let Some(mut look) = bare_look() else { return };
        let mut screen = super::super::tests::screen(4, 1);
        screen.lines[1].value = "\u{2039}  banshee  \u{203a}".into();
        screen.lines[2].value = "\u{ab} 2x \u{bb}".into();
        let frame = look.frame(&Shown::Menu(screen), (1920, 1080), 0.0);
        let l = laid_menu(&frame);
        assert!(l.texts.iter().all(|(_, t)| !t.contains(['\u{2039}', '\u{203a}', '\u{ab}', '\u{bb}'])), "{:?}", l.texts);
        assert!(l.texts.iter().any(|(_, t)| t == "banshee"));
        let chosen = l.rows.iter().find(|r| r.at == 1).unwrap();
        let (left, right) = (chosen.left.unwrap(), chosen.right.unwrap());
        assert_eq!((left.size(), right.size()), (STEP, STEP));
        let value = chosen.value.unwrap();
        assert!(left.max.x <= value.min.x && value.max.x <= right.min.x);
        assert!(((value.center().x - left.max.x) - (right.min.x - value.center().x)).abs() < 0.01, "the value between its arrows");
        let mut small = super::super::tests::compact(true);
        small.at = 3;
        let frame = look.frame(&Shown::Compact(small), (1920, 1080), 1.0);
        let Some(Laid::Compact(c)) = frame.laid.as_ref() else { panic!() };
        assert!(c.texts.iter().all(|(_, t)| !t.contains(['\u{2039}', '\u{203a}'])), "{:?}", c.texts);
    }

    /// §4.8 `foco_tem_2px_a_85`: the ring is 2 pixels wide with 2 of gap,
    /// at 85% of a 1080 picture too, and outside the line.
    #[test]
    fn foco_tem_2px_a_85() {
        for ppp in [0.85f32, 1.0, 1.333, 2.0] {
            assert!(ring_width(ppp) * ppp >= 2.0 - 1e-4, "{ppp}");
        }
        assert_eq!(ring_width(1.0), 2.0);
        let Some(mut look) = bare_look() else { return };
        for size in [0.85f32, 1.0, 1.5] {
            let mut screen = super::super::tests::screen(4, 1);
            screen.ui_scale = size;
            let frame = look.frame(&Shown::Menu(screen), (1920, 1080), 0.0);
            let row = laid_menu(&frame).rows.iter().find(|r| r.at == 1).unwrap();
            let outer = row.ring.unwrap();
            assert!((row.row.min.x - outer.min.x) * frame.scale >= 4.0 - 1e-3, "{size}: stroke and gap");
            assert!(laid_menu(&frame).rows.iter().filter(|r| r.at != 1).all(|r| r.ring.is_none()));
        }
    }

    /// The pointer's light, the press and the focus come in over 90 ms (the
    /// look lays the screen out again until then), at once when calm.
    #[test]
    fn a_change_comes_in_90_ms_unless_calm() {
        let Some(mut look) = bare_look() else { return };
        let mut screen = super::super::tests::screen(4, 1);
        look.frame(&Shown::Menu(screen.clone()), (1920, 1080), 0.0);
        assert!(!look.busy(), "a new screen is drawn as it is");
        screen.hover = Some(Hit::Row(2));
        look.frame(&Shown::Menu(screen.clone()), (1920, 1080), 10.0);
        assert!(look.busy());
        look.frame(&Shown::Menu(screen.clone()), (1920, 1080), 10.05);
        assert!(look.busy());
        look.frame(&Shown::Menu(screen.clone()), (1920, 1080), 10.1);
        assert!(!look.busy());
        screen.calm = true;
        screen.hover = Some(Hit::Row(3));
        look.frame(&Shown::Menu(screen), (1920, 1080), 20.0);
        assert!(!look.busy());
    }

    /// The pointer is answered from what was drawn: the tabs, the lines,
    /// their arrows, the bar.
    #[test]
    fn the_pointer_is_answered_from_the_layout() {
        let Some(mut look) = bare_look() else { return };
        let frame = look.frame(&Shown::Menu(super::super::tests::screen(40, 5)), (1920, 1080), 0.0);
        let l = laid_menu(&frame);
        assert_eq!(l.hit(l.tabs[2].row.center()), Some(Hit::Tab(2)));
        let row = l.rows.iter().find(|r| r.at == 7).unwrap();
        assert_eq!(l.hit(row.label.center()), Some(Hit::Row(7)));
        assert!(row.left.is_none() && row.right.is_none(), "a line not chosen has no arrows");
        let chosen = l.rows.iter().find(|r| r.at == 5).unwrap();
        assert_eq!(l.hit(chosen.right.unwrap().center()), Some(Hit::StepRight(5)));
        assert_eq!(l.hit(chosen.left.unwrap().center()), Some(Hit::StepLeft(5)));
        let bar = l.scroll.expect("40 lines do not fit");
        assert_eq!(l.hit(bar.thumb.center()), Some(Hit::Scroll(ScrollPart::Thumb)));
        assert!((bar.area.width() - SCROLL_AREA).abs() < 1e-3 && (bar.track.width() - TRACK).abs() < 1e-3);
        assert!(l.rows.iter().all(|r| r.row.max.x <= bar.area.min.x), "the bar covers no line");
        let short = look.frame(&Shown::Menu(super::super::tests::screen(3, 1)), (1920, 1080), 1.0);
        assert!(laid_menu(&short).scroll.is_none());
        // (Final review, 17/12: an action, a switch or a reading has no arrows, chosen and under the pointer.)
        let mut action = super::super::tests::screen(4, 1);
        action.lines[1].steps = false;
        action.hover = Some(Hit::Row(1));
        let frame = look.frame(&Shown::Menu(action), (1920, 1080), 2.0);
        let chosen = laid_menu(&frame).rows.iter().find(|r| r.at == 1).unwrap();
        assert!(chosen.left.is_none() && chosen.right.is_none(), "an action has no arrows");
    }

    /// The vertices of a frame's meshes (of the texture `only`, if given),
    /// with their colours and places in the picture.
    fn notice_bounds(frame: &Frame) -> Rect {
        let mut all = Rect::NOTHING;
        for part in &frame.notice.as_ref().expect("a notice").primitives {
            if let egui::epaint::Primitive::Mesh(mesh) = &part.primitive {
                mesh.vertices.iter().for_each(|v| all.extend_with(v.pos));
            }
        }
        all
    }

    fn vertices(frame: &Frame, only: Option<TextureId>) -> Vec<egui::epaint::Vertex> {
        let mut all = Vec::new();
        for part in &frame.primitives {
            if let egui::epaint::Primitive::Mesh(mesh) = &part.primitive
                && only.is_none_or(|t| t == mesh.texture_id)
            {
                all.extend_from_slice(&mesh.vertices);
            }
        }
        all
    }

    /// Codex's second F10 delivery, item 5 (the 23:40 update, over D7):
    /// the panel's picture cut 96 pixels a side and drawn with corners of 32
    /// points and 12 past the panel, the menu's size applied once: in pixels
    /// of a 1080 picture, 27.2 and 10.2 at 85%, 32 and 12 at 100%, 48 and 18
    /// at 150% (within the pixel the rasterising rounds to). The glass is
    /// cut the same.
    #[test]
    fn the_f10_panel_keeps_its_corner_at_every_size() {
        let Some(mut look) = bare_look() else { return };
        look.has[PANEL_FRAME] = Some((1920, 1080));
        look.has[PANEL_GLASS] = Some((1920, 1080));
        for (size, corner, reach) in [(0.85f32, 27.2f32, 10.2f32), (1.0, 32.0, 12.0), (1.5, 48.0, 18.0)] {
            let mut screen = super::super::tests::screen(3, 1);
            screen.ui_scale = size;
            let frame = look.frame(&Shown::Menu(screen), (1920, 1080), 0.0);
            assert!((frame.scale - size).abs() < 1e-6, "{size}: {}", frame.scale);
            let nine = laid_menu(&frame).nine.expect("the nine");
            assert!((nine[0].width() * frame.scale - corner).abs() <= 1e-3, "{size}: nine[0] {}", nine[0].width() * frame.scale);
            for place in [PANEL_FRAME, PANEL_GLASS] {
                let panel = vertices(&frame, Some(tex(place)));
                let left_at = |u: f32| panel.iter().filter(|v| (v.uv.x - u).abs() < 1e-4).map(|v| v.pos.x).fold(f32::MAX, f32::min);
                let (edge, cut) = (left_at(0.0), left_at(PANEL_CUT / 1920.0));
                assert!(edge < f32::MAX && cut < f32::MAX, "{size}: the corner's pieces");
                assert!(((cut - edge) * frame.scale - corner).abs() <= 1.5, "{size}: corner {}", (cut - edge) * frame.scale);
                let inside = panel_in(vec2(1920.0, 1080.0) / frame.scale);
                assert!(((inside.min.x - edge) * frame.scale - reach).abs() <= 1.5, "{size}: reach {}", (inside.min.x - edge) * frame.scale);
            }
            // The frame as made, the glass at the level.
            assert!(vertices(&frame, Some(tex(PANEL_FRAME))).iter().all(|v| v.color == Color32::WHITE));
            assert!(vertices(&frame, Some(tex(PANEL_GLASS))).iter().all(|v| v.color == glass_tint(0.76)));
        }
        // (D6: past its ends, the size is kept within them; not a number, as made.)
        assert_eq!((own_size(0.1), own_size(0.8), own_size(9.0), own_size(f32::NAN)), (0.85, 0.85, 1.5, 1.0));
    }

    /// Codex's second F10 delivery, item 4, and M-J3's size and opacity:
    /// the small window is 360 points wide at its size, of its own glass
    /// (76% by default, the player's level of it) with its own edge, never
    /// the big panel's picture, and nothing to point at less than 24 points
    /// high.
    #[test]
    fn janelinha_escala_e_opacidade() {
        let Some(mut look) = bare_look() else { return };
        look.has[PANEL_FRAME] = Some((1920, 1080));
        let radius: Vec<f32> = [0.85f32, 1.0, 1.5].iter().map(|s| f32::from(COMPACT_ROUND) * s).collect();
        assert!((radius[0] - 13.6).abs() < 1e-4 && radius[1] == 16.0 && radius[2] == 24.0, "{radius:?}");
        for (size, opacity) in [(0.85f32, 1.0f32), (1.0, 0.76), (1.5, 0.5), (1.0, 0.9)] {
            let mut small = super::super::tests::compact(true);
            (small.scale, small.opacity) = (size, opacity);
            let frame = look.frame(&Shown::Compact(small), (1920, 1080), 0.0);
            assert!(vertices(&frame, Some(tex(PANEL_FRAME))).is_empty(), "never the panel's picture");
            let all = vertices(&frame, None);
            let Some(Laid::Compact(c)) = frame.laid.as_ref() else { panic!() };
            assert!((c.panel.width() * frame.scale - 360.0 * size).abs() <= 2.0, "{size}: {}", c.panel.width() * frame.scale);
            assert!(c.panel.max.x * frame.scale <= 1920.0 - 24.0 * size + 1.0, "{size}: at the right, 24 points in");
            let glass = colour::SURFACE.gamma_multiply(glass_level(opacity));
            assert!(all.iter().any(|v| v.color == glass), "{size}: the glass");
            assert!(all.iter().any(|v| v.color == colour::EDGE), "{size}: the edge");
            // (A ‹ › of at least 24 points of a 1080 picture, at 85% too.)
            for r in c.rows.iter().filter_map(|r| r.right) {
                assert!(r.width() * frame.scale >= 24.0 - 1e-3 && r.height() * frame.scale >= 24.0 - 1e-3, "{size}: {r:?}");
            }
        }
    }

    /// Codex's second F10 delivery, item 6: Del, PgUp and PgDn in the hints
    /// are drawn as keys where the kit has them; the rest stays words, and
    /// without the pictures the hints are written as before.
    #[test]
    fn the_footer_draws_the_kit_s_keys_in_the_hints() {
        let hints = "↑↓ mover    PgUp/PgDn ou L1/R1 aba    Del ou □ restaurar    Delegacia";
        let items = hint_items(hints, |_| true);
        assert_eq!(items.len(), 4);
        assert_eq!(items[0], [Piece::Words("↑↓ mover".into())]);
        assert_eq!(items[1], [Piece::Key(Key::PageUp), Piece::Words("/".into()), Piece::Key(Key::PageDown), Piece::Words(" ou L1/R1 aba".into())]);
        assert_eq!(items[2], [Piece::Key(Key::Del), Piece::Words(" ou □ restaurar".into())]);
        assert_eq!(items[3], [Piece::Words("Delegacia".into())]);
        let esc = hint_items("Esc ou ○ fechar    Escada", |_| true);
        assert_eq!(esc, [vec![Piece::Key(Key::Esc), Piece::Words(" ou ○ fechar".into())], vec![Piece::Words("Escada".into())]]);
        let without = hint_items(hints, |k| k == Key::Del);
        assert_eq!(without[1], [Piece::Words("PgUp/PgDn ou L1/R1 aba".into())]);
        assert!(hint_items("", |_| true).is_empty());
        // In lines: the next item goes down when it does not fit; a long one alone.
        assert_eq!(flow(&[40.0, 40.0, 40.0], 10.0, 100.0), [(0, 0.0), (0, 50.0), (1, 0.0)]);
        assert_eq!(flow(&[150.0, 20.0], 10.0, 100.0), [(0, 0.0), (1, 0.0)]);
        assert!(flow(&[], 10.0, 100.0).is_empty());
        let Some(mut look) = bare_look() else { return };
        let mut screen = super::super::tests::screen(3, 1);
        screen.hints = hints.into();
        let drawn = |look: &mut Look| {
            let frame = look.frame(&Shown::Menu(screen.clone()), (1920, 1080), 0.0);
            [Key::Del, Key::PageUp, Key::PageDown].map(|k| !vertices(&frame, Some(tex(key(k)))).is_empty())
        };
        assert_eq!(drawn(&mut look), [false; 3], "no picture, no key");
        for k in [Key::Del, Key::PageUp, Key::PageDown] {
            look.has[key(k)] = Some((128, 64));
        }
        assert_eq!(drawn(&mut look), [true; 3]);
        // An item wider than the footer is not let run past the panel: the
        // hints are written as before, which wrap.
        let has = look.has;
        let _ = look.ctx.run_pass(egui::RawInput::default(), |ctx| {
            let p = ctx.layer_painter(egui::LayerId::background());
            assert!(footer(&p, hints, 1000.0, 13.0, &has).is_some());
            assert!(footer(&p, hints, 40.0, 13.0, &has).is_none(), "an item wider than the footer");
        });
    }

    /// B4/A5: the hints in pieces: the pad's buttons as the kit's pictures
    /// (their names written where there is none), the kit's keys whole, a
    /// letter on the cap, other keys in a cap the engine draws.
    #[test]
    fn the_hints_in_pieces_draw_buttons_and_keys() {
        assert_eq!((button_words(Pic::PadLb), button_words(Pic::PsCruz)), ("LB".to_owned(), "\u{2715}".to_owned()));
        let Some(mut look) = bare_look() else { return };
        let mut screen = super::super::tests::screen(3, 1);
        screen.hint_parts = vec![
            HintPart::Button(Pic::PadA),
            HintPart::Text(" ligar  ".into()),
            HintPart::Key("Enter".into()),
            HintPart::Key("Esc".into()),
            HintPart::Key("Q".into()),
        ];
        let frame = look.frame(&Shown::Menu(screen.clone()), (1920, 1080), 0.0);
        let l = laid_menu(&frame);
        assert_eq!(l.hints.len(), 5);
        assert!(l.hints.iter().all(|(_, f)| f.is_none()), "no picture: all written");
        assert!(l.texts.iter().any(|(_, t)| t == "A") && l.texts.iter().any(|(_, t)| t == "Enter") && l.texts.iter().any(|(_, t)| t == "Esc"));
        look.entries[pic_entry(Pic::PadA)] = true;
        look.has[ATLAS_32] = Some(atlas_size(32));
        look.has[key(Key::Esc)] = Some((128, 64));
        look.has[key(Key::Cap)] = Some((64, 64));
        let frame = look.frame(&Shown::Menu(screen), (1920, 1080), 1.0);
        let l = laid_menu(&frame);
        let names: Vec<_> = l.hints.iter().map(|(_, f)| f.map(|f| f.name)).collect();
        assert_eq!(names, [Some("pad-a"), None, None, Some("teclas/tecla-esc-evenodd.png"), Some("teclas/tecla-tampa.png")]);
        assert_eq!(l.hints[0].1.unwrap().atlas, 32);
        // (The kit's key twice as wide as high; the button square.)
        let (button, esc) = (l.hints[0].0, l.hints[3].0);
        assert!((button.width() - button.height()).abs() < 1e-3 && (esc.width() - 2.0 * esc.height()).abs() < 1e-3);
    }

    /// Codex's second F10 delivery, item 6: a letter on the kit's cap has
    /// its middle at (32, 31) of the cap's 64 and is at most 38 of them
    /// wide, and the cap is its frame: none drawn around it too.
    #[test]
    fn a_letter_sits_on_the_cap_and_the_cap_is_not_doubled() {
        assert_eq!(letter_spot(Rect::from_min_size(Pos2::ZERO, vec2(64.0, 64.0))), (pos2(32.0, 31.0), 38.0));
        let (middle, most) = letter_spot(Rect::from_min_size(pos2(100.0, 10.0), vec2(20.0, 20.0)));
        assert!((middle - pos2(110.0, 19.6875)).length() < 1e-4 && (most - 11.875).abs() < 1e-4);
        let Some(look) = bare_look() else { return };
        let to = Rect::from_min_size(pos2(100.0, 100.0), vec2(64.0, 64.0));
        for with_cap in [true, false] {
            let mut has = look.has;
            has[key(Key::Cap)] = with_cap.then_some((64, 64));
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0))), ..Default::default() };
            let mut output = look.ctx.run_pass(input, |ctx| {
                letter_cap(&ctx.layer_painter(egui::LayerId::background()), &has, "W", to, colour::TEXT);
            });
            // (A fresh look's first pass brings the type's atlas: not drawn here.)
            output.textures_delta.clear();
            let (mut frames, mut caps, mut letter) = (0, 0, None);
            for shape in output.shapes.iter().map(|c| &c.shape) {
                match shape {
                    egui::Shape::Rect(r) if r.stroke.width > 0.0 => frames += 1,
                    // (`Painter::image` gives a textured mesh, not a rect.)
                    egui::Shape::Mesh(m) if m.texture_id == tex(key(Key::Cap)) => caps += 1,
                    egui::Shape::Text(t) => letter = Some(t.visual_bounding_rect()),
                    _ => {}
                }
            }
            assert_eq!((frames, caps), if with_cap { (0, 1) } else { (1, 0) }, "with the cap: {with_cap}");
            let letter = letter.expect("the letter");
            assert!((letter.center() - pos2(132.0, 131.0)).length() < 1.0 && letter.width() <= 38.0 + 0.5, "{letter:?}");
        }
    }

    /// B09 `fonte_cjk_entra_para_zh`: Chinese takes the system's Chinese
    /// type, last in the family (simplified or traditional by the tag);
    /// any other language, none. The look follows a change of language.
    #[test]
    fn fonte_cjk_entra_para_zh() {
        assert_eq!((cjk_for("zh-CN"), cjk_for("zh"), cjk_for("zh_Hans_CN")), (Some(0), Some(0), Some(0)));
        assert_eq!((cjk_for("zh-TW"), cjk_for("zh-HK"), cjk_for("zh-Hant")), (Some(1), Some(1), Some(1)));
        assert_eq!((cjk_for("pt-BR"), cjk_for("en"), cjk_for("zu"), cjk_for("")), (None, None, None, None));
        let mut base = FontDefinitions::empty();
        base.families.insert(FontFamily::Proportional, vec!["menu-0".into()]);
        assert_eq!(with_cjk(base.clone(), None).families[&FontFamily::Proportional], vec!["menu-0".to_owned()]);
        let Some(bytes) = cjk_type(0) else {
            eprintln!("no Chinese type on this machine (msyh/msjh): only the choice is tried");
            return;
        };
        assert!(bytes.len() > 1 << 20);
        let with = with_cjk(base, Some(0));
        assert_eq!(with.families[&FontFamily::Proportional].last().map(String::as_str), Some("menu-cjk"));
        assert_eq!(with.families[&FontFamily::Monospace].last().map(String::as_str), Some("menu-cjk"));
        assert_eq!(with.font_data["menu-cjk"].index, 0);
        let Some(mut look) = bare_look() else { return };
        look.follow_language("zh-TW");
        assert_eq!(look.cjk, Some(1));
        // A Chinese label is laid out with the type's letters (not the boxes of a missing glyph).
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0))), ..Default::default() };
        let mut has_glyphs = false;
        let mut output = look.ctx.run_pass(input, |ctx| {
            let g = ctx.fonts_mut(|f| f.layout_no_wrap("画面".into(), text(17.0), colour::TEXT));
            has_glyphs = ctx.fonts_mut(|f| f.has_glyphs(&text(17.0), "画面"));
            assert!(g.size().x > 0.0);
        });
        output.textures_delta.clear();
        assert!(has_glyphs, "the Chinese type has the letters");
        look.follow_language("pt-BR");
        assert_eq!(look.cjk, None);
    }

    /// B36 `sem_setas_duplas`: the value is drawn without the arrows a
    /// sender wrote, once; "being chosen" is yellow only on the chosen line.
    #[test]
    fn sem_setas_duplas() {
        assert_eq!(bare("\u{2039}  \u{2039} banshee \u{203a}  \u{203a}"), "banshee");
        assert_eq!(bare("\u{ab} 2x \u{bb}"), "2x");
        assert_eq!(bare("banshee"), "banshee");
        assert_eq!(value_tone(true, true), colour::WARNING);
        assert_eq!(value_tone(false, true), colour::TEXT_2, "a Pick away from the focus is not yellow");
        assert_eq!(value_tone(true, false), colour::AMBER);
        let Some(mut look) = bare_look() else { return };
        let mut screen = super::super::tests::screen(4, 1);
        screen.lines[1].value = "\u{2039}  \u{2039} banshee \u{203a}  \u{203a}".into();
        let frame = look.frame(&Shown::Menu(screen), (1920, 1080), 0.0);
        let texts = &laid_menu(&frame).texts;
        assert_eq!(texts.iter().filter(|(_, t)| t == "banshee").count(), 1, "{texts:?}");
    }

    /// M-F9 `rolagem_mantem_margem`: two lines of context around the
    /// chosen one; the list rolls by one at its edges, never by jumps (back
    /// up from the bottom too), and never past its end.
    #[test]
    fn rolagem_mantem_margem() {
        let rows = [40.0; 10];
        // Room for five.
        assert_eq!(rolled(&rows, 0.0, 0, 200.0, 2, 0), 0);
        assert_eq!(rolled(&rows, 0.0, 2, 200.0, 2, 0), 0);
        assert_eq!(rolled(&rows, 0.0, 3, 200.0, 2, 0), 1, "two below the chosen one");
        assert_eq!(rolled(&rows, 0.0, 4, 200.0, 2, 1), 2);
        assert_eq!(rolled(&rows, 0.0, 9, 200.0, 2, 2), 5, "never past the end");
        assert_eq!(rolled(&rows, 0.0, 7, 200.0, 2, 5), 5, "back up: it stays");
        assert_eq!(rolled(&rows, 0.0, 6, 200.0, 2, 5), 4, "one at a time");
        assert_eq!(rolled(&rows, 0.0, 2, 200.0, 2, 4), 0);
        // Too little room for the margin: a smaller one, the chosen row always in.
        assert_eq!(rolled(&rows, 0.0, 5, 100.0, 2, 0), 4);
        assert_eq!(rolled(&rows, 0.0, 5, 30.0, 2, 0), 5);
        // All of it fits: the top; no row: the top.
        assert_eq!(rolled(&rows, 6.0, 8, 1000.0, 2, 3), 0);
        assert_eq!(rolled(&[], 6.0, 0, 50.0, 2, 3), 0);
        // In the menu: each tab keeps where its list was left.
        let Some(mut look) = bare_look() else { return };
        let mut screen = super::super::tests::screen(40, 30);
        let frame = look.frame(&Shown::Menu(screen.clone()), (1920, 1080), 0.0);
        let shown: Vec<usize> = laid_menu(&frame).rows.iter().map(|r| r.at).collect();
        assert!(shown.contains(&28) && shown.contains(&32), "{shown:?}");
        screen.at = 29;
        let frame = look.frame(&Shown::Menu(screen.clone()), (1920, 1080), 1.0);
        let again: Vec<usize> = laid_menu(&frame).rows.iter().map(|r| r.at).collect();
        assert_eq!(again.first(), shown.first(), "a line up within the margin: the list stays");
    }

    /// B40 `coluna_de_abas_rola_ate_a_escolhida`: in a small window the
    /// column of tabs rolls so that the chosen one shows, and answers the
    /// pointer by its own number.
    #[test]
    fn coluna_de_abas_rola_ate_a_escolhida() {
        assert_eq!(tabs_from(12, 30.0, 24.0, 0, 200.0, 0), 0);
        assert_eq!(tabs_from(12, 30.0, 24.0, 11, 200.0, 0), 6);
        assert_eq!(tabs_from(12, 50.0, 44.0, 11, 640.0, 0), 0, "all fit");
        let Some(mut look) = bare_look() else { return };
        let mut screen = super::super::tests::screen(6, 1);
        screen.tab = 11;
        let frame = look.frame(&Shown::Menu(screen), (1280, 500), 0.0);
        let l = laid_menu(&frame);
        let chosen = &l.tabs[11];
        assert!(chosen.row.is_positive() && l.panel.contains_rect(chosen.row), "{:?} in {:?}", chosen.row, l.panel);
        assert_eq!(l.hit(chosen.row.center()), Some(Hit::Tab(11)));
        assert!(!l.tabs[0].row.is_positive(), "the first rolled out");
        assert!(l.tabs.iter().filter(|t| t.row.is_positive()).all(|t| t.row.max.y <= l.panel.max.y));
    }

    /// B37 `aviso_e_janelinha_juntos` (the drawing): the notice comes with
    /// the small window, at the size it has alone whatever the small window's
    /// size, and at rest it covers none of it, at either side of the screen
    /// and at each of its places; the small window stays as it was.
    #[test]
    fn aviso_e_janelinha_juntos() {
        let Some(mut look) = bare_look() else { return };
        let toast = super::super::tests::toast_of("Primeira partida");
        let mut time = 0.0;
        let mut sizes = Vec::new();
        let mut moved = 0;
        for (right, place, own) in [(true, Place::Side, 1.0), (true, Place::Top, 1.5), (true, Place::Middle, 0.85), (false, Place::Side, 1.0)] {
            let small = Compact { scale: own, place, ..super::super::tests::compact(right) };
            let mut draw = |over: Option<&Toast>| {
                time += 1.0;
                look.frame_over(&Shown::Compact(small.clone()), over, (1920, 1080), time)
            };
            let alone = draw(None);
            let with = draw(Some(&toast));
            assert!(alone.notice.is_none() && matches!(with.laid, Some(Laid::Compact(_))) && with.laid == alone.laid, "the small window as it was");
            let n = with.notice.as_ref().unwrap();
            let window = n.card.window.unwrap();
            let rest = n.card.rest(None, None);
            let in_the_way = window.expand(15.0).intersects(n.card.rect);
            assert_eq!(rest != n.card.rect.min, in_the_way, "{place:?}: moved only where it would cover {window:?}");
            assert!(right || !in_the_way, "at the other side it never is");
            moved += u32::from(in_the_way);
            let drawn = notice_bounds(&with);
            let drawn = pixels(drawn, with.scale).translate(rest - n.card.rect.min);
            assert!(!drawn.intersects(window) && drawn.max.x < 1920.0 && drawn.max.y < 1080.0, "{place:?}: {drawn:?} over {window:?}");
            sizes.push(drawn.size());
        }
        assert!(moved >= 2, "{moved}");
        assert!(sizes.iter().all(|s| (*s - sizes[0]).length() < 3.0), "{sizes:?}");
    }

    /// B42 `rotulo_da_janelinha_numa_linha_so`: a long name and a long value
    /// each stay on one line, cut with "…", the value in 45% of the line.
    #[test]
    fn rotulo_da_janelinha_numa_linha_so() {
        let Some(mut look) = bare_look() else { return };
        let mut small = super::super::tests::compact(true);
        small.lines[2].label = "Gerar pessoa com um nome muito comprido que não cabe de jeito nenhum".into();
        small.lines[3].value = "um valor comprido demais para a janelinha".into();
        small.at = 2;
        let frame = look.frame(&Shown::Compact(small), (1920, 1080), 0.0);
        let Some(Laid::Compact(c)) = frame.laid.as_ref() else { panic!("the small window's layout") };
        for at in [2, 3] {
            let row = c.rows.iter().find(|r| r.at == at).unwrap();
            assert!(row.label.height() <= row.row.height() + 0.5, "{at}: one line ({:?} in {:?})", row.label, row.row);
            assert!(row.label.max.x <= row.value.map_or(row.row.max.x, |v| v.min.x), "{at}: no overlap");
            if let Some(v) = row.value {
                assert!(v.width() <= row.row.width() * VALUE_SHARE + 0.5, "{at}: {v:?}");
            }
        }
    }

    /// 23/12: the column beside the list has the chosen line's words, whole,
    /// over nothing else and inside the panel, with a picture and without
    /// one, for the longest there are; every line keeps its height. Without
    /// room for it the words are under the chosen line, as before.
    #[test]
    fn the_column_has_the_chosen_lines_words() {
        let Some(mut look) = bare_look() else { return };
        let photo = super::super::fotos::Photo {
            set: "none-such".into(),
            levels: ["Baixo", "Médio", "Alto"].map(|l| (l.to_lowercase(), l.to_owned())).to_vec(),
            at: 2,
            known: true,
            note: "Imagem criada para explicar, com a diferença exagerada. Não é foto do jogo.".into(),
        };
        let words = |n: usize| "palavra ".repeat(n / 8).trim_end().to_owned();
        for (photo, long) in [(Some(photo), 300), (None, 546)] {
            for (size, scale) in [((1280, 720), 1.0), ((1280, 800), 1.0), ((1920, 1080), 1.0), ((3840, 2160), 1.0), ((1280, 720), 1.5)] {
                let mut screen = super::super::tests::screen(20, 3);
                screen.side = Some(super::super::fotos::Side { icon: Icon::Image, photo: photo.clone() });
                (screen.lines[3].about, screen.lines[3].status, screen.lines[3].seal) = (words(long), words(88), words(96));
                screen.note = Some((words(120), Tone::Later));
                screen.ui_scale = scale;
                let frame = look.frame(&Shown::Menu(screen.clone()), size, 0.0);
                let l = laid_menu(&frame);
                let chosen = l.rows.iter().find(|r| r.at == 3).unwrap();
                let about = &l.texts.iter().find(|(_, t)| *t == screen.lines[3].about).unwrap().0;
                if scale > 1.0 {
                    assert!(chosen.row.contains_rect(*about), "no room for the column: as before");
                    continue;
                }
                let edge = l.scroll.is_some().then_some(SCROLL_AREA).unwrap_or(0.0) + chosen.row.max.x;
                assert!(l.rows.iter().all(|r| r.row.height() <= 40.5) && about.min.x > edge, "{size:?}: {about:?} past {edge}");
                let foot = l.hints.iter().map(|h| h.0.min.y).fold(f32::MAX, f32::min);
                for text in [&screen.lines[3].about, &screen.lines[3].status, &screen.lines[3].seal] {
                    let r = l.texts.iter().find(|(_, t)| t == text).unwrap().0;
                    assert!(l.panel.contains_rect(r) && r.max.y < foot, "{size:?}: {r:?} in {:?} over {foot}", l.panel);
                }
            }
        }
    }

    /// C5 `hit_devolve_aba_linha_seta`: a tab, a line and its two arrows,
    /// each by its number.
    #[test]
    fn hit_devolve_aba_linha_seta() {
        let Some(mut look) = bare_look() else { return };
        let frame = look.frame(&Shown::Menu(super::super::tests::screen(8, 2)), (2560, 1440), 0.0);
        let l = laid_menu(&frame);
        assert_eq!(l.hit(l.tabs[5].row.center()), Some(Hit::Tab(5)));
        let line = l.rows.iter().find(|r| r.at == 4).unwrap();
        assert_eq!(l.hit(line.row.center()), Some(Hit::Row(4)));
        let chosen = l.rows.iter().find(|r| r.at == 2).unwrap();
        assert_eq!(l.hit(chosen.left.unwrap().center()), Some(Hit::StepLeft(2)));
        assert_eq!(l.hit(chosen.right.unwrap().center()), Some(Hit::StepRight(2)));
        assert_eq!(l.hit(pos2(1.0, 1.0)), None, "the veil is nothing");
    }

    /// FAVELA (20/12, the owner's order): the steps under a value: full up to
    /// its own, in order, in the line and between its arrows; they follow the
    /// value and nothing else moves: the lines shown and their places are
    /// those without them, at every size.
    #[test]
    fn the_steps_follow_the_value_and_no_line_grows() {
        use super::super::Ladder;
        let Some(mut look) = bare_look() else { return };
        let with = |ladder: Option<Ladder>, value: &str| {
            let mut s = super::super::tests::screen(40, 5);
            for line in &mut s.lines {
                (line.ladder, line.value) = (ladder, value.to_owned());
            }
            Shown::Menu(s)
        };
        for size in [(1280, 720), (1920, 1080), (3840, 2160)] {
            let none = laid_menu(&look.frame(&with(None, "medium"), size, 0.0)).clone();
            let mut arrows = Vec::new();
            for steps in [3usize, 4, 12, 31] {
                for at in [0, 1, steps - 1] {
                    let l = laid_menu(&look.frame(&with(Some(Ladder { steps, at: Some(at), outlined: false }), if at == 0 { "low" } else { "medium" }), size, 0.0)).clone();
                    assert!(l.rows.iter().map(|r| r.row).eq(none.rows.iter().map(|r| r.row)), "{size:?}: a line moved");
                    for r in &l.rows {
                        let d = r.ladder.as_ref().unwrap();
                        assert_eq!(d.steps.len(), if steps > LADDER_MOST { 1 } else { steps });
                        assert!(d.steps.iter().chain(&d.full).all(|s| r.row.contains_rect(*s) && s.width() * l.scale >= 2.0 && s.min.y >= r.row.center().y.min(r.row.min.y + 20.0)));
                        assert!(d.steps.windows(2).all(|w| (w[1].min.x - w[0].max.x) * l.scale >= 0.99), "{size:?}: steps touch");
                        if steps <= LADDER_MOST {
                            assert_eq!(d.full, d.steps[..=at], "full up to the value's own");
                        } else {
                            let part = d.full[0].width() / d.steps[0].width();
                            assert!((part - (at + 1) as f32 / steps as f32).abs() < 0.02, "{part}");
                        }
                        assert!(d.own.is_none());
                    }
                    let chosen = l.rows.iter().find(|r| r.at == 5).unwrap();
                    arrows.push((chosen.left.unwrap(), chosen.right.unwrap()));
                }
            }
            assert!(arrows.windows(2).all(|w| w[0] == w[1]), "{size:?}: the arrows move with the words");
            // The game's own: only its step, in outline; not known: none.
            let l = laid_menu(&look.frame(&with(Some(Ladder { steps: 4, at: Some(2), outlined: true }), "default"), size, 0.0)).clone();
            assert!(l.rows.iter().filter_map(|r| r.ladder.as_ref()).all(|d| d.full.is_empty() && d.own == Some(d.steps[2])));
            let l = laid_menu(&look.frame(&with(Some(Ladder { steps: 31, at: Some(30), outlined: true }), "default"), size, 0.0)).clone();
            let d = l.rows[0].ladder.clone().unwrap();
            assert!((d.own.unwrap().max.x - d.steps[0].max.x).abs() < 0.01 && d.full.is_empty());
            let l = laid_menu(&look.frame(&with(Some(Ladder { steps: 4, at: None, outlined: true }), "default"), size, 0.0)).clone();
            assert!(l.rows.iter().filter_map(|r| r.ladder.as_ref()).all(|d| d.full.is_empty() && d.own.is_none()));
            println!("{size:?}: {} lines shown, with the steps and without", none.rows.len());
        }
    }

    /// C5 `compact_hit_linha_busca_fora`: a line, the search, and outside.
    #[test]
    fn compact_hit_linha_busca_fora() {
        let Some(mut look) = bare_look() else { return };
        let frame = look.frame(&Shown::Compact(super::super::tests::compact(true)), (1920, 1080), 0.0);
        let Some(Laid::Compact(c)) = frame.laid.as_ref() else { panic!("the small window's layout") };
        let line = c.rows.iter().find(|r| r.at == 5).unwrap();
        assert_eq!(c.hit(line.label.center()), Some(CompactHit::Row(5)));
        assert_eq!(c.hit(c.search.center()), Some(CompactHit::Search));
        assert_eq!(c.hit(pos2(5.0, 5.0)), Some(CompactHit::Outside));
        let header = c.rows.iter().find(|r| r.header).unwrap();
        assert_ne!(c.hit(header.row.center()), Some(CompactHit::Row(header.at)), "a group's name is not a line");
    }

    /// M-F4 `lista_suspensa_8_itens`: an open list shows eight items at
    /// most, from its first, and they answer the pointer by their number.
    #[test]
    fn lista_suspensa_8_itens() {
        let Some(mut look) = bare_look() else { return };
        let mut screen = super::super::tests::screen(4, 1);
        screen.dropdown = Some(Dropdown { items: (0..20).map(|i| format!("carro {i}")).collect(), chosen: 12, first: 10, ..Default::default() });
        let frame = look.frame(&Shown::Menu(screen), (1920, 1080), 0.0);
        let drop = laid_menu(&frame).dropdown.as_ref().expect("the open list");
        let numbers: Vec<usize> = drop.items.iter().map(|(n, _)| *n).collect();
        assert_eq!(numbers, (10..18).collect::<Vec<_>>());
        assert!(drop.scroll.is_some(), "twenty do not fit: a bar");
        assert_eq!(laid_menu(&frame).hit(drop.items[3].1.center()), Some(Hit::List(13)));
        // 23/12: its last item chosen on the first line, it goes no higher than the lines.
        for size in [(1280, 720), (1280, 800), (1920, 1080), (3840, 2160)] {
            let mut screen = super::super::tests::screen(20, 0);
            screen.side = Some(super::super::fotos::Side { icon: Icon::Image, photo: None });
            screen.dropdown = Some(Dropdown { items: (0..8).map(|i| format!("carro {i}")).collect(), chosen: 7, first: 0, ..Default::default() });
            let frame = look.frame(&Shown::Menu(screen), size, 0.0);
            let l = laid_menu(&frame);
            let drop = l.dropdown.as_ref().expect("the open list");
            let (first, last) = (drop.items[0].1, drop.items[7].1);
            let foot = l.hints.iter().map(|h| h.0.min.y).fold(f32::MAX, f32::min);
            assert!(first.min.y - DROP_MENU.head >= l.rows[0].row.min.y - 1.0 && last.max.y < foot, "{size:?}: {first:?} to {last:?}");
        }
    }

    /// M-F5: the version after the logo, from the first line of `VERSAO.txt`.
    #[test]
    fn versao_no_cabecalho() {
        assert_eq!(version_line("favela-0.6.19-37").as_deref(), Some("FAVELA 0.6.19"));
        assert_eq!(version_line("\u{20}favela-0.6.20\r").as_deref(), Some("FAVELA 0.6.20"));
        assert_eq!(version_line("favela-0.6.15-bench1").as_deref(), Some("FAVELA 0.6.15"));
        assert_eq!(version_line("motor=FAVELA-37"), None);
        assert_eq!(version_line("favela-"), None);
        assert_eq!(version_line("favela-x.y"), None);
    }
}
