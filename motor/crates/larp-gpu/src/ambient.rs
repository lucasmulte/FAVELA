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
//! `LARP_AMBIENT_EVERY`, `LARP_AMBIENT_MOST`, `LARP_AMBIENT_SIDES`,
//! `LARP_AMBIENT_NEAR`, `LARP_AMBIENT_DEPTH`, `LARP_AMBIENT_TELL`,
//! `LARP_AMBIENT_PAINT`.
//!
//! The scene's depth (FAVELA, 20/12): the resolve reads one depth-stencil
//! texture at two places of its table, its depth plane at [`DEPTH`] and its
//! stencil plane at [`STENCIL`], and the passes were given the second: a view
//! whose red channel holds nothing, so that every point was read as 1000 m
//! away. `LARP_AMBIENT_DEPTH=688` gives them the first, without host ray
//! tracing only; until pictures prove it the old place is the default. With it
//! the creases' shade and the estimate's direction, which no distance had kept
//! from doing anything, begin to count too, in rooms as well.
//! `LARP_AMBIENT_TELL` says in the log what the passes read,
//! `LARP_AMBIENT_PAINT` shows it in the picture.
//!
//! Without rays the light the title's program leaves is the whole sky's on
//! every point, under a roof too: its rays meet no roof. `LARP_SEMRT_ROOF`
//! takes it away by what is seen overhead, `LARP_SEMRT_SKY_TINT` gives what is
//! left of it the colour of the sky the missed rays saw, `LARP_SEMRT_OPEN`
//! gives the open air a strength of its own and `LARP_SEMRT_SKY_MISS` leaves
//! the reflections more of their sky. Each is off unless asked, and all count
//! only as far as sky is seen in the picture (`LARP_SEMRT_OUTDOORS`): a room
//! stays as it was tuned ([`Open`]).
//!
//! The wide form (FAVELA, 20/12; `LARP_SEMRT_BOUNCE`, `LARP_SEMRT_SKY_TRACE`,
//! `LARP_SEMRT_STEADY`, all in `LARP_SEMRT_V2=1`) replaces that where the sky
//! is seen: one estimate and one cover for all sides of a point made beams
//! and ceilings as bright as walls. Cells with a place, a side and a size send
//! light by the angle they take of each point, and the title's sky counts by
//! nine ways to it, shut by what hangs overhead (roofs seen, weighed against
//! the looks that pass a roof's height free, the nearest of either first) and
//! by what stands around. What a point gets is kept by the six ways a surface
//! may face. The camera (its height's tangent, the world's up) comes from the
//! constants of the rays' miss, and each missed ray's own way and distance
//! from what that program read. What no picture shows stays a guess.
//!
//! The creases are read from 12 samples a pixel, turned by a noise of the
//! pixel's own and not blurred: over a wide radius the shade's edges come out
//! frayed. Depth takes whatever is in front to be solid all the way back, so
//! a blade of grass shades what is behind it as a wall would.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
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
/// and reads the scene's depth and stencil, and where the other writes the
/// light of visible surfaces: root parameter and place in its table, in dwords.
///
/// The two of the depth-stencil texture, by the resolve's own code (34fb51b8):
/// the view at byte 0xac0 is read in red, compared with 0 (the sky) and turned
/// into a distance; the one at 0x740 is read in green alone and taken apart
/// into bits (`and 7`, `and 3`, `>> 6`).
pub(crate) const LIGHT: (u8, u32) = (1, 176);
pub(crate) const DEPTH: (u8, u32) = (0, 688);
pub(crate) const STENCIL: (u8, u32) = (0, 464);
pub(crate) const RADIANCE: (u8, u32) = (1, 16);
/// Where the rays' miss writes the sky its rays look at (R11G11B10).
pub(crate) const MISS: (u8, u32) = (1, 104);
/// What the rays' miss reads of each ray (FAVELA, 20/12; its own code,
/// 06bb6e72): the way its bit of surface faces with flags over it (32 bits,
/// one texel a ray), how far that is, and its constants, whose bytes 16 to 51
/// turn a place of the picture into a direction of the world.
pub(crate) const RAY: (u8, u32) = (1, 88);
pub(crate) const RAY_FAR: (u8, u32) = (1, 96);
pub(crate) const RAY_ROWS: (u8, u32) = (1, 64);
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

/// A shader view of the scene's depth-stencil texture, as the title made it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct DepthView {
    /// The view's format; the texture's where the view names none.
    pub(crate) format: u32,
    /// The plane it shows; none for a kind of view that is not looked into.
    pub(crate) plane: Option<u32>,
    /// Whether its red channel is the texture's, from its first level.
    plain: bool,
}

impl DepthView {
    pub(crate) fn of(view: &crate::descriptor::View, texture: DXGI_FORMAT) -> Self {
        use crate::descriptor::View;
        let words: &[u32] = match view {
            View::Shader(_, Some(d)) => d,
            View::Placed(false, _, d) => &d[..10],
            _ => return DepthView { format: texture.0 as u32, plane: None, plain: false },
        };
        // (Format, dimension, mapping, a pad, first level, levels, then the
        // plane; of an array its first slice and slices before the plane.)
        let plane = match words[1] as i32 {
            k if k == D3D12_SRV_DIMENSION_TEXTURE2D.0 => Some(words[6]),
            k if k == D3D12_SRV_DIMENSION_TEXTURE2DARRAY.0 => Some(words[8]),
            _ => None,
        };
        let format = if words[0] == 0 { texture.0 as u32 } else { crate::resource::pc_format(words[0]) };
        DepthView { format, plane, plain: words[2] & 7 == 0 && words[4] == 0 }
    }

    /// Whether red is the scene's depth: R32_FLOAT_X8X24, R32_FLOAT,
    /// R24_UNORM_X8 or R16_UNORM of the first plane; never the stencil's
    /// (X32_G8X24, 22, and X24_G8, 47).
    pub(crate) fn is_depth(&self) -> bool {
        self.plain && self.plane == Some(0) && matches!(self.format, 21 | 41 | 46 | 56)
    }
}

/// Where the resolve's passes look for the scene's depth (`LARP_AMBIENT_DEPTH`).
pub(crate) fn depth_place(form: Form) -> (u8, u32) {
    set().depth_place(form)
}

/// Where the resolve's passes of `form` read the depth now and the view they
/// found there: said the first time and at each change (the first 16), since
/// the first frames' need not be the game's. With `LARP_AMBIENT_TELL` the
/// place is said with what was read, which the place asked for need not be.
pub(crate) fn depth_read(form: Form, place: (u8, u32), view: DepthView, places: impl FnOnce() -> String) {
    static LAST: [AtomicU64; 2] = [const { AtomicU64::new(u64::MAX) }; 2];
    static TIMES: AtomicU32 = AtomicU32::new(0);
    READ.store(place.1, Relaxed);
    let plane = view.plane.map_or(0xff, |p| p & 0xff);
    let key = u64::from(place.1) << 32 | u64::from(view.format) << 8 | u64::from(plane);
    if LAST[form as usize].swap(key, Relaxed) != key && TIMES.fetch_add(1, Relaxed) < 16 {
        tracing::info!(
            ?form, read = place.1, is_depth = view.is_depth(), places = %places(),
            "FAVELA ambient light: where the scene's depth is read (LARP_AMBIENT_DEPTH)"
        );
    }
}
/// The place last read ([`depth_read`]).
static READ: AtomicU32 = AtomicU32::new(0);

/// The title's camera as its last upscaler dispatch had it: its near plane in
/// metres and its field of view in radians. Said by `LARP_AMBIENT_TELL` beside
/// what the passes take for them.
static CAMERA: AtomicU64 = AtomicU64::new(0);
pub(crate) fn camera(planes: [f32; 2], fov: f32) {
    CAMERA.store(u64::from(planes[0].min(planes[1]).to_bits()) << 32 | u64::from(fov.to_bits()), Relaxed);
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
/// light is to be bounded at all, `least` the strength the stand-in is never
/// under without the rays (FAVELA, `LARP_SEMRT_FIX`: then nothing else lights
/// a room, and "off" would leave it black).
fn in_effect(asked: u32, rays: bool, band: bool, least: Option<f32>) -> Option<(Form, f32)> {
    let level = if asked == AUTO { STRENGTH } else { f32::from_bits(asked) };
    if rays {
        return (level > 0.0 && band).then_some((Form::Rays, level));
    }
    let level = least.map_or(level, |least| level.max(least));
    (level > 0.0).then_some((Form::StandIn, level))
}

/// FAVELA (18/12, `LARP_SEMRT_FIX`): the stand-in without host ray tracing,
/// made to hold a room up. Without rays the stand-in is all the indirect
/// light there is; the menu's "off" then leaves rooms black and the missed
/// rays' sky unbounded in the reflections, and in a dark room the floor in
/// shares of the room's light is itself next to nothing.
///
/// FAVELA (2026-12-18, test build 0.6.23): the motel bench proof (claude-pc-
/// semrt) showed the fix brings the room without rays to what host ray
/// tracing gives (near-black 12.2% against 11.6-12.9% with the rays, the
/// white specks from 15-18 frames over 1/Mpx to 1, max 4.7 to 1.6/Mpx) at
/// no measured cost, and the owner approved it for the test build: it is
/// now on by default, and `LARP_SEMRT_FIX=0`/`off` turns it off.
#[derive(Clone, Copy, PartialEq, Debug)]
struct SemRt {
    /// The strength it is never under without rays (`LARP_SEMRT_LEAST`).
    least: f32,
    /// A floor of the estimate in the light's own units, whatever the room
    /// shows (`LARP_SEMRT_FLOOR`); creases take it down as the share's.
    floor: f32,
    /// What the title's light counts for at most without rays, as a multiple
    /// of the estimate (`LARP_SEMRT_MOST`): what it leaves there is the
    /// probes' old memory, the white specks of a dark wall.
    most: f32,
    /// What is told apart under the open sky.
    open: Open,
}

/// FAVELA (20/12): what the stand-in without rays does of its own where the
/// picture shows sky. All off by default, until the pictures prove them.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Open {
    /// How far the sky's part of the light has the sky's own colour
    /// (`LARP_SEMRT_SKY_TINT`, 0 to 1), not the constant's warm one.
    tint: f32,
    /// How much of the sky's light a full roof takes away, and how far off in
    /// metres a thing overhead counts as one (`LARP_SEMRT_ROOF`).
    roof: [f32; 2],
    /// The strength where nothing is overhead (`LARP_SEMRT_OPEN`); none: the
    /// same everywhere.
    level: Option<f32>,
    /// The missed rays' bound under the open sky (`LARP_SEMRT_SKY_MISS`), as
    /// `LARP_AMBIENT_MISS`'s multiple; none: that one everywhere.
    miss: Option<f32>,
    /// The share of the picture that is sky from which these begin to count
    /// and at which they count whole (`LARP_SEMRT_OUTDOORS`).
    outdoors: [f32; 2],
    /// The light told apart by side (`LARP_SEMRT_BOUNCE`): the strength of
    /// what the surfaces around send, beside the sky as far as it is open to
    /// each side of a point; none: the estimate and the cover as they were.
    bounce: Option<f32>,
    /// Missed rays followed through the picture (`LARP_SEMRT_SKY_TRACE`).
    trace: bool,
    /// Over how many frames the points' light is smoothed
    /// (`LARP_SEMRT_STEADY`); 0: not.
    steady: f32,
}

