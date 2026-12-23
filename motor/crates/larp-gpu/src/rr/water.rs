//! FAVELA: `LARP_RR_WATER` (off): the water's surface in Ray
//! Reconstruction's guides. The title draws its water after the G-buffer, so
//! a pixel of water has the ground below it in the guides, or nothing, and
//! keeps the noise of its reflections: Ray Reconstruction does not know them
//! for reflections.
//!
//! The title's textures are read right after the dispatch that reads them
//! itself, its water ray prepass: later in the frame their memory may be
//! another texture's and their layout one no shader can read. What it read is
//! kept in two textures of ours, for one conversion:
//! - Each prepass takes a turn, which the card writes beside the water. The
//!   upscaler dispatch takes the newest turn, once, and the shader leaves
//!   water of any other. So lists run in another order than they were
//!   recorded in, or a frame with no conversion, show no water, not old water.
//! - Only the size of the view Ray Reconstruction last had is kept, and none
//!   of a frame where two views of that size have water.
//! - The title prepares water at most once a frame, and only with water in view.
//!
//! Ported from skuza-oss/vodka a7faaf5 `crates/larp-gpu/src/rr/water.rs` and
//! the shader of its `rr/convert.rs` (GPL-3.0; the idea is
//! larp-more-better's water guide). There the water is written by the
//! conversion; here by a pass of its own right after it, so the conversion's
//! program is the same with the switch off.

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::convert;
use super::pass::{Pass, said_once};
use crate::host::HostList;

const SURFACE: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const DEPTH: DXGI_FORMAT = DXGI_FORMAT_R32_FLOAT;
/// The turns the shader tells apart: the two bits of alpha the roughness leaves.
const TURNS: u32 = 4;
/// Where the turn starts in the flags, as in the kept alpha.
const TURN_AT: u32 = 6;

/// The title's water ray prepass, both of its programs.
pub(crate) const PREPASSES: [&str; 2] = ["049459e0c78e0d50", "11276d0c8bbe180a"];

/// `LARP_RR_WATER`. Read once.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_RR_WATER");
        tracing::info!(
            target: "larp_gpu::host",
            "Ray Reconstruction: the water's surface is {} the guides (LARP_RR_WATER)",
            if on { "given in" } else { "left out of" }
        );
        on
    })
}

const CONSTANTS: &str = r#"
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
"#;

/// The copy of what the title's prepass read, its roughness cut to six bits
/// with the turn above them.
const KEEP: &str = r#"
Texture2D<float4> water_in : register(t0);
Texture2D<float> depth_in : register(t1);
RWTexture2D<unorm float4> water_out : register(u0);
RWTexture2D<float> depth_out : register(u1);

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x < width && id.y < height) {
        float4 texel = water_in[id.xy];
        uint gloss = (uint)round(saturate(texel.a) * 255.0) & 63u;
        water_out[id.xy] = float4(texel.rgb, (float)((flags & 192u) | gloss) / 255.0);
        depth_out[id.xy] = depth_in[id.xy];
    }
}
"#;

/// Where water is in front of what the G-buffer holds, its own surface goes
/// to the guides. Water has no colour of its own here: all of its light is
/// reflected or comes from below. The larger depth is the nearer.
const WRITE: &str = r#"
Texture2D<float4> water_in : register(t0);
Texture2D<float> water_depth_in : register(t1);
Texture2D<float> scene_depth_in : register(t2);
RWTexture2D<float4> albedo_out : register(u0);
RWTexture2D<float4> specular_out : register(u1);
RWTexture2D<float4> normals_out : register(u2);
RWTexture2D<float> hit_out : register(u3);

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 pixel = id.xy;
    if (pixel.x >= width || pixel.y >= height) {
        return;
    }
    float4 texel = water_in[pixel];
    uint bits = (uint)round(saturate(texel.a) * 255.0);
    uint gloss = bits & 63u;
    float depth = water_depth_in[pixel];
    float behind = scene_depth_in[pixel];
    bool there = bits >> 6 == flags >> 6 && any(texel.rgb) && gloss != 0u && depth > 0.0 && depth <= 1.0;
    if (!there || !(behind >= 0.0 && depth >= behind * 0.999)) {
        return;
    }
    float3 n = normalize(oct24(texel.rgb));
    float roughness = (float)gloss / 63.0;
    float n_dot_v = nov;
    if (camera != 0) {
        float2 ndc = float2(((float)pixel.x + 0.5) / width * 2.0 - 1.0, 1.0 - ((float)pixel.y + 0.5) / height * 2.0);
        n_dot_v = saturate(dot(n, -normalize(ndc.x / scale_x * right + ndc.y / scale_y * up - back)));
    }
    albedo_out[pixel] = float4(0.0, 0.0, 0.0, 1.0);
    specular_out[pixel] = float4(EnvBRDFApprox2(float3(0.02, 0.02, 0.02), roughness * roughness, n_dot_v), 1.0);
    normals_out[pixel] = float4(n, roughness);
    if ((flags & 1u) != 0u) {
        // That of the ground's reflections, not of these.
        hit_out[pixel] = 0.0;
    }
}
"#;

