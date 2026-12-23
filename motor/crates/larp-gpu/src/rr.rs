//! FAVELA: DLSS Ray Reconstruction (`NVSDK_NGX_Feature_RayReconstruction`,
//! 13, the model `nvngx_dlssd.dll`) in place of DLSS Super Resolution, where
//! `LARP_DLSS_RR=1` or `ray_reconstruction = on` asks for it. **Off unless
//! asked**: with it off nothing here runs past one atomic read.
//!
//! Ported from skuza-oss/vodka (GPL-3.0): `crates/larp-gpu/src/rr.rs`,
//! `rr/convert.rs`, `rr/gbuffer.rs` and the Ray Reconstruction parts of
//! `dlss.rs`, commits 779af6e4 ("feat(dlss): add DLSS Ray Reconstruction (PR
//! #930) ...", its Ray Reconstruction part only), 08aa0a43 ("fix(gpu,rr): ...
//! fix RR car glass & denoiser patches") and the v0.7.0 state ad61e457. That
//! is itself the port of larpcity/larp PR #930 by wh1te-rgb (commits by
//! Swaizhd; the octahedral normals' field order fixed there by BrandonCasa),
//! with the guide lifetime of Tequila 94e3ef8 and the resident Super
//! Resolution feature of Xmarc (@recompdev).
//!
//! What it does: the title's G-buffer pass is found by its targets' formats
//! as they are bound ([`gbuffer`]); at the title's upscaler dispatch a
//! compute pass of ours ([`convert`]) turns those targets into the guides
//! Ray Reconstruction takes (linear diffuse albedo, specular albedo
//! integrated with `EnvBRDFApprox2` from F0, world normals with the
//! roughness packed, and where their input is there the specular hit
//! distance and a reactive mask), and `crate::dlss` evaluates Ray
//! Reconstruction with them in place of Super Resolution. The title's own
//! denoisers stay (vodka 08aa0a43 found taking the reflections' spatial
//! filter out gives red car glass and costs 16 to 34% in reflective scenes).
//!
//! Any frame it cannot run (no G-buffer seen, no HDR colour, a texture
//! gone, NGX refusing) falls back to Super Resolution with a line saying
//! why, once per reason. The guards of ours over vodka's known problems
//! (its issues #782, #1656, #449, #1677, #1502):
//!
//! - **No feature made without room** ([`may_create`]): the Ray
//!   Reconstruction feature is made only with `LARP_RR_HEADROOM_MB` (1024)
//!   of the card's budget free; else Super Resolution upscales and it is
//!   asked again [`COOL_FRAMES`] frames later.
//! - **One feature at a time**: `crate::dlss` lets Super Resolution's
//!   feature go while Ray Reconstruction runs unless the card has ample room
//!   (`LARP_RR_KEEP_SR`), and a change of mode lets both go before the new
//!   one is made, so a switch never holds four.
//! - **No churn** ([`churning`]): three features made within
//!   [`CHURN_FRAMES`] frames pause Ray Reconstruction for [`COOL_FRAMES`].
//! - **The card's memory watched** ([`watched`]): over the budget at
//!   [`WATCH_STRIKES`] looks in a row, Ray Reconstruction is given up for
//!   the run (`LARP_RR_VRAM_WATCH=0`: never).
//! - **Refusals end it**: [`GIVE_UP_AFTER`] evaluations refused in a row,
//!   or [`UNMADE_GIVE_UP_AFTER`] features NGX would not make, and Super
//!   Resolution takes the rest of the run.
//! - **Its inputs said** ([`Inputs`]): one line each time the set changes.
//! - **Inputs checked before a view is made** ([`castable`]): a guide's
//!   source that is not a plain 2D texture of a format its view can read is
//!   refused, where a wrong view would lose the device.

mod convert;
pub(crate) mod gbuffer;
pub(crate) mod hit;
pub(crate) mod masks;
mod pass;
pub(crate) mod water;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DIMENSION_TEXTURE2D, ID3D12Resource};

use crate::host::HostList;

/// The title's G-buffer pass, as vodka found it: six targets of formats
/// 29/28/28/28/34/28 (`R8G8B8A8_UNORM_SRGB`, three `R8G8B8A8_UNORM`,
/// `R16G16_FLOAT`, `R8G8B8A8_UNORM`); the albedo in slot 0, F0 (stored as
/// its square root) in slot 2, the normals in slot 1 as 24 bits of
/// octahedral code in green, blue and alpha, the gloss in slot 1's red.
pub const BUILT_IN: &str = "pass:29/28/28/28/34/28,albedo:0,specular:2f0sq,normals:1oct24,roughness:1gloss";

const FFX_HDR: u32 = 1 << 0;
/// Evaluations NGX refuses in a row before Super Resolution takes the run.
pub(crate) const GIVE_UP_AFTER: u64 = 3;
/// Features NGX refuses to make in a row before Super Resolution takes the
/// run (each refusal pauses Ray Reconstruction for [`COOL_FRAMES`] first).
pub(crate) const UNMADE_GIVE_UP_AFTER: u64 = 2;
/// How long Ray Reconstruction pauses after a refusal for want of room or
/// after churn, in frames.
pub(crate) const COOL_FRAMES: u64 = 600;
/// Three features made within this many frames are churn.
pub(crate) const CHURN_FRAMES: u64 = 120;
/// The card's memory is looked at every this many evaluations.
const WATCH_EVERY: u64 = 120;
/// Looks over the budget in a row that end Ray Reconstruction for the run.
pub(crate) const WATCH_STRIKES: u32 = 3;

// Tequila 94e3ef8 lets fades reuse guides for up to 600 frames. These
// caches hold title addresses, not resource identities. Allow a tighter
// window but never extend the existing four-frame lifetime.
const MAX_FRESH_FRAMES: u64 = 4;

fn guide_age_limit(value: &str) -> u64 {
    value.trim().parse::<u64>().unwrap_or(MAX_FRESH_FRAMES).clamp(1, MAX_FRESH_FRAMES)
}

fn fresh_frames() -> u64 {
    static LIMIT: OnceLock<u64> = OnceLock::new();
    *LIMIT.get_or_init(|| guide_age_limit(&std::env::var("LARP_RR_FRESH_FRAMES").unwrap_or_default()))
}

/// Override from the settings: 0 = unset (use env), 1 = off, 2 = on.
static ASKED_OVERRIDE: AtomicU8 = AtomicU8::new(0);
static GIVEN_UP: AtomicBool = AtomicBool::new(false);
/// The frame Ray Reconstruction is paused until ([`cool`]); 0: not paused.
static COOL_UNTIL: AtomicU64 = AtomicU64::new(0);
static FAILED_IN_A_ROW: AtomicU64 = AtomicU64::new(0);
/// Features NGX refused to make in a row ([`creation_failed`]).
static UNMADE_IN_A_ROW: AtomicU64 = AtomicU64::new(0);
static USED: AtomicU64 = AtomicU64::new(0);
static FELL_BACK: AtomicU64 = AtomicU64::new(0);
static LAST_TAKEN: AtomicU8 = AtomicU8::new(0);
static SWITCHES: AtomicU64 = AtomicU64::new(0);
static STRIKES: AtomicU32 = AtomicU32::new(0);
static HIT: Mutex<Option<(usize, u64)>> = Mutex::new(None);
static VIEW: Mutex<Option<(View, u64)>> = Mutex::new(None);
/// The frames the last three features were made at ([`churning`]).
static MADE_AT: Mutex<[u64; 3]> = Mutex::new([0; 3]);

/// A switch's word: `1`/`on`/`true`, `0`/`off`/`false`; anything else none.
fn flag(text: &str) -> Option<bool> {
    let t = text.trim();
    if ["1", "on", "true", "yes"].iter().any(|w| t.eq_ignore_ascii_case(w)) {
        Some(true)
    } else if ["0", "off", "false", "no"].iter().any(|w| t.eq_ignore_ascii_case(w)) {
        Some(false)
    } else {
        None
    }
}

