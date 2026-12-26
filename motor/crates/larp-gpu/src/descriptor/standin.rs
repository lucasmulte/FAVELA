//! What a texture view reads while the host has no texture for it.
//!
//! The host's null view reads zeros (`super::host::null_for`), and zeros are
//! not always nothing: in the title's CPU occlusion image they are a wall in
//! front of the camera ([`is_occlusion_image`]), and in a colour texture
//! they are black, or green where the shader unpacks the colour itself
//! ([`Neutral`]). Such a view is made a view of a small texture of the
//! layer's own instead, a stand-in, which lives to the end of the run. The
//! slot is made again by whatever makes a null slot again; nothing is kept
//! for it.
//!
//! When a texture view has no texture here: the title's placed textures and
//! streamed levels are made at the call that writes their view, so it is not
//! while they load, as it was in the old engine. What is left: the host has
//! no memory for the texture or refuses the view; the title released the
//! texture, the slot still names it, and the frames the old one is kept for
//! are over (`crate::texevents::linger`); a streamed texture's slot before
//! its first levels; a texture object the title has written whose copy the
//! next submission makes. The log says how often.
//!
//! Only views that are about to be made null come here: no draw pays for it.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::View;

const BUFFER: u32 = 1;

/// The title's CPU occlusion image (`CS_InitDepthPyramidWithCpuOcclusion3x3`
/// reads it: 128x72 R32_FLOAT, linear depths of about 1 to 2,300). Null, it
/// reads an occluder nearer than anything, and the card's occlusion culling
/// drops most of the scene for that frame: trees, buildings and vehicles
/// gone for a blink. It reads a depth farther than anything instead: no CPU
/// occluders for that frame.
///
/// From this project's old engine (049c761a), which has it from
/// ReVictory-RDNA3 cac3d3c (zeex64; GPL-3.0-or-later), which has it from VIda
/// (Zelbrad/VIda 471c423). As there, the stand-in has the image's size: a
/// read by texel index finds the far depth at every texel.
const OCCLUSION_SIZE: (u64, u32) = (128, 72);
const OCCLUSION_FAR_DEPTH: f32 = 1.0e6;

/// `LARP_OCCLUSION_FAR=0`: the null view, as before.
fn occlusion_far() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_OCCLUSION_FAR").map_or(true, |v| v.trim() != "0"))
}

/// A shader view of a texture as it is judged here.
#[derive(Clone, Copy, Debug, Default)]
struct Asked {
    /// The view's dimension (`D3D12_SRV_DIMENSION`).
    dimension: u32,
    /// The host format it reads its texture as (the texture's own if the
    /// view names none).
    format: u32,
    /// The texture's width and height.
    size: (u64, u32),
    /// The slices a view of an array names.
    slices: u32,
    /// The title's component mapping.
    mapping: u32,
}

impl Asked {
    /// Of `view`; none if it is not a shader view of a texture, or the
    /// title's own null view.
    fn of(view: &View) -> Option<Asked> {
        const TEXTURE2D: u32 = 4;
        let (words, own, size) = match view {
            View::Shader(r, words) if *r != 0 => {
                let this = *r as crate::object::This;
                (words.as_ref().map(|w| &w[..]), crate::resource::title_format(this), crate::resource::extent(this))
            }
            View::Placed(false, resource, desc) if resource[0] != BUFFER && desc[10] | desc[11] != 0 => {
                (Some(&desc[..10]), resource[8], (u64::from(resource[4]) | u64::from(resource[5]) << 32, resource[6]))
            }
            _ => return None,
        };
        let format = words.map(|w| w[0]).filter(|&f| f != 0).unwrap_or(own);
        Some(Asked {
            // (No description: the whole texture, as it is.)
            dimension: words.map_or(TEXTURE2D, |w| w[1]),
            format: crate::resource::pc_format(format),
            size,
            slices: words.map_or(1, |w| w[7]),
            mapping: words.map_or(D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, |w| w[2]),
        })
    }
}

