// Portado de skuza-oss/vodka 0585b4086b (crates/larp-gpu/src/xess.rs; GPL-3.0), lido pelo
// `gh api` em 14/12/2026 com a autorização do usuário para usar código dos ports. FAVELA: a
// busca das DLLs na pasta do lançador (LARP_DLSS_PATH / LARP_FSR_PATH), o preset pela escala
// livre do `upscaler_mode` conferido contra `xessGetOptimalInputResolution`, a desistência
// (fallback) que devolve o upscaler anterior, os sanitizadores de jitter/exposição já usados
// por DLSS e FSR, e a linha de prova no alvo larp_gpu::host. Estruturas conferidas contra os
// headers MIT da Intel (intel/xess de0fb9c1, inc/xess/xess.h, inc/xess/xess_d3d12.h).
//! Intel XeSS Super Resolution in place of the title's FidelityFX upscaler:
//! the third answer of [`crate::dlss`] (`upscaler = xess`, `LARP_UPSCALER=xess`),
//! whose entry points pass a context made for XeSS here. XeSS takes what
//! DLSS takes (colour, depth, motion vectors at the render size, the jitter
//! in pixels, a reset), so a dispatch is the title's FidelityFX description
//! read as the DLSS path reads it and recorded by Intel's runtime into the
//! title's host list where the dispatch stands.
//!
//! The runtime is Intel's `libxess.dll` (XeSS SDK 3.x), loaded by path and
//! called by function pointer, never linked and never modified (Intel's
//! licence forbids changing it or its operation): from the folder
//! `LARP_XESS_PATH` names, else the folders the launcher puts NVIDIA's and
//! AMD's libraries in (`LARP_DLSS_PATH`, `LARP_FSR_PATH`), else `xess\`
//! beside the program and the program's own folder ([`library_path`]). It
//! runs on any D3D12 card with shader model 6.4: the XMX path on Intel Arc,
//! DP4a elsewhere (an RTX takes it too, dearer than DLSS).
//!
//! What the SDK's guide (`xess_sr_developer_guide_english.md`) asks, and how
//! the title's description gives it:
//! - inputs in `NON_PIXEL_SHADER_RESOURCE`, the output in
//!   `UNORDERED_ACCESS`: the states the DLSS path puts them in
//!   ([`crate::dlss::input_resource`], [`crate::dlss::output_resource`]).
//! - the jitter in pixels, in `[-0.5, 0.5]`, as applied to the projection:
//!   FidelityFX's convention, passed as the title states it
//!   (`LARP_XESS_JITTER=negate` flips it, to look for a sign slip).
//! - motion vectors in pixels at the render size, scaled by
//!   `xessSetVelocityScale`: the description's motion vector scale.
//! - pre-exposed colour: the inverse of the pre-exposure as the exposure
//!   multiplier.
//! - the input size within the quality preset's range: the preset is picked
//!   from the title's largest render size against its output size
//!   ([`preset_for_scale`]) and checked against the runtime's own range
//!   ([`checked_preset`]); each dispatch passes its render size.
//!
//! `xessD3D12Execute` sets descriptor heaps, a root signature and a pipeline
//! of its own on the title's list: the list's state is given back to the
//! title as after NGX (`crate::draw::State::after_foreign`).
//!
//! Where the runtime is not there, refuses the card or fails to initialise,
//! XeSS gives up for the run ([`give_up`], said in the log) and the upscaler
//! asked before it answers again at the title's next frame reset
//! (`crate::dlss::asked_upscaler`).

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::Interface;

use crate::object::This;

/// `xess_context_handle_t`.
type Handle = *mut c_void;

/// `xess_version_t`.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Version {
    major: u16,
    minor: u16,
    patch: u16,
    reserved: u16,
}

/// `xess_2d_t`.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
struct Size2 {
    x: u32,
    y: u32,
}

/// `xess_d3d12_init_params_t` (packed to 8, as `repr(C)` lays it out).
#[repr(C)]
struct InitParams {
    output: [u32; 2],
    quality: i32,
    flags: u32,
    creation_node_mask: u32,
    visible_node_mask: u32,
    temp_buffer_heap: *mut c_void,
    buffer_heap_offset: u64,
    temp_texture_heap: *mut c_void,
    texture_heap_offset: u64,
    pipeline_library: *mut c_void,
}

/// `xess_d3d12_execute_params_t`.
#[repr(C)]
struct ExecuteParams {
    color: *mut c_void,
    velocity: *mut c_void,
    depth: *mut c_void,
    exposure_scale: *mut c_void,
    responsive_mask: *mut c_void,
    output: *mut c_void,
    jitter: [f32; 2],
    exposure: f32,
    reset_history: u32,
    input: [u32; 2],
    color_base: [u32; 2],
    velocity_base: [u32; 2],
    depth_base: [u32; 2],
    responsive_mask_base: [u32; 2],
    reserved0: [u32; 2],
    output_base: [u32; 2],
    descriptor_heap: *mut c_void,
    descriptor_heap_offset: u32,
}

const _: () = {
    assert!(std::mem::size_of::<Version>() == 8);
    assert!(std::mem::size_of::<InitParams>() == 64);
    assert!(std::mem::offset_of!(InitParams, quality) == 8);
    assert!(std::mem::offset_of!(InitParams, temp_buffer_heap) == 24);
    assert!(std::mem::offset_of!(InitParams, pipeline_library) == 56);
    assert!(std::mem::offset_of!(ExecuteParams, jitter) == 48);
    assert!(std::mem::offset_of!(ExecuteParams, reset_history) == 60);
    assert!(std::mem::offset_of!(ExecuteParams, input) == 64);
    assert!(std::mem::offset_of!(ExecuteParams, output_base) == 112);
    assert!(std::mem::offset_of!(ExecuteParams, descriptor_heap) == 120);
    assert!(std::mem::size_of::<ExecuteParams>() == 136);
};