fn env_flag(name: &str) -> Option<bool> {
    flag(&std::env::var(name).ok()?)
}

/// The frame being made, as the guides' ages count it.
fn now() -> u64 {
    crate::queue::presented() + 1
}

/// The settings' word (`ray_reconstruction`, which `LARP_DLSS_RR` wins
/// over): `None` leaves it to the variable alone.
pub fn ask(on: Option<bool>) {
    let code = match on {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    };
    let was = asked();
    ASKED_OVERRIDE.store(code, Relaxed);
    // Said where it changes hands only: nothing at a start that leaves it off.
    if was != asked() && crate::dlss::rr_available() {
        tracing::info!(
            target: "larp_gpu::host",
            "Ray Reconstruction: {} (ray_reconstruction / LARP_DLSS_RR)",
            if asked() { "asked for; it takes Super Resolution's place from the next upscaler dispatch" } else { "off; DLSS Super Resolution upscales" }
        );
    }
    if !asked() {
        release_guides();
    }
}

/// Whether Ray Reconstruction is asked for: the settings' word, else
/// `LARP_DLSS_RR` (vodka's `LARP_RR` too), else off.
pub fn asked() -> bool {
    match ASKED_OVERRIDE.load(Relaxed) {
        1 => false,
        2 => true,
        _ => {
            static ENV: OnceLock<bool> = OnceLock::new();
            *ENV.get_or_init(|| env_flag("LARP_DLSS_RR").or_else(|| env_flag("LARP_RR")).unwrap_or(false))
        }
    }
}

/// FAVELA (20/12): where Ray Reconstruction is left to Super Resolution though
/// asked for: `LARP_RR_NEEDS_RT=1`, without host ray tracing (nothing traced is
/// there to reconstruct); `LARP_RR_LEAST_LINES=<n>`, under `n` lines rendered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rules {
    needs_rt: bool,
    least_lines: u32,
}

impl Rules {
    const WHY: [&str; 2] =
        ["host ray tracing is off (LARP_RR_NEEDS_RT)", "too few lines are rendered (LARP_RR_LEAST_LINES)"];
    fn of(needs_rt: Option<bool>, least_lines: Option<&str>) -> Rules {
        Rules { needs_rt: needs_rt.unwrap_or(false), least_lines: least_lines.and_then(|t| t.trim().parse().ok()).unwrap_or(0) }
    }
    /// Why it does not run, if so: a place in [`Rules::WHY`].
    fn against(self, rays: bool, lines: u32) -> Option<usize> {
        if self.needs_rt && !rays {
            Some(0)
        } else if lines < self.least_lines {
            Some(1)
        } else {
            None
        }
    }
}

/// Why the rules kept it off the last dispatch, for the menu: 0 they did not,
/// else its place in [`Rules::WHY`] from 1.
static KEPT_OFF: AtomicU8 = AtomicU8::new(0);

/// Whether the rules let it run in a context of `lines` rendered at most; said
/// once for each reason where not.
pub(crate) fn lets(lines: u32) -> bool {
    static RULES: OnceLock<Rules> = OnceLock::new();
    let rules = *RULES.get_or_init(|| Rules::of(env_flag("LARP_RR_NEEDS_RT"), std::env::var("LARP_RR_LEAST_LINES").ok().as_deref()));
    if rules == (Rules { needs_rt: false, least_lines: 0 }) {
        return true;
    }
    let against = rules.against(crate::rt::asked(), lines);
    KEPT_OFF.store(against.map_or(0, |i| i as u8 + 1), Relaxed);
    let Some(i) = against else { return true };
    static SAID: [std::sync::Once; 2] = [const { std::sync::Once::new() }; 2];
    SAID[i].call_once(|| {
        tracing::info!(target: "larp_gpu::host", lines, "Ray Reconstruction: left to DLSS Super Resolution, {}", Rules::WHY[i]);
    });
    false
}

/// Whether Ray Reconstruction runs where its guides are there: asked for,
/// the model there, not given up and not paused.
pub(crate) fn ready() -> bool {
    asked() && crate::dlss::rr_available() && !GIVEN_UP.load(Relaxed) && !cooling(COOL_UNTIL.load(Relaxed), now())
}

fn cooling(until: u64, now: u64) -> bool {
    now < until
}

/// FAVELA (20/12): whether it reconstructs the frames now (for the benchmark's result).
pub(crate) fn used_now() -> bool {
    USED.load(Relaxed) > 0 && KEPT_OFF.load(Relaxed) == 0 && ready()
}

/// For the settings menu.
pub fn status() -> String {
    if !crate::dlss::rr_available() {
        return "Unavailable (NGX has no Ray Reconstruction: nvngx_dlssd.dll missing from the DLSS folder, an old driver, or DLSS not in use).".to_owned();
    }
    if GIVEN_UP.load(Relaxed) {
        return "Given up for this run (NGX refusals or the card's memory over its budget); DLSS Super Resolution upscales.".to_owned();
    }
    if !asked() {
        return "Off (DLSS Super Resolution upscales).".to_owned();
    }
    if let Some(why) = usize::from(KEPT_OFF.load(Relaxed)).checked_sub(1).map(|i| Rules::WHY[i]) {
        return format!("Left to DLSS Super Resolution: {why}.");
    }
    let (used, fell) = (USED.load(Relaxed), FELL_BACK.load(Relaxed));
    if cooling(COOL_UNTIL.load(Relaxed), now()) {
        return format!("Paused (no room on the card, or too many features made); DLSS Super Resolution upscales for now ({used} frames reconstructed, {fell} by Super Resolution).");
    }
    if used > 0 {
        format!("Active ({used} frames reconstructed, {fell} by Super Resolution).")
    } else {
        "On (waiting for the title's G-buffer pass; needs DLSS as the upscaler and HDR colour).".to_owned()
    }
}

