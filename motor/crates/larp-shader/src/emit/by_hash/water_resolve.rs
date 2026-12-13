// The entries of `by_hash::WATER_RESOLVE` (`LARP_WATER_RESOLVE`, on unless `=0`). From
// skuza-oss/vodka PR #533 (aqu1nex), port of Nerr/larp-nerr f73e22b (GPL-3.0-or-later): the
// instructions below are theirs, written for the fix, none the title's.
//
// sr_denoising:CS_TemporalResolve2_Water (9a33a94e28209a2f), the water reflections' temporal
// resolve, at full resolution (global illumination ultra): the tile and the quarter are made
// again from s75 (k = s75 >> 1, 1 at full resolution), and the pixel's doubling takes the shift
// 1 - k. With `draw.rs`'s `sr_water_resolve_back` and `gi_ultra.rs` it ends the black water at
// global illumination ultra.
&[
    Code {
        len: 78528,
        fnv: 0x50dd_1599_dd20_8467,
        from: 0x88,
        to: 0xe0,
        every_host: true,
        words: &[
            0x9007_814B, // 88 s_lshr_b32 s7, s75, 1: k, 1 at full resolution
            0x8F08_8107, // 8c s_lshl_b32 s8, s7, 1
            0x9006_080A, // 90 s_lshr_b32 s6, s10, s8: the tile, the group's number >> 2k
            0x8111_C110, // 94 s_add_i32 s17, s16, -1
            0x8711_110A, // 98 s_and_b32 s17, s10, s17: the quarter, the number & (s75 * s75 - 1)
            0x81E0_0781, // 9c s_sub_i32 s96, 1, s7: the doubling's shift
        ],
    },
    Code {
        len: 78528,
        fnv: 0x50dd_1599_dd20_8467,
        from: 0x1d0,
        to: 0x1d8,
        every_host: true,
        words: &[
            0x3402_1660, // 1d0 v_lshlrev_b32_e32 v1, s96, v11 (was 1): y
            0x3400_1460, // 1d4 v_lshlrev_b32_e32 v0, s96, v10 (was 1): x
        ],
    },
]
