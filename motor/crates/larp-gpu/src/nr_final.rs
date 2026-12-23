//! DLSS 5's neural rendering on the FINISHED frame (stage 3 of [`crate::nr`];
//! `docs/dlss5-design.md`). Compiled in every build and idle in every run
//! that does not ask for it: each entry below returns on
//! [`crate::nr::on_final_frame`], and no texture, shader, folder or NGX call
//! of it is made before that.
//!
//! The model (`nvngx_dlssnr.dll`) is NVIDIA's, is in no package of ours and
//! is never copied, fetched or changed: it is looked for where the DLSS
//! models are ([`folder`]), taken only with NVIDIA's valid signature, and
//! asked of NGX the ordinary way, with this engine's own project identifier.
//! A refusal ends it for the run.
//!
//! # Where
//!
//! The model's contract is the display-referred picture, so it reads the
//! texture the title presents, after tone mapping, and never the interface:
//! - where the title presents its interface as a plane of its own, at the
//!   present, over the scene's texture alone, on a list of ours ahead of
//!   everything that shows or generates (the plane is laid over the result);
//! - where the title composites it by a triangle into the picture, in front
//!   of that draw ([`crate::hudless`]'s), in the title's own list;
//! - where it draws the interface into the picture, nothing is evaluated,
//!   and the menu and the log say so.
//!
//! Both places are ahead of either frame generation (ours through NGX,
//! Streamline's, XeSS's): it runs once a title frame, and the generated
//! frames are made of its result. Ray Reconstruction or Super Resolution
//! have written the frame long before.
//!
//! # Colour
//!
//! The model is taken to want a picture in [0, 1]. An SDR picture goes in as
//! it is. An HDR10 one (PQ, BT.2020) is turned into an SDR proxy: nits over
//! the paper white, BT.709 primaries, a reversible shoulder that takes the
//! peak to 1 ([`Curve`]), the sRGB curve. What comes back is NOT shown as
//! it is: only what the model CHANGED is carried back, in light, onto the
//! HDR picture: `out = in + inverse(model) - inverse(proxy)`. A model that
//! changes nothing gives back the very same bits, and colours outside
//! BT.709 or above the peak keep their part. What is lost: the model does
//! not SEE those colours (they are clipped in the proxy), and near the peak
//! the shoulder compresses, so a small change there is a large one in nits.
//! `LARP_DLSS5_ALTAS_LUZES` gives the original back above a range of nits
//! (the experiment's; off).
//!
//! **The anchor** ([`Asked::anchor`]). What our pictures of 2026-12-20 came
//! back with was a tone curve over the whole frame: the highlights pressed
//! down (up to -40 % of their light), the shadows lifted, the colour cooler.
//! That is not what the model is asked for. So the MEAN change it makes at
//! each brightness of the picture, by channel, over the whole frame
//! ([`BINS`] of them, gathered from one pixel in [`STRIDE`] squared and
//! followed over the frames), is taken out of its answer, by the anchor's
//! strength; what differs from place to place (light, texture, skin) stays.
//! A model that changes nothing has a mean of nothing: the same bits still.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface as _;

use crate::barriers::{ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, WHOLE};
use crate::host::{HostList, transition};
use crate::object::This;

#[cfg(feature = "dlss5-experimento")]
mod proof;
/// No proof in a product build: every frame is evaluated, nothing is saved.
#[cfg(not(feature = "dlss5-experimento"))]
mod proof {
    pub(super) enum Pair {}
    pub(super) fn frame(_: u64) -> (bool, bool, Option<u32>) {
        (true, false, None)
    }
    pub(super) fn present(_: u64, _: bool) {}
    pub(super) fn landed(_: u64, _: [f64; 3], _: Option<Pair>) {}
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The model's file name, as NGX looks for it.
pub(crate) const MODEL: &str = "nvngx_dlssnr.dll";

/// Presents without the interface composite seen after which the pass is
/// made at the present instead.
const COMPOSITE_GONE: u64 = 8;

/// Frames after which the last upscaler dispatch is too old for this
/// picture: a menu, a film, a loading screen. Nothing is evaluated there.
/// (The frame's number is the pacing clock's, which may run ahead of a slow
/// frame's own recording: a few more than the one there should be.)
const GUIDES_GONE: u64 = 8;

// ---- what was asked ------------------------------------------------------

fn unfit(why: String) {
    crate::nr::end(crate::nr::End::Unfit(why));
}

/// Whether it runs: asked for at the start, let by its holds, not ended.
#[inline]
pub(crate) fn wanted() -> bool {
    crate::nr::on_final_frame() && !crate::nr::stopped()
}

/// The folders the model may lie in, in the order they are tried: the one
/// `LARP_DLSS_NR_PATH` names (in the experiment's build `LARP_DLSS5_PASTA`
/// before it), and then no other; else the DLSS models' folders and the
/// program's own.
fn places() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(named) = crate::nr::variable("LARP_DLSS5_PASTA").map(PathBuf::from).or_else(|| var("LARP_DLSS_NR_PATH")) {
        return vec![named];
    }
    let program = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    crate::ngxfiles::picked().folder.clone().into_iter().chain(var("LARP_DLSS_PATH")).chain(program).collect()
}

/// Whether the model's file is in one of them: looked for once, not checked.
pub(crate) fn model_there() -> bool {
    static THERE: OnceLock<bool> = OnceLock::new();
    *THERE.get_or_init(|| places().iter().any(|f| f.join(MODEL).is_file()))
}

/// Why a model of this version is not taken (`None`: it is). 310.8 is the
/// one that leaked and that NVIDIA never released.
fn version_refused(version: Option<&str>) -> Option<String> {
    match version {
        None => Some("it has no version".to_owned()),
        Some(v) if v.starts_with("310.8.") => Some(format!("version {v} was never released by NVIDIA")),
        Some(_) => None,
    }
}

/// A reason without the folder it names: that folder is another program's of
/// the player's, and the log may go in a report.
fn without_folder(why: &str, folder: &Path) -> String {
    let shown = folder.display().to_string();
    let shown = shown.trim_end_matches(['\\', '/']).to_ascii_lowercase();
    if shown.is_empty() {
        return why.to_owned();
    }
    // (No matter the case: NGX and Windows write a path in their own. ASCII
    // only, so that the places are the same in both texts.)
    let (low, mut out, mut from) = (why.to_ascii_lowercase(), String::new(), 0);
    while let Some(at) = low[from..].find(&shown) {
        out.push_str(&why[from..from + at]);
        out.push_str("<its folder>");
        from += at + shown.len();
    }
    out + &why[from..]
}

/// The model's folder once taken; the texts that others write (NGX's loaded
/// files, Streamline's own lines) go to the log without it.
static TAKEN: OnceLock<PathBuf> = OnceLock::new();

/// `text` without the player's folder, for the log.
pub(crate) fn for_the_log(text: &str) -> std::borrow::Cow<'_, str> {
    match TAKEN.get() {
        Some(folder) => without_folder(text, folder).into(),
        None => text.into(),
    }
}

/// The folder of the model, to give NGX beside the others it searches, an
/// ordinary entry of its path list (ours, `crate::dlss`, and Streamline's,
/// `crate::slfg`). Looked for and checked once; read in place, never
/// written. `None`: not asked for, or not fit (and it has ended).
pub(crate) fn folder() -> Option<&'static Path> {
    if !crate::nr::on_final_frame() {
        return None;
    }
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOLDER
        .get_or_init(|| {
            let Some(folder) = places().into_iter().find(|f| f.join(MODEL).is_file()) else {
                crate::nr::end(crate::nr::End::NoModel);
                return None;
            };
            let version = crate::framewarp::version(&folder.join(MODEL));
            let checked = crate::framewarp::nvidia_folder(&folder, MODEL).err().or_else(|| version_refused(version.as_deref()));
            if let Some(why) = checked.map(|why| without_folder(&why, &folder)) {
                crate::nr::end(crate::nr::End::NotTaken(why));
                return None;
            }
            let version = version.unwrap_or_default();
            crate::nr::model_taken(&version);
            let _ = TAKEN.set(folder.clone());
            // (Not which folder: it is another program's of the player's, and
            // the log may go in a report.)
            tracing::info!(
                target: "larp_gpu::host",
                "DLSS 5: {MODEL} {version} found with NVIDIA's valid signature; its folder is given to NGX's search (read in place)"
            );
            Some(folder)
        })
        .as_deref()
}

