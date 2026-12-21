//! FAVELA (20/12/2026): the game's own loading pictures, held while it waits
//! for its pipelines (`super::Estilo::Jogo`).
//!
//! On a first opening the title draws its loading screen for some seconds and
//! then presents black for as long as its pipelines take (minutes). Here the
//! last pictures it drew itself are shown again meanwhile, from the card's
//! memory: each present is looked at (a few rows of it, read a few frames
//! later), up to two of its pictures are copied once they stand still, and
//! while what the title presents is black and something is left to make they
//! are drawn over it, one giving way to the other, each with a slow zoom and
//! drift (Ken Burns: one textured draw a frame, nothing more). Once the
//! title draws again, or everything is made, they go.
//!
//! No file of the title is read, and no picture ever leaves the card's
//! memory: none is written to the disk nor logged, and they are let go when
//! the wait ends. `LARP_SPLASH_HELD=0`: none of it (the title's black, with
//! the progress over it). Whatever fails here, the same.

use std::mem::ManuallyDrop;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::host::{Host, transition};
use crate::menu::draw::{Pipeline, VERTEX, upload};

// ---------------------------------------------------------------------------
// What to keep and when to show it (pure).

/// A present looked at: the light of [`ROWS`] by [`COLUMNS`] places of it, 0
/// to 1 as the buffer holds it, and their mean.
const ROWS: usize = 12;
const COLUMNS: usize = 48;

#[derive(Debug, Clone, PartialEq)]
struct Amostra {
    light: Vec<f32>,
    mean: f32,
}

impl Amostra {
    fn new(light: Vec<f32>) -> Amostra {
        let mean = light.iter().sum::<f32>() / light.len().max(1) as f32;
        Amostra { light, mean }
    }

    /// How far two are from one another, as a share of their light.
    fn longe(&self, other: &Amostra) -> f32 {
        let sum: f32 = self.light.iter().zip(&other.light).map(|(a, b)| (a - b).abs()).sum();
        sum / self.light.len().max(1) as f32 / self.mean.max(other.mean).max(1e-3)
    }
}

/// Less light than this is no picture worth holding (a mark on black).
const PICTURE: f32 = 0.05;
/// How long a picture's light stands still before it is kept, and by how much
/// it may move meanwhile (the title's own slow zoom).
const STILL: Duration = Duration::from_millis(500);
const MOVES: f32 = 0.04;
/// A second picture is kept if it is this far from the first.
const ANOTHER: f32 = 0.35;
/// Black: this share of the kept picture's light, for this long (between two
/// pictures of its own the title passes through black for a moment).
const BLACK: f32 = 0.02;
const BLACK_FOR: Duration = Duration::from_millis(400);
/// How long the held pictures take to come and to go, and how long they may
/// stay once the title was let go and still presents black.
const COMES: Duration = Duration::from_millis(400);
const GOES: Duration = Duration::from_millis(260);
const AFTER: Duration = Duration::from_secs(2);
/// Each picture stays this long, and gives way in this long; how far in its
/// zoom goes (a share of the picture), and where each turn drifts to (a share
/// of the room the zoom leaves on each side). FAVELA 20/12: 14 s and 4 % were
/// too slow to be seen as moving; the owner asked for motion.
const EACH: Duration = Duration::from_secs(9);
const GIVES_WAY: Duration = Duration::from_millis(1500);
const ZOOM: f32 = 0.10;
const RUMOS: [(f32, f32); 4] = [(0.8, 0.35), (-0.7, 0.5), (0.55, -0.8), (-0.6, -0.45)];

/// What is known of the presents, and what is shown over them.
#[derive(Debug, Default)]
struct Vigia {
    /// Since when the light stands still, and at what.
    still: Option<(Instant, f32)>,
    /// The light of the pictures kept; what was asked for and not seen yet.
    kept: [Option<Amostra>; 2],
    asked: [bool; 2],
    /// The newest present that is not black.
    newest: Option<Amostra>,
    black_since: Option<Instant>,
    /// The held pictures: shown since (the zoom and the turns), and how much
    /// of them is there.
    shown_since: Option<Instant>,
    alpha: f32,
    last: Option<Instant>,
    released: Option<Instant>,
}

/// One picture to draw: which, how opaque, how far into its zoom (0 to 1),
/// and where to it drifts (each -1 to 1 of the room the zoom leaves).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Desenho {
    which: usize,
    alpha: f32,
    zoom: f32,
    pan: (f32, f32),
}