impl Default for Open {
    fn default() -> Self {
        Open { tint: 0.0, roof: [0.0, 6.0], level: None, miss: None, outdoors: [0.02, 0.1], bounce: None, trace: false, steady: 0.0 }
    }
}

impl Open {
    /// Whether what is overhead is to be found.
    fn covers(&self) -> bool {
        self.roof[0] > 0.0 || self.level.is_some()
    }
    /// Whether the resolve's light is told apart into the sky's and the rest.
    fn parts(&self) -> bool {
        self.covers() || self.tint > 0.0 || self.bounce.is_some()
    }
    fn any(&self) -> bool {
        self.parts() || self.miss.is_some() || self.trace
    }
    /// Whether the passes of the wide form run ([`Wide`]).
    fn wide(&self) -> bool {
        self.bounce.is_some() || self.trace
    }
    /// What `LARP_SEMRT_V2=1` asks for.
    fn v2() -> Self {
        Open { tint: 1.0, roof: [1.0, 6.0], miss: Some(8.0), bounce: Some(1.0), trace: true, steady: 8.0, ..Open::default() }
    }
}

impl Default for SemRt {
    /// As measured in the motel room by day (18/12, `claude-pc-semrt`): at 2
    /// the room's dark share and brightness come to what host ray tracing
    /// gives (at 1.3 the room is a fifth darker, at 2.6 brighter than with
    /// the rays), and the title's leftovers at the usual bound (at 2 they
    /// darkened the room and took no more specks away).
    fn default() -> Self {
        SemRt { least: 2.0, floor: 0.02, most: 4.0, open: Open::default() }
    }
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
    /// The title's near plane in metres (`LARP_AMBIENT_NEAR`), which all that
    /// is read of the depth is scaled by. 0.1 as it was tuned; the title's
    /// upscaler dispatch names 0.15.
    near: f32,
    /// The tangent of half the view's height (`LARP_AMBIENT_HALF`); none: the
    /// title's, as its last upscaler dispatch had it.
    half: Option<f32>,
    /// Where the resolve's scene depth is looked for (`LARP_AMBIENT_DEPTH`):
    /// [`STENCIL`], as it was tuned, or [`DEPTH`].
    depth: (u8, u32),
    /// Whether what the passes read is said in the log (`LARP_AMBIENT_TELL`).
    tell: bool,
    /// What is painted in place of the light (`LARP_AMBIENT_PAINT`).
    paint: Option<Paint>,
    /// The stand-in without rays held up ([`SemRt`]); on by default (test
    /// build 0.6.23, see [`SemRt`]).
    semrt: Option<SemRt>,
    /// `LARP_SEMRT_V2`: the set recommended without rays. The rays' form
    /// keeps the distances it was tuned with.
    v2: bool,
}

/// What `LARP_AMBIENT_PAINT` shows in place of the indirect light. Blue, in
/// either: no distance is read there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Paint {
    /// What is overhead: green for nothing, red for a whole roof.
    Cover = 1,
    /// The way the surface faces: red to the right, green up.
    Normal = 2,
}

impl Set {
    /// Whether the open sky's passes run to be looked at, asked for or not.
    fn watched(&self) -> bool {
        self.tell || self.paint.is_some()
    }
    /// Where the depth is looked for. With the rays' light always the old
    /// place: the band it is held in was tuned with it, and the question is of
    /// the picture without rays.
    fn depth_place(&self, form: Form) -> (u8, u32) {
        match form {
            Form::StandIn => self.depth,
            Form::Rays => STENCIL,
        }
    }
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
            near: 0.1,
            half: Some(HALF_HEIGHT),
            depth: STENCIL,
            tell: false,
            paint: None,
            semrt: Some(SemRt::default()),
            v2: false,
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
        // FAVELA (20/12): the set recommended without rays, in one; each of
        // its own variables still has the last word.
        let mut v2 = false;
        take("LARP_SEMRT_V2", &mut |t| {
            v2 = match t.trim() {
                "1" | "on" => true,
                t if is_off(t) => false,
                _ => return None,
            };
            Some(())
        });
        set.v2 = v2;
        if v2 {
            (set.near, set.half, set.depth) = (0.15, None, DEPTH);
            set.semrt = Some(SemRt { open: Open::v2(), ..SemRt::default() });
        }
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
        take("LARP_AMBIENT_NEAR", &mut |t| {
            set.near = pair(t).filter(|n| n.1.is_none() && n.0 > 0.0)?.0.clamp(0.001, 10.0);
            Some(())
        });
        take("LARP_AMBIENT_HALF", &mut |t| {
            set.half = match t.trim() {
                "title" => None,
                t => Some(pair(t).filter(|n| n.1.is_none() && n.0 > 0.0)?.0.clamp(0.02, 4.0)),
            };
            Some(())
        });
        take("LARP_AMBIENT_DEPTH", &mut |t| {
            set.depth = [STENCIL, DEPTH].into_iter().find(|at| at.1.to_string() == t.trim())?;
            Some(())
        });
        take("LARP_AMBIENT_TELL", &mut |t| {
            set.tell = match t.trim() {
                "1" | "on" => true,
                t if is_off(t) => false,
                _ => return None,
            };
            Some(())
        });
        take("LARP_AMBIENT_PAINT", &mut |t| {
            set.paint = match t.trim() {
                "cover" => Some(Paint::Cover),
                "normal" => Some(Paint::Normal),
                t if is_off(t) => None,
                _ => return None,
            };
            Some(())
        });
        take("LARP_AMBIENT_SIDES", &mut |t| {
            let (most, least) = if is_off(t) { (0.0, None) } else { pair(t)? };
            let most = most.min(64.0);
            set.sides = [most, least.unwrap_or(0.0).min(most)];
            Some(())
        });
        // FAVELA (18/12): on by default (test build 0.6.23); `0`/`off`
        // turns it off, and its values are taken only with it on.
        take("LARP_SEMRT_FIX", &mut |t| {
            set.semrt = match t.trim() {
                "1" | "on" => Some(SemRt { open: if v2 { Open::v2() } else { Open::default() }, ..SemRt::default() }),
                t if is_off(t) => None,
                _ => return None,
            };
            Some(())
        });
        if set.semrt.is_some() {
            let mut semrt = set.semrt.unwrap_or_default();
            take("LARP_SEMRT_LEAST", &mut |t| {
                semrt.least = (pair(t).filter(|p| p.1.is_none())?.0 as f64).min(STRENGTH_MOST) as f32;
                Some(())
            });
            take("LARP_SEMRT_FLOOR", &mut |t| {
                semrt.floor = pair(t).filter(|p| p.1.is_none())?.0.min(64.0);
                Some(())
            });
            take("LARP_SEMRT_MOST", &mut |t| {
                semrt.most = pair(t).filter(|p| p.1.is_none())?.0.clamp(1.0, 64.0);
                Some(())
            });
            take("LARP_SEMRT_SKY_TINT", &mut |t| {
                semrt.open.tint = if is_off(t) { 0.0 } else { pair(t).filter(|p| p.1.is_none())?.0.min(1.0) };
                Some(())
            });
            take("LARP_SEMRT_ROOF", &mut |t| {
                let (strength, reach) = if is_off(t) { (0.0, None) } else { pair(t)? };
                semrt.open.roof = [strength.min(1.0), reach.unwrap_or(semrt.open.roof[1]).clamp(1.0, 64.0)];
                Some(())
            });
            take("LARP_SEMRT_OPEN", &mut |t| {
                semrt.open.level = match t.trim() {
                    "off" => None,
                    _ => Some(pair(t).filter(|p| p.1.is_none())?.0.min(STRENGTH_MOST as f32)),
                };
                Some(())
            });
            take("LARP_SEMRT_SKY_MISS", &mut |t| {
                semrt.open.miss = if is_off(t) { None } else { Some(pair(t).filter(|p| p.1.is_none())?.0.clamp(1.0, 64.0)) };
                Some(())
            });
            take("LARP_SEMRT_BOUNCE", &mut |t| {
                semrt.open.bounce = if is_off(t) { None } else { Some(pair(t).filter(|p| p.1.is_none())?.0.min(STRENGTH_MOST as f32)) };
                Some(())
            });
            take("LARP_SEMRT_SKY_TRACE", &mut |t| {
                semrt.open.trace = match t.trim() {
                    "1" | "on" => true,
                    t if is_off(t) => false,
                    _ => return None,
                };
                Some(())
            });
            take("LARP_SEMRT_STEADY", &mut |t| {
                semrt.open.steady = if is_off(t) { 0.0 } else { pair(t).filter(|p| p.1.is_none())?.0.clamp(1.0, 64.0) };
                Some(())
            });
            take("LARP_SEMRT_OUTDOORS", &mut |t| {
                let (from, full) = pair(t)?;
                let full = full.filter(|full| from < *full && *full <= 1.0)?;
                semrt.open.outdoors = [from, full];
                Some(())
            });
            set.semrt = Some(semrt);
        }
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
    let Some((form, level)) = effect() else {
        // Once on again it begins with the light of that moment, not of this one.
        KEPT.store(false, Relaxed);
        return None;
    };
    if let Some(semrt) = set().semrt
        && form == Form::StandIn
    {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            let asked = ASKED.load(Relaxed);
            let asked = if asked == AUTO { STRENGTH } else { f32::from_bits(asked) };
            tracing::info!(
                asked, level, least = semrt.least, floor = semrt.floor, most = semrt.most,
                "FAVELA ambient light: without host ray tracing it is held up (LARP_SEMRT_FIX)"
            );
            if semrt.open.any() {
                let open = semrt.open;
                tracing::info!(
                    sky_tint = open.tint, roof = ?open.roof, open = ?open.level, sky_miss = ?open.miss, outdoors = ?open.outdoors,
                    bounce = ?open.bounce, sky_trace = open.trace, steady = open.steady,
                    "FAVELA ambient light: the sky's light told apart without host ray tracing (LARP_SEMRT_SKY_TINT, _ROOF, _OPEN, _SKY_MISS)"
                );
            }
        });
    }
    (role != Role::Miss || (set().miss.is_some() && holds_miss(form, crate::rt::reflections_unmet())))
        .then_some((form, level))
}

