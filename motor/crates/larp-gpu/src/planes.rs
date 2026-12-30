//! The display planes of a present, drawn into the window's back buffer.
//!
//! The title hands the display one or two planes with each present
//! (`frame_end`): its back buffer, and, where its video settings ask for a
//! user interface of its own size (its Series S preset does), a second
//! back buffer that its HUD phase draws the whole interface into: start
//! screen, menus, map, HUD (`pass_rphase_hud_postfx_q`; with one plane it
//! draws the interface into a target of its own and lays that over its
//! back buffer itself). Each plane covers the whole screen (the placement
//! it passes is the constant 0, 0, 1, 1) whatever its size, and the
//! console's display lays them over each other.
//!
//! Here the window's back buffer is the screen: every plane is drawn over
//! all of it, stretched if it is of another size, the base plane as it is
//! and each other one, in the order the title gives them, blended over what
//! is there by its alpha. The blend takes the plane's colours as already
//! weighted by its alpha (one, one minus alpha): that is what blending
//! interface elements into a cleared target leaves in it.
//!
//! The base is the first plane, except under an HDR output mode with two
//! planes: there `frame_end` gives the interface first (sRGB, 8 bits) and
//! the scene second (HDR10 colour space, 10 bits), and the scene is the
//! base, the interface blended over it (`queue::base_plane`).
//!
//! Not read in the title: the blend its own one-plane path uses for the
//! same picture.
//!
//! FAVELA (16/12, `LARP_HDR_LINEAR_UI`, on unless `0`/`off`/`false`/`no`):
//! under HDR10 the interface is not blended in PQ (PQ is not linear: the
//! half-transparent edges of the HUD, the subtitles and the map came out
//! far too bright over a bright scene). The scene is already in the back
//! buffer when the interface comes (copied whole, or drawn here with the
//! exposure and the window's bars), so the back buffer is copied and a
//! pass ([`compose`]) reads that copy and the interface, takes the
//! interface's colour out of its alpha, makes both linear BT.2020 nits
//! (the interface at the paper white), mixes them there and writes PQ.
//! Where the interface is clear the scene's texel is written back as it
//! was; where it is opaque the result is today's. SDR, and HDR without an
//! interface plane, draw as before. Port of Kelvaroq 0.3.1-test.46
//! (`presentation/planes/hdr.rs`, `compose`), the Kelvaroq contributors,
//! GPL-3.0-or-later.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const SOURCE: &str = r#"
Texture2D<float4> plane : register(t0);
SamplerState stretch : register(s0);
cbuffer Params : register(b0) {
    float exposure_mul;
    float paper_white_nits;
    uint flags;
};
struct Corner {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
};
Corner corner(uint i : SV_VertexID) {
    Corner c;
    c.uv = float2(float(i & 1), float(i >> 1)) * 2.0;
    c.at = float4(c.uv.x * 2.0 - 1.0, 1.0 - c.uv.y * 2.0, 0.0, 1.0);
    return c;
}
float3 pq_to_linear(float3 pq) {
    float3 p = pow(max(pq, 0.0), 1.0 / 78.84375);
    float3 num = max(p - 0.8359375, 0.0);
    float3 den = max(18.8515625 - 18.6875 * p, 1e-6);
    return pow(num / den, 1.0 / 0.1593017578125) * 10000.0;
}
float3 linear_to_pq(float3 nits) {
    float3 y = saturate(nits / 10000.0);
    float3 p = pow(y, 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375);
}
float4 texel(Corner c) : SV_Target {
    float4 col = plane.Sample(stretch, c.uv);
    // flags & 2: SDR UI plane over HDR10 PQ back buffer
    if ((flags & 2u) != 0u) {
        float3 lin709 = pow(saturate(col.rgb), 2.2);
        float3 lin2020 = float3(
            0.6274039 * lin709.r + 0.3292830 * lin709.g + 0.0433131 * lin709.b,
            0.0690973 * lin709.r + 0.9195404 * lin709.g + 0.0113623 * lin709.b,
            0.0163914 * lin709.r + 0.0880133 * lin709.g + 0.8955953 * lin709.b
        );
        col.rgb = linear_to_pq(lin2020 * paper_white_nits);
        return col;
    }
    if (exposure_mul != 1.0) {
        if ((flags & 1u) != 0u) {
            col.rgb = linear_to_pq(pq_to_linear(col.rgb) * exposure_mul);
        } else {
            float3 lin = pow(max(col.rgb, 0.0), 2.2) * exposure_mul;
            col.rgb = pow(saturate(lin), 1.0 / 2.2);
        }
    }
    return col;
}
"#;