fn keep_pass(device: &ID3D12Device) -> Result<Pass, String> {
    Pass::new(device, &format!("{CONSTANTS}{KEEP}"), windows::core::s!("main"), [2, 2])
}

fn write_pass(device: &ID3D12Device) -> Result<Pass, String> {
    Pass::new(device, &format!("{CONSTANTS}{}{WRITE}", convert::functions()), windows::core::s!("main"), [3, 4])
}

/// The view the last conversion was for, and which prepass left it water. Frames are those of
/// [`super::now`].
struct Turns {
    view: Option<([u32; 2], u64)>,
    turn: u32,
    /// The turn and its frame.
    left: Option<(u32, u64)>,
    /// The frame in which a second prepass came before the first was taken.
    twice: Option<u64>,
}

impl Turns {
    const fn new() -> Turns {
        Turns { view: None, turn: 0, left: None, twice: None }
    }

    /// Whether water of `size` in frame `now` is for a view Ray Reconstruction has.
    fn wanted(&self, size: [u32; 2], now: u64) -> bool {
        self.view.is_some_and(|(view, frame)| view == size && now.saturating_sub(frame) <= super::fresh_frames())
    }

    /// The turn a prepass in frame `now` keeps its water in; `None` where another did already.
    fn next(&mut self, now: u64) -> Option<u32> {
        if self.left.as_ref().is_some_and(|(_, frame)| *frame == now) {
            self.left = None;
            self.twice = Some(now);
        }
        (self.twice != Some(now)).then(|| {
            self.turn = (self.turn + 1) % TURNS;
            self.turn
        })
    }

    /// An upscaling of a view of `size` in frame `now`: the turn it is to show, and its frame.
    /// Whether or not it shows it, no later one does.
    fn take(&mut self, size: [u32; 2], now: u64) -> Option<(u32, u64)> {
        let same = self.view.replace((size, now)).is_some_and(|(view, _)| view == size);
        self.left.take().filter(|_| same)
    }
}

/// Ours, both the size of the view and at rest readable by shaders.
struct Kept {
    size: [u32; 2],
    /// Normals packed as the G-buffer's. In alpha the roughness, 6 bits, below the turn.
    surface: ID3D12Resource,
    depth: ID3D12Resource,
}

struct Water {
    turns: Turns,
    kept: Option<Kept>,
}
impl Water {
    /// Without a view no prepass of a frame still on its way makes the textures again.
    fn release(&mut self) -> Option<Kept> {
        (self.turns.view, self.turns.left) = (None, None);
        self.kept.take()
    }
}
// SAFETY: D3D12 resources are free-threaded; reached under `WATER`'s lock.
unsafe impl Send for Water {}
static WATER: Mutex<Water> = Mutex::new(Water { turns: Turns::new(), kept: None });

fn water() -> std::sync::MutexGuard<'static, Water> {
    WATER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Lets the textures go. Water is kept again once Ray Reconstruction has another view.
pub(super) fn release() {
    let kept = water().release();
    drop(kept);
}

