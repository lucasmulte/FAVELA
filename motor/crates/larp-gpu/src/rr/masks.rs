//! FAVELA: `LARP_DLSS_MASK_COMBINE` (off): the title's transparency mask
//! joined to the mask Ray Reconstruction is given.
//!
//! The title's upscaler dispatch names two masks: the reactive one (offset
//! 0xD8 of its description) and the one of transparency and composition
//! (0x108). DLSS has one input for both, the bias to the current colour, and
//! the second was left out: glass, whose own mask it is, was given to Ray
//! Reconstruction as if it were the wall behind it. With the switch on a pass
//! of ours writes the greater of the two for each pixel, and that is given.
//! Super Resolution's inputs stay what they were.
//!
//! From skuza-oss/vodka 2d46a581 and 72a165b4 (GPL-3.0; Finesse9x, larpcity/larp
//! #4265; recompdev/tequila 531b151). There the masks are inputs of the
//! guides' conversion; here a pass of its own after it, so the conversion's
//! program is the same with the switch off.

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::convert::create_texture;
use super::pass::Pass;
use crate::host::HostList;

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8_UNORM;

// (`saturate` takes a NaN for 0.)
const SOURCE: &str = r#"
cbuffer Constants : register(b0) {
    uint width;
    uint height;
};
Texture2D<float> given_in : register(t0);
Texture2D<float> transparency_in : register(t1);
RWTexture2D<unorm float> mask_out : register(u0);

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x < width && id.y < height) {
        mask_out[id.xy] = max(saturate(given_in[id.xy]), saturate(transparency_in[id.xy]));
    }
}
"#;

fn pass(device: &ID3D12Device) -> Result<Pass, String> {
    Pass::new(device, SOURCE, windows::core::s!("main"), [2, 1])
}

/// `LARP_DLSS_MASK_COMBINE`. Read once.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_DLSS_MASK_COMBINE");
        tracing::info!(
            target: "larp_gpu::host",
            "Ray Reconstruction: the title's transparency mask is {} (LARP_DLSS_MASK_COMBINE)",
            if on { "joined to the mask it is given" } else { "left out" }
        );
        on
    })
}

/// The format to read a mask of `desc` with at render size `render`: a
/// weight of one channel, whole at that size.
fn format(desc: &D3D12_RESOURCE_DESC, render: [u32; 2]) -> Option<DXGI_FORMAT> {
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.DepthOrArraySize != 1
        || desc.SampleDesc.Count != 1
        || desc.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
        || desc.Width < u64::from(render[0])
        || desc.Height < render[1]
    {
        return None;
    }
    match desc.Format {
        DXGI_FORMAT_R8_TYPELESS | DXGI_FORMAT_R8_UNORM => Some(DXGI_FORMAT_R8_UNORM),
        DXGI_FORMAT_R16_UNORM | DXGI_FORMAT_R16_FLOAT | DXGI_FORMAT_R32_FLOAT => Some(desc.Format),
        _ => None,
    }
}

struct Held(Option<([u32; 2], ID3D12Resource)>);
// SAFETY: a D3D12 resource is free-threaded; reached under `HELD`'s lock.
unsafe impl Send for Held {}
static HELD: Mutex<Held> = Mutex::new(Held(None));

/// The joined mask's texture let go (a list that names it keeps it).
pub(super) fn release() {
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner()).0.take();
    drop(held);
}

/// Records the join of `given`, the mask Ray Reconstruction would have, and
/// the title's `transparency` into `list`, both readable by shaders there.
/// `None`: nothing recorded, and `given` is given as before; a mask that
/// cannot be read is never taken for an empty one.
pub(crate) fn join(list: &HostList, given: &ID3D12Resource, transparency: &ID3D12Resource, render: [u32; 2]) -> Option<ID3D12Resource> {
    match record(list, given, transparency, render) {
        Ok(joined) => Some(joined),
        Err(why) => {
            super::pass::said_once(format!("the title's transparency mask is left out: {why}"));
            None
        }
    }
}

