//! The float forms of `LARP_NVIDIA_FLOAT` (`super::rdna::NVIDIA`: MAX_MIN, LEGACY, MED3 and
//! ZERO_SIGN, never FRACT nor FMAD) against the exact forms, bit for bit.
//!
//! FAVELA, 09/12/2026. The switch and the forms follow ReVIctory's `VICTORY_HOST_FLOAT`
//! (`victory-shader/src/emit/mod.rs`, `lower/operands.rs`; GPL-3.0-or-later, from
//! Lesloo/longroad 630bdb4 and HUAXIANs/VIctory-RTX 7ef45ba4); the tests are ours, on the
//! harness of `buffer_tests` (synthetic console programs, translated and run on the card).
//!
//! What is compared, per form and per case of hard inputs (±0, NaNs, ±infinity, denormals,
//! the ends of the range):
//! - the dword the program gives with the form written, against the one it gives with the
//!   exact form (`rdna_float() == 0`, what the base holds to be the console's result), on the
//!   hardware adapter: the same bits, or a NaN both ways;
//! - where the console's result has one reading on the CPU (maximum, minimum, the legacy
//!   product; no denormal in or out), both against that model.
//!
//! The card test is ignored: it needs the hardware adapter (seconds of it, no title).

use super::rdna;

/// The console's `v_max_f32` / `v_min_f32` (RDNA2): a NaN gives the other operand, and of two
/// zeros -0 orders below +0.
fn console_max_min(max: bool, a: u32, b: u32) -> u32 {
    let (fa, fb) = (f32::from_bits(a), f32::from_bits(b));
    if fa.is_nan() {
        return b;
    }
    if fb.is_nan() {
        return a;
    }
    if (a | b) & 0x7FFF_FFFF == 0 {
        return if max { a & b } else { a | b };
    }
    if (fa > fb) == max { a } else { b }
}

/// The console's `v_mul_legacy_f32`: 0 times anything is +0.
fn console_legacy_mul(a: u32, b: u32) -> u32 {
    let (fa, fb) = (f32::from_bits(a), f32::from_bits(b));
    if fa == 0.0 || fb == 0.0 { 0 } else { (fa * fb).to_bits() }
}

/// Whether `bits` is a denormal (the host may flush it: not modelled).
fn denormal(bits: u32) -> bool {
    bits & 0x7F80_0000 == 0 && bits & 0x007F_FFFF != 0
}

/// The same dword, or a NaN both ways (a NaN's payload is the host's).
fn same(a: u32, b: u32) -> bool {
    a == b || (f32::from_bits(a).is_nan() && f32::from_bits(b).is_nan())
}

#[test]
fn the_nvidia_set_has_no_fract_and_no_fmad_and_fits_the_cache_key() {
    assert_eq!(rdna::NVIDIA, rdna::MAX_MIN | rdna::LEGACY | rdna::MED3 | rdna::ZERO_SIGN);
    assert_eq!(rdna::NVIDIA & (rdna::FRACT | rdna::FMAD | rdna::TRIG | rdna::LEGACY_FAST), 0);
    // (`larp-gpu`'s `shader_cache.rs` keyed on `rdna_float() as u8`; since 13/12 on the
    // whole mask, and it still fits a byte.)
    assert!(rdna::MASK <= 0xFF);
    assert_eq!(rdna::NVIDIA & rdna::MASK, rdna::NVIDIA);
    // The AMD default is as before, without the new bit.
    assert_eq!(rdna::ALL, 31);
    assert_eq!(rdna::ALL & rdna::ZERO_SIGN, 0);
}

#[test]
fn the_nvidia_switch_is_off_unless_one() {
    let parse = super::parse_nvidia_float;
    assert!(!parse(None));
    assert!(!parse(Some("")));
    assert!(!parse(Some("0")));
    assert!(!parse(Some("2")));
    assert!(!parse(Some("on")));
    assert!(parse(Some("1")));
    assert!(parse(Some(" 1 ")));
}

#[test]
fn the_legacy_z_switch_is_off_unless_one_two_or_three() {
    let parse = super::parse_legacy_z;
    assert_eq!(parse(None), Some(0));
    assert_eq!(parse(Some("")), Some(0));
    assert_eq!(parse(Some("0")), Some(0));
    assert_eq!(parse(Some("1")), Some(1));
    assert_eq!(parse(Some(" 2 ")), Some(2));
    assert_eq!(parse(Some("3")), Some(3));
    assert_eq!(parse(Some("4")), None);
    assert_eq!(parse(Some("on")), None);
    assert!(crate::SWITCHES.contains(&"LARP_LEGACY_Z"));
}

/// With `LARP_LEGACY_Z` off the code is the code of before, for every legacy program of the
/// card test (no card needed: only what is emitted is compared).
#[cfg(windows)]
#[test]
fn legacy_z_off_writes_the_same_code() {
    use super::buffer_tests::gpu::build_valu_cs;
    for p in gpu::legacy_programs() {
        let before = build_valu_cs(&p.1);
        let off = super::with_legacy_z(0, || build_valu_cs(&p.1));
        assert_eq!(before.dxil, off.dxil, "{}", p.0);
    }
    // And the strict form is written for two factors converted from integers.
    let p = gpu::legacy_programs().into_iter().find(|p| p.0.contains("float(i1), float(i2)")).expect("the program");
    let strict = super::with_legacy_z(1, || build_valu_cs(&p.1));
    assert_ne!(build_valu_cs(&p.1).dxil, strict.dxil, "LARP_LEGACY_Z=1 must write another code there");
}