/// [`in_effect`] now.
fn effect() -> Option<(Form, f32)> {
    in_effect(ASKED.load(Relaxed), crate::rt::delivers(), set().rays.is_some(), set().semrt.map(|s| s.least))
}

/// FAVELA (18/12): after a program of `role` the stand-in was wanted for and
/// nothing was recorded, `why`. With `LARP_SEMRT_FIX` said on and on (the 1st,
/// 2nd, 4th, 8th... time for each role and reason), not once: a room left
/// black by a gate is to be seen in the log.
pub(crate) fn not_followed(role: Role, why: &'static str) {
    if set().semrt.is_none() {
        return;
    }
    static TIMES: [[AtomicU32; 3]; 3] = [const { [const { AtomicU32::new(0) }; 3] }; 3];
    let reason = match why {
        "the passes are not made yet" => 0,
        "no light is kept yet" => 1,
        _ => 2,
    };
    let n = TIMES[role as usize][reason].fetch_add(1, Relaxed) + 1;
    if n.is_power_of_two() {
        let followed = RUNS[role as usize].load(Relaxed);
        tracing::warn!(?role, why, times = n, followed, "FAVELA ambient light: not after this program (LARP_SEMRT_FIX)");
    }
}

/// Whether the missed rays' sky is held: the rays' own miss is the title's
/// while they meet things, and `unmet` says that the reflections' meet none.
fn holds_miss(form: Form, unmet: bool) -> bool {
    form == Form::StandIn || unmet
}

// ----- The programs -----

const SOURCE: &str = r#"
#ifdef WIDE
#define RS "RootConstants(num32BitConstants=14, b0), DescriptorTable(SRV(t0)), DescriptorTable(UAV(u0)), UAV(u1), UAV(u2), DescriptorTable(UAV(u3)), DescriptorTable(SRV(t1)), DescriptorTable(SRV(t2)), DescriptorTable(SRV(t3))"
#else
#define RS "RootConstants(num32BitConstants=13, b0), DescriptorTable(SRV(t0)), DescriptorTable(UAV(u0)), UAV(u1), UAV(u2), DescriptorTable(UAV(u3))"
#endif
#define CX 32
#define CY 18
#define CELLS (CX * CY)
#define PX 80
#define PY 45
cbuffer Set : register(b0) {
    float asked_level; float strength; float radius; float near;
    float tan_y; uint width; uint height; float follow;
    float most; uint every; uint turn; float sides;
    float least;
#ifdef WIDE
    uint shift;
#endif
};
Texture2D<float> depth : register(t0);
// Cells: the light they send out (then, at CELLS, the slow mean), from
// CELLS + 1 on where they are.
RWStructuredBuffer<float4> cells : register(u1);
// Past the cells: the missed rays' sky (a: whether there is one), and how far
// the picture is one under the open sky (x; w: whether it is known).
#define SKY (2 * CELLS + 1)
#define OUTDOORS (2 * CELLS + 2)
// What LARP_AMBIENT_TELL says, three more.
#define TOLD (2 * CELLS + 3)
// A point: how bright its surroundings are (w) and from where (xyz). No
// colour: the estimate is of brightness alone.
// Past the points, twice as many more: where each is and what covers it (w);
// then that again (x), and the same or what covers the ground below (y).
RWStructuredBuffer<float4> points : register(u2);
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
// The estimate's colour, that of beloooo's constant, under which leaves are
// green.
static const float3 WARM = float3(1.0, 0.98, 0.94);

#ifdef WIDE
// The tangent of half the view's height: the title's own where its camera is
// known. Set first by every program of the wide form.
static float TAN;
#else
#define TAN tan_y
#endif
// The point seen at a texel, in metres from the eye (x right, y up, z away).
float3 seen(int2 p, float2 size) {
    float d = depth.Load(int3(clamp(p, int2(0, 0), int2(size) - 1), 0));
    float z = min(near / max(d, 1e-7), 1000.0);
    float2 ndc = (float2(p) + 0.5) / size * 2.0 - 1.0;
    return float3(ndc.x * TAN * size.x / size.y * z, -ndc.y * TAN * z, z);
}

#ifdef WIDE
// FAVELA (LARP_SEMRT_BOUNCE, LARP_SEMRT_SKY_TRACE): the light told apart by
// the side it comes from. All places and directions here are level: the
// world's axes with y up, from the eye (without the title's camera, the view's).
#define PI 3.14159265
// More cells, each looked into LOOKS by LOOKS times, so that what moves
// through one changes it little by little.
#define WX 48
#define WY 27
#define WIDES (WX * WY)
#define LOOKS 5
// The picture small: its light, and how far it is.
#define GX 480
#define GY 270
// Past the points' three parts: six a point (two lights by the six ways a
// surface may face, the sky by nine ways, its distance); the same of the
// frame before; four a cell; the small picture's light; its distances, four
// at a time.
#define LIT (3 * PX * PY)
#define HELD (LIT + 6 * PX * PY)
#define AROUND (HELD + 6 * PX * PY)
#define SMALL (AROUND + 4 * WIDES)
#define AFAR (SMALL + GX * GY)
// In the cells: the camera (right, up, away; w: half the height's tangent,
// the length of "away", 1 when known, half once a light was kept since, 0 at
// the next: a camera no program gave again is not the frame's), that of the
// frame before, and what is overhead (how high over the eye, whether a roof is
// seen, the frames, what is over the eye itself).
#define CAM (TOLD + 3)
#define WAS (CAM + 3)
#define HIGH (WAS + 3)

struct Eye { float3 right, up, away; float tall, unit; bool known; };
Eye camera_at(uint at) {
    float4 a = cells[at], b = cells[at + 1], c = cells[at + 2];
    Eye e;
    e.known = c.w > 0.0;
    e.right = e.known ? a.xyz : float3(1, 0, 0);
    e.up = e.known ? b.xyz : float3(0, 1, 0);
    e.away = e.known ? c.xyz : float3(0, 0, 1);
    e.tall = e.known ? a.w : tan_y;
    e.unit = e.known ? b.w : 1.0;
    return e;
}
float3 level_of(Eye e, float3 v) { return v.x * e.right + v.y * e.up + v.z * e.away; }
float3 view_of(Eye e, float3 v) { return float3(dot(v, e.right), dot(v, e.up), dot(v, e.away)); }

// The way a surface faces at a texel, in the view, from its nearer neighbours;
// w: 0 where none is of the same surface (a leaf, a wire).
float4 faces(int2 p, float3 c, float2 size) {
    float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx) + float3(0, 0, -1e-9));
    return float4(dot(n, c) > 0.0 ? -n : n, max(abs(dx.z), abs(dy.z)) < 0.1 * c.z ? 1.0 : 0.0);
}

// A point's light and how open it is to the sky, for a surface that faces n.
float2 facing(uint at, float3 n) {
    float4 a = points[at], b = points[at + 1], c = points[at + 2];
    float3 s = n * n;
    float3 from = float3(n.x > 0 ? a.x : a.y, n.y > 0 ? a.z : a.w, n.z > 0 ? b.x : b.y);
    float3 open = float3(n.x > 0 ? b.z : b.w, n.y > 0 ? c.x : c.y, n.z > 0 ? c.z : c.w);
    return float2(dot(s, from), dot(s, open));
}

// Nine ways to the sky: straight up, four low (20 degrees), four high (50).
static const float3 WAY[9] = {
    float3(0, 1, 0),
    float3(0.9404, 0.34, 0), float3(-0.9404, 0.34, 0), float3(0, 0.34, 0.9404), float3(0, 0.34, -0.9404),
    float3(0.638, 0.77, 0), float3(-0.638, 0.77, 0), float3(0, 0.77, 0.638), float3(0, 0.77, -0.638)
};
float sixth(float v) { v = max(v, 0.0); v *= v; return v * v * v; }
#endif

#ifdef CAMERA
// The camera from the rays' own program: its constants hold the world's
// direction of the ray through a place of the picture (x right, y up, -1 to 1)
// as three rows (of x, of y, one) from byte 16 on; its z is up.
ByteAddressBuffer rows : register(t3);
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void camera() {
    float3 x = asfloat(rows.Load3(shift + 16)), z = asfloat(rows.Load3(shift + 28)), y = asfloat(rows.Load3(shift + 40));
    float3 a = float3(x.x, y.x, z.x), b = float3(x.y, y.y, z.y), c = float3(x.z, y.z, z.z);
    float la = length(a), lb = length(b), lc = length(c);
    float wide = float(width) / float(height);
    bool sound = la > 1e-4 && lb > 1e-4 && lc > 1e-4 && la < 1e4 && lb < 1e4 && lc < 1e4;
    sound = sound && abs(dot(a, b)) < 0.02 * la * lb && abs(dot(a, c)) < 0.1 * la * lc && abs(dot(b, c)) < 0.1 * lb * lc;
    sound = sound && lb > 0.02 * lc && lb < 4.0 * lc && abs(la / lb - wide) < 0.1 * wide;
    cells[CAM] = float4(sound ? a / la : 0.0, sound ? lb / lc : 0.0);
    cells[CAM + 1] = float4(sound ? b / lb : 0.0, sound ? lc : 0.0);
    cells[CAM + 2] = float4(sound ? c / lc : 0.0, sound ? 1.0 : 0.0);
}
#endif

#ifdef SMALL_KEEP
RWTexture2D<float3> shown : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void small(uint3 at : SV_DispatchThreadID) {
    if (all(at.xy == 0)) cells[CAM + 2].w = cells[CAM + 2].w == 1.0 ? 0.5 : 0.0;
    if (at.x >= GX || at.y >= GY) return;
    uint w, h;
    shown.GetDimensions(w, h);
    float3 sum = 0;
    for (uint y = 0; y < 2; y++) for (uint x = 0; x < 2; x++) {
        float3 c = max(shown[uint2((float2(at.xy) + (float2(x, y) + 0.5) / 2.0) * float2(w, h) / float2(GX, GY))], 0.0);
        c = any((asuint(c) & 0x7f800000) == 0x7f800000) ? 0.0 : c;
        sum += c / max(1.0, dot(c, LUMA) / 20.0);
    }
    points[SMALL + at.y * GX + at.x] = float4(sum / 4.0, 1.0);
}
#endif

