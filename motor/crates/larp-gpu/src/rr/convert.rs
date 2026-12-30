//! FAVELA: the compute pass of ours that turns the title's G-buffer targets
//! into the linear guides DLSS Ray Reconstruction takes:
//! - diffuse albedo (`RGBA16F`, linearized by an sRGB view where the
//!   backing texture is typeless);
//! - specular albedo (`RGBA16F`, integrated with `EnvBRDFApprox2` from F0
//!   and N.V);
//! - normals with the roughness packed (`RGBA16F`; the 24-bit octahedral
//!   code decoded and normalized, the roughness `1 - gloss`);
//! - where the title's reflection filter was seen, the specular hit
//!   distance (`R16F`, resampled from the traced size; what it is read from
//!   and how it is cleaned: `super::hit`);
//! - where the colour is given, a reactive mask for very bright (emissive)
//!   pixels (`R8_UNORM`).
//!
//! Ported from skuza-oss/vodka `crates/larp-gpu/src/rr/convert.rs` (GPL-3.0;
//! 779af6e4, 08aa0a43 and the v0.7.0 state ad61e457), the port of
//! larpcity/larp PR #930 (wh1te-rgb, Swaizhd; the octahedral field order by
//! BrandonCasa). `EnvBRDFApprox2` is the fit NVIDIA's Ray Reconstruction
//! integration guide gives for the specular albedo.

use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::hit::{FAR, Source};
use super::{Map, Normals, Roughness, Specular};
use crate::aside::Aside;
use crate::barriers::{Texture, record_textures, srv_to_uav_around};
use crate::host::HostList;

/// N.V where the camera is not known.
pub(super) const NOV: f32 = 0.5;
/// The diffuse albedo of a pixel the G-buffer pass did not write (sky).
pub(super) const UNWRITTEN: f32 = 0.5;
pub(super) const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
pub(super) const HIT_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16_FLOAT;
const REACTIVE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8_UNORM;
const GROUP: u32 = 8;
/// The reactive mask: 0 up to this luminance, [`REACTIVE_MOST`] from
/// [`REACTIVE_FROM`] + [`REACTIVE_OVER`] on.
const REACTIVE_FROM: f32 = 4.0;
const REACTIVE_OVER: f32 = 12.0;
const REACTIVE_MOST: f32 = 0.85;

/// How the map's targets are coded, as the shader is compiled for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Kinds {
    pub oct24: bool,
    pub rough_channel: u32,
    pub gloss: bool,
    pub specular: u32,
    /// What the hit distance is read from; any but the surface's is cleaned
    /// ([`Kinds::source`]).
    pub hit: Source,
}

impl Kinds {
    pub(super) fn of(map: &Map) -> Kinds {
        Kinds {
            oct24: map.normals_kind == Normals::Oct24,
            rough_channel: if map.roughness == Roughness::Packed { 3 } else { 0 },
            gloss: matches!(map.roughness, Roughness::Gloss(_)),
            specular: match map.specular_kind {
                Specular::Albedo => 0,
                Specular::F0 => 1,
                Specular::F0Squared => 2,
            },
            hit: Source::Surface,
        }
    }

    /// The program: without `LARP_RR_HIT_SOURCE` what it was before that
    /// switch, to the letter. With it the distance read is cleaned: a texel
    /// with no hit (negative for the rays; a NaN) is [`FAR`], as the title's
    /// filter takes it, and no distance is more than that. The filter's own
    /// output carries a flag in its sign: its modulus.
    fn source(&self) -> String {
        let plain = format!("{}{SOURCE}", self.defines());
        let length = match self.hit {
            Source::Surface => return plain,
            Source::Rays => "d",
            Source::Resolve => "abs(d)",
        };
        let clean = format!(
            "float cleaned(float d) {{\n    d = {length};\n    return d >= 0.0 ? min(d, {FAR:?}) : {FAR:?};\n}}\n\n{ENTRY}"
        );
        plain.replacen(ENTRY, &clean, 1).replacen(HIT_READ, &format!("cleaned({HIT_READ})"), 1)
    }

    fn defines(&self) -> String {
        format!(
            "#define OCT24 {}\n#define ROUGH_CHANNEL {}\n#define GLOSS {}\n#define SPECULAR {}\n#define UNWRITTEN {:?}\n\
             #define REACTIVE_FROM {:?}\n#define REACTIVE_OVER {:?}\n#define REACTIVE_MOST {:?}\n",
            u32::from(self.oct24),
            self.rough_channel,
            u32::from(self.gloss),
            self.specular,
            UNWRITTEN,
            REACTIVE_FROM,
            REACTIVE_OVER,
            REACTIVE_MOST
        )
    }
}

/// The shader's entry, and its read of the hit distance ([`Kinds::source`]).
const ENTRY: &str = "[RootSignature(RS)]";
const HIT_READ: &str = "hit_in[min(id.xy * hit_size / uint2(width, height), hit_size - 1)]";

const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=16, b0), DescriptorTable(SRV(t0, numDescriptors=6), UAV(u0, numDescriptors=5))"
cbuffer Constants : register(b0) {
    uint width;
    uint height;
    float nov;
    uint camera;
    float3 right;
    float scale_x;
    float3 up;
    float scale_y;
    float3 back;
    uint flags;
};
Texture2D<float4> albedo_in : register(t0);
Texture2D<float4> normals_in : register(t1);
Texture2D<float4> rough_in : register(t2);
Texture2D<float4> specular_in : register(t3);
Texture2D<float> hit_in : register(t4);
Texture2D<float4> color_in : register(t5);
RWTexture2D<float4> albedo_out : register(u0);
RWTexture2D<float4> specular_out : register(u1);
RWTexture2D<float4> normals_out : register(u2);
RWTexture2D<float> hit_out : register(u3);
RWTexture2D<unorm float> reactive_out : register(u4);

float3 oct24(float3 gba) {
    uint3 b = (uint3)round(saturate(gba) * 255.0);
    uint p = b.x | (b.y << 8) | (b.z << 16);
    float2 e = float2((float)(p & 0xfff), (float)((p >> 12) & 0xfff)) / 2047.5 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.x -= n.x >= 0.0 ? t : -t;
    n.y -= n.y >= 0.0 ? t : -t;
    return n;
}