/// `LARP_ZERO_RULE_ONCE` (FAVELA, 22/12 and 23/12): off, the code is the code of before for every
/// legacy program of the card test. With the proofs alone (`p0`), a product with a constant factor
/// or of two factors converted from integers gets another code, and one of two factors nothing is
/// known of keeps the code of before to the byte, though the pass looked at it and had its zero
/// loaded; with the zero asked of the product too (`p0 depois`, what `LARP_LEGACY_AFTER` did and
/// the proofs) that one gets another, and no other does (no card needed: only what is emitted is
/// compared). Two factors held between constants are of those nothing is known of: the proofs do
/// not read the exact form of a `v_med3_f32`.
#[cfg(windows)]
#[test]
fn a_legacy_product_is_written_another_way_only_where_the_words_say() {
    use super::buffer_tests::gpu::build_valu_cs;
    use super::with_zero_rule_once;
    let (mut proven, mut asked) = (0, 0);
    for (name, body) in gpu::legacy_programs() {
        let made = |words: &str| with_zero_rule_once(words, || build_valu_cs(&body).dxil);
        let before = build_valu_cs(&body).dxil;
        assert_eq!(before, made("0"), "{name}");
        let (proofs, after) = (made("todos p0"), made("todos p0 depois"));
        match name {
            "v_mul_legacy_f32 v1, v2"
            | "v_mad_legacy_f32 v1, v2, v3"
            | "v_mul_legacy_f32 med3(v1, 0.5, 4.0), med3(v2, 0.5, 4.0)" => {
                assert_eq!(before, proofs, "{name}");
                assert_ne!(proofs, after, "{name}");
                asked += 1;
            }
            "v_mul_legacy_f32 255.0, v1"
            | "v_mul_legacy_f32 0.5, v1"
            | "v_mad_legacy_f32 4.0, v1, v2"
            | "v_mul_legacy_f32 float(i1), float(i2)" => {
                assert_ne!(before, proofs, "{name}");
                assert_eq!(proofs, after, "{name}");
                proven += 1;
            }
            // (Where the clean-up leaves no guard there is nothing to write.)
            _ => assert_eq!(proofs, after, "{name}"),
        }
    }
    assert_eq!((proven, asked), (4, 3), "the programs with a product proven the same, and with one that is not");
}

/// `LARP_LEGACY_KPOS` (FAVELA, 16/12, fa-luz-compute): off, or on for a list without the
/// program, the code is the code of before for every legacy program of the card test; on for
/// every program, only the programs with a positive constant factor get another code (no card
/// needed: only what is emitted is compared).
#[cfg(windows)]
#[test]
fn legacy_kpos_writes_another_code_only_for_a_positive_constant_factor() {
    use super::buffer_tests::gpu::build_valu_cs;
    use super::{LegacyKpos, with_legacy_kpos};
    let mut changed = 0;
    for (name, body) in gpu::legacy_programs() {
        let before = build_valu_cs(&body);
        let off = with_legacy_kpos(LegacyKpos::Off, || build_valu_cs(&body));
        assert_eq!(before.dxil, off.dxil, "{name}");
        let other = with_legacy_kpos(LegacyKpos::Programs(vec![0x2dc3_64df_5d32_78b8]), || build_valu_cs(&body));
        assert_eq!(before.dxil, other.dxil, "{name}: a program outside the list");
        let all = with_legacy_kpos(LegacyKpos::All, || build_valu_cs(&body));
        let positive = name.starts_with("v_mul_legacy_f32 255.0,")
            || name.starts_with("v_mul_legacy_f32 0.5,")
            || name.starts_with("v_mad_legacy_f32 4.0,");
        assert_eq!(before.dxil != all.dxil, positive, "{name}");
        changed += usize::from(positive);
    }
    assert_eq!(changed, 3, "the three programs with a positive constant factor");
}

#[test]
fn the_mask_by_host_and_switches() {
    let of = super::rdna_float_of;
    // (amd, wave32, LARP_RDNA_FLOAT, LARP_NVIDIA_FLOAT)
    // A host of 64-lane waves that is not AMD: none, whatever is asked.
    assert_eq!(of(false, false, None, true), 0);
    assert_eq!(of(false, false, Some(rdna::MASK), true), 0);
    // NVIDIA: none unless asked; the safe set with the switch; LARP_RDNA_FLOAT wins.
    assert_eq!(of(false, true, None, false), 0);
    assert_eq!(of(false, true, None, true), rdna::NVIDIA);
    assert_eq!(of(false, true, Some(0), true), 0);
    assert_eq!(of(false, true, Some(rdna::MAX_MIN), true), rdna::MAX_MIN);
    assert_eq!(of(false, true, Some(0xFFFF), false), rdna::MASK);
    // AMD: as before, the new switch changes nothing there.
    assert_eq!(of(true, false, None, false), rdna::ALL);
    assert_eq!(of(true, true, None, true), rdna::ALL);
    assert_eq!(of(true, true, Some(rdna::NVIDIA), false), rdna::NVIDIA);
}

#[test]
fn the_models_order_zeros_and_skip_nans() {
    let (pz, nz, one, nan) = (0u32, 0x8000_0000u32, 1.0f32.to_bits(), 0x7FC0_0000u32);
    assert_eq!(console_max_min(true, pz, nz), pz);
    assert_eq!(console_max_min(true, nz, nz), nz);
    assert_eq!(console_max_min(false, pz, nz), nz);
    assert_eq!(console_max_min(false, pz, pz), pz);
    assert_eq!(console_max_min(true, nan, one), one);
    assert_eq!(console_max_min(false, one, nan), one);
    assert_eq!(console_legacy_mul(nz, (-1.0f32).to_bits()), 0);
    assert_eq!(console_legacy_mul(pz, f32::INFINITY.to_bits()), 0);
    assert_eq!(console_legacy_mul(nan, pz), 0);
    assert_eq!(console_legacy_mul(one, (-2.0f32).to_bits()), (-2.0f32).to_bits());
}

