//! Our own interface as a layer of its own for NVIDIA's frame generation
//! (`LARP_SL_UI_LAYER`).
//!
//! DLSS-G moves the picture it is given. Whatever of ours is drawn over the
//! frame (the achievement notice sliding in, F10, F9, the mods window) moves
//! with it, and the generated frames deform it. Streamline's way to keep
//! it out is the guide's (`ProgrammingGuideDLSS_G.md`, 5.1 and 6.6):
//!
//! * `kBufferTypeUIColorAndAlpha` (23): a texture of the back buffer's size
//!   with the interface alone, its colour **premultiplied by alpha**, alpha 0
//!   where there is no interface, so that `final = ui.rgb + (1 - ui.alpha) *
//!   hudless.rgb`; in the colour space of the back buffer; its alpha with
//!   enough precision (not `R10G10B10A2`);
//! * the colour without the interface (`kBufferTypeHUDLessColor`) next to
//!   it, which `crate::hudless` takes;
//! * `enableUserInterfaceRecomposition` in the options, so that the scene and
//!   the interface are moved apart and put together after.
//!
//! The layer is drawn by the same code that draws the interface over the
//! back buffer (`crate::overlay::record`, `crate::menu::draw`: the same
//! triangles, the notice at the same pose), a second time into a texture of
//! its own cleared first: the thread is in a *pass* ([`in_pass`]) meanwhile,
//! which gives those pipelines the alpha-keeping blend and the colours of the
//! back buffer. Format: `R8G8B8A8_UNORM` for the eight-bit and SDR ten-bit
//! back buffers; `R16G16B16A16_UNORM` over HDR10, with the PQ values of the
//! menu's shader; none over scRGB (DLSS-G does not run on it, the guide's 12).
//!
//! Only while something of ours is on screen and Streamline's generation is
//! asked for ([`engaged`]): else nothing is made or told, and the tags are
//! those of before. The texture is made at the first such frame, in a ring of
//! [`RING`] for the lists in flight, and let go after [`IDLE`] presents
//! without it or when the back buffer's size or format changes.

use std::cell::Cell;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::host::{Host, transition};

/// `LARP_SL_UI_LAYER=1`: on. Off by default (20/12, seen in the game: delivered
/// as the guide says, DLSS-G still bends what moves). Read once.
pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        larp_core::switch::on("LARP_SL_UI_LAYER")
    })
}

/// Whether the layer is asked for now: Streamline's generation is in use and
/// something of ours is on screen (the preparation's card has a present of its
/// own and no layer).
pub(crate) fn engaged() -> bool {
    enabled() && crate::slfg::live() && crate::dlssfg::asked_any() && crate::overlay::ours_shown() && !crate::splash::card_up()
}

thread_local! {
    /// The back buffer's format while the layer's pass is recorded.
    static PASS: Cell<Option<DXGI_FORMAT>> = const { Cell::new(None) };
}

/// The thread is recording the layer's pass.
pub(crate) fn in_pass() -> bool {
    PASS.with(|p| p.get().is_some())
}

/// The format of the back buffer the layer's pass belongs to: its colours
/// (linear, PQ) are those of it.
pub(crate) fn pass_back_format() -> Option<DXGI_FORMAT> {
    PASS.with(Cell::get)
}

struct Pass;

impl Pass {
    fn enter(back: DXGI_FORMAT) -> Pass {
        PASS.with(|p| p.set(Some(back)));
        Pass
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        PASS.with(|p| p.set(None));
    }
}

/// The layer's texture format for a back buffer of `back` (and whether it
/// is HDR10), none where DLSS-G has no use for one.
pub(crate) fn layer_format(back: DXGI_FORMAT, hdr10: bool) -> Option<DXGI_FORMAT> {
    match back {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM => Some(DXGI_FORMAT_R8G8B8A8_UNORM),
        DXGI_FORMAT_R10G10B10A2_UNORM if hdr10 => Some(DXGI_FORMAT_R16G16B16A16_UNORM),
        DXGI_FORMAT_R10G10B10A2_UNORM => Some(DXGI_FORMAT_R8G8B8A8_UNORM),
        _ => None,
    }
}

/// Textures in the ring: the list of a frame still running may read its own.
const RING: usize = 3;
/// Presents without the layer after which its textures are let go.
const IDLE: u32 = 300;

struct Ring {
    size: [u32; 2],
    format: DXGI_FORMAT,
    textures: Vec<ID3D12Resource>,
    next: usize,
}

static STATE: Mutex<Option<Ring>> = Mutex::new(None);
static IDLE_PRESENTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A texture for the layer, in the copy-destination state and cleared where
/// the caller records it.
fn texture(device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> Option<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..Default::default()
    };
    let clear = D3D12_CLEAR_VALUE { Format: format, Anonymous: D3D12_CLEAR_VALUE_0 { Color: [0.0; 4] } };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation; the out pointer is ours.
    unsafe {
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, Some(&clear), &mut made)
    }
    .ok()?;
    made
}