/// FAVELA (16/12): the interface over the scene in linear light, under
/// HDR10 PQ. `scene` is a copy of the back buffer (its size: read by the
/// pixel), `ui` the interface plane (premultiplied sRGB, stretched as
/// [`SOURCE`] does). Port of Kelvaroq 0.3.1-test.46 `compose`
/// (GPL-3.0-or-later), in nits as [`SOURCE`]; [`compose_pixel`] is the same
/// sums in Rust.
const COMPOSE_SOURCE: &str = r#"
Texture2D<float4> scene : register(t0);
Texture2D<float4> ui : register(t1);
SamplerState stretch : register(s0);
cbuffer Params : register(b0) {
    float paper_white_nits;
};
struct Corner {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
};
Corner corner(uint i : SV_VertexID) {
    Corner c;
    c.uv = float2(float(i & 1), float(i >> 1)) * 2.0;
    c.at = float4(c.uv.x * 2.0 - 1.0, 1.0 - c.uv.y * 2.0, 0.0, 1.0);
    return c;
}
float3 pq_to_linear(float3 pq) {
    float3 p = pow(max(pq, 0.0), 1.0 / 78.84375);
    float3 num = max(p - 0.8359375, 0.0);
    float3 den = max(18.8515625 - 18.6875 * p, 1e-6);
    return pow(num / den, 1.0 / 0.1593017578125) * 10000.0;
}
float3 linear_to_pq(float3 nits) {
    float3 y = saturate(nits / 10000.0);
    float3 p = pow(y, 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375);
}
float4 compose(Corner c) : SV_Target {
    float4 s = scene.Load(int3(int2(c.at.xy), 0));
    float4 o = ui.Sample(stretch, c.uv);
    float a = saturate(o.a);
    // Clear interface: the scene's texel as it was. A premultiplied colour with no coverage
    // (a = 0, rgb > 0) is light added over the scene (a glow): added in nits, as the blend
    // one, one minus source alpha adds it today (FAVELA: the Kelvaroq form dropped it).
    if (a <= 0.0) {
        if (all(o.rgb <= 0.0)) {
            return s;
        }
        float3 g709 = pow(saturate(o.rgb), 2.2);
        float3 g = float3(
            0.6274039 * g709.r + 0.3292830 * g709.g + 0.0433131 * g709.b,
            0.0690973 * g709.r + 0.9195404 * g709.g + 0.0113623 * g709.b,
            0.0163914 * g709.r + 0.0880133 * g709.g + 0.8955953 * g709.b
        ) * paper_white_nits;
        return float4(linear_to_pq(pq_to_linear(s.rgb) + g), s.a);
    }
    float3 lin709 = pow(saturate(o.rgb / a), 2.2);
    float3 u = float3(
        0.6274039 * lin709.r + 0.3292830 * lin709.g + 0.0433131 * lin709.b,
        0.0690973 * lin709.r + 0.9195404 * lin709.g + 0.0113623 * lin709.b,
        0.0163914 * lin709.r + 0.0880133 * lin709.g + 0.8955953 * lin709.b
    ) * paper_white_nits;
    float3 l;
    if (a >= 1.0) {
        l = u;
    } else {
        l = u * a + pq_to_linear(s.rgb) * (1.0 - a);
    }
    return float4(linear_to_pq(l), a + s.a * (1.0 - a));
}
"#;

/// FAVELA (16/12): `LARP_HDR_LINEAR_UI` (on by default): the interface
/// composed over the scene in linear light under HDR10 ([`compose`]).
/// Read once.
fn linear_ui() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let text = std::env::var("LARP_HDR_LINEAR_UI").ok();
        let on = crate::hdr::on_when_asked(text.as_deref());
        tracing::info!(
            on,
            asked = text.as_deref().unwrap_or("(not set)"),
            "LARP_HDR_LINEAR_UI: under HDR10 the interface plane is composed over the scene in linear light"
        );
        on
    })
}

/// The PQ curve, as [`SOURCE`]'s `pq_to_linear` and `linear_to_pq` (nits).
#[cfg(test)]
fn pq_to_nits(e: f32) -> f32 {
    let p = e.max(0.0).powf(1.0 / 78.843_75);
    let num = (p - 0.835_937_5).max(0.0);
    let den = (18.851_562_5 - 18.6875 * p).max(1e-6);
    (num / den).powf(1.0 / 0.159_301_757_812_5) * 10_000.0
}