fn record(list: &HostList, given: &ID3D12Resource, transparency: &ID3D12Resource, render: [u32; 2]) -> Result<ID3D12Resource, String> {
    static MADE: OnceLock<Result<Pass, String>> = OnceLock::new();
    let host = crate::host::host().ok_or("host device unavailable")?;
    let read = |texture: &ID3D12Resource, name: &str| {
        // SAFETY: a live texture.
        let desc = unsafe { texture.GetDesc() };
        format(&desc, render).ok_or_else(|| {
            format!("{name} is {}x{} format {} at {}x{}", desc.Width, desc.Height, desc.Format.0, render[0], render[1])
        })
    };
    let formats = [read(given, "the mask given")?, read(transparency, "it")?];
    let pass = MADE.get_or_init(|| pass(&host.device)).as_ref().map_err(String::clone)?;
    let joined = {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        // (The old size's goes first.)
        held.0.take_if(|(size, _)| *size != render);
        match &held.0 {
            Some((_, texture)) => texture.clone(),
            None => {
                let texture = create_texture(&host.device, render, FORMAT).map_err(|e| format!("no texture for the joined mask: {e}"))?;
                held.0.insert((render, texture)).1.clone()
            }
        }
    };
    let mut words = [0; 16];
    words[..2].copy_from_slice(&render);
    pass.record(
        list,
        &host.device,
        &[(Some(given), formats[0]), (Some(transparency), formats[1])],
        &[(Some(&joined), FORMAT)],
        &words,
    )?;
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
        tracing::info!(
            target: "larp_gpu::host",
            ?render,
            "Ray Reconstruction: the title's transparency mask joined to the one given (LARP_DLSS_MASK_COMBINE; said once)"
        );
    }
    Ok(joined)
}

#[cfg(test)]
mod tests {
    use super::super::pass::warp;
    use super::*;

    fn desc() -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 1920,
            Height: 1080,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Format: DXGI_FORMAT_R8_TYPELESS,
            ..Default::default()
        }
    }

    #[test]
    fn a_mask_is_read_only_whole_and_as_one_weight() {
        let read = |d| format(&d, [1920, 1080]);
        assert_eq!(read(desc()), Some(DXGI_FORMAT_R8_UNORM));
        assert_eq!(read(D3D12_RESOURCE_DESC { Format: DXGI_FORMAT_R16_FLOAT, ..desc() }), Some(DXGI_FORMAT_R16_FLOAT));
        for refused in [
            D3D12_RESOURCE_DESC { Width: 1919, ..desc() },
            D3D12_RESOURCE_DESC { Height: 720, ..desc() },
            D3D12_RESOURCE_DESC { DepthOrArraySize: 2, ..desc() },
            D3D12_RESOURCE_DESC { SampleDesc: DXGI_SAMPLE_DESC { Count: 4, Quality: 0 }, ..desc() },
            D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE, ..desc() },
            D3D12_RESOURCE_DESC { Format: DXGI_FORMAT_R8_UINT, ..desc() },
            D3D12_RESOURCE_DESC { Format: DXGI_FORMAT_R8G8B8A8_UNORM, ..desc() },
        ] {
            assert_eq!(read(refused), None);
        }
    }

    #[test]
    fn the_pass_leaves_the_greater_weight_of_each_pixel() {
        let device = warp::device();
        let floats = |v: [f32; 6]| v.into_iter().flat_map(f32::to_le_bytes).collect::<Vec<u8>>();
        let given = (DXGI_FORMAT_R8_UNORM, [6, 1], vec![0, 255, 51, 0, 102, 51]);
        let glass = (DXGI_FORMAT_R32_FLOAT, [6, 1], floats([0.0, 0.2, 1.0, 7.0, -1.0, f32::NAN]));
        // (One pixel past the render size is not written.)
        let before = (FORMAT, [7, 1], vec![9; 7]);
        let mut words = [0; 16];
        words[..2].copy_from_slice(&[6, 1]);
        let out = warp::run(&device, &pass(&device).unwrap(), &[given, glass], &[before], &words);
        assert_eq!(out[0], [0, 255, 255, 255, 102, 51, 9]);
    }
}
