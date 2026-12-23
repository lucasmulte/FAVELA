// Portado de skuza-oss/vodka 0585b4086b (crates/larp-gpu/src/xefg.rs; GPL-3.0), que diz ter
// portado de MrEikka/jaxe `crates/jaxe-gpu/src/xefg.rs` (GPL-3.0; o repositório dá 404 em
// 14/12/2026). Lido pelo `gh api` com a autorização do usuário (14/12) para usar código dos
// ports. FAVELA: backend escolhido uma vez na partida como o do Streamline (`slfg.rs`), pela
// configuração `frame_generation_backend = xess` ou `LARP_FG_BACKEND=xess`; as entradas pelo
// mesmo caminho do Streamline (`crate::dlssfg::for_streamline`), a contagem pela configuração
// `frame_generation` limitada ao que a Intel oferece (2x fora da Intel; nunca destravado), a
// exclusão mútua (Streamline, nosso FG NGX/FSR, a presentqueue, Reflex e Anti-Lag 2) e as
// linhas de prova no alvo larp_gpu::host. Estruturas conferidas contra os headers da Intel
// (intel/xess de0fb9c1: inc/xess_fg/*.h e inc/xell/*.h), sem copiar o texto deles.
//! Intel XeSS Frame Generation (XeSS-FG) with Xe Low Latency (XeLL): the
//! third frame generation backend, a swap chain proxy as Streamline's is
//! ([`crate::slfg`]). Opt-in, never the default: `frame_generation_backend =
//! xess` in the settings or `LARP_FG_BACKEND=xess`, taken once when the swap
//! chain is first made ([`backend_xess`]).
//!
//! Intel's `libxess_fg.dll` makes the swap chain in place of ours
//! ([`swap_chain`]) and generates and paces the frames itself at each of our
//! presents; it needs Intel's latency library `libxell.dll` beside it (frame
//! generation stays off without XeLL), whose markers carry each frame's
//! present id. Both are loaded by path and called by function pointer,
//! never linked or modified, from the folders XeSS's upscaler looks in
//! (`LARP_XESS_PATH`, the launcher's DLSS/FSR folders, `xess\` beside the
//! program: [`crate::xess::find`]).
//!
//! Each frame's inputs are the ones the layer's upscaler dispatch gives
//! frame generation (`crate::dlssfg::for_streamline`: copies of its depth
//! and motion vectors, its jitter and motion vector scale, the title's
//! camera), tagged on the list that copies the frame into the back buffer
//! ([`tag`]), with the picture before the title's interface as the HUD-less
//! colour where it is captured (`LARP_XEFG_HUDLESS=0`: none, the interface is
//! interpolated with the rest). Works with any upscaler of the layer's (DLSS,
//! FSR, XeSS), not with the title's own.
//!
//! How many frames: the layer's `frame_generation` (2x to 6x; dynamic is 2x
//! here) within what Intel's library offers on the card
//! (`maxSupportedInterpolations`): 1 (2x) on NVIDIA and AMD cards, up to 3
//! (4x) on Intel's. Never more: Intel's licence forbids changing the
//! library's operation, and nothing here asks past what it says.
//!
//! Xe Low Latency's low latency mode follows the settings' `xell` (on by
//! default, [`ask_xell`]) while Intel's swap chain generates nothing, and
//! stays on while it generates whatever is asked: Intel's library generates
//! only with it ([`low_latency`]). `frame_generator = xess` asks for this
//! backend as `frame_generation_backend = xess` does ([`ask_generator`]).
//!
//! While its swap chain presents, nothing else generates or paces: the
//! layer's own frame generation (DLSS's and FSR's on our pacer,
//! [`crate::dlssfg`]) does not present, Streamline is not loaded, the swap
//! chain is not on a queue of its own ([`crate::presentqueue`]), and Reflex
//! and Anti-Lag 2 stay off (XeLL takes their place, [`live`]). Anything that
//! fails before the swap chain presents leaves our plain swap chain and the
//! frame generation asked before, with the reason in the log.

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{CStr, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::{AcqRel, Acquire, Relaxed, Release}};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D12::{ID3D12CommandQueue, ID3D12Device, ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_PRESENT_ALLOW_TEARING, DXGI_SWAP_CHAIN_DESC1, IDXGIFactory2, IDXGISwapChain3, IDXGISwapChain4,
};
use windows::core::{GUID, Interface};

type Handle = *mut c_void;
type LogFn = unsafe extern "C" fn(*const c_char, u32, *mut c_void);

const SUCCESS: i32 = 0;
/// `xefg_swapchain_init_flags_t`.
const INIT_INVERTED_DEPTH: u32 = 1 << 0;
const INIT_HIGH_RES_MV: u32 = 1 << 2;
const INIT_JITTERED_MV: u32 = 1 << 4;
/// `xefg_swapchain_resource_type_t`.
const RES_HUDLESS_COLOR: u32 = 0;
const RES_DEPTH: u32 = 1;
const RES_MOTION_VECTOR: u32 = 2;
/// `xefg_swapchain_resource_validity_t`: the library copies it now.
const RV_ONLY_NOW: u32 = 1;
/// `xefg_swapchain_ui_mode_t`.
const UI_MODE_NONE: u32 = 1;
const UI_MODE_BACKBUFFER_HUDLESS: u32 = 4;
/// `xefg_swapchain_ui_composition_state_t`.
const UI_COMPOSITION_ENABLED: u32 = 1;
/// `xefg_swapchain_logging_level_t` / `xell_logging_level_t`.
const LOG_WARNING: u32 = 2;
/// `XEFG_SWAPCHAIN_USE_MAX_SUPPORTED_INTERPOLATED_FRAMES`.
const MAX_SUPPORTED: u32 = u32::MAX;
/// `xell_latency_marker_type_t`.
const XELL_SIMULATION_START: u32 = 0;
const XELL_SIMULATION_END: u32 = 1;
const XELL_RENDERSUBMIT_START: u32 = 2;
const XELL_RENDERSUBMIT_END: u32 = 3;
const XELL_PRESENT_START: u32 = 4;
const XELL_PRESENT_END: u32 = 5;
/// `D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE`: the input copies' state
/// of rest (`crate::dlssfg`); `COPY_DEST`: the HUD-less copy's.
const INPUT_STATE: i32 = 0x40;
const HUDLESS_STATE: i32 = 0x400;

