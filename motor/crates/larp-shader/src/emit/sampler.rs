//! Immediate samplers: the console's four sampler words (the GPU's public
//! `SQ_IMG_SAMP_WORD0-3` layout) as a D3D12 static sampler.
//!
//! Word 0: address modes x, y, z (bits 0-8, 3 each), log2 of the maximum
//! anisotropy (9-11), comparison function (12-14), reduction (29-30: 0
//! filtering, 1 minimum, 2 maximum). Word 1: minimum and maximum LOD
//! (0-11, 12-23, unsigned 4.8). Word 2: LOD bias (0-13, signed 5.8),
//! magnification and minification filters (20-21, 22-23: point, linear,
//! anisotropic point, anisotropic linear), mip filter (26-27: none, point,
//! linear). Word 3: border colour (30-31: transparent black, opaque black,
//! opaque white, custom).
//!
//! Comparison is the sampling instruction's, not the sampler's: the console
//! encodes a comparison function in every sampler (D3D's default, less or
//! equal, when unused).

/// A static sampler in D3D12 terms; the integers are the `D3D12_FILTER`,
/// `D3D12_TEXTURE_ADDRESS_MODE`, `D3D12_COMPARISON_FUNC` and
/// `D3D12_STATIC_BORDER_COLOR` values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticSampler {
    pub filter: u32,
    /// U, V, W.
    pub address: [u32; 3],
    pub mip_lod_bias: f32,
    pub max_anisotropy: u32,
    pub comparison: u32,
    pub border: u32,
    pub min_lod: f32,
    pub max_lod: f32,
}

//~ ray tracing
/// The reduction of a `D3D12_FILTER`: one field of two bits (7 and 8), not two flags. 0 plain,
/// `0x80` comparison, `0x100` minimum, `0x180` maximum.
const REDUCTION: u32 = 0x180;
const COMPARISON: u32 = 0x80;

/// `filter` for the sampler of an instruction that compares. `replace` (`LARP_COMPARE_REDUCTION`):
/// the comparison takes the place of the sampler's own reduction, as the console's instruction
/// has it. Without it the bit is only added, which is the same for a plain sampler, but makes a
/// minimum sampler a maximum one and leaves a maximum one as it was: neither compares.
///
/// Found and first fixed by VGLALALA (vodka-rdna `bee70e6`, skuza-oss/vodka PR #4573) and
/// larp-more-better v0.6.3, GPL-3.0-or-later; written anew here.
fn comparing(filter: u32, replace: bool) -> u32 {
    if replace { filter & !REDUCTION | COMPARISON } else { filter | COMPARISON }
}

/// Whether [`comparing`] with and without `replace` differ for the sampler of these words.
pub(super) fn comparison_replaces(words: [u32; 4]) -> bool {
    let filter = StaticSampler::from_words(words).filter;
    comparing(filter, true) != comparing(filter, false)
}

impl StaticSampler {
    /// The static sampler of the words `w` for instructions that compare (`compares`) or not:
    /// the one place where an immediate sampler becomes a comparison sampler.
    pub fn immediate(w: [u32; 4], compares: bool) -> Self {
        let mut s = Self::from_words(w);
        if compares {
            s.filter = comparing(s.filter, super::by_hash::compare_reduction());
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::super::by_hash::with_compare_reduction;
    use super::*;

    /// Less or equal, linear everywhere or anisotropic, with reduction `r` (word 0, bits 29-30).
    fn words(r: u32, aniso: bool) -> [u32; 4] {
        let filters = if aniso { 3 << 20 | 3 << 22 } else { 1 << 20 | 1 << 22 };
        [3 << 12 | r << 29, 0xFFF << 12, filters | 2 << 26, 0]
    }

    #[test]
    fn a_comparison_takes_the_place_of_the_reduction() {
        for (aniso, kept) in [(false, 0x15), (true, 0x55)] {
            // (reduction in the words, the plain filter, the comparing one off and on)
            for (r, plain, off, on) in
                [(0, 0, 0x80, 0x80), (1, 0x100, 0x180, 0x80), (2, 0x180, 0x180, 0x80), (3, 0, 0x80, 0x80)]
            {
                let w = words(r, aniso);
                for switch in [false, true] {
                    let [samples, compares] =
                        with_compare_reduction(switch, || [false, true].map(|c| StaticSampler::immediate(w, c)));
                    assert_eq!(samples, StaticSampler::from_words(w), "what does not compare is left alone");
                    assert_eq!(samples.filter, kept | plain);
                    assert_eq!(compares.filter, kept | if switch { on } else { off }, "reduction {r}, {switch}");
                    // and nothing else of the sampler moves
                    assert_eq!(StaticSampler { filter: samples.filter, ..compares }, samples);
                    assert_eq!(compares.comparison, 4);
                }
                assert_eq!(comparison_replaces(w), matches!(r, 1 | 2));
            }
        }
    }
}

//~ end
// The floats come from fixed-point fields: never NaN.
impl Eq for StaticSampler {}

impl StaticSampler {
    /// Decodes the four sampler words.
    pub fn from_words(w: [u32; 4]) -> Self {
        let bits = |word: u32, at: u32, n: u32| word >> at & ((1 << n) - 1);
        // wrap, mirror, clamp, mirror once; the half-border modes have no
        // D3D form and become their nearest.
        let address = |m: u32| [1, 2, 3, 5, 3, 5, 4, 5][m as usize];
        let (mag, min, mip) = (bits(w[2], 20, 2), bits(w[2], 22, 2), bits(w[2], 26, 2));
        let reduction = match bits(w[0], 29, 2) {
            1 => 2,
            2 => 3,
            _ => 0,
        };
        let filter = if mag >= 2 || min >= 2 {
            0x55 | reduction << 7
        } else {
            (min & 1) << 4 | (mag & 1) << 2 | u32::from(mip == 2) | reduction << 7
        };
        let lod = |v: u32| v as f32 / 256.0;
        // Without a mip filter the base level is sampled.
        let (min_lod, max_lod) = if mip == 0 {
            (0.0, 0.0)
        } else {
            (lod(bits(w[1], 0, 12)), lod(bits(w[1], 12, 12)))
        };
        StaticSampler {
            filter,
            address: [0, 3, 6].map(|at| address(bits(w[0], at, 3))),
            mip_lod_bias: ((bits(w[2], 0, 14) << 18) as i32 >> 18) as f32 / 256.0,
            max_anisotropy: 1 << bits(w[0], 9, 3).min(4),
            comparison: bits(w[0], 12, 3) + 1,
            // shortcut: a custom border colour (type 3, a table entry) becomes
            // transparent black; upgrade when a title uses one.
            border: bits(w[3], 30, 2) % 3,
            min_lod,
            max_lod,
        }
    }
}
