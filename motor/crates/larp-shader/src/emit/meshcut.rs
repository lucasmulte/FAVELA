//! The mesh programs whose meshlets can be drawn in pieces (`LARP_MESHLET_CUT`), and where each
//! finds what the host has to know for it.
//!
//! The title's mesh programs take a meshlet of up to 128 vertices and 128 triangles in a group of
//! 128 lanes. A host of 32-lane waves runs such a group as four waves, or folded, as one wave
//! that makes four rounds one after another (`Module::fold_mesh_wave32`). Their variant here
//! ([`super::translate_meshlet_cut`]) is a group of one wave with [`PIECE`] vertices and
//! triangles, and the host gives it the meshlets cut into pieces that size
//! ([`super::meshlets`]): the rounds become groups of their own, which the card runs side by
//! side, and a small meshlet takes no room for 128 of each. On an RTX 5090 Laptop, in a program
//! of ours shaped as the title's (`s28-malha32`, 23/12: 4,000 indirect draws of 13,303 meshlets,
//! four programs mixed), the mesh stage's time came to 0.30 to 0.35 of the folded form's.
//!
//! The table holds the programs read one by one in the translations of the 155 mesh programs that
//! took card time in the two captured scenes (22/12): a program is in it if its code uses a
//! meshlet's triangles and vertices as [`super::meshlets`] says and no lane asks another for
//! anything. (The twelve left out read their triangles in a way of their own, or read other
//! lanes'.) Nothing in the code tells the host which view the meshlets come through, so the table
//! says it: all have it in the table at root parameter 1, at one fixed entry.

/// The lanes, the vertices and the triangles of a group for pieces: a host wave's.
pub const PIECE: u32 = 32;

/// What the host has to know of a program to draw its meshlets in pieces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeshletCut {
    /// The root parameter of the table with the view of the meshlets, and the view's entry in it.
    pub table: u8,
    pub entry: u32,
    /// The root constant (its parameter, and the dword) whose top three bits say how many
    /// instances a group draws of its meshlet, as a power of two. Pieces are for groups that draw
    /// one: more share the group's vertices and triangles between them, and a piece has room for
    /// none of that. None for the programs that always draw one.
    pub instances: Option<(u8, u32)>,
}

impl MeshletCut {
    /// Whether a group draws one instance of its meshlet, with `constant` where
    /// [`Self::instances`] says.
    pub fn one_instance(constant: u32) -> bool {
        constant >> 29 == 0
    }
}

/// The table every program has its meshlets' view in.
const TABLE: u8 = 1;

