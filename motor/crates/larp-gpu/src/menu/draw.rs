//! The menu's triangles recorded over the frame (D3D12).
//!
//! Nothing exists until the menu is first opened. Then a thread of ours
//! reads the look (files and pictures), and the menu is drawn from the first
//! present that finds it read.
//!
//! A present has two parts. First, on the CPU and inside a catch: a screen
//! that changed is laid out, and its triangles and the changes to the
//! textures go into upload memory of their own. Nothing is recorded yet, so
//! an error or a panic there leaves the list untouched, and the menu goes on
//! as a plain panel (`super::plain`). Then the recording, which cannot fail:
//! the back buffer comes and goes back in the copy-destination state.
//!
//! What the card may still read (buffers, and textures let go) is given to
//! the caller, who keeps it until the list has run.

use std::collections::HashMap;
use std::sync::Mutex;

use egui::TextureId;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use super::look::{Art, Frame, Look, Picture};
use super::slide::{Card, Clock, Moved};
use crate::host::{Host, transition};
use crate::hostmem::Pool;

/// `mode`: 0 the colours as they are (display values, with the alpha
/// multiplied in); 1 linear, for a half-float back buffer; 2 the PQ curve
/// of BT.2020 with white at `white` nits (HDR10); 3 the picture's own values
/// as they are, opaque whatever its alpha, covering as much as the vertices'
/// alpha says (the game's own pictures held, `crate::splash::guardado`).
/// `shift`: how far all is moved, in points; `sheen`: the light over a notice,
/// its middle in pixels and one over half its width, 0 for none
/// ([`super::slide`]; `LEAN` and `SHEEN` are its numbers). FAVELA (20/12):
/// `mode`'s second byte is how much of what is drawn is hidden, of 255 (0:
/// all shown, as every caller but the notice's gives): a notice fading in its
/// place ([`faded`]).
const SOURCE: &str = r#"
#define RS "RootFlags(ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT), RootConstants(num32BitConstants=8, b0), DescriptorTable(SRV(t0), visibility=SHADER_VISIBILITY_PIXEL), StaticSampler(s0, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_CLAMP, addressV=TEXTURE_ADDRESS_CLAMP, visibility=SHADER_VISIBILITY_PIXEL)"
cbuffer Frame : register(b0) { float2 per_point; uint mode; float white; float2 shift; float2 sheen; };
Texture2D<float4> picture : register(t0);
SamplerState smooth : register(s0);
static const float LEAN = 0.35;
static const float3 SHEEN = float3(0.20, 0.186, 0.16);
struct V { float4 at : SV_Position; float2 uv : TEXCOORD0; float4 colour : COLOR0; };
[RootSignature(RS)]
V vs(float2 pos : POSITION, float2 uv : TEXCOORD0, float4 colour : COLOR0) {
    V v;
    pos += shift;
    v.at = float4(pos.x * per_point.x * 2.0 - 1.0, 1.0 - pos.y * per_point.y * 2.0, 0.0, 1.0);
    v.uv = uv;
    v.colour = colour;
    return v;
}
float4 shade(V v, uint kind) {
    if (kind == 3) return float4(picture.Sample(smooth, v.uv).rgb * v.colour.a, v.colour.a);
    float4 c = v.colour * picture.Sample(smooth, v.uv);
    if (sheen.y > 0.0) {
        float off = (v.at.x + LEAN * v.at.y - sheen.x) * sheen.y;
        c.rgb += c.a * exp(-off * off) * SHEEN;
    }
    if (kind == 0) return c;
    float3 plain = c.a > 0.0 ? saturate(c.rgb / c.a) : float3(0.0, 0.0, 0.0);
    float3 light = lerp(plain / 12.92, pow(max((plain + 0.055) / 1.055, 0.0), 2.4), step(0.04045, plain));
    if (kind == 2) {
        // BT.709 to BT.2020 primaries (ITU-R BT.2087), then PQ.
        float3x3 wide = float3x3(0.6274, 0.3293, 0.0433, 0.0691, 0.9195, 0.0114, 0.0164, 0.0880, 0.8956);
        float3 y = pow(max(mul(wide, light) * white / 10000.0, 0.0), 0.1593017578125);
        light = pow((0.8359375 + 18.8515625 * y) / (1.0 + 18.6875 * y), 78.84375);
    }
    return float4(light * c.a, c.a);
}
float4 ps(V v) : SV_Target {
    // (The alpha multiplied in: all four times what is shown.)
    return shade(v, mode & 0xFF) * (1.0 - float((mode >> 8) & 0xFF) / 255.0);
}
"#;

/// Textures' places in the heap: the letters', the pictures', and room for
/// the letters' to be made anew as it grows. Places are never taken back (an
/// earlier list on the card may still read a view let go), so there is room
/// for many: each size of the menu chosen may make the letters anew. The
/// kit's pictures are 18 textures since the F10 art (item A: the panel's
/// frame and glass, the logo, two atlases, the marks, the keys). A view is
/// 32 bytes or so of the card's memory.
const PLACES: u32 = 256;
/// A vertex of egui's: two floats, two floats, four bytes.
pub(crate) const VERTEX: usize = 20;

type Failed = String;

fn failed(e: windows::core::Error) -> Failed {
    e.to_string()
}

pub(crate) struct Pipeline {
    format: DXGI_FORMAT,
    /// Made for the UI layer's pass (`crate::uilayer`): it writes the alpha too.
    layer: bool,
    pub(crate) root: ID3D12RootSignature,
    pub(crate) state: ID3D12PipelineState,
}

impl Pipeline {
    pub(crate) fn new(device: &ID3D12Device, format: DXGI_FORMAT, layer: bool) -> windows::core::Result<Pipeline> {
        let _noted = crate::stall::own_pipeline();
        let vs = crate::host::compile(SOURCE, s!("vs"), s!("vs_5_1"))?;
        let ps = crate::host::compile(SOURCE, s!("ps"), s!("ps_5_1"))?;
        let element = |name, format, at| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: name,
            SemanticIndex: 0,
            Format: format,
            InputSlot: 0,
            AlignedByteOffset: at,
            InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
            InstanceDataStepRate: 0,
        };
        let layout = [
            element(s!("POSITION"), DXGI_FORMAT_R32G32_FLOAT, 0),
            element(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 8),
            element(s!("COLOR"), DXGI_FORMAT_R8G8B8A8_UNORM, 16),
        ];
        let code = |b: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: b.as_ptr().cast(), BytecodeLength: b.len() };
        // SAFETY: the shaders and the layout live through the calls; the
        // root signature is lent to the description, which releases nothing.
        unsafe {
            let root: ID3D12RootSignature = device.CreateRootSignature(0, &vs)?;
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                VS: code(&vs),
                PS: code(&ps),
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    ..Default::default()
                },
                InputLayout: D3D12_INPUT_LAYOUT_DESC { pInputElementDescs: layout.as_ptr(), NumElements: layout.len() as u32 },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            desc.RTVFormats[0] = format;
            desc.BlendState.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                // The colours come with their alpha multiplied in.
                SrcBlend: D3D12_BLEND_ONE,
                DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D12_BLEND_OP_ADD,
                SrcBlendAlpha: D3D12_BLEND_ONE,
                // The UI layer keeps what it covers: the alpha over the alpha.
                DestBlendAlpha: if layer { D3D12_BLEND_INV_SRC_ALPHA } else { D3D12_BLEND_ZERO },
                BlendOpAlpha: D3D12_BLEND_OP_ADD,
                LogicOp: D3D12_LOGIC_OP_NOOP,
                // Red, green and blue: the alpha stays the picture's (the
                // layer's own alpha is written, `crate::uilayer`).
                RenderTargetWriteMask: if layer { 15 } else { 7 },
                ..Default::default()
            };
            let state = device.CreateGraphicsPipelineState(&desc)?;
            Ok(Pipeline { format, layer, root, state })
        }
    }
}

/// The pipeline for `format` is made if it is not yet: for the UI layer's
/// pass (`crate::uilayer::in_pass`) or for the back buffer's.
fn have(pipelines: &mut Vec<Pipeline>, device: &ID3D12Device, format: DXGI_FORMAT) -> Result<(), Failed> {
    let layer = crate::uilayer::in_pass();
    if !pipelines.iter().any(|p| p.format == format && p.layer == layer) {
        pipelines.push(Pipeline::new(device, format, layer).map_err(failed)?);
    }
    Ok(())
}