#[cfg(windows)]
mod gpu {
    use super::super::HostShader;
    use super::super::buffer_tests::gpu::{adapter_name, build_valu_cs, device, run, vgpr, vop1};
    use super::super::{rdna, with_rdna_float};
    use super::{console_legacy_mul, console_max_min, denormal, same};

    /// VOP2 `op vdst, src0, vsrc1`.
    const fn vop2(op: u32, vdst: u8, src0: u16, vsrc1: u8) -> u32 {
        op << 25 | (vdst as u32) << 17 | (vsrc1 as u32) << 9 | (src0 as u32 & 0x1FF)
    }

    /// VOP3 `op vdst, src0, src1, src2`.
    const fn vop3(op: u32, vdst: u8, src: [u16; 3]) -> [u32; 2] {
        [
            0x35 << 26 | op << 16 | vdst as u32,
            (src[0] as u32 & 0x1FF) | (src[1] as u32 & 0x1FF) << 9 | (src[2] as u32 & 0x1FF) << 18,
        ]
    }

    const V_CVT_F32_I32: u16 = 0x05;
    const V_RCP: u16 = 0x2A;
    const V_ADD: u32 = 0x03;
    const V_MUL_LEGACY: u32 = 0x07;
    const V_MIN: u32 = 0x0F;
    const V_MAX: u32 = 0x10;
    /// (The compare as VOP3: a lane mask in an SGPR.)
    const V_CMP_CLASS: u32 = 0x088;
    const V_CNDMASK: u32 = 0x101;
    const V_MAD_LEGACY: u32 = 0x140;
    const V_MED3: u32 = 0x157;
    /// Inline constants: +0.0 (the integer 0), 0.5, 1.0, -1.0, 4.0; 255 a literal dword.
    const K_ZERO: u16 = 128;
    const K_HALF: u16 = 240;
    const K_ONE: u16 = 242;
    const K_MINUS_ONE: u16 = 243;
    const K_FOUR: u16 = 246;
    const LITERAL: u16 = 255;

    /// The hard values: zeros, ones, the ends, infinities, NaNs (quiet, negative,
    /// signalling), denormals and the least normals.
    const HARD: [u32; 22] = [
        0x0000_0000, // +0
        0x8000_0000, // -0
        0x3F80_0000, // 1
        0xBF80_0000, // -1
        0x3F00_0000, // 0.5
        0xC040_0000, // -3
        0x437F_0000, // 255
        0x7F7F_FFFF, // the largest
        0xFF7F_FFFF,
        0x7F80_0000, // +inf
        0xFF80_0000, // -inf
        0x7FC0_0000, // NaN
        0xFFC0_0000, // -NaN
        0x7F80_0001, // a signalling NaN
        0x0000_0001, // the least denormal
        0x8000_0001,
        0x007F_FFFF, // the largest denormal
        0x0080_0000, // the least normal
        0x8080_0000,
        0x0DA2_4260, // about 1e-30
        0x8DA2_4260,
        0x3F7F_FFFF, // just under 1
    ];

    /// A few of them, for the programs of three values.
    const FEW: [u32; 10] = [
        0x0000_0000,
        0x8000_0000,
        0x3F80_0000,
        0xC040_0000,
        0x7F80_0000,
        0xFF80_0000,
        0x7FC0_0000,
        0x0000_0001,
        0x0080_0000,
        0x3F00_0000,
    ];

    /// Integers, for the factors converted from them (finite by construction).
    const INTS: [u32; 8] = [0, 1, 0xFFFF_FFFF, 5, 0xFFFF_FFF9, 0x7FFF_FFFF, 0x8000_0000, 255];

    fn pairs(of: &[u32]) -> Vec<[u32; 4]> {
        of.iter().flat_map(|&a| of.iter().map(move |&b| [a, b, 0, 0])).collect()
    }

    fn triples(of: &[u32]) -> Vec<[u32; 4]> {
        let mut out = Vec::new();
        for &a in of {
            for &b in of {
                for &c in of {
                    out.push([a, b, c, 0]);
                }
            }
        }
        out
    }

    fn singles(of: &[u32]) -> Vec<[u32; 4]> {
        of.iter().map(|&a| [a, 0, 0, 0]).collect()
    }

    /// A program of the tests: its name, its body (inputs in `v1..v3`, the result in `v0`),
    /// its cases, the bits of the forms that must change what is emitted for it (0: none
    /// has to), and the console's result where the CPU has one reading of it.
    struct Program {
        name: &'static str,
        body: Vec<u32>,
        cases: Vec<[u32; 4]>,
        changes_with: u32,
        model: Option<fn([u32; 4]) -> u32>,
    }

