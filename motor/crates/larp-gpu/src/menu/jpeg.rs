//! Reads a baseline JPEG (what the comparison pictures of [`super::fotos`]
//! are): one scan, 8 bits, grey or YCbCr, any sampling the format has. The
//! progressive kind and anything broken or cut short is no picture.
//!
//! FAVELA (23/12/2026), our own code from the format's public description
//! (ITU-T T.81), GPL-3.0-or-later as the rest; what writes one is
//! `crate::photo::jpeg`.

use super::look::Picture;

/// The largest side read, as the menu's other pictures'.
const MOST_SIDE: usize = 4096;

/// The order a block's 64 numbers come in: each one's place, by rows.
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57,
    50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// A Huffman table: for every 16 bits ahead, the length of the code they
/// begin with (0: none) and its symbol.
struct Codes(Vec<(u8, u8)>);

impl Codes {
    fn new(counts: &[u8], symbols: &[u8]) -> Option<Codes> {
        let mut all = vec![(0u8, 0u8); 1 << 16];
        let (mut code, mut next) = (0usize, symbols.iter());
        for (at, &n) in counts.iter().enumerate() {
            let length = at + 1;
            for _ in 0..n {
                let from = code << (16 - length);
                all.get_mut(from..from + (1 << (16 - length)))?.fill((length as u8, *next.next()?));
                code += 1;
            }
            code <<= 1;
        }
        Some(Codes(all))
    }
}

/// One of the picture's colours.
#[derive(Default)]
struct Part {
    id: u8,
    /// How many blocks of it a unit has, across and down.
    h: usize,
    v: usize,
    quant: usize,
    dc: usize,
    ac: usize,
    /// The last block's mean (each is told from the one before).
    before: i32,
    /// Its own pixels, `wide` to a row.
    wide: usize,
    plane: Vec<u8>,
}

/// The scan's bits, first to last.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
    /// Zeros given past the end of the data.
    made_up: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.count <= 48 {
            let byte = match (self.data.get(self.at), self.data.get(self.at + 1)) {
                // (An FF of the data has a zero after it; with anything else it is a mark.)
                (Some(0xFF), Some(0)) => {
                    self.at += 2;
                    0xFF
                }
                (Some(0xFF), _) | (None, _) => {
                    self.made_up += 8;
                    0
                }
                (Some(&b), _) => {
                    self.at += 1;
                    b
                }
            };
            self.held = (self.held << 8) | u64::from(byte);
            self.count += 8;
        }
    }

    fn take(&mut self, n: u32) -> u32 {
        self.count -= n;
        ((self.held >> self.count) & ((1 << n) - 1)) as u32
    }

    fn symbol(&mut self, codes: &Codes) -> Option<u8> {
        self.fill();
        let (length, symbol) = codes.0[((self.held >> (self.count - 16)) & 0xFFFF) as usize];
        self.count -= u32::from(length);
        (length > 0).then_some(symbol)
    }

    /// A number of `n` bits as the format writes one: the lower half of them is negative.
    fn number(&mut self, n: u8) -> i32 {
        if n == 0 {
            return 0;
        }
        let n = u32::from(n.min(15));
        self.fill();
        let v = self.take(n) as i32;
        if v < 1 << (n - 1) { v - (1 << n) + 1 } else { v }
    }

    /// Past the mark between two parts of the scan; whether it was there.
    fn restart(&mut self) -> bool {
        (self.held, self.count, self.made_up) = (0, 0, 0);
        while self.data.get(self.at) == Some(&0xFF) && self.data.get(self.at + 1) == Some(&0xFF) {
            self.at += 1;
        }
        let there = self.data.get(self.at) == Some(&0xFF) && self.data.get(self.at + 1).is_some_and(|m| (0xD0..=0xD7).contains(m));
        self.at += 2;
        there
    }

    /// Whether more was read than there is.
    fn past_end(&self) -> bool {
        self.made_up > self.count
    }
}

/// `cos((2x + 1) u pi / 16)` with the first row's weight, over two: the
/// inverse transform is this, across and then down.
fn waves() -> [[f32; 8]; 8] {
    std::array::from_fn(|x| {
        std::array::from_fn(|u| {
            let weight = if u == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
            weight / 2.0 * ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos()
        })
    })
}

