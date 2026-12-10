// The DefragHeap compute programs (`CS_DefragHeap_ComputeRelocations`), by hash, in lane pairs
// ([`super::Rule::LanePairs`]); read by `by_hash::rule_of` after `whole.rs`.
//
// A thread group of 128 (two console waves) that shares 16,896 bytes of group memory, with five
// `s_barrier`, all in the code every lane runs, no loop around any, and no scalar store. Its
// wave-wide values are the prefix sums `v_mbcnt_lo/hi` over masks held in scalars (0x24c,
// 0x4dc) and the wave's total by `v_readlane_b32 .., 63` (0x32c, 0x5bc): each console wave's
// own, which a host wave of 32 on its own (or two meeting at a barrier inside the loops the
// console waves leave at different times) would get wrong.
&[
    0x02384a60fda6f2d0, // vfx_triangleClip:CS_DefragHeap_ComputeRelocations
    0x22338086ea4c5364, // vfx_proj_decal_trail:CS_DefragHeap_ComputeRelocations (the same code)
]