    fn programs() -> Vec<Program> {
        let v = vgpr;
        let both_converted = |tail: Vec<u32>| {
            let mut body = vec![vop1(V_CVT_F32_I32, 5, v(1)), vop1(V_CVT_F32_I32, 6, v(2))];
            body.extend(tail);
            body
        };
        vec![
            Program {
                name: "v_max_f32 v1, v2",
                body: vec![vop2(V_MAX, 0, v(1), 2)],
                cases: pairs(&HARD),
                changes_with: rdna::MAX_MIN,
                model: Some(|[a, b, ..]| console_max_min(true, a, b)),
            },
            Program {
                name: "v_min_f32 v1, v2",
                body: vec![vop2(V_MIN, 0, v(1), 2)],
                cases: pairs(&HARD),
                changes_with: rdna::MAX_MIN,
                model: Some(|[a, b, ..]| console_max_min(false, a, b)),
            },
            Program {
                name: "v_max_f32 v1, 0.0",
                body: vec![vop2(V_MAX, 0, K_ZERO, 1)],
                cases: singles(&HARD),
                changes_with: rdna::MAX_MIN,
                model: Some(|[a, ..]| console_max_min(true, 0, a)),
            },
            Program {
                name: "v_min_f32 v1, 1.0",
                body: vec![vop2(V_MIN, 0, K_ONE, 1)],
                // (The exact form has no fix-up beside a constant that is no zero: the same code.)
                cases: singles(&HARD),
                changes_with: 0,
                model: Some(|[a, ..]| console_max_min(false, 1.0f32.to_bits(), a)),
            },
            Program {
                name: "v_mul_legacy_f32 v1, v2",
                body: vec![vop2(V_MUL_LEGACY, 0, v(1), 2)],
                cases: pairs(&HARD),
                changes_with: 0,
                model: Some(|[a, b, ..]| console_legacy_mul(a, b)),
            },
            Program {
                name: "v_mul_legacy_f32 255.0, v1",
                body: vec![vop2(V_MUL_LEGACY, 0, LITERAL, 1), 255.0f32.to_bits()],
                // (One comparison with the forms, which is what the exact form's two fold to
                // with a constant factor: the same code.)
                cases: singles(&HARD),
                changes_with: 0,
                model: Some(|[a, ..]| console_legacy_mul(255.0f32.to_bits(), a)),
            },
            Program {
                // (FAVELA 16/12, `LARP_LEGACY_KPOS`: an inline positive constant.)
                name: "v_mul_legacy_f32 0.5, v1",
                body: vec![vop2(V_MUL_LEGACY, 0, K_HALF, 1)],
                cases: singles(&HARD),
                changes_with: 0,
                model: Some(|[a, ..]| console_legacy_mul(0.5f32.to_bits(), a)),
            },
            Program {
                // (FAVELA 16/12, `LARP_LEGACY_KPOS`: the multiply-add of a positive constant.)
                name: "v_mad_legacy_f32 4.0, v1, v2",
                body: vop3(V_MAD_LEGACY, 0, [K_FOUR, vgpr(1), vgpr(2)]).to_vec(),
                cases: pairs(&HARD),
                changes_with: 0,
                model: None,
            },
            Program {
                name: "v_mul_legacy_f32 -1.0, v1",
                body: vec![vop2(V_MUL_LEGACY, 0, K_MINUS_ONE, 1)],
                cases: singles(&HARD),
                changes_with: 0,
                model: Some(|[a, ..]| console_legacy_mul((-1.0f32).to_bits(), a)),
            },
            Program {
                name: "v_mul_legacy_f32 v1, v1",
                body: vec![vop2(V_MUL_LEGACY, 0, v(1), 1)],
                cases: singles(&HARD),
                changes_with: 0,
                model: Some(|[a, ..]| console_legacy_mul(a, a)),
            },
            Program {
                name: "v_mul_legacy_f32 float(i1), float(i2)",
                body: both_converted(vec![vop2(V_MUL_LEGACY, 0, v(5), 6)]),
                cases: pairs(&INTS),
                changes_with: 0,
                model: Some(|[a, b, ..]| console_legacy_mul((a as i32 as f32).to_bits(), (b as i32 as f32).to_bits())),
            },
            Program {
                name: "v_mul_legacy_f32 -1.0, float(i1)",
                body: both_converted(vec![vop2(V_MUL_LEGACY, 0, K_MINUS_ONE, 5)]),
                cases: singles(&INTS),
                changes_with: 0,
                model: Some(|[a, ..]| console_legacy_mul((-1.0f32).to_bits(), (a as i32 as f32).to_bits())),
            },
            Program {
                name: "v_mad_legacy_f32 v1, v2, v3",
                body: vop3(V_MAD_LEGACY, 0, [v(1), v(2), v(3)]).to_vec(),
                cases: triples(&FEW),
                changes_with: 0,
                model: None,
            },
            Program {
                name: "v_mad_legacy_f32 -1.0, v1, v2",
                body: vop3(V_MAD_LEGACY, 0, [K_MINUS_ONE, v(1), v(2)]).to_vec(),
                cases: pairs(&HARD),
                changes_with: 0,
                model: None,
            },
            Program {
                // Two factors that cannot be 0 (each held between 0.5 and 4.0): the plain
                // product with LEGACY, with ZERO_SIGN too.
                name: "v_mul_legacy_f32 med3(v1, 0.5, 4.0), med3(v2, 0.5, 4.0)",
                body: {
                    let mut body = vop3(V_MED3, 5, [v(1), K_HALF, K_FOUR]).to_vec();
                    body.extend(vop3(V_MED3, 6, [v(2), K_HALF, K_FOUR]));
                    body.push(vop2(V_MUL_LEGACY, 0, v(5), 6));
                    body
                },
                cases: pairs(&HARD),
                changes_with: 0,
                model: None,
            },
            Program {
                name: "v_med3_f32 v1, v2, v3",
                body: vop3(V_MED3, 0, [v(1), v(2), v(3)]).to_vec(),
                cases: triples(&FEW),
                changes_with: 0,
                model: None,
            },
            Program {
                name: "v_med3_f32 v1, 0.0, 1.0",
                body: vop3(V_MED3, 0, [v(1), K_ZERO, K_ONE]).to_vec(),
                cases: singles(&HARD),
                changes_with: rdna::MED3,
                model: None,
            },
            Program {
                name: "v_med3_f32 1.0, v1, -1.0",
                body: vop3(V_MED3, 0, [K_ONE, v(1), K_MINUS_ONE]).to_vec(),
                cases: singles(&HARD),
                changes_with: rdna::MED3,
                model: None,
            },
            Program {
                name: "v_med3_f32 4.0, 0.5, v1",
                body: vop3(V_MED3, 0, [K_FOUR, K_HALF, v(1)]).to_vec(),
                cases: singles(&HARD),
                changes_with: rdna::MED3,
                model: None,
            },
            Program {
                name: "v_med3_f32 v1, -0.0, 1.0",
                body: {
                    let mut body = vop3(V_MED3, 0, [v(1), LITERAL, K_ONE]).to_vec();
                    body.push(0x8000_0000);
                    body
                },
                cases: singles(&HARD),
                changes_with: rdna::MED3,
                model: None,
            },
        ]
    }

