// The entry of `by_hash::LIGHT_ATLAS_GROUPS` (`LARP_LIGHT_ATLAS_GROUPS=1`, off unless set): data
// only, read by the code there; the program's cache key takes what applies to it (`rules_for`).
//
// ptfx_CS_GenerateLightAtlasArguments (dc20f390c4354fb4) lays the n groups of each kind of particle
// out as rows: y = ceil(n / 65536), x = ceil(n / y). It writes the dispatch (x, y, 1) and, for the
// programs that run it, the row x. So x reaches 65,536 where n is a multiple of 65,536 or up to
// y - 1 below one, one more than the 65,535 groups a side Direct3D 12 allows (undefined there).
// The four programs that dispatch numbers its groups by (2561af9577c47289, c06aa62112ffba4c,
// cabb87599722e59a, e8f6ae0597846841) take y * row + x with the row read back, and leave out what
// is past the particles' count, so shorter rows give them the same groups in the same order.
//
// The edit: the literal 2^-16 of the first division (`v_mul_legacy_f32` at 0xdc) is 2^-15. Rows
// are 32,768 groups at most (32,769 with the reciprocal rounded up).
//
// The requests of 65,536 groups were found in play by mirjomi (skuza-oss/vodka issue #2652), and
// hen1dev's PR #4626 there (GPL-3.0) splits the dispatch for one of the four in a replaced
// shader. Nothing of either is used here.
&[Code { len: 448, fnv: 0xb681_5d04_cf5d_d1d1, from: 0xe0, to: 0xe4, words: &[0x3800_0000], every_host: true }]
