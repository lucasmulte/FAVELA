//! The crops of the launcher's previews (FAVELA, 13/12/2026): for each option
//! the launcher shows a square cut out of the photos of its values, zoomed in
//! where the values differ, so that one sees what the option changes (the
//! ground for the sun's shadows, a fine edge for DLSS...). The photos are
//! taken by `larp_hle::preview_capture` on the player's own PC, of the
//! player's own copy of the game, and stay there: none of this goes into a
//! package.
//!
//! The square is placed by a [`Rule`]: fixed in the middle of a part of the
//! picture ([`Region`]), or where the photos of the values differ most inside
//! that part. "Differ" is per pixel: the spread of the brightness (luma) of
//! that pixel over the values, on a map of the picture at most [`MAP_WIDTH`]
//! wide sampled (not averaged: a sharper or blurrier picture differs pixel by
//! pixel even where its mean does not). What moves by itself (people, cars,
//! leaves) is taken away: the first value is photographed twice, the second
//! time after all the others, and a pixel's spread counts only by how much it
//! is above what changed between those two photos.

use std::path::Path;

/// The brightness map is at most this wide.
pub const MAP_WIDTH: u32 = 960;
/// The map's pixels are summed in square cells this many map pixels wide.
pub const CELL: usize = 8;
/// A spread (0 to 255) this small or smaller is no difference (rounding,
/// dithering).
const QUIET: u8 = 2;
/// The mean difference per pixel in the square, above the noise, from which
/// the difference is said to be visible.
pub const VISIBLE: f32 = 1.5;

/// A part of the picture, as fractions of its width and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Region {
    /// The whole picture but its edges (where the title's own corners are).
    pub const ALL: Region = Region { x0: 0.04, y0: 0.06, x1: 0.96, y1: 0.94 };
    /// The ground in front of the player: the lower half.
    pub const GROUND: Region = Region { x0: 0.08, y0: 0.45, x1: 0.92, y1: 0.96 };
    /// The distance and the sky: the upper part.
    pub const FAR: Region = Region { x0: 0.04, y0: 0.06, x1: 0.96, y1: 0.62 };

    /// Its name, for the `.json` beside the photos.
    pub fn name(self) -> &'static str {
        match self {
            r if r == Region::ALL => "tudo",
            r if r == Region::GROUND => "chao",
            r if r == Region::FAR => "longe",
            _ => "outro",
        }
    }
}

/// How the square of an option is placed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rule {
    /// A square `side` wide (a fraction of the picture's width) in the
    /// middle of `region`.
    Fixed { region: Region, side: f32 },
    /// A square `side` wide where the values differ most inside `region`.
    MostDifferent { region: Region, side: f32 },
}

impl Rule {
    pub fn region(self) -> Region {
        match self {
            Rule::Fixed { region, .. } | Rule::MostDifferent { region, .. } => region,
        }
    }

    pub fn side(self) -> f32 {
        match self {
            Rule::Fixed { side, .. } | Rule::MostDifferent { side, .. } => side,
        }
    }

    pub fn fixed(self) -> bool {
        matches!(self, Rule::Fixed { .. })
    }
}

/// The square cut out of every photo of an option, in the photos' pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub side: u32,
    /// The mean spread per pixel (0 to 255) over the values, in the square.
    pub strength: f32,
    /// The same of the two photos of the first value (what moves by itself).
    pub noise: f32,
    /// `strength` is at least [`VISIBLE`] above `noise`.
    pub visible: bool,
}

/// A photo's brightness, sampled every `step` pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Luma {
    pub width: usize,
    pub height: usize,
    pub step: usize,
    pub pixels: Vec<u8>,
}

/// The step of the map of a picture `width` wide: the smallest that makes
/// it at most [`MAP_WIDTH`] wide.
pub fn step_for(width: u32) -> usize {
    (width.div_ceil(MAP_WIDTH)).max(1) as usize
}

/// The brightness map of `rgb` (8-bit, `width` by `height`).
pub fn luma(rgb: &[u8], width: u32, height: u32) -> Luma {
    let step = step_for(width);
    let (w, h) = (width as usize / step, height as usize / step);
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = y * step * width as usize;
        for x in 0..w {
            let at = (row + x * step) * 3;
            let p = &rgb[at..at + 3];
            pixels.push(((77 * u32::from(p[0]) + 150 * u32::from(p[1]) + 29 * u32::from(p[2])) >> 8) as u8);
        }
    }
    Luma { width: w, height: h, step, pixels }
}