impl Vigia {
    /// The present sampled as `a` (some frames ago) and seen `now`; `of`: the
    /// place it was also copied to, if it was.
    fn viu(&mut self, now: Instant, a: Amostra, of: Option<usize>) {
        if let Some(i) = of {
            self.asked[i] = false;
            // Kept only if it was still the picture that stood still, not one
            // already going dark.
            let whole = self.still.is_some_and(|(_, light)| a.mean >= light * (1.0 - MOVES)) && a.mean >= PICTURE;
            if whole {
                self.kept[i] = Some(a.clone());
            }
        }
        let reference = self.kept.iter().flatten().map(|k| k.mean).fold(f32::INFINITY, f32::min);
        let black = a.mean <= (if reference.is_finite() { reference * BLACK } else { 0.0 }).max(0.004);
        if black {
            self.black_since.get_or_insert(now);
            self.still = None;
            return;
        }
        self.black_since = None;
        match self.still {
            Some((_, light)) if (a.mean - light).abs() <= light.max(1e-3) * MOVES => {}
            _ => self.still = Some((now, a.mean)),
        }
        self.newest = Some(a);
    }

    /// Whether this present is to be kept, and where.
    fn guarda(&mut self, now: Instant, in_phases: bool) -> Option<usize> {
        let (since, light) = self.still?;
        if !in_phases || self.alpha > 0.0 || light < PICTURE || now.saturating_duration_since(since) < STILL {
            return None;
        }
        let i = match (&self.kept, &self.newest) {
            _ if self.asked.iter().any(|&a| a) => return None,
            ([None, _], _) => 0,
            ([Some(first), None], Some(newest)) if first.longe(newest) >= ANOTHER => 1,
            _ => return None,
        };
        self.asked[i] = true;
        Some(i)
    }

    /// What to draw `now` over the title's present: nothing unless it is
    /// black, a picture was kept, and something is left to make (`waiting`)
    /// or everything was made a moment ago.
    fn mostra(&mut self, now: Instant, in_phases: bool, waiting: bool, calm: bool) -> Vec<Desenho> {
        let dt = self.last.map_or(Duration::ZERO, |l| now.saturating_duration_since(l)).min(Duration::from_millis(100));
        self.last = Some(now);
        let have: Vec<usize> = (0..2).filter(|&i| self.kept[i].is_some()).collect();
        let dark = self.black_since.is_some_and(|b| now.saturating_duration_since(b) >= BLACK_FOR || self.alpha > 0.0);
        if in_phases {
            self.released = None;
        } else if self.released.is_none() {
            self.released = Some(now);
        }
        let held = if in_phases {
            waiting || self.alpha > 0.0
        } else {
            self.alpha > 0.0 && self.released.is_some_and(|r| now.saturating_duration_since(r) < AFTER)
        };
        let target = dark && held && !have.is_empty();
        let step = |of: Duration| dt.as_secs_f32() / of.as_secs_f32();
        self.alpha = if target { (self.alpha + step(COMES)).min(1.0) } else { (self.alpha - step(GOES)).max(0.0) };
        if self.alpha <= 0.0 {
            self.shown_since = None;
            return Vec::new();
        }
        let since = now.saturating_duration_since(*self.shown_since.get_or_insert(now));
        turnos(since, &have, calm).into_iter().map(|d| Desenho { alpha: d.alpha * self.alpha, ..d }).collect()
    }
}

/// The pictures of `have`, `since` the first was shown: one alone, or two in
/// turns, the next over the one it takes the place of.
fn turnos(since: Duration, have: &[usize], calm: bool) -> Vec<Desenho> {
    let Some(&first) = have.first() else { return Vec::new() };
    if calm {
        return vec![Desenho { which: first, alpha: 1.0, zoom: 0.0, pan: (0.0, 0.0) }];
    }
    let each = EACH.as_secs_f32();
    let t = since.as_secs_f32();
    if have.len() < 2 {
        // One alone: in and out again, easing at each end, with no jump; it
        // drifts another way each time in (where it is whole, the way is free).
        let there = (t / each) % 2.0;
        let z = if there > 1.0 { 2.0 - there } else { there };
        let zoom = z * z * (3.0 - 2.0 * z);
        let rumo = RUMOS[(t / (2.0 * each)) as usize % RUMOS.len()];
        return vec![Desenho { which: first, alpha: 1.0, zoom, pan: (rumo.0 * zoom, rumo.1 * zoom) }];
    }
    let turn = (t / each) as usize;
    let into = t - turn as f32 * each;
    let giving = into / GIVES_WAY.as_secs_f32();
    let long = each + GIVES_WAY.as_secs_f32();
    let drift = |turn: usize, zoom: f32| {
        let rumo = RUMOS[turn % RUMOS.len()];
        (rumo.0 * zoom, rumo.1 * zoom)
    };
    let zoom = into / long;
    let now = Desenho { which: have[turn % 2], alpha: 1.0, zoom, pan: drift(turn, zoom) };
    if turn == 0 || giving >= 1.0 {
        return vec![now];
    }
    let alpha = giving * giving * (3.0 - 2.0 * giving);
    let under = (into + each) / long;
    vec![Desenho { which: have[(turn + 1) % 2], alpha: 1.0, zoom: under, pan: drift(turn - 1, under) }, Desenho { alpha, ..now }]
}