#[cfg(test)]
fn nits_to_pq(nits: f32) -> f32 {
    let y = (nits / 10_000.0).clamp(0.0, 1.0);
    let p = y.powf(0.159_301_757_812_5);
    ((0.835_937_5 + 18.851_562_5 * p) / (1.0 + 18.6875 * p)).powf(78.843_75)
}

/// sRGB-ish (2.2) BT.709 colour, 0..1, to linear BT.2020 nits at `paper_white`.
#[cfg(test)]
fn ui_nits(rgb: [f32; 3], paper_white: f32) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| c.clamp(0.0, 1.0).powf(2.2));
    [
        (0.627_403_9 * r + 0.329_283 * g + 0.043_313_1 * b) * paper_white,
        (0.069_097_3 * r + 0.919_540_4 * g + 0.011_362_3 * b) * paper_white,
        (0.016_391_4 * r + 0.088_013_3 * g + 0.895_595_3 * b) * paper_white,
    ]
}

/// FAVELA (16/12): one pixel of [`COMPOSE_SOURCE`]: the scene's PQ colour
/// and the interface's premultiplied colour and alpha to the PQ colour
/// written.
#[cfg(test)]
fn compose_pixel(scene_pq: [f32; 3], ui: [f32; 4], paper_white: f32) -> [f32; 3] {
    let a = ui[3].clamp(0.0, 1.0);
    if a <= 0.0 {
        if ui[..3].iter().all(|&c| c <= 0.0) {
            return scene_pq;
        }
        // (a glow: light added over the scene, in nits)
        let g = ui_nits([ui[0], ui[1], ui[2]], paper_white);
        return std::array::from_fn(|i| nits_to_pq(pq_to_nits(scene_pq[i]) + g[i]));
    }
    let u = ui_nits([ui[0], ui[1], ui[2]].map(|c| c / a), paper_white);
    std::array::from_fn(|i| if a >= 1.0 { nits_to_pq(u[i]) } else { nits_to_pq(u[i] * a + pq_to_nits(scene_pq[i]) * (1.0 - a)) })
}

/// One pixel as it is drawn without [`compose`] (`flags & 2` and the blend
/// one, one minus source alpha, in PQ): for the tests' comparison.
#[cfg(test)]
fn blended_pixel(scene_pq: [f32; 3], ui: [f32; 4], paper_white: f32) -> [f32; 3] {
    let u = ui_nits([ui[0], ui[1], ui[2]], paper_white);
    std::array::from_fn(|i| nits_to_pq(u[i]) + scene_pq[i] * (1.0 - ui[3]))
}

/// Live exposure offset in EV (`LARP_EXPOSURE`, -2.0 to +2.0, 0.0 = off), stored as f32 bits.
static EXPOSURE_EV: AtomicU32 = AtomicU32::new(0);

/// Sets the live exposure offset in EV (clamped to `-2.0..=2.0`, 0.0 = off).
pub fn ask_exposure(ev: f64) {
    let clamped = if ev.is_finite() { (ev as f32).clamp(-2.0, 2.0) } else { 0.0 };
    EXPOSURE_EV.store(clamped.to_bits(), Ordering::Relaxed);
}

/// Current exposure offset in EV.
pub fn exposure_ev() -> f32 {
    f32::from_bits(EXPOSURE_EV.load(Ordering::Relaxed))
}

/// Whether a non-zero exposure offset is currently active.
pub(crate) fn exposure_active() -> bool {
    exposure_ev().abs() > 1e-4
}

/// Status string for the F10 settings menu.
pub fn exposure_status() -> String {
    let ev = exposure_ev();
    if ev.abs() <= 1e-4 {
        String::new()
    } else {
        let sign_ev = format!("{ev:+.2}");
        let mul = format!("{:.2}", ev.exp2());
        larp_core::i18n::format("status.exposure_active", &[&sign_ev, &mul])
    }
}

/// Views of planes, in a heap of ours used as a ring: a view lasts until
/// its list has run, and a present records one for each plane it draws.
const VIEWS: u32 = 64;

