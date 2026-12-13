//! FAVELA (13/12): the title's cinema bars and DLSS frame generation
//! (`LARP_FG_BARS=1`, off by default), and the window's bars for Streamline
//! (port of larpcity/larp#5190, on: `LARP_SL_WINDOW_BARS=0` turns it off).
//!
//! In cutscenes the title draws its picture into the texture it presents
//! under a scissor that leaves rows at the top and bottom unwritten: the
//! black bars (larpcity/larp#719 and #2061 saw it in captures: a scissor
//! `[0 104 3840 2056]` on a 3840x2160 target). The depth and the motion
//! vectors still cover the whole frame, the scene behind the bars included,
//! and frame generation is told nothing of the bars: it warps the picture
//! across the bar's edge, a thin line that flickers there in generated
//! frames (report of 13/12: the bottom edge, Streamline and NGX alike).
//!
//! With the switch on, the draws into a texture the title presents are
//! looked at (`crate::draw`, where `crate::hudless` looks at them too): one
//! whose scissor and viewport leave symmetric bars ([`written`]) marks its
//! frame. When the same bars are seen for [`STEADY`] presents running,
//! frame generation is told where the picture is ([`crop`]): Streamline by
//! the back buffer's subrect (`kBufferTypeBackbuffer`) and the extents of
//! the depth and the motion vectors, NGX by its subrect parameters; the
//! camera's transforms are made those of that part of the frame. DLSS-G
//! then generates the picture alone and copies the rest as it is
//! (Streamline's DLSS-G guide, 5.1 "Final Color Subrect"). Bars that change
//! (sliding in or out) or go are let go of at once. No shader hash is
//! named: larpcity found the composite's permutation differs with the
//! output's resolution (#2061).

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::{D3D12_VIEWPORT, ID3D12Resource};
use windows::core::Interface;

use crate::object::This;

/// Presents running with the same bars before frame generation is told of
/// them (half a second to a second): bars sliding in change at every frame.
pub(crate) const STEADY: u32 = 30;

/// A rectangle of pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rect {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    /// All of a texture of `size`.
    pub(crate) const fn whole(size: [u32; 2]) -> Self {
        Rect { left: 0, top: 0, width: size[0], height: size[1] }
    }

    pub(crate) const fn right(&self) -> u32 {
        self.left + self.width
    }

    pub(crate) const fn bottom(&self) -> u32 {
        self.top + self.height
    }

    fn area(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

impl std::fmt::Display for Rect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{} at {},{}", self.width, self.height, self.left, self.top)
    }
}

/// `LARP_FG_BARS=1`: frame generation is told where the picture is when the
/// title draws cinema bars. Read once.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_FG_BARS");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "cinema bars: frame generation is told where the picture is when the title draws bars (LARP_FG_BARS=1)"
            );
        }
        on
    })
}

/// Whether draws are looked at for bars: the switch is on and frame
/// generation may run (larp's own or Streamline's).
#[inline]
pub(crate) fn wanted() -> bool {
    on() && (crate::dlssfg::generated_each() != 0 || crate::slfg::live())
}

/// The port of larpcity/larp#5190 (Streamline told the window's bars, the
/// picture's place in the back buffer, `crate::planes::aspect_viewport`) is
/// on unless `LARP_SL_WINDOW_BARS=0`. It does something only where the
/// window's aspect differs from the swap chain's. Read once.
pub(crate) fn window_bars_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let off = std::env::var("LARP_SL_WINDOW_BARS").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no"));
        if off {
            tracing::info!(target: "larp_gpu::host", "Streamline: the window's bars are not told to DLSS-G (LARP_SL_WINDOW_BARS=0)");
        }
        !off
    })
}

/// The first pixel whose centre is at or past `x` (a viewport's edge).
fn edge(x: f32) -> u32 {
    (x - 0.5).ceil().max(0.0) as u32
}

/// From larpcity/larp#5190 (8f2fc9392a, e3bf5308; GPL-3.0): the back
/// buffer's pixels a viewport covers (those whose centres are inside it).
pub(crate) fn picture_extent(v: &D3D12_VIEWPORT) -> Rect {
    let (left, top) = (edge(v.TopLeftX), edge(v.TopLeftY));
    Rect {
        left,
        top,
        width: edge(v.TopLeftX + v.Width).saturating_sub(left),
        height: edge(v.TopLeftY + v.Height).saturating_sub(top),
    }
}