/// A block's pixels from its waves' sizes.
fn pixels(block: &[f32; 64], waves: &[[f32; 8]; 8]) -> [u8; 64] {
    let shade = |v: f32| (v + 128.0).round().clamp(0.0, 255.0) as u8;
    if block[1..].iter().all(|&v| v == 0.0) {
        return [shade(block[0] / 8.0); 64];
    }
    let mut rows = [0.0f32; 64];
    for v in 0..8 {
        let from = &block[v * 8..v * 8 + 8];
        if from.iter().all(|&c| c == 0.0) {
            continue;
        }
        for x in 0..8 {
            rows[v * 8 + x] = (0..8).map(|u| from[u] * waves[x][u]).sum();
        }
    }
    std::array::from_fn(|at| {
        let (x, y) = (at % 8, at / 8);
        shade((0..8).map(|v| rows[v * 8 + x] * waves[y][v]).sum())
    })
}

/// The next block of `p`.
fn block(bits: &mut Bits, p: &mut Part, dc: &Codes, ac: &Codes, quant: &[f32; 64]) -> Option<[f32; 64]> {
    let mut out = [0.0f32; 64];
    let size = bits.symbol(dc).filter(|&s| s <= 11)?;
    p.before += bits.number(size);
    out[0] = p.before as f32 * quant[0];
    let mut k = 1;
    while k < 64 {
        let symbol = bits.symbol(ac)?;
        let (zeros, size) = (usize::from(symbol >> 4), symbol & 15);
        if size == 0 {
            if zeros < 15 {
                break;
            }
            k += 16;
            continue;
        }
        k += zeros;
        let place = usize::from(*ZIGZAG.get(k)?);
        out[place] = bits.number(size) as f32 * quant[k];
        k += 1;
    }
    Some(out)
}

