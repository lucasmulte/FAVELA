//! FAVELA's ambient light: a stand-in for the indirect light the title traces
//! rays for.
//!
//! With host ray tracing off (`crate::rt`) the title's rays find nothing. Its
//! program that resolves the diffuse light of its screen probes
//! (`CS_ScreenProbes_TemporalResolve_*`) then leaves the sky's light outdoors,
//! nothing indoors (walls are black where no lamp or sun reaches) and, in
//! blocks of the picture's tiles, what the probes' memory held. Right after
//! that program the light is raised to an estimate and bounded by a multiple
//! of it.
//!
//! That a stand-in can be put there, and in which of the program's images,
//! is beloooo's find (VIctory-Belobug-AMD, 06031237, 4f45ab88, cd9f78ce,
//! GPL-3.0-or-later), which puts a constant there, shaded in creases from the
//! scene's depth. The estimate here is worked out from the frame instead, so
//! it follows the hour, the room and its lamps by itself: the light the
//! visible surfaces send out (the title keeps it for its own screen traces:
//! `CS_CacheScreenSpaceRadiance`, the frame before) is averaged in cells, and
//! every point gets the mean of the cells weighted by the share of its
//! surroundings they cover, as a directional value (first-order harmonics at
//! points, taken between them by depth). It comes from this project's engine
//! before this one (`victory-gpu`, `ambient.rs`), with the values its picture
//! was tuned to; what those values leave off there was not brought over.
//!
//! The estimate is of brightness alone. Its colour is the constant's, the
//! same on every pixel, so that no hue of the picture (the dusk sky, a leaf
//! the frame before got wrong) or of what the program left comes back as
//! light; and it is cheap: 32x18 cells, 80x45 points.
//!
//! The program writes two more lights, for the pixels of some materials only
//! (those light passes through: leaves, skin, shades, frosted glass; see
//! [`SIDES`]). Without rays they hold what the first does, and nothing bounds
//! them: they are held to the light put in the first, in its colour.
//!
//! What it assumes: what is not on screen sends out what is (with a slow mean
//! of the last seconds, so that turning into a dark corner is not black at
//! once). No occlusion but the creases'.
//!
//! Every ray that misses gets the sky it looks at from the title's miss
//! program (`CS_RayMiss`, one texel a ray). Without structures every ray
//! misses, and indoors the sky stands in the reflections: each is held to a
//! multiple of the slow mean of the visible light, in its own colour; where it
//! is many times that (a room by day) the mean itself stands there, colour and
//! all, or metal and eyes would show a dim sky through the ceiling.
//!
//! With host ray tracing on ([`Form::Rays`]) the rays' light is kept and only
//! held between the estimate and a multiple of it, in its own colour; the
//! other lights are rid of values that are no number, and the missed rays
//! are the title's, unless the program that traces the reflections still runs
//! without the host's structures (`crate::rt::reflections_unmet`): then they
//! are held as above. That form runs only when it is asked for (a strength set
//! in the menu or by `LARP_AMBIENT`).
//!
//! The passes are recorded into the title's list right after its dispatch
//! (`crate::draw` `State::ambient`), on the textures that dispatch was given:
//! they are in the layouts its own use needs, and the title's next barrier on
//! them waits for our writes as for its own. The views are ours, in slots of
//! the heap the list has set; the root signature and the pipeline are ours,
//! and the next dispatch sets the title's again. Where a view is missing or
//! not of the kind expected nothing is recorded for that dispatch, and that
//! is said once.
//!
//! Variables, read once (`docs/environment-variables.md`): `LARP_AMBIENT`
//! (through the menu's option, live there), `LARP_AMBIENT_SHADE`,
//! `LARP_AMBIENT_FILL`, `LARP_AMBIENT_MISS`, `LARP_AMBIENT_RT`,
//! `LARP_AMBIENT_EVERY`, `LARP_AMBIENT_MOST`, `LARP_AMBIENT_SIDES`.
//!
//! The creases are read from 12 samples a pixel, turned by a noise of the
//! pixel's own and not blurred: over a wide radius the shade's edges come out
//! frayed. Depth takes whatever is in front to be solid all the way back, so
//! a blade of grass shades what is behind it as a wall would.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

use crate::host::{HostList, host};

/// Programs of the title the stand-in follows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Role {
    /// Resolves the diffuse light.
    Resolve,
    /// Keeps the light visible surfaces send out.
    Radiance,
    /// Writes, for each ray that found nothing, the sky it looks at.
    Miss,
}

