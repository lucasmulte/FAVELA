// The entry of `by_hash::GI_ULTRA_PREFILTER` (`LARP_GI_ULTRA_PREFILTER`, off unless set): data only, read by the
// code there; the program's cache key takes what the edits make of it (`rules_for`).
//
// indirect_light_probes' CS_Primary_PrefilterAndIntegrateIrradianceSH (5ed77e9e8f084dea): a group takes one light
// probe, sums its harmonics from its radiance map, and makes two smaller maps of that one. For the smaller maps it
// keeps the map's texels in group memory: three dwords at `12 * (x * 16 + y)`, 256 of them, and the arrays the
// lanes add the harmonics up in behind those, from byte 3,072, in 5,120 bytes. That is a map of 16 x 16, what the
// console runs. At global illumination ultra (the atlas' size at +0xf0 of the title's table) it is 32 x 32: two
// texels in one place (`x, y + 16` and `x + 1, y`), and those of the columns from 16 on over the arrays and past
// the end. Both smaller maps are then made of other texels' light. The harmonics are not: a texel is added to
// them from registers, and the arrays are written after the last texel.
//
// No program of the title's that was looked at (every pixel and compute one saved here, 11,201, and three frames
// at ultra) reads the smaller maps, but the one that moves a probe's maps to another place. So there are two ways:
//
// `wide`: 32 entries a column, `x * 32 + y`, 12,288 bytes of them, and the arrays 9,216 bytes further on, in
// 14,336 bytes. Both sizes fit. `skip`: the smaller maps are not made. The texels are not kept, and the threads of
// the two loops that would read them are none; the harmonics are what they were.
//
// Each instruction is checked before it is changed (`ProbeEdit::apply`); one that is not what it should be leaves
// the whole program as it is.
ProbeFilter {
    len: 14528,
    fnv: 0x6adf_0d11_6bee_b3e7,
    console_lds: 5120,
    lds: 14336,
    wide: &[
        // a texel as it is read from the map
        ProbeEdit::Entry(0x2bc),
        // the lanes' sums, and each of the three times two halves are added up
        ProbeEdit::Behind(0x674),
        ProbeEdit::Behind(0x690),
        ProbeEdit::Behind(0x698),
        ProbeEdit::Behind(0x6a0),
        ProbeEdit::Behind(0xb94),
        ProbeEdit::Behind(0xb9c),
        ProbeEdit::Behind(0xba4),
        ProbeEdit::Behind(0xbac),
        ProbeEdit::Behind(0xfdc),
        ProbeEdit::Behind(0xfe4),
        ProbeEdit::Behind(0xfec),
        ProbeEdit::Behind(0xff4),
        ProbeEdit::Behind(0x1424),
        ProbeEdit::Behind(0x142c),
        ProbeEdit::Behind(0x1434),
        ProbeEdit::Behind(0x143c),
        // the last two sums, as the first lane reads them
        ProbeEdit::Behind(0x18c4),
        ProbeEdit::Behind(0x18cc),
        // a texel as each of the two smaller maps reads it, twice a loop
        ProbeEdit::Entry(0x28b4),
        ProbeEdit::Entry(0x2acc),
        ProbeEdit::Entry(0x3284),
        ProbeEdit::Entry(0x349c),
    ],
    skip: &[
        // the texel's three dwords
        ProbeEdit::Drop(0x42c),
        ProbeEdit::Drop(0x434),
        // the threads that have a texel of each smaller map to make
        ProbeEdit::Nobody(0x2474),
        ProbeEdit::Nobody(0x2e4c),
    ],
}
