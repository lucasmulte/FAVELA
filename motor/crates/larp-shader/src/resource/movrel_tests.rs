//! Waterfall loops over an M0 register index (`LARP_MOVREL_WATERFALL=1`): which loops
//! [`track`] proves. Not among `crate::sources()`.
//!
//! The harness after Darner's resource.rs tests (GPL-3.0-or-later; mirror commit
//! 6b36cf8534a5, 2026-12-08: `lanes`, `waterfall(words, wave64)`, :2991-3019, :4464-4469);
//! Darner has no movrel test. Licensed under GPL-3.0-or-later (see LICENSE).

use super::*;

const S_ENDPGM: u32 = 0xBF81_0000;

const fn sop1(op: u32, sdst: u8, src0: u8) -> u32 {
    0xBE80_0000 | (sdst as u32) << 16 | op << 8 | src0 as u32
}

const fn sop2(op: u32, sdst: u8, src0: u8, src1: u8) -> u32 {
    0x8000_0000 | op << 23 | (sdst as u32) << 16 | (src1 as u32) << 8 | src0 as u32
}

const S_MOV_B32: u32 = 0x03;
const S_MOV_B64: u32 = 0x04;
const S_AND_SAVEEXEC_B64: u32 = 0x24;
const S_AND_SAVEEXEC_B32: u32 = 0x3C;
const S_ADD_U32: u32 = 0x00;
const S_XOR_B32: u32 = 0x12;
const S_XOR_B64: u32 = 0x13;
const S_LSHL_B32: u32 = 0x1E;

const fn vop1(op: u16, vdst: u8, src0: u16) -> u32 {
    0x7E00_0000 | (vdst as u32) << 17 | (op as u32) << 9 | (src0 as u32 & 0x1FF)
}

const fn v_cmp_eq_u32_e64(sdst: u8, src0: u16, src1: u16) -> [u32; 2] {
    [0xD4C2_0000 | sdst as u32, (src0 as u32 & 0x1FF) | (src1 as u32 & 0x1FF) << 9]
}

/// `s_cbranch_execnz` from word `at` to word `to`.
const fn s_cbranch_execnz(at: usize, to: usize) -> u32 {
    0xBF89_0000 | ((to as i32 - at as i32 - 1) as u32 & 0xFFFF)
}

const EXEC_LO: u8 = 126;
const M0: u8 = 124;
/// The inline constants 1 and 2 as a scalar operand.
const ONE: u8 = 129;
const TWO: u8 = 130;
const V: u16 = 256;
const V_MOV: u16 = 0x01;
const V_READFIRSTLANE: u16 = 0x02;
const V_MOVRELD: u16 = 0x42;
const V_MOVRELS: u16 = 0x43;
const V_MOVRELSD: u16 = 0x44;

/// What the loop is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// `v_readfirstlane s0, v1; v_cmp_eq s3, s0, v1; s_and_saveexec s1, s3; s_mov m0, s0;
    /// v_movrels v2, v4; exec ^= s1` (the compiler's form).
    Reads,
    /// The same writing the register: `v_movreld v4, v2`.
    Writes,
    /// The same moving one indexed register to another: `v_movrelsd v4, v2`.
    Both,
    /// M0 is `s0 + 1`, no first lane's value.
    Plus1,
    /// The first lane's value is read before the loop.
    ReadOutside,
    /// No compare: the access runs with lanes of an input mask.
    NoCompare,
    /// The first lane's value is read again after the loop.
    ReadAfter,
    /// M0 is read after the loop.
    M0After,
    /// `s_lshl_b32 s10, s0, 2` in the loop, `s10` read after it: not a copy of the first
    /// lane's value, but made from it (review finding).
    DerivedAfter,
    /// The compare's mask read after the loop (review finding).
    MaskAfter,
    /// `v_mov_b32 v5, s0` before the `s_and_saveexec`: every waiting lane gets the
    /// first lane's index on the console, its own lowered per lane.
    VectorBefore,
}