/// What the planes are drawn with: the heap of their views, the root
/// signature, and a pipeline for each back buffer format, blending or not
/// (`None`: the host refused).
struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    made: Mutex<Vec<(i32, bool, Option<ID3D12PipelineState>)>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| match Pass::new(device) {
        Ok(pass) => Some(pass),
        Err(e) => {
            tracing::warn!(error = %e, "present planes: nothing to draw them with, only the first is shown, if it has the window's size");
            None
        }
    })
    .as_ref()
}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: 3,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        // SAFETY: the description points at the live parameter, range and
        // sampler; the blob's bytes are used before it is dropped; plain
        // heap creation and queries.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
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
                made: Mutex::default(),
            })
        }
    }

    /// The pipeline that draws into a target of `format`, blending over it
    /// (`blend`) or not.
    fn pipeline(&self, device: &ID3D12Device, format: DXGI_FORMAT, blend: bool) -> Option<ID3D12PipelineState> {
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, pipeline)) = made.iter().find(|m| (m.0, m.1) == (format.0, blend)) {
            return pipeline.clone();
        }
        let pipeline = match self.make(device, format, blend) {
            Ok(pipeline) => Some(pipeline),
            Err(e) => {
                tracing::warn!(error = %e, format = format.0, blend, "present planes: no pipeline to draw one, it is not shown");
                None
            }
        };
        made.push((format.0, blend, pipeline.clone()));
        pipeline
    }

    fn make(&self, device: &ID3D12Device, format: DXGI_FORMAT, blend: bool) -> windows::core::Result<ID3D12PipelineState> {
        let _noted = crate::stall::own_pipeline();
        use windows::core::s;
        let vs = crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1"))?;
        let ps = crate::host::compile(SOURCE, s!("texel"), s!("ps_5_1"))?;
        let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() };
        let mut blending = D3D12_BLEND_DESC::default();
        blending.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: blend.into(),
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ONE,
            DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
        targets[0] = format;
        // SAFETY: the description points at live data through the call.
        unsafe {
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                VS: code(&vs[..]),
                PS: code(&ps[..]),
                BlendState: blending,
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: targets,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            device.CreateGraphicsPipelineState(&desc)
        }
    }
}

/// Records into `list`, a list of the layer's own, the draw of `plane`
/// over all of `back`: `back` a render target of `size` and `format`,
/// `plane` readable by pixel shaders and viewed as `viewed`; blended over
/// what `back` holds (`blend`) or in place of it. The draw sets the list's
/// descriptor heap, root signature, pipeline, target, viewport, scissor
/// and topology and puts none of them back. False if nothing was drawn.
/// Computes an aspect-preserving viewport inside `buf` (`[buf_w, buf_h]`) for a window
/// client size `win` (`[win_w, win_h]`) so DWM's stretch onto 16:10 (`1920x1200`),
/// 21:9 (`3440x1440`), or 32:9 (`5120x1440`) monitors produces unstretched square pixels
/// with black letterbox/pillarbox bars (Issue #22). Returns `None` when the aspect ratio
/// already matches within 1% (all 16:9 monitors) or when `LARP_STRETCH=1` is set.
fn aspect_viewport_for(buf: [u32; 2], win: [u32; 2]) -> Option<D3D12_VIEWPORT> {
    if buf[0] == 0 || buf[1] == 0 || win[0] == 0 || win[1] == 0 {
        return None;
    }
    let buf_ar = buf[0] as f32 / buf[1] as f32;
    let win_ar = win[0] as f32 / win[1] as f32;
    if (win_ar - buf_ar).abs() / buf_ar < 0.01 {
        return None;
    }
    let (bw, bh) = (buf[0] as f32, buf[1] as f32);
    let (x, y, w, h) = if win_ar < buf_ar {
        // Taller monitor (e.g. 1920x1200 16:10): letterbox top & bottom.
        let h = bh * (win_ar / buf_ar);
        (0.0, (bh - h) * 0.5, bw, h)
    } else {
        // Wider monitor (e.g. 3440x1440 21:9, 5120x1440 32:9): pillarbox left & right.
        let w = bw * (buf_ar / win_ar);
        ((bw - w) * 0.5, 0.0, w, bh)
    };
    Some(D3D12_VIEWPORT {
        TopLeftX: x,
        TopLeftY: y,
        Width: w,
        Height: h,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    })
}

pub(crate) fn aspect_viewport(buf: [u32; 2]) -> Option<D3D12_VIEWPORT> {
    static STRETCH: OnceLock<bool> = OnceLock::new();
    if *STRETCH.get_or_init(|| std::env::var("LARP_STRETCH").is_ok_and(|v| v.trim() == "1")) {
        return None;
    }
    let win = crate::host::shown_client_size()?;
    aspect_viewport_for(buf, win)
}

/// `back` must be in the render target state; it is left in it.
pub(crate) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    size: [u32; 2],
    format: DXGI_FORMAT,
    plane: &ID3D12Resource,
    viewed: DXGI_FORMAT,
    blend: bool,
) -> bool {
    // FAVELA (16/12): an interface plane over the HDR10 back buffer, in
    // linear light (`LARP_HDR_LINEAR_UI`); where that pass cannot be
    // made, today's blend in PQ (said once).
    if blend
        && format == DXGI_FORMAT_R10G10B10A2_UNORM
        && crate::hdr::hdr_active()
        && linear_ui()
        && let Some(drawn) = compose::record(host, list, back, size, plane, viewed, aspect_viewport(size))
    {
        return drawn;
    }
    let target = host.rtv(0, Some(back), None);
    record_to(host, list, target, size, format, plane, viewed, blend, aspect_viewport(size))
}

