//! Sharpening of the upscaled picture, one strength for whichever upscaler
//! answers the title's (the layer's settings, [`ask`]): FSR sharpens with
//! its own RCAS, given the strength in its dispatch (`crate::fsr`); DLSS
//! has no sharpening of its own, so an NVIDIA Image Scaling pass of ours in
//! its sharpen-only mode runs on DLSS's output, in the title's list where
//! the dispatch stands. With the title's own upscaler nothing is sharpened.
//!
//! The title sharpens neither: its FidelityFX dispatch asks for none (the
//! FSR object's sharpness, 0 from its constructor), and its own sharpening
//! pass runs only below upscaler mode 2, so never with TAA2 (6) or
//! FidelityFX (7). Off
//! by default, as on the console.
//!
//! # The pass ([`record`])
//!
//! NVIDIA's sources (Image Scaling SDK 1.0.3, MIT: `nis/LICENSE.txt`),
//! unchanged, `NVSharpen` with the options NVIDIA's `NISOptimizer` gives
//! sharpening alone on its own cards (DLSS runs on no other), compiled by
//! `D3DCompile` at the first pass (`crate::host::compile`, cs_5_1; NIS's
//! HLSL 5 path takes both compilers it may be, Microsoft's and Wine's
//! vkd3d-shader). NIS reads one texture and writes another; DLSS wrote the
//! title's output, so the output's first subresource is copied into a
//! texture of ours (made for its size and format, again when they change)
//! and NIS writes from that back into the output. The output stands in the
//! unordered access layout the title hands it in (`crate::dlss` `output`):
//! it is taken to the copy's layout and back around the copy, and NIS
//! writes it there. Our texture rests in the common layout, which holds
//! the shader's read, and is taken to the copy's layout and back around
//! the copy; those barriers order the copy after the previous pass's read
//! and before this one's. Root
//! signature, pipeline and the shader-visible heap of the two views are
//! ours; the title's next draw or dispatch sets its own again
//! (`crate::draw::State::after_foreign`, as after NGX).
//!
//! The mode follows the context's FFX_HDR. With it the upscaler's output
//! is linear and scene-referred (the title's tone mapping comes after it):
//! NIS's linear HDR mode, which sharpens the square root of the luminance
//! and scales the colour by the change, never below 0, and with no clamp
//! (its clamp, at 12.5, would cut the highlights the tone mapping has yet
//! to compress). Without it the input is in [0, 1], as FSR takes it: the
//! SDR mode, which adds the change to each channel, clamped to [0, 1].
//! Not known: where the title's unexposed values lie against the scale
//! NIS's linear mode is tuned for (1.0 is 80 nits, 12.5 is 1000); its edge
//! threshold and its luminance ramp are absolute, its correction relative.
//!
//! A failure (the compiler, the host's objects, a format the host cannot
//! sample or store) is said once and gives the pass up for the run: the
//! picture stays as DLSS made it.
//!
//! # The other sharpener: AMD's CAS (`LARP_SHARPENER`)
//!
//! FAVELA (16/12): `LARP_SHARPENER=cas`, read once ([`sharpener`]), puts
//! AMD FidelityFX Contrast Adaptive Sharpening (CAS 1.20190610, MIT,
//! © Advanced Micro Devices: `cas/LICENSE.txt`; source only, no DLL) in
//! NIS's place; `nis`, unset or anything else keeps NIS, the default. Off
//! by default until the owner's visual A/B. The structure (the hooks
//! around AMD's header, the 16 by 16 tile of 64 threads, the reversible
//! tone map in HDR) is ported from Kelvaroq 0.3.1-test.46 (the Kelvaroq
//! contributors, GPL-3.0-or-later, `presentation/upscale/sharpen/cas.rs`).
//! The same copy, layouts, barriers, views and give-up as NIS's; only the
//! shader, its constants and the dispatch's tile change. AMD's headers,
//! `cas/ffx_a.h` and `cas/ffx_cas.h`, are taken as Kelvaroq ships them
//! (its `ffx_a.h` drops the CPU half-float tables, a part the GPU path
//! never reads) and put ahead of our entry point as text: our compiler
//! takes no include handler ([`cas::source`]). `CasSetup` with the input's
//! size equal to the output's (sharpening alone), `A_GPU A_HLSL`, 32-bit
//! floats only (no `A_HALF`, no `CAS_PACKED_ONLY`) for cs_5_1.
//!
//! The strength asked ([`ask`], 0 off to 1) is CAS's `sharpness` as it
//! stands ([`cas::sharpness`]): 0 is off before CAS is reached; above it,
//! AMD's scale, its 0 the "default, lower ringing" (a lobe of -1/8), its 1
//! the most (-1/5). CAS has no weaker setting than its 0, so a strength
//! just above 0 sharpens as much as AMD's default.
//!
//! CAS wants linear values in [0, 1] and saturates its result there. In
//! the SDR mode the values go in as they are, as NIS's SDR mode takes them.
//! In linear HDR (FFX_HDR) each channel goes through the reversible tone
//! map x / (1 + x) (negatives to 0 first, as NIS's HDR mode never goes
//! below 0) and back through y / (1 - y), the result held at 1023/1024
//! first (so at most 1023, where the inverse's slope is still finite), and
//! AMD's exact reciprocals (`CAS_GO_SLOWER`), since the proxy's top end is
//! where the fast approximations err most. A pixel above 1023 itself is
//! written back unchanged: no clamp cuts the highlights the title's tone
//! mapping has yet to compress, the same care as NIS's unclamped HDR mode.
//! Not known, as for NIS: whether the SDR input is linear (CAS
//! over-sharpens perceptual values, AMD's notes say).

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::aside::Aside;
use crate::barriers::{ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, LAYOUT_COMMON, LAYOUT_UNORDERED_ACCESS};
use crate::host::HostList;