/// A compute program's part in this, by its name in the container. The rays'
/// miss is `CS_RayMiss_<hash>`, not `CS_RayMiss_Volumetrics_<hash>` (the
/// air's, another image) nor `CS_ScreenProbe_RayMiss_<hash>` (the probes', a
/// buffer).
pub(crate) fn role(container: &[u8]) -> Option<Role> {
    // (Every name of the three starts so: most programs are told by one look.)
    let mut at = 0;
    while let Some(next) = container[at..].windows(4).position(|w| w == b"CS_S" || w == b"CS_C" || w == b"CS_R") {
        let name = &container[at + next..];
        if name.starts_with(b"CS_ScreenProbe_RayMiss") || name.starts_with(b"CS_RayMiss_Volumetrics") {
            return None;
        }
        for (start, role) in [
            (&b"CS_ScreenProbes_TemporalResolve"[..], Role::Resolve),
            (b"CS_CacheScreenSpaceRadiance", Role::Radiance),
            (b"CS_RayMiss_", Role::Miss),
        ] {
            if name.starts_with(start) {
                return Some(role);
            }
        }
        at += next + 4;
    }
    None
}

/// Where the resolve writes the diffuse light (R9G9B9E5 as 32-bit integers)
/// and reads the scene's depth, and where the other writes the light of
/// visible surfaces: root parameter and place in its table, in dwords.
pub(crate) const LIGHT: (u8, u32) = (1, 176);
pub(crate) const DEPTH: (u8, u32) = (0, 464);
pub(crate) const RADIANCE: (u8, u32) = (1, 16);
/// Where the rays' miss writes the sky its rays look at (R11G11B10).
pub(crate) const MISS: (u8, u32) = (1, 104);
/// Where the resolve writes the first light when it packs it by hand, to tell
/// whether it is [`LIGHT`]'s image.
pub(crate) const LIGHT_PACKED: (u8, u32) = (1, 184);
/// The resolve's other lights, in dwords of the first light's table. It
/// writes them only where the pixel's material has bit 2 (dword 152 packed,
/// or 200 as floats, and a copy as floats at 192) or bit 3 (160 packed or 168
/// as floats) set. Which of the two ways it is in, a constant of its own says
/// (0: floats, and the first light goes to [`LIGHT`]; else packed, and it
/// goes to [`LIGHT_PACKED`]); each is taken as its image is.
pub(crate) const SIDES: [u32; 5] = [168, 192, 200, 152, 160];
/// Those it writes only when it packs by hand. The other way round they hold
/// whatever was bound there, so they are taken only when both places of the
/// first light show one texture (then which way it is cannot be told here).
pub(crate) const SIDES_PACKED: [u32; 2] = [152, 160];

/// `DXGI_FORMAT_R32_UINT`, which holds the R9G9B9E5 light.
pub(crate) const PACKED: i32 = 42;
/// `DXGI_FORMAT_R11G11B10_FLOAT`.
pub(crate) const FLOATS: i32 = 26;

/// How one of the resolve's other lights in `format` is bound: as floats,
/// packed as the first is, or not at all.
pub(crate) fn side_floats(format: i32) -> Option<bool> {
    match format {
        PACKED => Some(false),
        // R32G32B32A32, R16G16B16A16, R11G11B10.
        2 | 10 | FLOATS => Some(true),
        _ => None,
    }
}

// ----- Settings -----

/// The strength where none is asked for: the share of the estimate the
/// picture was tuned with.
pub const STRENGTH: f32 = 1.3;
/// The most a strength is.
pub const STRENGTH_MOST: f64 = 4.0;

/// The strength asked for as an `f32`'s bits, [`AUTO`] for none.
static ASKED: AtomicU32 = AtomicU32::new(AUTO);
const AUTO: u32 = u32::MAX;

/// Asks for a strength, 0 (off) to [`STRENGTH_MOST`], taken at the title's
/// next program followed; none: [`STRENGTH`].
pub fn ask(strength: Option<f64>) {
    let bits = match strength.filter(|s| s.is_finite()) {
        Some(s) => (s.clamp(0.0, STRENGTH_MOST) as f32).to_bits(),
        None => AUTO,
    };
    ASKED.store(bits, Relaxed);
}

/// Which light the estimate is put against.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Form {
    /// The title's rays meet nothing: the estimate, and what the program left
    /// as far as it can be true.
    StandIn,
    /// They meet the host's structures: their light, held to a band around
    /// the estimate.
    Rays,
}

/// The form and the strength in effect, if any: `asked` (bits, or [`AUTO`]),
/// `rays` whether the host traces the title's rays, `band` whether their
/// light is to be bounded at all.
fn in_effect(asked: u32, rays: bool, band: bool) -> Option<(Form, f32)> {
    let level = if asked == AUTO { STRENGTH } else { f32::from_bits(asked) };
    if level <= 0.0 || (rays && !band) {
        return None;
    }
    Some((if rays { Form::Rays } else { Form::StandIn }, level))
}

