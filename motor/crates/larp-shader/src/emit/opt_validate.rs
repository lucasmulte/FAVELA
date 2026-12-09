//! Programs lowered under the opt-in passes and switches (`LARP_SHADER_OPT` 128 and 256,
//! `LARP_LICM_CBUF`, `LARP_MOVREL_WATERFALL=1`), each validated by `dxil.dll` (CPU only: no
//! device is made). Without `dxil.dll` (`LARP_DXIL` or the Windows SDK) the programs are
//! still lowered and compared, not validated; `LARP_REQUIRE_DXIL=1` makes that a failure.
//! Not among `crate::sources()`. GPL-3.0-or-later (see LICENSE).

use super::bitcode::opt::{ALL, BARRIERS, DEFAULT, HIT_BARRIER, HIT_LICM, LICM, thread_hits};
use super::{lower, validator, with_shader_opt};
use crate::native::{
    ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource,
};
use crate::{io, ir, resource, structure};

const S_ENDPGM: u32 = 0xBF81_0000;
const S_BARRIER: u32 = 0xBF8A_0000;
const EXEC_LO: u8 = 126;
const M0: u8 = 124;
const V: u16 = 256;

const fn s_mov_b32(sdst: u8, src0: u8) -> u32 {
    0xBE80_0000 | (sdst as u32) << 16 | 0x03 << 8 | src0 as u32
}

const fn s_load_dwordx4(dst: u8, base: u8) -> [u32; 2] {
    [0x3D << 26 | 0x02 << 18 | (dst as u32) << 6 | (base as u32 >> 1), 125 << 25]
}

const fn vop1(op: u16, vdst: u8, src0: u16) -> u32 {
    0x7E00_0000 | (vdst as u32) << 17 | (op as u32) << 9 | (src0 as u32 & 0x1FF)
}

const fn vop2(op: u8, vdst: u8, src0: u16, vsrc1: u8) -> u32 {
    (op as u32 & 0x3F) << 25 | (vdst as u32) << 17 | (vsrc1 as u32) << 9 | (src0 as u32 & 0x1FF)
}

const fn vop3(op: u16, vdst: u8, src0: u16, src1: u16) -> [u32; 2] {
    [0x35 << 26 | (op as u32 & 0x3FF) << 16 | vdst as u32, (src0 as u32 & 0x1FF) | (src1 as u32 & 0x1FF) << 9]
}

const fn buffer_store_dword(vdata: u8, srsrc: u8, byte_off: u16) -> [u32; 2] {
    [
        0x38 << 26 | 0x1C << 18 | (byte_off as u32 & 0xFFF),
        0x80 << 24 | ((srsrc as u32 >> 2) & 0x1F) << 16 | (vdata as u32) << 8,
    ]
}

/// A branch (SOPP `op`) from word `at` to word `to`.
const fn branch(op: u32, at: usize, to: usize) -> u32 {
    0xBF80_0000 | op << 16 | ((to as i32 - at as i32 - 1) as u32 & 0xFFFF)
}

/// A wave32 compute program of 32 lanes: root constants `s0..s3` copied to `v1..v4`, a UAV
/// table at `s4`, `body`, and `v0` stored to the UAV.
fn cs(body: &[u32]) -> NativeProgram {
    let mut words = vec![s_mov_b32(5, 0x80)];
    words.extend_from_slice(&s_load_dwordx4(8, 4));
    for i in 0..4u8 {
        words.push(vop1(0x001, i + 1, u16::from(i)));
    }
    // (a branch's target counts from the branch: `body` is moved as a whole)
    words.extend_from_slice(body);
    words.extend_from_slice(&buffer_store_dword(0, 8, 0));
    words.push(S_ENDPGM);
    NativeProgram {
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
            rsrc2: 5 << 1,
            threads: [32, 1, 1],
        }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

/// Runs `f` with `LARP_LICM_CBUF` at `level` on this thread.
fn with_cbuf<R>(level: u32, f: impl FnOnce() -> R) -> R {
    use super::bitcode::opt::TEST_LICM_CBUF;
    struct Reset(Option<u32>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_LICM_CBUF.with(|c| c.set(self.0));
        }
    }
    let prev = TEST_LICM_CBUF.with(|c| c.replace(Some(level)));
    let _guard = Reset(prev);
    f()
}

/// `dxil.dll`, or `None` (said on stderr) when it cannot be loaded and
/// `LARP_REQUIRE_DXIL` is not `1`.
fn dxil_validator() -> Option<validator::Validator> {
    match validator::Validator::load(validator::Validator::default_path().as_deref()) {
        Ok(v) => Some(v),
        Err(e) if std::env::var_os("LARP_REQUIRE_DXIL").is_some_and(|v| v == "1") => {
            panic!("dxil.dll (LARP_DXIL or the Windows SDK) for the validation: {e}")
        }
        Err(e) => {
            eprintln!("dxil.dll not loaded ({e}): lowered and compared, not validated");
            None
        }
    }
}

