//! Test-only: the key caps' labels drawn on the CPU (F10 art spec §7.4), to
//! see the kit's drawings as the title gets them: contours, quadratic curves
//! in 16 steps, 4 × 4 samples a pixel, filled by the even-odd or the
//! non-zero rule. With the outlines turned by depth both rules must agree
//! (the title fills with one fill style and trusts the turn), but for a
//! sliver where the mouse drawings' buttons overlap the body.
//!
//! `LARP_F10_RENDER_DIR` set: `teclas-20px.png` and `teclas-64px.png` are
//! written there, a grid of caps as the title draws them (white cap, black
//! label). `LARP_F10_KIT` set: every drawing is checked against the kit's
//! own PNG.

use std::collections::HashMap;
use std::path::PathBuf;

use larp_formats::gfx::{Contour, Point};

use super::svg::{FillRule, Unit, embedded, kit, polygon, turning};
use super::{CELL_TWIPS, Glyph, KeyArt, Tecla, art_scale, cap, cap_label};

/// Samples a pixel has along each axis.
const SAMPLES: usize = 4;

/// The winding number at every sample point of a `width` × `height` pixel
/// grid, `per` × `per` samples a pixel, row by row; `contours` in pixels, y
/// down.
fn windings(contours: &[Contour<Unit>], width: usize, height: usize, per: usize) -> Vec<i32> {
    let segments: Vec<(Unit, Unit)> = contours
        .iter()
        .flat_map(|contour| {
            let points = polygon(contour);
            let next: Vec<Unit> = points.iter().copied().cycle().skip(1).take(points.len()).collect();
            points.into_iter().zip(next)
        })
        .collect();
    let (columns, rows) = (width * per, height * per);
    let mut wound = vec![0; columns * rows];
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for row in 0..rows {
        let y = (row as f64 + 0.5) / per as f64;
        crossings.clear();
        for &(a, b) in &segments {
            let down = a[1] <= y && y < b[1];
            if down || (b[1] <= y && y < a[1]) {
                let x = a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
                crossings.push((x, if down { 1 } else { -1 }));
            }
        }
        crossings.sort_by(|p, q| p.0.total_cmp(&q.0));
        let (mut sum, mut next) = (0, 0);
        for column in 0..columns {
            let x = (column as f64 + 0.5) / per as f64;
            while next < crossings.len() && crossings[next].0 < x {
                sum += crossings[next].1;
                next += 1;
            }
            wound[row * columns + column] = sum;
        }
    }
    wound
}

fn inside(wound: i32, rule: FillRule) -> bool {
    match rule {
        FillRule::EvenOdd => wound % 2 != 0,
        FillRule::NonZero => wound != 0,
    }
}

/// How much of each pixel `contours` (pixels, y down) cover by `rule`, 0 to
/// 1, from [`SAMPLES`] × [`SAMPLES`] samples.
pub(super) fn coverage(contours: &[Contour<Unit>], width: usize, height: usize, rule: FillRule) -> Vec<f32> {
    let wound = windings(contours, width, height, SAMPLES);
    let mut out = vec![0.0f32; width * height];
    let share = 1.0 / (SAMPLES * SAMPLES) as f32;
    for (at, &w) in wound.iter().enumerate() {
        if inside(w, rule) {
            let (row, column) = (at / (width * SAMPLES), at % (width * SAMPLES));
            out[(row / SAMPLES) * width + column / SAMPLES] += share;
        }
    }
    out
}