/// `xess_result_t`: success; the warnings (above 0) are not failures.
const SUCCESS: i32 = 0;

/// `xess_init_flags_t`.
const HIGH_RES_MV: u32 = 1 << 0;
const INVERTED_DEPTH: u32 = 1 << 1;
const EXPOSURE_SCALE_TEXTURE: u32 = 1 << 2;
/// `XESS_INIT_FLAG_RESPONSIVE_PIXEL_MASK`.
const RESPONSIVE_PIXEL_MASK: u32 = 1 << 3;
const LDR_INPUT_COLOR: u32 = 1 << 6;
const JITTERED_MV: u32 = 1 << 7;
const ENABLE_AUTOEXPOSURE: u32 = 1 << 8;

/// `FFX_UPSCALE_ENABLE_*` create flags of the title's description.
const FFX_HDR: u32 = 1 << 0;
const FFX_DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const FFX_MV_JITTERED: u32 = 1 << 2;
const FFX_DEPTH_INVERTED: u32 = 1 << 3;
const FFX_AUTO_EXPOSURE: u32 = 1 << 5;

/// `xess_quality_settings_t`.
pub(crate) const ULTRA_PERFORMANCE: i32 = 100;
pub(crate) const PERFORMANCE: i32 = 101;
pub(crate) const BALANCED: i32 = 102;
pub(crate) const QUALITY: i32 = 103;
pub(crate) const ULTRA_QUALITY: i32 = 104;
pub(crate) const ULTRA_QUALITY_PLUS: i32 = 105;
pub(crate) const NATIVE_AA: i32 = 106;

type GetVersion = unsafe extern "C" fn(*mut Version) -> i32;
type CreateContext = unsafe extern "C" fn(device: *mut c_void, context: *mut Handle) -> i32;
type BuildPipelines = unsafe extern "C" fn(Handle, library: *mut c_void, blocking: bool, flags: u32) -> i32;
type Init = unsafe extern "C" fn(Handle, *const InitParams) -> i32;
type Execute = unsafe extern "C" fn(Handle, list: *mut c_void, *const ExecuteParams) -> i32;
type DestroyContext = unsafe extern "C" fn(Handle) -> i32;
type SetPair = unsafe extern "C" fn(Handle, f32, f32) -> i32;
type SetOne = unsafe extern "C" fn(Handle, f32) -> i32;
type LogCallback = unsafe extern "C" fn(message: *const std::ffi::c_char, level: i32);
type SetLogging = unsafe extern "C" fn(Handle, level: i32, Option<LogCallback>) -> i32;
type OptimalInput = unsafe extern "C" fn(Handle, *const Size2, i32, *mut Size2, *mut Size2, *mut Size2) -> i32;

/// The runtime's exports.
struct Api {
    create: CreateContext,
    build: BuildPipelines,
    init: Init,
    execute: Execute,
    destroy: DestroyContext,
    velocity_scale: SetPair,
    exposure_multiplier: SetOne,
    logging: SetLogging,
    /// `xessGetOptimalInputResolution` (XeSS 1.3 and later; checked, not
    /// needed).
    optimal_input: Option<OptimalInput>,
}

static API: OnceLock<Api> = OnceLock::new();

/// The runtime's version, as `xessGetVersion` names it.
static VERSION: OnceLock<String> = OnceLock::new();

/// Why XeSS gave up for the run, once it did ([`give_up`]).
static GAVE_UP: OnceLock<String> = OnceLock::new();

/// The preset the last context was made with, for the menu.
static PRESET: Mutex<Option<&'static str>> = Mutex::new(None);

/// The version of the runtime [`prepare`] loaded, where it is ready.
pub fn version() -> Option<String> {
    if ready() { VERSION.get().cloned() } else { None }
}

/// The preset the last context was made with (for the menu's status).
pub fn preset_now() -> Option<&'static str> {
    *PRESET.lock().unwrap_or_else(|e| e.into_inner())
}

/// Since the start: contexts made, refused, released; since the last
/// report: executions, failed ones, ones with nothing recorded.
static CREATED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static DESTROYED: AtomicU64 = AtomicU64::new(0);
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);

/// The library's file name.
pub const LIBRARY: &str = "libxess.dll";

/// The folders looked in for Intel's libraries, in order: `LARP_XESS_PATH`;
/// the folders the launcher puts NVIDIA's and AMD's libraries in
/// (`LARP_DLSS_PATH`, `LARP_FSR_PATH`); `xess\` beside the program; the
/// program's own folder. (Shared with [`crate::xefg`].)
pub(crate) fn folders() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let program = std::env::current_exe().ok().and_then(|p| p.parent().map(std::path::Path::to_path_buf));
    folders_of(var("LARP_XESS_PATH"), var("LARP_DLSS_PATH"), var("LARP_FSR_PATH"), program)
}

/// [`folders`] of the variables' values and the program's folder.
fn folders_of(xess: Option<PathBuf>, dlss: Option<PathBuf>, fsr: Option<PathBuf>, program: Option<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for folder in [xess, dlss, fsr, program.as_ref().map(|p| p.join("xess")), program].into_iter().flatten() {
        if !out.contains(&folder) {
            out.push(folder);
        }
    }
    out
}

