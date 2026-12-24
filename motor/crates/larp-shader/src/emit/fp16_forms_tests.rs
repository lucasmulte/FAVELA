//! The native 16-bit codegen (`LARP_NATIVE_FP16_PROGRAMS`, and its safe form
//! `LARP_NATIVE_FP16_SAFE`) against the exact path, operation by operation, bit for bit, on
//! the card.
//!
//! FAVELA, 16/12/2026 (`muse/relatorios/fp16-padrao-2026-12-16.md`). Same harness as
//! `float_forms_tests` (synthetic console programs from `buffer_tests`, translated and run on
//! the hardware adapter, one dispatch per case). Each 16-bit operation the title's programs
//! use (and the ones the safe form leaves to the exact path) is translated three ways: exact
//! (no native forms: f32 and narrowed by bits, what the base holds to be the console's
//! result), full native, and safe native. The cases are hard ones: every half for the
//! one-operand operations; pairs and triples of ±0, subnormals (least, largest), the least
//! normals, ±1, values about 0/1 (an alpha test's threshold), the largest, ±infinity and NaNs
//! (quiet, negative, signalling), plus seeded ones and multiply-adds made to round twice in
//! the exact path. The safe form must give the exact path's dword in every case; what the
//! full form gives differently is counted and printed, by kind (NaN payload only, or value).
//!
//! The card test is ignored: it needs the hardware adapter (seconds of it, no title).

#[cfg(windows)]
mod gpu {
    use super::super::HostShader;
    use super::super::buffer_tests::gpu::{build_valu_cs, device, run, vgpr, vop1};