/// The state of colour the model is handed (`LARP_DLSS5_COR`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    /// Display-referred, with the sRGB curve: what a title's SDR frame is.
    Srgb,
    /// Display-referred, linear.
    Linear,
    /// The picture's own bits (PQ, if HDR10): tells whether the model
    /// takes HDR10 by itself.
    Raw,
}

impl Encoding {
    fn of(value: Option<&str>) -> Option<Encoding> {
        match value.map(str::trim).unwrap_or_default() {
            "" | "srgb" => Some(Encoding::Srgb),
            "linear" => Some(Encoding::Linear),
            "crua" => Some(Encoding::Raw),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Encoding::Srgb => "srgb",
            Encoding::Linear => "linear",
            Encoding::Raw => "crua",
        }
    }
}

/// The reversible shoulder, in light over the paper white: the identity up
/// to the knee, then a hyperbola through `most`, the peak, at 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Curve {
    white: f32,
    peak: f32,
    knee: f32,
    /// [`spared`].
    spare: [f32; 2],
}

impl Curve {
    fn of(white: Option<&str>, peak: Option<&str>, knee: Option<&str>) -> Curve {
        let number = |v: Option<&str>, low: f32, high: f32, or: f32| {
            v.and_then(|v| v.trim().parse::<f32>().ok()).filter(|n| (low..=high).contains(n)).unwrap_or(or)
        };
        let white = number(white, 80.0, 500.0, 203.0);
        Curve {
            white,
            peak: number(peak, 200.0, 10_000.0, 1000.0).max(white),
            knee: number(knee, 0.1, 0.95, 0.5),
            spare: [0.0; 2],
        }
    }
}

struct Asked {
    encoding: Encoding,
    curve: Curve,
    /// How much of the model's mean change at each brightness is taken out
    /// (module comment, "The anchor"): 0 none, 1 all of it.
    anchor: f32,
}

/// `LARP_DLSS5_ANCORA`: a strength from 0 to 1; any other word is none.
fn anchored(value: Option<&str>) -> f32 {
    value.and_then(|v| v.trim().parse::<f32>().ok()).filter(|a| (0.0..=1.0).contains(a)).unwrap_or(0.0)
}

fn asked() -> &'static Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    ASKED.get_or_init(|| {
        let var = crate::nr::variable;
        let word = var("LARP_DLSS5_COR");
        let encoding = Encoding::of(word.as_deref()).unwrap_or_else(|| {
            tracing::warn!("DLSS 5: LARP_DLSS5_COR={word:?} is none of srgb, linear, crua; srgb is used");
            Encoding::Srgb
        });
        let mut curve = Curve::of(
            var("LARP_DLSS5_BRANCO").as_deref(),
            var("LARP_DLSS5_PICO").as_deref(),
            var("LARP_DLSS5_JOELHO").as_deref(),
        );
        curve.spare = spared(var("LARP_DLSS5_ALTAS_LUZES").as_deref());
        let anchor = anchored(var("LARP_DLSS5_ANCORA").as_deref());
        tracing::info!(
            target: "larp_gpu::host",
            "DLSS 5: the model reads the picture as {} with {curve:?}, anchor {anchor}", encoding.name()
        );
        Asked { encoding, curve, anchor }
    })
}

/// `LARP_DLSS5_ALTAS_LUZES=<from>,<to>`, in nits: from the first on the
/// original comes back little by little, and above the second it is whole.
/// `[0, 0]`, the default and what any other word gives: off.
fn spared(value: Option<&str>) -> [f32; 2] {
    value
        .and_then(|v| v.split_once(','))
        .and_then(|(from, to)| Some([from.trim().parse().ok()?, to.trim().parse().ok()?]))
        .filter(|[from, to]: &[f32; 2]| *from > 0.0 && from < to && *to <= 10_000.0)
        .unwrap_or([0.0; 2])
}

// ---- the frame's depth and motion vectors ---------------------------------

/// Our copies of the depth and the motion vectors of a frame.
struct Guides {
    depth: ID3D12Resource,
    vectors: ID3D12Resource,
    made_for: [(u64, u32, i32); 2],
    render: [u32; 2],
    vectors_size: [u32; 2],
    scale: [f32; 2],
    depth_inverted: bool,
    frame: u64,
}

/// The last frames' copies, the newest last. Not one pair: an upscaler on
/// the compute queue writes the next frame's while the graphics queue may
/// still evaluate with this one's.
static GUIDES: Mutex<Vec<Guides>> = Mutex::new(Vec::new());
const GUIDE_PAIRS: usize = 3;
/// The model's history is to be dropped at the next evaluation.
static RESET: AtomicBool = AtomicBool::new(true);

const REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

/// The title's upscaler dispatch was answered on `list`: its depth and
/// motion vectors are copied, in the layouts the title hands them in (as
/// `crate::dlssfg::dispatched` does for frame generation, whose copies are
/// there only while it runs).
#[allow(clippy::too_many_arguments)]
pub(crate) fn dispatched(
    list: &HostList,
    depth: This,
    vectors: This,
    render: [u32; 2],
    vectors_size: [u32; 2],
    scale: [f32; 2],
    depth_inverted: bool,
    reset: bool,
) {
    if !wanted() {
        return;
    }
    if reset {
        RESET.store(true, Relaxed);
    }
    let (Some((depth_copy, _)), Some((vectors_copy, _))) =
        (crate::resource::host_side_ref(depth), crate::resource::host_side_ref(vectors))
    else {
        return;
    };
    let (Some((mut there, mut back, depth_read)), Some((v_there, v_back, vectors_read))) = (
        crate::barriers::bracket_in_list(list, depth_copy, ACCESS_COPY_SOURCE),
        crate::barriers::bracket_in_list(list, vectors_copy, ACCESS_COPY_SOURCE),
    ) else {
        return;
    };
    there.extend(v_there);
    back.extend(v_back);
    let shape = |t: &ID3D12Resource| {
        // SAFETY: a live resource.
        let d = unsafe { t.GetDesc() };
        (d, (d.Width, d.Height, d.Format.0))
    };
    let ((depth_desc, depth_key), (vectors_desc, vectors_key)) = (shape(&depth_copy.texture), shape(&vectors_copy.texture));
    let mut ring = held(&GUIDES);
    if ring.last().is_some_and(|g| g.made_for != [depth_key, vectors_key]) {
        // (The old ones live on in the lists that name them.)
        ring.clear();
    }
    if ring.len() < GUIDE_PAIRS {
        let like = |mut d: D3D12_RESOURCE_DESC| {
            d.Alignment = 0;
            d.Flags &= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
            crate::dlssfg::texture(&d, REST)
        };
        let (Some(depth), Some(vectors)) = (like(depth_desc), like(vectors_desc)) else {
            ring.clear();
            return;
        };
        if ring.is_empty() {
            RESET.store(true, Relaxed);
        }
        ring.push(Guides {
            depth,
            vectors,
            made_for: [depth_key, vectors_key],
            render,
            vectors_size,
            scale,
            depth_inverted,
            frame: 0,
        });
    } else {
        ring.rotate_left(1);
    }
    let Some(g) = ring.last_mut() else { return };
    (g.render, g.vectors_size, g.scale, g.depth_inverted) = (render, vectors_size, scale, depth_inverted);
    g.frame = crate::frame::current();
    const COPY_SOURCE: u32 = 0x800;
    const DEPTH_READ: u32 = 0x20;
    const NON_PIXEL: u32 = 0x40;
    let keep = crate::barriers::keep_srv_layout();
    let state = |t: &crate::resource::HostTexture, read: bool| match (keep && t.rest().is_none(), read) {
        (true, true) => DEPTH_READ,
        (true, false) => NON_PIXEL,
        (false, _) => COPY_SOURCE,
    };
    list.uses(depth, depth_copy, state(depth_copy, depth_read));
    list.uses(vectors, vectors_copy, state(vectors_copy, vectors_read));
    crate::cardzones::own(list, "layer: DLSS 5's input copies");
    // SAFETY: an open host list; the title's textures in layouts a copy may
    // read; ours, which every list leaves at rest.
    unsafe {
        crate::barriers::record_textures(&list.list, &there);
        list.list.ResourceBarrier(&[
            transition(&g.depth, REST, D3D12_RESOURCE_STATE_COPY_DEST),
            transition(&g.vectors, REST, D3D12_RESOURCE_STATE_COPY_DEST),
        ]);
        list.list.CopyResource(&g.depth, &depth_copy.texture);
        list.list.CopyResource(&g.vectors, &vectors_copy.texture);
        list.list.ResourceBarrier(&[
            transition(&g.depth, D3D12_RESOURCE_STATE_COPY_DEST, REST),
            transition(&g.vectors, D3D12_RESOURCE_STATE_COPY_DEST, REST),
        ]);
        crate::barriers::record_textures(&list.list, &back);
    }
    list.keep(&g.depth);
    list.keep(&g.vectors);
    if list.is_compute() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                "DLSS 5: the title's upscaler runs on the compute queue; its depth and motion vectors may be a \
                 frame off what the composite reads (said once)"
            );
        }
    }
}