/// The pipeline for the pass being recorded and `format`.
fn find(pipelines: &[Pipeline], format: DXGI_FORMAT) -> Option<&Pipeline> {
    let layer = crate::uilayer::in_pass();
    pipelines.iter().find(|p| p.format == format && p.layer == layer)
}

struct Texture {
    resource: ID3D12Resource,
    size: (u32, u32),
    place: u32,
}

/// Pixels to copy into a texture: from upload memory, in rows of `pitch`.
struct Copy {
    to: ID3D12Resource,
    from: ID3D12Resource,
    at: (u32, u32),
    size: (u32, u32),
    pitch: u32,
}

struct Draw {
    first: u32,
    count: u32,
    base: i32,
    place: u32,
    clip: RECT,
}

/// A screen's triangles on the card, for one output. Never written again: a
/// changed screen has buffers of its own.
struct Geometry {
    of: (u64, u32, u32),
    vertices: (ID3D12Resource, u32),
    indices: (ID3D12Resource, u32),
    draws: Vec<Draw>,
    per_point: [f32; 2],
    notice: Option<Sliding>,
}

/// A notice on the card: its triangles where it was laid out, drawn moved.
struct Sliding {
    draws: Vec<Draw>,
    card: Card,
    clock: Clock,
    /// Its place at rest, once it has one.
    rest: Option<egui::Pos2>,
    /// How this present draws it; none: it is gone.
    now: Option<Moved>,
}

/// A clip in points as pixels of the picture; none if nothing of it is on it.
pub(super) fn clip(rect: egui::Rect, scale: f32, (width, height): (u32, u32)) -> Option<RECT> {
    let side = |v: f32, most: u32| if v.is_nan() { 0 } else { (v * scale).round().clamp(0.0, most as f32) as i32 };
    let cut = RECT {
        left: side(rect.min.x, width),
        top: side(rect.min.y, height),
        right: side(rect.max.x, width),
        bottom: side(rect.max.y, height),
    };
    (cut.right > cut.left && cut.bottom > cut.top).then_some(cut)
}

/// The shader's constants: `per_point` for the output, the back buffer's
/// `colours`, and how far all is moved (in points) and lit.
fn constants(per_point: [f32; 2], (mode, white): (u32, f32), shift: [f32; 2], sheen: [f32; 2]) -> [u32; 8] {
    let [x, y, dx, dy, at, wide] = [per_point[0], per_point[1], shift[0], shift[1], sheen[0], sheen[1]].map(f32::to_bits);
    [x, y, mode, white.to_bits(), dx, dy, at, wide]
}

/// `colours` ([`colours`]) with `fade` of what is drawn shown (1 all, 0
/// none), in `mode`'s second byte.
fn faded((mode, white): (u32, f32), fade: f32) -> (u32, f32) {
    let hidden = ((1.0 - fade.clamp(0.0, 1.0)) * 255.0).round() as u32;
    ((mode & 0xFF) | (hidden << 8), white)
}

/// The shader's `mode` and `white` for a back buffer of `format`.
fn colours(format: DXGI_FORMAT) -> (u32, f32) {
    // The UI layer's pass is drawn in the colours of the back buffer it goes
    // over, into a texture of its own.
    let format = crate::uilayer::pass_back_format().unwrap_or(format);
    match format {
        DXGI_FORMAT_R16G16B16A16_FLOAT => (1, 0.0),
        DXGI_FORMAT_R10G10B10A2_UNORM if crate::hdr::hdr_active() => (2, crate::hdr::paper_white()),
        _ => (0, 0.0),
    }
}

struct Renderer {
    look: Look,
    pipelines: Vec<Pipeline>,
    heap: ID3D12DescriptorHeap,
    step: u32,
    next_place: u32,
    textures: HashMap<TextureId, Texture>,
    /// The kit's pictures not yet on the card.
    to_send: Vec<(usize, Picture)>,
    geometry: Option<Geometry>,
    began: std::time::Instant,
}

