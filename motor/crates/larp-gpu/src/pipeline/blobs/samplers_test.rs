//! What `super::super::samplers` is for, shown on the card: pipelines with a
//! static sampler, loaded from the blobs another process kept, sample as
//! they were made to only if the samplers have the same places in both.
//! One process makes the pipelines and keeps their blobs; another makes
//! others first, and loads them.

use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};

use windows::Win32::Graphics::Direct3D::{D3D_FEATURE_LEVEL_12_0, ID3DBlob};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use super::cached_blob;
use crate::host;
use crate::pipeline::samplers::{Places, Table};

const ROLE: &str = "LARP_TEST_SAMPLERS";
const DIR: &str = "LARP_TEST_SAMPLERS_DIR";
/// A number of this run's own in the shader: the driver has a cache of its
/// own on disk, and a program it has seen before comes out right from there.
const SALT: &str = "LARP_TEST_SAMPLERS_SALT";

const SHADER: &str = "
Texture2D<float> t : register(t0);
SamplerState s : register(s0, space9);
RWByteAddressBuffer o : register(u0);
[numthreads(1, 1, 1)]
void main() {
    o.Store(0, asuint(t.SampleLevel(s, float2(0.3, 0.5), 0)));
    o.Store(4, asuint(t.SampleLevel(s, float2(1.3, 0.5), 0)));
    o.Store(8, SALT);
}
";
const TEXELS: [f32; 4] = [0.0, 1.0, 0.25, 0.75];

/// The samplers told apart by [`SHADER`]: a filter and an address mode, and
/// what the two samples read.
fn samplers() -> Vec<(D3D12_FILTER, D3D12_TEXTURE_ADDRESS_MODE, [f32; 2])> {
    let (point, linear) = (D3D12_FILTER_MIN_MAG_MIP_POINT, D3D12_FILTER_MIN_MAG_MIP_LINEAR);
    vec![
        (point, D3D12_TEXTURE_ADDRESS_MODE_WRAP, [1.0, 1.0]),
        (linear, D3D12_TEXTURE_ADDRESS_MODE_WRAP, [0.7, 0.7]),
        (point, D3D12_TEXTURE_ADDRESS_MODE_MIRROR, [1.0, 0.25]),
        (linear, D3D12_TEXTURE_ADDRESS_MODE_MIRROR, [0.7, 0.4]),
        (point, D3D12_TEXTURE_ADDRESS_MODE_CLAMP, [1.0, 0.75]),
        (linear, D3D12_TEXTURE_ADDRESS_MODE_CLAMP, [0.7, 0.75]),
        (point, D3D12_TEXTURE_ADDRESS_MODE_BORDER, [1.0, 0.0]),
        (linear, D3D12_TEXTURE_ADDRESS_MODE_BORDER, [0.7, 0.0]),
    ]
}

/// `(filter, address mode, level bias, highest level)`.
type Sampler = (D3D12_FILTER, D3D12_TEXTURE_ADDRESS_MODE, f32, f32);

fn root(device: &ID3D12Device, table: Option<&mut Table>, of: Sampler) -> (ID3D12RootSignature, Places) {
    let (filter, address, bias, most) = of;
    let range = D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: 1,
        ..Default::default()
    };
    let params = [
        host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: filter,
        AddressU: address,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        MipLODBias: bias,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
        BorderColor: D3D12_STATIC_BORDER_COLOR_TRANSPARENT_BLACK,
        MinLOD: 0.0,
        MaxLOD: most,
        ShaderRegister: 0,
        RegisterSpace: 9,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let places = table.map_or(Places::Plain, |t| t.places(&[sampler]));
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: 1,
        pStaticSamplers: &sampler,
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };
    // SAFETY: the description points at live values; the blob is read before it goes.
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        (device.CreateRootSignature(0, bytes).unwrap(), places)
    }
}

fn pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    code: &[u8],
    blob: Option<&[u8]>,
) -> windows::core::Result<ID3D12PipelineState> {
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(root.clone())),
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
        CachedPSO: blob.map_or_else(Default::default, |b| D3D12_CACHED_PIPELINE_STATE {
            pCachedBlob: b.as_ptr().cast(),
            CachedBlobSizeInBytes: b.len(),
        }),
        ..Default::default()
    };
    // SAFETY: everything the description names is live through the call.
    let made = unsafe { device.CreateComputePipelineState(&desc) };
    drop(ManuallyDrop::into_inner(desc.pRootSignature));
    made
}

/// The device, with [`TEXELS`] in a texture and a view of it.
struct Card {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    heap: ID3D12DescriptorHeap,
    _texture: ID3D12Resource,
}

