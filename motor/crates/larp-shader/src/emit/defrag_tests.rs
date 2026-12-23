//! The DefragHeap programs (`by_hash/defrag.rs`) in lane pairs on a host of 32-lane waves.
//!
//! The containers are the title's and are not in the repository: the tests read them from the
//! folder `LARP_DEFRAG_DIR` and pass without them.
//!
//! They run the translation as the title gets it: with `LARP_PROMOTE_TABLE_CBV` and
//! `LARP_LIST_WORD_ROOT` as they are set (both on by default), the constants bound as a root
//! view of their own and the list's words given as root constants.

use super::HostShader;

/// The container of `hash` in `LARP_DEFRAG_DIR`, if the folder is there.
fn container(hash: &str) -> Option<Vec<u8>> {
    let dir = std::env::var_os("LARP_DEFRAG_DIR")?;
    let file = std::fs::read_dir(dir).ok()?.flatten().find(|e| {
        e.file_name()
            .to_string_lossy()
            .contains(&format!("{hash}.cdxil"))
    })?;
    std::fs::read(file.path()).ok()
}

/// `hash`'s program translated for a host of 32-lane waves (as on NVIDIA).
pub(super) fn translated(hash: &str) -> Option<HostShader> {
    let bytes = container(hash)?;
    super::set_host_max_wave(32);
    let r = super::translate(&bytes);
    super::set_host_max_wave(0);
    Some(r.unwrap_or_else(|e| panic!("{hash}: {e:?}")))
}

#[test]
fn defrag_programs_are_pairs_of_waves_of_32() {
    for hash in ["02384a60fda6f2d0", "22338086ea4c5364"] {
        let Some(s) = translated(hash) else { continue };
        assert!(super::form_taken().starts_with("lane pairs"), "{hash}: {}", super::form_taken());
        eprintln!(
            "{hash}: user_data {:?} cbvs {:?} srvs {:?} uavs {:?} slot_views {:?} indexed {:?}",
            s.user_data, s.root_cbvs, s.root_srvs, s.root_uavs, s.slot_views, s.root_indexed_views
        );
    }
}

#[cfg(windows)]
mod on_gpu {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::Interface;

    use super::super::HostShader;
    use super::super::buffer_tests::gpu::{buffer, device, transition};
    use super::super::host::Host;

    /// Bytes of the heap, of u8 (the relocation list) and of the constants.
    pub const HEAP: u64 = 1 << 20;
    const LIST: u64 = 1 << 16;
    const ARGS: u64 = 256;
    const CONSTANTS: u64 = 256;

    /// What the program wrote: the heap, `u8` (pairs of payload offsets) and `u9` (the
    /// indirect arguments).
    pub struct Out {
        pub heap: Vec<u32>,
        pub list: Vec<u32>,
        pub args: Vec<u32>,
    }