impl Renderer {
    fn new(host: &Host, mut art: Art) -> Result<Renderer, Failed> {
        let look = Look::new(&art).ok_or_else(|| "no type to write with (neither the kit's nor the system's)".to_owned())?;
        // SAFETY: plain creation and a query.
        let (heap, step) = unsafe {
            let heap: ID3D12DescriptorHeap = host
                .device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: PLACES,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(failed)?;
            (heap, host.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV))
        };
        let to_send = art.pictures.iter_mut().enumerate().filter_map(|(at, p)| Some((at, p.take()?))).collect();
        Ok(Renderer {
            look,
            pipelines: Vec::new(),
            heap,
            step,
            next_place: 0,
            textures: HashMap::new(),
            to_send,
            geometry: None,
            began: std::time::Instant::now(),
        })
    }

    /// A texture of `size`, with its view in a place of the heap.
    fn texture(&mut self, host: &Host, size: (u32, u32)) -> Result<Texture, Failed> {
        if self.next_place >= PLACES {
            return Err("no place left in the menu's heap of views".to_owned());
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size.0),
            Height: size.1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation; the out pointer is ours.
        unsafe {
            host.device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                None,
                &mut made,
            )
        }
        .map_err(failed)?;
        let resource = made.ok_or_else(|| "no texture".to_owned())?;
        let place = self.next_place;
        self.next_place += 1;
        let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() },
            },
        };
        // SAFETY: a place of our heap and a live texture.
        unsafe {
            let mut at = self.heap.GetCPUDescriptorHandleForHeapStart();
            at.ptr += (place * self.step) as usize;
            host.device.CreateShaderResourceView(&resource, Some(&view), at);
        }
        Ok(Texture { resource, size, place })
    }

    /// The CPU part: a screen that changed becomes triangles on the card.
    /// Returns the copies to record first, and what earlier lists may read
    /// that is let go.
    fn prepare(&mut self, host: &Host, format: DXGI_FORMAT, size: (u32, u32)) -> Result<(Vec<Copy>, Vec<ID3D12Resource>), Failed> {
        have(&mut self.pipelines, &host.device, format)?;
        let (mut copies, mut let_go) = (Vec::new(), Vec::new());
        let drawn = self.geometry.as_ref().map(|g| g.of);
        // (A screen in a transition, 90 ms, is laid out again at each present.)
        let busy = self.look.busy();
        // (B37: with the notice over the small window, if there is one; its
        // changes move the small window's number on.)
        let (number, screen, over) = {
            let slot = super::SCREEN.lock().unwrap_or_else(|e| e.into_inner());
            match slot.as_ref() {
                Some((number, screen)) if busy || drawn != Some((*number, size.0, size.1)) => {
                    (*number, screen.clone(), super::over(&slot))
                }
                _ => return Ok((copies, let_go)),
            }
        };
        for (at, picture) in std::mem::take(&mut self.to_send) {
            let texture = self.texture(host, picture.size)?;
            copies.push(copy(host, &texture.resource, (0, 0), picture.size, &picture.rgba)?);
            self.textures.insert(TextureId::User(at as u64), texture);
        }
        let Frame { primitives, set, free, scale, laid, notice } =
            self.look.frame_over(&screen, over.as_ref(), size, self.began.elapsed().as_secs_f64());
        super::remember(laid, size, number);
        for (id, delta) in set.iter().flat_map(|(id, deltas)| deltas.iter().map(move |d| (id, d))) {
            let egui::ImageData::Color(image) = &delta.image;
            let part = (image.size[0] as u32, image.size[1] as u32);
            // (Room made once: a comparison picture is half a million pixels.)
            let mut rgba: Vec<u8> = Vec::with_capacity(image.pixels.len() * 4);
            for c in &image.pixels {
                rgba.extend_from_slice(&c.to_array());
            }
            // Whole: a texture of that size, in place of one of another.
            if delta.pos.is_none() && self.textures.get(id).is_none_or(|t| t.size != part) {
                let texture = self.texture(host, part)?;
                let_go.extend(self.textures.insert(*id, texture).map(|old| old.resource));
            }
            let at = delta.pos.map_or((0, 0), |[x, y]| (x as u32, y as u32));
            let texture = self.textures.get(id).ok_or_else(|| "a change to a texture that was never made".to_owned())?;
            if at.0 + part.0 > texture.size.0 || at.1 + part.1 > texture.size.1 {
                return Err("a change past a texture's end".to_owned());
            }
            copies.push(copy(host, &texture.resource, at, part, &rgba)?);
        }
        let_go.extend(free.iter().filter_map(|id| self.textures.remove(id)).map(|old| old.resource));

        let (mut vertices, mut indices): (Vec<u8>, Vec<u8>) = (Vec::new(), Vec::new());
        // (`moved`: drawn anywhere on the output, so not cut where it lies.)
        let mut lay = |primitives: &[egui::ClippedPrimitive], moved: bool| {
            let mut draws = Vec::new();
            for primitive in primitives {
                let egui::epaint::Primitive::Mesh(mesh) = &primitive.primitive else { continue };
                let whole = RECT { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 };
                let Some(clip) = (if moved { Some(whole) } else { clip(primitive.clip_rect, scale, size) }) else { continue };
                let Some(texture) = self.textures.get(&mesh.texture_id) else { continue };
                if mesh.indices.is_empty() {
                    continue;
                }
                draws.push(Draw {
                    first: (indices.len() / 4) as u32,
                    count: mesh.indices.len() as u32,
                    base: (vertices.len() / VERTEX) as i32,
                    place: texture.place,
                    clip,
                });
                for v in &mesh.vertices {
                    for f in [v.pos.x, v.pos.y, v.uv.x, v.uv.y] {
                        vertices.extend_from_slice(&f.to_le_bytes());
                    }
                    vertices.extend_from_slice(&v.color.to_array());
                }
                indices.extend(mesh.indices.iter().flat_map(|i| i.to_le_bytes()));
            }
            draws
        };
        let draws = lay(&primitives, false);
        // (Laid out again while it is shown, as the small window changes: it
        // keeps its place if it still may.)
        let before = self.geometry.as_ref().and_then(|g| g.notice.as_ref());
        let notice = notice.map(|n| Sliding {
            draws: lay(&n.primitives, true),
            rest: before.filter(|b| b.clock == n.clock && b.card.rect == n.card.rect).and_then(|b| b.rest),
            card: n.card,
            clock: n.clock,
            now: None,
        });
        let vertices = upload(host, &vertices)?;
        let indices = upload(host, &indices)?;
        let per_point = [scale / size.0 as f32, scale / size.1 as f32];
        self.geometry = Some(Geometry { of: (number, size.0, size.1), vertices, indices, draws, per_point, notice });
        Ok((copies, let_go))
    }

    /// Where the notice is in the picture being presented, `now`: the title's
    /// own or a generated one, each at its own moment.
    fn slide(&mut self, size: (u32, u32), now: std::time::Instant) {
        let Some(n) = self.geometry.as_mut().and_then(|g| g.notice.as_mut()) else { return };
        n.now = n.clock.pose(now).map(|pose| {
            let rest = n.card.rest(crate::overlay::corner_rect(size), n.rest);
            n.rest = Some(rest);
            n.card.at(rest, pose)
        });
    }

    /// The recording. `back` is a copy destination, and is left one.
    fn record(&self, host: &Host, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, format: DXGI_FORMAT, size: (u32, u32), copies: &[Copy]) {
        const SHOWN: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
        // SAFETY: an open list; live textures and upload buffers of the
        // sizes the copies name; a live back buffer in the state said; our
        // pipeline for its format, our heap and our buffers.
        unsafe {
            for c in copies {
                list.ResourceBarrier(&[transition(&c.to, SHOWN, D3D12_RESOURCE_STATE_COPY_DEST)]);
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&c.from),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                            Offset: 0,
                            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                                Width: c.size.0,
                                Height: c.size.1,
                                Depth: 1,
                                RowPitch: c.pitch,
                            },
                        },
                    },
                };
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&c.to),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                list.CopyTextureRegion(&to, c.at.0, c.at.1, 0, &from, None);
                list.ResourceBarrier(&[transition(&c.to, D3D12_RESOURCE_STATE_COPY_DEST, SHOWN)]);
            }
            let (Some(g), Some(pipeline)) = (&self.geometry, find(&self.pipelines, format)) else { return };
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
            let target = host.rtv(0, Some(back), None);
            list.OMSetRenderTargets(1, Some(&target), false, None);
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetGraphicsRootSignature(&pipeline.root);
            list.SetPipelineState(&pipeline.state);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.IASetVertexBuffers(
                0,
                Some(&[D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: g.vertices.0.GetGPUVirtualAddress(),
                    SizeInBytes: g.vertices.1,
                    StrideInBytes: VERTEX as u32,
                }]),
            );
            list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: g.indices.0.GetGPUVirtualAddress(),
                SizeInBytes: g.indices.1,
                Format: DXGI_FORMAT_R32_UINT,
            }));
            list.RSSetViewports(&[D3D12_VIEWPORT { Width: size.0 as f32, Height: size.1 as f32, MaxDepth: 1.0, ..Default::default() }]);
            let start = self.heap.GetGPUDescriptorHandleForHeapStart();
            let colours = colours(format);
            let part = |draws: &[Draw], moved: Moved| {
                // (Points, as the triangles are.)
                let shift = [moved.by.x / size.0 as f32 / g.per_point[0], moved.by.y / size.1 as f32 / g.per_point[1]];
                let constants = constants(g.per_point, faded(colours, moved.fade), shift, moved.sheen);
                list.SetGraphicsRoot32BitConstants(0, 8, constants.as_ptr().cast(), 0);
                for draw in draws {
                    list.RSSetScissorRects(&[draw.clip]);
                    let table = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: start.ptr + u64::from(draw.place * self.step) };
                    list.SetGraphicsRootDescriptorTable(1, table);
                    list.DrawIndexedInstanced(draw.count, 1, draw.first, draw.base, 0);
                }
            };
            // The notice first: it passes under the small window, never over it.
            if let Some(n) = &g.notice
                && let Some(now) = n.now
            {
                part(&n.draws, now);
            }
            part(&g.draws, Moved::STILL);
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
        }
    }
}

/// `bytes` in an upload buffer of their own, and its size.
pub(crate) fn upload(host: &Host, bytes: &[u8]) -> Result<(ID3D12Resource, u32), Failed> {
    let size = bytes.len().max(VERTEX);
    let (buffer, to) = host.upload_buffer(Pool::Upload, size as u64).ok_or_else(|| "no upload buffer".to_owned())?;
    // SAFETY: a new, mapped buffer of at least that many bytes.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len()) };
    Ok((buffer, size as u32))
}

/// `rgba` (rows of `size.0` pixels) in upload memory, to be copied into
/// `to` at `at`.
fn copy(host: &Host, to: &ID3D12Resource, at: (u32, u32), size: (u32, u32), rgba: &[u8]) -> Result<Copy, Failed> {
    let row = size.0 as usize * 4;
    if row == 0 || size.1 == 0 || rgba.len() < row * size.1 as usize {
        return Err("a change to a texture with no pixels".to_owned());
    }
    let pitch = (size.0 * 4).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
    let (from, memory) =
        host.upload_buffer(Pool::Upload, u64::from(pitch) * u64::from(size.1)).ok_or_else(|| "no upload buffer".to_owned())?;
    for (y, line) in rgba.chunks_exact(row).take(size.1 as usize).enumerate() {
        // SAFETY: a new, mapped buffer of `pitch` bytes for each row.
        unsafe { std::ptr::copy_nonoverlapping(line.as_ptr(), memory.add(y * pitch as usize), row) };
    }
    Ok(Copy { to: to.clone(), from, at, size, pitch })
}

enum State {
    /// Never opened.
    Unread,
    /// A thread of ours reads the look.
    Reading,
    Read(Art),
    Ready(Box<Renderer>),
    /// It cannot be drawn: plain panels for the rest of the run.
    Out,
}

static STATE: Mutex<State> = Mutex::new(State::Unread);

fn out(why: &str) -> State {
    tracing::warn!("menu: it cannot be drawn ({why}); it shows as a plain panel");
    State::Out
}