/// A pixel's light as the buffer holds it, 0 to 1 (a half float's, which is
/// linear, with the eye's curve).
fn luz(format: DXGI_FORMAT, p: &[u8]) -> f32 {
    let rgb = match format {
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            [v & 1023, v >> 10 & 1023, v >> 20 & 1023].map(|c| c as f32 / 1023.0)
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT => [0, 2, 4].map(|i| {
            let h = u16::from_le_bytes([p[i], p[i + 1]]);
            let (exp, m) = (i32::from(h >> 10 & 31), f32::from(h & 1023));
            let v = if h >> 15 != 0 || exp == 31 { 0.0 } else if exp == 0 { m / 1024.0 * 2f32.powi(-14) } else { (1.0 + m / 1024.0) * 2f32.powi(exp - 15) };
            v.min(1.0).powf(1.0 / 2.2)
        }),
        _ => [p[0], p[1], p[2]].map(|c| f32::from(c) / 255.0),
    };
    (rgb[0] + rgb[1] + rgb[2]) / 3.0
}

// ---------------------------------------------------------------------------
// On the card.

/// A place presents are sampled into: read once the list that wrote it ran.
struct Vaga {
    buffer: ID3D12Resource,
    data: *const u8,
    /// Written and not read yet, with the place it was also kept in.
    written: Option<Option<usize>>,
}

const VAGAS: usize = 8;

struct Guardado {
    of: (u32, u32, DXGI_FORMAT),
    vigia: Vigia,
    vagas: Vec<Vaga>,
    /// Bytes between the sampled rows.
    pitch: u32,
    next: usize,
    pictures: [Option<ID3D12Resource>; 2],
    /// (Never let go: a list in flight may still use them, and who keeps
    /// what lists use keeps resources only. Made once, or anew for another
    /// size of the picture.)
    heap: ManuallyDrop<ID3D12DescriptorHeap>,
    step: u32,
    pipeline: Option<ManuallyDrop<Pipeline>>,
}

// SAFETY: the mapped pointers are of buffers it owns, read only under its lock.
unsafe impl Send for Guardado {}

static ESTADO: Mutex<Option<Guardado>> = Mutex::new(None);
/// It failed once: no more in this run.
static FORA: AtomicBool = AtomicBool::new(false);
/// The title presented something that is not black since the progress is over
/// its frames.
static VIU: AtomicBool = AtomicBool::new(false);
/// The held pictures are over the frame.
static NO_AR: AtomicBool = AtomicBool::new(false);

/// Whether the title has shown a picture of its own already (then no window
/// of ours covers it again).
pub(super) fn viu_imagem() -> bool {
    VIU.load(Ordering::Acquire)
}

pub(super) fn no_ar() -> bool {
    NO_AR.load(Ordering::Acquire)
}

/// Everything held is let go (what a list still reads lives on with it).
pub(super) fn solta() {
    NO_AR.store(false, Ordering::Release);
    let old = ESTADO.lock().unwrap_or_else(|e| e.into_inner()).take();
    if old.is_some_and(|g| g.pictures.iter().any(Option::is_some)) {
        tracing::info!(target: "larp_gpu::host", "splash: the game's pictures held in the card's memory are let go");
    }
}

fn ligado() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::chave(std::env::var("LARP_SPLASH_HELD").ok().as_deref()))
}

type Falha = String;

fn falha(e: windows::core::Error) -> Falha {
    e.to_string()
}