/// Whether the texture of `view` holds what the title wrote, so that its
/// zeros would be a missing texture's and not its contents: one the host
/// neither renders to nor writes, and, of a texture object, one the title
/// has said written (one it has not reads zeros once it is made, too).
fn title_wrote(view: &View) -> bool {
    const TARGET_DEPTH_UNORDERED: u32 = 0x7;
    match view {
        View::Shader(r, _) => {
            let this = *r as crate::object::This;
            crate::resource::title_fills(this) && crate::texevents::object_told(this)
        }
        View::Placed(false, resource, _) => resource[12] & TARGET_DEPTH_UNORDERED == 0,
        _ => false,
    }
}

/// Whether a view is of the CPU occlusion image: a 2D view read as R32_FLOAT
/// of a texture of [`OCCLUSION_SIZE`].
fn is_occlusion_image(asked: &Asked) -> bool {
    asked.dimension == D3D12_SRV_DIMENSION_TEXTURE2D.0 as u32
        && asked.size == OCCLUSION_SIZE
        && asked.format == DXGI_FORMAT_R32_FLOAT.0 as u32
}

/// Makes the slot at `at`, which is about to be made null for `view`, a view
/// of a stand-in. False: the null view is right for it, or no stand-in could
/// be made.
pub(super) fn shown(view: &View, at: D3D12_CPU_DESCRIPTOR_HANDLE) -> bool {
    let Some(asked) = Asked::of(view) else { return false };
    if is_occlusion_image(&asked) {
        return occlusion_far() && far_shown(at);
    }
    neutral() && covered(view).is_some_and(|kind| kind.shown(&asked, at))
}

/// The stand-in that covers `view`, if one does: [`shown`]'s choice
/// before the device is asked, kept apart so it is seen without one.
fn covered(view: &View) -> Option<Neutral> {
    let kind = Neutral::of(&Asked::of(view)?)?;
    wrote_enough(kind, view).then_some(kind)
}

/// Whether a view's zeros would be a missing texture's and not its
/// contents, for a stand-in of `kind`: [`title_wrote`], except that a
/// palette ([`Neutral::D1`]) is not asked whether its write was told.
/// A palette's zeros are never its contents — they are black houses —
/// and the telling is the tracker's word for a write it can have missed
/// the way it missed the texture itself; that the host neither renders
/// to nor writes the texture is still asked, as there.
fn wrote_enough(kind: Neutral, view: &View) -> bool {
    match (kind, view) {
        (Neutral::D1, View::Shader(r, _)) => {
            crate::resource::title_fills(*r as crate::object::This)
        }
        _ => title_wrote(view),
    }
}

/// The stand-ins of colour textures, one for each kind of view: gray, half
/// of what a palette or a material could be.
///
/// A null view made far houses black (their colour is multiplied by a texel
/// of a 1D palette) and trees lime green (zeros through the title's own
/// unpacking of colour). Not for a view of one channel (a mask), of 16 bits
/// a channel or more (data), of integers, of signed values (zero is their
/// middle) or of depth, nor for 3D textures (grids of lights and fires,
/// where zero is nothing here): they keep the null view. A 1D view is
/// the palette itself, not a mask: it is covered in any format a palette
/// is held in ([`palette_format`]), and without being asked whether its
/// write was told ([`wrote_enough`]).
///
/// From this project's old engine (94e0df2f, a41ce482, 8fdf4fe6 and the
/// slices), which has the array's slices and the formats from VIctory-xmem
/// ec05865 (deebsy; GPL-3.0) and the released textures from its 1363fc1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Neutral {
    /// As wide as a 1D texture can be: a palette is read by an integer index,
    /// and past a texture's end such a read gives zero.
    D1,
    /// A texel.
    D2,
    /// [`SLICES`] slices of a texel: a slice the stand-in lacks reads zero.
    D2Array,
    /// Six slices of a texel, white: the cubes of the title's lights are
    /// multiplied into the light, and white is what the title itself gives a
    /// light without one. Not for high dynamic range (a probe's reflection).
    Cube,
}

/// More than any array the title has shown.
const SLICES: u16 = 256;

/// `LARP_NEUTRAL=0`: null views, as before.
fn neutral() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_NEUTRAL").map_or(true, |v| v.trim() != "0"))
}

