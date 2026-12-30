//! FAVELA (16/12): what a DLSS frame that NGX could not evaluate writes in
//! place of nothing (`LARP_DLSS_RECOVERY`, on by default; `crate::dlss`
//! `recover`): the title's native colour, upscaled by bilinear into the
//! output, by a compute pass recorded in the title's list where the dispatch
//! stands. Without it the output keeps what it had (black, or the last
//! frame's picture, frozen).
//!
//! Ported from Kelvaroq 0.3.1-test.46, the Kelvaroq contributors,
//! GPL-3.0-or-later (`presentation/upscale/recovery.rs`,
//! `recovery/pass.rs`, `recovery/resolve.hlsl`): the shader literally, the
//! formats its view takes and its checks (the colour no target of
//! `DENY_SHADER_RESOURCE`, the output one of `ALLOW_UNORDERED_ACCESS` the
//! host can store to by a typed view, the sizes within the textures). On
//! this engine's objects as `crate::sharpen` makes them: root signature,
//! pipeline (compiled by `D3DCompile`, `crate::host::compile`, cs_5_1) and a
//! shader-visible heap of our own, used as a ring; the title's next draw or
//! dispatch sets its own again (`crate::draw::State::after_foreign`).
//!
//! The colour stands in a layout shaders read (the title hands its upscaler
//! its inputs so, `crate::dlss` `input`), the output in the unordered access
//! layout (`crate::dlss` `output`): no layout changes. An unordered access
//! barrier, as Kelvaroq's, orders what was written to the output before
//! (NGX's failed evaluation among it) ahead of the pass.
//!
//! A failure (the compiler, the host's objects, a format or a size the pass
//! does not take) is said once and gives the pass up for the run: the output
//! is then left as it is without it.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::aside::Aside;
use crate::host::HostList;

/// Kelvaroq's `recovery/resolve.hlsl` (GPL-3.0-or-later), unchanged: each
/// output pixel the bilinear mix of the four colour texels about its centre,
/// within the render size.
pub(super) const RESOLVE_HLSL: &str = r"// SPDX-License-Identifier: GPL-3.0-or-later
// From Kelvaroq 0.3.1-test.46 (recovery/resolve.hlsl), the Kelvaroq contributors.

cbuffer Sizes : register(b0) {
    uint2 renderSize;
    uint2 outputSize;
};
Texture2D<float4> scene : register(t0);
RWTexture2D<float4> resolved : register(u0);

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= outputSize)) return;
    float2 pos = (float2(id.xy) + 0.5) * float2(renderSize) / float2(outputSize) - 0.5;
    pos = clamp(pos, 0.0, float2(renderSize - 1));
    uint2 a = uint2(pos);
    uint2 b = min(a + 1, renderSize - 1);
    float2 f = frac(pos);
    float4 top = lerp(scene[a], scene[uint2(b.x, a.y)], f.x);
    float4 bottom = lerp(scene[uint2(a.x, b.y)], scene[b], f.x);
    resolved[id.xy] = lerp(top, bottom, f.y);
}
";

/// The shader's group: 8 by 8 pixels.
const GROUP: u32 = 8;
/// Its constants: the render size, then the output size.
const CONSTANTS: u32 = 4;
/// Views in our heap, used as a ring: a pass writes two (the colour's
/// shader view, the output's unordered access view), which last until its
/// list has run.
const VIEWS: u32 = 64;

/// Why the pass was given up for the run.
static GIVEN_UP: OnceLock<String> = OnceLock::new();

/// Gives the pass up for the run (said once); false, for the caller.
fn give_up(why: String) -> bool {
    if GIVEN_UP.set(why.clone()).is_ok() {
        tracing::warn!(
            "DLSS: the bilinear recovery of a failed frame given up for the run; such a frame leaves the output as it \
             was (LARP_DLSS_RECOVERY): {why}"
        );
    }
    false
}

/// Why the pass was given up, where it was (for the report's line).
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(super) fn given_up() -> Option<&'static str> {
    GIVEN_UP.get().map(String::as_str)
}