/// What the variables set.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Set {
    /// The creases' strength and radius in metres.
    shade: [f32; 2],
    /// The estimate is never under this share of the room's light, and the
    /// creases take that floor down to the second at most.
    fill: Option<[f32; 2]>,
    /// The missed rays' bound: a multiple of the visible light's slow mean,
    /// and the least the bound is.
    miss: Option<[f32; 2]>,
    /// The band on the rays' light, as multiples of the estimate.
    rays: Option<[f32; 2]>,
    /// Every how many frames a point is worked out.
    every: u32,
    /// What the title's light counts for at most, as a multiple of the
    /// estimate.
    most: f32,
    /// The most and the least the other lights are, as multiples of the
    /// first; the most 0: never bounded.
    sides: [f32; 2],
}

impl Default for Set {
    /// The values the picture was tuned with, with no ray tracing.
    fn default() -> Self {
        Set {
            shade: [1.0, 1.5],
            fill: Some([0.25, 0.4]),
            miss: Some([2.0, 0.0]),
            rays: Some([1.0, 1.5]),
            every: 1,
            most: 4.0,
            sides: [1.0, 0.0],
        }
    }
}

fn is_off(text: &str) -> bool {
    matches!(text.trim(), "0" | "off")
}

/// One or two numbers of 0 or more, with a comma between.
fn pair(text: &str) -> Option<(f32, Option<f32>)> {
    let number = |t: &str| t.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.0);
    match text.split_once(',') {
        Some((a, b)) => Some((number(a)?, Some(number(b)?))),
        None => Some((number(text)?, None)),
    }
}

impl Set {
    /// As the variables `var` gives; one that is not what it takes leaves the
    /// default, and its name goes into `wrong`.
    fn of(var: impl Fn(&str) -> Option<String>, wrong: &mut Vec<&'static str>) -> Self {
        let mut set = Set::default();
        let mut take = |name: &'static str, to: &mut dyn FnMut(&str) -> Option<()>| {
            if let Some(text) = var(name).filter(|t| !t.trim().is_empty())
                && to(&text).is_none()
            {
                wrong.push(name);
            }
        };
        take("LARP_AMBIENT_SHADE", &mut |t| {
            let (strength, radius) = pair(t)?;
            set.shade = [strength.min(8.0), radius.unwrap_or(set.shade[1]).clamp(0.01, 16.0)];
            Some(())
        });
        take("LARP_AMBIENT_FILL", &mut |t| {
            set.fill = if is_off(t) {
                None
            } else {
                let (share, open) = pair(t)?;
                Some([share.clamp(0.01, 4.0), open.unwrap_or(0.5).min(1.0)])
            };
            Some(())
        });
        take("LARP_AMBIENT_MISS", &mut |t| {
            set.miss = if is_off(t) {
                None
            } else {
                // (Under 1 the sky in a reflection would be darker than the
                // room it is seen from.)
                let (k, floor) = pair(t)?;
                Some([k.clamp(1.0, 64.0), floor.unwrap_or(0.0).min(65504.0)])
            };
            Some(())
        });
        take("LARP_AMBIENT_RT", &mut |t| {
            set.rays = if is_off(t) {
                None
            } else {
                let (least, most) = t.split_once(',')?;
                // `found`: the estimate itself, so that the band never leaves
                // the picture darker than the stand-in would.
                let found = least.trim() == "found";
                let least = if found { 1.0 } else { pair(least)?.0.min(64.0) };
                let most = pair(most).filter(|m| m.1.is_none() && m.0 > 0.0)?.0.clamp(0.001, 64.0);
                Some(if found { [least, most.max(least)] } else { [least.min(most), most] })
            };
            Some(())
        });
        take("LARP_AMBIENT_EVERY", &mut |t| {
            set.every = t.trim().parse::<u32>().ok()?.clamp(1, 8);
            Some(())
        });
        take("LARP_AMBIENT_MOST", &mut |t| {
            set.most = pair(t).filter(|m| m.1.is_none())?.0.min(64.0);
            Some(())
        });
        take("LARP_AMBIENT_SIDES", &mut |t| {
            let (most, least) = if is_off(t) { (0.0, None) } else { pair(t)? };
            let most = most.min(64.0);
            set.sides = [most, least.unwrap_or(0.0).min(most)];
            Some(())
        });
        set
    }
}

fn set() -> &'static Set {
    static SET: OnceLock<Set> = OnceLock::new();
    SET.get_or_init(|| {
        let mut wrong = Vec::new();
        let set = Set::of(|name| std::env::var(name).ok(), &mut wrong);
        if !wrong.is_empty() {
            tracing::warn!("FAVELA ambient light: not values these take, their defaults are used: {}", wrong.join(", "));
        }
        set
    })
}

/// What is to be recorded after a program of `role` now: the form and the
/// strength, if anything is.
pub(crate) fn wanted(role: Role) -> Option<(Form, f32)> {
    let Some((form, level)) = in_effect(ASKED.load(Relaxed), crate::rt::delivers(), set().rays.is_some()) else {
        // Once on again it begins with the light of that moment, not of this one.
        KEPT.store(false, Relaxed);
        return None;
    };
    (role != Role::Miss || (set().miss.is_some() && holds_miss(form, crate::rt::reflections_unmet())))
        .then_some((form, level))
}

