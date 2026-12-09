//! A baseline JPEG encoder for the small pictures of the saves: 8-bit colour,
//! no subsampling (4:4:4), the standard quantisation tables scaled by a
//! quality, the standard Huffman tables of luminance for all three planes.
//! Written here because the picture is small (480 by 270) and no other
//! program of ours needs a JPEG; the output is read by any decoder.

/// The zig-zag order: the n-th coefficient of a block is at `ZIGZAG[n]` of the
/// row-major block.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22,
    15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// The standard luminance and chrominance quantisation tables (ITU T.81 K.1, K.2), row-major.
const LUMA: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103,
    77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const CHROMA: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// The standard Huffman tables of luminance (K.3, K.5): the number of codes of
/// each length 1 to 16, then the values in code order.
const DC_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const AC_VALUES: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42,
    0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35,
    0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67,
    0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98,
    0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7,
    0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4,
    0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];

/// The code (value, length) of each symbol of a Huffman table.
fn codes(bits: &[u8; 16], values: &[u8]) -> [(u16, u8); 256] {
    let mut out = [(0u16, 0u8); 256];
    let (mut code, mut at) = (0u16, 0usize);
    for (length, &count) in bits.iter().enumerate() {
        for _ in 0..count {
            out[values[at] as usize] = (code, length as u8 + 1);
            code += 1;
            at += 1;
        }
        code <<= 1;
    }
    out
}

/// The table scaled for `quality` (1 to 100), as libjpeg does.
fn scaled(table: &[u16; 64], quality: u32) -> [u16; 64] {
    let q = quality.clamp(1, 100);
    let scale = if q < 50 { 5000 / q } else { 200 - q * 2 };
    std::array::from_fn(|i| ((u32::from(table[i]) * scale + 50) / 100).clamp(1, 255) as u16)
}

struct Bits {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits {
    fn put(&mut self, code: u16, length: u8) {
        if length == 0 {
            return;
        }
        self.acc = (self.acc << length) | (u32::from(code) & ((1u32 << length) - 1));
        self.n += u32::from(length);
        while self.n >= 8 {
            let byte = (self.acc >> (self.n - 8)) as u8;
            self.out.push(byte);
            if byte == 0xff {
                self.out.push(0);
            }
            self.n -= 8;
        }
        self.acc &= (1u32 << self.n) - 1;
    }