/// `xefg_swapchain_d3d12_init_params_t`.
#[repr(C)]
struct InitParams {
    application_swap_chain: *mut c_void,
    init_flags: u32,
    max_interpolated_frames: u32,
    creation_node_mask: u32,
    visible_node_mask: u32,
    temp_buffer_heap: *mut c_void,
    buffer_heap_offset: u64,
    temp_texture_heap: *mut c_void,
    texture_heap_offset: u64,
    pipeline_library: *mut c_void,
    ui_mode: u32,
}

/// `xefg_swapchain_d3d12_resource_data_t`.
#[repr(C)]
struct ResourceData {
    kind: u32,
    validity: u32,
    base: [u32; 2],
    size: [u32; 2],
    resource: *mut c_void,
    incoming_state: i32,
}

/// `xefg_swapchain_frame_constant_data_t`.
#[repr(C)]
struct FrameConstants {
    view: [f32; 16],
    projection: [f32; 16],
    jitter: [f32; 2],
    motion_scale: [f32; 2],
    reset_history: u32,
    frame_render_time: f32,
}

/// `xefg_swapchain_present_status_t`.
#[repr(C)]
#[derive(Default)]
struct PresentStatus {
    frames_presented: u32,
    frame_gen_result: i32,
    is_frame_gen_enabled: u32,
}

/// `xefg_swapchain_properties_t`.
#[repr(C)]
#[derive(Default)]
struct Properties {
    required_descriptor_count: u32,
    temp_buffer_heap_size: u64,
    temp_texture_heap_size: u64,
    constant_buffer_size: u64,
    max_supported_interpolations: u32,
}

/// `xefg_swapchain_version_t` / `xell_version_t`.
#[repr(C)]
#[derive(Default)]
struct Version {
    major: u16,
    minor: u16,
    patch: u16,
    reserved: u16,
}

/// `xell_sleep_params_t`: the interval, then the bits (low latency 0, boost 1).
#[repr(C)]
struct SleepParams {
    minimum_interval_us: u32,
    bits: u32,
}

const _: () = {
    assert!(std::mem::size_of::<InitParams>() == 72);
    assert!(std::mem::offset_of!(InitParams, temp_buffer_heap) == 24);
    assert!(std::mem::offset_of!(InitParams, ui_mode) == 64);
    assert!(std::mem::size_of::<ResourceData>() == 40);
    assert!(std::mem::offset_of!(ResourceData, resource) == 24);
    assert!(std::mem::offset_of!(ResourceData, incoming_state) == 32);
    assert!(std::mem::size_of::<FrameConstants>() == 152);
    assert!(std::mem::offset_of!(FrameConstants, reset_history) == 144);
    assert!(std::mem::size_of::<Properties>() == 40);
    assert!(std::mem::offset_of!(Properties, max_supported_interpolations) == 32);
    assert!(std::mem::size_of::<PresentStatus>() == 12);
    assert!(std::mem::size_of::<SleepParams>() == 8);
};

struct Api {
    create: unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32,
    set_logging: unsafe extern "C" fn(Handle, u32, LogFn, *mut c_void) -> i32,
    set_latency: unsafe extern "C" fn(Handle, Handle) -> i32,
    init_from_desc:
        unsafe extern "C" fn(Handle, HWND, *const DXGI_SWAP_CHAIN_DESC1, *const c_void, *mut c_void, *mut c_void, *const InitParams) -> i32,
    swap_chain_ptr: unsafe extern "C" fn(Handle, *const GUID, *mut *mut c_void) -> i32,
    properties: unsafe extern "C" fn(Handle, *mut Properties) -> i32,
    set_interpolated: Option<unsafe extern "C" fn(Handle, u32) -> i32>,
    set_ui_composition: Option<unsafe extern "C" fn(Handle, u32) -> i32>,
    set_enabled: unsafe extern "C" fn(Handle, u32) -> i32,
    tag_resource: unsafe extern "C" fn(Handle, *mut c_void, u32, *const ResourceData) -> i32,
    tag_constants: unsafe extern "C" fn(Handle, u32, *const FrameConstants) -> i32,
    set_present_id: unsafe extern "C" fn(Handle, u32) -> i32,
    last_status: unsafe extern "C" fn(Handle, *mut PresentStatus) -> i32,
    destroy: unsafe extern "C" fn(Handle) -> i32,
    xell_create: unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32,
    xell_sleep_mode: unsafe extern "C" fn(Handle, *const SleepParams) -> i32,
    xell_sleep: unsafe extern "C" fn(Handle, u32) -> i32,
    xell_marker: unsafe extern "C" fn(Handle, u32, u32) -> i32,
    xell_destroy: unsafe extern "C" fn(Handle) -> i32,
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();
static VERSION: OnceLock<String> = OnceLock::new();

macro_rules! once {
    ($level:ident, $($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::$level!($($arg)*));
    }};
}

/// The settings' choice (`frame_generation_backend = xess`), given before
/// the swap chain is made ([`ask_backend`]).
static ASKED: AtomicBool = AtomicBool::new(false);
/// The choice of this run, made once when the swap chain is first made.
static DECIDED: OnceLock<bool> = OnceLock::new();
/// Why this run asked for XeSS-FG and has it not (for the menu).
static WHY_NOT: OnceLock<String> = OnceLock::new();
/// FAVELA (14/12): the settings' frame generator is XeSS
/// (`frame_generator = xess`), given with it ([`ask_generator`]).
static GENERATOR: AtomicBool = AtomicBool::new(false);
/// FAVELA (14/12): the settings' `xell` (on unless asked off), given with it
/// ([`ask_xell`]).
static XELL_ASKED: AtomicBool = AtomicBool::new(true);

/// Asks for XeSS-FG (true) or not, from the settings
/// (`frame_generation_backend`); taken when the swap chain is first made,
/// later at the next start.
pub fn ask_backend(xess: bool) {
    ASKED.store(xess, Release);
}

