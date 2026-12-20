//! The translator switches of the 16/12 batch of fork ideas (`lower::lote`), each
//! against its translation with the switch off:
//!
//! - `LARP_LEGACY_DENOM_FLOOR`: the proof, on the CPU, that a legacy product's test of a
//!   quotient `k / d` with `|d| <= 2^e`, `e <= floor(log2 |k|) + 124`, is always false
//!   (special values, denormals, ±0, NaN and infinities, a stride over every float, the
//!   host flushing denormals or not, the quotient rounded or a few ULP off); then a
//!   synthetic program run on WARP with the switch off and on, every case bit for bit.
//! - `LARP_INLINE_SHIFTS`: a raw view read through a table, its shift 0, 4, 8 or 12 bytes,
//!   run on WARP with the shifts in the host's table (off) and in the table word (on), and
//!   with the host's table of shifts all wrong under the switch (it is not read).
//!
//! (`LARP_BVH_SAME_PAGE` and `LARP_MEMORY_FAST_FAULT` run in `tests/lote_memory.rs`,
//! which has the memory directory.) WARP only: no test here touches the card.

use super::lower::{self, lote};

/// The legacy product of the console as the translation computes it, with `full` both
/// factors tested (`select(a == 0 || b == 0, +0, a * b)`) or only `a`; `ftz`: the host
/// flushes denormal inputs and results.
fn legacy(a: f32, b: f32, full: bool, ftz: bool) -> f32 {
    let (a, b) = (flush(a, ftz), flush(b, ftz));
    let zero = a == 0.0 || (full && b == 0.0);
    if zero { 0.0 } else { flush(a * b, ftz) }
}

fn flush(x: f32, ftz: bool) -> f32 {
    if ftz && x != 0.0 && x.abs() < f32::MIN_POSITIVE { 0.0f32.copysign(x) } else { x }
}

/// Bits, with every NaN the same (no NaN's payload is kept by these forms).
fn bits(x: f32) -> u32 {
    if x.is_nan() { 0x7FC0_0000 } else { x.to_bits() }
}

/// A few special floats: zeros, the least and largest denormals, the least normal,
/// ones, large ones, infinities, a NaN.
const SPECIAL: [u32; 16] = [
    0x0000_0000, 0x8000_0000, 0x0000_0001, 0x8000_0001, 0x007F_FFFF, 0x0080_0000, 0x8080_0000, 0x3F80_0000,
    0xBF80_0000, 0x3F00_0000, 0x5380_0000, 0x7F7F_FFFF, 0xFF7F_FFFF, 0x7F80_0000, 0xFF80_0000, 0x7FC0_0000,
];

/// Every float bit pattern `step` apart, then the specials.
fn floats(step: u64) -> impl Iterator<Item = f32> {
    (0..=u64::from(u32::MAX)).step_by(step as usize).map(|b| f32::from_bits(b as u32)).chain(SPECIAL.map(f32::from_bits))
}

/// The quotient `k / d` as a host may give it: rounded, or `ulps` away (an approximate
/// reciprocal), flushed or not.
fn quotient(k: f32, d: f32, ulps: i32, ftz: bool) -> f32 {
    let q = flush(flush(k, ftz) / flush(d, ftz), ftz);
    if !q.is_finite() || q == 0.0 || ulps == 0 {
        return q;
    }
    flush(f32::from_bits((q.to_bits() as i32 + ulps) as u32), ftz)
}

#[test]
fn a_quotient_of_a_bounded_denominator_never_compares_equal_to_zero() {
    // (k, e): |d| <= 2^e with e at the switch's bound for k.
    let ks = [1.0f32, -1.0, 0.5, 3.0, -7.25, f32::MIN_POSITIVE, 1.0e30];
    let mut checked = 0u64;
    for &k in &ks {
        let e = k.abs().log2().floor() + 124.0;
        let bound = 2.0f64.powf(f64::from(e));
        for d in floats(4099).filter(|d| d.is_finite() && f64::from(d.abs()) <= bound) {
            for ftz in [false, true] {
                for ulps in [-3, 0, 3] {
                    let q = quotient(k, d, ulps, ftz);
                    assert!(flush(q, ftz) != 0.0, "k {k:e} d {d:e} ({:#x}) ftz {ftz} ulps {ulps}: q {q:e}", d.to_bits());
                    checked += 1;
                }
            }
        }
        // At the bound itself and just under.
        let top = bound.min(f64::from(f32::MAX)) as f32;
        for d in [top, -top, f32::from_bits(top.to_bits() - 1)] {
            for ftz in [false, true] {
                assert!(quotient(k, d, 3, ftz) != 0.0 && quotient(k, d, -3, ftz) != 0.0, "k {k:e} d {d:e}");
            }
        }
    }
    assert!(checked > 1_000_000, "{checked}");
}

