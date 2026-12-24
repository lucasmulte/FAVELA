//! `LARP_MASK_BY_PATH`, `LARP_PS_KILL` and `LARP_PS_HALVES` (FAVELA s28-pixel, 23/12), each against
//! its translation with the switch off:
//!
//! - lane masks by the path of the lane: compute programs made at random (branches one in another,
//!   ladders of arms, loops a lane leaves by its own bit, selects on masks made of masks), run on
//!   WARP with the switch off and on and by a model of the console's own rules on the processor;
//! - where killed pixels stop: a pixel program with a kill in a branch only some pixels take,
//!   drawn on WARP with every sum of the switch's bits, with 32 and 64 lanes, each picture bit for
//!   bit the one of the switch off; also with a loop over the first lane's value behind the kill;
//! - interpolated halves: a pixel program that interpolates two of them rounded toward zero and
//!   reads them as floats, as halves and as bits, likewise, with and without native halves;
//! - `saved_programs`, by hand: the programs of a folder with the switch off and on, validated,
//!   with what the switch did to each.
//!
//! WARP only: no test here touches the card. Not among `crate::sources()`. GPL-3.0-or-later (see
//! LICENSE).

use super::{
    MaskByPath, Programs, halves, kill, parse_mask_by_path, parse_ps_halves, parse_ps_kill, pixel_masks_done, ps_kill_for,
    with_pixel_masks, with_ps_halves,
};

#[test]
fn nothing_is_asked_unless_the_switches_name_it() {
    let none = MaskByPath { pixels: false, programs: Programs::None };
    for off in [None, Some(""), Some("0"), Some("off"), Some("nenhum"), Some("lixo")] {
        assert_eq!(parse_mask_by_path(off), none, "{off:?}");
    }
    for pixels in ["1", "on", "pixel"] {
        assert_eq!(parse_mask_by_path(Some(pixels)), MaskByPath { pixels: true, programs: Programs::None });
    }
    assert_eq!(parse_mask_by_path(Some("todos")), MaskByPath { pixels: false, programs: Programs::All });
    let both = parse_mask_by_path(Some("pixel, 65de113e00000001"));
    assert!(both.pixels && both.programs.has(0x65de_113e_0000_0001) && !both.programs.has(1));
    for off in [None, Some(""), Some("off"), Some("8"), Some("-1"), Some("255")] {
        assert_eq!(parse_ps_kill(off), 0, "{off:?}");
    }
    for bits in 0..=kill::ALL {
        assert_eq!(parse_ps_kill(Some(&format!(" {bits} "))), bits);
    }
    assert_eq!(kill::ALL, 7);
    for off in [None, Some(""), Some("on"), Some("4"), Some("0")] {
        assert_eq!(parse_ps_halves(off), 0, "{off:?}");
    }
    for bits in 0..=halves::ALL {
        assert_eq!(parse_ps_halves(Some(&format!(" {bits} "))), bits);
    }
    assert_eq!(halves::ALL, 3);
}

/// An AMD host never asks a quad where it did not before (`LARP_PS_KILL`'s 4: alone, it is the
/// switch off there, in the key too), and keeps its own one-operation half where halves are
/// numbers (`LARP_PS_HALVES`' 1).
#[test]
fn an_amd_host_leaves_out_what_harms_or_gains_nothing_there() {
    for bits in 0..=kill::ALL {
        assert_eq!(ps_kill_for(bits, false), bits);
        assert_eq!(ps_kill_for(bits, true), bits & (kill::AT_ONCE | kill::LAST));
    }
    assert_eq!(ps_kill_for(kill::TOGETHER, true), 0);
    for amd in [false, true] {
        assert!(halves::inputs_pay(true, true, amd) && halves::inputs_pay(false, true, amd), "native halves");
        assert!(!halves::inputs_pay(false, false, amd), "to nearest even, with no conversion that does it");
        assert_eq!(halves::inputs_pay(true, false, amd), !amd);
    }
}