/// `LARP_FG_BACKEND`'s word as XeSS-FG's: `Some(true)` for `xess` (also
/// `xefg`, `2`), `Some(false)` for another backend's word (`ngx`,
/// `streamline`, `sl`, `0`, `1`), `None` unset or another word.
pub fn backend_word(value: Option<&std::ffi::OsStr>) -> Option<bool> {
    let value = value?.to_str()?.trim().to_ascii_lowercase();
    match value.as_str() {
        "xess" | "xefg" | "2" => Some(true),
        "ngx" | "streamline" | "sl" | "0" | "1" => Some(false),
        _ => None,
    }
}

/// FAVELA (14/12): the settings' frame generator is XeSS (true) or not;
/// it asks for this backend as the backend's own line does, taken when the
/// swap chain is first made, later at the next start.
pub fn ask_generator(xess: bool) {
    GENERATOR.store(xess, Release);
}

/// Whether XeSS-FG is the backend asked for (the variable's word where it
/// names one, else the settings': the backend `xess`, or the generator
/// XeSS): `crate::slfg` gives way to it (its default does not come in then).
pub(crate) fn backend_asked() -> bool {
    asked_of(backend_word(std::env::var_os("LARP_FG_BACKEND").as_deref()), ASKED.load(Acquire), GENERATOR.load(Acquire))
}

/// FAVELA (14/12): whether the settings' frame generator is XeSS.
pub(crate) fn generator_xess() -> bool {
    GENERATOR.load(Acquire)
}

fn asked_of(variable: Option<bool>, backend: bool, generator: bool) -> bool {
    variable.unwrap_or(backend || generator)
}

/// FAVELA (14/12): asks for Xe Low Latency's low latency mode on (true, the
/// default) or off, from the settings (`xell`), at any time: taken at the
/// next frame Intel's swap chain presents ([`low_latency`]).
pub fn ask_xell(on: bool) {
    XELL_ASKED.store(on, Release);
}

/// The low latency mode XeLL is given: the one asked for, but on while
/// XeSS-FG generates (`generating`, frames asked for): Intel's library
/// generates only with it.
pub(crate) fn low_latency(asked: bool, generating: bool) -> bool {
    asked || generating
}

/// Whether XeSS-FG is this run's backend: decided at the first call (the
/// swap chain's first making) and kept.
pub fn backend_xess() -> bool {
    *DECIDED.get_or_init(|| {
        let on = backend_asked();
        if on {
            tracing::info!(target: "larp_gpu::host", "frame generation: XeSS-FG backend asked for (Intel's swap chain, with XeLL)");
        }
        on
    })
}

/// Intel's swap chain presents in this run. Read without [`RUNNING`]'s lock:
/// the presenting thread holds it through XeLL's wait, and other threads ask
/// this each frame (Reflex, Anti-Lag 2, the layer's own frame generation).
pub fn live() -> bool {
    PRESENTS.load(Acquire)
}

static PRESENTS: AtomicBool = AtomicBool::new(false);

/// Frames shown to each of the title's as the last present said (0: not
/// generating).
static SHOWN_EACH: AtomicU32 = AtomicU32::new(0);
/// The most frames Intel's library generates to one of the title's on this
/// card (`maxSupportedInterpolations`), once its swap chain is made.
static MOST: AtomicU32 = AtomicU32::new(0);
static GENERATED: AtomicU64 = AtomicU64::new(0);

/// The frames to generate to each of the title's: the count asked
/// (`asked`, 0 off) within what the library offers (`most`; never more).
pub(crate) fn interpolations(asked: u32, most: u32) -> u32 {
    asked.min(most.max(1))
}

/// `LARP_XEFG_HUDLESS=0`: no HUD-less colour (the interface is interpolated
/// with the rest). On by default.
pub(crate) fn wants_hudless() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    live()
        && *ON.get_or_init(|| {
            !std::env::var("LARP_XEFG_HUDLESS").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no"))
        })
}

/// `LARP_XEFG_VSYNC=1` (A/B, off by default): Intel's swap chain presents at
/// sync interval 1 without tearing (XeLL's guide names flip model and
/// interval 1; ours presents at 0 with tearing where the system allows it).
fn vsync() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_XEFG_VSYNC");
        if on {
            tracing::info!(target: "larp_gpu::host", "XeSS-FG: presents at sync interval 1 without tearing (LARP_XEFG_VSYNC=1)");
        }
        on
    })
}

/// The sync interval and flags of a present on Intel's swap chain, from
/// ours (`flags`, interval 0): interval 1 and no tearing with
/// `LARP_XEFG_VSYNC=1`, else ours.
pub(crate) fn present_args(flags: DXGI_PRESENT) -> (u32, DXGI_PRESENT) {
    present_args_of(vsync(), flags)
}

fn present_args_of(vsync: bool, flags: DXGI_PRESENT) -> (u32, DXGI_PRESENT) {
    if vsync { (1, DXGI_PRESENT(flags.0 & !DXGI_PRESENT_ALLOW_TEARING.0)) } else { (0, flags) }
}

/// `LARP_XEFG_TRANSPOSE=1`: the view and projection matrices given
/// transposed (an A/B for the matrices' order, should the generated frames
/// shake while the camera turns). Off by default.
fn transposed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::on("LARP_XEFG_TRANSPOSE"))
}

