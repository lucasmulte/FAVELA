//! Typed buffer accesses as the console's buffer unit makes them, after
//! cool_fox 9a6c829d6 (whose `valu_tests` these follow):
//!
//! - Normalized buffer codes load as the float nearest their quotient
//!   (`lower.rs` `norm_quotient`, `exact_norm`; VIctory da82e444). The
//!   method itself is checked for every code of every width it takes, on
//!   the CPU, by a model of the emitted arithmetic (`u32` integers,
//!   conversions of integers below 2^24 to `f32`).
//! - d16 data through a typed view of an integer format the program picks
//!   from the view heap keeps its 16 bits (`lower.rs` `integer_view`,
//!   `shader.rs` `VIEW_INTEGER`; VIctory 4243a96a).
//!
//! On Windows, synthetic console programs are translated and run on the
//! host GPU and on WARP, their results compared bit for bit.

/// `(Q, r)`: `Q = floor(a * 2^32 / d)` as the translation computes it in
/// 32 bits, `d = 2^w - 1`, and the remainder of `a * (2^32 mod d)` by `d`.
fn quotient(a: u32, w: u32) -> (u32, u32) {
    let d = (1u64 << w) - 1;
    let (kk, r) = ((1u64 << 32) / d, (1u64 << 32) % d);
    let mut q = a.wrapping_mul(kk as u32);
    let mut rem = a;
    if r != 1 {
        let t = a.wrapping_mul(r as u32);
        q = q.wrapping_add(t / d as u32);
        rem = t % d as u32;
    }
    (q, rem)
}

/// A model of `Lower::norm_quotient` (widths but 11 and 12).
fn model_quotient(a: u32, w: u32) -> u32 {
    let (q, _) = quotient(a, w);
    let top = ((q >> 8) as f32).to_bits();
    let e = top >> 23;
    let shift = if q < 1 << 24 { 0 } else { e.wrapping_sub(127 + 15) };
    let up = (q << 1) >> shift & 1;
    let m = (q >> shift) + up;
    let scale = f32::from_bits((shift + 127 - 32) << 23);
    (m as f32 * scale).to_bits()
}

/// A model of `Lower::exact_norm`.
fn model_exact(a: u32, w: u32) -> u32 {
    let d = (1u64 << w) - 1;
    let kk = (1u64 << 32) / d;
    let (mut q, mut rem) = quotient(a, w);
    let mut bias = 127 + 23 - 32u32;
    if kk < 1 << 24 && q < 1 << 24 {
        let t = rem << 8;
        q = (q << 8) | (t / d as u32);
        rem = t % d as u32;
        bias = 127 + 23 - 40;
    }
    let shift = 1 + (25..32).filter(|&bit| q >= 1 << bit).count() as u32;
    let mant = q >> shift;
    let half = q >> (shift - 1) & 1;
    let rest = (q & ((1 << (shift - 1)) - 1)) | rem;
    let up = half & if rest != 0 { 1 } else { mant & 1 };
    let mant = mant + up;
    let carry = mant >> 24;
    let mant = mant >> carry;
    let bits = (bias + shift + carry) << 23 | (mant & 0x7F_FFFF);
    if a == 0 { 0 } else { bits }
}

/// The bits of the float nearest to `a / d`, ties to even, by exact
/// integer comparison of the candidates around the host's quotient.
fn nearest(a: u32, d: u32) -> u32 {
    if a == 0 {
        return 0;
    }
    let f = (f64::from(a) / f64::from(d)) as f32;
    // |m * 2^e * d - a| as an exact rational over 2^-e: compare
    // |m * d - a * 2^-e| at a common scale (the floats here lie in (0, 1)).
    let error = |bits: u32| -> u128 {
        let (exp, frac) = (bits >> 23 & 0xFF, bits & 0x7F_FFFF);
        let m = u128::from(frac | 0x80_0000);
        let k = 150 - exp; // value = m / 2^k
        let lhs = m * u128::from(d);
        let rhs = u128::from(a) << k;
        lhs.abs_diff(rhs)
    };
    let b = f.to_bits();
    let mut best = b;
    for c in [b - 1, b + 1] {
        let (ec, eb) = (error(c), error(best));
        if ec < eb || (ec == eb && c & 1 == 0) {
            best = c;
        }
    }
    best
}

/// Every code of every width from 2 to 16 gives the nearest float by the
/// method `norm_quotient` takes for its width, and by `exact_norm` for any.
#[test]
fn normalized_quotients_are_nearest_for_every_code() {
    for w in 2..=16u32 {
        let d = (1u32 << w) - 1;
        for a in 0..d {
            let want = nearest(a, d);
            let exact = model_exact(a, w);
            assert_eq!(exact, want, "exact_norm: {w}-bit code {a}: {exact:#010x}, want {want:#010x}");
            if !matches!(w, 11 | 12) {
                let got = model_quotient(a, w);
                assert_eq!(got, want, "norm_quotient: {w}-bit code {a}: {got:#010x}, want {want:#010x}");
            }
        }
    }
}

#[cfg(windows)]
pub(super) mod gpu {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::core::Interface;

    use super::super::host::Host;
    use super::super::{HostShader, lower, validator};
    use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
    use crate::{io, ir, resource, structure};

    const S_ENDPGM: u32 = 0xBF81_0000;

    /// SOP1 `s_mov_b32 sdst, src0`.
    const fn s_mov_b32(sdst: u8, src0: u8) -> u32 {
        0xBE80_0000 | (sdst as u32) << 16 | 0x03 << 8 | src0 as u32
    }

    /// SMEM `s_load_dwordx4 s[dst:dst+3], s[base:base+1], 0` (soffset = null).
    const fn s_load_dwordx4(dst: u8, base: u8) -> [u32; 2] {
        [0x3D << 26 | 0x02 << 18 | (dst as u32) << 6 | (base as u32 >> 1), 125 << 25]
    }

    /// VOP1 `op vdst, src0` (`src0`: 0..105 = SGPR, 256..511 = VGPR).
    pub(in crate::emit) const fn vop1(op: u16, vdst: u8, src0: u16) -> u32 {
        0x7E00_0000 | (vdst as u32) << 17 | (op as u32) << 9 | (src0 as u32 & 0x1FF)
    }

    /// MUBUF `buffer_store_dword vdata, off, s[srsrc:srsrc+3], 0 offset:byte_off`.
    const fn buffer_store_dword(vdata: u8, srsrc: u8, byte_off: u16) -> [u32; 2] {
        [
            0x38 << 26 | 0x1C << 18 | (byte_off as u32 & 0xFFF),
            0x80 << 24 | ((srsrc as u32 >> 2) & 0x1F) << 16 | (vdata as u32) << 8,
        ]
    }

    /// MTBUF `op vdata, off, s[srsrc:srsrc+3], 0 format:format` (at byte 0).
    const fn mtbuf(op: u8, vdata: u8, srsrc: u8, format: u8) -> [u32; 2] {
        [
            0x3A << 26 | (format as u32 & 0x7F) << 19 | (op as u32 & 7) << 16,
            0x80 << 24 | (op as u32 >> 3 & 1) << 21 | (srsrc as u32 >> 2 & 0x1F) << 16 | (vdata as u32) << 8,
        ]
    }

    const fn sgpr(n: u8) -> u16 {
        n as u16
    }

    pub(in crate::emit) const fn vgpr(n: u8) -> u16 {
        256 + n as u16
    }

    /// MUBUF `op vdata, vaddr, s[srsrc:srsrc+3], 0 [idxen] offset:byte_off`
    /// (soffset the inline constant 0).
    const fn mubuf(op: u8, vdata: u8, vaddr: u8, srsrc: u8, idxen: bool, byte_off: u16) -> [u32; 2] {
        [
            0x38 << 26 | (op as u32 >> 7 & 1) << 25 | (op as u32 & 0x7F) << 18 | (idxen as u32) << 13 | (byte_off as u32 & 0xFFF),
            0x80 << 24 | ((srsrc as u32 >> 2) & 0x1F) << 16 | (vdata as u32) << 8 | vaddr as u32,
        ]
    }

    /// SMEM `s_load_dwordx4 s[dst:dst+3], s[base:base+1], s<soffset>`.
    const fn s_load_dwordx4_at(dst: u8, base: u8, soffset: u8) -> [u32; 2] {
        [0x3D << 26 | 0x02 << 18 | (dst as u32) << 6 | (base as u32 >> 1), (soffset as u32) << 25]
    }

    /// A one-thread console compute program: 4 dwords of root constants in
    /// `s0..s3` (copied to `v1..v4`), the descriptor of a raw buffer from a
    /// table (user data `s4`) in `s[8:11]`; runs `body`, then stores `v0` to
    /// byte 0 of the buffer. Translated, and validated where `dxil.dll` is.
    pub(in crate::emit) fn build_valu_cs(body: &[u32]) -> HostShader {
        build_cs(body, false)
    }

    /// [`build_valu_cs`], with `heap` the view heap's address in `s6` (a
    /// `ResourceHeap` parameter; the body sets `s7`), for descriptors the
    /// body picks from it.
    fn build_cs(body: &[u32], heap: bool) -> HostShader {
        build_cs_full(body, heap, None, |_| {})
    }

    /// [`build_cs`] with one more table UAV at `extra_uav` (the first one's copy at that
    /// table dword), and `check` run on what lowering gave.
    fn build_cs_with_table_entry(
        body: &[u32],
        heap: bool,
        extra_uav: Option<u32>,
        check: impl FnOnce(&lower::Lowered),
    ) -> HostShader {
        build_cs_full(body, heap, extra_uav, check)
    }

    fn build_cs_full(body: &[u32], heap: bool, extra_uav: Option<u32>, check: impl FnOnce(&lower::Lowered)) -> HostShader {
        build_cs_used(body, heap, extra_uav.map(|table_offset_dwords| (ResourceType::Uav, table_offset_dwords)), check)
    }