/// The channels a colour format holds (red, green, blue, alpha), and whether
/// it is of high dynamic range; none for a format that is not colour.
fn colour(format: u32) -> Option<([bool; 4], bool)> {
    const RGB: [bool; 4] = [true, true, true, false];
    Some(match format {
        // 10/10/10/2; RGBA8; BC1, BC2, BC3; 5/5/5/1; BGRA8; BC7; 4/4/4/4.
        24 | 28 | 29 | 71 | 72 | 74 | 75 | 77 | 78 | 86 | 87 | 91 | 98 | 99 | 115 => ([true; 4], false),
        // 5/6/5; BGRX8.
        85 | 88 | 93 => (RGB, false),
        // 11/11/10 float; shared exponent; BC6H.
        26 | 67 | 95 | 96 => (RGB, true),
        // BC5: a normal map's x and y, whose middle is gray.
        83 => ([true, true, false, false], false),
        _ => return None,
    })
}

/// D3D12's component mapping for a stand-in whose four channels hold the
/// same value, read by a view of a texture that holds the channels `holds`
/// through the title's `mapping`: the channels the format holds read the
/// stand-in, the others zero, as the texture would; alpha reads zero where
/// the format holds it (what the null view read: a surface with an alpha
/// test stays out until its texture is there, and no gray card is drawn
/// where leaves will be), else one.
fn component_mapping(holds: [bool; 4], mapping: u32) -> u32 {
    const ZERO: u32 = 4;
    const ONE: u32 = 5;
    const SET: u32 = 1 << 12;
    let own = [
        if holds[0] { 0 } else { ZERO },
        if holds[1] { 1 } else { ZERO },
        if holds[2] { 2 } else { ZERO },
        if holds[3] { ZERO } else { ONE },
    ];
    let mapping = if mapping & SET != 0 { mapping } else { D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING };
    (0..4).fold(SET, |to, i| {
        let from = mapping >> (3 * i) & 7;
        to | own.get(from as usize).copied().unwrap_or(from) << (3 * i)
    })
}

/// Whether a format can hold a palette: a colour format, or a colour
/// carrier of one or two channels — a weight (R8, R16: float, unorm,
/// snorm), a pair (R8G8), a float (R32), a block of one channel (BC4).
/// Not integers (an index table's zeros are its own), not depth, not
/// data of several channels.
fn palette_format(format: u32) -> bool {
    colour(format).is_some() || matches!(format, 41 | 49 | 54 | 56 | 58 | 61 | 63 | 80 | 81)
}

impl Neutral {
    const ALL: [Neutral; 4] = [Neutral::D1, Neutral::D2, Neutral::D2Array, Neutral::Cube];

    /// The stand-in for a view; none: its null view.
    fn of(asked: &Asked) -> Option<Neutral> {
        let dimension = D3D12_SRV_DIMENSION(asked.dimension as i32);
        // A 1D texture is a palette: in one channel, in half floats, in
        // a block of one channel it is a palette still, and a null one
        // is black houses. The formats `colour` refuses are refused as
        // 2D masks and data; a palette is neither.
        if matches!(dimension, D3D12_SRV_DIMENSION_TEXTURE1D | D3D12_SRV_DIMENSION_TEXTURE1DARRAY) {
            return palette_format(asked.format).then_some(Neutral::D1);
        }
        let (_, high) = colour(asked.format)?;
        match dimension {
            D3D12_SRV_DIMENSION_TEXTURE2D => Some(Neutral::D2),
            D3D12_SRV_DIMENSION_TEXTURE2DARRAY => Some(Neutral::D2Array),
            D3D12_SRV_DIMENSION_TEXTURECUBE | D3D12_SRV_DIMENSION_TEXTURECUBEARRAY if !high => Some(Neutral::Cube),
            _ => None,
        }
    }

    fn texture(self) -> D3D12_RESOURCE_DESC {
        let (dimension, width, slices) = match self {
            Neutral::D1 => (D3D12_RESOURCE_DIMENSION_TEXTURE1D, D3D12_REQ_TEXTURE1D_U_DIMENSION, 1),
            Neutral::D2 => (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 1, 1),
            Neutral::D2Array => (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 1, SLICES),
            Neutral::Cube => (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 1, 6),
        };
        texture(dimension, (u64::from(width), 1), slices, DXGI_FORMAT_R8G8B8A8_UNORM)
    }