/// Ray Reconstruction's preset (`LARP_DLSS_RR_PRESET`, `crate::ngxfiles`):
/// 0 is NVIDIA's own pick per mode.
pub(crate) fn preset() -> u32 {
    crate::ngxfiles::picked().rr_preset
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Roughness {
    Packed,
    Slot(usize),
    Gloss(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Normals {
    Plain,
    Oct24,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Specular {
    Albedo,
    F0,
    F0Squared,
}

/// Where the guides lie in the title's G-buffer pass (`LARP_RR_GBUFFER`,
/// else [`BUILT_IN`]): the pass's target formats (`_`: a null slot), and
/// the slot and coding of each guide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Map {
    pub pass: Vec<u32>,
    pub albedo: usize,
    pub specular: usize,
    pub specular_kind: Specular,
    pub normals: usize,
    pub normals_kind: Normals,
    pub roughness: Roughness,
    pub specular_motion: Option<usize>,
}

fn slot_and_suffix(key: &str, value: &str) -> Result<(usize, String), String> {
    let digits = value.chars().take_while(char::is_ascii_digit).count();
    let slot = value[..digits].parse::<usize>().map_err(|_| format!("{key}: `{value}` is not a slot number"))?;
    Ok((slot, value[digits..].trim().to_ascii_lowercase()))
}

impl Map {
    pub(crate) fn parse(spec: &str) -> Result<Map, String> {
        let mut pass = None;
        let (mut albedo, mut specular, mut normals, mut roughness, mut specular_motion) = (None, None, None, None, None);
        for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (key, value) = part.split_once(':').ok_or_else(|| format!("`{part}` is not key:value"))?;
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
            let plain = |v: &str| match slot_and_suffix(&key, v)? {
                (n, s) if s.is_empty() => Ok(n),
                (_, s) => Err(format!("{key}: `{s}` after the slot means nothing here")),
            };
            match key.as_str() {
                "pass" => {
                    let formats = value
                        .split('/')
                        .map(|f| match f.trim() {
                            "_" => Ok(0),
                            f => f.parse::<u32>().map_err(|_| format!("pass: `{f}` is not a format number")),
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    pass = Some(formats);
                }
                "albedo" => albedo = Some(plain(value)?),
                "specular" => {
                    let (n, s) = slot_and_suffix(&key, value)?;
                    let kind = match s.as_str() {
                        "" => Specular::Albedo,
                        "f0" => Specular::F0,
                        "f0sq" => Specular::F0Squared,
                        _ => return Err(format!("specular: `{s}` is not f0 or f0sq")),
                    };
                    specular = Some((n, kind));
                }
                "normals" => {
                    let (n, s) = slot_and_suffix(&key, value)?;
                    let kind = match s.as_str() {
                        "" => Normals::Plain,
                        "oct24" => Normals::Oct24,
                        _ => return Err(format!("normals: `{s}` is not oct24")),
                    };
                    normals = Some((n, kind));
                }
                "roughness" => {
                    let (n, s) = slot_and_suffix(&key, value)?;
                    if !matches!(s.as_str(), "" | "a" | "gloss") {
                        return Err(format!("roughness: `{s}` is not a or gloss"));
                    }
                    roughness = Some((n, s));
                }
                "specmv" => specular_motion = Some(plain(value)?),
                _ => return Err(format!("unknown key `{key}`")),
            }
        }
        let missing = |name: &str| format!("no {name}");
        let pass = pass.ok_or_else(|| missing("pass"))?;
        if pass.len() > 8 {
            return Err(format!("pass: {} targets, more than the 8 a pass binds", pass.len()));
        }
        let albedo = albedo.ok_or_else(|| missing("albedo"))?;
        let (specular, specular_kind) = specular.ok_or_else(|| missing("specular"))?;
        let (normals, normals_kind) = normals.ok_or_else(|| missing("normals"))?;
        let (rough_slot, how) = roughness.ok_or_else(|| missing("roughness"))?;
        let red_free = normals_kind == Normals::Oct24;
        let roughness = match (how.as_str(), rough_slot == normals) {
            ("a", true) if red_free => return Err(format!("roughness:{rough_slot}a conflicts with oct24 normals")),
            ("a", true) => Roughness::Packed,
            ("a", false) => return Err(format!("roughness:{rough_slot}a must match normals slot ({normals})")),
            (_, true) if !red_free => return Err(format!("roughness:{rough_slot} collides with plain normals")),
            ("gloss", _) => Roughness::Gloss(rough_slot),
            _ => Roughness::Slot(rough_slot),
        };
        let map = Map { pass, albedo, specular, specular_kind, normals, normals_kind, roughness, specular_motion };
        for (name, slot) in map.slots() {
            match map.pass.get(slot) {
                None => return Err(format!("{name}:{slot}: slot past pass length {}", map.pass.len())),
                Some(0) => return Err(format!("{name}:{slot}: null slot")),
                Some(_) => {}
            }
        }
        Ok(map)
    }

    fn slots(&self) -> impl Iterator<Item = (&'static str, usize)> {
        let roughness = match self.roughness {
            Roughness::Packed => None,
            Roughness::Slot(s) | Roughness::Gloss(s) => Some(("roughness", s)),
        };
        [("albedo", self.albedo), ("specular", self.specular), ("normals", self.normals)]
            .into_iter()
            .chain(roughness)
            .chain(self.specular_motion.map(|s| ("specmv", s)))
    }

    fn roughness_slot(&self) -> usize {
        match self.roughness {
            Roughness::Packed => self.normals,
            Roughness::Slot(s) | Roughness::Gloss(s) => s,
        }
    }

    /// Whether the targets need the conversion pass (else they are handed
    /// to Ray Reconstruction as they are).
    pub(crate) fn converts(&self) -> bool {
        self.normals_kind != Normals::Plain
            || self.specular_kind != Specular::Albedo
            || matches!(self.roughness, Roughness::Gloss(_))
            || self.roughness_slot() == self.normals && self.roughness != Roughness::Packed
            || self.pass.get(self.albedo).is_some_and(|&f| srgb(f))
    }

    fn plain_normals_refused(&self, format: u32) -> Option<String> {
        (self.normals_kind == Normals::Plain && !matches!(format, 2 | 6 | 10))
            .then(|| format!("format {format} is not RGB16F, RGBA16F or RGBA32F"))
    }
}

fn map() -> Option<Result<&'static Map, &'static str>> {
    static MAP: OnceLock<Option<Result<Map, String>>> = OnceLock::new();
    MAP.get_or_init(|| {
        let raw = std::env::var("LARP_RR_GBUFFER").ok();
        let spec = raw.as_deref().unwrap_or(BUILT_IN).trim();
        if spec.eq_ignore_ascii_case("none") { None } else { Some(Map::parse(spec)) }
    })
    .as_ref()
    .map(|r| r.as_ref().map_err(String::as_str))
}

fn srgb(format: u32) -> bool {
    matches!(format, 29 | 72 | 75 | 78 | 91 | 93 | 99)
}

pub(crate) fn typeless(format: u32) -> bool {
    matches!(format, 1 | 5 | 9 | 15 | 19 | 23 | 27 | 33 | 39 | 48 | 53 | 60 | 70 | 73 | 76 | 79 | 82 | 83 | 90 | 92 | 94 | 97)
}

/// The typeless format of a `DXGI_FORMAT`'s family, for the families a
/// guide's source can have (0: not one of them).
fn family(format: u32) -> u32 {
    match format {
        9..=14 => 9,       // R16G16B16A16
        23..=25 => 23,     // R10G10B10A2
        26 => 26,          // R11G11B10_FLOAT (no typeless: its own family)
        27..=32 => 27,     // R8G8B8A8
        33..=38 => 33,     // R16G16
        39..=43 => 39,     // R32
        48..=52 => 48,     // R8G8
        53..=59 => 53,     // R16
        60..=65 => 60,     // R8
        87 | 90 | 91 => 90, // B8G8R8A8
        _ => 0,
    }
}

/// FAVELA (over vodka, for its issue #782, device removed with Ray
/// Reconstruction on): the format the colour's host copy is read through
/// for the reactive mask, its own or, for a typeless one, the float of its
/// family; none for any other typeless format (no reactive mask of ours
/// then). A view of a typeless format is no error the device returns: the
/// device is lost.
pub(crate) fn color_view_format(own: u32) -> Option<u32> {
    match own {
        1 => Some(2),   // R32G32B32A32_TYPELESS: FLOAT
        9 => Some(10),  // R16G16B16A16_TYPELESS: FLOAT
        39 => Some(41), // R32_TYPELESS: FLOAT
        0 => None,
        f if typeless(f) => None,
        f => Some(f),
    }
}

/// Whether a view of format `view` can be made of a texture of format
/// `own`: the same format, or one of a typeless texture's family. A view
/// the device refuses is not an error it returns: the device is lost.
pub(crate) fn castable(own: u32, view: u32) -> bool {
    view != 0 && !typeless(view) && (own == view || typeless(own) && family(own) != 0 && family(own) == family(view))
}

/// The camera, from the constants of the title's reflection resolve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    pub world_to_view: [[f32; 4]; 4],
    pub view_to_world: [[f32; 4]; 4],
    pub position: [f32; 3],
    pub scale: [f32; 2],
}

impl View {
    /// The camera in 51 words of the resolve's constants: a rotation at
    /// word 0, its inverse at 32, the projection's scales at 16 and 21 and
    /// the position at 48; none where the words are not that.
    pub(crate) fn of_constants(words: &[u32]) -> Option<View> {
        if words.len() < 51 {
            return None;
        }
        let w = |i: usize| f32::from_bits(words[i]);
        let block = |at: usize| -> [[f32; 4]; 4] { std::array::from_fn(|r| std::array::from_fn(|c| w(at + r * 4 + c))) };
        let (rotation, inverse) = (block(0), block(32));
        let dot = |a: &[f32; 4], b: &[f32; 4]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let rotation_rows = (0..3).all(|i| {
            (0..3).all(|j| (dot(&rotation[i], &rotation[j]) - f32::from(u8::from(i == j))).abs() < 1e-3) && rotation[i][3] == 0.0
        });
        let no_translation = rotation[3] == [0.0, 0.0, 0.0, 1.0] && inverse[3] == [0.0, 0.0, 0.0, 1.0];
        let transposed = (0..3).all(|i| (0..3).all(|j| (rotation[i][j] - inverse[j][i]).abs() < 1e-4));
        let scale = [w(16), w(21)].map(|s| if s.is_finite() && s > 0.0 { s } else { 0.0 });
        if !(rotation_rows && no_translation && transposed) {
            return None;
        }
        let position = [w(48), w(49), w(50)];
        if !position.iter().all(|p| p.is_finite()) {
            return None;
        }
        let mut world_to_view = rotation;
        // Row-vector convention (`v_row * M`): row 3 holds `-pos * R` so `[pos, 1] * WTV == [0, 0, 0, 1]`.
        for j in 0..3 {
            world_to_view[3][j] = -(position[0] * rotation[0][j] + position[1] * rotation[1][j] + position[2] * rotation[2][j]);
        }
        world_to_view[3][3] = 1.0;
        Some(View { world_to_view, view_to_world: inverse, position, scale })
    }
}

/// The constants of a dispatch of the title's reflection resolve
/// (`crate::draw`): the frame's camera where they hold one.
pub(crate) fn note_view(words: &[u32]) {
    if let Some(view) = View::of_constants(words) {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                target: "larp_gpu::host",
                forward = ?view.view_to_world[2],
                position = ?view.position,
                "Ray Reconstruction: the camera read from the title's reflection resolve (said once)"
            );
        }
        *VIEW.lock().unwrap_or_else(|e| e.into_inner()) = Some((view, now()));
    }
}

/// The texture the title's reflection filter reads at table 1 dword 56
/// (`crate::draw`), by its address. Taken for the hit distance after vodka
/// 779af6e4; it is the surface's linear depth ([`hit`] has the rays').
pub(crate) fn note_hit_distance(resource: usize) {
    *HIT.lock().unwrap_or_else(|e| e.into_inner()) = Some((resource, now()));
}

/// Whether `name` turns a part of the guides off: read once, as the
/// environment is the launch's.
fn turned_off(cell: &OnceLock<bool>, name: &str) -> bool {
    *cell.get_or_init(|| env_flag(name) == Some(false))
}

fn camera_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    turned_off(&OFF, "LARP_RR_CAMERA")
}