/// What a draw into a texture of `size` writes, by its viewport and scissor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Written {
    /// All of it.
    Whole,
    /// All but symmetric bars at the top and bottom (or the sides): the
    /// picture between them.
    Bars(Rect),
    /// Some other part.
    Other,
}

fn written(size: [u32; 2], viewport: Option<&D3D12_VIEWPORT>, scissor: Option<&RECT>) -> Written {
    let [w, h] = size;
    if w == 0 || h == 0 {
        return Written::Other;
    }
    let (mut l, mut t, mut r, mut b) = (0, 0, w, h);
    if let Some(v) = viewport {
        l = l.max(edge(v.TopLeftX));
        t = t.max(edge(v.TopLeftY));
        r = r.min(edge(v.TopLeftX + v.Width));
        b = b.min(edge(v.TopLeftY + v.Height));
    }
    if let Some(s) = scissor {
        let px = |v: i32| v.max(0) as u32;
        l = l.max(px(s.left));
        t = t.max(px(s.top));
        r = r.min(px(s.right));
        b = b.min(px(s.bottom));
    }
    if r <= l || b <= t {
        return Written::Other;
    }
    if (l, t, r, b) == (0, 0, w, h) {
        return Written::Whole;
    }
    // Two bars of the same size (a pixel or two apart, a little more at
    // large sizes), neither a mere pixel nor more than a quarter.
    let bars = |before: u32, after: u32, length: u32| {
        before >= 2
            && after >= 2
            && before.abs_diff(after) <= (length / 270).max(2)
            && before <= length / 4
            && after <= length / 4
    };
    let picture = Rect { left: l, top: t, width: r - l, height: b - t };
    if (l == 0 && r == w && bars(t, h - b, h)) || (t == 0 && b == h && bars(l, w - r, w)) {
        Written::Bars(picture)
    } else {
        Written::Other
    }
}

/// The host textures the title presents (their addresses), as
/// `crate::hudless` keeps them, for this module alone.
static SHOWN: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
static SHOWN_NEXT: AtomicU32 = AtomicU32::new(0);

/// Draws into a presented texture looked at, those that left bars,
/// presents, those with bars, those with frame generation told.
static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
const DRAWS: usize = 0;
const BAR_DRAWS: usize = 1;
const PRESENTS: usize = 2;
const WITH_BARS: usize = 3;
const TOLD: usize = 4;

/// Presents after which the counts are said once (about thirty seconds).
const SUMMARY_AFTER: u64 = 1800;

/// The bars seen in a presented texture since its last present.
struct Seen {
    target: usize,
    picture: Rect,
}

/// Bars, as the picture between them in a texture of the given size.
type Picture = (Rect, [u32; 2]);

/// Bars told only once they hold still ([`STEADY`]).
#[derive(Default)]
struct Steady {
    last: Option<Picture>,
    run: u32,
    told: Option<Picture>,
}

impl Steady {
    /// The bars of one present (`None`: none); what frame generation is told
    /// now, and whether that changed.
    fn step(&mut self, now: Option<Picture>) -> (Option<Picture>, bool) {
        if now.is_some() && now == self.last {
            self.run = self.run.saturating_add(1);
        } else {
            self.run = u32::from(now.is_some());
            self.last = now;
        }
        let told = if self.run >= STEADY { now } else { None };
        let changed = told != self.told;
        self.told = told;
        (told, changed)
    }
}

struct State {
    seen: Vec<Seen>,
    steady: Steady,
    /// Changes of what is told, for the proof line's pace.
    changes: u64,
    /// Bars said by their shape so far (a few).
    shapes: Vec<Picture>,
}

