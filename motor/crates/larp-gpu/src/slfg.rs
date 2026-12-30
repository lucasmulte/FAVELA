// Portado de larpcity/larp b82c6f8a8f (crates/larp-gpu/src/slfg.rs, #3838 e #4191;
// GPL-3.0-or-later), que o portou do Darner (darner-gpu::streamline, GPL-3.0-or-later).
// FAVELA: sem o MFG Unlocker (crate::mfg, prefer), backend pela configuração
// `frame_generation_backend` além de LARP_FG_BACKEND, e o Dinâmico da NVIDIA
// (DLSSGMode::eDynamic) com queda para o nosso Dinâmico.
//! DLSS Frame Generation and Reflex through NVIDIA Streamline: the second
//! frame generation backend, ported from larpcity/larp (which ported it from
//! Darner, `darner-gpu::streamline`). Opt-in, never the default.
//!
//! The backend is chosen once, before the host device is made
//! ([`backend_streamline`]): `LARP_FG_BACKEND=streamline` (or `sl`; `ngx`
//! keeps ours), else the settings file's `frame_generation_backend =
//! streamline` ([`ask_backend`]). FAVELA (13/12): with
//! `LARP_FG_BACKEND_LIVE=1` Streamline is loaded at the start with either
//! choice and a change while the game runs makes the swap chain again
//! ([`live_switch`], [`swap_due`]). Then:
//!
//! - `streamline`: Streamline's `sl.interposer.dll` and its plugins
//!   (`sl.dlss_g.dll`, `sl.reflex.dll`, `sl.pcl.dll`, `sl.common.dll`,
//!   `nvngx_dlssg.dll`) are loaded from a folder ([`dir`]) when the host
//!   device is made; the direct queue is made through Streamline's device
//!   proxy and the swap chain through its DXGI factory proxy, so the swap
//!   chain is Streamline's and DLSS-G generates and paces the frames itself
//!   at each of our presents. Every present is tagged with the copies of the
//!   frame's depth and motion vectors that [`crate::dlssfg`] takes at the
//!   title's upscaler dispatch, and with constants made from the same
//!   camera. Reflex's sleep and PCL markers ([`crate::reflex`]) go through
//!   Streamline (DLSS-G needs them).
//! - `ngx` (the default): the layer's own path, NGX's frame generation
//!   evaluated by the layer and paced by its own thread ([`crate::dlssfg`]).
//!
//! `LARP_STREAMLINE_DIR` names the folder; without it the first of
//! `<exe>\streamline` and `<exe>\dlss` (and `LARP_DLSS_PATH`) that holds
//! `sl.interposer.dll`. `LARP_STREAMLINE_VERIFY=0` skips the signature check
//! of the interposer. `LARP_STREAMLINE_LOG=<folder>`: Streamline's own
//! verbose log there. `LARP_SL_BUFFERS` (2..8, default 4; 2 with
//! `LARP_SL_DEFAULT`): back buffers of the swap chain while Streamline owns
//! it.
//!
//! FAVELA, halo test (12/12), each for an A/B in the game:
//! `LARP_SL_TAG_NOW=1` tags the inputs `eOnlyValidNow` on the present's list
//! (vodka v0.5.2), `LARP_SL_HUDLESS=1` (with it) adds the colour without
//! the interface, `LARP_SL_NEED_CAMERA=1` does not generate to frames
//! without the title's camera, `LARP_SL_RING_ALL=1` takes the input copies
//! from the ring on every list, `LARP_SL_MVEC_INVALID_ZERO=1` gives back the
//! old 0.0 for invalid vectors (now Streamline's `INVALID_FLOAT`), and
//! `LARP_SL_DEFAULT=1` makes Streamline the backend on NVIDIA where its
//! files are there and `LARP_FG_BACKEND` names none (the settings' ngx, their
//! default, is not told apart from no choice: it gives way; prepared, not the
//! default).
//!
//! What is generated follows the layer's frame generation setting
//! ([`Want`]): 2x to 6x fixed (`DLSSGMode::eOn`, within what DLSS-G says the
//! card gives); `dynamic`, our own controller choosing the count
//! (`crate::dlssfg::sl_follow`) that DLSS-G then generates; `dynamic_nvidia`,
//! NVIDIA's own Dynamic Multi Frame Generation (`DLSSGMode::eDynamic`, its
//! target `dynamicTargetFrameRate`, 0 the monitor's refresh) where
//! `DLSSGState::bIsDynamicMFGSupported` says so (driver 595.41 or later), else
//! ours, said once in the log. Asked for at the start with a driver older than
//! 595.41, Streamline stays out of the run and ours runs on the NGX path.
//! Anything missing leaves our plain present as it was, with a warning.
//!
//! Without the backend chosen nothing of this module runs: [`init`] is not
//! called, nothing is loaded, and every hook in `crate::host`,
//! `crate::dlssfg` and `crate::reflex` sees it as off.

#![allow(clippy::not_unsafe_ptr_arg_deref)]

pub(crate) mod abi;

use std::ffi::{CStr, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

const INTERPOSER: &str = "sl.interposer.dll";
/// The project id NGX is given (engine "custom", no NVIDIA application id).
const PROJECT_ID: &CStr = c"4e1b7a3c-52d9-4f60-8c2e-91a7d3b5f04c";
const ENGINE_VERSION: &CStr = c"larp 0.1";
/// Frame generation wants viewport 0.
const VIEWPORT_FG: u32 = 0;
/// `D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE`: the state of rest of
/// the input copies of `crate::dlssfg`.
const INPUT_STATE: u32 = 0x40;
/// The first driver with NVIDIA's Dynamic Multi Frame Generation
/// (`ProgrammingGuideDLSS_G.md` 6.3).
const DYNAMIC_DRIVER: (u32, u32) = (595, 41);

macro_rules! once {
    ($level:ident, $($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::$level!($($arg)*));
    }};
}

/// The settings file's choice (`frame_generation_backend`), given before the
/// host device is made ([`ask_backend`]).
static ASK_BACKEND: AtomicBool = AtomicBool::new(false);
/// The choice of this run, made once when the host device is made.
static DECIDED: OnceLock<bool> = OnceLock::new();
/// FAVELA: Streamline came in by [`default_switch`], neither the variable
/// nor the settings asking for it.
static DEFAULTED: AtomicBool = AtomicBool::new(false);

/// FAVELA (prepared 12/12, not the default yet): `LARP_SL_DEFAULT=1`:
/// Streamline is the backend where `LARP_FG_BACKEND` names none (the
/// settings' `frame_generation_backend` is a yes or no to Streamline, so
/// their ngx, the default, gives way to this; `LARP_FG_BACKEND=ngx` keeps
/// ours), the first card is NVIDIA's and Streamline's files are
/// there ([`find_runtime`]; the interposer's signature is checked by
/// [`init`] as ever), with 2 back buffers unless `LARP_SL_BUFFERS` says
/// otherwise ([`buffers`]). Anything that fails after that leaves our NGX
/// path, as with the backend asked for.
fn default_switch() -> bool {
    larp_core::switch::on("LARP_SL_DEFAULT")
}

/// The backend with the default: the variable's when it names one, else
/// Streamline where the settings ask for it or the default applies.
fn chosen_with_default(env: Option<bool>, asked: bool, default_applies: bool) -> bool {
    env.unwrap_or(asked || default_applies)
}

/// NVIDIA's PCI vendor id.
const NVIDIA: u32 = 0x10de;

/// FAVELA: asks for the Streamline backend (true) or ours (false), from the
/// settings (`frame_generation_backend`). Taken when the host device is made;
/// asked later, at the next start, or (with [`live_switch`]) at the next
/// present ([`swap_due`]).
pub fn ask_backend(streamline: bool) {
    ASK_BACKEND.store(streamline, Release);
    if DECIDED.get().is_some() {
        LIVE_WANT.store(if streamline { LIVE_STREAMLINE } else { LIVE_NGX }, Release);
    }
}

/// FAVELA (13/12): `LARP_FG_BACKEND_LIVE=1` (off by default): the backend
/// changes while the game runs. Streamline is loaded and given the device at
/// the start whichever backend the settings name ([`preload`]: an NVIDIA card
/// and Streamline's files there), and a change of `frame_generation_backend`
/// makes the swap chain again at the next present, through Streamline's
/// factory proxy or without it (`crate::host`, [`swap_due`]). Off, nothing
/// of this runs and the backend is the start's, as before.
pub fn live_switch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::on("LARP_FG_BACKEND_LIVE"))
}

/// A change of the backend after the host device was made ([`ask_backend`]):
/// none, ours, Streamline.
static LIVE_WANT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(LIVE_NONE);
const LIVE_NONE: u8 = 0;
const LIVE_NGX: u8 = 1;
const LIVE_STREAMLINE: u8 = 2;

/// FAVELA (13/12): with [`live_switch`] and ours chosen at the start:
/// Streamline loaded all the same, for a change later (an NVIDIA card and
/// Streamline's files there). Decided once, at the host device's making;
/// false without the switch (nothing is looked at then).
pub(crate) fn preload() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !live_switch() || backend_streamline() {
            return false;
        }
        // FAVELA (14/12): XeSS-FG asked for: its swap chain is the run's
        // (`crate::xefg`), so Streamline stays out (no change to it later).
        if crate::xefg::backend_asked() {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_FG_BACKEND_LIVE=1: Streamline is not loaded: XeSS-FG is the backend asked for (its swap chain is \
                 the run's)"
            );
            return false;
        }
        let nvidia = first_card().is_some_and(|desc| desc.VendorId == NVIDIA);
        let files = nvidia && find_runtime().inspect_err(|missing| tracing::info!(target: "larp_gpu::host", "LARP_FG_BACKEND_LIVE=1: Streamline is not loaded: {missing}; the backend changes at the next start")).is_ok();
        if files {
            tracing::info!(
                target: "larp_gpu::host",
                "frame generation: Streamline loaded at the start with the ngx backend, for a change while the game runs \
                 (LARP_FG_BACKEND_LIVE=1); its swap chain is made only when frame_generation_backend = streamline"
            );
        } else if !nvidia {
            tracing::info!(target: "larp_gpu::host", "LARP_FG_BACKEND_LIVE=1: the first card is not NVIDIA's; Streamline is not loaded");
        }
        files
    })
}

/// FAVELA (13/12): the backend as asked now: the start's, or with
/// [`live_switch`] the last change since (`LARP_FG_BACKEND` fixes it: the
/// menu changes nothing then).
fn streamline_now() -> bool {
    backend_now(DECIDED.get().copied().unwrap_or(false), live_switch(), LIVE_WANT.load(Acquire))
}

/// [`streamline_now`] of the start's backend, the switch and the last change.
fn backend_now(start: bool, switch: bool, want: u8) -> bool {
    match want {
        _ if !switch => start,
        LIVE_NGX => false,
        LIVE_STREAMLINE => true,
        _ => start,
    }
}

/// FAVELA (13/12): whether the backend changes while the game runs in this
/// run ([`live_switch`] and Streamline given the device; before the device is
/// made, the switch alone): the settings take `frame_generation_backend` at
/// once then (`larp_hle::settings`), else at the next start.
pub fn backend_live() -> bool {
    live_switch() && (DECIDED.get().is_none() || (INITIALIZED.load(Acquire) && FG_READY.load(Acquire)))
}

/// The swap chain made now is to be Streamline's proxy: the device was
/// handed over, and (with [`live_switch`]) Streamline is the backend asked
/// for now. Without the switch, as before: whenever the device was handed over.
pub(crate) fn wants_proxy() -> bool {
    FG_READY.load(Acquire) && (!live_switch() || streamline_now())
}

/// FAVELA (13/12): with [`live_switch`], whether the swap chain (Streamline's
/// proxy where `proxied`) is to be made again for the backend asked now; the
/// caller (`crate::host`'s present) lets it go between two presents and makes
/// the other. Never without the switch.
pub(crate) fn swap_due(proxied: bool) -> bool {
    live_switch() && due(INITIALIZED.load(Acquire) && FG_READY.load(Acquire), streamline_now(), proxied)
}

/// [`swap_due`] with the switch on: Streamline in and given the device, the
/// backend asked now, and whether the swap chain is its proxy.
fn due(streamline_in: bool, streamline_now: bool, proxied: bool) -> bool {
    streamline_in && streamline_now != proxied
}

/// FAVELA (13/12): the swap chain was made without Streamline's proxy (ours
/// asked for, [`swap_due`]): DLSS-G is not on its presents.
pub(crate) fn swap_chain_native() {
    SWAP_CHAIN_PROXIED.store(false, Release);
}

/// FAVELA: for the settings menu: how the backend stands against what was
/// asked; empty when this run has what was asked.
pub fn backend_status() -> String {
    if backend_live() && DECIDED.get().is_some() {
        // (Taken at the next present: what the menu says of it is Streamline's own status.)
        return match (streamline_now(), WHY_NOT.get()) {
            (true, Some(why)) => larp_core::i18n::format("status.sl_not_in", &[why]),
            _ => String::new(),
        };
    }
    let asked = beside_xess(ASK_BACKEND.load(Acquire), crate::xefg::backend_asked()) || DEFAULTED.load(Acquire);
    match DECIDED.get() {
        Some(&run) if run != asked => larp_core::i18n::text("status.taken_next_start").to_owned(),
        Some(&true) => match WHY_NOT.get() {
            Some(why) => larp_core::i18n::format("status.sl_not_in", &[why]),
            None if !live() => larp_core::i18n::text("status.sl_not_in_log").to_owned(),
            None => String::new(),
        },
        _ => String::new(),
    }
}

/// Whether DLSS frame generation goes through Streamline in this run: the
/// choice is made at the first call (the host device's making) and kept.
pub fn backend_streamline() -> bool {
    *DECIDED.get_or_init(|| {
        let env = backend_word(std::env::var_os("LARP_FG_BACKEND").as_deref());
        // FAVELA (14/12): XeSS-FG asked for (its backend, or the generator
        // XeSS, a file edited by hand with both lines apart): Streamline
        // stays out, one path only.
        let asked = beside_xess(ASK_BACKEND.load(Acquire), crate::xefg::backend_asked());
        let on = chosen(env, asked);
        // FAVELA: `LARP_SL_DEFAULT=1` (not the default yet): Streamline on
        // NVIDIA where its files are there and the variable named none (the
        // settings' ngx is their default, not told apart: it gives way).
        let defaulted = !on
            && env.is_none()
            && !crate::xefg::backend_asked()
            && default_switch()
            && first_card().is_some_and(|desc| desc.VendorId == NVIDIA)
            && find_runtime().inspect_err(|missing| tracing::info!("LARP_SL_DEFAULT=1: Streamline stays out: {missing}")).is_ok();
        let on = chosen_with_default(env, asked, defaulted);
        if defaulted {
            DEFAULTED.store(true, Release);
            tracing::info!(
                "frame generation: Streamline backend by default (LARP_SL_DEFAULT=1: NVIDIA card, Streamline's files there), \
                 2 back buffers unless LARP_SL_BUFFERS says otherwise"
            );
        } else if on {
            tracing::info!(
                from = if env.is_some() { "LARP_FG_BACKEND" } else { "frame_generation_backend" },
                "frame generation: Streamline backend asked for"
            );
        }
        on
    })
}

/// FAVELA (14/12): the settings' Streamline (`asked`) counts only while
/// XeSS-FG is not asked for (`xess`): Intel's swap chain is then the run's.
fn beside_xess(asked: bool, xess: bool) -> bool {
    asked && !xess
}

/// The backend: the variable's when it names one, else the settings'.
fn chosen(env: Option<bool>, asked: bool) -> bool {
    env.unwrap_or(asked)
}

/// `LARP_FG_BACKEND`: `Some(true)` for Streamline (`streamline`, `sl`, `1`),
/// `Some(false)` for ours (`ngx`, `0`), `None` unset or another word
/// (warned). FAVELA: the settings read the variable with this too
/// (`larp_hle::settings`), so both say the same of it.
pub fn backend_word(value: Option<&std::ffi::OsStr>) -> Option<bool> {
    let value = value?.to_str()?.trim().to_ascii_lowercase();
    match value.as_str() {
        "streamline" | "sl" | "1" => Some(true),
        // (FAVELA 14/12: XeSS-FG's words, `crate::xefg::backend_word`: not Streamline)
        "ngx" | "0" | "xess" | "xefg" | "2" => Some(false),
        "" => None,
        other => {
            tracing::warn!("LARP_FG_BACKEND={other} is not ngx, streamline, sl, xess, 0, 1 or 2; not used");
            None
        }
    }
}

/// The backend was chosen and this run took it (the choice is not frozen
/// by the call). FAVELA (13/12): with [`live_switch`], the backend asked now.
fn chosen_streamline() -> bool {
    streamline_now()
}