#ifdef AFAR_KEEP
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void afar(uint3 at : SV_DispatchThreadID) {
    if (at.x >= GX / 4 || at.y >= GY) return;
    TAN = tan_y;
    float2 size = float2(width, height);
    float4 z;
    for (uint i = 0; i < 4; i++) {
        z[i] = seen(int2((float2(at.x * 4 + i, at.y) + 0.5) * size / float2(GX, GY)), size).z;
    }
    points[AFAR + at.y * (GX / 4) + at.x] = z;
}
#endif

#ifdef SPOT
// Each cell: where what it shows is and its light; the way that faces and how
// large it is; the roof in it (what faces down over the eye) and where its
// looks at the sky, or at what stands higher, pass a roof's height: two
// answers to "what is overhead there", each with its area on that height.
[RootSignature(RS)]
[numthreads(8, 9, 1)]
void spot(uint3 at : SV_DispatchThreadID) {
    if (at.x >= WX || at.y >= WY) return;
    Eye e = camera_at(CAM);
    TAN = e.tall;
    float2 size = float2(width, height);
    float high = cells[HIGH].x > 0.0 ? cells[HIGH].x : 1.5;
    float one = 4.0 * TAN * TAN * size.x / size.y / float(WIDES * LOOKS * LOOKS);
    float hits = 0, lum = 0, far = 0, downs = 0, opens = 0;
    float3 place_ = 0, way = 0;
    float4 roof = 0, open = 0;
    for (uint y = 0; y < LOOKS; y++) for (uint x = 0; x < LOOKS; x++) {
        float2 uv = (float2(at.xy) + (float2(x, y) + 0.5) / LOOKS) / float2(WX, WY);
        int2 q = int2(uv * size);
        float3 v = seen(q, size);
        float3 p = level_of(e, v), ray = p / v.z;
        bool hit = v.z < 999.0;
        float down = 0;
        if (hit) {
            float4 turned = faces(q, v, size);
            float3 n = level_of(e, turned.xyz);
            uint2 g = min(uint2(uv * float2(GX, GY)), uint2(GX - 1, GY - 1));
            hits += 1.0;
            place_ += p;
            way += n;
            far += v.z;
            lum += dot(points[SMALL + g.y * GX + g.x].rgb, LUMA);
            down = turned.w * smoothstep(0.4, 0.7, -n.y) * smoothstep(0.2, 0.5, p.y);
            // (A beam hides the roof behind it, and hangs from it.)
            if (cells[HIGH].y > 0.0) down = max(down, 0.5 * turned.w * smoothstep(high - 0.7, high - 0.4, p.y) * (1.0 - smoothstep(high, high + 0.3, p.y)));
            downs += down;
            roof += down * float4(p, one * v.z * v.z * v.z / max(p.y, 0.05));
        }
        if (ray.y > 0.02 && (!hit || p.y > high + 0.5)) {
            float t = high / ray.y;
            float w = t < 200.0 ? 1.0 - down : 0.0;
            opens += w;
            open += w * float4(ray * t, one * t * t * t / high);
        }
    }
    uint to = AROUND + 4 * (at.y * WX + at.x);
    float n_ = max(hits, 1.0);
    place_ /= n_;
    far /= n_;
    way /= max(length(way), 1e-3);
    float r = max(length(place_), 1e-3);
    float large = one * hits * far * far * (far / r) / max(abs(dot(way, place_)) / r, 0.1);
    points[to] = float4(place_, lum / n_);
    points[to + 1] = float4(way, large);
    // (Leaves: some of many looks face down by chance.)
    roof.xyz /= max(downs, 1e-3);
    points[to + 2] = float4(roof.xz, roof.w * saturate(2.0 * downs / n_), downs / n_);
    points[to + 3] = float4(open.xz / max(opens, 1e-3), open.w, roof.y);
}

// How high what is overhead hangs, near things first, slowly followed; and
// whether something is over the eye itself, for when none of it is in view.
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void heights() {
    float sum = 0, all = 0, shut = 0, open = 0;
    for (uint i = 0; i < WIDES; i++) {
        float4 a = points[AROUND + 4 * i + 2], b = points[AROUND + 4 * i + 3];
        float w = a.z / (1.0 + dot(a.xy, a.xy));
        sum += w * b.w;
        all += w;
        float2 d = float2(dot(a.xy, a.xy), dot(b.xy, b.xy)) + 1.0;
        shut += a.z / (d.x * d.x);
        open += b.z / (d.y * d.y);
    }
    float4 was = cells[HIGH];
    bool first = follow >= 1.0 || !(was.x > 0.0);
    float now = all > 0.05 ? sum / all : 1.5;
    float seen_ = saturate((shut + open) * 20.0);
    float mine = shut / max(shut + open, 1e-6);
    float over = first ? mine * seen_ : lerp(was.w * 0.998, mine, 0.1 * seen_);
    cells[HIGH] = float4(first ? now : lerp(was.x, now, 0.1), all > 0.05 ? 1.0 : 0.0, first ? 0.0 : frac(was.z + 0.0078125), over);
}
#endif

#ifdef SIDES_OF
[RootSignature(RS)]
[numthreads(16, 1, 1)]
void sides_of(uint3 at : SV_DispatchThreadID) {
    uint2 q = at.xy;
    if (q.x >= PX || q.y >= PY) return;
    Eye e = camera_at(CAM);
    TAN = e.tall;
    float2 size = float2(width, height);
    float3 v = seen(int2((float2(q) + 0.5) * size / float2(PX, PY)), size);
    float3 p = level_of(e, v);
    float4 over = cells[HIGH];
    float rise = max((over.x > 0.0 ? over.x : 1.5) - p.y, 0.0);
    float2 to[9];
    float shut[9], open[9], solid[9];
    uint k;
    for (k = 0; k < 9; k++) {
        // Where the way to the sky passes a roof's height.
        to[k] = p.xz + WAY[k].xz * (rise / WAY[k].y);
        shut[k] = 0;
        open[k] = 0;
        solid[k] = 0;
    }
    float3 more = 0, less = 0, more_all = 0, less_all = 0;
    float lit = 0, lit_all = 0;
    for (uint i = 0; i < WIDES; i++) {
        float4 c = points[AROUND + 4 * i], s = points[AROUND + 4 * i + 1];
        float4 a = points[AROUND + 4 * i + 2], b = points[AROUND + 4 * i + 3];
        if (s.w > 0.0) {
            float3 d = c.xyz - p;
            float dd = dot(d, d);
            float3 w = d / sqrt(dd + 1e-6);
            float to_us = -dot(w, s.xyz);
            float angle = s.w * abs(to_us) / (dd + s.w / PI + 0.02);
            if (to_us > 0.0) {
                float3 m = max(w, 0.0) * angle, l = max(-w, 0.0) * angle;
                more_all += m;
                less_all += l;
                more += m * c.w;
                less += l * c.w;
                lit_all += angle;
                lit += angle * c.w;
            }
            float stands = angle * smoothstep(0.02, 0.2, w.y) * (1.0 - a.w);
            if (stands > 1e-5) {
                for (k = 0; k < 9; k++) solid[k] += stands * sixth(dot(w, WAY[k]));
            }
        }
        if (a.z + b.z > 0.0) {
            for (k = 0; k < 9; k++) {
                float2 x = a.xy - to[k], y = b.xy - to[k];
                float2 dd = float2(dot(x, x), dot(y, y)) + 0.3;
                dd *= dd * dd;
                shut[k] += a.z / dd.x;
                open[k] += b.z / dd.y;
            }
        }
    }
    // (Far off a cell is metres wide: what stands around counts less.)
    float near_ = saturate(2.0 - v.z / 25.0);
    float sky[9];
    for (k = 0; k < 9; k++) {
        float roof = (shut[k] + 0.002 * over.w) / (shut[k] + open[k] + 0.002);
        sky[k] = (1.0 - smoothstep(0.15, 0.85, roof)) * (1.0 - near_ * saturate(solid[k] * 7.0 / (2.0 * PI)));
    }
    // What is not in view sends light as what is around the point and the
    // whole picture do, the more the less of that side is in view.
    float most_ = dot(cells[CELLS].rgb, LUMA);
    if (lit_all > 1e-4) most_ = lerp(most_, lit / lit_all, 0.5);
    float3 blind_more = 0.15 * PI + 0.35 * max(PI - more_all, 0.0), blind_less = 0.15 * PI + 0.35 * max(PI - less_all, 0.0);
    more = (more + blind_more * most_) / (more_all + blind_more);
    less = (less + blind_less * most_) / (less_all + blind_less);
    float3 sky_more = 0, sky_less = 0, all_more = 0, all_less = 0;
    float mean_ = 0;
    for (k = 0; k < 9; k++) {
        float3 m = max(WAY[k], 0.0) + 0.02, l = max(-WAY[k], 0.0) + 0.02;
        sky_more += m * sky[k];
        all_more += m;
        sky_less += l * sky[k];
        all_less += l;
        mean_ += sky[k] / 9.0;
    }
    sky_more /= all_more;
    sky_less /= all_less;
    // The sky's share of the half sphere is the sky's: the rest sends light.
    more *= 1.0 - sky_more * float3(0.5, 1.0, 0.5);
    less *= 1.0 - sky_less * float3(0.5, 0.0, 0.5);
    uint at_ = q.y * PX + q.x, out_ = LIT + 6 * at_;
    points[out_] = float4(more.x, less.x, more.y, less.y);
    points[out_ + 1] = float4(more.z, less.z, sky_more.x, sky_less.x);
    points[out_ + 2] = float4(sky_more.y, sky_less.y, sky_more.z, sky_less.z);
    points[out_ + 3] = float4(sky[0], sky[1], sky[2], sky[3]);
    points[out_ + 4] = float4(sky[4], sky[5], sky[6], sky[7]);
    points[out_ + 5] = float4(sky[8], v.z, most_, 1.0);
    // As LARP_AMBIENT_TELL reads them: what covers the point above, and in all.
    points[PX * PY + at_] = float4(v, 1.0 - sky_more.y);
    points[2 * PX * PY + at_] = float4(1.0 - sky_more.y, 1.0 - mean_, 0, 0);
}
#endif