/// The strength asked for, 0 (off) to 1, as an `f32`'s bits.
static ASKED: AtomicU32 = AtomicU32::new(0);

/// Asks for a strength, 0 (off) to 1; taken at the next dispatch.
pub fn ask(strength: f64) {
    let s = if strength.is_finite() { strength.clamp(0.0, 1.0) as f32 } else { 0.0 };
    ASKED.store(s.to_bits(), Relaxed);
}

/// The strength asked for, 0 (off) to 1.
pub fn strength() -> f32 {
    f32::from_bits(ASKED.load(Relaxed))
}

/// The switch choosing the sharpener of the upscaler's picture.
pub const SWITCH: &str = "LARP_SHARPENER";

/// The pass that sharpens DLSS's (and XeSS's) picture: NIS, the default,
/// or AMD's CAS (module comment).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sharpener {
    #[default]
    Nis,
    Cas,
}

impl Sharpener {
    /// The switch's value: unset or empty is NIS; `nis` or `cas`, in any
    /// case and with spaces around; None for anything else.
    fn parse(value: Option<&str>) -> Option<Sharpener> {
        let value = value.map(str::trim).unwrap_or_default();
        if value.is_empty() || value.eq_ignore_ascii_case("nis") {
            Some(Sharpener::Nis)
        } else if value.eq_ignore_ascii_case("cas") {
            Some(Sharpener::Cas)
        } else {
            None
        }
    }

    fn name(self) -> &'static str {
        match self {
            Sharpener::Nis => "NVIDIA Image Scaling",
            Sharpener::Cas => "AMD FidelityFX CAS",
        }
    }

    /// The pixels on a side of a dispatch's group.
    fn tile(self) -> u32 {
        match self {
            Sharpener::Nis => BLOCK,
            Sharpener::Cas => cas::TILE,
        }
    }
}

/// The sharpener of the run, from [`SWITCH`], read once; said when it is
/// CAS, or when the value is neither.
pub fn sharpener() -> Sharpener {
    static CHOSEN: OnceLock<Sharpener> = OnceLock::new();
    *CHOSEN.get_or_init(|| {
        let value = std::env::var(SWITCH).ok();
        match Sharpener::parse(value.as_deref()) {
            Some(Sharpener::Cas) => {
                tracing::info!(
                    "sharpening: AMD FidelityFX CAS (MIT) in NVIDIA Image Scaling's place (LARP_SHARPENER=cas)"
                );
                Sharpener::Cas
            }
            Some(chosen) => chosen,
            None => {
                let asked = value.unwrap_or_default();
                tracing::warn!("sharpening: {SWITCH}={asked} is neither nis nor cas; NVIDIA Image Scaling is kept");
                Sharpener::Nis
            }
        }
    })
}

const NIS_MAIN: &str = include_str!("nis/NIS_Main.hlsl");
const NIS_SCALER: &str = include_str!("nis/NIS_Scaler.h");

/// `NISOptimizer` (`NIS_Config.h`) for sharpening alone on NVIDIA's cards:
/// 32 by 32 pixels to a group of 128 threads.
const BLOCK: u32 = 32;
const THREADS: u32 = 128;

/// Views in our heap, used as a ring: a pass writes two (our texture's
/// shader view, the output's unordered access view), which last until its
/// list has run.
const VIEWS: u32 = 64;

/// The first subresource, as a barrier's range.
const FIRST: [u32; 6] = [0; 6];

/// Why the pass was given up for the run.
static GIVEN_UP: OnceLock<String> = OnceLock::new();
/// The frame of the last DLSS evaluation ([`record`]; 0: none yet) and
/// whether it was HDR.
static LAST_DLSS: AtomicU64 = AtomicU64::new(0);
static HDR: AtomicBool = AtomicBool::new(false);
/// Passes recorded since the last report; copies of the output made since
/// the start.
static PASSES: AtomicU64 = AtomicU64::new(0);
static MADE: AtomicU64 = AtomicU64::new(0);