struct Library(windows_sys::Win32::Foundation::HMODULE);

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: this owns the reference LoadLibraryExW took.
        unsafe { windows_sys::Win32::Foundation::FreeLibrary(self.0) };
    }
}

// SAFETY: a module handle.
unsafe impl Send for Library {}
// SAFETY: as above.
unsafe impl Sync for Library {}

struct Sl {
    _library: Library,
    init: abi::SlInit,
    /// FAVELA: `slShutdown`, at the title's exit ([`shutdown`]) and where
    /// the run gives Streamline up after `slInit`.
    shutdown: abi::SlShutdown,

    is_feature_supported: abi::SlIsFeatureSupported,
    set_tag_for_frame: abi::SlSetTagForFrame,
    get_feature_requirements: abi::SlGetFeatureRequirements,
    get_feature_version: abi::SlGetFeatureVersion,
    upgrade_interface: abi::SlUpgradeInterface,
    set_constants: abi::SlSetConstants,
    get_native_interface: abi::SlGetNativeInterface,
    get_feature_function: abi::SlGetFeatureFunction,
    get_new_frame_token: abi::SlGetNewFrameToken,
    set_d3d_device: abi::SlSetD3DDevice,
}

static SL: OnceLock<Sl> = OnceLock::new();
/// FAVELA: `slInit` succeeded and `slShutdown` was not called yet.
static INITIALIZED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Functions {
    dlssg_set_options: Option<abi::SlDlssgSetOptions>,
    dlssg_get_state: Option<abi::SlDlssgGetState>,
    reflex_set_options: Option<abi::SlReflexSetOptions>,
    reflex_sleep: Option<abi::SlReflexSleep>,
    pcl_set_marker: Option<abi::SlPclSetMarker>,
}

static FUNCTIONS: OnceLock<Functions> = OnceLock::new();
/// slInit said DLSS-G and Reflex are supported on this adapter.
static SUPPORTED: AtomicBool = AtomicBool::new(false);
/// The device was handed over and the functions found.
static FG_READY: AtomicBool = AtomicBool::new(false);
static REFLEX_READY: AtomicBool = AtomicBool::new(false);
/// Our swap chain is Streamline's proxy.
static SWAP_CHAIN_PROXIED: AtomicBool = AtomicBool::new(false);
/// Why Streamline is not in, for the menu's status.
static WHY_NOT: OnceLock<String> = OnceLock::new();
/// The card Streamline's support was checked on ([`default_adapter`]).
static CHECKED_ON: OnceLock<windows::Win32::Foundation::LUID> = OnceLock::new();

struct Proxies {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Proxies {}
// SAFETY: as above.
unsafe impl Sync for Proxies {}

static PROXIES: OnceLock<Proxies> = OnceLock::new();

/// Frame generation through Streamline can run: device and swap chain are
/// its proxies.
pub(crate) fn live() -> bool {
    FG_READY.load(Acquire) && SWAP_CHAIN_PROXIED.load(Acquire)
}

/// The device was handed to Streamline for frame generation (its swap chain
/// is made through it when the presenter is made). FAVELA (13/12): the
/// host asks [`wants_proxy`] now; kept for the tests.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn ready() -> bool {
    FG_READY.load(Acquire)
}

/// Reflex goes through Streamline ([`crate::reflex`]).
pub(crate) fn reflex_ready() -> bool {
    REFLEX_READY.load(Acquire)
}

/// For a log line of `crate::dlssfg`: why Streamline is not in this run.
pub(crate) fn why_not_line() -> String {
    if !chosen_streamline() {
        return "frame_generation_backend is not streamline".to_owned();
    }
    match WHY_NOT.get() {
        Some(why) => why.clone(),
        None => "it did not come in; see the Streamline lines above".to_owned(),
    }
}

/// The back buffers of a swap chain Streamline owns. FAVELA: 2 where
/// Streamline came in by [`default_switch`] and `LARP_SL_BUFFERS` says
/// nothing (vodka v0.5.2: pacing restored with two on an RTX 5090, 4K, DLSS
/// Quality); kept once the backend is decided.
pub(crate) fn buffers() -> u32 {
    static N: OnceLock<u32> = OnceLock::new();
    if let Some(&n) = N.get() {
        return n;
    }
    let n = buffer_count(
        std::env::var("LARP_SL_BUFFERS").ok().and_then(|v| v.trim().parse::<u32>().ok()),
        DEFAULTED.load(Acquire),
    );
    if DECIDED.get().is_some() {
        let _ = N.set(n);
    }
    n
}

/// FAVELA: the back buffers for a `LARP_SL_BUFFERS` of `asked` (2..8 taken),
/// where Streamline came in by default or not.
fn buffer_count(asked: Option<u32>, defaulted: bool) -> u32 {
    asked.filter(|n| (2..=8).contains(n)).unwrap_or(if defaulted { 2 } else { 4 })
}

/// FAVELA (22/12, the owner's map, `LARP_SL_FG_RESUME_MS`): how long the
/// frames must have come with their depth and motion vectors, one after the
/// other, before DLSS-G is turned on again after an off of a moment (a menu,
/// the map, a load). Coming back from the map the title gives a few frames
/// with inputs, one without, and then goes on: generation came on for 0.1 s,
/// off and on again within the second, while DLSS dropped its history, and the
/// player felt the jolt (83 offs in the owner's run of 21/12). 300 ms unless
/// said, at most 5 s; 0: on at the first frame with inputs, as before. Off is
/// at once as ever. Read once.
fn resume_wait() -> Duration {
    static WAIT: OnceLock<Duration> = OnceLock::new();
    *WAIT.get_or_init(|| {
        let asked = std::env::var("LARP_SL_FG_RESUME_MS").ok();
        let ms = resume_ms(asked.as_deref());
        if ms == 0 {
            tracing::info!(
                target: "larp_gpu::host",
                "Streamline: LARP_SL_FG_RESUME_MS=0: DLSS Frame Generation back on at the first frame with inputs (as before)"
            );
        } else {
            tracing::info!(
                target: "larp_gpu::host",
                ms,
                "Streamline: DLSS Frame Generation comes back on only after this long of frames with inputs one after \
                 the other (LARP_SL_FG_RESUME_MS, 0 turns it off); off is at once as ever"
            );
        }
        Duration::from_millis(ms)
    })
}

/// `LARP_SL_RESET_ON_HITCH=1` (off by default, read once): DLSS-G drops its
/// history at a present that comes long after the one before ([`History`]).
/// Ported from skuza-oss/vodka 0.9.0 (a73b329), which has it from
/// larp-more-better v0.8.0 (b72e757d06); GPL-3.0-or-later.
fn reset_on_hitch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_SL_RESET_ON_HITCH");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "Streamline: LARP_SL_RESET_ON_HITCH=1: DLSS Frame Generation drops its history at a frame that comes \
                 over 100 ms, or over three usual intervals, after the one before"
            );
        }
        on
    })
}

/// When the last frame with inputs came, and the usual time between two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct History {
    at: Option<Instant>,
    usual: Option<Duration>,
}

impl History {
    /// A frame with inputs came at `now`: whether it is too long after the one
    /// before for a picture between the two. The usual interval begins again
    /// then, so that a frame rate that stays lower resets once.
    fn hitch(&mut self, now: Instant) -> bool {
        let Some(at) = self.at.replace(now) else { return false };
        let interval = now.saturating_duration_since(at);
        if interval > Duration::from_millis(100) || self.usual.is_some_and(|usual| interval > usual * 3) {
            self.usual = None;
            return true;
        }
        if !interval.is_zero() {
            self.usual = Some(self.usual.map_or(interval, |usual| (usual * 7 + interval) / 8));
        }
        false
    }

    /// [`History::hitch`] now where [`reset_on_hitch`]; said now and then.
    fn hitch_now(&mut self) -> bool {
        static RESETS: AtomicU64 = AtomicU64::new(0);
        if !reset_on_hitch() || !self.hitch(Instant::now()) {
            return false;
        }
        let resets = RESETS.fetch_add(1, Relaxed) + 1;
        if resets.is_power_of_two() {
            tracing::info!(
                target: "larp_gpu::host",
                resets,
                "Streamline: DLSS Frame Generation's history dropped after a hitch (LARP_SL_RESET_ON_HITCH)"
            );
        }
        true
    }
}

/// FAVELA: the milliseconds of [`resume_wait`] for a `LARP_SL_FG_RESUME_MS`
/// of `asked`: 300 where it is unset or not a number, at most 5000.
fn resume_ms(asked: Option<&str>) -> u64 {
    asked.and_then(|v| v.trim().parse::<u64>().ok()).map_or(RESUME_MS, |ms| ms.min(5000))
}

const RESUME_MS: u64 = 300;

/// FAVELA (22/12): the run of frames with inputs behind [`resume_wait`].
#[derive(Default)]
struct Resume {
    /// When the run of frames with inputs going on began; `None` after a
    /// frame without them.
    since: Option<Instant>,
    /// Whether this run got as far as the wait (said once a run).
    reached: bool,
    /// The runs since the last one that did, which ended before the wait:
    /// each was an on and an off of DLSS-G before.
    short: u32,
}

impl Resume {
    /// Whether DLSS-G may be on at the present of `now`, whose frame came
    /// with its inputs or not (`tagged`): only once the frames have had them
    /// for `wait` without a break. A frame without them ends the run.
    fn ready(&mut self, tagged: bool, now: Instant, wait: Duration) -> bool {
        if !tagged {
            if self.since.take().is_some() && !std::mem::take(&mut self.reached) {
                self.short += 1;
            }
            return false;
        }
        let since = *self.since.get_or_insert(now);
        let ready = now.saturating_duration_since(since) >= wait;
        if ready && !std::mem::replace(&mut self.reached, true) {
            let short = std::mem::take(&mut self.short);
            if !wait.is_zero() {
                tracing::info!(
                    target: "larp_gpu::host",
                    ms = wait.as_millis() as u64,
                    short_runs = short,
                    "Streamline: frames with inputs for the whole wait: DLSS Frame Generation may come back on \
                     (LARP_SL_FG_RESUME_MS; short_runs: runs of frames with inputs that ended before it, each an on \
                     and an off before)"
                );
            }
        }
        ready
    }
}

/// FAVELA: an on/off switch of the environment with a default where it is
/// unset (`larp_core::switch` words where it is set).
fn switch_or(name: &str, default: bool) -> bool {
    if std::env::var_os(name).is_some() { larp_core::switch::on(name) } else { default }
}

/// FAVELA (halo test, 12/12): `LARP_SL_TAG_NOW=1`: the frame's depth and
/// motion vectors (and the colour without the interface, [`hudless_on`])
/// are tagged `eOnlyValidNow` on the present's own list, which Streamline
/// copies them on before the present (vodka's `tag`, v0.5.2, GPL-3.0),
/// instead of `eValidUntilPresent` without a list, where DLSS-G reads our
/// copies when it runs. Off unless set. Read once.
pub(crate) fn tag_now() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch_or("LARP_SL_TAG_NOW", false);
        if on {
            tracing::info!("Streamline: inputs tagged eOnlyValidNow on the present's list, copied there by Streamline (LARP_SL_TAG_NOW=1)");
        }
        on
    })
}

/// FAVELA (halo test, 12/12): `LARP_SL_HUDLESS=1`, with [`tag_now`]: the
/// colour without the title's interface (`crate::hudless`) is tagged as
/// DLSS-G's `kBufferTypeHUDLessColor`, so the interface is left out of what
/// it moves. Off unless set. Read once.
pub(crate) fn hudless_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch_or("LARP_SL_HUDLESS", false);
        if on && !tag_now() {
            tracing::warn!("Streamline: LARP_SL_HUDLESS=1 needs LARP_SL_TAG_NOW=1; the colour without the interface is not tagged");
        } else if on {
            tracing::info!("Streamline: the colour without the interface is tagged for DLSS-G (LARP_SL_HUDLESS=1)");
        }
        on && tag_now()
    })
}

/// FAVELA: the colour without the interface is captured for Streamline's
/// frame generation (`crate::hudless::wanted`): it runs, generation is asked
/// for, and [`hudless_on`].
#[inline]
pub(crate) fn wants_hudless() -> bool {
    // FAVELA: or while something of ours is on screen and the UI layer is
    // delivered with it (`crate::uilayer`), which needs it.
    live() && crate::dlssfg::asked_any() && (hudless_on() || crate::uilayer::engaged())
}

/// FAVELA: the UI layer of this present (`LARP_SL_UI_LAYER`, `crate::uilayer`):
/// whether it is asked for (the title's inputs are then tagged on the
/// present's list and the colour without the interface goes with it, as
/// `LARP_SL_TAG_NOW=1` and `LARP_SL_HUDLESS=1` do, without setting them), and
/// its texture where it was recorded.
#[derive(Clone, Copy)]
pub(crate) struct Ui<'a> {
    pub asked: bool,
    pub texture: Option<&'a ID3D12Resource>,
}

impl Ui<'_> {
    pub(crate) const NONE: Ui<'static> = Ui { asked: false, texture: None };
}

/// The UI layer was tagged at the frame being presented ([`tag_frame`]).
static LAYER_NOW: AtomicBool = AtomicBool::new(false);
/// A layer was tagged before and not taken back since: the frame that has
/// none says so (a null tag) once.
static LAYER_TOLD: AtomicBool = AtomicBool::new(false);
/// Frames with the layer in the run that is on now, for the proof lines.
static LAYER_RUN: AtomicU64 = AtomicU64::new(0);

/// FAVELA (halo test, 12/12): `LARP_SL_NEED_CAMERA=1`: a frame whose camera
/// was not read is not generated to (null tags, DLSS-G off for it, as vodka
/// does), instead of given identity transforms and a camera at the origin.
/// Off unless set. Read once.
fn need_camera() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch_or("LARP_SL_NEED_CAMERA", false);
        if on {
            tracing::info!("Streamline: frames without the title's camera are not generated to (LARP_SL_NEED_CAMERA=1)");
        }
        on
    })
}

/// FAVELA (halo test, 12/12): `LARP_SL_RING_ALL=1`: the input copies of
/// `crate::dlssfg` come from its ring on every list, not only on compute
/// lists. Off unless set. Read once.
pub(crate) fn ring_all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch_or("LARP_SL_RING_ALL", false);
        if on {
            tracing::info!("Streamline: the input copies come from the ring on every list (LARP_SL_RING_ALL=1)");
        }
        on
    })
}

/// FAVELA (halo test, 12/12): `sl::Constants::motionVectorsInvalidValue`:
/// Streamline's default (`INVALID_FLOAT`), as vodka went back to in v0.5.2;
/// `LARP_SL_MVEC_INVALID_ZERO=1`: 0.0, as before. Read once.
pub(crate) fn mvec_invalid_value() -> f32 {
    static V: OnceLock<f32> = OnceLock::new();
    *V.get_or_init(|| {
        let zero = switch_or("LARP_SL_MVEC_INVALID_ZERO", false);
        if zero {
            tracing::info!("Streamline: motion vectors' invalid value 0.0, as before (LARP_SL_MVEC_INVALID_ZERO=1)");
        }
        invalid_value(zero)
    })
}

fn invalid_value(zero: bool) -> f32 {
    if zero { 0.0 } else { abi::INVALID_FLOAT }
}

/// FAVELA: frames given to Streamline without the title's camera.
static NO_CAMERA_FRAMES: AtomicU64 = AtomicU64::new(0);

/// Port of larpcity/larp#4409 (chrisohearn), GPL-3.0: the input copies
/// tagged at earlier presents ([`State::kept`]) are kept for the swap
/// chain's depth plus two presents in flight ([`kept_limit`]), and one let
/// go of waits for the host's submissions sent by then to finish
/// (`crate::host::retire_submitted`) instead of being dropped on the spot.
/// `LARP_SL_KEPT_RETIRE=0`: as before, the last four, dropped at once.
/// Read once.
pub(crate) fn kept_retire() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let off = std::env::var("LARP_SL_KEPT_RETIRE").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no"));
        if off {
            tracing::info!("Streamline: LARP_SL_KEPT_RETIRE=0, the last four input copies kept and dropped at once (as before)");
        }
        !off
    })
}

/// Port of larpcity/larp#4409 (chrisohearn), GPL-3.0: how many earlier
/// presents' input copies are kept: the swap chain's depth plus two frames
/// in flight (4 with `LARP_SL_BUFFERS=2`, as the fixed 4 before; 6 with
/// the default 4 buffers).
fn kept_limit(swapchain_buffers: u32) -> usize {
    (swapchain_buffers as usize).saturating_add(2)
}

/// The kept window in use ([`kept_retire`] on: [`kept_limit`] of
/// [`buffers`]; off: 4, as before).
fn kept_most() -> usize {
    if kept_retire() { kept_limit(buffers()) } else { 4 }
}