float3 EnvBRDFApprox2(float3 SpecularColor, float alpha, float NoV) {
    NoV = saturate(abs(NoV));
    float4 X;
    X.x = 1.f;
    X.y = NoV;
    X.z = NoV * NoV;
    X.w = NoV * X.z;
    float4 Y;
    Y.x = 1.f;
    Y.y = alpha;
    Y.z = alpha * alpha;
    Y.w = alpha * Y.z;
    float2x2 M1 = float2x2(0.99044f, -1.28514f, 1.29678f, -0.755907f);
    float3x3 M2 = float3x3(1.f, 2.92338f, 59.4188f, 20.3225f, -27.0302f, 222.592f, 121.563f, 626.13f, 316.627f);
    float2x2 M3 = float2x2(0.0365463f, 3.32707f, 9.0632f, -9.04756f);
    float3x3 M4 = float3x3(1.f, 3.59685f, -1.36772f, 9.04401f, -16.3174f, 9.22949f, 5.56589f, 19.7886f, -20.2123f);
    float bias = dot(mul(M1, X.xy), Y.xy) * rcp(dot(mul(M2, X.xyw), Y.xyw));
    float scale = dot(mul(M3, X.xy), Y.xy) * rcp(dot(mul(M4, X.xzw), Y.xyw));
    bias *= saturate(SpecularColor.g * 50);
    return mad(SpecularColor, max(0, scale), max(0, bias));
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= width || id.y >= height) {
        return;
    }
    if ((flags & 1u) != 0u) {
        uint2 hit_size;
        hit_in.GetDimensions(hit_size.x, hit_size.y);
        hit_out[id.xy] = hit_in[min(id.xy * hit_size / uint2(width, height), hit_size - 1)];
    }
    if ((flags & 2u) != 0u) {
        float3 c = color_in[id.xy].rgb;
        float3 safe = all(isfinite(c)) ? max(c, 0.0) : float3(0.0, 0.0, 0.0);
        float luma = dot(safe, float3(0.2126, 0.7152, 0.0722));
        reactive_out[id.xy] = saturate((luma - REACTIVE_FROM) / REACTIVE_OVER) * REACTIVE_MOST;
    }
    float4 normal_texel = normals_in[id.xy];
    float3 albedo = albedo_in[id.xy].rgb;
    float3 specular = specular_in[id.xy].rgb;
    if (!any(normal_texel.rgb) && !any(albedo) && !any(specular)) {
        albedo_out[id.xy] = float4(UNWRITTEN, UNWRITTEN, UNWRITTEN, 1.0);
        specular_out[id.xy] = float4(0.0, 0.0, 0.0, 1.0);
        normals_out[id.xy] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }
#if OCT24
    float3 n = oct24(normal_texel.gba);
#else
    float3 n = normal_texel.rgb;
#endif
    float length_squared = dot(n, n);
    n = length_squared > 1e-12 ? n * rsqrt(length_squared) : float3(0.0, 0.0, 1.0);
    float roughness = saturate(rough_in[id.xy][ROUGH_CHANNEL]);
#if GLOSS
    roughness = 1.0 - roughness;
#endif
#if SPECULAR == 2
    float3 x2 = specular * specular;
    specular = x2 * (2.0 - x2);
#endif
    float n_dot_v = nov;
    if (camera != 0) {
        float2 ndc = float2(((float)id.x + 0.5) / width * 2.0 - 1.0, 1.0 - ((float)id.y + 0.5) / height * 2.0);
        float3 ray = normalize(ndc.x / scale_x * right + ndc.y / scale_y * up - back);
        n_dot_v = dot(n, -ray);
    }
#if SPECULAR != 0
    specular = EnvBRDFApprox2(specular, roughness * roughness, n_dot_v);
#endif
    albedo_out[id.xy] = float4(albedo, 1.0);
    specular_out[id.xy] = float4(specular, 1.0);
    normals_out[id.xy] = float4(n, roughness);
}
"#;

/// The shader's functions, for a pass of ours that writes the same guides
/// ([`super::water`]).
pub(super) fn functions() -> &'static str {
    let start = SOURCE.find("float3 oct24(").unwrap_or(0);
    &SOURCE[start..SOURCE.find(ENTRY).unwrap_or(start)]
}

struct Made {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

// SAFETY: a root signature and a pipeline state are free-threaded.
unsafe impl Send for Made {}
// SAFETY: as above.
unsafe impl Sync for Made {}

impl Made {
    fn new(device: &ID3D12Device, kinds: Kinds) -> Result<Made, String> {
        let _noted = crate::stall::own_pipeline();
        let source = kinds.source();
        let code = crate::host::compile(&source, windows::core::s!("main"), windows::core::s!("cs_5_1"))
            .map_err(|e| format!("HLSL compile: {e}"))?;
        // SAFETY: valid compiled DXBC blob containing `[RootSignature(RS)]`.
        unsafe {
            let root: ID3D12RootSignature = device
                .CreateRootSignature(0, &code)
                .map_err(|e| format!("CreateRootSignature: {e}"))?;
            let pso: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .map_err(|e| format!("CreateComputePipelineState: {e}"))?;
            Ok(Made { root, pso })
        }
    }
}

/// The conversion's pipeline, made on a thread of its own from the first
/// ask on; until then the frames are Super Resolution's ([`super::fallback`]).
fn made(device: &ID3D12Device, kinds: Kinds) -> Result<&'static Made, String> {
    static MADE: Aside<Result<(Kinds, Made), String>> = Aside::new();
    let entry = MADE.ask(|| {
        let device = device.clone();
        crate::aside::thread("rr guides", move || {
            let res = Made::new(&device, kinds).map(|m| (kinds, m));
            match &res {
                Ok(_) => tracing::info!(target: "larp_gpu::host", ?kinds, "Ray Reconstruction: the guides' conversion pass is ready"),
                Err(why) => tracing::warn!(target: "larp_gpu::host", "Ray Reconstruction: the guides' conversion pass could not be made: {why}"),
            }
            MADE.done(res);
        })
    });
    match entry.ok_or(super::pass::BEING_MADE)? {
        Ok((k, m)) if *k == kinds => Ok(m),
        Ok((k, _)) => Err(format!("compiled for {k:?}, asked for {kinds:?}")),
        Err(why) => Err(why.clone()),
    }
}

pub(super) struct Input<'a> {
    pub texture: &'a ID3D12Resource,
    pub view_format: u32,
}

/// The format an input is viewed in: the pass's for a typeless texture,
/// else the texture's own.
pub(super) fn view_format(input: &Input<'_>) -> DXGI_FORMAT {
    // SAFETY: live D3D12 resource.
    let own = unsafe { input.texture.GetDesc() }.Format;
    viewed_as(own.0 as u32, input.view_format)
}

fn viewed_as(own: u32, pass: u32) -> DXGI_FORMAT {
    if super::typeless(own) { DXGI_FORMAT(pass as i32) } else { DXGI_FORMAT(own as i32) }
}

/// The views of one conversion: the six inputs' and the five outputs'.
const VIEWS: u32 = 11;
/// The slots of views the ring starts with: a slot is taken each
/// conversion and free again once the list that named it has run, so a
/// slot per frame the card may still be on, with room to spare.
const RING_SLOTS: usize = 6;
/// The most slots a ring grows to; past it a conversion's views take a
/// heap of their own, as each frame's did before the ring.
const RING_MOST: usize = 48;

/// A shader-visible heap of views kept for the run, in slots of [`VIEWS`]:
/// a slot's token is held by the list that names its views
/// ([`HostList::hold`]) until the list has run and is reset, so a slot whose
/// token the ring alone holds is read by nothing on the card and may be
/// written again.
pub(super) struct Ring<H> {
    heap: H,
    tokens: Vec<Arc<()>>,
    next: usize,
}

impl<H> Ring<H> {
    fn new(heap: H, slots: usize) -> Ring<H> {
        Ring { heap, tokens: (0..slots).map(|_| Arc::new(())).collect(), next: 0 }
    }