fn load() -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    let open = |name: &str| -> Result<_, String> {
        let path = crate::xess::find(name)?;
        let wide: Vec<u16> = path.display().to_string().encode_utf16().chain([0]).collect();
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
        if module.is_null() { Err(format!("{} did not load", path.display())) } else { Ok(module) }
    };
    let xell = open("libxell.dll")?;
    let fg = open("libxess_fg.dll")?;
    let find = |m, name: &CStr| -> Option<usize> {
        // SAFETY: a loaded module and a terminated name.
        unsafe { GetProcAddress(m, name.as_ptr().cast()) }.map(|f| f as usize)
    };
    macro_rules! f {
        ($m:expr, $n:literal) => {
            // SAFETY: the SDK's export of the field's signature.
            unsafe { std::mem::transmute::<usize, _>(find($m, $n).ok_or_else(|| format!("no {}", $n.to_string_lossy()))?) }
        };
    }
    macro_rules! optional {
        ($m:expr, $n:literal) => {
            // SAFETY: the SDK's export of the field's signature, where it has it.
            find($m, $n).map(|f| unsafe { std::mem::transmute::<usize, _>(f) })
        };
    }
    let mut v = Version::default();
    let get_version: unsafe extern "C" fn(*mut Version) -> i32 = f!(fg, c"xefgSwapChainGetVersion");
    // SAFETY: room for the answer.
    if unsafe { get_version(&mut v) } == SUCCESS {
        let _ = VERSION.set(format!("{}.{}.{}", v.major, v.minor, v.patch));
    }
    Ok(Api {
        create: f!(fg, c"xefgSwapChainD3D12CreateContext"),
        set_logging: f!(fg, c"xefgSwapChainSetLoggingCallback"),
        set_latency: f!(fg, c"xefgSwapChainSetLatencyReduction"),
        init_from_desc: f!(fg, c"xefgSwapChainD3D12InitFromSwapChainDesc"),
        swap_chain_ptr: f!(fg, c"xefgSwapChainD3D12GetSwapChainPtr"),
        properties: f!(fg, c"xefgSwapChainGetProperties"),
        set_interpolated: optional!(fg, c"xefgSwapChainSetNumInterpolatedFrames"),
        set_ui_composition: optional!(fg, c"xefgSwapChainSetUiCompositionState"),
        set_enabled: f!(fg, c"xefgSwapChainSetEnabled"),
        tag_resource: f!(fg, c"xefgSwapChainD3D12TagFrameResource"),
        tag_constants: f!(fg, c"xefgSwapChainTagFrameConstants"),
        set_present_id: f!(fg, c"xefgSwapChainSetPresentId"),
        last_status: f!(fg, c"xefgSwapChainGetLastPresentStatus"),
        destroy: f!(fg, c"xefgSwapChainDestroy"),
        xell_create: f!(xell, c"xellD3D12CreateContext"),
        xell_sleep_mode: f!(xell, c"xellSetSleepMode"),
        xell_sleep: f!(xell, c"xellSleep"),
        xell_marker: f!(xell, c"xellAddMarkerData"),
        xell_destroy: f!(xell, c"xellDestroyContext"),
    })
}

fn api() -> Option<&'static Api> {
    API.get_or_init(load).as_ref().ok()
}

unsafe extern "C" fn log(message: *const c_char, level: u32, _: *mut c_void) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if message.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    // SAFETY: the SDK passes a terminated message for the call.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    if level >= 3 {
        tracing::warn!(%text, "XeSS-FG: the library says");
    } else {
        tracing::info!(%text, "XeSS-FG: the library says");
    }
}

/// The running contexts: XeSS-FG's and XeLL's, the present id both carry,
/// the flags it was made with.
struct Running {
    fg: Handle,
    xell: Handle,
    id: u32,
    flags: u32,
    enabled: bool,
    /// The count of generated frames set on the library.
    interpolated: u32,
    /// The frame id last given to `xellSleep`.
    slept: Option<u32>,
    /// FAVELA (14/12): the low latency mode last given to XeLL.
    low_latency: bool,
    meter: Meter,
}

/// What a log line every 5 s says of the presents through Intel's swap
/// chain: the times between them, the pictures shown, XeLL's waits, and the
/// frames generation paused for (no inputs, or switched off and on again).
struct Meter {
    start: std::time::Instant,
    last: Option<std::time::Instant>,
    presents: u32,
    shown: u64,
    longest_ms: f32,
    over_50: u32,
    untagged: u32,
    pauses: u32,
    sleep_ms: f64,
    sleep_longest_ms: f32,
}

impl Meter {
    fn new() -> Meter {
        Meter {
            start: std::time::Instant::now(),
            last: None,
            presents: 0,
            shown: 0,
            longest_ms: 0.0,
            over_50: 0,
            untagged: 0,
            pauses: 0,
            sleep_ms: 0.0,
            sleep_longest_ms: 0.0,
        }
    }

    fn presented(&mut self, shown: u32) {
        let now = std::time::Instant::now();
        if let Some(last) = self.last {
            let ms = now.duration_since(last).as_secs_f32() * 1000.0;
            self.longest_ms = self.longest_ms.max(ms);
            self.over_50 += u32::from(ms > 50.0);
        }
        self.last = Some(now);
        self.presents += 1;
        self.shown += u64::from(shown.max(1));
        let secs = now.duration_since(self.start).as_secs_f64();
        if secs >= 5.0 {
            tracing::info!(
                target: "larp_gpu::host",
                "XeSS-FG: {:.1} presents a second, {:.1} pictures shown; between presents longest {:.1} ms, {} over 50 ms; \
                 {} without inputs, {} paused; XeLL waited {:.2} ms a present, longest {:.1}",
                f64::from(self.presents) / secs,
                self.shown as f64 / secs,
                self.longest_ms,
                self.over_50,
                self.untagged,
                self.pauses,
                self.sleep_ms / f64::from(self.presents.max(1)),
                self.sleep_longest_ms,
            );
            let last = self.last;
            *self = Meter::new();
            self.last = last;
        }
    }
}

// SAFETY: used under the presenter's lock, one thread at a time.
unsafe impl Send for Running {}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn held() -> std::sync::MutexGuard<'static, Option<Running>> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Not made: why, kept for the menu and said under the host's target; the
/// caller makes our plain swap chain (the frame generation asked before
/// runs on it).
fn refused(why: String) -> Option<IDXGISwapChain3> {
    tracing::warn!(
        target: "larp_gpu::host",
        why = %why,
        "XeSS-FG: not in this run; our own swap chain presents and the frame generation asked before runs on it"
    );
    let _ = WHY_NOT.set(why);
    None
}