/// FAVELA: the most pairs of input copies `crate::dlssfg`'s ring for
/// Streamline may hold: the kept window, the pair of the present now and of
/// the dispatch submitted after it, and two still waiting for their
/// submissions to finish after being let go of (never below the 6 there
/// were). Past it the ring writes over a pair still held, so it must cover
/// the window.
pub(crate) fn input_pairs_most() -> usize {
    if kept_retire() { (kept_most() + 4).max(6) } else { 6 }
}

/// The folder Streamline is loaded from: `LARP_STREAMLINE_DIR`, else the
/// first of the usual places that holds the interposer.
pub fn dir() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("LARP_STREAMLINE_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v));
    }
    usual_dirs().into_iter().find(|d| d.join(INTERPOSER).is_file())
}

/// The usual places of Streamline's folder, in the order they are tried.
/// FAVELA: `LARP_DLSS_PATH` first: the launcher's folder of the DLSS the
/// player chose (its `nvngx_dlss.dll` and `nvngx_dlssg.dll` beside the
/// package's `sl.*`), the folder `crate::ngxfiles` picks too. After
/// `<exe>\streamline`, NGX would find the package's DLSS-G first.
fn usual_dirs() -> Vec<PathBuf> {
    let dlss = std::env::var_os("LARP_DLSS_PATH").filter(|v| !v.is_empty()).map(PathBuf::from);
    ordered_dirs(dlss, exe_dir())
}

/// FAVELA: [`usual_dirs`] of a `LARP_DLSS_PATH` and of the exe's folder.
fn ordered_dirs(dlss_path: Option<PathBuf>, exe_dir: Option<PathBuf>) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = dlss_path.into_iter().collect();
    if let Some(exe_dir) = exe_dir {
        candidates.push(exe_dir.join("streamline"));
        candidates.push(exe_dir.join("dlss"));
    }
    candidates
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf))
}

/// What Streamline loads from its folder for frame generation, besides the
/// interposer: the plugins of the features [`init`] asks for.
const PLUGINS: [&str; 4] = ["sl.common.dll", "sl.dlss_g.dll", "sl.reflex.dll", "sl.pcl.dll"];

/// A file of Streamline's that is not there, and the folders it was looked
/// for in (larpcity/larp #4191).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingFile {
    pub file: &'static str,
    pub searched: Vec<PathBuf>,
}

impl std::fmt::Display for MissingFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let searched: Vec<String> = self.searched.iter().map(|p| p.display().to_string()).collect();
        write!(f, "no {} (looked in {})", self.file, if searched.is_empty() { "nothing".to_owned() } else { searched.join(", ") })
    }
}

/// The folder [`dir`] gives if the interposer and every plugin of frame
/// generation are in it, else the first file missing. Nothing is loaded or
/// verified here: [`init`] does both.
pub fn find_runtime() -> Result<PathBuf, MissingFile> {
    let Some(dir) = dir().filter(|d| d.join(INTERPOSER).is_file()) else {
        let searched = match std::env::var_os("LARP_STREAMLINE_DIR").filter(|v| !v.is_empty()) {
            Some(v) => vec![PathBuf::from(v)],
            None => usual_dirs(),
        };
        return Err(MissingFile { file: INTERPOSER, searched });
    };
    match PLUGINS.iter().find(|file| !dir.join(file).is_file()) {
        Some(&file) => Err(MissingFile { file, searched: vec![dir] }),
        None => Ok(dir),
    }
}

/// FAVELA: which folder's `nvngx_dlssg.dll` NGX finds first (it is given
/// Streamline's folder first): the launcher's DLSS-G or the package's.
fn log_dlssg_folder(dir: &Path, dlss_dir: Option<&Path>) {
    const DLSSG: &str = "nvngx_dlssg.dll";
    match [Some(dir), dlss_dir].into_iter().flatten().find(|d| d.join(DLSSG).is_file()) {
        Some(d) => tracing::info!(folder = %d.display(), "Streamline: {DLSSG} is taken from this folder (the first given that has it)"),
        None => tracing::warn!(folder = %dir.display(), "Streamline: no {DLSSG} beside Streamline or in DLSS's folder"),
    }
}

/// Loads Streamline and asks for DLSS-G, Reflex and PCL; call once, before
/// the host device is made, and only with [`backend_streamline`] (the
/// caller checks; this checks again). Fails soft: logged, and the plain
/// present stays.
pub(crate) fn init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // (FAVELA: or loaded for a change while the game runs, [`preload`].)
        if !backend_streamline() && !preload() {
            return;
        }
        match load_and_init() {
            Ok(()) => {}
            Err(why) => {
                tracing::warn!("Streamline frame generation (frame_generation_backend = streamline): {why}; larp's own present stays");
                let _ = WHY_NOT.set(why);
            }
        }
    });
}

fn load_and_init() -> Result<(), String> {
    let dir = find_runtime().map_err(|missing| missing.to_string())?;
    let path = std::path::absolute(dir.join(INTERPOSER)).map_err(|e| e.to_string())?;
    if std::env::var("LARP_STREAMLINE_VERIFY").is_ok_and(|v| v.trim() == "0") {
        tracing::warn!("Streamline: the interposer's signature is not checked (LARP_STREAMLINE_VERIFY=0)");
    } else {
        verify_signature(&path)?;
    }
    let loaded = load(&path)?;
    let _ = SL.set(loaded);
    let sl = SL.get().ok_or("Streamline was loaded twice")?;
    let dlss_dir = model_folder().filter(|d| d.is_dir());
    // Streamline starts NGX ahead of `crate::dlss`, with this list; the
    // folders of our own init, which comes second, seem not to be taken (the
    // model was refused with 0xBAD0000B in every run with Streamline and made
    // without it). So DLSS 5's goes in this list too, last, and only where it
    // runs: not asked for, the list is what it was.
    let model = crate::nr_final::folder();
    if model.is_some() {
        // (Not which: it may be another program's of the player's.)
        tracing::info!(target: "larp_gpu::host", "Streamline: NGX is given DLSS 5's folder too, last");
    }
    let search_dirs = plugin_search_paths(&dir, dlss_dir.as_deref(), model);
    log_dlssg_folder(&dir, dlss_dir.as_deref());
    let wide_dirs: Vec<Vec<u16>> = search_dirs.iter().map(|p| wide(p)).collect();
    let paths: Vec<*const u16> = wide_dirs.iter().map(|w| w.as_ptr()).collect();
    let log_dir = std::env::var_os("LARP_STREAMLINE_LOG").filter(|v| !v.is_empty() && v != "0").map(PathBuf::from);
    let log_wide = log_dir.as_deref().map(wide);
    let features = [abi::FEATURE_DLSS_G, abi::FEATURE_REFLEX, abi::FEATURE_PCL];
    let preferences = abi::Preferences {
        base: abi::BaseStructure::new(abi::PREFERENCES, 1),
        show_console: false,
        log_level: if log_dir.is_some() { abi::LOG_VERBOSE } else { abi::LOG_DEFAULT },
        paths_to_plugins: paths.as_ptr(),
        num_paths_to_plugins: paths.len() as u32,
        path_to_logs_and_data: log_wide.as_ref().map_or(std::ptr::null(), |w| w.as_ptr()),
        allocate_callback: std::ptr::null(),
        release_callback: std::ptr::null(),
        log_message_callback: Some(log_message),
        // No downloads (OTA): only what is in the folder runs.
        flags: abi::DISABLE_CL_STATE_TRACKING
            | abi::DISABLE_DEBUG_TEXT
            | abi::USE_MANUAL_HOOKING
            | abi::USE_DXGI_FACTORY_PROXY
            | abi::USE_FRAME_BASED_RESOURCE_TAGGING,
        features_to_load: features.as_ptr(),
        num_features_to_load: features.len() as u32,
        application_id: 0,
        engine: abi::ENGINE_CUSTOM,
        engine_version: ENGINE_VERSION.as_ptr(),
        project_id: PROJECT_ID.as_ptr(),
        render_api: abi::RENDER_API_D3D12,
    };
    // SAFETY: a filled preferences structure; the library copies what it keeps.
    let code = unsafe { (sl.init)(&preferences, abi::SDK_VERSION) };
    if code != 0 {
        return Err(format!("slInit failed: {} ({code})", abi::result_name(code)));
    }
    INITIALIZED.store(true, Release);
    // FAVELA: given up after slInit: Streamline is shut down (the guide's
    // manual hooking, 3.0), not left loaded beside our NGX path.
    let checked = checked_after_init(sl, &path);
    if checked.is_err() && INITIALIZED.swap(false, AcqRel) {
        // SAFETY: after a successful slInit, before any device was given.
        let code = unsafe { (sl.shutdown)() };
        tracing::info!(code, result = abi::result_name(code), "Streamline: shut down (it stays out of this run)");
    }
    checked
}

/// What is checked after a successful `slInit`: the card, its support of
/// DLSS-G and Reflex, and the driver for NVIDIA's dynamic.
fn checked_after_init(sl: &Sl, path: &Path) -> Result<(), String> {
    let adapter = default_adapter();
    let luid = adapter.as_ref().map(|a| a.1);
    if let Some(luid) = luid {
        let _ = CHECKED_ON.set(luid);
    }
    let supported = |feature: u32, name: &str| -> bool {
        let Some(luid) = luid else { return false };
        let info = abi::AdapterInfo {
            base: abi::BaseStructure::new(abi::ADAPTER_INFO, 1),
            device_luid: std::ptr::from_ref(&luid).cast(),
            device_luid_size: size_of_val(&luid) as u32,
            vk_physical_device: std::ptr::null_mut(),
        };
        // SAFETY: an adapter description that lives through the call.
        let code = unsafe { (sl.is_feature_supported)(feature, &info) };
        let needs = requirements(sl, feature).map_or_else(|| "?".to_owned(), |r| describe(&r));
        if code == abi::RESULT_OK {
            tracing::info!(requirements = needs, "Streamline: {name} is supported on this GPU");
            true
        } else {
            tracing::warn!(requirements = needs, "Streamline: {name} is not supported here: {} ({code})", abi::result_name(code));
            false
        }
    };
    let framegen = supported(abi::FEATURE_DLSS_G, "DLSS Frame Generation");
    let reflex = supported(abi::FEATURE_REFLEX, "Reflex");
    tracing::info!(
        library = %path.display(),
        adapter = adapter.as_ref().map_or("?", |a| a.0.as_str()),
        framegen,
        reflex,
        "Streamline loaded (manual hooking, no downloads)"
    );
    if !(framegen && reflex) {
        return Err("DLSS Frame Generation or Reflex is not supported on this adapter (see above)".into());
    }
    // FAVELA: NVIDIA's dynamic asked for at the start with a driver that
    // has none: Streamline stays out, and ours runs on the NGX path.
    let driver = requirements(sl, abi::FEATURE_DLSS_G).map(|r| r.driver_version_detected);
    if crate::dlssfg::nvidia_dynamic_asked()
        && let Some(driver) = driver
        && dynamic_driver(driver) == Some(false)
    {
        return Err(format!(
            "the driver ({driver}) is older than {}.{}, which NVIDIA's Dynamic Multi Frame Generation needs \
             (frame_generation = dynamic_nvidia); our own dynamic frame generation runs instead",
            DYNAMIC_DRIVER.0, DYNAMIC_DRIVER.1
        ));
    }
    SUPPORTED.store(true, Release);
    Ok(())
}

/// FAVELA: whether a driver of this version has NVIDIA's Dynamic Multi
/// Frame Generation (595.41 or later); `None` where Streamline did not say
/// (0.0.0): `bIsDynamicMFGSupported` decides then.
fn dynamic_driver(version: abi::Version) -> Option<bool> {
    if version == abi::Version::default() {
        return None;
    }
    Some((version.major, version.minor) >= DYNAMIC_DRIVER)
}

/// The folder of DLSS's models NGX is given ([`crate::ngxfiles::picked`]),
/// else `<exe>\dlss`: Streamline passes it on to NGX too (#1080).
fn model_folder() -> Option<PathBuf> {
    crate::ngxfiles::picked().folder.clone().or_else(|| exe_dir().map(|d| d.join("dlss")))
}

fn requirements(sl: &Sl, feature: u32) -> Option<abi::FeatureRequirements> {
    // SAFETY: plain data; pointers null, counts zero.
    let mut r: abi::FeatureRequirements = unsafe { std::mem::zeroed() };
    r.base = abi::BaseStructure::new(abi::FEATURE_REQUIREMENTS, 2);
    // SAFETY: a structure to fill.
    if unsafe { (sl.get_feature_requirements)(feature, &mut r) } != 0 {
        return None;
    }
    Some(r)
}

fn describe(r: &abi::FeatureRequirements) -> String {
    format!(
        "OS {} (needs {}), driver {} (needs {}){}{}",
        r.os_version_detected,
        r.os_version_required,
        r.driver_version_detected,
        r.driver_version_required,
        if r.flags & abi::REQUIRES_HARDWARE_SCHEDULING != 0 { ", hardware GPU scheduling" } else { "" },
        if r.flags & abi::REQUIRES_VSYNC_OFF != 0 { ", v-sync off" } else { "" },
    )
}

/// The card the host device is made on first (`host::create_host_device`):
/// the first hardware card of DXGI's high-performance order, else DXGI's
/// first card. On a hybrid laptop DXGI's first card is often the integrated
/// GPU, which Streamline was asked about before (larpcity/larp #617).
fn default_adapter() -> Option<(String, windows::Win32::Foundation::LUID)> {
    let desc = first_card()?;
    let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
    Some((String::from_utf16_lossy(&desc.Description[..len]), desc.AdapterLuid))
}

/// FAVELA: the description of [`default_adapter`]'s card (also for its
/// vendor, [`default_switch`]).
fn first_card() -> Option<DXGI_ADAPTER_DESC1> {
    // The card `create_host_device` tries first (`crate::cardpick`). One without a description
    // is tried there too; it has no LUID to check here.
    if let Some(card) = crate::cardpick::cards().first() {
        return card.desc;
    }
    // SAFETY: plain factory and adapter queries.
    unsafe {
        CreateDXGIFactory1::<IDXGIFactory1>()
            .ok()?
            .EnumAdapters1(0)
            .ok()?
            .GetDesc1()
            .ok()
    }
}

/// Port of larpcity/larp#4409 (chrisohearn), GPL-3.0: Streamline's line
/// at every present under Wine, whose dxvk-nvapi lacks
/// `NvAPI_D3D_SetReflexSync`.
fn is_wine_rsync_mfg_noise(text: &str) -> bool {
    text.contains("setDynamicMFGParams failed")
}