fn give_up(why: String) {
    if GIVEN_UP.set(why.clone()).is_ok() {
        let name = sharpener().name();
        tracing::warn!("sharpening: {name} given up for the run; DLSS's picture is not sharpened: {why}");
    }
}

/// `NISConfig` (`NIS_Config.h`), the shader's constants in their order
/// (read by the shader alone, from the bytes).
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Config {
    detect_ratio: f32,
    detect_thres: f32,
    min_contrast_ratio: f32,
    ratio_norm: f32,
    contrast_boost: f32,
    eps: f32,
    sharp_start_y: f32,
    sharp_scale_y: f32,
    sharp_strength_min: f32,
    sharp_strength_scale: f32,
    sharp_limit_min: f32,
    sharp_limit_scale: f32,
    scale: [f32; 2],
    dst_norm: [f32; 2],
    src_norm: [f32; 2],
    input_viewport: [u32; 4],
    output_viewport: [u32; 4],
    reserved: [f32; 2],
}

/// The constants' 32-bit values (the root signature's count, for either
/// sharpener: CAS reads its first ten).
const CONSTANTS: u32 = (size_of::<Config>() / 4) as u32;
const _: () = assert!(CONSTANTS == 28);

/// The root constants, as the root signature takes them.
type Words = [u32; CONSTANTS as usize];

impl Config {
    fn words(self) -> Words {
        // SAFETY: `Config` is `repr(C)`, 28 values of 4 bytes (`f32`,
        // `u32`, arrays of them) with no padding (the size is checked by
        // the transmute), each a plain 32-bit value.
        unsafe { std::mem::transmute::<Config, Words>(self) }
    }
}

/// The root constants of `sharpener` for a `width` x `height` picture,
/// strength `strength`, linear HDR (`hdr`) or SDR.
fn constants(sharpener: Sharpener, strength: f32, width: u32, height: u32, hdr: bool) -> Words {
    match sharpener {
        Sharpener::Nis => config(strength, width, height, hdr).words(),
        Sharpener::Cas => {
            let mut words = [0; CONSTANTS as usize];
            words[..cas::WORDS].copy_from_slice(&cas::constants(cas::sharpness(strength), width, height));
            words
        }
    }
}

/// `NVSharpenUpdateConfig` (`NIS_Config.h`) for the whole of a `width` x
/// `height` texture, sharpness `sharpness`, linear HDR (`hdr`) or SDR.
fn config(sharpness: f32, width: u32, height: u32, hdr: bool) -> Config {
    let slider = sharpness.clamp(0.0, 1.0) - 0.5;
    // Different scales below and above the middle: 0 sharpens nothing, 1
    // not too much.
    let (max_scale, min_scale, limit_scale) = if slider >= 0.0 { (1.25, 1.25, 1.25) } else { (1.75, 1.0, 1.0) };
    let (detect_thres, min_contrast, max_contrast, start_y, end_y) =
        if hdr { (32.0 / 1024.0, 1.5, 5.0, 0.3, 0.5) } else { (64.0 / 1024.0, 2.0, 10.0, 0.45, 0.9) };
    let (strength_min, strength_max, limit_min, limit_max) = if hdr {
        (
            (0.4 + slider * min_scale * 1.1f32).max(0.0),
            2.2 + slider * max_scale * 1.8,
            (0.10 + slider * limit_scale * 0.28f32).max(0.06),
            0.6 + slider * limit_scale * 0.6,
        )
    } else {
        (
            (0.4 + slider * min_scale * 1.2f32).max(0.0),
            1.6 + slider * max_scale * 1.8,
            (0.14 + slider * limit_scale * 0.32f32).max(0.1),
            0.5 + slider * limit_scale * 0.6,
        )
    };
    let norm = [1.0 / width as f32, 1.0 / height as f32];
    Config {
        detect_ratio: 2.0 * 1127.0 / 1024.0,
        detect_thres,
        min_contrast_ratio: min_contrast,
        ratio_norm: 1.0 / (max_contrast - min_contrast),
        contrast_boost: 1.0,
        eps: 1.0 / 255.0,
        sharp_start_y: start_y,
        sharp_scale_y: 1.0 / (end_y - start_y),
        sharp_strength_min: strength_min,
        sharp_strength_scale: strength_max - strength_min,
        sharp_limit_min: limit_min,
        sharp_limit_scale: limit_max - limit_min,
        scale: [1.0, 1.0],
        dst_norm: norm,
        src_norm: norm,
        input_viewport: [0, 0, width, height],
        output_viewport: [0, 0, width, height],
        reserved: [0.0; 2],
    }
}