    fn built(mask: u32, body: &[u32]) -> HostShader {
        with_rdna_float(mask, || build_valu_cs(body))
    }

    /// The legacy programs of [`programs`]: name and body (for the code-only test above).
    pub(super) fn legacy_programs() -> Vec<(&'static str, Vec<u32>)> {
        programs().into_iter().filter(|p| p.name.contains("legacy")).map(|p| (p.name, p.body)).collect()
    }

    /// Programs of several legacy products (name, body, cases), enough to be asked about together:
    /// a chain and its sum, the same with a maximum that hides a NaN, and some of a reciprocal,
    /// which is an infinity for a 0.
    fn several_legacy_products() -> Vec<(&'static str, Vec<u32>, Vec<[u32; 4]>)> {
        let v = vgpr;
        let mul = |vdst: u8, src0: u16, vsrc1: u8| vop2(V_MUL_LEGACY, vdst, src0, vsrc1);
        let add = |vdst: u8, src0: u16, vsrc1: u8| vop2(V_ADD, vdst, src0, vsrc1);
        let chain = vec![
            mul(5, v(1), 2),
            mul(6, v(5), 3),
            mul(7, v(6), 2),
            add(5, v(5), 7),
            mul(6, v(6), 1),
            mul(7, v(7), 3),
            add(5, v(5), 6),
            mul(6, v(6), 7),
            mul(7, v(7), 6),
            add(5, v(5), 6),
            mul(7, v(7), 6),
        ];
        let quotients = vec![
            vop1(V_RCP, 6, v(3)),
            mul(5, v(1), 6),
            mul(7, v(2), 6),
            mul(5, v(5), 2),
            mul(7, v(7), 5),
            add(5, v(5), 7),
            mul(7, v(7), 1),
            mul(5, v(5), 6),
            add(5, v(5), 7),
            mul(7, v(7), 6),
            mul(5, v(5), 3),
        ];
        vec![
            ("a chain of legacy products", [chain.clone(), vec![add(0, v(5), 7)]].concat(), triples(&FEW)),
            (
                "a chain of legacy products, not under -1",
                [chain, vec![add(5, v(5), 7), vop2(V_MAX, 0, K_MINUS_ONE, 5)]].concat(),
                triples(&FEW),
            ),
            ("legacy products of a reciprocal", [quotients, vec![add(0, v(5), 7)]].concat(), triples(&FEW)),
        ]
    }

    /// `LARP_ZERO_RULE_ONCE` (FAVELA, 22/12 and 23/12) on the card: every legacy program and those
    /// of several products, for every case (zeros of both signs, infinities, NaNs and denormals
    /// included), give with the products written plainly, and asked about where nothing is proven,
    /// what they give with the rule at each. A NaN both ways counts as the same; so does a denormal
    /// that one of the two keeps and the other takes for 0 (the host may do either), and, but for
    /// where every plain product is a multiply-add, the sign of a zero: that of a product too small
    /// for the card's floats is the one thing the pass may change. Those are counted.
    #[test]
    #[ignore = "requires D3D12; no title"]
    fn legacy_products_asked_about_together_give_the_rules_bits() {
        use super::super::with_zero_rule_once;
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(false).expect("a hardware SM 6.6 device");
        let small = |x: u32| x & 0x7F80_0000 == 0;
        let mut wrong: Vec<String> = Vec::new();
        let (mut written, mut cases_in_all, mut kept, mut signs) = (0usize, 0usize, 0usize, 0usize);
        let single = programs().into_iter().filter(|p| p.name.contains("legacy")).map(|p| (p.name, p.body, p.cases));
        let several = several_legacy_products();
        let names: Vec<&str> = several.iter().map(|p| p.0).collect();
        for (name, body, cases) in single.chain(several) {
            let exact = with_zero_rule_once("0", || built(0, &body));
            let want = run(&host, &exact, &cases, None).unwrap_or_else(|e| panic!("{name}: the rule at each: {e}"));
            for words in ["todos p0", "todos", "todos cauto", "todos mad"] {
                let made = with_zero_rule_once(words, || built(0, &body));
                if made.dxil == exact.dxil {
                    assert!(words != "todos" || !names.contains(&name), "{name}: `{words}` writes the code of before");
                    continue;
                }
                written += 1;
                let got = run(&host, &made, &cases, None).unwrap_or_else(|e| panic!("{name}: `{words}`: {e}"));
                cases_in_all += cases.len();
                for ((case, &got), &want) in cases.iter().zip(&got).zip(&want) {
                    if same(got, want) {
                        continue;
                    }
                    if small(got) && small(want) && (denormal(got) || denormal(want)) {
                        kept += 1;
                        continue;
                    }
                    if words != "todos mad" && got | want == 0x8000_0000 {
                        signs += 1;
                        continue;
                    }
                    wrong.push(format!("{name}: `{words}`, {case:08x?}: {got:#010x}, the rule gives {want:#010x}"));
                }
            }
        }
        eprintln!(
            "legacy products asked about together: {written} codes written, {cases_in_all} cases, {kept} denormals \
             kept by one of the two, {signs} zeros of the other sign, {} different",
            wrong.len()
        );
        assert!(written > 0, "no other code written: the test says nothing");
        assert!(wrong.is_empty(), "{} different:\n{}", wrong.len(), wrong.join("\n"));
    }

