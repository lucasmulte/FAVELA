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
    use super::super::buffer_tests::gpu::{build_valu_cs, device, run, vgpr, vop1};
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
    const V_MUL_LEGACY: u32 = 0x07;
    const V_MIN: u32 = 0x0F;
    const V_MAX: u32 = 0x10;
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
                cases: singles(&HARD),
                changes_with: rdna::MAX_MIN,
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