/// What a recorded layer gives the caller.
pub(crate) struct Recorded {
    /// The layer, in the copy-destination state (`slfg::Ui::texture`).
    pub texture: ID3D12Resource,
    /// What the list reads, to be kept until it has run: the interface's
    /// buffers, and the textures of a layer of another size let go.
    pub kept: Vec<ID3D12Resource>,
}

/// The next texture of the ring for `size` and `format`, and the old ones if
/// they were of another.
fn next(device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> Option<(ID3D12Resource, Vec<ID3D12Resource>)> {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let mut let_go = Vec::new();
    if state.as_ref().is_some_and(|r| r.size != size || r.format != format) {
        let_go = state.take().map(|r| r.textures).unwrap_or_default();
    }
    if state.is_none() {
        let textures: Option<Vec<_>> = (0..RING).map(|_| texture(device, size, format)).collect();
        *state = Some(Ring { size, format, textures: textures?, next: 0 });
        tracing::info!(
            target: "larp_gpu::host",
            "Streamline: UI layer textures made ({}x{}, format {}, {RING} of them, for the frames in flight)",
            size[0],
            size[1],
            format.0
        );
    }
    let ring = state.as_mut()?;
    let texture = ring.textures[ring.next % RING].clone();
    ring.next = ring.next.wrapping_add(1);
    Some((texture, let_go))
}

/// Records into `list` (open, the present's) our interface alone for a back
/// buffer of `back_format` and `size`: the layer cleared, then what
/// `crate::overlay::record` draws over the back buffer. `None` where the
/// format has no layer, the texture cannot be made, or nothing of ours was
/// drawn.
pub(crate) fn record(host: &Host, list: &ID3D12GraphicsCommandList, back_format: DXGI_FORMAT, size: [u32; 2]) -> Option<Recorded> {
    IDLE_PRESENTS.store(0, std::sync::atomic::Ordering::Relaxed);
    let Some(format) = layer_format(back_format, back_format == DXGI_FORMAT_R10G10B10A2_UNORM && crate::hdr::hdr_active()) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::info!(
                target: "larp_gpu::host",
                "Streamline: no UI layer for a back buffer of format {} (scRGB or another: DLSS-G does not run on it); our interface stays in the picture",
                back_format.0
            );
        });
        return None;
    };
    let (texture, mut kept) = next(&host.device, size, format)?;
    // SAFETY: an open list; the texture is ours, rests in the copy-destination
    // state and goes back to it; the view is made for the clear.
    unsafe {
        list.ResourceBarrier(&[transition(&texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
        let target = host.rtv(0, Some(&texture), None);
        list.ClearRenderTargetView(target, &[0.0; 4], None);
        list.ResourceBarrier(&[transition(&texture, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
    }
    let drawn = {
        let _pass = Pass::enter(back_format);
        crate::overlay::record(host, list, &texture, format, size[0], size[1])
    };
    kept.extend(drawn?);
    kept.push(texture.clone());
    Some(Recorded { texture, kept })
}

/// At a present without the layer: its textures are let go after a while.
/// What the lists in flight read is held by the host until they have run.
pub(crate) fn idle() {
    use std::sync::atomic::Ordering::Relaxed;
    if IDLE_PRESENTS.fetch_add(1, Relaxed) + 1 != IDLE {
        return;
    }
    let ring = STATE.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(ring) = ring {
        tracing::info!(target: "larp_gpu::host", "Streamline: UI layer textures let go (nothing of ours on screen for {IDLE} presents)");
        crate::host::retire_submitted(ring.textures);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layer_has_a_format_where_dlss_g_runs() {
        assert_eq!(layer_format(DXGI_FORMAT_R8G8B8A8_UNORM, false), Some(DXGI_FORMAT_R8G8B8A8_UNORM));
        assert_eq!(layer_format(DXGI_FORMAT_B8G8R8A8_UNORM, false), Some(DXGI_FORMAT_R8G8B8A8_UNORM));
        // Not R10G10B10A2 itself: its alpha has two bits (the guide's 12).
        assert_eq!(layer_format(DXGI_FORMAT_R10G10B10A2_UNORM, false), Some(DXGI_FORMAT_R8G8B8A8_UNORM));
        assert_eq!(layer_format(DXGI_FORMAT_R10G10B10A2_UNORM, true), Some(DXGI_FORMAT_R16G16B16A16_UNORM));
        // scRGB: DLSS-G does not support it.
        assert_eq!(layer_format(DXGI_FORMAT_R16G16B16A16_FLOAT, false), None);
    }

    #[test]
    fn a_pass_is_on_the_thread_that_enters_it_and_ends_with_it() {
        assert!(!in_pass());
        {
            let _pass = Pass::enter(DXGI_FORMAT_R10G10B10A2_UNORM);
            assert!(in_pass());
            assert_eq!(pass_back_format(), Some(DXGI_FORMAT_R10G10B10A2_UNORM));
            std::thread::spawn(|| assert!(!in_pass())).join().unwrap();
        }
        assert!(!in_pass());
    }
}