/// Whether the missed rays' sky is held: the rays' own miss is the title's
/// while they meet things, and `unmet` says that the reflections' meet none.
fn holds_miss(form: Form, unmet: bool) -> bool {
    form == Form::StandIn || unmet
}

// ----- The programs -----

const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=13, b0), DescriptorTable(SRV(t0)), DescriptorTable(UAV(u0)), UAV(u1), UAV(u2), DescriptorTable(UAV(u3))"
#define CX 32
#define CY 18
#define CELLS (CX * CY)
#define PX 80
#define PY 45
cbuffer Set : register(b0) {
    float level; float strength; float radius; float near;
    float tan_y; uint width; uint height; float follow;
    float most; uint every; uint turn; float sides;
    float least;
};
Texture2D<float> depth : register(t0);
// Cells: the light they send out (then, at CELLS, the slow mean), from
// CELLS + 1 on where they are.
RWStructuredBuffer<float4> cells : register(u1);
// A point: how bright its surroundings are (w) and from where (xyz). No
// colour: the estimate is of brightness alone.
RWStructuredBuffer<float4> points : register(u2);
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
// The estimate's colour, that of beloooo's constant, under which leaves are
// green.
static const float3 WARM = float3(1.0, 0.98, 0.94);

// The point seen at a texel, in metres from the eye (x right, y up, z away).
float3 seen(int2 p, float2 size) {
    float d = depth.Load(int3(clamp(p, int2(0, 0), int2(size) - 1), 0));
    float z = min(near / max(d, 1e-7), 1000.0);
    float2 ndc = (float2(p) + 0.5) / size * 2.0 - 1.0;
    return float3(ndc.x * tan_y * size.x / size.y * z, -ndc.y * tan_y * z, z);
}

#ifdef KEEP
RWTexture2D<float3> radiance : register(u0);
[RootSignature(RS)]
[numthreads(8, 4, 1)]
void keep(uint3 at : SV_DispatchThreadID) {
    if (at.x >= CX || at.y >= CY) return;
    uint w, h;
    radiance.GetDimensions(w, h);
    float3 sum = 0;
    for (uint y = 0; y < 8; y++) for (uint x = 0; x < 8; x++) {
        uint2 p = uint2((float2(at.xy) + (float2(x, y) + 0.5) / 8.0) * float2(w, h) / float2(CX, CY));
        float3 c = max(radiance[p], 0.0);
        c = any(isnan(c)) || any(isinf(c)) ? 0.0 : c;
        // Lamps and glints count, but not for everything.
        sum += c / max(1.0, dot(c, LUMA) / 20.0);
    }
    cells[at.y * CX + at.x] = float4(sum / 64.0, 1.0);
}
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void mean() {
    float3 sum = 0;
    for (uint i = 0; i < CELLS; i++) sum += cells[i].rgb;
    float4 was = cells[CELLS];
    float3 now = sum / CELLS;
    cells[CELLS] = float4(was.a > 0.0 ? lerp(was.rgb, now, follow) : now, 1.0);
}
#endif

#ifdef PLACE
[RootSignature(RS)]
[numthreads(8, 4, 1)]
void place(uint3 at : SV_DispatchThreadID) {
    if (at.x >= CX || at.y >= CY) return;
    float2 size = float2(width, height);
    float3 p = seen(int2((float2(at.xy) + 0.5) * size / float2(CX, CY)), size);
    cells[CELLS + 1 + at.y * CX + at.x] = float4(p, p.z * p.z);
}
#endif

#ifdef GATHER
// One row of points in `every` a frame: the rows of this turn are the only
// threads there are.
[RootSignature(RS)]
[numthreads(16, 1, 1)]
void gather(uint3 at : SV_DispatchThreadID) {
    uint n = max(every, 1u);
    uint2 q = uint2(at.x, at.y * n + turn % n);
    if (q.x >= PX || q.y >= PY) return;
    float2 size = float2(width, height);
    float3 p = seen(int2((float2(q) + 0.5) * size / float2(PX, PY)), size);
    float r2 = 0.25 + 0.0025 * p.z * p.z;
    float whole = 0, lit = 0;
    float3 toward = 0, from = 0;
    for (uint i = 0; i < CELLS; i++) {
        float4 c = cells[CELLS + 1 + i];
        // Brightness alone: whatever colour the cell shows (the dusk sky, a
        // leaf the last frame got wrong) stays out of the light.
        float L = dot(cells[i].rgb, LUMA);
        float3 d = c.xyz - p;
        float dd = dot(d, d);
        float w = c.w / (dd + r2);
        float3 dir = d / sqrt(dd + 0.25 * r2);
        whole += w;
        toward += w * dir;
        lit += w * L;
        from += w * L * dir;
    }
    whole = max(whole, 1e-6);
    lit /= whole;
    toward /= whole;
    points[q.y * PX + q.x] = float4(from / whole - lit * toward, lit);
}
#endif