/// FAVELA (16/12, `LARP_HDR_LINEAR_UI`): the interface plane composed over
/// the HDR10 back buffer in linear light: the back buffer (the scene, as
/// drawn so far) copied into a texture of ours, then drawn over by
/// [`COMPOSE_SOURCE`] reading that copy and the plane. Port of Kelvaroq
/// 0.3.1-test.46 `HdrCompositor` (GPL-3.0-or-later).
mod compose {
    use super::*;

    /// Pairs of views (the copy, the plane) in the pass's heap, as a ring.
    const PAIRS: u32 = 32;

    /// The copy of the back buffer: its size and format, and the texture
    /// (kept in the pixel shader resource state between uses); copies of
    /// other sizes left behind, each with the uses it still waits before it
    /// is let go (a list in flight can still read it).
    #[derive(Default)]
    struct Scratch {
        now: Option<((u64, u32, i32), ID3D12Resource)>,
        retired: Vec<(ID3D12Resource, u32)>,
    }

    struct Compose {
        views: ID3D12DescriptorHeap,
        cpu: usize,
        gpu: u64,
        step: u32,
        next: AtomicU32,
        root: ID3D12RootSignature,
        pipeline: ID3D12PipelineState,
        copy: Mutex<Scratch>,
    }

    // SAFETY: D3D12 objects are free-threaded.
    unsafe impl Send for Compose {}
    // SAFETY: as above.
    unsafe impl Sync for Compose {}