/// Intel's proxy swap chain for `hwnd` in place of a plain one, where
/// XeSS-FG is this run's backend ([`backend_xess`]); `None` (asked for or
/// not) leaves the plain one to the caller. A making after the first (the
/// title's window went and another took its place; a resize makes none)
/// ends the contexts of the swap chain let go first, XeFG before XeLL.
pub(crate) fn swap_chain(
    factory: &IDXGIFactory2,
    device: &ID3D12Device,
    queue: &ID3D12CommandQueue,
    hwnd: HWND,
    desc: &DXGI_SWAP_CHAIN_DESC1,
) -> Option<IDXGISwapChain3> {
    if !backend_xess() || WHY_NOT.get().is_some() {
        return None;
    }
    let api = match API.get_or_init(load) {
        Ok(api) => api,
        Err(why) => return refused(why.clone()),
    };
    if let Some(old) = held().take() {
        PRESENTS.store(false, Release);
        // SAFETY: the caller let the old swap chain go and waited for the
        // card; XeFG before XeLL.
        unsafe {
            (api.destroy)(old.fg);
            (api.xell_destroy)(old.xell);
        }
        tracing::info!(target: "larp_gpu::host", "XeSS-FG: the swap chain is made again (its window went); the old contexts ended");
    }
    let mut xell = null_mut();
    // SAFETY: the host device and room for the handle.
    let code = unsafe { (api.xell_create)(device.as_raw(), &mut xell) };
    if code != SUCCESS || xell.is_null() {
        return refused(format!("XeLL could not be made ({code}); XeSS-FG needs it"));
    }
    let low = low_latency(XELL_ASKED.load(Acquire), crate::dlssfg::xefg_count() > 0);
    // SAFETY: a made XeLL context. Low latency on (bit 0) unless asked off
    // with nothing generated: frame generation is off while XeLL is not
    // (`xess_fg_developer_guide`).
    unsafe { (api.xell_sleep_mode)(xell, &SleepParams { minimum_interval_us: 0, bits: u32::from(low) }) };
    let mut fg = null_mut();
    // SAFETY: as above.
    let code = unsafe { (api.create)(device.as_raw(), &mut fg) };
    if code != SUCCESS || fg.is_null() {
        // SAFETY: the XeLL context made above, used by nothing.
        unsafe { (api.xell_destroy)(xell) };
        return refused(format!("the library takes no context on this card ({code})"));
    }
    let flags = INIT_INVERTED_DEPTH;
    let hudless = !std::env::var("LARP_XEFG_HUDLESS").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no"));
    let params = InitParams {
        application_swap_chain: null_mut(),
        init_flags: flags,
        // The most the card offers (a fixed number past it is refused); the
        // count asked is set within it below.
        max_interpolated_frames: MAX_SUPPORTED,
        creation_node_mask: 0,
        visible_node_mask: 0,
        temp_buffer_heap: null_mut(),
        buffer_heap_offset: 0,
        temp_texture_heap: null_mut(),
        texture_heap_offset: 0,
        pipeline_library: null_mut(),
        ui_mode: if hudless { UI_MODE_BACKBUFFER_HUDLESS } else { UI_MODE_NONE },
    };
    let mut chain = null_mut();
    // SAFETY: live handles; the description, factory and queue outlive the
    // call. XeFG goes before XeLL at its end ([`shutdown`]).
    let code = unsafe {
        (api.set_logging)(fg, LOG_WARNING, log, null_mut());
        (api.set_latency)(fg, xell);
        let code = (api.init_from_desc)(fg, hwnd, desc, null(), queue.as_raw(), factory.as_raw(), &params);
        if code == SUCCESS { (api.swap_chain_ptr)(fg, &IDXGISwapChain4::IID, &mut chain) } else { code }
    };
    if code != SUCCESS || chain.is_null() {
        // SAFETY: contexts made above; no swap chain of theirs is held.
        unsafe {
            (api.destroy)(fg);
            (api.xell_destroy)(xell);
        }
        return refused(format!("its swap chain could not be made ({code})"));
    }
    let mut props = Properties::default();
    // SAFETY: a made context and room for the answer.
    unsafe { (api.properties)(fg, &mut props) };
    let most = props.max_supported_interpolations.max(1);
    MOST.store(most, Relaxed);
    if hudless && let Some(set) = api.set_ui_composition {
        // SAFETY: an initialised context.
        unsafe { set(fg, UI_COMPOSITION_ENABLED) };
    }
    // SAFETY: the SDK hands out an IDXGISwapChain4 with a reference for us.
    let swap_chain: IDXGISwapChain3 = match unsafe { IDXGISwapChain4::from_raw(chain) }.cast() {
        Ok(sc) => sc,
        Err(e) => {
            // SAFETY: as above.
            unsafe {
                (api.destroy)(fg);
                (api.xell_destroy)(xell);
            }
            return refused(format!("its swap chain is no IDXGISwapChain3 ({e})"));
        }
    };
    let vendor = crate::host::host().and_then(|h| h.vendor()).map_or("?".to_owned(), |v| format!("{v:#06x}"));
    tracing::info!(
        target: "larp_gpu::host",
        version = VERSION.get().map_or("?", String::as_str),
        vendor,
        most = most + 1,
        hudless,
        ui_composition = api.set_ui_composition.is_some(),
        "XeSS-FG: Intel's swap chain presents (up to {}x on this card, as the library says; with XeLL; Reflex, Anti-Lag 2, \
         Streamline, our own frame generation and the present queue stay off)",
        most + 1
    );
    *held() = Some(Running { fg, xell, id: 0, flags, enabled: false, interpolated: 0, slept: None, low_latency: low, meter: Meter::new() });
    if !low {
        tracing::info!(target: "larp_gpu::host", "XeLL: low latency off (xell = off, nothing generated)");
    }
    SHOWN_EACH.store(0, Relaxed);
    PRESENTS.store(true, Release);
    Some(swap_chain)
}

/// A matrix as the library takes it: row after row, or transposed with
/// `LARP_XEFG_TRANSPOSE=1`.
fn flat(m: [[f32; 4]; 4], transpose: bool) -> [f32; 16] {
    let mut out = [0.0; 16];
    for (i, row) in m.iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            if transpose { out[j * 4 + i] = *v } else { out[i * 4 + j] = *v }
        }
    }
    out
}

/// The init flags a frame's inputs are of.
fn frame_flags(depth_inverted: bool, vectors_jittered: bool, vectors_at_output: bool) -> u32 {
    (if depth_inverted { INIT_INVERTED_DEPTH } else { 0 })
        | (if vectors_jittered { INIT_JITTERED_MV } else { 0 })
        | (if vectors_at_output { INIT_HIGH_RES_MV } else { 0 })
}

