#![cfg(feature = "host")]
//! The 16/12 batch's switches on title memory by address, on WARP, each against its
//! translation with the switch off (`larp_shader::emit::lote`):
//!
//! - `LARP_BVH_SAME_PAGE`: the emulated ray-tracing node test of a 128-byte box node at
//!   bytes of its 64 KiB page on both sides of `0xFFC0` (the second half in the same page,
//!   or in the next page in another copy at another offset, or in no copy), and of a node
//!   whose page has no copy;
//! - `LARP_MEMORY_FAST_FAULT`: the same programs (every access looks its page up, a
//!   missing one notes a fault), and single loads from pages with and without a copy.
//!
//! The four settings of the two switches give the same result dwords, copies and fault
//! notes, and the resident nodes the answer the node's boxes call for. WARP only (no card).
//! `cargo test -p larp-shader --features host --test lote_memory`.

use std::mem::ManuallyDrop;

use larp_shader::emit::host::Host;
use larp_shader::emit::{HostShader, MEMORY_FAULTS, SLOT_FAULTS, SLOT_MEMORY, USER_MEMORY_BASE, lote, with_lote_switches};
use larp_shader::native::RootType;
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

#[path = "page_boundaries/page_boundary_input.rs"]
mod page_boundary_input;
use page_boundary_input::boundary_container;

const PAGE: u64 = 0x1_0000;
const PAGE_WORDS: usize = 0x4000;
/// The node pages and the output's.
const NODE_PAGE: u64 = 0x50;
const OUTPUT_PAGE: u64 = 0x60;
const NULL: u32 = 125;

fn warp() -> Host {
    // SAFETY: plain DXGI/D3D12 calls with valid out pointers.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
        let adapter: IDXGIAdapter = factory.EnumWarpAdapter().unwrap();
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
        Host { device: device.unwrap() }
    }
}

fn v_mov(dst: u32, src: u32) -> u32 {
    0x7E00_0200 | dst << 17 | src
}

fn s_mov(dst: u32, src: u32) -> u32 {
    0xBE80_0300 | dst << 16 | src
}

/// `global_<op> v[addr:addr+1], v<data>/v<dst>, off offset:<offset>`.
fn global(opcode: u32, addr: u32, data: u32, dst: u32, offset: u32) -> [u32; 2] {
    [0xDC00_8000 | opcode << 18 | offset, dst << 24 | NULL << 16 | data << 8 | addr]
}

/// `image_bvh64_intersect_ray v[data:data+3], v[addr:addr+11], s[rsrc:rsrc+3]`.
fn bvh64(data: u32, addr: u32, rsrc: u32) -> [u32; 2] {
    [0xF000_0000 | (231 & 127) << 18 | 231 >> 7 | 0xF << 8 | 1 << 12 | 1 << 15, addr | data << 8 | (rsrc >> 2) << 16]
}

const WAIT: u32 = 0xBF8C_0000;
const END: u32 = 0xBF81_0000;

/// The ray: extent, origin, direction, inverse direction.
const RAY: [f32; 10] = [100.0, 0.0, 0.0, 0.0, 1.0, 0.5, 0.25, 1.0, 2.0, 4.0];
/// The node's child pointers.
const CHILDREN: [u32; 4] = [0x1005, 0x2005, 0x3005, 0x4005];

/// A node test of the 32-bit box node at the address in s[0:1] (as a 64-bit node pointer
/// of kind 5, base 0), its four result dwords stored at the address in s[2:3].
fn bvh_program() -> Vec<u8> {
    let mut code = vec![v_mov(0, 0), v_mov(1, 1)];
    for (k, f) in RAY.iter().enumerate() {
        code.extend([v_mov(2 + k as u32, 255), f.to_bits()]);
    }
    // The descriptor: base 0, boxes sorted (bit 63), triangles' barycentrics (bit 120), its type.
    for (k, w) in [0, larp_shader::bvh::BOX_SORT, 0, larp_shader::bvh::DESCRIPTOR_TYPE << 28 | larp_shader::bvh::RETURN_BARYCENTRICS]
        .into_iter()
        .enumerate()
    {
        code.extend([s_mov(16 + k as u32, 255), w]);
    }
    code.extend(bvh64(12, 0, 16));
    code.extend([WAIT, v_mov(16, 2), v_mov(17, 3)]);
    for k in 0..4 {
        code.extend(global(0x1C, 16, 12 + k, 0, 4 * k));
    }
    code.push(END);
    boundary_container(&code, 18, 4 << 1, [1, 1, 1])
}