    /// `LARP_SHADER_OPT` 16384 (FAVELA, 22/12, s28-idiomas) on the card: each class test that one
    /// comparison answers gives, for every hard value, what the test of the float's bits gives.
    #[test]
    #[ignore = "requires D3D12; no title"]
    fn class_tests_as_one_comparison_give_the_answers_of_the_bits() {
        use super::super::bitcode::opt::{CLASS, DEFAULT};
        use super::super::with_shader_opt;
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(false).expect("a hardware SM 6.6 device");
        let cases = singles(&HARD);
        for mask in [0x003u32, 0x3FC, 0x204, 0x1FB, 0x1F8, 0x207] {
            // v_cmp_class_f32 s12, v1, mask; v_cndmask_b32 v0, 0, 1.0, s12
            let mut body = vop3(V_CMP_CLASS, 12, [vgpr(1), LITERAL, 0]).to_vec();
            body.push(mask);
            body.extend(vop3(V_CNDMASK, 0, [K_ZERO, K_ONE, 12]));
            let bits = with_shader_opt(DEFAULT, || build_valu_cs(&body));
            let one = with_shader_opt(DEFAULT | CLASS, || build_valu_cs(&body));
            assert_ne!(one.dxil, bits.dxil, "classes {mask:#x}: not written as one comparison");
            let want = run(&host, &bits, &cases, None).unwrap_or_else(|e| panic!("classes {mask:#x}: the bits: {e}"));
            let got = run(&host, &one, &cases, None).unwrap_or_else(|e| panic!("classes {mask:#x}: {e}"));
            assert_eq!(got, want, "classes {mask:#x} of {cases:08x?}");
            assert!(want.contains(&0) && want.contains(&1.0f32.to_bits()), "classes {mask:#x}: one answer for all");
        }
    }

    /// `LARP_LEGACY_Z` (FAVELA, 13/12): for every legacy program and every case whose inputs
    /// are all finite, the form gives on the card the dword the exact form gives. The only
    /// difference allowed is the sign of a zero product of two non-zero factors (an underflow:
    /// the exact form keeps the product's -0, the form adds +0.0), and only where the driver
    /// did not fuse the two; those are counted. The strict form (`1`) must change the code of
    /// at least the program of two converted integers (else the test says nothing), and must
    /// prove the driver keeps `x + 0.0` (a -0 product of a zero factor comes out +0).
    #[test]
    #[ignore = "requires D3D12; no title"]
    fn legacy_z_forms_give_the_exact_forms_bits_on_finite_factors() {
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(false).expect("a hardware SM 6.6 device");
        let finite = |x: u32| f32::from_bits(x).is_finite();
        let mut wrong: Vec<String> = Vec::new();
        let (mut underflows, mut written, mut strict_written) = (0usize, 0usize, 0usize);
        for p in programs().into_iter().filter(|p| p.name.contains("legacy")) {
            let exact = built(0, &p.body);
            let want = run(&host, &exact, &p.cases, None).unwrap_or_else(|e| panic!("{}: exact: {e}", p.name));
            // (Inputs converted from integers are finite and never denormal, whatever their bits.)
            let converted = p.name.contains("float(i");
            for z in 1..=3u8 {
                let form = super::super::with_legacy_z(z, || built(0, &p.body));
                if form.dxil == exact.dxil {
                    continue;
                }
                written += 1;
                if z == 1 {
                    strict_written += 1;
                }
                eprintln!("legacy z: LARP_LEGACY_Z={z} writes another code for `{}`", p.name);
                let got = run(&host, &form, &p.cases, None).unwrap_or_else(|e| panic!("{}: z {z}: {e}", p.name));
                for ((case, &got), &want) in p.cases.iter().zip(&got).zip(&want) {
                    if !(converted || case.iter().all(|&x| finite(x))) || same(got, want) {
                        continue;
                    }
                    // (A zero of the other sign from two non-zero factors: the product's
                    // underflow; counted, not a failure.)
                    let zero_sign = got ^ want == 0x8000_0000 && want & 0x7FFF_FFFF == 0;
                    if zero_sign && case[0] & 0x7FFF_FFFF != 0 && case[1] & 0x7FFF_FFFF != 0 {
                        underflows += 1;
                        continue;
                    }
                    wrong.push(format!("{}: LARP_LEGACY_Z={z}, {case:08x?}: {got:#010x}, the exact form gives {want:#010x}", p.name));
                }
                // The console's +0 for a zero factor, on the card (the driver kept `+ 0.0`).
                if let Some(model) = p.model {
                    for (case, &got) in p.cases.iter().zip(&got) {
                        let zero_factor = case[..2].iter().any(|&x| x & 0x7FFF_FFFF == 0);
                        if (converted || case.iter().all(|&x| finite(x) && !denormal(x))) && zero_factor && !same(got, model(*case)) {
                            wrong.push(format!("{}: LARP_LEGACY_Z={z}, {case:08x?}: {got:#010x}, the console gives {:#010x}", p.name, model(*case)));
                        }
                    }
                }
            }
        }
        eprintln!("legacy z: {written} codes written, {underflows} underflow zeros of the other sign, {} different", wrong.len());
        assert!(strict_written > 0, "LARP_LEGACY_Z=1 wrote no other code: the test says nothing");
        assert!(wrong.is_empty(), "{} different:\n{}", wrong.len(), wrong.join("\n"));
    }