/// Tags the frame about to be presented on `list` (the one that copies it
/// into the back buffer, open, its last commands): its depth and motion
/// vectors, `hudless` (the picture before the interface, of the back
/// buffer's `size`) and its constants. Without inputs (no dispatch of the
/// layer's upscaler this frame) generation pauses. What the list names comes
/// back for the caller to hold until the list has run: the library records
/// its reads of them into `list`.
pub(crate) fn tag(
    list: &ID3D12GraphicsCommandList,
    hudless: Option<crate::hudless::HudlessCopy>,
    size: [u32; 2],
) -> Option<Box<dyn std::any::Any + Send>> {
    let mut running = held();
    let r = running.as_mut()?;
    let api = api()?;
    let id = r.id;
    let count = interpolations(crate::dlssfg::xefg_count(), MOST.load(Relaxed));
    let low = low_latency(XELL_ASKED.load(Acquire), count > 0);
    if !low {
        // Generation off before XeLL's low latency mode goes off: frame
        // generation is never on while XeLL is not (`xess_fg_developer_guide`).
        set_enabled(api, r, false);
    }
    set_low_latency(api, r, low);
    sleep(api, r);
    // SAFETY: a live XeLL context; markers of the frame's id.
    unsafe {
        for marker in [XELL_SIMULATION_START, XELL_SIMULATION_END, XELL_RENDERSUBMIT_START] {
            (api.xell_marker)(r.xell, id, marker);
        }
    }
    if count == 0 {
        // Off: the frame's inputs are taken all the same (the next frame
        // has no earlier camera), nothing generated.
        drop(crate::dlssfg::for_streamline(false));
        set_enabled(api, r, false);
        return Some(Box::new(hudless));
    }
    if count != r.interpolated
        && let Some(set) = api.set_interpolated
    {
        // SAFETY: a live context; within what it offers.
        let code = unsafe { set(r.fg, count) };
        tracing::info!(target: "larp_gpu::host", code, generated = count, "XeSS-FG: {}x", count + 1);
        r.interpolated = count;
    }
    let Some(input) = crate::dlssfg::for_streamline(true) else {
        r.meter.untagged += 1;
        set_enabled(api, r, false);
        return Some(Box::new(hudless));
    };
    let x = input.for_xefg();
    let want = frame_flags(x.depth_inverted, x.vectors_jittered, input.vectors_size != input.render);
    if want != r.flags {
        once!(
            warn,
            made = r.flags,
            frame = want,
            "XeSS-FG: the frame's motion vectors or depth are of another kind than the swap chain was made for; presented \
             without generation (said once)"
        );
        set_enabled(api, r, false);
        return Some(Box::new((input.keep, hudless)));
    }
    let transpose = transposed();
    let constants = FrameConstants {
        view: flat(x.view, transpose),
        projection: flat(x.projection, transpose),
        jitter: x.jitter,
        motion_scale: x.vectors_scale,
        reset_history: u32::from(x.reset || !r.enabled),
        frame_render_time: 0.0,
    };
    let data = |kind: u32, res: &ID3D12Resource, size: [u32; 2], state: i32| ResourceData {
        kind,
        validity: RV_ONLY_NOW,
        base: [0, 0],
        size,
        resource: res.as_raw(),
        incoming_state: state,
    };
    let hud = hudless.as_ref().map(|h| &h.texture).filter(|t| {
        // SAFETY: a live texture of ours.
        let desc = unsafe { t.GetDesc() };
        desc.Width == u64::from(size[0]) && desc.Height == size[1]
    });
    let raw = list.as_raw();
    // SAFETY: a live context and an open list; the resources live until the
    // list has run (the caller holds what comes back).
    let code = unsafe {
        let mut code = (api.tag_resource)(r.fg, raw, id, &data(RES_DEPTH, &input.depth, input.render, INPUT_STATE));
        if code == SUCCESS {
            code = (api.tag_resource)(r.fg, raw, id, &data(RES_MOTION_VECTOR, &input.vectors, input.vectors_size, INPUT_STATE));
        }
        if code == SUCCESS
            && let Some(hud) = hud
        {
            code = (api.tag_resource)(r.fg, raw, id, &data(RES_HUDLESS_COLOR, hud, size, HUDLESS_STATE));
        }
        if code == SUCCESS {
            code = (api.tag_constants)(r.fg, id, &constants);
        }
        code
    };
    if code != SUCCESS {
        once!(warn, code, "XeSS-FG: a frame could not be tagged; presented without generation (said once)");
        set_enabled(api, r, false);
        // Some may have been recorded into the list before the failure.
        return Some(Box::new((input.keep, hudless)));
    }
    once!(
        info,
        target: "larp_gpu::host",
        render = ?input.render,
        motion_vectors = ?input.vectors_size,
        back_buffer = ?size,
        camera = input.has_camera(),
        hudless = hud.is_some(),
        transposed = transpose,
        "XeSS-FG: the first frame with depth, motion vectors and constants tagged"
    );
    set_enabled(api, r, true);
    Some(Box::new((input.keep, hudless)))
}

/// XeLL's wait before the frame of `r.id`, once per id.
fn sleep(api: &Api, r: &mut Running) {
    if r.slept != Some(r.id) {
        let started = std::time::Instant::now();
        // SAFETY: a live XeLL context.
        unsafe { (api.xell_sleep)(r.xell, r.id) };
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        r.meter.sleep_ms += f64::from(ms);
        r.meter.sleep_longest_ms = r.meter.sleep_longest_ms.max(ms);
        r.slept = Some(r.id);
    }
}

/// FAVELA (14/12): XeLL's low latency mode `on` or off where it is not so
/// yet, said under the host's target.
fn set_low_latency(api: &Api, r: &mut Running, on: bool) {
    if r.low_latency != on {
        // SAFETY: a live XeLL context.
        let code = unsafe { (api.xell_sleep_mode)(r.xell, &SleepParams { minimum_interval_us: 0, bits: u32::from(on) }) };
        tracing::info!(
            target: "larp_gpu::host",
            code,
            "XeLL: low latency {} ({})",
            if on { "on" } else { "off" },
            if on && !XELL_ASKED.load(Acquire) { "xell = off, but XeSS-FG generates: Intel's library generates only with it" } else { "xell" }
        );
        r.low_latency = on;
    }
}

fn set_enabled(api: &Api, r: &mut Running, on: bool) {
    if r.enabled != on {
        // SAFETY: a live context.
        unsafe { (api.set_enabled)(r.fg, u32::from(on)) };
        r.enabled = on;
        if !on {
            r.meter.pauses += 1;
            SHOWN_EACH.store(0, Relaxed);
        }
    }
}