/// The shader's source: NIS's options ahead of its main file, its header
/// in the place the main file includes it.
fn source(hdr: bool) -> String {
    let options = format!(
        "#define NIS_SCALER 0\n#define NIS_HDR_MODE {}\n#define NIS_CLAMP_OUTPUT {}\n#define NIS_BLOCK_WIDTH {BLOCK}\n\
         #define NIS_BLOCK_HEIGHT {BLOCK}\n#define NIS_THREAD_GROUP_SIZE {THREADS}\n",
        u8::from(hdr),
        u8::from(!hdr)
    );
    options + &NIS_MAIN.replacen("#include \"NIS_Scaler.h\"", NIS_SCALER, 1)
}

/// The shader's source for `sharpener`, linear HDR (`hdr`) or SDR.
fn shader_source(sharpener: Sharpener, hdr: bool) -> String {
    match sharpener {
        Sharpener::Nis => source(hdr),
        Sharpener::Cas => cas::source(hdr),
    }
}

/// AMD FidelityFX CAS in sharpen-only mode (module comment). Ported from
/// Kelvaroq 0.3.1-test.46 (the Kelvaroq contributors, GPL-3.0-or-later,
/// `presentation/upscale/sharpen/cas.rs`), adapted to this pass.
mod cas {
    /// AMD's headers (MIT, © Advanced Micro Devices: `cas/LICENSE.txt`),
    /// as Kelvaroq ships them.
    const FFX_A: &str = include_str!("cas/ffx_a.h");
    const FFX_CAS: &str = include_str!("cas/ffx_cas.h");

    /// Pixels on a side of a group: 64 threads, each filtering a pixel in
    /// each 8 by 8 quarter (`ARmp8x8`), as AMD's sample does.
    pub(super) const TILE: u32 = 16;

    /// The shader's constants: `const0`, `const1` (`CasSetup`), then the
    /// last pixel's coordinates.
    pub(super) const WORDS: usize = 10;

    /// In linear HDR, the brightest value sharpened; brighter pixels are
    /// written back unchanged (module comment). Its proxy, x / (1 + x), is
    /// 1023/1024, exact in an `f32`.
    pub(super) const HDR_CEILING: f32 = 1023.0;

    /// CAS's `sharpness` (0 to 1) for a strength asked ([`super::ask`], 0
    /// off to 1): the same number, held in [0, 1], 0 if not a number. The
    /// pass runs only above 0, so CAS's own 0 (AMD's default, a lobe of
    /// -1/8) is reached only as the limit; 1 is AMD's most (-1/5).
    pub(super) fn sharpness(strength: f32) -> f32 {
        if strength.is_finite() { strength.clamp(0.0, 1.0) } else { 0.0 }
    }

    /// An `f32` as a half float's bits, the way `ffx_a.h`'s CPU
    /// `AU1_AH1_AF1` does it (its tables, by rule: truncating, the largest
    /// finite half above its range, 0 below it). Only the packed path,
    /// which cs_5_1 does not compile, reads it.
    fn half_bits(f: f32) -> u16 {
        let u = f.to_bits();
        let sign = ((u >> 16) & 0x8000) as u16;
        let e = (u >> 23) & 0xff;
        let mantissa = u & 0x7f_ffff;
        let (base, shift) = match e {
            0..103 => (0, 24),
            103..113 => (0x400 >> (113 - e), 126 - e),
            113..143 => ((e - 112) << 10, 13),
            _ => (0x7bff, 24),
        };
        sign | (base + (mantissa >> shift)) as u16
    }

    /// `CasSetup` (`ffx_cas.h`, its CPU path, the same operations in the
    /// same order, in `f32`) with the input's size equal to the output's,
    /// `width` x `height`, then the last pixel (`width - 1`, `height - 1`).
    pub(super) fn constants(sharpness: f32, width: u32, height: u32) -> [u32; WORDS] {
        let (w, h) = (width as f32, height as f32);
        // ARcpF1 is 1.0f / a on the CPU.
        let (rw, rh) = (1.0 / w, 1.0 / h);
        // ALerpF1(8, 5, ASatF1(sharpness)): b * c + (-a * c + a).
        let s = sharpness.clamp(0.0, 1.0);
        let sharp = -(1.0 / (5.0 * s + (-8.0 * s + 8.0)));
        [
            (w * rw).to_bits(),
            (h * rh).to_bits(),
            (0.5 * w * rw - 0.5).to_bits(),
            (0.5 * h * rh - 0.5).to_bits(),
            sharp.to_bits(),
            u32::from(half_bits(sharp)) | (u32::from(half_bits(0.0)) << 16),
            (8.0 * w * rw).to_bits(),
            0,
            width.saturating_sub(1),
            height.saturating_sub(1),
        ]
    }