/// The first of [`folders`] that holds `file`, as the file's path; else why
/// none does.
pub(crate) fn find(file: &str) -> Result<PathBuf, String> {
    find_in(&folders(), file, |p| p.is_file())
}

fn find_in(folders: &[PathBuf], file: &str, exists: impl Fn(&std::path::Path) -> bool) -> Result<PathBuf, String> {
    folders.iter().map(|f| f.join(file)).find(|p| exists(p)).ok_or_else(|| {
        let looked: Vec<String> = folders.iter().map(|f| f.display().to_string()).collect();
        format!(
            "no {file} in LARP_XESS_PATH, the launcher's DLSS/FSR folders, xess\\ beside the program or the program's folder \
             (looked in: {})",
            if looked.is_empty() { "none".to_owned() } else { looked.join("; ") }
        )
    })
}

/// The library to load ([`find`] of [`LIBRARY`]).
fn library_path() -> Result<String, String> {
    find(LIBRARY).map(|p| p.display().to_string())
}

/// Whether Intel's library is in one of [`folders`] (nothing is loaded):
/// `apps/larp` asks this at the start, so a run with XeSS alone still
/// answers the title's upscaler.
pub fn available() -> Result<String, String> {
    library_path()
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn export(module: usize, name: &std::ffi::CStr) -> Result<usize, String> {
    export_opt(module, name).ok_or_else(|| format!("{LIBRARY} has no {}", name.to_string_lossy()))
}

fn export_opt(module: usize, name: &std::ffi::CStr) -> Option<usize> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    // SAFETY: a loaded module and a terminated name.
    unsafe { GetProcAddress(module as _, name.as_ptr().cast()) }.map(|f| f as usize)
}

/// Loads the runtime once the host device is made and makes a context on
/// it to see that the card takes XeSS. Ok: the line to print; Err: why
/// XeSS is not used. Calling again returns the first answer. Loaded only
/// when XeSS is first asked for ([`ready`]): a run that never picks it never
/// touches Intel's runtime.
pub fn prepare() -> Result<String, String> {
    answer().cloned().unwrap_or_else(|| Err("no host D3D12 device yet".to_owned()))
}

/// [`prepare`]'s first answer, made at the first call once the host device is
/// made; `None` before it is (not answered for good, as the next ask may
/// come once it is). Read without a copy: the upscaler asks at every frame.
fn answer() -> Option<&'static Result<String, String>> {
    static ANSWER: OnceLock<Result<String, String>> = OnceLock::new();
    if let Some(answer) = ANSWER.get() {
        return Some(answer);
    }
    crate::host::host()?;
    Some(ANSWER.get_or_init(|| {
        let answer = load();
        match &answer {
            Ok(line) => tracing::info!(target: "larp_gpu::host", "XeSS SR: {line}"),
            Err(why) => tracing::warn!(
                target: "larp_gpu::host",
                "XeSS SR: not used in this run ({why}); the upscaler asked before it answers"
            ),
        }
        answer
    }))
}

/// XeSS can answer: [`prepare`] found the runtime and the card takes it, and
/// it has not given up for the run.
pub fn ready() -> bool {
    GAVE_UP.get().is_none() && answer().is_some_and(Result::is_ok)
}

/// The runtime is loaded (a [`prepare`] went well); never loads it.
pub fn loaded() -> bool {
    API.get().is_some()
}

/// Why XeSS cannot answer in this run: given up, or not prepared.
pub fn why_not() -> Option<String> {
    if let Some(why) = GAVE_UP.get() {
        return Some(why.clone());
    }
    prepare().err()
}

/// XeSS gives up for the rest of the run: said once, under the host's
/// target; [`crate::dlss`] then answers with the upscaler asked before it,
/// from the title's next frame reset.
pub(crate) fn give_up(why: &str) {
    if GAVE_UP.set(why.to_owned()).is_ok() {
        tracing::warn!(
            target: "larp_gpu::host",
            why,
            "XeSS SR: given up for the rest of the run; the upscaler asked before it answers from the next frame reset"
        );
    }
}