impl Card {
    fn buffer(&self, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES, flags: D3D12_RESOURCE_FLAGS) -> ID3D12Resource {
        buffer(&self.device, heap, state, flags)
    }

    fn run(&self, record: impl FnOnce(&ID3D12GraphicsCommandList)) {
        // SAFETY: plain recording, waited for before what it names goes.
        unsafe {
            let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
            let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(0, kind, &allocator, None).unwrap();
            record(&list);
            list.Close().unwrap();
            self.queue.ExecuteCommandLists(&[Some(list.into())]);
            let value = self.fence.GetCompletedValue() + 1;
            self.queue.Signal(&self.fence, value).unwrap();
            self.fence.SetEventOnCompletion(value, Default::default()).unwrap();
        }
    }

    fn new() -> Card {
        // SAFETY: plain creation; the upload is waited for.
        unsafe {
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
            let device = device.unwrap();
            // Without the driver's own cache on disk, which may answer for a blob.
            let off = windows::core::Interface::cast::<ID3D12Device9>(&device).and_then(|d| {
                d.ShaderCacheControl(
                    D3D12_SHADER_CACHE_KIND_FLAG_IMPLICIT_D3D_CACHE_FOR_DRIVER | D3D12_SHADER_CACHE_KIND_FLAG_IMPLICIT_DRIVER_MANAGED,
                    D3D12_SHADER_CACHE_CONTROL_FLAG_DISABLE,
                )
            });
            eprintln!("the driver's cache off: {off:?}");
            let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 1,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .unwrap();
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: TEXELS.len() as u64,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R32_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let mut texture: Option<ID3D12Resource> = None;
            let place = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            device
                .CreateCommittedResource(&place, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut texture)
                .unwrap();
            let texture = texture.unwrap();
            device.CreateShaderResourceView(&texture, None, heap.GetCPUDescriptorHandleForHeapStart());
            let from = buffer(&device, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_RESOURCE_FLAG_NONE);
            let mut data = std::ptr::null_mut();
            from.Map(0, None, Some(&mut data)).unwrap();
            data.cast::<[f32; 4]>().write(TEXELS);
            let card = Card { device, queue, fence, heap, _texture: texture.clone() };
            card.run(|list| {
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&texture),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                let source = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&from),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                            Offset: 0,
                            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                                Format: DXGI_FORMAT_R32_FLOAT,
                                Width: TEXELS.len() as u32,
                                Height: 1,
                                Depth: 1,
                                RowPitch: 256,
                            },
                        },
                    },
                };
                list.CopyTextureRegion(&to, 0, 0, 0, &source, None);
            });
            card
        }
    }

    /// What [`SHADER`] reads through `pipeline`'s sampler.
    fn samples(&self, root: &ID3D12RootSignature, pipeline: &ID3D12PipelineState) -> [f32; 2] {
        let flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let output = self.buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON, flags);
        let back = self.buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: as `run`; the mapping is read after the wait.
        unsafe {
            self.run(|list| {
                list.SetComputeRootSignature(root);
                list.SetPipelineState(pipeline);
                list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
                list.SetComputeRootUnorderedAccessView(0, output.GetGPUVirtualAddress());
                list.SetComputeRootDescriptorTable(1, self.heap.GetGPUDescriptorHandleForHeapStart());
                list.Dispatch(1, 1, 1);
                let to = D3D12_RESOURCE_STATE_COPY_SOURCE;
                list.ResourceBarrier(&[host::transition(&output, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, to)]);
                list.CopyBufferRegion(&back, 0, &output, 0, 8);
            });
            let mut data = std::ptr::null_mut();
            back.Map(0, None, Some(&mut data)).unwrap();
            data.cast::<[f32; 2]>().read()
        }
    }
}

fn buffer(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: 256,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.unwrap();
    made.unwrap()
}

/// The shader's code, with this run's number.
fn code() -> Vec<u8> {
    let source = SHADER.replace("SALT", &std::env::var(SALT).unwrap());
    host::compile(&source, s!("main"), s!("cs_5_1")).unwrap()
}

/// How many of [`samplers`]' pipelines do not sample as they should.
fn wrong(card: &Card, got: &[(ID3D12RootSignature, ID3D12PipelineState)], order: &[usize]) -> usize {
    let wanted = samplers();
    let mut wrong = 0;
    for (&i, (root, pipeline)) in order.iter().zip(got) {
        let read = card.samples(root, pipeline);
        let right = read.iter().zip(wanted[i].2).all(|(a, b)| (a - b).abs() < 0.02);
        eprintln!("sampler {i}: reads {read:?}, right {:?}{}", wanted[i].2, if right { "" } else { "  WRONG" });
        wrong += usize::from(!right);
    }
    wrong
}