    /// The next slot no list holds, in turn from the one after the last
    /// taken, with its token.
    fn take(&mut self) -> Option<(usize, Arc<()>)> {
        let len = self.tokens.len();
        let slot = (0..len).map(|i| (self.next + i) % len).find(|&s| Arc::strong_count(&self.tokens[s]) == 1)?;
        // The list's release of the token (after its run) before our
        // writes to the slot's views.
        std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
        self.next = (slot + 1) % len;
        Some((slot, self.tokens[slot].clone()))
    }
}

/// The descriptors of a ring of `slots` slots.
fn ring_descriptors(slots: usize) -> u32 {
    VIEWS * slots as u32
}

/// Where slot `slot`'s views start in the heap, for descriptors `step`
/// bytes apart.
fn slot_offset(slot: usize, step: usize) -> usize {
    slot * VIEWS as usize * step
}

/// A slot of `ring`: its heap, its index and its token. With every slot
/// held the ring grows to twice its slots in a new heap made by `make`
/// (the lists holding the old heap's slots keep that heap alive); `None`
/// past [`RING_MOST`].
pub(super) fn ring_slot<H: Clone, E>(
    ring: &mut Option<Ring<H>>,
    make: impl FnOnce(usize) -> Result<H, E>,
) -> Result<Option<(H, usize, Arc<()>)>, E> {
    if let Some(r) = ring.as_mut()
        && let Some((slot, token)) = r.take()
    {
        return Ok(Some((r.heap.clone(), slot, token)));
    }
    let slots = ring.as_ref().map_or(RING_SLOTS, |r| r.tokens.len() * 2);
    if slots > RING_MOST {
        return Ok(None);
    }
    let r = ring.insert(Ring::new(make(slots)?, slots));
    Ok(r.take().map(|(slot, token)| (r.heap.clone(), slot, token)))
}

pub(super) struct HeldRing(pub(super) Option<Ring<ID3D12DescriptorHeap>>);
// SAFETY: a D3D12 descriptor heap is free-threaded; reached under `RING`'s lock.
unsafe impl Send for HeldRing {}
static RING: Mutex<HeldRing> = Mutex::new(HeldRing(None));

pub(super) fn view_heap(device: &ID3D12Device, descriptors: u32) -> windows::core::Result<ID3D12DescriptorHeap> {
    // SAFETY: plain creation of a shader-visible heap.
    unsafe {
        device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: descriptors,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            ..Default::default()
        })
    }
}

/// The heap and slot this conversion writes its views to: a slot of the
/// ring, held by `list` until it has run.
fn views_slot(list: &HostList, device: &ID3D12Device) -> windows::core::Result<(ID3D12DescriptorHeap, usize)> {
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    let mut grown = None;
    let taken = ring_slot(&mut ring.0, |slots| {
        grown = Some(slots);
        view_heap(device, ring_descriptors(slots))
    })?;
    if let Some(slots) = grown {
        tracing::info!(target: "larp_gpu::host", slots, "Ray Reconstruction: a ring of {} guide views made", ring_descriptors(slots));
    }
    if let Some((heap, slot, token)) = taken {
        list.hold(Box::new(token));
        return Ok((heap, slot));
    }
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
        tracing::warn!(target: "larp_gpu::host", "Ray Reconstruction: all {RING_MOST} guide view slots are held by lists; a heap of their own (said once)");
    }
    Ok((view_heap(device, VIEWS)?, 0))
}

/// The conversion's outputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Guide {
    Albedo,
    Specular,
    Normals,
    Hit,
    Reactive,
}

impl Guide {
    fn format(self) -> DXGI_FORMAT {
        match self {
            Guide::Albedo | Guide::Specular | Guide::Normals => FORMAT,
            Guide::Hit => HIT_FORMAT,
            Guide::Reactive => REACTIVE_FORMAT,
        }
    }
}

/// The targets made for one render size: the three guides always, the hit
/// distance and the reactive mask from the first frame that has their
/// input, then kept while the size holds (an input that comes and goes
/// makes nothing again).
struct Targets<T> {
    size: [u32; 2],
    guides: [T; 3],
    hit: Option<T>,
    reactive: Option<T>,
}

/// A conversion's outputs: the hit distance and the reactive mask only
/// where their input is.
pub(super) struct Outputs<T = ID3D12Resource> {
    pub albedo: T,
    pub specular: T,
    pub normals: T,
    pub hit: Option<T>,
    pub reactive: Option<T>,
}

/// This frame's targets from `held`, made with `make` where the size
/// changed or an output `want`ed (hit distance, reactive mask) has none.
fn fill<T: Clone, E>(
    held: &mut Option<Targets<T>>,
    size: [u32; 2],
    want: [bool; 2],
    mut make: impl FnMut(Guide) -> Result<T, E>,
) -> Result<Outputs<T>, E> {
    // The old size's go first: the card need not hold both sizes at once.
    let t = match held.take().filter(|t| t.size == size) {
        Some(t) => held.insert(t),
        None => {
            let guides = [make(Guide::Albedo)?, make(Guide::Specular)?, make(Guide::Normals)?];
            held.insert(Targets { size, guides, hit: None, reactive: None })
        }
    };
    if want[0] && t.hit.is_none() {
        t.hit = Some(make(Guide::Hit)?);
    }
    if want[1] && t.reactive.is_none() {
        t.reactive = Some(make(Guide::Reactive)?);
    }
    let [albedo, specular, normals] = t.guides.clone();
    Ok(Outputs {
        albedo,
        specular,
        normals,
        hit: t.hit.clone().filter(|_| want[0]),
        reactive: t.reactive.clone().filter(|_| want[1]),
    })
}

struct HeldTargets(Option<Targets<ID3D12Resource>>);
// SAFETY: D3D12 resources are free-threaded; reached under `TARGETS`' lock.
unsafe impl Send for HeldTargets {}
static TARGETS: Mutex<HeldTargets> = Mutex::new(HeldTargets(None));

/// The guides' textures and the ring of views let go: a list that still
/// names them keeps them until it has run.
pub(super) fn release_targets() {
    let targets = TARGETS.lock().unwrap_or_else(|e| e.into_inner()).0.take();
    drop(targets);
    // Lists that still name the ring's heap keep it.
    let ring = RING.lock().unwrap_or_else(|e| e.into_inner()).0.take();
    drop(ring);
}

const DEFAULT_HEAP: D3D12_HEAP_PROPERTIES = D3D12_HEAP_PROPERTIES {
    Type: D3D12_HEAP_TYPE_DEFAULT,
    CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_UNKNOWN,
    MemoryPoolPreference: D3D12_MEMORY_POOL_UNKNOWN,
    CreationNodeMask: 0,
    VisibleNodeMask: 0,
};

/// A guide texture, counted in the memory account until it is destroyed.
pub(super) fn create_texture(device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> windows::core::Result<ID3D12Resource> {
    let mut texture: Option<ID3D12Resource> = None;
    // SAFETY: committed texture created in `D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE` (`LAYOUT_SHADER_RESOURCE`).
    unsafe {
        device.CreateCommittedResource(
            &DEFAULT_HEAP,
            D3D12_HEAP_FLAG_NONE,
            &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(size[0]),
                Height: size[1],
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            },
            D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE,
            None,
            &mut texture,
        )?;
    }
    let texture = texture.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    crate::hostmem::committed(crate::hostmem::Pool::RayReconstruction, &DEFAULT_HEAP, &texture);
    Ok(texture)
}