/// The look's folder: `LARP_MENU_ART`, else `menu-arte` beside the program.
/// The folder of the menu's pictures and type.
pub(crate) fn art_folder() -> Option<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("LARP_MENU_ART").filter(|v| !v.is_empty()) {
        return Some(dir.into());
    }
    Some(std::env::current_exe().ok()?.parent()?.join("menu-arte"))
}

/// Records the menu over `back` (a copy destination, left one; `size` of
/// `format`). Returns what the caller keeps until the list has run; none if
/// there is no menu to draw here and the plain panel is to be shown.
pub(crate) fn record(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    size: (u32, u32),
) -> Option<Vec<ID3D12Resource>> {
    super::SCREEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?;
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(*state, State::Unread) {
        *state = State::Reading;
        let reader = std::thread::Builder::new().name("larp-menu-look".into()).spawn(|| {
            let art = std::panic::catch_unwind(|| Art::read(art_folder().as_deref()));
            *STATE.lock().unwrap_or_else(|e| e.into_inner()) = art.map_or_else(|_| out("its files"), State::Read);
        });
        if reader.is_err() {
            *state = out("no thread to read its files");
        }
    }
    if matches!(*state, State::Read(_))
        && let State::Read(art) = std::mem::replace(&mut *state, State::Out)
    {
        *state = Renderer::new(host, art).map_or_else(|why| out(&why), |r| State::Ready(Box::new(r)));
    }
    let renderer = match &mut *state {
        State::Ready(renderer) => renderer,
        // Nothing for the few frames the files take.
        State::Reading => return Some(Vec::new()),
        _ => return None,
    };
    // FAVELA: the UI layer's pass (`crate::uilayer`) draws what the pass over
    // the back buffer just laid out, the notice at the same pose: nothing is
    // laid out or slid again, and no copy is recorded twice.
    if crate::uilayer::in_pass() {
        renderer.geometry.as_ref()?;
        have(&mut renderer.pipelines, &host.device, format).ok()?;
        renderer.record(host, list, back, format, size, &[]);
        return Some(renderer.geometry.iter().flat_map(|g| [g.vertices.0.clone(), g.indices.0.clone()]).collect());
    }
    let prepared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| renderer.prepare(host, format, size)));
    match prepared {
        Ok(Ok((copies, mut keep))) => {
            renderer.slide(size, std::time::Instant::now());
            renderer.record(host, list, back, format, size, &copies);
            keep.extend(copies.into_iter().map(|c| c.from));
            keep.extend(renderer.geometry.iter().flat_map(|g| [g.vertices.0.clone(), g.indices.0.clone()]));
            Some(keep)
        }
        // What the card may still read of it stays alive.
        Ok(Err(why)) => {
            std::mem::forget(std::mem::replace(&mut *state, out(&why)));
            None
        }
        Err(_) => {
            std::mem::forget(std::mem::replace(&mut *state, out("its layout panicked")));
            None
        }
    }
}

/// FAVELA: one picture of the overlay's (RGBA, the alpha multiplied in)
/// drawn over the frame with the menu's blending, as one quad: the frame
/// counter's small view, its text alone over the game
/// (`crate::overlay::corner_bare`).
struct Sprite {
    pipelines: Vec<Pipeline>,
    heap: ID3D12DescriptorHeap,
    step: u32,
    /// The next place of the heap a new texture takes, in a ring: a texture
    /// of another size gets the next, so a list in flight never sees its
    /// view changed under it.
    next: u32,
    texture: Option<Texture>,
    /// The number of the picture in the texture.
    uploaded: u64,
    /// The quad: where (x, y, width, height), on an output of what size, with
    /// what alpha.
    quad: Option<(([i32; 2], (u32, u32), (u32, u32), u8), (ID3D12Resource, u32), (ID3D12Resource, u32))>,
}

/// Places of the sprite's ring.
const SPRITE_PLACES: u32 = 16;

/// Who draws a picture over the frame ([`record_picture`]): each has a
/// texture of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layer {
    /// The frame counter's text.
    Counter = 0,
    /// FAVELA (20/12): the preparation's progress and its tip, over the game's
    /// own loading screen (`crate::splash`).
    Progress = 1,
    Tip = 2,
}

static SPRITES: [Mutex<Option<Sprite>>; 3] = [const { Mutex::new(None) }; 3];

impl Sprite {
    fn new(host: &Host) -> Result<Sprite, Failed> {
        // SAFETY: plain creation and a query.
        let (heap, step) = unsafe {
            let heap: ID3D12DescriptorHeap = host
                .device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: SPRITE_PLACES,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(failed)?;
            (heap, host.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV))
        };
        Ok(Sprite { pipelines: Vec::new(), heap, step, next: 0, texture: None, uploaded: 0, quad: None })
    }

    /// A texture of `size` at the ring's next place.
    fn texture(&mut self, host: &Host, size: (u32, u32)) -> Result<Texture, Failed> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size.0),
            Height: size.1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation; the out pointer is ours.
        unsafe {
            host.device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                None,
                &mut made,
            )
        }
        .map_err(failed)?;
        let resource = made.ok_or_else(|| "no texture".to_owned())?;
        let place = self.next % SPRITE_PLACES;
        self.next = self.next.wrapping_add(1);
        let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() },
            },
        };
        // SAFETY: a place of our heap and a live texture.
        unsafe {
            let mut at = self.heap.GetCPUDescriptorHandleForHeapStart();
            at.ptr += (place * self.step) as usize;
            host.device.CreateShaderResourceView(&resource, Some(&view), at);
        }
        Ok(Texture { resource, size, place })
    }

    /// The CPU part: the pipeline, the texture, the pixels and the quad.
    /// Returns the copy to record first (if the picture changed), and what
    /// earlier lists may read that is let go.
    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &mut self,
        host: &Host,
        format: DXGI_FORMAT,
        output: (u32, u32),
        number: u64,
        size: (u32, u32),
        rgba: &[u8],
        (at, alpha): ([i32; 2], u8),
    ) -> Result<(Option<Copy>, Vec<ID3D12Resource>), Failed> {
        have(&mut self.pipelines, &host.device, format)?;
        let mut let_go = Vec::new();
        if self.texture.as_ref().is_none_or(|t| t.size != size) {
            let texture = self.texture(host, size)?;
            let_go.extend(self.texture.replace(texture).map(|old| old.resource));
            self.uploaded = 0;
        }
        let texture = self.texture.as_ref().ok_or_else(|| "no texture".to_owned())?;
        let pending = if self.uploaded != number {
            let c = copy(host, &texture.resource, (0, 0), size, rgba)?;
            self.uploaded = number;
            Some(c)
        } else {
            None
        };
        let key = (at, size, output, alpha);
        if self.quad.as_ref().is_none_or(|q| q.0 != key) {
            let (x0, y0) = (at[0] as f32, at[1] as f32);
            let (x1, y1) = (x0 + size.0 as f32, y0 + size.1 as f32);
            let mut vertices = Vec::with_capacity(4 * VERTEX);
            for (x, y, u, v) in [(x0, y0, 0.0f32, 0.0f32), (x1, y0, 1.0, 0.0), (x1, y1, 1.0, 1.0), (x0, y1, 0.0, 1.0)] {
                for f in [x, y, u, v] {
                    vertices.extend_from_slice(&f.to_le_bytes());
                }
                vertices.extend_from_slice(&[alpha; 4]);
            }
            let indices: Vec<u8> = [0u32, 1, 2, 0, 2, 3].iter().flat_map(|i| i.to_le_bytes()).collect();
            let vertices = upload(host, &vertices)?;
            let indices = upload(host, &indices)?;
            if let Some(old) = self.quad.replace((key, vertices, indices)) {
                let_go.extend([old.1.0, old.2.0]);
            }
        }
        Ok((pending, let_go))
    }

    /// The recording. `back` is a copy destination, and is left one.
    fn record(&self, host: &Host, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, format: DXGI_FORMAT, output: (u32, u32), pending: Option<&Copy>) {
        const SHOWN: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
        let (Some(texture), Some(quad), Some(pipeline)) =
            (&self.texture, &self.quad, find(&self.pipelines, format))
        else {
            return;
        };
        // SAFETY: an open list; a live texture and upload buffers of the
        // sizes said; a live back buffer in the state said; our pipeline for
        // its format, our heap and our buffers.
        unsafe {
            if let Some(c) = pending {
                list.ResourceBarrier(&[transition(&c.to, SHOWN, D3D12_RESOURCE_STATE_COPY_DEST)]);
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&c.from),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                            Offset: 0,
                            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                                Width: c.size.0,
                                Height: c.size.1,
                                Depth: 1,
                                RowPitch: c.pitch,
                            },
                        },
                    },
                };
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&c.to),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                list.CopyTextureRegion(&to, c.at.0, c.at.1, 0, &from, None);
                list.ResourceBarrier(&[transition(&c.to, D3D12_RESOURCE_STATE_COPY_DEST, SHOWN)]);
            }
            let (_, vertices, indices) = quad;
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
            let target = host.rtv(0, Some(back), None);
            list.OMSetRenderTargets(1, Some(&target), false, None);
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetGraphicsRootSignature(&pipeline.root);
            list.SetPipelineState(&pipeline.state);
            let per_point = [1.0 / output.0 as f32, 1.0 / output.1 as f32];
            let constants = constants(per_point, colours(format), [0.0; 2], [0.0; 2]);
            list.SetGraphicsRoot32BitConstants(0, 8, constants.as_ptr().cast(), 0);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.IASetVertexBuffers(
                0,
                Some(&[D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: vertices.0.GetGPUVirtualAddress(),
                    SizeInBytes: vertices.1,
                    StrideInBytes: VERTEX as u32,
                }]),
            );
            list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: indices.0.GetGPUVirtualAddress(),
                SizeInBytes: indices.1,
                Format: DXGI_FORMAT_R32_UINT,
            }));
            list.RSSetViewports(&[D3D12_VIEWPORT { Width: output.0 as f32, Height: output.1 as f32, MaxDepth: 1.0, ..Default::default() }]);
            list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: output.0 as i32, bottom: output.1 as i32 }]);
            let start = self.heap.GetGPUDescriptorHandleForHeapStart();
            let table = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: start.ptr + u64::from(texture.place * self.step) };
            list.SetGraphicsRootDescriptorTable(1, table);
            list.DrawIndexedInstanced(6, 1, 0, 0, 0);
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
        }
    }
}