fn load() -> Result<String, String> {
    use windows_sys::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    let path = library_path()?;
    let w = wide(&path);
    // SAFETY: a terminated path. The altered search finds what the library
    // loads from its own folder.
    let module = unsafe { LoadLibraryExW(w.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if module.is_null() {
        return Err(format!("{LIBRARY} at {path} did not load (VC++ 14.40 or newer needed)"));
    }
    let module = module as usize;
    let get_version = export(module, c"xessGetVersion")?;
    // SAFETY: the library's exports, of these signatures (`xess.h`,
    // `xess_d3d12.h`).
    let api = unsafe {
        Api {
            create: std::mem::transmute::<usize, CreateContext>(export(module, c"xessD3D12CreateContext")?),
            build: std::mem::transmute::<usize, BuildPipelines>(export(module, c"xessD3D12BuildPipelines")?),
            init: std::mem::transmute::<usize, Init>(export(module, c"xessD3D12Init")?),
            execute: std::mem::transmute::<usize, Execute>(export(module, c"xessD3D12Execute")?),
            destroy: std::mem::transmute::<usize, DestroyContext>(export(module, c"xessDestroyContext")?),
            velocity_scale: std::mem::transmute::<usize, SetPair>(export(module, c"xessSetVelocityScale")?),
            exposure_multiplier: std::mem::transmute::<usize, SetOne>(export(module, c"xessSetExposureMultiplier")?),
            logging: std::mem::transmute::<usize, SetLogging>(export(module, c"xessSetLoggingCallback")?),
            optimal_input: export_opt(module, c"xessGetOptimalInputResolution")
                .map(|f| std::mem::transmute::<usize, OptimalInput>(f)),
        }
    };
    let mut version = Version::default();
    // SAFETY: the export, of this signature; it writes the version.
    let result = unsafe { std::mem::transmute::<usize, GetVersion>(get_version)(&mut version) };
    let version = if result == SUCCESS { format!("{}.{}.{}", version.major, version.minor, version.patch) } else { "?".to_owned() };
    // A context made and dropped: the runtime says here whether the card
    // takes XeSS (an unsupported device or driver is refused at once).
    let mut probe: Handle = std::ptr::null_mut();
    // SAFETY: the host device and an out pointer.
    let result = unsafe { (api.create)(host.device.as_raw(), &mut probe) };
    if result < SUCCESS || probe.is_null() {
        return Err(format!("XeSS {version} at {path} takes no context on this card ({})", result_name(result)));
    }
    // SAFETY: the context just made, used by nothing.
    unsafe { (api.destroy)(probe) };
    let vendor = host.vendor().map_or("?".to_owned(), |v| format!("{v:#06x}"));
    let _ = API.set(api);
    let _ = VERSION.set(version.clone());
    Ok(format!(
        "XeSS {version} at {path} (card vendor {vendor}; {} path)",
        if host.vendor() == Some(INTEL) { "XMX or Intel's own" } else { "DP4a" }
    ))
}

/// Intel's PCI vendor id.
pub const INTEL: u32 = 0x8086;

fn result_name(result: i32) -> String {
    let name = match result {
        1 => "warning: nonexisting folder",
        2 => "warning: old driver",
        0 => "success",
        -1 => "unsupported device",
        -2 => "unsupported driver",
        -3 => "uninitialized",
        -4 => "invalid argument",
        -5 => "device out of memory",
        -6 => "device error",
        -7 => "not implemented",
        -8 => "invalid context",
        -9 => "operation in progress",
        -10 => "unsupported",
        -11 => "cannot load library",
        -12 => "wrong call order",
        _ => "unknown",
    };
    format!("{result}, {name}")
}

/// The runtime's messages, warnings and errors, into the log (the first
/// 50).
unsafe extern "C" fn log(message: *const std::ffi::c_char, level: i32) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if message.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    // SAFETY: a terminated string the runtime passes for the call.
    let text = unsafe { std::ffi::CStr::from_ptr(message) }.to_string_lossy();
    if level >= 3 {
        tracing::error!("XeSS: {text}");
    } else {
        tracing::warn!("XeSS: {text}");
    }
}

/// The preset's name, for the log and the menu.
pub(crate) fn preset_name(quality: i32) -> &'static str {
    match quality {
        NATIVE_AA => "native anti-aliasing",
        ULTRA_QUALITY_PLUS => "ultra quality plus",
        ULTRA_QUALITY => "ultra quality",
        QUALITY => "quality",
        BALANCED => "balanced",
        PERFORMANCE => "performance",
        _ => "ultra performance",
    }
}

/// Each preset's part of the output size, by XeSS 1.3's scale factors
/// (`xess_sr_developer_guide`, "Quality presets": 1.0, 1.3, 1.5, 1.7, 2.0,
/// 2.3, 3.0).
const NOMINAL: [(i32, f32); 7] = [
    (NATIVE_AA, 1.0),
    (ULTRA_QUALITY_PLUS, 1.0 / 1.3),
    (ULTRA_QUALITY, 1.0 / 1.5),
    (QUALITY, 1.0 / 1.7),
    (BALANCED, 1.0 / 2.0),
    (PERFORMANCE, 1.0 / 2.3),
    (ULTRA_PERFORMANCE, 1.0 / 3.0),
];

/// The preset for a render size of `scale` of the output's (the layer's
/// `upscaler_mode` is a free scale): the one whose part of the output size
/// is nearest, ties to the higher quality. Ultra quality plus only above a
/// scale of 0.8: the runtime's dynamic range does not list it lower (14/12
/// study, section 2.1). So native 1.0 is AA, 0.85 ultra quality plus, 0.77,
/// 0.72 and 0.667 ultra quality, 0.58 quality, 0.5 balanced, 0.333 ultra
/// performance.
pub(crate) fn preset_for_scale(scale: f32) -> i32 {
    let scale = if scale.is_finite() { scale.clamp(0.2, 1.0) } else { 0.5 };
    NOMINAL
        .iter()
        .filter(|(q, _)| *q != ULTRA_QUALITY_PLUS || scale > 0.8)
        .min_by(|a, b| (a.1 - scale).abs().total_cmp(&(b.1 - scale).abs()))
        .map_or(BALANCED, |p| p.0)
}

