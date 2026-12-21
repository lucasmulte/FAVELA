// The entries of `by_hash::GI_ULTRA_CACHE` (`LARP_GI_ULTRA_CACHE`, on unless `0` or `off`): data only,
// read by the code there; each program's cache key takes what applies to it (`rules_for`).
//
// The reflections' temporal resolves keep the reflection texels around a thread group (8 x 8
// pixels) in group memory, 8 x 8 texels from the group's corner less two: entry `x * 8 + y`, the
// colour's three dwords at `260 + 12 * entry`, the position at `4 + 4 * entry`, 1,536 bytes. With
// the reflections at half the screen's resolution, as the console runs them, a group and its
// neighbourhood of two are 8 x 8 texels. At global illumination ultra they are traced at the
// screen's resolution: 12 x 12 are read, entries nothing wrote among them, and a position past
// the 64th is a colour's dword.
//
// The wider cache has 16 entries a column, `x * 16 + y`, filled in three passes of the 64 threads
// (x to 15, y to 11), and the positions behind the colours at `3332 + 4 * entry`, in 4,608 bytes.
// The edits name the instructions that make the layout; what each must be before it is changed
// is checked (`CacheEdit::apply`), and one that is not leaves the whole program as it is. The
// shifts by 3 not named here are of `entry * 12` (an `entry * 4` beside each) and stay.
//
// The defect and this layout: larpcity/larp PR #5225 (zeldapkmn), as in skuza-oss/vodka #902
// (MarkPorohnja), GPL-3.0-or-later. The edits by field and their checks are FAVELA's; the
// instructions' places were checked against the programs' own code.
&[
    // CS_TemporalResolve2_Opaque_FrameStatistics (71883e40620a567a)
    WideCache {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        console_lds: 1536,
        lds: 4608,
        edits: &[
            CacheEdit::FillColumn(0x2a8),
            CacheEdit::FillRow(0x2ac),
            CacheEdit::Entry(0x3a8),
            CacheEdit::Position(0x478),
            CacheEdit::LastPass(0x480),
            CacheEdit::Entry(0x668),
            CacheEdit::Entry(0x7e8),
            CacheEdit::Position(0x868),
            CacheEdit::Position(0x938),
            CacheEdit::Position(0xa08),
            CacheEdit::Position(0xad8),
            CacheEdit::Position(0xba4),
        ],
    },
    // CS_TemporalResolve1_Alpha (34992f2b65a789a5)
    WideCache {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        console_lds: 1536,
        lds: 4608,
        edits: &[
            CacheEdit::FillColumn(0x2d0),
            CacheEdit::FillRow(0x2d4),
            CacheEdit::Entry(0x39c),
            CacheEdit::Position(0x470),
            CacheEdit::LastPass(0x478),
            CacheEdit::Entry(0x8c8),
            CacheEdit::Entry(0xa48),
            CacheEdit::Position(0xab0),
            CacheEdit::Entry(0xb6c),
            CacheEdit::Position(0xbd0),
            CacheEdit::Entry(0xc98),
            CacheEdit::Position(0xd00),
            CacheEdit::Entry(0xdd8),
            CacheEdit::Entry(0xddc),
            CacheEdit::Entry(0x1008),
            CacheEdit::Position(0x1020),
            CacheEdit::Entry(0x12b8),
            CacheEdit::Position(0x12d0),
        ],
    },
]