/// Records `rgba` (`size` pixels, the alpha multiplied in; numbered `number`:
/// the same number is not sent to the card again) over `back` (a copy
/// destination, left one; `output` of `format`) at `at`, blended. Returns
/// what the caller keeps until the list has run; none if it cannot be drawn
/// (then the caller draws its opaque panel).
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_picture(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    output: (u32, u32),
    number: u64,
    size: (u32, u32),
    rgba: &[u8],
    at: (u32, u32),
) -> Option<Vec<ID3D12Resource>> {
    if size.0 == 0 || size.1 == 0 || at.0 + size.0 > output.0 || at.1 + size.1 > output.1 {
        return None;
    }
    record_layer(Layer::Counter, host, list, back, format, output, number, size, rgba, [at.0 as i32, at.1 as i32], 1.0)
}

/// [`record_picture`] for any [`Layer`], at a place that may be partly (or
/// all) outside the output, and with `alpha` (0 to 1).
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_layer(
    layer: Layer,
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    output: (u32, u32),
    number: u64,
    size: (u32, u32),
    rgba: &[u8],
    at: [i32; 2],
    alpha: f32,
) -> Option<Vec<ID3D12Resource>> {
    if size.0 == 0 || size.1 == 0 || output.0 == 0 || output.1 == 0 {
        return None;
    }
    let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut sprite = SPRITES[layer as usize].lock().unwrap_or_else(|e| e.into_inner());
    if sprite.is_none() {
        match Sprite::new(host) {
            Ok(made) => *sprite = Some(made),
            Err(why) => {
                tracing::warn!(?layer, "overlay: a picture cannot be drawn over the frame ({why})");
                return None;
            }
        }
    }
    let s = sprite.as_mut()?;
    let prepared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.prepare(host, format, output, number, size, rgba, (at, alpha))));
    match prepared {
        Ok(Ok((pending, mut keep))) => {
            s.record(host, list, back, format, output, pending.as_ref());
            keep.extend(pending.map(|c| c.from));
            keep.extend(s.texture.iter().map(|t| t.resource.clone()));
            keep.extend(s.quad.iter().flat_map(|q| [q.1.0.clone(), q.2.0.clone()]));
            Some(keep)
        }
        Ok(Err(why)) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!(?layer, "overlay: a picture cannot be drawn over the frame ({why})"));
            None
        }
        Err(_) => None,
    }
}

/// FAVELA (16/12/2026): the preparation's card (`crate::splash`, the module
/// doc) over the whole frame: one texture of the card's size (its whole
/// picture sent once for each size, then only its band as what it says
/// changes, copied into the texture where it is), drawn as one quad over the
/// whole output, stretched if the output's size changed before the card was
/// drawn for it, with the alpha of its fade. The colours as the menu's
/// (`colours`: linear for a half-float back buffer, PQ for HDR10).
struct CardSprite {
    pipelines: Vec<Pipeline>,
    heap: ID3D12DescriptorHeap,
    step: u32,
    /// The ring's next place (as [`Sprite`]'s).
    next: u32,
    texture: Option<Texture>,
    /// The numbers of the whole picture and of the band in the texture.
    uploaded: (u64, u64),
    /// The quad: on an output of what size, with what alpha.
    quad: Option<(((u32, u32), u8), (ID3D12Resource, u32), (ID3D12Resource, u32))>,
}

/// Places of the card's ring.
const CARD_PLACES: u32 = 8;

static CARD: Mutex<Option<CardSprite>> = Mutex::new(None);

/// The quad over a whole `output`, its colour `alpha` (the picture's alpha is
/// multiplied by it, and so are its colours: the menu's blending of colours
/// with their alpha multiplied in).
fn card_quad(output: (u32, u32), alpha: u8) -> Vec<u8> {
    let (x1, y1) = (output.0 as f32, output.1 as f32);
    let mut vertices = Vec::with_capacity(4 * VERTEX);
    for (x, y, u, v) in [(0.0f32, 0.0f32, 0.0f32, 0.0f32), (x1, 0.0, 1.0, 0.0), (x1, y1, 1.0, 1.0), (0.0, y1, 0.0, 1.0)] {
        for f in [x, y, u, v] {
            vertices.extend_from_slice(&f.to_le_bytes());
        }
        vertices.extend_from_slice(&[alpha; 4]);
    }
    vertices
}

/// Whether the band at `at` of `size` is inside a picture of `whole`.
fn band_inside(at: (u32, u32), size: (u32, u32), whole: (u32, u32)) -> bool {
    size.0 != 0 && size.1 != 0 && at.0.saturating_add(size.0) <= whole.0 && at.1.saturating_add(size.1) <= whole.1
}