/// Right before the present call: the frame's id handed to the swap chain.
pub(crate) fn before_present() {
    let running = held();
    let Some(r) = running.as_ref() else { return };
    let Some(api) = api() else { return };
    // SAFETY: live contexts.
    unsafe {
        (api.xell_marker)(r.xell, r.id, XELL_RENDERSUBMIT_END);
        (api.set_present_id)(r.fg, r.id);
        (api.xell_marker)(r.xell, r.id, XELL_PRESENT_START);
    }
}

/// The frames a present showed to each of the title's, as the menu and the meter say them, from
/// the library's answer (`code`, `status`) with generation on or not; 0: it generated nothing.
/// (FAVELA 22/12: before, a present that generated nothing left the last count standing. Adapted
/// from skuza-oss/vodka 0.9.0, commit 0494fe7, its #4687 by justlacia, GPL-3.0-or-later.)
fn shown_of(enabled: bool, code: i32, status: &PresentStatus) -> u32 {
    let generated = enabled && code == SUCCESS && status.frame_gen_result >= 0 && status.frames_presented > 1;
    if generated { status.frames_presented } else { 0 }
}

/// Right after the present call: what the present showed.
pub(crate) fn after_present() {
    let mut running = held();
    let Some(r) = running.as_mut() else { return };
    let Some(api) = api() else { return };
    let mut status = PresentStatus::default();
    // SAFETY: live contexts and room for the answer.
    let code = unsafe {
        (api.xell_marker)(r.xell, r.id, XELL_PRESENT_END);
        (api.last_status)(r.fg, &mut status)
    };
    r.id = r.id.wrapping_add(1);
    let shown = shown_of(r.enabled, code, &status);
    SHOWN_EACH.store(shown, Relaxed);
    if code != SUCCESS {
        // (no answer: nothing of `status` is the library's)
        sleep(api, r);
        return;
    }
    r.meter.presented(status.frames_presented);
    // The next frame starts here on the presenting thread: XeLL's wait for it.
    sleep(api, r);
    if r.enabled && status.frame_gen_result < 0 {
        static SAID: AtomicU32 = AtomicU32::new(0);
        if SAID.fetch_add(1, Relaxed) < 20 {
            tracing::warn!(result = status.frame_gen_result, "XeSS-FG: generating failed; paused for this frame");
        }
        set_enabled(api, r, false);
        return;
    }
    crate::overlay::perf::reported_shown(status.frames_presented);
    if shown > 1 && GENERATED.fetch_add(u64::from(shown - 1), Relaxed) == 0 {
        tracing::info!(target: "larp_gpu::host", shown, "XeSS-FG: generating");
    }
}

/// Before the swap chain's buffers are made again: generation off (on again
/// at the next tagged frame, with its history dropped).
pub(crate) fn resizing() {
    let mut running = held();
    let Some(r) = running.as_mut() else { return };
    let Some(api) = api() else { return };
    set_enabled(api, r, false);
}

/// At the title's exit: with no present under way, generation off, the swap
/// chain let go, then XeSS-FG's context and after it XeLL's (the order
/// Intel's guide asks). Nothing in a run without it.
pub fn shutdown() {
    if !PRESENTS.load(Acquire) {
        return;
    }
    let Some(api) = api() else { return };
    crate::host::proxy_exit(
        "XeSS-FG",
        || {
            if let Some(r) = held().as_mut() {
                set_enabled(api, r, false);
            }
            false
        },
        || {
            if PRESENTS.swap(false, AcqRel)
                && let Some(r) = held().take()
            {
                // SAFETY: no present under way and the swap chain let go;
                // XeFG before XeLL.
                let (fg, xell) = unsafe { ((api.destroy)(r.fg), (api.xell_destroy)(r.xell)) };
                tracing::info!(target: "larp_gpu::host", fg, xell, "XeSS-FG: its swap chain and XeLL ended at the title's exit");
            }
        },
    );
}

/// Frames shown to each of the title's as the library last said (1: none
/// generated, or XeSS-FG not in).
pub fn shown_per_frame() -> u32 {
    if live() { SHOWN_EACH.load(Relaxed).max(1) } else { 1 }
}

/// For the settings menu: how the backend stands against what was asked;
/// empty when this run has what was asked.
pub fn backend_status() -> Option<String> {
    let asked = backend_asked();
    match DECIDED.get() {
        Some(&run) if run != asked => Some(larp_core::i18n::text("status.taken_next_start").to_owned()),
        Some(&true) => match WHY_NOT.get() {
            Some(why) => Some(larp_core::i18n::format("status.xefg_not_in", &[why])),
            None if !live() => Some(larp_core::i18n::text("status.sl_not_in_log").to_owned()),
            None => None,
        },
        _ => None,
    }
}

/// FAVELA (14/12): for the settings menu, how XeLL stands: that it runs
/// only with XeSS-FG (not in this run), that it stays on while XeSS-FG
/// generates though asked off; empty when it is as asked.
pub fn xell_status() -> String {
    let asked = XELL_ASKED.load(Acquire);
    if !live() {
        return xell_status_off(backend_asked(), DECIDED.get().copied(), WHY_NOT.get().map(String::as_str));
    }
    let generating = interpolations(crate::dlssfg::xefg_count(), MOST.load(Relaxed)) > 0;
    if !asked && generating { larp_core::i18n::text("status.xell_kept_for_fg").to_owned() } else { String::new() }
}

/// XeLL's status while Intel's swap chain does not present: asked and not
/// decided so (`decided`, this run's backend) comes at the next start; asked,
/// decided and refused says why (`why`), as the frame generation's status
/// does; not asked, that it runs only with XeSS-FG.
fn xell_status_off(asked: bool, decided: Option<bool>, why: Option<&str>) -> String {
    match (asked, decided, why) {
        (true, Some(true), Some(why)) => larp_core::i18n::format("status.xefg_not_in", &[&why]),
        (true, Some(true), None) => larp_core::i18n::text("status.sl_not_in_log").to_owned(),
        (true, _, _) => larp_core::i18n::text("status.taken_next_start").to_owned(),
        _ => larp_core::i18n::text("status.xell_needs_xefg").to_owned(),
    }
}