    /// Which translation.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Mode {
        Exact,
        Full,
        Safe,
    }

    /// The program hash the tests' translations are entered under (none of the title's).
    const HASH: u64 = 0xF16F_16F1_6F16_F16F;
    static LIST: [u64; 1] = [HASH];

    fn built(mode: Mode, body: &[u32]) -> HostShader {
        let _hash = super::super::by_hash::enter_hash(HASH);
        let list: &'static [u64] = if mode == Mode::Exact { &[] } else { &LIST };
        let before = super::super::TEST_NATIVE_FP16_PROGRAMS.with(|c| c.replace(Some(list)));
        let shader = super::super::with_native_fp16_safe(mode == Mode::Safe, || build_valu_cs(body));
        super::super::TEST_NATIVE_FP16_PROGRAMS.with(|c| c.set(before));
        shader
    }

    /// Whether the container asks for native 16-bit operations (SFI0 flag 0x40000).
    fn native_low_precision(dxil: &[u8]) -> bool {
        dxil.windows(4).position(|w| w == b"SFI0").is_some_and(|at| {
            dxil.get(at + 8..at + 16)
                .map(|b| u64::from_le_bytes(b.try_into().unwrap()) & 0x40000 != 0)
                .unwrap_or(false)
        })
    }

    const V_MOV_B32: u16 = 0x01;
    /// `v_mov_b32 v0, 0` (the result register's other half known).
    const CLEAR_V0: u32 = vop1(V_MOV_B32, 0, 128);

    /// VOP2 `op vdst, src0, vsrc1`.
    const fn vop2(op: u32, vdst: u8, src0: u16, vsrc1: u8) -> u32 {
        op << 25 | (vdst as u32) << 17 | (vsrc1 as u32) << 9 | (src0 as u32 & 0x1FF)
    }

    /// VOP3 `op vdst, src0, src1, src2` with clamp and an output modifier.
    const fn vop3(op: u32, vdst: u8, src: [u16; 3], clamp: bool, omod: u32) -> [u32; 2] {
        [
            0x35 << 26 | op << 16 | (clamp as u32) << 15 | vdst as u32,
            (src[0] as u32 & 0x1FF) | (src[1] as u32 & 0x1FF) << 9 | (src[2] as u32 & 0x1FF) << 18 | omod << 27,
        ]
    }

    /// VOP3P `op vdst, src0, src1, src2`, op_sel 0 and op_sel_hi `hi` (bit per source).
    const fn vop3p(op: u32, vdst: u8, src: [u16; 3], hi: u32, clamp: bool) -> [u32; 2] {
        [
            0x198 << 23 | op << 16 | (clamp as u32) << 15 | (hi >> 2 & 1) << 14 | vdst as u32,
            (src[0] as u32 & 0x1FF) | (src[1] as u32 & 0x1FF) << 9 | (src[2] as u32 & 0x1FF) << 18 | (hi & 3) << 27,
        ]
    }

    /// VOPC `op vcc, src0, vsrc1`.
    const fn vopc(op: u32, src0: u16, vsrc1: u8) -> u32 {
        0x3E << 25 | op << 17 | (vsrc1 as u32) << 9 | (src0 as u32 & 0x1FF)
    }

    /// `s_round_mode`: f32 to nearest even, f16/f64 toward zero.
    const S_ROUND_MODE_F16_RTZ: u32 = 0xBF80_0000 | 0x24 << 16 | 3 << 2;

    /// Hard halves: zeros, subnormals, the least normals, about 0 and 1, the ends, infinities
    /// and NaNs.
    const HARD16: [u16; 30] = [
        0x0000, 0x8000, // ±0
        0x0001, 0x8001, // the least subnormal
        0x03FF, 0x83FF, // the largest subnormal
        0x0400, 0x8400, // the least normal
        0x1400, // 2^-10
        0x2E66, // ~0.1
        0x3800, 0xB800, // ±0.5
        0x3BFF, // just under 1
        0x3C00, 0xBC00, // ±1
        0x3C01, // just over 1
        0x3E00, // 1.5
        0x3D56, // 1.333984375 (its product with 1.5 lies on a midpoint)
        0x4000, 0xC200, // 2, -3
        0x5BF8, // 255
        0x7BFF, 0xFBFF, // the largest
        0x7C00, 0xFC00, // ±infinity
        0x7E00, 0xFE00, // NaN, -NaN
        0x7C01, // a signalling NaN
        0x7FFF, // NaN, payload all ones
        0x0155, // a subnormal
    ];

    /// A few, for triples.
    const FEW16: [u16; 14] = [
        0x0000, 0x8000, 0x0001, 0x03FF, 0x0400, 0x3800, 0x3C00, 0xBC00, 0x3D56, 0x3E00, 0x7BFF, 0x7C00, 0xFC00, 0x7E00,
    ];

    /// Hard f32 for the narrowing: the halves' ends in f32, midpoints between halves and one
    /// unit either side, the overflow threshold, subnormal halves' range, f32 subnormals, NaNs.
    fn hard32() -> Vec<u32> {
        let mut v = vec![
            0x0000_0000, 0x8000_0000, 0x3F80_0000, 0xBF80_0000, 0x7F80_0000, 0xFF80_0000, 0x7FC0_0000, 0xFFC0_0000,
            0x7F80_0001, 0x7FFF_FFFF, 0x0000_0001, 0x8000_0001, 0x007F_FFFF, 0x0080_0000, 0x7F7F_FFFF, 0xFF7F_FFFF,
            0x477F_E000, // 65504, the largest half
            0x477F_F000, // 65520, the overflow threshold (to infinity)
            0x477F_EFFF, // just under it
            0x3380_0000, // 2^-24, the least subnormal half
            0x3300_0000, // 2^-25 (a midpoint: to 0)
            0x3300_0001, // just over it (to the least subnormal)
            0x3880_0000, // 2^-14, the least normal half
            0x387F_C000, // the largest subnormal half
        ];
        // midpoints of halves (and one f32 unit either side), about 1, 1/3, 1000, in the subnormals
        for base in [0x3F80_0000u32, 0x3EAA_AAAB, 0x447A_0000, 0x3500_0000, 0x3880_2000, 0xC2C8_0000] {
            let mid = (base & !0x1FFF) | 0x1000;
            v.extend([mid, mid - 1, mid + 1, mid | 0x2000, (mid | 0x2000) - 1, (mid | 0x2000) + 1]);
        }
        v
    }

    fn rng(mut x: u64) -> impl FnMut() -> u32 {
        move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 16) as u32
        }
    }

    /// A seeded half: every class, but mostly finite values of every exponent.
    fn seeded16(r: u32) -> u16 {
        r as u16
    }

    fn all16() -> Vec<[u32; 4]> {
        (0..=0xFFFFu32).map(|h| [h | 0x5A5A_0000, 0, 0, 0]).collect()
    }

    fn pairs16() -> Vec<[u32; 4]> {
        let mut out: Vec<[u32; 4]> =
            HARD16.iter().flat_map(|&a| HARD16.iter().map(move |&b| [u32::from(a), u32::from(b), 0, 0])).collect();
        let mut next = rng(0x5EED_16);
        out.extend((0..8192).map(|_| [u32::from(seeded16(next())), u32::from(seeded16(next())), 0, 0]));
        out
    }

    fn triples16() -> Vec<[u32; 4]> {
        let mut out = Vec::new();
        for &a in &FEW16 {
            for &b in &FEW16 {
                for &c in &FEW16 {
                    out.push([u32::from(a), u32::from(b), u32::from(c), 0]);
                }
            }
        }
        // 1.5 * 1.333984375 = 2 + 2^-10, a midpoint of halves; with a small addend the exact
        // path's f32 sum lands on it and rounds to even (2), a fused one rounds up. Scaled too.
        for (a, b) in [(0x3E00u32, 0x3D56u32), (0x3D56, 0x3E00), (0x4200, 0x3D56), (0x3A00, 0x3D56), (0xBE00, 0x3D56)] {
            for c in [0x0001u32, 0x8001, 0x0002, 0x0010, 0x0080, 0x0100, 0x0003, 0x0000, 0x8000] {
                out.push([a, b, c, 0]);
            }
        }
        let mut next = rng(0xF3A_16);
        out.extend((0..16384).map(|_| {
            [u32::from(seeded16(next())), u32::from(seeded16(next())), u32::from(seeded16(next())), 0]
        }));
        // finite values about 1 with tiny addends (where double rounding lives)
        out.extend((0..8192).map(|_| {
            let a = 0x3C00 | (next() & 0x3FF);
            let b = 0x3C00 | (next() & 0x3FF);
            let c = next() & 0x83FF; // a subnormal (or zero), either sign
            [a, b, c, 0]
        }));
        out
    }

    /// Packed: both halves seeded or hard.
    fn packed(n: usize, k: usize) -> Vec<[u32; 4]> {
        let mut next = rng(0x9AC_16 + k as u64);
        let pick = |r: u32| if r & 3 == 0 { HARD16[(r >> 2) as usize % HARD16.len()] } else { seeded16(r >> 2) };
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let mut case = [0u32; 4];
            for slot in case.iter_mut().take(k) {
                *slot = u32::from(pick(next())) | u32::from(pick(next())) << 16;
            }
            out.push(case);
        }
        out
    }

    fn f32s() -> Vec<[u32; 4]> {
        let mut out: Vec<[u32; 4]> = hard32().into_iter().map(|x| [x, 0, 0, 0]).collect();
        let mut next = rng(0xC07_16);
        // f32 values in and about the halves' range (exponent 100..150), and any
        out.extend((0..16384).map(|i| {
            let r = next();
            let x = if i % 4 == 0 { r } else { (r & 0x807F_FFFF) | (100 + (r >> 8) % 50) << 23 };
            [x, 0, 0, 0]
        }));
        out
    }

    struct Program {
        name: &'static str,
        body: Vec<u32>,
        cases: Vec<[u32; 4]>,
        /// Whether the safe form must keep native forms in it (else it must leave it to the
        /// exact path wholly or partly).
        native_in_safe: bool,
    }

    fn programs() -> Vec<Program> {
        let v = vgpr;
        let mut ps = Vec::new();
        let with = |pre: &[u32], tail: &[u32]| {
            let mut b = vec![CLEAR_V0];
            b.extend_from_slice(pre);
            b.extend_from_slice(tail);
            b
        };
        // two operands (VOP2)
        for (name, op) in [
            ("v_add_f16", 0x32u32),
            ("v_sub_f16", 0x33),
            ("v_mul_f16", 0x35),
            ("v_max_f16", 0x39),
            ("v_min_f16", 0x3A),
        ] {
            ps.push(Program { name, body: with(&[], &[vop2(op, 0, v(1), 2)]), cases: pairs16(), native_in_safe: true });
        }
        // the same under MODE's round toward zero
        for (name, op) in [("rtz v_add_f16", 0x32u32), ("rtz v_mul_f16", 0x35), ("rtz v_sub_f16", 0x33)] {
            ps.push(Program {
                name,
                body: with(&[S_ROUND_MODE_F16_RTZ], &[vop2(op, 0, v(1), 2)]),
                cases: pairs16(),
                native_in_safe: false,
            });
        }
        // output modifiers and clamp (VOP3 of v_mul_f16 / v_add_f16)
        for (name, op, clamp, omod) in [
            ("v_mul_f16 clamp", 0x135u32, true, 0u32),
            ("v_add_f16 clamp", 0x132, true, 0),
            ("v_mul_f16 mul:2", 0x135, false, 1),
            ("v_mul_f16 mul:4", 0x135, false, 2),
            ("v_mul_f16 div:2", 0x135, false, 3),
            ("v_add_f16 div:2 clamp", 0x132, true, 3),
        ] {
            ps.push(Program {
                name,
                body: with(&[], &vop3(op, 0, [v(1), v(2), 0], clamp, omod)),
                cases: pairs16(),
                native_in_safe: omod == 0,
            });
        }
        // multiply-adds
        ps.push(Program {
            name: "v_fma_f16",
            body: with(&[], &vop3(0x34B, 0, [v(1), v(2), v(3)], false, 0)),
            cases: triples16(),
            native_in_safe: false,
        });
        ps.push(Program {
            name: "v_fmac_f16",
            body: with(&[vop1(V_MOV_B32, 0, v(3))], &[vop2(0x36, 0, v(1), 2)]),
            cases: triples16(),
            native_in_safe: false,
        });
        ps.push(Program {
            name: "rtz v_fma_f16",
            body: with(&[S_ROUND_MODE_F16_RTZ], &vop3(0x34B, 0, [v(1), v(2), v(3)], false, 0)),
            cases: triples16(),
            native_in_safe: false,
        });
        // packed
        for (name, op, k) in [("v_pk_add_f16", 0x0Fu32, 2usize), ("v_pk_mul_f16", 0x10, 2), ("v_pk_fma_f16", 0x0E, 3)] {
            ps.push(Program {
                name,
                body: with(&[], &vop3p(op, 0, [v(1), v(2), v(3)], 7, false)),
                cases: packed(12288, k),
                native_in_safe: op != 0x0E,
            });
        }
        ps.push(Program {
            name: "v_pk_mul_f16 clamp",
            body: with(&[], &vop3p(0x10, 0, [v(1), v(2), v(3)], 7, true)),
            cases: packed(8192, 2),
            native_in_safe: true,
        });
        // mixed precision: f16 sources, f32 multiply-add, an f16 or f32 result
        ps.push(Program {
            name: "v_fma_mixlo_f16",
            body: with(&[], &vop3p(0x21, 0, [v(1), v(2), v(3)], 7, false)),
            cases: triples16(),
            native_in_safe: true,
        });
        ps.push(Program {
            name: "v_fma_mixlo_f16 clamp",
            body: with(&[], &vop3p(0x21, 0, [v(1), v(2), v(3)], 7, true)),
            cases: triples16(),
            native_in_safe: true,
        });
        ps.push(Program {
            name: "v_fma_mix_f32",
            body: with(&[], &vop3p(0x20, 0, [v(1), v(2), v(3)], 7, false)),
            cases: triples16(),
            native_in_safe: true,
        });
        // one operand: every half
        for (name, op, native) in [
            ("v_rcp_f16", 0x54u16, false),
            ("v_sqrt_f16", 0x55, false),
            ("v_rsq_f16", 0x56, false),
            ("v_log_f16", 0x57, false),
            ("v_exp_f16", 0x58, false),
            ("v_floor_f16", 0x5B, true),
            ("v_ceil_f16", 0x5C, true),
            ("v_trunc_f16", 0x5D, true),
            ("v_rndne_f16", 0x5E, true),
            ("v_cvt_f32_f16", 0x0B, true),
        ] {
            ps.push(Program { name, body: with(&[], &[vop1(op, 0, v(1))]), cases: all16(), native_in_safe: native });
        }
        // the narrowing, to nearest even and under MODE's round toward zero
        ps.push(Program {
            name: "v_cvt_f16_f32",
            body: with(&[], &[vop1(0x0A, 0, v(1))]),
            cases: f32s(),
            native_in_safe: true,
        });
        ps.push(Program {
            name: "rtz v_cvt_f16_f32",
            body: with(&[S_ROUND_MODE_F16_RTZ], &[vop1(0x0A, 0, v(1))]),
            cases: f32s(),
            native_in_safe: false,
        });
        // NaNs into the narrowing: from f32 arithmetic (the host's canonical NaN, the exact path's
        // and `fptrunc`'s 0x7FFF alike: the safe form leaves `fptrunc` alone there) and from a
        // move, min/max, floor, fract (a NaN with a sign and payload of its own: the safe form
        // puts them back)
        let nan_pairs = || {
            let h = hard32();
            let mut out: Vec<[u32; 4]> = h.iter().flat_map(|&a| h.iter().map(move |&b| [a, b, 0, 0])).collect();
            out.truncate(4096);
            out
        };
        for (name, pre) in [
            ("v_add_f32 -> v_cvt_f16_f32", vec![vop2(0x03, 5, v(1), 2)]),
            ("v_sub_f32 -> v_cvt_f16_f32", vec![vop2(0x04, 5, v(1), 2)]),
            ("v_mul_f32 -> v_cvt_f16_f32", vec![vop2(0x08, 5, v(1), 2)]),
            ("v_fma_f32 -> v_cvt_f16_f32", vop3(0x14B, 5, [v(1), v(2), v(1)], false, 0).to_vec()),
            ("v_add_f32 clamp -> v_cvt_f16_f32", vop3(0x103, 5, [v(1), v(2), 0], true, 0).to_vec()),
            ("v_rcp_f32 -> v_cvt_f16_f32", vec![vop1(0x2A, 5, v(1))]),
            ("v_rsq_f32 -> v_cvt_f16_f32", vec![vop1(0x2E, 5, v(1))]),
            ("v_sqrt_f32 -> v_cvt_f16_f32", vec![vop1(0x33, 5, v(1))]),
            ("v_exp_f32 -> v_cvt_f16_f32", vec![vop1(0x25, 5, v(1))]),
            ("v_log_f32 -> v_cvt_f16_f32", vec![vop1(0x27, 5, v(1))]),
            ("v_mov_b32 -> v_cvt_f16_f32", vec![vop1(V_MOV_B32, 5, v(1))]),
            ("v_max_f32 -> v_cvt_f16_f32", vec![vop2(0x10, 5, v(1), 2)]),
            ("v_floor_f32 -> v_cvt_f16_f32", vec![vop1(0x24, 5, v(1))]),
            ("v_fract_f32 -> v_cvt_f16_f32", vec![vop1(0x20, 5, v(1))]),
            // FAVELA fa-gi (16/12): a clamp by a number before the narrowing (the GI programs'
            // `v_med3_f32(x, -65504, limit)`): never a NaN, so the safe form skips the repair
            // (`Module::never_nan_f32`); the result must still be the exact path's.
            ("v_max_f32 0.5 -> v_cvt_f16_f32", vec![vop2(0x10, 5, 255, 1), 0x3F00_0000]),
            ("v_min_f32 -65504 -> v_cvt_f16_f32", vec![vop2(0x0F, 5, 255, 1), 0xC77F_E000]),
            ("v_med3_f32 x,-65504,y -> v_cvt_f16_f32", {
                let mut b = vop3(0x157, 5, [v(1), 255, v(2)], false, 0).to_vec();
                b.push(0xC77F_E000);
                b
            }),
        ] {
            ps.push(Program {
                name,
                body: with(&pre[..], &[vop1(0x0A, 0, v(5))]),
                cases: nan_pairs(),
                native_in_safe: true,
            });
        }
        // compares (the result as 0 or 1)
        for (name, op) in [("v_cmp_lt_f16", 0xC9u32), ("v_cmp_eq_f16", 0xCA)] {
            ps.push(Program {
                name,
                body: with(&[vop1(V_MOV_B32, 5, 129)], &[vopc(op, v(1), 2), vop2(0x01, 0, 128, 5)]),
                cases: pairs16(),
                native_in_safe: true,
            });
        }
        ps
    }

    /// With `LARP_NATIVE_FP16_LISTED_FULL` a listed program is written as without the safe form,
    /// for every program of the card test; off, as the safe form writes it (no card needed: only
    /// what is emitted is compared).
    #[test]
    fn a_listed_program_keeps_the_full_form_when_asked() {
        super::super::lower::TEST_HOST_NATIVE_FP16.set(Some(true));
        let mut told_apart = 0;
        for p in programs() {
            let full = built(Mode::Full, &p.body);
            assert!(native_low_precision(&full.dxil), "{}: the full form asks for no 16-bit operations", p.name);
            super::super::TEST_NATIVE_FP16_LISTED_FULL.set(Some(false));
            let safe = built(Mode::Safe, &p.body);
            super::super::TEST_NATIVE_FP16_LISTED_FULL.set(Some(true));
            let listed = built(Mode::Safe, &p.body);
            super::super::TEST_NATIVE_FP16_LISTED_FULL.set(None);
            assert!(listed.dxil == full.dxil, "{}: a listed program must keep the full form", p.name);
            told_apart += usize::from(safe.dxil != full.dxil);
        }
        super::super::lower::TEST_HOST_NATIVE_FP16.set(None);
        assert!(told_apart > 0, "the two forms are the same code everywhere: the test says nothing");
    }

    /// The safe form writes no NaN repair after the narrowing of a value that is never a NaN
    /// (`Module::never_nan_f32`), or that is one only as the host's arithmetic makes it: its code
    /// there is the full form's. Where a NaN of another kind can come, the repair stays (no card
    /// needed: only what is emitted is compared).
    #[test]
    fn a_value_never_a_nan_is_narrowed_without_the_repair() {
        super::super::lower::TEST_HOST_NATIVE_FP16.set(Some(true));
        let all = programs();
        let alike = |name: &str| {
            let p = all.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no program {name}"));
            built(Mode::Safe, &p.body).dxil == built(Mode::Full, &p.body).dxil
        };
        for name in [
            "v_max_f32 0.5 -> v_cvt_f16_f32",
            "v_min_f32 -65504 -> v_cvt_f16_f32",
            "v_med3_f32 x,-65504,y -> v_cvt_f16_f32",
            "v_add_f32 -> v_cvt_f16_f32",
        ] {
            assert!(alike(name), "{name}: a repair of a NaN that cannot be");
        }
        for name in [
            "v_mov_b32 -> v_cvt_f16_f32",
            "v_max_f32 -> v_cvt_f16_f32",
            "v_floor_f32 -> v_cvt_f16_f32",
            "v_fract_f32 -> v_cvt_f16_f32",
        ] {
            assert!(!alike(name), "{name}: a NaN of its own is not repaired");
        }
        super::super::lower::TEST_HOST_NATIVE_FP16.set(None);
    }

    /// The programs of `LARP_NATIVE_FP16_PROGRAMS=gi` in the three forms, as on a host of 32-lane
    /// waves: their containers from the folder `LARP_TEST_SHADERS` (the title's, not in the
    /// repository; without it nothing is said). Says the instructions of each and whether the safe
    /// form is the full one, and validates them where `dxil.dll` is.
    #[test]
    fn the_gi_programs_in_the_three_forms() {
        let Some(dir) = std::env::var_os("LARP_TEST_SHADERS") else {
            eprintln!("the_gi_programs_in_the_three_forms: SKIPPED, nothing translated (LARP_TEST_SHADERS is not set)");
            return;
        };
        static GI: [u64; 2] = [0x0a5d_4f90_47b3_dce4, 0x17e7_3620_4a05_a105];
        assert!(super::super::NATIVE_FP16_GI.iter().all(|h| GI.contains(h)));
        super::super::lower::TEST_HOST_NATIVE_FP16.set(Some(true));
        // (the whole process's, and left so: the other tests of the folder ask for the same)
        super::super::set_host_max_wave(32);
        for hash in GI {
            let path = std::path::Path::new(&dir).join(format!("{hash:016x}.compute.cdxil"));
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let made = |mode: Mode| {
                let list: &'static [u64] = if mode == Mode::Exact { &[] } else { &GI };
                let before = super::super::TEST_NATIVE_FP16_PROGRAMS.with(|c| c.replace(Some(list)));
                let (shader, kept) = super::super::with_listing(|| {
                    super::super::with_native_fp16_safe(mode == Mode::Safe, || super::super::translate(&bytes))
                });
                super::super::TEST_NATIVE_FP16_PROGRAMS.with(|c| c.set(before));
                let shader = shader.unwrap_or_else(|e| panic!("{hash:016x} {mode:?}: {e:?}"));
                if let Ok(mut v) = super::super::validator::Validator::load(super::super::validator::Validator::default_path().as_deref()) {
                    v.validate(&mut shader.dxil.clone()).unwrap_or_else(|e| panic!("{hash:016x} {mode:?}: {e:?}"));
                }
                let count: usize = kept.expect("the module's listing").1.values().sum();
                (count, shader.dxil)
            };
            let (exact, full, safe) = (made(Mode::Exact), made(Mode::Full), made(Mode::Safe));
            eprintln!(
                "fp16 gi: {hash:016x}: {} instructions by bits, {} in the full form, {} in the safe one{}",
                exact.0,
                full.0,
                safe.0,
                if full.1 == safe.1 { ", the same code" } else { "" }
            );
            assert!(full.0 <= safe.0 && safe.0 < exact.0, "{hash:016x}");
        }
        super::super::lower::TEST_HOST_NATIVE_FP16.set(None);
    }

    fn is_nan(bits: u32, half: bool) -> bool {
        if half {
            (bits & 0x7C00) == 0x7C00 && bits & 0x3FF != 0
        } else {
            f32::from_bits(bits).is_nan()
        }
    }

    /// Native forms against the exact path for every operation and case: the safe form must
    /// give the exact path's dword everywhere (and keep native forms where they are exact by
    /// construction); what the full form changes is printed, by kind.
    #[test]
    #[ignore = "requires D3D12 with native 16-bit operations; no title"]
    fn native_fp16_forms_against_the_exact_path_on_the_card() {
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(false).expect("a hardware SM 6.6 device");
        {
            use windows::Win32::Graphics::Direct3D12::*;
            let mut o4 = D3D12_FEATURE_DATA_D3D12_OPTIONS4::default();
            // SAFETY: a plain feature query with a valid out pointer.
            let ok = unsafe {
                host.device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS4, (&raw mut o4).cast(), size_of_val(&o4) as u32)
            }
            .is_ok();
            assert!(ok && o4.Native16BitShaderOpsSupported.as_bool(), "the card has no native 16-bit operations");
        }
        let before = super::super::host_native_fp16();
        super::super::set_host_native_fp16(true);
        let mut wrong: Vec<String> = Vec::new();
        let mut table = String::from("programa | casos | completo ≠ exato (só NaN) | seguro ≠ exato (só NaN) | seguro nativo\n");
        let mut cases_in_all = 0usize;
        for p in programs() {
            let exact = built(Mode::Exact, &p.body);
            let full = built(Mode::Full, &p.body);
            let safe = built(Mode::Safe, &p.body);
            assert!(!native_low_precision(&exact.dxil), "{}: the exact path asks for 16-bit operations", p.name);
            assert!(native_low_precision(&full.dxil), "{}: the full form asks for no 16-bit operations", p.name);
            let safe_native = native_low_precision(&safe.dxil);
            let want = run(&host, &exact, &p.cases, None).unwrap_or_else(|e| panic!("{}: exact: {e}", p.name));
            let got_full = run(&host, &full, &p.cases, None).unwrap_or_else(|e| panic!("{}: full: {e}", p.name));
            let got_safe = run(&host, &safe, &p.cases, None).unwrap_or_else(|e| panic!("{}: safe: {e}", p.name));
            cases_in_all += p.cases.len();
            let half_out = p.name != "v_fma_mix_f32" && p.name != "v_cvt_f32_f16" && !p.name.starts_with("v_cmp");
            let count = |got: &[u32], label: &str, wrong: &mut Vec<String>, show: usize| {
                let (mut d, mut nan) = (0usize, 0usize);
                for ((case, &g), &w) in p.cases.iter().zip(got).zip(&want) {
                    if g != w {
                        d += 1;
                        if is_nan(g & 0xFFFF_FFFF, half_out) && is_nan(w, half_out) {
                            nan += 1;
                        }
                        if d <= show {
                            wrong.push(format!("{}: {label}, {case:08x?}: {g:#010x}, the exact path gives {w:#010x}", p.name));
                        }
                    }
                }
                (d, nan)
            };
            let mut shown = Vec::new();
            let (fd, fnan) = count(&got_full, "full", &mut shown, 4);
            for s in shown {
                eprintln!("fp16 forms: {s}");
            }
            let (sd, snan) = count(&got_safe, "safe", &mut wrong, 16);
            if p.native_in_safe && !safe_native {
                wrong.push(format!("{}: the safe form left an exact operation to the exact path", p.name));
            }
            table.push_str(&format!(
                "{} | {} | {} ({}) | {} ({}) | {}\n",
                p.name,
                p.cases.len(),
                fd,
                fnan,
                sd,
                snan,
                if safe_native { "sim" } else { "não" }
            ));
        }
        super::super::set_host_native_fp16(before);
        eprintln!("fp16 forms: {cases_in_all} cases per form\n{table}");
        if let Some(out) = std::env::var_os("LARP_FP16_FORMS_OUT") {
            let _ = std::fs::write(out, format!("{table}\n{}\n", wrong.join("\n")));
        }
        assert!(wrong.is_empty(), "{} different:\n{}", wrong.len(), wrong.join("\n"));
    }
}

#[test]
fn the_safe_switch_override_is_per_thread_and_restored() {
    let outside = super::native_fp16_safe();
    assert!(super::with_native_fp16_safe(true, super::native_fp16_safe));
    assert!(!super::with_native_fp16_safe(false, super::native_fp16_safe));
    assert!(super::with_native_fp16_safe(true, || super::with_native_fp16_safe(false, || !super::native_fp16_safe())
        && super::native_fp16_safe()));
    assert_eq!(super::native_fp16_safe(), outside);
}
