// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later
// Adapted from larp-more-better v0.6.3, GPL-3.0-or-later.
// XMA optimizations and quantization fix from VODKA v0.7.7 (fcffdc1, 75aada9), GPL-3.0-or-later.
//! XMA2, the console's hardware audio codec: mono or stereo WMA Pro frames of
//! 512 samples per channel, packed into 2048-byte packets.
//!
//! A packet starts with a 32-bit header (MSB first): the number of frames
//! that begin in it (6 bits), the number of bits that finish the previous
//! frame before the first new one (15), metadata (3) and how many packets of
//! other streams follow before this stream's next packet (8). Every frame
//! starts with its length in bits (15) and ends with a "more frames" bit.
//!
//! The frame decoder follows FFmpeg's `wmaprodec.c` (LGPL-2.1-or-later, used
//! under GPL-3.0-or-later) restricted to what XMA needs: at most two
//! channels, four subframe sizes (512 down to 128), no LFE channel.

mod tables;

use std::mem::MaybeUninit;
use std::sync::OnceLock;

use kernels::Kernels;
use tables::*;

/// Whether the pointer-loop `imdct_avx2` and spare-capacity PCM append fast paths are active
/// (`TEQUILA_XMA_FAST_LOOP=0` or `TEQUILA_FPS_ALL=0` disables both; default ON).
fn xma_fast_loop_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::fps_toggle_enabled("TEQUILA_XMA_FAST_LOOP"))
}

/// Whether static `BandLayout` sharing and thread-local pooled `ImdctScratch`
/// are active (`TEQUILA_XMA_POOL=0` or `TEQUILA_FPS_ALL=0` disables both and restores per-decoder
/// layout computation and scratch storage; default ON).
fn xma_pool_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::fps_toggle_enabled("TEQUILA_XMA_POOL"))
}

pub const PACKET_BYTES: usize = 2048;
const PACKET_BITS: usize = PACKET_BYTES * 8;
const HEADER_BITS: usize = 32;
/// Samples per channel in one frame.
pub const FRAME_SAMPLES: usize = 512;
/// Samples per channel in one subframe, the unit of skips and loop ends.
pub const SUBFRAME_SAMPLES: usize = 128;
const LENGTH_BITS: u32 = 15;
/// 512 >> 2: the smallest subframe.
const MIN_SUBFRAME: usize = SUBFRAME_SAMPLES;
const BLOCK_SIZES: usize = 3;
const MAX_BANDS: usize = 29;
const MAX_SUBFRAMES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(pub &'static str);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "XMA: {}", self.0)
    }
}

impl std::error::Error for Error {}

// Packets.

/// A packet's header fields.
#[derive(Debug, Clone, Copy)]
pub struct Packet {
    pub frames: u32,
    pub first_frame_bit: u32,
    pub skip: u32,
}

pub fn packet(data: &[u8], index: usize) -> Option<Packet> {
    let start = index.checked_mul(PACKET_BYTES)?;
    let b = data.get(start..)?.get(..4)?;
    let h = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    Some(Packet {
        frames: h >> 26,
        first_frame_bit: (h >> 11) & 0x7fff,
        skip: h & 0xff,
    })
}

/// Metadata returned by [`read_frame_into`] and [`read_frame_into_with_cursor`].
#[derive(Debug, Clone, Copy)]
pub struct FrameMeta {
    pub bits: usize,
    /// Bit offset in the buffer where it starts, and where the next frame
    /// starts (`None` when the buffer has no further frame).
    pub start: usize,
    pub next: Option<usize>,
}

/// Cached within-packet frame index from sequential
/// [`read_frame_into_with_cursor`] calls so advancing within a packet is `O(1)`
/// instead of rescanning from `first_frame_bit` on every frame (LarpCity `#3828`).
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PacketCursor {
    data_ptr: usize,
    data_len: usize,
    expected_bit: Option<usize>,
    packet_index: usize,
    frame_index: Option<u32>,
}

/// One frame's bits gathered out of its packets.
#[derive(Debug, Clone)]
pub struct Frame {
    /// The frame from its length field on, MSB first.
    pub data: Vec<u8>,
    pub bits: usize,
    /// Bit offset in the buffer where it starts, and where the next frame
    /// starts (`None` when the buffer has no further frame).
    pub start: usize,
    pub next: Option<usize>,
}

/// Bit positions in a buffer of packets, skipping each packet's header and
/// the packets of other streams.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    #[inline]
    fn enter_payload(&mut self) -> Option<()> {
        if self.pos.is_multiple_of(PACKET_BITS) {
            // Leaving a packet: jump over the other streams' packets.
            let previous = self.pos / PACKET_BITS;
            if previous > 0 {
                let skip = packet(self.data, previous - 1)?.skip as usize;
                self.pos = (previous + skip) * PACKET_BITS;
            }
            self.pos += HEADER_BITS;
        }
        Some(())
    }

    fn bit(&mut self) -> Option<u32> {
        self.enter_payload()?;
        let byte = *self.data.get(self.pos / 8)?;
        let bit = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(bit as u32)
    }

    #[inline(always)]
    fn bits(&mut self, n: u32) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        let in_packet = self.pos % PACKET_BITS;
        if n <= 24
            && in_packet > 0
            && in_packet + (n as usize) <= PACKET_BITS
            && let Some(chunk) = self.data.get((self.pos >> 3)..(self.pos >> 3) + 4)
        {
            let shift = self.pos & 7;
            let raw = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            self.pos += n as usize;
            return Some((raw << shift) >> (32 - n));
        }
        (0..n).try_fold(0, |v, _| Some(v << 1 | self.bit()?))
    }
}

/// Reads the frame starting at bit `start` into `out` (cleared and reused),
/// returning its length and next-frame offset.
pub fn read_frame_into(data: &[u8], start: usize, out: &mut Vec<u8>) -> Option<FrameMeta> {
    read_frame_into_inner(data, start, out, None).map(|(meta, _)| meta)
}

/// Sequential variant of [`read_frame_into`] that carries the within-packet
/// frame index in `cursor` across consecutive frames, avoiding `O(frames^2)`
/// rescans per packet while matching [`read_frame_into`] identically on seeks
/// or buffer changes.
pub fn read_frame_into_with_cursor(
    data: &[u8],
    start: usize,
    out: &mut Vec<u8>,
    cursor: &mut PacketCursor,
) -> Option<FrameMeta> {
    let packet_index = start / PACKET_BITS;
    let known_index = if cursor.data_ptr == data.as_ptr() as usize
        && cursor.data_len == data.len()
        && cursor.expected_bit == Some(start)
        && cursor.packet_index == packet_index
    {
        cursor.frame_index
    } else {
        None
    };
    let Some((meta, next_frame_index)) = read_frame_into_inner(data, start, out, known_index)
    else {
        *cursor = PacketCursor::default();
        return None;
    };
    *cursor = match meta.next {
        Some(next_bit) => {
            let next_packet = next_bit / PACKET_BITS;
            PacketCursor {
                data_ptr: data.as_ptr() as usize,
                data_len: data.len(),
                expected_bit: Some(next_bit),
                packet_index: next_packet,
                frame_index: if next_packet == packet_index {
                    next_frame_index
                } else {
                    None
                },
            }
        }
        None => PacketCursor::default(),
    };
    Some(meta)
}

fn read_frame_into_inner(
    data: &[u8],
    start: usize,
    out: &mut Vec<u8>,
    known_index: Option<u32>,
) -> Option<(FrameMeta, Option<u32>)> {
    out.clear();
    let mut cursor = Cursor { data, pos: start };
    let bits = cursor.bits(LENGTH_BITS)? as usize;
    if bits <= LENGTH_BITS as usize || bits == 0x7fff {
        return None;
    }
    out.reserve(bits.div_ceil(8));
    cursor.pos = start;
    let mut bytes = bits / 8;
    while bytes != 0 {
        cursor.enter_payload()?;
        let at = cursor.pos / 8;
        let shift = cursor.pos & 7;
        // Copy one payload span per iteration. Clamp to the physical input
        // too, so a truncated packet still returns every complete byte.
        let available = (PACKET_BYTES - at % PACKET_BYTES).min(data.len().saturating_sub(at));
        let n = bytes.min(available.saturating_sub(usize::from(shift != 0)));
        if n == 0 {
            // A split byte can cross a header and interleaved packets.
            out.push(cursor.bits(8)? as u8);
            bytes -= 1;
            continue;
        }
        if shift == 0 {
            out.extend_from_slice(&data[at..at + n]);
        } else {
            let src = &data[at..at + n + 1];
            out.extend(
                src.windows(2)
                    .map(|pair| (pair[0] << shift) | (pair[1] >> (8 - shift))),
            );
        }
        cursor.pos += n * 8;
        bytes -= n;
    }
    let tail = (bits % 8) as u32;
    if tail != 0 {
        out.push((cursor.bits(tail)? as u8) << (8 - tail));
    }
    let end = cursor.pos;
    let (next, next_frame_index) = next_frame_indexed(data, start, end, known_index);
    Some((FrameMeta { bits, start, next }, next_frame_index))
}

/// Reads the frame starting at bit `start` (a frame start inside a packet's
/// payload) of `data`, a buffer of whole packets of one stream.
pub fn read_frame(data: &[u8], start: usize) -> Option<Frame> {
    let mut out = Vec::new();
    let meta = read_frame_into(data, start, &mut out)?;
    Some(Frame {
        data: out,
        bits: meta.bits,
        start: meta.start,
        next: meta.next,
    })
}

/// Where the frame after the one at `start`..`end` begins: right after it,
/// unless it was the last frame to begin in its packet and the rest of that
/// packet is padding.
fn next_frame_indexed(
    data: &[u8],
    start: usize,
    end: usize,
    known_index: Option<u32>,
) -> (Option<usize>, Option<u32>) {
    let index = start / PACKET_BITS;
    let Some(header) = packet(data, index) else {
        return (None, None);
    };
    let first_frame_at = index * PACKET_BITS + HEADER_BITS + header.first_frame_bit as usize;
    let number = if let Some(known) = known_index {
        known
    } else {
        let mut at = first_frame_at;
        let mut number = 0u32;
        let packet_end = (index + 1) * PACKET_BITS;
        while at < start {
            let bits = if at + LENGTH_BITS as usize <= packet_end
                && let Some(chunk) = data.get(at >> 3..(at >> 3) + 4)
            {
                let raw = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                ((raw << (at & 7)) >> (32 - LENGTH_BITS)) as usize
            } else {
                let mut cursor = Cursor { data, pos: at };
                let Some(bits) = cursor.bits(LENGTH_BITS) else {
                    return (None, None);
                };
                bits as usize
            };
            if bits <= LENGTH_BITS as usize || bits == 0x7fff {
                return (None, None);
            }
            at += bits;
            number += 1;
        }
        number
    };
    let last = number + 1 >= header.frames;
    let mut end = end;
    let end_packet = end / PACKET_BITS;
    let ends_in_packet_without_frames = if end_packet != index && !end.is_multiple_of(PACKET_BITS) {
        let Some(p) = packet(data, end_packet) else {
            return (None, None);
        };
        p.frames == 0
    } else {
        false
    };
    let jumped = end.is_multiple_of(PACKET_BITS)
        || (last && end_packet == index)
        || ends_in_packet_without_frames;
    if jumped {
        let last_packet = (end - 1) / PACKET_BITS;
        let skip = if last_packet == index {
            header.skip
        } else {
            let Some(p) = packet(data, last_packet) else {
                return (None, None);
            };
            p.skip
        } as usize;
        let mut next = last_packet + 1 + skip;
        let Some(mut header) = packet(data, next) else {
            return (None, None);
        };
        while header.frames == 0 {
            next += 1 + header.skip as usize;
            let Some(next_header) = packet(data, next) else {
                return (None, None);
            };
            header = next_header;
        }
        end = next * PACKET_BITS + HEADER_BITS + header.first_frame_bit as usize;
    }
    let next = (end / 8 < data.len()).then_some(end);
    let next_cursor_index = (!jumped && end_packet == index && start >= first_frame_at)
        .then(|| number.checked_add(1))
        .flatten();
    (next, next_cursor_index)
}

// Bitstream reading inside a frame.

struct Bits<'a> {
    data: &'a [u8],
    // The input is virtually zero-padded past EOF. Counting those bytes too
    // keeps consumed() exact even for repeated reads beyond a truncated frame.
    byte_pos: usize,
    cache: u64,
    avail: u32,
    // Logical frame limit, independent of the bytes visible to peek32().
    end: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8], end: usize) -> Self {
        Self {
            data,
            byte_pos: 0,
            cache: 0,
            avail: 0,
            // Past the data there are only zeros to read. A count beyond it would
            // never let a stereo tile header overread, and its loop takes no subframe
            // on zero bits, so it would spin for good. (Mandy 2a692a0a, GPL-3.0-or-later.)
            end: end.min(data.len().saturating_mul(8)),
        }
    }

    #[inline(always)]
    fn refill(&mut self) {
        debug_assert!(self.avail <= 32);
        let word = match self.data.get(self.byte_pos..self.byte_pos + 4) {
            Some(bytes) => u32::from_be_bytes(bytes.try_into().unwrap()),
            None => self.tail(),
        };
        // Unread bits occupy the high end, with zeros below them.
        self.cache |= u64::from(word) << (32 - self.avail);
        self.byte_pos += 4;
        self.avail += 32;
    }

    #[cold]
    fn tail(&self) -> u32 {
        let bytes = self.data.get(self.byte_pos..).unwrap_or_default();
        let mut word = [0; 4];
        word[..bytes.len()].copy_from_slice(bytes);
        u32::from_be_bytes(word)
    }

    #[inline(always)]
    fn peek32(&mut self) -> u32 {
        if self.avail < 32 {
            self.refill();
        }
        (self.cache >> 32) as u32
    }

    #[inline(always)]
    fn consume(&mut self, n: u32) {
        debug_assert!(n <= 32 && n <= self.avail);
        self.cache <<= n;
        self.avail -= n;
    }

    fn skip(&mut self, n: usize) {
        let pos = self.consumed() + n;
        self.byte_pos = pos / 8;
        self.cache = 0;
        self.avail = 0;
        if pos % 8 != 0 {
            self.refill();
            self.consume((pos % 8) as u32);
        }
    }

    #[inline(always)]
    fn read(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        if self.avail < n {
            self.refill();
        }
        let v = (self.cache >> (64 - n)) as u32;
        self.consume(n);
        v
    }

    #[inline(always)]
    fn bit(&mut self) -> bool {
        self.read(1) != 0
    }

    #[inline(always)]
    fn signed(&mut self, n: u32) -> i32 {
        ((self.read(n) << (32 - n)) as i32) >> (32 - n)
    }

    fn consumed(&self) -> usize {
        self.byte_pos * 8 - self.avail as usize
    }

    fn overread(&self) -> bool {
        self.consumed() > self.end
    }
}

/// First-level VLC lookup width in bits (2048 entries x 4 bytes = 8 KiB/table).
const VLC_PRIMARY_BITS: usize = 11;
const VLC_SUBTABLE_FLAG: u32 = 0x8000_0000;
const VLC_SYM_BIAS: i32 = 128;

/// A two-level O(1) prefix code table built like FFmpeg's `ff_vlc_init_from_lengths`:
/// codes are handed out in table order, each the next free one of its length.
struct Vlc {
    /// Packed primary entries: leaf `(len << 24) | ((sym + VLC_SYM_BIAS) & 0x00ff_ffff)`,
    /// or subtable `VLC_SUBTABLE_FLAG | (sub_bits << 24) | (base & 0x00ff_ffff)`.
    primary: [u32; 1 << VLC_PRIMARY_BITS],
    sub: Vec<u32>,
}

impl Vlc {
    fn new(entries: impl Iterator<Item = (i32, u8)>) -> Vlc {
        let mut code = 0u64;
        let mut codes = Vec::new();
        for (symbol, len) in entries {
            codes.push((code as u32, len, symbol));
            code += 1 << (32 - len);
        }
        let mut primary = [0u32; 1 << VLC_PRIMARY_BITS];
        let mut sub = Vec::new();
        let pack_leaf = |sym: i32, len: u8| -> u32 {
            debug_assert!(len > 0 && len < 64);
            let biased = sym + VLC_SYM_BIAS;
            debug_assert!((0..0x0100_0000).contains(&biased));
            (u32::from(len) << 24) | (biased as u32)
        };
        let n = codes.len();
        let bucket_shift = 32 - VLC_PRIMARY_BITS;
        let mut idx = 0usize;
        for (p, slot) in primary.iter_mut().enumerate() {
            let lo = (p as u64) << bucket_shift;
            let hi = ((p + 1) as u64) << bucket_shift;
            while idx + 1 < n && u64::from(codes[idx + 1].0) <= lo {
                idx += 1;
            }
            let next_start = if idx + 1 < n {
                u64::from(codes[idx + 1].0)
            } else {
                1u64 << 32
            };
            if next_start >= hi {
                *slot = pack_leaf(codes[idx].2, codes[idx].1);
                continue;
            }
            let mut j = idx;
            let mut max_len = 0u8;
            while j < n && u64::from(codes[j].0) < hi {
                max_len = max_len.max(codes[j].1);
                j += 1;
            }
            let sub_bits = usize::from(max_len) - VLC_PRIMARY_BITS;
            let sub_len = 1usize << sub_bits;
            let base = sub.len();
            sub.resize(base + sub_len, 0);
            let sub_shift = 32 - usize::from(max_len);
            let mut k = idx;
            while k < j {
                let start = u64::from(codes[k].0).max(lo);
                let end = if k + 1 < n {
                    u64::from(codes[k + 1].0)
                } else {
                    1u64 << 32
                }
                .min(hi);
                let a = ((start - lo) >> sub_shift) as usize;
                let b = ((end - lo) >> sub_shift) as usize;
                let entry = pack_leaf(codes[k].2, codes[k].1);
                sub[base + a..base + b].fill(entry);
                k += 1;
            }
            *slot = VLC_SUBTABLE_FLAG | ((sub_bits as u32) << 24) | (base as u32);
        }
        Vlc { primary, sub }
    }

    #[inline(always)]
    fn read(&self, bits: &mut Bits) -> i32 {
        let v = bits.peek32();
        let p = (v >> (32 - VLC_PRIMARY_BITS)) as usize;
        let mut e = self.primary[p];
        if e & VLC_SUBTABLE_FLAG != 0 {
            let sub_bits = (e >> 24) & 0x7f;
            let base = (e & 0x00ff_ffff) as usize;
            let idx = ((v << VLC_PRIMARY_BITS) >> (32 - sub_bits)) as usize;
            e = self.sub[base + idx];
        }
        bits.consume(e >> 24);
        (e & 0x00ff_ffff) as i32 - VLC_SYM_BIAS
    }
}

const QUANT_MIN: i32 = -64;
const QUANT_LEN: usize = 320;