#[test]
fn past_the_bound_a_quotient_can_be_zero() {
    // The bound is needed: 2^127 / 1 ... a denominator of 2^127 gives 2^-127 for k = 1, a
    // denormal a flushing host makes 0.
    let d = 2.0f32.powi(127);
    assert_eq!(flush(1.0 / d, true), 0.0);
    assert!(1.0f32.log2().floor() + 124.0 < 127.0);
}

#[test]
fn the_legacy_test_of_such_a_quotient_can_go() {
    // For every other factor `a` and denominator `d` in the bound: both factors tested,
    // and only `a`, give the same bits, flushing or not, rounded or not.
    let mut checked = 0u64;
    for &k in &[1.0f32, -2.0, 0.75] {
        let e = k.abs().log2().floor() + 124.0;
        let bound = 2.0f64.powf(f64::from(e));
        let ds: Vec<f32> = floats(1 << 19).filter(|d| d.is_finite() && f64::from(d.abs()) <= bound).collect();
        for a in floats(1 << 20) {
            for &d in &ds {
                for ftz in [false, true] {
                    for ulps in [-2, 0, 2] {
                        let q = quotient(k, d, ulps, ftz);
                        let (full, half) = (legacy(a, q, true, ftz), legacy(a, q, false, ftz));
                        assert_eq!(bits(full), bits(half), "a {a:e} k {k:e} d {d:e} ftz {ftz} ulps {ulps}");
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 10_000_000, "{checked}");
}

#[test]
fn the_switches_are_among_the_cache_keys() {
    for (_, name) in lote::NAMES {
        assert!(crate::SWITCHES.contains(&name), "{name}");
    }
    assert_eq!(lower::with_lote_switches(lote::INLINE_SHIFTS, lower::lote_switches), lote::INLINE_SHIFTS);
    assert_eq!(lower::with_lote_switches(0, lower::lote_switches), 0);
}

#[cfg(windows)]
mod warp {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::Interface;

    use super::super::buffer_tests::gpu::{buffer, device, run, transition};
    use super::super::host::Host;
    use super::super::{HostShader, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES, lower, validator};
    use super::lote;
    use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
    use crate::{io, ir, resource, structure};

    const END: u32 = 0xBF81_0000;
    const WAIT: u32 = 0xBF8C_0000;
    const LITERAL: u32 = 255;

    /// VOP1 `<op> v<dst>, <src>` (`src` an operand code: 256 + n for v<n>).
    fn vop1(op: u32, dst: u32, src: u32) -> u32 {
        0x7E00_0000 | dst << 17 | op << 9 | src
    }

    /// VOP2 `<op> v<dst>, <src0>, v<src1>`.
    fn vop2(op: u32, dst: u32, src0: u32, src1: u32) -> u32 {
        op << 25 | dst << 17 | src1 << 9 | src0
    }

    /// VOP3 `<op> v<dst>, <src0>, <src1>` with `abs` the operands' absolute-value bits.
    fn vop3(op: u32, dst: u32, src0: u32, src1: u32, abs: u32) -> [u32; 2] {
        [0xD400_0000 | op << 16 | abs << 8 | dst, src0 | src1 << 9]
    }

    /// SOP1 `s_mov_b32 s<dst>, <src>`.
    fn s_mov(dst: u32, src: u32) -> u32 {
        0xBE80_0300 | dst << 16 | src
    }

    /// `s_load_dwordx4 s[dst:dst+3], s[base:base+1], offset`.
    fn load_x4(dst: u32, base: u32, offset: u32) -> [u32; 2] {
        [0xF408_0000 | dst << 6 | base >> 1, 125 << 25 | offset]
    }

    /// MUBUF `<op> v<data>, v<addr>, s[rsrc:rsrc+3], 0` (`offen`: the address is the byte offset).
    fn mubuf(op: u32, data: u32, addr: u32, rsrc: u32, offen: bool) -> [u32; 2] {
        [0xE000_0000 | op << 18 | u32::from(offen) << 12, 0x80 << 24 | (rsrc >> 2) << 16 | data << 8 | addr]
    }

    fn v(n: u32) -> u32 {
        256 + n
    }

    /// A compute program of `code` (one thread): root constants in s0 to s3 and a view
    /// table at s4 whose entry 0 is a raw UAV and entry 1 (dword 8), if `second`, a raw
    /// SRV; translated with the batch's switches `mask`, validated by `dxil.dll`.
    fn translate(code: &[u32], second: bool, mask: u8) -> HostShader {
        let table = |kind, table_offset_dwords| UsedResource {
            kind,
            root: RootType::Table,
            table_offset_dwords,
            lower_bound: 0,
            stride: 0,
            dwords: 4,
            user_data: 4,
            slot: 1,
        };
        let mut used = vec![table(ResourceType::Uav, 0)];
        if second {
            used.push(table(ResourceType::Srv, 8));
        }
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
            vgprs: 16,
            layout: vec![
                RootParam { root: RootType::Constants, table_offset_dwords: 0, sgprs: 4, base_register: 0, user_data: 0, slot: 0 },
                RootParam { root: RootType::Table, table_offset_dwords: 0, sgprs: 1, base_register: 0, user_data: 4, slot: 1 },
            ],
            used,
            io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [1, 1, 1] }),
            code: code.iter().flat_map(|w| w.to_le_bytes()).collect(),
        };
        lower::with_lote_switches(mask, || {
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
            };
            if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
                let mut copy = shader.dxil.clone();
                v.validate(&mut copy).expect("DXIL validation failed");
            }
            shader
        })
    }

    fn warp() -> Host {
        device(true).expect("WARP with SM 6.6")
    }

    /// The legacy product of `v1` and the reciprocal of `|v1| + |v2| + |v3|` (or, with
    /// `squares`, of `v1² + v2² + v3²`), each input clamped to ±2^40 first (bounded, as
    /// the switch needs: a NaN gives -2^40), stored from `v0`.
    fn normal_code(squares: bool) -> Vec<u32> {
        let mut w = vec![s_mov(5, 0x80)];
        w.extend(load_x4(8, 4, 0));
        for i in 0..4 {
            w.push(vop1(0x01, i + 1, i)); // v_mov_b32 v<i+1>, s<i>
        }
        for r in 1..=3 {
            w.extend([vop2(0x10, r, LITERAL, r), (-(2.0f32.powi(40))).to_bits()]); // v_max_f32
            w.extend([vop2(0x0F, r, LITERAL, r), 2.0f32.powi(40).to_bits()]); // v_min_f32
        }
        if squares {
            w.push(vop2(0x08, 5, v(1), 1)); // v_mul_f32 v5, v1, v1
            w.push(vop2(0x1F, 5, v(2), 2)); // v_mac_f32 v5, v2, v2
            w.push(vop2(0x1F, 5, v(3), 3)); // v_mac_f32 v5, v3, v3
        } else {
            w.extend(vop3(0x103, 5, v(1), v(2), 0b011)); // v_add_f32 v5, |v1|, |v2|
            w.extend(vop3(0x103, 5, v(5), v(3), 0b010)); // v_add_f32 v5, v5, |v3|
        }
        w.push(vop1(0x2A, 6, v(5))); // v_rcp_f32 v6, v5
        w.push(vop2(0x07, 0, v(1), 6)); // v_mul_legacy_f32 v0, v1, v6
        w.extend(mubuf(0x1C, 0, 0, 8, false)); // buffer_store_dword v0
        w.push(END);
        w
    }

    #[test]
    fn legacy_denominator_floor_is_bit_exact_on_warp() {
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = warp();
        let values: Vec<u32> = super::SPECIAL
            .iter()
            .copied()
            .chain([0x3E80_0000, 0xC0A0_0000, 0x5380_0001, 0xD400_0000, 0x0040_0000, 0x1E3C_E508, 0x2000_0000])
            .collect();
        let mut cases = Vec::new();
        for &x in &values {
            for &y in &values {
                for &z in values.iter().step_by(3) {
                    cases.push([x, y, z, 0]);
                }
            }
        }
        for squares in [false, true] {
            let code = normal_code(squares);
            let off = translate(&code, false, 0);
            let before = lower::lote_counts()[1];
            let on = translate(&code, false, lote::LEGACY_DENOM_FLOOR);
            let fired = lower::lote_counts()[1] - before;
            assert!(fired >= 1, "squares {squares}: the switch left the guard");
            assert_ne!(off.dxil, on.dxil, "squares {squares}");
            let a = run(&host, &off, &cases, None).expect("off");
            let b = run(&host, &on, &cases, None).expect("on");
            for ((case, a), b) in cases.iter().zip(&a).zip(&b) {
                assert_eq!(a, b, "squares {squares} case {case:#x?}");
            }
            eprintln!("LARP_LEGACY_DENOM_FLOOR squares={squares}: {} cases equal on WARP, {fired} guard(s) narrowed", cases.len());
        }
    }

    /// Reads the dword at console byte `s0` of the raw SRV at table entry 1 and stores it at
    /// byte 0 of the raw UAV at entry 0.
    fn raw_read_code() -> Vec<u32> {
        let mut w = vec![s_mov(5, 0x80)];
        w.extend(load_x4(8, 4, 0));
        w.extend(load_x4(12, 4, 32));
        w.push(vop1(0x01, 1, 0)); // v_mov_b32 v1, s0
        w.push(WAIT);
        w.extend(mubuf(0x0C, 0, 1, 12, true)); // buffer_load_dword v0, v1, s[12:15] offen
        w.push(WAIT);
        w.extend(mubuf(0x1C, 0, 0, 8, false)); // buffer_store_dword v0, s[8:11]
        w.push(END);
        w
    }

    /// The source's dwords: dword `i` is `0xA0000000 + i`.
    const SOURCE_DWORDS: u32 = 1024;
    /// The console view's first byte in the source, by shift: 256 + shift (the host's raw
    /// view begins 16-aligned, at byte 256, `shift` bytes before it).
    fn view_start(shift: u32) -> u32 {
        256 + shift
    }

    /// Runs `shader` (of [`raw_read_code`]) for each case `(shift, offset)`: the table's
    /// list names, at entry 1, heap slot `1 + shift / 4`, a raw SRV of the source that
    /// begins `shift` bytes before the console's view; with `packed`, that word carries
    /// the shift in bits 29-30 and `shifts` is the host's table of shifts by slot (both runs: `shifts[slot]`).
    fn run_raw(host: &Host, shader: &HostShader, cases: &[(u32, u32)], packed: bool, shifts: [u32; 5]) -> Vec<u32> {
        let (root, pso) = host.compute_pipeline(shader).expect("pipeline");
        let device = &host.device;
        let n = cases.len() as u64;
        // SAFETY: D3D12 calls on live objects; everything outlives the wait below.
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .unwrap();
            let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
            let target = buffer(device, 256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let back = buffer(device, 4 * n, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let zeros = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            let upload = |words: &[u32], bytes: u64| {
                let b = buffer(device, bytes, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                let mut p = std::ptr::null_mut();
                b.Map(0, None, Some(&mut p)).unwrap();
                std::ptr::write_bytes(p.cast::<u8>(), 0, bytes as usize);
                std::ptr::copy_nonoverlapping(words.as_ptr(), p.cast::<u32>(), words.len());
                b.Unmap(0, None);
                b
            };
            let source = upload(&(0..SOURCE_DWORDS).map(|i| 0xA000_0000 + i).collect::<Vec<_>>(), 4 * u64::from(SOURCE_DWORDS));
            // A list of 16 dwords per case: entry 0 the target (slot 0), entry 1 the view.
            let mut list_words = vec![0u32; 16 * cases.len()];
            for (c, &(shift, _)) in cases.iter().enumerate() {
                let slot = 1 + shift / 4;
                list_words[16 * c + 1] = if packed { slot | (shift / 4) << super::super::SHIFT_IN_WORD_AT } else { slot };
            }
            let lists = upload(&list_words, (64 * cases.len() as u64).max(256));
            let shift_table = upload(&shifts, 1 << 16);
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 8,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .unwrap();
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let cpu = heap.GetCPUDescriptorHandleForHeapStart();
            let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV { FirstElement: 0, NumElements: 64, Flags: D3D12_BUFFER_UAV_FLAG_RAW, ..Default::default() },
                },
            };
            device.CreateUnorderedAccessView(&target, None, Some(&uav), cpu);
            for k in 0..4u32 {
                let shift = 4 * k;
                let first = (view_start(shift) - shift) / 4;
                let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV {
                            FirstElement: u64::from(first),
                            NumElements: 128,
                            Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                            ..Default::default()
                        },
                    },
                };
                let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + (1 + k as usize) * step };
                device.CreateShaderResourceView(&source, Some(&srv), at);
            }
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
                    0 => list.SetComputeRootConstantBufferView(param, zeros.GetGPUVirtualAddress()),
                    1 if slot == SLOT_TABLES => list.SetComputeRootShaderResourceView(param, lists.GetGPUVirtualAddress()),
                    1 if slot == SLOT_SHIFTS => list.SetComputeRootShaderResourceView(param, shift_table.GetGPUVirtualAddress()),
                    1 if slot == SLOT_STRIDES => list.SetComputeRootShaderResourceView(param, zeros.GetGPUVirtualAddress()),
                    1 => list.SetComputeRootShaderResourceView(param, zeros.GetGPUVirtualAddress()),
                    _ => {
                        let b = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                        list.SetComputeRootUnorderedAccessView(param, b.GetGPUVirtualAddress());
                        scratch.push(b);
                    }
                }
            }
            let dwords = shader.user_data_dwords().max(1) as usize;
            for (i, &(_, offset)) in cases.iter().enumerate() {
                let mut ud = vec![0u32; dwords];
                for u in &shader.user_data {
                    ud[u.index as usize] = match (u.root, u.slot) {
                        (RootType::Constants, 0) => [offset, 0, 0, 0][u.dword as usize],
                        // The list's byte offset times 8.
                        (RootType::Table, 1) => 64 * i as u32 * 8,
                        (RootType::Other(crate::emit::USER_ZERO), 0) => 0,
                        // (a list word read as a root constant, `LARP_LIST_WORD_ROOT` on by default:
                        // the word this case's list holds at entry `dword / 8`, as the host's bind
                        // gives it, `larp-gpu` `State::list_word`; past the list's words, 0)
                        (RootType::Other(crate::emit::USER_LIST_WORD), _) => {
                            list_words.get(16 * i + (u.dword / 8) as usize).copied().unwrap_or(0)
                        }
                        other => panic!("unexpected user data {other:?}"),
                    };
                }
                list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
                list.Dispatch(1, 1, 1);
                list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                list.CopyBufferRegion(&back, 4 * i as u64, &target, 0, 4);
                list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
            }
            list.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.Signal(&fence, 1).unwrap();
            let start = std::time::Instant::now();
            while fence.GetCompletedValue() < 1 {
                device.GetDeviceRemovedReason().unwrap();
                assert!(start.elapsed().as_secs() < 120, "the dispatches did not complete");
                std::thread::yield_now();
            }
            let mut p = std::ptr::null_mut();
            back.Map(0, None, Some(&mut p)).unwrap();
            let out = std::slice::from_raw_parts(p.cast::<u32>(), cases.len()).to_vec();
            back.Unmap(0, None);
            drop(scratch);
            out
        }
    }

    #[test]
    fn inline_shifts_read_the_same_bytes_on_warp() {
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = warp();
        let code = raw_read_code();
        let off = translate(&code, true, 0);
        let before = lower::lote_counts()[0];
        let on = translate(&code, true, lote::INLINE_SHIFTS);
        assert!(lower::lote_counts()[0] > before, "no shift taken from the word");
        assert!(off.root_srvs.contains(&SLOT_SHIFTS), "{:?}", off.root_srvs);
        assert!(!on.root_srvs.contains(&SLOT_SHIFTS), "the table of shifts still read: {:?}", on.root_srvs);
        let mut cases = Vec::new();
        for shift in [0, 4, 8, 12] {
            // In the view, at its end, and offsets whose sum with the shift passes 2^32
            // (outside the console's view and the host's: zero).
            for offset in [0, 4, 8, 12, 16, 60, 252, 400, 0xFFFF_FFFC, 0xFFFF_FFF4, 0xFFFF_FFF0] {
                cases.push((shift, offset));
            }
        }
        let good = [0, 0, 4, 8, 12];
        let wrong = [0, 12, 8, 4, 0];
        let a = run_raw(&host, &off, &cases, false, good);
        let b = run_raw(&host, &on, &cases, true, good);
        let c = run_raw(&host, &on, &cases, true, wrong);
        for (i, &(shift, offset)) in cases.iter().enumerate() {
            let byte = u64::from(view_start(shift)) + u64::from(offset);
            let expected = if offset < 0x8000_0000 && byte < 4 * 128 + u64::from(view_start(shift) - shift) {
                0xA000_0000 + (byte / 4) as u32
            } else {
                a[i]
            };
            assert_eq!(a[i], expected, "off: shift {shift} offset {offset:#x}");
            assert_eq!(b[i], a[i], "on: shift {shift} offset {offset:#x}");
            assert_eq!(c[i], a[i], "on, host table of shifts wrong: shift {shift} offset {offset:#x}");
        }
        eprintln!("LARP_INLINE_SHIFTS: {} cases equal on WARP (shifts 0, 4, 8, 12; t253 not read)", cases.len());
    }
}
