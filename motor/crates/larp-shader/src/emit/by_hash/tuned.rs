// The entries of `by_hash::TUNED` (`LARP_TUNED_PROGRAMS`, off unless set): data only, read by the code
// there; a program's cache key takes what its entry makes of it (`rules_for`). Every word here is ours;
// what stays of the title's code is named by its place in it (`Title`), never copied.
//
// These compute programs are right as they are translated, and slow for what they do. In most, what is
// cheap for a console wave of 64 lanes (a loop over the wave's lanes, a value taken from one lane) is paid
// with group barriers on a card of 32-lane waves; in two, a dispatch of a few groups waits for one read
// after another; in one, the threads of a group read the same texels hundreds of times. In the form each
// has here it gives the same results. Checked on the processor, the translations of both forms run side by
// side over the same data: the first five, the hair's and the dilation to the bit; the job sort and the ray
// bins' two hand out the same slots in another order (among the threads, among host waves), which the
// console leaves to chance too.
//
// The sun shadows' classifiers (four programs, 1024 threads a group, a thread a tile of 16 x 16 pixels).
// A tile goes into up to two of 25 lists. The counters write how many tiles the group gives each list, the
// writers put the tile's record into its lists from the group's start on. The title does both with a loop
// over the lanes of each wave, a round for each list that occurs, and adds the waves up through group
// memory: about 2,900 of our group barriers for a group. Here:
// - a counter's tile adds one to its lists' counts in group memory: 2 barriers;
// - a writer's tile sets its bit in the word its 32 threads have in each list. One thread a list turns the
//   words into where each begins, and a tile's place is that and the bits under its own: the order the
//   title gives them, 4 barriers.
//
// The luminance grid (one console wave a group, a group 64 x 64 pixels, a thread 8 x 8 of them). For each
// pixel the title reads the same two texels, takes the logarithm of the same three numbers and makes some
// 60 more that are alike for the whole dispatch. Here they are made once, and what only the row changes once
// a row. As local waves the two host waves meet once, before what all threads counted is read, not twice
// for each pixel.
//
// The job sort and the hair's indices (a few groups each, and nothing else on the card meanwhile). A round
// of their loops reads one item a thread and waits for it before the next is asked for, though where the
// next lies is known. Here a round asks for eight, and waits once:
// - the sort (by the top byte, each thread's items 256 apart) counts the eight, then takes eight slots at
//   once; an item past the end adds nothing to its bin and is stored nowhere;
// - an index of the hair looks for the strip it lies in from the table's first entry on: the eight are
//   looked at from the last to the first, so that the first that holds it stays.
//
// The cascades' dilation (one console wave a group, a thread a pixel): the least and the greatest depth in a
// disc of 12 texels around each pixel, 441 texels read one by one by every thread. The 64 discs of a group
// lie in one window of 32 x 32 texels, and each row of a disc crosses the window's middle. Here a thread
// reads 16 texels of the window, half a row from its middle outwards, and leaves in group memory the least
// and the greatest up to each of them; a row of a pixel's disc is then two reads of group memory, one to the
// left and one to the right. The two rows of one texel, 12 from the middle, and the pixel's own texel are
// read as before: 19 texels a thread. The minima and maxima are of the same texels in another order, which
// only the sign of a zero or a NaN could tell, and a depth is neither.
//
// The ray bins' offsets (one console wave a group, eight rounds of the allocation idiom, two builds). Their
// code is the title's; as local waves each host wave reserves its own slots, with no barrier in the rounds
// (six in each before).
//
// The particles' two (one console wave a group, their own code), each host wave as a wave of its own:
// - The light atlas, a thread a texel of a particle's tile. The least and the greatest light of the lanes'
//   depth ranges and the OR of their masks only say which lights the wave goes over (0x36a0-0x3964): a
//   lane works at those of its own mask (0x3990). Each host wave goes over its own lanes'. A light outside
//   a lane's depth range that another lane of its wave brings in is the one thing that may differ, and it
//   does not reach that texel. The first-lane reads are of values alike in every lane (`Rule::WaveWideMade`
//   has their places; those at 0x3818-0x3820 come of constants and of textures sampled at one place for the
//   whole dispatch). No skip is left out, so a host wave enters the word loop, which only a lane in EXEC
//   ends (0x6128), with a lane in EXEC or not at all. The branches around the samples with derivatives
//   are the host wave's, so that each quad is whole.
// - The update, a thread a particle. The wave's least and greatest positions go into the emitter's bounds
//   by atomic minima and maxima of its first lane (0xdc14-0xdf58): those of each host wave make the same
//   bounds.
// Not in `padrao`: named, or with `todos`, until they have run on the card. Another form of the light atlas
// stood on it (`Rule::WaveWideMade` says why).
{
    use Piece::{Own, Title};
    const EVERY_LANE: &[u32] = &[
        // every lane, before the tiles past the end leave
        0xBE9E_0400, // s_mov_b64 s[30:31], s[0:1]
    ];
    // The writers: each tile's place in its lists.
    const PLACES: &[u32] = &[
        // the lanes that have a tile
        0xBE9C_047E, // s_mov_b64 s[28:29], exec
        // 25 lists of 32 words, a bit a thread: none yet
        0xBEFE_041E, // s_mov_b64 exec, s[30:31]
        0x7DA8_00FF, 0x0000_0320, // v_cmpx_gt_u32 exec, 800, v0
        0x340C_0082, // v_lshlrev_b32 v6, 2, v0
        0x7E0E_0280, // v_mov_b32 v7, 0
        0xD834_0000, 0x0000_0706, // ds_write_b32 v6, v7
        0xBEFE_041C, // s_mov_b64 exec, s[28:29]
        0xBF8A_0000, // s_barrier
        // each tile sets its bit in its 32 threads' word of both its lists (one past the 25 is none, as -1;
        // a tile of no list keeps address 0, so that nothing reads past the group's memory)
        0x2C0C_0085, // v_lshrrev_b32 v6, 5, v0
        0x7E0E_0281, // v_mov_b32 v7, 1
        0x340E_0F00, // v_lshlrev_b32 v7, v0, v7
        0x7E10_0280, // v_mov_b32 v8, 0
        0x7E12_0280, // v_mov_b32 v9, 0
        0x7DA8_0899, // v_cmpx_gt_u32 exec, 25, v4
        0xD746_0008, 0x0419_0B04, // v_lshl_add_u32 v8, v4, 5, v6
        0x3410_1082, // v_lshlrev_b32 v8, 2, v8
        0xD828_0000, 0x0000_0708, // ds_or_b32 v8, v7
        0xBEFE_041C, // s_mov_b64 exec, s[28:29]
        0x7DA8_0A99, // v_cmpx_gt_u32 exec, 25, v5
        0xD746_0009, 0x0419_0B05, // v_lshl_add_u32 v9, v5, 5, v6
        0x3412_1282, // v_lshlrev_b32 v9, 2, v9
        0xD828_0000, 0x0000_0709, // ds_or_b32 v9, v7
        0xBEFE_041C, // s_mov_b64 exec, s[28:29]
        0xBF8A_0000, // s_barrier
        // its place among the tiles of its word: the bits under its own
        0x4A0E_0EC1, // v_add_nc_u32 v7, -1, v7
        0xD8D8_0000, 0x0A00_0008, // ds_read_b32 v10, v8
        0x3614_1507, // v_and_b32 v10, v7, v10
        0xD764_000A, 0x0001_010A, // v_bcnt_u32_b32 v10, v10, 0
        0xD8D8_0000, 0x0B00_0009, // ds_read_b32 v11, v9
        0x3616_1707, // v_and_b32 v11, v7, v11
        0xD764_000B, 0x0001_010B, // v_bcnt_u32_b32 v11, v11, 0
        0xBEFE_041E, // s_mov_b64 exec, s[30:31]
        0xBF8A_0000, // s_barrier
        // thread L of the first 25: where each word of list L starts (the group's start in the list, the
        // list's start), in place of the word
        0x7DA8_0099, // v_cmpx_gt_u32 exec, 25, v0
        0xBF88_0017, // s_cbranch_execz summed
        0xF408_0008, 0xFA00_0040, // s_load_dwordx4 s[0:3], s[16:17], 0x40
        0xF408_0608, 0xFA00_0020, // s_load_dwordx4 s[24:27], s[16:17], 0x20
        0x7E18_0206, // v_mov_b32 v12, s6
        0x341A_0082, // v_lshlrev_b32 v13, 2, v0
        0xE030_3000, 0x8000_0C0C, // buffer_load_dword v12, v[12:13], s[0:3], 0 idxen offen
        0xE030_2000, 0x8006_0E00, // buffer_load_dword v14, v0, s[24:27], 0 idxen
        0x4A18_1D0C, // v_add_nc_u32 v12, v12, v14
        0x341A_0087, // v_lshlrev_b32 v13, 7, v0
        0xBE87_0380, // s_mov_b32 s7, 0
        // words:
        0xD8D8_0000, 0x0E00_000D, // ds_read_b32 v14, v13
        0xD834_0000, 0x0000_0C0D, // ds_write_b32 v13, v12
        0xD764_000C, 0x0002_190E, // v_bcnt_u32_b32 v12, v14, v12
        0x4A1A_1A84, // v_add_nc_u32 v13, 4, v13
        0x8107_8107, // s_add_i32 s7, s7, 1
        0xBF06_A007, // s_cmp_eq_u32 s7, 32
        0xBF84_FFF6, // s_cbranch_scc0 words
        // summed:
        0xBEFE_041C, // s_mov_b64 exec, s[28:29]
        0xBF8A_0000, // s_barrier
    ];
    const EVERY_LANE_COUNTED: &[u32] = &[
        // every lane, before the tiles past the end leave
        0xBE9E_040A, // s_mov_b64 s[30:31], s[10:11]
    ];
    // The counters: how many tiles of the group each list gets.
    const COUNTS: &[u32] = &[
        // the lanes that have a tile
        0xBE9C_047E, // s_mov_b64 s[28:29], exec
        // 25 counts, and whether the group's first thread has a tile: none yet
        0xBEFE_041E, // s_mov_b64 exec, s[30:31]
        0x7DA8_009A, // v_cmpx_gt_u32 exec, 26, v0
        0x340C_0082, // v_lshlrev_b32 v6, 2, v0
        0x7E0E_0280, // v_mov_b32 v7, 0
        0xD834_0000, 0x0000_0706, // ds_write_b32 v6, v7
        0xBEFE_041C, // s_mov_b64 exec, s[28:29]
        0xBF8A_0000, // s_barrier
        // each tile counts in both its lists (one past the 25 is none, as -1)
        0x7E0E_0281, // v_mov_b32 v7, 1
        0x7DA8_0499, // v_cmpx_gt_u32 exec, 25, v2
        0x340C_0482, // v_lshlrev_b32 v6, 2, v2
        0xD800_0000, 0x0000_0706, // ds_add_u32 v6, v7
        0xBEFE_041C, // s_mov_b64 exec, s[28:29]
        0x7DA8_0699, // v_cmpx_gt_u32 exec, 25, v3
        0x340C_0682, // v_lshlrev_b32 v6, 2, v3
        0xD800_0000, 0x0000_0706, // ds_add_u32 v6, v7
        0xBEFE_041C, // s_mov_b64 exec, s[28:29]
        0x7DA4_0080, // v_cmpx_eq_u32 exec, 0, v0
        0x7E0C_02FF, 0x0000_0064, // v_mov_b32 v6, 100
        0xD834_0000, 0x0000_0706, // ds_write_b32 v6, v7
        0xBEFE_041E, // s_mov_b64 exec, s[30:31]
        0xBF8A_0000, // s_barrier
        // thread L of the first 25 writes the count of list L (a group with no tile writes nothing)
        0x7DA8_0099, // v_cmpx_gt_u32 exec, 25, v0
        0x7E0C_02FF, 0x0000_0064, // v_mov_b32 v6, 100
        0xD8D8_0000, 0x0B00_0006, // ds_read_b32 v11, v6
        0x7DAA_1680, // v_cmpx_ne_u32 exec, 0, v11
        0x7E10_0206, // v_mov_b32 v8, s6
        0x3412_0082, // v_lshlrev_b32 v9, 2, v0
        0xD8D8_0000, 0x0A00_0009, // ds_read_b32 v10, v9
        0xF408_0008, 0xFA00_0040, // s_load_dwordx4 s[0:3], s[16:17], 0x40
        0xE070_3000, 0x8000_0A08, // buffer_store_dword v10, v[8:9], s[0:3], 0 idxen offen
        0xBF81_0000, // s_endpgm
    ];
    &[
        // CS_WriteRTClassificationResults
        Tuned {
            hash: 0x4e9b_58cc_637d_9272,
            len: 4544,
            fnv: 0x4fdb_e2f0_c8d3_ea21,
            waves: Waves::Same,
            own_lds: None,
            lds: None,
            code: &[
                Title(0x0, 0x134),
                Own(EVERY_LANE),
                Title(0x138, 0x24c),
                Own(PLACES),
                Own(&[
                    // the tile's record (x, y, flags: 8, 8, 16 bits) goes to its word's start plus its
                    // place, in both its lists
                    0x3404_0488, // v_lshlrev_b32 v2, 8, v2
                    0x3406_0690, // v_lshlrev_b32 v3, 16, v3
                    0xD772_000C, 0x040E_0302, // v_or3_b32 v12, v2, v1, v3
                    0x7E1A_030C, // v_mov_b32 v13, v12
                    0x7E1C_030C, // v_mov_b32 v14, v12
                    0x7E1E_030C, // v_mov_b32 v15, v12
                    0x7DA8_0899, // v_cmpx_gt_u32 exec, 25, v4
                    0xD8D8_0000, 0x0800_0008, // ds_read_b32 v8, v8
                    0x4A10_1508, // v_add_nc_u32 v8, v8, v10
                    0xE01C_2000, 0x8002_0C08, // buffer_store_format_xyzw v[12:15], v8, s[8:11], 0 idxen
                    0xBEFE_041C, // s_mov_b64 exec, s[28:29]
                    0x7DA8_0A99, // v_cmpx_gt_u32 exec, 25, v5
                    0xD8D8_0000, 0x0900_0009, // ds_read_b32 v9, v9
                    0x4A12_1709, // v_add_nc_u32 v9, v9, v11
                    0xE01C_2000, 0x8002_0C09, // buffer_store_format_xyzw v[12:15], v9, s[8:11], 0 idxen
                    0xBF81_0000, // s_endpgm
                ]),
            ],
        },
        // CS_WriteRasterClassificationResults: the same, with the lists in another view (s[12:15])
        Tuned {
            hash: 0xb8f3_f797_9d6b_bc50,
            len: 4544,
            fnv: 0xd906_e19b_df67_973c,
            waves: Waves::Same,
            own_lds: None,
            lds: None,
            code: &[
                Title(0x0, 0x134),
                Own(EVERY_LANE),
                Title(0x138, 0x25c),
                Own(PLACES),
                Own(&[
                    // the tile's record (x, y, flags: 8, 8, 16 bits) goes to its word's start plus its
                    // place, in both its lists
                    0x3404_0488, // v_lshlrev_b32 v2, 8, v2
                    0x3406_0690, // v_lshlrev_b32 v3, 16, v3
                    0xD772_000C, 0x040E_0302, // v_or3_b32 v12, v2, v1, v3
                    0x7E1A_030C, // v_mov_b32 v13, v12
                    0x7E1C_030C, // v_mov_b32 v14, v12
                    0x7E1E_030C, // v_mov_b32 v15, v12
                    0x7DA8_0899, // v_cmpx_gt_u32 exec, 25, v4
                    0xD8D8_0000, 0x0800_0008, // ds_read_b32 v8, v8
                    0x4A10_1508, // v_add_nc_u32 v8, v8, v10
                    0xE01C_2000, 0x8003_0C08, // buffer_store_format_xyzw v[12:15], v8, s[12:15], 0 idxen
                    0xBEFE_041C, // s_mov_b64 exec, s[28:29]
                    0x7DA8_0A99, // v_cmpx_gt_u32 exec, 25, v5
                    0xD8D8_0000, 0x0900_0009, // ds_read_b32 v9, v9
                    0x4A12_1709, // v_add_nc_u32 v9, v9, v11
                    0xE01C_2000, 0x8003_0C09, // buffer_store_format_xyzw v[12:15], v9, s[12:15], 0 idxen
                    0xBF81_0000, // s_endpgm
                ]),
            ],
        },
        // CS_CalcRTClassificationListCounts
        Tuned {
            hash: 0x6735_3810_417f_6c19,
            len: 4800,
            fnv: 0xf674_d57a_15df_1e2c,
            waves: Waves::Same,
            own_lds: None,
            lds: None,
            code: &[
                Title(0x0, 0x138),
                Own(EVERY_LANE_COUNTED),
                Title(0x13c, 0x250),
                Own(COUNTS),
            ],
        },
        // CS_CalcRasterClassificationListCounts: the same
        Tuned {
            hash: 0xeae3_498e_6553_afa8,
            len: 4864,
            fnv: 0x42c4_d6d2_d42c_eca5,
            waves: Waves::Same,
            own_lds: None,
            lds: None,
            code: &[
                Title(0x0, 0x138),
                Own(EVERY_LANE_COUNTED),
                Title(0x13c, 0x260),
                Own(COUNTS),
            ],
        },
        // CS_ComputeLuminanceBilateralGrid
        Tuned {
            hash: 0xfd46_5200_3220_8bed,
            len: 2816,
            fnv: 0x7ebe_ae6e_3b6b_3fc3,
            waves: Waves::Slots,
            own_lds: Some(2048),
            lds: None,
            code: &[
                Title(0x0, 0x178),
                Title(0x1c8, 0x1d0),
                Title(0x1e0, 0x1f0),
                Title(0x254, 0x3c0),
                Title(0x520, 0x528),
                Own(&[
                    // what is the same for every pixel goes where the loops do not write: 24 numbers of the
                    // two texels
                    0x7E78_0330, // v_mov_b32 v60, v48
                    0x7E7A_0335, // v_mov_b32 v61, v53
                    0x7E7C_030D, // v_mov_b32 v62, v13
                    0x7E7E_031D, // v_mov_b32 v63, v29
                    0x7E80_0317, // v_mov_b32 v64, v23
                    0x7E82_030F, // v_mov_b32 v65, v15
                    0x7E84_0327, // v_mov_b32 v66, v39
                    0x7E86_0328, // v_mov_b32 v67, v40
                    0x7E88_0337, // v_mov_b32 v68, v55
                    0x7E8A_031F, // v_mov_b32 v69, v31
                    0x7E8C_0320, // v_mov_b32 v70, v32
                    0x7E8E_0310, // v_mov_b32 v71, v16
                    0x7E90_0314, // v_mov_b32 v72, v20
                    0x7E92_0322, // v_mov_b32 v73, v34
                    0x7E94_032F, // v_mov_b32 v74, v47
                    0x7E96_0323, // v_mov_b32 v75, v35
                    0x7E98_0324, // v_mov_b32 v76, v36
                    0x7E9A_0312, // v_mov_b32 v77, v18
                    0x7E9C_032A, // v_mov_b32 v78, v42
                    0x7E9E_032B, // v_mov_b32 v79, v43
                    0x7EA0_032C, // v_mov_b32 v80, v44
                    0x7EA2_030E, // v_mov_b32 v81, v14
                    0x7EA4_0326, // v_mov_b32 v82, v38
                    0x7EA6_0313, // v_mov_b32 v83, v19
                    // and the scale of the bins, one over the logarithm of the range
                    0x7E1E_4F08, // v_log_f32 v15, v8
                    0x7EB4_4F07, // v_log_f32 v90, v7
                    0x081E_B50F, // v_sub_f32 v15, v15, v90
                    0x201E_1EFF, 0x322B_CC77, // v_max_f32 v15, 0x322bcc77, v15
                    0x7EB6_550F, // v_rcp_f32 v91, v15
                ]),
                // row:
                Title(0x178, 0x1ac),
                Title(0x200, 0x210),
                Title(0x220, 0x228),
                Own(&[
                    // what only the row changes: the texels' numbers at its height
                    0x7EA8_033C, // v_mov_b32 v84, v60
                    0x56A8_3542, // v_fmac_f32 v84, v66, v26
                    0x7EAA_033D, // v_mov_b32 v85, v61
                    0x56AA_3543, // v_fmac_f32 v85, v67, v26
                    0x7EAC_033E, // v_mov_b32 v86, v62
                    0x56AC_3544, // v_fmac_f32 v86, v68, v26
                    0x7EAE_033F, // v_mov_b32 v87, v63
                    0x56AE_2D45, // v_fmac_f32 v87, v69, v22
                    0x7EB0_0340, // v_mov_b32 v88, v64
                    0x56B0_2D46, // v_fmac_f32 v88, v70, v22
                    0x7EB2_0341, // v_mov_b32 v89, v65
                    0x56B2_2D47, // v_fmac_f32 v89, v71, v22
                    0x08AE_A957, // v_sub_f32 v87, v87, v84
                    0x56A8_5D57, // v_fmac_f32 v84, v87, v46
                    0x08B0_AB58, // v_sub_f32 v88, v88, v85
                    0x56AA_5D58, // v_fmac_f32 v85, v88, v46
                    0x08B2_AD59, // v_sub_f32 v89, v89, v86
                    0x56AC_5D59, // v_fmac_f32 v86, v89, v46
                ]),
                // pixel:
                Title(0x1b0, 0x1c0),
                Own(&[
                    // a pixel off the picture
                    0xBF88_009E, // s_cbranch_execz next
                ]),
                Title(0x1d0, 0x1e0),
                Title(0x1f0, 0x200),
                Title(0x210, 0x220),
                Title(0x228, 0x250),
                Own(&[
                    // the texels' numbers at the pixel's own place in the row
                    0x7E28_0348, // v_mov_b32 v20, v72
                    0x5628_334E, // v_fmac_f32 v20, v78, v25
                    0x7E44_0349, // v_mov_b32 v34, v73
                    0x5644_334F, // v_fmac_f32 v34, v79, v25
                    0x7E5E_034A, // v_mov_b32 v47, v74
                    0x565E_3350, // v_fmac_f32 v47, v80, v25
                    0x7E46_034B, // v_mov_b32 v35, v75
                    0x5646_2B51, // v_fmac_f32 v35, v81, v21
                    0x7E48_034C, // v_mov_b32 v36, v76
                    0x5648_2B52, // v_fmac_f32 v36, v82, v21
                    0x7E24_034D, // v_mov_b32 v18, v77
                    0x5624_2B53, // v_fmac_f32 v18, v83, v21
                    0x0846_2923, // v_sub_f32 v35, v35, v20
                    0x5628_5B23, // v_fmac_f32 v20, v35, v45
                    0x0848_4524, // v_sub_f32 v36, v36, v34
                    0x5644_5B24, // v_fmac_f32 v34, v36, v45
                    0x0824_5F12, // v_sub_f32 v18, v18, v47
                    0x565E_5B12, // v_fmac_f32 v47, v18, v45
                    0x0E1C_6756, // v_mul_legacy_f32 v14, v86, v51
                    0x0E1E_6354, // v_mul_legacy_f32 v15, v84, v49
                    0x0E20_6555, // v_mul_legacy_f32 v16, v85, v50
                ]),
                Title(0x430, 0x520),
                Title(0x52c, 0x548),
                Title(0x54c, 0x554),
                Title(0x558, 0x560),
                Title(0x564, 0x56c),
                Title(0x574, 0x578),
                Own(&[
                    // the bin of the pixel, with the scale made once
                    0x081A_B50D, // v_sub_f32 v13, v13, v90
                    0x0E1A_1B5B, // v_mul_legacy_f32 v13, v91, v13
                ]),
                Title(0x584, 0x620),
                // next:
                Title(0x620, 0x62c),
                Own(&[
                    0xBF84_FF59, // s_cbranch_scc0 pixel
                ]),
                Title(0x630, 0x638),
                Own(&[
                    0xBF84_FF31, // s_cbranch_scc0 row
                    // the bins of all threads are read from here on (one console wave needs no barrier for
                    // it, two host waves do)
                    0xBF8A_0000, // s_barrier
                ]),
                Title(0x63c, 0xb00),
            ],
        },
        // CS_VirtualTable_SortJobs
        Tuned {
            hash: 0xb131_7a69_b110_72be,
            len: 768,
            fnv: 0xf157_4090_caa9_9511,
            waves: Waves::Same,
            own_lds: None,
            lds: None,
            code: &[
                Title(0x0, 0x54),
                Own(&[
                    0x7E3C_0281, // v_mov_b32 v30, 1
                ]),
                Title(0x54, 0x6c),
                Own(&[
                    0xBF88_0066, // s_cbranch_execz counted
                ]),
                Title(0x70, 0x74),
                Title(0x78, 0x7c),
                Own(&[
                    0xBF82_0001, // s_branch count
                ]),
                // count more:
                Title(0x88, 0x8c),
                Own(&[
                    // count:
                    // eight of the thread's items are asked for together, and counted in their bins (one
                    // past the end counts none)
                    0x4A1A_0AFF, 0x0000_0100, // v_add_nc_u32 v13, 256, v5
                    0x4A1C_0AFF, 0x0000_0200, // v_add_nc_u32 v14, 512, v5
                    0x4A1E_0AFF, 0x0000_0300, // v_add_nc_u32 v15, 768, v5
                    0x4A20_0AFF, 0x0000_0400, // v_add_nc_u32 v16, 1024, v5
                    0x4A22_0AFF, 0x0000_0500, // v_add_nc_u32 v17, 1280, v5
                    0x4A24_0AFF, 0x0000_0600, // v_add_nc_u32 v18, 1536, v5
                    0x4A26_0AFF, 0x0000_0700, // v_add_nc_u32 v19, 1792, v5
                    0xE000_2000, 0x8000_0C05, // buffer_load_format_x v12, v5, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_0D0D, // buffer_load_format_x v13, v13, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_0E0E, // buffer_load_format_x v14, v14, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_0F0F, // buffer_load_format_x v15, v15, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_1010, // buffer_load_format_x v16, v16, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_1111, // buffer_load_format_x v17, v17, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_1212, // buffer_load_format_x v18, v18, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_1313, // buffer_load_format_x v19, v19, s[0:3], 0 idxen
                ]),
                Title(0xac, 0xb0),
                Own(&[
                    0x2C3A_1898, // v_lshrrev_b32 v29, 24, v12
                    0x343A_3A82, // v_lshlrev_b32 v29, 2, v29
                    0x7D88_0B04, // v_cmp_gt_u32 vcc, v4, v5
                    0x023E_3C80, // v_cndmask_b32 v31, 0, v30, vcc
                    0xD800_0000, 0x0000_1F1D, // ds_add_u32 v29, v31
                    0x2C3A_1A98, // v_lshrrev_b32 v29, 24, v13
                    0x343A_3A82, // v_lshlrev_b32 v29, 2, v29
                    0x4A38_0AFF, 0x0000_0100, // v_add_nc_u32 v28, 256, v5
                    0x7D88_3904, // v_cmp_gt_u32 vcc, v4, v28
                    0x023E_3C80, // v_cndmask_b32 v31, 0, v30, vcc
                    0xD800_0000, 0x0000_1F1D, // ds_add_u32 v29, v31
                    // the same for the other six
                    0x2C3A_1C98, 0x343A_3A82, 0x4A38_0AFF, 0x0000_0200, 0x7D88_3904, 0x023E_3C80, 0xD800_0000,
                    0x0000_1F1D, 0x2C3A_1E98, 0x343A_3A82, 0x4A38_0AFF, 0x0000_0300, 0x7D88_3904, 0x023E_3C80,
                    0xD800_0000, 0x0000_1F1D, 0x2C3A_2098, 0x343A_3A82, 0x4A38_0AFF, 0x0000_0400, 0x7D88_3904,
                    0x023E_3C80, 0xD800_0000, 0x0000_1F1D, 0x2C3A_2298, 0x343A_3A82, 0x4A38_0AFF, 0x0000_0500,
                    0x7D88_3904, 0x023E_3C80, 0xD800_0000, 0x0000_1F1D, 0x2C3A_2498, 0x343A_3A82, 0x4A38_0AFF,
                    0x0000_0600, 0x7D88_3904, 0x023E_3C80, 0xD800_0000, 0x0000_1F1D, 0x2C3A_2698, 0x343A_3A82,
                    0x4A38_0AFF, 0x0000_0700, 0x7D88_3904, 0x023E_3C80, 0xD800_0000, 0x0000_1F1D,
                    // the lanes with items left go on
                    0x4A0A_0AFF, 0x0000_0800, // v_add_nc_u32 v5, 2048, v5
                    0x7DA6_0B04, // v_cmpx_le_u32 exec, v4, v5
                    0x8A08_7E08, // s_andn2_b32 s8, s8, exec_lo
                    0xBF85_FF9D, // s_cbranch_scc1 count more
                ]),
                // counted:
                Title(0xd0, 0xd4),
                Own(&[
                    // which threads have items, once more
                    0x7D88_1704, // v_cmp_gt_u32 vcc, v4, v11
                ]),
                Title(0xd4, 0x1fc),
                Own(&[
                    0xBF88_00B4, // s_cbranch_execz end
                ]),
                Title(0x200, 0x20c),
                Own(&[
                    0xBF82_0001, // s_branch place
                ]),
                // place more:
                Title(0x218, 0x21c),
                Own(&[
                    // place:
                    // the same eight again: each takes its slot, all before the first is waited for
                    0x4A1A_16FF, 0x0000_0100, // v_add_nc_u32 v13, 256, v11
                    0x4A1C_16FF, 0x0000_0200, // v_add_nc_u32 v14, 512, v11
                    0x4A1E_16FF, 0x0000_0300, // v_add_nc_u32 v15, 768, v11
                    0x4A20_16FF, 0x0000_0400, // v_add_nc_u32 v16, 1024, v11
                    0x4A22_16FF, 0x0000_0500, // v_add_nc_u32 v17, 1280, v11
                    0x4A24_16FF, 0x0000_0600, // v_add_nc_u32 v18, 1536, v11
                    0x4A26_16FF, 0x0000_0700, // v_add_nc_u32 v19, 1792, v11
                    0xE000_2000, 0x8000_0C0B, // buffer_load_format_x v12, v11, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_0D0D, // buffer_load_format_x v13, v13, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_0E0E, // buffer_load_format_x v14, v14, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_0F0F, // buffer_load_format_x v15, v15, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_1010, // buffer_load_format_x v16, v16, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_1111, // buffer_load_format_x v17, v17, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_1212, // buffer_load_format_x v18, v18, s[0:3], 0 idxen
                    0xE000_2000, 0x8000_1313, // buffer_load_format_x v19, v19, s[0:3], 0 idxen
                ]),
                Title(0x23c, 0x240),
                Own(&[
                    0x2C3A_1898, // v_lshrrev_b32 v29, 24, v12
                    0x343A_3A82, // v_lshlrev_b32 v29, 2, v29
                    0x7D88_1704, // v_cmp_gt_u32 vcc, v4, v11
                    0x023E_3C80, // v_cndmask_b32 v31, 0, v30, vcc
                    0xD880_0500, 0x1400_1F1D, // ds_add_rtn_u32 v20, v29, v31
                    0x2C3A_1A98, // v_lshrrev_b32 v29, 24, v13
                    0x343A_3A82, // v_lshlrev_b32 v29, 2, v29
                    0x4A38_16FF, 0x0000_0100, // v_add_nc_u32 v28, 256, v11
                    0x7D88_3904, // v_cmp_gt_u32 vcc, v4, v28
                    0x023E_3C80, // v_cndmask_b32 v31, 0, v30, vcc
                    0xD880_0500, 0x1500_1F1D, // ds_add_rtn_u32 v21, v29, v31
                    // the same for the other six
                    0x2C3A_1C98, 0x343A_3A82, 0x4A38_16FF, 0x0000_0200, 0x7D88_3904, 0x023E_3C80, 0xD880_0500,
                    0x1600_1F1D, 0x2C3A_1E98, 0x343A_3A82, 0x4A38_16FF, 0x0000_0300, 0x7D88_3904, 0x023E_3C80,
                    0xD880_0500, 0x1700_1F1D, 0x2C3A_2098, 0x343A_3A82, 0x4A38_16FF, 0x0000_0400, 0x7D88_3904,
                    0x023E_3C80, 0xD880_0500, 0x1800_1F1D, 0x2C3A_2298, 0x343A_3A82, 0x4A38_16FF, 0x0000_0500,
                    0x7D88_3904, 0x023E_3C80, 0xD880_0500, 0x1900_1F1D, 0x2C3A_2498, 0x343A_3A82, 0x4A38_16FF,
                    0x0000_0600, 0x7D88_3904, 0x023E_3C80, 0xD880_0500, 0x1A00_1F1D, 0x2C3A_2698, 0x343A_3A82,
                    0x4A38_16FF, 0x0000_0700, 0x7D88_3904, 0x023E_3C80, 0xD880_0500, 0x1B00_1F1D,
                    // and goes there, but for those past the end
                    0x7E0A_030C, // v_mov_b32 v5, v12
                    0x7E0C_030C, // v_mov_b32 v6, v12
                    0x7E0E_030C, // v_mov_b32 v7, v12
                    0x7E10_030C, // v_mov_b32 v8, v12
                    0xE01C_2000, 0x8001_0514, // buffer_store_format_xyzw v[5:8], v20, s[4:7], 0 idxen
                    0x4A38_16FF, 0x0000_0100, // v_add_nc_u32 v28, 256, v11
                    0x7DA8_3904, // v_cmpx_gt_u32 exec, v4, v28
                    0xBF88_0042, // s_cbranch_execz placed
                    0x7E0A_030D, // v_mov_b32 v5, v13
                    0x7E0C_030D, // v_mov_b32 v6, v13
                    0x7E0E_030D, // v_mov_b32 v7, v13
                    0x7E10_030D, // v_mov_b32 v8, v13
                    0xE01C_2000, 0x8001_0515, // buffer_store_format_xyzw v[5:8], v21, s[4:7], 0 idxen
                    // the same for the other six
                    0x4A38_16FF, 0x0000_0200, 0x7DA8_3904, 0xBF88_0038, 0x7E0A_030E, 0x7E0C_030E, 0x7E0E_030E,
                    0x7E10_030E, 0xE01C_2000, 0x8001_0516, 0x4A38_16FF, 0x0000_0300, 0x7DA8_3904, 0xBF88_002E,
                    0x7E0A_030F, 0x7E0C_030F, 0x7E0E_030F, 0x7E10_030F, 0xE01C_2000, 0x8001_0517, 0x4A38_16FF,
                    0x0000_0400, 0x7DA8_3904, 0xBF88_0024, 0x7E0A_0310, 0x7E0C_0310, 0x7E0E_0310, 0x7E10_0310,
                    0xE01C_2000, 0x8001_0518, 0x4A38_16FF, 0x0000_0500, 0x7DA8_3904, 0xBF88_001A, 0x7E0A_0311,
                    0x7E0C_0311, 0x7E0E_0311, 0x7E10_0311, 0xE01C_2000, 0x8001_0519, 0x4A38_16FF, 0x0000_0600,
                    0x7DA8_3904, 0xBF88_0010, 0x7E0A_0312, 0x7E0C_0312, 0x7E0E_0312, 0x7E10_0312, 0xE01C_2000,
                    0x8001_051A, 0x4A38_16FF, 0x0000_0700, 0x7DA8_3904, 0xBF88_0006, 0x7E0A_0313, 0x7E0C_0313,
                    0x7E0E_0313, 0x7E10_0313, 0xE01C_2000, 0x8001_051B,
                    // placed:
                    // the lanes with items left go on
                    0xBEFE_030A, // s_mov_b32 exec_lo, s10
                    0x4A16_16FF, 0x0000_0800, // v_add_nc_u32 v11, 2048, v11
                    0x7DA6_1704, // v_cmpx_le_u32 exec, v4, v11
                    0x8A08_7E08, // s_andn2_b32 s8, s8, exec_lo
                    0xBF85_FF50, // s_cbranch_scc1 place more
                ]),
                // end:
                Title(0x278, 0x300),
            ],
        },
        // CSGenerateHairIB
        Tuned {
            hash: 0x4842_6bae_580a_080c,
            len: 704,
            fnv: 0x750a_badc_4844_4be0,
            waves: Waves::Same,
            own_lds: None,
            lds: None,
            code: &[
                Title(0x0, 0x40),
                Own(&[
                    0xBF85_008F, // s_cbranch_scc1 found
                ]),
                Title(0x44, 0x4c),
                Own(&[
                    0xBEA0_03FF, 0x0FFF_FFFF, // s_mov_b32 s32, 0xfffffff
                    0xBEA1_03FF, 0x01FF_FFFF, // s_mov_b32 s33, 0x1ffffff
                    // strips:
                    // eight entries of the table are asked for together
                    0x8109_060A, // s_add_i32 s9, s10, s6
                    0x9300_9809, // s_mul_i32 s0, s9, 24
                    0xF424_0406, 0x0000_0008, // s_buffer_load_dwordx2 s[16:17], s[12:15], s0, 0x8
                    0xF424_0486, 0x0000_0020, // s_buffer_load_dwordx2 s[18:19], s[12:15], s0, 0x20
                    0xF424_0506, 0x0000_0038, // s_buffer_load_dwordx2 s[20:21], s[12:15], s0, 0x38
                    0xF424_0586, 0x0000_0050, // s_buffer_load_dwordx2 s[22:23], s[12:15], s0, 0x50
                    0xF424_0606, 0x0000_0068, // s_buffer_load_dwordx2 s[24:25], s[12:15], s0, 0x68
                    0xF424_0686, 0x0000_0080, // s_buffer_load_dwordx2 s[26:27], s[12:15], s0, 0x80
                    0xF424_0706, 0x0000_0098, // s_buffer_load_dwordx2 s[28:29], s[12:15], s0, 0x98
                    0xF424_0786, 0x0000_00B0, // s_buffer_load_dwordx2 s[30:31], s[12:15], s0, 0xb0
                    // and looked at from the last to the first, so that the first strip that holds the
                    // index stays; one past the table holds none
                    0x871E_201E, // s_and_b32 s30, s30, s32
                    0x871F_211F, // s_and_b32 s31, s31, s33
                    0x8100_870A, // s_add_i32 s0, s10, 7
                    0xBF0A_0700, // s_cmp_lt_u32 s0, s7
                    0x851F_801F, // s_cselect_b32 s31, s31, 0
                    0x811F_1F1E, // s_add_i32 s31, s30, s31
                    0xD4C3_006A, 0x0002_001E, // v_cmp_le_u32 vcc, s30, v0
                    0xD4C4_0000, 0x0002_001F, // v_cmp_gt_u32 s[0:1], s31, v0
                    0x87EA_006A, // s_and_b64 vcc, vcc, s[0:1]
                    0x8100_8709, // s_add_i32 s0, s9, 7
                    0x7E04_0200, // v_mov_b32 v2, s0
                    0x0202_0501, // v_cndmask_b32 v1, v1, v2, vcc
                    // the same for the other seven, the last without the question whether the table has it
                    0x871C_201C, 0x871D_211D, 0x8100_860A, 0xBF0A_0700, 0x851D_801D, 0x811D_1D1C, 0xD4C3_006A,
                    0x0002_001C, 0xD4C4_0000, 0x0002_001D, 0x87EA_006A, 0x8100_8609, 0x7E04_0200, 0x0202_0501,
                    0x871A_201A, 0x871B_211B, 0x8100_850A, 0xBF0A_0700, 0x851B_801B, 0x811B_1B1A, 0xD4C3_006A,
                    0x0002_001A, 0xD4C4_0000, 0x0002_001B, 0x87EA_006A, 0x8100_8509, 0x7E04_0200, 0x0202_0501,
                    0x8718_2018, 0x8719_2119, 0x8100_840A, 0xBF0A_0700, 0x8519_8019, 0x8119_1918, 0xD4C3_006A,
                    0x0002_0018, 0xD4C4_0000, 0x0002_0019, 0x87EA_006A, 0x8100_8409, 0x7E04_0200, 0x0202_0501,
                    0x8716_2016, 0x8717_2117, 0x8100_830A, 0xBF0A_0700, 0x8517_8017, 0x8117_1716, 0xD4C3_006A,
                    0x0002_0016, 0xD4C4_0000, 0x0002_0017, 0x87EA_006A, 0x8100_8309, 0x7E04_0200, 0x0202_0501,
                    0x8714_2014, 0x8715_2115, 0x8100_820A, 0xBF0A_0700, 0x8515_8015, 0x8115_1514, 0xD4C3_006A,
                    0x0002_0014, 0xD4C4_0000, 0x0002_0015, 0x87EA_006A, 0x8100_8209, 0x7E04_0200, 0x0202_0501,
                    0x8712_2012, 0x8713_2113, 0x8100_810A, 0xBF0A_0700, 0x8513_8013, 0x8113_1312, 0xD4C3_006A,
                    0x0002_0012, 0xD4C4_0000, 0x0002_0013, 0x87EA_006A, 0x8100_8109, 0x7E04_0200, 0x0202_0501,
                    0x8710_2010, 0x8711_2111, 0x8111_1110, 0xD4C3_006A, 0x0002_0010, 0xD4C4_0000, 0x0002_0011,
                    0x87EA_006A, 0x8100_8009, 0x7E04_0200, 0x0202_0501,
                    // the lanes that found theirs leave
                    0x7D8A_02C1, // v_cmp_ne_u32 vcc, -1, v1
                    0xBE80_246A, // s_and_saveexec_b64 s[0:1], vcc
                ]),
                Title(0x98, 0x9c),
                Own(&[
                    0xBF84_0005, // s_cbranch_scc0 done
                ]),
                Title(0xa0, 0xa4),
                Own(&[
                    0x810A_880A, // s_add_i32 s10, s10, 8
                ]),
                Title(0xa8, 0xac),
                Own(&[
                    0xBF84_FF79, // s_cbranch_scc0 strips
                ]),
                Title(0xb0, 0xb4),
                // done:
                Title(0xb4, 0xb8),
                // found:
                Title(0xb8, 0x2c0),
            ],
        },
        // CS_MinMaxDilate5x5
        Tuned {
            hash: 0x10ef_cf59_eb60_cca7,
            len: 11008,
            fnv: 0xac90_6cb7_23ba_f290,
            waves: Waves::Same,
            own_lds: None,
            lds: Some(8192),
            code: &[
                // the pixel, the edges of the picture's part, the view, and which pixels make the next
                // smaller picture
                Title(0x0, 0xc8),
                Title(0x16c, 0x170),
                Own(&[
                    // the group's discs lie in one window of 32 x 32 texels. A thread reads 16 of a row,
                    // from the window's middle outwards: an even one to the left, an odd one to the right,
                    // each kept inside the picture's part as the title does
                    0x362E_0081, // v_and_b32 v23, 1, v0
                    0x8F12_8306, // s_lshl_b32 s18, s6, 3
                    0xD746_0016, 0x0305_0317, // v_lshl_add_u32 v22, v23, 1, -1
                    0xD76D_0017, 0x020C_2517, // v_add3_u32 v23, v23, s18, 3
                    0x2C2A_0081, // v_lshrrev_b32 v21, 1, v0
                    0xD76D_0015, 0x0330_0715, // v_add3_u32 v21, v21, s3, -12
                    0x2428_2E80, // v_max_i32 v20, 0, v23
                    0x2228_2802, // v_min_i32 v20, s2, v20
                    0x242A_2A00, // v_max_i32 v21, s0, v21
                    0x222A_2A01, // v_min_i32 v21, s1, v21
                    0xF000_1308, 0x0002_1E14, // image_load v[30:31], v[20:21], s[8:15] dmask:0x3
                    0x4A2E_2F16, // v_add_nc_u32 v23, v22, v23
                    0x2428_2E80, // v_max_i32 v20, 0, v23
                    0x2228_2802, // v_min_i32 v20, s2, v20
                    0xF000_1308, 0x0002_2014, // image_load v[32:33], v[20:21], s[8:15] dmask:0x3
                    // the same for the other fourteen
                    0x4A2E_2F16, 0x2428_2E80, 0x2228_2802, 0xF000_1308, 0x0002_2214, 0x4A2E_2F16, 0x2428_2E80,
                    0x2228_2802, 0xF000_1308, 0x0002_2414, 0x4A2E_2F16, 0x2428_2E80, 0x2228_2802, 0xF000_1308,
                    0x0002_2614, 0x4A2E_2F16, 0x2428_2E80, 0x2228_2802, 0xF000_1308, 0x0002_2814, 0x4A2E_2F16,
                    0x2428_2E80, 0x2228_2802, 0xF000_1308, 0x0002_2A14, 0x4A2E_2F16, 0x2428_2E80, 0x2228_2802,
                    0xF000_1308, 0x0002_2C14, 0x4A2E_2F16, 0x2428_2E80, 0x2228_2802, 0xF000_1308, 0x0002_2E14,
                    0x4A2E_2F16, 0x2428_2E80, 0x2228_2802, 0xF000_1308, 0x0002_3014, 0x4A2E_2F16, 0x2428_2E80,
                    0x2228_2802, 0xF000_1308, 0x0002_3214, 0x4A2E_2F16, 0x2428_2E80, 0x2228_2802, 0xF000_1308,
                    0x0002_3414, 0x4A2E_2F16, 0x2428_2E80, 0x2228_2802, 0xF000_1308, 0x0002_3614, 0x4A2E_2F16,
                    0x2428_2E80, 0x2228_2802, 0xF000_1308, 0x0002_3814, 0x4A2E_2F16, 0x2428_2E80, 0x2228_2802,
                    0xF000_1308, 0x0002_3A14, 0x4A2E_2F16, 0x2428_2E80, 0x2228_2802, 0xF000_1308, 0x0002_3C14,
                    // the pixel's own texel, and the disc's two at 12 rows from it
                    0x2428_0480, // v_max_i32 v20, 0, v2
                    0x2228_2802, // v_min_i32 v20, s2, v20
                    0x4A2A_0680, // v_add_nc_u32 v21, 0, v3
                    0x242A_2A00, // v_max_i32 v21, s0, v21
                    0x222A_2A01, // v_min_i32 v21, s1, v21
                    0xF000_1308, 0x0002_1914, // image_load v[25:26], v[20:21], s[8:15] dmask:0x3
                    0x4A2A_06CC, // v_add_nc_u32 v21, -12, v3
                    0x242A_2A00, // v_max_i32 v21, s0, v21
                    0x222A_2A01, // v_min_i32 v21, s1, v21
                    0xF000_1308, 0x0002_3E14, // image_load v[62:63], v[20:21], s[8:15] dmask:0x3
                    0x4A2A_068C, // v_add_nc_u32 v21, 12, v3
                    0x242A_2A00, // v_max_i32 v21, s0, v21
                    0x222A_2A01, // v_min_i32 v21, s1, v21
                    0xF000_1308, 0x0002_4014, // image_load v[64:65], v[20:21], s[8:15] dmask:0x3
                    // the least and the greatest from the middle on, up to each of the 16, go to group
                    // memory
                    0x342E_0087, // v_lshlrev_b32 v23, 7, v0
                    0xD934_0000, 0x0000_1E17, // ds_write_b64 v23, v[30:31]
                    0x1E40_411E, // v_min_f32 v32, v30, v32
                    0x2042_431F, // v_max_f32 v33, v31, v33
                    0xD934_0008, 0x0000_2017, // ds_write_b64 v23, v[32:33] offset:8
                    // the same for the other fourteen
                    0x1E44_4520, 0x2046_4721, 0xD934_0010, 0x0000_2217, 0x1E48_4922, 0x204A_4B23, 0xD934_0018,
                    0x0000_2417, 0x1E4C_4D24, 0x204E_4F25, 0xD934_0020, 0x0000_2617, 0x1E50_5126, 0x2052_5327,
                    0xD934_0028, 0x0000_2817, 0x1E54_5528, 0x2056_5729, 0xD934_0030, 0x0000_2A17, 0x1E58_592A,
                    0x205A_5B2B, 0xD934_0038, 0x0000_2C17, 0x1E5C_5D2C, 0x205E_5F2D, 0xD934_0040, 0x0000_2E17,
                    0x1E60_612E, 0x2062_632F, 0xD934_0048, 0x0000_3017, 0x1E64_6530, 0x2066_6731, 0xD934_0050,
                    0x0000_3217, 0x1E68_6932, 0x206A_6B33, 0xD934_0058, 0x0000_3417, 0x1E6C_6D34, 0x206E_6F35,
                    0xD934_0060, 0x0000_3617, 0x1E70_7136, 0x2072_7337, 0xD934_0068, 0x0000_3817, 0x1E74_7538,
                    0x2076_7739, 0xD934_0070, 0x0000_3A17, 0x1E78_793A, 0x207A_7B3B, 0xD934_0078, 0x0000_3C17,
                    // (one console wave needs no barrier for it, two host waves do)
                    0xBF8A_0000, // s_barrier
                    // where the pixel's rows end to the left and to the right
                    0x362E_00B8, // v_and_b32 v23, 56, v0
                    0x342E_2E85, // v_lshlrev_b32 v23, 5, v23
                    0x362C_0087, // v_and_b32 v22, 7, v0
                    0x342C_2C83, // v_lshlrev_b32 v22, 3, v22
                    0x4C28_2D17, // v_sub_nc_u32 v20, v23, v22
                    0x4A28_28FF, 0x0000_0118, // v_add_nc_u32 v20, 280, v20
                    0x4A2A_2D17, // v_add_nc_u32 v21, v23, v22
                    // from the title's first numbers on: the two texels, then two reads for each of the
                    // disc's other 23 rows
                    0x7E0C_02FF, 0x7F7F_FFFF, // v_mov_b32 v6, 0x7f7fffff
                    0x7E0E_02FF, 0xFF7F_FFFF, // v_mov_b32 v7, 0xff7fffff
                    0xD551_0006, 0x0502_7D06, // v_min3_f32 v6, v6, v62, v64
                    0xD554_0007, 0x0506_7F07, // v_max3_f32 v7, v7, v63, v65
                    0xD9D8_0020, 0x1E00_0014, // ds_read_b64 v[30:31], v20 offset:32
                    0xD9D8_0180, 0x2000_0015, // ds_read_b64 v[32:33], v21 offset:384
                    0xD551_0006, 0x0482_3D06, // v_min3_f32 v6, v6, v30, v32
                    0xD554_0007, 0x0486_3F07, // v_max3_f32 v7, v7, v31, v33
                    // the same for the other 22
                    0xD9D8_0130, 0x1E00_0014, 0xD9D8_0290, 0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007,
                    0x0486_3F07, 0xD9D8_0238, 0x1E00_0014, 0xD9D8_0398, 0x2000_0015, 0xD551_0006, 0x0482_3D06,
                    0xD554_0007, 0x0486_3F07, 0xD9D8_0340, 0x1E00_0014, 0xD9D8_04A0, 0x2000_0015, 0xD551_0006,
                    0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_0448, 0x1E00_0014, 0xD9D8_05A8, 0x2000_0015,
                    0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_0550, 0x1E00_0014, 0xD9D8_06B0,
                    0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_0650, 0x1E00_0014,
                    0xD9D8_07B0, 0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_0758,
                    0x1E00_0014, 0xD9D8_08B8, 0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07,
                    0xD9D8_0858, 0x1E00_0014, 0xD9D8_09B8, 0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007,
                    0x0486_3F07, 0xD9D8_0958, 0x1E00_0014, 0xD9D8_0AB8, 0x2000_0015, 0xD551_0006, 0x0482_3D06,
                    0xD554_0007, 0x0486_3F07, 0xD9D8_0A58, 0x1E00_0014, 0xD9D8_0BB8, 0x2000_0015, 0xD551_0006,
                    0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_0B60, 0x1E00_0014, 0xD9D8_0CC0, 0x2000_0015,
                    0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_0C58, 0x1E00_0014, 0xD9D8_0DB8,
                    0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_0D58, 0x1E00_0014,
                    0xD9D8_0EB8, 0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_0E58,
                    0x1E00_0014, 0xD9D8_0FB8, 0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07,
                    0xD9D8_0F58, 0x1E00_0014, 0xD9D8_10B8, 0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007,
                    0x0486_3F07, 0xD9D8_1050, 0x1E00_0014, 0xD9D8_11B0, 0x2000_0015, 0xD551_0006, 0x0482_3D06,
                    0xD554_0007, 0x0486_3F07, 0xD9D8_1150, 0x1E00_0014, 0xD9D8_12B0, 0x2000_0015, 0xD551_0006,
                    0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_1248, 0x1E00_0014, 0xD9D8_13A8, 0x2000_0015,
                    0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_1340, 0x1E00_0014, 0xD9D8_14A0,
                    0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_1438, 0x1E00_0014,
                    0xD9D8_1598, 0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07, 0xD9D8_1530,
                    0x1E00_0014, 0xD9D8_1690, 0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007, 0x0486_3F07,
                    0xD9D8_1620, 0x1E00_0014, 0xD9D8_1780, 0x2000_0015, 0xD551_0006, 0x0482_3D06, 0xD554_0007,
                    0x0486_3F07,
                ]),
                // the pictures, as the title writes them
                Title(0x2640, 0x2648),
                Title(0x2714, 0x2b00),
            ],
        },
        // CS_GenerateRayBinOffsets, two builds: their own code
        Tuned {
            hash: 0x9d1d_228b_02e5_6a96,
            len: 2304,
            fnv: 0x7f00_466b_bd98_d31e,
            waves: Waves::Slots,
            own_lds: None,
            lds: None,
            code: &[],
        },
        Tuned {
            hash: 0x2809_db6c_31de_483d,
            len: 2240,
            fnv: 0xedbd_42bf_79d8_3ce8,
            waves: Waves::Slots,
            own_lds: None,
            lds: None,
            code: &[],
        },
        // ptfx_CS_lightAtlas_Sprite: its own code
        Tuned {
            hash: 0x2561_af95_77c4_7289,
            len: 28992,
            fnv: 0xfe53_99c1_b32a_7514,
            waves: Waves::Halves,
            own_lds: None,
            lds: None,
            code: &[],
        },
        // GpuParticleUpdateCS_UpdateParticles: its own code
        Tuned {
            hash: 0x6608_1415_3af4_3185,
            len: 57536,
            fnv: 0x7798_84f0_8298_1d0a,
            waves: Waves::Halves,
            own_lds: None,
            lds: None,
            code: &[],
        },
    ]
}