fn quant_table() -> &'static [f32; QUANT_LEN] {
    static QUANT: OnceLock<[f32; QUANT_LEN]> = OnceLock::new();
    QUANT.get_or_init(|| std::array::from_fn(|i| 10f32.powf((i as i32 + QUANT_MIN) as f32 / 20.0)))
}

struct Codes {
    scale: Vlc,
    scale_rl: Vlc,
    coef: [Vlc; 2],
    vec4: Vlc,
    vec2: Vlc,
    vec1: Vlc,
}

fn codes() -> &'static Codes {
    static CODES: OnceLock<Codes> = OnceLock::new();
    CODES.get_or_init(|| {
        let pairs = |t: &'static [(u16, u8)], offset: i32| {
            Vlc::new(t.iter().map(move |&(s, l)| (s as i32 + offset, l)))
        };
        Codes {
            scale: pairs(&SCALE, -60),
            scale_rl: pairs(&SCALE_RL, 0),
            coef: [
                Vlc::new(
                    COEF0_SYMS
                        .iter()
                        .zip(COEF0_LENS)
                        .map(|(&s, l)| (s as i32, l)),
                ),
                pairs(&COEF1, 0),
            ],
            vec4: Vlc::new(
                VEC4_SYMS
                    .iter()
                    .zip(VEC4_LENS)
                    .map(|(&s, l)| (s as i32 - 1, l)),
            ),
            vec2: pairs(&VEC2, -1),
            vec1: pairs(&VEC1, 0),
        }
    })
}

/// `ff_wma_get_large_val`.
fn large_value(bits: &mut Bits) -> u32 {
    let mut n = 8;
    if bits.bit() {
        n += 8;
        if bits.bit() {
            n += 8;
            if bits.bit() {
                n += 7;
            }
        }
    }
    bits.read(n)
}

fn log2(v: usize) -> u32 {
    usize::BITS - 1 - v.max(1).leading_zeros()
}

// The inverse transform.

// Both kernels use the same f64 rotations to keep PCM bit-exact. Store the
// scratch inline so opening a voice never allocates a separate FFT buffer.
#[derive(Clone)]
#[repr(align(32))]
struct ImdctScratch {
    re: [f64; FRAME_SAMPLES / 2],
    im: [f64; FRAME_SAMPLES / 2],
}

impl ImdctScratch {
    const fn new() -> Self {
        Self {
            re: [0.0; FRAME_SAMPLES / 2],
            im: [0.0; FRAME_SAMPLES / 2],
        }
    }
}

thread_local! {
    static IMDCT_SCRATCH_POOL: std::cell::Cell<Option<Box<ImdctScratch>>> =
        const { std::cell::Cell::new(None) };
}

/// Thread-local pooled `ImdctScratch` guard. Checks out a cached 32-byte-aligned
/// 4 KiB scratch buffer from TLS on acquisition and returns it on drop, avoiding
/// per-voice scratch storage and repeated zero-initialization.
struct PooledImdctScratch {
    buf: Option<Box<ImdctScratch>>,
}

impl PooledImdctScratch {
    #[inline]
    fn acquire() -> Self {
        let existing = IMDCT_SCRATCH_POOL
            .try_with(|slot| slot.take())
            .ok()
            .flatten();
        let buf = existing.unwrap_or_else(|| Box::new(ImdctScratch::new()));
        Self { buf: Some(buf) }
    }

    /// Pre-populates the calling thread's TLS scratch slot so the first
    /// decode on that thread needs no heap allocation.
    fn warm() {
        let _ = IMDCT_SCRATCH_POOL.try_with(|slot| {
            let existing = slot.take();
            slot.set(Some(
                existing.unwrap_or_else(|| Box::new(ImdctScratch::new())),
            ));
        });
    }

    #[inline]
    fn as_mut(&mut self) -> &mut ImdctScratch {
        self.buf.as_deref_mut().expect("PooledImdctScratch active")
    }
}

impl Drop for PooledImdctScratch {
    #[inline]
    fn drop(&mut self) {
        if let Some(buf) = self.buf.take() {
            let _ = IMDCT_SCRATCH_POOL.try_with(|slot| {
                slot.set(Some(buf));
            });
        }
    }
}

/// Half-length inverse MDCT as FFmpeg defines it (`av_tx` MDCT, inverse):
/// `n` coefficients to the middle `n` samples of the 2n-sample window,
/// negated and scaled by `scale`. Computed as a DCT-IV through an
/// n/2-point complex FFT.
fn imdct_half(
    input: &[f32],
    out: &mut [f32],
    scale: f32,
    kernels: Kernels,
    scratch: &mut ImdctScratch,
) {
    let n = input.len();
    if n < 2 {
        return;
    }
    let m = n / 2;
    // Only the short synthetic FFT tests need a plan outside the XMA sizes.
    #[cfg(test)]
    let built;
    let rotations = match n {
        128 => &rotations()[0],
        256 => &rotations()[1],
        512 => &rotations()[2],
        #[cfg(not(test))]
        _ => unreachable!("unsupported XMA subframe length"),
        #[cfg(test)]
        _ => {
            built = Rotations::new(n);
            &built
        }
    };
    // Pre-rotation overwrites both arrays in bit-reversed order before
    // the FFT reads them. Reuse them across channels, frames and resets.
    let ImdctScratch { re, im } = scratch;
    imdct_half_inner(
        input,
        out,
        scale,
        rotations,
        &mut re[..m],
        &mut im[..m],
        kernels,
    );
}

#[inline(always)]
fn imdct_half_inner(
    input: &[f32],
    out: &mut [f32],
    scale: f32,
    rotations: &Rotations,
    re: &mut [f64],
    im: &mut [f64],
    _kernels: Kernels,
) {
    let m = re.len();
    let n = m * 2;
    let input = &input[..n];
    let out = &mut out[..n];
    let im = &mut im[..m];
    #[cfg(target_arch = "x86_64")]
    if _kernels.uses_avx2_fma() && matches!(n, 128 | 256 | 512) {
        if _kernels.uses_fast_loop() {
            // SAFETY: select checked the CPU features. The three cached plans
            // cover exactly m points, and n is divisible by eight.
            return unsafe { kernels::imdct_avx2_fast(rotations, input, out, scale, re, im) };
        }
        // SAFETY: select checked the CPU features. The three cached plans
        // cover exactly m points, and n is divisible by eight.
        return unsafe { kernels::imdct_avx2(rotations, input, out, scale, re, im) };
    }
    // Pre-rotation, each point stored at its bit-reversed place, which is
    // where the FFT's input permutation would move it.
    let pre = rotations
        .pre_re
        .iter()
        .zip(&rotations.pre_im)
        .zip(&rotations.reversed);
    for ((front, back), ((&c, &s), &to)) in input
        .chunks_exact(2)
        .zip(input.chunks_exact(2).rev())
        .zip(pre)
    {
        let (a, b) = (front[0] as f64, back[1] as f64);
        re[to] = a * c - b * s;
        im[to] = a * s + b * c;
    }
    rotations.early_stages(re, im);
    rotations.late_stages(re, im, butterfly_block);
    if m.is_multiple_of(2) {
        let half = m / 2;
        let (out_lo, out_hi) = out.split_at_mut(m);
        let (re0, re1) = re.split_at(half);
        let (im0, im1) = im.split_at(half);
        let (pr0, pr1) = rotations.post_re[..m].split_at(half);
        let (pi0, pi1) = rotations.post_im[..m].split_at(half);
        for ((((lo, hi), (&re_k, &im_k)), &c), &s) in out_lo
            .chunks_exact_mut(2)
            .zip(out_hi.chunks_exact_mut(2).rev())
            .zip(re0.iter().zip(im0))
            .zip(pr0)
            .zip(pi0)
        {
            let (wr, wi) = (re_k * c - im_k * s, re_k * s + im_k * c);
            // DCT-IV: c[2k] = Re, c[n-1-2k] = -Im; output j is c[n-1-j].
            hi[1] = (wr as f32) * scale;
            lo[0] = -(wi as f32) * scale;
        }
        for ((((hi, lo), (&re_k, &im_k)), &c), &s) in out_hi
            .chunks_exact_mut(2)
            .zip(out_lo.chunks_exact_mut(2).rev())
            .zip(re1.iter().zip(im1))
            .zip(pr1)
            .zip(pi1)
        {
            let (wr, wi) = (re_k * c - im_k * s, re_k * s + im_k * c);
            lo[1] = (wr as f32) * scale;
            hi[0] = -(wi as f32) * scale;
        }
    } else {
        let post = rotations.post_re.iter().zip(&rotations.post_im);
        for (k, ((&re_k, &im_k), (&c, &s))) in re.iter().zip(im.iter()).zip(post).enumerate() {
            let (wr, wi) = (re_k * c - im_k * s, re_k * s + im_k * c);
            out[n - 1 - 2 * k] = (wr as f32) * scale;
            out[2 * k] = -(wi as f32) * scale;
        }
    }
}

// Cached pre/post-rotations and FFT twiddles for each XMA subframe size.
struct Rotations {
    pre_re: Vec<f64>,
    pre_im: Vec<f64>,
    post_re: Vec<f64>,
    post_im: Vec<f64>,
    reversed: Vec<usize>,
    twiddle_re: Vec<f64>,
    twiddle_im: Vec<f64>,
}

fn rotations() -> &'static [Rotations; BLOCK_SIZES] {
    static PLANS: OnceLock<[Rotations; BLOCK_SIZES]> = OnceLock::new();
    PLANS.get_or_init(|| std::array::from_fn(|i| Rotations::new(MIN_SUBFRAME << i)))
}

impl Rotations {
    fn new(n: usize) -> Self {
        use std::f64::consts::PI;

        let m = n / 2;
        let (pre_im, pre_re) = (0..m)
            .map(|k| (-PI * k as f64 / n as f64).sin_cos())
            .unzip();
        let (post_im, post_re) = (0..m)
            .map(|k| (-PI * (4 * k + 1) as f64 / (4 * n) as f64).sin_cos())
            .unzip();
        let reversed = (0..m)
            .map(|k| {
                k.reverse_bits()
                    .checked_shr(usize::BITS - log2(m))
                    .unwrap_or(0)
            })
            .collect();
        let (mut twiddle_re, mut twiddle_im) =
            (Vec::with_capacity(m - 1), Vec::with_capacity(m - 1));
        for stage in 0..log2(m) {
            let half = 1 << stage;
            for k in 0..half {
                let (sin, cos) = (-PI * k as f64 / half as f64).sin_cos();
                twiddle_re.push(cos);
                twiddle_im.push(sin);
            }
        }
        Self {
            pre_re,
            pre_im,
            post_re,
            post_im,
            reversed,
            twiddle_re,
            twiddle_im,
        }
    }

    /// In-place radix-2 forward DFT on points in bit-reversed order.
    #[inline(always)]
    fn early_stages(&self, re: &mut [f64], im: &mut [f64]) {
        let m = re.len().min(im.len());
        if m < 2 {
            return;
        }
        let re = &mut re[..m];
        let im = &mut im[..m];
        // Stage len = 2 (half = 1): twiddle is (1.0, 0.0).
        for (rc, ic) in re.chunks_exact_mut(2).zip(im.chunks_exact_mut(2)) {
            let (ar, br) = (rc[0], rc[1]);
            let (ai, bi) = (ic[0], ic[1]);
            rc[0] = ar + br;
            rc[1] = ar - br;
            ic[0] = ai + bi;
            ic[1] = ai - bi;
        }
        if m >= 4 {
            // Stage len = 4 (half = 2): two butterflies per block.
            let (cr0, ci0) = (self.twiddle_re[1], self.twiddle_im[1]);
            let (cr1, ci1) = (self.twiddle_re[2], self.twiddle_im[2]);
            for (rc, ic) in re.chunks_exact_mut(4).zip(im.chunks_exact_mut(4)) {
                let (tr0, ti0) = (rc[2] * cr0 - ic[2] * ci0, rc[2] * ci0 + ic[2] * cr0);
                let (tr1, ti1) = (rc[3] * cr1 - ic[3] * ci1, rc[3] * ci1 + ic[3] * cr1);
                let (ar0, ai0) = (rc[0], ic[0]);
                let (ar1, ai1) = (rc[1], ic[1]);
                rc[0] = ar0 + tr0;
                ic[0] = ai0 + ti0;
                rc[2] = ar0 - tr0;
                ic[2] = ai0 - ti0;
                rc[1] = ar1 + tr1;
                ic[1] = ai1 + ti1;
                rc[3] = ar1 - tr1;
                ic[3] = ai1 - ti1;
            }
        }
    }

    #[inline(always)]
    fn late_stages(
        &self,
        re: &mut [f64],
        im: &mut [f64],
        block: impl Fn(&mut [f64], &mut [f64], &mut [f64], &mut [f64], &[f64], &[f64]),
    ) {
        let m = re.len();
        let mut len = 8;
        while len <= m {
            let half = len / 2;
            let wr = &self.twiddle_re[half - 1..][..half];
            let wi = &self.twiddle_im[half - 1..][..half];
            for (rc, ic) in re.chunks_exact_mut(len).zip(im.chunks_exact_mut(len)) {
                let (are, bre) = rc.split_at_mut(half);
                let (aim, bim) = ic.split_at_mut(half);
                block(are, aim, bre, bim, wr, wi);
            }
            len <<= 1;
        }
    }
}

#[inline(always)]
fn butterfly_block(
    are: &mut [f64],
    aim: &mut [f64],
    bre: &mut [f64],
    bim: &mut [f64],
    wr: &[f64],
    wi: &[f64],
) {
    let len = are
        .len()
        .min(aim.len())
        .min(bre.len())
        .min(bim.len())
        .min(wr.len())
        .min(wi.len());
    let are = &mut are[..len];
    let aim = &mut aim[..len];
    let bre = &mut bre[..len];
    let bim = &mut bim[..len];
    let wr = &wr[..len];
    let wi = &wi[..len];
    for k in 0..len {
        let (ar, ai) = (are[k], aim[k]);
        let (br, bi) = (bre[k], bim[k]);
        let (cr, ci) = (wr[k], wi[k]);
        let (tr, ti) = (br * cr - bi * ci, br * ci + bi * cr);
        bre[k] = ar - tr;
        bim[k] = ai - ti;
        are[k] = ar + tr;
        aim[k] = ai + ti;
    }
}

/// Select once per process and keep the choice with the decoder. Only
/// `select` can construct the accelerated variant, including in tests.
mod kernels {
    use super::{MaybeUninit, OnceLock, Rotations, xma_fast_loop_enabled};
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct Kernels {
        #[cfg(target_arch = "x86_64")]
        avx2_fma: bool,
        #[cfg(target_arch = "x86_64")]
        pcm: Pcm,
        fast_loop: bool,
    }