/// The loop in wave32 (`s0` the first lane's value, `s1` the saved mask, `s2` the mask
/// before the loop, `s3` the compare's) or wave64 (`s0`, `s[6:7]`, `s[2:3]`, `s[4:5]`).
fn program(shape: Shape, wave64: bool) -> Vec<u32> {
    let (save, and_saveexec, xor) = if wave64 {
        (S_MOV_B64, S_AND_SAVEEXEC_B64, S_XOR_B64)
    } else {
        (S_MOV_B32, S_AND_SAVEEXEC_B32, S_XOR_B32)
    };
    let (mask, saved) = if wave64 { (4, 6) } else { (3, 1) };
    let mut w = vec![sop1(save, 2, EXEC_LO)];
    if shape == Shape::ReadOutside {
        w.push(vop1(V_READFIRSTLANE, 0, V + 1));
    }
    let top = w.len();
    if shape != Shape::ReadOutside {
        w.push(vop1(V_READFIRSTLANE, 0, V + 1));
    }
    if shape == Shape::VectorBefore {
        w.push(vop1(V_MOV, 5, 0));
    }
    if shape == Shape::NoCompare {
        w.push(sop1(and_saveexec, saved, 8));
    } else {
        w.extend(v_cmp_eq_u32_e64(mask, 0, V + 1));
        w.push(sop1(and_saveexec, saved, mask));
    }
    w.push(if shape == Shape::Plus1 {
        sop2(S_ADD_U32, M0, 0, ONE)
    } else {
        sop1(S_MOV_B32, M0, 0)
    });
    if shape == Shape::DerivedAfter {
        w.push(sop2(S_LSHL_B32, 10, 0, TWO));
    }
    w.push(match shape {
        Shape::Writes => vop1(V_MOVRELD, 4, V + 2),
        Shape::Both => vop1(V_MOVRELSD, 4, V + 2),
        _ => vop1(V_MOVRELS, 2, V + 4),
    });
    w.push(sop2(xor, EXEC_LO, EXEC_LO, saved));
    let at = w.len();
    w.push(s_cbranch_execnz(at, top));
    w.push(sop1(save, EXEC_LO, 2));
    match shape {
        Shape::ReadAfter => w.push(sop1(S_MOV_B32, 11, 0)),
        Shape::M0After => w.push(sop1(S_MOV_B32, 11, M0)),
        Shape::DerivedAfter => w.push(sop1(S_MOV_B32, 11, 10)),
        Shape::MaskAfter => w.push(sop1(S_MOV_B32, 11, mask)),
        // read after the loop, as a store or an export would
        Shape::VectorBefore => w.push(vop1(V_MOV, 6, V + 5)),
        _ => {}
    }
    w.push(S_ENDPGM);
    w
}

/// `p` as one lane runs it, if it structures.
fn lanes(p: &Program) -> Option<Structured> {
    crate::structure::structure(p).ok()
}

fn tracked(words: &[u32], wave64: bool, on: bool) -> Resources {
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let p = crate::ir::build(&code, wave64, 16).unwrap();
    let lanes = lanes(&p);
    assert!(lanes.is_some(), "the program structures");
    with_movrel_waterfalls(on, || track(&p, &[], HwStage::Cs, lanes.as_ref()).unwrap())
}

#[test]
fn an_m0_waterfall_loop_is_proven_only_when_asked() {
    for wave64 in [false, true] {
        for shape in [Shape::Reads, Shape::Writes, Shape::Both] {
            let words = program(shape, wave64);
            let before = thread_movrel_proven();
            let r = tracked(&words, wave64, true);
            assert_eq!(r.waterfall.compares.len(), 1, "{shape:?}, wave64 {wave64}: the loop's compare holds in every lane");
            assert_eq!(r.waterfall.reads.len(), 1, "{shape:?}, wave64 {wave64}: the first lane's index is each lane's own");
            assert!(r.waterfall.loads.is_empty());
            assert_eq!(thread_movrel_proven(), before + 1, "{shape:?}, wave64 {wave64}");
            let off = tracked(&words, wave64, false);
            assert_eq!(off.waterfall, Waterfall::default(), "off: the loop is lowered as it stands");
            assert_eq!(thread_movrel_proven(), before + 1, "off: no proof");
        }
    }
}

#[test]
fn m0_waterfall_loops_that_are_not_the_compilers_form_stay_as_they_stand() {
    for wave64 in [false, true] {
        for shape in [
            Shape::Plus1,
            Shape::ReadOutside,
            Shape::NoCompare,
            Shape::ReadAfter,
            Shape::M0After,
            Shape::DerivedAfter,
            Shape::MaskAfter,
            Shape::VectorBefore,
        ] {
            let before = thread_movrel_proven();
            let r = tracked(&program(shape, wave64), wave64, true);
            assert_eq!(r.waterfall, Waterfall::default(), "{shape:?}, wave64 {wave64}");
            assert_eq!(thread_movrel_proven(), before, "{shape:?}, wave64 {wave64}");
        }
    }
}