fn targets(device: &ID3D12Device, size: [u32; 2], want: [bool; 2]) -> Result<Outputs, String> {
    let mut held = TARGETS.lock().unwrap_or_else(|e| e.into_inner());
    fill(&mut held.0, size, want, |guide| {
        let made = create_texture(device, size, guide.format());
        if made.is_ok() {
            tracing::info!(target: "larp_gpu::host", ?size, ?guide, "Ray Reconstruction: guide texture made");
        }
        made
    })
    .map_err(|e| format!("failed creating {}x{} RR guide textures: {e}", size[0], size[1]))
}

/// Writes the conversion's views into slot `slot` of `heap`, a null view
/// for an output not made this frame (the shader's writes to it go
/// nowhere); the slot's start for the root table.
fn make_views(
    device: &ID3D12Device,
    heap: &ID3D12DescriptorHeap,
    slot: usize,
    inputs: &[Input<'_>; 4],
    hit: Option<&ID3D12Resource>,
    color: Option<&ID3D12Resource>,
    outputs: &[Option<&ID3D12Resource>; 5],
) -> D3D12_GPU_DESCRIPTOR_HANDLE {
    let srv = |format: DXGI_FORMAT| D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
    };
    // SAFETY: views of live resources into a slot no list on the card names ([`Ring`]).
    unsafe {
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        let offset = slot_offset(slot, step);
        let start = heap.GetCPUDescriptorHandleForHeapStart().ptr + offset;
        let at = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start + i * step };
        for (i, input) in inputs.iter().enumerate() {
            device.CreateShaderResourceView(input.texture, Some(&srv(view_format(input))), at(i));
        }
        let hit_format = hit.map_or(DXGI_FORMAT_R32_FLOAT, |h| h.GetDesc().Format);
        device.CreateShaderResourceView(hit, Some(&srv(hit_format)), at(4));
        // (Typed: `gather` passes no colour without one, `super::color_view_format`.)
        let color_format = color
            .and_then(|c| super::color_view_format(c.GetDesc().Format.0 as u32))
            .map_or(FORMAT, |f| DXGI_FORMAT(f as i32));
        device.CreateShaderResourceView(color, Some(&srv(color_format)), at(5));
        for (i, (output, guide)) in outputs.iter().zip(GUIDES).enumerate() {
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: guide.format(),
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV::default() },
            };
            device.CreateUnorderedAccessView(*output, None::<&ID3D12Resource>, Some(&desc), at(6 + i));
        }
        D3D12_GPU_DESCRIPTOR_HANDLE { ptr: heap.GetGPUDescriptorHandleForHeapStart().ptr + offset as u64 }
    }
}

/// The outputs in the order of the shader's `u0..u4`.
const GUIDES: [Guide; 5] = [Guide::Albedo, Guide::Specular, Guide::Normals, Guide::Hit, Guide::Reactive];

/// The shader's sixteen constants: the size, N.V without a camera, whether
/// there is one, its three axes with the projection's scales after the
/// first two, and the flags (1: a hit distance, 2: a reactive mask).
pub(super) fn constants(render: [u32; 2], view: Option<super::View>, hit: bool, reactive: bool) -> [u32; 16] {
    let camera = view.filter(|v| v.scale[0] > 0.0 && v.scale[1] > 0.0);
    let flags = u32::from(hit) | (u32::from(reactive) << 1);
    let mut words = [render[0], render[1], NOV.to_bits(), u32::from(camera.is_some()), 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, flags];
    if let Some(v) = camera {
        for (row, axis) in v.view_to_world.iter().take(3).enumerate() {
            words[4 + row * 4..7 + row * 4].copy_from_slice(&[axis[0], axis[1], axis[2]].map(f32::to_bits));
        }
        (words[7], words[11]) = (v.scale[0].to_bits(), v.scale[1].to_bits());
    }
    words
}

/// The barriers around the dispatch, for the outputs made this frame only.
fn barriers_for(outputs: &[Option<&ID3D12Resource>; 5]) -> (Vec<Texture>, Vec<Texture>) {
    outputs.iter().flatten().map(|t| srv_to_uav_around(t)).map(|[to_uav, to_srv]| (to_uav, to_srv)).unzip()
}