impl CardSprite {
    fn new(host: &Host) -> Result<CardSprite, Failed> {
        // SAFETY: plain creation and a query.
        let (heap, step) = unsafe {
            let heap: ID3D12DescriptorHeap = host
                .device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: CARD_PLACES,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(failed)?;
            (heap, host.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV))
        };
        Ok(CardSprite { pipelines: Vec::new(), heap, step, next: 0, texture: None, uploaded: (0, 0), quad: None })
    }

    /// A texture of `size` at the ring's next place.
    fn texture(&mut self, host: &Host, size: (u32, u32)) -> Result<Texture, Failed> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size.0),
            Height: size.1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation; the out pointer is ours.
        unsafe {
            host.device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                None,
                &mut made,
            )
        }
        .map_err(failed)?;
        let resource = made.ok_or_else(|| "no texture".to_owned())?;
        let place = self.next % CARD_PLACES;
        self.next = self.next.wrapping_add(1);
        let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() },
            },
        };
        // SAFETY: a place of our heap and a live texture.
        unsafe {
            let mut at = self.heap.GetCPUDescriptorHandleForHeapStart();
            at.ptr += (place * self.step) as usize;
            host.device.CreateShaderResourceView(&resource, Some(&view), at);
        }
        Ok(Texture { resource, size, place })
    }

    /// The CPU part: the pipeline, the texture, what of the card it lacks,
    /// and the quad. Returns the copies to record first, and what earlier
    /// lists may read that is let go.
    fn prepare(
        &mut self,
        host: &Host,
        format: DXGI_FORMAT,
        output: (u32, u32),
        card: &crate::splash::CardPicture,
        alpha: u8,
    ) -> Result<(Vec<Copy>, Vec<ID3D12Resource>), Failed> {
        have(&mut self.pipelines, &host.device, format)?;
        let mut let_go = Vec::new();
        if self.texture.as_ref().is_none_or(|t| t.size != card.size) {
            let texture = self.texture(host, card.size)?;
            let_go.extend(self.texture.replace(texture).map(|old| old.resource));
            self.uploaded = (0, 0);
        }
        let texture = self.texture.as_ref().ok_or_else(|| "no texture".to_owned())?;
        let mut copies = Vec::new();
        if self.uploaded.0 != card.full_number {
            copies.push(copy(host, &texture.resource, (0, 0), card.size, &card.full)?);
            // The band again over it: the whole picture may be older than the band.
            self.uploaded = (card.full_number, 0);
        }
        if self.uploaded.1 != card.band_number && band_inside(card.band_at, card.band_size, card.size) {
            copies.push(copy(host, &texture.resource, card.band_at, card.band_size, &card.band)?);
            self.uploaded.1 = card.band_number;
        }
        let key = (output, alpha);
        if self.quad.as_ref().is_none_or(|q| q.0 != key) {
            let vertices = upload(host, &card_quad(output, alpha))?;
            let indices: Vec<u8> = [0u32, 1, 2, 0, 2, 3].iter().flat_map(|i| i.to_le_bytes()).collect();
            let indices = upload(host, &indices)?;
            if let Some(old) = self.quad.replace((key, vertices, indices)) {
                let_go.extend([old.1.0, old.2.0]);
            }
        }
        Ok((copies, let_go))
    }

    /// The recording. `back` is a copy destination, and is left one.
    fn record(&self, host: &Host, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, format: DXGI_FORMAT, output: (u32, u32), copies: &[Copy]) {
        const SHOWN: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
        let (Some(texture), Some(quad), Some(pipeline)) =
            (&self.texture, &self.quad, find(&self.pipelines, format))
        else {
            return;
        };
        // SAFETY: an open list; a live texture and upload buffers of the
        // sizes said; a live back buffer in the state said; our pipeline for
        // its format, our heap and our buffers.
        unsafe {
            for c in copies {
                list.ResourceBarrier(&[transition(&c.to, SHOWN, D3D12_RESOURCE_STATE_COPY_DEST)]);
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&c.from),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                            Offset: 0,
                            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                                Width: c.size.0,
                                Height: c.size.1,
                                Depth: 1,
                                RowPitch: c.pitch,
                            },
                        },
                    },
                };
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&c.to),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                list.CopyTextureRegion(&to, c.at.0, c.at.1, 0, &from, None);
                list.ResourceBarrier(&[transition(&c.to, D3D12_RESOURCE_STATE_COPY_DEST, SHOWN)]);
            }
            let (_, vertices, indices) = quad;
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
            let target = host.rtv(0, Some(back), None);
            list.OMSetRenderTargets(1, Some(&target), false, None);
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetGraphicsRootSignature(&pipeline.root);
            list.SetPipelineState(&pipeline.state);
            let per_point = [1.0 / output.0 as f32, 1.0 / output.1 as f32];
            let constants = constants(per_point, colours(format), [0.0; 2], [0.0; 2]);
            list.SetGraphicsRoot32BitConstants(0, 8, constants.as_ptr().cast(), 0);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.IASetVertexBuffers(
                0,
                Some(&[D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: vertices.0.GetGPUVirtualAddress(),
                    SizeInBytes: vertices.1,
                    StrideInBytes: VERTEX as u32,
                }]),
            );
            list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: indices.0.GetGPUVirtualAddress(),
                SizeInBytes: indices.1,
                Format: DXGI_FORMAT_R32_UINT,
            }));
            list.RSSetViewports(&[D3D12_VIEWPORT { Width: output.0 as f32, Height: output.1 as f32, MaxDepth: 1.0, ..Default::default() }]);
            list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: output.0 as i32, bottom: output.1 as i32 }]);
            let start = self.heap.GetGPUDescriptorHandleForHeapStart();
            let table = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: start.ptr + u64::from(texture.place * self.step) };
            list.SetGraphicsRootDescriptorTable(1, table);
            list.DrawIndexedInstanced(6, 1, 0, 0, 0);
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
        }
    }
}