/// `preset`, or where the runtime's range for it (`xessGetOptimalInputResolution`'s
/// least and most input sizes for `output`) does not hold `render`, the
/// preset whose range holds it with the nearest optimal size; `range`
/// answers a preset's (optimal, least, most), `None` where it cannot.
fn checked_preset(preset: i32, render: [u32; 2], range: impl Fn(i32) -> Option<([u32; 2], [u32; 2], [u32; 2])>) -> i32 {
    let holds = |q: i32| {
        range(q).map(|(optimal, least, most)| {
            let inside = (0..2).all(|i| least[i] <= render[i] && render[i] <= most[i]);
            (inside, u64::from(optimal[0].abs_diff(render[0])) + u64::from(optimal[1].abs_diff(render[1])))
        })
    };
    match holds(preset) {
        None | Some((true, _)) => preset,
        Some((false, _)) => NOMINAL
            .iter()
            .filter_map(|(q, _)| holds(*q).filter(|h| h.0).map(|h| (*q, h.1)))
            .min_by_key(|(_, distance)| *distance)
            .map_or(preset, |(q, _)| q),
    }
}

/// A context of the runtime's, destroyed when the last list that recorded
/// with it has run (each holds a share).
struct Runtime {
    handle: Handle,
    /// What the context runs with, once initialised.
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The init flags, once initialised.
    initialised: Option<u32>,
    velocity_scale: [f32; 2],
    exposure_multiplier: f32,
    /// A dispatch since the context was initialised: the first resets the
    /// history.
    evaluated: bool,
}

// SAFETY: the runtime's context is used under `state`'s lock alone.
unsafe impl Send for Runtime {}
// SAFETY: as above.
unsafe impl Sync for Runtime {}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(api) = API.get() {
            // SAFETY: a context the runtime made; no list that recorded
            // with it is still to run (each held a share).
            unsafe { (api.destroy)(self.handle) };
            DESTROYED.fetch_add(1, Relaxed);
        }
    }
}

/// The XeSS side of a context the title made.
pub(crate) struct Context {
    runtime: Arc<Runtime>,
    /// The title's create flags, largest render size and output size.
    flags: u32,
    max_render: [u32; 2],
    output: [u32; 2],
    quality: i32,
}

/// The init flags for the title's create flags, with or without the
/// title's exposure texture.
pub(crate) fn init_flags(ffx_flags: u32, exposure_texture: bool) -> u32 {
    let mut flags = 0;
    if ffx_flags & FFX_HDR == 0 {
        flags |= LDR_INPUT_COLOR;
    }
    if ffx_flags & FFX_DISPLAY_RESOLUTION_MV != 0 {
        flags |= HIGH_RES_MV;
    }
    if ffx_flags & FFX_MV_JITTERED != 0 {
        flags |= JITTERED_MV;
    }
    if ffx_flags & FFX_DEPTH_INVERTED != 0 {
        flags |= INVERTED_DEPTH;
    }
    if exposure_texture && ffx_flags & FFX_AUTO_EXPOSURE == 0 {
        flags |= EXPOSURE_SCALE_TEXTURE;
    } else {
        flags |= ENABLE_AUTOEXPOSURE;
    }
    flags
}

/// `ffxCreateContext` for XeSS: a runtime context for the title's flags and
/// sizes (`ffxCreateContextDescUpscale`: flags at 0x10, the largest render
/// size at 0x14, the output size at 0x1C), its pipelines built now. Err:
/// why the runtime refused it (XeSS then gives up, [`give_up`], and the
/// caller makes the context for the upscaler asked before).
pub(crate) fn create(desc: *const u8) -> Result<Context, String> {
    let _zone = larp_tracy::zone!("upscaler: XeSS context");
    let read = |offset: usize| -> u32 {
        // SAFETY: a field of the title's description.
        unsafe { desc.add(offset).cast::<u32>().read_unaligned() }
    };
    let flags = read(0x10);
    let max_render = [read(0x14), read(0x18)];
    let output = [read(0x1C), read(0x20)];
    let scale = (max_render[0] as f32 / output[0].max(1) as f32).max(max_render[1] as f32 / output[1].max(1) as f32);
    let (Some(api), Some(host)) = (API.get(), crate::host::host()) else {
        REFUSED.fetch_add(1, Relaxed);
        return Err("no XeSS runtime or host device".to_owned());
    };
    let mut handle: Handle = std::ptr::null_mut();
    // SAFETY: the host device and an out pointer.
    let result = unsafe { (api.create)(host.device.as_raw(), &mut handle) };
    if result < SUCCESS || handle.is_null() {
        REFUSED.fetch_add(1, Relaxed);
        return Err(format!("the runtime refused a context ({})", result_name(result)));
    }
    // SAFETY: the context just made; a callback that lives for the program.
    unsafe { (api.logging)(handle, 2, Some(log)) };
    let runtime = Arc::new(Runtime { handle, state: Mutex::new(State::default()) });
    CREATED.fetch_add(1, Relaxed);
    let picked = preset_for_scale(scale);
    let quality = match api.optimal_input {
        Some(optimal) => checked_preset(picked, max_render, |q| {
            let out = Size2 { x: output[0], y: output[1] };
            let (mut best, mut least, mut most) = (Size2::default(), Size2::default(), Size2::default());
            // SAFETY: a made context and room for the three answers.
            let r = unsafe { optimal(handle, &out, q, &mut best, &mut least, &mut most) };
            (r >= SUCCESS).then_some(([best.x, best.y], [least.x, least.y], [most.x, most.y]))
        }),
        None => picked,
    };
    // The pipelines for the flags the first dispatch most likely asks (no
    // exposure texture where the title asks for auto exposure), built before
    // the title's first frame needs them (blocking: the title makes its
    // context at its start or at a frame reset, behind the splash or a
    // black frame).
    let predicted = init_flags(flags, flags & FFX_AUTO_EXPOSURE == 0) | if reactive_wanted() { RESPONSIVE_PIXEL_MASK } else { 0 };
    let started = std::time::Instant::now();
    // SAFETY: a context the runtime made, no pipeline library.
    let built = unsafe { (api.build)(handle, std::ptr::null_mut(), true, predicted) };
    *PRESET.lock().unwrap_or_else(|e| e.into_inner()) = Some(preset_name(quality));
    tracing::info!(
        target: "larp_gpu::host",
        flags = format_args!("{flags:#x}"),
        max_render = format_args!("{}x{}", max_render[0], max_render[1]),
        output = format_args!("{}x{}", output[0], output[1]),
        scale,
        preset = preset_name(quality),
        preset_by_scale = preset_name(picked),
        pipelines = %result_name(built),
        build_ms = started.elapsed().as_millis() as u64,
        jitter_negated = negate_jitter(),
        "XeSS SR: the title's upscaler context made"
    );
    Ok(Context { runtime, flags, max_render, output, quality })
}