// ---- the colour passes ----------------------------------------------------

/// The root constants of both passes.
const WORDS: u32 = 12;

/// The brightnesses the anchor's mean is kept at, and the pixels apart, each
/// way, it is gathered from (480x270 of them at 4K). The shader's own.
const BINS: u32 = 64;
const STRIDE: u32 = 8;
/// The anchor's buffer: for each brightness, four integers summed over the
/// frame (its weight and the change of the three channels, times 4096), and
/// after them four floats, the mean followed over the frames.
const ANCHOR_BYTES: u64 = BINS as u64 * 32;

/// What a dispatch of the shader does (`back`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The picture's proxy, for the model.
    Proxy = 0,
    /// The model's change carried onto the picture (module comment, "Colour").
    Back = 1,
    /// The anchor's sums, emptied.
    Empty = 2,
    /// The anchor's sums, over the frame.
    Gather = 3,
    /// The anchor's mean, followed from the sums.
    Follow = 4,
}

/// The shader of every pass ([`Step`]).
const SHADER: &str = r#"
#define BINS 64
#define STRIDE 8
cbuffer c : register(b0) { uint2 size; uint hdr; uint encoding; float white; float peak; float knee; uint back; float2 spare; float anchor; uint fresh; };
RWByteAddressBuffer mean : register(u1);
Texture2D<float4> picture : register(t0);
Texture2D<float4> proxy : register(t1);
Texture2D<float4> model : register(t2);
RWTexture2D<float4> result : register(u0);

static const float3x3 TO_709 = {
     1.6604910, -0.5876411, -0.0728499,
    -0.1245505,  1.1328999, -0.0083494,
    -0.0181508, -0.1005789,  1.1187297 };
static const float3x3 TO_2020 = {
     0.6274039,  0.3292830,  0.0433131,
     0.0690973,  0.9195404,  0.0113623,
     0.0163914,  0.0880133,  0.8955953 };

float3 pq_to_nits(float3 v) {
    float3 p = pow(max(v, 0.0), 1.0 / 78.84375);
    return 10000.0 * pow(abs(max(p - 0.8359375, 0.0) / (18.8515625 - 18.6875 * p)), 1.0 / 0.1593017578125);
}
float3 nits_to_pq(float3 n) {
    float3 y = pow(saturate(n / 10000.0), 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * y) / (1.0 + 18.6875 * y), 78.84375);
}
float3 srgb(float3 x) { return x <= 0.0031308 ? x * 12.92 : 1.055 * pow(max(x, 1e-9), 1.0 / 2.4) - 0.055; }
float3 unsrgb(float3 y) { return y <= 0.04045 ? y / 12.92 : pow(max((y + 0.055) / 1.055, 1e-9), 2.4); }

// The shoulder: the identity to the knee, then a hyperbola with the peak at 1.
float most() { return max((max(peak / white, 1.0) - knee) / (1.0 - knee), 1e-3); }
float3 curve(float3 x) {
    float m = most();
    float3 t = min(max(x - knee, 0.0) / (1.0 - knee), m);
    return x <= knee ? x : knee + (1.0 - knee) * t * (1.0 + 1.0 / m) / (1.0 + t);
}
float3 uncurve(float3 y) {
    float a = 1.0 + 1.0 / most();
    float3 u = max(y - knee, 0.0) / (1.0 - knee);
    return y <= knee ? y : knee + (1.0 - knee) * u / max(a - u, 1e-6);
}

// encoding: 0 sRGB, 1 linear, 2 the picture's own bits.
float3 to_proxy(float3 v) {
    if (encoding == 2) return v;
    if (hdr == 0) return encoding == 1 ? unsrgb(v) : v;
    float3 y = curve(max(mul(TO_709, pq_to_nits(v)) / white, 0.0));
    return encoding == 1 ? y : srgb(y);
}
float3 carried(float3 v, float3 p, float3 m) {
    if (all(m == p)) return v;
    if (encoding == 2 || (hdr == 0 && encoding == 0)) return saturate(v + (m - p));
    if (hdr == 0) return srgb(saturate(unsrgb(v) + (m - p)));
    float3 a = uncurve(encoding == 1 ? p : unsrgb(p));
    float3 b = uncurve(encoding == 1 ? m : unsrgb(m));
    float3 nits = pq_to_nits(v);
    float kept = spare.y > 0.0 ? smoothstep(spare.x, spare.y, max(nits.r, max(nits.g, nits.b))) : 0.0;
    float3 changed = nits + mul(TO_2020, (b - a) * white) * (1.0 - kept);
    return nits_to_pq(clamp(changed, 0.0, max(nits, peak)));
}

// The model's answer at a pixel, or the proxy where it is none (not a number
// or infinite: the picture keeps its own).
float3 answer(int3 p, float3 from) {
    float3 m = model.Load(p).rgb;
    if (any((asuint(m) & 0x7f800000u) == 0x7f800000u)) return from;
    return all(m == from) ? from : saturate(m);
}
// Where a colour of the proxy stands among the anchor's brightnesses.
float brightness(float3 p) { return saturate(dot(p, float3(0.2126, 0.7152, 0.0722))) * (BINS - 1); }