static STATE: Mutex<State> = Mutex::new(State {
    seen: Vec::new(),
    steady: Steady { last: None, run: 0, told: None },
    changes: 0,
    shapes: Vec::new(),
});

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Before a draw into `target` alone (no depth), while [`wanted`]: where
/// `target` is a texture the title presents and the draw's `viewport` and
/// `scissor` leave bars, the frame being drawn has them.
pub(crate) fn note_draw(target: This, viewport: Option<&D3D12_VIEWPORT>, scissor: Option<&RECT>) {
    let Some(texture) = crate::resource::host_resource(target) else { return };
    let addr = texture.as_raw() as usize;
    if !SHOWN.iter().any(|s| s.load(Relaxed) == addr) {
        return;
    }
    COUNTS[DRAWS].fetch_add(1, Relaxed);
    // SAFETY: a live texture.
    let desc = unsafe { texture.GetDesc() };
    let Written::Bars(picture) = written([desc.Width as u32, desc.Height], viewport, scissor) else { return };
    COUNTS[BAR_DRAWS].fetch_add(1, Relaxed);
    let mut state = lock();
    match state.seen.iter_mut().find(|s| s.target == addr) {
        // The largest picture where more than one draw leaves bars.
        Some(s) => {
            if picture.area() > s.picture.area() {
                s.picture = picture;
            }
        }
        None => {
            if state.seen.len() >= 8 {
                state.seen.remove(0);
            }
            state.seen.push(Seen { target: addr, picture });
        }
    }
}

/// At every present of the title's texture `shown` (of `size` pixels):
/// the bars its draws left, and the picture frame generation is told from
/// now on ([`current`]). Nothing without the switch.
pub(crate) fn presented(shown: &ID3D12Resource, size: [u32; 2]) -> Option<Rect> {
    if !on() {
        return None;
    }
    let addr = shown.as_raw() as usize;
    if !SHOWN.iter().any(|s| s.load(Relaxed) == addr) {
        SHOWN[SHOWN_NEXT.fetch_add(1, Relaxed) as usize % SHOWN.len()].store(addr, Relaxed);
    }
    let presents = COUNTS[PRESENTS].fetch_add(1, Relaxed) + 1;
    let mut state = lock();
    let now = state
        .seen
        .iter()
        .position(|s| s.target == addr)
        .map(|i| state.seen.swap_remove(i).picture)
        .filter(|p| p.right() <= size[0] && p.bottom() <= size[1])
        .map(|p| (p, size));
    if let Some(picture) = now {
        COUNTS[WITH_BARS].fetch_add(1, Relaxed);
        if !state.shapes.contains(&picture) && state.shapes.len() < 4 {
            state.shapes.push(picture);
            let (p, [w, h]) = picture;
            tracing::info!(
                target: "larp_gpu::host",
                "cinema bars: a draw into the presented texture ({w}x{h}) leaves bars: the picture is {p} ({} rows above, {} \
                 below, {} columns left, {} right)",
                p.top,
                h - p.bottom(),
                p.left,
                w - p.right()
            );
        }
    }
    let (told, changed) = state.steady.step(now);
    if changed {
        state.changes += 1;
        let n = state.changes;
        if n <= 20 || n.is_multiple_of(100) {
            match told {
                Some((p, [w, h])) => tracing::info!(
                    target: "larp_gpu::host",
                    "cinema bars: detected in the title's frame ({w}x{h}): the picture is {p}, steady for {STEADY} presents; \
                     frame generation is told the picture (LARP_FG_BARS=1, change {n})"
                ),
                None => tracing::info!(
                    target: "larp_gpu::host",
                    "cinema bars: gone or changing; frame generation runs on the whole frame again (change {n})"
                ),
            }
        }
    }
    if told.is_some() {
        COUNTS[TOLD].fetch_add(1, Relaxed);
    }
    drop(state);
    if presents == SUMMARY_AFTER {
        tracing::info!(
            target: "larp_gpu::host",
            presents,
            draws_into_the_presented_texture = COUNTS[DRAWS].load(Relaxed),
            draws_leaving_bars = COUNTS[BAR_DRAWS].load(Relaxed),
            presents_with_bars = COUNTS[WITH_BARS].load(Relaxed),
            presents_told = COUNTS[TOLD].load(Relaxed),
            "cinema bars: counts so far (draws are looked at only while frame generation runs)"
        );
    }
    told.map(|(p, _)| p)
}