fn translation_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    turned_off(&OFF, "LARP_RR_TRANSLATION")
}

/// A dispatch of the title's that reads the texture of the [`hit::Source`]
/// asked for is about to be recorded into `list`: it is copied there. Nothing
/// with `LARP_RR_HIT=0`.
pub(crate) fn hit_read(list: &HostList, resource: usize, sized: Option<usize>) {
    if !hit_off() {
        hit::seen(list, resource, sized, now());
    }
}

fn hit_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    turned_off(&OFF, "LARP_RR_HIT")
}

fn reactive_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    turned_off(&OFF, "LARP_RR_REACTIVE")
}

fn watch_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    turned_off(&OFF, "LARP_RR_VRAM_WATCH")
}

fn view(fresh: &std::ops::RangeInclusive<u64>) -> Option<View> {
    if camera_off() {
        return None;
    }
    let (mut v, frame) = (*VIEW.lock().unwrap_or_else(|e| e.into_inner()))?;
    if !fresh.contains(&frame) {
        return None;
    }
    if translation_off() {
        v.world_to_view[3] = [0.0, 0.0, 0.0, 1.0];
    }
    Some(v)
}

// Both SR and RR call took() on success. This survives the periodic reset
// of the DLSS diagnostics counters, including during a G-buffer probe.
fn has_evaluated() -> bool {
    LAST_TAKEN.load(Relaxed) != 0
}

/// Whether the evaluation about to run (`by_rr`: Ray Reconstruction's) is
/// not of the feature that ran last: its history is of other frames, and
/// it is reset.
pub(crate) fn switching(by_rr: bool) -> bool {
    let want = if by_rr { 2 } else { 1 };
    let last = LAST_TAKEN.load(Relaxed);
    last != 0 && last != want
}

/// FAVELA (20/12), for F9's panel: Ray Reconstruction made the last frame
/// DLSS evaluated.
pub(crate) fn made_the_last() -> bool {
    LAST_TAKEN.load(Relaxed) == 2
}

/// An evaluation ran (`by_rr`: Ray Reconstruction's).
pub(crate) fn took(by_rr: bool) {
    let want = if by_rr { 2 } else { 1 };
    let before = LAST_TAKEN.swap(want, Relaxed);
    if before != 0 && before != want {
        let switches = SWITCHES.fetch_add(1, Relaxed) + 1;
        if switches <= 10 || switches.is_multiple_of(100) {
            tracing::info!(
                target: "larp_gpu::host",
                switches,
                to = if by_rr { "Ray Reconstruction" } else { "DLSS Super Resolution" },
                "Ray Reconstruction: the upscaler dispatch changed hands, the history reset (said 10 times, then every 100)"
            );
        }
    }
}

/// Ray Reconstruction evaluated a frame.
pub(crate) fn eval_succeeded() {
    FAILED_IN_A_ROW.store(0, Relaxed);
    let used = USED.fetch_add(1, Relaxed) + 1;
    if used == 1 {
        tracing::info!(
            target: "larp_gpu::host",
            preset = crate::ngxfiles::preset_name(preset()),
            "Ray Reconstruction: first frame evaluated in Super Resolution's place (LARP_DLSS_RR)"
        );
    } else if used.is_multiple_of(18_000) {
        tracing::info!(
            target: "larp_gpu::host",
            reconstructed = used,
            by_super_resolution = FELL_BACK.load(Relaxed),
            "Ray Reconstruction: still evaluating (said every 18000 frames)"
        );
    }
    if used.is_multiple_of(WATCH_EVERY) && !watch_off() {
        let over = crate::cardmem::figures().is_some_and(|f| f.used > f.budget);
        let (strikes, give_up) = watched(STRIKES.load(Relaxed), over);
        STRIKES.store(strikes, Relaxed);
        if give_up && !GIVEN_UP.swap(true, Relaxed) {
            tracing::warn!(
                target: "larp_gpu::host",
                "Ray Reconstruction: the card's memory was over its budget at {WATCH_STRIKES} looks in a row ({WATCH_EVERY} \
                 frames apart) with it on; given up for this run, DLSS Super Resolution upscales \
                 (LARP_RR_VRAM_WATCH=0 keeps it on)"
            );
        }
    }
}

/// The watch's step: the strikes after a look that found the card over its
/// budget or not, and whether that ends Ray Reconstruction.
pub(crate) fn watched(strikes: u32, over: bool) -> (u32, bool) {
    let strikes = if over { strikes + 1 } else { 0 };
    (strikes, strikes >= WATCH_STRIKES)
}

/// `LARP_RR_HEADROOM_MB` in bytes: what of the card's budget must be free
/// for a Ray Reconstruction feature to be made (1024 MB unset; 0: no check).
fn headroom() -> u64 {
    static BYTES: OnceLock<u64> = OnceLock::new();
    *BYTES.get_or_init(|| headroom_of(std::env::var("LARP_RR_HEADROOM_MB").ok().as_deref()))
}

pub(crate) fn headroom_of(text: Option<&str>) -> u64 {
    text.and_then(|t| t.trim().parse::<u64>().ok()).unwrap_or(1024).min(16 << 10) << 20
}

/// Whether the card has `need` bytes of its budget free; with no figures
/// (`None`) nothing is known against it.
pub(crate) fn room(figures: Option<(u64, u64)>, need: u64) -> bool {
    figures.is_none_or(|(budget, used)| budget.saturating_sub(used) >= need)
}

/// Whether the card has ample room to keep Super Resolution's feature
/// beside Ray Reconstruction's (vodka's prewarm rule: a budget of 10 GB
/// and 2 GB of it free). With no figures: no.
pub(crate) fn ample(figures: Option<(u64, u64)>) -> bool {
    figures.is_some_and(|(budget, used)| budget >= 10 << 30 && budget.saturating_sub(used) >= 2 << 30)
}