/// `count` pipelines with samplers of their own, as a library of the process
/// might have.
fn others(card: &Card, code: &[u8], count: usize) -> Vec<(ID3D12RootSignature, ID3D12PipelineState)> {
    let all = samplers();
    (0..count)
        .map(|i| {
            let (filter, address, _) = all[(i * 3 + 1) % all.len()];
            let (root, _) = root(&card.device, None, (filter, address, -0.25 - i as f32 / 16.0, 1000.0));
            let made = pipeline(&card.device, &root, code, None).unwrap();
            (root, made)
        })
        .collect()
}

/// What a process does: `save` makes the pipelines and keeps their blobs,
/// `load` loads them; `how`: `plain`, or with their places held. Then the
/// second sampler of the title's that `save` sees may be one the driver has
/// a place for already: `layer`, a pass of the layer's brought it; `twice`,
/// it is the first one's twin to the card. The pipelines that sample wrong.
fn child(role: &str, how: &str, dir: &Path) -> usize {
    let (card, code) = (Card::new(), code());
    let all = samplers();
    let mut table = (how != "plain").then(|| Table::new(&card.device, Some(dir)));
    let save = role == "save";
    let _others = others(&card, &code, if save { 5 } else { 40 });
    let (linear, clamp) = (D3D12_FILTER_MIN_MAG_MIP_LINEAR, D3D12_TEXTURE_ADDRESS_MODE_CLAMP);
    let _pass = root(&card.device, None, (linear, clamp, 0.0, f32::MAX));
    let mut more = Vec::new();
    let order: Vec<usize> = if save { (0..all.len()).collect() } else { (0..all.len()).rev().collect() };
    let made: Vec<_> = order
        .iter()
        .enumerate()
        .map(|(n, &i)| {
            if save && n == 1 && how == "layer" {
                let (root, places) = root(&card.device, table.as_mut(), (linear, clamp, 0.0, 15.996));
                assert_eq!(places, Places::Unknown);
                more.push(root);
            }
            if save && n == 1 && how == "twice" {
                // (The card has a level bias in steps of 1/256.)
                more.push(root(&card.device, table.as_mut(), (all[0].0, all[0].1, 0.001, 12.0)).0);
                // A library's, which takes a place that was left free.
                more.push(root(&card.device, None, (linear, clamp, -3.0, f32::MAX)).0);
            }
            let (root, places) = root(&card.device, table.as_mut(), (all[i].0, all[i].1, 0.0, 12.0));
            let name = match places {
                Places::At(at) => format!("{i}-{at:?}"),
                _ => i.to_string(),
            };
            // (The file's name has the places: not found, they are others.)
            let file = dir.join(super::name("test", name.as_bytes(), &[], ""));
            let blob = (!save).then(|| std::fs::read(&file).expect("a blob of these places"));
            let made = pipeline(&card.device, &root, &code, blob.as_deref()).expect("the driver takes the blob");
            if save {
                std::fs::write(file, cached_blob(&made).unwrap()).unwrap();
            }
            (root, made)
        })
        .collect();
    wrong(&card, &made, &order)
}

#[test]
#[ignore = "requires a D3D12 card; no title"]
fn static_samplers_of_another_process_s_blobs() {
    if let Ok(role) = std::env::var(ROLE) {
        let (role, how) = role.split_once(' ').unwrap();
        let wrong = child(role, how, &PathBuf::from(std::env::var_os(DIR).unwrap()));
        // (A run without places shows the defect: it is told, not judged.)
        assert!(wrong == 0 || how == "plain" && role == "load", "{wrong} pipelines sample wrong");
        return;
    }
    let test = "pipeline::blobs::samplers_test::static_samplers_of_another_process_s_blobs";
    for how in ["plain", "placed", "layer", "twice"] {
        let dir = std::env::temp_dir().join(format!("larp-samplers-{how}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let salt = format!("{}u", since.as_micros() as u32);
        for role in ["save", "load"] {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args([test, "--exact", "--ignored", "--nocapture"])
                .env(ROLE, format!("{role} {how}"))
                .env(DIR, &dir)
                .env(SALT, &salt)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stderr);
            eprintln!("{how}, {role}: {} of 8 sample wrong", text.matches("WRONG").count());
            assert!(out.status.success(), "{how}, {role}:
{text}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