    /// Runs `shader` (one group) over `heap` and the constants `cb`, as the console would
    /// have it set up: table 1 of the stage lists the views of u6 (the heap), u9 (the
    /// arguments), u8 (the list) and b5 (the constants) at host view slots 1 to 4.
    pub fn run(
        host: &Host,
        shader: &HostShader,
        heap: &[u32],
        cb: &[u32; 9],
    ) -> Result<Out, String> {
        let (root, pso) = host.compute_pipeline(shader)?;
        let device = &host.device;
        let upload = |words: &[u32], size: u64| {
            let b = buffer(
                device,
                size,
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            );
            let mut p = std::ptr::null_mut();
            // SAFETY: a mapped upload buffer of `size` bytes, written within it.
            unsafe {
                b.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
                std::ptr::write_bytes(p.cast::<u8>(), 0, size as usize);
                std::ptr::copy_nonoverlapping(words.as_ptr(), p.cast::<u32>(), words.len());
                b.Unmap(0, None);
            }
            Ok::<_, String>(b)
        };
        // SAFETY: D3D12 calls on live objects with valid descriptions; every resource outlives
        // the list's execution (waited for below).
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;
            let alloc: ID3D12CommandAllocator = device
                .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
                .map_err(|e| e.to_string())?;
            let list: ID3D12GraphicsCommandList = device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None)
                .map_err(|e| e.to_string())?;
            let sizes = [HEAP, ARGS, LIST, CONSTANTS];
            let gpu: Vec<ID3D12Resource> = sizes
                .iter()
                .map(|&n| {
                    buffer(
                        device,
                        n,
                        D3D12_HEAP_TYPE_DEFAULT,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                    )
                })
                .collect();
            let mut cbw = [0u32; 64];
            cbw[..9].copy_from_slice(cb);
            let mut sources = vec![upload(heap, HEAP)?, upload(&[], ARGS)?, upload(&[], LIST)?];
            // (the constants: dword `i` of the console's 16-byte rows as the program reads them)
            sources.push(upload(&cbw, CONSTANTS)?);
            for (g, s) in gpu.iter().zip(&sources) {
                list.CopyResource(g, s);
            }
            let barriers: Vec<_> = gpu
                .iter()
                .map(|g| {
                    transition(
                        g,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    )
                })
                .collect();
            list.ResourceBarrier(&barriers);
            let words = [1u32, 2, 3, 4]; // the host views of u6, u9, u8 and b5
            let table = upload(&words, 256)?; // t252
            let shifts = upload(&[], 1 << 16)?; // t253: no shift
            let heap_desc: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 16,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| e.to_string())?;
            let step = device
                .GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV)
                as usize;
            let cpu = heap_desc.GetCPUDescriptorHandleForHeapStart();
            for k in 0..16usize {
                let (target, bytes) = if (1..=4).contains(&k) {
                    (&gpu[[0, 1, 2, 3][k - 1]], sizes[k - 1])
                } else {
                    (&gpu[3], CONSTANTS)
                };
                let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV {
                            FirstElement: 0,
                            NumElements: (bytes / 4) as u32,
                            Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                            ..Default::default()
                        },
                    },
                };
                let at = D3D12_CPU_DESCRIPTOR_HANDLE {
                    ptr: cpu.ptr + k * step,
                };
                device.CreateUnorderedAccessView(target, None, Some(&view), at);
            }
            list.SetDescriptorHeaps(&[Some(heap_desc.clone())]);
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
            for (k, &(slot, kind)) in views.iter().enumerate() {
                let param = 1 + k as u32;
                match (slot, kind) {
                    (252, 1) => {
                        list.SetComputeRootShaderResourceView(param, table.GetGPUVirtualAddress())
                    }
                    (253, 1) => {
                        list.SetComputeRootShaderResourceView(param, shifts.GetGPUVirtualAddress())
                    }
                    // (b5, the table's fourth entry, bound as the title's bind does: its bytes)
                    (reg, 0) if shader.promoted_cbvs.contains(&(reg, 1, 24)) => {
                        list.SetComputeRootConstantBufferView(param, sources[3].GetGPUVirtualAddress())
                    }
                    other => return Err(format!("a root view the test does not give: {other:?}")),
                }
            }
            let mut ud = vec![0u32; shader.user_data_dwords().max(1) as usize];
            for u in &shader.user_data {
                match (u.root, u.slot) {
                    (crate::native::RootType::Table, 1) => ud[u.index as usize] = 0,
                    (crate::native::RootType::Other(super::super::USER_LIST_WORD), 1) => {
                        ud[u.index as usize] =
                            *words.get(u.dword as usize / 8).ok_or_else(|| format!("list word {}", u.dword))?;
                    }
                    other => return Err(format!("unexpected user data {other:?}")),
                }
            }
            list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
            list.Dispatch(1, 1, 1);
            let back: Vec<ID3D12Resource> = [HEAP, ARGS, LIST]
                .iter()
                .map(|&n| {
                    buffer(
                        device,
                        n,
                        D3D12_HEAP_TYPE_READBACK,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                    )
                })
                .collect();
            let barriers: Vec<_> = gpu[..3]
                .iter()
                .map(|g| {
                    transition(
                        g,
                        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    )
                })
                .collect();
            list.ResourceBarrier(&barriers);
            for (b, g) in back.iter().zip(&gpu[..3]) {
                list.CopyResource(b, g);
            }
            list.Close().map_err(|e| e.to_string())?;
            queue.ExecuteCommandLists(&[Some(list.cast().map_err(|e| e.to_string())?)]);
            let fence: ID3D12Fence = device
                .CreateFence(0, D3D12_FENCE_FLAG_NONE)
                .map_err(|e| e.to_string())?;
            queue.Signal(&fence, 1).map_err(|e| e.to_string())?;
            let start = std::time::Instant::now();
            while fence.GetCompletedValue() < 1 {
                if let Err(e) = device.GetDeviceRemovedReason() {
                    return Err(format!("device removed: {e}"));
                }
                if start.elapsed().as_secs() > 20 {
                    return Err("the dispatch did not complete".to_owned());
                }
                std::thread::yield_now();
            }
            let read = |r: &ID3D12Resource, n: u64| {
                let mut p = std::ptr::null_mut();
                r.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
                let v = std::slice::from_raw_parts(p.cast::<u32>(), (n / 4) as usize).to_vec();
                r.Unmap(0, None);
                Ok::<_, String>(v)
            };
            Ok(Out {
                heap: read(&back[0], HEAP)?,
                args: read(&back[1], ARGS)?,
                list: read(&back[2], LIST)?,
            })
        }
    }

    pub fn hardware() -> Option<Host> {
        device(false).ok()
    }
}