/// Each map pixel's difference over `values`, the noise taken away, and the
/// noise itself: (difference, noise) per pixel.
fn spreads(values: &[Luma], repeat: Option<(&Luma, &Luma)>) -> (Vec<u8>, Vec<u8>) {
    let n = values[0].pixels.len();
    let mut diff = vec![0u8; n];
    let mut noise = vec![0u8; n];
    for i in 0..n {
        let (mut lo, mut hi) = (255u8, 0u8);
        for v in values {
            let p = v.pixels[i];
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let moved = repeat.map_or(0, |(a, b)| a.pixels[i].abs_diff(b.pixels[i]));
        let spread = hi - lo;
        noise[i] = moved;
        diff[i] = if spread <= QUIET { 0 } else { spread.saturating_sub(moved) };
    }
    (diff, noise)
}

/// The square for `values` (the maps of the photos of an option's values,
/// all of one picture `width` by `height`; `repeat`: the two photos of its
/// first value) as `rule` places it. None without values or with maps of
/// different sizes.
pub fn crop(values: &[Luma], repeat: Option<(&Luma, &Luma)>, width: u32, height: u32, rule: Rule) -> Option<Crop> {
    let first = values.first()?;
    if first.pixels.is_empty()
        || values.iter().chain(repeat.into_iter().flat_map(|(a, b)| [a, b])).any(|v| (v.width, v.height, v.step) != (first.width, first.height, first.step))
    {
        return None;
    }
    let (mw, mh, step) = (first.width, first.height, first.step);
    let (diff, noise) = spreads(values, repeat);
    let region = rule.region();
    // The square in the map's pixels, at most the picture's shorter side.
    let side_px = ((rule.side() * width as f32).round() as u32).clamp(1, width.min(height));
    let side_map = (side_px as usize / step).clamp(1, mw.min(mh));
    // The region in the map's pixels, at least the square.
    let (mut rx0, mut ry0) = ((region.x0 * mw as f32) as usize, (region.y0 * mh as f32) as usize);
    let (mut rx1, mut ry1) = (((region.x1 * mw as f32) as usize).min(mw), ((region.y1 * mh as f32) as usize).min(mh));
    widen(&mut rx0, &mut rx1, side_map, mw);
    widen(&mut ry0, &mut ry1, side_map, mh);
    let centre = ((rx0 + rx1) / 2, (ry0 + ry1) / 2);
    let (x, y) = match rule {
        Rule::Fixed { .. } => (centre.0 - side_map / 2, centre.1 - side_map / 2),
        Rule::MostDifferent { .. } => most_different(&diff, mw, mh, (rx0, ry0, rx1, ry1), side_map, centre),
    };
    let x = x.min(mw - side_map);
    let y = y.min(mh - side_map);
    let mean = |v: &[u8]| {
        let mut sum = 0u64;
        for row in y..y + side_map {
            sum += v[row * mw + x..row * mw + x + side_map].iter().map(|&p| u64::from(p)).sum::<u64>();
        }
        sum as f32 / (side_map * side_map) as f32
    };
    let (strength, noise) = (mean(&diff), mean(&noise));
    // In the picture's pixels: the square's centre kept, the square inside the picture.
    let cx = ((x + side_map / 2) * step) as u32;
    let cy = ((y + side_map / 2) * step) as u32;
    let px = cx.saturating_sub(side_px / 2).min(width - side_px);
    let py = cy.saturating_sub(side_px / 2).min(height - side_px);
    Some(Crop { x: px, y: py, side: side_px, strength, noise, visible: strength >= VISIBLE })
}

/// `[lo, hi)` widened (and moved) to hold at least `need`, inside `[0, most)`.
fn widen(lo: &mut usize, hi: &mut usize, need: usize, most: usize) {
    if *hi < *lo {
        *hi = *lo;
    }
    if *hi - *lo >= need {
        return;
    }
    let grow = need - (*hi - *lo);
    *lo = lo.saturating_sub(grow.div_ceil(2));
    *hi = (*lo + need).min(most);
    *lo = *hi - need.min(*hi);
}

/// Where in `region` (map pixels: x0, y0, x1, y1) a square `side` wide
/// holds the most difference, by cells of [`CELL`]; between equals the one
/// nearest `centre`.
fn most_different(diff: &[u8], mw: usize, mh: usize, region: (usize, usize, usize, usize), side: usize, centre: (usize, usize)) -> (usize, usize) {
    let (gw, gh) = (mw.div_ceil(CELL), mh.div_ceil(CELL));
    // The sums of the cells, then their summed-area table (one row and column more).
    let mut cells = vec![0u64; gw * gh];
    for y in 0..mh {
        for x in 0..mw {
            cells[(y / CELL) * gw + x / CELL] += u64::from(diff[y * mw + x]);
        }
    }
    let mut table = vec![0u64; (gw + 1) * (gh + 1)];
    for y in 0..gh {
        let mut row = 0u64;
        for x in 0..gw {
            row += cells[y * gw + x];
            table[(y + 1) * (gw + 1) + x + 1] = table[y * (gw + 1) + x + 1] + row;
        }
    }
    let sum = |x: usize, y: usize, w: usize, h: usize| {
        table[(y + h) * (gw + 1) + x + w] + table[y * (gw + 1) + x] - table[y * (gw + 1) + x + w] - table[(y + h) * (gw + 1) + x]
    };
    let win = (side / CELL).max(1);
    let (cx0, cy0) = (region.0 / CELL, region.1 / CELL);
    let (cx1, cy1) = ((region.2 / CELL).max(cx0 + win).min(gw), (region.3 / CELL).max(cy0 + win).min(gh));
    let (cx0, cy0) = (cx0.min(cx1.saturating_sub(win)), cy0.min(cy1.saturating_sub(win)));
    let mut best: Option<(u64, usize, usize, usize)> = None;
    for y in cy0..=cy1.saturating_sub(win) {
        for x in cx0..=cx1.saturating_sub(win) {
            let s = sum(x, y, win, win);
            // The square's centre in map pixels, for the distance to the region's.
            let (mx, my) = (x * CELL + win * CELL / 2, y * CELL + win * CELL / 2);
            let far = mx.abs_diff(centre.0).pow(2) + my.abs_diff(centre.1).pow(2);
            if best.is_none_or(|(b, _, _, bf)| s > b || (s == b && far < bf)) {
                best = Some((s, x, y, far));
            }
        }
    }
    match best {
        Some((s, x, y, _)) if s > 0 => {
            // The square, `side` map pixels, centred on the best cells' window.
            let (mx, my) = (x * CELL + win * CELL / 2, y * CELL + win * CELL / 2);
            (mx.saturating_sub(side / 2), my.saturating_sub(side / 2))
        }
        // No difference anywhere: the middle of the region.
        _ => (centre.0.saturating_sub(side / 2), centre.1.saturating_sub(side / 2)),
    }
}

/// The PNG at `path` as 8-bit RGB, with its width and height.
pub fn read_png(path: &Path) -> Option<(Vec<u8>, u32, u32)> {
    let file = std::fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let pixels = info.width as usize * info.height as usize;
    let rgb = match info.color_type {
        png::ColorType::Rgb => buffer.get(..pixels * 3)?.to_vec(),
        png::ColorType::Rgba => buffer.get(..pixels * 4)?.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect(),
        _ => return None,
    };
    Some((rgb, info.width, info.height))
}

/// The square `crop` cut out of `rgb` (`width` wide), 8-bit RGB.
pub fn cut(rgb: &[u8], width: u32, crop: &Crop) -> Vec<u8> {
    let (w, x, side) = (width as usize, crop.x as usize, crop.side as usize);
    let mut out = Vec::with_capacity(side * side * 3);
    for row in crop.y as usize..crop.y as usize + side {
        out.extend_from_slice(&rgb[(row * w + x) * 3..(row * w + x + side) * 3]);
    }
    out
}

/// `rgb` (`width` by `height`) made `out_width` wide (its shape kept), each
/// pixel the mean of the block it stands for; as it is if not wider.
pub fn shrink(rgb: &[u8], width: u32, height: u32, out_width: u32) -> (Vec<u8>, u32, u32) {
    if width <= out_width || width == 0 {
        return (rgb.to_vec(), width, height);
    }
    let out_height = ((u64::from(out_width) * u64::from(height) / u64::from(width)) as u32).max(1);
    let (w, h, ow, oh) = (width as usize, height as usize, out_width as usize, out_height as usize);
    let mut out = Vec::with_capacity(ow * oh * 3);
    for oy in 0..oh {
        let (y0, y1) = (oy * h / oh, ((oy + 1) * h / oh).max(oy * h / oh + 1));
        for ox in 0..ow {
            let (x0, x1) = (ox * w / ow, ((ox + 1) * w / ow).max(ox * w / ow + 1));
            let mut sum = [0u32; 3];
            for y in y0..y1 {
                for x in x0..x1 {
                    for (s, &c) in sum.iter_mut().zip(&rgb[(y * w + x) * 3..(y * w + x) * 3 + 3]) {
                        *s += u32::from(c);
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    (out, out_width, out_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 480;
    const H: u32 = 270;

    /// A picture with detail everywhere (so that nothing is flat), of `seed`.
    fn scene(seed: u32) -> Vec<u8> {
        let mut rgb = Vec::with_capacity((W * H * 3) as usize);
        for y in 0..H {
            for x in 0..W {
                let v = ((x * 7 + y * 13 + seed) % 97 + 60) as u8;
                rgb.extend([v, v, v]);
            }
        }
        rgb
    }

    /// `rgb` with the square at (x, y), `side` wide, made of `level`.
    fn paint(mut rgb: Vec<u8>, x: u32, y: u32, side: u32, level: u8) -> Vec<u8> {
        for row in y..y + side {
            for col in x..x + side {
                let at = ((row * W + col) * 3) as usize;
                rgb[at..at + 3].copy_from_slice(&[level; 3]);
            }
        }
        rgb
    }

    fn holds(c: &Crop, x: u32, y: u32) -> bool {
        (c.x..c.x + c.side).contains(&x) && (c.y..c.y + c.side).contains(&y)
    }

    #[test]
    fn the_square_goes_where_the_values_differ() {
        let base = scene(0);
        // Three values: the same scene, but a block at (330, 160) darker, then brighter.
        let values = [base.clone(), paint(base.clone(), 330, 160, 40, 10), paint(base.clone(), 330, 160, 40, 240)];
        let maps: Vec<Luma> = values.iter().map(|v| luma(v, W, H)).collect();
        let rule = Rule::MostDifferent { region: Region::ALL, side: 0.2 };
        let c = crop(&maps, None, W, H, rule).unwrap();
        assert_eq!(c.side, 96);
        assert!(holds(&c, 350, 180), "{c:?}");
        // (230 of spread on 40 by 40 of the 96 by 96 square: some 40 a pixel.)
        assert!(c.visible && c.strength > 30.0, "{c:?}");
        assert!(c.x + c.side <= W && c.y + c.side <= H);
    }

    #[test]
    fn what_moves_by_itself_is_not_taken_for_the_option() {
        let base = scene(0);
        // Leaves at (60, 60) flicker in every photo, the first value's two photos
        // included; the option itself changes a smaller block at (300, 180).
        let leaves = |rgb: Vec<u8>, level: u8| paint(rgb, 60, 60, 60, level);
        let first = leaves(base.clone(), 20);
        let second = leaves(paint(base.clone(), 300, 180, 30, 0), 230);
        let third = leaves(paint(base.clone(), 300, 180, 30, 200), 120);
        let again = leaves(base.clone(), 240);
        let maps: Vec<Luma> = [&first, &second, &third].iter().map(|v| luma(v, W, H)).collect();
        let (a, b) = (luma(&first, W, H), luma(&again, W, H));
        let c = crop(&maps, Some((&a, &b)), W, H, Rule::MostDifferent { region: Region::ALL, side: 0.15 }).unwrap();
        assert!(holds(&c, 315, 195), "{c:?}");
        assert!(c.noise < 1.0, "{c:?}");
        // Without the repeat the leaves win (they are bigger).
        let blind = crop(&maps, None, W, H, Rule::MostDifferent { region: Region::ALL, side: 0.15 }).unwrap();
        assert!(!holds(&blind, 315, 195), "{blind:?}");
    }

    #[test]
    fn a_difference_outside_the_region_is_not_looked_at() {
        let base = scene(3);
        // The sky changes a lot, the ground a little: the ground's rule looks at the ground only.
        let one = paint(paint(base.clone(), 200, 20, 60, 0), 100, 200, 30, 90);
        let two = paint(paint(base.clone(), 200, 20, 60, 255), 100, 200, 30, 140);
        let maps = [luma(&one, W, H), luma(&two, W, H)];
        let ground = crop(&maps, None, W, H, Rule::MostDifferent { region: Region::GROUND, side: 0.2 }).unwrap();
        assert!(holds(&ground, 115, 215), "{ground:?}");
        let all = crop(&maps, None, W, H, Rule::MostDifferent { region: Region::ALL, side: 0.2 }).unwrap();
        assert!(holds(&all, 230, 50), "{all:?}");
    }

    #[test]
    fn a_fixed_square_is_in_the_middle_of_its_region() {
        let base = scene(1);
        let maps = [luma(&base, W, H), luma(&paint(base.clone(), 0, 0, 50, 0), W, H)];
        let c = crop(&maps, None, W, H, Rule::Fixed { region: Region::GROUND, side: 0.25 }).unwrap();
        assert_eq!(c.side, 120);
        let (cx, cy) = (c.x + c.side / 2, c.y + c.side / 2);
        assert!(cx.abs_diff(W / 2) <= 2, "{c:?}");
        // The ground's middle is at 70.5% of the height; the square is kept inside the picture.
        assert!(cy.abs_diff((0.705 * H as f32) as u32) <= 8, "{c:?}");
        assert!(c.y + c.side <= H);
        // A square wider than the picture is high is made as high as it.
        let big = crop(&maps, None, W, H, Rule::Fixed { region: Region::ALL, side: 0.9 }).unwrap();
        assert_eq!(big.side, H);
        assert_eq!(big.y, 0);
    }

    #[test]
    fn no_difference_is_said_and_the_square_stays_in_the_middle() {
        let base = scene(2);
        let maps = [luma(&base, W, H), luma(&base, W, H), luma(&base, W, H)];
        let c = crop(&maps, Some((&maps[0], &maps[1])), W, H, Rule::MostDifferent { region: Region::ALL, side: 0.2 }).unwrap();
        assert!(!c.visible);
        assert_eq!(c.strength, 0.0);
        assert!((c.x + c.side / 2).abs_diff(W / 2) <= 2 && (c.y + c.side / 2).abs_diff(H / 2) <= 2, "{c:?}");
        // Maps of other sizes are refused.
        let small = luma(&scene(2)[..(W * 10 * 3) as usize], W, 10);
        assert!(crop(&[maps[0].clone(), small], None, W, H, Rule::Fixed { region: Region::ALL, side: 0.2 }).is_none());
        assert!(crop(&[], None, W, H, Rule::Fixed { region: Region::ALL, side: 0.2 }).is_none());
    }

    #[test]
    fn a_big_picture_is_mapped_at_most_960_wide() {
        assert_eq!(step_for(3840), 4);
        assert_eq!(step_for(2560), 3);
        assert_eq!(step_for(1920), 2);
        assert_eq!(step_for(960), 1);
        // 3840 by 2160, a difference at (3000, 1500): found in the picture's pixels.
        let (w, h) = (3840u32, 2160u32);
        let flat: Vec<u8> = (0..w * h).flat_map(|i| [((i % w) % 50 + 40) as u8; 3]).collect();
        let mut other = flat.clone();
        for row in 1450..1550u32 {
            for col in 2950..3050u32 {
                let at = ((row * w + col) * 3) as usize;
                other[at..at + 3].copy_from_slice(&[255; 3]);
            }
        }
        let maps = [luma(&flat, w, h), luma(&other, w, h)];
        assert_eq!((maps[0].width, maps[0].height), (960, 540));
        let c = crop(&maps, None, w, h, Rule::MostDifferent { region: Region::ALL, side: 0.1 }).unwrap();
        assert_eq!(c.side, 384);
        assert!((c.x..c.x + c.side).contains(&3000) && (c.y..c.y + c.side).contains(&1500), "{c:?}");
    }

    #[test]
    fn the_square_is_cut_and_a_picture_made_small_keeps_its_shape() {
        let rgb: Vec<u8> = (0..W * H).flat_map(|i| [(i % W) as u8, (i / W) as u8, 7]).collect();
        let c = Crop { x: 10, y: 20, side: 4, strength: 0.0, noise: 0.0, visible: false };
        let square = cut(&rgb, W, &c);
        assert_eq!(square.len(), 4 * 4 * 3);
        assert_eq!(&square[..3], &[10, 20, 7]);
        assert_eq!(&square[square.len() - 3..], &[13, 23, 7]);
        let (small, sw, sh) = shrink(&rgb, W, H, 240);
        assert_eq!((sw, sh), (240, 135));
        assert_eq!(small.len(), 240 * 135 * 3);
        // Each pixel the mean of its 2 by 2 block: x 0,1 -> 0.5 rounds to 1 (by +n/2).
        assert_eq!(small[0], 1);
        let (same, w2, _) = shrink(&rgb, W, H, 1000);
        assert_eq!((same.len(), w2), (rgb.len(), W));
    }

    #[test]
    fn a_preview_written_as_png_reads_back_as_it_was() {
        let rgb = scene(5);
        let png = crate::photo::png_of(&rgb, W, H);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let path = std::env::temp_dir().join(format!("favela-preview-{}.png", std::process::id()));
        std::fs::write(&path, &png).unwrap();
        let (back, w, h) = read_png(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!((w, h), (W, H));
        assert_eq!(back, rgb);
    }
}