    /// Says once that the pass is not used, and why: the interface is then
    /// blended in PQ as before.
    fn refused(why: &str, error: Option<&windows::core::Error>) {
        static ONCE: AtomicBool = AtomicBool::new(false);
        if !ONCE.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                why,
                error = ?error.map(|e| e.message()),
                "LARP_HDR_LINEAR_UI: the interface cannot be composed in linear light; it is blended in PQ as before (said once)"
            );
        }
    }

    fn pass(device: &ID3D12Device) -> Option<&'static Compose> {
        static PASS: OnceLock<Option<Compose>> = OnceLock::new();
        PASS.get_or_init(|| match Compose::new(device) {
            Ok(pass) => Some(pass),
            Err(e) => {
                refused("no pass to compose with", Some(&e));
                None
            }
        })
        .as_ref()
    }

    impl Compose {
        fn new(device: &ID3D12Device) -> windows::core::Result<Compose> {
            let _noted = crate::stall::own_pipeline();
            use windows::core::s;
            let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
            let range = D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                NumDescriptors: 2,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
            };
            let params = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 1 },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                },
            ];
            let sampler = D3D12_STATIC_SAMPLER_DESC {
                Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
                MaxLOD: f32::MAX,
                ShaderRegister: 0,
                RegisterSpace: 0,
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                ..Default::default()
            };
            let desc = D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                NumStaticSamplers: 1,
                pStaticSamplers: &sampler,
                Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
            };
            let vs = crate::host::compile(COMPOSE_SOURCE, s!("corner"), s!("vs_5_1"))?;
            let ps = crate::host::compile(COMPOSE_SOURCE, s!("compose"), s!("ps_5_1"))?;
            let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() };
            let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
            targets[0] = DXGI_FORMAT_R10G10B10A2_UNORM;
            // SAFETY: the descriptions point at live data through each call;
            // the blob's bytes are used before it is dropped; plain creation
            // and queries.
            unsafe {
                let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
                D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
                let blob = blob.ok_or_else(windows::core::Error::empty)?;
                let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
                let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
                // No blending: every texel of the picture's place is written.
                let pipeline: ID3D12PipelineState = device.CreateGraphicsPipelineState(&D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    VS: code(&vs[..]),
                    PS: code(&ps[..]),
                    BlendState: D3D12_BLEND_DESC {
                        RenderTarget: [D3D12_RENDER_TARGET_BLEND_DESC {
                            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
                            ..Default::default()
                        }; 8],
                        ..Default::default()
                    },
                    SampleMask: u32::MAX,
                    RasterizerState: D3D12_RASTERIZER_DESC {
                        FillMode: D3D12_FILL_MODE_SOLID,
                        CullMode: D3D12_CULL_MODE_NONE,
                        DepthClipEnable: true.into(),
                        ..Default::default()
                    },
                    PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                    NumRenderTargets: 1,
                    RTVFormats: targets,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    ..Default::default()
                })?;
                let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: PAIRS * 2,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })?;
                Ok(Compose {
                    cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                    gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                    step: device.GetDescriptorHandleIncrementSize(kind),
                    views,
                    next: AtomicU32::new(0),
                    root,
                    pipeline,
                    copy: Mutex::default(),
                })
            }
        }

        /// The copy texture for a back buffer of `desc`, made where there
        /// is none of its size and format (the one before kept a while).
        fn copy_for(&self, device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC) -> Option<ID3D12Resource> {
            let mut copy = self.copy.lock().unwrap_or_else(|e| e.into_inner());
            copy.retired.retain_mut(|(_, uses)| {
                *uses = uses.saturating_sub(1);
                *uses > 0
            });
            let key = (desc.Width, desc.Height, desc.Format.0);
            if let Some((made_for, texture)) = &copy.now
                && *made_for == key
            {
                return Some(texture.clone());
            }
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let of = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Alignment: 0,
                Width: desc.Width,
                Height: desc.Height,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: desc.Format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
                Flags: D3D12_RESOURCE_FLAG_NONE,
            };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain creation.
            let result = unsafe {
                device.CreateCommittedResource(
                    &heap,
                    D3D12_HEAP_FLAG_NONE,
                    &of,
                    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                    None,
                    &mut made,
                )
            };
            let texture = match (result, made) {
                (Ok(()), Some(texture)) => texture,
                (Err(e), _) => {
                    refused("no texture for the back buffer's copy", Some(&e));
                    return None;
                }
                (Ok(()), None) => {
                    refused("no texture for the back buffer's copy", None);
                    return None;
                }
            };
            tracing::info!(
                width = desc.Width,
                height = desc.Height,
                format = desc.Format.0,
                paper_white = crate::hdr::paper_white(),
                "LARP_HDR_LINEAR_UI: the interface is composed over the HDR10 scene in linear light (a copy of the back buffer made)"
            );
            if let Some((_, old)) = copy.now.replace((key, texture.clone())) {
                copy.retired.push((old, 16));
            }
            Some(texture)
        }
    }

    /// Records the copy of `back` (in the render target state, and left in
    /// it) and the pass that draws `plane` over it in linear light, in the
    /// picture's place `viewport` (all of `size` where `None`), as
    /// [`super::record_to`] would place it. `None`, with nothing recorded,
    /// where the pass or the copy cannot be had: the caller blends as before.
    pub(super) fn record(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        size: [u32; 2],
        plane: &ID3D12Resource,
        viewed: DXGI_FORMAT,
        viewport: Option<D3D12_VIEWPORT>,
    ) -> Option<bool> {
        let pass = pass(&host.device)?;
        // SAFETY: a plain query of a live resource.
        let desc = unsafe { back.GetDesc() };
        if desc.Format != DXGI_FORMAT_R10G10B10A2_UNORM || desc.SampleDesc.Count != 1 {
            refused("the back buffer is not single-sampled R10G10B10A2_UNORM", None);
            return None;
        }
        let copy = pass.copy_for(&host.device, &desc)?;
        let target = host.rtv(0, Some(back), None);
        let pair = pass.next.fetch_add(1, Ordering::Relaxed) % PAIRS;
        let cpu = |k: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((pair * 2 + k) * pass.step) as usize };
        let gpu = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(pair * 2 * pass.step) };
        let view = |format: DXGI_FORMAT| D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
            },
        };
        let paper_white = crate::hdr::paper_white();
        let vp = viewport.unwrap_or(D3D12_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: size[0] as f32,
            Height: size[1] as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        });
        use crate::host::transition;
        // SAFETY: an open list; slots of our heap; live resources and
        // objects (the pass's own, and the copy kept in it, live as long as
        // the process or past the lists that read them).
        unsafe {
            // The scene as drawn so far, into our copy.
            list.ResourceBarrier(&[
                transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE),
                transition(&copy, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST),
            ]);
            list.CopyResource(&copy, back);
            list.ResourceBarrier(&[
                transition(&copy, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE),
                transition(back, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET),
            ]);
            host.device.CreateShaderResourceView(&copy, Some(&view(desc.Format)), cpu(0));
            crate::shows::wrote(cpu(0), Some(&copy), "as the linear interface pass's view of the scene");
            host.device.CreateShaderResourceView(plane, Some(&view(viewed)), cpu(1));
            crate::shows::wrote(cpu(1), Some(plane), "as the linear interface pass's view of the interface");
            list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
            list.SetGraphicsRootSignature(&pass.root);
            list.SetPipelineState(&pass.pipeline);
            list.SetGraphicsRootDescriptorTable(0, gpu);
            list.SetGraphicsRoot32BitConstants(1, 1, std::ptr::from_ref(&paper_white).cast(), 0);
            list.OMSetRenderTargets(1, Some(&target), false, None);
            list.RSSetViewports(&[vp]);
            list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: size[0] as i32, bottom: size[1] as i32 }]);
            list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
            list.DrawInstanced(3, 1, 0, 0);
        }
        Some(true)
    }
}