/// A committed resource in `state`.
fn made(device: &ID3D12Device, kind: D3D12_HEAP_TYPE, desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> Result<ID3D12Resource, Falha> {
    let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
    let mut out: Option<ID3D12Resource> = None;
    // SAFETY: plain creation; the out pointer is ours.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut out) }.map_err(falha)?;
    out.ok_or_else(|| "nothing was made".to_owned())
}

/// Whether nobody else holds `r`: who records keeps what its list uses until
/// the list has run (`crate::overlay::record`), so one that is ours alone is
/// the card's no more.
fn so_nosso(r: &ID3D12Resource) -> bool {
    let raw = r.clone().into_raw();
    // SAFETY: the third function of every COM object is `IUnknown::Release`;
    // it gives back the reference taken here, and says how many are left.
    let left = unsafe {
        let table = *raw.cast::<*const [usize; 3]>();
        let release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 = std::mem::transmute((*table)[2]);
        release(raw)
    };
    left == 1
}

impl Guardado {
    fn new(device: &ID3D12Device, of: (u32, u32, DXGI_FORMAT), bytes: u32) -> Result<Guardado, Falha> {
        let pitch = (of.0 * bytes).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: u64::from(pitch) * ROWS as u64,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut vagas = Vec::new();
        for _ in 0..VAGAS {
            let buffer = made(device, D3D12_HEAP_TYPE_READBACK, &desc, D3D12_RESOURCE_STATE_COPY_DEST)?;
            let mut data = std::ptr::null_mut();
            // SAFETY: a buffer of ours, mapped whole for as long as it lives.
            unsafe { buffer.Map(0, None, Some(&mut data)) }.map_err(falha)?;
            vagas.push(Vaga { buffer, data: data.cast_const().cast(), written: None });
        }
        // SAFETY: plain creation and a query.
        let (heap, step) = unsafe {
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 2,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(falha)?;
            (heap, device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV))
        };
        Ok(Guardado { of, vigia: Vigia::default(), vagas, pitch, next: 0, pictures: [None, None], heap: ManuallyDrop::new(heap), step, pipeline: None })
    }

    /// The samples whose lists ran, oldest first, seen.
    fn le(&mut self, now: Instant, bytes: u32) {
        for k in 0..VAGAS {
            let i = (self.next + k) % VAGAS;
            let Some(of) = self.vagas[i].written else { continue };
            if !so_nosso(&self.vagas[i].buffer) {
                continue;
            }
            self.vagas[i].written = None;
            let mut light = Vec::with_capacity(ROWS * COLUMNS);
            for y in 0..ROWS {
                for x in 0..COLUMNS {
                    let at = y * self.pitch as usize + (x * self.of.0 as usize / COLUMNS) * bytes as usize;
                    // SAFETY: inside the mapped buffer, which no list writes now.
                    let p = unsafe { std::slice::from_raw_parts(self.vagas[i].data.add(at), bytes as usize) };
                    light.push(luz(self.of.2, p));
                }
            }
            self.vigia.viu(now, Amostra::new(light), of);
            if self.vigia.still.is_some() {
                VIU.store(true, Ordering::Release);
            }
            if let Some(slot) = of {
                if self.vigia.kept[slot].is_some() {
                    tracing::info!(target: "larp_gpu::host", slot, "splash: a loading picture the game drew is held in the card's memory (never on the disk; LARP_SPLASH_HELD=0: none)");
                } else {
                    // (A list that still reads it has its own hold of it.)
                    self.pictures[slot] = None;
                }
            }
        }
    }

    /// Records the sample of `back` (a copy destination, left one), and its
    /// whole copy into place `keep`.
    fn colhe(&mut self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, keep: Option<usize>, held: &mut Vec<ID3D12Resource>) -> Result<(), Falha> {
        let i = self.next;
        if self.vagas[i].written.is_some() || !so_nosso(&self.vagas[i].buffer) {
            // The card is far behind: this present is not looked at.
            if let Some(slot) = keep {
                self.vigia.asked[slot] = false;
            }
            return Ok(());
        }
        let (width, height, format) = self.of;
        if let Some(slot) = keep {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(width),
                Height: height,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let texture = made(device, D3D12_HEAP_TYPE_DEFAULT, &desc, D3D12_RESOURCE_STATE_COPY_DEST)?;
            // SAFETY: a place of our heap that no list reads (a place is
            // drawn from only once kept, and kept once), and a live texture.
            unsafe {
                let mut at = self.heap.GetCPUDescriptorHandleForHeapStart();
                at.ptr += (slot as u32 * self.step) as usize;
                device.CreateShaderResourceView(&texture, None, at);
            }
            self.pictures[slot] = Some(texture);
        }
        self.next = (i + 1) % VAGAS;
        self.vagas[i].written = Some(keep);
        // SAFETY: an open list; a live back buffer in the state said; buffers
        // and a texture of ours of the sizes the copies name.
        unsafe {
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(back),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&self.vagas[i].buffer),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: width, Height: ROWS as u32, Depth: 1, RowPitch: self.pitch },
                    },
                },
            };
            for y in 0..ROWS as u32 {
                let top = ((2 * y + 1) * height / (2 * ROWS as u32)).min(height - 1);
                let row = D3D12_BOX { left: 0, top, front: 0, right: width, bottom: top + 1, back: 1 };
                list.CopyTextureRegion(&to, 0, y, 0, &from, Some(&row));
            }
            if let Some(texture) = keep.and_then(|slot| self.pictures[slot].as_ref()) {
                list.CopyResource(texture, back);
                list.ResourceBarrier(&[transition(texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]);
                held.push(texture.clone());
            }
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]);
        }
        held.push(self.vagas[i].buffer.clone());
        Ok(())
    }

    /// Records `pictures` over `back` (a copy destination, left one).
    fn desenha(&mut self, host: &Host, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, pictures: &[Desenho], held: &mut Vec<ID3D12Resource>) -> Result<(), Falha> {
        let (width, height, format) = self.of;
        if self.pipeline.is_none() {
            self.pipeline = Some(ManuallyDrop::new(Pipeline::new(&host.device, format, false).map_err(falha)?));
        }
        let Some(pipeline) = &self.pipeline else { return Ok(()) };
        let mut vertices = Vec::with_capacity(pictures.len() * 4 * VERTEX);
        for d in pictures {
            vertices.extend(quadro((width, height), d));
        }
        let indices: Vec<u8> = [0u32, 1, 2, 0, 2, 3].iter().flat_map(|i| i.to_le_bytes()).collect();
        let vertices = upload(host, &vertices)?;
        let indices = upload(host, &indices)?;
        // SAFETY: an open list; a live back buffer in the state said; our
        // pipeline for its format, our heap, textures at rest and buffers.
        unsafe {
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
            let target = host.rtv(0, Some(back), None);
            list.OMSetRenderTargets(1, Some(&target), false, None);
            list.SetDescriptorHeaps(&[Some((*self.heap).clone())]);
            list.SetGraphicsRootSignature(&pipeline.root);
            list.SetPipelineState(&pipeline.state);
            // (3: the buffer's own values, untouched, whatever its alpha.)
            let constants = [(1.0 / width as f32).to_bits(), (1.0 / height as f32).to_bits(), 3, 0, 0, 0, 0, 0];
            list.SetGraphicsRoot32BitConstants(0, 8, constants.as_ptr().cast(), 0);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.IASetVertexBuffers(0, Some(&[D3D12_VERTEX_BUFFER_VIEW { BufferLocation: vertices.0.GetGPUVirtualAddress(), SizeInBytes: vertices.1, StrideInBytes: VERTEX as u32 }]));
            list.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW { BufferLocation: indices.0.GetGPUVirtualAddress(), SizeInBytes: indices.1, Format: DXGI_FORMAT_R32_UINT }));
            list.RSSetViewports(&[D3D12_VIEWPORT { Width: width as f32, Height: height as f32, MaxDepth: 1.0, ..Default::default() }]);
            list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 }]);
            let start = self.heap.GetGPUDescriptorHandleForHeapStart();
            for (n, d) in pictures.iter().enumerate() {
                let Some(texture) = &self.pictures[d.which] else { continue };
                held.push(texture.clone());
                list.SetGraphicsRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: start.ptr + u64::from(d.which as u32 * self.step) });
                list.DrawIndexedInstanced(6, 1, 0, 4 * n as i32, 0);
            }
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
        }
        held.extend([vertices.0, indices.0]);
        Ok(())
    }
}