/// FAVELA (14/12): for the frame generation's status in the menu with the
/// generator XeSS and Intel's swap chain not presenting: why it did not come
/// in this run, or that it comes at the next start.
pub(crate) fn generator_status() -> String {
    match WHY_NOT.get() {
        Some(why) => larp_core::i18n::format("status.xefg_not_in", &[why]),
        None => larp_core::i18n::text("status.fg_xess_next_start").to_owned(),
    }
}

/// For the frame generation's status in the menu: what XeSS-FG does while
/// its swap chain presents; `None` where it does not.
pub(crate) fn status() -> Option<String> {
    if !live() {
        return None;
    }
    let most = MOST.load(Relaxed);
    let count = interpolations(crate::dlssfg::xefg_count(), most);
    Some(match SHOWN_EACH.load(Relaxed) {
        0 if count == 0 => larp_core::i18n::text("status.xefg_off").to_owned(),
        0 => larp_core::i18n::format("status.xefg_waits", &[&(count + 1)]),
        shown => larp_core::i18n::format(
            "status.xefg_active",
            &[&shown, &VERSION.get().map_or("?", String::as_str), &(most + 1)],
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2x outside Intel (the library offers one generated frame), up to 4x on
    /// Intel's: never past what the library says, never unlocked.
    #[test]
    fn the_count_stays_within_what_the_library_offers() {
        // NVIDIA / AMD: the library says 1.
        assert_eq!(interpolations(1, 1), 1);
        assert_eq!(interpolations(3, 1), 1, "4x asked on a card that offers 2x: 2x");
        assert_eq!(interpolations(5, 1), 1);
        // Intel Arc: up to 3.
        assert_eq!(interpolations(3, 3), 3);
        assert_eq!(interpolations(5, 3), 3);
        assert_eq!(interpolations(2, 3), 2);
        // Off stays off; a library that says 0 is taken as 1.
        assert_eq!(interpolations(0, 3), 0);
        assert_eq!(interpolations(2, 0), 1);
    }

    /// FAVELA (14/12): the generator XeSS asks for the backend as its own
    /// line does; the variable, where it names a backend, wins.
    #[test]
    fn the_generator_xess_asks_for_the_backend_and_the_variable_wins() {
        assert!(asked_of(None, true, false));
        assert!(asked_of(None, false, true), "frame_generator = xess alone");
        assert!(!asked_of(None, false, false));
        assert!(!asked_of(Some(false), true, true), "LARP_FG_BACKEND=ngx wins");
        assert!(asked_of(Some(true), false, false), "LARP_FG_BACKEND=xess wins");
    }

    /// XeLL's line, Intel's swap chain not presenting: a refusal says why
    /// (not that the generator should be XeSS, which it is).
    #[test]
    fn xell_status_says_why_xess_fg_was_refused() {
        let why = xell_status_off(true, Some(true), Some("no Intel library"));
        assert!(why.contains("no Intel library"), "{why}");
        assert_eq!(xell_status_off(true, Some(false), None), larp_core::i18n::text("status.taken_next_start"));
        assert_eq!(xell_status_off(true, None, None), larp_core::i18n::text("status.taken_next_start"));
        assert_eq!(xell_status_off(false, Some(false), None), larp_core::i18n::text("status.xell_needs_xefg"));
        assert_eq!(xell_status_off(false, Some(true), Some("x")), larp_core::i18n::text("status.xell_needs_xefg"));
    }

    /// XeLL off counts only while nothing is generated: Intel's library
    /// generates only with its low latency mode on.
    #[test]
    fn xell_off_counts_only_while_nothing_is_generated() {
        assert!(low_latency(true, false));
        assert!(low_latency(true, true));
        assert!(!low_latency(false, false), "off, nothing generated: off");
        assert!(low_latency(false, true), "off, but XeSS-FG generates: kept on");
    }

    #[test]
    fn the_backend_word_names_xess() {
        use std::ffi::OsStr;
        for w in ["xess", "XeSS", " xefg ", "2"] {
            assert_eq!(backend_word(Some(OsStr::new(w))), Some(true), "{w}");
        }
        for w in ["ngx", "streamline", "sl", "0", "1"] {
            assert_eq!(backend_word(Some(OsStr::new(w))), Some(false), "{w}");
        }
        assert_eq!(backend_word(Some(OsStr::new("other"))), None);
        assert_eq!(backend_word(None), None);
    }

    #[test]
    fn vsync_drops_tearing_and_presents_at_one() {
        assert_eq!(present_args_of(false, DXGI_PRESENT_ALLOW_TEARING), (0, DXGI_PRESENT_ALLOW_TEARING));
        assert_eq!(present_args_of(true, DXGI_PRESENT_ALLOW_TEARING), (1, DXGI_PRESENT(0)));
        assert_eq!(present_args_of(true, DXGI_PRESENT(0)), (1, DXGI_PRESENT(0)));
    }

    #[test]
    fn frame_flags_and_matrices() {
        assert_eq!(frame_flags(true, false, false), INIT_INVERTED_DEPTH);
        assert_eq!(frame_flags(true, true, true), INIT_INVERTED_DEPTH | INIT_JITTERED_MV | INIT_HIGH_RES_MV);
        let m = [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0], [9.0, 10.0, 11.0, 12.0], [13.0, 14.0, 15.0, 16.0]];
        assert_eq!(flat(m, false)[1], 2.0);
        assert_eq!(flat(m, false)[12], 13.0);
        assert_eq!(flat(m, true)[1], 5.0);
        assert_eq!(flat(m, true)[12], 4.0);
    }

    #[test]
    fn a_present_that_generated_nothing_says_so() {
        let of = |enabled, code, result, frames| {
            shown_of(enabled, code, &PresentStatus { frames_presented: frames, frame_gen_result: result, ..Default::default() })
        };
        assert_eq!(of(true, SUCCESS, 0, 2), 2);
        assert_eq!(of(true, SUCCESS, 0, 4), 4);
        for (enabled, code, result, frames) in
            [(true, SUCCESS, 0, 1), (true, SUCCESS, 0, 0), (true, -1, 0, 2), (true, SUCCESS, -1, 2), (false, SUCCESS, 0, 2)]
        {
            assert_eq!(of(enabled, code, result, frames), 0);
        }
    }
}