#if defined(RAISE) || defined(SIDE)
RWTexture2D<uint> light : register(u0);
// R9G9B9E5 in a 32-bit integer (nine bits each of red, green and blue, then
// the shared exponent; the title's own packing, and DXGI's).
float3 unpack(uint v) {
    return float3(v & 511, (v >> 9) & 511, (v >> 18) & 511) * exp2(float(v >> 27) - 24.0);
}
uint pack(float3 c) {
    c = clamp(c, 0.0, 65408.0);
    float top = max(c.r, max(c.g, c.b));
    int e = clamp(int(floor(log2(max(top, 1e-9)))) + 16, 0, 31);
    float scale = exp2(float(24 - e));
    if (top * scale >= 511.5) { e = min(e + 1, 31); scale = exp2(float(24 - e)); }
    uint3 m = min(uint3(c * scale + 0.5), 511u);
    return m.r | (m.g << 9) | (m.b << 18) | (uint(e) << 27);
}
#endif

#ifdef RAISE
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void raise(uint3 at : SV_DispatchThreadID) {
    float2 size = float2(width, height);
    if (at.x >= width || at.y >= height) return;
    int2 p = int2(at.xy);
    float3 c = seen(p, size);
    float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx) + float3(0, 0, -1e-9));
    if (dot(n, c) > 0.0) n = -n;
    // How open it is (as in beloooo's cd9f78ce).
    float open = 1.0;
    float px = min(radius * size.y / (2.0 * tan_y * c.z), 128.0);
    float noise = frac(52.9829189 * frac(dot(float2(p), float2(0.06711056, 0.00583715))));
    if (strength > 0.0 && px >= 1.5 && c.z < 400.0) {
        float sum = 0.0;
        const int N = 12;
        for (int i = 0; i < N; i++) {
            float a = i * 2.399963 + noise * 6.2831853;
            float2 o = float2(cos(a), sin(a)) * (sqrt((i + 0.5) / N) * px);
            float3 v = seen(p + int2(round(o)), size) - c;
            float vv = dot(v, v);
            float over = dot(v, n) - 0.004 * c.z - 0.005;
            sum += max(over, 0.0) / sqrt(vv + 1e-6) * saturate(1.0 - vv / (radius * radius));
        }
        open = saturate(1.0 - strength * 2.0 * sum / N);
    }
    // Between the four points around, those at its own depth first; which
    // four is dithered a little.
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5 + (noise - 0.5) * 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 s = 0;
    float sum = 0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float z = seen(int2((float2(q) + 0.5) * size / float2(PX, PY)), size).z;
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        float w = (b.x * b.y + 1e-3) / (0.02 + abs(z - c.z) / c.z);
        s += w * points[q.y * PX + q.x];
        sum += w;
    }
    // One factor for the direction, the same for red, green and blue.
    float turned = clamp(1.0 + 1.2 * dot(s.xyz, n) / max(s.w, 1e-9), 0.2, 2.5);
    float3 room = cells[CELLS].rgb;
    float found = lerp(s.w / sum * turned, dot(room, LUMA), 0.2) * level * open;
#ifdef FILL_SHARE
    // Never under FILL_SHARE of the room's light at the level, which the
    // direction does not take down (the side away from the light) and the
    // creases take down to FILL_OPEN at most (eyes, under the nose and chin
    // keep some shade, none goes black).
    found = max(found, FILL_SHARE * dot(room, LUMA) * level * max(open, FILL_OPEN));
#endif
    float3 tint = WARM / dot(WARM, LUMA);
    // What the program left counts as far as it can be true, and by its
    // brightness alone: the sky's light outdoors, not the blocks of other
    // memory, and not their colour.
    float has = dot(unpack(light[p]), LUMA);
#ifndef RAYS_LEAST
    light[p] = pack(tint * max(found, min(has, found * most)));
#else
    // The title's rays meet things: what they left is held between RAYS_LEAST
    // and RAYS_MOST times the estimate. Inside the band it is as the rays left
    // it, colour too; above, it is dimmed in its own colour; below, what is
    // missing is added in the estimate's (a dim pixel of some hue is not made
    // a bright one of that hue).
    float3 traced = unpack(light[p]);
    float kept = clamp(min(has, found * most), RAYS_LEAST * found, RAYS_MOST * found);
    float3 own = has > 1e-9 ? traced * (min(has, kept) / has) : 0.0;
    light[p] = pack(own + tint * max(kept - has, 0.0));
#endif
}
#endif