/// Forgets water left in a frame that is `stale`; the textures stay.
pub(super) fn forget(stale: impl Fn(u64) -> bool) {
    water().turns.left.take_if(|(_, frame)| stale(*frame));
}

/// The title's textures, as its prepass has them bound: whole, and not views of others' memory.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bound {
    pub surface: usize,
    pub depth: usize,
}

/// Whether `desc` is one a pass of ours can read by pixel.
fn plain(desc: &D3D12_RESOURCE_DESC) -> bool {
    desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.DepthOrArraySize == 1
        && desc.SampleDesc.Count == 1
        && !desc.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
}

/// The format to read a depth texture's depth with.
fn depth_view(desc: &D3D12_RESOURCE_DESC) -> Option<DXGI_FORMAT> {
    let view = match desc.Format {
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        DXGI_FORMAT_R32G8X24_TYPELESS => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_R16_UNORM => DXGI_FORMAT_R16_UNORM,
        _ => return None,
    };
    plain(desc).then_some(view)
}

/// The size of the prepass' surface and depth, and the formats to read them with.
fn readable(surface: &D3D12_RESOURCE_DESC, depth: &D3D12_RESOURCE_DESC) -> Option<([u32; 2], [DXGI_FORMAT; 2])> {
    let known = plain(surface) && matches!(surface.Format, DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM);
    let same = (surface.Width, surface.Height) == (depth.Width, depth.Height);
    let size = [u32::try_from(surface.Width).ok()?, surface.Height];
    (known && same).then_some((size, [SURFACE, depth_view(depth)?]))
}

/// Right after the title's water ray prepass was recorded into `list` with
/// `bound`: records the copy of what it read. Whether it did, and so left the
/// list in a state of its own.
pub(crate) fn keep(list: &HostList, bound: Bound) -> bool {
    record_keep(list, bound).unwrap_or_else(|why| {
        said_once(format!("a view's water is left out of the guides: {why}"));
        false
    })
}

fn record_keep(list: &HostList, bound: Bound) -> Result<bool, String> {
    static MADE: OnceLock<Result<Pass, String>> = OnceLock::new();
    // The conversion runs on the graphics queue. A write from another could meet its read.
    if list.is_compute() {
        return Err("its rays are prepared on the compute queue".to_owned());
    }
    let host = crate::host::host().ok_or("host device unavailable")?;
    let copy = |resource: usize| {
        let held = crate::resource::held_texture(resource).ok_or("one of its textures is released")?;
        if crate::resource::alias_of(held.get()).is_some() {
            return Err("one of its textures is another's memory");
        }
        crate::resource::host_copy_made(held.get()).ok_or("one of its textures has no host copy")
    };
    let (surface, depth) = (copy(bound.surface)?, copy(bound.depth)?);
    // SAFETY: live D3D12 resources, both of them.
    let (surface_desc, depth_desc) = unsafe { (surface.texture.GetDesc(), depth.texture.GetDesc()) };
    let (size, views) = readable(&surface_desc, &depth_desc).ok_or_else(|| {
        format!(
            "its surface is {}x{} format {}, its depth {}x{} format {}",
            surface_desc.Width, surface_desc.Height, surface_desc.Format.0, depth_desc.Width, depth_desc.Height, depth_desc.Format.0
        )
    })?;
    let now = super::now();
    // Held to the end: a turn is recorded whole before the next.
    let mut water = water();
    if !water.turns.wanted(size, now) {
        return Ok(false);
    }
    let pass = MADE.get_or_init(|| keep_pass(&host.device)).as_ref().map_err(String::clone)?;
    let Some(turn) = water.turns.next(now) else {
        return Err("two views of its size have water in one frame".to_owned());
    };
    if water.kept.as_ref().is_none_or(|kept| kept.size != size) {
        water.kept = None;
        let make = |format| convert::create_texture(&host.device, size, format).map_err(|e| format!("no texture to keep it in: {e}"));
        water.kept = Some(Kept { size, surface: make(SURFACE)?, depth: make(DEPTH)? });
        tracing::info!(target: "larp_gpu::host", ?size, "Ray Reconstruction: the water's surface joins the guides (LARP_RR_WATER)");
    }
    let Some(kept) = &water.kept else {
        return Err("no texture to keep it in".to_owned());
    };
    let mut words = convert::constants(size, None, false, false);
    words[15] = turn << TURN_AT;
    crate::cardzones::own(list, "layer: Ray Reconstruction water copy (ours)");
    pass.record(
        list,
        &host.device,
        &[(Some(&surface.texture), views[0]), (Some(&depth.texture), views[1])],
        &[(Some(&kept.surface), SURFACE), (Some(&kept.depth), DEPTH)],
        &words,
    )?;
    water.turns.left = Some((turn, now));
    Ok(true)
}