#ifdef STEADY
// A point's numbers follow those found at the same place of the world in the
// frame before: looked for there by the camera's turn, taken only at its own
// distance (a step of the eye moves a point less than a point's width).
[RootSignature(RS)]
[numthreads(16, 1, 1)]
void steady(uint3 at : SV_DispatchThreadID) {
    if (at.x >= PX || at.y >= PY || follow >= 1.0) return;
    uint to = LIT + 6 * (at.y * PX + at.x);
    float4 last = points[to + 5];
    if (!(last.y < 999.0)) return;
    Eye e = camera_at(CAM), was = camera_at(WAS);
    float wide = float(width) / float(height);
    float2 ndc = (float2(at.xy) + 0.5) / float2(PX, PY) * 2.0 - 1.0;
    float3 p = level_of(e, float3(ndc.x * e.tall * wide, -ndc.y * e.tall, 1.0) * last.y);
    float3 v = view_of(was, p);
    if (e.known != was.known || v.z < 0.05) return;
    float2 g = float2(v.x / (v.z * was.tall * wide), -v.y / (v.z * was.tall)) * 0.5 + 0.5;
    if (any(g < 0.0) || any(g > 1.0)) return;
    g = g * float2(PX, PY) - 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 old[6] = { (float4)0, (float4)0, (float4)0, (float4)0, (float4)0, (float4)0 };
    float sum = 0;
    uint i;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        uint o = HELD + 6 * (q.y * PX + q.x);
        float4 there = points[o + 5];
        float w = (k & 1 ? f.x : 1 - f.x) * (k >> 1 ? f.y : 1 - f.y);
        w *= there.w == 1.0 && abs(there.y - v.z) < 0.1 * v.z ? 1.0 : 0.0;
        if (w <= 0.0) continue;
        for (i = 0; i < 6; i++) old[i] += w * points[o + i];
        sum += w;
    }
    if (sum < 0.3) return;
    for (i = 0; i < 6; i++) {
        float4 now = lerp(old[i] / sum, points[to + i], 1.0 / STEADY);
        if (i == 5) now.yw = last.yw;
        points[to + i] = now;
    }
}
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void hold(uint3 at : SV_DispatchThreadID) {
    if (at.x < 6 * PX * PY) points[HELD + at.x] = points[LIT + at.x];
    if (at.x < 3) cells[WAS + at.x] = cells[CAM + at.x];
}
#endif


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

#ifdef OUTSIDE
// How far the picture is one under the open sky, by the share of the cells
// that show it.
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void outside() {
    float sky = 0;
    for (uint i = 0; i < CELLS; i++) sky += cells[CELLS + 1 + i].z >= 999.0 ? 1.0 : 0.0;
    float now = smoothstep(OUT_FROM, OUT_FULL, sky / CELLS);
    float4 was = cells[OUTDOORS];
#ifdef OUT_FALL
    // FAVELA (LARP_SEMRT_BOUNCE, _SKY_TRACE): a look at a wall is not a room.
    if (now < was.x && was.w > 0.0) now = lerp(was.x, now, OUT_FALL);
#endif
    cells[OUTDOORS] = float4(was.w > 0.0 ? lerp(was.x, now, follow) : now, 0, 0, 1.0);
}
#endif

#ifdef COVER_REACH
// What is overhead of a point, in eight directions around it: in each the
// highest thing seen within COVER_REACH metres (the view's up is taken for
// the world's). Far points have none: their cells are metres wide.
[RootSignature(RS)]
[numthreads(16, 1, 1)]
void cover(uint3 at : SV_DispatchThreadID) {
    uint step_ = max(every, 1u);
    uint2 q = uint2(at.x, at.y * step_ + turn % step_);
    if (q.x >= PX || q.y >= PY) return;
    float2 size = float2(width, height);
    float3 p = seen(int2((float2(q) + 0.5) * size / float2(PX, PY)), size);
    float most_[8] = { 0, 0, 0, 0, 0, 0, 0, 0 };
    for (uint i = 0; i < CELLS; i++) {
        float3 c = cells[CELLS + 1 + i].xyz;
        float3 d = c - p;
        float far = length(d);
        if (c.z >= 999.0 || d.y < 0.4 || far > COVER_REACH) continue;
        uint s = (d.x > 0.0 ? 1u : 0u) | (d.z > 0.0 ? 2u : 0u) | (abs(d.x) > abs(d.z) ? 4u : 0u);
        most_[s] = max(most_[s], smoothstep(0.3, 0.7, d.y / far) * saturate(2.0 - 2.0 * far / COVER_REACH));
    }
    float sum = 0;
    for (uint k = 0; k < 8; k++) sum += most_[k];
    points[PX * PY + q.y * PX + q.x] = float4(p, saturate(1.3 * sum / 8.0) * saturate(2.0 - p.z / 25.0));
}
// A roof has nothing overhead itself: it is under cover where the ground below
// it is (the walls' upper part and the beams too).
[RootSignature(RS)]
[numthreads(16, 1, 1)]
void below(uint3 at : SV_DispatchThreadID) {
    uint step_ = max(every, 1u);
    uint2 q = uint2(at.x, at.y * step_ + turn % step_);
    if (q.x >= PX || q.y >= PY) return;
    float4 own = points[PX * PY + q.y * PX + q.x];
    float both = own.w;
    for (uint y = 1; y < PY; y += 3) for (uint x = 2; x < PX; x += 4) {
        float4 o = points[PX * PY + y * PX + x];
        float3 d = own.xyz - o.xyz;
        both = max(both, o.w * saturate((d.y - 0.4) / 0.6) * saturate(2.0 - length(d.xz) / 1.5));
    }
    points[2 * PX * PY + q.y * PX + q.x] = float4(own.w, both * saturate(2.0 - own.z / 25.0), 0, 0);
}
#endif

#ifdef TELL
// FAVELA (LARP_AMBIENT_TELL): what the passes read and found, in few numbers;
// each with the turn it is of, by which the reader knows that it is there.
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void tell() {
    float blank = 0, nearest = 1000, depths = 0;
    for (uint i = 0; i < CELLS; i++) {
        float z = cells[CELLS + 1 + i].z;
        if (z >= 999.0) { blank += 1.0; continue; }
        nearest = min(nearest, z);
        depths += z;
    }
    float n = 0, own = 0, both = 0, roofed = 0, top = 0;
    for (uint k = 0; k < PX * PY; k++) {
        if (points[PX * PY + k].z >= 999.0) continue;
        float2 c = points[2 * PX * PY + k].xy;
        n += 1.0;
        own += c.x;
        both += c.y;
        top = max(top, c.y);
        roofed += c.y > 0.5 ? 1.0 : 0.0;
    }
    n = max(n, 1.0);
    float mark = float(turn + 1);
    cells[TOLD] = float4(blank / CELLS, nearest, depths / max(CELLS - blank, 1.0), mark);
    cells[TOLD + 1] = float4(cells[OUTDOORS].x, own / n, both / n, mark);
#ifdef TELL_CAMERA
    cells[TOLD + 2] = float4(roofed / n, top, cells[TOLD + 5].w > 0.0 ? cells[TOLD + 3].w : 0.0, mark);
#else
    cells[TOLD + 2] = float4(roofed / n, top, 0, mark);
#endif
}
// The same into memory the PC reads, which stands in the points' place.
[RootSignature(RS)]
[numthreads(3, 1, 1)]
void say(uint3 at : SV_DispatchThreadID) {
    points[at.x] = cells[TOLD + at.x];
}
#endif

#ifdef SKY_KEEP
// The slow mean of the sky the missed rays saw, before it is bounded.
RWTexture2D<float3> missed : register(u0);
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void sky() {
    uint w, h;
    missed.GetDimensions(w, h);
    float3 sum = 0;
    float n = 0;
    for (uint y = 0; y < 32; y++) for (uint x = 0; x < 32; x++) {
        float3 c = missed[uint2((float2(x, y) + 0.5) / 32.0 * float2(w, h))];
        float L = dot(c, LUMA);
        if (any((asuint(c) & 0x7f800000) == 0x7f800000) || !(L > 0.0)) continue;
        // (The sun counts, but not for everything.)
        sum += c / max(1.0, L / 20.0);
        n += 1.0;
    }
    if (n < 32.0) {
        // (The first time nothing is there yet but what the memory held.)
        if (follow >= 1.0) cells[SKY] = 0;
        return;
    }
    float4 was = cells[SKY];
    cells[SKY] = float4(was.a > 0.0 ? lerp(was.rgb, sum / n, follow) : sum / n, 1.0);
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
#ifdef WIDE
    Eye eye = camera_at(CAM);
    TAN = eye.tall;
#endif
    float3 c = seen(p, size);
    float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx) + float3(0, 0, -1e-9));
    if (dot(n, c) > 0.0) n = -n;
    // How open it is (as in beloooo's cd9f78ce).
    float open = 1.0;
    float px = min(radius * size.y / (2.0 * TAN * c.z), 128.0);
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
#ifdef COVER_REACH
    float2 over = 0;
#endif
#ifdef BOUNCE
    float3 up_ = level_of(eye, n);
    float2 sent = 0;
#endif
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float z = seen(int2((float2(q) + 0.5) * size / float2(PX, PY)), size).z;
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        float w = (b.x * b.y + 1e-3) / (0.02 + abs(z - c.z) / c.z);
        s += w * points[q.y * PX + q.x];
#ifdef COVER_REACH
        over += w * points[2 * PX * PY + q.y * PX + q.x].xy;
#endif
#ifdef BOUNCE
        sent += w * facing(LIT + 6 * (q.y * PX + q.x), up_);
#endif
        sum += w;
    }
#ifdef SKY_PARTS
    // FAVELA: how far this is a picture under the open sky, and how far the
    // point is under cover in it (what faces up, by what is over it alone).
    float outdoors = saturate(cells[OUTDOORS].x);
    float covered = 0.0;
#ifdef COVER_REACH
    covered = saturate(lerp(over.y, over.x, smoothstep(0.3, 0.7, n.y)) / sum);
#endif
#endif
#ifdef OPEN_LEVEL
    float level = lerp(asked_level, OPEN_LEVEL, outdoors * (1.0 - covered));
#else
    float level = asked_level;
#endif
    // One factor for the direction, the same for red, green and blue.
    float turned = clamp(1.0 + 1.2 * dot(s.xyz, n) / max(s.w, 1e-9), 0.2, 2.5);
    float3 room = cells[CELLS].rgb;
    float found = lerp(s.w / sum * turned, dot(room, LUMA), 0.2) * level * open;
#ifdef BOUNCE
    float found_least = 0.0;
#ifdef FILL_SHARE
    found_least = FILL_SHARE * dot(room, LUMA) * max(open, FILL_OPEN);
#endif
#ifdef FLOOR_ABS
    found_least = max(found_least, FLOOR_ABS * max(open, FLOOR_OPEN));