/// The picture frame generation is told at the present under way, and the
/// size of the title's texture it is in; `None` without bars told.
pub(crate) fn current() -> Option<(Rect, [u32; 2])> {
    if !on() {
        return None;
    }
    lock().steady.told
}

/// Where frame generation runs when the title's bars leave the picture
/// [`Rect`] in its texture: in the depth, in the motion vectors and in the
/// target generated from, and the picture's part of clip space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crop {
    /// The picture in the depth (render pixels).
    pub depth: Rect,
    /// The picture in the motion vectors.
    pub vectors: Rect,
    /// The picture in the colour frame generation reads (Streamline's back
    /// buffer, the title's texture for NGX).
    pub back: Rect,
    /// Clip space of the picture from the frame's: `k (clip - c w)` for x
    /// and y, these the two `k`...
    scale: [f32; 2],
    /// ...and the two `c` (the picture's centre in normalized coordinates).
    centre: [f32; 2],
}

/// The pixels of a texture of `n` that cover `lo..hi` of one of `t` (the
/// same picture at another size): every one the range touches, so nothing
/// of the range is left out. Exact (integer) arithmetic.
fn covering(lo: u32, hi: u32, t: u32, n: u32) -> Option<(u32, u32)> {
    if t == 0 || n == 0 || hi <= lo {
        return None;
    }
    let lo_n = (u64::from(lo) * u64::from(n) / u64::from(t)) as u32;
    let hi_n = ((u64::from(hi) * u64::from(n)).div_ceil(u64::from(t)) as u32).min(n);
    (hi_n > lo_n).then_some((lo_n, hi_n))
}

/// The [`Crop`] for the picture `picture` in the title's texture of `title`
/// pixels, with render (depth) and motion-vector sizes `render` and
/// `vectors`, the title's texture shown at `place` (x, y, width, height) in
/// a target of `target` pixels. The target's part is exactly the picture
/// (DLSS-G copies what is outside it as it is, so a row of the picture left
/// out would be a line not generated at the bar's edge); the depth's and
/// the motion vectors' parts are the pixels that cover it (scene behind the
/// bars at the edge, a fraction of a render pixel), and the clip space is
/// the depth's part.
pub(crate) fn crop(picture: Rect, title: [u32; 2], render: [u32; 2], vectors: [u32; 2], place: [f32; 4], target: [u32; 2]) -> Option<Crop> {
    if title[0] == 0 || title[1] == 0 {
        return None;
    }
    let (x0, x1) = covering(picture.left, picture.right(), title[0], render[0])?;
    let (y0, y1) = covering(picture.top, picture.bottom(), title[1], render[1])?;
    let (vl, vr) = covering(x0, x1, render[0], vectors[0])?;
    let (vt, vb) = covering(y0, y1, render[1], vectors[1])?;
    let f = |v: u32, n: u32| v as f32 / n as f32;
    let (fx, fy) = ([f(x0, render[0]), f(x1, render[0])], [f(y0, render[1]), f(y1, render[1])]);
    let span = |a: u32, b: u32| (a, b.saturating_sub(a));
    let in_target = |lo: u32, hi: u32, t: u32, start: f32, length: f32, n: u32| {
        let at = |v: u32| edge(start + f(v, t) * length).min(n);
        span(at(lo), at(hi))
    };
    let (bl, bw) = in_target(picture.left, picture.right(), title[0], place[0], place[2], target[0]);
    let (bt, bh) = in_target(picture.top, picture.bottom(), title[1], place[1], place[3], target[1]);
    let (vw, vh) = (vr - vl, vb - vt);
    if bw == 0 || bh == 0 {
        return None;
    }
    Some(Crop {
        depth: Rect { left: x0, top: y0, width: x1 - x0, height: y1 - y0 },
        vectors: Rect { left: vl, top: vt, width: vw, height: vh },
        back: Rect { left: bl, top: bt, width: bw, height: bh },
        scale: [1.0 / (fx[1] - fx[0]), 1.0 / (fy[1] - fy[0])],
        // Normalized x grows to the right, y to the top.
        centre: [fx[0] + fx[1] - 1.0, 1.0 - (fy[0] + fy[1])],
    })
}