/// The programs by the place of their meshlets' view ([`MeshletCut::entry`]) and of their
/// instances' constant ([`MeshletCut::instances`]), each list by hash.
const PLACES: &[(u32, Option<(u8, u32)>, &[u64])] = &[
    (0, None, &[
        0x7972_997d_15fd_9e69, 0xdb87_5f50_a166_bd91,
    ]),
    (1, None, &[
        0x1591_e054_b91e_2c30, 0x38ad_582f_523f_d7cf, 0x8563_c39d_693b_36d0, 0xf0c7_efd2_aceb_2aaa,
        0xf5e5_0eb2_108c_425b,
    ]),
    (1, Some((3, 0)), &[
        0xe8ac_ddeb_40f1_4cdf,
    ]),
    (2, None, &[
        0x0750_cb2d_975c_7563, 0x09dc_db58_6493_777a, 0x0ca5_184d_e1a4_47bf, 0x0d9d_1c59_733d_6340,
        0x3033_2cf8_7c4e_0eae, 0x37f3_63f0_a5dc_d806, 0x3839_9c46_0697_b9ae, 0x3c06_7b19_9b10_fea2,
        0x3d87_83a4_4ba8_d08e, 0x3fd4_17e7_d6f5_5114, 0x4332_a100_adad_3d40, 0x480d_53fc_4810_7a50,
        0x4c1c_0bc0_1e07_c903, 0x4f23_fd8d_9948_2703, 0x53a2_a19c_f91c_6088, 0x5595_c8db_0ad0_e694,
        0x5987_4b28_fd64_363d, 0x5cbc_ffe7_dfa1_8da4, 0x690b_1a0a_50bf_cbe1, 0x6b57_e37f_e499_c6e7,
        0x6baf_9e1f_9b16_8934, 0x7923_14ea_e4f7_da77, 0x7b9b_a95f_12d6_dc3b, 0x81de_d3fe_9323_3db5,
        0x8321_0228_2628_1144, 0x84f2_6a52_a0d1_6172, 0x857b_2e13_c9cc_107f, 0x8903_6e16_fa08_1505,
        0x8a1d_ba33_b00f_c298, 0x8fc7_2d8f_a74c_12f0, 0x9417_2d16_747e_d84e, 0x953b_edd8_dae9_8a6a,
        0x9d63_a413_75b8_2d3e, 0xadb3_ace5_98f9_5ee2, 0xaf6d_42b8_0481_c3a5, 0xb7a8_1f5b_96f4_ca93,
        0xc962_201c_ddbd_d7dd, 0xc9de_e8dc_4ad0_7dd4, 0xcf43_bdbf_c75c_9296, 0xdef5_ac33_afbb_2d73,
        0xe2bf_b468_0f41_ceec, 0xea2e_adde_5509_0b27, 0xef53_53ad_d296_9464, 0xf507_ff49_d4aa_dd4b,
    ]),
    (2, Some((3, 0)), &[
        0x656f_dcac_1e85_f2ea, 0x8ded_0d53_f8c5_1e1f, 0xd70d_71e1_01ff_8672, 0xf2d1_a68d_d857_8797,
    ]),
    (3, None, &[
        0x093c_6454_6c55_554e, 0x1205_b8f2_c7f6_b1ad, 0x1c45_1759_513e_fb4c, 0x235e_5686_9c1e_a883,
        0x2eae_3bf9_26b7_9044, 0x3595_cb5d_0495_7f19, 0x3c58_e939_3d9e_4736, 0x41b1_fbed_3ee9_b8ff,
        0x43c9_2378_a1d4_222d, 0x45b5_9cf5_905c_e5ea, 0x45c9_2276_3602_b723, 0x4a2d_be86_3545_f0a3,
        0x4adf_a13b_ea1c_556a, 0x4ee6_e34d_8e00_8c63, 0x80e6_426b_cce9_ceb7, 0x8678_d3f4_3fd2_b498,
        0x9735_6b4f_cf9f_bb3f, 0xa03d_ed4d_f6fa_7f8e, 0xa56a_5849_96af_b040, 0xb864_f695_1c78_6447,
        0xba8d_52f4_ea1a_1bac, 0xbb8e_58b3_ddd9_3bfd, 0xd27a_28b2_a81e_6227, 0xda22_b2ad_fd4f_76d3,
        0xe135_eaf3_9576_263a, 0xe6fa_69d4_e90a_75f8, 0xef54_0905_3e14_aa82, 0xfa74_6ce8_f67d_ac96,
    ]),
    (3, Some((3, 0)), &[
        0x899b_c578_934b_c5be, 0xf607_be37_ee4f_ba77,
    ]),
    (3, Some((4, 0)), &[
        0x45f0_8139_6c2c_59ba, 0x4ad4_d68d_43e8_f614, 0x8973_6274_90ff_e1a2, 0x9214_ed39_1b7f_8483,
        0xa6a6_702e_5c2a_8ba9, 0xc894_89af_d89e_e7f0, 0xdf4b_2c77_98c1_4c90,
    ]),
    (4, None, &[
        0x3cb9_c0c4_c2b7_4d03, 0x50b9_f962_f662_1bf3, 0x5bd9_5fde_c765_c0d6, 0x867e_5203_05f7_03b2,
        0x9b89_a04a_a543_7ac8, 0xa264_22c0_1dcf_5612, 0xb683_7618_1e9c_8b2f, 0xd6c4_91e1_d17d_60cb,
        0xe831_c973_bd33_5f0d, 0xf5e4_7a11_3186_781b, 0xf841_ad74_ec6e_7367,
    ]),
    (4, Some((3, 0)), &[
        0x43f1_eb1e_0283_1859,
    ]),
    (4, Some((4, 0)), &[
        0x3a08_7a87_f2a2_ad3c, 0x4174_6154_e104_5330, 0x7f7b_42a2_1c8e_68e3, 0x8f69_0b0f_5dbb_ce02,
        0x9b33_0a4c_15bc_3e97, 0x9bfc_2a16_c35c_b95b, 0xbad2_9c92_addf_a881, 0xff2a_fa5e_9a46_0ff0,
    ]),
    (5, None, &[
        0x0a2e_a81c_a59d_6510, 0x18bb_b989_c875_c8fb, 0x244c_a58c_1365_0317, 0x29f7_805f_fefc_2e63,
        0x3b40_8d7e_675f_ddc5, 0x5665_1bed_4bb4_bc8a, 0x674e_860f_9713_b8ce, 0x8883_8524_63c3_c70d,
        0x8c8f_0165_ddd5_199d, 0xa62a_bba7_a1c3_5478, 0xc7ed_e3ef_60c9_fa72, 0xd2bb_e106_855b_ffb0,
        0xdbbc_6ccc_5696_3935, 0xe4f1_80d7_0ad8_4a74, 0xf698_acc9_d4fa_6bba, 0xfd08_d25a_8c75_5b78,
    ]),
    (5, Some((4, 0)), &[
        0x6841_73d6_c107_fe4f, 0x9037_76ba_469c_8bac, 0x9e35_84ab_cc81_9e6c, 0xadc5_c689_b055_2cc2,
        0xc881_e543_ae1c_b529, 0xdb48_35a3_6444_9a45, 0xf580_4c93_b00e_a73e, 0xfb5e_4cf7_091f_9525,
    ]),
    (6, None, &[
        0xba98_65c7_1b8d_1947, 0xe59d_263e_a2af_2987,
    ]),
    (6, Some((4, 0)), &[
        0x736b_337d_48bc_0c57, 0x89a6_2261_7919_c92a, 0xc5ff_a556_ab92_6155, 0xfe66_0f2d_6d57_de76,
    ]),
];