    /// The shader: AMD's options and `ffx_a.h`, our hooks (`CasLoad`,
    /// `CasInput`, which `ffx_cas.h` calls), `ffx_cas.h`, our entry point.
    /// Constants at b0 (the root constants), our copy of the picture at t0,
    /// the output at u0, as NIS's.
    pub(super) fn source(hdr: bool) -> String {
        let hooks = format!(
            r#"
cbuffer larp_cas : register(b0) {{ uint4 cas0; uint4 cas1; uint2 last; }};
Texture2D<float4> picture : register(t0);
RWTexture2D<float4> sharpened : register(u0);
#define LARP_CEILING {HDR_CEILING:.1}
float3 larp_read(int2 p) {{ return picture.Load(int3(clamp(p, int2(0, 0), int2(last)), 0)).rgb; }}
#if LARP_CAS_HDR
AF3 CasLoad(ASU2 p) {{ AF3 c = max(larp_read(p), 0.0); return c / (1.0 + c); }}
AF3 larp_back(AF3 y) {{ y = clamp(y, 0.0, LARP_CEILING / (LARP_CEILING + 1.0)); return y / (1.0 - y); }}
#else
AF3 CasLoad(ASU2 p) {{ return larp_read(p); }}
AF3 larp_back(AF3 y) {{ return y; }}
#endif
void CasInput(inout AF1 r, inout AF1 g, inout AF1 b) {{}}
"#
        );
        let entry = format!(
            r#"
void larp_pixel(AU2 p) {{
    if (p.x > last.x || p.y > last.y) return;
    AF3 c;
    CasFilter(c.r, c.g, c.b, p, cas0, cas1, true);
    float4 was = picture.Load(int3(p, 0));
    AF3 o = larp_back(c);
#if LARP_CAS_HDR
    if (max(was.r, max(was.g, was.b)) > LARP_CEILING) o = was.rgb;
#endif
    sharpened[p] = float4(o, was.a);
}}
[numthreads(64, 1, 1)]
void main(uint3 thread : SV_GroupThreadID, uint3 group : SV_GroupID) {{
    AU2 p = ARmp8x8(thread.x) + AU2(group.x * {TILE}u, group.y * {TILE}u);
    larp_pixel(p);
    larp_pixel(p + AU2(8u, 0u));
    larp_pixel(p + AU2(8u, 8u));
    larp_pixel(p + AU2(0u, 8u));
}}
"#
        );
        let exact = if hdr { "#define CAS_GO_SLOWER 1\n" } else { "" };
        format!(
            "#define A_GPU 1\n#define A_HLSL 1\n#define LARP_CAS_HDR {}\n{exact}{FFX_A}\n{hooks}\n{FFX_CAS}\n{entry}",
            u8::from(hdr)
        )
    }
}