fn figures() -> Option<(u64, u64)> {
    crate::cardmem::figures().map(|f| (f.budget, f.used))
}

/// Whether Super Resolution's feature stays while Ray Reconstruction runs
/// (so a frame that falls back makes nothing): `LARP_RR_KEEP_SR=1` always,
/// `0` never, unset where the card has ample room ([`ample`]).
pub(crate) fn keeps_sr() -> bool {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    ASKED.get_or_init(|| env_flag("LARP_RR_KEEP_SR")).unwrap_or_else(|| ample(figures()))
}

/// Pauses Ray Reconstruction for [`COOL_FRAMES`] frames: Super Resolution
/// upscales, and the guides' textures go.
fn cool(why: &str) {
    COOL_UNTIL.store(now() + COOL_FRAMES, Relaxed);
    tracing::warn!(
        target: "larp_gpu::host",
        "Ray Reconstruction: {why}; DLSS Super Resolution upscales for the next {COOL_FRAMES} frames, then it is tried again"
    );
    release_guides();
}

/// Before a Ray Reconstruction feature is made: whether the card has the
/// room ([`headroom`]). Without it Ray Reconstruction pauses ([`cool`]).
pub(crate) fn may_create() -> bool {
    let need = headroom();
    let figures = figures();
    if room(figures, need) {
        return true;
    }
    let (budget, used) = figures.unwrap_or_default();
    cool(&format!(
        "its feature is not made, the card has {} MB of its {} MB budget free and {} MB are asked (LARP_RR_HEADROOM_MB)",
        budget.saturating_sub(used) >> 20,
        budget >> 20,
        need >> 20
    ));
    false
}

/// A feature made at frame `now` after those of `made`: whether that is
/// three within [`CHURN_FRAMES`] frames.
pub(crate) fn churning(made: &mut [u64; 3], now: u64) -> bool {
    *made = [made[1], made[2], now.max(1)];
    made[0] != 0 && now.saturating_sub(made[0]) < CHURN_FRAMES
}

/// A Ray Reconstruction feature was made.
pub(crate) fn feature_made() {
    UNMADE_IN_A_ROW.store(0, Relaxed);
    let churn = churning(&mut MADE_AT.lock().unwrap_or_else(|e| e.into_inner()), now());
    if churn {
        cool(&format!("three of its features were made within {CHURN_FRAMES} frames (the mode or the output changes again and again)"));
    }
}

/// NGX made no Ray Reconstruction feature: Ray Reconstruction pauses, so
/// no guides are made for a feature that is not there, and is tried again
/// after the pause; at the second refusal in a row it is given up for the
/// run.
pub(crate) fn creation_failed() {
    let _ = fallback("NGX could not create the Ray Reconstruction feature");
    if gives_up_unmade(UNMADE_IN_A_ROW.fetch_add(1, Relaxed) + 1) {
        if !GIVEN_UP.swap(true, Relaxed) {
            tracing::warn!(
                target: "larp_gpu::host",
                "Ray Reconstruction: NGX refused to make its feature {UNMADE_GIVE_UP_AFTER} times in a row; given up for this run, DLSS \
                 Super Resolution upscales (the card, the driver or nvngx_dlssd.dll does not run it)"
            );
        }
        release_guides();
    } else {
        cool("NGX could not create its feature");
    }
}

/// Whether `refusals` creations refused in a row end Ray Reconstruction.
pub(crate) fn gives_up_unmade(refusals: u64) -> bool {
    refusals >= UNMADE_GIVE_UP_AFTER
}

// The dispatch reset arrives after this frame's bindings. Keep them on
// a camera cut, but discard every address before a target rebuild.
pub(crate) fn reset_guides(keep_frame: Option<u64>) {
    gbuffer::reset(keep_frame);
    let _ = HIT.lock().unwrap_or_else(|e| e.into_inner()).take_if(|(_, frame)| Some(*frame) != keep_frame);
    hit::reset(keep_frame);
    water::forget(|frame| Some(frame) != keep_frame);
    let _ = VIEW.lock().unwrap_or_else(|e| e.into_inner()).take_if(|(_, frame)| Some(*frame) != keep_frame);
}

/// `LARP_RR_CUT_KEEP` (off): at a camera cut the bindings of the newest frame
/// stay ([`camera_cut`]). Read once.
fn cut_keep() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_RR_CUT_KEEP");
        tracing::info!(
            target: "larp_gpu::host",
            "Ray Reconstruction: at a camera cut the guides {} stay (LARP_RR_CUT_KEEP)",
            if on { "of the newest frame bound" } else { "of the frame counted now" }
        );
        on
    })
}

/// The title's dispatch asks its history dropped (a camera cut): what was
/// noted of older scenes goes. With `LARP_RR_CUT_KEEP=1` the newest frame's
/// bindings stay, with the hit distance and the camera of that frame or
/// later; without it only those of the frame counted now do, which drops the
/// cut's own guides where a present was counted since they were bound: that
/// frame is then Super Resolution's, a blink at the cut. From skuza-oss/vodka
/// 5f2120c (#4251 by Rohan03x; GPL-3.0).
pub(crate) fn camera_cut() {
    let now = now();
    if !cut_keep() {
        return reset_guides(Some(now));
    }
    let kept = gbuffer::camera_cut(now);
    let old = |frame: u64| kept.is_none_or(|first| frame < first);
    let _ = HIT.lock().unwrap_or_else(|e| e.into_inner()).take_if(|(_, frame)| old(*frame));
    hit::keep_from(kept);
    water::forget(old);
    let _ = VIEW.lock().unwrap_or_else(|e| e.into_inner()).take_if(|(_, frame)| old(*frame));
}

/// Everything noted of the title's targets forgotten, and the guides'
/// textures let go (the lists that still name them keep them until they
/// have run).
pub(crate) fn release_guides() {
    reset_guides(None);
    hit::release();
    masks::release();
    convert::release_targets();
    water::release();
}

/// NGX refused a Ray Reconstruction evaluation with `code`.
pub(crate) fn eval_failed(code: u32) {
    let _ = fallback(&format!("NGX EvaluateFeature refused Ray Reconstruction ({code:#x})"));
    if FAILED_IN_A_ROW.fetch_add(1, Relaxed) + 1 >= GIVE_UP_AFTER && !GIVEN_UP.swap(true, Relaxed) {
        tracing::warn!(
            target: "larp_gpu::host",
            "Ray Reconstruction: {GIVE_UP_AFTER} evaluations refused in a row; given up for this run, DLSS Super Resolution upscales"
        );
    }
}

/// What Ray Reconstruction is evaluated with, said when it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Inputs {
    pub render: [u32; 2],
    /// Made by the conversion pass (else the title's targets as they are).
    pub converted: bool,
    /// The roughness in the normals' alpha.
    pub packed: bool,
    pub hit: bool,
    pub reactive: bool,
    pub specular_mv: bool,
    pub camera: bool,
}

impl Inputs {
    pub(crate) fn line(&self) -> String {
        let there = |on: bool| if on { "yes" } else { "no" };
        format!(
            "colour, depth, motion vectors and exposure as Super Resolution's; guides at {}x{} {}: diffuse albedo, \
             specular albedo, normals{}; specular hit distance {}, reactive mask of ours {}, specular motion vectors {}, \
             camera matrices {}",
            self.render[0],
            self.render[1],
            if self.converted { "converted from the title's G-buffer by a pass of ours" } else { "the title's own targets" },
            if self.packed { " with roughness packed" } else { ", roughness apart" },
            there(self.hit),
            there(self.reactive),
            there(self.specular_mv),
            there(self.camera),
        )
    }
}

/// Says the inputs of a Ray Reconstruction evaluation where they are not
/// the last said (vodka issue #1502), sixteen times at most.
pub(crate) fn report_inputs(inputs: Inputs) {
    static LAST: Mutex<(Option<Inputs>, u32)> = Mutex::new((None, 0));
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.0 != Some(inputs) && last.1 < 16 {
        *last = (Some(inputs), last.1 + 1);
        tracing::info!(target: "larp_gpu::host", "Ray Reconstruction inputs: {} (said when they change, 16 times at most)", inputs.line());
    }
}