/// What the host has to know of the program with `hash` (the first 8 bytes of its container's
/// BLAKE3, as it is logged) to draw its meshlets in pieces; none for a program that cannot.
pub fn meshlet_cut(hash: u64) -> Option<MeshletCut> {
    let &(entry, instances, _) = PLACES.iter().find(|p| p.2.binary_search(&hash).is_ok())?;
    Some(MeshletCut { table: TABLE, entry, instances })
}

/// The hashes of the programs of the table.
pub fn programs() -> impl Iterator<Item = u64> {
    PLACES.iter().flat_map(|p| p.2.iter().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_program_has_one_place() {
        let mut all: Vec<u64> = programs().collect();
        assert_eq!(all.len(), 143);
        for p in PLACES {
            assert!(p.2.is_sorted(), "entry {}: a search by halves needs them by hash", p.0);
        }
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 143, "a program in two places");
        assert!(all.iter().all(|&hash| meshlet_cut(hash).is_some_and(|c| c.table == 1 && c.entry < 8)));
    }

    #[test]
    fn the_places_are_the_programs_own() {
        // (as their translations read them: the view's list word, and the shift by the constant)
        let of = |hash| meshlet_cut(hash).map(|c| (c.entry, c.instances));
        assert_eq!(of(0xadc5_c689_b055_2cc2), Some((5, Some((4, 0)))));
        assert_eq!(of(0x29f7_805f_fefc_2e63), Some((5, None)));
        // (its lanes read each other's)
        assert_eq!(of(0x005f_e88e_c1bd_c0c7), None);
        assert_eq!(of(0), None);
        assert!(MeshletCut::one_instance(0x1fff_ffff) && !MeshletCut::one_instance(0x2000_0000));
    }
}
