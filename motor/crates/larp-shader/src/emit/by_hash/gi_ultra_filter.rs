// The entries of `by_hash::GI_ULTRA_FILTER` (`LARP_GI_ULTRA_FILTER`, on unless `0` or `off`): data
// only, read by the code there; each program's cache key takes what applies to it (`rules_for`).
//
// The reflections' spatial filters work on the reflection's texels and write the colour the
// temporal resolve reads at the screen's resolution: a texel (x, y) goes to the four pixels
// (2x, 2y) to (2x + 1, 2y + 1), each behind its own pixel's material mask. That is right with the
// reflections at half the screen's resolution, as the console runs them. At global illumination
// ultra they are traced at the screen's resolution, which the programs' start and choice of texel
// allow for (they compare the two widths) and their end does not: the reflection of (x, y) still
// goes to (2x, 2y), so that a pixel takes what another place of the screen reflects and the
// pixels past the first quarter of the screen are written by nobody.
//
// The edits: the start keeps in s96 whether the widths are equal (1) or not (0), and in s97 the
// opposite; neither register is the title's here. The three further pixels' tests of a masked
// bit (0 or 4) compare with s96, which no bit equals at full resolution; the first pixel's
// doubling shifts by s97. At half resolution s96 is 0 and s97 is 1: the numbers that were there.
// The instructions named are checked first, all or none (`FilterEdit::apply`).
//
// `LARP_GI_ULTRA_TILES` (2026-12-20) adds `FilterEdit::Corner`, for the other half of the defect.
// The tiling pass (CS_Tiling_Generate_Opaque, 2cc4c197ee29e291) always lists the filters' tiles by
// their corner in pixels over two, and the filters take the listed number for a texel: at full
// resolution that is another place, in the screen's first quarter. (The other passes' lists have
// the corner in pixels.) The corner, y << 16 | x, is shifted by s96 before it is taken apart. With
// that a 16 x 16 tile is four groups of 8 x 8 texels, which the programs count right but the title
// dispatches from the record with one a tile: `larp_gpu` `draw.rs`, `sr_filter_record_on`.
//
// That these two filters take the half resolution for granted was first noted in the fix of
// skuza-oss/vodka #902 (MarkPorohnja, GPL-3.0-or-later); the edits here are FAVELA's own.
&[
    // CS_SpatialFilter_Std (63381c3250b287fa)
    ScreenFilter {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        edits: &[
            FilterEdit::Start(0xe0),
            FilterEdit::Corner(0xd4),
            FilterEdit::Further(0x13c0),
            FilterEdit::Further(0x13fc),
            FilterEdit::Further(0x1448),
            FilterEdit::First(0x14a4),
            FilterEdit::First(0x14a8),
        ],
    },
    // CS_SpatialFilter (ff6fdf23ce0b9048)
    ScreenFilter {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        edits: &[
            FilterEdit::Start(0xe0),
            FilterEdit::Corner(0xd4),
            FilterEdit::Further(0x3650),
            FilterEdit::Further(0x368c),
            FilterEdit::Further(0x36d8),
            FilterEdit::First(0x3734),
            FilterEdit::First(0x3738),
        ],
    },
]