/// An RGBA PNG of 8 bits a channel.
pub(super) fn png(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(height * (1 + 4 * width));
    for row in rgba.chunks(4 * width) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut packed = vec![0; zlib_rs::compress_bound(raw.len())];
    let (packed, code) = zlib_rs::compress_slice(&mut packed, &raw, zlib_rs::DeflateConfig::new(6));
    assert_eq!(code, zlib_rs::ReturnCode::Ok);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
        let body = [&kind[..], data].concat();
        out.extend(&body);
        out.extend(zlib_rs::crc32::crc32(0, &body).to_be_bytes());
    };
    let mut header = u32::try_from(width).unwrap().to_be_bytes().to_vec();
    header.extend(u32::try_from(height).unwrap().to_be_bytes());
    header.extend([8, 6, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", packed);
    chunk(b"IEND", &[]);
    out
}

/// An RGBA PNG of 8 bits a channel, not interlaced, as the kit's are: its
/// width, height and pixels. `None` for any other.
pub(super) fn read_png(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut at = 8;
    if bytes.get(..8)? != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let (mut width, mut height, mut data) = (0, 0, Vec::new());
    while at + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().ok()?) as usize;
        let kind = &bytes[at + 4..at + 8];
        let body = bytes.get(at + 8..at + 8 + len)?;
        match kind {
            b"IHDR" => {
                width = u32::from_be_bytes(body[0..4].try_into().ok()?) as usize;
                height = u32::from_be_bytes(body[4..8].try_into().ok()?) as usize;
                if body[8..13] != [8, 6, 0, 0, 0] {
                    return None;
                }
            }
            b"IDAT" => data.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len;
    }
    let stride = 4 * width;
    let mut raw = vec![0; height * (stride + 1)];
    let (out, code) = zlib_rs::decompress_slice(&mut raw, &data, zlib_rs::InflateConfig::default());
    if code != zlib_rs::ReturnCode::Ok || out.len() != height * (stride + 1) {
        return None;
    }
    let mut pixels = vec![0u8; height * stride];
    for row in 0..height {
        let filter = raw[row * (stride + 1)];
        let line = &raw[row * (stride + 1) + 1..(row + 1) * (stride + 1)];
        for i in 0..stride {
            let left = if i >= 4 { pixels[row * stride + i - 4] } else { 0 };
            let up = if row > 0 { pixels[(row - 1) * stride + i] } else { 0 };
            let corner = if row > 0 && i >= 4 { pixels[(row - 1) * stride + i - 4] } else { 0 };
            let guess = match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => {
                    let p = i16::from(left) + i16::from(up) - i16::from(corner);
                    let (pa, pb, pc) = ((p - i16::from(left)).abs(), (p - i16::from(up)).abs(), (p - i16::from(corner)).abs());
                    if pa <= pb && pa <= pc {
                        left
                    } else if pb <= pc {
                        up
                    } else {
                        corner
                    }
                }
                _ => return None,
            };
            pixels[row * stride + i] = line[i].wrapping_add(guess);
        }
    }
    Some((width, height, pixels))
}

/// `contours` in a drawing's units moved to pixels, `scale` pixels a unit.
fn scaled(contours: &[Contour<Unit>], scale: f64) -> Vec<Contour<Unit>> {
    contours
        .iter()
        .map(|contour| contour.map(|[x, y]| [x * scale, y * scale]))
        .collect()
}

/// Contours of a cell in twips as pixels of a cell `size` pixels wide.
fn in_pixels(contours: &[Contour<Point>], size: usize) -> Vec<Contour<Unit>> {
    let scale = size as f64 / f64::from(CELL_TWIPS);
    contours
        .iter()
        .map(|contour| contour.map(|Point { x, y }| [f64::from(x) * scale, f64::from(y) * scale]))
        .collect()
}

/// The bounds of contours in twips: left, top, right, bottom.
fn bounds(contours: &[Contour<Point>]) -> [i32; 4] {
    contours.iter().flat_map(Contour::points).fold(
        [i32::MAX, i32::MAX, i32::MIN, i32::MIN],
        |[l, t, r, b], p| [l.min(p.x), t.min(p.y), r.max(p.x), b.max(p.y)],
    )
}

/// The cells of the grid: what each cap shows (the spec's list, then the
/// footer keys of delivery 2, the four arrows of the direction pad on one
/// cap, and letters).
fn cells() -> Vec<(&'static str, Vec<KeyArt>)> {
    use KeyArt::{Art, Text};
    let mut cells: Vec<(&'static str, Vec<KeyArt>)> = [
        Tecla::Esc,
        Tecla::Ctrl,
        Tecla::Alt,
        Tecla::Shift,
        Tecla::Tab,
        Tecla::CapsLock,
        Tecla::Enter,
        Tecla::Backspace,
        Tecla::Espaco,
        Tecla::SetaCima,
        Tecla::SetaBaixo,
        Tecla::SetaEsq,
        Tecla::SetaDir,
        Tecla::MouseEsq,
        Tecla::MouseDir,
        Tecla::MouseMeio,
        Tecla::MouseRodaCima,
        Tecla::MouseRodaBaixo,
        Tecla::Mouse4,
        Tecla::Mouse5,
        Tecla::MouseMover,
        Tecla::Del,
        Tecla::PgUp,
        Tecla::PgDn,
    ]
    .into_iter()
    .map(|tecla| (tecla.file().0, vec![Art(tecla)]))
    .collect();
    cells.push((
        "dpad",
        vec![Art(Tecla::SetaCima), Art(Tecla::SetaBaixo), Art(Tecla::SetaEsq), Art(Tecla::SetaDir)],
    ));
    for letter in ["W", "A", "S", "D", "\u{C7}"] {
        cells.push((letter, vec![Text(letter)]));
    }
    cells
}