/// A load of the dword at the address in s[0:1], stored at the address in s[2:3].
fn load_program() -> Vec<u8> {
    let mut code = vec![v_mov(0, 0), v_mov(1, 1)];
    code.extend(global(0x0C, 0, 0, 4, 0));
    code.extend([WAIT, v_mov(2, 2), v_mov(3, 3)]);
    code.extend(global(0x1C, 2, 4, 0, 0));
    code.push(END);
    boundary_container(&code, 5, 4 << 1, [1, 1, 1])
}

/// The bytes of a 32-bit box node: the children, then boxes 0 and 1 the ray misses and
/// boxes 2 and 3 (bytes 64 to 111, the node's second half) it enters at t 1 and 3.
fn box_node() -> [u32; 32] {
    let mut w = [0u32; 32];
    w[..4].copy_from_slice(&CHILDREN);
    let boxes: [[f32; 6]; 4] = [
        [0.0, 10.0, 10.0, 1.0, 11.0, 11.0],
        [-5.0, -5.0, -5.0, -4.0, -4.0, -4.0],
        [1.0, 0.0, 0.0, 2.0, 2.0, 2.0],
        [3.0, 0.0, 0.0, 4.0, 4.0, 4.0],
    ];
    for (b, f) in boxes.iter().enumerate() {
        for (k, x) in f.iter().enumerate() {
            w[4 + 6 * b + k] = x.to_bits();
        }
    }
    w
}

/// Title memory for one dispatch: copies (dwords), the directory's pages (page, copy
/// number from 1, byte of the page in the copy) and the fault notes.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Memory {
    copies: Vec<Vec<u32>>,
    pages: Vec<(u64, u32, u32)>,
    faults: Vec<u32>,
}

impl Memory {
    /// Copy 1 holds the node page from its byte 0; copy 2 the next page from its byte
    /// 0x100 (if `next`); copy 3 the output page. With `first` false the node page has none.
    fn new(first: bool, next: bool) -> Self {
        let pattern = |tag: u32, words: usize| (0..words as u32).map(|i| tag | i).collect::<Vec<_>>();
        let mut pages = vec![(OUTPUT_PAGE, 3, 0)];
        if first {
            pages.push((NODE_PAGE, 1, 0));
        }
        if next {
            pages.push((NODE_PAGE + 1, 2, 0x100));
        }
        Memory {
            copies: vec![pattern(0xA000_0000, PAGE_WORDS), pattern(0xB000_0000, PAGE_WORDS + 0x40), vec![0xCDCD_CDCD; 64]],
            pages,
            faults: vec![0; MEMORY_FAULTS as usize],
        }
    }

    /// Writes `words` at title address `address` in the copies that hold it.
    fn put(&mut self, address: u64, words: &[u32]) {
        for (k, &w) in words.iter().enumerate() {
            let a = address + 4 * k as u64;
            if let Some(&(_, copy, start)) = self.pages.iter().find(|p| p.0 == a / PAGE) {
                let at = (start as u64 + a % PAGE) / 4;
                self.copies[copy as usize - 1][at as usize] = w;
            }
        }
    }
}

fn buffer(host: &Host, bytes: u64, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
    let props = D3D12_HEAP_PROPERTIES { Type: heap, CreationNodeMask: 1, VisibleNodeMask: 1, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: if heap == D3D12_HEAP_TYPE_DEFAULT { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS } else { D3D12_RESOURCE_FLAG_NONE },
        ..Default::default()
    };
    let mut out = None;
    // SAFETY: valid descriptions and out pointer.
    unsafe { host.device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out) }.unwrap();
    out.unwrap()
}

fn write(resource: &ID3D12Resource, words: impl Iterator<Item = u32>) {
    // SAFETY: an upload buffer of at least these words, not yet submitted.
    unsafe {
        let mut p = std::ptr::null_mut();
        resource.Map(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }), Some(&mut p)).unwrap();
        for (i, w) in words.enumerate() {
            p.cast::<u32>().add(i).write(w);
        }
        resource.Unmap(0, None);
    }
}

fn transition(list: &ID3D12GraphicsCommandList, r: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) {
    let barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // The raw barrier borrows the resource; the caller owns it.
                pResource: ManuallyDrop::new(unsafe { std::mem::transmute_copy(r) }),
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
        ..Default::default()
    };
    // SAFETY: the resource is live and in `before`.
    unsafe { list.ResourceBarrier(&[barrier]) };
}