/// Records the preparation's `card` over the whole of `back` (a copy
/// destination, left one; `output` of `format`) with `alpha` (0 to 1).
/// Returns what the caller keeps until the list has run; none if it cannot
/// be drawn (then `crate::splash` puts its screen up in its place).
pub(crate) fn record_card(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    output: (u32, u32),
    card: &crate::splash::CardPicture,
    alpha: f32,
) -> Option<Vec<ID3D12Resource>> {
    if output.0 == 0 || output.1 == 0 || card.size.0 == 0 || card.size.1 == 0 {
        return None;
    }
    let full = card.size.0 as usize * card.size.1 as usize * 4;
    if card.full.len() < full {
        return None;
    }
    let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut sprite = CARD.lock().unwrap_or_else(|e| e.into_inner());
    if sprite.is_none() {
        match CardSprite::new(host) {
            Ok(made) => *sprite = Some(made),
            Err(why) => {
                tracing::warn!("splash: the card cannot be drawn ({why}); the screen instead");
                return None;
            }
        }
    }
    let s = sprite.as_mut()?;
    let prepared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.prepare(host, format, output, card, alpha)));
    match prepared {
        Ok(Ok((copies, mut keep))) => {
            s.record(host, list, back, format, output, &copies);
            keep.extend(copies.into_iter().map(|c| c.from));
            keep.extend(s.texture.iter().map(|t| t.resource.clone()));
            keep.extend(s.quad.iter().flat_map(|q| [q.1.0.clone(), q.2.0.clone()]));
            Some(keep)
        }
        Ok(Err(why)) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!("splash: the card cannot be drawn ({why}); the screen instead"));
            // What it holds may be half made: made again at the next (what
            // the card may still read of it stays alive, as the menu's).
            std::mem::forget(sprite.take());
            None
        }
        Err(_) => {
            std::mem::forget(sprite.take());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2};

    /// A fade goes in `mode`'s second byte, the mode and white kept; all
    /// shown is the mode alone, as every other caller gives it.
    #[test]
    fn the_fade_goes_beside_the_mode() {
        for mode in [(0, 0.0), (1, 0.0), (2, 1000.0), (3, 0.0)] {
            assert_eq!(faded(mode, 1.0), mode);
            assert_eq!(faded(mode, 0.0), (mode.0 | 0xFF00, mode.1));
            assert_eq!(faded(mode, 0.5).0 & 0xFF, mode.0);
            assert_eq!(faded(mode, 0.5).0 >> 8, 128);
            assert_eq!(faded(mode, 7.0), mode, "past whole: whole");
        }
    }

    #[test]
    fn the_card_covers_the_whole_output_with_its_alpha() {
        let v = card_quad((2560, 1440), 128);
        assert_eq!(v.len(), 4 * VERTEX);
        let f = |at: usize| f32::from_le_bytes(v[at..at + 4].try_into().unwrap());
        // Its corners: the output's, the texture's whole.
        let corners: Vec<(f32, f32, f32, f32)> = (0..4).map(|i| (f(i * VERTEX), f(i * VERTEX + 4), f(i * VERTEX + 8), f(i * VERTEX + 12))).collect();
        assert_eq!(corners, [(0.0, 0.0, 0.0, 0.0), (2560.0, 0.0, 1.0, 0.0), (2560.0, 1440.0, 1.0, 1.0), (0.0, 1440.0, 0.0, 1.0)]);
        // Every channel of the colour is the alpha (the colours multiplied by it too).
        assert!((0..4).all(|i| v[i * VERTEX + 16..i * VERTEX + 20] == [128; 4]));
        assert!(band_inside((10, 20), (100, 50), (110, 70)));
        assert!(!band_inside((10, 20), (101, 50), (110, 70)));
        assert!(!band_inside((0, 0), (0, 50), (110, 70)));
        assert!(!band_inside((u32::MAX, 0), (2, 1), (110, 70)));
    }

    #[test]
    fn a_clip_is_kept_inside_the_picture() {
        let cut = |a: (f32, f32), b: (f32, f32), scale: f32| clip(Rect::from_min_max(pos2(a.0, a.1), pos2(b.0, b.1)), scale, (2560, 1440));
        assert_eq!(cut((10.0, 20.0), (110.5, 220.0), 2.0), Some(RECT { left: 20, top: 40, right: 221, bottom: 440 }));
        assert_eq!(cut((-50.0, -50.0), (5000.0, 5000.0), 1.0), Some(RECT { left: 0, top: 0, right: 2560, bottom: 1440 }));
        assert_eq!(cut((3000.0, 0.0), (4000.0, 100.0), 1.0), None);
        assert_eq!(cut((f32::NAN, 0.0), (f32::NAN, 100.0), 1.0), None);
    }

    #[test]
    fn a_vertex_is_as_the_layout_says() {
        assert_eq!(size_of::<egui::epaint::Vertex>(), VERTEX);
    }

    const SIZE: (u32, u32) = (3840, 2160);
    const GROUND: [f32; 4] = [0.25, 0.45, 0.6, 1.0];

    /// What is shown by `show` (called with 0 first, then with 1 once that was
    /// drawn, so that a changed screen is drawn too), drawn on this machine's
    /// card over a plain picture: its pixels, RGBA.
    fn on_the_card(show: &dyn Fn(u32)) -> Vec<u8> {
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let host = crate::host::host().expect("the host's device");
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(SIZE.0),
            Height: SIZE.1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut back: Option<ID3D12Resource> = None;
        unsafe {
            host.device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back)
                .unwrap();
        }
        let back = back.unwrap();
        // Two screens, so that a changed one is drawn too.
        show(0);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let (mut drawn, mut read) = (0, None);
        while drawn < 2 {
            assert!(std::time::Instant::now() < until, "the look was not read");
            let list = host.new_list().unwrap();
            unsafe {
                list.list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
                list.list.ClearRenderTargetView(host.rtv(0, Some(&back), None), &GROUND, None);
                list.list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
            }
            let kept = record(host, &list.list, &back, format, SIZE).expect("the menu cannot be drawn here");
            unsafe { list.list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]) };
            read = crate::capture::read_back(&host.device, &list.list, &back);
            unsafe { list.list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]) };
            list.close();
            host.execute(&[&list]);
            if kept.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(20));
                continue;
            }
            drawn += 1;
            show(1);
        }
        let (buffer, footprint) = read.expect("read back");
        let f = footprint.Footprint;
        let mut data = std::ptr::null_mut();
        let rows = unsafe {
            buffer.Map(0, None, Some(&mut data)).unwrap();
            std::slice::from_raw_parts(data.cast::<u8>(), f.RowPitch as usize * f.Height as usize)
        };
        rows.chunks(f.RowPitch as usize).flat_map(|r| &r[..SIZE.0 as usize * 4]).copied().collect()
    }

    fn save_png(var: &str, pixels: &[u8]) {
        if let Some(path) = std::env::var_os(var) {
            let file = std::fs::File::create(path).unwrap();
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), SIZE.0, SIZE.1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(pixels).unwrap();
        }
    }

    /// The menu on this machine's card, over a plain picture, without the
    /// title; saved to `LARP_MENU_PNG` if it names a file.
    #[test]
    #[ignore = "requires a D3D12 card; no title"]
    fn the_menu_is_drawn_on_the_card() {
        // (the one that is saved: the tab the menu opens on)
        let pixels = on_the_card(&|n| {
            crate::menu::show(if n == 0 { super::super::tests::screen(3, 1) } else { super::super::tests::mods_screen() })
        });
        let at = |x: u32, y: u32| &pixels[((y * SIZE.0 + x) * 4) as usize..][..3];
        // Under the veil alone, darker than the ground; under the panel, darker still, and not black.
        let (veil, panel) = (at(20, 20), at(SIZE.0 / 2, 320));
        assert!(veil[2] < 153 && veil[2] > 100, "{veil:?}");
        assert!(panel[2] < veil[2] && panel[2] > 10, "{panel:?}");
        save_png("LARP_MENU_PNG", &pixels);
        crate::menu::hide();
    }

    /// FAVELA (13/12): the NVIDIA e DLSS tab with the white marks of whose
    /// each option is, once with DLSS and once with FSR (the marks of the
    /// upscaler's mode, sharpening and frame generation follow the choice),
    /// and the Imagem tab with the graphics preset on top; saved to
    /// `LARP_MARKS_PNG`, `LARP_MARKS_FSR_PNG` and `LARP_PRESET_PNG` if they
    /// name files.
    #[test]
    #[ignore = "requires a D3D12 card; no title"]
    fn the_marks_are_drawn_on_the_card() {
        for (which, var) in [(0, "LARP_MARKS_PNG"), (1, "LARP_MARKS_FSR_PNG"), (2, "LARP_PRESET_PNG")] {
            let pixels = on_the_card(&|n| {
                crate::menu::show(match (n, which) {
                    (0, _) => super::super::tests::screen(3, 1),
                    (_, 2) => super::super::tests::preset_screen(),
                    (_, fsr) => super::super::tests::marks_screen(fsr == 1),
                })
            });
            let at = |x: u32, y: u32| &pixels[((y * SIZE.0 + x) * 4) as usize..][..3];
            let panel = at(SIZE.0 / 2, 320);
            assert!(panel[2] > 10, "{panel:?}");
            save_png(var, &pixels);
            crate::menu::hide();
        }
    }

    /// Two notices of achievements, one after the other, on this machine's
    /// card, over a plain picture: the second's own picture is drawn, in the
    /// texture the first's was in; saved to `LARP_NOTICE_PNG` if it names a
    /// file.
    #[test]
    #[ignore = "requires a D3D12 card; no title"]
    fn the_notice_is_drawn_on_the_card_with_its_own_picture() {
        use super::super::notice_art::{self, Had, tests};
        let dir = tests::folder("placa");
        tests::made_up(&dir.join("3.png"), 1920, 1080);
        let (own, had) = notice_art::ready(Some(dir.clone()), "3", std::time::Duration::from_secs(60));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(had, Had::Own);
        // (Reduced motion: in its place at once.)
        let first = super::super::Toast { clock: Clock::of(true), ..super::super::tests::toast_of("Conquista de teste") };
        let second = super::super::Toast { art: own.clone(), own: true, ..first.clone() };
        crate::menu::hide();
        let before = std::cell::Cell::new(None);
        let pixels = on_the_card(&|n| before.set(crate::menu::toast::step(before.get(), if n == 0 { &first } else { &second })));
        save_png("LARP_NOTICE_PNG", &pixels);
        // The picture is in the frame, whole, at its level for 4K (two pixels
        // a point): looked for by a patch of it at the right side, in the upper part.
        let sheet = own.rgba();
        let (w, h) = (2 * notice_art::POINTS.0, 2 * notice_art::POINTS.1);
        let from = |x: u32, y: u32| &sheet[(((3 * notice_art::POINTS.1 + y) * notice_art::SHEET.0 + x) * 4) as usize..][..3];
        let at = |x: u32, y: u32| &pixels[((y * SIZE.0 + x) * 4) as usize..][..3];
        let near = |a: &[u8], b: &[u8]| a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 12);
        let spots = [(30, 70), (60, 30), (100, 72), (128, 72), (150, 40), (60, 110)];
        let found = (200..600)
            .flat_map(|y| (2200..SIZE.0 - w).map(move |x| (x, y)))
            .filter(|&(x, y)| spots.iter().all(|&(sx, sy)| near(at(x + sx, y + sy), from(sx, sy))))
            .count();
        crate::menu::hide();
        assert!(found > 0, "the second notice's picture ({w} by {h}) is not in the frame");
    }

    /// The small window of mods on this machine's card, at the right, over a
    /// plain picture; saved to `LARP_COMPACT_PNG` if it names a file.
    #[test]
    #[ignore = "requires a D3D12 card; no title"]
    fn the_small_window_is_drawn_on_the_card() {
        let pixels = on_the_card(&|_| {
            crate::menu::hide();
            crate::menu::show_compact(super::super::tests::compact(true));
        });
        let at = |x: u32, y: u32| &pixels[((y * SIZE.0 + x) * 4) as usize..][..3];
        // The middle of the screen is the picture as it was; the window, at the right, darker.
        let (middle, window) = (at(SIZE.0 / 2, SIZE.1 / 2), at(SIZE.0 - 300, 600));
        assert!(middle[2] > 140, "{middle:?}");
        assert!(window[2] < middle[2], "{window:?}");
        save_png("LARP_COMPACT_PNG", &pixels);
        crate::menu::hide();
    }
}