/// The groups dispatched for an output of `upscale`.
pub(super) fn groups(upscale: [u32; 2]) -> [u32; 2] {
    [upscale[0].div_ceil(GROUP), upscale[1].div_ceil(GROUP)]
}

/// The format of the view of a texture of `desc` used at `size` (Kelvaroq's
/// `view`): a plain 2D texture holding the size, in one of the formats the
/// title's upscaler is handed (a typeless one by its typed format); none
/// otherwise.
pub(super) fn view_format(desc: &D3D12_RESOURCE_DESC, [w, h]: [u32; 2]) -> Option<DXGI_FORMAT> {
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.DepthOrArraySize != 1
        || desc.SampleDesc.Count != 1
        || w == 0
        || h == 0
        || u64::from(w) > desc.Width
        || h > desc.Height
    {
        return None;
    }
    Some(match desc.Format {
        DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R16G16B16A16_TYPELESS => DXGI_FORMAT_R16G16B16A16_FLOAT,
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_TYPELESS => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_R10G10B10A2_TYPELESS => DXGI_FORMAT_R10G10B10A2_UNORM,
        DXGI_FORMAT_R11G11B10_FLOAT => DXGI_FORMAT_R11G11B10_FLOAT,
        _ => return None,
    })
}

/// What the shader reads for output pixel `id` (its mirror, for the tests):
/// the first texel, the last, and the weights toward the last.
#[cfg(test)]
pub(super) fn taps(id: [u32; 2], render: [u32; 2], output: [u32; 2]) -> ([u32; 2], [u32; 2], [f32; 2]) {
    let mut a = [0; 2];
    let mut b = [0; 2];
    let mut f = [0.0; 2];
    for i in 0..2 {
        let pos = (id[i] as f32 + 0.5) * render[i] as f32 / output[i] as f32 - 0.5;
        let pos = pos.clamp(0.0, (render[i] - 1) as f32);
        a[i] = pos as u32;
        b[i] = (a[i] + 1).min(render[i] - 1);
        f[i] = pos.fract();
    }
    (a, b, f)
}

/// What the pass records with: the heap of its views, the root signature
/// and the pipeline (made on a thread of its own from the first DLSS
/// dispatch on, [`prepare`]).
struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    static PASS: Aside<Option<Pass>> = Aside::new();
    PASS.ask(|| {
        let device = device.clone();
        crate::aside::thread("dlss recovery", move || {
            PASS.done(
                Pass::new(&device)
                    .map_err(|e| {
                        give_up(format!("its heap, root signature or pipeline ({e})"));
                    })
                    .ok(),
            );
        })
    })?
    .as_ref()
}

/// Has the pass made, off the title's threads, before a frame needs it (one
/// that fails before that leaves the output as it was, as without the pass).
pub(super) fn prepare(device: &ID3D12Device) {
    static ASKED: std::sync::Once = std::sync::Once::new();
    ASKED.call_once(|| {
        let _ = pass(device);
    });
}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        use windows::core::s;
        let _noted = crate::stall::own_pipeline();
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = |kind, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };
        // t0, then u0.
        let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1)];
        let params = [
            crate::host::root_param_constants(0, CONSTANTS),
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 0,
            pStaticSamplers: std::ptr::null(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        let code = crate::host::compile(RESOLVE_HLSL, s!("main"), s!("cs_5_1"))?;
        // SAFETY: the descriptions point at the live parameters, ranges and
        // code through the calls; the blob's bytes are used before it is
        // dropped; plain creation and queries.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let pipeline: ID3D12PipelineState = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })?;
            let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            Ok(Pass {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                pipeline,
            })
        }
    }
}

/// Whether shaders on the host can read `format` (`write`: false) or store
/// to it through a typed unordered access view (`write`: true).
fn supported(device: &ID3D12Device, format: DXGI_FORMAT, write: bool) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: format, ..Default::default() };
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32)
    };
    if asked.is_err() {
        return false;
    }
    if write {
        support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
            && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0 != 0
    } else {
        support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE.0 != 0
    }
}