#endif
#endif
#ifdef FILL_SHARE
    // Never under FILL_SHARE of the room's light at the level, which the
    // direction does not take down (the side away from the light) and the
    // creases take down to FILL_OPEN at most (eyes, under the nose and chin
    // keep some shade, none goes black).
    found = max(found, FILL_SHARE * dot(room, LUMA) * level * max(open, FILL_OPEN));
#endif
#ifdef FLOOR_ABS
    // FAVELA (LARP_SEMRT_FIX): without rays, never under FLOOR_ABS in the
    // light's own units, however dark all the room shows is; creases take it
    // down as they take the share's.
    found = max(found, FLOOR_ABS * max(open, FLOOR_OPEN));
#endif
    float3 tint = WARM / dot(WARM, LUMA);
    // What the program left counts as far as it can be true, and by its
    // brightness alone: the sky's light outdoors, not the blocks of other
    // memory, and not their colour.
    float has = dot(unpack(light[p]), LUMA);
#ifndef RAYS_LEAST
#ifndef SKY_PARTS
    light[p] = pack(tint * max(found, min(has, found * most)));
#else
    // FAVELA (LARP_SEMRT_SKY_TINT, LARP_SEMRT_ROOF): what the program left is
    // the sky's light with nothing in its way: a roof takes it away, and it
    // has the sky's colour, in the measure it counts.
    float asked = min(has, found * most);
#ifdef BOUNCE
    // FAVELA (LARP_SEMRT_BOUNCE): what the surfaces around send to this side
    // of the point and, beside it, the title's sky as far as it is open to it.
    // (The creases count half on the sky: the title has its own for it.)
    sent /= sum;
    float over_ = asked * (1.0 - ROOF * (1.0 - sent.y)) * lerp(1.0, open, 0.5);
    float around = max(BOUNCE * sent.x * open, found_least - over_);
    float3 sky_hue = tint;
    float4 above = cells[SKY];
    float bright = dot(above.rgb, LUMA);
    if (above.a > 0.0 && bright > 1e-6) {
        float3 hue = clamp(above.rgb / bright, 0.5, 2.0);
        sky_hue = lerp(tint, hue / dot(hue, LUMA), SKY_TINT);
    }
    light[p] = pack(lerp(tint * max(found, asked), tint * around + sky_hue * over_, saturate(2.0 * outdoors)));
#else
    float sky = asked * (1.0 - ROOF * covered * outdoors);
    // Its colour counts as far as the point faces the sky: what faces down
    // sees the ground (measured 20/12: with the sky's everywhere a porch's
    // ceiling and beams came out blue). And a roof does not take it away with
    // the brightness: what is left comes in from the side.
    float blue = max(sky, min(asked, found)) * saturate(0.5 + 0.5 * n.y);
    float4 above = cells[SKY];
    float bright = dot(above.rgb, LUMA);
    if (above.a > 0.0 && bright > 1e-6) {
        float3 hue = clamp(above.rgb / bright, 0.5, 2.0);
        hue /= dot(hue, LUMA);
        tint = lerp(tint, hue, SKY_TINT * outdoors * blue / max(blue + found, 1e-9));
    }
    light[p] = pack(tint * max(found, sky));
#endif
#endif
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
#ifdef PAINT
    // FAVELA (LARP_AMBIENT_PAINT): what the passes found, in place of the
    // light, some times as bright as what is seen; the surfaces' own colours
    // and the sun's light stay over it. Blue where no distance is read.
#if PAINT == 1
#ifdef BOUNCE
    float hid = saturate(1.0 - sent.y);
#else
    float hid = saturate(lerp(over.y, over.x, smoothstep(0.3, 0.7, n.y)) / sum);
#endif
    float3 shown = float3(hid, 1.0 - hid, 0.0);
#else
    float3 shown = 0.5 + 0.5 * n;
#endif
    if (c.z >= 999.0) shown = float3(0.0, 0.0, 1.0);
    light[p] = pack(shown * 4.0 * max(dot(room, LUMA), 0.02));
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
#ifdef MISS_SKY
    // FAVELA (LARP_SEMRT_SKY_MISS): under the open sky it is what stands around.
    float times = lerp(MISS_CAP, MISS_SKY, saturate(cells[OUTDOORS].x));
#else
    float times = MISS_CAP;
#endif
    float cap = max(times * dot(mean, LUMA), MISS_FLOOR);
    if (has > cap) missed[p] = lerp(c * (cap / has), max(mean, MISS_FLOOR), smoothstep(2.0 * cap, 6.0 * cap, has));
}
#endif

#ifdef MISS_TRACE
// FAVELA (LARP_SEMRT_SKY_TRACE): the same for a ray whose own way is known.
// The title keeps for each ray the way the bit of surface it left faces (12
// bits each of an octahedron, the world's) and how far it is. The ray is
// followed through the small picture: what it meets there stands in the
// reflection; where it runs out of the picture, the sky counts as far as the
// point it left is open to it that way, and else the light around that point.
// Each answer is one or the other, not a mix: the title's program runs some
// times a frame on one image, and a mix would be mixed again.
#ifdef RAYS_AS_FLOATS
Texture2D<float> rays : register(t1);
#define RAY(p) asuint(rays[p])
#else
Texture2D<uint> rays : register(t1);
#define RAY(p) rays[p]
#endif
Texture2D<float> afar_ : register(t2);
RWTexture2D<float3> missed : register(u0);
float small_far(int2 g) {
    return points[AFAR + g.y * (GX / 4) + g.x / 4][g.x & 3];
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void trace_miss(uint3 at : SV_DispatchThreadID) {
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
    float outdoors = saturate(2.0 * cells[OUTDOORS].x);
    float cap = max(lerp(TRACE_CAP, TRACE_SKY, outdoors) * dot(mean, LUMA), TRACE_FLOOR);
    // (The frame's own noise, the same each time the program runs in it.)
    float2 s = float2(p) + 5.588238 * floor(cells[HIGH].z * 128.0);
    float noise = frac(52.9829189 * frac(dot(s, float2(0.06711056, 0.00583715))));
    float other = frac(noise * 7.0 + 0.618034 * float((p.x ^ p.y) & 7));
    Eye e = camera_at(CAM);
    float z = afar_[p] * e.unit;
    if (e.known && outdoors > 0.5 && z > 0.0 && z < 999.0) {
        uint ray = RAY(p);
        float3 n = float3(float2(ray & 4095, (ray >> 12) & 4095) * (2.0 / 4095.0) - 1.0, 0.0);
        n.z = 1.0 - abs(n.x) - abs(n.y);
        float back = saturate(-n.z);
        n.xy += float2(n.x >= 0.0 ? -back : back, n.y >= 0.0 ? -back : back);
        // (The world's z is up: y here.)
        n = view_of(e, normalize(n).xzy);
        float2 tall = float2(e.tall * float(width) / float(height), e.tall);
        float2 ndc = (float2(p) + 0.5) / float2(width, height) * 2.0 - 1.0;
        float3 v = float3(ndc.x * tall.x, -ndc.y * tall.y, 1.0) * z;
        float3 way = reflect(normalize(v), n);
        // A straight line in the picture, along which one over the distance
        // changes evenly.
        float3 from = v + n * (0.01 + 0.004 * z);
        float length_ = way.z < -1e-4 ? max(from.z - 0.1, 0.0) / -way.z : 1e5;
        float3 to = from + way * length_;
        float2 a = from.xy / (from.z * tall), b = to.xy / (max(to.z, 0.05) * tall);
        float2 ab = b - a;
        float2 edge = (float2(ab.x > 0.0 ? 1.0 : -1.0, ab.y > 0.0 ? 1.0 : -1.0) - a) / (abs(ab) > 1e-6 ? ab : 1e-6);
        float share = saturate(min(abs(ab.x) > 1e-6 ? edge.x : 1.0, abs(ab.y) > 1e-6 ? edge.y : 1.0));
        bool leaves = share < 1.0 || way.z < -1e-4;
        float texels = length(ab * share * float2(GX, GY) * 0.5);
        int steps = int(clamp(texels * 0.5, 4.0, 48.0));
        int2 begun = int2((a * float2(0.5, -0.5) + 0.5) * float2(GX, GY));
        float was = from.z;
        int2 met = -1;
        int2 g = begun;
        [loop] for (int i = 0; i < steps; i++) {
            float f = (float(i) + noise) / float(steps) * share;
            g = clamp(int2(((a + ab * f) * float2(0.5, -0.5) + 0.5) * float2(GX, GY)), int2(0, 0), int2(GX, GY) - 1);
            float now = 1.0 / lerp(1.0 / from.z, 1.0 / max(to.z, 0.05), f);
            float there = small_far(g);
            if (any(abs(g - begun) > 1) && there < 999.0 && max(was, now) > there * 1.01 + 0.02 && min(was, now) < there * 1.05 + 0.3) {
                met = g;
                break;
            }
            was = now;
        }
        // (At its far end, behind what stands there.)
        if (met.x < 0 && !leaves && small_far(g) < 999.0) met = g;
        if (met.x >= 0) {
            float3 there = points[SMALL + met.y * GX + met.x].rgb;
            float lum = dot(there, LUMA);
            missed[p] = there * min(1.0, cap / max(lum, 1e-9));
            return;
        }
        if (leaves) {
            float3 up = level_of(e, way);
            int2 q = clamp(int2((float2(p) + 0.5) / float2(width, height) * float2(PX, PY) + float2(noise, other) - 0.5), int2(0, 0), int2(PX, PY) - 1);
            uint o = LIT + 6 * (q.y * PX + q.x);
            float4 k = points[o + 3], l = points[o + 4], m = points[o + 5];
            float sky[9] = { k.x, k.y, k.z, k.w, l.x, l.y, l.z, l.w, m.x };
            float sum = 1e-4, open = 0;
            for (uint j = 0; j < 9; j++) {
                float w = sixth(dot(normalize(float3(up.x, max(up.y, 0.15), up.z)), WAY[j]));
                sum += w;
                open += w * sky[j];
            }
            open = smoothstep(0.25, 0.75, open / sum) * smoothstep(-0.05, 0.05, up.y);
            if (open <= other) {
                missed[p] = mean / max(dot(mean, LUMA), 1e-9) * min(m.z, cap);
                return;
            }
        }
    }
    if (has > cap) missed[p] = lerp(c * (cap / has), max(mean, TRACE_FLOOR), smoothstep(2.0 * cap, 6.0 * cap, has));
}
#endif
"#;

/// How much slower than it comes the wide form forgets the sky: it is followed
/// by 0.04 a frame, so this is a thousandth a frame, and the light of a room
/// begins to come back after some 700 frames without sky.
const OUT_FALL: f32 = 0.025;

/// Root constants the programs take.
const WORDS: usize = 13;
const CELLS: u64 = 32 * 18;
const CELL_BYTES: u64 = (2 * CELLS + 13) * 16;
const POINT_ROWS: u32 = 45;
const POINT_BYTES: u64 = 3 * 80 * POINT_ROWS as u64 * 16;
/// Of the wide form: the points' twelve more parts, its cells' four, the small
/// picture's light and its distances (see `WIDE` in [`SOURCE`]).
const WIDE_BYTES: u64 = POINT_BYTES + (12 * 80 * POINT_ROWS as u64 + 4 * 48 * 27 + 480 * 270 + 120 * 270) * 16;
/// The root constants of the wide form: [`WORDS`] and the constants' shift.
const WIDE_WORDS: usize = WORDS + 1;

/// The passes of `LARP_SEMRT_BOUNCE` and `LARP_SEMRT_SKY_TRACE`, without rays
/// only, in the order they run, with a root signature of their own: those of
/// the other passes stay as they were to the byte.
struct Wide {
    root: ID3D12RootSignature,
    /// After the light is kept: the picture small.
    small: ID3D12PipelineState,
    /// After the rays' miss: the camera, and the missed rays followed, by how
    /// the title's ray texture is made (integers, floats).
    camera: ID3D12PipelineState,
    trace: Option<[ID3D12PipelineState; 2]>,
    /// After the resolve, with how many groups each takes.
    found: Vec<(ID3D12PipelineState, u32, u32)>,
    raise: Option<ID3D12PipelineState>,
}

/// The programs of [`Wide::found`]: what each is compiled as and its groups.
fn wide_found(open: &Open) -> Vec<(String, windows::core::PCSTR, u32, u32)> {
    let mut all = vec![
        ("AFAR_KEEP".to_owned(), s!("afar"), 15, 34),
        ("SPOT".to_owned(), s!("spot"), 6, 3),
        ("SPOT".to_owned(), s!("heights"), 1, 1),
        ("SIDES_OF".to_owned(), s!("sides_of"), 5, POINT_ROWS),
    ];
    if open.steady > 1.0 {
        let part = format!("STEADY {:?}", open.steady);
        all.push((part.clone(), s!("steady"), 5, POINT_ROWS));
        all.push((part, s!("hold"), (6 * 80 * POINT_ROWS).div_ceil(64), 1));
    }
    all
}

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
    /// The passes of [`Open`], without rays only: how far the picture is one
    /// under the sky; what covers each point; the missed rays' sky kept, and
    /// held to its own bound.
    outside: Option<ID3D12PipelineState>,
    cover: Option<[ID3D12PipelineState; 2]>,
    sky: Option<ID3D12PipelineState>,
    miss_open: Option<ID3D12PipelineState>,
    wide: Option<Wide>,
    /// What is said of what the passes read ([`Told`]).
    tell: Option<Told>,
    cells: ID3D12Resource,
    points: ID3D12Resource,
}
// SAFETY: D3D12 objects are free-threaded; the mapping of `tell` lives as
// long as its buffer, held beside it, and is only read.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