    /// [`build_cs_full`] with one more table entry of `kind` at that table
    /// dword (the first one's otherwise).
    fn build_cs_used(
        body: &[u32],
        heap: bool,
        extra: Option<(ResourceType, u32)>,
        check: impl FnOnce(&lower::Lowered),
    ) -> HostShader {
        let mut words = vec![s_mov_b32(5, 0x80)];
        words.extend_from_slice(&s_load_dwordx4(8, 4));
        for i in 0..4u8 {
            words.push(vop1(0x001, i + 1, sgpr(i)));
        }
        words.extend_from_slice(body);
        words.extend_from_slice(&buffer_store_dword(0, 8, 0));
        words.push(S_ENDPGM);
        let mut native = NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
            vgprs: 8,
            layout: vec![
                RootParam {
                    root: RootType::Constants,
                    table_offset_dwords: 0,
                    sgprs: 4,
                    base_register: 0,
                    user_data: 0,
                    slot: 0,
                },
                RootParam {
                    root: RootType::Table,
                    table_offset_dwords: 0,
                    sgprs: 1,
                    base_register: 0,
                    user_data: 4,
                    slot: 1,
                },
            ],
            used: vec![UsedResource {
                kind: ResourceType::Uav,
                root: RootType::Table,
                table_offset_dwords: 0,
                lower_bound: 0,
                stride: 0,
                dwords: 4,
                user_data: 4,
                slot: 1,
            }],
            io: StageIo::Cs(ComputeIo {
                rsrc2: 5 << 1, // 5 user SGPRs: s0..s4
                threads: [1, 1, 1],
            }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        };
        if let Some((kind, table_offset_dwords)) = extra {
            native.used.push(UsedResource { kind, table_offset_dwords, ..native.used[0] });
        }
        if heap {
            native.layout.push(RootParam {
                root: RootType::ResourceHeap,
                table_offset_dwords: 0,
                sgprs: 1,
                base_register: 0,
                user_data: 6,
                slot: 2,
            });
            native.io = StageIo::Cs(ComputeIo {
                rsrc2: 8 << 1, // 8 user SGPRs: s0..s7
                threads: [1, 1, 1],
            });
        }
        let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
        let st = structure::structure(&p).expect("structure");
        let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
        let io = io::raise(&p, &native).expect("io::raise");
        let l = lower::lower(&lower::Parts {
            native: &native,
            p: &p,
            st: &st,
            io: &io,
            res: &res,
            inputs: Vec::new(),
            outputs: Vec::new(),
            prims: Vec::new(),
            mesh_stride: 0,
        })
        .expect("lower");
        check(&l);
        let shader = HostShader {
            stage: HwStage::Cs,
            dxil: l.dxil,
            user_data: l.user_data,
            static_samplers: Vec::new(),
            samplers: l.samplers,
            root_cbvs: l.root_cbvs,
            root_srvs: l.root_srvs,
            root_uavs: l.root_uavs,
            root_indexed_views: res.root_indexed_views.clone(),
            half_views: l.half_views,
            half_accesses: l.half_accesses,
            lds_meetings: l.lds_meetings,
            constant_reads: l.constant_reads,
            slot_views: l.slot_views,
            promoted_cbvs: l.promoted_cbvs,
            list_block: l.list_block,
        };
        if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
            let mut copy = shader.dxil.clone();
            v.validate(&mut copy).expect("DXIL validation failed");
        }
        shader
    }

    /// Stores `v1` to the buffer, then reads it back into `v0` with the
    /// tbuffer load `op` in buffer format `format`.
    fn tbuffer_load_of_v1(op: u8, format: u8) -> HostShader {
        let mut body = buffer_store_dword(1, 8, 0).to_vec();
        body.extend(mtbuf(op, 0, 8, format));
        build_valu_cs(&body)
    }

    #[test]
    fn scalar_uint_table_uav_emits_integer_load_and_full_mask_store() {
        use super::super::by_hash::{Lowering, enter_lowering};

        let _lowering = enter_lowering(Lowering {
            uint_buffer: Some((4, 480)),
            ..Lowering::default()
        });
        for (dword, format, ty) in [(480, 0x105, "i32"), (484, 0x409, "f32")] {
            let mut body = vec![vop1(0x001, 5, 128)]; // element 0
            let mut descriptor = s_load_dwordx4(12, 4);
            descriptor[1] |= dword * 4;
            body.extend(descriptor);
            body.extend(mubuf(0x07, 1, 5, 12, true, 0));
            body.extend(mubuf(0x00, 0, 5, 12, true, 0));
            // Put the next descriptor inside the same declared UAV range; it is not the UINT view.
            build_cs_with_table_entry(&body, false, Some(480), |lowered| {
                assert_eq!(
                    lowered.typed_buffer_accesses,
                    [
                        (format!("dx.op.bufferStore.{ty}"), [0x100a, format], Some(15)),
                        (format!("dx.op.bufferLoad.{ty}"), [0x100a, format], None),
                    ],
                    "table dword {dword}"
                );
            });
        }
    }

    /// `LARP_WATER_FALLBACK`: the one texel load named takes the ID of the ray from the table's
    /// entry 6 as well, and only for the colour view of entry 13 in a program that reads the IDs.
    #[test]
    fn a_fallback_colour_is_taken_only_with_its_ray_s_id() {
        use super::super::by_hash::{Lowering, enter_lowering};

        let ids = |at: &'static [usize], colour: u32, declared: u32| {
            let _lowering = enter_lowering(Lowering { water_fallback: at, ..Lowering::default() });
            let mut body = vec![vop1(0x001, 5, 128), vop1(0x001, 6, 128)]; // the texel (0, 0)
            // s_load_dwordx8 s[16:23], s[4:5], colour * 4
            body.extend([0x3D << 26 | 0x03 << 18 | 16 << 6 | 2, 125 << 25 | colour * 4]);
            // image_load v0, v[5:6], s[16:23], dmask 1, 2D (at byte 0x2c)
            body.extend([0xF000_1108, 4 << 16 | 5]);
            let made = build_cs_used(&body, false, Some((ResourceType::Srv, declared)), |_| {});
            assert!(made.slot_views.contains(&(1, colour / 8)), "{:?}", made.slot_views);
            (made.slot_views.contains(&(1, 6)), made.dxil.len())
        };
        let (none, plain) = ids(&[], 104, 48);
        let (taken, checked) = ids(&[0x2C], 104, 48);
        assert!(!none && taken && checked > plain);
        assert!(!ids(&[0x30], 104, 48).0, "another load");
        assert!(!ids(&[0x2C], 112, 48).0, "another view");
        assert!(!ids(&[0x2C], 104, 56).0, "no IDs");
    }

    /// SMEM `s_load_dwordx4 s[dst:dst+3], s[base:base+1], byte_off` (soffset = null).
    const fn s_load_dwordx4_off(dst: u8, base: u8, byte_off: u32) -> [u32; 2] {
        [0x3D << 26 | 0x02 << 18 | (dst as u32) << 6 | (base as u32 >> 1), 125 << 25 | (byte_off & 0x1F_FFFF)]
    }

    /// SMEM `s_buffer_load_dword s<dst>, s[base:base+3], byte_off` (soffset = null).
    const fn s_buffer_load_dword(dst: u8, base: u8, byte_off: u32) -> [u32; 2] {
        [0x3D << 26 | 0x08 << 18 | (dst as u32) << 6 | (base as u32 >> 1), 125 << 25 | (byte_off & 0x1F_FFFF)]
    }

    /// `LARP_PROMOTE_TABLE_CBV` (Muse's planner, `lower::plan_promoted_cbvs`):
    /// a constant view read only as constants from a fixed table place is
    /// promoted to `b128` and read through it (the DXIL validated where
    /// `dxil.dll` is); with no promotion allowed it is read through the
    /// table's list, as before.
    #[test]
    fn a_static_table_constant_view_is_promoted_to_its_own_root_cbv() {
        if !super::super::promote_table_cbv() {
            return;
        }
        // The constant view at table dword 8; its dword 4 (byte 16) into v0.
        let mut body = s_load_dwordx4_off(12, 4, 8 * 4).to_vec();
        body.extend(s_buffer_load_dword(16, 12, 16));
        body.push(vop1(0x001, 0, sgpr(16)));
        let base = super::super::PROMOTED_CBV_BASE;
        let promoted = build_cs_used(&body, false, Some((ResourceType::Cbv, 8)), |l| {
            assert_eq!(l.promoted_cbvs, [(base, 1, 8)], "promoted: (register, table, dword)");
        });
        assert!(promoted.root_cbvs.contains(&base));
        assert!(promoted.constant_reads.iter().any(|r| (r.0, r.1, r.2) == (1, 8, 20)), "{:?}", promoted.constant_reads);
        let plain = super::super::with_promotion_limit(0, || {
            build_cs_used(&body, false, Some((ResourceType::Cbv, 8)), |l| {
                assert!(l.promoted_cbvs.is_empty());
                // Left to its table for the room (a limit of 0), and still
                // counted as promotable (the `promoted table views:` line).
                assert_eq!(l.promotion_eligible, [1, 0]);
            })
        });
        assert!(!plain.root_cbvs.contains(&base));
        assert!(plain.root_dwords() < promoted.root_dwords() + 2, "a promotion costs two dwords at most");
    }

    /// `LARP_USER_ZERO` reaches the promoted constant views (22/12; vodka #3894): with it no
    /// read of the view stays at a row the code names, whether the program asks for a fixed
    /// place or computes one, and the zero is asked of the host once. Without it the
    /// translation is the one of before.
    #[test]
    fn a_promoted_constant_view_is_read_at_a_row_the_driver_does_not_know() {
        use super::super::lower::TEST_USER_ZERO;
        if !super::super::promote_table_cbv() {
            return;
        }
        // Dwords 4 and 9 of the constant view at table dword 8 (rows 1 and 2) into v0 and v1.
        let mut body = s_load_dwordx4_off(12, 4, 8 * 4).to_vec();
        body.extend(s_buffer_load_dword(16, 12, 16));
        body.extend(s_buffer_load_dword(17, 12, 36));
        body.extend([vop1(0x001, 0, sgpr(16)), vop1(0x001, 1, sgpr(17))]);
        let made = |wanted: Option<bool>| {
            let mut rows = Vec::new();
            TEST_USER_ZERO.set(wanted);
            let shader = build_cs_used(&body, false, Some((ResourceType::Cbv, 8)), |l| {
                assert_eq!(l.promoted_cbvs.len(), 1, "{:?}", l.promoted_cbvs);
                rows = l.promoted_rows.iter().map(|&(row, zero)| (row, zero.is_some())).collect();
            });
            TEST_USER_ZERO.set(None);
            rows.sort_unstable();
            (rows, shader)
        };
        let zeros = |s: &HostShader| {
            s.user_data.iter().filter(|u| u.root == crate::RootType::Other(super::super::USER_ZERO)).count()
        };
        let ((on, zeroed), (off, plain), (_, before)) = (made(Some(true)), made(Some(false)), made(None));
        assert_eq!(on, [(1, true), (2, true)]);
        assert_eq!(off, [(1, false), (2, false)]);
        assert_eq!((zeros(&zeroed), zeros(&plain)), (1, 0));
        assert_eq!(plain.dxil, before.dxil, "switch off: the translation as before");
    }

    /// The pixel stage the quad mask variant of a depth-only pipeline gets reads its mask at
    /// a row the driver does not know with `LARP_USER_ZERO` (vodka #3920), and as before
    /// without it.
    #[test]
    fn the_quad_masks_own_pixel_stage_takes_the_host_zero_too() {
        use super::super::{USER_QUAD_MASK, USER_ZERO, lower::TEST_USER_ZERO, quad_mask_ps};
        // A container of one part, `OSG1`: SV_Position, four floats at row 0.
        let mut part: Vec<u8> =
            [1u32, 8, 0, 40, 0, 1, 3, 0, 0xf, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        part.extend(b"SV_Position\0");
        let mut first = b"DXBC".to_vec();
        first.extend([0; 16]);
        for v in [1, 44 + part.len() as u32, 1, 36] {
            first.extend(v.to_le_bytes());
        }
        first.extend(b"OSG1");
        first.extend((part.len() as u32).to_le_bytes());
        first.extend(part);
        let made = |wanted| {
            TEST_USER_ZERO.set(Some(wanted));
            let shader = quad_mask_ps(&first).expect("quad_mask_ps");
            TEST_USER_ZERO.set(None);
            if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
                v.validate(&mut shader.dxil.clone()).expect("DXIL validation failed");
            }
            shader
        };
        let dwords =
            |s: &HostShader| s.user_data.iter().map(|u| (u.index, u.root)).collect::<Vec<_>>();
        let (on, off) = (made(true), made(false));
        let (mask, zero) = (crate::RootType::Other(USER_QUAD_MASK), crate::RootType::Other(USER_ZERO));
        assert_eq!(dwords(&on), [(0, mask), (1, zero)]);
        assert_eq!(dwords(&off), [(0, mask)]);
        assert_ne!(on.dxil, off.dxil);
    }

    /// SMEM `s_buffer_load_dword{,x2,x4,x8,x16}` (`op` 8 to 12) `s<dst>, s[base:base+3], byte_off`
    /// (soffset = null).
    const fn s_buffer_load(op: u32, dst: u8, base: u8, byte_off: u32) -> [u32; 2] {
        [0x3D << 26 | op << 18 | (dst as u32) << 6 | (base as u32 >> 1), 125 << 25 | (byte_off & 0x1F_FFFF)]
    }

    /// The scalar buffer loads of the promoted shader resource view test:
    /// (dwords, byte offset), in range of a long view, crossing the end of
    /// a short one (60 bytes) and past it, every width; and every dword of
    /// the 256 bytes the program reaches (the four x16 loads at 0, 64, 128
    /// and 192), so each offset is checked raw against promoted.
    const SRV_READS: [(u32, u32); 16] = [
        (16, 0),
        (16, 64),
        (16, 128),
        (1, 0),
        (1, 4),
        (1, 28),
        (1, 56),
        (1, 60),
        (1, 64),
        (1, 100),
        (1, 124),
        (1, 200),
        (4, 48),
        (2, 136),
        (8, 160),
        (16, 192),
    ];

    /// The bytes [`build_mixed_cs`] reads besides, each a dword: by a scalar
    /// load whose offset is in a register, and by a vector load.
    const MIXED_READS: [(bool, u8); 4] = [(true, 36), (true, 60), (false, 44), (false, 64)];

    /// SMEM `s_buffer_load_dword s<dst>, s[base:base+3], s<offset>`.
    const fn s_buffer_load_dword_at(dst: u8, base: u8, offset: u8) -> [u32; 2] {
        [0x3D << 26 | 0x08 << 18 | (dst as u32) << 6 | (base as u32 >> 1), (offset as u32) << 25]
    }

    /// MUBUF `buffer_load_dword v<vdata>, v<vaddr>, s[srsrc:srsrc+3], 0 offen`.
    const fn buffer_load_dword_at(vdata: u8, vaddr: u8, srsrc: u8) -> [u32; 2] {
        [0x38 << 26 | 0x0C << 18 | 1 << 12, 0x80 << 24 | ((srsrc as u32 >> 2) & 0x1F) << 16 | (vdata as u32) << 8 | vaddr as u32]
    }

    /// A one-thread console compute program whose table holds a raw UAV at
    /// dword 0 (the output) and a buffer SRV at dword 8, read only by the
    /// scalar buffer loads [`SRV_READS`]; each dword read is stored to the
    /// output in turn. Translated with `LARP_PROMOTE_TABLE_SRV_CB` as `srv`
    /// says, and `extra` root parameters in its layout; `check` sees what
    /// was lowered. Validated where `dxil.dll` is.
    fn build_srv_cs(srv: bool, room_exact: bool, extra: &[RootParam], check: impl FnOnce(&lower::Lowered)) -> HostShader {
        build_mixed_cs(srv, room_exact, extra, false, check)
    }

    /// [`build_srv_cs`], with `mixed` the view read by the loads [`MIXED_READS`] too, which
    /// no constant view of a shader resource view serves.
    fn build_mixed_cs(
        srv: bool,
        room_exact: bool,
        extra: &[RootParam],
        mixed: bool,
        check: impl FnOnce(&lower::Lowered),
    ) -> HostShader {
        build_view_cs(ResourceType::Srv, srv, room_exact, extra, mixed, check)
    }

    /// [`build_mixed_cs`] with the view at dword 8 of kind `kind`: a constant view's reads, those
    /// of [`MIXED_READS`] too, are all served by a promoted view.
    fn build_view_cs(
        kind: ResourceType,
        srv: bool,
        room_exact: bool,
        extra: &[RootParam],
        mixed: bool,
        check: impl FnOnce(&lower::Lowered),
    ) -> HostShader {
        let mut words = vec![s_mov_b32(5, 0x80)];
        words.extend_from_slice(&s_load_dwordx4(8, 4));
        words.extend_from_slice(&s_load_dwordx4_off(12, 4, 8 * 4));
        let mut out = 0u16;
        for &(count, offset) in &SRV_READS {
            let op = match count {
                1 => 8,
                2 => 9,
                4 => 10,
                8 => 11,
                _ => 12,
            };
            words.extend_from_slice(&s_buffer_load(op, 16, 12, offset));
            for k in 0..count as u8 {
                words.push(vop1(0x001, 1, sgpr(16 + k)));
                words.extend_from_slice(&buffer_store_dword(1, 8, 4 * out));
                out += 1;
            }
        }
        // (an inline constant is 128 plus the number, up to 64)
        for &(scalar, offset) in MIXED_READS.iter().filter(|_| mixed) {
            if scalar {
                words.push(s_mov_b32(20, 0x80 + offset));
                words.extend_from_slice(&s_buffer_load_dword_at(16, 12, 20));
                words.push(vop1(0x001, 1, sgpr(16)));
            } else {
                words.push(vop1(0x001, 2, 0x80 + u16::from(offset)));
                words.extend_from_slice(&buffer_load_dword_at(1, 2, 12));
            }
            words.extend_from_slice(&buffer_store_dword(1, 8, 4 * out));
            out += 1;
        }
        words.push(S_ENDPGM);
        let mut layout = vec![
            RootParam { root: RootType::Constants, table_offset_dwords: 0, sgprs: 4, base_register: 0, user_data: 0, slot: 0 },
            RootParam { root: RootType::Table, table_offset_dwords: 0, sgprs: 1, base_register: 0, user_data: 4, slot: 1 },
        ];
        layout.extend_from_slice(extra);
        let uav = UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 0,
            dwords: 4,
            user_data: 4,
            slot: 1,
        };
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
            vgprs: 8,
            layout,
            used: vec![uav, UsedResource { kind, table_offset_dwords: 8, ..uav }],
            io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [1, 1, 1] }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        };
        let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
        let st = structure::structure(&p).expect("structure");
        let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
        let io = io::raise(&p, &native).expect("io::raise");
        let parts = lower::Parts {
            native: &native,
            p: &p,
            st: &st,
            io: &io,
            res: &res,
            inputs: Vec::new(),
            outputs: Vec::new(),
            prims: Vec::new(),
            mesh_stride: 0,
        };
        let l = crate::with_translation_setting(&lower::TEST_PROMOTE_SRV, Some(srv), || {
            crate::with_translation_setting(&lower::TEST_ROOM_EXACT, Some(room_exact), || lower::lower(&parts))
        })
        .expect("lower");
        check(&l);
        let shader = HostShader {
            stage: HwStage::Cs,
            dxil: l.dxil,
            user_data: l.user_data,
            static_samplers: Vec::new(),
            samplers: l.samplers,
            root_cbvs: l.root_cbvs,
            root_srvs: l.root_srvs,
            root_uavs: l.root_uavs,
            root_indexed_views: res.root_indexed_views.clone(),
            half_views: l.half_views,
            half_accesses: l.half_accesses,
            lds_meetings: l.lds_meetings,
            constant_reads: l.constant_reads,
            slot_views: l.slot_views,
            promoted_cbvs: l.promoted_cbvs,
            list_block: l.list_block,
        };
        if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
            let mut copy = shader.dxil.clone();
            v.validate(&mut copy).expect("DXIL validation failed");
        }
        shader
    }

    /// The bytes of the data buffer the promoted view test reads views of.
    const SRV_DATA: u64 = 4096;

    /// A view of the data buffer for the promoted view test: its first byte
    /// and its bytes (0: a null view, as the host leaves a view of no
    /// elements).
    #[derive(Clone, Copy, Debug)]
    struct SrvView {
        start: u64,
        bytes: u64,
    }

    /// Runs `shader` ([`build_srv_cs`]) once on WARP with `view` of the data
    /// buffer (dword `i` holds `0xA500_0000 | i`) at table dword 8, as the
    /// layer binds it: through the table's list (t252), the shifts (t253)
    /// and a raw view in the heap made as `descriptor/host.rs` `raw_window`
    /// makes it (from the 16 bytes at or below the view, cut at the
    /// buffer's end); or, when the shader promoted it to `b128`
    /// (`LARP_PROMOTE_TABLE_SRV_CB`), as `draw.rs` `promoted_srv` binds it:
    /// in place where `promoted_srv_fill` shows no zeros and the address
    /// lies on 256 bytes, else a copy of the bytes it shows with zeros
    /// after them. The dwords the program stored.
    fn run_srv(host: &Host, shader: &HostShader, view: SrvView) -> Result<Vec<u32>, String> {
        run_mixed(host, shader, view, false)
    }

    /// [`run_srv`] of a program of [`build_mixed_cs`].
    fn run_mixed(host: &Host, shader: &HostShader, view: SrvView, mixed: bool) -> Result<Vec<u32>, String> {
        run_bound(host, shader, view, mixed, false).map(|(out, _)| out)
    }

    /// The byte of the view whose dword [`run_bound`] binds wrong when asked.
    const STALE: u32 = 56;

    /// [`run_mixed`], and what the program stored in the read check's buffer (`LARP_READ_CHECK`),
    /// which the view heap shows at its slot. `stale`: the promoted view is bound to a copy whose
    /// dword at byte [`STALE`] is not the data's, as one made before the last write would be.
    fn run_bound(
        host: &Host,
        shader: &HostShader,
        view: SrvView,
        mixed: bool,
        stale: bool,
    ) -> Result<(Vec<u32>, Vec<super::super::ReadChecked>), String> {
        let (root, pso) = host.compute_pipeline(shader)?;
        let device = &host.device;
        let outputs = SRV_READS.iter().map(|r| u64::from(r.0)).sum::<u64>() + if mixed { MIXED_READS.len() as u64 } else { 0 };
        let entry = super::super::READ_CHECK_DWORDS as usize;
        let checked = u64::from(super::super::READ_CHECK_ENTRIES) * entry as u64 * 4;
        let promoted = shader.promoted_cbvs.iter().any(|p| p.0 == super::super::PROMOTED_CBV_BASE);
        let reach = shader
            .constant_reads
            .iter()
            .find(|r| (r.0, r.1) == (1, 8))
            .map_or(0, |r| r.2);
        // SAFETY: D3D12 calls on live objects with valid descriptions; the
        // list's resources outlive its execution (waited for below).
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .map_err(|e| e.to_string())?;
            let alloc: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(|e| e.to_string())?;
            let list: ID3D12GraphicsCommandList = device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None)
                .map_err(|e| e.to_string())?;
            let target = buffer(device, 1024, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let zeros = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            let back = buffer(device, 4 * outputs, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let upload = |words: &[u32], bytes: u64| -> Result<ID3D12Resource, String> {
                let b = buffer(device, bytes, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                let mut p = std::ptr::null_mut();
                b.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
                std::ptr::write_bytes(p.cast::<u8>(), 0, bytes as usize);
                std::ptr::copy_nonoverlapping(words.as_ptr(), p.cast::<u32>(), words.len());
                b.Unmap(0, None);
                Ok(b)
            };
            let data_words: Vec<u32> = (0..(SRV_DATA / 4) as u32).map(|i| 0xA500_0000 | i).collect();
            let data = upload(&data_words[..], SRV_DATA)?;
            // The table's list: entry 0 the output's slot (0), entry 1 the view's (1).
            let lists = upload(&[0u32, 1][..], 1 << 16)?;
            // The raw view as `raw_window` makes it, and its shift.
            let shift = view.start % 16;
            let first = (view.start - shift) / 4;
            let dwords = ((shift + view.bytes) / 4).min(SRV_DATA / 4 - first);
            let mut shifts_words = vec![0u32; 2];
            shifts_words[1] = shift as u32;
            let shifts = upload(&shifts_words[..], 1 << 16)?;
            let strides = upload(&[0u32; 0][..], 1 << 16)?;
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 16,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| e.to_string())?;
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let cpu = heap.GetCPUDescriptorHandleForHeapStart();
            let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV { FirstElement: 0, NumElements: 256, Flags: D3D12_BUFFER_UAV_FLAG_RAW, ..Default::default() },
                },
            };
            device.CreateUnorderedAccessView(&target, None, Some(&uav), cpu);
            // The read check's buffer, at the slot the translation stores through.
            let found = buffer(device, checked, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let found_back = buffer(device, checked, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let mut found_view = uav;
            found_view.Anonymous.Buffer.NumElements = (checked / 4) as u32;
            let slot = super::super::loop_report_slot() as usize;
            assert!((2..16).contains(&slot), "{slot}");
            let found_at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + slot * step };
            device.CreateUnorderedAccessView(&found, None, Some(&found_view), found_at);
            let srv_at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + step };
            let raw = |first: u64, count: u32| D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV { FirstElement: first, NumElements: count, StructureByteStride: 0, Flags: D3D12_BUFFER_SRV_FLAG_RAW },
                },
            };
            if view.bytes == 0 {
                // A null view: reads zeros.
                device.CreateShaderResourceView(None, Some(&raw(0, 1)), srv_at);
            } else {
                device.CreateShaderResourceView(&data, Some(&raw(first, dwords as u32)), srv_at);
            }
            // The promoted view's root CBV, as `promoted_srv` binds it.
            let mut _copy = None;
            let cbv_va = if promoted {
                let left = SRV_DATA.saturating_sub(view.start);
                let (have, tail) = super::super::promoted_srv_fill(view.bytes, left, reach);
                let at = data.GetGPUVirtualAddress() + view.start;
                if have == 0 {
                    zeros.GetGPUVirtualAddress()
                } else if tail == 0 && at % 256 == 0 && !stale {
                    at
                } else {
                    let room = u64::from(reach.max(have)).next_multiple_of(256);
                    let from = (view.start / 4) as usize;
                    let mut words = data_words[from..from + (have / 4) as usize].to_vec();
                    if stale {
                        words[STALE as usize / 4] ^= 1;
                    }
                    let c = upload(&words[..], room)?;
                    let va = c.GetGPUVirtualAddress();
                    _copy = Some(c);
                    va
                }
            } else {
                zeros.GetGPUVirtualAddress()
            };
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            list.SetComputeRootSignature(&root);
            list.SetPipelineState(&pso);
            let mut views: Vec<(u8, u8)> = shader
                .root_cbvs
                .iter()
                .map(|&r| (r, 0))
                .chain(shader.root_srvs.iter().map(|&r| (r, 1)))
                .chain(shader.root_uavs.iter().map(|&r| (r, 2)))
                .collect();
            views.sort_unstable();
            views.dedup();
            let mut scratch = Vec::new();
            for (k, &(slot, kind)) in views.iter().enumerate() {
                let param = 1 + k as u32;
                match kind {
                    0 if slot == super::super::PROMOTED_CBV_BASE => list.SetComputeRootConstantBufferView(param, cbv_va),
                    0 => list.SetComputeRootConstantBufferView(param, zeros.GetGPUVirtualAddress()),
                    1 if slot == super::super::SLOT_TABLES => list.SetComputeRootShaderResourceView(param, lists.GetGPUVirtualAddress()),
                    1 if slot == super::super::SLOT_SHIFTS => list.SetComputeRootShaderResourceView(param, shifts.GetGPUVirtualAddress()),
                    1 if slot == super::super::SLOT_STRIDES => list.SetComputeRootShaderResourceView(param, strides.GetGPUVirtualAddress()),
                    1 => list.SetComputeRootShaderResourceView(param, zeros.GetGPUVirtualAddress()),
                    _ => {
                        let b = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                        list.SetComputeRootUnorderedAccessView(param, b.GetGPUVirtualAddress());
                        scratch.push(b);
                    }
                }
            }
            let dwords = shader.user_data_dwords().max(1) as usize;
            let mut ud = vec![0u32; dwords];
            for u in &shader.user_data {
                ud[u.index as usize] = match (u.root, u.slot) {
                    (RootType::Constants, 0) | (RootType::Table, 1) => 0,
                    (RootType::Other(crate::emit::USER_ZERO), 0) => 0,
                    // A list word read as a root constant (`LARP_LIST_WORD_ROOT`): the
                    // word the list above holds at that entry.
                    (RootType::Other(crate::emit::USER_LIST_WORD), 1) => [0u32, 1].get(u.dword as usize / 8).copied().unwrap_or(0),
                    other => return Err(format!("unexpected user data {other:?}")),
                };
            }
            list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
            list.Dispatch(1, 1, 1);
            list.ResourceBarrier(&[
                transition(&target, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE),
                transition(&found, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE),
            ]);
            list.CopyBufferRegion(&back, 0, &target, 0, 4 * outputs);
            list.CopyBufferRegion(&found_back, 0, &found, 0, checked);
            list.Close().map_err(|e| e.to_string())?;
            queue.ExecuteCommandLists(&[Some(list.cast().map_err(|e| e.to_string())?)]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(|e| e.to_string())?;
            queue.Signal(&fence, 1).map_err(|e| e.to_string())?;
            let start = std::time::Instant::now();
            while fence.GetCompletedValue() < 1 {
                if let Err(e) = device.GetDeviceRemovedReason() {
                    return Err(format!("device removed: {e}"));
                }
                if start.elapsed().as_secs() > 60 {
                    return Err("the dispatch did not complete".to_owned());
                }
                std::thread::yield_now();
            }
            let mut p = std::ptr::null_mut();
            back.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
            let out = std::slice::from_raw_parts(p.cast::<u32>(), outputs as usize).to_vec();
            back.Unmap(0, None);
            found_back.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
            let stored = std::slice::from_raw_parts(p.cast::<u32>(), checked as usize / 4).to_vec();
            found_back.Unmap(0, None);
            let read = stored
                .chunks_exact(entry)
                .filter(|d| d.iter().any(|&w| w != 0))
                .map(|d| super::super::read_check_read(d.try_into().expect("an entry")).expect("a whole entry"))
                .collect();
            Ok((out, read))
        }
    }

    /// `LARP_READ_CHECK`: every read a promoted view serves is made through the table's own view
    /// too, and both answers are stored; what the program computes stays the promoted view's.
    /// With the view bound as it should be each read says the same twice. With one dword of it
    /// older than the data, the reads of that dword say so, and no other does. Of a shader
    /// resource view and of a constant view (whose reads at computed offsets and by vector loads
    /// are served too), the table's word from the list or as a root constant.
    #[test]
    fn the_read_check_stores_what_each_way_read() {
        if !super::super::promote_table_cbv() {
            return;
        }
        let word = |u: &&super::super::UserData| u.root == RootType::Other(crate::emit::USER_LIST_WORD);
        let mut made = Vec::new();
        for kind in [ResourceType::Srv, ResourceType::Cbv] {
            for words in [false, true] {
                let srv = kind == ResourceType::Srv;
                let shader = crate::with_translation_setting(&lower::TEST_READ_CHECK, Some(true), || {
                    crate::with_translation_setting(&lower::TEST_BY_CHAIN, Some(srv), || {
                        crate::with_translation_setting(&lower::TEST_LIST_WORD_ROOT, Some(words), || {
                            build_view_cs(kind, true, false, &[], true, |l| {
                                assert_eq!(l.promoted_cbvs.len(), 1, "{:?}", l.promoted_cbvs);
                                let roots: Vec<_> = l.user_data.iter().filter(word).map(|u| (u.slot, u.dword)).collect();
                                assert_eq!(roots.contains(&(1, 8)), words, "the promoted place keeps its word: {roots:?}");
                                assert_eq!(l.root_srvs.contains(&super::super::SLOT_TABLES), !words, "{:?}", l.root_srvs);
                            })
                        })
                    })
                });
                made.push((srv, shader));
            }
        }
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = match device(true) {
            Ok(host) => host,
            Err(e) => {
                eprintln!("no SM 6.6 WARP device ({e}); skipped");
                return;
            }
        };
        let view = SrvView { start: 256, bytes: 512 };
        let value = |offset: u32| 0xA500_0000 | (view.start as u32 + offset) / 4;
        for (srv, shader) in &made {
            // Every dword the program stores, by its byte and whether the promoted view gives it.
            let dwords: Vec<(u32, bool)> = SRV_READS
                .iter()
                .flat_map(|&(count, offset)| (0..count).map(move |k| (offset + 4 * k, true)))
                .chain(MIXED_READS.iter().map(|&(_, offset)| (u32::from(offset), !srv)))
                .collect();
            // A read is known by its first byte.
            let mut places: std::collections::BTreeSet<u32> = SRV_READS.iter().map(|r| r.1).collect();
            if !srv {
                places.extend(MIXED_READS.iter().map(|r| u32::from(r.1)));
            }
            let (out, read) = run_bound(&host, shader, view, true, false).unwrap_or_else(|e| panic!("srv {srv}: {e}"));
            assert_eq!(out, dwords.iter().map(|d| value(d.0)).collect::<Vec<_>>(), "srv {srv}");
            assert!(read.iter().all(|r| r.same() && r.raw == value(r.offset)), "srv {srv}: {read:?}");
            assert!(read.iter().all(|r| (r.table, r.dword, r.srv) == (1, 8, *srv)), "srv {srv}: {read:?}");
            assert_eq!(read.iter().map(|r| r.offset).collect::<std::collections::BTreeSet<_>>(), places, "srv {srv}");
            let (out, read) = run_bound(&host, shader, view, true, true).unwrap_or_else(|e| panic!("srv {srv}: {e}"));
            let got: Vec<u32> = dwords.iter().map(|&(o, promoted)| value(o) ^ u32::from(promoted && o == STALE)).collect();
            assert_eq!(out, got, "srv {srv}: the promoted view's own answer goes on");
            let differ: Vec<_> = read.iter().filter(|r| !r.same()).map(|r| (r.offset, r.constant, r.raw)).collect();
            assert_eq!(differ, [(STALE, value(STALE) ^ 1, value(STALE))], "srv {srv}: {read:?}");
        }
    }

    /// `LARP_PROMOTE_TABLE_SRV_CB` (`lower::plan_promoted_cbvs`, `draw.rs`
    /// `promoted_srv`): a table buffer SRV read only by scalar buffer loads
    /// at fixed offsets is promoted to `b128` and read through the constant
    /// cache, and on WARP (CPU only: never the card) it reads, byte for
    /// byte, what the raw view through the table's list read, for views in
    /// place (on 256 bytes, all reads within it), copied (not on 256
    /// bytes), with zeros past the view's end (reads past it, the copy
    /// path) and past the buffer's end, and a null view; and both what the
    /// console's range check gives (zero at and past the view's end).
    #[test]
    fn a_scalar_read_table_srv_promoted_reads_what_its_raw_view_read() {
        if !super::super::promote_table_cbv() {
            return;
        }
        let base = super::super::PROMOTED_CBV_BASE;
        let srv = super::super::PROMOTED_SRV;
        let raw = build_srv_cs(false, false, &[], |l| {
            assert!(l.promoted_cbvs.is_empty(), "switch off: {:?}", l.promoted_cbvs);
        });
        assert!(raw.root_srvs.contains(&super::super::SLOT_SHIFTS), "the raw path adds the view's shift");
        assert!(!raw.root_cbvs.contains(&super::super::PROMOTED_CBV_BASE));
        let promoted = build_srv_cs(true, false, &[], |l| {
            assert_eq!(l.promoted_cbvs, [(base, 1, 8 | srv)], "promoted: (register, table, dword | PROMOTED_SRV)");
            assert_eq!(l.promotion_eligible, [0, 1]);
        });
        assert!(promoted.root_cbvs.contains(&base));
        let reach = promoted.constant_reads.iter().find(|r| (r.0, r.1) == (1, 8)).map(|r| (r.2, r.3));
        assert_eq!(reach, Some((256, 0)), "the reach of its fixed reads, none computed");
        let views = [
            // On 256 bytes, every read within the view: in place.
            SrvView { start: 256, bytes: 512 },
            // On 256 bytes, reads past the view's end: copied with zeros.
            SrvView { start: 256, bytes: 60 },
            // Not on 256 bytes (and a shift of 4): copied.
            SrvView { start: 256 + 20, bytes: 400 },
            // Not on 256 bytes, reads past the end: copied with zeros.
            SrvView { start: 256 + 20, bytes: 60 },
            // Past the buffer's end (the raw view is cut there): 40 bytes, then zeros.
            SrvView { start: SRV_DATA - 40, bytes: 400 },
            // A null view: zeros.
            SrvView { start: 0, bytes: 0 },
        ];
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = match device(true) {
            Ok(host) => host,
            Err(e) => {
                eprintln!("no SM 6.6 WARP device ({e}); skipped");
                return;
            }
        };
        for view in views {
            let off = run_srv(&host, &raw, view).unwrap_or_else(|e| panic!("raw, {view:?}: {e}"));
            let on = run_srv(&host, &promoted, view).unwrap_or_else(|e| panic!("promoted, {view:?}: {e}"));
            // The console's range check: a dword at or past the view's end (or the buffer's) is 0.
            let shows = view.bytes.min(SRV_DATA.saturating_sub(view.start));
            let model: Vec<u32> = SRV_READS
                .iter()
                .flat_map(|&(count, offset)| (0..count).map(move |k| u64::from(offset + 4 * k)))
                .map(|o| if o + 4 <= shows { 0xA500_0000 | ((view.start + o) / 4) as u32 } else { 0 })
                .collect();
            assert_eq!(off, model, "raw view, {view:?}");
            assert_eq!(on, off, "promoted against raw, {view:?}");
        }
    }

    /// `LARP_PROMOTE_BY_CHAIN`: a shader resource view the program also reads at offsets it
    /// computes and by vector loads, which without the switch is not promoted, is promoted for
    /// its scalar loads at fixed offsets; the other loads go through the table's list as before.
    /// On WARP it stores what the raw path stored, for the views of the test above.
    #[test]
    fn a_table_srv_read_both_ways_is_promoted_for_the_reads_it_serves() {
        if !super::super::promote_table_cbv() {
            return;
        }
        let base = super::super::PROMOTED_CBV_BASE;
        let srv = super::super::PROMOTED_SRV;
        let by_chain = |on: bool, words: bool, check: &dyn Fn(&lower::Lowered)| {
            crate::with_translation_setting(&lower::TEST_BY_CHAIN, Some(on), || {
                crate::with_translation_setting(&lower::TEST_LIST_WORD_ROOT, Some(words), || {
                    build_mixed_cs(true, false, &[], true, check)
                })
            })
        };
        let raw = by_chain(false, false, &|l| {
            assert!(l.promoted_cbvs.is_empty(), "read both ways: {:?}", l.promoted_cbvs);
            assert_eq!(l.promotion_eligible, [0, 0]);
        });
        let word = |u: &&super::super::UserData| u.root == RootType::Other(crate::emit::USER_LIST_WORD);
        let mut chained = Vec::new();
        for words in [false, true] {
            let s = by_chain(true, words, &|l| {
                assert_eq!(l.promoted_cbvs, [(base, 1, 8 | srv)]);
                assert_eq!(l.promotion_eligible, [0, 1]);
                // the other loads take the entry's word: from the list, or as a root constant
                let roots: Vec<_> = l.user_data.iter().filter(word).map(|u| (u.slot, u.dword)).collect();
                assert_eq!(roots.contains(&(1, 8)), words, "{roots:?}");
                assert_eq!(l.root_srvs.contains(&super::super::SLOT_TABLES), !words, "{:?}", l.root_srvs);
            });
            let reach = s.constant_reads.iter().find(|r| (r.0, r.1) == (1, 8)).map(|r| (r.2, r.3));
            assert_eq!(reach, Some((256, 0)), "the reach of the reads it serves alone");
            chained.push(s);
        }
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = match device(true) {
            Ok(host) => host,
            Err(e) => {
                eprintln!("no SM 6.6 WARP device ({e}); skipped");
                return;
            }
        };
        for view in [
            SrvView { start: 256, bytes: 512 },
            SrvView { start: 256, bytes: 60 },
            SrvView { start: 256 + 20, bytes: 400 },
            SrvView { start: 256 + 20, bytes: 60 },
            SrvView { start: SRV_DATA - 40, bytes: 400 },
            SrvView { start: 0, bytes: 0 },
        ] {
            let shows = view.bytes.min(SRV_DATA.saturating_sub(view.start));
            let model: Vec<u32> = SRV_READS
                .iter()
                .flat_map(|&(count, offset)| (0..count).map(move |k| u64::from(offset + 4 * k)))
                .chain(MIXED_READS.iter().map(|&(_, offset)| u64::from(offset)))
                .map(|o| if o + 4 <= shows { 0xA500_0000 | ((view.start + o) / 4) as u32 } else { 0 })
                .collect();
            let off = run_mixed(&host, &raw, view, true).unwrap_or_else(|e| panic!("raw, {view:?}: {e}"));
            assert_eq!(off, model, "raw view, {view:?}");
            for s in &chained {
                let on = run_mixed(&host, s, view, true).unwrap_or_else(|e| panic!("by chain, {view:?}: {e}"));
                assert_eq!(on, off, "promoted for its fixed reads against raw, {view:?}");
            }
        }
    }

    /// `LARP_PROMOTE_BY_CHAIN` changes nothing of a program whose places are few enough and have
    /// no other use: the same views in the same registers, and so the same translation.
    #[test]
    fn by_chain_is_the_same_translation_where_there_is_nothing_to_choose() {
        if !super::super::promote_table_cbv() {
            return;
        }
        let made = |on| crate::with_translation_setting(&lower::TEST_BY_CHAIN, Some(on), || build_srv_cs(true, true, &[], |_| {}));
        assert_eq!(made(true).dxil, made(false).dxil);
    }

    /// `LARP_LANE_CONSTANTS_RAW`: the vector loads of a promoted constant view go through the
    /// table's list, as where it is not promoted, and its other reads, those at an offset the
    /// code computes too, stay on the root constant view; a view read by such loads alone is not
    /// promoted. On WARP the program stores the same either way.
    #[test]
    fn vector_loads_of_a_promoted_constant_view_go_back_to_its_table() {
        if !super::super::promote_table_cbv() {
            return;
        }
        let base = super::super::PROMOTED_CBV_BASE;
        let word = |u: &&super::super::UserData| u.root == RootType::Other(crate::emit::USER_LIST_WORD);
        let made = |raw: bool, words: bool| {
            crate::with_translation_setting(&lower::TEST_LANE_RAW, Some(raw), || {
                crate::with_translation_setting(&lower::TEST_LIST_WORD_ROOT, Some(words), || {
                    build_view_cs(ResourceType::Cbv, false, false, &[], true, |l| {
                        assert_eq!(l.promoted_cbvs, [(base, 1, 8)], "raw {raw}, words {words}");
                        // the place has a word of its own for the loads that go through its table
                        let roots: Vec<_> = l.user_data.iter().filter(word).map(|u| (u.slot, u.dword)).collect();
                        assert_eq!(roots.contains(&(1, 8)), raw && words, "raw {raw}, words {words}: {roots:?}");
                    })
                })
            })
        };
        let shaders = [made(false, true), made(true, false), made(true, true)];
        assert_ne!(shaders[0].dxil, shaders[2].dxil);
        // A view with nothing but such loads: byte 16 into v0.
        let mut body = s_load_dwordx4_off(12, 4, 8 * 4).to_vec();
        body.push(vop1(0x001, 5, 0x80 + 16));
        body.extend(buffer_load_dword_at(0, 5, 12));
        for raw in [false, true] {
            crate::with_translation_setting(&lower::TEST_LANE_RAW, Some(raw), || {
                build_cs_used(&body, false, Some((ResourceType::Cbv, 8)), |l| {
                    assert_eq!(l.promoted_cbvs.is_empty(), raw, "raw {raw}: {:?}", l.promoted_cbvs);
                })
            });
        }
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = match device(true) {
            Ok(host) => host,
            Err(e) => {
                eprintln!("no SM 6.6 WARP device ({e}); skipped");
                return;
            }
        };
        for view in [SrvView { start: 256, bytes: 512 }, SrvView { start: 256 + 32, bytes: 400 }] {
            let model: Vec<u32> = SRV_READS
                .iter()
                .flat_map(|&(count, offset)| (0..count).map(move |k| offset + 4 * k))
                .chain(MIXED_READS.iter().map(|&(_, offset)| u32::from(offset)))
                .map(|o| 0xA500_0000 | (view.start as u32 + o) / 4)
                .collect();
            for (k, s) in shaders.iter().enumerate() {
                let out = run_mixed(&host, s, view, true).unwrap_or_else(|e| panic!("{k}, {view:?}: {e}"));
                assert_eq!(out, model, "{k}, {view:?}");
            }
        }
    }

    /// `LARP_PROMOTE_TABLE_SRV_CB` (and `LARP_PROMOTE_ROOM_EXACT`) with
    /// `LARP_LIST_WORD_ROOT`: in the one program, the shader resource view
    /// read only by fixed scalar buffer loads becomes a root CBV and the
    /// output view, loaded at a fixed table place, a list word read as a
    /// root constant; the promoted place is never also a list word. On
    /// WARP it stores what the raw path stored.
    #[test]
    fn a_promoted_srv_and_a_list_word_in_one_program() {
        if !super::super::promote_table_cbv() {
            return;
        }
        let base = super::super::PROMOTED_CBV_BASE;
        let srv = super::super::PROMOTED_SRV;
        let word = |u: &&super::super::UserData| u.root == RootType::Other(crate::emit::USER_LIST_WORD);
        let raw = build_srv_cs(false, false, &[], |_| {});
        let mut both = Vec::new();
        for room_exact in [false, true] {
            let s = crate::with_translation_setting(&lower::TEST_LIST_WORD_ROOT, Some(true), || {
                build_srv_cs(true, room_exact, &[], |l| {
                    assert_eq!(l.promoted_cbvs, [(base, 1, 8 | srv)], "room exact {room_exact}: the view promoted");
                    let words: Vec<_> = l.user_data.iter().filter(word).map(|u| (u.slot, u.dword)).collect();
                    assert_eq!(words, [(1, 0)], "room exact {room_exact}: the output view's word only, not the promoted place");
                })
            });
            assert!(s.root_cbvs.contains(&base));
            assert!(s.root_dwords() <= 60, "room exact {room_exact}: {}", s.root_dwords());
            both.push(s);
        }
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = match device(true) {
            Ok(host) => host,
            Err(e) => {
                eprintln!("no SM 6.6 WARP device ({e}); skipped");
                return;
            }
        };
        for view in [SrvView { start: 256, bytes: 512 }, SrvView { start: 256 + 20, bytes: 60 }, SrvView { start: 0, bytes: 0 }] {
            let off = run_srv(&host, &raw, view).unwrap_or_else(|e| panic!("raw, {view:?}: {e}"));
            for s in &both {
                let on = run_srv(&host, s, view).unwrap_or_else(|e| panic!("both, {view:?}: {e}"));
                assert_eq!(on, off, "promoted view and list word against raw, {view:?}");
            }
        }
    }

    /// `LARP_PROMOTE_ROOM_EXACT`: where the planner's estimate of the fixed
    /// dwords leaves no room (here 14 root views of the title's layout
    /// the program never reads, as the mesh programs' heap pointers in
    /// user data 15 and 16 are counted), nothing is promoted; with the
    /// switch the stage's real cost decides, and it holds the promotion.
    #[test]
    fn room_exact_promotes_where_the_estimate_left_no_room() {
        if !super::super::promote_table_cbv() {
            return;
        }
        let unread: Vec<RootParam> = (0..14u8)
            .map(|k| RootParam {
                root: RootType::Descriptor,
                table_offset_dwords: 0,
                sgprs: 2,
                base_register: u32::from(k),
                user_data: 6 + 2 * k,
                slot: 2 + k,
            })
            .collect();
        let estimated = build_srv_cs(true, false, &unread, |l| {
            assert!(l.promoted_cbvs.is_empty(), "the estimate: no room, {:?}", l.promoted_cbvs);
            // Left to its table for the room, and counted so.
            assert_eq!(l.promotion_eligible, [0, 1]);
        });
        let exact = build_srv_cs(true, true, &unread, |l| {
            assert_eq!(l.promoted_cbvs.len(), 1, "exact room: {:?}", l.promoted_cbvs);
        });
        assert!(exact.root_dwords() <= 60, "within the compute stage's share: {}", exact.root_dwords());
        assert!(estimated.root_dwords() <= 60);
    }

    pub(in crate::emit) fn device(warp: bool) -> Result<Host, String> {
        let err = |e: windows::core::Error| e.message().to_string();
        // SAFETY: plain D3D12/DXGI calls with valid out pointers.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).map_err(err)?;
            let mut device: Option<ID3D12Device> = None;
            if warp {
                let adapter: IDXGIAdapter = factory.EnumWarpAdapter().map_err(err)?;
                D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).map_err(err)?;
            } else {
                D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).map_err(err)?;
                if let Some(made) = &device
                    && let Ok(adapter) = factory.EnumAdapterByLuid::<IDXGIAdapter1>(made.GetAdapterLuid())
                    && let Ok(desc) = adapter.GetDesc1()
                    && (desc.Flags & 2 != 0 || (desc.VendorId == 0x1414 && desc.DeviceId == 0x8c))
                {
                    return Err("the default device is the software adapter".to_owned());
                }
            }
            let device = device.ok_or("no device")?;
            let mut sm = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL_6_6 };
            device
                .CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, (&raw mut sm).cast(), size_of_val(&sm) as u32)
                .map_err(err)?;
            if sm.HighestShaderModel.0 < D3D_SHADER_MODEL_6_6.0 {
                return Err(format!("SM {:#x} only", sm.HighestShaderModel.0));
            }
            Ok(Host { device })
        }
    }

    /// The name of the adapter `host`'s device is on ("?" where it cannot be asked). The
    /// system's default adapter is what [`device`] takes: on a laptop it can be the processor's.
    pub(in crate::emit) fn adapter_name(host: &Host) -> String {
        // SAFETY: plain DXGI calls.
        let desc = unsafe {
            CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
                .and_then(|f| f.EnumAdapterByLuid::<IDXGIAdapter1>(host.device.GetAdapterLuid()))
                .and_then(|a| a.GetDesc1())
        };
        match desc {
            Ok(d) => String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_owned(),
            Err(_) => "?".to_owned(),
        }
    }

    pub(in crate::emit) fn buffer(device: &ID3D12Device, bytes: u64, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let props = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: if heap == D3D12_HEAP_TYPE_DEFAULT {
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
            } else {
                D3D12_RESOURCE_FLAG_NONE
            },
            ..Default::default()
        };
        let mut r: Option<ID3D12Resource> = None;
        // SAFETY: valid descriptions and out pointer.
        unsafe { device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r) }
            .expect("CreateCommittedResource");
        r.expect("a buffer")
    }

    pub(in crate::emit) fn transition(r: &ID3D12Resource, from: D3D12_RESOURCE_STATES, to: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
        D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    // SAFETY: a borrowed pointer the barrier never releases.
                    pResource: unsafe { std::mem::transmute_copy(r) },
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: from,
                    StateAfter: to,
                }),
            },
        }
    }

    /// What the view heap holds besides the raw view of the buffer at slot
    /// 0: at `slot`, a typed view of `format` of 4 elements, and the host's
    /// table of strides by slot ([`super::super::SLOT_STRIDES`]) its
    /// `stride` there. An unordered view of the buffer from byte 64 (for
    /// stores; the translation reads a view the program picks from the heap
    /// and does not write as a shader resource), or with `read` a shader
    /// resource view of other memory whose first two dwords are those.
    #[derive(Clone, Copy)]
    pub(in crate::emit) struct Typed {
        slot: u32,
        format: DXGI_FORMAT,
        stride: u32,
        read: Option<[u32; 2]>,
    }

    /// Runs `shader` once per case (the case in its root constants) on
    /// `host`; the dword it stores, per case. The table's list (t252), the
    /// shifts (t253) and every other root view the translation declares
    /// read zeros (the table's descriptor is the raw view at heap slot 0),
    /// but the table of strides, which holds `typed`'s.
    pub(in crate::emit) fn run(host: &Host, shader: &HostShader, cases: &[[u32; 4]], typed: Option<Typed>) -> Result<Vec<u32>, String> {
        let (root, pso) = host.compute_pipeline(shader)?;
        let device = &host.device;
        let n = cases.len() as u64;
        // SAFETY: D3D12 calls on live objects with valid descriptions; the
        // list's resources outlive its execution (waited for below).
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;
            let alloc: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(|e| e.to_string())?;
            let list: ID3D12GraphicsCommandList = device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None)
                .map_err(|e| e.to_string())?;
            let target = buffer(device, 256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let zeros = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            let back = buffer(device, 4 * n.max(1), D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 16,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| e.to_string())?;
            let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        FirstElement: 0,
                        NumElements: 64,
                        Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                        ..Default::default()
                    },
                },
            };
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let cpu = heap.GetCPUDescriptorHandleForHeapStart();
            device.CreateUnorderedAccessView(&target, None, Some(&uav), cpu);
            for k in 1..16 {
                let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + k * step };
                device.CreateUnorderedAccessView(&target, None, Some(&uav), at);
            }
            let strides = buffer(device, 1 << 16, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut p = std::ptr::null_mut();
            strides.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
            std::ptr::write_bytes(p.cast::<u8>(), 0, 1 << 16);
            let mut _source = None;
            if let Some(t) = typed {
                p.cast::<u32>().add(t.slot as usize).write(t.stride);
                let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + t.slot as usize * step };
                match t.read {
                    None => {
                        let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                            Format: t.format,
                            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                                Buffer: D3D12_BUFFER_UAV { FirstElement: 8, NumElements: 4, ..Default::default() },
                            },
                        };
                        device.CreateUnorderedAccessView(&target, None, Some(&view), at);
                    }
                    Some(words) => {
                        let b = buffer(device, 256, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                        let mut q = std::ptr::null_mut();
                        b.Map(0, None, Some(&mut q)).map_err(|e| e.to_string())?;
                        std::ptr::write_bytes(q.cast::<u8>(), 0, 256);
                        std::ptr::copy_nonoverlapping(words.as_ptr(), q.cast::<u32>(), 2);
                        b.Unmap(0, None);
                        let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                            Format: t.format,
                            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                                Buffer: D3D12_BUFFER_SRV { FirstElement: 0, NumElements: 4, ..Default::default() },
                            },
                        };
                        device.CreateShaderResourceView(&b, Some(&view), at);
                        _source = Some(b);
                    }
                }
            }
            strides.Unmap(0, None);
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            list.SetComputeRootSignature(&root);
            list.SetPipelineState(&pso);
            // Root views after the user data, by slot then kind, as
            // `Host::root_signature_for` declares them.
            let mut views: Vec<(u8, u8)> = shader
                .root_cbvs
                .iter()
                .map(|&r| (r, 0))
                .chain(shader.root_srvs.iter().map(|&r| (r, 1)))
                .chain(shader.root_uavs.iter().map(|&r| (r, 2)))
                .collect();
            views.sort_unstable();
            views.dedup();
            let zero_va = zeros.GetGPUVirtualAddress();
            let mut scratch = Vec::new();
            for (k, &(slot, kind)) in views.iter().enumerate() {
                let param = 1 + k as u32;
                match kind {
                    0 => list.SetComputeRootConstantBufferView(param, zero_va),
                    1 if slot == super::super::SLOT_STRIDES => {
                        list.SetComputeRootShaderResourceView(param, strides.GetGPUVirtualAddress())
                    }
                    1 => list.SetComputeRootShaderResourceView(param, zero_va),
                    _ => {
                        let b = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                        list.SetComputeRootUnorderedAccessView(param, b.GetGPUVirtualAddress());
                        scratch.push(b);
                    }
                }
            }
            let dwords = shader.user_data_dwords().max(1) as usize;
            for (i, case) in cases.iter().enumerate() {
                let mut ud = vec![0u32; dwords];
                for u in &shader.user_data {
                    ud[u.index as usize] = match (u.root, u.slot) {
                        (RootType::Constants, 0) => case[u.dword as usize],
                        (RootType::Table, 1) | (RootType::ResourceHeap, 2) => 0,
                        (RootType::Other(crate::emit::USER_ZERO), 0) => 0,
                        // (a list word read as a root constant, `LARP_LIST_WORD_ROOT`: the word the
                        // table's list holds; here the list is the zero buffer, so 0, as the host gives)
                        (RootType::Other(crate::emit::USER_LIST_WORD), _) => 0,
                        other => return Err(format!("unexpected user data {other:?}")),
                    };
                }
                list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
                list.Dispatch(1, 1, 1);
                list.ResourceBarrier(&[transition(
                    &target,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )]);
                list.CopyBufferRegion(&back, 4 * i as u64, &target, 0, 4);
                list.ResourceBarrier(&[transition(
                    &target,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                )]);
            }
            list.Close().map_err(|e| e.to_string())?;
            queue.ExecuteCommandLists(&[Some(list.cast().map_err(|e| e.to_string())?)]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(|e| e.to_string())?;
            queue.Signal(&fence, 1).map_err(|e| e.to_string())?;
            let start = std::time::Instant::now();
            while fence.GetCompletedValue() < 1 {
                if let Err(e) = device.GetDeviceRemovedReason() {
                    return Err(format!("device removed: {e}"));
                }
                if start.elapsed().as_secs() > 60 {
                    return Err("the dispatches did not complete".to_owned());
                }
                std::thread::yield_now();
            }
            let mut p = std::ptr::null_mut();
            back.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
            let out = std::slice::from_raw_parts(p.cast::<u32>(), cases.len()).to_vec();
            back.Unmap(0, None);
            Ok(out)
        }
    }

    /// [`run`] on the hardware adapter and WARP (those there are), checking
    /// each result with `check(backend, case, result)`.
    fn run_cases(shader: &HostShader, cases: &[[u32; 4]], check: impl FnMut(&str, [u32; 4], u32)) {
        run_cases_with(shader, cases, None, check);
    }

    /// [`run_cases`] with a typed view in the heap ([`Typed`]).
    fn run_cases_with(
        shader: &HostShader,
        cases: &[[u32; 4]],
        typed: Option<Typed>,
        mut check: impl FnMut(&str, [u32; 4], u32),
    ) {
        let _one = super::super::host::GPU_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ran = 0;
        for (label, warp) in [("hardware", false), ("warp", true)] {
            let host = match device(warp) {
                Ok(host) => host,
                Err(e) => {
                    eprintln!("no SM 6.6 {label} device ({e}); skipped");
                    continue;
                }
            };
            let got = run(&host, shader, cases, typed).unwrap_or_else(|e| panic!("{label}: {e}"));
            for (case, got) in cases.iter().zip(got) {
                check(label, *case, got);
            }
            ran += 1;
        }
        assert!(ran > 0, "no SM 6.6 device");
    }

    /// Codes of the normalized formats sampled below: every code of up to
    /// 10 bits; for 16 bits a stride, the RX 6700 XT's division misses
    /// (257, 261, ...) and the ends.
    fn normalized_codes(bits: u32) -> Vec<u32> {
        if bits <= 10 {
            return (0..1 << bits).collect();
        }
        let edges = [1, 2, 3, 255, 256, 257, 261, 265, 269, 511, 512, 1000, 0x7FFF, 0x8000, 0x8001, 0xFFFE, 0xFFFF];
        (0..=0xFFFF).step_by(257).chain(edges).collect()
    }

    /// A normalized format's ends load as exactly 1.0 and -1.0, the signed
    /// formats' two lowest codes both -1.0.
    #[test]
    fn normalized_buffer_formats_load_their_ends_exactly() {
        // tbuffer_load_format_x; (format, dword stored, value loaded).
        let cases: &[(u8, u32, f32)] = &[
            (1, 0xFF, 1.0),   // 8_UNORM
            (7, 0xFFFF, 1.0), // 16_UNORM
            (2, 0x7F, 1.0),   // 8_SNORM: the top, the one above the lowest, the lowest
            (2, 0x81, -1.0),
            (2, 0x80, -1.0),
            (8, 0x7FFF, 1.0), // 16_SNORM
            (8, 0x8001, -1.0),
            (8, 0x8000, -1.0),
        ];
        for &(format, stored, want) in cases {
            let shader = tbuffer_load_of_v1(0, format);
            run_cases(&shader, &[[stored, 0, 0, 0]], |backend, _, got| {
                assert_eq!(got, want.to_bits(), "{backend}: format {format} of {stored:#x} = {got:#010x}, want {want}");
            });
        }
    }

    /// Every normalized code loads as the float nearest its exact quotient,
    /// as the console's buffer unit converts it, not as the host divides:
    /// unsigned and signed, 8, 10 (the x channel of 2_10_10_10) and 16
    /// bits, the signed formats' two lowest codes -1.0.
    #[test]
    fn normalized_buffer_formats_load_correctly_rounded_quotients() {
        // (format, bits, signed): 8_UNORM, 16_UNORM, 8_SNORM, 16_SNORM,
        // 2_10_10_10_UNORM and _SNORM.
        for (format, bits, signed) in [(1u8, 8u32, false), (7, 16, false), (2, 8, true), (8, 16, true), (50, 10, false), (51, 10, true)] {
            let shader = tbuffer_load_of_v1(0, format);
            let cases: Vec<[u32; 4]> = normalized_codes(bits).iter().map(|&a| [a, 0, 0, 0]).collect();
            run_cases(&shader, &cases, |backend, [a, ..], got| {
                // The magnitude's nearest quotient, its sign; the ends 1.0
                // and -1.0 (and the lowest code -1.0 too).
                let (m, d, negative) = if signed {
                    let top = (1i32 << (bits - 1)) - 1;
                    let s = (((a << (32 - bits)) as i32) >> (32 - bits)).max(-top);
                    (s.unsigned_abs(), top as u32, s < 0)
                } else {
                    (a, (1u32 << bits) - 1, false)
                };
                let q = if m == d { 1.0f32.to_bits() } else { super::nearest(m, d) };
                let want = if negative { q | 0x8000_0000 } else { q };
                let sign = if signed { "signed" } else { "unsigned" };
                assert_eq!(got, want, "{backend}: {bits}-bit {sign} normalized {a:#x} loads as {got:#010x}, want {want:#010x}");
            });
        }
    }

    /// `LARP_SHORT_RECIPES=norm`: the same loads in the short form are valid ([`build_valu_cs`]
    /// asks `dxil.dll`) and shorter, in every normalized format of up to 16 bits a channel. Their
    /// bits lean on a multiply-add that rounds once, which WARP's does not: `lower.rs`'
    /// `short_recipe_tests` has them, and the card test below.
    #[test]
    fn normalized_buffer_formats_in_the_short_form_are_valid_and_shorter() {
        use super::super::{recipe, with_short_recipes};
        for format in [1u8, 2, 7, 8, 50, 51] {
            let made = |mask: u32| {
                let (_, listed) = super::super::with_listing(|| with_short_recipes(mask, || tbuffer_load_of_v1(0, format)));
                listed.map_or(0, |(_, kinds, _)| kinds.values().sum::<usize>())
            };
            let (off, on) = (made(recipe::ALL & !recipe::NORM), made(recipe::NORM));
            assert!(on < off, "format {format}: {on} instructions, {off} as it stands");
            println!("format {format}: {off} instructions as it stands, {on} short");
        }
    }

    /// `LARP_SHORT_RECIPES` on the card: the dword the long form gives, for every code of the
    /// normalized formats and for hard and spread inputs of the other three. The short forms lean
    /// on what this maker's multiply-add, quotient and conversion give, so each card and driver
    /// has to be asked before the switch is turned on.
    #[test]
    #[ignore = "requires a NVIDIA card; no title"]
    fn the_short_recipes_give_the_long_forms_dwords_on_the_card() {
        use super::super::{recipe, with_short_recipes};
        const V_MOV: u16 = 0x01;
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(false).expect("a hardware SM 6.6 device");
        let card = adapter_name(&host);
        assert!(card.contains("NVIDIA"), "the default adapter is {card}, not the card asked about");
        let mut x = 0x5EED_2312u64;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 16) as u32
        };
        // the halves' ends and midpoints, infinities, NaNs, denormals and the title's own divisor;
        // then any bits, and exponents about the halves' range
        let mut floats: Vec<u32> = vec![
            0, 0x7F80_0000, 0x8000_0000, 0xFF80_0000, 0x7FC0_0000, 0xFFC0_0001, 0x7F80_0001, 0x7FFF_FFFF, 1, 0x007F_FFFF,
            0x0080_0000, 0x7F7F_FFFF, 0xFF7F_FFFF, 0x477F_E000, 0x477F_EFFF, 0x477F_F000, 0x4780_0000, 0x3300_0000,
            0x3300_0001, 0x3380_0000, 0x387F_C000, 0x387F_DFFF, 0x387F_E000, 0x387F_F000, 0x3880_0000, 0x3F80_1000,
            0x3F80_3000, 0xBF80_1001, 0x4476_0000, 0x3FFF_FFFF, 0x7E80_0000, 0x7E00_0000,
        ];
        floats.extend((0..24576).map(|i| {
            let r = next();
            if i % 4 == 0 { r } else { r & 0x807F_FFFF | (100 + (r >> 8) % 50) << 23 }
        }));
        // (each beside the next: 0 * infinity among the products)
        let pairs: Vec<[u32; 4]> = floats.windows(2).map(|w| [w[0], w[1], 0, 0]).collect();
        let v = vgpr;
        let vop2 = |op: u32, vdst: u32, src0: u16, vsrc1: u32| op << 25 | vdst << 17 | vsrc1 << 9 | u32::from(src0);
        let mut programs: Vec<(String, u32, Vec<u32>, Vec<[u32; 4]>)> = vec![
            // v6 = rcp(v1); v5 = ceil(v6), which has the reciprocal corrected; v0 = v6
            ("rcp".into(), recipe::RCP, vec![vop1(0x2A, 6, v(1)), vop1(0x22, 5, v(6)), vop1(V_MOV, 0, v(6))], pairs.clone()),
            // v_cvt_pkrtz_b32_f16 v0, v1, v2
            ("rtz".into(), recipe::RTZ, vec![vop2(0x2F, 0, v(1), 2)], pairs.clone()),
            // v0 = v_cvt_f16_f32(v1); and of v1 * v2
            ("rne".into(), recipe::RNE, vec![vop1(V_MOV, 0, 128), vop1(0x0A, 0, v(1))], pairs.clone()),
            ("rne of a product".into(), recipe::RNE, vec![vop2(0x08, 5, v(1), 2), vop1(V_MOV, 0, 128), vop1(0x0A, 0, v(5))], pairs),
        ];
        for (format, bits) in [(1u8, 8u32), (2, 8), (7, 16), (8, 16), (50, 10), (51, 10)] {
            let mut body = buffer_store_dword(1, 8, 0).to_vec();
            body.extend(mtbuf(0, 0, 8, format));
            programs.push((format!("norm, format {format}"), recipe::NORM, body, (0..1u32 << bits).map(|a| [a, 0, 0, 0]).collect()));
        }
        let mut wrong = Vec::new();
        for (name, which, body, cases) in &programs {
            let long = with_short_recipes(0, || build_valu_cs(body));
            let short = with_short_recipes(*which, || build_valu_cs(body));
            assert_ne!(short.dxil, long.dxil, "{name}: the short form is not written");
            let want = run(&host, &long, cases, None).unwrap_or_else(|e| panic!("{name}, long: {e}"));
            let got = run(&host, &short, cases, None).unwrap_or_else(|e| panic!("{name}, short: {e}"));
            let before = wrong.len();
            for ((case, got), want) in cases.iter().zip(got).zip(want) {
                if got != want {
                    wrong.push(format!("{name}: {:08x?}: {got:#010x}, the long form gives {want:#010x}", &case[..2]));
                }
            }
            println!("{name}: {} cases, {} different", cases.len(), wrong.len() - before);
        }
        assert!(wrong.is_empty(), "{} different, first:\n{}", wrong.len(), wrong[..wrong.len().min(20)].join("\n"));
    }

    /// A title truncates `x * (2^n - 1)` back to the code it stored (a
    /// material index read from a vertex colour's alpha, as
    /// `v_mul_legacy_f32` by 255.0 then `v_cvt_u32_f32`): every code comes
    /// back as itself, which a quotient one ulp low breaks.
    #[test]
    fn normalized_codes_truncate_back_to_themselves() {
        for (format, bits) in [(1u8, 8u32), (7, 16)] {
            let scale = (((1u32 << bits) - 1) as f32).to_bits();
            let mut body = buffer_store_dword(1, 8, 0).to_vec();
            body.extend(mtbuf(0, 0, 8, format));
            // v_mul_legacy_f32 v0, literal, v0; v_cvt_u32_f32 v0, v0.
            body.extend([0x07 << 25 | 0xFF, scale]);
            body.push(vop1(0x07, 0, vgpr(0)));
            let shader = build_valu_cs(&body);
            let cases: Vec<[u32; 4]> = normalized_codes(bits).iter().map(|&a| [a, 0, 0, 0]).collect();
            run_cases(&shader, &cases, |backend, [a, ..], got| {
                assert_eq!(got, a, "{backend}: {bits}-bit code {a} comes back as {got}");
            });
        }
    }

    /// d16 data through a typed view the program picks from the view heap,
    /// as the face network keeps its tensors (`R16G16B16A16_UINT`): stored
    /// (`buffer_store_format_d16_xyzw` at element 0 of the unordered view at
    /// slot 1, then the memory read back raw) and loaded
    /// (`buffer_load_format_d16_xyzw` of the view at slot 2), each channel's
    /// 16 bits through a view of an integer format, unsigned or signed, as
    /// they are; through a float view (`R16G16B16A16_FLOAT`) halves, as
    /// before.
    #[test]
    fn d16_data_of_integer_views_picked_from_the_heap_keeps_its_bits() {
        use super::super::{VIEW_INTEGER, VIEW_SIGNED};
        // s7 = 0, the heap address's high half; v_mov_b32 v5, 0: element 0;
        // s[12:15] the descriptor at byte s3 of the view heap.
        let program = |access: [u32; 2], out: [u32; 2]| {
            let mut body = vec![s_mov_b32(7, 0x80), vop1(0x001, 5, 128)];
            body.extend(s_load_dwordx4_at(12, 6, 3));
            body.extend(access);
            body.extend(out);
            build_cs(&body, true)
        };
        // buffer_store_format_d16_xyzw v[1:2], v5, s[12:15] idxen, then
        // buffer_load_dword v0, off, s[8:11] offset:64 / 68.
        let store = mubuf(0x87, 1, 5, 12, true, 0);
        let stores = [mubuf(0x0C, 0, 0, 8, false, 64), mubuf(0x0C, 0, 0, 8, false, 68)];
        // buffer_load_format_d16_xyzw v[6:7], v5, s[12:15] idxen, then
        // v_mov_b32 v0, v6 / v7 (and once more, for two words).
        let load = mubuf(0x83, 6, 5, 12, true, 0);
        let loads = [6, 7].map(|r| [vop1(0x001, 0, vgpr(r)), vop1(0x001, 0, vgpr(r))]);
        // (format, the table's dword, two dwords of data)
        let views = [
            (DXGI_FORMAT_R16G16B16A16_UINT, 8 | VIEW_INTEGER, [0xBEEF_1234u32, 0x8001_7FFF]),
            (DXGI_FORMAT_R16G16B16A16_SINT, 8 | VIEW_INTEGER | VIEW_SIGNED, [0xBEEF_1234, 0x8001_7FFF]),
            (DXGI_FORMAT_R16G16B16A16_FLOAT, 8, [0x4000_3C00, 0x3555_C200]),
        ];
        let mut wrong = Vec::new();
        for (format, stride, data) in views {
            for k in 0..2 {
                for (what, slot, access, out, read) in [
                    ("stored", 1u32, store, stores[k], None),
                    ("loaded", 2, load, loads[k], Some(data)),
                ] {
                    let typed = Typed { slot, format, stride, read };
                    let case = [data[0], data[1], 0, 32 * slot];
                    run_cases_with(&program(access, out), &[case], Some(typed), |backend, _, got| {
                        let want = data[k];
                        if got != want {
                            wrong.push(format!(
                                "{backend}: {format:?} ({stride:#x}), dword {k} {what}: {got:#010x}, want {want:#010x}"
                            ));
                        }
                    });
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    // Porte de larpcity/larp 9b3d8db (GPL-3.0-or-later), adaptado em 2026-12-09 para FAVELA:
    // o teste de forma do fork conta os binops do DXIL (`dxil_records`, que nao temos); aqui
    // compara o DXIL de `v_rcp_f32` com o de `v_rcp_iflag_f32` (nunca corrigido), e roda na placa.
    mod rcp_tests {
        use super::*;

        /// VOP2 `op vdst, src0, vsrc1`, the arguments in the fork's order.
        const fn vop2(op: u32, vdst: u8, vsrc1: u8, src0: u16) -> u32 {
            op << 25 | (vdst as u32) << 17 | (vsrc1 as u32) << 9 | (src0 as u32 & 0x1FF)
        }

        const V_MOV: u16 = 0x01;
        const V_CEIL: u16 = 0x22;
        const V_RCP: u16 = 0x2A;
        const V_RCP_IFLAG: u16 = 0x2B;
        /// `v6 = v6 * v2`.
        const MUL: u32 = vop2(0x08, 6, 2, vgpr(6));

        /// The rounded reciprocal, through f64 (exact: `lower.rs` `rcp_tests`).
        fn rounded(a: f32) -> u32 {
            ((1.0 / f64::from(a)) as f32).to_bits()
        }

        /// Whether `v_rcp_f32` in `body(op)` lowers as `v_rcp_iflag_f32` does there, which is
        /// never corrected: the same DXIL.
        fn plain(body: impl Fn(u16) -> Vec<u32>) -> bool {
            build_valu_cs(&body(V_RCP)).dxil == build_valu_cs(&body(V_RCP_IFLAG)).dxil
        }

        #[test]
        fn a_reciprocal_is_corrected_only_where_a_rounding_reads_it_soon() {
            let rcp = |op| vop1(op, 6, vgpr(1)); // v6 = rcp(v1)
            let ceil = vop1(V_CEIL, 0, vgpr(6)); // v0 = ceil(v6)
            let mov = vop1(V_MOV, 0, vgpr(6)); // v0 = v6
            assert!(!plain(|op| vec![rcp(op), MUL, ceil]), "ceil(x * rcp(y)) is not corrected");
            assert!(
                plain(|op| vec![rcp(op), MUL, mov]),
                "x * rcp(y) with no rounding is corrected"
            );
            assert!(plain(|op| vec![rcp(op), MUL, MUL, ceil]), "two multiplies before the ceil");
            // v6 = v6 * v2 + 0.5 (the literal follows the instruction)
            let mk = vop2(0x21, 6, 2, vgpr(6));
            assert!(!plain(|op| vec![rcp(op), mk, 0x3F00_0000, ceil]), "ceil(x * rcp(y) + k)");
            assert!(plain(|op| vec![rcp(op), mk, 0x3F00_0000, mov]), "x * rcp(y) + k, no rounding");
            // vcc = v1 > v2; v6 = vcc ? v3 : v6 around the multiply: the shape at the bug site
            let cmp = 0x7C00_0000 | 0x04 << 17 | 2 << 9 | vgpr(1) as u32;
            let sel = vop2(0x01, 6, 3, vgpr(6));
            assert!(
                !plain(|op| vec![cmp, rcp(op), sel, MUL, sel, ceil]),
                "rcp, select, mul, select, ceil"
            );
            assert!(
                plain(|op| vec![cmp, rcp(op), sel, MUL, sel, mov]),
                "rcp, select, mul, select, mov"
            );
        }

        /// On the host's card and WARP: a reciprocal a rounding reads is the rounded one
        /// (NVIDIA's own quotient is a ULP off for some divisors, 984 among them).
        #[test]
        fn a_reciprocal_a_rounding_reads_is_the_rounded_reciprocal() {
            // v6 = rcp(v1); v5 = ceil(v6), which has the reciprocal corrected; v0 = v6
            let body = [vop1(V_RCP, 6, vgpr(1)), vop1(V_CEIL, 5, vgpr(6)), vop1(V_MOV, 0, vgpr(6))];
            let mut values = vec![984.0f32, 992.0, 1000.0, 1.0, 2.0, 0.5, 3.0, 0.1, -7.3];
            values.extend((1..=256).map(|n| n as f32 * 4.0 + 1.0));
            let mut x = 0x1234_5678u32;
            for _ in 0..512 {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                let e = 1 + x % 251;
                values.push(f32::from_bits(x & 0x807F_FFFF | e << 23));
            }
            let cases: Vec<[u32; 4]> = values.iter().map(|a| [a.to_bits(), 0, 0, 0]).collect();
            let mut wrong = Vec::new();
            run_cases(&build_valu_cs(&body), &cases, |backend, case, got| {
                let a = f32::from_bits(case[0]);
                let want = rounded(a);
                if got != want {
                    wrong.push(format!("{backend}: 1/{a:e}: {got:#010x}, want {want:#010x}"));
                }
            });
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        }

        /// The title's `ceil(w * rcp(w / 2))` is 2 at every even width (it gave 3 at 1968 on
        /// NVIDIA).
        #[test]
        fn the_ceil_of_a_width_by_the_reciprocal_of_its_half_is_two() {
            // v6 = rcp(v1); v6 = v6 * v2; v0 = ceil(v6)
            let body = [vop1(V_RCP, 6, vgpr(1)), MUL, vop1(V_CEIL, 0, vgpr(6))];
            let cases: Vec<[u32; 4]> = (1..=2048u32)
                .map(|half| [(half as f32).to_bits(), ((2 * half) as f32).to_bits(), 0, 0])
                .collect();
            let mut wrong = Vec::new();
            run_cases(&build_valu_cs(&body), &cases, |backend, case, got| {
                if got != 2.0f32.to_bits() {
                    let w = f32::from_bits(case[1]);
                    wrong.push(format!("{backend}: width {w}: {:e}", f32::from_bits(got)));
                }
            });
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        }
    }
}