/// The containers of the folder `LARP_PIXEL_IN` whose hashes the file `LARP_PIXEL_LIST` names (one a
/// line; all of them without it), translated with the switches off and as the run's environment
/// has them, both validated by `dxil.dll`: instructions, `select i1`, `and`/`or i1` and quad reads of
/// each, and how long each took, in `LARP_PIXEL_OUT` as CSV.
#[test]
#[ignore = "reads the title's programs from LARP_PIXEL_IN"]
fn saved_programs() {
    use std::fmt::Write as _;
    let folder = std::path::PathBuf::from(std::env::var_os("LARP_PIXEL_IN").expect("LARP_PIXEL_IN"));
    let list = std::env::var_os("LARP_PIXEL_LIST").map(|f| std::fs::read_to_string(f).expect("the list"));
    let named: Option<Vec<&str>> = list.as_ref().map(|t| t.lines().map(str::trim).filter(|l| !l.is_empty()).collect());
    super::set_host_max_wave(32);
    super::set_host_native_fp16(true);
    super::sites::trace_on_host(true);
    let (path, kills, halved) = (super::mask_by_path().clone(), super::ps_kill(), super::ps_halves());
    let mut files: Vec<_> = std::fs::read_dir(&folder)
        .expect("the folder")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "cdxil"))
        .collect();
    files.sort();
    let mut validator = super::validator::Validator::load(super::validator::Validator::default_path().as_deref()).expect("dxil.dll");
    let mut csv = String::from(
        "programa;etapa;antes;depois;sel_i1;sel_i1_dep;and_or_i1;and_or_i1_dep;quad;quad_dep;ms;ms_dep;passos;passos_dep;logo;sem_pergunta;juntos;meias;nans;validos\n",
    );
    let (mut programs, mut invalid, mut refused) = (0, 0, 0);
    for file in files {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut parts = name.split('.');
        let (Some(hash), Some(stage)) = (parts.next(), parts.next()) else { continue };
        if named.as_ref().is_some_and(|n| !n.contains(&hash)) {
            continue;
        }
        let bytes = std::fs::read(&file).expect("a program");
        let number = u64::from_str_radix(hash, 16).unwrap_or(0);
        let on = (path.pixels && stage == "pixel") || path.programs.has(number);
        let mut made = |on: bool, kills: u8, halved: u8| {
            let before = pixel_masks_done();
            let start = std::time::Instant::now();
            let (shader, listing) = with_ps_halves(halved, || {
                with_pixel_masks(on, kills, || super::with_listing(|| super::translate(&bytes)))
            });
            let ms = start.elapsed().as_secs_f64() * 1e3;
            let after = pixel_masks_done();
            let done: [u64; 8] = std::array::from_fn(|k| after[k] - before[k]);
            let shader = shader.map_err(|e| e.to_string())?;
            let valid = validator.validate(&mut shader.dxil.clone()).map(|_| ()).map_err(|e| e.to_string());
            let counts = listing.map(|l| l.1).unwrap_or_default();
            Ok::<_, String>((counts, ms, done, valid))
        };
        let (off, now) = match (made(false, 0, 0), made(on, kills, halved)) {
            (Ok(off), Ok(now)) => (off, now),
            (off, now) => {
                refused += u32::from(off.is_ok() != now.is_ok());
                eprintln!("{hash}: off {:?}, on {:?}", off.err(), now.err());
                continue;
            }
        };
        programs += 1;
        let mut said = "sim".to_owned();
        for (what, valid) in [("off", &off.3), ("on", &now.3)] {
            if let Err(e) = valid {
                invalid += 1;
                said = format!("{what}: {}", e.replace(['\n', ';'], " "));
            }
        }
        let sum = |c: &std::collections::BTreeMap<String, usize>, f: &dyn Fn(&str) -> bool| c.iter().filter(|(k, _)| f(k)).map(|(_, v)| v).sum::<usize>();
        let of = |c: &std::collections::BTreeMap<String, usize>| {
            [
                sum(c, &|_| true),
                sum(c, &|k| k == "select i1"),
                sum(c, &|k| k == "and i1" || k == "or i1"),
                sum(c, &|k| k.starts_with("dx.Quad")),
            ]
        };
        let (a, b) = (of(&off.0), of(&now.0));
        let _ = writeln!(
            csv,
            "{hash};{stage};{};{};{};{};{};{};{};{};{:.1};{:.1};{};{};{};{};{};{};{};{said}",
            a[0], b[0], a[1], b[1], a[2], b[2], a[3], b[3], off.1, now.1, now.2[1], now.2[2], now.2[3], now.2[4], now.2[5], now.2[6], now.2[7]
        );
    }
    if let Some(out) = std::env::var_os("LARP_PIXEL_OUT") {
        std::fs::write(out, &csv).expect("the CSV");
    }
    println!(
        "{programs} programs ({path:?}, kills {kills}, halves {halved}): {invalid} not valid, {refused} translated on one side only"
    );
    assert!(programs > 0 && invalid == 0 && refused == 0);
}

#[cfg(windows)]
mod warp {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::Interface;

    use super::super::bitcode::{Attr, Bin, Cast, Term};
    use super::super::buffer_tests::gpu::{buffer, device, run, transition};
    use super::super::container::SigElement;
    use super::super::host::{GPU_TEST_LOCK, Host};
    use super::super::shader::Shader;
    use super::super::{HostShader, lower, validator};
    use super::{halves, kill, pixel_masks_done, with_pixel_masks, with_ps_halves};
    use crate::native::{
        ComputeIo, HwStage, NativeProgram, PsInput, ResourceType, RootParam, RootType, StageIo, Usage, UsedResource,
    };
    use crate::{io, ir, resource, structure};

    const END: u32 = 0xBF81_0000;
    const EXEC: u32 = 126;
    const LITERAL: u32 = 255;

    fn v(n: u32) -> u32 {
        256 + n
    }

    fn vop1(op: u32, dst: u32, src: u32) -> u32 {
        0x7E00_0000 | dst << 17 | op << 9 | src
    }

    fn vop2(op: u32, dst: u32, src0: u32, src1: u32) -> u32 {
        op << 25 | dst << 17 | src1 << 9 | src0
    }

    fn vop3(op: u32, dst: u32, src0: u32, src1: u32, src2: u32) -> [u32; 2] {
        [0xD400_0000 | op << 16 | dst, src0 | src1 << 9 | src2 << 18]
    }

    fn sopp(op: u32, imm: u32) -> u32 {
        0xBF80_0000 | op << 16 | imm & 0xFFFF
    }

    /// The jump of the branch at word `at` to word `to`.
    fn jump(at: usize, to: usize) -> u32 {
        (to as i64 - at as i64 - 1) as u32 & 0xFFFF
    }

    /// Scalar code on lane masks of `wide` (64) or 32 lanes.
    #[derive(Clone, Copy)]
    struct Masks {
        wide: bool,
    }

    const AND: u32 = 0x0E;
    const OR: u32 = 0x10;
    const XOR: u32 = 0x12;
    const ANDN2: u32 = 0x14;

    impl Masks {
        fn op2(self, op: u32, dst: u32, a: u32, b: u32) -> u32 {
            0x8000_0000 | (op + u32::from(self.wide)) << 23 | dst << 16 | b << 8 | a
        }

        /// SOP1 of the 32-lane form `op`, whose 64-lane form follows it.
        fn op1(self, op: u32, dst: u32, a: u32) -> u32 {
            0xBE80_0000 | dst << 16 | (op + u32::from(self.wide)) << 8 | a
        }

        fn mov(self, dst: u32, a: u32) -> u32 {
            self.op1(0x03, dst, a)
        }

        fn and_saveexec(self, dst: u32, a: u32) -> u32 {
            // (s_and_saveexec_b64 is 0x24, its 32-lane form 0x3C)
            0xBE80_0000 | dst << 16 | if self.wide { 0x24 } else { 0x3C } << 8 | a
        }

        fn wqm(self, dst: u32, a: u32) -> u32 {
            self.op1(0x09, dst, a)
        }
    }