/// The newest water of a view, for the one upscaling that asks.
pub(super) struct Taken {
    surface: ID3D12Resource,
    depth: ID3D12Resource,
    turn: u32,
    frame: u64,
}

/// To be asked by every upscaling Ray Reconstruction is wanted for, before it
/// can fail: water one leaves is not the next one's.
pub(super) fn take(size: [u32; 2]) -> Option<Taken> {
    if !on() {
        return None;
    }
    let mut water = water();
    let (turn, frame) = water.turns.take(size, super::now())?;
    let kept = water.kept.as_ref().filter(|kept| kept.size == size)?;
    Some(Taken { surface: kept.surface.clone(), depth: kept.depth.clone(), turn, frame })
}

/// Records the water `taken` over the `guides` the conversion just wrote into
/// `list`. Left as they are where the water is older than the G-buffer, bound
/// in `frame`, or the scene's depth cannot tell which of the two is in front.
pub(super) fn write(
    list: &HostList,
    taken: &Taken,
    frame: u64,
    render: [u32; 2],
    flags: u32,
    scene_depth: Option<&ID3D12Resource>,
    view: Option<super::View>,
    guides: &convert::Outputs,
) {
    // The title draws its G-buffer first: older water is of a frame before.
    // (And the pass takes the larger depth for the nearer.)
    if list.is_compute() || flags & crate::dlss::FFX_DEPTH_INVERTED == 0 || taken.frame < frame {
        return;
    }
    if let Err(why) = record_write(list, taken, render, scene_depth, view, guides) {
        said_once(format!("the water kept is not written into the guides: {why}"));
    }
}

fn record_write(
    list: &HostList,
    taken: &Taken,
    render: [u32; 2],
    scene_depth: Option<&ID3D12Resource>,
    view: Option<super::View>,
    guides: &convert::Outputs,
) -> Result<(), String> {
    static MADE: OnceLock<Result<Pass, String>> = OnceLock::new();
    let host = crate::host::host().ok_or("host device unavailable")?;
    let scene = scene_depth.ok_or("the upscaling names no depth")?;
    // SAFETY: a live D3D12 resource.
    let desc = unsafe { scene.GetDesc() };
    let scene_view = depth_view(&desc)
        .filter(|_| desc.Width >= u64::from(render[0]) && desc.Height >= render[1])
        .ok_or_else(|| format!("the scene's depth is {}x{} format {}", desc.Width, desc.Height, desc.Format.0))?;
    let pass = MADE.get_or_init(|| write_pass(&host.device)).as_ref().map_err(String::clone)?;
    let mut words = convert::constants(render, view, guides.hit.is_some(), false);
    words[15] |= taken.turn << TURN_AT;
    pass.record(
        list,
        &host.device,
        &[(Some(&taken.surface), SURFACE), (Some(&taken.depth), DEPTH), (Some(scene), scene_view)],
        &[
            (Some(&guides.albedo), convert::FORMAT),
            (Some(&guides.specular), convert::FORMAT),
            (Some(&guides.normals), convert::FORMAT),
            (guides.hit.as_ref(), convert::HIT_FORMAT),
        ],
        &words,
    )
}

#[cfg(test)]
mod tests {
    use super::super::pass::warp;
    use super::*;