fn once_failed(what: &str, result: i32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result = %result_name(result),
            "XeSS: a call failed; the title's upscaled picture is not written (said once; counted)"
        );
    }
}

/// What a dispatch hands XeSS, read from the title's description by
/// [`crate::dlss::dispatch`].
pub(crate) struct Dispatch {
    pub color: This,
    pub depth: This,
    pub vectors: This,
    pub exposure: This,
    /// The host copy of the title's reactive mask, readable by shaders; null: none
    /// ([`reactive_wanted`]).
    pub reactive: *mut c_void,
    pub output: This,
    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub pre_exposure: f32,
    pub reset: bool,
}

/// `LARP_XESS_REACTIVE=1`: the title's reactive mask is given to XeSS as its responsive pixel mask
/// (it is given to DLSS and FSR already). Off unless asked: it changes the picture. Adapted from
/// VIctory Bogdy 2.7.0 (`crates/bogdy-gpu/src/xess.rs`), GPL-3.0-only. FAVELA (22/12).
pub(crate) fn reactive_wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::asked("LARP_XESS_REACTIVE") == Some(true);
        if on {
            tracing::info!(target: "larp_gpu::host", "XeSS: the title's reactive mask is given to it (LARP_XESS_REACTIVE)");
        }
        on
    })
}

/// `LARP_XESS_JITTER=negate`: the jitter is flipped before it reaches XeSS.
fn negate_jitter() -> bool {
    static NEGATE: OnceLock<bool> = OnceLock::new();
    *NEGATE.get_or_init(|| jitter_negated(std::env::var("LARP_XESS_JITTER").ok().as_deref()))
}

/// Whether the variable's value flips the jitter: `negate` (any case).
fn jitter_negated(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("negate"))
}

/// The jitter XeSS is given for the title's, flipped where `negate`. A
/// value that is not finite is 0 (`crate::dlss::sanitize_jitter`).
pub(crate) fn passed_jitter(jitter: [f32; 2], negate: bool) -> [f32; 2] {
    let j = crate::dlss::sanitize_jitter(jitter);
    if negate { [-j[0], -j[1]] } else { j }
}

/// The velocity scale XeSS is given for the title's: a zero or a value that
/// is not finite is 1 (`crate::dlss::sanitize_mv_scale`).
fn velocity_scale(scale: [f32; 2]) -> [f32; 2] {
    crate::dlss::sanitize_mv_scale(scale)
}

/// The exposure multiplier for the title's pre-exposure: its inverse, 1
/// where it is not above 0 or not finite.
fn exposure_multiplier(pre_exposure: f32) -> f32 {
    let (pre, _) = crate::dlss::sanitize_scalars(pre_exposure, 0.0);
    1.0 / pre
}