/// What the pass records with: the heap of its views, the root signature,
/// a pipeline for each mode (SDR, linear HDR; made on a thread of its own
/// from its first pass on, None if it could not be), and our texture.
struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    pipelines: [Aside<Option<ID3D12PipelineState>>; 2],
    copy: Mutex<Option<ID3D12Resource>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| Pass::new(device).map_err(|e| give_up(format!("its heap or root signature ({e})"))).ok())
        .as_ref()
}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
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
        // s0: NIS's `samplerLinearClamp`.
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        // SAFETY: the description points at the live parameters, ranges and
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
                pipelines: [Aside::new(), Aside::new()],
                copy: Mutex::new(None),
            })
        }
    }

    /// The pipeline of the linear HDR mode (`hdr`) or the SDR one: none
    /// until a thread of its own has made it (the picture goes on as DLSS
    /// left it for those frames: the driver's compiler took 5 s of the
    /// title's recording thread here).
    fn pipeline(&'static self, device: &ID3D12Device, hdr: bool) -> Option<&'static ID3D12PipelineState> {
        self.pipelines[usize::from(hdr)]
            .ask(|| {
                let device = device.clone();
                crate::aside::thread("sharpening", move || {
                    let begun = std::time::Instant::now();
                    let made = self.make(&device, hdr);
                    if made.is_ok() {
                        tracing::info!(
                            hdr,
                            ms = begun.elapsed().as_millis() as u64,
                            "sharpening: its pipeline is made, off the title's threads; the pictures are sharpened from here on"
                        );
                    }
                    self.pipelines[usize::from(hdr)]
                        .done(made.map_err(|e| give_up(format!("its pipeline, HDR {hdr} ({e})"))).ok());
                })
            })?
            .as_ref()
    }

    fn make(&self, device: &ID3D12Device, hdr: bool) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let _noted = crate::stall::own_pipeline();
        // The run's sharpener ([`sharpener`]), fixed for the run: a
        // pipeline for each mode of it.
        let code = crate::host::compile(&shader_source(sharpener(), hdr), s!("main"), s!("cs_5_1"))?;
        // SAFETY: the description points at the live code and root
        // signature through the call.
        unsafe {
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })
        }
    }

    /// Our texture for an output of `desc`: the one there is if it has the
    /// output's size and format, else a new one in the common layout.
    fn copy(&self, device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC, hdr: bool) -> Option<ID3D12Resource> {
        let mut copy = self.copy.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = copy.as_ref() {
            // SAFETY: a live resource.
            let d = unsafe { c.GetDesc() };
            if (d.Width, d.Height, d.Format) == (desc.Width, desc.Height, desc.Format) {
                return Some(c.clone());
            }
        }
        if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || desc.DepthOrArraySize != 1 || desc.SampleDesc.Count != 1 {
            give_up(format!("the output is no plain 2D texture ({desc:?})"));
            return None;
        }
        if !usable(device, desc.Format) {
            give_up(format!("the output's format {} cannot be sampled and stored by shaders on this host", desc.Format.0));
            return None;
        }
        let made_desc = D3D12_RESOURCE_DESC {
            MipLevels: 1,
            Alignment: 0,
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_NONE,
            ..*desc
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a texture; the common state is the
        // common layout.
        let result = unsafe {
            device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &made_desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut made,
            )
        };
        let made = match (result, made) {
            (Ok(()), Some(t)) => t,
            (result, _) => {
                give_up(format!("a copy of the output ({}x{}, format {}: {result:?})", desc.Width, desc.Height, desc.Format.0));
                return None;
            }
        };
        crate::hostmem::committed(crate::hostmem::Pool::Sharpen, &heap, &made);
        crate::residency::set_resource(device, &made, crate::residency::Priority::Critical);
        MADE.fetch_add(1, Relaxed);
        tracing::info!(
            size = format_args!("{}x{}", desc.Width, desc.Height),
            format = desc.Format.0,
            mode = if hdr { "linear HDR" } else { "SDR" },
            strength = strength(),
            "sharpening: {} on DLSS's picture; a copy of the output made for its size and format",
            sharpener().name()
        );
        *copy = Some(made.clone());
        Some(made)
    }
}

/// Whether shaders on the host can sample `format` and store to it through
/// a typed unordered access view.
fn usable(device: &ID3D12Device, format: DXGI_FORMAT) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: format, ..Default::default() };
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32)
    };
    asked.is_ok()
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE.0 != 0
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
        && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0 != 0
}

/// A DLSS evaluation was recorded into `list` (`crate::dlss` `dispatch`),
/// writing `output` (the host texture of the title's output) in linear HDR
/// (`hdr`, the context's FFX_HDR) or not: where a strength is asked, the
/// pass is recorded behind it (module comment), and the title's state is
/// set again by its next draw or dispatch.
pub(crate) fn record(list: &HostList, state: &mut crate::draw::State, output: *mut c_void, hdr: bool) {
    LAST_DLSS.store(crate::frame::current().max(1), Relaxed);
    HDR.store(hdr, Relaxed);
    // Read (and, for CAS, said) at the first evaluation, asked or not.
    let sharpener = sharpener();
    let strength = strength();
    if strength <= 0.0 || GIVEN_UP.get().is_some() {
        return;
    }
    // SAFETY: the host texture of the title's output, alive while the
    // title's resource is, through this call.
    let Some(output) = (unsafe { ID3D12Resource::from_raw_borrowed(&output) }) else { return };
    let Some(host) = crate::host::host() else { return };
    let Some(pass) = pass(&host.device) else { return };
    let Some(pipeline) = pass.pipeline(&host.device, hdr) else { return };
    // SAFETY: a live resource.
    let desc = unsafe { output.GetDesc() };
    let Some(copy) = pass.copy(&host.device, &desc, hdr) else { return };
    let (width, height) = (desc.Width as u32, desc.Height);
    let constants = constants(sharpener, strength, width, height, hdr);
    let tile = sharpener.tile();
    let slot = pass.next.fetch_add(1, Relaxed) % (VIEWS / 2) * 2;
    let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((slot + at) * pass.step) as usize };
    let read = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: desc.Format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let write = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: desc.Format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
    };
    let location = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer the location never releases.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    let [output_there, output_back] = crate::barriers::around(output, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_COPY_SOURCE);
    let [copy_there, copy_back] = crate::barriers::around(&copy, FIRST, LAYOUT_COMMON, ACCESS_COPY_DEST);
    let (zone, views) = match sharpener {
        Sharpener::Nis => (
            "layer: NIS sharpening of DLSS's picture",
            ["as NIS's view of its copy of the upscaled picture", "as NIS's view of the upscaled picture"],
        ),
        Sharpener::Cas => (
            "layer: CAS sharpening of DLSS's picture",
            ["as CAS's view of its copy of the upscaled picture", "as CAS's view of the upscaled picture"],
        ),
    };
    crate::cardzones::own(list, zone);
    #[cfg(feature = "diagnostics")]
    list.note_op(|| format!("{} sharpening (ours): DLSS's output copied, sharpened back into it", sharpener.name()));
    let l = &list.list;
    // SAFETY: an open list; slots of our heap; the output, live, and our
    // texture, which the list keeps; our heap, root signature and pipeline,
    // live as long as the process; constants of the root signature's count.
    unsafe {
        host.device.CreateShaderResourceView(&copy, Some(&read), cpu(0));
        crate::shows::wrote(cpu(0), Some(&copy), views[0]);
        host.device.CreateUnorderedAccessView(output, None::<&ID3D12Resource>, Some(&write), cpu(1));
        crate::shows::wrote(cpu(1), Some(output), views[1]);
        crate::barriers::record_textures(l, &[output_there, copy_there]);
        l.CopyTextureRegion(&location(&copy), 0, 0, 0, &location(output), None);
        crate::barriers::record_textures(l, &[output_back, copy_back]);
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(pipeline);
        l.SetComputeRoot32BitConstants(0, CONSTANTS, constants.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) });
        l.Dispatch(width.div_ceil(tile), height.div_ceil(tile), 1);
    }
    list.keep(&copy);
    state.after_foreign(list);
    PASSES.fetch_add(1, Relaxed);
}