void gather(uint2 cell) {
    uint2 xy = cell * STRIDE + STRIDE / 2;
    if (any(xy >= size)) return;
    int3 p = int3(xy, 0);
    float3 from = proxy.Load(p).rgb;
    float3 change = answer(p, from) - from;
    float b = brightness(from);
    uint low = min((uint)b, BINS - 2);
    for (uint i = 0; i < 2; i++) {
        float w = i == 0 ? 1.0 - (b - low) : b - low;
        int4 sums = int4(round(float4(1.0, change) * w * 4096.0));
        uint to = (low + i) * 16;
        mean.InterlockedAdd(to, sums.x);
        mean.InterlockedAdd(to + 4, sums.y);
        mean.InterlockedAdd(to + 8, sums.z);
        mean.InterlockedAdd(to + 12, sums.w);
    }
}
// The sums of a brightness and of its neighbours, the nearer the more: a
// smooth curve, and an answer where few pixels stand.
void follow(uint bin) {
    float4 sum = 0.0;
    for (int d = -6; d <= 6; d++) {
        int b = (int)bin + d;
        if (b < 0 || b >= BINS) continue;
        sum += float4(asint(mean.Load4(b * 16))) / 4096.0 * exp(-d * d / 8.0);
    }
    float3 now = sum.yzw / max(sum.x, 1e-3);
    float3 was = asfloat(mean.Load3(BINS * 16 + bin * 16));
    // (Few pixels: little said of this brightness, and it moves slowly.)
    float sure = sum.x / (sum.x + 1.0);
    mean.Store3(BINS * 16 + bin * 16, asuint(fresh ? now * sure : lerp(was, now, 0.1 * sure)));
}
float3 anchored(float3 from) {
    float b = brightness(from);
    uint low = min((uint)b, BINS - 2);
    float3 a = asfloat(mean.Load3(BINS * 16 + low * 16));
    float3 z = asfloat(mean.Load3(BINS * 16 + low * 16 + 16));
    return anchor * lerp(a, z, b - low);
}

[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    if (back == 2) { mean.Store4((at.y * 8 + at.x) * 16, uint4(0, 0, 0, 0)); return; }
    if (back == 3) { gather(at.xy); return; }
    if (back == 4) { follow(at.y * 8 + at.x); return; }
    if (any(at.xy >= size)) return;
    int3 p = int3(at.xy, 0);
    float4 v = picture.Load(p);
    if (back == 0) { result[at.xy] = float4(to_proxy(v.rgb), 1.0); return; }
    float3 from = proxy.Load(p).rgb;
    float3 m = answer(p, from);
    // (A pixel the model leaves alone in a frame it changes is anchored too:
    // without it the mean would show there as a change of its own.)
    if (anchor > 0.0) {
        float3 less = anchored(from);
        if (any(less != 0.0)) m = saturate(m - less);
    }
    result[at.xy] = float4(carried(v.rgb, from, m), v.a);
}
"#;

/// Evaluations whose views and timestamps may be in the air at once.
const SLOTS: u32 = 16;
/// The views of a pass: t0 to t2, u0; and of an evaluation, two passes.
const VIEWS: u32 = 4;
/// The timestamps of an evaluation: before, after the proxy, after the
/// model, after the picture is back.
const STAMPS: u32 = 4;

struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    stamps: ID3D12QueryHeap,
    /// The anchor's sums and means ([`ANCHOR_BYTES`]), always an unordered
    /// access buffer.
    mean: ID3D12Resource,
    read: ID3D12Resource,
    /// `read`, mapped for the run.
    ticks: usize,
    next: AtomicU64,
}

// SAFETY: D3D12 objects are free-threaded; the mapping lives with the pass.
unsafe impl Send for Pass {}
// SAFETY: as above; each slot's ticks are read by its one [`Landed`].
unsafe impl Sync for Pass {}

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| Pass::new(device).map_err(|e| unfit(format!("its colour passes could not be made ({e})"))).ok())
        .as_ref()
}

/// A buffer the card writes and the CPU reads.
fn read_back_buffer(device: &ID3D12Device, bytes: u64) -> windows::core::Result<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut made = None;
    // SAFETY: plain creation.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut made)? };
    made.ok_or_else(windows::core::Error::empty)
}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = |kind, count, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: count,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };
        let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 3, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1, 3)];
        let params = [
            crate::host::root_param_constants(0, WORDS),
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
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 1, RegisterSpace: 0 } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
            ..Default::default()
        };
        let code = crate::host::compile(SHADER, windows::core::s!("main"), windows::core::s!("cs_5_1"))?;
        let bytes = u64::from(SLOTS * STAMPS) * 8;
        let read = read_back_buffer(device, bytes)?;
        let mean = written_buffer(device, ANCHOR_BYTES)?;
        // SAFETY: descriptions that point at live values through each call;
        // the blob's bytes are used before it goes; the buffer stays mapped
        // as long as it lives, and is zeroed over its own size.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let signature = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, signature)?;
            let pipeline = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })?;
            let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: SLOTS * VIEWS * 2,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            let mut stamps: Option<ID3D12QueryHeap> = None;
            device.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: SLOTS * STAMPS, NodeMask: 0 },
                &mut stamps,
            )?;
            let mut ticks = std::ptr::null_mut();
            read.Map(0, None, Some(&mut ticks))?;
            ticks.cast::<u8>().write_bytes(0, bytes as usize);
            Ok(Pass {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                root,
                pipeline,
                stamps: stamps.ok_or_else(windows::core::Error::empty)?,
                mean,
                read,
                ticks: ticks as usize,
                next: AtomicU64::new(0),
            })
        }
    }

    /// Records a dispatch of `groups`, with the views at `at`.
    ///
    /// # Safety
    /// An open list, live textures in the states the passes read and write
    /// them in, and `at` a place of this evaluation's slot.
    unsafe fn run(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        at: u32,
        reads: [(&ID3D12Resource, DXGI_FORMAT); 3],
        write: (&ID3D12Resource, DXGI_FORMAT),
        words: &[u32; WORDS as usize],
        groups: [u32; 2],
    ) {
        let cpu = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu + ((at + n) * self.step) as usize };
        // SAFETY: the caller's word; slots of our own heap, constants of the
        // root signature's count.
        unsafe {
            for (n, (texture, format)) in reads.into_iter().enumerate() {
                let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
                    },
                };
                device.CreateShaderResourceView(texture, Some(&view), cpu(n as u32));
                crate::shows::wrote(cpu(n as u32), Some(texture), "as DLSS 5's view of a picture");
            }
            let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: write.1,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
            };
            device.CreateUnorderedAccessView(write.0, None::<&ID3D12Resource>, Some(&view), cpu(3));
            crate::shows::wrote(cpu(3), Some(write.0), "as DLSS 5's view of its result");
            list.SetDescriptorHeaps(&[Some(self.views.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRoot32BitConstants(0, WORDS, words.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.gpu + u64::from(at * self.step) });
            list.SetComputeRootUnorderedAccessView(2, self.mean.GetGPUVirtualAddress());
            list.Dispatch(groups[0], groups[1], 1);
        }
    }

    /// The way back: the model's change onto the picture, and ahead of it,
    /// with an anchor, its mean over the frame (`words` gives each step's).
    ///
    /// # Safety
    /// As [`Pass::run`]'s.
    unsafe fn way_back(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        at: u32,
        reads: [(&ID3D12Resource, DXGI_FORMAT); 3],
        write: (&ID3D12Resource, DXGI_FORMAT),
        words: &dyn Fn(Step) -> [u32; WORDS as usize],
        (size, anchor): ([u32; 2], f32),
    ) {
        let whole = size.map(|s| s.div_ceil(8));
        // SAFETY: the caller's word; every step writes the buffer or reads
        // what the one before wrote, past a barrier.
        unsafe {
            if anchor > 0.0 {
                // (No resource named: every unordered access before it.)
                let wait = [D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }];
                list.ResourceBarrier(&wait);
                for (step, groups) in
                    [(Step::Empty, [1, 1]), (Step::Gather, size.map(|s| s.div_ceil(STRIDE * 8))), (Step::Follow, [1, 1])]
                {
                    self.run(device, list, at, reads, write, &words(step), groups);
                    list.ResourceBarrier(&wait);
                }
            }
            self.run(device, list, at, reads, write, &words(Step::Back), whole);
        }
    }
}