unsafe extern "C" fn log_message(kind: u32, message: *const c_char) {
    if message.is_null() {
        return;
    }
    // SAFETY: a NUL-terminated message for the call.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    let text = crate::nr_final::for_the_log(text.trim_end());
    let text = &*text;
    // (Every plugin in the folder that was not asked for says so.)
    if text.contains("since it is was not requested by the host") {
        return;
    }
    // Port of larpcity/larp#4409 (chrisohearn), GPL-3.0: under Wine,
    // dxvk-nvapi has no `NvAPI_D3D_SetReflexSync` and Streamline says so at
    // every present; said once, it no longer uses up the bound below and
    // hides the errors after it.
    if is_wine_rsync_mfg_noise(text) && crate::host::on_wine() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                target: "streamline",
                "{text} (said once: Wine's dxvk-nvapi has no NvAPI_D3D_SetReflexSync)"
            );
        });
        return;
    }
    static SAID: AtomicU64 = AtomicU64::new(0);
    match kind {
        abi::LOG_ERROR | abi::LOG_WARN => {
            // A bound: Streamline repeats itself every frame when unhappy.
            let n = SAID.fetch_add(1, Relaxed);
            if n < 200 || n.is_multiple_of(1000) {
                if kind == abi::LOG_ERROR {
                    tracing::error!(target: "streamline", "{text}");
                } else {
                    tracing::warn!(target: "streamline", "{text}");
                }
            }
        }
        _ => tracing::debug!(target: "streamline", "{text}"),
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Plugin and NGX feature search folders passed to `slInit`: Streamline's own
/// folder always comes first (so Streamline loads its plugins from there),
/// followed by the DLSS model folder when distinct. Streamline's `sl.common`
/// forwards all `paths_to_plugins` entries to
/// `NVSDK_NGX_FeatureCommonInfo::PathListInfo` on `slSetD3DDevice`, so
/// omitting the DLSS folder makes the layer's later NGX DLSS Super Resolution
/// init fail with `0xBAD00004` (`FeatureNotFound`) unless `nvngx_dlss.dll`
/// is duplicated into `<exe>\streamline` (larpcity/larp #1080).
fn plugin_search_paths(streamline_dir: &Path, dlss_dir: Option<&Path>, model: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in [Some(streamline_dir), dlss_dir, model].into_iter().flatten() {
        let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        if !dirs.iter().any(|d| same_path(d, &dir)) {
            dirs.push(dir);
        }
    }
    dirs
}

fn same_path(a: &Path, b: &Path) -> bool {
    if let (Ok(ca), Ok(cb)) = (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        return ca == cb;
    }
    let norm = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

/// The interposer is NVIDIA's, by its Authenticode signature.
fn verify_signature(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::Security::WinTrust::*;
    let file = wide(path);
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: file.as_ptr(),
        hFile: std::ptr::null_mut(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: filled structures that live through both calls.
    let code = unsafe { WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast()) };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: as above; closes the state the first call opened.
    unsafe { WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast()) };
    if code == 0 {
        Ok(())
    } else {
        Err(format!(
            "{} is not validly signed ({:#x}; LARP_STREAMLINE_VERIFY=0 skips the check)",
            path.display(),
            code as u32
        ))
    }
}

fn load(path: &Path) -> Result<Sl, String> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    let file = wide(path);
    // Its own folder and System32 only, never the current folder.
    // SAFETY: a NUL-terminated full path.
    let module =
        unsafe { LoadLibraryExW(file.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return Err(format!("{INTERPOSER} did not load ({})", std::io::Error::last_os_error()));
    }
    let library = Library(module);
    let find = |name: &CStr| {
        // SAFETY: a loaded module and a NUL-terminated name.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }
            .map(|f| f as *const c_void)
            .ok_or_else(|| format!("{INTERPOSER} has no {}", name.to_string_lossy()))
    };
    macro_rules! get {
        ($name:literal, $t:ty) => {
            // SAFETY: the export of that name has the header's signature.
            unsafe { std::mem::transmute::<*const c_void, $t>(find($name)?) }
        };
    }
    Ok(Sl {
        init: get!(c"slInit", abi::SlInit),
        shutdown: get!(c"slShutdown", abi::SlShutdown),

        is_feature_supported: get!(c"slIsFeatureSupported", abi::SlIsFeatureSupported),
        set_tag_for_frame: get!(c"slSetTagForFrame", abi::SlSetTagForFrame),
        get_feature_requirements: get!(c"slGetFeatureRequirements", abi::SlGetFeatureRequirements),
        get_feature_version: get!(c"slGetFeatureVersion", abi::SlGetFeatureVersion),
        upgrade_interface: get!(c"slUpgradeInterface", abi::SlUpgradeInterface),
        set_constants: get!(c"slSetConstants", abi::SlSetConstants),
        get_native_interface: get!(c"slGetNativeInterface", abi::SlGetNativeInterface),
        get_feature_function: get!(c"slGetFeatureFunction", abi::SlGetFeatureFunction),
        get_new_frame_token: get!(c"slGetNewFrameToken", abi::SlGetNewFrameToken),
        set_d3d_device: get!(c"slSetD3DDevice", abi::SlSetD3DDevice),
        _library: library,
    })
}

fn log_version(sl: &Sl, feature: u32, name: &str) {
    let mut version = abi::FeatureVersion {
        base: abi::BaseStructure::new(abi::FEATURE_VERSION, 1),
        version_sl: abi::Version::default(),
        version_ngx: abi::Version::default(),
    };
    // SAFETY: a structure to fill.
    let code = unsafe { (sl.get_feature_version)(feature, &mut version) };
    if code == 0 {
        tracing::info!(streamline = %version.version_sl, ngx = %version.version_ngx, "Streamline: {name} loaded");
    }
}

/// Why Streamline stays out: the host device was made on another card than
/// its support was checked on (that card could not make the device the
/// layer needs, and `create_host_device` went on to the next one).
fn another_card(
    checked: Option<windows::Win32::Foundation::LUID>,
    made: windows::Win32::Foundation::LUID,
) -> Option<String> {
    let checked = checked?;
    (checked != made)
        .then(|| "the device was made on a different card from the one checked".to_owned())
}

#[cfg(test)]
mod card_tests {
    use super::another_card;
    use windows::Win32::Foundation::LUID;

    fn luid(low: u32) -> LUID {
        LUID {
            LowPart: low,
            HighPart: 0,
        }
    }

    /// #617: checked on the integrated GPU, device made on the dedicated one.
    #[test]
    fn streamline_stays_out_when_the_device_is_on_another_card() {
        assert_eq!(another_card(Some(luid(1)), luid(1)), None);
        assert_eq!(another_card(None, luid(1)), None);
        assert!(
            another_card(Some(luid(2)), luid(1)).is_some_and(|why| why.contains("different card"))
        );
    }
}

/// The host device is made: it is handed to Streamline, and the direct
/// queue is made through Streamline's device proxy. The native queue behind
/// that proxy is returned for the host's own submissions (the swap chain is
/// made on the proxy, [`swap_chain_factory`]); `None`: the host makes its
/// queue as before.
pub(crate) fn device_made(device: &ID3D12Device) -> Option<ID3D12CommandQueue> {
    if !SUPPORTED.load(Acquire) {
        return None;
    }
    // SAFETY: a plain query of the device.
    let made = unsafe { device.GetAdapterLuid() };
    if let Some(why) = another_card(CHECKED_ON.get().copied(), made) {
        SUPPORTED.store(false, Release);
        tracing::warn!("Streamline frame generation: {why}; larp's own present stays");
        let _ = WHY_NOT.set(why);
        return None;
    }
    let sl = SL.get()?;
    // SAFETY: the native device.
    let code = unsafe { (sl.set_d3d_device)(device.as_raw()) };
    if code != 0 {
        tracing::warn!("Streamline: slSetD3DDevice failed: {} ({code}); frame generation through it stays off", abi::result_name(code));
        let _ = WHY_NOT.set(format!("slSetD3DDevice failed: {}", abi::result_name(code)));
        return None;
    }
    let function = |feature: u32, name: &CStr| -> Option<*mut c_void> {
        let mut f = std::ptr::null_mut();
        // SAFETY: a NUL-terminated name and an out pointer.
        let code = unsafe { (sl.get_feature_function)(feature, name.as_ptr(), &mut f) };
        if code != 0 || f.is_null() {
            tracing::warn!("Streamline: no {} ({}, {code})", name.to_string_lossy(), abi::result_name(code));
            return None;
        }
        Some(f)
    };
    macro_rules! f {
        ($feature:expr, $name:literal, $t:ty) => {
            // SAFETY: the function of that name has the header's signature.
            function($feature, $name).map(|f| unsafe { std::mem::transmute::<*mut c_void, $t>(f) })
        };
    }
    let functions = Functions {
        dlssg_set_options: f!(abi::FEATURE_DLSS_G, c"slDLSSGSetOptions", abi::SlDlssgSetOptions),
        dlssg_get_state: f!(abi::FEATURE_DLSS_G, c"slDLSSGGetState", abi::SlDlssgGetState),
        reflex_set_options: f!(abi::FEATURE_REFLEX, c"slReflexSetOptions", abi::SlReflexSetOptions),
        reflex_sleep: f!(abi::FEATURE_REFLEX, c"slReflexSleep", abi::SlReflexSleep),
        pcl_set_marker: f!(abi::FEATURE_PCL, c"slPCLSetMarker", abi::SlPclSetMarker),
    };
    log_version(sl, abi::FEATURE_DLSS_G, "DLSS Frame Generation");
    log_version(sl, abi::FEATURE_REFLEX, "Reflex");
    let reflex = functions.reflex_set_options.is_some() && functions.reflex_sleep.is_some() && functions.pcl_set_marker.is_some();
    let have = reflex && functions.dlssg_set_options.is_some() && functions.dlssg_get_state.is_some();
    let _ = FUNCTIONS.set(functions);
    REFLEX_READY.store(reflex, Release);
    let queue = if have { proxied_queue(sl, device) } else { None };
    FG_READY.store(queue.is_some(), Release);
    if queue.is_none() {
        tracing::warn!("Streamline: DLSS Frame Generation stays off: the device hand-over did not complete");
        let _ = WHY_NOT.set("the device hand-over did not complete (see the log)".to_owned());
    }
    queue
}

fn proxied_queue(sl: &Sl, device: &ID3D12Device) -> Option<ID3D12CommandQueue> {
    let mut raw = device.as_raw();
    // SAFETY: an owned reference of ours; on success `raw` is a new proxy
    // that holds its own reference to the device.
    let code = unsafe { (sl.upgrade_interface)(&mut raw) };
    if code != 0 || raw.is_null() || raw == device.as_raw() {
        tracing::warn!("Streamline: the device was not upgraded: {} ({code})", abi::result_name(code));
        return None;
    }
    // SAFETY: the proxy's one reference, now ours.
    let proxy_device = unsafe { ID3D12Device::from_raw(raw) };
    let (proxy_queue, native) = queue_pair(sl, &proxy_device, D3D12_COMMAND_QUEUE_PRIORITY_NORMAL)?;
    tracing::info!("Streamline: the direct queue was made through the device proxy (frame generation)");
    let _ = PROXIES.set(Proxies { device: proxy_device, queue: proxy_queue });
    Some(native)
}

/// A direct queue made through Streamline's device proxy, and the native one
/// behind it.
fn queue_pair(sl: &Sl, proxy_device: &ID3D12Device, priority: D3D12_COMMAND_QUEUE_PRIORITY) -> Option<(ID3D12CommandQueue, ID3D12CommandQueue)> {
    let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, Priority: priority.0, ..Default::default() };
    // SAFETY: plain queue creation through the proxy.
    let proxy_queue: ID3D12CommandQueue = match unsafe { proxy_device.CreateCommandQueue(&desc) } {
        Ok(q) => q,
        Err(e) => {
            tracing::warn!(error = %e, "Streamline: no queue from the device proxy");
            return None;
        }
    };
    let mut native = std::ptr::null_mut();
    // SAFETY: a proxy queue; the native one comes back with a reference.
    let code = unsafe { (sl.get_native_interface)(proxy_queue.as_raw(), &mut native) };
    if code != 0 || native.is_null() {
        tracing::warn!("Streamline: no native queue behind the proxy: {} ({code})", abi::result_name(code));
        return None;
    }
    // SAFETY: the reference slGetNativeInterface added.
    let native = unsafe { ID3D12CommandQueue::from_raw(native) };
    Some((proxy_queue, native))
}

/// FAVELA (19/12, `LARP_SL_PRESENT_QUEUE=1`, `crate::presentqueue`): the proxy
/// of a second direct queue, for the swap chain to present on in place of the
/// graphics queue's proxy, with [`crate::presentqueue::make_streamline`] made
/// around the native one. Of high priority: all it runs is one copy and the
/// present, which the next frame's lists are not to stand before. `None`
/// where not asked for or not made (the graphics queue's proxy, as before).
pub(crate) fn present_queue(device: &ID3D12Device) -> Option<ID3D12CommandQueue> {
    static PAIR: OnceLock<Option<(ID3D12CommandQueue, ID3D12CommandQueue)>> = OnceLock::new();
    if !crate::presentqueue::streamline_wanted() || !wants_proxy() {
        return None;
    }
    let made = PAIR.get_or_init(|| queue_pair(SL.get()?, &PROXIES.get()?.device, D3D12_COMMAND_QUEUE_PRIORITY_HIGH));
    let (proxy, native) = made.as_ref()?;
    crate::presentqueue::make_streamline(device, native).map(|_| proxy.clone())
}

/// Streamline's proxy of `factory` and its proxy of the direct queue, for
/// the swap chain; `None` where frame generation through it is not ready.
pub(crate) fn swap_chain_factory(factory: &IDXGIFactory2) -> Option<(IDXGIFactory2, ID3D12CommandQueue)> {
    // (FAVELA: with `LARP_FG_BACKEND_LIVE=1` and ours asked for now, none:
    // the swap chain is made without the proxy, [`wants_proxy`].)
    if !wants_proxy() {
        return None;
    }
    let sl = SL.get()?;
    let queue = PROXIES.get()?.queue.clone();
    let mut raw = factory.as_raw();
    // SAFETY: as for the device: a new proxy with its own reference.
    let code = unsafe { (sl.upgrade_interface)(&mut raw) };
    if code != 0 || raw.is_null() || raw == factory.as_raw() {
        tracing::warn!("Streamline: the DXGI factory was not upgraded: {} ({code})", abi::result_name(code));
        FG_READY.store(false, Release);
        return None;
    }
    // SAFETY: the proxy's reference, now ours.
    Some((unsafe { IDXGIFactory2::from_raw(raw) }, queue))
}

pub(crate) fn swap_chain_made(proxied: bool, error: Option<&windows::core::Error>) {
    SWAP_CHAIN_PROXIED.store(proxied, Release);
    if proxied {
        tracing::info!(buffers = buffers(), "Streamline: our swap chain is Streamline's proxy; DLSS Frame Generation runs on its presents");
    } else {
        FG_READY.store(false, Release);
        tracing::warn!(
            error = error.map(|e| e.to_string()).unwrap_or_default(),
            "Streamline: the swap chain could not be made through the proxy; made as before, frame generation off"
        );
    }
}

fn frame_token(sl: &Sl, index: u32) -> Option<*mut abi::FrameToken> {
    let mut token = std::ptr::null_mut();
    // SAFETY: an out pointer and an index.
    let code = unsafe { (sl.get_new_frame_token)(&mut token, &index) };
    (code == 0 && !token.is_null()).then_some(token)
}

/// Frame numbers given to Streamline are 32-bit and never 0.
fn index(frame: u64) -> u32 {
    (frame as u32).max(1)
}

// Reflex through Streamline, for `crate::reflex` (same frame numbers, same
// marker kinds: SL's PCL markers are NVAPI's).

/// `slReflexSetOptions`: 0 off, 1 low latency, 2 with boost. The SL result.
pub(crate) fn reflex_set(mode: u32) -> i32 {
    let Some(set) = FUNCTIONS.get().and_then(|f| f.reflex_set_options) else { return -1 };
    let options = abi::ReflexOptions {
        base: abi::BaseStructure::new(abi::REFLEX_OPTIONS, 1),
        mode,
        // FAVELA (15/12, for 0.6.18): Reflex's own frame limiter, which
        // NVIDIA's dynamic is made for (the guide's 6.3): the launcher's
        // limit (`LARP_REFLEX_LIMIT_US`), 0 for none.
        frame_limit_us: crate::reflex::frame_limit_us(),
        // FAVELA (20/12): off, unless `LARP_REFLEX_MARKERS_OPTIMIZE=1`.
        use_markers_to_optimize: crate::reflex::markers_optimize(),
        virtual_key: 0,
        id_thread: 0,
    };
    // SAFETY: filled options.
    unsafe { set(&options) }
}

/// `slReflexSleep` for frame `frame`.
pub(crate) fn reflex_sleep(frame: u64) -> i32 {
    let (Some(sl), Some(sleep)) = (SL.get(), FUNCTIONS.get().and_then(|f| f.reflex_sleep)) else { return -1 };
    let Some(token) = frame_token(sl, index(frame)) else { return -1 };
    // SAFETY: a live frame token.
    unsafe { sleep(token) }
}

/// `slPCLSetMarker` of `kind` (NVAPI's numbering) for frame `frame`.
pub(crate) fn pcl_marker(frame: u64, kind: u32) -> i32 {
    let (Some(sl), Some(marker)) = (SL.get(), FUNCTIONS.get().and_then(|f| f.pcl_set_marker)) else { return -1 };
    let Some(token) = frame_token(sl, index(frame)) else { return -1 };
    // SAFETY: a live frame token.
    unsafe { marker(kind, token) }
}

// Frame generation at the present.

/// FAVELA: what frame generation through Streamline is asked to do
/// (`crate::dlssfg::sl_want`, from the layer's `frame_generation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Want {
    Off,
    /// 1 to 5 frames generated to each of the title's (2x to 6x), within
    /// what the card gives (`numFramesToGenerateMax`).
    Fixed(u32),
    /// Our dynamic frame generation chooses the count (`dynamic`).
    DynamicOurs,
    /// NVIDIA's (`dynamic_nvidia`): `DLSSGMode::eDynamic` toward a target in
    /// frames a second, 0 the monitor's refresh.
    DynamicNvidia { target_fps: u32 },
}

/// FAVELA: what DLSS-G is given for a [`Want`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct Choice {
    /// `abi::DLSSG_OFF`, `DLSSG_ON` or `DLSSG_DYNAMIC`.
    mode: u32,
    /// Frames generated to each (0 off; with eDynamic the most, which it
    /// ignores).
    generated: u32,
    /// eDynamic's target, frames a second (0.0 the monitor's refresh).
    target: f32,
}

impl Choice {
    const OFF: Choice = Choice { mode: abi::DLSSG_OFF, generated: 0, target: 0.0 };
}