/// For the settings menu: which sharpener runs, or why none. With CAS
/// ([`SWITCH`]), NIS's own lines, the name put in NIS's place (every
/// locale keeps "NVIDIA Image Scaling" untranslated).
pub fn status() -> String {
    let line = nis_status();
    match sharpener() {
        Sharpener::Nis => line,
        Sharpener::Cas => line.replace(Sharpener::Nis.name(), Sharpener::Cas.name()),
    }
}

fn nis_status() -> String {
    if strength() <= 0.0 {
        return larp_core::i18n::text("status.sharpen_off").to_owned();
    }
    if let Some(why) = GIVEN_UP.get() {
        return larp_core::i18n::format("status.sharpen_nis_failed", &[why]);
    }
    match crate::dlss::upscaler() {
        crate::dlss::DLSS if LAST_DLSS.load(Relaxed) != 0 => {
            let mode = if HDR.load(Relaxed) {
                larp_core::i18n::text("status.sharpen_mode_hdr")
            } else {
                "SDR"
            };
            larp_core::i18n::format("status.sharpen_nis_mode", &[&mode])
        }
        crate::dlss::DLSS => larp_core::i18n::text("status.sharpen_nis").to_owned(),
        crate::dlss::FSR => larp_core::i18n::text("status.sharpen_fsr").to_owned(),
        // FAVELA (14/12): XeSS's picture is sharpened as DLSS's is (the
        // XeSS dispatch records the same pass, `crate::dlss`).
        crate::dlss::XESS => larp_core::i18n::text("status.sharpen_nis_xess").to_owned(),
        _ => larp_core::i18n::text("status.sharpen_title_unsupported").to_owned(),
    }
}