#ifdef SIDE
// The program's other lights (it writes them for some materials only:
// leaves, skin, cloth and glass that light passes through): no brighter than
// a multiple of the light just written (and no darker than another), and of
// its colour. Where the program left nothing, nothing.
#ifdef SIDE_FLOAT
RWTexture2D<float4> other : register(u3);
#else
RWTexture2D<uint> other : register(u3);
#endif
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void bound_side(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    int2 p = int2(at.xy);
#ifdef SIDE_FLOAT
    float4 whole = other[p];
    float3 s = whole.rgb;
#else
    uint whole = other[p];
    float3 s = unpack(whole);
#endif
#ifdef SIDE_SCRUB
    // With the rays' light: a value with a channel that is no number, infinite
    // (all exponent bits set, told by its bits so that no optimization takes
    // the test away) or at the packed format's top (what an overflow packs to)
    // is taken as missing. No other texel is written.
    if (any((asuint(s) & 0x7f800000) == 0x7f800000) || any(s >= 65408.0)) {
#ifdef SIDE_FLOAT
        other[p] = float4(0.0, 0.0, 0.0, whole.a);
#else
        other[p] = 0;
#endif
    }
#else
    if (any((asuint(s) & 0x7f800000) == 0x7f800000)) s = 0.0;
    s = max(s, 0.0);
    float has = dot(s, LUMA);
#ifdef SIDE_FLOAT
    // (What is no number is not left for the title to read.)
    if (!(has > 0.0)) {
        if (any((asuint(whole.rgb) & 0x7f800000) == 0x7f800000)) other[p] = float4(0.0, 0.0, 0.0, whole.a);
        return;
    }
#else
    if (!(has > 0.0)) return;
#endif
    float3 m = unpack(light[p]);
    float front = dot(m, LUMA);
    float3 out_ = front > 1e-9 ? m * (min(max(has, least * front), sides * front) / front) : 0.0;
#ifdef SIDE_FLOAT
    other[p] = float4(out_, whole.a);
#else
    other[p] = pack(out_);
#endif
#endif
}
#endif

#ifdef MISS_CAP
// The sky the title's missed rays see (one texel a ray, R11G11B10), held to
// MISS_CAP times the slow mean of the light visible surfaces send out, but
// never under MISS_FLOOR, by its brightness alone: the colour is kept. From
// twice the bound on it turns into that mean, colour and all, and is it from
// six times on: so much brighter than all there is to see, the sky is not
// what stands around (a room by day). A
// value with a channel that is no number or infinite is nothing. What is
// dark, nothing (a ray that did not miss) or already under the bound is not
// written.
RWTexture2D<float3> missed : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void bound_miss(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    int2 p = int2(at.xy);
    float3 c = missed[p];
    if (any((asuint(c) & 0x7f800000) == 0x7f800000)) {
        missed[p] = 0.0;
        return;
    }
    float has = dot(c, LUMA);
    if (!(has > 0.0)) return;
    float3 mean = max(cells[CELLS].rgb, 0.0);
    float cap = max(MISS_CAP * dot(mean, LUMA), MISS_FLOOR);
    if (has > cap) missed[p] = lerp(c * (cap / has), max(mean, MISS_FLOOR), smoothstep(2.0 * cap, 6.0 * cap, has));
}
#endif
"#;

/// Root constants the programs take.
const WORDS: usize = 13;
const CELLS: u64 = 32 * 18;
const CELL_BYTES: u64 = (2 * CELLS + 1) * 16;
const POINT_ROWS: u32 = 45;
const POINT_BYTES: u64 = 80 * POINT_ROWS as u64 * 16;

