// The entries of `by_hash::LIMITED_STORES`: data only, read by the code there (which says what
// an entry means); not part of the translator's identity (`crate::sources`): each
// program's cache key takes what applies to it (`crate::emit::rules_for`).
//
// Each of these stores writes a colour the program has just multiplied by the second dword of
// the view's exposure constants. Measured in daylight outdoors (the old base, 27/11): the
// picture's own light averages 4 in these units and peaks at 81, the sky the missed rays get
// averages 24 and peaks at 2,944. The limits are those of the picture the user chose (07/12).
&[
    // sr_tracing CS_RayMiss: the sky for each reflection ray that met nothing.
    (0x06bb_6e72_8c7c_99bf, 0x5948, 32.0),
    // sr_tracing CS_RayMiss_Volumetrics: the same for rays from fog and smoke.
    (0x47ab_71a3_1354_a7c6, 0x3a14, 32.0),
    // sr_tracing CS_DeferredFallbacksAlpha_SkyProbe: the sky reflected by glass where no ray
    // was traced. (Its second store, at 0x3dec, is the distance: not limited.)
    (0xb795_3a05_b189_dfc1, 0x3dd8, 32.0),
    // indirect_light_probes CS_ShadeAlpha: the light glass and smoke get from around them.
    (0xb80c_d30e_37e3_fa05, 0x09b0, 8.0),
]