    /// `native` lowered (validated where `dxil.dll` is), as the host runs it.
    fn lowered(native: &NativeProgram, inputs: Vec<SigElement>, outputs: Vec<SigElement>) -> HostShader {
        let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
        let st = structure::structure(&p).expect("structure");
        let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
        let stage_io = io::raise(&p, native).expect("io::raise");
        let l = lower::lower(&lower::Parts {
            native,
            p: &p,
            st: &st,
            io: &stage_io,
            res: &res,
            inputs,
            outputs,
            prims: Vec::new(),
            mesh_stride: 0,
        })
        .expect("lower");
        let shader = HostShader {
            stage: native.stage,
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
            v.validate(&mut shader.dxil.clone()).expect("DXIL validation failed");
        }
        shader
    }

    // ---- lane masks by the path of the lane ----

    /// Numbers of a xorshift generator.
    struct Dice(u32);

    impl Dice {
        fn next(&mut self, n: u32) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 % n
        }
    }

    /// Vector registers a program of [`steps`] keeps numbers under 32 in (`v1` on), the scalar
    /// registers it keeps masks in ([`MASK`] on), and those a branch saves EXEC in, by depth.
    const NUMBERS: u32 = 6;
    const MASKS: u32 = 7;
    const MASK: u32 = 12;
    const SAVED: u32 = 40;
    /// The vector register a loop counts in, by depth.
    const ROUNDS: u32 = 8;

    /// What a program does, on numbers and masks by their index.
    enum Step {
        /// The compare `op` (a VOP3 code) of a number and a constant.
        Compare { op: u32, to: u32, a: u32, k: u32 },
        Mix { op: u32, to: u32, a: u32, b: u32 },
        Pick { to: u32, clear: u32, set: u32, mask: u32 },
        /// The number plus `k`, kept under 32.
        Add { to: u32, a: u32, k: u32 },
        /// The steps under a mask, and those of the lanes left out; `skip`: with branches over
        /// them where no lane is left.
        If { mask: u32, then: Vec<Step>, other: Vec<Step>, skip: bool },
        /// Arms of a ladder: each takes the lanes of its mask, the next ones those left.
        Ladder { arms: Vec<(Step, u32, Vec<Step>)> },
        /// Rounds of the steps until the lane's bit of the mask is set, `most` of them.
        Loop { steps: Vec<Step>, until: u32, most: u32 },
    }

    fn steps(d: &mut Dice, count: u32, depth: u32) -> Vec<Step> {
        let compare = |d: &mut Dice, to: u32| Step::Compare {
            op: 0xC1 + d.next(6), // lt, eq, le, gt, ne, ge of u32
            to,
            a: d.next(NUMBERS),
            k: d.next(32),
        };
        (0..count)
            .map(|_| match d.next(if depth < 3 { 14 } else { 9 }) {
                0..=1 => {
                    let to = d.next(MASKS);
                    compare(d, to)
                }
                2..=4 => Step::Mix {
                    op: [AND, OR, XOR, ANDN2][d.next(4) as usize],
                    to: d.next(MASKS),
                    a: d.next(MASKS),
                    b: d.next(MASKS),
                },
                5..=6 => Step::Pick { to: d.next(NUMBERS), clear: d.next(NUMBERS), set: d.next(NUMBERS), mask: d.next(MASKS) },
                7..=8 => Step::Add { to: d.next(NUMBERS), a: d.next(NUMBERS), k: 1 + d.next(31) },
                9..=10 => {
                    let (n, m) = (1 + d.next(4), d.next(4));
                    Step::If { mask: d.next(MASKS), then: steps(d, n, depth + 1), other: steps(d, m, depth + 1), skip: d.next(2) == 0 }
                }
                11..=12 => Step::Ladder {
                    arms: (0..2 + d.next(5))
                        .map(|_| {
                            let mask = d.next(MASKS);
                            let n = 1 + d.next(3);
                            (compare(d, mask), mask, steps(d, n, depth + 1))
                        })
                        .collect(),
                },
                _ => {
                    let n = 1 + d.next(4);
                    Step::Loop { steps: steps(d, n, depth + 1), until: d.next(MASKS), most: 1 + d.next(4) }
                }
            })
            .collect()
    }

    const NARROW: Masks = Masks { wide: false };

    /// The console's code of `steps`.
    fn code(steps: &[Step], depth: u32, w: &mut Vec<u32>) {
        let m = NARROW;
        let saved = SAVED + 2 * depth;
        for step in steps {
            match step {
                Step::Compare { op, to, a, k } => w.extend(vop3(*op, MASK + to, v(1 + a), 0x80 + k, 0)),
                Step::Mix { op, to, a, b } => w.push(m.op2(*op, MASK + to, MASK + a, MASK + b)),
                Step::Pick { to, clear, set, mask } => w.extend(vop3(0x101, 1 + to, v(1 + clear), v(1 + set), MASK + mask)),
                Step::Add { to, a, k } => {
                    w.push(vop2(0x25, 1 + to, 0x80 + k, 1 + a)); // v_add_nc_u32
                    w.push(vop2(0x1B, 1 + to, 0x80 + 31, 1 + to)); // v_and_b32
                }
                Step::If { mask, then, other, skip } => {
                    w.push(m.and_saveexec(saved, MASK + mask));
                    let over = w.len();
                    if *skip {
                        w.push(0);
                    }
                    code(then, depth + 1, w);
                    if *skip {
                        w[over] = sopp(8, jump(over, w.len())); // s_cbranch_execz
                    }
                    w.push(m.op2(ANDN2, EXEC, saved, EXEC));
                    let over = w.len();
                    if *skip {
                        w.push(0);
                    }
                    code(other, depth + 1, w);
                    if *skip {
                        w[over] = sopp(8, jump(over, w.len()));
                    }
                    w.push(m.mov(EXEC, saved));
                }
                Step::Ladder { arms } => {
                    // (as the title's own ladders: what EXEC was before the arm less the arm's)
                    w.push(m.mov(saved, EXEC));
                    for (test, mask, body) in arms {
                        code(std::slice::from_ref(test), depth + 1, w);
                        w.push(m.and_saveexec(saved + 1, MASK + mask));
                        let over = w.len();
                        w.push(0);
                        code(body, depth + 1, w);
                        w[over] = sopp(8, jump(over, w.len()));
                        w.push(m.op2(ANDN2, EXEC, saved + 1, EXEC));
                    }
                    w.push(m.mov(EXEC, saved));
                }
                Step::Loop { steps, until, most } => {
                    let rounds = ROUNDS + depth;
                    w.push(m.mov(saved, EXEC));
                    w.push(vop1(0x01, rounds, 0x80)); // v_mov_b32 rounds, 0
                    let top = w.len();
                    w.push(vop2(0x25, rounds, 0x81, rounds));
                    code(steps, depth + 1, w);
                    w.extend(vop3(0xC6, saved + 1, v(rounds), 0x80 + most, 0)); // v_cmp_ge_u32
                    w.push(m.op2(OR, saved + 1, saved + 1, MASK + until));
                    w.push(m.op2(ANDN2, EXEC, EXEC, saved + 1));
                    let at = w.len();
                    w.push(sopp(9, jump(at, top))); // s_cbranch_execnz
                    w.push(m.mov(EXEC, saved));
                }
            }
        }
    }

    /// The numbers and masks of one lane after `steps`, by the console's rules: a compare clears
    /// the bit of a lane out of EXEC, and only a lane in EXEC writes a number.
    fn model(steps: &[Step], exec: bool, x: &mut [u32], masks: &mut [bool]) {
        for step in steps {
            match step {
                Step::Compare { op, to, a, k } => {
                    let (a, k) = (x[*a as usize], *k);
                    let holds = match op - 0xC1 {
                        0 => a < k,
                        1 => a == k,
                        2 => a <= k,
                        3 => a > k,
                        4 => a != k,
                        _ => a >= k,
                    };
                    masks[*to as usize] = exec && holds;
                }
                Step::Mix { op, to, a, b } => {
                    let (a, b) = (masks[*a as usize], masks[*b as usize]);
                    masks[*to as usize] = match *op {
                        AND => a && b,
                        OR => a || b,
                        XOR => a != b,
                        _ => a && !b,
                    };
                }
                Step::Pick { to, clear, set, mask } if exec => {
                    let from = if masks[*mask as usize] { *set } else { *clear };
                    x[*to as usize] = x[from as usize];
                }
                Step::Add { to, a, k } if exec => x[*to as usize] = (x[*a as usize] + k) & 31,
                Step::Pick { .. } | Step::Add { .. } => {}
                Step::If { mask, then, other, skip } => {
                    // (the steps under EXEC may write the mask: the console saved EXEC and tests
                    // what is left of it. The wave is this lane: a branch over the steps is taken
                    // where it is not in EXEC, and what they do to the masks is then not done)
                    let inside = exec && masks[*mask as usize];
                    if inside || !*skip {
                        model(then, inside, x, masks);
                    }
                    let left = exec && !inside;
                    if left || !*skip {
                        model(other, left, x, masks);
                    }
                }
                Step::Ladder { arms } => {
                    let mut here = exec;
                    for (test, mask, body) in arms {
                        model(std::slice::from_ref(test), here, x, masks);
                        let inside = here && masks[*mask as usize];
                        if inside {
                            model(body, true, x, masks);
                        }
                        here &= !inside;
                    }
                }
                Step::Loop { steps, until, most } => {
                    let mut here = exec;
                    let mut round = 0;
                    // (the wave is this lane: it goes round while the lane is in EXEC, once at least)
                    loop {
                        round += 1;
                        model(steps, here, x, masks);
                        if round >= *most || masks[*until as usize] {
                            here = false;
                        }
                        if !here {
                            break;
                        }
                    }
                }
            }
        }
    }

    /// The compute program of `steps`: numbers `v1..` from the root constants, masks from compares
    /// of them, and `v0` made of every number at the end, stored.
    fn program(steps: &[Step]) -> NativeProgram {
        let mut w = vec![NARROW.mov(5, 0x80)];
        w.extend([0xF408_0000 | 8 << 6 | 4 >> 1, 125 << 25]); // s_load_dwordx4 s[8:11], s[4:5]
        for n in 0..NUMBERS {
            w.push(vop1(0x01, 1 + n, n % 4)); // v_mov_b32 v<n+1>, s<n%4>
            w.push(vop2(0x16, 1 + n, 0x80 + 5 * (n / 4), 1 + n)); // v_lshrrev_b32 v<n+1>, 5*(n/4), v<n+1>
            w.push(vop2(0x1B, 1 + n, 0x80 + 31, 1 + n)); // v_and_b32 v<n+1>, 31, v<n+1>
        }
        for n in 0..MASKS {
            w.extend(vop3(0xC1, MASK + n, v(1 + n % NUMBERS), 0x80 + 4 * n + 2, 0)); // v_cmp_lt_u32
        }
        code(steps, 0, &mut w);
        w.push(vop1(0x01, 0, 0x80));
        for n in 0..NUMBERS {
            w.push(vop2(0x1A, 0, 0x85, 0)); // v_lshlrev_b32 v0, 5, v0
            w.push(vop2(0x1D, 0, v(1 + n), 0)); // v_xor_b32 v0, v<n+1>, v0
        }
        w.extend([0xE000_0000 | 0x1C << 18, 0x80 << 24 | (8 >> 2) << 16]); // buffer_store_dword v0, s[8:11]
        w.push(END);
        NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
            vgprs: 16,
            layout: vec![
                RootParam { root: RootType::Constants, table_offset_dwords: 0, sgprs: 4, base_register: 0, user_data: 0, slot: 0 },
                RootParam { root: RootType::Table, table_offset_dwords: 0, sgprs: 1, base_register: 0, user_data: 4, slot: 1 },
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
            io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [1, 1, 1] }),
            code: w.iter().flat_map(|w| w.to_le_bytes()).collect(),
        }
    }

    /// What [`program`] stores for the root constants `case`, by the model.
    fn expected(steps: &[Step], case: [u32; 4]) -> u32 {
        let mut x: Vec<u32> = (0..NUMBERS as usize).map(|n| case[n % 4]).collect();
        for (n, x) in x.iter_mut().enumerate() {
            *x = (*x >> (5 * (n / 4))) & 31;
        }
        let mut masks: Vec<bool> = (0..MASKS as usize).map(|n| x[n % NUMBERS as usize] < 4 * n as u32 + 2).collect();
        model(steps, true, &mut x, &mut masks);
        x.iter().fold(0, |v0, x| v0 << 5 ^ x)
    }

    #[test]
    fn a_mask_asked_by_the_path_is_the_consoles_on_warp() {
        let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(true).expect("WARP with SM 6.6");
        let mut d = Dice(0x2545_F491);
        let (mut whole, mut left, mut changed, mut checked) = (0, 0, 0, 0);
        for n in 0..60 {
            let count = 4 + d.next(9);
            let steps = steps(&mut d, count, 0);
            let native = program(&steps);
            let off = with_pixel_masks(false, 0, || lowered(&native, Vec::new(), Vec::new()));
            let before = pixel_masks_done();
            let on = with_pixel_masks(true, 0, || lowered(&native, Vec::new(), Vec::new()));
            let after = pixel_masks_done();
            whole += after[1] - before[1];
            left += after[2] - before[2];
            changed += u32::from(on.dxil != off.dxil);
            let cases: Vec<[u32; 4]> = (0..64).map(|_| std::array::from_fn(|_| d.next(1 << 12))).collect();
            let a = run(&host, &off, &cases, None).expect("off");
            let b = run(&host, &on, &cases, None).expect("on");
            for ((case, a), b) in cases.iter().zip(&a).zip(&b) {
                let want = expected(&steps, *case);
                assert_eq!((*a, *b), (want, want), "program {n}, case {case:#x?}: off, on");
                checked += 1;
            }
        }
        assert!(changed > 15 && left < whole, "{changed} programs changed, {whole} steps made as {left}: the test says little");
        eprintln!("LARP_MASK_BY_PATH: {checked} cases equal on WARP and to the model, {changed} of 60 programs changed, {whole} steps as {left}");
    }

    // ---- where killed pixels stop ----

    const SIDE: u32 = 64;

    /// The first scalar register of the masks of [`leaf`].
    const LIVE: u32 = 20;

    /// Where [`leaf`] has a loop over the first lane's value ([`by_value`]).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Rounds {
        None,
        /// Right behind the first kill, in its branch, where EXEC holds only the killed lanes of the
        /// quads still live: once those are discarded, no lane there is one the host's wave
        /// operations see.
        Killed,
        /// Past the branch, where the killed lanes run beside the live ones.
        Joined,
    }

    /// The console compiler's loop over the values of `v12`: each round takes the lanes whose value
    /// is the first lane's, which work `v13` out of that scalar, and goes on with the others. A lane
    /// that never finds its value in the first lane's leaves at the iteration limit without its `v13`.
    fn by_value(w: &mut Vec<u32>, m: Masks) {
        let (before, same, left, first) = (24, 26, 28, 30);
        w.push(m.mov(before, EXEC));
        let top = w.len();
        w.push(vop1(0x02, first, v(12))); // v_readfirstlane_b32
        w.extend(vop3(0xC2, same, first, v(12), 0)); // v_cmp_eq_u32_e64
        w.push(m.and_saveexec(left, same));
        w.push(vop1(0x06, 13, first)); // v_cvt_f32_u32
        w.extend([vop2(0x08, 13, LITERAL, 13), 0.75f32.to_bits()]);
        w.push(m.op2(XOR, EXEC, EXEC, left));
        let at = w.len();
        w.push(sopp(9, jump(at, top))); // s_cbranch_execnz
        w.push(m.mov(EXEC, before));
    }

    /// A leaf's pixel program: `v2` and `v3` are the pixel's place; those left of a slanted line go
    /// into a branch where some are killed; past the branch every pixel works out a colour with
    /// quad reads of its neighbours, a loop's worth of it, and a second kill stands just before the
    /// export. With `rounds`, a loop over the first lane's value stands behind the first kill, and
    /// what it made of each lane is in the colour, the lane's own and its neighbour's.
    fn leaf(wide: bool, rounds: Rounds) -> NativeProgram {
        let m = Masks { wide };
        let f = |x: f32| x.to_bits();
        let (test, saved, on) = (10, 12, 14);
        let mut w = vec![m.mov(LIVE, EXEC), m.wqm(EXEC, EXEC)];
        for (dst, chan) in [(2, 0), (3, 1)] {
            w.push(0xC800_0000 | dst << 18 | chan << 8); // v_interp_p1_f32
            w.push(0xC801_0000 | dst << 18 | chan << 8 | 1); // v_interp_p2_f32
        }
        // v4 = fract(x * 0.17 + y * 0.09), v5 = fract(x * 0.031 - y * 0.23)
        w.extend([vop2(0x08, 4, LITERAL, 2), f(0.17)]);
        w.extend([vop2(0x08, 6, LITERAL, 3), f(0.09)]);
        w.push(vop2(0x03, 4, v(6), 4));
        w.push(vop1(0x20, 4, v(4)));
        w.extend([vop2(0x08, 5, LITERAL, 2), f(0.031)]);
        w.extend([vop2(0x08, 6, LITERAL, 3), f(-0.23)]);
        w.push(vop2(0x03, 5, v(6), 5));
        w.push(vop1(0x20, 5, v(5)));
        if rounds != Rounds::None {
            // v12 = v4 in eighths, a number most neighbours differ in; v13 = v4 where no loop writes it
            w.extend([vop2(0x08, 12, LITERAL, 4), f(8.0)]);
            w.push(vop1(0x07, 12, v(12))); // v_cvt_u32_f32
            w.push(vop1(0x01, 13, v(4)));
        }
        // the branch: v4 < 0.625
        w.extend([0xBE80_0300 | 1 << 16 | LITERAL, f(0.625)]); // s_mov_b32 s1, 0.625
        w.extend(vop3(0x01, test, v(4), 1, 0)); // v_cmp_lt_f32_e64
        w.push(m.and_saveexec(saved, test));
        let over = w.len();
        w.push(0); // s_cbranch_execz -> join
        // in it: v5 < 0.75 is killed
        w.extend([0xBE80_0300 | 1 << 16 | LITERAL, f(0.75)]);
        w.push(0x7C00_0000 | 0x14 << 17 | 5 << 9 | 1); // v_cmpx_gt_f32 s1, v5
        let none = w.len();
        w.push(0); // s_cbranch_execz -> join
        w.push(m.op2(ANDN2, LIVE, LIVE, EXEC));
        let dead = w.len();
        w.push(0); // s_cbranch_scc0 -> out
        w.push(m.wqm(on, LIVE));
        w.push(m.op2(AND, EXEC, EXEC, on));
        if rounds == Rounds::Killed {
            by_value(&mut w, m);
        }
        let join = w.len();
        w[over] = sopp(8, jump(over, join));
        w[none] = sopp(8, jump(none, join));
        w.push(m.wqm(on, LIVE));
        w.push(m.op2(AND, EXEC, saved, on));
        if rounds == Rounds::Joined {
            by_value(&mut w, m);
        }
        // the colour: v7 = x * x / 64, v8 its difference across the quad, v9 the same downwards of v5
        w.push(vop2(0x08, 7, v(2), 2));
        w.extend([vop2(0x08, 7, LITERAL, 7), f(1.0 / 64.0)]);
        let quad = |w: &mut Vec<u32>, dst: u32, src: u32, lane: u32| w.extend([0xD8D4_8000 | lane * 0x55, dst << 24 | src]);
        quad(&mut w, 8, 7, 1);
        quad(&mut w, 9, 7, 0);
        w.push(vop2(0x04, 8, v(8), 9)); // v_sub_f32
        quad(&mut w, 9, 5, 2);
        quad(&mut w, 10, 5, 0);
        w.push(vop2(0x04, 9, v(9), 10));
        if rounds != Rounds::None {
            // (and v13: the last pixel's of the quad, killed or not, and the pixel's own)
            quad(&mut w, 14, 13, 3);
            w.push(vop2(0x03, 8, v(14), 8));
            w.push(vop2(0x03, 9, v(13), 9));
        }
        // a long way to go: v11 worked over forty times
        w.push(vop1(0x01, 11, v(4)));
        for k in 0..40u32 {
            w.extend([vop2(0x08, 11, LITERAL, 11), f(1.5 + k as f32 / 64.0)]);
            w.push(vop1(0x20, 11, v(11)));
        }
        // the second kill: v11 < 0.125
        w.extend([0xBE80_0300 | 1 << 16 | LITERAL, f(0.125)]);
        w.push(m.mov(saved, EXEC));
        w.push(0x7C00_0000 | 0x14 << 17 | 11 << 9 | 1); // v_cmpx_gt_f32 s1, v11
        w.push(m.op2(ANDN2, LIVE, LIVE, EXEC));
        let late = w.len();
        w.push(0); // s_cbranch_scc0 -> out
        w.push(m.wqm(on, LIVE));
        w.push(m.op2(AND, EXEC, saved, on));
        w.push(m.op2(AND, EXEC, EXEC, LIVE));
        w.extend([0xF800_180F, 11 << 24 | 9 << 16 | 8 << 8 | 7]); // exp mrt0 v7, v8, v9, v11 done vm
        w.push(END);
        let out = w.len();
        w[dead] = sopp(4, jump(dead, out));
        w[late] = sopp(4, jump(late, out));
        w.push(m.mov(EXEC, 0x80));
        w.extend([0xF800_1890, 0]); // exp null done vm
        w.push(END);
        NativeProgram {
            stage: HwStage::Ps,
            wave64: wide,
            vgprs: 16,
            layout: Vec::new(),
            used: Vec::new(),
            io: StageIo::Ps {
                inputs: vec![PsInput {
                    usage: Usage::Generic,
                    row: 0,
                    mask: 3,
                    attr: 0,
                    flat: false,
                    fp16: false,
                    pack2: false,
                    row2: 0,
                }],
                input_addr: 1 << 1,
                db_shader_control: 0,
                cb_shader_mask: 0xF,
                patches: Vec::new(),
            },
            code: w.iter().flat_map(|w| w.to_le_bytes()).collect(),
        }
    }

    fn element(name: &str, kind: u8, comp: u8, interp: u8, row: u32, cols: u8, usage: u8) -> SigElement {
        SigElement { name: name.into(), index: 0, kind, comp, interp, row: Some(row), col: 0, cols, usage, half: false }
    }

    /// One triangle over the whole target, whose attribute 0 is the pixel's place in it times
    /// `scale`.
    fn screen(scale: [f32; 2]) -> HostShader {
        let mut s = Shader::new(false);
        let b = s.entry;
        s.inputs = vec![element("SV_VertexID", 1, 5, 0, 0, 1, 1)];
        s.outputs = vec![element("TEXCOORD", 0, 9, 2, 0, 4, 15), element("SV_Position", 3, 9, 4, 1, 4, 15)];
        let none = s.m.undef(s.t.i32);
        let args = [s.m.i32(0), s.m.i32(0), s.m.i8(0), none];
        let id = s.op(b, "loadInput.i32", Attr::ReadNone, s.t.i32, 4, &args);
        let one = s.m.i32(1);
        let bits = [s.m.bin(b, Bin::And, id, one), s.m.bin(b, Bin::LShr, id, one)];
        let mut place = Vec::new();
        let mut pixel = Vec::new();
        for (k, bit) in bits.into_iter().enumerate() {
            // -1 or 3 of the screen; 0 or twice its side in pixels, y down
            let bit = s.m.cast(b, Cast::UiToFp, bit, s.t.f32);
            let (four, less) = (s.m.f32(4.0f32.to_bits()), s.m.f32((-1.0f32).to_bits()));
            let x = s.m.bin(b, Bin::Mul, bit, four);
            place.push(s.m.bin(b, Bin::Add, x, less));
            let (far, start) = if k == 0 { (2.0, 0.0) } else { (-2.0, 1.0) };
            let side = SIDE as f32 * scale[k];
            let (far, start) = (s.m.f32((far * side).to_bits()), s.m.f32((start * side).to_bits()));
            let x = s.m.bin(b, Bin::Mul, bit, far);
            pixel.push(s.m.bin(b, Bin::Add, x, start));
        }
        let (zero, one) = (s.m.f32(0), s.m.f32(1.0f32.to_bits()));
        place.extend([zero, one]);
        pixel.extend([zero, one]);
        for (output, values) in [(0u32, pixel), (1, place)] {
            for (col, x) in values.into_iter().enumerate() {
                let args = [s.m.i32(output), s.m.i32(0), s.m.i8(col as u8), x];
                s.op(b, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &args);
            }
        }
        s.m.terminate(b, Term::Ret);
        HostShader {
            stage: HwStage::Vs,
            dxil: s.finish(),
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            promoted_cbvs: Vec::new(),
            list_block: Vec::new(),
        }
    }

    /// The picture `ps` draws over a target cleared to -7, its attribute scaled by `scale`: its
    /// floats, four a pixel.
    fn draw(host: &Host, ps: &HostShader, scale: [f32; 2]) -> Vec<u32> {
        let (root, pso) = host.pipeline(&screen(scale), ps).expect("pipeline");
        let device = &host.device;
        let pitch = (16 * SIDE).next_multiple_of(256);
        // SAFETY: D3D12 calls on live objects; everything outlives the wait below.
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .unwrap();
            let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
            let clear = [-7.0f32; 4];
            let format = DXGI_FORMAT_R32G32B32A32_FLOAT;
            let mut target: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &D3D12_RESOURCE_DESC {
                        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                        Width: u64::from(SIDE),
                        Height: SIDE,
                        DepthOrArraySize: 1,
                        MipLevels: 1,
                        Format: format,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                        ..Default::default()
                    },
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    Some(&D3D12_CLEAR_VALUE { Format: format, Anonymous: D3D12_CLEAR_VALUE_0 { Color: clear } }),
                    &mut target,
                )
                .unwrap();
            let target = target.unwrap();
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                    NumDescriptors: 1,
                    ..Default::default()
                })
                .unwrap();
            let at = heap.GetCPUDescriptorHandleForHeapStart();
            device.CreateRenderTargetView(&target, None, at);
            let back = buffer(device, u64::from(pitch * SIDE), D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            list.SetGraphicsRootSignature(&root);
            list.SetPipelineState(&pso);
            for param in 0..2 {
                list.SetGraphicsRoot32BitConstants(param, 1, [0u32].as_ptr().cast(), 0);
            }
            let zeros = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            assert!(ps.root_srvs.is_empty() && ps.root_uavs.is_empty(), "the program reads no memory");
            for (k, _) in ps.root_cbvs.iter().enumerate() {
                list.SetGraphicsRootConstantBufferView(2 + k as u32, zeros.GetGPUVirtualAddress());
            }
            list.RSSetViewports(&[D3D12_VIEWPORT { Width: SIDE as f32, Height: SIDE as f32, MaxDepth: 1.0, ..Default::default() }]);
            list.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: SIDE as i32, bottom: SIDE as i32 }]);
            list.OMSetRenderTargets(1, Some(&at), false, None);
            list.ClearRenderTargetView(at, &clear, None);
            list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.DrawInstanced(3, 1, 0, 0);
            list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&back),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: SIDE, Height: SIDE, Depth: 1, RowPitch: pitch },
                    },
                },
            };
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&target),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
            list.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.Signal(&fence, 1).unwrap();
            let start = std::time::Instant::now();
            while fence.GetCompletedValue() < 1 {
                device.GetDeviceRemovedReason().expect("the device");
                assert!(start.elapsed().as_secs() < 60, "a minute");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let mut p = std::ptr::null_mut();
            back.Map(0, None, Some(&mut p)).unwrap();
            let words = std::slice::from_raw_parts(p.cast::<u32>(), (pitch * SIDE / 4) as usize);
            let picture = words.chunks((pitch / 4) as usize).flat_map(|row| row[..4 * SIDE as usize].to_vec()).collect();
            back.Unmap(0, None);
            picture
        }
    }

    #[test]
    fn a_leaf_is_the_same_wherever_its_killed_pixels_stop_on_warp() {
        let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(true).expect("WARP with SM 6.6");
        let ps = |wide: bool, rounds: Rounds, path: bool, kills: u8| {
            with_pixel_masks(path, kills, || {
                let native = leaf(wide, rounds);
                lowered(&native, vec![element("TEXCOORD", 0, 9, 2, 0, 4, 3)], vec![element("SV_Target", 16, 9, 0, 0, 4, 15)])
            })
        };
        let cases = [false, true].map(|wide| [Rounds::None, Rounds::Killed, Rounds::Joined].map(|rounds| (wide, rounds)));
        for (wide, rounds) in cases.into_iter().flatten() {
            let (off, listing) = super::super::with_listing(|| ps(wide, rounds, false, 0));
            // (the loop is there as the console has it, asking the first lane)
            let counts = listing.expect("a listing").1;
            let first: usize = counts.iter().filter(|(k, _)| k.starts_with("dx.WaveReadLaneFirst")).map(|(_, n)| n).sum();
            assert_eq!(first > 0, rounds != Rounds::None, "{rounds:?}: {first} reads of the first lane");
            let want = draw(&host, &off, [1.0; 2]);
            let clear = (-7.0f32).to_bits();
            let drawn = want.chunks(4).filter(|p| p[0] != clear).count() as u32;
            // some of the pixels are killed at either place, and some are not
            assert!(drawn > SIDE * SIDE / 4 && drawn < SIDE * SIDE * 3 / 4, "{drawn} pixels drawn");
            for path in [false, true] {
                for kills in 0..=kill::ALL {
                    let before = pixel_masks_done();
                    let on = ps(wide, rounds, path, kills);
                    let after = pixel_masks_done();
                    let done: [u64; 3] = std::array::from_fn(|k| after[3 + k] - before[3 + k]);
                    let bit = |b: u8| u64::from(kills & b != 0);
                    let what = format!("kills {kills}, path {path}, wide {wide}, {rounds:?}");
                    assert_eq!(done, [bit(kill::AT_ONCE), bit(kill::LAST), bit(kill::TOGETHER)], "{what}");
                    // (its masks are short ones: asked by the path alone, they may come out as they were)
                    let same = on.dxil == off.dxil;
                    assert!(if kills != 0 { !same } else { path || same }, "{what}: {same}");
                    assert!(draw(&host, &on, [1.0; 2]) == want, "{what}: another picture");
                }
            }
            let lanes = if wide { 64 } else { 32 };
            eprintln!("LARP_PS_KILL: 16 pictures alike on WARP (waves of {lanes}, {rounds:?}), {drawn} pixels drawn");
        }
    }

    // ---- interpolated halves ----

    /// A pixel program that interpolates attribute 0's x and y as halves rounded toward zero into the
    /// two halves of `v5`, and shows x read as a float, y read as one by a mixed-precision
    /// multiply-add, y's bits as a number and x's square in 16-bit arithmetic.
    fn attributes() -> NativeProgram {
        const ROUND_MODE: u32 = 0x24;
        let interp = |high: bool, chan: u32| {
            let mut second = vop3(0x35A, 5, chan << 6, v(1), v(4)); // v_interp_p2_f16 v5
            second[0] |= u32::from(high) << 14;
            [vop3(0x342, 4, chan << 6, v(0), 0), second].concat() // (v_interp_p1ll_f16 v4 first)
        };
        let mut w = vec![sopp(ROUND_MODE, 3 << 2)];
        w.extend(interp(false, 0));
        w.extend(interp(true, 1));
        w.push(sopp(ROUND_MODE, 0));
        w.push(vop1(0x0B, 6, v(5))); // v_cvt_f32_f16 v6, v5
        w.extend([0xCC20_0000 | 1 << 11 | 7, v(5) | 242 << 9 | 128 << 18 | 1 << 27]); // v_fma_mix_f32 v7, v5.h, 1.0, 0
        w.push(vop2(0x16, 8, 0x90, 5)); // v_lshrrev_b32 v8, 16, v5
        w.push(vop1(0x06, 8, v(8))); // v_cvt_f32_u32 v8, v8
        w.push(vop2(0x35, 9, v(5), 5)); // v_mul_f16 v9, v5, v5
        w.push(vop1(0x0B, 9, v(9)));
        w.extend([0xF800_180F, 9 << 24 | 8 << 16 | 7 << 8 | 6]); // exp mrt0 v6, v7, v8, v9 done vm
        w.push(END);
        NativeProgram {
            stage: HwStage::Ps,
            wave64: false,
            vgprs: 16,
            layout: Vec::new(),
            used: Vec::new(),
            io: StageIo::Ps {
                inputs: vec![PsInput {
                    usage: Usage::Generic,
                    row: 0,
                    mask: 3,
                    attr: 0,
                    flat: false,
                    fp16: true,
                    pack2: false,
                    row2: 0,
                }],
                input_addr: 1 << 1,
                db_shader_control: 0,
                cb_shader_mask: 0xF,
                patches: Vec::new(),
            },
            code: w.iter().flat_map(|w| w.to_le_bytes()).collect(),
        }
    }

    /// `f` with the host taken to run native halves in the program `f` translates, in their safe
    /// form (`native`), or not to.
    fn with_native_halves<R>(native: bool, f: impl FnOnce() -> R) -> R {
        const HASH: u64 = 0x5EED_0F16_5EED_0F16;
        static LIST: [u64; 1] = [HASH];
        let _hash = super::super::by_hash::enter_hash(HASH);
        let list: &'static [u64] = if native { &LIST } else { &[] };
        let before = super::super::TEST_NATIVE_FP16_PROGRAMS.replace(Some(list));
        let host = lower::TEST_HOST_NATIVE_FP16.replace(Some(native));
        let r = super::super::with_native_fp16_safe(true, f);
        lower::TEST_HOST_NATIVE_FP16.set(host);
        super::super::TEST_NATIVE_FP16_PROGRAMS.set(before);
        r
    }

    #[test]
    fn an_interpolated_half_is_the_same_without_the_bit_path_on_warp() {
        let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(true).expect("WARP with SM 6.6");
        let ps = |native: bool, bits: u8| {
            with_native_halves(native, || {
                with_ps_halves(bits, || {
                    lowered(&attributes(), vec![element("TEXCOORD", 0, 9, 2, 0, 4, 3)], vec![element("SV_Target", 16, 9, 0, 0, 4, 15)])
                })
            })
        };
        let mut o4 = D3D12_FEATURE_DATA_D3D12_OPTIONS4::default();
        // SAFETY: a plain feature query with a valid out pointer.
        let halves_run = unsafe {
            host.device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS4, (&raw mut o4).cast(), size_of_val(&o4) as u32)
        }
        .is_ok()
            && o4.Native16BitShaderOpsSupported.as_bool();
        eprintln!("LARP_PS_HALVES: native halves on this WARP: {halves_run}");
        // attributes of many mantissa bits, of both signs, from 0.0005 to 47, all of them normal halves
        let scales = [[0.731_234_5, 0.013_123_4], [-0.731_234_5, -0.013_123_4], [0.000_987_6, -0.312_345_6]];
        for native in [false, true] {
            if native && !halves_run {
                continue;
            }
            let off = ps(native, 0);
            for scale in scales {
                let want = draw(&host, &off, scale);
                // the console's own rule, on the processor: the pixel's place, cut to eleven bits
                for (n, pixel) in want.chunks(4).enumerate() {
                    let place = [n as u32 % SIDE, n as u32 / SIDE].map(|p| p as f32 + 0.5);
                    for k in 0..2 {
                        let (got, exact) = (f32::from_bits(pixel[k]), f64::from(place[k]) * f64::from(scale[k]));
                        assert!(pixel[k] & 0x1FFF == 0, "pixel {n}: {got} is no half");
                        // (and what WARP's interpolation is off by, across the screen)
                        let near = (f64::from(got) - exact).abs() <= exact.abs() / 1024.0 + f64::from(scale[k].abs()) * 1e-4;
                        assert!(near, "native {native}, pixel {n}: {got} for {exact}");
                    }
                }
                for bits in 1..=halves::ALL {
                    let before = pixel_masks_done();
                    let on = ps(native, bits);
                    let after = pixel_masks_done();
                    assert_eq!(after[6] - before[6], if bits & halves::INPUTS != 0 { 2 } else { 0 }, "bits {bits}");
                    if bits & halves::INPUTS != 0 {
                        assert!(on.dxil.len() < off.dxil.len(), "bits {bits}: not shorter");
                    }
                    assert!(draw(&host, &on, scale) == want, "bits {bits}, native {native}, scale {scale:?}: another picture");
                }
            }
        }
    }
}