struct Pass {
    root: ID3D12RootSignature,
    keep: ID3D12PipelineState,
    mean: ID3D12PipelineState,
    place: ID3D12PipelineState,
    gather: ID3D12PipelineState,
    /// By [`Form`]: the second only with the band set.
    raise: [Option<ID3D12PipelineState>; 2],
    /// The other lights' bound by [`Form`], packed and as floats.
    side: [[ID3D12PipelineState; 2]; 2],
    miss: Option<ID3D12PipelineState>,
    cells: ID3D12Resource,
    points: ID3D12Resource,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn make(
    device: &ID3D12Device,
    set: &Set,
    buffer: impl Fn(u64) -> Option<ID3D12Resource>,
) -> windows::core::Result<Pass> {
    let mut root: Option<ID3D12RootSignature> = None;
    let mut pipeline = |part: &str, entry| -> windows::core::Result<ID3D12PipelineState> {
        let code = crate::host::compile(&format!("#define {part}\n{SOURCE}"), entry, s!("cs_5_1"))?;
        // SAFETY: the root signature is inside the shader; plain creations.
        unsafe {
            if root.is_none() {
                root = Some(device.CreateRootSignature(0, &code)?);
            }
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            device.CreateComputePipelineState(&desc)
        }
    };
    let fill = set.fill.map_or(String::new(), |[share, open]| {
        format!("\n#define FILL_SHARE {share:?}\n#define FILL_OPEN {open:?}")
    });
    let keep = pipeline("KEEP", s!("keep"))?;
    let mean = pipeline("KEEP", s!("mean"))?;
    let place = pipeline("PLACE", s!("place"))?;
    let gather = pipeline("GATHER", s!("gather"))?;
    let raise = [
        Some(pipeline(&format!("RAISE{fill}"), s!("raise"))?),
        match set.rays {
            Some([least, most]) => Some(pipeline(
                &format!("RAISE{fill}\n#define RAYS_LEAST {least:?}\n#define RAYS_MOST {most:?}"),
                s!("raise"),
            )?),
            None => None,
        },
    ];
    let mut side = |part: &str| -> windows::core::Result<[ID3D12PipelineState; 2]> {
        Ok([pipeline(part, s!("bound_side"))?, pipeline(&format!("{part}\n#define SIDE_FLOAT"), s!("bound_side"))?])
    };
    let side = [side("SIDE")?, side("SIDE\n#define SIDE_SCRUB")?];
    let miss = match set.miss {
        Some([k, floor]) => {
            Some(pipeline(&format!("MISS_CAP {k:?}\n#define MISS_FLOOR {floor:?}"), s!("bound_miss"))?)
        }
        None => None,
    };
    let made = |bytes| buffer(bytes).ok_or_else(windows::core::Error::empty);
    Ok(Pass {
        root: root.ok_or_else(windows::core::Error::empty)?,
        keep,
        mean,
        place,
        gather,
        raise,
        side,
        miss,
        cells: made(CELL_BYTES)?,
        points: made(POINT_BYTES)?,
    })
}

static PASS: OnceLock<Option<Pass>> = OnceLock::new();

/// The passes, once made: on a thread of their own from the first ask on, so
/// that no frame waits for the compiler. None until then, or if they cannot
/// be made (said).
fn pass() -> Option<&'static Pass> {
    static BEGUN: AtomicBool = AtomicBool::new(false);
    if let Some(made) = PASS.get() {
        return made.as_ref();
    }
    if !BEGUN.swap(true, Relaxed) {
        let spawned = std::thread::Builder::new().name("ambient light".into()).spawn(|| {
            let begun = std::time::Instant::now();
            let made = host().and_then(|host| {
                make(&host.device, set(), |bytes| host.uav_buffer(crate::hostmem::Pool::Bind, bytes))
                    .inspect_err(|e| tracing::warn!(error = %e, "FAVELA ambient light: its passes could not be made, it is off"))
                    .ok()
            });
            if made.is_some() {
                tracing::info!(set = ?set(), ms = begun.elapsed().as_millis() as u64, "FAVELA ambient light: its passes are made");
            }
            let _ = PASS.set(made);
        });
        if spawned.is_err() {
            let _ = PASS.set(None);
        }
    }
    None
}

// ----- Recording -----

/// What the passes read and write, as views in the heap the list has set.
pub(crate) struct Views {
    /// The image the title's program just wrote.
    pub(crate) image: D3D12_GPU_DESCRIPTOR_HANDLE,
    /// The scene's depth, for [`Role::Resolve`]; none of the other programs
    /// reads it (their table is then the image's, never read).
    pub(crate) depth: D3D12_GPU_DESCRIPTOR_HANDLE,
    /// The size of the image.
    pub(crate) size: [u32; 2],
    /// The resolve's other lights, and whether as floats (else packed as the
    /// first is).
    pub(crate) sides: [Option<(D3D12_GPU_DESCRIPTOR_HANDLE, bool)>; SIDES.len()],
}

/// The light of a frame has been kept: the estimate has something to begin
/// with.
static KEPT: AtomicBool = AtomicBool::new(false);
/// How often each role was followed (the resolve's: which rows of points are
/// worked out).
static RUNS: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
/// The resolve's last passes, for the menu's line: width, height, the form.
static LAST: AtomicU64 = AtomicU64::new(0);

/// Whether the passes can follow a program of `role` now: they are made, and
/// the light of a frame has been kept where they need it.
pub(crate) fn ready(role: Role) -> bool {
    pass().is_some() && (role == Role::Radiance || KEPT.load(Relaxed))
}