    fn desc(format: i32, size: [u32; 2]) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size[0]),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT(format),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        }
    }

    const VIEW: [u32; 2] = [1712, 960];

    /// A prepass in frame `now` whose water is recorded.
    fn prepass(turns: &mut Turns, now: u64) -> Option<u32> {
        let turn = turns.wanted(VIEW, now).then(|| turns.next(now)).flatten()?;
        turns.left = Some((turn, now));
        Some(turn)
    }

    #[test]
    fn each_conversion_takes_the_water_of_its_own_frame_once() {
        let mut turns = Turns::new();
        // Nothing is kept before Ray Reconstruction had a view, nor of another size.
        assert_eq!(prepass(&mut turns, 1), None);
        assert_eq!(turns.take(VIEW, 1), None);
        assert!(turns.wanted(VIEW, 2) && !turns.wanted([856, 480], 2) && !turns.wanted(VIEW, 60));
        let mut last = 0;
        for now in 2..12 {
            let turn = prepass(&mut turns, now).unwrap();
            assert_ne!(turn, last);
            last = turn;
            // The title may have presented in between.
            assert_eq!(turns.take(VIEW, now + now % 2), Some((turn, now)));
            assert_eq!(turns.take(VIEW, now + 1), None, "taken once, and none of a frame without water");
        }
    }

    #[test]
    fn water_of_a_skipped_frame_or_of_two_views_is_dropped() {
        let mut turns = Turns::new();
        turns.take(VIEW, 1);
        prepass(&mut turns, 2).unwrap();
        // Its upscaling took it and failed: the next, of a frame without water, has none.
        assert!(turns.take(VIEW, 2).is_some());
        assert_eq!(turns.take(VIEW, 3), None);
        // A newer one replaces it.
        prepass(&mut turns, 4).unwrap();
        let newer = prepass(&mut turns, 5).unwrap();
        assert_eq!(turns.take(VIEW, 5), Some((newer, 5)));
        // Which of two is the view's? Neither is shown, nor a third.
        prepass(&mut turns, 6).unwrap();
        assert_eq!((prepass(&mut turns, 6), prepass(&mut turns, 6)), (None, None));
        assert_eq!(turns.take(VIEW, 6), None);
        // Another size of view takes none of this one's.
        prepass(&mut turns, 7).unwrap();
        assert_eq!(turns.take([856, 480], 7), None);
        assert_eq!(prepass(&mut turns, 8), None);
        turns.take(VIEW, 8);
        assert!(prepass(&mut turns, 9).is_some());
    }

    #[test]
    fn no_water_is_kept_after_a_release_until_the_next_view() {
        let mut water = Water { turns: Turns::new(), kept: None };
        water.turns.take(VIEW, 1);
        prepass(&mut water.turns, 2).unwrap();
        water.release();
        assert_eq!(prepass(&mut water.turns, 2), None);
        assert_eq!(prepass(&mut water.turns, 3), None);
        assert_eq!(water.turns.take(VIEW, 4), None);
        assert!(prepass(&mut water.turns, 5).is_some());
    }

    #[test]
    fn water_is_read_only_in_shapes_the_pass_knows() {
        let size = [1712, 960];
        // As the title makes them.
        assert_eq!(readable(&desc(28, size), &desc(39, size)), Some((size, [SURFACE, DXGI_FORMAT_R32_FLOAT])));
        assert_eq!(readable(&desc(27, size), &desc(19, size)), Some((size, [SURFACE, DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS])));
        // Another size of either, or a surface that is no packed colour.
        assert_eq!(readable(&desc(28, size), &desc(39, [856, 480])), None);
        assert_eq!(readable(&desc(10, size), &desc(39, size)), None);
        for bad in [
            D3D12_RESOURCE_DESC { DepthOrArraySize: 2, ..desc(39, size) },
            D3D12_RESOURCE_DESC { SampleDesc: DXGI_SAMPLE_DESC { Count: 4, Quality: 0 }, ..desc(39, size) },
            D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE, ..desc(39, size) },
        ] {
            assert_eq!(readable(&desc(28, size), &bad), None);
        }
    }

    #[test]
    fn depth_formats_no_shader_reads_are_refused() {
        // D32, D16 and D32S8 themselves, and R16_FLOAT, whose bits are no R16_UNORM.
        for format in [40, 55, 20, 54, 28] {
            assert_eq!(depth_view(&desc(format, [64, 64])), None, "format {format}");
        }
        assert_eq!(depth_view(&desc(53, [64, 64])), Some(DXGI_FORMAT_R16_UNORM));
    }

    /// The two passes on a row of eight pixels: the water kept in one turn
    /// and written where it is in front of the scene, in that turn only.
    #[test]
    fn kept_water_replaces_the_guides_where_it_is_in_front_and_only_in_its_turn() {
        const ROW: usize = 8;
        const HALF_ONE: [u8; 2] = [0x00, 0x3c];
        let device = warp::device();
        let (keep, write) = (keep_pass(&device).unwrap(), write_pass(&device).unwrap());
        let size = [ROW as u32, 1];
        let floats = |v: [f32; ROW]| v.into_iter().flat_map(f32::to_le_bytes).collect::<Vec<u8>>();
        // In front, behind, level, just behind, no surface, no roughness, and two that are no depth.
        let depths = [0.5, 0.1, 0.2, 0.1997, 0.5, 0.5, f32::NAN, f32::INFINITY];
        let is_water = [true, false, true, false, false, false, false, false];
        let texel = |x: usize| if x == 4 { [0, 0, 0, 20] } else { [90, 91, 92, if x == 5 { 0xc0 } else { 20 }] };
        let surface = (SURFACE, size, (0..ROW).flat_map(texel).collect::<Vec<u8>>());
        for turn in 0..TURNS {
            let mut words = convert::constants(size, None, false, false);
            words[15] = turn << TURN_AT;
            let empty = [(SURFACE, size, vec![0; 4 * ROW]), (DEPTH, size, vec![0; 4 * ROW])];
            let kept = warp::run(&device, &keep, &[surface.clone(), (DEPTH, size, floats(depths))], &empty, &words);
            assert_eq!(kept[0][..4], [90, 91, 92, 20 | (turn as u8) << TURN_AT]);
            assert_eq!(kept[0][4 * 5 + 3], (turn as u8) << TURN_AT, "the title's upper bits are not the turn");
            for (wanted, hit) in [(turn, true), (turn, false), ((turn + 1) % TURNS, true)] {
                let mut words = convert::constants(size, None, hit, false);
                words[15] |= wanted << TURN_AT;
                let ones = || (convert::FORMAT, size, HALF_ONE.repeat(4 * ROW));
                let guides = [ones(), ones(), ones(), (convert::HIT_FORMAT, size, HALF_ONE.repeat(ROW))];
                let read = [(SURFACE, size, kept[0].clone()), (DEPTH, size, kept[1].clone()), (DEPTH, size, floats([0.2; ROW]))];
                let out = warp::run(&device, &write, &read, &guides, &words);
                for x in 0..ROW {
                    let water = wanted == turn && is_water[x];
                    let case = format!("turn {turn} wanted {wanted} pixel {x}");
                    let red = &out[0][8 * x..8 * x + 2];
                    assert_eq!(red, if water { [0, 0] } else { HALF_ONE }, "albedo, {case}");
                    assert_eq!(out[1][8 * x..8 * x + 2] == HALF_ONE, !water, "specular, {case}");
                    assert_eq!(out[2][8 * x..8 * x + 2] == HALF_ONE, !water, "normals, {case}");
                    assert_eq!(&out[3][2 * x..2 * x + 2], if water && hit { [0, 0] } else { HALF_ONE }, "hit distance, {case}");
                }
            }
        }
    }

    #[test]
    fn no_guide_is_written_before_the_water_is_known_to_be_there() {
        let (before, after) = WRITE.split_once("float3 n = normalize").unwrap();
        assert!(before.contains("bits >> 6 == flags >> 6"), "only the water kept for this frame");
        assert!(!before.contains("_out["));
        assert_eq!(after.matches("_out[pixel] =").count(), 4);
        for name in ["float3 oct24(float3 gba)", "float3 EnvBRDFApprox2("] {
            assert_eq!(convert::functions().matches(name).count(), 1);
        }
    }
}