/// A frame's guides.
pub(crate) struct Guides {
    pub albedo: ID3D12Resource,
    pub specular: ID3D12Resource,
    pub normals: ID3D12Resource,
    pub roughness: Option<ID3D12Resource>,
    pub hit: Option<ID3D12Resource>,
    pub reactive: Option<ID3D12Resource>,
    pub specular_mv: Option<ID3D12Resource>,
    pub packed: bool,
    pub converted: bool,
    pub view: Option<View>,
    _held: Vec<crate::resource::Held>,
}

impl Guides {
    pub(crate) fn inputs(&self, render: [u32; 2]) -> Inputs {
        Inputs {
            render,
            converted: self.converted,
            packed: self.packed,
            hit: self.hit.is_some(),
            reactive: self.reactive.is_some(),
            specular_mv: self.specular_mv.is_some(),
            camera: self.view.is_some(),
        }
    }
}

/// This frame is Super Resolution's: why, said where it is not the last
/// reason said.
fn fallback(why: &str) -> Option<Guides> {
    FELL_BACK.fetch_add(1, Relaxed);
    static LAST: Mutex<String> = Mutex::new(String::new());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last != why {
        tracing::warn!(
            target: "larp_gpu::host",
            reconstructed = USED.load(Relaxed),
            by_super_resolution = FELL_BACK.load(Relaxed),
            "Ray Reconstruction: {why}; DLSS Super Resolution upscales this frame (said when the reason changes)"
        );
        why.clone_into(&mut last);
    }
    None
}

/// The host copy of the title texture at `resource`, readable on `list`
/// and kept by it, at least `least` wide and high: a plain 2D texture.
fn prepared_texture(
    list: &HostList,
    resource: usize,
    name: &str,
    held: &mut Vec<crate::resource::Held>,
    least: [u32; 2],
) -> Result<ID3D12Resource, String> {
    let Some(pinned) = crate::resource::held_texture(resource) else {
        return Err(format!("{name}: texture released"));
    };
    let this = pinned.get();
    held.push(pinned);
    let Some(tex) = crate::dlss::input_resource(list, this) else {
        return Err(format!("{name}: no host copy"));
    };
    // SAFETY: live D3D12 resource.
    let desc = unsafe { tex.GetDesc() };
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || desc.SampleDesc.Count != 1 || desc.DepthOrArraySize != 1 {
        return Err(format!("{name} is not a plain 2D texture"));
    }
    if desc.Width < u64::from(least[0]) || desc.Height < least[1] {
        return Err(format!("{name} is {}x{}, smaller than render {}x{}", desc.Width, desc.Height, least[0], least[1]));
    }
    list.keep(tex);
    Ok(tex.clone())
}