/// A buffer the shaders write, emptied by the runtime.
fn written_buffer(device: &ID3D12Device, bytes: u64) -> windows::core::Result<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut made = None;
    // SAFETY: plain creation. (A buffer is made COMMON whatever is asked, and
    // its first use as an unordered access view promotes it.)
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made)? };
    made.ok_or_else(windows::core::Error::empty)
}

/// Our textures for a picture's size and format: the picture as it was,
/// the proxy, the model's answer, and the picture as it goes on.
#[derive(Clone)]
struct Pictures {
    size: [u32; 2],
    format: DXGI_FORMAT,
    before: ID3D12Resource,
    proxy: ID3D12Resource,
    model: ID3D12Resource,
    after: ID3D12Resource,
}

static PICTURES: Mutex<Option<Pictures>> = Mutex::new(None);
/// What the model reads and writes.
const PROXY: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;

/// [`Pictures`] for a picture: the ones there are, or new ones (a resize:
/// the old ones live on in the lists that name them).
fn pictures(size: [u32; 2], format: DXGI_FORMAT) -> Option<Pictures> {
    let mut slot = held(&PICTURES);
    if let Some(p) = slot.as_ref().filter(|p| p.size == size && p.format == format) {
        return Some(p.clone());
    }
    *slot = None;
    let make = |format, flags, state| {
        crate::dlssfg::texture(
            &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(size[0]),
                Height: size[1],
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: flags,
                ..Default::default()
            },
            state,
        )
    };
    let (plain, written) = (D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    let made = Pictures {
        size,
        format,
        before: make(format, plain, D3D12_RESOURCE_STATE_COPY_DEST)?,
        proxy: make(PROXY, written, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)?,
        model: make(PROXY, written, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)?,
        after: make(format, written, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)?,
    };
    RESET.store(true, Relaxed);
    tracing::info!(
        target: "larp_gpu::host",
        "DLSS 5: textures made for a picture of {}x{}, format {}", size[0], size[1], format.0
    );
    *slot = Some(made.clone());
    Some(made)
}

// ---- the evaluation --------------------------------------------------------

/// Frames that came to the pass (evaluated or, in the proof, left alone).
static CAME: AtomicU64 = AtomicU64::new(0);
/// Whether the last of them was evaluated, for the present's line.
static EVALUATED: AtomicBool = AtomicBool::new(false);
/// Presents so far, and their number when the composite was last met.
static PRESENTS: AtomicU64 = AtomicU64::new(0);
static COMPOSITE: AtomicU64 = AtomicU64::new(0);

/// Which pictures had their pass: a second composite of one, or the same
/// one presented again, would put the model's own answer through it twice.
struct Once {
    /// The textures met at a composite since their last present.
    met: Vec<usize>,
    /// The texture last presented.
    last: usize,
}

impl Once {
    /// At a composite over `texture`: whether it is the first since the
    /// texture's last present.
    fn composite(&mut self, texture: usize) -> bool {
        if self.met.contains(&texture) {
            return false;
        }
        self.met.push(texture);
        true
    }

    /// At a present of `texture`: whether it is another picture than the
    /// last present's (the title never draws into the one being shown).
    fn present(&mut self, texture: usize) -> bool {
        self.met.retain(|t| *t != texture);
        std::mem::replace(&mut self.last, texture) != texture
    }
}

static ONCE: Mutex<Once> = Mutex::new(Once { met: Vec::new(), last: 0 });

thread_local! {
    /// Something foreign was recorded into the list this thread records.
    static FOREIGN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the pass left the list being recorded in a state of its own
/// since the last ask: the title's is then set again (`crate::draw`).
pub(crate) fn took_list() -> bool {
    FOREIGN.with(|f| f.replace(false))
}

/// In front of the title's interface composite, in its own list: `texture`,
/// the one it presents, stands in `layout`.
pub(crate) fn before_composite(list: &HostList, texture: &ID3D12Resource, layout: u32) {
    COMPOSITE.store(PRESENTS.load(Relaxed).max(1), Relaxed);
    if !held(&ONCE).composite(texture.as_raw() as usize) {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                target: "larp_gpu::host",
                "DLSS 5: a second interface composite over one picture: the pass is made at the first alone (said once)"
            );
        }
        return;
    }
    if record(list, texture, layout, Interface { inside: false, planes: 1, plane: false }) {
        FOREIGN.with(|f| f.set(true));
    }
}

/// Where the interface is, at a pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Interface {
    /// In the picture the model reads.
    inside: bool,
    /// The planes of this present (1 at a composite: not known there).
    planes: usize,
    /// On a plane of its own.
    plane: bool,
}

/// Presents in a row, of a world, with the interface drawn into the picture,
/// after which the log and the menu say so (a change of screen is shorter).
const INSIDE_SAID: u64 = 120;

/// The interface at a present of the scene with `over` planes laid over it;
/// `seen`: the title has presented one over it in this run (it draws nothing
/// of the interface into the scene then, and leaves the plane out when it is
/// empty).
fn interface_at_present(over: usize, seen: bool) -> Interface {
    Interface { inside: over == 0 && !seen, planes: over + 1, plane: over > 0 }
}

/// The experiment's word to evaluate with the interface inside all the same.
const WITH_IT_INSIDE: &str = "LARP_DLSS5_COM_INTERFACE";

/// At each of the title's presents, of `texture`, with `over` planes laid
/// over it: whether the pass is to be made there, the interface composite
/// not having been seen lately, the picture not being the last present's
/// again, and the interface not being in it.
pub(crate) fn at_present(texture: &ID3D12Resource, over: usize) -> Option<Interface> {
    if !crate::nr::on_final_frame() {
        return None;
    }
    let another = held(&ONCE).present(texture.as_raw() as usize);
    let n = PRESENTS.fetch_add(1, Relaxed) + 1;
    let gone = n > COMPOSITE.load(Relaxed) + COMPOSITE_GONE;
    proof::present(n, EVALUATED.load(Relaxed));
    if !(gone && another && wanted()) {
        return None;
    }
    let interface = interface_at_present(over, crate::hudless::plane_over());
    static INSIDE: AtomicU64 = AtomicU64::new(0);
    if !interface.inside || crate::nr::variable(WITH_IT_INSIDE).is_some_and(|v| v.trim() == "1") {
        INSIDE.store(0, Relaxed);
        return Some(interface);
    }
    EVALUATED.store(false, Relaxed);
    RESET.store(true, Relaxed);
    if world() && INSIDE.fetch_add(1, Relaxed) + 1 == INSIDE_SAID {
        crate::nr::interface_inside();
    }
    None
}

/// Whether the upscaler ran for this picture or a moment ago.
fn world() -> bool {
    held(&GUIDES).last().is_some_and(recent)
}

fn recent(g: &Guides) -> bool {
    crate::frame::current().saturating_sub(g.frame) <= GUIDES_GONE
}

