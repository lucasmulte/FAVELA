//! Pictures of the menu without a card: the frames `look` makes, rasterised
//! on the CPU as `draw` has the card draw them, over procedural scenes (moved
//! out of `render_check` on 20/12/2026, whose checks use it; `larp-hle`'s
//! tests too, by the feature `render-check`, for the menu as the player has
//! it, with its own options and words: [`fotografa`]). Never in a build.

use std::collections::HashMap;
use std::path::Path;

use egui::TextureId;
use windows::Win32::Foundation::RECT;

use super::look::{self, Art, Frame, Look};
use super::slide::{LEAN, Moved, Pose, SHEEN};
use super::{Screen, Shown};

/// The menu `screen` at `size` over a dark (or light) scene, drawn with the
/// kit in `kit`, to the PNG at `to`. What it wrote that does not fit, each
/// piece of text cut (whole here, with "…" after it), for a test to say. `None` with no type to
/// write with.
pub fn fotografa(screen: &Screen, size: (u32, u32), light: bool, kit: &Path, to: &Path) -> Option<Vec<String>> {
    let art = Art::read(Some(kit));
    let mut painter = Pintor::new(&art)?;
    let (frame, canvas) = painter.quadro(&Shown::Menu(screen.clone()), size, if light { Cena::Clara } else { Cena::Escura });
    canvas.save(to);
    let texts = match frame.laid {
        Some(super::layout::Laid::Menu(l)) => l.texts,
        _ => Vec::new(),
    };
    Some(texts.into_iter().filter(|(_, t)| t.ends_with('\u{2026}')).map(|(_, t)| t).collect())
}

/// A picture being drawn on: opaque, RGB.
#[derive(Clone)]
pub(super) struct Canvas {
    pub(super) w: u32,
    pub(super) h: u32,
    pub(super) px: Vec<[u8; 3]>,
}

impl Canvas {
    pub(super) fn at(&self, x: i64, y: i64) -> [u8; 3] {
        let x = x.clamp(0, i64::from(self.w) - 1) as u32;
        let y = y.clamp(0, i64::from(self.h) - 1) as u32;
        self.px[(y * self.w + x) as usize]
    }

    pub(super) fn save(&self, path: &Path) {
        let file = std::fs::File::create(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), self.w, self.h);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = self.px.iter().flatten().copied().collect();
        encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
    }

    /// The part `r` (pixels) made `k` times larger, pixel by pixel.
    pub(super) fn zoom(&self, r: (i64, i64, i64, i64), k: u32) -> Canvas {
        let (x0, y0) = (r.0.max(0), r.1.max(0));
        let (x1, y1) = (r.2.min(i64::from(self.w)).max(x0 + 1), r.3.min(i64::from(self.h)).max(y0 + 1));
        let (w, h) = ((x1 - x0) as u32 * k, (y1 - y0) as u32 * k);
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                px.push(self.at(x0 + i64::from(x / k), y0 + i64::from(y / k)));
            }
        }
        Canvas { w, h, px }
    }
}

/// The scenes under the menu: a light sky with white clouds, a dark
/// street (as `overlay::tests::preview_pictures`), black and white.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cena {
    Clara,
    Escura,
    Preta,
    Branca,
}

impl Cena {
    pub(super) fn name(self) -> &'static str {
        match self {
            Cena::Clara => "clara",
            Cena::Escura => "escura",
            Cena::Preta => "preta",
            Cena::Branca => "branca",
        }
    }
}

/// A picture of the owner's (`LARP_F10_CENA_CLARA`, `LARP_F10_CENA_ESCURA`:
/// a PNG outside the repository) made `w` by `h`, nearest pixel.
fn owners_scene(var: &str, w: u32, h: u32) -> Option<Canvas> {
    let path = std::env::var_os(var)?;
    let p = look::png(look::file(Path::new(&path))?)?;
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = (x * p.size.0 / w, y * p.size.1 / h);
            let at = ((sy * p.size.0 + sx) * 4) as usize;
            px.push([p.rgba[at], p.rgba[at + 1], p.rgba[at + 2]]);
        }
    }
    Some(Canvas { w, h, px })
}

/// The scene `c`, `w` by `h`: drawn in points of a 1080 picture, so that
/// 4K is the same scene twice as fine.
pub(super) fn cena(c: Cena, w: u32, h: u32) -> Canvas {
    let owners = match c {
        Cena::Clara => owners_scene("LARP_F10_CENA_CLARA", w, h),
        Cena::Escura => owners_scene("LARP_F10_CENA_ESCURA", w, h),
        _ => None,
    };
    if let Some(canvas) = owners {
        return canvas;
    }
    let k = 1080.0 / h as f32;
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (x, y) = ((x as f32 * k) as u32, (y as f32 * k) as u32);
            px.push(match c {
                Cena::Clara if (x / 37 + y / 23) % 5 == 0 => [250, 251, 252],
                Cena::Clara => [(170 + y % 60) as u8, (200 + y % 40) as u8, 235],
                Cena::Escura => [(14 + (x + y) % 18) as u8, (16 + x % 14) as u8, 22],
                Cena::Preta => [0, 0, 0],
                Cena::Branca => [255, 255, 255],
            });
        }
    }
    Canvas { w, h, px }
}

