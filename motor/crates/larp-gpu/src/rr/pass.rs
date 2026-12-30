//! FAVELA: a small compute pass of ours beside the guides' conversion
//! ([`super::convert`]): sixteen constants and one table of views, read ones
//! then written ones. What is asked of the guides by a switch of its own is
//! such a pass after the conversion, whose program so stays what it was, to
//! the letter, with every switch off.

use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::PCSTR;

use crate::aside::Aside;
use super::convert::{HeldRing, ring_slot, view_heap};
use crate::barriers::{Texture, record_textures, srv_to_uav_around};
use crate::host::HostList;

/// Pixels a side of a thread group: every program here is `numthreads(8, 8, 1)`.
const GROUP: u32 = 8;

/// A texture and the format to view it in; none: a null view.
pub(super) type Seen<'a> = (Option<&'a ID3D12Resource>, DXGI_FORMAT);

pub(super) struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    /// The views read and written.
    counts: [usize; 2],
    ring: Mutex<HeldRing>,
}

// SAFETY: a root signature and a pipeline state are free-threaded; the ring
// is reached under its lock.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

impl Pass {
    /// The entry `entry` of `source`, which reads `t0..` and writes `u0..`,
    /// `counts` of each, and names its root signature `RS`.
    pub(super) fn new(device: &ID3D12Device, source: &str, entry: PCSTR, counts: [usize; 2]) -> Result<Pass, String> {
        let [reads, writes] = counts;
        let _noted = crate::stall::own_pipeline();
        let source = format!(
            "#define RS \"RootConstants(num32BitConstants=16, b0), \
             DescriptorTable(SRV(t0, numDescriptors={reads}), UAV(u0, numDescriptors={writes}))\"\n{source}"
        );
        let code = crate::host::compile(&source, entry, windows::core::s!("cs_5_1")).map_err(|e| format!("HLSL compile: {e}"))?;
        // SAFETY: a valid compiled DXBC blob with its root signature in it.
        unsafe {
            let root: ID3D12RootSignature =
                device.CreateRootSignature(0, &code).map_err(|e| format!("CreateRootSignature: {e}"))?;
            let pso: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .map_err(|e| format!("CreateComputePipelineState: {e}"))?;
            Ok(Pass { root, pso, counts, ring: Mutex::new(HeldRing(None)) })
        }
    }

    fn views(&self) -> usize {
        self.counts[0] + self.counts[1]
    }

    /// Writes the views into slot `slot` of `heap`; the slot's start.
    fn write_views(
        &self,
        device: &ID3D12Device,
        heap: &ID3D12DescriptorHeap,
        slot: usize,
        reads: &[Seen<'_>],
        writes: &[Seen<'_>],
    ) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        assert_eq!([reads.len(), writes.len()], self.counts, "a view for each register");
        // SAFETY: views of live textures (or null ones) into a slot no list on the card names.
        unsafe {
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let offset = slot * self.views() * step;
            let start = heap.GetCPUDescriptorHandleForHeapStart().ptr + offset;
            let at = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start + i * step };
            for (i, (texture, format)) in reads.iter().enumerate() {
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: *format,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() },
                    },
                };
                device.CreateShaderResourceView(*texture, Some(&desc), at(i));
            }
            for (i, (texture, format)) in writes.iter().enumerate() {
                let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: *format,
                    ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV::default() },
                };
                device.CreateUnorderedAccessView(*texture, None::<&ID3D12Resource>, Some(&desc), at(reads.len() + i));
            }
            D3D12_GPU_DESCRIPTOR_HANDLE { ptr: heap.GetGPUDescriptorHandleForHeapStart().ptr + offset as u64 }
        }
    }

    /// The pass itself, over the size `words` starts with.
    fn dispatch(&self, list: &ID3D12GraphicsCommandList, heap: &ID3D12DescriptorHeap, table: D3D12_GPU_DESCRIPTOR_HANDLE, words: &[u32; 16]) {
        // SAFETY: an open list; the heap, root signature and pipeline are live.
        unsafe {
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pso);
            list.SetComputeRoot32BitConstants(0, 16, words.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, table);
            list.Dispatch(words[0].div_ceil(GROUP), words[1].div_ceil(GROUP), 1);
        }
    }

    /// Records the pass into `list` over the size `words` starts with. What
    /// it reads is readable by shaders where `list` stands; what it writes is
    /// ours, at rest in the shader resource layout, and back there after. The
    /// list is then in a state of ours: the caller says so (`after_foreign`).
    /// Every error is found before anything is recorded.
    pub(super) fn record(
        &self,
        list: &HostList,
        device: &ID3D12Device,
        reads: &[Seen<'_>],
        writes: &[Seen<'_>],
        words: &[u32; 16],
    ) -> Result<(), String> {
        let views = self.views() as u32;
        let taken = {
            let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
            ring_slot(&mut ring.0, |slots| view_heap(device, views * slots as u32)).map_err(|e| format!("no heap for its views: {e}"))?
        };
        // (Every slot held by lists: a heap of its own.)
        let (heap, slot) = match taken {
            Some((heap, slot, token)) => {
                list.hold(Box::new(token));
                (heap, slot)
            }
            None => (view_heap(device, views).map_err(|e| format!("no heap for its views: {e}"))?, 0),
        };
        let table = self.write_views(device, &heap, slot, reads, writes);
        for texture in reads.iter().chain(writes).filter_map(|(texture, _)| *texture) {
            list.keep(texture);
        }
        list.keep(&heap);
        let (to_uav, to_srv): (Vec<Texture>, Vec<Texture>) =
            writes.iter().filter_map(|(t, _)| *t).map(srv_to_uav_around).map(|[there, back]| (there, back)).unzip();
        // The title's transitions to what is read go first.
        crate::barriers::flush_held(list);
        record_textures(&list.list, &to_uav);
        self.dispatch(&list.list, &heap, table, words);
        record_textures(&list.list, &to_srv);
        Ok(())
    }
}

/// Why a pass is not there while a thread of its own makes it.
pub(super) const BEING_MADE: &str = "a pass of ours is being made";

/// The pass `make` makes, made on a thread of its own from the first ask on.
pub(super) fn made_aside(
    cell: &'static Aside<Result<Pass, String>>,
    device: &ID3D12Device,
    make: fn(&ID3D12Device) -> Result<Pass, String>,
) -> Result<&'static Pass, String> {
    let made = cell.ask(|| {
        let device = device.clone();
        crate::aside::thread("rr pass", move || cell.done(make(&device)))
    });
    made.ok_or(BEING_MADE)?.as_ref().map_err(String::clone)
}