/// The [`Crop`] for Streamline at a present of a back buffer of `back`
/// pixels with inputs of `render` and `vectors` pixels, and the back
/// buffer's subrect: the title's bars ([`current`]) inside the window's
/// (`crate::planes::aspect_viewport`, [`window_bars_on`]), or the window's
/// alone (no crop: the inputs are the whole picture); none without bars.
/// Third, the subrect of the colour without the interface (the title's
/// texture as it is, of the back buffer's size): the picture, where the
/// title's bars are told and the window has none (there the title's texture
/// is laid on the whole back buffer, so the two subrects are the same);
/// `None` (the whole texture, as before) otherwise.
pub(crate) fn for_streamline(back: [u32; 2], render: [u32; 2], vectors: [u32; 2]) -> (Option<Rect>, Option<Crop>, Option<Rect>) {
    let window = if window_bars_on() { crate::planes::aspect_viewport(back) } else { None };
    let place = window.map_or([0.0, 0.0, back[0] as f32, back[1] as f32], |v| [v.TopLeftX, v.TopLeftY, v.Width, v.Height]);
    if let Some((crop, title)) = current().and_then(|(picture, title)| Some((crop(picture, title, render, vectors, place, back)?, title))) {
        let hudless = (window.is_none() && title == back).then_some(crop.back);
        return (Some(crop.back), Some(crop), hudless);
    }
    (window.map(|v| picture_extent(&v)), None, None)
}

/// The [`Crop`] for NGX's frame generation, which reads the title's texture
/// of `title` pixels as it is, with inputs of `render` and `vectors` pixels.
pub(crate) fn for_ngx(title: [u32; 2], render: [u32; 2], vectors: [u32; 2]) -> Option<Crop> {
    let (picture, of) = current()?;
    if of != title {
        return None;
    }
    crop(picture, title, render, vectors, [0.0, 0.0, title[0] as f32, title[1] as f32], title)
}

/// The parts of a texture of `size` outside `picture`: the bars (at most four).
pub(crate) fn outside(picture: Rect, size: [u32; 2]) -> Vec<Rect> {
    let [w, h] = size;
    let (right, bottom) = (picture.right().min(w), picture.bottom().min(h));
    let mut parts = Vec::with_capacity(4);
    let mut part = |r: Rect| {
        if r.width > 0 && r.height > 0 {
            parts.push(r);
        }
    };
    part(Rect { left: 0, top: 0, width: w, height: picture.top.min(h) });
    part(Rect { left: 0, top: bottom, width: w, height: h - bottom });
    part(Rect { left: 0, top: picture.top, width: picture.left.min(w), height: bottom.saturating_sub(picture.top) });
    part(Rect { left: right, top: picture.top, width: w - right, height: bottom.saturating_sub(picture.top) });
    parts
}

type Matrix = [[f32; 4]; 4];

const IDENTITY: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    let mut m = [[0.0; 4]; 4];
    for (i, row) in m.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    m
}

impl Crop {
    /// Frame clip space to the picture's, for row vectors (Streamline's and
    /// NGX's layout): `x' = kx (x - cx w)`, `y' = ky (y - cy w)`.
    fn into_picture(&self) -> Matrix {
        let mut m = IDENTITY;
        for i in 0..2 {
            m[i][i] = self.scale[i];
            m[3][i] = -self.scale[i] * self.centre[i];
        }
        m
    }

    /// The picture's clip space to the frame's.
    fn out_of_picture(&self) -> Matrix {
        let mut m = IDENTITY;
        for i in 0..2 {
            m[i][i] = 1.0 / self.scale[i];
            m[3][i] = self.centre[i];
        }
        m
    }

    /// A view-to-clip transform made the picture's.
    pub(crate) fn to_clip(&self, m: &Matrix) -> Matrix {
        mul(m, &self.into_picture())
    }

    /// A clip-to-view transform made the picture's.
    pub(crate) fn from_clip(&self, m: &Matrix) -> Matrix {
        mul(&self.out_of_picture(), m)
    }