    /// `LARP_ZERO_RULE_ONCE=todos,p0,depois` (FAVELA, 22/12, s28-solto: what `LARP_LEGACY_AFTER`
    /// was) on the card, for every legacy program whose code it changes and every case (zeros of
    /// both signs, infinities, NaNs and denormals included): the form gives the dword the exact form
    /// gives, but for the two differences it is allowed (`super::super::ZeroRule`): a NaN among the
    /// two factors with no zero factor (the console carries it on, the form gives +0 for the
    /// product), and a zero of the other sign (an underflow of two non-zero factors). Above all the
    /// driver must keep the test: 0 times an infinity comes out +0, as with the exact form, and not
    /// the NaN of the plain product. It is NVIDIA's driver that is asked (the form is not written for
    /// an AMD host, whose driver is known to run the comparison as unordered): on another card the
    /// test stops and says which, as the guard's bench does (`guarda_bench`).
    #[test]
    #[ignore = "requires D3D12; no title"]
    fn the_zero_asked_of_the_product_gives_the_exact_forms_bits_but_for_a_nan_carried_on_and_an_underflowed_zero() {
        use super::super::with_zero_rule_once;
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(false).expect("a hardware SM 6.6 device");
        // (The system's default adapter: on a laptop it can be the processor's.)
        let card = adapter_name(&host);
        eprintln!("legacy after: the card is {card}");
        assert!(card.contains("NVIDIA"), "the default adapter is {card}, not the card asked about");
        let nan = |x: u32| f32::from_bits(x).is_nan();
        let zero = |x: u32| x & 0x7FFF_FFFF == 0;
        let mut wrong: Vec<String> = Vec::new();
        let (mut written, mut nans, mut zeros, mut infinities, mut denormals) = (0usize, 0usize, 0usize, 0usize, 0usize);
        for p in programs().into_iter().filter(|p| p.name.contains("legacy")) {
            let exact = built(0, &p.body);
            let form = with_zero_rule_once("todos p0 depois", || built(0, &p.body));
            if form.dxil == exact.dxil {
                continue;
            }
            written += 1;
            eprintln!("legacy after: another code for `{}`", p.name);
            let want = run(&host, &exact, &p.cases, None).unwrap_or_else(|e| panic!("{}: exact: {e}", p.name));
            let got = run(&host, &form, &p.cases, None).unwrap_or_else(|e| panic!("{}: form: {e}", p.name));
            // (The factors of the programs of converted integers are numbers, whatever their bits.)
            let converted = p.name.contains("float(i");
            for ((case, &got), &want) in p.cases.iter().zip(&got).zip(&want) {
                let (a, b) = (case[0], case[1]);
                if !converted && (zero(a) || zero(b)) && [a, b].iter().any(|&x| x & 0x7FFF_FFFF == 0x7F80_0000) {
                    infinities += 1;
                }
                if same(got, want) {
                    continue;
                }
                if !converted && (nan(a) || nan(b)) && !zero(a) && !zero(b) {
                    nans += 1;
                    continue;
                }
                if zero(got) && zero(want) {
                    zeros += 1;
                    continue;
                }
                // (A denormal factor: the host may take it for 0 in the comparison of the exact
                // form and not in the product, or the other way; counted and said, not judged.)
                if !converted && (denormal(a) || denormal(b)) {
                    denormals += 1;
                    continue;
                }
                wrong.push(format!("{}: {case:08x?}: {got:#010x}, the exact form gives {want:#010x}", p.name));
            }
        }
        eprintln!(
            "legacy after: {written} codes written, {infinities} cases of 0 times an infinity, {nans} NaNs not carried on, \
             {zeros} zeros of the other sign, {denormals} with a denormal factor, {} different",
            wrong.len()
        );
        assert!(written > 0, "no other code written: the test says nothing");
        assert!(infinities > 0, "no case of 0 times an infinity: the test does not prove the driver keeps the comparison");
        assert!(wrong.is_empty(), "{} different:\n{}", wrong.len(), wrong.join("\n"));
    }

    /// `LARP_LEGACY_KPOS` (FAVELA, 16/12, fa-luz-compute) on the card, for every legacy program
    /// and every case (zeros of both signs, infinities, NaNs and denormals included): the
    /// differences of the form from the exact form (a NaN both ways counts as the same), and from
    /// the console's model where it has one and neither an input nor the console's result is a
    /// denormal (the host flushes those whatever the form: the exact form too); and the programs
    /// whose code it changes.
    fn legacy_kpos_differences() -> (Vec<&'static str>, usize, Vec<String>) {
        use super::super::{LegacyKpos, with_legacy_kpos};
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(false).expect("a hardware SM 6.6 device");
        let mut wrong: Vec<String> = Vec::new();
        let mut written: Vec<&'static str> = Vec::new();
        let mut cases = 0usize;
        for p in programs().into_iter().filter(|p| p.name.contains("legacy")) {
            let exact = built(0, &p.body);
            let form = with_legacy_kpos(LegacyKpos::All, || built(0, &p.body));
            if form.dxil == exact.dxil {
                continue;
            }
            written.push(p.name);
            let want = run(&host, &exact, &p.cases, None).unwrap_or_else(|e| panic!("{}: exact: {e}", p.name));
            let got = run(&host, &form, &p.cases, None).unwrap_or_else(|e| panic!("{}: kpos: {e}", p.name));
            for ((case, &got), &want) in p.cases.iter().zip(&got).zip(&want) {
                cases += 1;
                if !same(got, want) {
                    wrong.push(format!("{}: {case:08x?}: {got:#010x}, the exact form gives {want:#010x}", p.name));
                }
                if let Some(model) = p.model
                    && case[..2].iter().all(|&x| !denormal(x))
                    && !denormal(model(*case))
                    && !same(got, model(*case))
                {
                    wrong.push(format!("{}: {case:08x?}: {got:#010x}, the console gives {:#010x}", p.name, model(*case)));
                }
            }
        }
        eprintln!(
            "legacy kpos: {} codes written ({}), {cases} cases, {} different",
            written.len(),
            written.join("; "),
            wrong.len()
        );
        (written, cases, wrong)
    }