/// A texture as the card has it: RGBA, the alpha multiplied in.
#[derive(Clone)]
pub(super) struct Tex {
    pub(super) w: u32,
    pub(super) h: u32,
    pub(super) rgba: Vec<u8>,
}

/// The textures of a frame, as `Renderer::prepare` keeps them.
#[derive(Clone)]
pub(super) struct Texturas(pub(super) HashMap<TextureId, Tex>);

impl Texturas {
    /// The kit's pictures, each in its place.
    pub(super) fn de_arte(art: &Art) -> Texturas {
        let mut all = HashMap::new();
        for (at, p) in art.pictures.iter().enumerate() {
            if let Some(p) = p {
                all.insert(TextureId::User(at as u64), Tex { w: p.size.0, h: p.size.1, rgba: p.rgba.clone() });
            }
        }
        Texturas(all)
    }

    /// egui's changes of a frame: a texture whole (`pos` none: in place of
    /// one of another size), or a part of one; then those let go.
    pub(super) fn aplica(&mut self, f: &Frame) {
        for (id, deltas) in &f.set {
            for delta in deltas {
                let egui::ImageData::Color(image) = &delta.image;
                let (w, h) = (image.size[0] as u32, image.size[1] as u32);
                let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                match delta.pos {
                    None => {
                        self.0.insert(*id, Tex { w, h, rgba });
                    }
                    Some([x, y]) => {
                        let Some(t) = self.0.get_mut(id) else { continue };
                        for row in 0..h {
                            let from = (row * w * 4) as usize;
                            let to = (((y as u32 + row) * t.w + x as u32) * 4) as usize;
                            t.rgba[to..to + (w * 4) as usize].copy_from_slice(&rgba[from..from + (w * 4) as usize]);
                        }
                    }
                }
            }
        }
        for id in &f.free {
            self.0.remove(id);
        }
    }

    /// The same with the atlases' pictures `as_white` (their alpha, in
    /// white) or clear (none drawn).
    pub(super) fn atlases(&self, as_white: bool) -> Texturas {
        let mut out = self.clone();
        for place in [look::ATLAS_32, look::ATLAS_64] {
            if let Some(t) = out.0.get_mut(&TextureId::User(place as u64)) {
                for p in t.rgba.chunks_exact_mut(4) {
                    let a = if as_white { p[3] } else { 0 };
                    p.copy_from_slice(&[a, a, a, a]);
                }
            }
        }
        out
    }
}