    /// The last byte filled with ones.
    fn flush(&mut self) {
        if self.n > 0 {
            let fill = 8 - self.n;
            self.put((1u16 << fill) - 1, fill as u8);
        }
    }
}

/// The category (number of bits) and the bits of a coefficient.
fn category(v: i32) -> (u8, u16) {
    if v == 0 {
        return (0, 0);
    }
    let a = v.unsigned_abs();
    let size = 32 - a.leading_zeros();
    let bits = if v < 0 { (v - 1) as u32 & ((1 << size) - 1) } else { a };
    (size as u8, bits as u16)
}

/// The 8 by 8 forward cosine transform of `block` (levels shifted by 128 already).
fn dct(block: &[f32; 64], cos: &[[f32; 8]; 8]) -> [f32; 64] {
    let mut rows = [0f32; 64];
    for y in 0..8 {
        for u in 0..8 {
            let mut s = 0.0;
            for x in 0..8 {
                s += block[y * 8 + x] * cos[u][x];
            }
            rows[y * 8 + u] = s;
        }
    }
    let mut out = [0f32; 64];
    for u in 0..8 {
        for v in 0..8 {
            let mut s = 0.0;
            for y in 0..8 {
                s += rows[y * 8 + u] * cos[v][y];
            }
            out[v * 8 + u] = s;
        }
    }
    out
}

fn segment(out: &mut Vec<u8>, marker: u8, body: &[u8]) {
    out.extend([0xff, marker]);
    out.extend(((body.len() + 2) as u16).to_be_bytes());
    out.extend(body);
}

/// `rgb` (`width` by `height`, three bytes a pixel, rows packed) as a JPEG of
/// `quality` (1 to 100). Empty for a size of zero or rgb too short.
pub(crate) fn encode(rgb: &[u8], width: u32, height: u32, quality: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || w > 65_535 || h > 65_535 || rgb.len() < w * h * 3 {
        return Vec::new();
    }
    let (luma, chroma) = (scaled(&LUMA, quality), scaled(&CHROMA, quality));
    let dc = codes(&DC_BITS, &DC_VALUES);
    let ac = codes(&AC_BITS, &AC_VALUES);
    let mut out = vec![0xff, 0xd8];
    segment(&mut out, 0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    for (id, table) in [(0u8, &luma), (1, &chroma)] {
        let mut body = vec![id];
        body.extend(ZIGZAG.iter().map(|&z| table[z] as u8));
        segment(&mut out, 0xdb, &body);
    }
    let mut frame = vec![8];
    frame.extend((height as u16).to_be_bytes());
    frame.extend((width as u16).to_be_bytes());
    frame.push(3);
    for (id, q) in [(1u8, 0u8), (2, 1), (3, 1)] {
        frame.extend([id, 0x11, q]);
    }
    segment(&mut out, 0xc0, &frame);
    for (class_id, bits, values) in [(0x00u8, &DC_BITS[..], &DC_VALUES[..]), (0x10, &AC_BITS[..], &AC_VALUES[..])] {
        let mut body = vec![class_id];
        body.extend(bits);
        body.extend(values);
        segment(&mut out, 0xc4, &body);
    }
    segment(&mut out, 0xda, &[3, 1, 0x00, 2, 0x00, 3, 0x00, 0, 63, 0]);
    let cos: [[f32; 8]; 8] = std::array::from_fn(|u| {
        std::array::from_fn(|x| {
            let c = if u == 0 { 0.5 * std::f32::consts::FRAC_1_SQRT_2 } else { 0.5 };
            c * ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos()
        })
    });
    let mut bits = Bits { out: Vec::new(), acc: 0, n: 0 };
    let mut previous = [0i32; 3];
    for by in 0..h.div_ceil(8) {
        for bx in 0..w.div_ceil(8) {
            let mut planes = [[0f32; 64]; 3];
            for y in 0..8 {
                for x in 0..8 {
                    let (px, py) = ((bx * 8 + x).min(w - 1), (by * 8 + y).min(h - 1));
                    let p = &rgb[(py * w + px) * 3..][..3];
                    let (r, g, b) = (f32::from(p[0]), f32::from(p[1]), f32::from(p[2]));
                    planes[0][y * 8 + x] = 0.299 * r + 0.587 * g + 0.114 * b - 128.0;
                    planes[1][y * 8 + x] = -0.168_736 * r - 0.331_264 * g + 0.5 * b;
                    planes[2][y * 8 + x] = 0.5 * r - 0.418_688 * g - 0.081_312 * b;
                }
            }
            for (c, plane) in planes.iter().enumerate() {
                let table = if c == 0 { &luma } else { &chroma };
                let freq = dct(plane, &cos);
                let q: [i32; 64] = std::array::from_fn(|i| (freq[ZIGZAG[i]] / f32::from(table[ZIGZAG[i]])).round() as i32);
                let diff = q[0] - previous[c];
                previous[c] = q[0];
                let (size, value) = category(diff);
                let (code, length) = dc[size as usize];
                bits.put(code, length);
                bits.put(value, size);
                let mut zeros = 0;
                for &coef in &q[1..] {
                    if coef == 0 {
                        zeros += 1;
                        continue;
                    }
                    while zeros > 15 {
                        let (code, length) = ac[0xf0];
                        bits.put(code, length);
                        zeros -= 16;
                    }
                    let (size, value) = category(coef);
                    let (code, length) = ac[(zeros << 4) | size as usize];
                    bits.put(code, length);
                    bits.put(value, size);
                    zeros = 0;
                }
                if zeros > 0 {
                    let (code, length) = ac[0x00];
                    bits.put(code, length);
                }
            }
        }
    }
    bits.flush();
    out.extend(bits.out);
    out.extend([0xff, 0xd9]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_standard_tables_are_whole() {
        assert_eq!(DC_BITS.iter().map(|&n| usize::from(n)).sum::<usize>(), DC_VALUES.len());
        assert_eq!(AC_BITS.iter().map(|&n| usize::from(n)).sum::<usize>(), AC_VALUES.len());
        assert_eq!(AC_VALUES.len(), 162);
        let mut seen = [false; 64];
        for &z in &ZIGZAG {
            assert!(!seen[z]);
            seen[z] = true;
        }
        // The first codes of the DC table: 00 for 0, 010, 011, 100, 101, 110 for 1 to 5.
        let dc = codes(&DC_BITS, &DC_VALUES);
        assert_eq!((dc[0], dc[1], dc[5]), ((0, 2), (2, 3), (6, 3)));
        // The end of block of the AC table is 1010; zero run 15 with a zero, 11111111001.
        let ac = codes(&AC_BITS, &AC_VALUES);
        assert_eq!(ac[0x00], (0b1010, 4));
        assert_eq!(ac[0xf0], (0b111_1111_1001, 11));
        assert_eq!(ac[0x01], (0b00, 2));
    }

    #[test]
    fn a_coefficient_has_its_category_and_bits() {
        assert_eq!(category(0), (0, 0));
        assert_eq!(category(1), (1, 1));
        assert_eq!(category(-1), (1, 0));
        assert_eq!(category(5), (3, 5));
        assert_eq!(category(-5), (3, 2));
        assert_eq!(category(255), (8, 255));
    }

    #[test]
    fn a_small_picture_is_a_jpeg_of_its_size() {
        let (w, h) = (48u32, 27u32);
        let rgb: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 5) as u8, (i / w * 9) as u8, 120]).collect();
        let jpeg = encode(&rgb, w, h, 85);
        assert_eq!(&jpeg[..2], &[0xff, 0xd8]);
        assert_eq!(&jpeg[jpeg.len() - 2..], &[0xff, 0xd9]);
        // The frame header (SOF0) says the size.
        let at = jpeg.windows(2).position(|p| p == [0xff, 0xc0]).unwrap();
        assert_eq!(u16::from_be_bytes([jpeg[at + 5], jpeg[at + 6]]), h as u16);
        assert_eq!(u16::from_be_bytes([jpeg[at + 7], jpeg[at + 8]]), w as u16);
        assert!(jpeg.len() > 300 && jpeg.len() < (w * h * 3) as usize);
        // No marker inside the data but the ones stuffed with a zero.
        let data = &jpeg[jpeg.windows(2).rposition(|p| p == [0xff, 0xda]).unwrap() + 14..jpeg.len() - 2];
        assert!(data.windows(2).all(|p| p[0] != 0xff || p[1] == 0));
        assert!(encode(&rgb, 0, h, 85).is_empty());
        assert!(encode(&rgb[..10], w, h, 85).is_empty());
    }

    /// For the eye: with `LARP_JPEG_SAMPLE=<file>` the picture is written there.
    #[test]
    fn a_sample_can_be_written_for_a_decoder() {
        let Some(path) = std::env::var_os("LARP_JPEG_SAMPLE") else { return };
        let (w, h) = (480u32, 270u32);
        let rgb: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let ring = (((x as f32 - 240.0).powi(2) + (y as f32 - 135.0).powi(2)).sqrt() as u32 / 12) % 2;
                [(x * 255 / w) as u8, (y * 255 / h) as u8, if ring == 0 { 40 } else { 220 }]
            })
            .collect();
        std::fs::write(path, encode(&rgb, w, h, 85)).unwrap();
    }
}