/// The UI layer's pipeline (`crate::uilayer`) on WARP: translucent quads of
/// premultiplied colour into a cleared texture leave premultiplied colour and
/// an alpha that adds up as the blend formula of the guide's 5.1 asks
/// (`final = ui.rgb + (1 - ui.alpha) * hudless.rgb`), and nothing where
/// nothing was drawn. The back buffer's pipeline keeps its alpha as before.
#[cfg(test)]
mod layer_check {
    use super::*;
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
    use windows::core::Interface;

    const W: u32 = 64;

    /// A quad of the pixels `x0..x1` over the whole height, of `colour`
    /// (premultiplied), as the triangles of two vertices lists.
    fn quad(x0: f32, x1: f32, colour: [u8; 4]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (x, y) in [(x0, 0.0), (x1, 0.0), (x1, W as f32), (x0, 0.0), (x1, W as f32), (x0, W as f32)] {
            for f in [x, y, 0.5, 0.5] {
                bytes.extend_from_slice(&f.to_le_bytes());
            }
            bytes.extend_from_slice(&colour);
        }
        bytes
    }

    /// Draws `quads` in order over a cleared `W` x `W` texture with the
    /// pipeline of the back buffer (`layer` false) or the layer's, and gives
    /// its pixels (rows of `W`).
    fn draw(quads: &[Vec<u8>], layer: bool) -> Vec<[u8; 4]> {
        // SAFETY: a device of the test's own with live resources, waited for.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory1().unwrap();
            let adapter: IDXGIAdapter1 = factory.EnumWarpAdapter().unwrap();
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).unwrap();
            let device = device.unwrap();
            let made = |kind, desc: &D3D12_RESOURCE_DESC, state, clear: Option<&D3D12_CLEAR_VALUE>| {
                let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
                let mut out: Option<ID3D12Resource> = None;
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, clear.map(std::ptr::from_ref), &mut out).unwrap();
                out.unwrap()
            };
            let bytes = |size: u64| D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: size,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let texture = |w: u32, h: u32, flags| D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(w),
                Height: h,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: flags,
                ..Default::default()
            };
            let clear = D3D12_CLEAR_VALUE { Format: DXGI_FORMAT_R8G8B8A8_UNORM, Anonymous: D3D12_CLEAR_VALUE_0 { Color: [0.0; 4] } };
            let target = made(D3D12_HEAP_TYPE_DEFAULT, &texture(W, W, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET), D3D12_RESOURCE_STATE_COPY_DEST, Some(&clear));
            let white = made(D3D12_HEAP_TYPE_DEFAULT, &texture(1, 1, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_COPY_DEST, None);
            let pixel = made(D3D12_HEAP_TYPE_UPLOAD, &bytes(256), D3D12_RESOURCE_STATE_GENERIC_READ, None);
            let mut at = std::ptr::null_mut();
            pixel.Map(0, None, Some(&mut at)).unwrap();
            std::ptr::write_bytes(at.cast::<u8>(), 255, 4);
            let vertices: Vec<u8> = quads.concat();
            let vbuf = made(D3D12_HEAP_TYPE_UPLOAD, &bytes(vertices.len() as u64), D3D12_RESOURCE_STATE_GENERIC_READ, None);
            vbuf.Map(0, None, Some(&mut at)).unwrap();
            std::ptr::copy_nonoverlapping(vertices.as_ptr(), at.cast::<u8>(), vertices.len());
            let back = made(D3D12_HEAP_TYPE_READBACK, &bytes(u64::from(W * 4 * W)), D3D12_RESOURCE_STATE_COPY_DEST, None);

            let pipeline = Pipeline::new(&device, DXGI_FORMAT_R8G8B8A8_UNORM, layer).unwrap();
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 1,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .unwrap();
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
            };
            device.CreateShaderResourceView(&white, Some(&view), heap.GetCPUDescriptorHandleForHeapStart());
            let rtv_heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() })
                .unwrap();
            let rtv = rtv_heap.GetCPUDescriptorHandleForHeapStart();
            device.CreateRenderTargetView(&target, None, rtv);

            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .unwrap();
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            let place = |resource: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(resource),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let laid = |resource: &ID3D12Resource, w: u32, h: u32| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(resource),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                            Width: w,
                            Height: h,
                            Depth: 1,
                            RowPitch: if w == 1 { 256 } else { w * 4 },
                        },
                    },
                },
            };
            list.CopyTextureRegion(&place(&white), 0, 0, 0, &laid(&pixel, 1, 1), None);
            list.ResourceBarrier(&[transition(&white, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]);
            // As the layer's texture rests: clear, then draws out of and back into copy-destination.
            list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
            list.ClearRenderTargetView(rtv, &[0.0; 4], None);
            list.OMSetRenderTargets(1, Some(&rtv), false, None);
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            list.SetGraphicsRootSignature(&pipeline.root);
            list.SetPipelineState(&pipeline.state);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.IASetVertexBuffers(
                0,
                Some(&[D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: vbuf.GetGPUVirtualAddress(),
                    SizeInBytes: vertices.len() as u32,
                    StrideInBytes: VERTEX as u32,
                }]),
            );
            list.RSSetViewports(&[D3D12_VIEWPORT { Width: W as f32, Height: W as f32, MaxDepth: 1.0, ..Default::default() }]);
            list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: W as i32, bottom: W as i32 }]);
            let constants = constants([1.0 / W as f32, 1.0 / W as f32], (0, 0.0), [0.0; 2], [0.0; 2]);
            list.SetGraphicsRoot32BitConstants(0, 8, constants.as_ptr().cast(), 0);
            list.SetGraphicsRootDescriptorTable(1, heap.GetGPUDescriptorHandleForHeapStart());
            list.DrawInstanced(vertices.len() as u32 / VERTEX as u32, 1, 0, 0);
            list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyTextureRegion(&laid(&back, W, W), 0, 0, 0, &place(&target), None);
            list.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.Signal(&fence, 1).unwrap();
            // (With no event the call itself waits.)
            fence.SetEventOnCompletion(1, Default::default()).unwrap();
            device.GetDeviceRemovedReason().unwrap();
            let mut data = std::ptr::null_mut();
            back.Map(0, None, Some(&mut data)).unwrap();
            std::slice::from_raw_parts(data.cast::<[u8; 4]>(), (W * W) as usize).to_vec()
        }
    }

    fn near(a: [u8; 4], b: [u8; 4]) -> bool {
        a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= 2)
    }

    #[test]
    fn the_layers_pipeline_keeps_premultiplied_colour_and_adds_the_alpha_up() {
        // A half-red notice over x 0..32, a half-blue one over x 16..48.
        let red = quad(0.0, 32.0, [128, 0, 0, 128]);
        let blue = quad(16.0, 48.0, [0, 0, 128, 128]);
        let pixels = draw(&[red, blue], true);
        let at = |x: u32| pixels[(32 * W + x) as usize];
        // Where nothing was drawn: nothing (alpha 0, the guide's 5.1).
        assert!(near(at(60), [0, 0, 0, 0]), "empty: {:?}", at(60));
        // Red alone: its premultiplied colour and its alpha as they are.
        assert!(near(at(5), [128, 0, 0, 128]), "red: {:?}", at(5));
        // Blue alone.
        assert!(near(at(40), [0, 0, 128, 128]), "blue: {:?}", at(40));
        // Blue over red: ui.rgb + (1 - a) * what was there, alpha a + (1 - a) * before.
        assert!(near(at(24), [64, 0, 128, 191]), "both: {:?}", at(24));
    }

    #[test]
    fn the_back_buffers_pipeline_keeps_the_alpha_it_had() {
        let pixels = draw(&[quad(0.0, 32.0, [128, 0, 0, 128])], false);
        let at = pixels[(32 * W + 5) as usize];
        assert!(near(at, [128, 0, 0, 0]), "the back buffer's alpha stays: {at:?}");
    }
}