/// The pass on `texture`, the finished picture, which stands in `layout` in
/// `list` and is left in it. False: nothing was recorded.
pub(crate) fn record(list: &HostList, texture: &ID3D12Resource, layout: u32, interface: Interface) -> bool {
    if !wanted() {
        return false;
    }
    EVALUATED.store(false, Relaxed);
    let Some(host) = crate::host::host() else { return false };
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };
    let size = [desc.Width as u32, desc.Height];
    // (A float picture is of no swap chain this engine makes for a title.)
    let format = crate::host::swap_format(desc.Format).filter(|f| *f != DXGI_FORMAT_R16G16B16A16_FLOAT);
    let Some(format) = format.filter(|_| desc.MipLevels == 1 && desc.DepthOrArraySize == 1 && desc.SampleDesc.Count == 1) else {
        unfit(format!("the presented picture's format {} is not one the pass reads", desc.Format.0));
        return false;
    };
    let hdr = format == DXGI_FORMAT_R10G10B10A2_UNORM && crate::hdr::hdr_active();
    let asked = asked();
    let guides = held(&GUIDES);
    let Some(g) = guides.last().filter(|g| recent(g)) else {
        // (No world in this picture.)
        RESET.store(true, Relaxed);
        return false;
    };
    let n = CAME.fetch_add(1, Relaxed);
    let (on, first, pair) = proof::frame(n);
    if !on {
        return false;
    }
    let Some(pass) = pass(&host.device) else { return false };
    let Some(p) = pictures(size, format) else {
        unfit("its textures could not be made".to_owned());
        return false;
    };
    crate::barriers::flush_held(list);
    crate::cardzones::own(list, "layer: DLSS 5 (finished frame)");
    // The model first: one the core refuses leaves the picture untouched.
    if !crate::dlss::make_nr_final(list, size) {
        return true;
    }
    let reset = RESET.swap(false, Relaxed) || first;
    let slot = (pass.next.fetch_add(1, Relaxed) % u64::from(SLOTS)) as u32;
    let view = slot * VIEWS * 2;
    let c = asked.curve;
    let words = |step: Step| -> [u32; WORDS as usize] {
        [
            size[0],
            size[1],
            u32::from(hdr),
            asked.encoding as u32,
            c.white.to_bits(),
            c.peak.to_bits(),
            c.knee.to_bits(),
            step as u32,
            c.spare[0].to_bits(),
            c.spare[1].to_bits(),
            asked.anchor.to_bits(),
            u32::from(reset),
        ]
    };
    use D3D12_RESOURCE_STATE_COPY_DEST as DEST;
    use D3D12_RESOURCE_STATE_COPY_SOURCE as SOURCE;
    use D3D12_RESOURCE_STATE_UNORDERED_ACCESS as WRITTEN;
    let l = &list.list;
    let stamp = |i: u32| {
        // SAFETY: an open list and a query of this slot's.
        unsafe { l.EndQuery(&pass.stamps, D3D12_QUERY_TYPE_TIMESTAMP, slot * STAMPS + i) }
    };
    let [to_source, from_source] = crate::barriers::around(texture, WHOLE, layout, ACCESS_COPY_SOURCE);
    let [to_dest, from_dest] = crate::barriers::around(texture, WHOLE, layout, ACCESS_COPY_DEST);
    #[cfg_attr(not(feature = "dlss5-experimento"), allow(unused_mut))]
    let mut saved = None;
    #[cfg(not(feature = "dlss5-experimento"))]
    let _: Option<u32> = pair;
    // SAFETY: an open list; the title's texture from its layout and back to
    // it around each copy; ours in the states they rest in, and back to
    // them; same sizes and one format family for each copy; everything
    // named is kept by the list.
    let ran = unsafe {
        stamp(0);
        crate::barriers::record_textures(l, &[to_source]);
        l.CopyResource(&p.before, texture);
        crate::barriers::record_textures(l, &[from_source]);
        l.ResourceBarrier(&[transition(&p.before, DEST, REST)]);
        // (The first pass reads the picture alone: the other two names are
        // it too, in the one state.)
        let before = (&p.before, format);
        pass.run(&host.device, l, view, [before; 3], (&p.proxy, PROXY), &words(Step::Proxy), size.map(|s| s.div_ceil(8)));
        l.ResourceBarrier(&[transition(&p.proxy, WRITTEN, REST)]);
        stamp(1);
        let ran = crate::dlss::evaluate_nr_final(
            list,
            &crate::dlss::NrFinal {
                color: p.proxy.as_raw(),
                output: p.model.as_raw(),
                depth: g.depth.as_raw(),
                vectors: g.vectors.as_raw(),
                size,
                render: g.render,
                vectors_size: g.vectors_size,
                scale: g.scale,
                depth_inverted: g.depth_inverted,
                reset,
            },
        );
        stamp(2);
        if ran {
            l.ResourceBarrier(&[transition(&p.model, WRITTEN, REST)]);
            pass.way_back(
                &host.device,
                l,
                view + VIEWS,
                [before, (&p.proxy, PROXY), (&p.model, PROXY)],
                (&p.after, format),
                &words,
                (size, asked.anchor),
            );
            l.ResourceBarrier(&[transition(&p.model, REST, WRITTEN), transition(&p.after, WRITTEN, SOURCE)]);
            crate::barriers::record_textures(l, &[to_dest]);
            l.CopyResource(texture, &p.after);
            crate::barriers::record_textures(l, &[from_dest]);
        }
        stamp(3);
        // (After the last timestamp: a saved pair costs the pass nothing.)
        #[cfg(feature = "dlss5-experimento")]
        if ran && let Some(number) = pair {
            l.ResourceBarrier(&[transition(&p.before, REST, SOURCE)]);
            saved = proof::take(list, &host.device, [&p.before, &p.after], (number, n, hdr, interface, reset));
            l.ResourceBarrier(&[transition(&p.before, SOURCE, REST)]);
        }
        if ran {
            l.ResourceBarrier(&[transition(&p.after, SOURCE, WRITTEN)]);
        }
        l.ResourceBarrier(&[transition(&p.before, REST, DEST), transition(&p.proxy, REST, WRITTEN)]);
        l.ResolveQueryData(
            &pass.stamps,
            D3D12_QUERY_TYPE_TIMESTAMP,
            slot * STAMPS,
            STAMPS,
            &pass.read,
            u64::from(slot * STAMPS) * 8,
        );
        ran
    };
    for texture in [&p.before, &p.proxy, &p.model, &p.after, &g.depth, &g.vectors] {
        list.keep(texture);
    }
    list.hold(Box::new(Landed { slot, came: n, ran, pair: saved }));
    EVALUATED.store(ran, Relaxed);
    if ran {
        crate::nr::ran();
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                target: "larp_gpu::host",
                hdr10 = hdr,
                interface_in_the_model = interface.inside,
                planes = interface.planes,
                on_a_plane_of_its_own = interface.plane,
                "DLSS 5: first finished frame evaluated ({}x{}, depth and vectors of {}x{}, after the tone mapping, \
                 before frame generation)",
                size[0], size[1], g.render[0], g.render[1]
            );
        }
    }
    true
}

/// What waits for an evaluation's list to have run: held by the list and
/// let go with it. One dropped without running left no timestamps.
struct Landed {
    slot: u32,
    came: u64,
    ran: bool,
    pair: Option<proof::Pair>,
}

impl Drop for Landed {
    fn drop(&mut self) {
        let Some(host) = crate::host::host() else { return };
        let Some(pass) = pass(&host.device) else { return };
        let at = (pass.ticks as *mut u64).wrapping_add((self.slot * STAMPS) as usize);
        let mut ticks = [0u64; STAMPS as usize];
        for (i, tick) in ticks.iter_mut().enumerate() {
            // SAFETY: the mapping of [`Pass`], this slot's four values.
            unsafe {
                *tick = at.add(i).read_volatile();
                at.add(i).write_volatile(0);
            }
        }
        let Some(ms) = spans(ticks, host.graphics_ticks()) else { return };
        if !self.ran {
            return;
        }
        noted(ms);
        proof::landed(self.came, ms, self.pair.take());
    }
}

/// The milliseconds of the proxy, the model and the way back; `None` for
/// timestamps that were not taken.
fn spans(t: [u64; STAMPS as usize], hz: u64) -> Option<[f64; 3]> {
    (t[0] != 0 && hz != 0 && t.windows(2).all(|w| w[0] <= w[1]))
        .then(|| [0, 1, 2].map(|i| (t[i + 1] - t[i]) as f64 * 1000.0 / hz as f64))
}