/// The numbers `LARP_AMBIENT_TELL` says, three times four floats in memory the
/// PC reads: the programs that find and write them, the buffer, its mapping.
struct Told {
    find: ID3D12PipelineState,
    write: ID3D12PipelineState,
    buffer: ID3D12Resource,
    data: *mut u8,
}
const TOLD_BYTES: u64 = 3 * 16;

/// One telling, and the resolve's run it is of.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Said {
    run: u32,
    /// The share of the cells with no distance (1000 m: the sky, or no depth
    /// in the view), the nearest of the others and their mean, in metres.
    blank: f32,
    nearest: f32,
    mean: f32,
    /// How far the picture counts as one under the open sky.
    outdoors: f32,
    /// What covers the points, 0 to 1: the mean of what is over each, the mean
    /// with what is over the ground below it, its most, and the share of the
    /// points more than half covered.
    over: f32,
    covered: f32,
    most: f32,
    roofed: f32,
    /// The tangent of half the view's height by the rays' own constants; 0:
    /// not known ([`Wide`]).
    half: f32,
}

impl Said {
    /// Of the buffer's numbers; none until the three are of one run.
    fn of(t: [[f32; 4]; 3]) -> Option<Self> {
        let mark = t[0][3];
        if !(mark >= 1.0 && t.iter().all(|v| v[3] == mark)) {
            return None;
        }
        Some(Said {
            run: mark as u32 - 1,
            blank: t[0][0],
            nearest: t[0][1],
            mean: t[0][2],
            outdoors: t[1][0],
            over: t[1][1],
            covered: t[1][2],
            roofed: t[2][0],
            most: t[2][1],
            half: t[2][2],
        })
    }
    /// Whether no distance at all was read.
    fn blind(&self) -> bool {
        self.blank >= 1.0
    }
}

impl Told {
    fn read(&self) -> Option<Said> {
        // SAFETY: the buffer's mapping, of this many bytes; the card may be
        // writing it, which the marks tell.
        Said::of(unsafe { self.data.cast::<[[f32; 4]; 3]>().read_volatile() })
    }
}

/// The resolve's runs after which it is told: some early, then every few
/// seconds.
fn tells(run: u32) -> bool {
    matches!(run, 8 | 64 | 128) || (run != 0 && run % 256 == 0)
}

/// Says the last telling once it is there.
fn say(told: &Told, set: &Set) {
    static LAST: AtomicU32 = AtomicU32::new(u32::MAX);
    let Some(said) = told.read().filter(|s| LAST.swap(s.run, Relaxed) != s.run) else { return };
    let camera = CAMERA.load(Relaxed);
    let (near, fov) = (f32::from_bits((camera >> 32) as u32), f32::from_bits(camera as u32));
    tracing::info!(
        place = READ.load(Relaxed), asked = set.depth.1, run = said.run, blank = said.blank, nearest_m = said.nearest, mean_m = said.mean,
        outdoors = said.outdoors, over = said.over, covered = said.covered, roofed = said.roofed, most = said.most,
        near = set.near, title_near = near, half_height = half_height(set), rays_half_height = said.half, title_half_height = (0.5 * fov).tan(),
        "FAVELA ambient light: what its passes read (LARP_AMBIENT_TELL)"
    );
    if said.blind() {
        tracing::warn!(
            place = READ.load(Relaxed), asked = set.depth.1, run = said.run,
            "FAVELA ambient light: every point is read as 1000 m away: only sky is in view, or the view holds no depth (LARP_AMBIENT_DEPTH)"
        );
    }
}

/// What [`Open`] asks of the program that raises the light; nothing with all
/// of it off, so that the program is then the one it was.
fn open_defines(open: &Open) -> String {
    if !open.parts() {
        return String::new();
    }
    let mut out = format!("\n#define SKY_PARTS\n#define SKY_TINT {:?}\n#define ROOF {:?}", open.tint, open.roof[0]);
    if let Some(bounce) = open.bounce {
        out += &format!("\n#define BOUNCE {bounce:?}");
    } else if open.covers() {
        out += &format!("\n#define COVER_REACH {:?}", open.roof[1]);
    }
    if let Some(level) = open.level {
        out += &format!("\n#define OPEN_LEVEL {level:?}");
    }
    out
}

/// What the program that follows the missed rays is compiled with.
fn trace_defines(k: f32, floor: f32, open: &Open) -> String {
    format!("MISS_TRACE\n#define TRACE_CAP {k:?}\n#define TRACE_FLOOR {floor:?}\n#define TRACE_SKY {:?}", open.miss.unwrap_or(k).max(k))
}