/// After the title's program of `role`, in `list` with the heap of the views
/// set. Replaces the list's compute root signature and pipeline; false if it
/// recorded nothing.
pub(crate) fn after(list: &HostList, role: Role, (form, level): (Form, f32), views: &Views) -> bool {
    let Some(pass) = pass().filter(|_| ready(role)) else {
        return false;
    };
    // FAVELA: a pass of ours on the title's list: never left out of its
    // submission as untouched (`HostList::skippable_after_steps`).
    list.noted_barrier();
    let runs = RUNS[role as usize].fetch_add(1, Relaxed);
    if role == Role::Resolve {
        LAST.store(u64::from(views.size[0]) << 32 | u64::from(views.size[1]) << 1 | form as u64, Relaxed);
        if runs == 256 {
            let [resolves, kept, missed] = [0, 1, 2].map(|i: usize| RUNS[i].load(Relaxed));
            tracing::info!(resolves, kept, missed, "FAVELA ambient light: how often its passes ran");
        }
    }
    // The first light kept, or the first since it was off: the slow mean begins with it.
    let runs = if role == Role::Radiance && !KEPT.load(Relaxed) { 0 } else { runs };
    list.keep(&pass.cells);
    list.keep(&pass.points);
    crate::cardzones::own(list, "layer: FAVELA ambient light");
    // SAFETY: an open list with the heap of the views set; the title's program
    // has just used the textures of the views in the same way, so they are in
    // the layouts these need; buffers the list keeps.
    unsafe { record(&list.list, pass, set(), role, (form, level), runs, views) };
    if role == Role::Radiance {
        KEPT.store(true, Relaxed);
    }
    true
}

/// Records the passes after a program of `role`, the `runs`-th of them.
///
/// # Safety
/// `l` is open, with the heap of the views set, the views' textures in
/// unordered access (the depth readable by compute programs), and whoever
/// submits it keeps all of that and `pass` until it has run.
unsafe fn record(
    l: &ID3D12GraphicsCommandList,
    pass: &Pass,
    set: &Set,
    role: Role,
    (form, level): (Form, f32),
    runs: u32,
    views: &Views,
) {
    // The first time every point is worked out.
    let every = if runs == 0 { 1 } else { set.every };
    let words: [u32; WORDS] = [
        level.to_bits(),
        set.shade[0].to_bits(),
        set.shade[1].to_bits(),
        // The near plane in metres and the tangent of half the view's height:
        // the title's usual ones (a zoom's are not read, and turn the creases'
        // size alone).
        0.1f32.to_bits(),
        0.45f32.to_bits(),
        views.size[0],
        views.size[1],
        (if runs == 0 { 1.0f32 } else { 0.04 }).to_bits(),
        set.most.to_bits(),
        every,
        runs,
        set.sides[0].to_bits(),
        set.sides[1].to_bits(),
    ];
    let wait = || {
        let barrier = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
        // SAFETY: an open list; the barrier names no resource.
        unsafe { l.ResourceBarrier(&[barrier]) };
    };
    let run = |pso: &ID3D12PipelineState, x, y| {
        // SAFETY: an open list with everything set.
        unsafe {
            l.SetPipelineState(pso);
            l.Dispatch(x, y, 1);
        }
        wait();
    };
    let groups = views.size.map(|n| n.div_ceil(8));
    // SAFETY: as the caller says.
    unsafe {
        wait();
        l.SetComputeRootSignature(&pass.root);
        l.SetComputeRoot32BitConstants(0, WORDS as u32, words.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, views.depth);
        l.SetComputeRootDescriptorTable(2, views.image);
        l.SetComputeRootUnorderedAccessView(3, pass.cells.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(4, pass.points.GetGPUVirtualAddress());
        // (Never unset, whichever passes run.)
        l.SetComputeRootDescriptorTable(5, views.image);
    }
    match role {
        Role::Radiance => {
            run(&pass.keep, 4, 5);
            run(&pass.mean, 1, 1);
        }
        Role::Miss => {
            if let Some(miss) = &pass.miss {
                run(miss, groups[0], groups[1]);
            }
        }
        Role::Resolve => {
            run(&pass.place, 4, 5);
            run(&pass.gather, 5, POINT_ROWS.div_ceil(every));
            let Some(raise) = &pass.raise[form as usize] else {
                return;
            };
            run(raise, groups[0], groups[1]);
            if form == Form::StandIn && set.sides[0] <= 0.0 {
                return;
            }
            for (view, floats) in views.sides.iter().flatten() {
                // SAFETY: as above.
                unsafe { l.SetComputeRootDescriptorTable(5, *view) };
                run(&pass.side[form as usize][usize::from(*floats)], groups[0], groups[1]);
            }
        }
    }
}

/// For the menu: how it stands.
pub fn status() -> String {
    use larp_core::i18n::{format, text};
    let Some((_, level)) = in_effect(ASKED.load(Relaxed), crate::rt::delivers(), set().rays.is_some()) else {
        return text("status.ambient_off").to_owned();
    };
    let last = LAST.load(Relaxed);
    if matches!(PASS.get(), Some(None)) {
        return text("status.ambient_failed").to_owned();
    }
    if last == 0 {
        return text("status.ambient_waiting").to_owned();
    }
    let size = format!("{}x{}", last >> 32, (last as u32) >> 1);
    let key = if last & 1 == Form::Rays as u64 { "status.ambient_rays" } else { "status.ambient_on" };
    format(key, &[&format!("{level}"), &size])
}

#[cfg(test)]
mod tests;