/// `native` lowered and validated (when `v` is there): its container, and what resource
/// tracking found.
fn lower_validated(native: &NativeProgram, v: Option<&mut validator::Validator>) -> (Vec<u8>, resource::Resources) {
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
    let io = io::raise(&p, native).expect("io::raise");
    let l = lower::lower(&lower::Parts {
        native,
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
    let mut dxil = l.dxil;
    if let Some(v) = v {
        v.validate(&mut dxil).expect("DXIL validation failed");
    }
    (dxil, res)
}

/// A loop over `s0` rounds: an invariant `s1 ^ v2` added to `v0` each round, two
/// barriers in a row, and a branch of the lanes whose `v0` is below 4 that adds `s2 ^ v3`.
fn loop_program() -> NativeProgram {
    let mut w = vec![s_mov_b32(12, 0x80)];
    let top = w.len();
    w.push(vop2(0x1D, 6, 1, 2)); // v_xor_b32 v6, s1, v2
    w.push(vop2(0x25, 0, V, 6)); // v_add_nc_u32 v0, v0, v6
    w.push(S_BARRIER);
    w.push(S_BARRIER);
    w.extend(vop3(0xC1, 13, V, 0x84)); // v_cmp_lt_u32_e64 s13, v0, 4
    w.push(0xBE80_0000 | 14 << 16 | 0x3C << 8 | 13); // s_and_saveexec_b32 s14, s13
    let skip_at = w.len();
    w.push(0); // s_cbranch_execz -> join
    w.push(vop2(0x1D, 7, 2, 3)); // v_xor_b32 v7, s2, v3
    w.push(vop2(0x25, 0, V, 7)); // v_add_nc_u32 v0, v0, v7
    let join = w.len();
    w[skip_at] = branch(8, skip_at, join);
    w.push(0x8000_0000 | 0x10 << 23 | (EXEC_LO as u32) << 16 | 14 << 8 | EXEC_LO as u32); // s_or_b32 exec_lo, exec_lo, s14
    w.push(0x8000_0000 | 12 << 16 | 0x81 << 8 | 12); // s_add_u32 s12, s12, 1
    w.push(0xBF00_0000 | 0x0A << 16 | 12); // s_cmp_lt_u32 s12, s0
    let at = w.len();
    w.push(branch(5, at, top)); // s_cbranch_scc1 -> top
    cs(&w)
}

/// The compiler's M0 waterfall: each lane reads root constant `v1 + (v0 & 3)` into `v0`.
fn movrel_program() -> NativeProgram {
    let mut w = vec![s_mov_b32(12, EXEC_LO)];
    w.push(vop2(0x1B, 5, 0x83, 0)); // v_and_b32 v5, 3, v0
    let top = w.len();
    w.push(vop1(0x02, 13, V + 5)); // v_readfirstlane_b32 s13, v5
    w.extend(vop3(0xC2, 14, 13, V + 5)); // v_cmp_eq_u32_e64 s14, s13, v5
    w.push(0xBE80_0000 | 15 << 16 | 0x3C << 8 | 14); // s_and_saveexec_b32 s15, s14
    w.push(s_mov_b32(M0, 13));
    w.push(vop1(0x43, 0, V + 1)); // v_movrels_b32 v0, v1
    w.push(0x8000_0000 | 0x12 << 23 | (EXEC_LO as u32) << 16 | 15 << 8 | EXEC_LO as u32); // s_xor_b32 exec_lo, exec_lo, s15
    let at = w.len();
    w.push(branch(9, at, top)); // s_cbranch_execnz -> top
    w.push(s_mov_b32(EXEC_LO, 12));
    cs(&w)
}

#[test]
fn a_loop_lowered_with_every_pass_mask_validates() {
    let native = loop_program();
    let mut v = dxil_validator();
    let mut seen = Vec::new();
    for passes in [0, DEFAULT, LICM, BARRIERS, DEFAULT | LICM, DEFAULT | BARRIERS, ALL] {
        for level in [1, 3] {
            let before = thread_hits();
            let (dxil, _) = with_cbuf(level, || with_shader_opt(passes, || lower_validated(&native, v.as_mut())));
            let after = thread_hits();
            let moved: Vec<u64> = after.iter().zip(&before).map(|(a, b)| a - b).collect();
            println!("passes {passes} LARP_LICM_CBUF {level}: {} bytes, hits {moved:?}", dxil.len());
            // The opt-in passes find their work here (review finding: not only printed).
            if passes == LICM {
                assert!(moved[HIT_LICM] > 0, "LICM alone moves the invariant xor out of the loop");
            }
            if passes & LICM == 0 {
                assert_eq!(moved[HIT_LICM], 0, "passes {passes}: no LICM, nothing it counts");
            }
            if passes & BARRIERS != 0 {
                assert!(moved[HIT_BARRIER] > 0, "passes {passes}: the second of two barriers in a row is left out");
            } else {
                assert_eq!(moved[HIT_BARRIER], 0, "passes {passes}: no BARRIERS, no barrier left out");
            }
            seen.push((passes, level, dxil));
        }
    }
    let at = |passes: u32, level: u32| &seen.iter().find(|s| s.0 == passes && s.1 == level).unwrap().2;
    assert_ne!(at(LICM, 1), at(0, 1), "LICM changes the program");
    assert_ne!(at(BARRIERS, 1), at(0, 1), "BARRIERS changes the program");
    // Without LICM the level changes nothing.
    for (passes, _, dxil) in seen.iter().filter(|s| s.0 & LICM == 0 && s.1 == 3) {
        assert_eq!(dxil, at(*passes, 1), "passes {passes}: LARP_LICM_CBUF read without LICM");
    }
}

#[test]
fn an_m0_waterfall_lowered_per_lane_validates() {
    let native = movrel_program();
    let mut v = dxil_validator();
    for passes in [DEFAULT, ALL] {
        let (off, res_off) = resource::with_movrel_waterfalls(false, || {
            with_shader_opt(passes, || lower_validated(&native, v.as_mut()))
        });
        let (on, res_on) = resource::with_movrel_waterfalls(true, || {
            with_shader_opt(passes, || lower_validated(&native, v.as_mut()))
        });
        assert!(res_off.waterfall.compares.is_empty());
        assert_eq!(res_on.waterfall.compares.len(), 1, "the loop is proven");
        assert_ne!(off, on, "proven, the loop is lowered per lane");
        println!("passes {passes}: movrel waterfall {} bytes as it stands, {} per lane", off.len(), on.len());
    }
}