/// Writes block `[header, payload, footer]` at byte `at` of `heap`: `units` units of 16 bytes
/// of payload, headers and footers of 16; returns the byte after the block.
#[cfg(windows)]
fn put_block(heap: &mut [u32], at: u32, units: u32, allocated: bool, owner: u32) -> u32 {
    let tag = units | u32::from(allocated) << 31;
    let w = (at / 4) as usize;
    heap[w] = tag;
    heap[w + 1] = if allocated { owner } else { 0 };
    let footer = at + 16 + units * 16;
    let f = (footer / 4) as usize;
    heap[f] = tag;
    heap[f + 1] = 0xF007_0000;
    footer + 16
}

const HASHES: [&str; 2] = ["02384a60fda6f2d0", "22338086ea4c5364"];

/// A heap of blocks `(units, allocated)` from byte 0, and the constants for it.
#[cfg(windows)]
fn heap_of(blocks: &[(u32, bool)]) -> (Vec<u32>, Vec<(u32, u32, bool)>, [u32; 9]) {
    let mut heap = vec![0u32; (on_gpu::HEAP / 4) as usize];
    let mut at = 0;
    let mut layout = Vec::new(); // (header byte, units, allocated)
    for &(units, allocated) in blocks {
        layout.push((at, units, allocated));
        at = put_block(&mut heap, at, units, allocated, 0x1000 + at);
    }
    let &(h, units, _) = layout.last().expect("a block");
    let last_footer = h + 16 + units * 16;
    // shift 4 (units of 16 bytes), a block's two tags are 2 units, tags of 16 bytes, the first
    // block, the last footer, cap 1024
    (heap, layout, [0, 0, 0, 4, 2, 16, 0, last_footer, 1024])
}

/// What any run must satisfy, whatever the order the lanes raced in: `n` relocations
/// `(old payload, new payload)`, each of an allocated block into a free one below it that
/// holds it (in the heap as it came), no block twice, no destination used by two moves
/// except a free block's remainder behind the first, `args = (n, 1, 1)`. Returns `n`.
#[cfg(windows)]
fn check(layout: &[(u32, u32, bool)], out: &on_gpu::Out) -> usize {
    let n = out.args[0] as usize;
    assert_eq!(&out.args[..3], &[n as u32, 1, 1], "the indirect arguments");
    let payload = |h: u32| h + 16;
    let alloc: std::collections::HashMap<u32, u32> = layout
        .iter()
        .filter(|b| b.2)
        .map(|&(h, u, _)| (payload(h), u))
        .collect();
    let free: std::collections::HashMap<u32, u32> = layout
        .iter()
        .filter(|b| !b.2)
        .map(|&(h, u, _)| (payload(h), u))
        .collect();
    let mut olds = std::collections::HashSet::new();
    let mut taken: std::collections::HashMap<u32, Vec<(u32, u32)>> = Default::default(); // hole -> (new, units)
    for k in 0..n {
        let (old, new) = (out.list[2 * k], out.list[2 * k + 1]);
        let units = *alloc
            .get(&old)
            .unwrap_or_else(|| panic!("entry {k}: {old} is not an allocated block's payload"));
        assert!(olds.insert(old), "entry {k}: block {old} moved twice");
        // the destination lies inside a free block's payload, below the old place
        let (hole, hole_units) = free
            .iter()
            .map(|(&p, &u)| (p, u))
            .find(|&(p, u)| new >= p && new <= p + u * 16)
            .unwrap_or_else(|| panic!("entry {k}: {new} lies in no free block"));
        assert!(new < old, "entry {k}: {old} moved up to {new}");
        assert!(
            new + units * 16 <= hole + hole_units * 16,
            "entry {k}: block of {units} does not fit at {new}"
        );
        taken.entry(hole).or_default().push((new, units));
    }
    for (hole, mut moves) in taken {
        moves.sort_unstable();
        for w in moves.windows(2) {
            assert!(
                w[0].0 + w[0].1 * 16 + 32 <= w[1].0 + 0,
                "two moves overlap in the hole at {hole}: {w:?}"
            );
        }
    }
    n
}