    /// `k * (x + 0.0)`: the same bits as the exact form for every case, on the card. It must
    /// write another code for the program of a positive literal (else the test says nothing).
    #[test]
    #[ignore = "requires D3D12; no title"]
    fn legacy_kpos_form_gives_the_exact_forms_bits_on_every_case() {
        let (written, _, wrong) = legacy_kpos_differences();
        assert!(written.iter().any(|n| n.starts_with("v_mul_legacy_f32 255.0,")), "LARP_LEGACY_KPOS wrote no other code: the test says nothing");
        assert!(wrong.is_empty(), "{} different:\n{}", wrong.len(), wrong.join("\n"));
    }

    /// Every form of `LARP_NVIDIA_FLOAT`, alone and together, gives on the card the dword
    /// the exact form gives, for every hard case; and both give the console's where the
    /// model has it. A form that changes nothing of what is emitted where it must is a
    /// failure too (the test would say nothing).
    #[test]
    #[ignore = "requires D3D12; no title"]
    fn nvidia_float_forms_give_the_exact_forms_bits_on_the_card() {
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(false).expect("a hardware SM 6.6 device");
        let forms = [
            ("MAX_MIN", rdna::MAX_MIN),
            ("MED3", rdna::MED3),
            ("LEGACY|ZERO_SIGN", rdna::LEGACY | rdna::ZERO_SIGN),
            ("NVIDIA (LARP_NVIDIA_FLOAT=1)", rdna::NVIDIA),
        ];
        let mut wrong: Vec<String> = Vec::new();
        let mut cases_in_all = 0usize;
        for p in programs() {
            let exact = built(0, &p.body);
            let want = run(&host, &exact, &p.cases, None).unwrap_or_else(|e| panic!("{}: exact: {e}", p.name));
            // The exact form against the model (no denormal in or out: the host may flush).
            if let Some(model) = p.model {
                for (case, &got) in p.cases.iter().zip(&want) {
                    let console = model(*case);
                    // (Nor a result at the least normal or under it: the host flushes what is
                    // a denormal before rounding.)
                    if case.iter().any(|&x| denormal(x)) || console & 0x7FFF_FFFF != 0 && console & 0x7FFF_FFFF <= 0x0080_0000 {
                        continue;
                    }
                    if !same(got, console) {
                        wrong.push(format!("{}: exact form, {case:08x?}: {got:#010x}, the model says {console:#010x}", p.name));
                    }
                }
            }
            for (label, mask) in forms {
                let fast = built(mask, &p.body);
                let must_change = p.changes_with & mask != 0;
                if must_change && fast.dxil == exact.dxil {
                    wrong.push(format!("{}: {label} emits the exact form's code (the form is not written)", p.name));
                }
                if fast.dxil == exact.dxil {
                    continue;
                }
                eprintln!("float forms: {label} writes another code for `{}`", p.name);
                let got = run(&host, &fast, &p.cases, None).unwrap_or_else(|e| panic!("{}: {label}: {e}", p.name));
                cases_in_all += p.cases.len();
                for ((case, &got), &want) in p.cases.iter().zip(&got).zip(&want) {
                    if !same(got, want) {
                        wrong.push(format!("{}: {label}, {case:08x?}: {got:#010x}, the exact form gives {want:#010x}", p.name));
                    }
                }
            }
        }
        eprintln!("float forms: {cases_in_all} cases run with a form written, {} different", wrong.len());
        assert!(wrong.is_empty(), "{} different:\n{}", wrong.len(), wrong.join("\n"));
    }

    /// Why ZERO_SIGN: LEGACY without it gives -0 where the console gives +0 (0 times a
    /// negative constant), and keeps a denormal factor the exact form's comparison takes
    /// for 0. The differences are counted and must all be of those two kinds.
    #[test]
    #[ignore = "requires D3D12; no title"]
    fn legacy_without_zero_sign_differs_in_zeros_signs_and_denormals() {
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(false).expect("a hardware SM 6.6 device");
        let mut differing = 0;
        for p in programs().into_iter().filter(|p| p.name.contains("legacy")) {
            let exact = built(0, &p.body);
            let fast = built(rdna::LEGACY, &p.body);
            if fast.dxil == exact.dxil {
                continue;
            }
            let want = run(&host, &exact, &p.cases, None).unwrap_or_else(|e| panic!("{}: exact: {e}", p.name));
            let got = run(&host, &fast, &p.cases, None).unwrap_or_else(|e| panic!("{}: LEGACY: {e}", p.name));
            for ((case, &got), &want) in p.cases.iter().zip(&got).zip(&want) {
                if !same(got, want) {
                    differing += 1;
                    // (Or a denormal factor: the card's comparison takes it for 0 where its
                    // product keeps it.)
                    assert!(
                        (got ^ want, want & 0x7FFF_FFFF) == (0x8000_0000, 0) || case.iter().any(|&x| denormal(x)),
                        "{}: LEGACY alone, {case:08x?}: {got:#010x} against {want:#010x} is more than a zero's sign",
                        p.name
                    );
                }
            }
        }
        eprintln!("LEGACY without ZERO_SIGN: {differing} zeros of the other sign");
    }
}