/// A reason a guide goes without what a switch asked for, each said once.
pub(super) fn said_once(why: String) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.len() < 16 && !said.contains(&why) {
        tracing::info!(target: "larp_gpu::host", "Ray Reconstruction: {why} (said once)");
        said.push(why);
    }
}

/// The passes themselves on Windows' software device, for the tests of the
/// modules that have one.
#[cfg(test)]
pub(super) mod warp {
    use super::*;
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
    use windows::core::Interface;

    /// The bytes of a row in the buffers copied from and to.
    const PITCH: usize = 256;

    /// A texture's format, its size (a row of at most [`PITCH`] bytes) and its
    /// bytes without padding.
    pub(in crate::rr) type Filled = (DXGI_FORMAT, [u32; 2], Vec<u8>);

    pub(in crate::rr) fn device() -> ID3D12Device {
        // SAFETY: a device of the test's own.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory1().unwrap();
            let adapter: IDXGIAdapter1 = factory.EnumWarpAdapter().unwrap();
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).unwrap();
            device.unwrap()
        }
    }

    fn buffer(device: &ID3D12Device, kind: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES, rows: u32) -> ID3D12Resource {
        let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: PITCH as u64 * u64::from(rows),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut out: Option<ID3D12Resource> = None;
        // SAFETY: a plain buffer.
        unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out).unwrap() };
        out.unwrap()
    }

    /// What `pass` leaves in `written`, given `read`.
    pub(in crate::rr) fn run(device: &ID3D12Device, pass: &Pass, read: &[Filled], written: &[Filled], words: &[u32; 16]) -> Vec<Vec<u8>> {
        let rest = D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE;
        // SAFETY: live resources of the test's own, the queue waited for.
        unsafe {
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            let turn = |t: &ID3D12Resource, from, to| list.ResourceBarrier(&[crate::host::transition(t, from, to)]);
            let whole = |t: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(t),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let laid = |b: &ID3D12Resource, format, size: [u32; 2]| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(b),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: format,
                            Width: size[0],
                            Height: size[1],
                            Depth: 1,
                            RowPitch: PITCH as u32,
                        },
                    },
                },
            };
            let mut buffers = Vec::new();
            let mut made = |(format, size, bytes): &Filled| {
                let row = bytes.len() / size[1] as usize;
                assert!(row <= PITCH && row * size[1] as usize == bytes.len());
                let up = buffer(device, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ, size[1]);
                let mut at = std::ptr::null_mut();
                up.Map(0, None, Some(&mut at)).unwrap();
                for (y, line) in bytes.chunks_exact(row).enumerate() {
                    std::ptr::copy_nonoverlapping(line.as_ptr(), at.cast::<u8>().add(y * PITCH), row);
                }
                up.Unmap(0, None);
                let texture = super::super::convert::create_texture(device, *size, *format).unwrap();
                turn(&texture, rest, D3D12_RESOURCE_STATE_COPY_DEST);
                list.CopyTextureRegion(&whole(&texture), 0, 0, 0, &laid(&up, *format, *size), None);
                turn(&texture, D3D12_RESOURCE_STATE_COPY_DEST, rest);
                buffers.push(up);
                (texture, *format)
            };
            let read: Vec<_> = read.iter().map(&mut made).collect();
            let outputs: Vec<_> = written.iter().map(&mut made).collect();
            let heap = view_heap(device, pass.views() as u32).unwrap();
            let reads: Vec<Seen<'_>> = read.iter().map(|(t, f)| (Some(t), *f)).collect();
            let writes: Vec<Seen<'_>> = outputs.iter().map(|(t, f)| (Some(t), *f)).collect();
            let table = pass.write_views(device, &heap, 0, &reads, &writes);
            for (t, _) in &outputs {
                turn(t, rest, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            }
            pass.dispatch(&list, &heap, table, words);
            let backs: Vec<ID3D12Resource> = outputs
                .iter()
                .zip(written)
                .map(|((t, _), (format, size, _))| {
                    turn(t, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
                    let back = buffer(device, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST, size[1]);
                    list.CopyTextureRegion(&laid(&back, *format, *size), 0, 0, 0, &whole(t), None);
                    back
                })
                .collect();
            list.Close().unwrap();
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.Signal(&fence, 1).unwrap();
            // (With no event the call itself waits.)
            fence.SetEventOnCompletion(1, Default::default()).unwrap();
            device.GetDeviceRemovedReason().unwrap();
            backs
                .iter()
                .zip(written)
                .map(|(back, (_, size, bytes))| {
                    let row = bytes.len() / size[1] as usize;
                    let mut at = std::ptr::null_mut();
                    back.Map(0, None, Some(&mut at)).unwrap();
                    (0..size[1] as usize)
                        .flat_map(|y| std::slice::from_raw_parts(at.cast::<u8>().add(y * PITCH), row).to_vec())
                        .collect()
                })
                .collect()
        }
    }
}