#[cfg(windows)]
fn on_card(
    shader: &HostShader,
    layout_blocks: &[(u32, bool)],
) -> (Vec<(u32, u32, bool)>, on_gpu::Out) {
    let host = on_gpu::hardware().expect("a hardware device with SM 6.6");
    let (heap, layout, cb) = heap_of(layout_blocks);
    let out = on_gpu::run(&host, shader, &heap, &cb).expect("the dispatch");
    (layout, out)
}

#[cfg(windows)]
#[test]
fn defrag_pair_moves_the_block_above_the_hole() {
    let _one = super::host::GPU_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for hash in HASHES {
        let Some(shader) = translated(hash) else {
            continue;
        };
        // free 6, allocated 3: the block fits the hole and a remainder of less than 3 units, so it
        // takes the whole hole
        let (layout, out) = on_card(&shader, &[(6, false), (3, true)]);
        assert_eq!(check(&layout, &out), 1);
        assert_eq!(&out.list[..2], &[16 + 96 + 16 + 16, 16]);
        // free 4 under allocated 2, free 1 and allocated 5: nothing fits where it must go
        let (layout, out) = on_card(&shader, &[(4, false), (5, true), (1, false), (9, true)]);
        assert_eq!(check(&layout, &out), 0);
    }
}

/// One big free block under `n` pairs of an allocated block of 2 units and a free one of 1 (too
/// small for anything): every block fits only the big one, and they all go there, however the
/// lanes race: `n` moves, the lists spanning several 64-lane batches of both console waves.
#[cfg(windows)]
#[test]
fn defrag_pair_moves_every_block_into_the_big_hole() {
    let _one = super::host::GPU_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for hash in HASHES {
        let Some(shader) = translated(hash) else {
            continue;
        };
        for n in [1, 3, 31, 32, 33, 63, 64, 65, 127, 128, 129, 200, 300] {
            let mut blocks = vec![(2000, false)];
            for _ in 0..n {
                blocks.push((2, true));
                blocks.push((1, false));
            }
            for round in 0..3 {
                let (layout, out) = on_card(&shader, &blocks);
                let moved = check(&layout, &out);
                assert_eq!(moved, n, "{hash}: n {n}, round {round}");
            }
        }
    }
}

/// Random heaps (blocks of 1 to 40 units, allocated or free): whatever the lanes raced to,
/// the relocations hold the invariants ([`check`]), and the program is not stuck at any of
/// its five barriers (the dispatch completes).
#[cfg(windows)]
#[test]
fn defrag_pair_keeps_its_invariants_on_random_heaps() {
    let _one = super::host::GPU_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut seed = 0x1234_5678_9abc_def0u64;
    let mut next = move |m: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as u32 % m
    };
    for hash in HASHES {
        let Some(shader) = translated(hash) else {
            continue;
        };
        let mut moved = 0;
        for round in 0..300 {
            let count = 2 + next(if round % 10 == 0 { 400 } else { 60 }) as usize;
            let blocks: Vec<(u32, bool)> =
                (0..count).map(|_| (1 + next(40), next(3) != 0)).collect();
            let (layout, out) = on_card(&shader, &blocks);
            moved += check(&layout, &out);
        }
        eprintln!("{hash}: {moved} blocks moved in 300 random heaps");
        assert!(moved > 0);
    }
}