/// Runs `shader` once with root constants `args` over `memory`; the memory after.
fn dispatch(host: &Host, shader: &HostShader, args: [u32; 4], memory: &Memory) -> Memory {
    let d = &host.device;
    let (root, pso) = host.compute_pipeline(shader).unwrap();
    assert!(shader.root_cbvs.is_empty());
    assert_eq!(shader.root_srvs, [SLOT_MEMORY]);
    assert_eq!(shader.root_uavs, [SLOT_FAULTS]);
    let mut all: Vec<Vec<u32>> = memory.copies.clone();
    all.push(memory.faults.clone());
    let sizes: Vec<usize> = all.iter().map(Vec::len).collect();
    let offsets: Vec<usize> = sizes.iter().scan(0, |at, &n| Some(std::mem::replace(at, *at + n))).collect();
    let words: usize = sizes.iter().sum();
    let upload = buffer(host, 4 * words as u64, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
    let readback = buffer(host, 4 * words as u64, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
    let top = memory.pages.iter().map(|p| p.0).max().unwrap() as usize;
    let directory = buffer(host, 8 * (top as u64 + 2), D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
    let mut entries = vec![0u32; 2 * (top + 2)];
    for &(page, copy, start) in &memory.pages {
        entries[2 * page as usize] = copy;
        entries[2 * page as usize + 1] = start;
    }
    write(&directory, entries.into_iter());
    write(&upload, all.iter().flatten().copied());
    let buffers: Vec<ID3D12Resource> =
        sizes.iter().map(|&n| buffer(host, 4 * n as u64, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COPY_DEST)).collect();
    let mut values = vec![0u32; shader.user_data_dwords() as usize];
    for u in &shader.user_data {
        values[u.index as usize] = match u.root {
            RootType::Constants if u.slot == 0 => args[u.dword as usize],
            RootType::Other(USER_MEMORY_BASE) => 0,
            RootType::Other(larp_shader::emit::USER_ZERO) => 0,
            _ => panic!("unexpected user data {u:?}"),
        };
    }
    let copies = memory.copies.len();
    // SAFETY: everything stays live through the fence.
    unsafe {
        let heap: ID3D12DescriptorHeap = d
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 1 + copies as u32,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                ..Default::default()
            })
            .unwrap();
        let step = d.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        let start = heap.GetCPUDescriptorHandleForHeapStart().ptr;
        for i in 0..=copies {
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        NumElements: if i == 0 { PAGE_WORDS as u32 } else { sizes[i - 1] as u32 },
                        Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                        ..Default::default()
                    },
                },
            };
            let resource = i.checked_sub(1).map(|i| &buffers[i]);
            d.CreateUnorderedAccessView(resource, None, Some(&desc), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start + i * step });
        }
        let queue: ID3D12CommandQueue =
            d.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
        let allocator: ID3D12CommandAllocator = d.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList = d.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, &pso).unwrap();
        for (i, b) in buffers.iter().enumerate() {
            list.CopyBufferRegion(b, 0, &upload, 4 * offsets[i] as u64, 4 * sizes[i] as u64);
            transition(&list, b, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        }
        list.SetDescriptorHeaps(&[Some(heap.clone())]);
        list.SetComputeRootSignature(&root);
        list.SetComputeRoot32BitConstants(0, values.len() as u32, values.as_ptr().cast(), 0);
        list.SetComputeRootUnorderedAccessView(1, buffers[copies].GetGPUVirtualAddress());
        list.SetComputeRootShaderResourceView(2, directory.GetGPUVirtualAddress());
        list.Dispatch(1, 1, 1);
        for (i, b) in buffers.iter().enumerate() {
            transition(&list, b, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
            list.CopyBufferRegion(&readback, 4 * offsets[i] as u64, b, 0, 4 * sizes[i] as u64);
        }
        list.Close().unwrap();
        let fence: ID3D12Fence = d.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
        queue.Signal(&fence, 1).unwrap();
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while fence.GetCompletedValue() == 0 {
            assert!(std::time::Instant::now() < limit, "the dispatch did not complete");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        d.GetDeviceRemovedReason().unwrap();
        let mut p = std::ptr::null_mut();
        readback.Map(0, Some(&D3D12_RANGE { Begin: 0, End: 4 * words }), Some(&mut p)).unwrap();
        let data = std::slice::from_raw_parts(p.cast::<u32>(), words);
        let mut out: Vec<Vec<u32>> = offsets.iter().zip(&sizes).map(|(&o, &n)| data[o..o + n].to_vec()).collect();
        readback.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        let faults = out.pop().unwrap();
        Memory { copies: out, pages: memory.pages.clone(), faults }
    }
}

const SETTINGS: [u8; 4] = [0, lote::BVH_SAME_PAGE, lote::MEMORY_FAST_FAULT, lote::BVH_SAME_PAGE | lote::MEMORY_FAST_FAULT];

fn translations(container: &[u8]) -> Vec<HostShader> {
    let made: Vec<HostShader> =
        SETTINGS.iter().map(|&mask| with_lote_switches(mask, || larp_shader::emit::translate(container).unwrap())).collect();
    made
}

#[test]
fn bvh_same_page_and_fast_fault_give_the_same_results_on_warp() {
    let host = warp();
    let before = larp_shader::emit::lote_counts();
    let shaders = translations(&bvh_program());
    let after = larp_shader::emit::lote_counts();
    assert!(after[2] > before[2], "LARP_BVH_SAME_PAGE took no node");
    assert!(after[3] > before[3], "LARP_MEMORY_FAST_FAULT moved no fault place");
    assert_ne!(shaders[0].dxil, shaders[1].dxil);
    assert_ne!(shaders[0].dxil, shaders[2].dxil);
    let output = OUTPUT_PAGE * PAGE + 0x40;
    let mut checked = 0;
    // (byte of the node in its page, the node page has a copy, the next page has one)
    for (within, first, next) in [
        (0x0000u64, true, true),
        (0x1000, true, false),
        (0xFF00, true, false),
        (0xFF40, true, false),
        (0xFF80, true, false),
        (0xFFC0, true, true),
        (0xFFC0, true, false),
        (0x1000, false, true),
        (0xFFC0, false, true),
    ] {
        let address = NODE_PAGE * PAGE + within;
        let mut memory = Memory::new(first, next);
        memory.put(address, &box_node());
        let pointer = address >> 3 | 5;
        let args = [pointer as u32, (pointer >> 32) as u32, output as u32, (output >> 32) as u32];
        let results: Vec<Memory> = shaders.iter().map(|s| dispatch(&host, s, args, &memory)).collect();
        for (k, r) in results.iter().enumerate().skip(1) {
            assert_eq!(r, &results[0], "node at {within:#x} (copies {first}/{next}): setting {:#x} differs", SETTINGS[k]);
        }
        let got = &results[0].copies[2][0x10..0x14];
        let whole = first && (within < 0xFFC0 || next);
        if whole {
            assert!(got.contains(&CHILDREN[2]) && got.contains(&CHILDREN[3]), "node at {within:#x}: {got:#x?}");
            assert!(!got.contains(&CHILDREN[0]) && !got.contains(&CHILDREN[1]), "node at {within:#x}: {got:#x?}");
        }
        let notes: Vec<u32> = results[0].faults.iter().copied().filter(|&w| w != 0).collect();
        eprintln!("node at {within:#x} (copies {first}/{next}): {got:#x?}, faults {notes:#x?}");
        checked += 1;
    }
    eprintln!("LARP_BVH_SAME_PAGE / LARP_MEMORY_FAST_FAULT: {checked} node placements, 4 settings each, equal on WARP");
}

#[test]
fn fast_fault_loads_give_the_same_results_on_warp() {
    let host = warp();
    let shaders = translations(&load_program());
    let output = OUTPUT_PAGE * PAGE + 0x80;
    for (address, first) in [
        (NODE_PAGE * PAGE + 0x10, true),
        (NODE_PAGE * PAGE + 0xFFFC, true),
        (NODE_PAGE * PAGE + 0x20, false),
        ((NODE_PAGE + 1) * PAGE + 0x104, true),
        ((NODE_PAGE + 7) * PAGE, true),
    ] {
        let memory = Memory::new(first, true);
        let args = [address as u32, (address >> 32) as u32, output as u32, (output >> 32) as u32];
        let results: Vec<Memory> = shaders.iter().map(|s| dispatch(&host, s, args, &memory)).collect();
        for (k, r) in results.iter().enumerate().skip(1) {
            assert_eq!(r, &results[0], "load at {address:#x}: setting {:#x} differs", SETTINGS[k]);
        }
        let page = address / PAGE;
        let mapped = memory.pages.iter().find(|p| p.0 == page);
        let got = results[0].copies[2][0x20];
        match mapped {
            Some(&(_, copy, start)) => {
                let at = (u64::from(start) + address % PAGE) / 4;
                assert_eq!(got, memory.copies[copy as usize - 1][at as usize], "load at {address:#x}");
            }
            None => {
                assert_eq!(got, 0, "load at {address:#x} from a page without a copy");
                let clamped = page.min(u64::from(larp_shader::emit::MEMORY_PAGES) - 1) as u32;
                let place = (clamped % (MEMORY_FAULTS - 1) + 1) as usize;
                assert_eq!(results[0].faults[place], clamped, "load at {address:#x}: its fault note");
            }
        }
    }
}