/// The pass's cost, in the log every [`EVERY`] evaluations.
fn noted(ms: [f64; 3]) {
    const EVERY: usize = 300;
    static SPENT: Mutex<Vec<[f64; 3]>> = Mutex::new(Vec::new());
    let mut spent = held(&SPENT);
    spent.push(ms);
    if spent.len() < EVERY {
        return;
    }
    let mut middle = |of: &dyn Fn(&[f64; 3]) -> f64| {
        spent.sort_by(|a, b| of(a).total_cmp(&of(b)));
        of(&spent[EVERY / 2])
    };
    let (proxy, model, back) = (middle(&|m| m[0]), middle(&|m| m[1]), middle(&|m| m[2]));
    let whole = middle(&|m| m.iter().sum());
    spent.clear();
    crate::nr::cost(whole);
    tracing::info!(
        target: "larp_gpu::host",
        "DLSS 5: the pass on the card, medians of {EVERY} evaluations: {whole:.2} ms (proxy {proxy:.2}, model {model:.2}, \
         back {back:.2})"
    );
}

#[cfg(test)]
mod tests {
    use super::{Curve, Encoding, MODEL, Once, Path, WITH_IT_INSIDE, interface_at_present, spans, spared, version_refused, without_folder};

    #[test]
    fn a_picture_goes_through_the_model_once() {
        let mut once = Once { met: Vec::new(), last: 0 };
        assert!(once.composite(1));
        assert!(!once.composite(1), "a second composite in the frame");
        assert!(once.composite(2), "the next frame's, recorded ahead of the first's present");
        assert!(once.present(1));
        assert!(!once.present(1), "presented again: the model's answer is in it already");
        assert!(!once.composite(2), "the other's present is still to come");
        assert!(once.present(2));
        assert!(once.composite(1), "drawn anew");
        assert!(once.present(1));
    }

    #[test]
    fn the_shader_compiles() {
        let code = crate::host::compile(super::SHADER, windows::core::s!("main"), windows::core::s!("cs_5_1"));
        assert!(code.is_ok_and(|c| !c.is_empty()));
    }

    #[test]
    fn colour_words_and_numbers_out_of_range_are_the_defaults() {
        assert_eq!(Encoding::of(None), Some(Encoding::Srgb));
        assert_eq!(Encoding::of(Some("linear")), Some(Encoding::Linear));
        assert_eq!(Encoding::of(Some("crua")), Some(Encoding::Raw));
        assert_eq!(Encoding::of(Some("pq")), None);
        let plain = Curve { white: 203.0, peak: 1000.0, knee: 0.5, spare: [0.0; 2] };
        assert_eq!(Curve::of(None, None, None), plain);
        assert_eq!(Curve::of(Some("9"), Some("nan"), Some("2")), plain);
        assert_eq!(spared(Some("400, 800")), [400.0, 800.0]);
        for off in [None, Some("0"), Some("800,400"), Some("a,b"), Some("nan,800")] {
            assert_eq!(spared(off), [0.0; 2], "{off:?}");
        }
        assert_eq!(Curve::of(Some("400"), Some("300"), None).peak, 400.0, "the peak is never under the white");
    }

    /// The two passes on WARP (the CPU, never the card), over every PQ code
    /// near grey: a model that changes nothing gives back the same bits, and
    /// one that answers with another picture's proxy gives back that
    /// picture, whatever the encoding.
    #[test]
    fn the_models_change_alone_comes_back_in_hdr10_and_sdr() {
        use super::*;
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};