/// The report's line (diagnostics builds), once DLSS has evaluated.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if LAST_DLSS.load(Relaxed) == 0 {
        return;
    }
    tracing::debug!(
        "  sharpening ({} on DLSS's picture) per frame: {:.2} passes; strength {:.2}; since the start {} copies of the \
         output made{}",
        sharpener().name(),
        PASSES.swap(0, Relaxed) as f64 / frames,
        strength(),
        MADE.load(Relaxed),
        GIVEN_UP.get().map_or(String::new(), |why| format!("; given up: {why}")),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_words() {
        assert_eq!(Sharpener::parse(None), Some(Sharpener::Nis));
        assert_eq!(Sharpener::parse(Some("")), Some(Sharpener::Nis));
        assert_eq!(Sharpener::parse(Some("  ")), Some(Sharpener::Nis));
        assert_eq!(Sharpener::parse(Some("nis")), Some(Sharpener::Nis));
        assert_eq!(Sharpener::parse(Some(" NIS ")), Some(Sharpener::Nis));
        assert_eq!(Sharpener::parse(Some("cas")), Some(Sharpener::Cas));
        assert_eq!(Sharpener::parse(Some("CaS\n")), Some(Sharpener::Cas));
        assert_eq!(Sharpener::parse(Some("rcas")), None);
        assert_eq!(Sharpener::parse(Some("1")), None);
        assert_eq!(Sharpener::default(), Sharpener::Nis);
    }

    #[test]
    fn tiles() {
        assert_eq!(Sharpener::Nis.tile(), 32);
        assert_eq!(Sharpener::Cas.tile(), 16);
    }

    #[test]
    fn strength_to_sharpness() {
        assert_eq!(cas::sharpness(0.0), 0.0);
        assert_eq!(cas::sharpness(0.25), 0.25);
        assert_eq!(cas::sharpness(0.5), 0.5);
        assert_eq!(cas::sharpness(1.0), 1.0);
        assert_eq!(cas::sharpness(-1.0), 0.0);
        assert_eq!(cas::sharpness(2.0), 1.0);
        assert_eq!(cas::sharpness(f32::NAN), 0.0);
        assert_eq!(cas::sharpness(f32::INFINITY), 0.0);
    }

    /// `CasSetup`'s values for a 3840 x 2160 picture, input = output, as
    /// its CPU path computes them in `f32` (worked out apart, with Python's
    /// `struct` rounding to `f32`).
    #[test]
    fn cas_setup_4k() {
        let one = 1.0f32.to_bits();
        let eight = 8.0f32.to_bits();
        for (sharpness, peak, half) in
            [(0.0, 0xbe00_0000u32, 0xb000u32), (0.5, 0xbe1d_89d9, 0xb0ec), (1.0, 0xbe4c_cccd, 0xb266)]
        {
            let c = cas::constants(sharpness, 3840, 2160);
            assert_eq!(c[..4], [one, one, 0, 0], "const0, sharpness {sharpness}");
            assert_eq!(c[4], peak, "const1[0], sharpness {sharpness}");
            assert_eq!(c[5], half, "const1[1], sharpness {sharpness}");
            assert_eq!(c[6..8], [eight, 0], "const1[2..], sharpness {sharpness}");
            assert_eq!(c[8..], [3839, 2159]);
        }
        // AMD's lobes: -1/8 at 0, -1/5 at 1.
        assert_eq!(f32::from_bits(cas::constants(0.0, 2560, 1440)[4]), -0.125);
        assert_eq!(f32::from_bits(cas::constants(1.0, 2560, 1440)[4]), -0.2);
    }

    #[test]
    fn cas_words_in_root_constants() {
        let w = constants(Sharpener::Cas, 0.5, 2560, 1440, true);
        assert_eq!(w[..cas::WORDS], cas::constants(0.5, 2560, 1440));
        assert!(w[cas::WORDS..].iter().all(|&x| x == 0));
        // NIS's are its `Config`, unchanged.
        let n = constants(Sharpener::Nis, 0.5, 2560, 1440, false);
        assert_eq!(f32::from_bits(n[0]), 2.0 * 1127.0 / 1024.0);
        // input_viewport: 0, 0, width, height.
        assert_eq!(n[18..22], [0, 0, 2560, 1440]);
    }

    #[test]
    fn cas_source() {
        for hdr in [false, true] {
            let s = cas::source(hdr);
            assert!(s.starts_with("#define A_GPU 1\n#define A_HLSL 1\n"));
            assert!(s.contains(&format!("#define LARP_CAS_HDR {}\n", u8::from(hdr))));
            // Directives, not AMD's commented examples.
            let directive = |d: &str| s.lines().any(|l| l.trim_start().starts_with(d));
            // (AMD's header defines CAS_GO_SLOWER itself only under A_HALF, which we never define:
            // our own define is in the prefix ahead of the headers, in HDR only)
            let prefix = format!("#define A_GPU 1\n#define A_HLSL 1\n#define LARP_CAS_HDR {}\n", u8::from(hdr));
            assert_eq!(s[prefix.len()..].starts_with("#define CAS_GO_SLOWER 1\n"), hdr);
            assert!(!directive("#define A_HALF"));
            assert!(!directive("#define CAS_PACKED_ONLY"));
            assert!(!directive("#include"), "our compiler takes no include handler");
            assert!(directive("#define LARP_CEILING 1023.0"));
            // The hooks ahead of AMD's filter, our entry point after it.
            let hooks = s.find("AF3 CasLoad(ASU2 p) {").unwrap();
            let filter = s.find("void CasFilter(").unwrap();
            let entry = s.find("void larp_pixel(").unwrap();
            let main = s.rfind("[numthreads(64, 1, 1)]\nvoid main(").unwrap();
            assert!(hooks < filter && filter < entry && entry < main);
        }
    }

    /// The HDR proxy the shader uses, on the CPU: reversible below the
    /// ceiling, the ceiling's proxy exact.
    #[test]
    fn hdr_proxy() {
        let top = cas::HDR_CEILING / (cas::HDR_CEILING + 1.0);
        assert_eq!(top, 1023.0 / 1024.0);
        assert_eq!(top / (1.0 - top), cas::HDR_CEILING);
        for x in [0.0f32, 0.18, 1.0, 4.0, 80.0, 500.0] {
            let y = x / (1.0 + x);
            let back = y / (1.0 - y);
            assert!((back - x).abs() <= x * 1e-4 + 1e-6, "{x} came back as {back}");
        }
    }
}