/// Records into `list` the pass that writes `color` (the host texture of
/// the title's native colour, `render` of it) upscaled by bilinear into
/// `out` (the host texture of the title's output, `upscale` of it); the
/// title's state is set again by its next draw or dispatch. False where it
/// recorded nothing (given up, now or before: module comment).
pub(super) fn record(
    list: &HostList,
    state: &mut crate::draw::State,
    color: *mut c_void,
    out: *mut c_void,
    render: [u32; 2],
    upscale: [u32; 2],
) -> bool {
    if GIVEN_UP.get().is_some() {
        return false;
    }
    if color.is_null() || out.is_null() || color == out {
        return give_up("no colour or output texture, or the two the same".to_owned());
    }
    // SAFETY: the host textures of the title's colour and output, alive
    // while the title's resources are, through this call.
    let (Some(source), Some(target)) =
        (unsafe { ID3D12Resource::from_raw_borrowed(&color) }, unsafe { ID3D12Resource::from_raw_borrowed(&out) })
    else {
        return false;
    };
    let Some(host) = crate::host::host() else { return false };
    let device = &host.device;
    // SAFETY: live resources.
    let (src, dst) = unsafe { (source.GetDesc(), target.GetDesc()) };
    let Some(read) = view_format(&src, render) else {
        return give_up(format!(
            "the colour ({}x{}, format {}, dimension {}) is no plain 2D texture of a format taken, holding the render \
             size {}x{}",
            src.Width, src.Height, src.Format.0, src.Dimension.0, render[0], render[1]
        ));
    };
    let Some(write) = view_format(&dst, upscale) else {
        return give_up(format!(
            "the output ({}x{}, format {}, dimension {}) is no plain 2D texture of a format taken, holding the output \
             size {}x{}",
            dst.Width, dst.Height, dst.Format.0, dst.Dimension.0, upscale[0], upscale[1]
        ));
    };
    if src.Flags.0 & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE.0 != 0 {
        return give_up("the colour denies shader views".to_owned());
    }
    if dst.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0 == 0 {
        return give_up("the output does not allow unordered access".to_owned());
    }
    if !supported(device, read, false) || !supported(device, write, true) {
        return give_up(format!(
            "the host cannot read format {} or store format {} by a typed view",
            read.0, write.0
        ));
    }
    let Some(pass) = pass(device) else { return false };
    let slot = pass.next.fetch_add(1, Relaxed) % (VIEWS / 2) * 2;
    let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((slot + at) * pass.step) as usize };
    let read_view = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: read,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let write_view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: write,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
    };
    let words = [render[0], render[1], upscale[0], upscale[1]];
    let [x, y] = groups(upscale);
    crate::cardzones::own(list, "layer: DLSS recovery (bilinear)");
    #[cfg(feature = "diagnostics")]
    list.note_op(|| "DLSS recovery (ours): the native colour upscaled by bilinear into the output".to_owned());
    let l = &list.list;
    // SAFETY: an open list; slots of our heap; the colour and the output,
    // live, which the list keeps; our heap, root signature and pipeline,
    // live as long as the process; constants of the root signature's count.
    unsafe {
        device.CreateShaderResourceView(source, Some(&read_view), cpu(0));
        crate::shows::wrote(cpu(0), Some(source), "as the DLSS recovery's view of the native colour");
        device.CreateUnorderedAccessView(target, None::<&ID3D12Resource>, Some(&write_view), cpu(1));
        crate::shows::wrote(cpu(1), Some(target), "as the DLSS recovery's view of the output");
        l.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }]);
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(&pass.pipeline);
        l.SetComputeRoot32BitConstants(0, CONSTANTS, words.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) });
        l.Dispatch(x, y, 1);
    }
    list.keep(source);
    list.keep(target);
    state.after_foreign(list);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture(width: u64, height: u32, format: DXGI_FORMAT) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: width,
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        }
    }

    #[test]
    fn the_dispatch_covers_the_output_in_groups_of_eight() {
        assert_eq!(groups([3840, 2160]), [480, 270]);
        assert_eq!(groups([2560, 1440]), [320, 180]);
        assert_eq!(groups([2561, 1441]), [321, 181], "a part of a group is a group");
        assert_eq!(groups([1, 1]), [1, 1]);
        assert_eq!(groups([0, 0]), [0, 0]);
    }

    #[test]
    fn the_views_take_the_four_formats_and_their_typeless_kin() {
        let size = [1920, 1080];
        for (given, typed) in [
            (DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT),
            (DXGI_FORMAT_R16G16B16A16_TYPELESS, DXGI_FORMAT_R16G16B16A16_FLOAT),
            (DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM),
            (DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM),
            (DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM),
            (DXGI_FORMAT_R10G10B10A2_TYPELESS, DXGI_FORMAT_R10G10B10A2_UNORM),
            (DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R11G11B10_FLOAT),
        ] {
            assert_eq!(view_format(&texture(1920, 1080, given), size), Some(typed), "{}", given.0);
        }
        // No sRGB view stores, nor other formats.
        assert_eq!(view_format(&texture(1920, 1080, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB), size), None);
        assert_eq!(view_format(&texture(1920, 1080, DXGI_FORMAT_R32G32B32A32_FLOAT), size), None);
    }

    #[test]
    fn the_views_hold_their_size_in_a_plain_2d_texture() {
        let f = DXGI_FORMAT_R16G16B16A16_FLOAT;
        // A colour texture made for the most the title renders at, used at less.
        assert!(view_format(&texture(2560, 1440, f), [1920, 1080]).is_some());
        assert!(view_format(&texture(1920, 1080, f), [1921, 1080]).is_none());
        assert!(view_format(&texture(1920, 1080, f), [1920, 1081]).is_none());
        assert!(view_format(&texture(1920, 1080, f), [0, 1080]).is_none());
        let array = D3D12_RESOURCE_DESC { DepthOrArraySize: 2, ..texture(1920, 1080, f) };
        assert!(view_format(&array, [1920, 1080]).is_none());
        let msaa = D3D12_RESOURCE_DESC { SampleDesc: DXGI_SAMPLE_DESC { Count: 4, Quality: 0 }, ..texture(1920, 1080, f) };
        assert!(view_format(&msaa, [1920, 1080]).is_none());
        let volume = D3D12_RESOURCE_DESC { Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D, ..texture(1920, 1080, f) };
        assert!(view_format(&volume, [1920, 1080]).is_none());
    }

    #[test]
    fn the_bilinear_reads_about_each_pixels_centre_within_the_render_size() {
        // The same size: each pixel its own texel, nothing mixed.
        assert_eq!(taps([0, 0], [4, 4], [4, 4]), ([0, 0], [1, 1], [0.0, 0.0]));
        assert_eq!(taps([3, 2], [4, 4], [4, 4]), ([3, 2], [3, 3], [0.0, 0.0]));
        // Twice the size: the first pixel's centre before the first texel's,
        // clamped; the second a quarter of the way to the next texel.
        assert_eq!(taps([0, 0], [2, 2], [4, 4]), ([0, 0], [1, 1], [0.0, 0.0]));
        assert_eq!(taps([1, 1], [2, 2], [4, 4]), ([0, 0], [1, 1], [0.25, 0.25]));
        assert_eq!(taps([2, 2], [2, 2], [4, 4]), ([0, 0], [1, 1], [0.75, 0.75]));
        // The last pixel never reads past the last texel.
        assert_eq!(taps([3, 3], [2, 2], [4, 4]), ([1, 1], [1, 1], [0.0, 0.0]));
        // Quality (2/3) at 4K: the last column reads the last texels of 2560.
        let (a, b, _) = taps([3839, 2159], [2560, 1440], [3840, 2160]);
        assert!(a[0] <= 2559 && b[0] == 2559 && a[1] <= 1439 && b[1] == 1439);
    }

    #[test]
    fn the_shader_is_kelvaroqs_with_its_credit() {
        assert!(RESOLVE_HLSL.contains("[numthreads(8, 8, 1)]"));
        assert!(RESOLVE_HLSL.contains("uint2 renderSize;") && RESOLVE_HLSL.contains("uint2 outputSize;"));
        assert!(RESOLVE_HLSL.contains("GPL-3.0-or-later") && RESOLVE_HLSL.contains("Kelvaroq"));
        assert_eq!(GROUP, 8);
    }
}
