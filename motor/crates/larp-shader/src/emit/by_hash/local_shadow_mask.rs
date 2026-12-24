// The entries of `by_hash::LOCAL_SHADOW_MASK` (`LARP_LOCAL_SHADOW_ATLAS=1`, off unless set): data
// only, read by the code there; each program's cache key takes what applies to it (`rules_for`).
//
// The shadows the title traces for local lights (the option `rt_local_shadows` above its lowest
// level, which the engine holds at the lowest unless `LARP_RT_LOCAL_SHADOWS_HELD=0`) are kept by
// tile: a tile of 8 x 8 pixels that is all lit or all dark is one number in an image of tiles, and
// a tile with a penumbra has 64 bytes of its own in an atlas. Nine programs write or read those
// bytes, each as class << 6 | round(63 * sqrt(v)): the root of how much of the light arrives in
// six bits, and over them two bits the filters keep for themselves (how settled the value is).
//
// What lights the scene with the atlas does not take a byte apart that way. Each of the 240 pixel
// programs that look a tile up in it (1cd9bc634417a981 for one: the tile's number at 0x2938, the
// byte of the atlas at 0x2a98) and the compute programs that do read v = byte / 255 (0x2ab0), or,
// in the mode of the option's lowest level, two values of four bits a byte (0x2ac4). The lowest
// level's own programs write the atlas so (559d9f0184e15fe3, 0ea6fac38d096770, ...), into the
// same views the nine write (their UAVs 43 and 44), and the five that trace leave at their start
// in that mode. Of the title's 19,048 saved programs only the nine have the root's literals with
// the class's two bits beside them. So a byte of the nine
// is read wrong by its two upper bits and by its root: all of the light with class 0 as a quarter
// of it, none of it with class 3 as three quarters. A tile with bytes of its own stands out from
// its neighbours that are one number: blocks of 8 x 8 pixels in every penumbra.
//
// The edits make the nine write and read value << 2 | class with no root, the value being
// round(63 * v): a reader of byte / 255 then sees v to within the two bits of the class (3 / 255
// at most) and the step of 1 / 63, and the nine keep their class. Each instruction is checked
// before it is changed, with what stands beside it, all of a program's or none (`MaskEdit::apply`):
//
//   a byte read:     v_and_b32 t, 63, x         ->  v_bfe_u32 t, x, 2, 6      (the value)
//                    v_bfe_u32 c, x, 6, 2       ->  v_and_b32 c, 3, x         (the class)
//                    v_mul_legacy_f32 v, t, t   ->  v_mov_b32 v, t            (no root to undo)
//   a byte written:  v_sqrt_f32 a, x            ->  v_min_f32 a, 1.0, x       (no root; one at most)
//                    v_lshl_or_b32 d, c, 6, a   ->  v_lshl_or_b32 d, a, 2, c  (the value on top)
//   written with no class: the root goes, the stretch up to the conversion moves up by its four
//                    bytes and v_lshlrev_b32 d, 2, d comes last (`MaskEdit::Alone`)
//
// The price is in the dark: six bits with no root step by 1 / 63 of the light from the first,
// where the root's first step was 1 / 3969. The pictures are to say whether it shows.
//
// `LARP_LOCAL_SHADOW_MEAN=1` is the other half, apart from these edits (`LOCAL_SHADOW_SUMS`): the
// two filters end, for the tiles whose penumbra is wide, with a sum of nine values of the tile
// (the pixel's own and eight read from other lanes) that the title's code never divides. The root
// of a sum over one passes six bits and spills into the class. With the switch the sum is a
// ninth of what the `v_add_f32` that takes the ninth value makes (`lower`).
&[
    // CS_TraceShadowRays_Full (07c93bfb77fecebb): one byte of the last frame read, one written
    ShadowMask {
        len: 36608,
        fnv: 0x9505_05c0_774f_7e5b,
        edits: &[MaskEdit::Byte(0x81dc), MaskEdit::Square(0x81f8), MaskEdit::Root(0x8d34), MaskEdit::Join(0x8d6c)],
    },
    // CS_TraceShadowRays_FullAdaptive (dbdbf36298727135)
    ShadowMask {
        len: 72512,
        fnv: 0xb9d2_35c2_9630_452e,
        edits: &[
            MaskEdit::Byte(0x101d4),
            MaskEdit::Square(0x101f0),
            MaskEdit::Byte(0x1099c),
            MaskEdit::Square(0x109b8),
            MaskEdit::Root(0x11828),
            MaskEdit::Join(0x11860),
            MaskEdit::Root(0x11964),
            MaskEdit::Join(0x11980),
        ],
    },
    // CS_TraceShadowRays_Half (002e93a6cc2aa355): the two pixels a ray stands for
    ShadowMask {
        len: 41664,
        fnv: 0x5690_0878_bb3a_ee8d,
        edits: &[
            MaskEdit::Byte(0x89d0),
            MaskEdit::Square(0x89ec),
            MaskEdit::Byte(0x9178),
            MaskEdit::Square(0x9194),
            MaskEdit::Root(0x9fc4),
            MaskEdit::Join(0x9ffc),
            MaskEdit::Root(0xa0f4),
            MaskEdit::Join(0xa110),
        ],
    },
    // CS_TraceShadowRays_Quarter (0e64f14fae060d04): four pixels
    ShadowMask {
        len: 46144,
        fnv: 0x45c8_7111_6503_c504,
        edits: &[
            MaskEdit::Byte(0x8a64),
            MaskEdit::Square(0x8a80),
            MaskEdit::Byte(0x91e8),
            MaskEdit::Square(0x9204),
            MaskEdit::Byte(0x994c),
            MaskEdit::Square(0x9968),
            MaskEdit::Byte(0xa0ac),
            MaskEdit::Square(0xa0c8),
            MaskEdit::Root(0xaee0),
            MaskEdit::Join(0xaf18),
            MaskEdit::Root(0xaffc),
            MaskEdit::Join(0xb018),
            MaskEdit::Root(0xb0fc),
            MaskEdit::Join(0xb118),
            MaskEdit::Root(0xb1fc),
            MaskEdit::Join(0xb218),
        ],
    },
    // CS_TraceShadowRays_Eighth (96ccb14ef981fd85): eight pixels read, written two to a byte's place
    ShadowMask {
        len: 54848,
        fnv: 0x7d4f_6a98_8048_f8a5,
        edits: &[
            MaskEdit::Byte(0x8abc),
            MaskEdit::Square(0x8ad8),
            MaskEdit::Byte(0x9240),
            MaskEdit::Square(0x925c),
            MaskEdit::Byte(0x99bc),
            MaskEdit::Square(0x99d8),
            MaskEdit::Byte(0xa138),
            MaskEdit::Square(0xa154),
            MaskEdit::Byte(0xa8b8),
            MaskEdit::Square(0xa8d4),
            MaskEdit::Byte(0xb024),
            MaskEdit::Square(0xb040),
            MaskEdit::Byte(0xb790),
            MaskEdit::Square(0xb7ac),
            MaskEdit::Byte(0xbef4),
            MaskEdit::Square(0xbf10),
            MaskEdit::Root(0xcf20),
            MaskEdit::Join(0xcf40),
            MaskEdit::Root(0xd0b8),
            MaskEdit::Join(0xd0d8),
            MaskEdit::Root(0xd244),
            MaskEdit::Join(0xd260),
            MaskEdit::Root(0xd3cc),
            MaskEdit::Join(0xd3e8),
        ],
    },
    // CS_DenoiseShadowMaskPoissonDisc (b1eb5db361c10621): the pixel's own byte and eight around
    // it read; written where the tile's filter is none, and at the end
    ShadowMask {
        len: 9536,
        fnv: 0xb4e6_f7a4_f66f_a67a,
        edits: &[
            MaskEdit::Byte(0x264),
            MaskEdit::Square(0x280),
            MaskEdit::Root(0x634),
            MaskEdit::Join(0x664),
            MaskEdit::Byte(0x914),
            MaskEdit::Square(0x930),
            MaskEdit::Byte(0xc78),
            MaskEdit::Square(0xc94),
            MaskEdit::Byte(0xfdc),
            MaskEdit::Square(0xff8),
            MaskEdit::Byte(0x1340),
            MaskEdit::Square(0x135c),
            MaskEdit::Byte(0x16a8),
            MaskEdit::Square(0x16c4),
            MaskEdit::Byte(0x1a14),
            MaskEdit::Square(0x1a30),
            MaskEdit::Byte(0x1d7c),
            MaskEdit::Square(0x1d98),
            MaskEdit::Byte(0x20e0),
            MaskEdit::Square(0x20fc),
            MaskEdit::Root(0x2420),
            MaskEdit::Join(0x244c),
        ],
    },
    // CS_DenoiseShadowMaskPoissonDiscPacked (c07823591d4c66c0): the same, two tiles of four
    // columns to a group (as long as the other, another code)
    ShadowMask {
        len: 9536,
        fnv: 0xc068_29c0_7137_5be2,
        edits: &[
            MaskEdit::Byte(0x248),
            MaskEdit::Square(0x264),
            MaskEdit::Root(0x614),
            MaskEdit::Join(0x648),
            MaskEdit::Byte(0x8f4),
            MaskEdit::Square(0x910),
            MaskEdit::Byte(0xc58),
            MaskEdit::Square(0xc74),
            MaskEdit::Byte(0xfbc),
            MaskEdit::Square(0xfd8),
            MaskEdit::Byte(0x1320),
            MaskEdit::Square(0x133c),
            MaskEdit::Byte(0x1688),
            MaskEdit::Square(0x16a4),
            MaskEdit::Byte(0x19f4),
            MaskEdit::Square(0x1a10),
            MaskEdit::Byte(0x1d5c),
            MaskEdit::Square(0x1d78),
            MaskEdit::Byte(0x20b8),
            MaskEdit::Square(0x20d4),
            MaskEdit::Root(0x23e8),
            MaskEdit::Join(0x2414),
        ],
    },
    // CS_TraceShadowRays_ScreenSpaceOnlyFullRes (eb9a057a81d18c42): reads no byte; writes its
    // value with no class over it
    ShadowMask { len: 29632, fnv: 0x40c3_10aa_bce1_82f4, edits: &[MaskEdit::Alone { root: 0x60d0, cvt: 0x60ec }] },
    // CS_TraceShadowRays_ScreenSpaceOnlyCheckerboard (e6ac855a4cddb16d): reads no byte; writes the
    // pixel's own value with no class, and the other pixel's of the pair with one
    ShadowMask {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        edits: &[MaskEdit::Alone { root: 0x6ccc, cvt: 0x6cec }, MaskEdit::Root(0x6f50), MaskEdit::Join(0x6f94)],
    },
]