/// The host's glyphs for every lettered cell.
fn glyphs(cells: &[(&'static str, Vec<KeyArt>)]) -> HashMap<char, Glyph> {
    #[cfg(windows)]
    {
        let fonts = super::font::Fonts::open();
        cells
            .iter()
            .flat_map(|(_, keys)| super::lettered(keys))
            .flat_map(str::chars)
            .filter_map(|c| Some((c, fonts.glyph(c)?)))
            .collect()
    }
    #[cfg(not(windows))]
    {
        let _ = cells;
        HashMap::new()
    }
}

/// The folder `LARP_F10_RENDER_DIR` names, made when missing.
fn render_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LARP_F10_RENDER_DIR").filter(|v| !v.is_empty())?);
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// Every drawing of the table filled by both rules matches the kit's own
/// PNG of it (alpha over half) at its size: intersection over union at
/// least 0.85.
#[test]
fn teclas_batem_com_o_png_do_kit() {
    let Some(dir) = kit() else {
        eprintln!("LARP_F10_KIT unset or without teclas: skipped");
        return;
    };
    for tecla in Tecla::ALL {
        let path = dir.join("teclas").join(format!("{}.png", tecla.file().0));
        let (width, height, pixels) = read_png(&std::fs::read(&path).unwrap()).unwrap_or_else(|| panic!("{}", path.display()));
        assert_eq!((width, height), (usize::from(tecla.file().1), 64), "{tecla:?}");
        let theirs: Vec<bool> = pixels.chunks(4).map(|p| p[3] > 127).collect();
        for rule in [FillRule::EvenOdd, FillRule::NonZero] {
            let ours = coverage(&embedded(tecla), width, height, rule);
            let both = ours.iter().zip(&theirs).filter(|&(&c, &t)| c >= 0.5 && t).count();
            let either = ours.iter().zip(&theirs).filter(|&(&c, &t)| c >= 0.5 || t).count();
            let iou = both as f64 / either.max(1) as f64;
            eprintln!("{tecla:?} {rule:?}: IoU {iou:.3}");
            assert!(iou >= 0.85, "{tecla:?} {rule:?}: IoU {iou:.3}");
        }
    }
}

/// Holes stay holes: at four pixels a unit, the even-odd and the non-zero
/// rule fill the same sample points of every drawing (but for the mouse
/// buttons' sliver), and each hole leaves pixels with nothing drawn on them. Alt (the A), Del (the D and the e) and
/// PgUp (the P and the g) have their holes.
#[test]
fn vazios_aparecem_em_alt_del_pgup() {
    const SCALE: usize = 4;
    for tecla in Tecla::ALL {
        let (width, height) = (usize::from(tecla.file().1) * SCALE, 64 * SCALE);
        let contours = scaled(&embedded(tecla), SCALE as f64);
        let wound = windings(&contours, width, height, 1);
        let disagree = wound
            .iter()
            .filter(|&&w| inside(w, FillRule::EvenOdd) != inside(w, FillRule::NonZero))
            .count();
        // The buttons of the mouse drawings cross the body's hole by up to
        // about 0.8 units near their top corner: even-odd leaves that sliver
        // empty, one fill style fills it (one contour inside two). Turning
        // contours cannot undo an overlap, so it is allowed there, small.
        let filled = wound.iter().filter(|&&w| w != 0).count();
        let allowed = match tecla {
            Tecla::MouseEsq | Tecla::MouseDir | Tecla::Mouse4 | Tecla::Mouse5 => filled / 100,
            _ => 0,
        };
        eprintln!("{tecla:?}: the rules disagree on {disagree} of {filled} filled points");
        assert!(disagree <= allowed, "{tecla:?}: the rules disagree on {disagree} points");
        let covered = coverage(&contours, width, height, FillRule::NonZero);
        let holes: Vec<&Contour<Unit>> = contours.iter().filter(|c| turning(&polygon(c)) < 0.0).collect();
        for (index, hole) in holes.iter().enumerate() {
            let within = windings(std::slice::from_ref(*hole), width, height, 1);
            let empty = within
                .iter()
                .zip(&covered)
                .filter(|&(&w, &c)| w != 0 && c == 0.0)
                .count();
            assert!(empty >= 4, "{tecla:?}: hole {index} has {empty} empty pixels");
        }
        let fewest = match tecla {
            Tecla::Alt => 1,
            Tecla::Del | Tecla::PgUp | Tecla::PgDn => 2,
            _ => 0,
        };
        assert!(holes.len() >= fewest, "{tecla:?}: {} holes", holes.len());
    }
}

/// The grid of caps at 20 and 64 pixels a cell, as the title draws them; the
/// kit's drawings keep a margin of 8/64 of the cell, cover 15 to 60 % of
/// their own bounds at 20 pixels, and come out at one size.
#[test]
fn grade_de_teclas_20_e_64px() {
    const COLUMNS: usize = 10;
    let cells = cells();
    let glyphs = glyphs(&cells);
    let rows = cells.len().div_ceil(COLUMNS);
    let lone: Vec<f64> = Tecla::ALL.iter().map(|&tecla| art_scale(&[tecla])).collect();
    assert!(lone.iter().all(|&scale| scale == lone[0]), "{lone:?}");
    for size in [20usize, 64] {
        let (width, height) = (COLUMNS * size, rows * size);
        let mut rgba: Vec<u8> = [0x28, 0x28, 0x30, 0xFF].repeat(width * height);
        for (index, (name, keys)) in cells.iter().enumerate() {
            let Some(label) = cap_label(keys, &glyphs) else {
                eprintln!("{name}: no label (no glyph)");
                continue;
            };
            let art = keys.iter().all(|key| matches!(key, KeyArt::Art(_)));
            let [left, top, right, bottom] = bounds(&label);
            let margin = CELL_TWIPS / 8;
            if art {
                assert!(
                    left >= margin && top >= margin && right <= CELL_TWIPS - margin && bottom <= CELL_TWIPS - margin,
                    "{name}: {left} {top} {right} {bottom}"
                );
            }
            let back = coverage(&in_pixels(&[cap()], size), size, size, FillRule::NonZero);
            let ink = coverage(&in_pixels(&label, size), size, size, FillRule::NonZero);
            if art && size == 20 {
                let scale = size as f64 / f64::from(CELL_TWIPS);
                let area = f64::from(right - left) * scale * f64::from(bottom - top) * scale;
                let share = ink.iter().map(|&c| f64::from(c)).sum::<f64>() / area;
                eprintln!("{name}: ink {share:.2} of its bounds at 20 px");
                assert!((0.15..=0.60).contains(&share), "{name}: ink {share:.2} of its bounds");
            }
            let (x0, y0) = ((index % COLUMNS) * size, (index / COLUMNS) * size);
            for y in 0..size {
                for x in 0..size {
                    let at = ((y0 + y) * width + x0 + x) * 4;
                    for channel in 0..3 {
                        let ground = f32::from(rgba[at + channel]);
                        let capped = ground + (255.0 - ground) * back[y * size + x];
                        rgba[at + channel] = (capped * (1.0 - ink[y * size + x])).round() as u8;
                    }
                }
            }
        }
        if let Some(dir) = render_dir() {
            let path = dir.join(format!("teclas-{size}px.png"));
            std::fs::write(&path, png(width, height, &rgba)).unwrap();
            eprintln!("written {}", path.display());
        }
    }
}

#[test]
fn a_png_written_reads_back() {
    let rgba: Vec<u8> = (0..3 * 2 * 4).map(|v| (v * 11) as u8).collect();
    assert_eq!(read_png(&png(3, 2, &rgba)), Some((3, 2, rgba)));
}