/// FAVELA: what DLSS-G is given for `want`, where the card generates at most
/// `most` to each and `dynamic` says whether its eDynamic is there
/// (`bIsDynamicMFGSupported`); `ours` gives our dynamic frame generation's
/// count, asked only where it chooses.
fn choose(want: Want, dynamic: bool, most: u32, ours: impl FnOnce() -> u32) -> Choice {
    let most = most.max(1);
    match want {
        Want::Off => Choice::OFF,
        Want::Fixed(n) => Choice { mode: abi::DLSSG_ON, generated: n.clamp(1, most), target: 0.0 },
        Want::DynamicNvidia { target_fps } if dynamic => {
            Choice { mode: abi::DLSSG_DYNAMIC, generated: most, target: target_fps as f32 }
        }
        Want::DynamicNvidia { .. } | Want::DynamicOurs => Choice { mode: abi::DLSSG_ON, generated: ours().clamp(1, most), target: 0.0 },
    }
}

/// FAVELA: where DLSS-G was given fewer than the fixed count asked for (the
/// card's most, `numFramesToGenerateMax`, or less after a step down), the
/// frames shown to each of the title's it stops at; `None` otherwise.
fn held_at(want: Want, given: Choice) -> Option<u32> {
    match want {
        Want::Fixed(n) if given.mode == abi::DLSSG_ON && n > given.generated => Some(given.generated + 1),
        _ => None,
    }
}

#[derive(Default)]
struct State {
    /// What DLSS-G was last given (mode off: not generating).
    given: Option<Choice>,
    /// FAVELA: whether user interface recomposition was on in it (only while
    /// the UI layer is delivered).
    recomposed: bool,
    /// The most the card generates natively, as DLSS-G reported (0 not asked yet).
    native_most: u32,
    /// The most to ask for (lower after a step down).
    most: u32,
    /// DLSS-G said it has NVIDIA's Dynamic Multi Frame Generation; false
    /// also after it refused eDynamic.
    dynamic: bool,
    /// FAVELA: DLSS-G refused eDynamic: not taken again in this run, even
    /// where `bIsDynamicMFGSupported` says it is there.
    dynamic_refused: bool,
    /// FAVELA: DLSS-G's status while it was on, where it is not ok (it
    /// generates nothing then: the guide's 14.3): off until [`State::fail_until`]
    /// presents, or until the size, the format or what is asked changes.
    fail_status: u32,
    fail_until: u64,
    /// FAVELA: what was asked at the last present.
    last_want: Option<Want>,
    /// FAVELA: DLSS-G was last turned off keeping its resources
    /// (`DLSSG_RETAIN_RESOURCES_WHEN_OFF`: a menu, a load, a frame without
    /// inputs); the player's off lets them go.
    retained: bool,
    /// FAVELA (30/12, [`rested`]): the presents in a row DLSS-G was off and not
    /// asked for, and the last submission sent at the first of them.
    rests: u32,
    behind: u64,
    /// The input copies tagged last: kept until a later present.
    kept: Vec<Box<dyn std::any::Any + Send>>,
    /// Render, motion-vector and output sizes of the last usable present.
    previous_sizes: Option<[[u32; 2]; 3]>,
    /// The time between the presents with inputs (`LARP_SL_RESET_ON_HITCH`).
    history: History,
    /// FAVELA (22/12): the frames with inputs before DLSS-G comes back on.
    resume: Resume,
    /// FAVELA: with [`tag_now`], what [`tag_on_list`] did for the present
    /// under way, for its [`before_present`].
    pending: Option<Pending>,
}

/// FAVELA: a frame tagged on the present's list ([`tag_on_list`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pending {
    /// Its Reflex frame number.
    frame: u64,
    tagged: bool,
    /// Render, motion-vector and output sizes, where it had inputs.
    sizes: Option<[[u32; 2]; 3]>,
}

/// FAVELA: what [`before_present`] takes of a [`Pending`] for frame
/// `frame`: whether it was tagged and its sizes; nothing tagged where the
/// pending one is of another frame or there is none.
fn pending_for(pending: Option<Pending>, frame: u64) -> (bool, Option<[[u32; 2]; 3]>) {
    match pending {
        Some(p) if p.frame == frame => (p.tagged, p.sizes),
        _ => (false, None),
    }
}

/// `D3D12_RESOURCE_STATE_COPY_DEST`: the state of rest of the colour
/// without the interface (`crate::hudless`).
const HUDLESS_STATE: u32 = 0x400;

/// Sets frame `token`'s constants for the inputs `f` and tags them: on
/// `list`, which runs before the present, `eOnlyValidNow` (Streamline
/// copies them there), else `eValidUntilPresent` without a list. With
/// `hudless` (a texture of the back buffer's `size`), the colour without
/// the interface too. Whether both took.
#[allow(clippy::too_many_arguments)]
fn tag_frame(
    sl: &Sl,
    token: *mut abi::FrameToken,
    viewport: &abi::ViewportHandle,
    f: &crate::dlssfg::ForStreamline,
    sizes_changed: bool,
    size: [u32; 2],
    list: Option<&ID3D12GraphicsCommandList>,
    hudless: Option<&ID3D12Resource>,
    ui: Ui<'_>,
) -> bool {
    if f.camera_missing() {
        let n = NO_CAMERA_FRAMES.fetch_add(1, Relaxed) + 1;
        if n == 1 || n.is_multiple_of(600) {
            tracing::info!(
                frames = n,
                generated = !need_camera(),
                "Streamline: frames without the title's camera so far (identity transforms; LARP_SL_NEED_CAMERA=1 \
                 does not generate to them)"
            );
        }
        if need_camera() {
            return false;
        }
    }
    // FAVELA (13/12): where the picture is in the back buffer: the title's
    // cinema bars (`LARP_FG_BARS=1`, with the depth, motion vectors and camera
    // of that part) inside the window's bars (port of larpcity/larp#5190), or
    // none (`crate::bars::for_streamline`).
    let (back, crop, hud_part) = crate::bars::for_streamline(size, f.render, f.vectors_size);
    let back = back.or_else(|| BACK_TAGGED.load(Relaxed).then_some(crate::bars::Rect::whole(size)));
    let back_changed = {
        let mut last = LAST_BACK.lock().unwrap_or_else(|e| e.into_inner());
        let changed = *last != back;
        *last = back;
        changed
    };
    let mut constants = f.constants(sizes_changed || back_changed);
    if let Some(crop) = &crop {
        constants = cropped(constants, crop, f.vectors_size);
    }
    // SAFETY: constants for this frame and viewport.
    let code = unsafe { (sl.set_constants)(&constants, token, viewport) };
    if code != 0 {
        once!(warn, "Streamline: slSetConstants: {} ({code})", abi::result_name(code));
        return false;
    }
    let lifecycle = if list.is_some() { abi::ONLY_VALID_NOW } else { abi::VALID_UNTIL_PRESENT };
    let mut depth = abi::Resource::texture(f.depth.as_raw(), INPUT_STATE);
    let mut vectors = abi::Resource::texture(f.vectors.as_raw(), INPUT_STATE);
    let mut hud = hudless.map(|t| abi::Resource::texture(t.as_raw(), HUDLESS_STATE));
    // FAVELA: our interface alone, premultiplied colour and alpha, only with
    // the colour without the interface (the guide's 5.1: they are blended
    // back together); in the state the colour without the interface rests in.
    let mut layer = ui.texture.filter(|_| hud.is_some()).map(|t| abi::Resource::texture(t.as_raw(), HUDLESS_STATE));
    let (depth_extent, vectors_extent) = match &crop {
        Some(c) => (extent(c.depth), extent(c.vectors)),
        None => (abi::Extent::sized(f.render), abi::Extent::sized(f.vectors_size)),
    };
    // The colour without the interface has the back buffer's subrect too
    // (the DLSS-G guide, 5.1) where it is laid out as the back buffer (the
    // title's bars without the window's); else the whole texture, as before.
    let hud_extent = hud_part.map_or(abi::Extent::sized(size), extent);
    let mut tags = vec![
        abi::ResourceTag::new(&mut depth, abi::BUFFER_DEPTH, lifecycle, depth_extent),
        abi::ResourceTag::new(&mut vectors, abi::BUFFER_MOTION_VECTORS, lifecycle, vectors_extent),
    ];
    match hud.as_mut() {
        Some(hud) => tags.push(abi::ResourceTag::new(hud, abi::BUFFER_HUDLESS_COLOR, lifecycle, hud_extent)),
        // A frame without it: none, not an earlier frame's.
        None if hudless_on() || ui.asked => tags.push(abi::ResourceTag::new(
            std::ptr::null_mut(),
            abi::BUFFER_HUDLESS_COLOR,
            abi::VALID_UNTIL_PRESENT,
            abi::Extent::sized(size),
        )),
        None => {}
    }
    let layer_tagged = layer.is_some();
    match layer.as_mut() {
        Some(layer) => tags.push(abi::ResourceTag::new(layer, abi::BUFFER_UI_COLOR_AND_ALPHA, lifecycle, hud_extent)),
        // The frame after the last with a layer: none, not that one.
        None if LAYER_TOLD.load(Relaxed) => tags.push(abi::ResourceTag::new(
            std::ptr::null_mut(),
            abi::BUFFER_UI_COLOR_AND_ALPHA,
            abi::VALID_UNTIL_PRESENT,
            abi::Extent::sized(size),
        )),
        None => {}
    }
    // The back buffer with no resource, only its subrect (from
    // larpcity/larp#5190, 8f2fc9392a and e3bf5308, GPL-3.0): once told, told
    // at every frame after, the whole buffer where there are no bars.
    if let Some(back) = back {
        tags.push(abi::ResourceTag::new(std::ptr::null_mut(), abi::BUFFER_BACKBUFFER, abi::VALID_UNTIL_PRESENT, extent(back)));
    }
    let raw_list = list.map_or(std::ptr::null_mut(), |l| l.as_raw());
    // SAFETY: tags of live textures of ours in their state of rest; with a
    // list, an open one of ours that runs before this present, else the
    // lists that wrote them were submitted before this present.
    let code = unsafe { (sl.set_tag_for_frame)(token, viewport, tags.as_ptr(), tags.len() as u32, raw_list) };
    if code != 0 {
        once!(warn, "Streamline: slSetTagForFrame: {} ({code})", abi::result_name(code));
        return false;
    }
    LAYER_NOW.store(layer_tagged, Relaxed);
    LAYER_TOLD.store(layer_tagged, Relaxed);
    say_layer(layer_tagged, size);
    if let Some(back) = back {
        BACK_TAGGED.store(true, Relaxed);
        if back_changed {
            say_back(back, size, crop.as_ref(), f);
        }
    }
    once!(
        info,
        render = ?f.render,
        motion_vectors = ?f.vectors_size,
        back_buffer = ?size,
        camera = f.has_camera(),
        near = constants.camera_near,
        far = constants.camera_far,
        fov = constants.camera_fov,
        depth_inverted = constants.depth_inverted,
        jitter = ?constants.jitter_offset,
        mvec_scale = ?constants.mvec_scale,
        mvec_invalid = constants.motion_vectors_invalid_value,
        lifecycle = if list.is_some() { "eOnlyValidNow on the present's list" } else { "eValidUntilPresent" },
        hudless = hudless.is_some(),
        ui_layer = layer_tagged,
        back_buffer_subrect = ?back,
        "Streamline: the first frame with depth and motion vectors tagged"
    );
    true
}

/// FAVELA (13/12): the back buffer's subrect was told to DLSS-G at least once
/// in this run: it is told at every tagged frame after (the whole buffer
/// without bars), and taken back with the other tags.
static BACK_TAGGED: AtomicBool = AtomicBool::new(false);
/// The subrect told last ([`tag_frame`]): a change starts DLSS-G's history anew.
static LAST_BACK: Mutex<Option<crate::bars::Rect>> = Mutex::new(None);
/// Changes of the subrect told, for the proof line's pace.
static BACK_CHANGES: AtomicU64 = AtomicU64::new(0);

fn extent(r: crate::bars::Rect) -> abi::Extent {
    abi::Extent { top: r.top, left: r.left, width: r.width, height: r.height }
}

/// FAVELA (13/12): Streamline's `constants` made those of the picture inside
/// the title's bars (`crate::bars::Crop`): its clip space, field of view and
/// aspect, and the motion vectors' scale over its extent (Streamline turns
/// the scale into pixels with the extent's size: its DLSS plugin's
/// `mvecScale * renderWidth`, the colour's extent width), for motion
/// vectors of `vectors` pixels.
fn cropped(mut constants: abi::Constants, crop: &crate::bars::Crop, vectors: [u32; 2]) -> abi::Constants {
    constants.camera_view_to_clip = crop.to_clip(&constants.camera_view_to_clip);
    constants.clip_to_camera_view = crop.from_clip(&constants.clip_to_camera_view);
    constants.clip_to_prev_clip = crop.clip_to_clip(&constants.clip_to_prev_clip);
    constants.prev_clip_to_clip = crop.clip_to_clip(&constants.prev_clip_to_clip);
    constants.camera_fov = crop.fov(constants.camera_fov);
    constants.camera_aspect_ratio = crop.aspect(constants.camera_aspect_ratio);
    let part = [crop.vectors.width, crop.vectors.height];
    constants.mvec_scale = [0, 1].map(|i| constants.mvec_scale[i] * vectors[i] as f32 / part[i].max(1) as f32);
    constants
}

/// FAVELA (13/12): the proof line of a subrect told (`larp_gpu::host`): the
/// first twenty changes, then one in a hundred.
fn say_back(back: crate::bars::Rect, size: [u32; 2], crop: Option<&crate::bars::Crop>, f: &crate::dlssfg::ForStreamline) {
    let n = BACK_CHANGES.fetch_add(1, Relaxed) + 1;
    if n > 20 && !n.is_multiple_of(100) {
        return;
    }
    let [w, h] = size;
    match crop {
        Some(c) => tracing::info!(
            target: "larp_gpu::host",
            "Streamline: cinema bars: back buffer subrect {back} of {w}x{h} tagged for DLSS-G, depth {} of {}x{}, motion \
             vectors {} of {}x{} (LARP_FG_BARS=1, change {n})",
            c.depth,
            f.render[0],
            f.render[1],
            c.vectors,
            f.vectors_size[0],
            f.vectors_size[1]
        ),
        None if back == crate::bars::Rect::whole(size) => tracing::info!(
            target: "larp_gpu::host",
            "Streamline: back buffer subrect whole again ({w}x{h}): no bars (change {n})"
        ),
        None => tracing::info!(
            target: "larp_gpu::host",
            "Streamline: the window's bars: back buffer subrect {back} of {w}x{h} tagged for DLSS-G (port of \
             larpcity/larp#5190, LARP_SL_WINDOW_BARS=0 turns it off; change {n})"
        ),
    }
}

/// FAVELA: the proof lines of the UI layer: when a run of frames with it
/// starts, and when it ends with how many frames it had.
fn say_layer(delivered: bool, size: [u32; 2]) {
    if delivered {
        if LAYER_RUN.fetch_add(1, Relaxed) == 0 {
            tracing::info!(
                target: "larp_gpu::host",
                "Streamline: UI layer delivered to DLSS-G (kBufferTypeUIColorAndAlpha, premultiplied colour and alpha, \
                 {}x{}, with the colour without the interface; user interface recomposition on, LARP_SL_UI_LAYER=0 turns it off)",
                size[0],
                size[1]
            );
        }
    } else {
        let frames = LAYER_RUN.swap(0, Relaxed);
        if frames > 0 {
            tracing::info!(target: "larp_gpu::host", frames, "Streamline: UI layer no longer delivered to DLSS-G (nothing of ours on screen, or no colour without the interface)");
        }
    }
}

/// FAVELA (halo test, 12/12), with [`tag_now`]: on `list`, the present's
/// own list (open, its last commands, run before the present of frame
/// `frame` of a back buffer of `size`), the frame's constants are set and
/// its inputs tagged `eOnlyValidNow`, so Streamline copies them there (vodka
/// v0.5.2's `tag`, GPL-3.0). `hudless`: the colour without the interface of
/// this present, tagged where [`hudless_on`] and of the back buffer's size.
/// What the list names comes back, for the caller to hold until the list
/// has run; `None` where this does not run.
pub(crate) fn tag_on_list(
    frame: u64,
    list: &ID3D12GraphicsCommandList,
    size: [u32; 2],
    hudless: Option<crate::hudless::HudlessCopy>,
    ui: Ui<'_>,
) -> Option<Box<dyn std::any::Any + Send>> {
    if !live() || !(tag_now() || ui.asked) {
        return None;
    }
    LAYER_NOW.store(false, Relaxed);
    let sl = SL.get()?;
    let want = crate::dlssfg::sl_want();
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = state.get_or_insert_with(State::default);
    state.pending = None;
    let inputs = crate::dlssfg::for_streamline(want != Want::Off && frame != 0);
    let token = if frame != 0 { frame_token(sl, index(frame)) } else { None };
    if let (Some(f), Some(token)) = (inputs.as_ref(), token) {
        let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
        let sizes = Some([f.render, f.vectors_size, size]);
        let hud = hudless.as_ref().map(|h| &h.texture).filter(|t| {
            // SAFETY: a live texture of ours.
            let desc = unsafe { t.GetDesc() };
            desc.Width == u64::from(size[0]) && desc.Height == size[1]
        });
        // (Before the sizes: every frame with inputs is counted.)
        let hitch = state.history.hitch_now();
        let tagged = tag_frame(sl, token, &viewport, f, hitch || state.previous_sizes != sizes, size, Some(list), hud, ui);
        state.pending = Some(Pending { frame, tagged, sizes });
    }
    Some(Box::new((inputs.map(|f| f.keep), hudless)))
}