    #[cfg(target_arch = "x86_64")]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Pcm {
        Scalar,
        Sse2,
        Avx2,
    }

    impl Kernels {
        pub(super) fn configured() -> Self {
            static KERNELS: OnceLock<Kernels> = OnceLock::new();
            *KERNELS.get_or_init(|| {
                Self::select_with(
                    std::env::var("LARP_XMA_SIMD").ok().as_deref(),
                    xma_fast_loop_enabled(),
                )
            })
        }

        #[cfg(test)]
        pub(super) fn select(setting: Option<&str>) -> Self {
            Self::select_with(setting, xma_fast_loop_enabled())
        }

        pub(super) fn select_with(_setting: Option<&str>, fast_loop: bool) -> Self {
            #[cfg(target_arch = "x86_64")]
            let pcm = if _setting.map(str::trim) == Some("0") {
                Pcm::Scalar
            } else if is_x86_feature_detected!("avx2") {
                Pcm::Avx2
            } else {
                Pcm::Sse2 // Baseline on x86-64.
            };
            Self {
                #[cfg(target_arch = "x86_64")]
                avx2_fma: pcm == Pcm::Avx2 && is_x86_feature_detected!("fma"),
                #[cfg(target_arch = "x86_64")]
                pcm,
                fast_loop,
            }
        }

        #[cfg(target_arch = "x86_64")]
        pub(super) fn uses_avx2_fma(self) -> bool {
            self.avx2_fma
        }

        pub(super) fn uses_fast_loop(self) -> bool {
            self.fast_loop
        }

        #[cfg(all(test, target_arch = "x86_64"))]
        pub(super) fn sse2() -> Self {
            Self {
                avx2_fma: false,
                pcm: Pcm::Sse2,
                fast_loop: xma_fast_loop_enabled(),
            }
        }

        pub(super) fn pcm(self, left: &[f32], right: Option<&[f32]>, out: &mut [i16]) {
            let channels = if right.is_some() { 2 } else { 1 };
            assert_eq!(out.len(), left.len() * channels);
            assert!(right.is_none_or(|r| r.len() == left.len()));
            #[cfg(target_arch = "x86_64")]
            let done = match self.pcm {
                Pcm::Scalar => 0,
                Pcm::Sse2 => pcm_blocks(left, right, out, pack_sse2),
                // SAFETY: select checked AVX2, which needs no FMA here.
                Pcm::Avx2 => unsafe { pcm_avx2(left, right, out) },
            };
            #[cfg(not(target_arch = "x86_64"))]
            let done = 0;
            for (i, dst) in out.chunks_exact_mut(channels).enumerate().skip(done) {
                dst[0] = super::to_i16(left[i]);
                if let Some(r) = right {
                    dst[1] = super::to_i16(r[i]);
                }
            }
        }

        /// Writes interleaved PCM directly into uninitialized spare capacity, initializing every
        /// element of `out` without forming `&mut [i16]` over uninitialized memory.
        pub(super) fn pcm_uninit(
            self,
            left: &[f32],
            right: Option<&[f32]>,
            out: &mut [MaybeUninit<i16>],
        ) {
            let channels = if right.is_some() { 2 } else { 1 };
            assert_eq!(out.len(), left.len() * channels);
            assert!(right.is_none_or(|r| r.len() == left.len()));
            #[cfg(target_arch = "x86_64")]
            let done = match self.pcm {
                Pcm::Scalar => 0,
                Pcm::Sse2 => pcm_blocks_uninit(left, right, out, pack_sse2),
                // SAFETY: select checked AVX2, which needs no FMA here.
                Pcm::Avx2 => unsafe { pcm_avx2_uninit(left, right, out) },
            };
            #[cfg(not(target_arch = "x86_64"))]
            let done = 0;
            for (i, dst) in out.chunks_exact_mut(channels).enumerate().skip(done) {
                dst[0].write(super::to_i16(left[i]));
                if let Some(r) = right {
                    dst[1].write(super::to_i16(r[i]));
                }
            }
        }

        pub(super) fn window_overlap(self, block: &mut [f32], window: &[f32]) {
            #[cfg(target_arch = "x86_64")]
            if self.avx2_fma {
                // SAFETY: same feature check as for the FFT.
                return unsafe { window_avx2(block, window) };
            }
            super::window_overlap(block, window);
        }
    }

    // Pack eight samples at a time. Interleave only after packing so stereo
    // lanes stay in frame order even across AVX2's 128-bit lane boundary.
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    fn pcm_blocks(
        left: &[f32],
        right: Option<&[f32]>,
        out: &mut [i16],
        pack: impl Fn(&[f32; 8]) -> __m128i,
    ) -> usize {
        let (left, _) = left.as_chunks::<8>();
        if let Some(right) = right {
            for ((l, r), dst) in left
                .iter()
                .zip(right.as_chunks::<8>().0)
                .zip(out.as_chunks_mut::<16>().0)
            {
                let (l, r) = (pack(l), pack(r));
                // SAFETY: the two unaligned stores cover exactly 16 samples.
                unsafe {
                    _mm_storeu_si128(dst.as_mut_ptr().cast(), _mm_unpacklo_epi16(l, r));
                    _mm_storeu_si128(dst.as_mut_ptr().add(8).cast(), _mm_unpackhi_epi16(l, r));
                }
            }
        } else {
            for (src, dst) in left.iter().zip(out.as_chunks_mut::<8>().0) {
                // SAFETY: dst contains eight samples, no alignment required.
                unsafe { _mm_storeu_si128(dst.as_mut_ptr().cast(), pack(src)) };
            }
        }
        left.len() * 8
    }

    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    fn pcm_blocks_uninit(
        left: &[f32],
        right: Option<&[f32]>,
        out: &mut [MaybeUninit<i16>],
        pack: impl Fn(&[f32; 8]) -> __m128i,
    ) -> usize {
        let (left, _) = left.as_chunks::<8>();
        if let Some(right) = right {
            for ((l, r), dst) in left
                .iter()
                .zip(right.as_chunks::<8>().0)
                .zip(out.as_chunks_mut::<16>().0)
            {
                let (l, r) = (pack(l), pack(r));
                let ptr = dst.as_mut_ptr().cast::<i16>();
                // SAFETY: `dst` has 16 `MaybeUninit<i16>` elements (32 bytes); the two unaligned
                // stores initialize all 16 elements via raw pointer without forming `&mut [i16]`.
                unsafe {
                    _mm_storeu_si128(ptr.cast(), _mm_unpacklo_epi16(l, r));
                    _mm_storeu_si128(ptr.add(8).cast(), _mm_unpackhi_epi16(l, r));
                }
            }
        } else {
            for (src, dst) in left.iter().zip(out.as_chunks_mut::<8>().0) {
                let ptr = dst.as_mut_ptr().cast::<i16>();
                // SAFETY: `dst` has 8 `MaybeUninit<i16>` elements (16 bytes); the unaligned store
                // initializes all 8 elements via raw pointer without forming `&mut [i16]`.
                unsafe { _mm_storeu_si128(ptr.cast(), pack(src)) };
            }
        }
        left.len() * 8
    }

    // Work in magnitudes. MAX with zero as the second operand maps NaN to
    // zero. Clamp at 32768, then let signed packing saturate positive 32768.
    // Compare the exact remainder instead of adding 0.5, which would round
    // the float immediately below 0.5 up to 1. Restore the sign last.
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    fn pack_sse2(src: &[f32; 8]) -> __m128i {
        // SAFETY: SSE2 is baseline and both loads fit in the eight floats.
        unsafe {
            let round = |x| {
                let abs = _mm_andnot_ps(_mm_set1_ps(-0.0), x);
                let scaled = _mm_mul_ps(abs, _mm_set1_ps(32768.0));
                let v = _mm_min_ps(_mm_max_ps(scaled, _mm_setzero_ps()), _mm_set1_ps(32768.0));
                let whole = _mm_cvttps_epi32(v);
                let frac = _mm_sub_ps(v, _mm_cvtepi32_ps(whole));
                let up = _mm_castps_si128(_mm_cmpge_ps(frac, _mm_set1_ps(0.5)));
                let rounded = _mm_sub_epi32(whole, up);
                let sign = _mm_srai_epi32::<31>(_mm_castps_si128(x));
                _mm_sub_epi32(_mm_xor_si128(rounded, sign), sign)
            };
            _mm_packs_epi32(
                round(_mm_loadu_ps(src.as_ptr())),
                round(_mm_loadu_ps(src.as_ptr().add(4))),
            )
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn pcm_avx2(left: &[f32], right: Option<&[f32]>, out: &mut [i16]) -> usize {
        pcm_blocks(left, right, out, |src| {
            // SAFETY: src contains eight floats, no alignment required.
            let x = unsafe { _mm256_loadu_ps(src.as_ptr()) };
            let abs = _mm256_andnot_ps(_mm256_set1_ps(-0.0), x);
            let scaled = _mm256_mul_ps(abs, _mm256_set1_ps(32768.0));
            let v = _mm256_min_ps(
                _mm256_max_ps(scaled, _mm256_setzero_ps()),
                _mm256_set1_ps(32768.0),
            );
            let whole = _mm256_cvttps_epi32(v);
            let frac = _mm256_sub_ps(v, _mm256_cvtepi32_ps(whole));
            let up = _mm256_castps_si256(_mm256_cmp_ps::<_CMP_GE_OQ>(frac, _mm256_set1_ps(0.5)));
            let rounded = _mm256_sub_epi32(whole, up);
            let sign = _mm256_srai_epi32::<31>(_mm256_castps_si256(x));
            let signed = _mm256_sub_epi32(_mm256_xor_si256(rounded, sign), sign);
            _mm_packs_epi32(
                _mm256_castsi256_si128(signed),
                _mm256_extracti128_si256::<1>(signed),
            )
        })
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn pcm_avx2_uninit(
        left: &[f32],
        right: Option<&[f32]>,
        out: &mut [MaybeUninit<i16>],
    ) -> usize {
        pcm_blocks_uninit(left, right, out, |src| {
            // SAFETY: src contains eight floats, no alignment required.
            let x = unsafe { _mm256_loadu_ps(src.as_ptr()) };
            let abs = _mm256_andnot_ps(_mm256_set1_ps(-0.0), x);
            let scaled = _mm256_mul_ps(abs, _mm256_set1_ps(32768.0));
            let v = _mm256_min_ps(
                _mm256_max_ps(scaled, _mm256_setzero_ps()),
                _mm256_set1_ps(32768.0),
            );
            let whole = _mm256_cvttps_epi32(v);
            let frac = _mm256_sub_ps(v, _mm256_cvtepi32_ps(whole));
            let up = _mm256_castps_si256(_mm256_cmp_ps::<_CMP_GE_OQ>(frac, _mm256_set1_ps(0.5)));
            let rounded = _mm256_sub_epi32(whole, up);
            let sign = _mm256_srai_epi32::<31>(_mm256_castps_si256(x));
            let signed = _mm256_sub_epi32(_mm256_xor_si256(rounded, sign), sign);
            _mm_packs_epi32(
                _mm256_castsi256_si128(signed),
                _mm256_extracti128_si256::<1>(signed),
            )
        })
    }

    /// Pointer-loop variant of [`imdct_avx2`] gated by `TEQUILA_XMA_FAST_LOOP` (default ON).
    /// Eliminates the 6-way `.chunks_exact_mut(4).zip(...)` late-stage iterator and slice-zipped
    /// stage-1/2 overhead while preserving exact scalar f64 rounding.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn imdct_avx2_fast(
        plan: &Rotations,
        input: &[f32],
        out: &mut [f32],
        scale: f32,
        re: &mut [f64],
        im: &mut [f64],
    ) {
        let n = input.len();
        let m = n / 2;
        assert!(
            n >= 16
                && m.is_power_of_two()
                && out.len() >= n
                && re.len() >= m
                && im.len() >= m
                && plan.pre_re.len() >= m
                && plan.pre_im.len() >= m
                && plan.post_re.len() >= m
                && plan.post_im.len() >= m
                && plan.reversed.len() >= m
                && plan.twiddle_re.len() >= m - 1
                && plan.twiddle_im.len() >= m - 1
        );
        let in_ptr = input.as_ptr();
        let pre_re_ptr = plan.pre_re.as_ptr();
        let pre_im_ptr = plan.pre_im.as_ptr();
        let rev_ptr = plan.reversed.as_ptr();

        let evens = _mm256_setr_epi32(0, 2, 4, 6, 0, 0, 0, 0);
        let odds = _mm256_setr_epi32(7, 5, 3, 1, 0, 0, 0, 0);
        let mut k = 0;
        while k < m {
            // SAFETY: `m` is a power of two >= 8 (`n = 2 * m`), `k + 4 <= m`, so `2 * k + 8 <= n`,
            // `n - 2 * k - 8` spans 8 elements in bounds, and `pre_{re,im}` have `>= m` elements.
            let (a, b, c, s) = unsafe {
                let front = _mm256_loadu_ps(in_ptr.add(2 * k));
                let back = _mm256_loadu_ps(in_ptr.add(n - 2 * k - 8));
                (
                    _mm256_cvtps_pd(_mm256_castps256_ps128(_mm256_permutevar8x32_ps(
                        front, evens,
                    ))),
                    _mm256_cvtps_pd(_mm256_castps256_ps128(_mm256_permutevar8x32_ps(back, odds))),
                    _mm256_loadu_pd(pre_re_ptr.add(k)),
                    _mm256_loadu_pd(pre_im_ptr.add(k)),
                )
            };
            let r = _mm256_sub_pd(_mm256_mul_pd(a, c), _mm256_mul_pd(b, s));
            let i = _mm256_add_pd(_mm256_mul_pd(a, s), _mm256_mul_pd(b, c));
            // SAFETY: `__m256d` contains four `f64` lanes in register order.
            let (r, i) = unsafe {
                (
                    std::mem::transmute::<__m256d, [f64; 4]>(r),
                    std::mem::transmute::<__m256d, [f64; 4]>(i),
                )
            };
            // SAFETY: `k + 4 <= m <= plan.reversed.len()`. Indexing `re`/`im` bounds-checks `to`.
            let (t0, t1, t2, t3) = unsafe {
                (
                    *rev_ptr.add(k),
                    *rev_ptr.add(k + 1),
                    *rev_ptr.add(k + 2),
                    *rev_ptr.add(k + 3),
                )
            };
            re[t0] = r[0];
            im[t0] = i[0];
            re[t1] = r[1];
            im[t1] = i[1];
            re[t2] = r[2];
            im[t2] = i[2];
            re[t3] = r[3];
            im[t3] = i[3];
            k += 4;
        }

        // Derive raw pointers strictly after pre-rotation slice indexing finishes so Stacked Borrows
        // provenance remains valid for all subsequent stages.
        let (re_ptr, im_ptr) = (re.as_mut_ptr(), im.as_mut_ptr());

        // Fuse the first two FFT stages (len = 2 and len = 4) with direct pointer arithmetic.
        // Use the cached twiddles even for the quarter turn, preserving scalar rounding near zero.
        let (cr0, ci0) = (plan.twiddle_re[1], plan.twiddle_im[1]);
        let (cr1, ci1) = (plan.twiddle_re[2], plan.twiddle_im[2]);
        let mut off = 0;
        while off < m {
            // SAFETY: `m` is a power of two >= 8 and `off + 4 <= m <= re.len(), im.len()`.
            unsafe {
                let rp = re_ptr.add(off);
                let ip = im_ptr.add(off);
                let (a0, a1, a2, a3) = (*rp, *rp.add(1), *rp.add(2), *rp.add(3));
                let (b0, b1, b2, b3) = (*ip, *ip.add(1), *ip.add(2), *ip.add(3));
                let (r0, r1, r2, r3) = (a0 + a1, a0 - a1, a2 + a3, a2 - a3);
                let (i0, i1, i2, i3) = (b0 + b1, b0 - b1, b2 + b3, b2 - b3);
                let (tr0, ti0) = (r2 * cr0 - i2 * ci0, r2 * ci0 + i2 * cr0);
                let (tr1, ti1) = (r3 * cr1 - i3 * ci1, r3 * ci1 + i3 * cr1);
                *rp = r0 + tr0;
                *rp.add(1) = r1 + tr1;
                *rp.add(2) = r0 - tr0;
                *rp.add(3) = r1 - tr1;
                *ip = i0 + ti0;
                *ip.add(1) = i1 + ti1;
                *ip.add(2) = i0 - ti0;
                *ip.add(3) = i1 - ti1;
            }
            off += 4;
        }

        // Late FFT stages (len = 8, 16, ..., m): direct pointer loop without 6-way zip overhead.
        let tw_re_all = plan.twiddle_re.as_ptr();
        let tw_im_all = plan.twiddle_im.as_ptr();
        let mut len = 8;
        while len <= m {
            let half = len / 2;
            // SAFETY: `(half - 1) + half = len - 1 <= m - 1 <= plan.twiddle_{re,im}.len()`.
            let (wr_ptr, wi_ptr) = unsafe { (tw_re_all.add(half - 1), tw_im_all.add(half - 1)) };
            let mut base = 0;
            while base < m {
                let mut j = 0;
                while j < half {
                    // SAFETY: `m` is a power of two >= 8, `len <= m`, `half >= 4` is a multiple of 4,
                    // `base + len <= m`, and `j + 4 <= half`. The upper and lower half 4-element
                    // windows `[base + j..+4]` and `[base + half + j..+4]` are disjoint and in bounds.
                    unsafe {
                        let ar_p = re_ptr.add(base + j);
                        let ai_p = im_ptr.add(base + j);
                        let br_p = ar_p.add(half);
                        let bi_p = ai_p.add(half);
                        let a = _mm256_loadu_pd(ar_p);
                        let b = _mm256_loadu_pd(ai_p);
                        let c = _mm256_loadu_pd(br_p);
                        let d = _mm256_loadu_pd(bi_p);
                        let r = _mm256_loadu_pd(wr_ptr.add(j));
                        let i = _mm256_loadu_pd(wi_ptr.add(j));
                        // Preserve exact scalar f64 rounding across multiply and add/sub.
                        let tr = _mm256_sub_pd(_mm256_mul_pd(c, r), _mm256_mul_pd(d, i));
                        let ti = _mm256_add_pd(_mm256_mul_pd(c, i), _mm256_mul_pd(d, r));
                        _mm256_storeu_pd(br_p, _mm256_sub_pd(a, tr));
                        _mm256_storeu_pd(bi_p, _mm256_sub_pd(b, ti));
                        _mm256_storeu_pd(ar_p, _mm256_add_pd(a, tr));
                        _mm256_storeu_pd(ai_p, _mm256_add_pd(b, ti));
                    }
                    j += 4;
                }
                base += len;
            }
            len <<= 1;
        }

        let gain = _mm_set1_ps(scale);
        let negate = _mm_set1_ps(-0.0);
        let even = _mm256_setr_epi32(-1, 0, -1, 0, -1, 0, -1, 0);
        let odd = _mm256_setr_epi32(0, -1, 0, -1, 0, -1, 0, -1);
        let order = _mm256_setr_epi32(0, 3, 1, 2, 2, 1, 3, 0);
        let post_re_ptr = plan.post_re.as_ptr();
        let post_im_ptr = plan.post_im.as_ptr();
        let out_ptr = out.as_mut_ptr();
        let mut k = 0;
        while k < m {
            // SAFETY: `k + 4 <= m`, four complex points give eight output positions in `out[..n]`.
            // Even and reversed odd maskstores write strictly disjoint samples.
            unsafe {
                let r = _mm256_loadu_pd(re_ptr.add(k));
                let i = _mm256_loadu_pd(im_ptr.add(k));
                let c = _mm256_loadu_pd(post_re_ptr.add(k));
                let s = _mm256_loadu_pd(post_im_ptr.add(k));
                let wr = _mm256_sub_pd(_mm256_mul_pd(r, c), _mm256_mul_pd(i, s));
                let wi = _mm256_add_pd(_mm256_mul_pd(r, s), _mm256_mul_pd(i, c));
                let lo = _mm_mul_ps(_mm_xor_ps(negate, _mm256_cvtpd_ps(wi)), gain);
                let hi = _mm_mul_ps(_mm256_cvtpd_ps(wr), gain);
                let asc = _mm256_permutevar8x32_ps(_mm256_castps128_ps256(lo), order);
                let desc = _mm256_permutevar8x32_ps(_mm256_castps128_ps256(hi), order);
                _mm256_maskstore_ps(out_ptr.add(2 * k), even, asc);
                _mm256_maskstore_ps(out_ptr.add(n - 2 * k - 8), odd, desc);
            }
            k += 4;
        }
    }

    // Adapted from larp-more-better v0.6.3, GPL-3.0-or-later.
    // Keep the scalar f64 twiddles and separate rounding of products and
    // sums. Narrow only at the original conversion to f32 before scaling.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn imdct_avx2(
        plan: &Rotations,
        input: &[f32],
        out: &mut [f32],
        scale: f32,
        re: &mut [f64],
        im: &mut [f64],
    ) {
        let n = input.len();
        let m = n / 2;
        debug_assert_eq!(plan.reversed.len(), m);
        let evens = _mm256_setr_epi32(0, 2, 4, 6, 0, 0, 0, 0);
        let odds = _mm256_setr_epi32(7, 5, 3, 1, 0, 0, 0, 0);
        for k in (0..m).step_by(4) {
            // SAFETY: each group spans eight inputs and four twiddles.
            let (a, b, c, s) = unsafe {
                let front = _mm256_loadu_ps(input.as_ptr().add(2 * k));
                let back = _mm256_loadu_ps(input.as_ptr().add(n - 2 * k - 8));
                (
                    _mm256_cvtps_pd(_mm256_castps256_ps128(_mm256_permutevar8x32_ps(
                        front, evens,
                    ))),
                    _mm256_cvtps_pd(_mm256_castps256_ps128(_mm256_permutevar8x32_ps(back, odds))),
                    _mm256_loadu_pd(plan.pre_re.as_ptr().add(k)),
                    _mm256_loadu_pd(plan.pre_im.as_ptr().add(k)),
                )
            };
            let r = _mm256_sub_pd(_mm256_mul_pd(a, c), _mm256_mul_pd(b, s));
            let i = _mm256_add_pd(_mm256_mul_pd(a, s), _mm256_mul_pd(b, c));
            // SAFETY: __m256d contains four f64 lanes, in register order.
            let (r, i) = unsafe {
                (
                    std::mem::transmute::<__m256d, [f64; 4]>(r),
                    std::mem::transmute::<__m256d, [f64; 4]>(i),
                )
            };
            for (lane, &to) in plan.reversed[k..k + 4].iter().enumerate() {
                re[to] = r[lane];
                im[to] = i[lane];
            }
        }
        // Fuse the first two FFT stages. Use the cached twiddles even
        // for the quarter turn, preserving the scalar result near zero.
        let (cr0, ci0) = (plan.twiddle_re[1], plan.twiddle_im[1]);
        let (cr1, ci1) = (plan.twiddle_re[2], plan.twiddle_im[2]);
        for (r, i) in re.chunks_exact_mut(4).zip(im.chunks_exact_mut(4)) {
            let (r0, r1, r2, r3) = (r[0] + r[1], r[0] - r[1], r[2] + r[3], r[2] - r[3]);
            let (i0, i1, i2, i3) = (i[0] + i[1], i[0] - i[1], i[2] + i[3], i[2] - i[3]);
            let (tr0, ti0) = (r2 * cr0 - i2 * ci0, r2 * ci0 + i2 * cr0);
            let (tr1, ti1) = (r3 * cr1 - i3 * ci1, r3 * ci1 + i3 * cr1);
            r.copy_from_slice(&[r0 + tr0, r1 + tr1, r0 - tr0, r1 - tr1]);
            i.copy_from_slice(&[i0 + ti0, i1 + ti1, i0 - ti0, i1 - ti1]);
        }
        plan.late_stages(re, im, |ar, ai, br, bi, wr, wi| {
            for (((((ar, ai), br), bi), wr), wi) in ar
                .chunks_exact_mut(4)
                .zip(ai.chunks_exact_mut(4))
                .zip(br.chunks_exact_mut(4))
                .zip(bi.chunks_exact_mut(4))
                .zip(wr.chunks_exact(4))
                .zip(wi.chunks_exact(4))
            {
                // SAFETY: each chunk contains exactly four doubles, and
                // the mutable halves are disjoint. No alignment required.
                unsafe {
                    let a = _mm256_loadu_pd(ar.as_ptr());
                    let b = _mm256_loadu_pd(ai.as_ptr());
                    let c = _mm256_loadu_pd(br.as_ptr());
                    let d = _mm256_loadu_pd(bi.as_ptr());
                    let r = _mm256_loadu_pd(wr.as_ptr());
                    let i = _mm256_loadu_pd(wi.as_ptr());
                    // Preserve exact scalar f64 rounding across multiply and add/sub.
                    let tr = _mm256_sub_pd(_mm256_mul_pd(c, r), _mm256_mul_pd(d, i));
                    let ti = _mm256_add_pd(_mm256_mul_pd(c, i), _mm256_mul_pd(d, r));
                    _mm256_storeu_pd(br.as_mut_ptr(), _mm256_sub_pd(a, tr));
                    _mm256_storeu_pd(bi.as_mut_ptr(), _mm256_sub_pd(b, ti));
                    _mm256_storeu_pd(ar.as_mut_ptr(), _mm256_add_pd(a, tr));
                    _mm256_storeu_pd(ai.as_mut_ptr(), _mm256_add_pd(b, ti));
                }
            }
        });

        let gain = _mm_set1_ps(scale);
        let negate = _mm_set1_ps(-0.0);
        let even = _mm256_setr_epi32(-1, 0, -1, 0, -1, 0, -1, 0);
        let odd = _mm256_setr_epi32(0, -1, 0, -1, 0, -1, 0, -1);
        let order = _mm256_setr_epi32(0, 3, 1, 2, 2, 1, 3, 0);
        for k in (0..m).step_by(4) {
            // SAFETY: four complex points give eight output positions.
            // Even and reversed odd stores write disjoint samples.
            unsafe {
                let r = _mm256_loadu_pd(re.as_ptr().add(k));
                let i = _mm256_loadu_pd(im.as_ptr().add(k));
                let c = _mm256_loadu_pd(plan.post_re.as_ptr().add(k));
                let s = _mm256_loadu_pd(plan.post_im.as_ptr().add(k));
                let wr = _mm256_sub_pd(_mm256_mul_pd(r, c), _mm256_mul_pd(i, s));
                let wi = _mm256_add_pd(_mm256_mul_pd(r, s), _mm256_mul_pd(i, c));
                let lo = _mm_mul_ps(_mm_xor_ps(negate, _mm256_cvtpd_ps(wi)), gain);
                let hi = _mm_mul_ps(_mm256_cvtpd_ps(wr), gain);
                let asc = _mm256_permutevar8x32_ps(_mm256_castps128_ps256(lo), order);
                let desc = _mm256_permutevar8x32_ps(_mm256_castps128_ps256(hi), order);
                _mm256_maskstore_ps(out.as_mut_ptr().add(2 * k), even, asc);
                _mm256_maskstore_ps(out.as_mut_ptr().add(n - 2 * k - 8), odd, desc);
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn window_avx2(block: &mut [f32], window: &[f32]) {
        let half = block.len() / 2;
        let (left, right) = block[..2 * half].split_at_mut(half);
        let (wl, wr) = window[..2 * half].split_at(half);
        let reverse = _mm256_setr_epi32(7, 6, 5, 4, 3, 2, 1, 0);
        for (((l, r), wi), wj) in left
            .chunks_exact_mut(8)
            .zip(right.rchunks_exact_mut(8))
            .zip(wl.chunks_exact(8))
            .zip(wr.rchunks_exact(8))
        {
            // SAFETY: four full eight-float chunks, disjoint outputs,
            // unaligned loads and stores. Read both sides before writing.
            unsafe {
                let a = _mm256_loadu_ps(l.as_ptr());
                let b = _mm256_permutevar8x32_ps(_mm256_loadu_ps(r.as_ptr()), reverse);
                let i = _mm256_loadu_ps(wi.as_ptr());
                let j = _mm256_permutevar8x32_ps(_mm256_loadu_ps(wj.as_ptr()), reverse);
                // Preserve scalar f32 rounding immediately before PCM conversion.
                let lo = _mm256_sub_ps(_mm256_mul_ps(a, j), _mm256_mul_ps(b, i));
                let hi = _mm256_add_ps(_mm256_mul_ps(a, i), _mm256_mul_ps(b, j));
                _mm256_storeu_ps(l.as_mut_ptr(), lo);
                _mm256_storeu_ps(r.as_mut_ptr(), _mm256_permutevar8x32_ps(hi, reverse));
            }
        }
        // Unpaired last samples stay untouched, just as in the scalar path.
        if !half.is_multiple_of(8) {
            let done = half / 8 * 8;
            let middle = done..2 * half - done;
            super::window_overlap(&mut block[middle.clone()], &window[middle]);
        }
    }
}

/// `ff_sine_windows`: the rising half of a sine window of length `n`.
fn sine_window(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| ((i as f64 + 0.5) * std::f64::consts::PI / (2.0 * n as f64)).sin() as f32)
        .collect()
}

// The frame decoder.

#[derive(Clone)]
struct Channel {
    prev_block_len: usize,
    transmit_coefs: bool,
    num_subframes: usize,
    subframe_len: [usize; MAX_SUBFRAMES],
    cur_subframe: usize,
    decoded_samples: usize,
    quant_step: i32,
    reuse_sf: bool,
    scale_factor_step: i32,
    max_scale_factor: i32,
    saved_scale_factors: [[i32; MAX_BANDS]; 2],
    scale_factor_idx: usize,
    /// Which of the two saved sets is in use for this subframe.
    scale_factors: usize,
    table_idx: usize,
    num_vec_coeffs: usize,
    coeffs: [f32; FRAME_SAMPLES],
    /// The frame's output, then half a frame of overlap for the next one.
    out: [f32; FRAME_SAMPLES + FRAME_SAMPLES / 2],
}

impl Channel {
    fn new() -> Self {
        Channel {
            prev_block_len: FRAME_SAMPLES,
            transmit_coefs: false,
            num_subframes: 0,
            subframe_len: [0; MAX_SUBFRAMES],
            cur_subframe: 0,
            decoded_samples: 0,
            quant_step: 0,
            reuse_sf: false,
            scale_factor_step: 1,
            max_scale_factor: 0,
            saved_scale_factors: [[0; MAX_BANDS]; 2],
            scale_factor_idx: 0,
            scale_factors: 0,
            table_idx: 0,
            num_vec_coeffs: 0,
            coeffs: [0.0; FRAME_SAMPLES],
            out: [0.0; FRAME_SAMPLES + FRAME_SAMPLES / 2],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BandLayout {
    num_sfb: [usize; BLOCK_SIZES],
    sfb_offsets: [[usize; MAX_BANDS + 1]; BLOCK_SIZES],
    sf_offsets: [[[usize; MAX_BANDS]; BLOCK_SIZES]; BLOCK_SIZES],
}

impl BandLayout {
    fn quantize_rate(sample_rate: u32) -> usize {
        match sample_rate {
            r if r > 44_100 => 48_000,
            r if r > 32_000 => 44_100,
            r if r > 24_000 => 32_000,
            _ => 24_000,
        }
    }

    fn compute(rate: usize) -> Self {
        let mut sfb_offsets = [[0usize; MAX_BANDS + 1]; BLOCK_SIZES];
        let mut num_sfb = [0usize; BLOCK_SIZES];
        for i in 0..BLOCK_SIZES {
            let subframe_len = FRAME_SAMPLES >> i;
            let offsets = &mut sfb_offsets[i];
            let mut band = 1;
            for &freq in CRITICAL_FREQ.iter().take(MAX_BANDS - 1) {
                if offsets[band - 1] >= subframe_len {
                    break;
                }
                let offset = ((subframe_len * 2 * freq as usize) / rate + 2) & !3;
                if offset > offsets[band - 1] {
                    offsets[band] = offset;
                    band += 1;
                }
                if offset >= subframe_len {
                    break;
                }
            }
            offsets[band - 1] = subframe_len;
            num_sfb[i] = band - 1;
        }
        let mut sf_offsets = [[[0usize; MAX_BANDS]; BLOCK_SIZES]; BLOCK_SIZES];
        for i in 0..BLOCK_SIZES {
            for b in 0..num_sfb[i] {
                let offset = ((sfb_offsets[i][b] + sfb_offsets[i][b + 1] - 1) << i) >> 1;
                for x in 0..BLOCK_SIZES {
                    let mut v = 0;
                    while v + 1 < MAX_BANDS && (sfb_offsets[x][v + 1] << x) < offset {
                        v += 1;
                    }
                    sf_offsets[i][x][b] = v;
                }
            }
        }
        Self {
            num_sfb,
            sfb_offsets,
            sf_offsets,
        }
    }

    fn for_rate(sample_rate: u32) -> &'static Self {
        static LAYOUTS: OnceLock<[BandLayout; 4]> = OnceLock::new();
        let layouts = LAYOUTS.get_or_init(|| {
            [
                Self::compute(24_000),
                Self::compute(32_000),
                Self::compute(44_100),
                Self::compute(48_000),
            ]
        });
        let idx = match sample_rate {
            r if r > 44_100 => 3,
            r if r > 32_000 => 2,
            r if r > 24_000 => 1,
            _ => 0,
        };
        &layouts[idx]
    }
}

#[derive(Clone)]
enum BandLayoutStorage {
    Static(&'static BandLayout),
    Owned(Box<BandLayout>),
}

impl BandLayoutStorage {
    #[inline(always)]
    fn get(&self) -> &BandLayout {
        match self {
            Self::Static(layout) => layout,
            Self::Owned(layout) => layout,
        }
    }
}

/// Decodes the frames of one mono or stereo stream.
#[derive(Clone)]
pub struct Decoder {
    kernels: Kernels,
    channels: usize,
    bands: BandLayoutStorage,
    ch: [Channel; 2],
    scratch: Option<Box<ImdctScratch>>,
    // Per subframe.
    subframe_len: usize,
    channels_for_cur_subframe: usize,
    channel_indexes: [usize; 2],
    num_bands: usize,
    table_idx: usize,
    esc_len: u32,
    transmit_num_vec_coeffs: bool,
    transform: bool,
    transform_band: [bool; MAX_BANDS],
    parsed_all_subframes: bool,
}

/// What the decoder needs from the stream format: the channel count and
/// the sample rate, which sets the scale factor band layout.
impl Decoder {
    pub fn new(channels: usize, sample_rate: u32) -> Decoder {
        Self::new_with_pool(channels, sample_rate, xma_pool_enabled())
    }

    fn new_with_pool(channels: usize, sample_rate: u32, pooled: bool) -> Decoder {
        // Build the shared tables before the first decode. With the voice's
        // preallocated packet and PCM buffers, even the first frame needs
        // no heap allocation, including after a seek or a block-size change.
        codes();
        rotations();
        windows();
        let channels = channels.clamp(1, 2);
        let bands = if pooled {
            PooledImdctScratch::warm();
            BandLayoutStorage::Static(BandLayout::for_rate(sample_rate))
        } else {
            BandLayoutStorage::Owned(Box::new(BandLayout::compute(
                BandLayout::quantize_rate(sample_rate),
            )))
        };
        let scratch = if pooled {
            None
        } else {
            Some(Box::new(ImdctScratch::new()))
        };
        Decoder {
            kernels: Kernels::configured(),
            channels,
            bands,
            ch: [Channel::new(), Channel::new()],
            scratch,
            subframe_len: FRAME_SAMPLES,
            channels_for_cur_subframe: 0,
            channel_indexes: [0, 1],
            num_bands: 0,
            table_idx: 0,
            esc_len: 0,
            transmit_num_vec_coeffs: false,
            transform: false,
            transform_band: [false; MAX_BANDS],
            parsed_all_subframes: false,
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Forgets the overlap with earlier frames (a new stream or a seek).
    pub fn reset(&mut self) {
        self.ch = [Channel::new(), Channel::new()];
    }

    /// Decodes one frame (`frame.data`, `frame.bits`) and appends
    /// `FRAME_SAMPLES` interleaved samples per channel to `out`.
    pub fn decode(&mut self, data: &[u8], bits: usize, out: &mut Vec<i16>) -> Result<(), Error> {
        let mut b = Bits::new(data, bits);
        let len = b.read(LENGTH_BITS) as usize;
        let result = self.frame(&mut b, len);
        if result.is_err() {
            // Whatever the frame held is lost; keep the stream's timing.
            for c in 0..self.channels {
                self.ch[c].out = [0.0; FRAME_SAMPLES + FRAME_SAMPLES / 2];
            }
        }
        self.append_pcm(out, FRAME_SAMPLES);
        for c in 0..self.channels {
            self.ch[c].out.copy_within(FRAME_SAMPLES.., 0);
        }
        result
    }

    /// The overlap left after the last frame, then silence: half a frame of
    /// samples per channel.
    pub fn flush(&mut self, out: &mut Vec<i16>) {
        self.append_pcm(out, FRAME_SAMPLES / 2);
        self.reset();
    }

    fn append_pcm(&self, out: &mut Vec<i16>, samples: usize) {
        let start = out.len();
        let needed = samples * self.channels;
        let right = (self.channels == 2).then(|| &self.ch[1].out[..samples]);
        if self.kernels.uses_fast_loop() {
            out.reserve(needed);
            let spare = &mut out.spare_capacity_mut()[..needed];
            self.kernels
                .pcm_uninit(&self.ch[0].out[..samples], right, spare);
            // SAFETY: `reserve(needed)` ensured capacity >= `start + needed`, and `pcm_uninit`
            // initialized every element of `spare[..needed]`.
            unsafe { out.set_len(start + needed) };
        } else {
            // Grow once for the entire interleaved frame, including on errors.
            out.resize(start + needed, 0);
            self.kernels
                .pcm(&self.ch[0].out[..samples], right, &mut out[start..]);
        }
    }

    fn frame(&mut self, b: &mut Bits, len: usize) -> Result<(), Error> {
        self.tile_header(b)?;
        // Post-processing transform.
        if self.channels > 1 && b.bit() && b.bit() {
            b.read((self.channels * self.channels * 4) as u32);
        }
        // Dynamic range compression gain, unused.
        b.read(8);
        if b.bit() {
            // Trim at start and end, which only WMA Pro files apply.
            if b.bit() {
                b.read(log2(FRAME_SAMPLES * 2));
            }
            if b.bit() {
                b.read(log2(FRAME_SAMPLES * 2));
            }
        }
        self.parsed_all_subframes = false;
        for c in 0..self.channels {
            let ch = &mut self.ch[c];
            ch.decoded_samples = 0;
            ch.cur_subframe = 0;
            ch.reuse_sf = false;
        }
        while !self.parsed_all_subframes {
            self.subframe(b)?;
        }
        // FFmpeg flags `len != consumed + 2` but keeps the samples; so do we.
        if b.overread() || b.consumed() > len {
            return Err(Error("frame overread"));
        }
        Ok(())
    }

    fn subframe_length(&self, b: &mut Bits, offset: usize) -> Result<usize, Error> {
        if offset == FRAME_SAMPLES - MIN_SUBFRAME {
            return Ok(MIN_SUBFRAME);
        }
        // Four subframe sizes: a 1-bit "not maximal", then 1 bit of shift.
        let shift = if b.bit() { 1 + b.read(1) } else { 0 };
        let len = FRAME_SAMPLES >> shift;
        if len < MIN_SUBFRAME {
            return Err(Error("subframe length"));
        }
        Ok(len)
    }

    fn tile_header(&mut self, b: &mut Bits) -> Result<(), Error> {
        let mut num_samples = [0usize; 2];
        let mut contains = [false; 2];
        let mut channels_for_cur_subframe = self.channels;
        let mut min_channel_len = 0;
        for c in 0..self.channels {
            self.ch[c].num_subframes = 0;
        }
        let fixed = b.bit();
        loop {
            for c in 0..self.channels {
                contains[c] = num_samples[c] == min_channel_len
                    && (fixed
                        || channels_for_cur_subframe == 1
                        || min_channel_len == FRAME_SAMPLES - MIN_SUBFRAME
                        || b.bit());
            }
            let subframe_len = self.subframe_length(b, min_channel_len)?;
            min_channel_len += subframe_len;
            for c in 0..self.channels {
                let ch = &mut self.ch[c];
                if contains[c] {
                    if ch.num_subframes >= MAX_SUBFRAMES {
                        return Err(Error("too many subframes"));
                    }
                    ch.subframe_len[ch.num_subframes] = subframe_len;
                    num_samples[c] += subframe_len;
                    ch.num_subframes += 1;
                    if num_samples[c] > FRAME_SAMPLES {
                        return Err(Error("channel longer than a frame"));
                    }
                } else if num_samples[c] <= min_channel_len {
                    if num_samples[c] < min_channel_len {
                        channels_for_cur_subframe = 0;
                        min_channel_len = num_samples[c];
                    }
                    channels_for_cur_subframe += 1;
                }
            }
            if min_channel_len >= FRAME_SAMPLES || b.overread() {
                break;
            }
        }
        if b.overread() {
            return Err(Error("tile header"));
        }
        Ok(())
    }

    fn channel_transform(&mut self, b: &mut Bits) -> Result<(), Error> {
        self.transform = false;
        if self.channels == 1 {
            return Ok(());
        }
        if b.bit() {
            return Err(Error("channel transform bit"));
        }
        // One group holding every channel of the subframe.
        if self.channels_for_cur_subframe == 2 {
            if b.bit() {
                if b.bit() {
                    return Err(Error("channel transform type"));
                }
            } else {
                self.transform = true;
            }
        }
        if self.transform {
            if !b.bit() {
                for i in 0..self.num_bands {
                    self.transform_band[i] = b.bit();
                }
            } else {
                self.transform_band = [true; MAX_BANDS];
            }
        }
        Ok(())
    }

    fn coefficients(&mut self, b: &mut Bits, c: usize) -> Result<(), Error> {
        let codes = codes();
        let table = b.bit() as usize;
        let (run, level): (&[u16], &[f32]) = if table == 1 {
            (&COEF1_RUN, &COEF1_LEVEL)
        } else {
            (&COEF0_RUN, &COEF0_LEVEL)
        };
        let subframe_len = self.subframe_len;
        let ch = &mut self.ch[c];
        let mut rl_mode = false;
        let mut cur = 0;
        let mut num_zeros = 0;
        while (self.transmit_num_vec_coeffs || !rl_mode) && cur + 3 < ch.num_vec_coeffs {
            let mut vals = [0u32; 4];
            let idx = codes.vec4.read(b);
            if idx < 0 {
                for i in (0..4).step_by(2) {
                    let idx = codes.vec2.read(b);
                    if idx < 0 {
                        for v in &mut vals[i..i + 2] {
                            let mut x = codes.vec1.read(b) as u32;
                            if x as usize == VEC1.len() - 1 {
                                x += large_value(b);
                            }
                            *v = x;
                        }
                    } else {
                        vals[i] = (idx >> 4) as u32;
                        vals[i + 1] = (idx & 0xf) as u32;
                    }
                }
            } else {
                vals = [
                    (idx >> 12) as u32,
                    ((idx >> 8) & 0xf) as u32,
                    ((idx >> 4) & 0xf) as u32,
                    (idx & 0xf) as u32,
                ];
            }
            for v in vals {
                if v != 0 {
                    let negative = !b.bit();
                    ch.coeffs[cur] = if negative { -(v as f32) } else { v as f32 };
                    num_zeros = 0;
                } else {
                    ch.coeffs[cur] = 0.0;
                    num_zeros += 1;
                    rl_mode |= num_zeros > subframe_len >> 8;
                }
                cur += 1;
            }
            if b.overread() {
                return Err(Error("vector coefficients"));
            }
        }
        if cur < subframe_len {
            ch.coeffs[cur..subframe_len].fill(0.0);
            // `ff_wma_run_level_decode`, version 1.
            let mask = subframe_len - 1;
            let mut offset = cur;
            while offset < subframe_len {
                let code = codes.coef[table].read(b);
                if code > 1 {
                    offset += run[code as usize] as usize;
                    let negative = !b.bit();
                    let v = level[code as usize];
                    ch.coeffs[offset & mask] = if negative { -v } else { v };
                } else if code == 1 {
                    break;
                } else {
                    let value = large_value(b) as i32;
                    if b.bit() {
                        if b.bit() {
                            if b.bit() {
                                // A broken escape ends the channel's
                                // coefficients, as in FFmpeg.
                                break;
                            }
                            offset += b.read(self.esc_len) as usize + 4;
                        } else {
                            offset += b.read(2) as usize + 1;
                        }
                    }
                    let negative = !b.bit();
                    ch.coeffs[offset & mask] = if negative { -value } else { value } as f32;
                }
                if b.overread() {
                    return Err(Error("run level coefficients"));
                }
                offset += 1;
            }
        }
        Ok(())
    }

    fn scale_factors(&mut self, b: &mut Bits) -> Result<(), Error> {
        let codes = codes();
        let layout = self.bands.get();
        for i in 0..self.channels_for_cur_subframe {
            let c = self.channel_indexes[i];
            let sf_offsets = &layout.sf_offsets[self.table_idx][self.ch[c].table_idx];
            let ch = &mut self.ch[c];
            let target = 1 - ch.scale_factor_idx;
            ch.scale_factors = target;
            if ch.reuse_sf {
                let from = ch.saved_scale_factors[ch.scale_factor_idx];
                for (sf, &offset) in ch.saved_scale_factors[target]
                    .iter_mut()
                    .zip(sf_offsets)
                    .take(self.num_bands)
                {
                    *sf = from[offset];
                }
            }
            if ch.cur_subframe == 0 || b.bit() {
                if !ch.reuse_sf {
                    ch.scale_factor_step = b.read(2) as i32 + 1;
                    let mut val = 45 / ch.scale_factor_step;
                    for band in 0..self.num_bands {
                        val += codes.scale.read(b);
                        ch.saved_scale_factors[target][band] = val;
                    }
                } else {
                    let mut band = 0;
                    while band < self.num_bands {
                        let idx = codes.scale_rl.read(b);
                        let (skip, val, negative) = match idx {
                            0 => {
                                let code = b.read(14);
                                ((code & 0x3f) >> 1, (code >> 6) as i32, code & 1 == 0)
                            }
                            1 => break,
                            _ => (
                                SCALE_RL_RUN[idx as usize] as u32,
                                SCALE_RL_LEVEL[idx as usize] as i32,
                                !b.bit(),
                            ),
                        };
                        band += skip as usize;
                        if band >= self.num_bands {
                            return Err(Error("scale factor run"));
                        }
                        ch.saved_scale_factors[target][band] += if negative { -val } else { val };
                        band += 1;
                    }
                }
                ch.scale_factor_idx = target;
                ch.table_idx = self.table_idx;
                ch.reuse_sf = true;
            }
            let sf = &ch.saved_scale_factors[ch.scale_factors][..self.num_bands];
            ch.max_scale_factor = sf.iter().copied().max().unwrap_or(0);
        }
        Ok(())
    }

    fn subframe(&mut self, b: &mut Bits) -> Result<(), Error> {
        let mut offset = FRAME_SAMPLES;
        let mut subframe_len = FRAME_SAMPLES;
        let mut total_samples = FRAME_SAMPLES * self.channels;
        for c in 0..self.channels {
            let ch = &self.ch[c];
            if offset > ch.decoded_samples {
                offset = ch.decoded_samples;
                subframe_len = ch.subframe_len[ch.cur_subframe.min(MAX_SUBFRAMES - 1)];
            }
        }
        self.channels_for_cur_subframe = 0;
        for c in 0..self.channels {
            let ch = &mut self.ch[c];
            total_samples -= ch.decoded_samples;
            if offset == ch.decoded_samples
                && ch.cur_subframe < ch.num_subframes
                && subframe_len == ch.subframe_len[ch.cur_subframe]
            {
                total_samples -= subframe_len;
                ch.decoded_samples += subframe_len;
                self.channel_indexes[self.channels_for_cur_subframe] = c;
                self.channels_for_cur_subframe += 1;
            }
        }
        if self.channels_for_cur_subframe == 0 {
            return Err(Error("no channel in subframe"));
        }
        if total_samples == 0 {
            self.parsed_all_subframes = true;
        }
        self.table_idx = log2(FRAME_SAMPLES / subframe_len) as usize;
        self.num_bands = self.bands.get().num_sfb[self.table_idx];
        self.subframe_len = subframe_len;
        self.esc_len = log2(subframe_len - 1) + 1;

        // Extended header: fill bits.
        if b.bit() {
            let mut fill = b.read(2) as usize;
            if fill == 0 {
                let len = b.read(4);
                fill = b.read(len) as usize + 1;
            }
            b.skip(fill);
        }
        if b.bit() {
            return Err(Error("reserved bit"));
        }
        self.channel_transform(b)?;

        let mut transmit_coeffs = false;
        for i in 0..self.channels_for_cur_subframe {
            let c = self.channel_indexes[i];
            self.ch[c].transmit_coefs = b.bit();
            transmit_coeffs |= self.ch[c].transmit_coefs;
        }
        if transmit_coeffs {
            self.transmit_num_vec_coeffs = b.bit();
            if self.transmit_num_vec_coeffs {
                let num_bits = log2(subframe_len.div_ceil(4)) + 1;
                for i in 0..self.channels_for_cur_subframe {
                    let c = self.channel_indexes[i];
                    let n = (b.read(num_bits) << 2) as usize;
                    if n > subframe_len {
                        return Err(Error("vector coefficient count"));
                    }
                    self.ch[c].num_vec_coeffs = n;
                }
            } else {
                for i in 0..self.channels_for_cur_subframe {
                    self.ch[self.channel_indexes[i]].num_vec_coeffs = subframe_len;
                }
            }
            // Quantisation step (16-bit samples: 90 * 16 >> 4).
            let mut quant_step = 90;
            let step = b.signed(6);
            quant_step += step;
            if step == -32 || step == 31 {
                let negative = step == -32;
                let mut quant = 0;
                while b.consumed() + 5 <= b.end {
                    let ext = b.read(5) as i32;
                    quant += ext;
                    if ext != 31 {
                        break;
                    }
                }
                quant_step += if negative { -quant } else { quant };
            }
            if self.channels_for_cur_subframe == 1 {
                self.ch[self.channel_indexes[0]].quant_step = quant_step;
            } else {
                let modifier_len = b.read(3);
                for i in 0..self.channels_for_cur_subframe {
                    let c = self.channel_indexes[i];
                    self.ch[c].quant_step = quant_step;
                    if b.bit() {
                        self.ch[c].quant_step += if modifier_len > 0 {
                            b.read(modifier_len) as i32 + 1
                        } else {
                            1
                        };
                    }
                }
            }
            self.scale_factors(b)?;
        }

        for i in 0..self.channels_for_cur_subframe {
            let c = self.channel_indexes[i];
            if self.ch[c].transmit_coefs && b.consumed() < b.end {
                self.coefficients(b, c)?;
            } else {
                self.ch[c].coeffs[..subframe_len].fill(0.0);
            }
        }

        // Where this subframe's samples go in the channel output.
        let at = offset + FRAME_SAMPLES / 2;
        if transmit_coeffs {
            self.inverse_channel_transform();
            // Output in [-1, 1] for 16-bit streams.
            let scale = 2.0 / subframe_len as f32 / 32768.0;
            let sfb = &self.bands.get().sfb_offsets[self.table_idx];
            let quants = quant_table();
            let mut pooled_scratch = self.scratch.is_none().then(PooledImdctScratch::acquire);
            let scratch = match (&mut self.scratch, &mut pooled_scratch) {
                (Some(owned), _) => owned.as_mut(),
                (None, Some(pooled)) => pooled.as_mut(),
                (None, None) => unreachable!("either owned or pooled scratch is active"),
            };
            for i in 0..self.channels_for_cur_subframe {
                let ch = &mut self.ch[self.channel_indexes[i]];
                let sf = ch.saved_scale_factors[ch.scale_factors];
                for band in 0..self.num_bands {
                    let end = sfb[band + 1].min(subframe_len);
                    let exp =
                        ch.quant_step - (ch.max_scale_factor - sf[band]) * ch.scale_factor_step;
                    let qi = exp - QUANT_MIN;
                    let quant = if qi >= 0 && (qi as usize) < QUANT_LEN {
                        quants[qi as usize]
                    } else {
                        10f32.powf(exp as f32 / 20.0)
                    };
                    // The next subframe replaces these coefficients. Scale
                    // in place instead of clearing a temporary for each one.
                    for c in &mut ch.coeffs[sfb[band]..end] {
                        *c *= quant;
                    }
                }
                imdct_half(
                    &ch.coeffs[..subframe_len],
                    &mut ch.out[at..at + subframe_len],
                    scale,
                    self.kernels,
                    scratch,
                );
            }
        } else {
            for i in 0..self.channels_for_cur_subframe {
                self.ch[self.channel_indexes[i]].out[at..at + subframe_len].fill(0.0);
            }
        }

        // Window and overlap-add with the previous block.
        for i in 0..self.channels_for_cur_subframe {
            let ch = &mut self.ch[self.channel_indexes[i]];
            let mut winlen = ch.prev_block_len;
            let mut start = at - winlen / 2;
            if subframe_len < winlen {
                start += (winlen - subframe_len) / 2;
                winlen = subframe_len;
            }
            self.kernels.window_overlap(
                &mut ch.out[start..start + winlen],
                &windows()[log2(winlen) as usize - 7],
            );
            ch.prev_block_len = subframe_len;
        }

        for i in 0..self.channels_for_cur_subframe {
            let ch = &mut self.ch[self.channel_indexes[i]];
            if ch.cur_subframe >= ch.num_subframes {
                return Err(Error("subframe overrun"));
            }
            ch.cur_subframe += 1;
        }
        if b.overread() {
            return Err(Error("subframe overread"));
        }
        Ok(())
    }

    fn inverse_channel_transform(&mut self) {
        if !self.transform || self.channels_for_cur_subframe != 2 {
            return;
        }
        let sfb = &self.bands.get().sfb_offsets[self.table_idx];
        let [a, b] = &mut self.ch;
        for band in 0..self.num_bands {
            let range = sfb[band]..sfb[band + 1].min(self.subframe_len);
            if self.transform_band[band] {
                for y in range {
                    let (l, r) = (a.coeffs[y], b.coeffs[y]);
                    (a.coeffs[y], b.coeffs[y]) = (l - r, l + r);
                }
            } else {
                for y in range {
                    a.coeffs[y] *= 181.0 / 128.0;
                    b.coeffs[y] *= 181.0 / 128.0;
                }
            }
        }
    }
}

/// Sine windows for blocks of 128, 256 and 512 samples.
fn windows() -> &'static [Vec<f32>; 3] {
    static WINDOWS: OnceLock<[Vec<f32>; 3]> = OnceLock::new();
    WINDOWS.get_or_init(|| [sine_window(128), sine_window(256), sine_window(512)])
}

/// FFmpeg's `vector_fmul_window` in place: the first half of `block` holds
/// the previous block's tail, the second half the current block's head.
fn window_overlap(block: &mut [f32], window: &[f32]) {
    let len = block.len() / 2;
    let (b0, b1) = block[..len * 2].split_at_mut(len);
    let (w0, w1) = window[..len * 2].split_at(len);
    for (((s0, s1), &wi), &wj) in b0
        .iter_mut()
        .zip(b1.iter_mut().rev())
        .zip(w0.iter())
        .zip(w1.iter().rev())
    {
        let (a, b) = (*s0, *s1);
        *s0 = a * wj - b * wi;
        *s1 = a * wi + b * wj;
    }
}

fn to_i16(v: f32) -> i16 {
    (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pack `(value, bit_count)` pairs MSB-first for `Bits`.
    fn pack_bits(fields: &[(u32, u32)]) -> (Vec<u8>, usize) {
        let mut out = Vec::new();
        let mut cur = 0u8;
        let mut used = 0u32;
        let mut total = 0usize;
        for &(val, count) in fields {
            for shift in (0..count).rev() {
                cur = (cur << 1) | (((val >> shift) & 1) as u8);
                used += 1;
                total += 1;
                if used == 8 {
                    out.push(cur);
                    cur = 0;
                    used = 0;
                }
            }
        }
        if used > 0 {
            out.push(cur << (8 - used));
        }
        (out, total)
    }

    fn subframe_quant_step(quant_fields: &[(u32, u32)]) -> i32 {
        let mut dec = Decoder::new(1, 48_000);
        dec.ch[0].num_subframes = 1;
        dec.ch[0].subframe_len[0] = FRAME_SAMPLES;
        // Subframe header for 1 channel: fill=0, reserved=0, transmit_coefs=1,
        // transmit_num_vec_coeffs=0, followed by the 6-bit step and any extensions.
        let mut fields = vec![(0, 1), (0, 1), (1, 1), (0, 1)];
        fields.extend_from_slice(quant_fields);
        let (data, end) = pack_bits(&fields);
        let mut b = Bits::new(&data, end);
        let _ = dec.subframe(&mut b);
        dec.ch[0].quant_step
    }

    #[test]
    fn quant_step_extension_handles_exact_and_short_bit_boundaries() {
        // Exact 5-bit boundary (b.consumed() + 5 == b.end): step=-32 (0b100000), ext=1.
        assert_eq!(subframe_quant_step(&[(0b10_0000, 6), (1, 5)]), 90 - 32 - 1);
        // Zero bits remaining for extension: must not reuse initial 6-bit step.
        assert_eq!(subframe_quant_step(&[(0b10_0000, 6)]), 90 - 32);
        assert_eq!(subframe_quant_step(&[(0b01_1111, 6)]), 90 + 31);
        // Loop terminates after reading 31 with < 5 bits left: must not double-count 31.
        assert_eq!(
            subframe_quant_step(&[(0b01_1111, 6), (31, 5)]),
            90 + 31 + 31
        );
        assert_eq!(
            subframe_quant_step(&[(0b10_0000, 6), (31, 5), (0, 4)]),
            90 - 32 - 31
        );
        // Multi-chunk extension with extra bits remaining.
        assert_eq!(
            subframe_quant_step(&[(0b10_0000, 6), (31, 5), (5, 5), (0, 8)]),
            90 - 32 - 31 - 5
        );
        assert_eq!(
            subframe_quant_step(&[(0b01_1111, 6), (31, 5), (5, 5), (0, 8)]),
            90 + 31 + 31 + 5
        );
    }

    #[test]
    fn truncated_quant_extension_still_fails_full_decode_and_keeps_timing() {
        // Fixed tile, no gain or trim. The last complete group requests
        // another five bits, but only four remain and there are no coefficients.
        let bits = LENGTH_BITS + 11 + 4 + 6 + 5 + 4;
        let (data, end) = pack_bits(&[
            (bits, LENGTH_BITS),
            (1, 1),
            (0, 10),
            (0b0010, 4),
            (31, 6),
            (31, 5),
            (15, 4),
        ]);
        let mut dec = Decoder::new(1, 48_000);
        let mut out = Vec::new();
        assert!(dec.decode(&data, end, &mut out).is_err());
        assert_eq!(dec.ch[0].quant_step, 152);
        assert_eq!(out, vec![0; FRAME_SAMPLES]);
    }

    #[test]
    fn frame_scratch_crosses_a_skipped_packet_and_reuses_capacity() {
        let mut data = vec![0; 4 * PACKET_BYTES];
        let offset = (PACKET_BITS - HEADER_BITS - 16) as u32;
        data[..4].copy_from_slice(&((1u32 << 26) | (offset << 11) | 1).to_be_bytes());
        data[PACKET_BYTES - 2..PACKET_BYTES].copy_from_slice(&[0, 80]);
        let continuation = 2 * PACKET_BYTES + 4;
        data[continuation..continuation + 3].copy_from_slice(&[0xab, 0xcd, 0xef]);
        let next_packet = 3 * PACKET_BYTES;
        data[next_packet..next_packet + 4]
            .copy_from_slice(&((1u32 << 26) | (8 << 11)).to_be_bytes());
        data[next_packet + 5..next_packet + 7].copy_from_slice(&[0, 32]);

        let mut scratch = Vec::with_capacity(16);
        let capacity = scratch.capacity();
        let first = read_frame_into(&data, PACKET_BITS - 16, &mut scratch).unwrap();
        assert_eq!(first.bits, 40);
        assert_eq!(first.next, Some(3 * PACKET_BITS + HEADER_BITS + 8));
        assert_eq!(scratch, [0, 80, 0xab, 0xcd, 0xef]);
        let second = read_frame_into(&data, first.next.unwrap(), &mut scratch).unwrap();
        assert_eq!(second.bits, 16);
        assert_eq!(second.next, None);
        assert_eq!(scratch, [0, 32]);
        assert_eq!(scratch.capacity(), capacity);
    }

    #[test]
    fn imdct_matches_reversed_dct_iv_for_every_subframe_size() {
        for n in [128, 256, 512] {
            let input: Vec<_> = (0..n).map(|i| ((i * 17) as f32 * 0.031).sin()).collect();
            let mut output = vec![0.0; n];
            let scale = 0.125;
            imdct_half(
                &input,
                &mut output,
                scale,
                Kernels::configured(),
                &mut ImdctScratch::new(),
            );
            for (j, &sample) in output.iter().enumerate() {
                let bin = n as f64 - j as f64 - 0.5;
                let expected: f64 = input
                    .iter()
                    .enumerate()
                    .map(|(k, &x)| {
                        let angle = std::f64::consts::PI / n as f64 * (k as f64 + 0.5) * bin;
                        f64::from(x) * angle.cos()
                    })
                    .sum();
                assert!(
                    (sample - expected as f32 * scale).abs() < 1e-5,
                    "n={n}, sample={j}"
                );
            }
        }
    }

    #[test]
    fn synthesis_requires_both_cpu_features_and_respects_opt_out() {
        let scalar = Kernels::select(Some("0"));
        let auto = Kernels::select(None);
        assert_eq!(auto, Kernels::select(Some("1")));
        assert_eq!(scalar, Kernels::select(Some(" 0 ")));
        #[cfg(target_arch = "x86_64")]
        assert_eq!(
            auto.uses_avx2_fma(),
            is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")
        );
        #[cfg(not(target_arch = "x86_64"))]
        assert_eq!(auto, scalar);
        assert_eq!(
            Kernels::configured(),
            Kernels::select(std::env::var("LARP_XMA_SIMD").ok().as_deref())
        );
    }

    #[test]
    fn imdct_agrees_with_scalar_for_audio_and_exceptional_inputs() {
        let mut rng = Rng(0x8f4a_b123);
        for n in [8, 16, 32, 64, 128, 256, 512] {
            let mut input = vec![0.0; n];
            let mut scalar = vec![0.0; n];
            let mut fast = vec![0.0; n];
            for case in 0..40 {
                for (i, x) in input.iter_mut().enumerate() {
                    *x = match case {
                        0 => 0.0,
                        1 => -0.0,
                        2 => f32::from_bits(i as u32 + 1),
                        3 => {
                            if i == n / 2 {
                                f32::NAN
                            } else {
                                1.0
                            }
                        }
                        4 => {
                            if i == n - 1 {
                                1.0
                            } else {
                                0.0
                            }
                        }
                        5 => {
                            if i % 2 == 0 {
                                1.0
                            } else {
                                -1.0
                            }
                        }
                        _ => (rng.next() as i32) as f32 / 65536.0,
                    };
                }
                let scale = 2.0 / n as f32 / 32768.0;
                imdct_half(
                    &input,
                    &mut scalar,
                    scale,
                    Kernels::select(Some("0")),
                    &mut ImdctScratch::new(),
                );
                imdct_half(
                    &input,
                    &mut fast,
                    scale,
                    Kernels::select(None),
                    &mut ImdctScratch::new(),
                );
                for (i, (&x, &y)) in scalar.iter().zip(&fast).enumerate() {
                    assert!(
                        (x.is_nan() && y.is_nan()) || x.to_bits() == y.to_bits(),
                        "n={n} case={case} sample={i}: {x} ({:#010x}) vs {y} ({:#010x})",
                        x.to_bits(),
                        y.to_bits(),
                    );
                }
            }
        }
    }

    #[test]
    fn overlap_matches_scalar_including_unaligned_tails_and_special_values() {
        let mut rng = Rng(0x52ab_1389);
        let edge = [
            0.0,
            -0.0,
            f32::from_bits(1),
            -f32::MIN_POSITIVE,
            f32::NAN,
            f32::INFINITY,
        ];
        for n in (0..=65).chain([127, 128, 129, 255, 256, 511, 512, 513]) {
            let window = sine_window(n + 1);
            for special in [false, true] {
                let mut scalar: Vec<f32> = (0..n + 2)
                    .map(|i| {
                        if special {
                            edge[i % edge.len()]
                        } else {
                            rng.next() as i32 as f32 / 1e9
                        }
                    })
                    .collect();
                let mut fast = scalar.clone();
                window_overlap(&mut scalar[1..=n], &window[1..]);
                Kernels::select(None).window_overlap(&mut fast[1..=n], &window[1..]);
                for (i, (&x, &y)) in scalar.iter().zip(&fast).enumerate() {
                    assert!(
                        (x.is_nan() && y.is_nan()) || x.to_bits() == y.to_bits(),
                        "n={n} sample={i}: {x} vs {y}"
                    );
                }
            }
        }
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: u64) -> usize {
            (self.next() % n) as usize
        }

        /// `len` bytes of even noise, or of mostly zeros (`density` 1) or
        /// mostly ones (2), which take other paths through a frame.
        fn bytes(&mut self, len: usize, density: usize) -> Vec<u8> {
            (0..len)
                .map(|_| {
                    let r = self.next();
                    let (a, b, c) = (r as u8, (r >> 8) as u8, (r >> 16) as u8);
                    match density {
                        0 => a,
                        1 => a & b & c,
                        _ => a | b | c,
                    }
                })
                .collect()
        }
    }

    /// Bit counts past the end of a frame's data, up to `usize::MAX`: the
    /// decoding ends, with a frame of samples. A stereo tile header that ran
    /// out of data used to loop on the zeros past it for good (found by
    /// this test).
    #[test]
    fn noise_frames_with_bit_counts_past_the_data() {
        let mut noise = Rng(0xd1b5_4a32_d192_ed03);
        for channels in [1, 2] {
            let mut decoder = Decoder::new(channels, 48_000);
            let mut pcm = Vec::new();
            for round in 0..48 {
                let len = [0, 1, 2, 3, 5, 8, 40, 300][round % 8];
                let data = noise.bytes(len, [0, 0, 1, 2][round / 8 % 4]);
                let bits = match round % 3 {
                    0 => data.len() * 8 + 1 + noise.below(1 << 16),
                    1 => usize::MAX / 2 + noise.below(1 << 20),
                    _ => usize::MAX,
                };
                pcm.clear();
                let _ = decoder.decode(&data, bits, &mut pcm);
                assert_eq!(
                    pcm.len(),
                    FRAME_SAMPLES * channels,
                    "{channels} channels, round {round}"
                );
            }
        }
    }

    /// A frame of a built stream: where it starts, its bits, and where
    /// the readers must say the next one starts.
    struct Built {
        start: usize,
        bits: usize,
        data: Vec<u8>,
        next: Option<usize>,
    }

    /// A well-formed stream of `own` packets, each followed by 0-2 packets
    /// of another stream: frames of random lengths laid end to end, some
    /// crossing packets (and the foreign ones between), some followed by
    /// padding to the end of their packet.
    fn build_stream(rng: &mut Rng, own: usize) -> (Vec<u8>, Vec<Built>) {
        const PAYLOAD: usize = PACKET_BITS - HEADER_BITS;
        let skips: Vec<usize> = (0..own).map(|_| rng.below(3)).collect();
        let mut at = vec![0usize; own];
        for k in 1..own {
            at[k] = at[k - 1] + 1 + skips[k - 1];
        }
        let total = at[own - 1] + 1 + skips[own - 1];
        // Foreign packets claim frames of their own; no reader may look.
        let mut data = vec![0xffu8; total * PACKET_BYTES];
        for &p in &at {
            data[p * PACKET_BYTES..(p + 1) * PACKET_BYTES].fill(0);
        }
        let bit_at = |k: usize, o: usize| at[k] * PACKET_BITS + HEADER_BITS + o;
        let mut began = vec![0u32; own];
        let mut first = vec![0u32; own];
        let mut frames: Vec<Built> = Vec::new();
        let (mut k, mut o) = (0, 0);
        loop {
            let bits = match rng.below(4) {
                0 => 300 + rng.below(200),
                1 => 16_000 + rng.below(16_000),
                _ => 300 + rng.below(5000),
            };
            if (own - k) * PAYLOAD - o < bits {
                break;
            }
            let start = bit_at(k, o);
            if let Some(previous) = frames.last_mut()
                && previous.next.is_none()
            {
                previous.next = Some(start);
            }
            began[k] += 1;
            let mut frame = vec![0u8; bits.div_ceil(8)];
            for i in 0..bits {
                let bit = if i < LENGTH_BITS as usize {
                    (bits >> (LENGTH_BITS as usize - 1 - i)) & 1
                } else {
                    rng.below(2)
                } as u8;
                if o == PAYLOAD {
                    (k, o) = (k + 1, 0);
                }
                let pos = bit_at(k, o);
                data[pos / 8] |= bit << (7 - pos % 8);
                frame[i / 8] |= bit << (7 - i % 8);
                o += 1;
            }
            if bit_at(k, 0) > start {
                first[k] = o as u32;
            }
            // Padding after the frame: the next one opens the next packet.
            let pad = o == PAYLOAD || began[k] == 63 || rng.below(4) == 0;
            frames.push(Built {
                start,
                bits,
                data: frame,
                next: None,
            });
            if pad {
                (k, o) = (k + 1, 0);
                if k == own {
                    break;
                }
            }
        }
        for k in 0..own {
            let header = (began[k] << 26) | (first[k] << 11) | skips[k] as u32;
            data[at[k] * PACKET_BYTES..][..4].copy_from_slice(&header.to_be_bytes());
        }
        (data, frames)
    }

    #[test]
    fn frame_readers_walk_well_formed_streams_alike() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let (mut walked, mut crossings, mut seeks) = (0, 0, 0);
        for _ in 0..40 {
            let (data, frames) = build_stream(&mut rng, 6);
            walked += frames.len();
            let mut scratch = Vec::new();
            let mut cursor = PacketCursor::default();
            for frame in &frames {
                let plain = read_frame_into(&data, frame.start, &mut scratch).unwrap();
                assert_eq!((plain.bits, plain.start), (frame.bits, frame.start));
                assert_eq!(plain.next, frame.next, "frame at {}", frame.start);
                assert_eq!(scratch, frame.data);
                let stepped =
                    read_frame_into_with_cursor(&data, frame.start, &mut scratch, &mut cursor)
                        .unwrap();
                assert_eq!((stepped.bits, stepped.next), (frame.bits, frame.next));
                assert_eq!(scratch, frame.data);
                crossings += usize::from(
                    frame.start / PACKET_BITS != (frame.start + frame.bits - 1) / PACKET_BITS,
                );
                // Seek back while the cursor still holds the next frame's index.
                if cursor.frame_index.is_some() {
                    let mut seek = cursor;
                    let sought =
                        read_frame_into_with_cursor(&data, frame.start, &mut scratch, &mut seek)
                            .unwrap();
                    assert_eq!((sought.bits, sought.next), (frame.bits, frame.next));
                    assert_eq!(scratch, frame.data);
                    seeks += 1;
                }
            }
            assert_eq!(cursor, PacketCursor::default());
        }
        assert!(
            walked > 300 && crossings > 40 && seeks > 0,
            "{walked} frames, {crossings} crossings, {seeks} seeks"
        );
    }

    #[test]
    fn frame_readers_refuse_what_is_not_a_frame() {
        assert!(packet(&[0; 3], 0).is_none());
        assert!(packet(&[0; PACKET_BYTES], 1).is_none());
        assert!(packet(&[0; 4], usize::MAX).is_none());
        let header = packet(&[0x0b, 0xff, 0xfd, 0x07], 0).unwrap();
        assert_eq!(
            (header.frames, header.first_frame_bit, header.skip),
            (2, 0x7fff, 7)
        );

        let mut data = vec![0u8; PACKET_BYTES];
        data[..4].copy_from_slice(&(1u32 << 26).to_be_bytes());
        // A length that does not cover its own field, then the padding mark.
        data[4..6].copy_from_slice(&[0, 15 << 1]);
        assert!(read_frame(&data, HEADER_BITS).is_none());
        data[4..6].copy_from_slice(&[0xff, 0xfe]);
        assert!(read_frame(&data, HEADER_BITS).is_none());
        // A frame longer than what is left of the buffer.
        data[4..6].copy_from_slice(&[0x7f, 0xfc]);
        assert!(read_frame(&data, HEADER_BITS).is_none());
        assert!(read_frame(&data, PACKET_BITS).is_none());
        assert!(read_frame(&data, usize::MAX).is_none());
        let mut cursor = PacketCursor {
            expected_bit: Some(HEADER_BITS),
            frame_index: Some(1),
            ..PacketCursor::default()
        };
        let mut scratch = vec![1, 2, 3];
        assert!(read_frame_into_with_cursor(&[], 0, &mut scratch, &mut cursor).is_none());
        assert_eq!(cursor, PacketCursor::default());
    }

    // The original five-byte lookahead, independent of reservoir state.
    fn reference_peek(data: &[u8], pos: usize) -> u32 {
        let mut v = 0u64;
        for i in 0..5 {
            v = v << 8 | u64::from(*data.get(pos / 8 + i).unwrap_or(&0));
        }
        (v << (24 + pos % 8) >> 32) as u32
    }

    #[test]
    fn reservoir_matches_byte_reader_at_every_offset_width_and_tail() {
        let mut rng = Rng(0xb02e_fe43);
        for len in 0..=32 {
            let data: Vec<_> = (0..len).map(|_| rng.next() as u8).collect();
            for pos in 0..=len * 8 + 33 {
                let v = reference_peek(&data, pos);
                for n in 0..=32 {
                    let end = (len * 8).saturating_sub(n % 8);
                    let mut b = Bits::new(&data, end);
                    b.skip(pos);
                    assert_eq!(b.peek32(), v);
                    assert_eq!(b.consumed(), pos);
                    let expected = (u64::from(v) >> (32 - n)) as u32;
                    assert_eq!(b.read(n as u32), expected);
                    assert_eq!(b.peek32(), reference_peek(&data, pos + n));
                    assert_eq!(b.consumed(), pos + n);
                    assert_eq!(b.overread(), pos + n > end);
                    if n != 0 {
                        let mut signed = Bits::new(&data, end);
                        signed.skip(pos);
                        assert_eq!(signed.signed(n as u32), (v as i32) >> (32 - n));
                    }
                }
            }
        }
    }

    #[test]
    fn reservoir_mixed_reads_skips_and_vlc_match_reference_through_eof() {
        let mut rng = Rng(0x10fc_374b);
        for len in 0..256 {
            let data: Vec<_> = (0..len).map(|_| rng.next() as u8).collect();
            let end = rng.below(len * 8 + 9);
            let mut b = Bits::new(&data, end);
            // (A count past the data ends with the data.)
            let end = end.min(data.len() * 8);
            let mut pos = 0;
            while pos < len as usize * 8 + 96 {
                let v = reference_peek(&data, pos);
                match rng.below(5) {
                    0 => {
                        assert_eq!(b.bit(), v >> 31 != 0);
                        pos += 1;
                    }
                    1 => {
                        let n = rng.below(98);
                        b.skip(n);
                        pos += n;
                    }
                    2 => {
                        // Canonical code ranges in table order, independent
                        // of the primary and secondary lookup tables.
                        let mut limit = 0u64;
                        let &(symbol, width) = SCALE
                            .iter()
                            .find(|&&(_, width)| {
                                limit += 1u64 << (32 - width);
                                u64::from(v) < limit
                            })
                            .unwrap();
                        assert_eq!(codes().scale.read(&mut b), i32::from(symbol) - 60);
                        pos += usize::from(width);
                    }
                    3 => {
                        let n = 1 + rng.below(32);
                        assert_eq!(b.signed(n as u32), (v as i32) >> (32 - n));
                        pos += n;
                    }
                    _ => {
                        let n = rng.below(33);
                        assert_eq!(b.read(n as u32), (u64::from(v) >> (32 - n)) as u32);
                        pos += n;
                    }
                }
                assert_eq!(b.consumed(), pos);
                assert_eq!(b.overread(), pos > end);
            }
        }
    }

    #[test]
    fn wide_frame_copy_preserves_truncated_packet_prefixes() {
        for shift in 0..8 {
            let mut data = [0xadu8; PACKET_BYTES + 48];
            data[..4].copy_from_slice(&(1u32 << 26).to_be_bytes());
            let start = PACKET_BITS - 128 + shift;
            let bits = 333usize;
            let word = ((bits as u32) << (32 - LENGTH_BITS - shift as u32)).to_be_bytes();
            data[start / 8..start / 8 + 4].copy_from_slice(&word);
            for len in PACKET_BYTES - 16..=data.len() {
                let data = &data[..len];
                let mut cursor = Cursor { data, pos: start };
                let mut expected = Vec::new();
                let has_length = cursor.bits(LENGTH_BITS).is_some();
                cursor.pos = start;
                let complete = has_length
                    && (0..bits).step_by(8).all(|at| {
                        let n = (bits - at).min(8) as u32;
                        let Some(v) = cursor.bits(n) else {
                            return false;
                        };
                        expected.push((v << (8 - n)) as u8);
                        true
                    });
                let mut actual = Vec::new();
                assert_eq!(
                    read_frame_into(data, start, &mut actual).is_some(),
                    complete
                );
                assert_eq!(actual, expected, "shift={shift} len={len}");
            }
        }
    }

    #[test]
    fn frame_bit_reader_reads_msb_first_and_zeros_past_the_end() {
        let data = [0b1010_0101, 0xc3, 0xff];
        let mut b = Bits::new(&data, 24);
        assert_eq!(b.read(0), 0);
        assert!(b.bit());
        assert_eq!(b.read(3), 0b010);
        assert_eq!(b.signed(4), 5);
        assert_eq!(b.signed(4), -4);
        assert_eq!(b.read(12), 0x3ff);
        assert!(!b.overread());
        assert_eq!(b.read(32), 0);
        assert_eq!(b.consumed(), 56);
        assert!(b.overread());

        // `ff_wma_get_large_val`: 8, 16, 24 or 31 bits after up to three flags.
        for (bytes, value, used) in [
            ([0x55, 0x80, 0, 0, 0], 0xab, 9),
            ([0xaa, 0xf3, 0x40, 0, 0], 0xabcd, 18),
            ([0xd5, 0x79, 0xbd, 0xe0, 0], 0xabcdef, 27),
            ([0xff, 0xff, 0xff, 0xff, 0xc0], 0x7fff_ffff, 34),
        ] {
            let mut b = Bits::new(&bytes, 40);
            assert_eq!(large_value(&mut b), value);
            assert_eq!(b.consumed(), used);
        }
    }

    /// Every table is a complete prefix code, and reading a code gives its
    /// symbol and takes its length: the codes are handed out in table order,
    /// each the next free one of its length.
    #[test]
    fn code_tables_are_complete_and_read_back() {
        fn check(name: &str, vlc: &Vlc, entries: &[(i32, u8)]) {
            let mut code = 0u64;
            for &(symbol, len) in entries {
                assert!((1..=32).contains(&len), "{name}");
                // The code, then ones: a longer code must not be taken for it.
                let word = code as u32 | (u32::MAX >> 1 >> (len - 1));
                let bytes = word.to_be_bytes();
                let mut b = Bits::new(&bytes, 32);
                assert_eq!(vlc.read(&mut b), symbol, "{name}: code {code:#x}/{len}");
                assert_eq!(
                    b.consumed(),
                    usize::from(len),
                    "{name}: code {code:#x}/{len}"
                );
                code += 1 << (32 - len);
            }
            assert_eq!(code, 1 << 32, "{name}");
        }
        let pairs = |t: &[(u16, u8)], offset: i32| -> Vec<(i32, u8)> {
            t.iter().map(|&(s, l)| (s as i32 + offset, l)).collect()
        };
        let split = |syms: &[u16], lens: &[u8], offset: i32| -> Vec<(i32, u8)> {
            syms.iter()
                .zip(lens)
                .map(|(&s, &l)| (s as i32 + offset, l))
                .collect()
        };
        let codes = codes();
        check("scale", &codes.scale, &pairs(&SCALE, -60));
        check("scale_rl", &codes.scale_rl, &pairs(&SCALE_RL, 0));
        check("coef0", &codes.coef[0], &split(&COEF0_SYMS, &COEF0_LENS, 0));
        check("coef1", &codes.coef[1], &pairs(&COEF1, 0));
        check("vec4", &codes.vec4, &split(&VEC4_SYMS, &VEC4_LENS, -1));
        check("vec2", &codes.vec2, &pairs(&VEC2, -1));
        check("vec1", &codes.vec1, &pairs(&VEC1, 0));
        // What the decoder indexes with a symbol is as long as the alphabet.
        assert!(COEF0_SYMS.iter().all(|&s| usize::from(s) < COEF0_RUN.len()));
        assert!(COEF1.iter().all(|&(s, _)| usize::from(s) < COEF1_RUN.len()));
        assert!(
            SCALE_RL
                .iter()
                .all(|&(s, _)| usize::from(s) < SCALE_RL_RUN.len())
        );
    }

    #[test]
    fn band_layout_tiles_every_subframe_size() {
        for rate in [8_000, 24_000, 32_000, 44_100, 48_000, 96_000] {
            let d = Decoder::new(2, rate);
            let layout = d.bands.get();
            for i in 0..BLOCK_SIZES {
                let bands = layout.num_sfb[i];
                let offsets = &layout.sfb_offsets[i][..=bands];
                assert!((1..MAX_BANDS).contains(&bands), "{rate} Hz, size {i}");
                assert_eq!(offsets[0], 0);
                assert_eq!(offsets[bands], FRAME_SAMPLES >> i);
                assert!(
                    offsets.windows(2).all(|w| w[0] < w[1]),
                    "{rate} Hz, size {i}"
                );
                for x in 0..BLOCK_SIZES {
                    assert!(
                        layout.sf_offsets[i][x][..bands]
                            .iter()
                            .all(|&v| v < layout.num_sfb[x])
                    );
                }
                // A size's bands map onto themselves.
                assert!(layout.sf_offsets[i][i][..bands].iter().copied().eq(0..bands));
            }
        }
        assert_eq!(Decoder::new(0, 48_000).channels(), 1);
        assert_eq!(Decoder::new(6, 48_000).channels(), 2);
    }

    /// The shortest frame there is: one 512-sample subframe per channel
    /// with no coefficients.
    fn silent_frame(channels: usize) -> (Vec<u8>, usize) {
        // Tiling fixed, no post-processing (stereo), gain 0, no trim; then
        // the subframe: no fill bits, reserved 0, no channel transform
        // (stereo: the bit, then "none"), no channel sends coefficients.
        let body: &[u8] = if channels == 2 {
            &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]
        } else {
            &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        };
        let bits = LENGTH_BITS as usize + body.len();
        let mut data = vec![0u8; bits.div_ceil(8)];
        data[..2].copy_from_slice(&((bits as u16) << 1).to_be_bytes());
        for (i, &bit) in body.iter().enumerate() {
            let pos = LENGTH_BITS as usize + i;
            data[pos / 8] |= bit << (7 - pos % 8);
        }
        (data, bits)
    }

    #[test]
    fn non_silent_xma2_packets_match_scalar_through_flush() {
        // Generated 48 kHz XMA2 packets (zero padding omitted), also
        // decoded with FFmpeg. Each contains 512, 2x256, 4x128 and 512
        // sample tiles, two run-level coefficients per channel per tile,
        // and, for stereo, a mid/side transform across all bands.
        let mono: &[u8] = &[
            0x10, 0x00, 0x01, 0x00, 0x00, 0xad, 0x00, 0x0c, 0x00, 0x03, 0xff, 0xff, 0xf8, 0x62,
            0xb4, 0x03, 0xa6, 0x80, 0x06, 0x00, 0x03, 0xff, 0xff, 0x0c, 0x56, 0x60, 0x02, 0x0e,
            0x2b, 0x40, 0x58, 0x7f, 0x00, 0x18, 0x00, 0x1f, 0xff, 0x86, 0x2b, 0x30, 0x02, 0x0e,
            0x2b, 0x30, 0x04, 0x06, 0x2b, 0x30, 0x06, 0x0e, 0x2b, 0x40, 0x2b, 0x40, 0x03, 0x00,
            0x00, 0xff, 0xff, 0xfe, 0x18, 0xac,
        ];
        let stereo: &[u8] = &[
            0x10, 0x00, 0x01, 0x00, 0x01, 0x23, 0x00, 0x01, 0xe0, 0x00, 0x00, 0x00, 0xff, 0xff,
            0xfe, 0x7f, 0xff, 0xff, 0x0c, 0x56, 0x7d, 0x56, 0x80, 0xca, 0xd0, 0x00, 0x1e, 0x00,
            0x00, 0x00, 0x3f, 0xff, 0xf3, 0xff, 0xff, 0x0c, 0x56, 0x7d, 0x56, 0x1e, 0x00, 0x00,
            0x40, 0x07, 0x15, 0x9b, 0x55, 0xa0, 0x50, 0x3f, 0x80, 0x01, 0xe0, 0x00, 0x00, 0x0f,
            0xff, 0xcf, 0xff, 0xc3, 0x15, 0x9f, 0x55, 0x87, 0x80, 0x00, 0x40, 0x07, 0x15, 0x9b,
            0x55, 0x87, 0x80, 0x00, 0x80, 0x03, 0x15, 0x9f, 0x55, 0x87, 0x80, 0x00, 0xc0, 0x07,
            0x15, 0x9b, 0x55, 0xa0, 0x24, 0x60, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x1f, 0xff, 0xff,
            0xcf, 0xff, 0xff, 0xe1, 0x8a, 0xcf, 0xaa, 0xc0,
        ];
        for (channels, payload) in [(1, mono), (2, stereo)] {
            let mut packet = [0; PACKET_BYTES];
            packet[..payload.len()].copy_from_slice(payload);
            let mut scalar = Decoder::new(channels, 48_000);
            scalar.kernels = Kernels::select(Some("0"));
            let mut fast = scalar.clone();
            fast.kernels = Kernels::select(None);
            let mut expected = Vec::new();
            let mut actual = Vec::with_capacity(channels * (4 * FRAME_SAMPLES + FRAME_SAMPLES / 2));
            let mut encoded = Vec::with_capacity(1 << (LENGTH_BITS - 3));
            let mut cursor = PacketCursor::default();
            let buffers = (encoded.as_ptr(), actual.as_ptr());
            let mut next = Some(HEADER_BITS);
            for tile in [512, 256, 128, 512] {
                let frame = read_frame(&packet, next.unwrap()).unwrap();
                scalar
                    .decode(&frame.data, frame.bits, &mut expected)
                    .unwrap();
                let meta = read_frame_into_with_cursor(
                    &packet, next.unwrap(), &mut encoded, &mut cursor,
                ).unwrap();
                assert_eq!(meta.next, frame.next);
                fast.decode(&encoded, meta.bits, &mut actual).unwrap();
                assert_eq!(fast.ch[0].prev_block_len, tile);
                assert_eq!(actual, expected);
                next = frame.next;
            }
            assert_eq!(next, None);
            scalar.flush(&mut expected);
            fast.flush(&mut actual);
            assert_eq!(buffers, (encoded.as_ptr(), actual.as_ptr()));
            assert_eq!(actual, expected);
            assert_eq!(
                actual.len(),
                channels * (4 * FRAME_SAMPLES + FRAME_SAMPLES / 2)
            );
            assert!(actual.iter().any(|&sample| sample != 0));
            let digest = actual
                .iter()
                .flat_map(|s| s.to_le_bytes())
                .fold(0xcbf29ce484222325u64, |h, b| {
                    (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
                });
            // Full pre-reservoir decode, including overlap and flush.
            assert_eq!(
                digest,
                if channels == 1 {
                    0x5ce8a6a69eb88af7
                } else {
                    0x1ecd511abd2ac042
                }
            );
            // FFmpeg's first 12 interleaved s16 samples align at sample
            // 576 per channel here, since our decoder retains the lead-in.
            let reference: &[i16] = if channels == 1 {
                &[-33, -31, -29, -27, -25, -24, -22, -20, -18, -17, -15, -13]
            } else {
                &[-77, 11, -73, 11, -69, 11, -66, 11, -62, 11, -58, 11]
            };
            assert_eq!(&actual[576 * channels..][..reference.len()], reference);
        }
    }

    #[test]
    fn decoder_keeps_the_timing_of_silent_and_broken_frames() {
        for channels in [1, 2] {
            let mut d = Decoder::new(channels, 48_000);
            let (data, bits) = silent_frame(channels);
            let mut out = Vec::new();
            assert_eq!(d.decode(&data, bits, &mut out), Ok(()));
            assert_eq!(out, vec![0; FRAME_SAMPLES * channels]);
            // Cut short, the frame is an error and still a frame of silence.
            assert!(d.decode(&data[..2], 16, &mut out).is_err());
            assert!(d.decode(&[], 0, &mut out).is_err());
            assert!(d.decode(&[0xff; 64], 512, &mut out).is_err());
            assert_eq!(out, vec![0; 4 * FRAME_SAMPLES * channels]);
            assert_eq!(d.decode(&data, bits, &mut out), Ok(()));
            d.flush(&mut out);
            assert_eq!(
                out,
                vec![0; (5 * FRAME_SAMPLES + FRAME_SAMPLES / 2) * channels]
            );
        }
    }

    #[test]
    fn pcm_kernels_match_scalar_at_all_half_steps_random_values_and_tails() {
        let mut rng = Rng(0xd7a2_b501);
        let mut values = Vec::new();
        for v in [
            0.0,
            f32::from_bits(1),
            f32::MIN_POSITIVE,
            f32::MAX,
            f32::NAN,
            f32::from_bits(0x7f80_0001),
            f32::INFINITY,
            0.49999997,
            0.5,
            1.0,
            1.5,
            32767.4 / 32768.0,
            32767.6 / 32768.0,
            32768.4 / 32768.0,
            32768.5 / 32768.0,
            32768.6 / 32768.0,
        ] {
            values.extend([v, -v]);
        }
        // Each rounding boundary plus its immediate f32 neighbors.
        for i in 0..32768 {
            let half = ((i as f32 + 0.5) / 32768.0).to_bits();
            for bits in half - 1..=half + 1 {
                let v = f32::from_bits(bits);
                values.extend([v, -v]);
            }
        }
        for _ in 0..100_000 {
            values.push(rng.next() as i32 as f32 / 1073741824.0);
            values.push(f32::from_bits(rng.next() as u32));
        }
        let reversed: Vec<_> = values.iter().rev().copied().collect();
        for kernel in [
            Kernels::select(None),
            #[cfg(target_arch = "x86_64")]
            Kernels::sse2(),
        ] {
            for n in (0..=33).chain([values.len()]) {
                for channels in [1, 2] {
                    let mut out = vec![12345; n * channels + 2];
                    let right = (channels == 2).then_some(&reversed[..n]);
                    kernel.pcm(&values[..n], right, &mut out[1..1 + n * channels]);
                    assert_eq!((out[0], out[n * channels + 1]), (12345, 12345));
                    for i in 0..n {
                        assert_eq!(out[1 + i * channels], to_i16(values[i]), "{kernel:?} i={i}");
                        if let Some(r) = right {
                            assert_eq!(out[2 + i * channels], to_i16(r[i]), "{kernel:?} i={i}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn samples_round_and_saturate() {
        assert_eq!(to_i16(0.0), 0);
        assert_eq!(to_i16(1.0), i16::MAX);
        assert_eq!(to_i16(-1.0), i16::MIN);
        assert_eq!(to_i16(1e9), i16::MAX);
        assert_eq!(to_i16(-1e9), i16::MIN);
        assert_eq!(to_i16(1.5 / 32768.0), 2);
        assert_eq!(to_i16(-1.5 / 32768.0), -2);
        assert_eq!(to_i16(f32::NAN), 0);
        assert_eq!(
            [log2(0), log2(1), log2(2), log2(511), log2(512)],
            [0, 0, 1, 8, 9]
        );
    }

    #[test]
    fn fast_loop_env_opt_out_flag() {
        assert!(!crate::is_fps_off(None));
        assert!(!crate::is_fps_off(Some("")));
        assert!(!crate::is_fps_off(Some("1")));
        assert!(!crate::is_fps_off(Some("true")));
        for off in ["0", " 0 ", "off", "OFF", "false", "False", "no", "NO"] {
            assert!(crate::is_fps_off(Some(off)), "{off:?}");
        }
    }

    #[test]
    fn imdct_fast_loop_is_bit_exact_with_stock_and_scalar() {
        let mut rng = Rng(0x3141_5926_5358_9793);
        let fast_on = Kernels::select_with(None, true);
        let fast_off = Kernels::select_with(None, false);
        let scalar = Kernels::select_with(Some("0"), false);
        for n in [128, 256, 512] {
            let mut input = vec![0.0f32; n];
            let mut out_on = vec![0.0f32; n];
            let mut out_off = vec![0.0f32; n];
            let mut out_scalar = vec![0.0f32; n];
            let scale = 2.0 / n as f32 / 32768.0;
            for case in 0..32 {
                for (i, x) in input.iter_mut().enumerate() {
                    *x = match case {
                        0 => 0.0,
                        1 => -0.0,
                        2 => f32::from_bits(i as u32 + 1),
                        3 => {
                            if i == n / 2 {
                                f32::NAN
                            } else {
                                1.0
                            }
                        }
                        4 => {
                            if i == 0 || i == n - 1 {
                                1.0
                            } else {
                                0.0
                            }
                        }
                        5 => {
                            if i % 2 == 0 {
                                1.0
                            } else {
                                -1.0
                            }
                        }
                        _ => (rng.next() as i32) as f32 / 65536.0,
                    };
                }
                imdct_half(
                    &input,
                    &mut out_on,
                    scale,
                    fast_on,
                    &mut ImdctScratch::new(),
                );
                imdct_half(
                    &input,
                    &mut out_off,
                    scale,
                    fast_off,
                    &mut ImdctScratch::new(),
                );
                imdct_half(
                    &input,
                    &mut out_scalar,
                    scale,
                    scalar,
                    &mut ImdctScratch::new(),
                );
                for i in 0..n {
                    let (a, b, s) = (out_on[i], out_off[i], out_scalar[i]);
                    assert!(
                        (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits(),
                        "n={n} case={case} sample={i}: on={a:#?} ({:#010x}) vs off={b:#?} ({:#010x})",
                        a.to_bits(),
                        b.to_bits(),
                    );
                    assert!(
                        (a.is_nan() && s.is_nan()) || a.to_bits() == s.to_bits(),
                        "n={n} case={case} sample={i}: on={a:#?} ({:#010x}) vs scalar={s:#?} ({:#010x})",
                        a.to_bits(),
                        s.to_bits(),
                    );
                }
            }
        }
    }

    #[test]
    fn xma_fast_loop_on_vs_off_bit_exact_pcm() {
        let mono: &[u8] = &[
            0x10, 0x00, 0x01, 0x00, 0x00, 0xad, 0x00, 0x0c, 0x00, 0x03, 0xff, 0xff, 0xf8, 0x62,
            0xb4, 0x03, 0xa6, 0x80, 0x06, 0x00, 0x03, 0xff, 0xff, 0x0c, 0x56, 0x60, 0x02, 0x0e,
            0x2b, 0x40, 0x58, 0x7f, 0x00, 0x18, 0x00, 0x1f, 0xff, 0x86, 0x2b, 0x30, 0x02, 0x0e,
            0x2b, 0x30, 0x04, 0x06, 0x2b, 0x30, 0x06, 0x0e, 0x2b, 0x40, 0x2b, 0x40, 0x03, 0x00,
            0x00, 0xff, 0xff, 0xfe, 0x18, 0xac,
        ];
        let stereo: &[u8] = &[
            0x10, 0x00, 0x01, 0x00, 0x01, 0x23, 0x00, 0x01, 0xe0, 0x00, 0x00, 0x00, 0xff, 0xff,
            0xfe, 0x7f, 0xff, 0xff, 0x0c, 0x56, 0x7d, 0x56, 0x80, 0xca, 0xd0, 0x00, 0x1e, 0x00,
            0x00, 0x00, 0x3f, 0xff, 0xf3, 0xff, 0xff, 0x0c, 0x56, 0x7d, 0x56, 0x1e, 0x00, 0x00,
            0x40, 0x07, 0x15, 0x9b, 0x55, 0xa0, 0x50, 0x3f, 0x80, 0x01, 0xe0, 0x00, 0x00, 0x0f,
            0xff, 0xcf, 0xff, 0xc3, 0x15, 0x9f, 0x55, 0x87, 0x80, 0x00, 0x40, 0x07, 0x15, 0x9b,
            0x55, 0x87, 0x80, 0x00, 0x80, 0x03, 0x15, 0x9f, 0x55, 0x87, 0x80, 0x00, 0xc0, 0x07,
            0x15, 0x9b, 0x55, 0xa0, 0x24, 0x60, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x1f, 0xff, 0xff,
            0xcf, 0xff, 0xff, 0xe1, 0x8a, 0xcf, 0xaa, 0xc0,
        ];
        for simd_setting in [None, Some("0")] {
            for (channels, payload) in [(1, mono), (2, stereo)] {
                let mut packet = [0u8; PACKET_BYTES];
                packet[..payload.len()].copy_from_slice(payload);

                let mut dec_on = Decoder::new(channels, 48_000);
                dec_on.kernels = Kernels::select_with(simd_setting, true);
                let mut dec_off = dec_on.clone();
                dec_off.kernels = Kernels::select_with(simd_setting, false);

                // Include a pre-existing prefix to verify spare-capacity appends never clobber
                // existing samples and preserve capacity when preallocated.
                let prefix = [1234i16, -5678, 42];
                let total = prefix.len() + channels * (5 * FRAME_SAMPLES + FRAME_SAMPLES / 2);
                let mut pcm_on = Vec::with_capacity(total);
                pcm_on.extend_from_slice(&prefix);
                let ptr_on = pcm_on.as_ptr();
                let mut pcm_off = prefix.to_vec();

                let mut next = Some(HEADER_BITS);
                while let Some(pos) = next {
                    let frame = read_frame(&packet, pos).unwrap();
                    dec_on.decode(&frame.data, frame.bits, &mut pcm_on).unwrap();
                    dec_off
                        .decode(&frame.data, frame.bits, &mut pcm_off)
                        .unwrap();
                    assert_eq!(pcm_on, pcm_off);
                    next = frame.next;
                }
                // Error frame must also emit bit-exact silence via both paths.
                assert!(dec_on.decode(&[0xff; 8], 64, &mut pcm_on).is_err());
                assert!(dec_off.decode(&[0xff; 8], 64, &mut pcm_off).is_err());
                assert_eq!(pcm_on, pcm_off);

                dec_on.flush(&mut pcm_on);
                dec_off.flush(&mut pcm_off);
                assert_eq!(pcm_on, pcm_off);
                assert_eq!(pcm_on.as_ptr(), ptr_on);
                assert_eq!(&pcm_on[..prefix.len()], &prefix);
            }
        }

        // Verify `pcm_uninit` initializes every element across all tail lengths and kernels.
        let mut rng = Rng(0xface_b00c);
        let left: Vec<f32> = (0..35)
            .map(|_| (rng.next() as i32) as f32 / 1_073_741_824.0)
            .collect();
        let right: Vec<f32> = left.iter().rev().copied().collect();
        for kernel in [
            Kernels::select_with(None, true),
            Kernels::select_with(Some("0"), true),
            #[cfg(target_arch = "x86_64")]
            Kernels::sse2(),
        ] {
            for n in 0..=35 {
                for channels in [1, 2] {
                    let needed = n * channels;
                    let mut buf: Vec<MaybeUninit<i16>> = vec![MaybeUninit::uninit(); needed];
                    let r = (channels == 2).then_some(&right[..n]);
                    kernel.pcm_uninit(&left[..n], r, &mut buf);
                    let mut ref_out = vec![0i16; needed];
                    kernel.pcm(&left[..n], r, &mut ref_out);
                    for (idx, (u, &expected)) in buf.iter().zip(&ref_out).enumerate() {
                        // SAFETY: `pcm_uninit` initialized every element of `buf`.
                        let actual = unsafe { u.assume_init() };
                        assert_eq!(actual, expected, "{kernel:?} ch={channels} n={n} idx={idx}");
                    }
                }
            }
        }
    }

    #[test]
    fn xma_pool_env_opt_out_flag() {
        assert!(!crate::is_fps_off(None));
        assert!(!crate::is_fps_off(Some("")));
        assert!(!crate::is_fps_off(Some("1")));
        assert!(!crate::is_fps_off(Some("true")));
        for off in ["0", " 0 ", "off", "OFF", "false", "False", "no", "NO"] {
            assert!(crate::is_fps_off(Some(off)), "{off:?}");
        }
    }

    #[test]
    fn xma_pool_on_vs_off_bit_exact_pcm_and_band_layout() {
        // Static band layouts must match freshly computed ones for every rate bucket
        // and share the same static instance within each bucket.
        for rate in [8_000, 24_000, 32_000, 44_100, 48_000, 96_000] {
            let pooled = Decoder::new_with_pool(2, rate, true);
            let unpooled = Decoder::new_with_pool(2, rate, false);
            assert_eq!(pooled.bands.get(), unpooled.bands.get(), "rate={rate}");
            assert!(pooled.scratch.is_none());
            assert!(unpooled.scratch.is_some());
        }
        assert!(std::ptr::eq(
            BandLayout::for_rate(8_000),
            BandLayout::for_rate(24_000)
        ));
        assert!(std::ptr::eq(
            BandLayout::for_rate(48_000),
            BandLayout::for_rate(96_000)
        ));

        // PooledImdctScratch must reuse its allocation across acquire/drop cycles,
        // preserve 32-byte alignment, and tolerate nested acquisition safely.
        let first_ptr = {
            let mut s = PooledImdctScratch::acquire();
            let ptr = s.as_mut() as *const ImdctScratch;
            assert_eq!(ptr as usize % 32, 0);
            // Nested acquire allocates a fresh fallback without panicking.
            let mut nested = PooledImdctScratch::acquire();
            let nested_ptr = nested.as_mut() as *const ImdctScratch;
            assert_eq!(nested_ptr as usize % 32, 0);
            assert_ne!(ptr, nested_ptr);
            ptr
        };
        let reused_ptr = {
            let mut s = PooledImdctScratch::acquire();
            s.as_mut() as *const ImdctScratch
        };
        assert_eq!(reused_ptr, first_ptr);

        let mono: &[u8] = &[
            0x10, 0x00, 0x01, 0x00, 0x00, 0xad, 0x00, 0x0c, 0x00, 0x03, 0xff, 0xff, 0xf8, 0x62,
            0xb4, 0x03, 0xa6, 0x80, 0x06, 0x00, 0x03, 0xff, 0xff, 0x0c, 0x56, 0x60, 0x02, 0x0e,
            0x2b, 0x40, 0x58, 0x7f, 0x00, 0x18, 0x00, 0x1f, 0xff, 0x86, 0x2b, 0x30, 0x02, 0x0e,
            0x2b, 0x30, 0x04, 0x06, 0x2b, 0x30, 0x06, 0x0e, 0x2b, 0x40, 0x2b, 0x40, 0x03, 0x00,
            0x00, 0xff, 0xff, 0xfe, 0x18, 0xac,
        ];
        let stereo: &[u8] = &[
            0x10, 0x00, 0x01, 0x00, 0x01, 0x23, 0x00, 0x01, 0xe0, 0x00, 0x00, 0x00, 0xff, 0xff,
            0xfe, 0x7f, 0xff, 0xff, 0x0c, 0x56, 0x7d, 0x56, 0x80, 0xca, 0xd0, 0x00, 0x1e, 0x00,
            0x00, 0x00, 0x3f, 0xff, 0xf3, 0xff, 0xff, 0x0c, 0x56, 0x7d, 0x56, 0x1e, 0x00, 0x00,
            0x40, 0x07, 0x15, 0x9b, 0x55, 0xa0, 0x50, 0x3f, 0x80, 0x01, 0xe0, 0x00, 0x00, 0x0f,
            0xff, 0xcf, 0xff, 0xc3, 0x15, 0x9f, 0x55, 0x87, 0x80, 0x00, 0x40, 0x07, 0x15, 0x9b,
            0x55, 0x87, 0x80, 0x00, 0x80, 0x03, 0x15, 0x9f, 0x55, 0x87, 0x80, 0x00, 0xc0, 0x07,
            0x15, 0x9b, 0x55, 0xa0, 0x24, 0x60, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x1f, 0xff, 0xff,
            0xcf, 0xff, 0xff, 0xe1, 0x8a, 0xcf, 0xaa, 0xc0,
        ];

        for simd_setting in [None, Some("0")] {
            for fast_loop in [true, false] {
                for (channels, payload) in [(1, mono), (2, stereo)] {
                    let mut packet = [0u8; PACKET_BYTES];
                    packet[..payload.len()].copy_from_slice(payload);

                    // Run two pooled decoders interleaved on the same thread to stress TLS
                    // scratch sharing across independent voices, alongside an unpooled reference.
                    let mut pooled_a = Decoder::new_with_pool(channels, 48_000, true);
                    pooled_a.kernels = Kernels::select_with(simd_setting, fast_loop);
                    let mut pooled_b = pooled_a.clone();
                    let mut unpooled = Decoder::new_with_pool(channels, 48_000, false);
                    unpooled.kernels = Kernels::select_with(simd_setting, fast_loop);

                    let mut pcm_a = Vec::new();
                    let mut pcm_b = Vec::new();
                    let mut pcm_off = Vec::new();

                    let mut next = Some(HEADER_BITS);
                    while let Some(pos) = next {
                        let frame = read_frame(&packet[..], pos).unwrap();
                        pooled_a
                            .decode(&frame.data, frame.bits, &mut pcm_a)
                            .unwrap();
                        pooled_b
                            .decode(&frame.data, frame.bits, &mut pcm_b)
                            .unwrap();
                        unpooled
                            .decode(&frame.data, frame.bits, &mut pcm_off)
                            .unwrap();
                        assert_eq!(pcm_a, pcm_off);
                        assert_eq!(pcm_b, pcm_off);
                        next = frame.next;
                    }
                    assert!(pooled_a.decode(&[0xff; 8], 64, &mut pcm_a).is_err());
                    assert!(pooled_b.decode(&[0xff; 8], 64, &mut pcm_b).is_err());
                    assert!(unpooled.decode(&[0xff; 8], 64, &mut pcm_off).is_err());
                    assert_eq!(pcm_a, pcm_off);
                    assert_eq!(pcm_b, pcm_off);

                    pooled_a.flush(&mut pcm_a);
                    pooled_b.flush(&mut pcm_b);
                    unpooled.flush(&mut pcm_off);
                    assert_eq!(pcm_a, pcm_off);
                    assert_eq!(pcm_b, pcm_off);
                }
            }
        }
    }

    #[test]
    fn xma_pool_two_thread_barrier_acquire_return() {
        use std::sync::{Arc, Barrier};

        let stereo: &[u8] = &[
            0x10, 0x00, 0x01, 0x00, 0x01, 0x23, 0x00, 0x01, 0xe0, 0x00, 0x00, 0x00, 0xff, 0xff,
            0xfe, 0x7f, 0xff, 0xff, 0x0c, 0x56, 0x7d, 0x56, 0x80, 0xca, 0xd0, 0x00, 0x1e, 0x00,
            0x00, 0x00, 0x3f, 0xff, 0xf3, 0xff, 0xff, 0x0c, 0x56, 0x7d, 0x56, 0x1e, 0x00, 0x00,
            0x40, 0x07, 0x15, 0x9b, 0x55, 0xa0, 0x50, 0x3f, 0x80, 0x01, 0xe0, 0x00, 0x00, 0x0f,
            0xff, 0xcf, 0xff, 0xc3, 0x15, 0x9f, 0x55, 0x87, 0x80, 0x00, 0x40, 0x07, 0x15, 0x9b,
            0x55, 0x87, 0x80, 0x00, 0x80, 0x03, 0x15, 0x9f, 0x55, 0x87, 0x80, 0x00, 0xc0, 0x07,
            0x15, 0x9b, 0x55, 0xa0, 0x24, 0x60, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x1f, 0xff, 0xff,
            0xcf, 0xff, 0xff, 0xe1, 0x8a, 0xcf, 0xaa, 0xc0,
        ];
        let mut packet = [0u8; PACKET_BYTES];
        packet[..stereo.len()].copy_from_slice(stereo);

        let mut reference_dec = Decoder::new_with_pool(2, 48_000, false);
        let mut expected_pcm = Vec::new();
        let mut next = Some(HEADER_BITS);
        while let Some(pos) = next {
            let frame = read_frame(&packet, pos).unwrap();
            reference_dec
                .decode(&frame.data, frame.bits, &mut expected_pcm)
                .unwrap();
            next = frame.next;
        }
        reference_dec.flush(&mut expected_pcm);

        let barrier = Arc::new(Barrier::new(2));
        let packet = Arc::new(packet);
        let expected_pcm = Arc::new(expected_pcm);
        let handles: Vec<_> = (0..2)
            .map(|tid| {
                let barrier = Arc::clone(&barrier);
                let packet = Arc::clone(&packet);
                let expected_pcm = Arc::clone(&expected_pcm);
                std::thread::spawn(move || {
                    PooledImdctScratch::warm();
                    barrier.wait();
                    let mut first_addr = 0usize;
                    for round in 0..8 {
                        let mut guard = PooledImdctScratch::acquire();
                        let addr = guard.as_mut() as *const ImdctScratch as usize;
                        assert_eq!(addr % 32, 0);
                        if round == 0 {
                            first_addr = addr;
                        } else {
                            assert_eq!(addr, first_addr, "thread {tid} must reuse its TLS slot");
                        }
                        // Hold both threads' buffers simultaneously across the barrier and
                        // stamp thread-specific values to prove isolation.
                        let marker = (tid as f64 + 1.0) * 100.0 + round as f64;
                        guard.as_mut().re[0] = marker;
                        barrier.wait();
                        assert_eq!(guard.as_mut().re[0], marker);
                        drop(guard);
                        barrier.wait();
                    }

                    let mut dec = Decoder::new_with_pool(2, 48_000, true);
                    let mut pcm = Vec::new();
                    barrier.wait();
                    let mut next = Some(HEADER_BITS);
                    while let Some(pos) = next {
                        let frame = read_frame(&packet[..], pos).unwrap();
                        dec.decode(&frame.data, frame.bits, &mut pcm).unwrap();
                        next = frame.next;
                    }
                    dec.flush(&mut pcm);
                    assert_eq!(&pcm, expected_pcm.as_ref());
                    first_addr
                })
            })
            .collect();

        let addrs: Vec<usize> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_ne!(addrs[0], addrs[1], "two threads must own distinct TLS scratch buffers");
    }

    #[test]
    fn xma_bits_inline_and_decode_regression() {
        // Verify `Bits::bit` and `Bits::signed` across widths 1..=31 and multiple 32-bit
        // refill boundaries against a simple MSB-first reference bit reader.
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let bytes: Vec<u8> = (0..256).map(|_| (rng.next() >> 24) as u8).collect();
        let total_bits = bytes.len() * 8;
        let mut bits = Bits::new(&bytes, total_bits);
        let mut ref_pos = 0usize;
        let read_ref = |pos: &mut usize, width: u32| -> u32 {
            let mut v = 0u32;
            for _ in 0..width {
                let b = if *pos < total_bits {
                    u32::from((bytes[*pos / 8] >> (7 - (*pos % 8))) & 1)
                } else {
                    0
                };
                v = (v << 1) | b;
                *pos += 1;
            }
            v
        };

        for width in 1..=31u32 {
            let expected_bit = read_ref(&mut ref_pos, 1) != 0;
            assert_eq!(bits.bit(), expected_bit, "bit mismatch before width={width}");
            let raw = read_ref(&mut ref_pos, width);
            let expected_signed = ((raw << (32 - width)) as i32) >> (32 - width);
            assert_eq!(
                bits.signed(width),
                expected_signed,
                "signed mismatch at width={width}"
            );
            assert_eq!(bits.consumed(), ref_pos);
        }
        assert!(!bits.overread());

        // Regression check: mono & stereo decode + flush + reset + re-decode match golden digests.
        let mono: &[u8] = &[
            0x10, 0x00, 0x01, 0x00, 0x00, 0xad, 0x00, 0x0c, 0x00, 0x03, 0xff, 0xff, 0xf8, 0x62,
            0xb4, 0x03, 0xa6, 0x80, 0x06, 0x00, 0x03, 0xff, 0xff, 0x0c, 0x56, 0x60, 0x02, 0x0e,
            0x2b, 0x40, 0x58, 0x7f, 0x00, 0x18, 0x00, 0x1f, 0xff, 0x86, 0x2b, 0x30, 0x02, 0x0e,
            0x2b, 0x30, 0x04, 0x06, 0x2b, 0x30, 0x06, 0x0e, 0x2b, 0x40, 0x2b, 0x40, 0x03, 0x00,
            0x00, 0xff, 0xff, 0xfe, 0x18, 0xac,
        ];
        let stereo: &[u8] = &[
            0x10, 0x00, 0x01, 0x00, 0x01, 0x23, 0x00, 0x01, 0xe0, 0x00, 0x00, 0x00, 0xff, 0xff,
            0xfe, 0x7f, 0xff, 0xff, 0x0c, 0x56, 0x7d, 0x56, 0x80, 0xca, 0xd0, 0x00, 0x1e, 0x00,
            0x00, 0x00, 0x3f, 0xff, 0xf3, 0xff, 0xff, 0x0c, 0x56, 0x7d, 0x56, 0x1e, 0x00, 0x00,
            0x40, 0x07, 0x15, 0x9b, 0x55, 0xa0, 0x50, 0x3f, 0x80, 0x01, 0xe0, 0x00, 0x00, 0x0f,
            0xff, 0xcf, 0xff, 0xc3, 0x15, 0x9f, 0x55, 0x87, 0x80, 0x00, 0x40, 0x07, 0x15, 0x9b,
            0x55, 0x87, 0x80, 0x00, 0x80, 0x03, 0x15, 0x9f, 0x55, 0x87, 0x80, 0x00, 0xc0, 0x07,
            0x15, 0x9b, 0x55, 0xa0, 0x24, 0x60, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x1f, 0xff, 0xff,
            0xcf, 0xff, 0xff, 0xe1, 0x8a, 0xcf, 0xaa, 0xc0,
        ];
        for (channels, payload, expected_digest) in [
            (1, mono, 0x5ce8a6a69eb88af7u64),
            (2, stereo, 0x1ecd511abd2ac042u64),
        ] {
            let mut packet = [0u8; PACKET_BYTES];
            packet[..payload.len()].copy_from_slice(payload);
            let mut dec = Decoder::new(channels, 48_000);
            for _ in 0..2 {
                let mut pcm = Vec::new();
                let mut next = Some(HEADER_BITS);
                while let Some(pos) = next {
                    let frame = read_frame(&packet, pos).unwrap();
                    dec.decode(&frame.data, frame.bits, &mut pcm).unwrap();
                    next = frame.next;
                }
                dec.flush(&mut pcm);
                let digest = pcm
                    .iter()
                    .flat_map(|s| s.to_le_bytes())
                    .fold(0xcbf29ce484222325u64, |h, b| {
                        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
                    });
                assert_eq!(digest, expected_digest, "channels={channels}");
                dec.reset();
            }
        }
    }
}