/// Records XeSS into the title's host list where its dispatch stands. Ok:
/// recorded (the list then holds the context's share); the caller does the
/// rest a recorded upscale is followed by.
pub(crate) fn dispatch(
    ctx: &Context,
    list: &crate::host::HostList,
    state: &mut crate::draw::State,
    d: &Dispatch,
) -> Result<(), ()> {
    let _zone = larp_tracy::zone!("upscaler: XeSS execute");
    // Given up (an initialisation failed): nothing more is asked of the
    // runtime until the frame reset takes the upscaler asked before it, so a
    // failed `xessD3D12Init` is not tried again at every dispatch.
    let (Some(api), None) = (API.get(), GAVE_UP.get()) else {
        SKIPPED.fetch_add(1, Relaxed);
        return Err(());
    };
    let runtime = &ctx.runtime;
    if d.upscale != ctx.output || d.render[0] > ctx.max_render[0] || d.render[1] > ctx.max_render[1] {
        SKIPPED.fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                render = format_args!("{}x{}", d.render[0], d.render[1]),
                upscale = format_args!("{}x{}", d.upscale[0], d.upscale[1]),
                made_for = format_args!("{}x{} to {}x{}", ctx.max_render[0], ctx.max_render[1], ctx.output[0], ctx.output[1]),
                "XeSS: a dispatch asks sizes the context was not made for; nothing recorded (said once; counted)"
            );
        }
        return Err(());
    }
    let found = (
        crate::dlss::input_resource(list, d.color),
        crate::dlss::input_resource(list, d.depth),
        crate::dlss::input_resource(list, d.vectors),
        crate::dlss::output_resource(list, d.output),
    );
    let (Some(color), Some(depth), Some(vectors), Some(output)) = found else {
        SKIPPED.fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                colour = found.0.is_some(),
                depth = found.1.is_some(),
                motion_vectors = found.2.is_some(),
                output = found.3.is_some(),
                "XeSS: a dispatch recorded nothing; a resource the title named has no host copy (false), and the output \
                 keeps what it had (said once; counted)"
            );
        }
        return Err(());
    };
    let exposure = crate::dlss::input_resource(list, d.exposure);
    let mut s = runtime.state.lock().unwrap_or_else(|e| e.into_inner());
    let flags = match s.initialised {
        Some(flags) => flags,
        None => {
            let flags = init_flags(ctx.flags, exposure.is_some()) | if d.reactive.is_null() { 0 } else { RESPONSIVE_PIXEL_MASK };
            let params = InitParams {
                output: ctx.output,
                quality: ctx.quality,
                flags,
                creation_node_mask: 1,
                visible_node_mask: 1,
                temp_buffer_heap: std::ptr::null_mut(),
                buffer_heap_offset: 0,
                temp_texture_heap: std::ptr::null_mut(),
                texture_heap_offset: 0,
                pipeline_library: std::ptr::null_mut(),
            };
            let memory = |when| {
                if let Some(host) = crate::host::host() {
                    host.log_video_memory(when);
                }
            };
            memory("right before the XeSS context is initialised");
            // SAFETY: a context the runtime made and parameters alive for
            // the call.
            let result = unsafe { (api.init)(runtime.handle, &params) };
            memory("right after the XeSS context is initialised");
            if result < SUCCESS {
                once_failed("initialising", result);
                drop(s);
                give_up(&format!("xessD3D12Init failed ({})", result_name(result)));
                return Err(());
            }
            tracing::info!(
                target: "larp_gpu::host",
                init_flags = format_args!("{flags:#x}"),
                preset = preset_name(ctx.quality),
                exposure_texture = flags & EXPOSURE_SCALE_TEXTURE != 0,
                auto_exposure = flags & ENABLE_AUTOEXPOSURE != 0,
                result = %result_name(result),
                "XeSS SR: context initialised"
            );
            s.initialised = Some(flags);
            flags
        }
    };
    let scale = velocity_scale(d.vectors_scale);
    if s.velocity_scale != scale {
        // SAFETY: an initialised context.
        unsafe { (api.velocity_scale)(runtime.handle, scale[0], scale[1]) };
        s.velocity_scale = scale;
    }
    let multiplier = exposure_multiplier(d.pre_exposure);
    if s.exposure_multiplier != multiplier {
        // SAFETY: an initialised context.
        unsafe { (api.exposure_multiplier)(runtime.handle, multiplier) };
        s.exposure_multiplier = multiplier;
    }
    let exposure_texture = if flags & EXPOSURE_SCALE_TEXTURE != 0 {
        match exposure {
            Some(e) => e.as_raw(),
            None => {
                SKIPPED.fetch_add(1, Relaxed);
                static SAID: AtomicBool = AtomicBool::new(false);
                if !SAID.swap(true, Relaxed) {
                    tracing::warn!(
                        "XeSS: a dispatch without the exposure texture the context was initialised for recorded nothing \
                         (said once; counted)"
                    );
                }
                return Err(());
            }
        }
    } else {
        std::ptr::null_mut()
    };
    // (a context initialised with the mask takes no dispatch without it, and the other way round)
    let responsive_mask = if flags & RESPONSIVE_PIXEL_MASK == 0 { std::ptr::null_mut() } else { d.reactive };
    if flags & RESPONSIVE_PIXEL_MASK != 0 && responsive_mask.is_null() {
        SKIPPED.fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                target: "larp_gpu::host",
                "XeSS: a dispatch without the reactive mask the context was initialised for recorded nothing \
                 (LARP_XESS_REACTIVE=0 leaves the mask out; said once; counted)"
            );
        }
        return Err(());
    }
    let params = ExecuteParams {
        color: color.as_raw(),
        velocity: vectors.as_raw(),
        depth: depth.as_raw(),
        exposure_scale: exposure_texture,
        responsive_mask,
        output: output.as_raw(),
        jitter: passed_jitter(d.jitter, negate_jitter()),
        exposure: 1.0,
        reset_history: u32::from(d.reset || !s.evaluated),
        input: d.render,
        color_base: [0, 0],
        velocity_base: [0, 0],
        depth_base: [0, 0],
        responsive_mask_base: [0, 0],
        reserved0: [0, 0],
        output_base: [0, 0],
        descriptor_heap: std::ptr::null_mut(),
        descriptor_heap_offset: 0,
    };
    // (Transitions held with LARP_BARRIER_COALESCE are recorded before it.)
    crate::barriers::flush_held(list);
    crate::cardzones::own(list, "layer: upscaler (XeSS)");
    // SAFETY: an initialised context, an open host list and live host
    // resources in the states the runtime asks.
    let result = unsafe { (api.execute)(runtime.handle, list.list.as_raw(), &params) };
    if result >= SUCCESS {
        s.evaluated = true;
    }
    drop(s);
    // The runtime set its own descriptor heaps, root signature and pipeline:
    // the title's next draw sets its own again, as after NGX.
    state.after_foreign(list);
    // The list's run needs the context: destroyed only after it.
    list.hold(Box::new(runtime.clone()));
    if result < SUCCESS {
        once_failed("executing", result);
        return Err(());
    }
    EVALUATED.fetch_add(1, Relaxed);
    Ok(())
}