impl State {
    fn on(&self) -> bool {
        self.given.is_some_and(|g| g.mode != abi::DLSSG_OFF)
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static FG_PER: AtomicU32 = AtomicU32::new(1);
static FG_STATUS: AtomicU32 = AtomicU32::new(0);
static TAGGED: AtomicU64 = AtomicU64::new(0);
static UNTAGGED: AtomicU64 = AtomicU64::new(0);
static SHOWN: AtomicU64 = AtomicU64::new(0);
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// FAVELA (`LARP_SL_HISTORY_COMMIT`): the present under way has the frame's tags, taken, with
/// generation on.
static GIVEN: AtomicBool = AtomicBool::new(false);

/// The present [`before_present`] was for is over, `ok` if it plainly succeeded: whether its
/// frame is the next one's earlier (`crate::dlssfg::streamline_presented`).
pub(crate) fn settled(ok: bool) {
    let given = GIVEN.swap(false, Relaxed);
    if given && !ok {
        once!(info, "Streamline: a present with generation on did not plainly succeed");
    }
    crate::dlssfg::streamline_presented(given && ok);
}

/// Before the present of frame `frame` (its Reflex number) of a picture of
/// `size` (the back buffer's): the frame's constants and tags, and frame
/// generation switched as the layer's setting asks. Call only on a swap
/// chain that is Streamline's ([`live`]).
pub(crate) fn before_present(frame: u64, size: [u32; 2], ui_asked: bool) {
    if !live() {
        return;
    }
    let (Some(sl), Some(functions)) = (SL.get(), FUNCTIONS.get()) else { return };
    PRESENTS.fetch_add(1, Relaxed);
    GIVEN.store(false, Relaxed);
    let want = crate::dlssfg::sl_want();
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = state.get_or_insert_with(State::default);
    // FAVELA: with `LARP_SL_TAG_NOW=1` the frame's inputs were taken and
    // tagged on the present's list already ([`tag_on_list`]).
    let now = tag_now() || ui_asked;
    let pending = state.pending.take();
    let inputs = if now { None } else { crate::dlssfg::for_streamline(want != Want::Off && frame != 0) };
    let previous_sizes = state.previous_sizes.take();
    if frame == 0 {
        // Reflex is not active: no frame number, no markers, no generation.
        if want != Want::Off {
            once!(warn, "Streamline: a present without a Reflex frame number (Reflex refused?): frame generation needs Reflex");
        }
        state.resume.ready(false, Instant::now(), resume_wait());
        switch(functions, state, false, want, size, false);
        return;
    }
    let Some(token) = frame_token(sl, index(frame)) else {
        once!(warn, frame, "Streamline: no frame token");
        state.resume.ready(false, Instant::now(), resume_wait());
        switch(functions, state, false, want, size, false);
        return;
    };
    let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
    let (tagged, sizes) = if now {
        pending_for(pending, frame)
    } else {
        let sizes = inputs.as_ref().map(|f| [f.render, f.vectors_size, size]);
        let hitch = inputs.is_some() && state.history.hitch_now();
        let tagged =
            inputs.as_ref().is_some_and(|f| tag_frame(sl, token, &viewport, f, hitch || previous_sizes != sizes, size, None, None, Ui::NONE));
        (tagged, sizes)
    };
    if !tagged && state.on() {
        // A menu, load or rejected input invalidates the previous tags.
        // (The colour without the interface only where it is tagged at all;
        // FAVELA: the back buffer's subrect where it was told, larpcity/larp#5190.)
        let tags: Vec<abi::ResourceTag> = [
            Some(abi::BUFFER_DEPTH),
            Some(abi::BUFFER_MOTION_VECTORS),
            (hudless_on() || ui_asked).then_some(abi::BUFFER_HUDLESS_COLOR),
            LAYER_TOLD.swap(false, Relaxed).then_some(abi::BUFFER_UI_COLOR_AND_ALPHA),
            BACK_TAGGED.load(Relaxed).then_some(abi::BUFFER_BACKBUFFER),
        ]
        .into_iter()
        .flatten()
        .map(|kind| abi::ResourceTag::new(std::ptr::null_mut(), kind, abi::VALID_UNTIL_PRESENT, abi::Extent::sized(size)))
        .collect();
        // SAFETY: null tags.
        unsafe { (sl.set_tag_for_frame)(token, &viewport, tags.as_ptr(), tags.len() as u32, std::ptr::null_mut()) };
    }
    if tagged { &TAGGED } else { &UNTAGGED }.fetch_add(1, Relaxed);
    if let Some(f) = inputs {
        state.kept.push(f.keep);
        // Port of larpcity/larp#4409 (chrisohearn), GPL-3.0: a window as
        // deep as the swap chain plus two, and what leaves it waits for the
        // host's submissions sent by now ([`kept_retire`]). FAVELA: not
        // `retire`'s three frames more, as upstream: here a copy let go of
        // is only free to be written again by `crate::dlssfg`'s ring (which
        // holds it too, and every list naming it holds a share of its own),
        // so the GPU having run what was sent by now is what matters, and
        // fewer pairs stay held.
        let most = kept_most();
        while state.kept.len() > most {
            let old = state.kept.remove(0);
            if kept_retire() {
                crate::host::retire_submitted(old);
            }
        }
    }
    // The layer of this frame: user interface recomposition goes with it.
    let layer_now = LAYER_NOW.swap(false, Relaxed) && tagged;
    if !tagged {
        say_layer(false, size);
    }
    // (FAVELA: with LARP_NOTICE_PAUSE=1 alone, not while a notice of ours
    // slides; by default a notice fades in its place instead, `crate::menu::slide`.)
    let waits = crate::menu::notice_moving();
    // FAVELA (22/12, `LARP_SL_FG_RESUME_MS`): back on only after a while of
    // frames with inputs one after the other; a notice's pause is not a frame
    // without inputs, so generation is back at once when it stops sliding,
    // as before.
    let steady = state.resume.ready(tagged, Instant::now(), resume_wait());
    switch(functions, state, tagged && steady && !waits, want, size, layer_now);
    if tagged && state.on() {
        state.previous_sizes = sizes;
        GIVEN.store(true, Relaxed);
    } else {
        // (The next frame's sizes differ from none: a reset already.)
        state.history = History::default();
    }
}

fn switch(functions: &Functions, state: &mut State, on: bool, want: Want, size: [u32; 2], recompose: bool) {
    let Some(set_options) = functions.dlssg_set_options else { return };
    let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
    // FAVELA: a status that is not ok holds DLSS-G off until it is tried
    // again, or until what is asked changes.
    if state.last_want != Some(want) {
        state.last_want = Some(want);
        state.fail_status = 0;
    }
    if state.fail_status != 0 && PRESENTS.load(Relaxed) >= state.fail_until {
        tracing::info!(status = format_args!("{:#x}", state.fail_status), "Streamline: DLSS Frame Generation is tried again");
        state.fail_status = 0;
    }
    let on = on && want != Want::Off && state.fail_status == 0;
    if on && state.native_most == 0 {
        let mut options = abi::DlssgOptions::new(abi::DLSSG_ON);
        options.num_back_buffers = buffers();
        options.color_width = size[0];
        options.color_height = size[1];
        let mut s = abi::DlssgState::default();
        // SAFETY: a structure to fill, options informing the estimate.
        let code = functions.dlssg_get_state.map_or(-1, |get| unsafe { get(&viewport, &mut s, &options) });
        let native_most = if state_answered(code) { s.num_frames_to_generate_max.clamp(1, 5) } else { 1 };
        state.native_most = native_most;
        // FAVELA (13/12): with the unofficial MFG-Unlocker loaded the card's
        // report is not held to (skuza-oss/vodka #198); a count DLSS-G refuses
        // is still stepped down below.
        state.most = crate::extras::most_with_unlocker(native_most).min(5);
        if state.most != native_most {
            tracing::info!(
                reported = native_most,
                most = state.most,
                "Streamline: DLSS Frame Generation: the MFG-Unlocker is loaded; the card's reported most is not held to"
            );
        }
        state.dynamic = state_answered(code) && s.is_dynamic_mfg_supported == abi::TRUE;
        tracing::info!(
            most = state.most,
            dynamic = state.dynamic,
            code,
            "Streamline: DLSS Frame Generation: most frames generated to each on this card, and whether NVIDIA's \
             Dynamic Multi Frame Generation is there (bIsDynamicMFGSupported)"
        );
    }
    if on && matches!(want, Want::DynamicNvidia { .. }) && !state.dynamic {
        once!(
            info,
            "Streamline: NVIDIA's Dynamic Multi Frame Generation is not there (bIsDynamicMFGSupported false: a \
             driver older than 595.41, or a card without multi frame generation); our own dynamic frame generation \
             chooses the count, which DLSS-G generates"
        );
    }
    let wanted = if on {
        // (a fixed count past the card's most: said once, the most given)
        crate::dlssfg::sl_within_most(want, state.most);
        choose(want, state.dynamic, state.most, || crate::dlssfg::sl_follow(state.most))
    } else {
        Choice::OFF
    };
    // FAVELA: user interface recomposition (the guide's 6.6) while the UI
    // layer is delivered with the colour without the interface, else off as
    // always.
    let recompose = recompose && wanted.mode != abi::DLSSG_OFF;
    let given = state.given.unwrap_or(Choice::OFF);
    // FAVELA: the player's off (want Off) lets DLSS-G's resources go (the
    // guide's 6.4); an off of a moment (no inputs, a menu, a load, a status
    // not ok) keeps them for the next on.
    // FAVELA (30/12): not with the call that turns it off, [`rested`].
    let release = want == Want::Off && (!let_go_later() || rested(state, [crate::host::started(), crate::host::finished()]));
    if want != Want::Off {
        state.rests = 0;
    }
    if wanted == given && recompose == state.recomposed && !(release && state.retained && given.mode == abi::DLSSG_OFF) {
        return;
    }
    let try_set = |choice: Choice| -> i32 {
        let mut options = abi::DlssgOptions::new(choice.mode);
        options.num_frames_to_generate = choice.generated.max(1);
        options.dynamic_target_frame_rate = choice.target;
        options.flags = if release { 0 } else { abi::DLSSG_RETAIN_RESOURCES_WHEN_OFF };
        options.num_back_buffers = buffers();
        options.color_width = size[0];
        options.color_height = size[1];
        options.on_error_callback = Some(present_error);
        options.enable_user_interface_recomposition = if recompose { abi::TRUE } else { abi::FALSE };
        // SAFETY: filled options for viewport 0, on the presenting thread.
        unsafe { set_options(&viewport, &options) }
    };
    let ok = |code: i32| code == abi::RESULT_OK || code == abi::RESULT_WARN_OUT_OF_VRAM;
    let code = try_set(wanted);
    tracing::info!(
        mode = mode_name(wanted.mode),
        times = if wanted.mode == abi::DLSSG_ON { wanted.generated + 1 } else { 1 },
        target = wanted.target,
        code,
        result = abi::result_name(code),
        "Streamline: DLSS Frame Generation switched"
    );
    // (`LARP_REFLEX_MIN_QUEUE`: Streamline may have given Reflex a mode of its own with it.)
    crate::reflex::mode_changed();
    if ok(code) {
        state.given = Some(wanted);
        if state.recomposed != recompose {
            tracing::info!(recomposition = recompose, "Streamline: DLSS-G's user interface recomposition {}", if recompose { "on (the UI layer is delivered)" } else { "off" });
        }
        state.recomposed = recompose;
        if wanted.mode == abi::DLSSG_OFF {
            FG_PER.store(1, Relaxed);
            state.retained = !release;
            if release {
                tracing::info!("Streamline: frame generation turned off by the setting; DLSS-G's resources let go (eOff without retaining them)");
            }
        }
        return;
    }
    if wanted.mode == abi::DLSSG_DYNAMIC {
        // Refused: ours from the next present on.
        tracing::warn!(
            code,
            result = abi::result_name(code),
            "Streamline: DLSS-G refused NVIDIA's Dynamic Multi Frame Generation; our own dynamic frame generation \
             chooses the count from the next present"
        );
        state.dynamic = false;
        state.dynamic_refused = true;
        return;
    }
    if wanted.mode == abi::DLSSG_ON && wanted.generated > 1 {
        let mut fallbacks = Vec::with_capacity(2);
        let native = state.native_most.clamp(1, 5);
        if wanted.generated > native {
            fallbacks.push(native);
        }
        let last = fallbacks.last().copied().unwrap_or(wanted.generated);
        if last > 1 {
            fallbacks.push(1);
        }
        for fallback in fallbacks {
            let choice = Choice { generated: fallback, ..wanted };
            let code = try_set(choice);
            tracing::warn!(
                requested_times = wanted.generated + 1,
                fallback_times = fallback + 1,
                code,
                result = abi::result_name(code),
                "Streamline: slDLSSGSetOptions stepped down generated frames"
            );
            if ok(code) {
                state.given = Some(choice);
                state.recomposed = recompose;
                state.most = state.most.min(fallback);
                return;
            }
        }
    }
}

/// FAVELA (30/12): presents DLSS-G stays off for before its resources are let go.
const RESTS: u32 = 8;

/// FAVELA (30/12, `LARP_SL_FG_LET_GO_LATER`, on; read once): the player's off keeps DLSS-G's
/// resources at first, as an off of a moment does, and lets them go some presents later
/// ([`rested`]). Off: with the call that turns it off, as before.
fn let_go_later() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::asked("LARP_SL_FG_LET_GO_LATER") != Some(false))
}

/// Whether DLSS-G's resources may go, asked once at each present that does not ask for it: never at
/// the one that turns it off, whose work the card may still be doing, but [`RESTS`] presents later
/// and once what was `sent` by the first of them is `finished`. Nothing waits here. From leonida's
/// `slfg.rs` (`let_go`, GPL-3.0-or-later).
fn rested(state: &mut State, [sent, finished]: [u64; 2]) -> bool {
    if state.on() {
        state.rests = 0;
        return false;
    }
    if state.rests == 0 {
        state.behind = sent;
    }
    state.rests = state.rests.saturating_add(1);
    state.rests > RESTS && finished >= state.behind
}

fn mode_name(mode: u32) -> &'static str {
    match mode {
        abi::DLSSG_OFF => "off",
        abi::DLSSG_ON => "on",
        abi::DLSSG_AUTO => "auto",
        abi::DLSSG_DYNAMIC => "dynamic (NVIDIA)",
        _ => "?",
    }
}

unsafe extern "C" fn present_error(error: *const i32) {
    // SAFETY: the error for the call.
    let code = unsafe { error.as_ref() }.copied().unwrap_or(0);
    once!(warn, hresult = format_args!("{:#x}", code as u32), "Streamline: DLSS Frame Generation: a present failed");
}

/// Streamline's `eWarnOutOfVRAM`.
const OUT_OF_VRAM: i32 = 39;

/// Whether [`OUT_OF_VRAM`] is an answer on a card with `own` bytes of memory (0: not known).
fn warning_taken(asked: Option<bool>, own: u64) -> bool {
    asked.unwrap_or(own != 0 && own < (20u64 << 30))
}

/// Whether `slDLSSGGetState` answered: `eOk`, or Streamline's `eWarnOutOfVRAM` (39 in its public
/// `sl_result.h`), with which the state is filled all the same on a card whose memory is full.
/// FAVELA (22/12); that 39 is no failure is skuza-oss/vodka 0.9.0's finding
/// (`crates/larp-gpu/src/streamline.rs`), GPL-3.0-or-later. Taken on cards of less than 20 GB, the
/// ones it was seen on being of 8; a larger card (the owner's RTX 5090 has 24) keeps it a failure.
/// `LARP_SL_VRAM_WARNING`: `1` takes it on every card, `0` on none.
fn state_answered(code: i32) -> bool {
    if code != OUT_OF_VRAM {
        return code == 0;
    }
    static TAKEN: OnceLock<bool> = OnceLock::new();
    *TAKEN.get_or_init(|| {
        let own = crate::cardpick::first().map_or(0, |d| d.DedicatedVideoMemory as u64);
        let taken = warning_taken(larp_core::switch::asked("LARP_SL_VRAM_WARNING"), own);
        tracing::warn!(
            target: "larp_gpu::host",
            taken,
            "Streamline: DLSS Frame Generation answers with a warning: the card's memory is full (39, LARP_SL_VRAM_WARNING)"
        );
        taken
    })
}