/// As [`record`], into a render target view the caller made of the back buffer and with the
/// caller's viewport: for AMD's swap chain's present callback (`crate::fsrfg`,
/// `LARP_FSR_FG_PROXY`), which runs on another thread's list and must not share the host's
/// views, and draws with the viewport of the frame it was prepared for. Port of
/// iceboerg00/larp-amd 72e34e07 and a4d98c24 (GPL-3.0-or-later).
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_to(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    target: D3D12_CPU_DESCRIPTOR_HANDLE,
    size: [u32; 2],
    format: DXGI_FORMAT,
    plane: &ID3D12Resource,
    viewed: DXGI_FORMAT,
    blend: bool,
    viewport: Option<D3D12_VIEWPORT>,
) -> bool {
    let Some(pass) = pass(&host.device) else { return false };
    let Some(pipeline) = pass.pipeline(&host.device, format, blend) else { return false };
    let slot = pass.next.fetch_add(1, Ordering::Relaxed) % VIEWS;
    let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: viewed,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let cpu = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + (slot * pass.step) as usize };
    let gpu = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) };
    // SAFETY: an open list; a slot of our heap; live resources and objects
    // (the pass's own live as long as the process).
    unsafe {
        host.device.CreateShaderResourceView(plane, Some(&view), cpu);
        crate::shows::wrote(cpu, Some(plane), "as a pass's view of a plane");
        list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        list.SetGraphicsRootSignature(&pass.root);
        list.SetPipelineState(&pipeline);
        list.SetGraphicsRootDescriptorTable(0, gpu);
        let hdr = crate::hdr::hdr_active();
        let exposure_mul = if blend { 1.0f32 } else { exposure_ev().exp2() };
        let paper_white = crate::hdr::paper_white();
        let flags: u32 = if hdr && blend {
            2
        } else if hdr {
            1
        } else {
            0
        };
        let constants = [exposure_mul.to_bits(), paper_white.to_bits(), flags];
        list.SetGraphicsRoot32BitConstants(1, constants.len() as u32, constants.as_ptr().cast(), 0);
        let vp = viewport.unwrap_or(D3D12_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: size[0] as f32,
            Height: size[1] as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        });
        if !blend && viewport.is_some() {
            list.ClearRenderTargetView(target, &[0.0, 0.0, 0.0, 1.0], None);
        }
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.RSSetViewports(&[vp]);
        list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: size[0] as i32, bottom: size[1] as i32 }]);
        list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
        list.DrawInstanced(3, 1, 0, 0);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspect_viewport_matches_16_9_and_letterboxes_16_10_and_21_9() {
        assert!(aspect_viewport_for([3840, 2160], [1920, 1080]).is_none());
        assert!(aspect_viewport_for([3840, 2160], [2560, 1440]).is_none());
        // 1920x1200 (16:10): letterboxed vertically so displayed image is 1920x1080
        let vp = aspect_viewport_for([3840, 2160], [1920, 1200]).unwrap();
        assert_eq!(vp.TopLeftX, 0.0);
        assert!((vp.Height - 1944.0).abs() < 0.5);
        assert!((vp.TopLeftY - 108.0).abs() < 0.5);
        // 3440x1440 (21:9): pillarboxed horizontally so displayed image is 2560x1440
        let uw = aspect_viewport_for([3840, 2160], [3440, 1440]).unwrap();
        assert_eq!(uw.TopLeftY, 0.0);
        assert!((uw.Width - 2857.67).abs() < 1.0);
    }

    /// A PQ value as the 10-bit back buffer keeps it.
    fn code(e: f32) -> u32 {
        (e.clamp(0.0, 1.0) * 1023.0).round() as u32
    }

    #[test]
    fn linear_ui_is_off_unless_asked() {
        use crate::hdr::on_when_asked;
        assert!(!on_when_asked(None), "absent: off (until the image proof), today's blend in PQ");
        assert!(on_when_asked(Some("1")));
        for off in ["0", "off", "false", "no"] {
            assert!(!on_when_asked(Some(off)), "{off}: today's blend in PQ");
        }
    }

    #[test]
    fn the_pq_helpers_round_trip() {
        for nits in [0.0f32, 0.5, 1.0, 80.0, 150.0, 1000.0, 4000.0, 10_000.0] {
            let back = pq_to_nits(nits_to_pq(nits));
            assert!((back - nits).abs() <= nits * 1e-3 + 1e-3, "{nits} -> {back}");
        }
        assert_eq!(code(nits_to_pq(100.0)), 520);
        assert_eq!(code(nits_to_pq(1000.0)), 769);
    }

    #[test]
    fn a_clear_interface_leaves_the_scene_as_it_was() {
        let pw = 150.0;
        for nits in [1.0f32, 100.0, 1000.0] {
            let scene = [nits_to_pq(nits); 3];
            let ui = [0.0, 0.0, 0.0, 0.0];
            assert_eq!(compose_pixel(scene, ui, pw), scene, "composed: the scene's texel itself");
            // Today's blend adds PQ(0) = 7.3e-7: below a 10-bit step, the same codes.
            assert_eq!(blended_pixel(scene, ui, pw).map(code), scene.map(code));
        }
    }

    #[test]
    fn a_glow_with_no_coverage_is_still_added() {
        // (premultiplied a = 0, rgb > 0: light over the scene; today's blend adds it, and so does the compose)
        let pw = 150.0;
        let scene = [nits_to_pq(100.0); 3];
        let ui = [0.5, 0.5, 0.5, 0.0];
        let got = compose_pixel(scene, ui, pw);
        assert!(got.iter().zip(&scene).all(|(g, s)| g > s), "{got:?} over {scene:?}");
        assert!(blended_pixel(scene, ui, pw).iter().zip(&scene).all(|(g, s)| g > s));
    }

    #[test]
    fn an_opaque_interface_is_what_it_was() {
        let pw = 150.0;
        let scene = [nits_to_pq(1000.0); 3];
        for ui in [[1.0, 0.5, 0.2, 1.0], [1.0, 1.0, 1.0, 1.0], [0.0, 0.0, 0.0, 1.0]] {
            let composed = compose_pixel(scene, ui, pw);
            let blended = blended_pixel(scene, ui, pw);
            for i in 0..3 {
                assert!((composed[i] - blended[i]).abs() < 1e-6, "{ui:?}: {composed:?} vs {blended:?}");
            }
            assert_eq!(composed.map(code), blended.map(code));
        }
        assert_eq!(compose_pixel(scene, [1.0, 0.5, 0.2, 1.0], pw).map(code), [525, 430, 300]);
    }

    #[test]
    fn a_half_transparent_edge_is_mixed_in_linear_light() {
        let pw = 150.0;
        // White text's edge, half covered (premultiplied 0.5, alpha 0.5),
        // over a 100-nit scene: the right light is half of each, 125 nits.
        let scene = [nits_to_pq(100.0); 3];
        let ui = [0.5, 0.5, 0.5, 0.5];
        let composed = compose_pixel(scene, ui, pw);
        let blended = blended_pixel(scene, ui, pw);
        let composed_nits = pq_to_nits(composed[0]);
        let blended_nits = pq_to_nits(blended[0]);
        assert!((composed_nits - 125.0).abs() < 0.5, "composed: {composed_nits} nits");
        // Blended in PQ the edge came out about 408 nits: brighter than the
        // text itself (150) and the scene (100).
        assert!(blended_nits > 380.0 && blended_nits < 430.0, "blended in PQ: {blended_nits} nits");
        assert_eq!(code(composed[0]), 543);
        assert_eq!(code(blended[0]), 670);
        // Over a bright (1000-nit) scene: 575 nits mixed, about 1250 in PQ.
        let bright = [nits_to_pq(1000.0); 3];
        assert!((pq_to_nits(compose_pixel(bright, ui, pw)[0]) - 575.0).abs() < 2.0);
        assert!(pq_to_nits(blended_pixel(bright, ui, pw)[0]) > 1200.0);
        // Over a dark (1-nit) scene the two are close (75.5 against 72 nits).
        let dark = [nits_to_pq(1.0); 3];
        assert!((pq_to_nits(compose_pixel(dark, ui, pw)[0]) - 75.5).abs() < 0.5);
        assert!(code(compose_pixel(dark, ui, pw)[0]).abs_diff(code(blended_pixel(dark, ui, pw)[0])) <= 6);
    }
}