/// The XeSS part of the upscaler's report line (diagnostics builds).
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) -> String {
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    format!(
        "XeSS {:.2} executed, {:.2} failed, {:.2} with nothing recorded; since the start {} contexts made, {} destroyed, \
         {} refused",
        per(&EVALUATED),
        per(&FAILED),
        per(&SKIPPED),
        CREATED.load(Relaxed),
        DESTROYED.load(Relaxed),
        REFUSED.load(Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The study's table (14/12, section 2.1): the layer's scales to presets.
    #[test]
    fn the_preset_follows_the_scale() {
        assert_eq!(preset_for_scale(1.0), NATIVE_AA);
        assert_eq!(preset_for_scale(0.98), NATIVE_AA);
        assert_eq!(preset_for_scale(0.85), ULTRA_QUALITY_PLUS);
        assert_eq!(preset_for_scale(0.77), ULTRA_QUALITY, "the dynamic range does not list ultra quality plus here");
        assert_eq!(preset_for_scale(0.72), ULTRA_QUALITY);
        assert_eq!(preset_for_scale(2.0 / 3.0), ULTRA_QUALITY);
        assert_eq!(preset_for_scale(0.58), QUALITY);
        assert_eq!(preset_for_scale(0.5), BALANCED);
        assert_eq!(preset_for_scale(0.44), PERFORMANCE);
        assert_eq!(preset_for_scale(1.0 / 3.0), ULTRA_PERFORMANCE);
        assert_eq!(preset_for_scale(f32::NAN), BALANCED);
        assert_eq!(preset_name(preset_for_scale(0.58)), "quality");
    }

    /// A preset whose runtime range does not hold the render size gives way
    /// to the one that does, nearest its optimal size.
    #[test]
    fn the_runtimes_range_has_the_last_word() {
        let range = |q: i32| -> Option<([u32; 2], [u32; 2], [u32; 2])> {
            match q {
                ULTRA_QUALITY => Some(([2560, 1440], [2400, 1350], [2700, 1520])),
                QUALITY => Some(([2256, 1268], [2000, 1125], [2550, 1434])),
                _ => Some(([0, 0], [0, 0], [0, 0])),
            }
        };
        assert_eq!(checked_preset(ULTRA_QUALITY, [2560, 1440], range), ULTRA_QUALITY);
        assert_eq!(checked_preset(ULTRA_QUALITY, [2240, 1264], range), QUALITY);
        // Nothing holds it, or the runtime cannot say: the preset as picked.
        assert_eq!(checked_preset(ULTRA_QUALITY, [100, 100], range), ULTRA_QUALITY);
        assert_eq!(checked_preset(BALANCED, [1920, 1080], |_| None), BALANCED);
    }

    #[test]
    fn the_jitter_keeps_its_sign_unless_negated() {
        assert_eq!(passed_jitter([0.25, -0.125], false), [0.25, -0.125]);
        assert_eq!(passed_jitter([0.25, -0.125], true), [-0.25, 0.125]);
        assert_eq!(passed_jitter([f32::NAN, 0.5], false), [0.0, 0.5]);
        assert!(jitter_negated(Some("negate")));
        assert!(jitter_negated(Some(" NEGATE ")));
        assert!(!jitter_negated(Some("1")));
        assert!(!jitter_negated(None));
    }

    #[test]
    fn exposure_and_velocity_are_sanitised() {
        assert_eq!(exposure_multiplier(2.0), 0.5);
        assert_eq!(exposure_multiplier(0.0), 1.0);
        assert_eq!(exposure_multiplier(f32::INFINITY), 1.0);
        assert_eq!(velocity_scale([0.0, -2.0]), [1.0, -2.0]);
    }

    #[test]
    fn flags_follow_the_title() {
        // The title's 0x29: HDR, inverted depth, auto exposure.
        assert_eq!(init_flags(0x29, false), INVERTED_DEPTH | ENABLE_AUTOEXPOSURE);
        assert_eq!(init_flags(0x29, true), INVERTED_DEPTH | ENABLE_AUTOEXPOSURE);
        assert_eq!(init_flags(FFX_DEPTH_INVERTED, true), LDR_INPUT_COLOR | INVERTED_DEPTH | EXPOSURE_SCALE_TEXTURE);
        assert_eq!(
            init_flags(FFX_HDR | FFX_DISPLAY_RESOLUTION_MV | FFX_MV_JITTERED, false),
            HIGH_RES_MV | JITTERED_MV | ENABLE_AUTOEXPOSURE
        );
    }

    /// The launcher's folder (`LARP_DLSS_PATH`/`LARP_FSR_PATH`) is looked in
    /// after `LARP_XESS_PATH`; with the library in none, the answer is why.
    #[test]
    fn the_library_is_looked_for_in_order_and_missing_is_said() {
        let p = |s: &str| Some(PathBuf::from(s));
        let folders = folders_of(p(r"C:\x"), p(r"C:\dlss"), p(r"C:\dlss"), p(r"C:\game"));
        assert_eq!(
            folders,
            [r"C:\x", r"C:\dlss", r"C:\game\xess", r"C:\game"].map(PathBuf::from).to_vec(),
            "each folder once, in order"
        );
        let found = find_in(&folders, LIBRARY, |f| f.starts_with(r"C:\dlss"));
        assert_eq!(found, Ok(PathBuf::from(r"C:\dlss\libxess.dll")));
        let missing = find_in(&folders, LIBRARY, |_| false).unwrap_err();
        assert!(missing.contains("no libxess.dll") && missing.contains(r"C:\game\xess"), "{missing}");
    }
}