/// After the present: what DLSS-G says it showed.
pub(crate) fn after_present() {
    if !live() {
        return;
    }
    let Some(get_state) = FUNCTIONS.get().and_then(|f| f.dlssg_get_state) else { return };
    let mut held = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(ours) = held.as_mut().filter(|s| s.on()) else { return };
    let mut state = abi::DlssgState::default();
    let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
    // SAFETY: a structure to fill, no options.
    let code = unsafe { get_state(&viewport, &mut state, std::ptr::null()) };
    if !state_answered(code) {
        return;
    }
    FG_PER.store(state.num_frames_actually_presented.max(1), Relaxed);
    SHOWN.fetch_add(u64::from(state.num_frames_actually_presented), Relaxed);
    crate::overlay::perf::reported_shown(state.num_frames_actually_presented);
    // FAVELA: bIsDynamicMFGSupported was read once, before the first on;
    // where it says so only once DLSS-G is on, eDynamic from the next present.
    if late_dynamic(ours, state.is_dynamic_mfg_supported == abi::TRUE) {
        tracing::info!(
            "Streamline: NVIDIA's Dynamic Multi Frame Generation appeared after the first enable \
             (bIsDynamicMFGSupported); taken from the next present where it is asked for"
        );
    }
    let before = FG_STATUS.swap(state.status, Relaxed);
    if state.status != before {
        tracing::warn!(
            status = format_args!("{:#x}", state.status),
            "Streamline: DLSS Frame Generation status changed (0 ok, 1 output too small, 2 Reflex not seen, 4 HDR format, 8 constants invalid, 16 back buffer index not asked)"
        );
    }
    // FAVELA: not ok: DLSS-G generates nothing, so it goes off and is tried
    // again later (the guide's 14.3).
    if state.status != 0 {
        ours.fail_status = state.status;
        ours.fail_until = PRESENTS.load(Relaxed) + FAIL_RETRY;
        static SAID: AtomicU32 = AtomicU32::new(0);
        if SAID.swap(state.status, Relaxed) != state.status {
            tracing::warn!(
                status = format_args!("{:#x}", state.status),
                reason = fail_reason(state.status),
                "Streamline: DLSS-G generates nothing with this status; off, tried again in {FAIL_RETRY} presents or \
                 when the size, the format or the setting changes"
            );
        }
    }
}

/// FAVELA: presents a status of DLSS-G's that is not ok holds it off for.
const FAIL_RETRY: u64 = 600;

/// FAVELA: eDynamic said to be there after the first on (and not refused):
/// taken. Whether it was.
fn late_dynamic(state: &mut State, supported: bool) -> bool {
    if supported && !state.dynamic && !state.dynamic_refused && state.native_most != 0 {
        state.dynamic = true;
        return true;
    }
    false
}

/// FAVELA: the menu's words for a status of DLSS-G's that is not ok.
fn fail_reason(status: u32) -> String {
    const BITS: [(u32, &str); 5] = [
        (1, "status.sl_fail_small"),
        (2, "status.sl_fail_reflex"),
        (4, "status.sl_fail_hdr"),
        (8, "status.sl_fail_constants"),
        (16, "status.sl_fail_index"),
    ];
    let mut said: Vec<&str> = BITS.iter().filter(|&&(bit, _)| status & bit != 0).map(|&(_, key)| larp_core::i18n::text(key)).collect();
    if said.is_empty() || status & !0x1f != 0 {
        said.push(larp_core::i18n::text("status.sl_fail_other"));
    }
    said.join(", ")
}

/// Before the swap chain's buffers are made again: frame generation off
/// (asked on again at the next present). FAVELA: whether DLSS-G was on: the
/// off takes hold at a present (the guide's 6.0 and 12.0), so the caller
/// presents once before the buffers are made again.
pub(crate) fn resizing() -> bool {
    if !live() {
        return false;
    }
    let Some(set_options) = FUNCTIONS.get().and_then(|f| f.dlssg_set_options) else { return false };
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = state.as_mut() else { return false };
    // Another size or format: a status that was not ok is tried again.
    s.fail_status = 0;
    if !s.on() {
        return false;
    }
    let options = abi::DlssgOptions::new(abi::DLSSG_OFF);
    let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
    // SAFETY: filled options.
    unsafe { set_options(&viewport, &options) };
    s.given = Some(Choice::OFF);
    s.retained = false;
    s.previous_sizes = None;
    FG_PER.store(1, Relaxed);
    true
}

/// FAVELA (13/12, `LARP_FG_BACKEND_LIVE=1`): before Streamline's swap chain
/// (its proxy) is let go for ours (`crate::host`'s present, [`swap_due`]):
/// as [`resizing`], and DLSS-G's resources let go also where they were kept
/// through an off of a moment (`DLSSG_RETAIN_RESOURCES_WHEN_OFF`), and the
/// input copies tagged last let go (behind what was sent so far): ours runs
/// until the backend changes back, and nothing of Streamline's would hold
/// them meanwhile. Whether DLSS-G was given an off (the caller presents once).
pub(crate) fn leaving() -> bool {
    if !live() {
        return false;
    }
    let Some(set_options) = FUNCTIONS.get().and_then(|f| f.dlssg_set_options) else { return false };
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = state.as_mut() else { return false };
    s.fail_status = 0;
    s.previous_sizes = None;
    s.pending = None;
    for old in s.kept.drain(..) {
        crate::host::retire_submitted(old);
    }
    if !s.on() && !s.retained {
        return false;
    }
    let options = abi::DlssgOptions::new(abi::DLSSG_OFF);
    let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
    // SAFETY: filled options.
    unsafe { set_options(&viewport, &options) };
    s.given = Some(Choice::OFF);
    s.retained = false;
    FG_PER.store(1, Relaxed);
    true
}

/// FAVELA: at the title's exit, where Streamline came in: with no present
/// under way, DLSS-G off (taken at one more present), the swap chain (its
/// proxy) let go, and `slShutdown` (the guide's manual hooking, 3.0), once.
/// Nothing in a run without the Streamline backend.
pub fn shutdown() {
    // (FAVELA: whichever backend runs now, where Streamline came in: [`preload`] too.)
    if !INITIALIZED.load(Acquire) {
        return;
    }
    let Some(sl) = SL.get() else { return };
    crate::host::streamline_exit(resizing, || {
        FG_READY.store(false, Release);
        SWAP_CHAIN_PROXIED.store(false, Release);
        REFLEX_READY.store(false, Release);
        if INITIALIZED.swap(false, AcqRel) {
            // SAFETY: after a successful slInit; no present under way and
            // the swap chain let go.
            let code = unsafe { (sl.shutdown)() };
            tracing::info!(code, result = abi::result_name(code), "Streamline: shut down at the title's exit");
        }
    });
}

/// Frames shown for each of the title's, as DLSS-G last said (1: none
/// generated, or Streamline not in).
pub fn shown_per_frame() -> u32 {
    if live() { FG_PER.load(Relaxed) } else { 1 }
}

/// For the layer's menu: what Streamline does, or why it does not; `None`
/// in a run without the Streamline backend.
pub(crate) fn status() -> Option<String> {
    if !chosen_streamline() {
        return None;
    }
    if let Some(why) = WHY_NOT.get() {
        return Some(larp_core::i18n::format("status.sl_not_in", &[why]));
    }
    if !live() {
        return Some(larp_core::i18n::text("status.sl_not_in_log").to_owned());
    }
    let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let given = state.as_ref().and_then(|s| s.given).unwrap_or(Choice::OFF);
    let failing = state.as_ref().map_or(0, |s| s.fail_status);
    let shown = FG_PER.load(Relaxed);
    let mut said = match given.mode {
        // FAVELA: off because DLSS-G's status was not ok.
        _ if failing != 0 => larp_core::i18n::format("status.sl_failed", &[&fail_reason(failing), &format!("{failing:#x}")]),
        abi::DLSSG_DYNAMIC => larp_core::i18n::format(
            "status.sl_dynamic_nvidia",
            &[
                &if given.target > 0.0 {
                    format!("{:.0}", given.target)
                } else {
                    larp_core::i18n::text("menu.choice.monitor").to_owned()
                },
                &shown,
            ],
        ),
        abi::DLSSG_ON => larp_core::i18n::format("status.sl_on", &[&given.generated, &(given.generated + 1), &shown]),
        _ => larp_core::i18n::text("status.sl_off").to_owned(),
    };
    drop(state);
    // FAVELA: a fixed count past what the card gives (5x or 6x on a 4x
    // card): said, as on our own path (`crate::dlssfg::status`).
    if failing == 0
        && let Some(times) = held_at(crate::dlssfg::sl_want(), given)
    {
        said.push(' ');
        said.push_str(&larp_core::i18n::format("status.fg_most", &[&times]));
    }
    if crate::dlssfg::generator_asked() == Some(crate::dlssfg::Generator::Fsr) {
        said.push(' ');
        said.push_str(larp_core::i18n::text("status.sl_no_fsr"));
    }
    Some(said)
}

