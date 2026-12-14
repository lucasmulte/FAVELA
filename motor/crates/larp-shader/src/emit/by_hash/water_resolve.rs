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
    // PoolBoyVI, VODKA #1285 (skuza-oss/vodka, GPL-3.0; released in v0.7.1 0585b408). The nine
    // history candidates are in-bounds integer pixels (0x11e5c..0x11e88). The original
    // multiplies both axes by 0.5 even when equal widths (s[6:7], 0x1b8) skip reconstruction of
    // the previous frame's pixel at 0x11ea8..0x11f48. Convert first and halve only on that
    // reconstruction path. For nonnegative pixels uint(p) >> 1 equals uint(p * 0.5). The last
    // word is s_nop padding.
    Code {
        len: 78528,
        fnv: 0x50dd_1599_dd20_8467,
        from: 0x11e8c,
        to: 0x11ea8,
        every_host: true,
        words: &[
            0x87EA_067E, // s_and_b64 vcc, exec, s[6:7]
            0x7E1C_0F0E, // v_cvt_u32_f32 v14, v14
            0x7E1E_0F0F, // v_cvt_u32_f32 v15, v15
            0xBF87_002B, // s_cbranch_vccnz 0x11f48
            0x2C1C_1C81, // v_lshrrev_b32 v14, 1, v14
            0x2C1E_1E81, // v_lshrrev_b32 v15, 1, v15
        ],
    },
    // VODKA v0.7.1 (0585b408). Both output formats join at the first store. The three
    // following stores at (+1,0), (0,+1), (+1,+1) belong only to a half-resolution ray. At full
    // resolution they race the lanes for those pixels, even across tile boundaries. The first
    // store is the lane's own pixel. s96 still holds the shift above (0x9c). Use the nop at
    // 0x12f8c and the waitcnt (a no-op in translation) to branch after that store. Leave VCC
    // for the next format choice at 0x12fa4 unchanged.
    Code {
        len: 78528,
        fnv: 0x50dd_1599_dd20_8467,
        from: 0x12f7c,
        to: 0x12f80,
        every_host: true,
        words: &[0xBF82_0003], // packed output joins at 0x12f8c
    },
    Code {
        len: 78528,
        fnv: 0x50dd_1599_dd20_8467,
        from: 0x12f8c,
        to: 0x12fa4,
        every_host: true,
        words: &[
            0x4A0C_0081, // v_add_nc_u32 v6, 1, v0
            0x87EA_087E, // s_and_b64 vcc, exec, s[8:9]
            0xBF06_8060, // s_cmp_eq_u32 s96, 0
            0xF020_1F08, // image_store at (v0, v1), originally 0x12f9c
            0x0000_0D00,
            0xBF85_008C, // s_cbranch_scc1 0x131d4 (s_endpgm)
        ],
    },
]