fn edge(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

/// A pixel on an edge from `a` to `b` belongs to one side only (the
/// top-left rule's role: two triangles that share it never draw it twice).
fn inside(w: f64, a: (f64, f64), b: (f64, f64)) -> bool {
    w > 0.0 || (w == 0.0 && (b.1 > a.1 || (b.1 == a.1 && b.0 < a.0)))
}

/// Texture `t` at `u`, `v` (0 to 1), bilinear, clamped at its edges.
pub(super) fn sample(t: &Tex, u: f32, v: f32) -> [f32; 4] {
    let (x, y) = (u * t.w as f32 - 0.5, v * t.h as f32 - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let texel = |xi: i64, yi: i64| -> [f32; 4] {
        let xi = xi.clamp(0, i64::from(t.w) - 1) as u32;
        let yi = yi.clamp(0, i64::from(t.h) - 1) as u32;
        let at = ((yi * t.w + xi) * 4) as usize;
        std::array::from_fn(|k| f32::from(t.rgba[at + k]))
    };
    let (x0, y0) = (x0 as i64, y0 as i64);
    let (a, b, c, d) = (texel(x0, y0), texel(x0 + 1, y0), texel(x0, y0 + 1), texel(x0 + 1, y0 + 1));
    std::array::from_fn(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy)
}

/// One of egui's triangles at `scale` pixels a point, cut by `clip`.
fn triangle(c: &mut Canvas, v: [&egui::epaint::Vertex; 3], scale: f32, t: &Tex, clip: RECT, moved: Moved) {
    let mut p = v.map(|v| (f64::from(v.pos.x * scale + moved.by.x), f64::from(v.pos.y * scale + moved.by.y)));
    let mut v = v;
    let mut area = edge(p[0], p[1], p[2]);
    if area == 0.0 || !area.is_finite() {
        return;
    }
    if area < 0.0 {
        p.swap(1, 2);
        v.swap(1, 2);
        area = -area;
    }
    let low = |k: fn(&(f64, f64)) -> f64| p.iter().map(k).fold(f64::MAX, f64::min);
    let high = |k: fn(&(f64, f64)) -> f64| p.iter().map(k).fold(f64::MIN, f64::max);
    let x0 = (low(|q| q.0).floor() as i64).max(i64::from(clip.left));
    let x1 = (high(|q| q.0).ceil() as i64).min(i64::from(clip.right));
    let y0 = (low(|q| q.1).floor() as i64).max(i64::from(clip.top));
    let y1 = (high(|q| q.1).ceil() as i64).min(i64::from(clip.bottom));
    let colours = v.map(|v| v.color.to_array().map(f32::from));
    for y in y0..y1 {
        let py = y as f64 + 0.5;
        for x in x0..x1 {
            let q = (x as f64 + 0.5, py);
            let (w0, w1, w2) = (edge(p[1], p[2], q), edge(p[2], p[0], q), edge(p[0], p[1], q));
            if !(inside(w0, p[1], p[2]) && inside(w1, p[2], p[0]) && inside(w2, p[0], p[1])) {
                continue;
            }
            let l = [(w0 / area) as f32, (w1 / area) as f32, (w2 / area) as f32];
            let u = l[0] * v[0].uv.x + l[1] * v[1].uv.x + l[2] * v[2].uv.x;
            let w = l[0] * v[0].uv.y + l[1] * v[1].uv.y + l[2] * v[2].uv.y;
            let texel = sample(t, u, w);
            let mut src: [f32; 4] = std::array::from_fn(|k| (l[0] * colours[0][k] + l[1] * colours[1][k] + l[2] * colours[2][k]) * texel[k] / 255.0);
            if moved.sheen[1] > 0.0 {
                let off = (q.0 as f32 + LEAN * q.1 as f32 - moved.sheen[0]) * moved.sheen[1];
                for k in 0..3 {
                    src[k] += src[3] * (-off * off).exp() * SHEEN[k];
                }
            }
            // (Fading in its place: all four, the alpha multiplied in, as the shader.)
            let src = src.map(|v| v * moved.fade);
            let keep = 1.0 - src[3] / 255.0;
            let dst = &mut c.px[(y as u32 * c.w + x as u32) as usize];
            for k in 0..3 {
                dst[k] = (src[k] + f32::from(dst[k]) * keep).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// `f` drawn over `c` with the textures `t`, as `draw.rs` records it, its
/// notice (if it has one) in its place.
pub(super) fn rasteriza(c: &mut Canvas, f: &Frame, t: &Texturas) {
    rasteriza_em(c, f, t, Some(Pose::REST), None);
}

/// [`rasteriza`] with the notice in `pose` (none: gone), clear of F9's
/// `panel` too.
pub(super) fn rasteriza_em(c: &mut Canvas, f: &Frame, t: &Texturas, pose: Option<Pose>, panel: Option<egui::Rect>) {
    if let (Some(n), Some(pose)) = (&f.notice, pose) {
        pinta(c, &n.primitives, f.scale, t, Some(n.card.at(n.card.rest(panel, None), pose)));
    }
    pinta(c, &f.primitives, f.scale, t, None);
}

fn pinta(c: &mut Canvas, parts: &[egui::ClippedPrimitive], scale: f32, t: &Texturas, moved: Option<Moved>) {
    let whole = RECT { left: 0, top: 0, right: c.w as i32, bottom: c.h as i32 };
    for part in parts {
        let egui::epaint::Primitive::Mesh(mesh) = &part.primitive else { continue };
        let clip = if moved.is_some() { Some(whole) } else { super::draw::clip(part.clip_rect, scale, (c.w, c.h)) };
        let Some(clip) = clip else { continue };
        let Some(tex) = t.0.get(&mesh.texture_id) else { continue };
        for tri in mesh.indices.chunks_exact(3) {
            let (Some(a), Some(b), Some(d)) =
                (mesh.vertices.get(tri[0] as usize), mesh.vertices.get(tri[1] as usize), mesh.vertices.get(tri[2] as usize))
            else {
                continue;
            };
            triangle(c, [a, b, d], scale, tex, clip, moved.unwrap_or(Moved::STILL));
        }
    }
}

/// A look and its textures, drawing frame after frame; each shown twice,
/// a second apart, so that its transition is done.
pub(super) struct Pintor {
    pub(super) look: Look,
    pub(super) tex: Texturas,
    pub(super) time: f64,
}

impl Pintor {
    pub(super) fn new(art: &Art) -> Option<Pintor> {
        Some(Pintor { look: Look::new(art)?, tex: Texturas::de_arte(art), time: 0.0 })
    }

    /// `shown` on a picture `size` pixels: the frame (with its layout).
    pub(super) fn frame(&mut self, shown: &Shown, size: (u32, u32)) -> Frame {
        self.time += 10.0;
        let first = self.look.frame(shown, size, self.time);
        self.tex.aplica(&first);
        // (A comparison picture is read on a thread: it is waited for, then drawn whole.)
        for _ in 0..1000 {
            if !self.look.waiting() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            let next = self.look.frame(shown, size, self.time);
            self.tex.aplica(&next);
        }
        let second = self.look.frame(shown, size, self.time + 1.0);
        self.tex.aplica(&second);
        second
    }

    /// `shown` drawn over the scene `scene`.
    pub(super) fn quadro(&mut self, shown: &Shown, size: (u32, u32), scene: Cena) -> (Frame, Canvas) {
        let frame = self.frame(shown, size);
        let mut canvas = cena(scene, size.0, size.1);
        rasteriza(&mut canvas, &frame, &self.tex);
        (frame, canvas)
    }
}
