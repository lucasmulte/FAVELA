// FAVELA: the table of the base this tree comes from held stretches of the title's own program
// code; none of it is kept here. A rule we need is written by us.
&[
    // meshlet_tessellation CS_CalcChunkOffsets (792af18f4ca4c474): the group counts of the mesh
    // draws of finely divided ground (the beach beside the water). It stores (x, 0, 0, 0): the
    // console's mesh dispatches are one-dimensional and read x alone. The host multiplies the
    // three, so on an NVIDIA card those draws ran nothing and the ground stayed black. Its two
    // zeros (v5 and v6, read by that store alone) are ones here.
    Code { len: 768, fnv: 0x89a2_528d_b866_59d0, from: 0x1c4, to: 0x1cc, words: &[0x7E0A_0281, 0x7E0C_0281], every_host: true },
]