fn make(
    device: &ID3D12Device,
    set: &Set,
    buffer: impl Fn(u64) -> Option<ID3D12Resource>,
    shared: impl Fn(u64) -> Option<(ID3D12Resource, *mut u8)>,
) -> windows::core::Result<Pass> {
    let mut root: Option<ID3D12RootSignature> = None;
    let mut wide_root: Option<ID3D12RootSignature> = None;
    let build = |root: &mut Option<ID3D12RootSignature>, part: &str, entry| -> windows::core::Result<ID3D12PipelineState> {
        let _noted = crate::stall::own_pipeline();
        let code = crate::host::compile(&format!("#define {part}\n{SOURCE}"), entry, s!("cs_5_1"))?;
        // SAFETY: the root signature is inside the shader; plain creations.
        unsafe {
            if root.is_none() {
                *root = Some(device.CreateRootSignature(0, &code)?);
            }
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            device.CreateComputePipelineState(&desc)
        }
    };
    let mut pipeline = |part: &str, entry| build(&mut root, part, entry);
    let fill = set.fill.map_or(String::new(), |[share, open]| {
        format!("\n#define FILL_SHARE {share:?}\n#define FILL_OPEN {open:?}")
    });
    let keep = pipeline("KEEP", s!("keep"))?;
    let mean = pipeline("KEEP", s!("mean"))?;
    let place = pipeline("PLACE", s!("place"))?;
    let gather = pipeline("GATHER", s!("gather"))?;
    // FAVELA (LARP_SEMRT_FIX): the floor in the light's units, without rays only.
    let floor = set.semrt.filter(|s| s.floor > 0.0).map_or(String::new(), |s| {
        let open = set.fill.map_or(0.4, |f| f[1]);
        format!("\n#define FLOOR_ABS {:?}\n#define FLOOR_OPEN {open:?}", s.floor)
    });
    let open = set.semrt.map(|s| s.open).unwrap_or_default();
    let mut parts = open_defines(&open);
    if let Some(paint) = set.paint {
        if !open.covers() && open.bounce.is_none() {
            parts += &format!("\n#define COVER_REACH {:?}", open.roof[1]);
        }
        parts += &format!("\n#define PAINT {}", paint as u32);
    }
    let raise = [
        // (With `LARP_SEMRT_BOUNCE` it is the wide form's, below.)
        if open.bounce.is_some() { None } else { Some(pipeline(&format!("RAISE{fill}{floor}{parts}"), s!("raise"))?) },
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
    let mut some = |on: bool, part: String, entry| on.then(|| pipeline(&part, entry)).transpose();
    let [from, full] = open.outdoors;
    let outside = some(open.any() || set.watched(), format!("OUTSIDE\n#define OUT_FROM {from:?}\n#define OUT_FULL {full:?}{}", if open.wide() { format!("\n#define OUT_FALL {OUT_FALL:?}") } else { String::new() }), s!("outside"))?;
    let reach = format!("COVER_REACH {:?}", open.roof[1]);
    // (The wide form finds what covers a point by itself.)
    let covers = (open.covers() || set.watched()) && !open.wide();
    let cover = some(covers, reach.clone(), s!("cover"))?.zip(some(covers, reach, s!("below"))?).map(|(a, b)| [a, b]);
    let find = some(set.tell, if open.wide() { "TELL\n#define TELL_CAMERA" } else { "TELL" }.to_owned(), s!("tell"))?;
    let write = some(set.tell, "TELL".to_owned(), s!("say"))?;
    let sky = some(open.tint > 0.0, "SKY_KEEP".to_owned(), s!("sky"))?;
    let miss_open = match set.miss.zip(open.miss) {
        Some(([k, floor], most)) => some(
            true,
            format!("MISS_CAP {k:?}\n#define MISS_FLOOR {floor:?}\n#define MISS_SKY {:?}", most.max(k)),
            s!("bound_miss"),
        )?,
        None => None,
    };
    let wide = if open.wide() {
        let mut pipeline = |part: &str, entry| build(&mut wide_root, &format!("WIDE\n#define {part}"), entry);
        let small = pipeline("SMALL_KEEP", s!("small"))?;
        let camera = pipeline("CAMERA", s!("camera"))?;
        let trace = match set.miss.filter(|_| open.trace) {
            Some([k, floor]) => {
                let part = trace_defines(k, floor, &open);
                Some([pipeline(&part, s!("trace_miss"))?, pipeline(&format!("{part}\n#define RAYS_AS_FLOATS"), s!("trace_miss"))?])
            }
            None => None,
        };
        let mut found = Vec::new();
        for (part, entry, x, y) in wide_found(&open) {
            found.push((pipeline(&part, entry)?, x, y));
        }
        let raise = match open.bounce {
            Some(_) => Some(pipeline(&format!("RAISE{fill}{floor}{parts}"), s!("raise"))?),
            None => None,
        };
        let root = wide_root.ok_or_else(windows::core::Error::empty)?;
        Some(Wide { root, small, camera, trace, found, raise })
    } else {
        None
    };
    let made = |bytes| buffer(bytes).ok_or_else(windows::core::Error::empty);
    let tell = match find.zip(write) {
        // (Without the buffer nothing is told; the light is not given up for it.)
        Some((find, write)) => {
            let shared = shared(TOLD_BYTES);
            if shared.is_none() {
                tracing::warn!("FAVELA ambient light: no memory to tell what is read in (LARP_AMBIENT_TELL)");
            }
            shared.map(|(buffer, data)| Told { find, write, buffer, data })
        }
        None => None,
    };
    Ok(Pass {
        root: root.ok_or_else(windows::core::Error::empty)?,
        keep,
        mean,
        place,
        gather,
        raise,
        side,
        miss,
        outside,
        cover,
        sky,
        miss_open,
        points: made(if wide.is_some() { WIDE_BYTES } else { POINT_BYTES })?,
        wide,
        tell,
        cells: made(CELL_BYTES)?,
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
                use crate::hostmem::Pool;
                make(&host.device, set(), |bytes| host.uav_buffer(Pool::Bind, bytes), |bytes| host.shared_buffer(Pool::ReadBack, bytes))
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
    /// What the missed rays' program read of them, for [`Role::Miss`] when it
    /// is asked for ([`follows_rays`]).
    pub(crate) rays: Option<Rays>,
}

/// What the rays' miss read ([`RAY`], [`RAY_FAR`], [`RAY_ROWS`]).
#[derive(Clone, Copy)]
pub(crate) struct Rays {
    pub(crate) ray: D3D12_GPU_DESCRIPTOR_HANDLE,
    /// Whether the rays' view is of floats (their bits are the same).
    pub(crate) floats: bool,
    pub(crate) far: D3D12_GPU_DESCRIPTOR_HANDLE,
    /// The constants as raw bytes, which begin `shift` bytes into the view.
    pub(crate) rows: D3D12_GPU_DESCRIPTOR_HANDLE,
    pub(crate) shift: u32,
}

/// Whether the passes after the rays' miss take what it read ([`Rays`]).
pub(crate) fn follows_rays(form: Form) -> bool {
    form == Form::StandIn && set().semrt.is_some_and(|s| s.open.wide())
}

/// How the views of the rays and of their distances are made, by the
/// textures' formats: the first as integers or (true) floats, both one number
/// a texel; none for other kinds.
pub(crate) fn ray_formats(ray: i32, far: i32) -> Option<(DXGI_FORMAT, bool, DXGI_FORMAT)> {
    // R32_TYPELESS, R32_UINT; R32_FLOAT; for the distance R16_FLOAT too.
    let (ray, floats) = match ray {
        39 | 42 => (42, false),
        41 => (41, true),
        _ => return None,
    };
    let far = match far {
        39 | 41 => 41,
        53 | 54 => 54,
        _ => return None,
    };
    Some((DXGI_FORMAT(ray), floats, DXGI_FORMAT(far)))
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
        if let Some(told) = &pass.tell {
            say(told, set());
            list.keep(&told.buffer);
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

/// What the title's light counts for at most in `form`: without rays and
/// with `LARP_SEMRT_FIX`, the lower of the two.
fn most(set: &Set, form: Form) -> f32 {
    match (form, set.semrt) {
        (Form::StandIn, Some(semrt)) => set.most.min(semrt.most),
        _ => set.most,
    }
}

/// The tangent of half the view's height the passes take for the title's.
const HALF_HEIGHT: f32 = 0.45;

/// The same as set: the title's is known once its upscaler has run.
fn half_height(set: &Set) -> f32 {
    set.half.unwrap_or_else(|| {
        let half = (0.5 * f32::from_bits(CAMERA.load(Relaxed) as u32)).tan();
        if half > 0.02 && half < 4.0 { half } else { HALF_HEIGHT }
    })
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
    let (near, half) = match form {
        Form::Rays if set.v2 => (Set::default().near, HALF_HEIGHT),
        _ => (set.near, half_height(set)),
    };
    let words: [u32; WORDS] = [
        level.to_bits(),
        set.shade[0].to_bits(),
        set.shade[1].to_bits(),
        // The near plane in metres and the tangent of half the view's height:
        // the title's usual ones (a zoom's are not read: they turn the creases'
        // size, and what `LARP_SEMRT_ROOF` finds overhead).
        near.to_bits(),
        half.to_bits(),
        views.size[0],
        views.size[1],
        (if runs == 0 { 1.0f32 } else { 0.04 }).to_bits(),
        most(set, form).to_bits(),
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
    // The wide form's passes: one root signature or the other is set, each
    // with everything its programs name.
    let wide = pass.wide.as_ref().filter(|_| form == Form::StandIn);
    let root_of = |wide: Option<&Wide>| {
        let mut all = [0; WIDE_WORDS];
        all[..WORDS].copy_from_slice(&words);
        all[WORDS] = views.rays.map_or(0, |r| r.shift);
        let n = if wide.is_some() { WIDE_WORDS } else { WORDS };
        // SAFETY: an open list with the heap of the views set; the constants
        // are copied now.
        unsafe {
            l.SetComputeRootSignature(wide.map_or(&pass.root, |w| &w.root));
            l.SetComputeRoot32BitConstants(0, n as u32, all.as_ptr().cast(), 0);
            l.SetComputeRootDescriptorTable(1, views.depth);
            l.SetComputeRootDescriptorTable(2, views.image);
            l.SetComputeRootUnorderedAccessView(3, pass.cells.GetGPUVirtualAddress());
            l.SetComputeRootUnorderedAccessView(4, pass.points.GetGPUVirtualAddress());
            // (Never unset, whichever passes run.)
            l.SetComputeRootDescriptorTable(5, views.image);
            if let (Some(_), Some(rays)) = (wide, &views.rays) {
                l.SetComputeRootDescriptorTable(6, rays.ray);
                l.SetComputeRootDescriptorTable(7, rays.far);
                l.SetComputeRootDescriptorTable(8, rays.rows);
            }
        }
    };
    wait();
    root_of(None);
    match role {
        Role::Radiance => {
            run(&pass.keep, 4, 5);
            run(&pass.mean, 1, 1);
            if let Some(wide) = wide {
                root_of(Some(wide));
                run(&wide.small, 60, 34);
            }
        }
        Role::Miss => {
            let alone = form == Form::StandIn;
            if let Some(sky) = pass.sky.as_ref().filter(|_| alone) {
                run(sky, 1, 1);
            }
            if let (Some(wide), Some(rays)) = (wide, &views.rays) {
                root_of(Some(wide));
                run(&wide.camera, 1, 1);
                if let Some(trace) = &wide.trace {
                    run(&trace[usize::from(rays.floats)], groups[0], groups[1]);
                    return;
                }
                root_of(None);
            }
            if let Some(miss) = pass.miss_open.as_ref().filter(|_| alone).or(pass.miss.as_ref()) {
                run(miss, groups[0], groups[1]);
            }
        }
        Role::Resolve => {
            run(&pass.place, 4, 5);
            run(&pass.gather, 5, POINT_ROWS.div_ceil(every));
            if form == Form::StandIn {
                if let Some(outside) = &pass.outside {
                    run(outside, 1, 1);
                }
                for cover in pass.cover.iter().flatten() {
                    run(cover, 5, POINT_ROWS.div_ceil(every));
                }
                if let Some(wide) = wide {
                    root_of(Some(wide));
                    for (pso, x, y) in &wide.found {
                        run(pso, *x, *y);
                    }
                    root_of(None);
                }
                if let Some(told) = pass.tell.as_ref().filter(|_| tells(runs)) {
                    run(&told.find, 1, 1);
                    // SAFETY: as above; the buffer is kept by the list and takes
                    // what the program writes; the points come back after it.
                    unsafe { l.SetComputeRootUnorderedAccessView(4, told.buffer.GetGPUVirtualAddress()) };
                    run(&told.write, 1, 1);
                    // SAFETY: as above.
                    unsafe { l.SetComputeRootUnorderedAccessView(4, pass.points.GetGPUVirtualAddress()) };
                }
            }
            if let Some((wide, raise)) = wide.and_then(|w| Some((w, w.raise.as_ref()?))) {
                root_of(Some(wide));
                run(raise, groups[0], groups[1]);
                root_of(None);
            } else if let Some(raise) = &pass.raise[form as usize] {
                run(raise, groups[0], groups[1]);
            } else {
                return;
            }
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
    let Some((_, level)) = effect() else {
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