/// The four corners of a picture over the whole output, zoomed in about its
/// middle, its colour the alpha.
fn quadro(output: (u32, u32), d: &Desenho) -> Vec<u8> {
    let (x1, y1) = (output.0 as f32, output.1 as f32);
    let half = 0.5 / (1.0 + ZOOM * d.zoom.clamp(0.0, 1.0));
    let room = 0.5 - half;
    let (cx, cy) = (0.5 + d.pan.0.clamp(-1.0, 1.0) * room, 0.5 + d.pan.1.clamp(-1.0, 1.0) * room);
    let (a, b, c, e) = (cx - half, cx + half, cy - half, cy + half);
    let alpha = (d.alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut out = Vec::with_capacity(4 * VERTEX);
    for (x, y, u, v) in [(0.0f32, 0.0f32, a, c), (x1, 0.0, b, c), (x1, y1, b, e), (0.0, y1, a, e)] {
        for f in [x, y, u, v] {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&[alpha; 4]);
    }
    out
}

/// What the overlay does first with each present while the progress is over
/// it: the title's picture in `back` (a copy destination, left one; `size` of
/// `format`) is looked at, kept if it is one to hold, and the held ones are
/// drawn over it while it is black. What the caller keeps until the list ran.
pub(crate) fn record(host: &Host, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, format: DXGI_FORMAT, size: (u32, u32)) -> Vec<ID3D12Resource> {
    let in_phases = crate::prep::in_phases();
    registra(host, list, back, format, size, in_phases, crate::pipeline::left_to_make() > 0)
}

#[allow(clippy::too_many_arguments)]
fn registra(host: &Host, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, format: DXGI_FORMAT, size: (u32, u32), in_phases: bool, waiting: bool) -> Vec<ID3D12Resource> {
    if !ligado() || FORA.load(Ordering::Relaxed) || size.0 < COLUMNS as u32 || size.1 < ROWS as u32 {
        return Vec::new();
    }
    let Some(bytes) = crate::overlay::texel(format).map(|t| t.bytes() as u32) else { return Vec::new() };
    let mut held = Vec::new();
    let mut slot = ESTADO.lock().unwrap_or_else(|e| e.into_inner());
    let of = (size.0, size.1, format);
    let mut work = || -> Result<(), Falha> {
        if slot.as_ref().is_none_or(|g| g.of != of) {
            // Another size or format: what was held is of the old one.
            *slot = None;
            *slot = Some(Guardado::new(&host.device, of, bytes)?);
        }
        let Some(g) = slot.as_mut() else { return Ok(()) };
        let now = Instant::now();
        g.le(now, bytes);
        let keep = g.vigia.guarda(now, in_phases);
        g.colhe(&host.device, list, back, keep, &mut held)?;
        let pictures = g.vigia.mostra(now, in_phases, waiting, super::calm());
        if NO_AR.swap(!pictures.is_empty(), Ordering::AcqRel) != !pictures.is_empty() {
            let shown = !pictures.is_empty();
            tracing::info!(target: "larp_gpu::host", shown, in_phases, waiting, "splash: the game presents black while it waits; its own pictures are over it");
        }
        if !pictures.is_empty() {
            g.desenha(host, list, back, &pictures, &mut held)?;
        }
        Ok(())
    };
    if let Err(why) = work() {
        FORA.store(true, Ordering::Relaxed);
        NO_AR.store(false, Ordering::Release);
        tracing::warn!(target: "larp_gpu::host", "splash: the game's pictures are not held ({why}); what it presents is seen, with the progress over it");
        *slot = None;
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plana(v: f32) -> Amostra {
        Amostra::new(vec![v; ROWS * COLUMNS])
    }

    /// A picture whose light is all on one side.
    fn lado(v: f32, left: bool) -> Amostra {
        Amostra::new((0..ROWS * COLUMNS).map(|i| if (i % COLUMNS < COLUMNS / 2) == left { v * 2.0 } else { 0.0 }).collect())
    }

    /// The title's presents each 16 ms from `from` to `to`, all `a`; what was kept.
    fn passa(v: &mut Vigia, t0: Instant, from: u64, to: u64, a: &Amostra, waiting: bool) -> Vec<usize> {
        let mut kept = Vec::new();
        let mut of = None;
        for ms in (from..to).step_by(16) {
            let now = t0 + Duration::from_millis(ms);
            v.viu(now, a.clone(), of.take());
            of = v.guarda(now, true);
            kept.extend(of);
            v.mostra(now, true, waiting, false);
        }
        if let Some(i) = of {
            v.viu(t0 + Duration::from_millis(to), a.clone(), Some(i));
        }
        kept
    }

    #[test]
    fn guarda_dois_quadros_parados_e_diferentes() {
        let t0 = Instant::now();
        let mut v = Vigia::default();
        // Dark, then a mark on black: nothing to hold.
        assert!(passa(&mut v, t0, 0, 1000, &plana(0.0), true).is_empty());
        assert!(passa(&mut v, t0, 1000, 3000, &plana(0.02), true).is_empty());
        // A picture that stands still: kept, once.
        assert_eq!(passa(&mut v, t0, 3000, 5000, &lado(0.3, true), true), [0]);
        // The same a little lighter: not another.
        assert!(passa(&mut v, t0, 5000, 7000, &lado(0.33, true), true).is_empty());
        assert_eq!(passa(&mut v, t0, 7000, 9000, &lado(0.3, false), true), [1]);
        assert!(passa(&mut v, t0, 9000, 12000, &plana(0.5), true).is_empty(), "two and no more");
    }

    #[test]
    fn nunca_guarda_um_que_escurece_nem_fora_das_fases() {
        let t0 = Instant::now();
        let mut v = Vigia::default();
        for i in 0..100u64 {
            let now = t0 + Duration::from_millis(i * 16);
            v.viu(now, plana(0.6 * (1.0 - i as f32 / 100.0)), None);
            assert_eq!(v.guarda(now, true), None, "{i}");
        }
        // Still long enough, asked for, and already dark in the copy: not kept.
        let mut v = Vigia::default();
        for i in 0..40u64 {
            v.viu(t0 + Duration::from_millis(i * 16), plana(0.4), None);
        }
        assert_eq!(v.guarda(t0 + Duration::from_millis(640), false), None, "not in the phases");
        assert_eq!(v.guarda(t0 + Duration::from_millis(640), true), Some(0));
        v.viu(t0 + Duration::from_millis(700), plana(0.2), Some(0));
        assert!(v.kept[0].is_none());
        assert_eq!(v.asked, [false; 2], "and it may be asked again");
    }

    #[test]
    fn aparece_so_no_preto_com_fila_e_vai_embora() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut v = Vigia::default();
        passa(&mut v, t0, 0, 1000, &lado(0.3, true), true);
        assert!(v.kept[0].is_some() && v.mostra(at(1000), true, true, false).is_empty(), "the game draws: nothing of ours");
        // A moment of black between two of its pictures: nothing.
        passa(&mut v, t0, 1000, 1300, &plana(0.0), true);
        assert_eq!(v.alpha, 0.0);
        // Black that lasts: they come, whole soon.
        passa(&mut v, t0, 1300, 2200, &plana(0.0), true);
        assert_eq!(v.alpha, 1.0);
        // The game draws again: gone in a quarter of a second.
        passa(&mut v, t0, 2200, 2500, &lado(0.3, false), true);
        assert_eq!(v.alpha, 0.0);
        // Black with nothing left to make: the game's black is its own.
        let mut w = Vigia::default();
        passa(&mut w, t0, 0, 1000, &lado(0.3, true), true);
        passa(&mut w, t0, 1000, 4000, &plana(0.0), false);
        assert_eq!(w.alpha, 0.0);
        // Let go while it is black: at most two seconds more.
        let mut w = Vigia::default();
        passa(&mut w, t0, 0, 1000, &lado(0.3, true), true);
        passa(&mut w, t0, 1000, 3000, &plana(0.0), true);
        let mut last = 0;
        for ms in (3000..8000).step_by(16) {
            w.viu(at(ms), plana(0.0), None);
            if !w.mostra(at(ms), false, false, false).is_empty() {
                last = ms;
            }
        }
        assert!((4900..5400).contains(&last), "{last}");
    }

    #[test]
    fn os_dois_se_alternam_sem_salto() {
        let ms = Duration::from_millis;
        let each = EACH.as_millis() as u64;
        let way = GIVES_WAY.as_millis() as u64;
        assert!((8_000..=10_000).contains(&each), "every 8 to 10 s");
        assert!(turnos(ms(0), &[], false).is_empty());
        assert_eq!(turnos(ms(9000), &[1], true), [Desenho { which: 1, alpha: 1.0, zoom: 0.0, pan: (0.0, 0.0) }]);
        let one = |t: u64| turnos(ms(t), &[0], false)[0];
        assert!((one(each - 10).zoom - one(each + 10).zoom).abs() < 0.01 && one(0).zoom == 0.0 && one(2 * each - 10).zoom < 0.01);
        let t = turnos(ms(each / 2), &[0, 1], false);
        assert_eq!((t.len(), t[0].which), (1, 0));
        let t = turnos(ms(each + way / 2), &[0, 1], false);
        assert_eq!((t[0].which, t[0].alpha, t[1].which), (0, 1.0, 1));
        assert!(t[1].alpha > 0.3 && t[1].alpha < 0.7);
        let t = turnos(ms(each + way + 100), &[0, 1], false);
        assert_eq!((t.len(), t[0].which), (1, 1));
        // Never past the zoom's end, nor a jump as one goes under the other.
        let (a, b) = (turnos(ms(each - 1), &[0, 1], false)[0], turnos(ms(each + 1), &[0, 1], false)[0]);
        assert!((a.zoom - b.zoom).abs() < 0.001 && (a.pan.0 - b.pan.0).abs() < 0.001 && (a.pan.1 - b.pan.1).abs() < 0.001, "{a:?} {b:?}");
        for have in [&[0usize][..], &[0, 1]] {
            let all: Vec<Vec<Desenho>> = (0..120_000).step_by(20).map(|t| turnos(ms(t), have, false)).collect();
            assert!(all.iter().flatten().all(|d| (0.0..=1.0).contains(&d.zoom) && d.pan.0.abs() <= 1.0 && d.pan.1.abs() <= 1.0));
            // Frame to frame (20 ms) the window into the picture moves smoothly: no jump.
            for w in all.windows(2) {
                for (p, q) in w[0].iter().zip(&w[1]).filter(|(p, q)| p.which == q.which) {
                    let (wp, wq) = (janela(p), janela(q));
                    assert!(wp.iter().zip(&wq).all(|(x, y)| (x - y).abs() < 0.002), "{p:?} {q:?}");
                }
            }
        }
        // It does move: the window shifts by a visible share over one turn.
        let (w0, w1) = (janela(&one(0)), janela(&one(each)));
        assert!(w0.iter().zip(&w1).any(|(x, y)| (x - y).abs() > 0.04), "{w0:?} {w1:?}");
    }

    /// The part of the picture shown: u and v of its corners, from [`quadro`].
    fn janela(d: &Desenho) -> [f32; 4] {
        let v = quadro((1920, 1080), d);
        let f = |at: usize| f32::from_le_bytes(v[at..at + 4].try_into().unwrap());
        let stride = VERTEX;
        [f(8), f(12), f(2 * stride + 8), f(2 * stride + 12)]
    }

    #[test]
    fn a_luz_de_cada_formato() {
        assert_eq!(luz(DXGI_FORMAT_R8G8B8A8_UNORM, &[255, 255, 255, 0]), 1.0);
        assert_eq!(luz(DXGI_FORMAT_R10G10B10A2_UNORM, &(1023u32 | 1023 << 10 | 1023 << 20).to_le_bytes()), 1.0);
        let one = 0x3c00u16.to_le_bytes();
        assert_eq!(luz(DXGI_FORMAT_R16G16B16A16_FLOAT, &[one[0], one[1], one[0], one[1], one[0], one[1], 0, 0]), 1.0);
        for f in [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT] {
            assert_eq!(luz(f, &[0; 8]), 0.0);
        }
    }

    /// On this machine's card, for each format: a picture of ours presented
    /// with alpha 0 is kept, the black after it has it over it, its values
    /// untouched; with nothing left to make the black is left alone.
    #[test]
    #[ignore = "requires a D3D12 card; no title"]
    fn o_quadro_volta_sobre_o_preto_na_placa() {
        let host = crate::host::host().expect("the host's device");
        let size = (640u32, 360u32);
        for format in [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT] {
            solta();
            FORA.store(false, Ordering::Relaxed);
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(size.0),
                Height: size.1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            let back = made(&host.device, D3D12_HEAP_TYPE_DEFAULT, &desc, D3D12_RESOURCE_STATE_COPY_DEST).unwrap();
            let mut keeps: std::collections::VecDeque<Vec<ID3D12Resource>> = Default::default();
            // One present of `light`: what the overlay leaves in the middle, after the card ran.
            let mut present = |light: f32, waiting: bool| -> [f32; 3] {
                let list = host.new_list().unwrap();
                unsafe {
                    list.list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
                    list.list.ClearRenderTargetView(host.rtv(0, Some(&back), None), &[light, light * 0.5, light * 0.25, 0.0], None);
                    list.list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
                }
                let kept = registra(host, &list.list, &back, format, size, true, waiting);
                unsafe { list.list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]) };
                let read = crate::capture::read_back(&host.device, &list.list, &back);
                unsafe { list.list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]) };
                list.close();
                host.execute(&[&list]);
                keeps.push_back(kept);
                let (buffer, footprint) = read.expect("read back");
                let f = footprint.Footprint;
                let mut data = std::ptr::null_mut();
                std::thread::sleep(Duration::from_millis(16));
                // (What ran is let go, as the host does a few frames later.)
                while keeps.len() > 3 {
                    keeps.pop_front();
                }
                let bytes = crate::overlay::texel(format).unwrap().bytes();
                let p = unsafe {
                    buffer.Map(0, None, Some(&mut data)).unwrap();
                    std::slice::from_raw_parts(data.cast::<u8>().add(f.RowPitch as usize * 180 + 320 * bytes), bytes)
                };
                match format {
                    DXGI_FORMAT_R10G10B10A2_UNORM => {
                        let v = u32::from_le_bytes(p.try_into().unwrap());
                        [v & 1023, v >> 10 & 1023, v >> 20 & 1023].map(|c| c as f32 / 1023.0)
                    }
                    DXGI_FORMAT_R16G16B16A16_FLOAT => [0, 2, 4].map(|i| {
                        let h = u16::from_le_bytes([p[i], p[i + 1]]);
                        if h >> 10 == 0 { 0.0 } else { (1.0 + f32::from(h & 1023) / 1024.0) * 2f32.powi(i32::from(h >> 10 & 31) - 15) }
                    }),
                    _ => [p[0], p[1], p[2]].map(|c| f32::from(c) / 255.0),
                }
            };
            for _ in 0..60 {
                let seen = present(0.8, true);
                assert!((seen[0] - 0.8).abs() < 0.01, "{format:?}: the game's picture as it is: {seen:?}");
            }
            for _ in 0..70 {
                present(0.0, true);
            }
            let seen = present(0.0, true);
            assert!((seen[0] - 0.8).abs() < 0.01 && (seen[1] - 0.4).abs() < 0.01 && (seen[2] - 0.2).abs() < 0.01, "{format:?}: the same values over the black: {seen:?}");
            for _ in 0..30 {
                present(0.8, true);
            }
            assert!(!no_ar(), "{format:?}: the game draws again");
            solta();
            for _ in 0..60 {
                present(0.8, false);
            }
            for _ in 0..60 {
                present(0.0, false);
            }
            assert_eq!(present(0.0, false), [0.0; 3], "{format:?}: nothing left to make: the game's black");
        }
        solta();
    }
}