    fn texel(self) -> u32 {
        if self == Neutral::Cube { 0xffff_ffff } else { 0x8080_8080 }
    }

    /// The view of it for `asked`.
    fn view(self, asked: &Asked) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
        let dimension = D3D12_SRV_DIMENSION(asked.dimension as i32);
        let of = match dimension {
            D3D12_SRV_DIMENSION_TEXTURE1D => {
                D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture1D: D3D12_TEX1D_SRV { MipLevels: 1, ..Default::default() } }
            }
            D3D12_SRV_DIMENSION_TEXTURE1DARRAY => D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture1DArray: D3D12_TEX1D_ARRAY_SRV { MipLevels: 1, ArraySize: 1, ..Default::default() },
            },
            D3D12_SRV_DIMENSION_TEXTURE2DARRAY => D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2DArray: D3D12_TEX2D_ARRAY_SRV {
                    MipLevels: 1,
                    ArraySize: asked.slices.clamp(1, u32::from(SLICES)),
                    ..Default::default()
                },
            },
            D3D12_SRV_DIMENSION_TEXTURECUBE => D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                TextureCube: D3D12_TEXCUBE_SRV { MipLevels: 1, ..Default::default() },
            },
            D3D12_SRV_DIMENSION_TEXTURECUBEARRAY => D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                TextureCubeArray: D3D12_TEXCUBE_ARRAY_SRV { MipLevels: 1, NumCubes: 1, ..Default::default() },
            },
            _ => D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
        };
        // (A palette's and a light's alpha are read as they are.)
        let mapping = match (self, colour(asked.format)) {
            (Neutral::D2 | Neutral::D2Array, Some((holds, _))) => component_mapping(holds, asked.mapping),
            _ => D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        };
        D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ViewDimension: dimension,
            Shader4ComponentMapping: mapping,
            Anonymous: of,
        }
    }

    /// Makes the slot at `at` a view of it.
    fn shown(self, asked: &Asked, at: D3D12_CPU_DESCRIPTOR_HANDLE) -> bool {
        static MADE: [OnceLock<Option<ID3D12Resource>>; Neutral::ALL.len()] =
            [const { OnceLock::new() }; Neutral::ALL.len()];
        static TIMES: [AtomicU64; Neutral::ALL.len()] = [const { AtomicU64::new(0) }; Neutral::ALL.len()];
        let Some(host) = crate::host::host() else { return false };
        let made = MADE[self as usize].get_or_init(|| made(&host.device, &self.texture(), self.texel()));
        let Some(texture) = made else { return false };
        let times = TIMES[self as usize].fetch_add(1, Relaxed) + 1;
        if times.is_power_of_two() {
            tracing::info!(
                kind = ?self,
                times,
                format = asked.format,
                size = format_args!("{}x{}", asked.size.0, asked.size.1),
                "colour textures: a slot has no host texture, its view reads a gray one (a light's cube: white), not zeros \
                 (LARP_NEUTRAL; said at 1, 2, 4, ... such views of each kind)"
            );
        }
        // SAFETY: a slot of our heap and a texture that lives to the end of the run.
        unsafe { host.device.CreateShaderResourceView(texture, Some(&self.view(asked)), at) };
        crate::shows::wrote(at, Some(texture), "as a neutral texture");
        true
    }
}

/// [`shown`] of the CPU occlusion image.
fn far_shown(at: D3D12_CPU_DESCRIPTOR_HANDLE) -> bool {
    static FAR: OnceLock<Option<ID3D12Resource>> = OnceLock::new();
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let Some(host) = crate::host::host() else { return false };
    let Some(texture) = FAR.get_or_init(|| made(&host.device, &far_texture(), OCCLUSION_FAR_DEPTH.to_bits())) else {
        return false;
    };
    let times = TIMES.fetch_add(1, Relaxed) + 1;
    if times.is_power_of_two() {
        tracing::info!(
            times,
            "occlusion image: the title's CPU occlusion image has no host texture yet, its view reads a far depth, not \
             zeros, which hide the scene (LARP_OCCLUSION_FAR; said at 1, 2, 4, ... such views)"
        );
    }
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_FLOAT,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
    };
    // SAFETY: a slot of our heap and a texture that lives to the end of the run.
    unsafe { host.device.CreateShaderResourceView(texture, Some(&desc), at) };
    crate::shows::wrote(at, Some(texture), "as the far occlusion image");
    true
}