/// The guides of the frame whose upscaler dispatch stands on `list`, at
/// render size `render`: the conversion pass recorded into `list` where
/// the map asks one. None: Super Resolution upscales this frame.
pub(crate) fn gather(
    list: &HostList,
    render: [u32; 2],
    flags: u32,
    color: Option<&ID3D12Resource>,
    depth: Option<&ID3D12Resource>,
) -> Option<Guides> {
    if !ready() {
        return None;
    }
    let kept_water = water::take(render);
    // (Before any way out: a copy not taken by its own frame's dispatch would be the next one's.)
    let source = hit::source();
    let copied = (source != hit::Source::Surface).then(|| hit::take(now()));
    let map = match map() {
        None => return fallback("LARP_RR_GBUFFER=none disables G-buffer detection"),
        Some(Err(why)) => return fallback(&format!("LARP_RR_GBUFFER invalid: {why}")),
        Some(Ok(map)) => map,
    };
    if flags & FFX_HDR == 0 {
        return fallback("colour input is not HDR");
    }
    let now = now();
    let bound = if let Some(bound) = gbuffer::latest_for(render) {
        bound
    } else if let Some(other) = gbuffer::latest() {
        return fallback(&format!(
            "G-buffer size {}x{} != render {}x{}",
            other.size[0], other.size[1], render[0], render[1]
        ));
    } else {
        return fallback(&format!("G-buffer {} not yet seen", gbuffer::pass_key(&map.pass)));
    };
    let limit = fresh_frames();
    let fresh = now.saturating_sub(limit)..=now;
    if !fresh.contains(&bound.frame) {
        return fallback(&format!("G-buffer {} not bound in the last {limit} frames", gbuffer::pass_key(&map.pass)));
    }
    let color = color.filter(|_| !reactive_off()).filter(|c| {
        // SAFETY: live texture.
        color_view_format(unsafe { c.GetDesc() }.Format.0 as u32).is_some()
    });
    let mut held = Vec::new();
    let mut hit_tex = None;
    if let Some(copied) = copied {
        // (Without the conversion pass nothing cleans the title's signs: none given.)
        if !hit_off() && map.converts() {
            hit_tex = hit::given(list, copied);
        }
    } else if !hit_off() {
        let noted = *HIT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((res, frame)) = noted
            && fresh.contains(&frame)
            && let Ok(tex) = prepared_texture(list, res, "specular hit distance", &mut held, [1, 1])
            // SAFETY: live texture.
            && matches!(unsafe { tex.GetDesc() }.Format.0 as u32, 41 | 54)
        {
            hit_tex = Some(tex);
        }
    }
    let mut slot_tex = |slot: usize, name: &str| -> Result<ID3D12Resource, String> {
        let &addr = bound.slots.get(slot).ok_or_else(|| format!("{name}: slot {slot} missing"))?;
        prepared_texture(list, addr, name, &mut held, render)
    };
    let view = view(&fresh);
    if map.converts() {
        let mut cache: Vec<(usize, ID3D12Resource)> = Vec::new();
        let mut get_slot = |slot: usize, name: &str| -> Result<ID3D12Resource, String> {
            if let Some((_, t)) = cache.iter().find(|(s, _)| *s == slot) {
                return Ok(t.clone());
            }
            let t = slot_tex(slot, name)?;
            cache.push((slot, t.clone()));
            Ok(t)
        };
        let albedo_in = match get_slot(map.albedo, "albedo") {
            Ok(t) => t,
            Err(why) => return fallback(&why),
        };
        let normals_in = match get_slot(map.normals, "normals") {
            Ok(t) => t,
            Err(why) => return fallback(&why),
        };
        let rough_in = match get_slot(map.roughness_slot(), "roughness") {
            Ok(t) => t,
            Err(why) => return fallback(&why),
        };
        let specular_in = match get_slot(map.specular, "specular") {
            Ok(t) => t,
            Err(why) => return fallback(&why),
        };
        let inputs = [
            convert::Input { texture: &albedo_in, view_format: map.pass[map.albedo] },
            convert::Input { texture: &normals_in, view_format: map.pass[map.normals] },
            convert::Input { texture: &rough_in, view_format: map.pass[map.roughness_slot()] },
            convert::Input { texture: &specular_in, view_format: map.pass[map.specular] },
        ];
        for (input, name) in inputs.iter().zip(["albedo", "normals", "roughness", "specular"]) {
            // SAFETY: live texture.
            let own = unsafe { input.texture.GetDesc() }.Format.0 as u32;
            let viewed = convert::view_format(input).0 as u32;
            if !castable(own, viewed) {
                return fallback(&format!("{name}: a view of format {viewed} cannot be made of its texture of format {own}"));
            }
        }
        if let Some(why) = map.plain_normals_refused(convert::view_format(&inputs[1]).0 as u32) {
            return fallback(&format!("normals: {why}"));
        }
        let specular_mv = map
            .specular_motion
            .and_then(|slot| slot_tex(slot, "specular motion vectors").ok())
            // SAFETY: live texture.
            .filter(|t| matches!(unsafe { t.GetDesc() }.Format.0, 16 | 34));
        let kinds = convert::Kinds { hit: source, ..convert::Kinds::of(map) };
        let made = match convert::record(list, render, kinds, &inputs, hit_tex.as_ref(), color, view) {
            Ok(m) => m,
            Err(why) => return fallback(&why),
        };
        if let Some(kept) = &kept_water {
            water::write(list, kept, bound.frame, render, flags, depth, view, &made);
        }
        // The hit distance and reactive mask are made only where their input is.
        let convert::Outputs { albedo, specular, normals, hit, reactive } = made;
        return Some(Guides {
            albedo,
            specular,
            normals,
            roughness: None,
            hit,
            reactive,
            specular_mv,
            packed: true,
            converted: true,
            view,
            _held: held,
        });
    }
    let albedo = match slot_tex(map.albedo, "albedo") {
        Ok(t) => t,
        Err(why) => return fallback(&why),
    };
    let specular = match slot_tex(map.specular, "specular") {
        Ok(t) => t,
        Err(why) => return fallback(&why),
    };
    let normals = match slot_tex(map.normals, "normals") {
        Ok(t) => t,
        Err(why) => return fallback(&why),
    };
    let roughness = match map.roughness {
        Roughness::Packed => None,
        Roughness::Slot(s) | Roughness::Gloss(s) => match slot_tex(s, "roughness") {
            Ok(t) => Some(t),
            Err(why) => return fallback(&why),
        },
    };
    let specular_mv = map.specular_motion.and_then(|s| slot_tex(s, "specular motion vectors").ok());
    let hit = hit_tex.filter(|t| {
        // SAFETY: live texture.
        let desc = unsafe { t.GetDesc() };
        desc.Width >= u64::from(render[0]) && desc.Height >= render[1]
    });
    Some(Guides {
        albedo,
        specular,
        normals,
        roughness,
        hit,
        reactive: None,
        specular_mv,
        packed: map.roughness == Roughness::Packed,
        converted: false,
        view,
        _held: held,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rules_are_off_unless_asked() {
        let none = Rules::of(None, None);
        assert_eq!((none.against(false, 240), none.against(true, 1)), (None, None));
        assert_eq!(Rules::of(None, Some("much")), none);
        let rays = Rules::of(Some(true), None);
        assert!(rays.against(false, 1248).is_some() && rays.against(true, 240).is_none());
        let lines = Rules::of(None, Some(" 540 "));
        assert!(lines.against(true, 240).is_some() && lines.against(false, 540).is_none());
        assert!(Rules::WHY[rays.against(false, 1248).unwrap()].contains("LARP_RR_NEEDS_RT"));
        assert!(Rules::WHY[lines.against(true, 240).unwrap()].contains("LARP_RR_LEAST_LINES"));
    }

    #[test]
    fn fade_override_can_only_shorten_the_guide_lifetime() {
        for value in ["", "invalid", "-1", "4", "30", "600"] {
            assert_eq!(guide_age_limit(value), 4);
        }
        assert_eq!(guide_age_limit(" 2 "), 2);
        assert_eq!(guide_age_limit("0"), 1);
    }

    #[test]
    fn the_colour_is_read_through_a_typed_format_or_not_at_all() {
        assert_eq!(color_view_format(10), Some(10), "R16G16B16A16_FLOAT as it is");
        assert_eq!(color_view_format(26), Some(26), "R11G11B10_FLOAT as it is");
        assert_eq!(color_view_format(9), Some(10), "R16G16B16A16_TYPELESS read as float");
        assert_eq!(color_view_format(1), Some(2));
        assert_eq!(color_view_format(39), Some(41));
        for f in [0, 23, 27, 33, 53, 60, 90] {
            assert_eq!(color_view_format(f), None, "format {f}: no typed view of ours");
        }
        // (R32G32B32A32 is no guide's family in `castable`'s table.)
        for own in [9, 39] {
            let viewed = color_view_format(own).unwrap();
            assert!(castable(own, viewed), "{own} as {viewed}");
        }
    }

    #[test]
    fn built_in_map_matches_default_gbuffer() {
        let map = Map::parse(BUILT_IN).unwrap();
        assert_eq!(map.pass, vec![29, 28, 28, 28, 34, 28]);
        assert_eq!((map.albedo, map.specular, map.normals), (0, 2, 1));
        assert_eq!((map.normals_kind, map.specular_kind, map.roughness), (Normals::Oct24, Specular::F0Squared, Roughness::Gloss(1)));
        assert!(map.converts());
        assert_eq!(map.roughness_slot(), 1);
        assert_eq!(map.specular_motion, None);
    }

    #[test]
    fn a_map_of_plain_targets_needs_no_conversion() {
        let map = Map::parse("pass:10/10/10,albedo:1,specular:2,normals:0,roughness:0a").unwrap();
        assert!(!map.converts());
        assert_eq!(map.roughness, Roughness::Packed);
        assert_eq!(map.plain_normals_refused(10), None);
        assert!(map.plain_normals_refused(28).is_some());
        // An sRGB albedo is linearized by the pass.
        assert!(Map::parse("pass:10/29/10,albedo:1,specular:2,normals:0,roughness:0a").unwrap().converts());
    }

    #[test]
    fn map_parse_refuses_what_it_cannot_read() {
        for (spec, expected) in [
            ("albedo:0,specular:1,normals:2,roughness:2a", "no pass"),
            ("pass:28/28,specular:1,normals:0,roughness:0a", "no albedo"),
            ("pass:28/28,albedo:x,specular:1,normals:0,roughness:0a", "albedo: `x` is not a slot number"),
            ("pass:28/28,albedo:0f0,specular:1,normals:0,roughness:0a", "albedo: `f0` after the slot means nothing here"),
            ("pass:28/28,albedo:0,specular:1zz,normals:0,roughness:0a", "specular: `zz` is not f0 or f0sq"),
            ("pass:28/28,albedo:0,specular:1,normals:0oct,roughness:0a", "normals: `oct` is not oct24"),
            ("pass:28/28,albedo:0,specular:1,normals:0oct24,roughness:0a", "roughness:0a conflicts with oct24 normals"),
            ("pass:28/28,albedo:0,specular:1,normals:0,roughness:1a", "roughness:1a must match normals slot (0)"),
            ("pass:28/28,albedo:0,specular:1,normals:0,roughness:0", "roughness:0 collides with plain normals"),
            ("pass:28/zz,albedo:0,specular:1,normals:0,roughness:0a", "pass: `zz` is not a format number"),
            ("pass:28/28,albedo:0,specular:1,normals:0,roughness:0a,what:1", "unknown key `what`"),
            ("pass:28/28,albedo", "`albedo` is not key:value"),
            ("pass:1/2/3/4/5/6/7/8/9,albedo:0,specular:1,normals:2,roughness:2a", "pass: 9 targets, more than the 8 a pass binds"),
        ] {
            assert_eq!(Map::parse(spec).unwrap_err(), expected, "{spec}");
        }
    }

    #[test]
    fn invalid_mapped_slots_are_rejected_including_optional_inputs() {
        for (suffix, expected) in [
            ("roughness:1", "roughness:1: null slot"),
            ("roughness:3gloss", "roughness:3: slot past pass length 3"),
            ("roughness:0a,specmv:1", "specmv:1: null slot"),
            ("roughness:0a,specmv:3", "specmv:3: slot past pass length 3"),
        ] {
            let spec = format!("pass:10/_/28,albedo:2,specular:2,normals:0,{suffix}");
            assert_eq!(Map::parse(&spec).unwrap_err(), expected);
        }
    }

    #[test]
    fn switching_triggers_reset_only_when_changing_mode() {
        LAST_TAKEN.store(0, Relaxed);
        assert!(!has_evaluated());
        assert!(!switching(true) && !switching(false));
        took(false);
        assert!(has_evaluated());
        assert!(!switching(false));
        assert!(switching(true));
        took(true);
        assert!(has_evaluated());
        assert!(!switching(true));
        assert!(switching(false));
        LAST_TAKEN.store(0, Relaxed);
    }

    #[test]
    fn switch_words() {
        for on in ["1", " on ", "TRUE", "yes"] {
            assert_eq!(flag(on), Some(true), "{on}");
        }
        for off in ["0", "off", "False", "no"] {
            assert_eq!(flag(off), Some(false), "{off}");
        }
        for neither in ["", "2", "maybe"] {
            assert_eq!(flag(neither), None, "{neither}");
        }
    }

    #[test]
    fn off_unless_asked_and_the_settings_word_wins() {
        // (The test process sets neither LARP_DLSS_RR nor LARP_RR.)
        ASKED_OVERRIDE.store(0, Relaxed);
        assert!(!asked(), "off by default");
        ASKED_OVERRIDE.store(2, Relaxed);
        assert!(asked());
        // Asked for, but NGX was never readied in a test: not ready.
        assert!(!ready());
        ASKED_OVERRIDE.store(1, Relaxed);
        assert!(!asked());
        ASKED_OVERRIDE.store(0, Relaxed);
    }

    #[test]
    fn a_feature_needs_its_headroom_free() {
        let gb = 1u64 << 30;
        assert_eq!(headroom_of(None), gb);
        assert_eq!(headroom_of(Some("x")), gb);
        assert_eq!(headroom_of(Some(" 2048 ")), 2 * gb);
        assert_eq!(headroom_of(Some("0")), 0);
        assert_eq!(headroom_of(Some("999999")), 16 * gb, "capped at 16 GB");
        assert!(room(None, gb), "no figures: nothing known against it");
        assert!(room(Some((8 * gb, 7 * gb)), gb));
        assert!(!room(Some((8 * gb, 7 * gb + 1)), gb));
        assert!(!room(Some((8 * gb, 9 * gb)), gb), "over the budget");
        assert!(room(Some((8 * gb, 9 * gb)), 0), "LARP_RR_HEADROOM_MB=0 checks nothing");
    }

    #[test]
    fn super_resolution_stays_resident_only_with_ample_room() {
        let gb = 1u64 << 30;
        assert!(!ample(None));
        assert!(!ample(Some((8 * gb, 2 * gb))), "an 8 GB card never keeps both");
        assert!(!ample(Some((12 * gb, 11 * gb))));
        assert!(ample(Some((12 * gb, 10 * gb))));
        assert!(ample(Some((24 * gb, 9 * gb))));
    }

    #[test]
    fn three_features_in_a_short_while_are_churn() {
        let mut made = [0u64; 3];
        assert!(!churning(&mut made, 100));
        assert!(!churning(&mut made, 110));
        assert!(churning(&mut made, 120), "three within {CHURN_FRAMES} frames");
        let mut made = [0u64; 3];
        assert!(!churning(&mut made, 100));
        assert!(!churning(&mut made, 400));
        assert!(!churning(&mut made, 100 + CHURN_FRAMES), "the first is {CHURN_FRAMES} frames back");
        assert!(!churning(&mut made, 900));
        // Frame 0 still counts as a making.
        let mut made = [0u64; 3];
        churning(&mut made, 0);
        churning(&mut made, 1);
        assert!(churning(&mut made, 2));
    }

    #[test]
    fn the_watch_gives_up_after_strikes_in_a_row_only() {
        let mut strikes = 0;
        for (over, expected) in [(true, false), (true, false), (false, false), (true, false), (true, false), (true, true)] {
            let (s, give_up) = watched(strikes, over);
            assert_eq!(give_up, expected);
            strikes = s;
        }
        assert_eq!(strikes, WATCH_STRIKES);
    }

    #[test]
    fn a_feature_ngx_will_not_make_is_given_up_at_the_second_refusal() {
        assert!(!gives_up_unmade(1), "the first refusal pauses it");
        assert!(gives_up_unmade(2));
        assert!(gives_up_unmade(3));
        assert!(UNMADE_GIVE_UP_AFTER < GIVE_UP_AFTER, "a feature that cannot be made costs a creation each try");
    }

    #[test]
    fn a_pause_ends_at_its_frame() {
        assert!(!cooling(0, 1));
        assert!(cooling(700, 699));
        assert!(!cooling(700, 700));
    }

    #[test]
    fn views_are_made_only_of_formats_the_texture_can_show() {
        // The G-buffer's textures are typeless and viewed as the pass names them.
        assert!(castable(27, 28) && castable(27, 29));
        assert!(castable(28, 28), "a typed texture in its own format");
        assert!(!castable(28, 29), "a typed texture in no other");
        assert!(!castable(27, 10), "another family");
        assert!(!castable(27, 27) && !castable(27, 0), "a view is never typeless");
        assert!(castable(33, 34) && castable(9, 10) && castable(39, 41) && castable(53, 54));
        assert!(!castable(19, 20), "a depth family is no guide's");
        assert!(typeless(27) && !typeless(28));
        assert!(srgb(29) && !srgb(28));
    }

    #[test]
    fn the_inputs_line_names_what_is_there() {
        let all = Inputs { render: [2560, 1440], converted: true, packed: true, hit: true, reactive: true, specular_mv: false, camera: true };
        let line = all.line();
        assert!(line.contains("2560x1440"));
        assert!(line.contains("converted from the title's G-buffer"));
        assert!(line.contains("normals with roughness packed"));
        assert!(line.contains("specular hit distance yes"));
        assert!(line.contains("reactive mask of ours yes"));
        assert!(line.contains("specular motion vectors no"));
        assert!(line.contains("camera matrices yes"));
        let bare = Inputs { converted: false, packed: false, hit: false, reactive: false, camera: false, ..all };
        let line = bare.line();
        assert!(line.contains("the title's own targets"));
        assert!(line.contains("roughness apart"));
        assert!(line.contains("specular hit distance no") && line.contains("camera matrices no"));
    }

    #[test]
    fn view_world_to_view_maps_camera_position_to_origin() {
        // 90-deg yaw rotation around Z: view_to_world rows, world_to_view = transpose.
        let r = [
            [0.0f32, -1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let inv = [
            [0.0f32, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let pos = [12.5f32, -34.25, 7.75];
        let mut words = vec![0u32; 51];
        for row in 0..4 {
            for col in 0..4 {
                words[row * 4 + col] = r[row][col].to_bits();
                words[32 + row * 4 + col] = inv[row][col].to_bits();
            }
        }
        words[16] = 1.0f32.to_bits();
        words[21] = 1.0f32.to_bits();
        words[48] = pos[0].to_bits();
        words[49] = pos[1].to_bits();
        words[50] = pos[2].to_bits();

        let view = View::of_constants(&words).expect("valid camera constants");
        let p = [pos[0], pos[1], pos[2], 1.0f32];
        let mut transformed = [0.0f32; 4];
        for j in 0..4 {
            transformed[j] = (0..4).map(|i| p[i] * view.world_to_view[i][j]).sum();
        }
        for (actual, expected) in transformed.iter().zip([0.0f32, 0.0, 0.0, 1.0]) {
            assert!((actual - expected).abs() < 1e-5, "got {transformed:?}");
        }
        assert_eq!(view.scale, [1.0, 1.0]);
    }

    #[test]
    fn constants_that_are_no_camera_are_refused() {
        assert!(View::of_constants(&[0u32; 50]).is_none(), "too few words");
        assert!(View::of_constants(&[0u32; 120]).is_none(), "zeros are no rotation");
        // An identity camera at the origin is one; a scaled rotation is not.
        let mut words = vec![0u32; 51];
        for i in 0..4 {
            words[i * 5] = 1.0f32.to_bits();
            words[32 + i * 5] = 1.0f32.to_bits();
        }
        let view = View::of_constants(&words).expect("identity");
        assert_eq!(view.scale, [0.0, 0.0], "no projection scale read: the pass keeps its fixed N.V");
        words[0] = 2.0f32.to_bits();
        assert!(View::of_constants(&words).is_none());
        words[0] = 1.0f32.to_bits();
        words[48] = f32::NAN.to_bits();
        assert!(View::of_constants(&words).is_none(), "a position that is no number");
    }
}