/// Records the conversion into `list` (which is then in a state of ours:
/// the caller says so to the title's state, `after_foreign`). Every error
/// is found before anything is recorded.
pub(super) fn record(
    list: &HostList,
    render: [u32; 2],
    kinds: Kinds,
    inputs: &[Input<'_>; 4],
    hit: Option<&ID3D12Resource>,
    color: Option<&ID3D12Resource>,
    view: Option<super::View>,
) -> Result<Outputs, String> {
    let Some(host) = crate::host::host() else {
        return Err("host device unavailable".to_owned());
    };
    let made = made(&host.device, kinds)?;
    let outputs = targets(&host.device, render, [hit.is_some(), color.is_some()])?;
    let present = [Some(&outputs.albedo), Some(&outputs.specular), Some(&outputs.normals), outputs.hit.as_ref(), outputs.reactive.as_ref()];
    let (heap, slot) =
        views_slot(list, &host.device).map_err(|e| format!("failed creating RR guide descriptor heap: {e}"))?;
    let table = make_views(&host.device, &heap, slot, inputs, hit, color, &present);
    let words = constants(render, view, hit.is_some(), color.is_some());
    for tex in present.iter().flatten() {
        list.keep(*tex);
    }
    list.keep(&heap);

    let (to_uav, to_srv) = barriers_for(&present);
    crate::cardzones::own(list, "layer: Ray Reconstruction guides (ours)");
    record_textures(&list.list, &to_uav);
    // SAFETY: open command list, the ring's shader-visible heap & compiled root signature/PSO.
    unsafe {
        list.list.SetDescriptorHeaps(&[Some(heap.clone())]);
        list.list.SetComputeRootSignature(&made.root);
        list.list.SetPipelineState(&made.pso);
        list.list.SetComputeRoot32BitConstants(0, 16, words.as_ptr().cast(), 0);
        list.list.SetComputeRootDescriptorTable(1, table);
        list.list.Dispatch(render[0].div_ceil(GROUP), render[1].div_ceil(GROUP), 1);
    }
    record_textures(&list.list, &to_srv);
    Ok(outputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The shader's arithmetic in Rust, to check what it is asked to do.

    /// `oct24` of the shader, then its normalization.
    fn oct24(gba: [u8; 3]) -> [f32; 3] {
        let p = u32::from(gba[0]) | (u32::from(gba[1]) << 8) | (u32::from(gba[2]) << 16);
        let ex = (p & 0xfff) as f32 / 2047.5 - 1.0;
        let ey = ((p >> 12) & 0xfff) as f32 / 2047.5 - 1.0;
        let mut n = [ex, ey, 1.0 - ex.abs() - ey.abs()];
        let t = (-n[2]).clamp(0.0, 1.0);
        n[0] -= if n[0] >= 0.0 { t } else { -t };
        n[1] -= if n[1] >= 0.0 { t } else { -t };
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        [n[0] / len, n[1] / len, n[2] / len]
    }

    /// The octahedral code of a unit normal in 24 bits, as green, blue, alpha.
    fn oct24_of(n: [f32; 3]) -> [u8; 3] {
        let sum = n[0].abs() + n[1].abs() + n[2].abs();
        let (mut x, mut y) = (n[0] / sum, n[1] / sum);
        if n[2] < 0.0 {
            let (ox, oy) = (x, y);
            x = (1.0 - oy.abs()) * if ox >= 0.0 { 1.0 } else { -1.0 };
            y = (1.0 - ox.abs()) * if oy >= 0.0 { 1.0 } else { -1.0 };
        }
        let q = |v: f32| (((v + 1.0) * 2047.5).round() as u32).min(4095);
        let p = q(x) | (q(y) << 12);
        [(p & 0xff) as u8, ((p >> 8) & 0xff) as u8, ((p >> 16) & 0xff) as u8]
    }

    /// `EnvBRDFApprox2` of the shader, for one channel `f0` (green: the bias' gate).
    fn env_brdf(f0: f32, alpha: f32, nov: f32) -> f32 {
        let nov = nov.abs().clamp(0.0, 1.0);
        let x = [1.0, nov, nov * nov, nov * nov * nov];
        let y = [1.0, alpha, alpha * alpha, alpha * alpha * alpha];
        let m1 = [[0.99044, -1.28514], [1.29678, -0.755907]];
        let m2 = [[1.0, 2.92338, 59.4188], [20.3225, -27.0302, 222.592], [121.563, 626.13, 316.627]];
        let m3 = [[0.0365463, 3.32707], [9.0632, -9.04756]];
        let m4 = [[1.0, 3.59685, -1.36772], [9.04401, -16.3174, 9.22949], [5.56589, 19.7886, -20.2123]];
        let mul2 = |m: [[f32; 2]; 2], v: [f32; 2]| [m[0][0] * v[0] + m[0][1] * v[1], m[1][0] * v[0] + m[1][1] * v[1]];
        let mul3 = |m: [[f32; 3]; 3], v: [f32; 3]| -> [f32; 3] { std::array::from_fn(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2]) };
        let dot2 = |a: [f32; 2], b: [f32; 2]| a[0] * b[0] + a[1] * b[1];
        let dot3 = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let mut bias = dot2(mul2(m1, [x[0], x[1]]), [y[0], y[1]]) / dot3(mul3(m2, [x[0], x[1], x[3]]), [y[0], y[1], y[3]]);
        let scale = dot2(mul2(m3, [x[0], x[1]]), [y[0], y[1]]) / dot3(mul3(m4, [x[0], x[2], x[3]]), [y[0], y[1], y[3]]);
        bias *= (f0 * 50.0).clamp(0.0, 1.0);
        f0 * scale.max(0.0) + bias.max(0.0)
    }

    /// The shader's reactive value for a luminance.
    fn reactive(luma: f32) -> f32 {
        ((luma - REACTIVE_FROM) / REACTIVE_OVER).clamp(0.0, 1.0) * REACTIVE_MOST
    }

    fn compiles(kinds: Kinds) {
        let source = kinds.source();
        let code = crate::host::compile(&source, windows::core::s!("main"), windows::core::s!("cs_5_1"))
            .unwrap_or_else(|e| panic!("the conversion shader must compile under FXC cs_5_1 for {kinds:?}: {e}"));
        assert!(!code.is_empty());
    }

    #[test]
    fn convert_hlsl_compiles_for_default_kinds() {
        let map = Map::parse(super::super::BUILT_IN).unwrap();
        compiles(Kinds::of(&map));
    }

    #[test]
    fn convert_hlsl_compiles_for_every_coding() {
        for oct24 in [false, true] {
            for (rough_channel, gloss) in [(0, false), (0, true), (3, false)] {
                for specular in 0..3 {
                    compiles(Kinds { oct24, rough_channel, gloss, specular, hit: Source::Surface });
                }
            }
        }
    }

    #[test]
    fn kinds_follow_the_map() {
        let built_in = Kinds::of(&Map::parse(super::super::BUILT_IN).unwrap());
        assert_eq!(built_in, Kinds { oct24: true, rough_channel: 0, gloss: true, specular: 2, hit: Source::Surface });
        let defines = built_in.defines();
        for line in ["#define OCT24 1\n", "#define ROUGH_CHANNEL 0\n", "#define GLOSS 1\n", "#define SPECULAR 2\n", "#define UNWRITTEN 0.5\n"] {
            assert!(defines.contains(line), "{line:?} in {defines:?}");
        }
        assert!(defines.contains("#define REACTIVE_FROM 4.0\n") && defines.contains("#define REACTIVE_MOST 0.85\n"));
        let packed = Kinds::of(&Map::parse("pass:10/28/28,albedo:1,specular:2f0,normals:0,roughness:0a").unwrap());
        assert_eq!(packed, Kinds { oct24: false, rough_channel: 3, gloss: false, specular: 1, hit: Source::Surface });
        let apart = Kinds::of(&Map::parse("pass:10/28/61,albedo:1,specular:1,normals:0,roughness:2").unwrap());
        assert_eq!(apart, Kinds { oct24: false, rough_channel: 0, gloss: false, specular: 0, hit: Source::Surface });
    }

    /// The body of the first block in [`SOURCE`] opened by `header`, braces matched.
    fn block_after(header: &str) -> &'static str {
        let start = SOURCE.find(header).unwrap_or_else(|| panic!("no `{header}` in the shader")) + header.len();
        let mut depth = 1;
        for (i, c) in SOURCE[start..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' if depth == 1 => return &SOURCE[start..start + i],
                '}' => depth -= 1,
                _ => {}
            }
        }
        panic!("`{header}` block never closes")
    }

    #[test]
    fn optional_guides_are_written_only_when_their_input_is_there() {
        // A frame without the input binds a null view for the optional target:
        // the shader writes it only under its flag.
        for (flag, write) in [("if ((flags & 1u) != 0u) {", "hit_out[id.xy] ="), ("if ((flags & 2u) != 0u) {", "reactive_out[id.xy] =")] {
            assert_eq!(SOURCE.matches(write).count(), 1, "`{write}` once in the shader");
            assert!(block_after(flag).contains(write), "`{write}` sits under `{flag}`");
        }
    }

    #[test]
    fn the_shader_binds_what_the_views_are_made_for() {
        // Six inputs and five outputs in one table, sixteen constants.
        assert!(SOURCE.contains("RootConstants(num32BitConstants=16, b0)"));
        assert!(SOURCE.contains("SRV(t0, numDescriptors=6), UAV(u0, numDescriptors=5)"));
        assert_eq!(VIEWS, 6 + 5);
        assert_eq!(GUIDES.len(), 5);
        assert_eq!(GUIDES.map(Guide::format), [FORMAT, FORMAT, FORMAT, HIT_FORMAT, REACTIVE_FORMAT]);
        for (register, name) in [("u0", "albedo_out"), ("u1", "specular_out"), ("u2", "normals_out"), ("u3", "hit_out"), ("u4", "reactive_out")] {
            assert!(SOURCE.contains(&format!("{name} : register({register})")), "{name} at {register}");
        }
        assert!(SOURCE.contains("[numthreads(8, 8, 1)]"));
        assert_eq!(GROUP, 8);
    }

    #[test]
    fn the_program_is_the_same_to_the_letter_without_a_hit_source() {
        let built_in = Kinds::of(&Map::parse(super::super::BUILT_IN).unwrap());
        assert_eq!(built_in.source(), format!("{}{SOURCE}", built_in.defines()));
        assert_eq!((SOURCE.matches(ENTRY).count(), SOURCE.matches(HIT_READ).count()), (1, 1));
        for (hit, length) in [(Source::Rays, "d = d;"), (Source::Resolve, "d = abs(d);")] {
            let kinds = Kinds { hit, ..built_in };
            let source = kinds.source();
            assert!(source.contains(length) && source.contains("hit_out[id.xy] = cleaned(hit_in[min("), "{hit:?}");
            compiles(kinds);
        }
    }

    /// The real pass on Windows' software device, its hit distance read from
    /// `texels` (4x2, red of an R16G16 float texture) at 8x4.
    fn hits(hit: Source, texels: [f32; 8]) -> Vec<f32> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
        use windows::core::Interface;
        const PITCH: u32 = 256;
        // SAFETY: a device of the test's own with live resources, waited for.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory1().unwrap();
            let adapter: IDXGIAdapter1 = factory.EnumWarpAdapter().unwrap();
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).unwrap();
            let device = device.unwrap();
            let buffer = |kind, state| {
                let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: u64::from(PITCH * 4),
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                };
                let mut out: Option<ID3D12Resource> = None;
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out).unwrap();
                out.unwrap()
            };
            let allocator: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            let whole = |t: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(t),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let laid = |b: &ID3D12Resource, format, width, height| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(b),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: format,
                            Width: width,
                            Height: height,
                            Depth: 1,
                            RowPitch: PITCH,
                        },
                    },
                },
            };
            let rest = D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE;
            let turn = |t: &ID3D12Resource, from, to| list.ResourceBarrier(&[crate::host::transition(t, from, to)]);

            let up = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut data = std::ptr::null_mut();
            up.Map(0, None, Some(&mut data)).unwrap();
            for (i, v) in texels.into_iter().enumerate() {
                // (Green is the title's other value, which no distance may be.)
                let texel = data.cast::<u8>().add(i / 4 * PITCH as usize + i % 4 * 4);
                texel.cast::<[u16; 2]>().write([half(v), half(77.0)]);
            }
            up.Unmap(0, None);
            let hit_in = create_texture(&device, [4, 2], DXGI_FORMAT_R16G16_FLOAT).unwrap();
            turn(&hit_in, rest, D3D12_RESOURCE_STATE_COPY_DEST);
            list.CopyTextureRegion(&whole(&hit_in), 0, 0, 0, &laid(&up, DXGI_FORMAT_R16G16_FLOAT, 4, 2), None);
            turn(&hit_in, D3D12_RESOURCE_STATE_COPY_DEST, rest);

            // (The other inputs are of no interest here: one texture for all.)
            let other = create_texture(&device, [8, 4], DXGI_FORMAT_R8G8B8A8_UNORM).unwrap();
            let inputs: [Input<'_>; 4] = std::array::from_fn(|_| Input { texture: &other, view_format: 28 });
            let outputs = GUIDES.map(|g| create_texture(&device, [8, 4], g.format()).unwrap());
            let kinds = Kinds { hit, ..Kinds::of(&Map::parse(super::super::BUILT_IN).unwrap()) };
            let made = Made::new(&device, kinds).unwrap();
            let heap = view_heap(&device, VIEWS).unwrap();
            let table = make_views(&device, &heap, 0, &inputs, Some(&hit_in), None, &outputs.each_ref().map(Some));
            for t in &outputs {
                turn(t, rest, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            }
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            list.SetComputeRootSignature(&made.root);
            list.SetPipelineState(&made.pso);
            let words = constants([8, 4], None, true, false);
            list.SetComputeRoot32BitConstants(0, 16, words.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, table);
            list.Dispatch(1, 1, 1);
            turn(&outputs[3], D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
            let back = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            list.CopyTextureRegion(&laid(&back, HIT_FORMAT, 8, 4), 0, 0, 0, &whole(&outputs[3]), None);
            list.Close().unwrap();
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.Signal(&fence, 1).unwrap();
            // (With no event the call itself waits.)
            fence.SetEventOnCompletion(1, Default::default()).unwrap();
            device.GetDeviceRemovedReason().unwrap();
            back.Map(0, None, Some(&mut data)).unwrap();
            let at = |x: usize, y: usize| {
                unhalf(data.cast::<u8>().add(y * PITCH as usize + x * 2).cast::<u16>().read())
            };
            // Each traced texel is two by two of the guide's.
            (0..8)
                .map(|i| {
                    let (x, y) = (i % 4 * 2, i / 4 * 2);
                    let four = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
                    assert!(four.iter().all(|v| v.to_bits() == four[0].to_bits()), "{i}: {four:?}");
                    four[0]
                })
                .collect()
        }
    }

    /// A half float of `v` (which one holds exactly, or is not finite).
    fn half(v: f32) -> u16 {
        let (bits, sign) = (v.to_bits(), (v.to_bits() >> 16 & 0x8000) as u16);
        if v.is_nan() {
            0x7e00
        } else if v.is_infinite() {
            sign | 0x7c00
        } else if v == 0.0 {
            sign
        } else {
            sign | ((((bits >> 23 & 0xff) as u16) - 112) << 10) | (bits >> 13 & 0x3ff) as u16
        }
    }

    fn unhalf(h: u16) -> f32 {
        let sign = u32::from(h & 0x8000) << 16;
        f32::from_bits(match (h >> 10 & 0x1f, u32::from(h & 0x3ff) << 13) {
            (0, 0) => sign,
            (0, _) => panic!("no denormal is put in"),
            (31, m) => sign | 0x7f80_0000 | m,
            (e, m) => sign | (u32::from(e) + 112) << 23 | m,
        })
    }

    #[test]
    fn the_pass_gives_clean_distances_of_the_traced_texture() {
        let texels = [5.0, -1.0, f32::NAN, 10_000.0, -48.0, 20_000.0, f32::INFINITY, 0.0];
        // Without the cleaning what the title holds goes to NGX as it is.
        let plain = hits(Source::Surface, texels);
        assert_eq!((plain[0], plain[1], plain[4], plain[5]), (5.0, -1.0, -48.0, 20_000.0));
        assert!(plain[2].is_nan() && plain[6].is_infinite());
        // The rays': no hit is far, as the title's filter takes it.
        assert_eq!(hits(Source::Rays, texels), [5.0, FAR, FAR, FAR, FAR, FAR, FAR, 0.0]);
        // The filter's output: a flag in the sign.
        assert_eq!(hits(Source::Resolve, texels), [5.0, 1.0, FAR, FAR, 48.0, FAR, FAR, 0.0]);
    }

    #[test]
    fn oct24_extracts_x_from_low_12_bits_and_y_from_high_12_bits() {
        assert!(SOURCE.contains("float2((float)(p & 0xfff), (float)((p >> 12) & 0xfff))"));
        let xq = 3071u32; // ~+0.5 in [0, 4095]
        let yq = 1024u32; // ~-0.5 in [0, 4095]
        let p = xq | (yq << 12);
        let gba = [(p & 0xff) as u8, ((p >> 8) & 0xff) as u8, ((p >> 16) & 0xff) as u8];
        let n = oct24(gba);
        assert!(n[0] > 0.4 && n[1] < -0.4 && n[2] < 0.1);
    }

    #[test]
    fn oct24_gives_back_the_normal_it_codes() {
        let s = 0.5f32.sqrt();
        let t = (1.0f32 / 3.0).sqrt();
        for n in [
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [s, s, 0.0],
            [-s, 0.0, s],
            [0.0, s, -s],
            [t, t, t],
            [-t, t, -t],
            [t, -t, -t],
            [0.267_261_24, 0.534_522_5, 0.801_783_7],
            [0.267_261_24, -0.534_522_5, -0.801_783_7],
        ] {
            let back = oct24(oct24_of(n));
            let length = back.iter().map(|c| c * c).sum::<f32>().sqrt();
            assert!((length - 1.0).abs() < 1e-5, "{n:?}: not unit, {back:?}");
            let dot: f32 = back.iter().zip(n).map(|(a, b)| a * b).sum();
            assert!(dot > 0.9999, "{n:?} came back as {back:?} (12 bits an axis)");
        }
    }

    #[test]
    fn specular_stored_as_a_square_root_is_squared_back() {
        // SPECULAR == 2: the target holds x with F0 = 1 - (1 - x^2)^2 = x^2 (2 - x^2).
        assert!(SOURCE.contains("float3 x2 = specular * specular;") && SOURCE.contains("specular = x2 * (2.0 - x2);"));
        let f0 = |x: f32| {
            let x2 = x * x;
            x2 * (2.0 - x2)
        };
        assert_eq!(f0(0.0), 0.0);
        assert!((f0(1.0) - 1.0).abs() < 1e-6);
        // Dielectrics: F0 0.04 is stored near 0.142.
        assert!((f0(0.142) - 0.04).abs() < 0.001);
        let mut last = -1.0;
        for i in 0..=100 {
            let v = f0(i as f32 / 100.0);
            assert!(v >= last && (0.0..=1.0).contains(&v), "monotonic in 0..1");
            last = v;
        }
    }

    #[test]
    fn roughness_is_one_less_the_gloss() {
        assert!(SOURCE.contains("roughness = 1.0 - roughness;"));
        assert!(SOURCE.contains("normals_out[id.xy] = float4(n, roughness);"), "packed in the normals' alpha");
        assert!(SOURCE.contains("EnvBRDFApprox2(specular, roughness * roughness, n_dot_v)"), "alpha is the roughness squared");
    }

    #[test]
    fn specular_albedo_is_a_reflectance() {
        // The fit's constants are the shader's.
        for constant in ["0.99044f, -1.28514f, 1.29678f, -0.755907f", "0.0365463f, 3.32707f, 9.0632f, -9.04756f"] {
            assert!(SOURCE.contains(constant));
        }
        for &f0 in &[0.0, 0.02, 0.04, 0.2, 0.5, 0.9, 1.0] {
            for i in 0..=10 {
                for j in 0..=10 {
                    let (alpha, nov) = (i as f32 / 10.0, j as f32 / 10.0);
                    let v = env_brdf(f0, alpha, nov);
                    assert!(v.is_finite() && (0.0..=1.05).contains(&v), "f0 {f0} alpha {alpha} N.V {nov}: {v}");
                }
            }
        }
        // No specular colour: none reflected (the bias is gated by it).
        assert_eq!(env_brdf(0.0, 0.3, 0.5), 0.0);
        // A smooth mirror seen head-on reflects about its F0; at a grazing angle a dielectric reflects far more.
        assert!((env_brdf(0.9, 0.0, 1.0) - 0.9).abs() < 0.05);
        assert!(env_brdf(0.04, 0.0, 0.05) > 4.0 * env_brdf(0.04, 0.0, 1.0));
        // A rough surface reflects less of it than a smooth one at the fixed N.V.
        assert!(env_brdf(0.04, 1.0, NOV) < env_brdf(0.04, 0.0, NOV));
    }

    #[test]
    fn the_reactive_mask_is_for_very_bright_pixels_only() {
        assert!(SOURCE.contains("saturate((luma - REACTIVE_FROM) / REACTIVE_OVER) * REACTIVE_MOST"));
        assert!(SOURCE.contains("all(isfinite(c)) ? max(c, 0.0) : float3(0.0, 0.0, 0.0)"), "a NaN pixel marks nothing");
        assert_eq!(reactive(0.0), 0.0);
        assert_eq!(reactive(1.0), 0.0, "paper white is not reactive");
        assert_eq!(reactive(REACTIVE_FROM), 0.0);
        assert!((reactive(10.0) - 0.425).abs() < 1e-6);
        assert_eq!(reactive(16.0), REACTIVE_MOST);
        assert_eq!(reactive(1000.0), REACTIVE_MOST, "never fully reactive");
    }

    #[test]
    fn a_typeless_texture_is_viewed_as_the_pass_names_it() {
        assert_eq!(viewed_as(27, 29), DXGI_FORMAT_R8G8B8A8_UNORM_SRGB);
        assert_eq!(viewed_as(27, 28), DXGI_FORMAT_R8G8B8A8_UNORM);
        assert_eq!(viewed_as(28, 29), DXGI_FORMAT_R8G8B8A8_UNORM, "a typed texture keeps its own format");
        assert_eq!(viewed_as(10, 0), DXGI_FORMAT_R16G16B16A16_FLOAT);
    }

    #[test]
    fn constants_without_a_camera_use_the_fixed_angle() {
        let words = constants([2560, 1440], None, false, false);
        assert_eq!(words[..4], [2560, 1440, NOV.to_bits(), 0]);
        assert_eq!(words[4..], [0; 12]);
        assert_eq!(constants([1, 1], None, true, false)[15], 1);
        assert_eq!(constants([1, 1], None, false, true)[15], 2);
        assert_eq!(constants([1, 1], None, true, true)[15], 3);
    }

    #[test]
    fn constants_carry_the_cameras_axes_and_scales() {
        let view = super::super::View {
            world_to_view: [[0.0; 4]; 4],
            view_to_world: [[1.0, 2.0, 3.0, 0.0], [4.0, 5.0, 6.0, 0.0], [7.0, 8.0, 9.0, 0.0], [0.0, 0.0, 0.0, 1.0]],
            position: [0.0; 3],
            scale: [1.5, 2.5],
        };
        let words = constants([1920, 1080], Some(view), true, true);
        let f = |i: usize| f32::from_bits(words[i]);
        assert_eq!(words[3], 1, "a camera");
        assert_eq!([f(4), f(5), f(6)], [1.0, 2.0, 3.0], "right");
        assert_eq!(f(7), 1.5, "scale_x after right");
        assert_eq!([f(8), f(9), f(10)], [4.0, 5.0, 6.0], "up");
        assert_eq!(f(11), 2.5, "scale_y after up");
        assert_eq!([f(12), f(13), f(14)], [7.0, 8.0, 9.0], "back");
        assert_eq!(words[15], 3);
        // A camera whose projection was not read is no camera to the pass.
        let unscaled = super::super::View { scale: [0.0, 2.5], ..view };
        let words = constants([1920, 1080], Some(unscaled), false, false);
        assert_eq!(words[3], 0);
        assert_eq!(words[4..15], [0; 11]);
    }

    /// A ring slot from `ring`, its heap a count of the heaps `made` so far
    /// with the slots it was made for.
    fn slot(ring: &mut Option<Ring<(u32, usize)>>, made: &mut u32) -> Option<((u32, usize), usize, Arc<()>)> {
        ring_slot(ring, |slots| {
            *made += 1;
            Ok::<_, ()>((*made, slots))
        })
        .unwrap()
    }

    #[test]
    fn ring_holds_eleven_views_a_slot() {
        assert_eq!(VIEWS, 11);
        assert_eq!(ring_descriptors(RING_SLOTS), 11 * RING_SLOTS as u32);
        assert_eq!(ring_descriptors(2 * RING_SLOTS), 22 * RING_SLOTS as u32);
    }

    #[test]
    fn a_slot_starts_a_whole_slot_of_views_after_the_one_before() {
        let step = 32;
        assert_eq!(slot_offset(0, step), 0);
        assert_eq!(slot_offset(1, step), 11 * 32);
        assert_eq!(slot_offset(RING_SLOTS - 1, step), (RING_SLOTS - 1) * 11 * 32);
    }

    #[test]
    fn one_heap_serves_every_frame_once_each_list_has_run() {
        let (mut ring, mut made) = (None, 0);
        let mut slots = Vec::new();
        for _ in 0..40 {
            let (heap, at, token) = slot(&mut ring, &mut made).expect("a slot");
            assert_eq!(heap, (1, RING_SLOTS), "the ring's one heap, never another");
            slots.push(at);
            // The list ran and was reset: its hold on the slot goes.
            drop(token);
        }
        assert_eq!(made, 1);
        let walk: Vec<usize> = (0..40).map(|i| i % RING_SLOTS).collect();
        assert_eq!(slots, walk, "slots taken in turn, wrapping past the last");
    }

    #[test]
    fn a_slot_a_list_still_holds_is_never_handed_out() {
        let (mut ring, mut made) = (None, 0);
        let mut flying: Vec<(usize, Arc<()>)> = Vec::new();
        for _ in 0..RING_SLOTS * 4 {
            let (_, at, token) = slot(&mut ring, &mut made).expect("a slot");
            assert!(flying.iter().all(|(s, _)| *s != at), "slot {at} handed out while a list holds it");
            flying.push((at, token));
            // Three lists in flight: the oldest finishes as the next records.
            if flying.len() > 3 {
                flying.remove(0);
            }
        }
        assert_eq!(made, 1);
    }

    #[test]
    fn every_slot_held_grows_the_ring_into_a_new_heap() {
        let (mut ring, mut made) = (None, 0);
        let held: Vec<_> = (0..RING_SLOTS).map(|_| slot(&mut ring, &mut made).expect("a slot")).collect();
        assert!(held.iter().all(|(heap, _, _)| *heap == (1, RING_SLOTS)));
        let (heap, at, _token) = slot(&mut ring, &mut made).expect("a slot of a grown ring");
        assert_eq!(heap, (2, 2 * RING_SLOTS));
        assert_eq!(at, 0);
        // The old heap's slots stay held by their lists, untouched.
        assert!(held.iter().all(|(_, _, token)| Arc::strong_count(token) == 1));
    }

    #[test]
    fn the_ring_stops_growing_at_its_most() {
        let (mut ring, mut made) = (None, 0);
        let mut held = Vec::new();
        while let Some(taken) = slot(&mut ring, &mut made) {
            held.push(taken);
            assert!(held.len() <= 2 * RING_MOST, "the ring grows without end");
        }
        let largest = held.iter().map(|((_, slots), _, _)| *slots).max();
        assert_eq!(largest, Some(RING_MOST));
    }

    fn fill_counted(
        held: &mut Option<Targets<(Guide, u32)>>,
        size: [u32; 2],
        want: [bool; 2],
        made: &mut Vec<Guide>,
    ) -> Outputs<(Guide, u32)> {
        fill(held, size, want, |g| {
            made.push(g);
            Ok::<_, ()>((g, made.len() as u32))
        })
        .unwrap()
    }

    #[test]
    fn no_hit_distance_or_colour_makes_only_the_three_guides() {
        let (mut held, mut made) = (None, Vec::new());
        let out = fill_counted(&mut held, [1920, 1080], [false, false], &mut made);
        assert_eq!(made, [Guide::Albedo, Guide::Specular, Guide::Normals]);
        assert!(out.hit.is_none() && out.reactive.is_none());
    }

    #[test]
    fn an_optional_target_is_made_when_first_asked_and_kept_while_unasked() {
        let (mut held, mut made) = (None, Vec::new());
        fill_counted(&mut held, [1920, 1080], [false, false], &mut made);
        let asked = fill_counted(&mut held, [1920, 1080], [true, true], &mut made);
        assert_eq!(made[3..], [Guide::Hit, Guide::Reactive]);
        let unasked = fill_counted(&mut held, [1920, 1080], [false, false], &mut made);
        assert!(unasked.hit.is_none() && unasked.reactive.is_none(), "not bound when its input is absent");
        let again = fill_counted(&mut held, [1920, 1080], [true, false], &mut made);
        assert_eq!(made.len(), 5, "nothing made again for a hit distance that comes back");
        assert_eq!(again.hit, asked.hit);
        assert!(again.reactive.is_none());
    }

    #[test]
    fn a_new_render_size_makes_the_targets_again() {
        let (mut held, mut made) = (None, Vec::new());
        let first = fill_counted(&mut held, [1920, 1080], [true, false], &mut made);
        let second = fill_counted(&mut held, [2560, 1440], [false, false], &mut made);
        assert_eq!(made[4..], [Guide::Albedo, Guide::Specular, Guide::Normals]);
        assert_ne!(first.albedo, second.albedo);
        let third = fill_counted(&mut held, [2560, 1440], [true, false], &mut made);
        assert_eq!(made.last(), Some(&Guide::Hit), "the hit target of the old size went with it");
        assert_ne!(third.hit, first.hit);
    }

    #[test]
    fn a_target_that_cannot_be_made_leaves_none_held() {
        // The old size's targets went first; a failure keeps nothing half made.
        let mut held: Option<Targets<u32>> = None;
        let mut n = 0;
        let made = fill(&mut held, [1920, 1080], [false, false], |_| {
            n += 1;
            if n == 2 { Err("out of memory") } else { Ok(n) }
        });
        assert_eq!(made.err(), Some("out of memory"));
        assert!(held.is_none());
    }
}