fn far_texture() -> D3D12_RESOURCE_DESC {
    texture(D3D12_RESOURCE_DIMENSION_TEXTURE2D, OCCLUSION_SIZE, 1, DXGI_FORMAT_R32_FLOAT)
}

/// A texture of one level.
fn texture(
    dimension: D3D12_RESOURCE_DIMENSION,
    (width, height): (u64, u32),
    slices: u16,
    format: DXGI_FORMAT,
) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: dimension,
        Width: width,
        Height: height,
        DepthOrArraySize: slices,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    }
}

/// The texture `desc` (one level, 32 bits a texel) with every texel `texel`,
/// in the common state, which every queue reads textures in as it is. Filled
/// on a copy queue of its own, which this waits for: once in a run for each
/// stand-in. None if the host refuses any of it.
fn made(device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC, texel: u32) -> Option<ID3D12Resource> {
    // (A buffer's row starts on 256 bytes and a slice on 512.)
    let pitch = (4 * desc.Width).next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
    let slices = desc.DepthOrArraySize;
    // Every slice is filled from the same bytes.
    let bytes = pitch * u64::from(desc.Height);
    let buffer = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let create = |heap, desc: &D3D12_RESOURCE_DESC, state| {
        let mut made: Option<ID3D12Resource> = None;
        let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
        // SAFETY: plain creation from live descriptions.
        unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) }.ok()?;
        made
    };
    let made = create(D3D12_HEAP_TYPE_DEFAULT, desc, D3D12_RESOURCE_STATE_COMMON)?;
    let from = create(D3D12_HEAP_TYPE_UPLOAD, &buffer, D3D12_RESOURCE_STATE_GENERIC_READ)?;
    // SAFETY: the mapping of a buffer of `bytes` bytes; what the list names lives until the wait at its end is over.
    unsafe {
        let mut data = std::ptr::null_mut();
        from.Map(0, None, Some(&mut data)).ok()?;
        std::slice::from_raw_parts_mut(data.cast::<u32>(), bytes as usize / 4).fill(texel);
        from.Unmap(0, None);
        let kind = D3D12_COMMAND_LIST_TYPE_COPY;
        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).ok()?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).ok()?;
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None).ok()?;
        for slice in 0..u32::from(slices) {
            // (The locations borrow the resources: no reference is taken.)
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&made),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: slice },
            };
            let source = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&from),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: desc.Format,
                            Width: desc.Width as u32,
                            Height: desc.Height,
                            Depth: 1,
                            RowPitch: pitch as u32,
                        },
                    },
                },
            };
            list.CopyTextureRegion(&to, 0, 0, 0, &source, None);
        }
        list.Close().ok()?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
        queue.ExecuteCommandLists(&[Some(windows::core::Interface::cast(&list).ok()?)]);
        queue.Signal(&fence, 1).ok()?;
        // (With no event the call returns when the fence has the value.)
        fence.SetEventOnCompletion(1, Default::default()).ok()?;
    }
    Some(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A placed shader view of a texture (`size`, `format`, `flags`) read as
    /// `view_format` in `dimension`.
    fn placed(size: (u32, u32), format: u32, flags: u32, dimension: u32, view_format: u32) -> View {
        let mut resource = [0u32; 14];
        (resource[0], resource[4], resource[6], resource[8], resource[12]) = (3, size.0, size.1, format, flags);
        let mut desc = [0u32; 16];
        (desc[0], desc[1], desc[2]) = (view_format, dimension, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING);
        (desc[5], desc[10]) = (1, 0x10000);
        View::Placed(false, resource, desc)
    }

    fn occlusion(view: &View) -> bool {
        Asked::of(view).is_some_and(|a| is_occlusion_image(&a))
    }

    #[test]
    fn the_occlusion_image_is_told_by_size_and_format() {
        assert!(occlusion(&placed((128, 72), 41, 0, 4, 41)));
        // A view that names no format reads the texture's own.
        assert!(occlusion(&placed((128, 72), 41, 0, 4, 0)));
        assert!(occlusion(&placed((128, 72), 39, 0, 4, 41)));
        // Another size, format or dimension.
        assert!(!occlusion(&placed((128, 128), 41, 0, 4, 41)));
        assert!(!occlusion(&placed((128, 72), 28, 0, 4, 28)));
        assert!(!occlusion(&placed((128, 72), 41, 0, 5, 41)));
        // The title's own null views, and views that write.
        assert!(!occlusion(&View::Shader(0, None)));
        let View::Placed(_, resource, mut desc) = placed((128, 72), 41, 0, 4, 41) else { unreachable!() };
        assert!(!occlusion(&View::Placed(true, resource, desc)));
        desc[10] = 0;
        assert!(!occlusion(&View::Placed(false, resource, desc)));
    }

    fn stand_in(view: &View) -> Option<Neutral> {
        covered(view)
    }

    #[test]
    fn colour_textures_the_title_fills_have_a_stand_in() {
        let of = |dimension, format| stand_in(&placed((256, 256), format, 0, dimension, format));
        assert_eq!(of(2, 28), Some(Neutral::D1));
        assert_eq!(of(3, 28), Some(Neutral::D1));
        assert_eq!(of(4, 98), Some(Neutral::D2));
        assert_eq!(of(5, 71), Some(Neutral::D2Array));
        assert_eq!(of(9, 77), Some(Neutral::Cube));
        assert_eq!(of(10, 77), Some(Neutral::Cube));
        // 3D textures, several samples, buffers; probes.
        for dimension in [1, 6, 7, 8] {
            assert_eq!(of(dimension, 28), None, "{dimension}");
        }
        assert_eq!(of(9, 95), None);
        // Masks (R8, BC4), depth and data of 16 and 32 bits, integers, signed.
        for format in [61, 80, 41, 55, 46, 10, 2, 16, 30, 42, 57, 31, 84, 0] {
            assert_eq!(of(4, format), None, "{format}");
        }
        // Textures the host renders to or writes.
        for flags in [1, 2, 4] {
            assert_eq!(stand_in(&placed((256, 256), 28, flags, 4, 28)), None);
        }
        // Views that write, and the title's own null.
        let View::Placed(_, resource, desc) = placed((256, 256), 28, 0, 4, 28) else { unreachable!() };
        assert_eq!(stand_in(&View::Placed(true, resource, desc)), None);
        assert_eq!(stand_in(&View::Shader(0, None)), None);
    }

    #[test]
    fn a_palette_is_covered_in_a_palette_s_formats() {
        let of = |dimension, format| stand_in(&placed((256, 1), format, 0, dimension, format));
        // A palette in one channel (unorm, snorm), in a pair, in half
        // and full floats, in a block of one channel: covered, as a 1D
        // view and as a 1D array. (Before, only the colour formats were:
        // a palette in one of these read zeros, and far houses were black.)
        for format in [61, 63, 49, 54, 56, 58, 41, 80, 81] {
            assert_eq!(of(2, format), Some(Neutral::D1), "{format}");
            assert_eq!(of(3, format), Some(Neutral::D1), "{format}");
        }
        // The same formats as 2D views keep the null view: masks and data.
        for format in [61, 80, 41] {
            assert_eq!(of(4, format), None, "{format}");
        }
        // Integers, several channels and the unknown are not palettes,
        // in 1D either.
        for format in [62, 64, 42, 43, 2, 10, 0] {
            assert_eq!(of(2, format), None, "{format}");
        }
    }

    #[test]
    fn a_stand_in_reads_as_the_texture_s_format_would() {
        let default = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
        let sources = |m: u32| [0, 3, 6, 9].map(|i| m >> i & 7);
        assert_eq!(sources(default), [0, 1, 2, 3]);
        let (rgba, rgb, rg) = (colour(98).unwrap().0, colour(95).unwrap().0, colour(83).unwrap().0);
        assert_eq!(sources(component_mapping(rgba, default)), [0, 1, 2, 4]);
        assert_eq!(sources(component_mapping(rgb, default)), [0, 1, 2, 5]);
        assert_eq!(sources(component_mapping(rg, default)), [0, 1, 4, 5]);
        // Through a mapping of the title's: alpha, red, one, zero.
        let titles = 3 | 5 << 6 | 4 << 9 | 1 << 12;
        assert_eq!(sources(component_mapping(rgba, titles)), [4, 0, 5, 4]);
        // None given: the default.
        assert_eq!(component_mapping(rgba, 0), component_mapping(rgba, default));
        assert_ne!(component_mapping(rgba, 0) & 1 << 12, 0);
    }

    /// The first and the last texel of slice `slice` of `texture`.
    fn texels(device: &ID3D12Device, texture: &ID3D12Resource, slice: u32) -> [u32; 2] {
        // SAFETY: plain creation and recording, waited for before what it names goes.
        unsafe {
            let desc = texture.GetDesc();
            let pitch = (4 * desc.Width).next_multiple_of(256);
            let buffer = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: pitch * u64::from(desc.Height),
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            let mut to: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &buffer, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut to)
                .unwrap();
            let to = to.unwrap();
            let kind = D3D12_COMMAND_LIST_TYPE_COPY;
            let queue: ID3D12CommandQueue =
                device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).unwrap();
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None).unwrap();
            let source = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(texture),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: slice },
            };
            let into = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&to),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: desc.Format,
                            Width: desc.Width as u32,
                            Height: desc.Height,
                            Depth: 1,
                            RowPitch: pitch as u32,
                        },
                    },
                },
            };
            list.CopyTextureRegion(&into, 0, 0, 0, &source, None);
            list.Close().unwrap();
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.ExecuteCommandLists(&[Some(list.into())]);
            queue.Signal(&fence, 1).unwrap();
            fence.SetEventOnCompletion(1, Default::default()).unwrap();
            let mut data = std::ptr::null_mut();
            to.Map(0, None, Some(&mut data)).unwrap();
            let row = pitch * u64::from(desc.Height - 1);
            let at = |byte: u64| data.cast::<u8>().add(byte as usize).cast::<u32>().read();
            [at(0), at(row + 4 * (desc.Width - 1))]
        }
    }

    #[test]
    #[ignore = "requires a D3D12 card; no title"]
    fn the_stand_ins_hold_their_texels() {
        let device = &crate::host::host().expect("the host's device").device;
        let far = OCCLUSION_FAR_DEPTH.to_bits();
        let texture = made(device, &far_texture(), far).expect("the far occlusion image");
        assert_eq!(texels(device, &texture, 0), [far; 2]);
        for kind in Neutral::ALL {
            let desc = kind.texture();
            let texture = made(device, &desc, kind.texel()).expect("a neutral texture");
            for slice in [0, u32::from(desc.DepthOrArraySize) - 1] {
                assert_eq!(texels(device, &texture, slice), [kind.texel(); 2], "{kind:?} slice {slice}");
            }
        }
    }

    /// Each view of a stand-in is one the host makes: a refused description
    /// removes the device.
    #[test]
    #[ignore = "requires a D3D12 card; no title"]
    fn the_host_makes_their_views() {
        let device = &crate::host::host().expect("the host's device").device;
        let desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: 1,
            ..Default::default()
        };
        // SAFETY: plain creation; the heap lives through the views' making.
        let heap: ID3D12DescriptorHeap = unsafe { device.CreateDescriptorHeap(&desc) }.unwrap();
        let at = unsafe { heap.GetCPUDescriptorHandleForHeapStart() };
        for dimension in [2, 3, 4, 5, 9, 10] {
            for slices in [0, 6, u32::MAX] {
                let asked = Asked { dimension, format: 98, size: (64, 64), slices, mapping: 0 };
                assert!(Neutral::of(&asked).unwrap().shown(&asked, at), "{dimension}");
            }
        }
        assert!(far_shown(at));
        // SAFETY: a plain query.
        unsafe { device.GetDeviceRemovedReason() }.unwrap();
    }
}