/// A line for the frame-rate report (`crate::copystat`, diagnostics builds).
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn line(frames: f64) {
    if !live() {
        return;
    }
    let presents = PRESENTS.swap(0, Relaxed);
    if presents == 0 {
        return;
    }
    tracing::debug!(
        "  Streamline frame generation: {presents} presents ({:.2} per title frame), {} tagged, {} without inputs, {} frames shown by DLSS-G, status {:#x}, {} without the camera since the start",
        presents as f64 / frames.max(1.0),
        TAGGED.swap(0, Relaxed),
        UNTAGGED.swap(0, Relaxed),
        SHOWN.swap(0, Relaxed),
        FG_STATUS.load(Relaxed),
        NO_CAMERA_FRAMES.load(Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_resources_go_presents_after_the_off_and_once_the_card_is_through() {
        let mut state = State { given: Some(Choice { mode: abi::DLSSG_ON, ..Choice::OFF }), ..State::default() };
        assert!(!rested(&mut state, [10, 10]), "it is on: not with the call that turns it off");
        state.given = Some(Choice::OFF);
        assert!((0..RESTS).all(|n| !rested(&mut state, [10 + u64::from(n), 10])));
        assert!(rested(&mut state, [30, 10]));
        // The card is behind: it waits for what was sent by the first present without it.
        state.rests = 0;
        assert!((0..100).all(|_| !rested(&mut state, [40, 39])));
        assert!(rested(&mut state, [140, 40]));
    }

    // Port of larpcity/larp#4409 (chrisohearn), GPL-3.0.
    #[test]
    fn kept_limit_scales_with_swapchain_buffers_and_saturates() {
        assert_eq!(kept_limit(0), 2);
        assert_eq!(kept_limit(2), 4);
        assert_eq!(kept_limit(4), 6);
        assert_eq!(kept_limit(u32::MAX), (u32::MAX as usize).saturating_add(2));
    }

    #[test]
    fn input_pairs_cover_the_kept_window() {
        // The ring of input pairs never holds fewer than the window plus
        // the present's and the next dispatch's pairs.
        assert!(input_pairs_most() >= kept_most() + 2);
        assert!(input_pairs_most() >= 6);
    }

    // Port of larpcity/larp#4409 (chrisohearn), GPL-3.0.
    #[test]
    fn suppresses_only_wine_rsync_dynamic_mfg_noise() {
        assert!(is_wine_rsync_mfg_noise(
            "[20-14-47][streamline][error][tid:612][3s:687ms:391us]rsync.cpp:660[setDynamicMFGParams] RSYNC: setDynamicMFGParams failed with status 1"
        ));
        assert!(!is_wine_rsync_mfg_noise("generic.cpp:1408[setReflexSyncFG] NvAPI_D3D_SetReflexSync(...) failed error -3"));
        assert!(!is_wine_rsync_mfg_noise("sl.dlss_g: DLSS Frame Generation present failed"));
    }

    #[test]
    fn backend_variable_names_streamline_or_ours() {
        let word = |v: &str| backend_word(Some(std::ffi::OsStr::new(v)));
        assert_eq!(word("streamline"), Some(true));
        assert_eq!(word("sl"), Some(true));
        assert_eq!(word("SL"), Some(true));
        assert_eq!(word(" Streamline\r"), Some(true));
        assert_eq!(word("ngx"), Some(false));
        assert_eq!(word("NGX "), Some(false));
        // FAVELA: 1 and 0, as the settings read the variable.
        assert_eq!(word("1"), Some(true));
        assert_eq!(word(" 0 "), Some(false));
        assert_eq!(backend_word(None), None, "unset");
        for v in ["", "streamlin", "dlss"] {
            assert_eq!(word(v), None, "{v:?}");
        }
        // FAVELA (14/12): XeSS-FG's words name another backend: not Streamline.
        for v in ["xess", "XeSS", "xefg", "2"] {
            assert_eq!(word(v), Some(false), "{v:?}");
        }
    }

    /// The variable wins over the settings file; neither: ours (NGX).
    #[test]
    fn the_backend_is_ours_unless_streamline_is_asked() {
        assert!(!chosen(None, false), "the default is ours");
        assert!(chosen(None, true), "the settings file's streamline");
        assert!(chosen(Some(true), false), "LARP_FG_BACKEND=streamline");
        assert!(!chosen(Some(false), true), "LARP_FG_BACKEND=ngx over the file");
    }

    /// FAVELA (14/12): `frame_generator = xess` beside
    /// `frame_generation_backend = streamline` (edited by hand): XeSS-FG
    /// only, Streamline stays out; the variable still wins.
    #[test]
    fn streamline_stays_out_while_xess_fg_is_asked() {
        assert!(!chosen(None, beside_xess(true, true)), "both lines: XeSS-FG only");
        assert!(chosen(None, beside_xess(true, false)), "streamline alone");
        assert!(!chosen(None, beside_xess(false, true)));
        assert!(chosen(Some(true), beside_xess(false, true)), "LARP_FG_BACKEND=streamline wins");
    }

    /// Nothing of Streamline in a run that did not choose it.
    #[test]
    fn without_the_backend_nothing_of_streamline_runs() {
        // (No test chooses it: the choice is the host device's.)
        assert!(!chosen_streamline());
        assert!(!live() && !ready() && !reflex_ready());
        assert_eq!(shown_per_frame(), 1);
        assert_eq!(status(), None);
    }

    /// FAVELA: `LARP_SL_DEFAULT=1` only where nothing named a backend.
    #[test]
    fn the_default_switch_gives_way_to_what_is_named() {
        assert!(chosen_with_default(None, false, true), "nothing named, the default applies");
        assert!(!chosen_with_default(None, false, false), "the default does not apply: ours");
        assert!(!chosen_with_default(Some(false), false, true), "LARP_FG_BACKEND=ngx wins");
        assert!(chosen_with_default(Some(true), false, false), "LARP_FG_BACKEND=streamline");
        assert!(chosen_with_default(None, true, false), "the settings' streamline");
    }

    /// FAVELA: 4 back buffers as before; 2 where Streamline came by default;
    /// `LARP_SL_BUFFERS` (2..8) over both.
    #[test]
    fn back_buffers_are_two_where_streamline_came_by_default() {
        assert_eq!(buffer_count(None, false), 4);
        assert_eq!(buffer_count(None, true), 2);
        assert_eq!(buffer_count(Some(3), true), 3);
        assert_eq!(buffer_count(Some(2), false), 2);
        assert_eq!(buffer_count(Some(9), true), 2, "out of range: the default");
        assert_eq!(buffer_count(Some(1), false), 4);
    }

    /// FAVELA: Streamline's `INVALID_FLOAT` (its default and vodka's), 0.0
    /// with `LARP_SL_MVEC_INVALID_ZERO=1`.
    #[test]
    fn invalid_motion_vectors_are_streamlines_default_unless_zero_is_asked() {
        assert_eq!(invalid_value(false), f32::MAX);
        assert_eq!(invalid_value(false), abi::INVALID_FLOAT);
        assert_eq!(invalid_value(true), 0.0);
    }

    /// FAVELA: a present takes what was tagged on its own list only.
    #[test]
    fn a_present_takes_only_its_own_frames_tags() {
        let sizes = Some([[2560, 1440], [2560, 1440], [3840, 2160]]);
        let pending = Some(Pending { frame: 7, tagged: true, sizes });
        assert_eq!(pending_for(pending, 7), (true, sizes));
        assert_eq!(pending_for(pending, 8), (false, None), "another frame's");
        assert_eq!(pending_for(None, 7), (false, None), "none tagged");
        let refused = Some(Pending { frame: 7, tagged: false, sizes });
        assert_eq!(pending_for(refused, 7), (false, sizes));
    }

    /// The presents of the owner's run of 21/12 around the map (19:08:02 to
    /// 19:08:14), one every 33 ms: the game with inputs, the map without, 115
    /// ms with inputs on the way back, a frame without, and the game again.
    /// What comes back: the milliseconds, from the first present, of each
    /// present at which DLSS-G goes from off to on, and of each it goes off at.
    fn map_and_back(wait: Duration) -> (Vec<u64>, Vec<u64>) {
        const STEP: u64 = 33;
        // (presents, with inputs)
        let runs = [(60, true), (300, false), (4, true), (15, false), (60, true)];
        let start = Instant::now();
        let mut resume = Resume::default();
        let (mut ons, mut offs) = (Vec::new(), Vec::new());
        let (mut was, mut n) = (false, 0u64);
        for (presents, tagged) in runs {
            for _ in 0..presents {
                let ms = n * STEP;
                let on = tagged && resume.ready(tagged, start + Duration::from_millis(ms), wait);
                if !tagged {
                    assert!(!resume.ready(false, start + Duration::from_millis(ms), wait));
                }
                match (was, on) {
                    (false, true) => ons.push(ms),
                    (true, false) => offs.push(ms),
                    _ => {}
                }
                was = on;
                n += 1;
            }
        }
        (ons, offs)
    }

    /// VODKA's test of its `history_gap`, on our [`History`].
    #[test]
    fn a_hitch_is_past_either_limit_and_the_usual_begins_again() {
        let (ms, start) = (Duration::from_millis, Instant::now());
        let mut history = History::default();
        let mut at = start;
        let mut after = |history: &mut History, step: Duration| {
            at += step;
            history.hitch(at)
        };
        assert!(!after(&mut history, ms(0)), "nothing before the first");
        assert!(!after(&mut history, ms(16)));
        assert!(!after(&mut history, ms(48)), "three times is not past it");
        assert_eq!(history.usual, Some(ms(20)));
        assert!(after(&mut history, ms(60) + Duration::from_micros(1)));
        assert_eq!(history.usual, None);
        assert!(!after(&mut history, ms(40)));
        assert!(!after(&mut history, ms(100)));
        assert!(after(&mut history, ms(100) + Duration::from_micros(1)));
        assert!(after(&mut history, ms(200)));
        assert!(!after(&mut history, ms(16)));
        assert_eq!(history.usual, Some(ms(16)));
    }

    /// FAVELA (22/12, `LARP_SL_FG_RESUME_MS`): back from the map DLSS-G comes
    /// on once, 300 ms into the frames with inputs that go on, and not for
    /// the 115 ms before the frame without them; off is at once.
    #[test]
    fn back_from_the_map_generation_comes_on_once_after_the_wait() {
        let (ons, offs) = map_and_back(Duration::from_millis(RESUME_MS));
        // The game's run begins at present 0, the last one at present 379.
        let last_run = 379 * 33;
        assert_eq!(ons.len(), 2, "the start and the way back, not the 115 ms: {ons:?}");
        assert_eq!(ons[0], 330, "the first present 300 ms or more into the run");
        assert_eq!(ons[1], last_run + 330, "one on after the map, 300 ms into the run that goes on");
        assert!(ons[1] - last_run >= RESUME_MS && ons[1] - last_run < RESUME_MS + 33);
        assert_eq!(offs, [60 * 33], "off at the map's first present, at once; the short run never came on");
    }

    /// FAVELA: `LARP_SL_FG_RESUME_MS=0` is as before: on at the first frame
    /// with inputs, so on, off and on again on the way back from the map.
    #[test]
    fn a_wait_of_zero_is_as_before() {
        let (ons, offs) = map_and_back(Duration::ZERO);
        assert_eq!(ons, [0, 360 * 33, 379 * 33]);
        assert_eq!(offs, [60 * 33, 364 * 33]);
    }

    /// FAVELA: a run that reached the wait stays ready until a frame without
    /// inputs, and the runs that ended short of it are counted until one does.
    #[test]
    fn the_run_of_frames_with_inputs_ends_at_a_frame_without() {
        let wait = Duration::from_millis(300);
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut r = Resume::default();
        assert!(!r.ready(true, at(0), wait));
        assert!(!r.ready(true, at(299), wait));
        assert!(!r.ready(false, at(310), wait));
        assert_eq!(r.short, 1);
        assert!(!r.ready(false, at(320), wait), "no run: nothing more counted");
        assert_eq!(r.short, 1);
        assert!(!r.ready(true, at(400), wait), "a new run starts from its own first frame");
        assert!(!r.ready(true, at(699), wait));
        assert!(r.ready(true, at(700), wait));
        assert_eq!(r.short, 0, "said and counted again from here");
        assert!(r.ready(true, at(5000), wait));
        assert!(!r.ready(false, at(5033), wait));
        assert_eq!(r.short, 0, "a run that reached the wait is not a short one");
        assert!(!r.ready(true, at(5066), wait));
    }

    #[test]
    fn the_resume_wait_is_300_ms_unless_said() {
        assert_eq!(resume_ms(None), 300);
        assert_eq!(resume_ms(Some("0")), 0);
        assert_eq!(resume_ms(Some(" 150 ")), 150);
        assert_eq!(resume_ms(Some("off")), 300, "not a number: the default");
        assert_eq!(resume_ms(Some("-1")), 300);
        assert_eq!(resume_ms(Some("60000")), 5000, "at most 5 s");
    }

    /// FAVELA: the new switches are off without the environment (no test
    /// sets them), so nothing changes unless they are asked for.
    #[test]
    fn the_halo_switches_are_off_unless_set() {
        for name in ["LARP_SL_TAG_NOW", "LARP_SL_HUDLESS", "LARP_SL_NEED_CAMERA", "LARP_SL_RING_ALL", "LARP_SL_DEFAULT"] {
            if std::env::var_os(name).is_none() {
                assert!(!switch_or(name, false), "{name}");
            }
        }
        if std::env::var_os("LARP_SL_TAG_NOW").is_none() {
            assert!(!tag_now() && !hudless_on() && !wants_hudless());
        }
        assert!(switch_or("LARP_SL_A_NAME_NEVER_SET_12_12", true), "unset: the default");
    }

    #[test]
    fn dynamic_needs_driver_595_41() {
        let v = |major, minor| abi::Version { major, minor, build: 0 };
        assert_eq!(dynamic_driver(abi::Version::default()), None, "not said");
        assert_eq!(dynamic_driver(v(595, 41)), Some(true));
        assert_eq!(dynamic_driver(v(621, 47)), Some(true));
        assert_eq!(dynamic_driver(v(596, 0)), Some(true));
        assert_eq!(dynamic_driver(v(595, 40)), Some(false));
        assert_eq!(dynamic_driver(v(581, 80)), Some(false));
    }

    #[test]
    fn nvidias_dynamic_where_the_card_says_so_else_ours() {
        let never = || -> u32 { panic!("ours is not asked") };
        let nvidia = Want::DynamicNvidia { target_fps: 120 };
        // bIsDynamicMFGSupported: eDynamic, toward the target; the count is DLSS-G's.
        assert_eq!(choose(nvidia, true, 3, never), Choice { mode: abi::DLSSG_DYNAMIC, generated: 3, target: 120.0 });
        // 0: the monitor's refresh, as Streamline takes 0.0.
        assert_eq!(choose(Want::DynamicNvidia { target_fps: 0 }, true, 3, never).target, 0.0);
        // Not there: eOn with our controller's count, within the card's most.
        assert_eq!(choose(nvidia, false, 3, || 2), Choice { mode: abi::DLSSG_ON, generated: 2, target: 0.0 });
        assert_eq!(choose(nvidia, false, 1, || 3).generated, 1);
        assert_eq!(choose(Want::DynamicOurs, true, 3, || 0).generated, 1, "ours never gives fewer than one");
        assert_eq!(choose(Want::DynamicOurs, true, 3, || 2).mode, abi::DLSSG_ON, "ours, not NVIDIA's, for `dynamic`");
    }

    #[test]
    fn fixed_counts_go_through_eon_within_the_card() {
        let never = || -> u32 { panic!("ours is not asked") };
        assert_eq!(choose(Want::Off, true, 3, never), Choice::OFF);
        for n in 1..=3 {
            assert_eq!(choose(Want::Fixed(n), false, 3, never), Choice { mode: abi::DLSSG_ON, generated: n, target: 0.0 });
        }
        assert_eq!(choose(Want::Fixed(3), false, 1, never).generated, 1, "a 2x card");
        assert_eq!(choose(Want::Fixed(2), false, 0, never).generated, 1, "not asked yet: one");
    }

    /// FAVELA: 5x and 6x on a card that gives them (RTX 50: most 5), and
    /// 4x on one that gives 4x (most 3).
    #[test]
    fn five_and_six_x_go_through_eon_within_the_card() {
        let never = || -> u32 { panic!("ours is not asked") };
        for n in 1..=5 {
            assert_eq!(choose(Want::Fixed(n), false, 5, never), Choice { mode: abi::DLSSG_ON, generated: n, target: 0.0 });
        }
        assert_eq!(choose(Want::Fixed(4), false, 3, never).generated, 3, "5x on a 4x card: 4x");
        assert_eq!(choose(Want::Fixed(5), false, 3, never).generated, 3, "6x on a 4x card: 4x");
        // Ours on a 6x card: up to 5.
        assert_eq!(choose(Want::DynamicOurs, false, 5, || 5).generated, 5);
        assert_eq!(choose(Want::DynamicOurs, false, 3, || 5).generated, 3);
        // eDynamic is given the card's most, which it ignores.
        assert_eq!(choose(Want::DynamicNvidia { target_fps: 0 }, true, 5, never).generated, 5);
    }

    /// FAVELA: 6x asked of a card that gives 4x: the F10 menu says 4x is the
    /// card's most (`status.fg_most`), as on our own path; nothing where the
    /// count asked is given, nor for the dynamics.
    #[test]
    fn a_fixed_count_past_the_card_says_its_most() {
        let never = || -> u32 { panic!("ours is not asked") };
        let six = choose(Want::Fixed(5), false, 3, never);
        assert_eq!(held_at(Want::Fixed(5), six), Some(4), "6x on a 4x card: 4x");
        let five = choose(Want::Fixed(4), false, 3, never);
        assert_eq!(held_at(Want::Fixed(4), five), Some(4), "5x on a 4x card: 4x");
        assert_eq!(held_at(Want::Fixed(5), choose(Want::Fixed(5), false, 5, never)), None, "6x on a 6x card");
        assert_eq!(held_at(Want::Fixed(3), choose(Want::Fixed(3), false, 3, never)), None, "4x on a 4x card");
        assert_eq!(held_at(Want::Fixed(2), choose(Want::Fixed(2), false, 1, never)), Some(2), "3x on a 2x card");
        // After a step down to one, as the log says.
        assert_eq!(held_at(Want::Fixed(5), Choice { generated: 1, ..six }), Some(2));
        assert_eq!(held_at(Want::Fixed(5), Choice::OFF), None, "not generating");
        assert_eq!(held_at(Want::DynamicOurs, choose(Want::DynamicOurs, false, 3, || 5)), None);
        let nvidia = Want::DynamicNvidia { target_fps: 0 };
        assert_eq!(held_at(nvidia, choose(nvidia, true, 5, never)), None);
    }

    #[test]
    fn dlssg_modes_are_the_headers() {
        // include/sl_dlss_g.h: eOff, eOn, eAuto, eDynamic.
        assert_eq!([abi::DLSSG_OFF, abi::DLSSG_ON, abi::DLSSG_AUTO, abi::DLSSG_DYNAMIC], [0, 1, 2, 3]);
        assert_eq!(mode_name(abi::DLSSG_DYNAMIC), "dynamic (NVIDIA)");
    }

    #[test]
    fn plugin_search_paths_includes_distinct_dlss_folder_second() {
        let sl = Path::new(r"C:\Larp\bin\streamline");
        let dlss = Path::new(r"C:\Larp\bin\dlss");
        let paths = plugin_search_paths(sl, Some(dlss), None);
        assert_eq!(paths.len(), 2);
        assert!(same_path(&paths[0], sl));
        assert!(same_path(&paths[1], dlss));
    }

    #[test]
    fn plugin_search_paths_deduplicates_same_folder_and_omits_none() {
        let sl = Path::new(r"C:\Larp\bin\streamline");
        let sl_variant = Path::new(r"c:/larp/bin/streamline/");
        assert_eq!(plugin_search_paths(sl, Some(sl_variant), None).len(), 1);
        assert_eq!(plugin_search_paths(sl, None, None).len(), 1);
    }

    /// FAVELA: DLSS 5's model folder goes last, behind Streamline's own, and
    /// once; not asked for, the list is what it was.
    #[test]
    fn the_models_folder_goes_last_and_only_where_it_is_asked() {
        let [sl, dlss, nr] = [r"C:\F\streamline", r"C:\L\montada", r"C:\L\nr"].map(Path::new);
        assert_eq!(plugin_search_paths(sl, Some(dlss), Some(nr)), [sl, dlss, nr]);
        assert_eq!(plugin_search_paths(sl, Some(dlss), Some(Path::new("c:/l/montada/"))), [sl, dlss]);
        assert_eq!(plugin_search_paths(sl, Some(dlss), None), [sl, dlss]);
    }

    /// FAVELA: the launcher's DLSS folder before the package's Streamline.
    #[test]
    fn the_launchers_dlss_folder_comes_first() {
        let exe = PathBuf::from(r"C:\F\emulador");
        let montada = PathBuf::from(r"C:\L\FAVELA\nvidia\montada");
        assert_eq!(
            ordered_dirs(Some(montada.clone()), Some(exe.clone())),
            vec![montada, exe.join("streamline"), exe.join("dlss")]
        );
        assert_eq!(ordered_dirs(None, Some(exe.clone())), vec![exe.join("streamline"), exe.join("dlss")]);
        assert!(ordered_dirs(None, None).is_empty());
    }

    /// FAVELA: eDynamic said to be there only after the first on is taken,
    /// unless DLSS-G refused it.
    #[test]
    fn nvidias_dynamic_that_appears_late_is_taken_unless_refused() {
        let mut s = State { native_most: 3, most: 3, ..State::default() };
        assert!(!late_dynamic(&mut s, false));
        assert!(late_dynamic(&mut s, true) && s.dynamic);
        assert!(!late_dynamic(&mut s, true), "said once");
        let mut refused = State { native_most: 3, dynamic_refused: true, ..State::default() };
        assert!(!late_dynamic(&mut refused, true) && !refused.dynamic);
        let mut not_asked = State::default();
        assert!(!late_dynamic(&mut not_asked, true), "before the first on");
    }

    #[test]
    fn a_missing_file_names_where_it_was_looked_for() {
        let missing = MissingFile { file: "sl.dlss_g.dll", searched: vec![PathBuf::from(r"C:\x\streamline")] };
        assert_eq!(missing.to_string(), r"no sl.dlss_g.dll (looked in C:\x\streamline)");
    }

    /// FAVELA (13/12, `LARP_FG_BACKEND_LIVE`): without the switch the backend
    /// is the start's whatever the menu says later; with it, the last change.
    #[test]
    fn the_backend_now_is_the_starts_without_the_live_switch() {
        for start in [false, true] {
            for want in [LIVE_NONE, LIVE_NGX, LIVE_STREAMLINE] {
                assert_eq!(backend_now(start, false, want), start, "switch off: the start's");
            }
            assert_eq!(backend_now(start, true, LIVE_NONE), start, "no change yet: the start's");
            assert!(!backend_now(start, true, LIVE_NGX));
            assert!(backend_now(start, true, LIVE_STREAMLINE));
        }
    }

    /// FAVELA (13/12): the swap chain is made again only where Streamline is
    /// in and the swap chain is not of the backend asked.
    #[test]
    fn the_swap_chain_is_made_again_only_for_the_other_backend() {
        assert!(due(true, true, false), "to Streamline: the proxy is made");
        assert!(due(true, false, true), "to ours: made without the proxy");
        assert!(!due(true, true, true) && !due(true, false, false), "as asked: kept");
        assert!(!due(false, true, false), "Streamline not in: nothing changes");
    }

    #[test]
    fn a_full_card_s_warning_is_an_answer() {
        assert!(super::state_answered(0));
        for code in [-1, 1, 24, 38, 40] {
            assert!(!super::state_answered(code), "{code}");
        }
        let gb = |n: u64| n << 30;
        assert!(super::warning_taken(None, gb(8)), "a card of 8 GB");
        assert!(super::warning_taken(None, gb(16)), "a card of 16 GB");
        assert!(!super::warning_taken(None, gb(24)), "the owner's RTX 5090: a failure, as before");
        assert!(!super::warning_taken(None, 0), "not known: as before");
        assert!(super::warning_taken(Some(true), gb(24)) && !super::warning_taken(Some(false), gb(8)));
    }
}