    /// A clip-to-clip transform (to or from the earlier frame) made the
    /// picture's: out of its clip space, through, back into it.
    pub(crate) fn clip_to_clip(&self, m: &Matrix) -> Matrix {
        mul(&mul(&self.out_of_picture(), m), &self.into_picture())
    }

    /// The vertical field of view of the picture, from the frame's.
    pub(crate) fn fov(&self, fov: f32) -> f32 {
        2.0 * ((fov * 0.5).tan() / self.scale[1]).atan()
    }

    /// The picture's aspect ratio (width over height), from the frame's.
    pub(crate) fn aspect(&self, aspect: f32) -> f32 {
        aspect * self.scale[1] / self.scale[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scissor(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    fn viewport(x: f32, y: f32, w: f32, h: f32) -> D3D12_VIEWPORT {
        D3D12_VIEWPORT { TopLeftX: x, TopLeftY: y, Width: w, Height: h, MinDepth: 0.0, MaxDepth: 1.0 }
    }

    #[test]
    fn the_composites_scissor_leaves_the_cinema_bars() {
        // larpcity/larp#719's captures: 4K and 720p.
        let full = viewport(0.0, 0.0, 3840.0, 2160.0);
        assert_eq!(
            written([3840, 2160], Some(&full), Some(&scissor(0, 104, 3840, 2056))),
            Written::Bars(Rect { left: 0, top: 104, width: 3840, height: 1952 })
        );
        assert_eq!(
            written([1280, 720], None, Some(&scissor(0, 24, 1280, 696))),
            Written::Bars(Rect { left: 0, top: 24, width: 1280, height: 672 })
        );
        // The viewport alone, and bars at the sides.
        assert_eq!(
            written([3840, 2160], Some(&viewport(0.0, 104.0, 3840.0, 1952.0)), None),
            Written::Bars(Rect { left: 0, top: 104, width: 3840, height: 1952 })
        );
        assert_eq!(
            written([3840, 2160], None, Some(&scissor(480, 0, 3360, 2160))),
            Written::Bars(Rect { left: 480, top: 0, width: 2880, height: 2160 })
        );
    }

    #[test]
    fn whole_draws_and_other_parts_are_no_bars() {
        let size = [3840, 2160];
        assert_eq!(written(size, None, None), Written::Whole);
        assert_eq!(written(size, Some(&viewport(0.0, 0.0, 3840.0, 2160.0)), Some(&scissor(0, 0, 8192, 8192))), Written::Whole);
        // A corner (a map), bars of different sizes, a bar of one row, half the frame.
        assert_eq!(written(size, None, Some(&scissor(100, 1700, 500, 2100))), Written::Other);
        assert_eq!(written(size, None, Some(&scissor(0, 104, 3840, 2000))), Written::Other);
        assert_eq!(written(size, None, Some(&scissor(0, 1, 3840, 2159))), Written::Other);
        assert_eq!(written(size, None, Some(&scissor(0, 600, 3840, 1560))), Written::Other);
        assert_eq!(written(size, None, Some(&scissor(0, 0, 0, 0))), Written::Other);
        assert_eq!(written([0, 0], None, None), Written::Other);
    }

    #[test]
    fn bars_are_told_only_once_they_hold_still() {
        let bars = Some((Rect { left: 0, top: 104, width: 3840, height: 1952 }, [3840, 2160]));
        let mut steady = Steady::default();
        for _ in 1..STEADY {
            assert_eq!(steady.step(bars), (None, false));
        }
        assert_eq!(steady.step(bars), (bars, true));
        assert_eq!(steady.step(bars), (bars, false));
        // Sliding: let go of at once, told again only after they hold still.
        let moved = Some((Rect { left: 0, top: 100, width: 3840, height: 1960 }, [3840, 2160]));
        assert_eq!(steady.step(moved), (None, true));
        for _ in 2..STEADY {
            assert_eq!(steady.step(moved), (None, false));
        }
        assert_eq!(steady.step(moved), (moved, true));
        // Gone.
        assert_eq!(steady.step(None), (None, true));
        assert_eq!(steady.step(None), (None, false));
    }

    #[test]
    fn a_barred_picture_is_its_part_of_the_back_buffer() {
        // From larpcity/larp#5190: 2560x1440 shown on 3440x1440, 1905.1 wide, centred.
        let w = 2560.0 * (2560.0 / 1440.0) / (3440.0 / 1440.0);
        let e = picture_extent(&viewport((2560.0 - w) / 2.0, 0.0, w, 1440.0));
        assert_eq!((e.top, e.height), (0, 1440));
        assert!(e.width == 1905 || e.width == 1906, "{e:?}");
        assert!(e.left.abs_diff(2560 - e.left - e.width) <= 1, "{e:?}");
        assert_eq!(picture_extent(&viewport(0.0, 72.0, 2560.0, 1296.0)), Rect { left: 0, top: 72, width: 2560, height: 1296 });
        assert_eq!(picture_extent(&viewport(0.0, 0.0, 2560.0, 1440.0)), Rect::whole([2560, 1440]));
    }

    fn quality_4k() -> Crop {
        let picture = Rect { left: 0, top: 104, width: 3840, height: 1952 };
        crop(picture, [3840, 2160], [2560, 1440], [2560, 1440], [0.0, 0.0, 3840.0, 2160.0], [3840, 2160]).expect("a crop")
    }

    #[test]
    fn the_crop_takes_the_render_pixels_that_cover_the_picture() {
        let c = quality_4k();
        // 104 * 1440 / 2160 = 69.3 down to 69; 2056 * 1440 / 2160 = 1370.7 up to 1371.
        assert_eq!(c.depth, Rect { left: 0, top: 69, width: 2560, height: 1302 });
        assert_eq!(c.vectors, c.depth);
        // The back buffer's part is the picture itself, every row of it:
        // DLSS-G copies what is outside as it is (no line left ungenerated
        // at the bar's edge).
        assert_eq!(c.back, Rect { left: 0, top: 104, width: 3840, height: 1952 });
        assert!((c.scale[0] - 1.0).abs() < 1e-6 && (c.scale[1] - 1440.0 / 1302.0).abs() < 1e-5, "{c:?}");
        assert!(c.centre[0].abs() < 1e-6 && c.centre[1].abs() < 1e-6, "{c:?}");
        // Half-size motion vectors: 34.5 down to 34, 685.5 up to 686.
        let half = crop(Rect { left: 0, top: 104, width: 3840, height: 1952 }, [3840, 2160], [2560, 1440], [1280, 720], [0.0, 0.0, 3840.0, 2160.0], [3840, 2160])
            .expect("a crop");
        assert_eq!(half.vectors, Rect { left: 0, top: 34, width: 1280, height: 652 });
        // The title's picture placed lower in a taller target: the target's rows.
        let window = crop(Rect { left: 0, top: 104, width: 3840, height: 1952 }, [3840, 2160], [2560, 1440], [2560, 1440], [0.0, 120.0, 3840.0, 2160.0], [3840, 2400])
            .expect("a crop");
        assert_eq!(window.back, Rect { left: 0, top: 224, width: 3840, height: 1952 });
        // As the window's bars lay it on a 16:10 monitor (`planes::aspect_viewport`:
        // the 3840x2160 picture squeezed into 3840x1944 at row 108): rows
        // 108 + 104 * 0.9 = 201.6 and 108 + 2056 * 0.9 = 1958.4, the pixels whose centres are inside.
        let squeezed = crop(Rect { left: 0, top: 104, width: 3840, height: 1952 }, [3840, 2160], [2560, 1440], [2560, 1440], [0.0, 108.0, 3840.0, 1944.0], [3840, 2160])
            .expect("a crop");
        assert_eq!(squeezed.back, Rect { left: 0, top: 202, width: 3840, height: 1756 });
        assert_eq!(squeezed.depth, c.depth);
        // Nothing left: none.
        assert!(crop(Rect { left: 0, top: 1000, width: 3840, height: 0 }, [3840, 2160], [2560, 1440], [2560, 1440], [0.0, 0.0, 3840.0, 2160.0], [3840, 2160]).is_none());
        assert!(crop(Rect { left: 0, top: 104, width: 3840, height: 1952 }, [0, 0], [2560, 1440], [2560, 1440], [0.0, 0.0, 3840.0, 2160.0], [3840, 2160]).is_none());
    }

    fn through(p: [f32; 4], m: &Matrix) -> [f32; 4] {
        std::array::from_fn(|j| (0..4).map(|k| p[k] * m[k][j]).sum())
    }

    /// A left-handed perspective, row vectors: 60 degrees high, 16:9.
    fn perspective() -> Matrix {
        let (near, far, fov, aspect) = (0.2f32, 900.0f32, 60f32.to_radians(), 16.0 / 9.0);
        let y = 1.0 / (fov * 0.5).tan();
        let x = y / aspect;
        let q = far / (far - near);
        [[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, q, 1.0], [0.0, 0.0, -q * near, 0.0]]
    }

    #[test]
    fn the_picture_edges_are_the_ends_of_its_clip_space() {
        let c = quality_4k();
        let to_clip = c.to_clip(&perspective());
        // A point at the top edge of the depth's part (normalized y 1 - 2 * 69/1440).
        let edge_y = 1.0 - 2.0 * 69.0 / 1440.0;
        let z = 10.0;
        let view_y = edge_y * z / perspective()[1][1];
        let clip = through([0.0, view_y, z, 1.0], &to_clip);
        assert!((clip[1] / clip[3] - 1.0).abs() < 1e-4, "{clip:?}");
        // Into the picture's clip space and back.
        let back = through(clip, &c.from_clip(&inverse_perspective()));
        assert!((back[1] / back[3] - view_y).abs() < 1e-3 && (back[2] / back[3] - z).abs() < 1e-2, "{back:?}");
        // The field of view and aspect of the picture.
        let fov = 60f32.to_radians();
        assert!(((c.fov(fov) * 0.5).tan() / (fov * 0.5).tan() - 1302.0 / 1440.0).abs() < 1e-4);
        assert!((c.aspect(16.0 / 9.0) - 2560.0 / 1302.0).abs() < 1e-4);
    }

    fn inverse_perspective() -> Matrix {
        let p = perspective();
        let (x, y, q, qn) = (p[0][0], p[1][1], p[2][2], p[3][2]);
        // Row vectors: (x', y', z', w') = (x X, y Y, q Z + qn, Z).
        [[1.0 / x, 0.0, 0.0, 0.0], [0.0, 1.0 / y, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / qn], [0.0, 0.0, 1.0, -q / qn]]
    }

    #[test]
    fn a_clip_to_clip_transform_holds_in_the_pictures_clip_space() {
        let c = Crop { scale: [1.25, 1.1], centre: [0.1, -0.05], ..quality_4k() };
        // The earlier frame's clip space: shifted and scaled a little.
        let mut moved = IDENTITY;
        moved[3][0] = 0.03;
        moved[3][1] = -0.02;
        moved[0][0] = 1.01;
        let frame_clip = [0.3, -0.4, 0.5, 1.0];
        let picture_clip = through(frame_clip, &c.into_picture());
        let earlier_frame = through(frame_clip, &moved);
        let got = through(picture_clip, &c.clip_to_clip(&moved));
        let want = through(earlier_frame, &c.into_picture());
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-5, "{got:?} {want:?}");
        }
        // In and out again is nothing.
        let none = mul(&c.into_picture(), &c.out_of_picture());
        for (row, id) in none.iter().zip(IDENTITY) {
            for (g, w) in row.iter().zip(id) {
                assert!((g - w).abs() < 1e-6, "{none:?}");
            }
        }
    }

    #[test]
    fn outside_the_picture_are_its_bars() {
        let size = [3840, 2160];
        // The bars the title left, exactly (rows 0..104 and 2056..2160).
        assert_eq!(
            outside(quality_4k().back, size),
            vec![Rect { left: 0, top: 0, width: 3840, height: 104 }, Rect { left: 0, top: 2056, width: 3840, height: 104 }]
        );
        assert_eq!(
            outside(Rect { left: 480, top: 0, width: 2880, height: 2160 }, size),
            vec![Rect { left: 0, top: 0, width: 480, height: 2160 }, Rect { left: 3360, top: 0, width: 480, height: 2160 }]
        );
        assert!(outside(Rect::whole(size), size).is_empty());
    }
}