/// The picture in `bytes`; `None`: not a baseline JPEG, or a broken one.
pub(super) fn read(bytes: &[u8]) -> Option<Picture> {
    let word = |at: usize| Some(usize::from(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?])));
    if bytes.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut quants = [[0.0f32; 64]; 4];
    let mut codes: [[Option<Codes>; 4]; 2] = Default::default();
    let (mut parts, mut size): (Vec<Part>, (usize, usize)) = (Vec::new(), (0, 0));
    let mut every = 0;
    let mut at = 2;
    loop {
        while bytes.get(at) == Some(&0xFF) && bytes.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        let mark = *bytes.get(at + 1)?;
        let long = word(at + 2)?;
        let body = bytes.get(at + 4..at + 2 + long)?;
        at += 2 + long;
        match mark {
            0xDB => {
                let mut b = body;
                while let [head, rest @ ..] = b {
                    let wide = usize::from(head >> 4) + 1;
                    let table = quants.get_mut(usize::from(head & 15))?;
                    if wide > 2 {
                        return None;
                    }
                    let numbers = rest.get(..64 * wide)?;
                    for (to, n) in table.iter_mut().zip(numbers.chunks_exact(wide)) {
                        *to = n.iter().fold(0u32, |v, &b| v << 8 | u32::from(b)) as f32;
                    }
                    b = &rest[64 * wide..];
                }
            }
            0xC4 => {
                let mut b = body;
                while let [head, rest @ ..] = b {
                    let counts = rest.get(..16)?;
                    let n = counts.iter().map(|&c| usize::from(c)).sum::<usize>();
                    let symbols = rest.get(16..16 + n)?;
                    *codes.get_mut(usize::from(head >> 4))?.get_mut(usize::from(head & 15))? = Some(Codes::new(counts, symbols)?);
                    b = &rest[16 + n..];
                }
            }
            0xDD => every = usize::from(u16::from_be_bytes([*body.first()?, *body.get(1)?])),
            0xC0 | 0xC1 => {
                let [8, h1, h2, w1, w2, n, colours @ ..] = body else { return None };
                size = (usize::from(u16::from_be_bytes([*w1, *w2])), usize::from(u16::from_be_bytes([*h1, *h2])));
                let n = usize::from(*n);
                if size.0 == 0 || size.1 == 0 || size.0.max(size.1) > MOST_SIDE || !(n == 1 || n == 3) || !parts.is_empty() {
                    return None;
                }
                for c in colours.get(..3 * n)?.chunks_exact(3) {
                    // (A picture of one colour has its blocks one by one, whatever its sampling says.)
                    let (h, v) = if n == 1 { (1, 1) } else { (usize::from(c[1] >> 4), usize::from(c[1] & 15)) };
                    if !(1..=4).contains(&h) || !(1..=4).contains(&v) || c[2] > 3 {
                        return None;
                    }
                    parts.push(Part { id: c[0], h, v, quant: usize::from(c[2]), ..Part::default() });
                }
            }
            0xDA => {
                let n = usize::from(*body.first()?);
                if parts.is_empty() || n != parts.len() {
                    return None;
                }
                for (p, c) in parts.iter_mut().zip(body.get(1..1 + 2 * n)?.chunks_exact(2)) {
                    if p.id != c[0] {
                        return None;
                    }
                    (p.dc, p.ac) = (usize::from(c[1] >> 4), usize::from(c[1] & 15));
                }
                break;
            }
            // The other kinds of the format (progressive, arithmetic...), and an end before any picture.
            0xC2..=0xCF | 0xD0..=0xD9 => return None,
            _ => {}
        }
    }

    let (wide, high) = size;
    let (hs, vs) = (parts.iter().map(|p| p.h).max()?, parts.iter().map(|p| p.v).max()?);
    let (across, down) = (wide.div_ceil(8 * hs), high.div_ceil(8 * vs));
    for p in &mut parts {
        p.wide = across * p.h * 8;
        p.plane = vec![0; p.wide * down * p.v * 8];
    }
    let waves = waves();
    let mut bits = Bits { data: bytes, at, held: 0, count: 0, made_up: 0 };
    for unit in 0..across * down {
        if every > 0 && unit > 0 && unit % every == 0 {
            if bits.past_end() || !bits.restart() {
                return None;
            }
            parts.iter_mut().for_each(|p| p.before = 0);
        }
        for p in &mut parts {
            let (dc, ac) = (codes[0].get(p.dc)?.as_ref()?, codes[1].get(p.ac)?.as_ref()?);
            let quant = quants[p.quant];
            for n in 0..p.h * p.v {
                let shades = pixels(&block(&mut bits, p, dc, ac, &quant)?, &waves);
                let (x, y) = ((unit % across * p.h + n % p.h) * 8, (unit / across * p.v + n / p.h) * 8);
                for (row, from) in shades.chunks_exact(8).enumerate() {
                    let to = (y + row) * p.wide + x;
                    p.plane[to..to + 8].copy_from_slice(from);
                }
            }
        }
    }
    if bits.past_end() {
        return None;
    }

    let mut rgba = Vec::with_capacity(wide * high * 4);
    for y in 0..high {
        for x in 0..wide {
            let of = |p: &Part| f32::from(p.plane[y * p.v / vs * p.wide + x * p.h / hs]);
            let light = of(&parts[0]);
            let (blue, red) = if parts.len() == 3 { (of(&parts[1]) - 128.0, of(&parts[2]) - 128.0) } else { (0.0, 0.0) };
            let rgb = [light + 1.402 * red, light - 0.344_136 * blue - 0.714_136 * red, light + 1.772 * blue];
            rgba.extend(rgb.map(|v| v.round().clamp(0.0, 255.0) as u8));
            rgba.push(255);
        }
    }
    Some(Picture { size: (wide as u32, high as u32), rgba })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scene of soft shades with an edge in it, `w` by `h`.
    fn scene(w: u32, h: u32) -> Vec<u8> {
        (0..h).flat_map(|y| (0..w).flat_map(move |x| [(x * 255 / w) as u8, (y * 255 / h) as u8, if x > w / 2 { 200 } else { 60 }])).collect()
    }

    /// What our own writer writes is read back as it was, at sizes that are
    /// no whole number of blocks too.
    #[test]
    fn a_picture_comes_back_as_it_was() {
        for (w, h) in [(8, 8), (64, 36), (97, 41), (1, 1)] {
            let rgb = scene(w, h);
            let p = read(&crate::photo::jpeg_of(&rgb, w, h, 95)).unwrap_or_else(|| panic!("{w}x{h}"));
            assert_eq!(p.size, (w, h));
            let off: u64 = p.rgba.chunks_exact(4).zip(rgb.chunks_exact(3)).flat_map(|(a, b)| (0..3).map(move |c| u64::from(a[c].abs_diff(b[c])))).sum();
            assert!(off / (u64::from(w * h) * 3) <= 6, "{w}x{h}: off by {off} in all");
            assert!(p.rgba.chunks_exact(4).all(|p| p[3] == 255));
        }
    }

    #[test]
    fn what_is_broken_is_no_picture() {
        let whole = crate::photo::jpeg_of(&scene(64, 36), 64, 36, 90);
        for cut in [0, 1, 2, 10, 30, 200, whole.len() / 2] {
            assert!(read(&whole[..cut.min(whole.len())]).is_none(), "cut at {cut}");
        }
        assert!(read(b"\x89PNG\r\n\x1a\n").is_none());
        // (Said progressive, whose scans are others.)
        let mut other = whole.clone();
        let at = other.windows(2).position(|m| m == [0xFF, 0xC0]).unwrap();
        other[at + 1] = 0xC2;
        assert!(read(&other).is_none());
        // Any byte wrong: a picture or none, never a panic.
        for at in (2..whole.len()).step_by(3) {
            let mut wrong = whole.clone();
            wrong[at] ^= 0x5A;
            let _ = read(&wrong);
        }
    }
}