        const SIZE: [u32; 2] = [1024, 8];
        // SAFETY: plain creation of the software device and its queue.
        let (device, queue) = unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory1().unwrap();
            let warp: IDXGIAdapter = factory.EnumWarpAdapter().unwrap();
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&warp, D3D_FEATURE_LEVEL_11_0, &mut device).unwrap();
            let device = device.unwrap();
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            (device, queue)
        };
        let pass = Pass::new(&device).unwrap();
        let buffer = |kind, bytes: u64, state| {
            let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: bytes,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain creation.
            unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.unwrap();
            made.unwrap()
        };
        let texture = |format, state| {
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(SIZE[0]),
                Height: SIZE[1],
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain creation.
            unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.unwrap();
            made.unwrap()
        };
        // Every code in a row, its three channels a few codes apart; the rows
        // further and further apart. `most`: the brightest code asked.
        let picture = |shift: u32, most: u32| -> Vec<u32> {
            (0..SIZE[0] * SIZE[1])
                .map(|i| {
                    let (x, y) = (i % SIZE[0], i / SIZE[0]);
                    let c = |by: u32| (x + shift + by).min(most);
                    c(0) | c(y / 2) << 10 | c(y) << 20 | 3 << 30
                })
                .collect()
        };
        // `was` and, as the model's answer, the proxy of `other`: what is shown.
        let shown_with = |was: &[u32], other: &[u32], hdr: u32, encoding: Encoding, spare: [f32; 2], anchor: f32| -> Vec<u32> {
            let pitch = SIZE[0] as usize * 4;
            let bytes = (pitch * SIZE[1] as usize) as u64;
            let format = DXGI_FORMAT_R10G10B10A2_UNORM;
            let foot = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: format,
                    Width: SIZE[0],
                    Height: SIZE[1],
                    Depth: 1,
                    RowPitch: pitch as u32,
                },
            };
            let words = |step: Step| {
                let light = [203f32, 1000.0, 0.5].map(f32::to_bits);
                let [from, to] = spare.map(f32::to_bits);
                [SIZE[0], SIZE[1], hdr, encoding as u32, light[0], light[1], light[2], step as u32, from, to, anchor.to_bits(), 1]
            };
            let whole_picture = SIZE.map(|s| s.div_ceil(8));
            // SAFETY: the software device's own objects, each in the state
            // its use asks, alive past the wait for the fence below.
            unsafe {
                let up = [was, other].map(|codes| {
                    let b = buffer(D3D12_HEAP_TYPE_UPLOAD, bytes, D3D12_RESOURCE_STATE_GENERIC_READ);
                    let mut at = std::ptr::null_mut();
                    b.Map(0, None, Some(&mut at)).unwrap();
                    at.cast::<u32>().copy_from_nonoverlapping(codes.as_ptr(), codes.len());
                    b.Unmap(0, None);
                    b
                });
                let pictures = [(); 2].map(|()| texture(format, D3D12_RESOURCE_STATE_COPY_DEST));
                let proxies = [(); 2].map(|()| texture(PROXY, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
                let after = texture(format, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                let down = read_back_buffer(&device, bytes).unwrap();
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList =
                    device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                let placed = |b: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(b),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: foot },
                };
                let whole = |t: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(t),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                for i in 0..2 {
                    list.CopyTextureRegion(&whole(&pictures[i]), 0, 0, 0, &placed(&up[i]), None);
                    list.ResourceBarrier(&[transition(&pictures[i], D3D12_RESOURCE_STATE_COPY_DEST, REST)]);
                    let read = (&pictures[i], format);
                    pass.run(&device, &list, i as u32 * VIEWS, [read; 3], (&proxies[i], PROXY), &words(Step::Proxy), whole_picture);
                    list.ResourceBarrier(&[transition(&proxies[i], D3D12_RESOURCE_STATE_UNORDERED_ACCESS, REST)]);
                }
                let reads = [(&pictures[0], format), (&proxies[0], PROXY), (&proxies[1], PROXY)];
                pass.way_back(&device, &list, 2 * VIEWS, reads, (&after, format), &words, (SIZE, anchor));
                list.ResourceBarrier(&[transition(
                    &after,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )]);
                list.CopyTextureRegion(&placed(&down), 0, 0, 0, &whole(&after), None);
                list.Close().unwrap();
                let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                queue.Signal(&fence, 1).unwrap();
                fence.SetEventOnCompletion(1, Default::default()).unwrap();
                let mut at = std::ptr::null_mut();
                down.Map(0, None, Some(&mut at)).unwrap();
                std::slice::from_raw_parts(at.cast::<u32>(), was.len()).to_vec()
            }
        };
        let shown = |was: &[u32], other: &[u32], hdr: u32, encoding: Encoding, spare: [f32; 2]| {
            shown_with(was, other, hdr, encoding, spare, 0.0)
        };
        let apart = |a: &[u32], b: &[u32]| {
            let code = |v: u32, by: u32| (v >> by & 1023) as i32;
            a.iter().zip(b).flat_map(|(a, b)| [0, 10, 20].map(|by| (code(*a, by) - code(*b, by)).abs())).max().unwrap()
        };
        for encoding in [Encoding::Srgb, Encoding::Linear, Encoding::Raw] {
            for hdr in [0, 1] {
                // All codes, past the peak and out to black: not a bit changes.
                let all = picture(0, 1023);
                assert_eq!(shown(&all, &all, hdr, encoding, [0.0; 2]), all, "{encoding:?} hdr {hdr}");
                // Up to 700 of PQ's codes (some 550 nits): 12 codes up come back as 12 codes up.
                let (was, other) = (picture(0, 700), picture(12, 700));
                let off = apart(&shown(&was, &other, hdr, encoding, [0.0; 2]), &other);
                println!("{encoding:?} hdr {hdr}: at most {off} codes of 1023 off");
                assert!(off <= 4, "{encoding:?} hdr {hdr}: {off}");
            }
        }
        // The highlights spared from 100 to 300 nits (PQ codes 520 and 636 of
        // 1023): the change whole below, none above, some between.
        let (was, other) = (picture(0, 700), picture(12, 700));
        let spared = shown(&was, &other, 1, Encoding::Srgb, [100.0, 300.0]);
        // (The first row is grey: one code for the three channels.)
        let red = |v: &[u32], x: usize| (v[x] & 1023) as i32;
        let moved = |x: usize| red(&spared, x) - red(&was, x);
        println!("spared 100 to 300 nits: moved {} at code 400, {} at 580, {} at 660, of 12 asked", moved(400), moved(580), moved(660));
        assert!((moved(400) - 12).abs() <= 1, "{}", moved(400));
        assert!((2..=10).contains(&moved(580)), "{}", moved(580));
        assert_eq!(moved(660), 0);
        // The anchor. A model that changes nothing: not a bit still. One that
        // only moves every brightness alike (12 codes up, the whole picture):
        // the picture as it was, but for what the curve's bins round.
        let all = picture(0, 1023);
        for encoding in [Encoding::Srgb, Encoding::Linear, Encoding::Raw] {
            assert_eq!(shown_with(&all, &all, 1, encoding, [0.0; 2], 1.0), all, "{encoding:?}");
        }
        let grey = |x: u32| x | x << 10 | x << 20 | 3 << 30;
        let row = |of: &dyn Fn(u32, u32) -> u32| -> Vec<u32> { (0..SIZE[0] * SIZE[1]).map(|i| grey(of(i % SIZE[0], i / SIZE[0]))).collect() };
        let flat = row(&|x, _| 200 + x / 3);
        let lifted = row(&|x, _| 212 + x / 3);
        let whole = apart(&shown_with(&flat, &lifted, 1, Encoding::Srgb, [0.0; 2], 0.0), &flat);
        let none = apart(&shown_with(&flat, &lifted, 1, Encoding::Srgb, [0.0; 2], 1.0), &flat);
        let half = apart(&shown_with(&flat, &lifted, 1, Encoding::Srgb, [0.0; 2], 0.5), &flat);
        println!("anchor: a change of the whole picture shows {whole} codes at 0, {half} at 0.5, {none} at 1");
        assert!((11..=13).contains(&whole) && (4..=8).contains(&half) && none <= 2, "{whole} {half} {none}");
        // What differs from place to place stays: up in one column in two,
        // down in the other (their mean is nothing), at every brightness.
        // (The columns are STRIDE wide, and each is gathered once.)
        let wave = |x: u32| if x / STRIDE % 2 == 0 { 12 } else { 0 };
        let (was, moved) = (row(&|x, _| 206 + x / 3), row(&|x, _| 200 + x / 3 + wave(x)));
        let kept = shown_with(&was, &moved, 1, Encoding::Srgb, [0.0; 2], 1.0);
        let off = apart(&kept, &moved);
        println!("anchor: a change with no mean is kept to {off} codes of 12");
        assert!(off <= 3, "{off}");
    }

    #[test]
    fn a_reason_never_names_the_players_folder() {
        let folder = Path::new(r"X:\Games\Some Title\bin");
        for why in [r"no nvngx_dlssnr.dll in X:\Games\Some Title\bin", r"X:\Games\Some Title\bin\nvngx_dlssnr.dll: not signed"] {
            let said = without_folder(why, folder);
            assert!(!said.contains("Some Title") && said.contains("<its folder>") && said.contains(MODEL), "{said}");
        }
        assert_eq!(without_folder(r"é x:\games\SOME title\BIN\a.dll, X:\Games\Some Title\bin", folder), r"é <its folder>\a.dll, <its folder>");
        assert_eq!(without_folder("nothing of it", folder), "nothing of it");
        assert!(!without_folder(r"X:\Games\Some Title\bin\a.dll: x", Path::new(r"X:\Games\Some Title\bin\")).contains("Some Title"));
    }

    #[test]
    fn the_anchors_word_and_its_shaders_numbers() {
        use super::*;
        assert_eq!([None, Some("0"), Some("2"), Some("-1"), Some("nan"), Some("sim")].map(anchored), [0.0; 6]);
        assert_eq!(anchored(Some(" 0.8 ")), 0.8);
        assert!(SHADER.contains(&format!("#define BINS {BINS}\n")) && SHADER.contains(&format!("#define STRIDE {STRIDE}\n")));
        // One group empties and follows them all; no sum of a 4K frame's
        // pixels, each a whole change, goes past an integer.
        assert_eq!(BINS, 64);
        assert!(u64::from((3840 / STRIDE) * (2160 / STRIDE)) * 4096 < i32::MAX as u64);
        assert_eq!([Step::Proxy, Step::Back, Step::Empty, Step::Gather, Step::Follow].map(|s| s as u32), [0, 1, 2, 3, 4]);
    }

    /// The three ways the title shows its interface.
    #[test]
    fn the_interface_never_goes_through_the_model() {
        let two = interface_at_present(1, true);
        assert!(!two.inside && two.plane && two.planes == 2, "a plane of its own: the scene's texture alone is read");
        let empty = interface_at_present(0, true);
        assert!(!empty.inside && !empty.plane, "its plane left out of this present: still not in the scene");
        assert!(interface_at_present(0, false).inside, "one plane and no composite: drawn into the picture");
        assert!(crate::nr::variable(WITH_IT_INSIDE).is_none());
    }

    #[test]
    fn the_leaked_model_is_not_taken() {
        assert!(version_refused(Some("310.8.0.0")).is_some() && version_refused(None).is_some());
        assert!(version_refused(Some("310.9.16.0")).is_none() && version_refused(Some("310.80.0.0")).is_none());
    }

    #[test]
    fn timestamps_not_taken_are_no_time() {
        assert_eq!(spans([0; 4], 1000), None);
        assert_eq!(spans([5, 4, 6, 7], 1000), None);
        assert_eq!(spans([1, 2, 12, 14], 1000), Some([1.0, 10.0, 2.0]));
    }
}
