//! AMD Radeon Anti-Lag 2: the driver holds the title's update thread just
//! before a frame's simulation reads its input, until the card can take the
//! frame that simulation makes, so the input is read as late as it can be.
//! It is AMD's answer to NVIDIA Reflex ([`super::reflex`]), and the layer
//! drives it at the same points of the title's frame:
//!
//! - [`before_input`]: the SDK's `Update` (on or off, and the frame rate
//!   limit), where Reflex sleeps: before the title's in-game tick, whose
//!   job graph reads the pads (`super::reflex`, `ticking`).
//! - [`end_of_frame`]: the SDK's `MarkEndOfFrameRendering`, at the title's
//!   present, once all of its frame's work has been submitted and before
//!   the present (frame generation's first) is made.
//! - [`frame_type`]: the SDK's `SetFrameGenFrameType`, while frame
//!   generation ([`super::generate`]) shows the pictures in our own window: just before each Present of its swap chain, generated or the
//!   title's own.
//!
//! The calls go to AMD's DX12 driver extension (`amdxc64.dll`, which the
//! driver loads with a D3D12 device on its cards) through the host device,
//! as AMD's SDK header does. On another card, under a translation layer, or
//! with an AMD driver without Anti-Lag 2 (before Adrenalin 24.7.1; RDNA 1 and
//! newer), the initialisation fails, the log says so once, and nothing else
//! changes. Nothing of AMD's is linked: the extension's one export is looked
//! up in the module the driver already has loaded.
//!
//! Reflex and Anti-Lag 2 never run together ([`choose`]): asked for both,
//! Reflex runs on an NVIDIA card and Anti-Lag 2 on an AMD one.
//!
//! From FAVELA's engine, `crates/larp-gpu/src/antilag.rs` (GPL-3.0-or-later), which was
//! ported from AMD's Anti-Lag 2 SDK, `ffx_antilag2_dx12.h` and its README
//! (<https://github.com/GPUOpen-LibrariesAndSDKs/AntiLag2-SDK>), under its
//! MIT license:
//!
//! > Copyright (c) 2024 Advanced Micro Devices, Inc. All rights reserved.
//! >
//! > Permission is hereby granted, free of charge, to any person obtaining a
//! > copy of this software and associated documentation files (the
//! > "Software"), to deal in the Software without restriction, including
//! > without limitation the rights to use, copy, modify, merge, publish,
//! > distribute, sublicense, and/or sell copies of the Software, and to
//! > permit persons to whom the Software is furnished to do so, subject to
//! > the following conditions:
//! > The above copyright notice and this permission notice shall be included
//! > in all copies or substantial portions of the Software.
//! >
//! > THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
//! > OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
//! > MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
//! > NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
//! > DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
//! > OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
//! > USE OR OTHER DEALINGS IN THE SOFTWARE.
//!
//! Not tried on an AMD card: written to the header, with the order of the
//! calls tested against a stand-in for the driver.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use windows::core::{GUID, Interface};

/// `S_OK`, `S_FALSE`, `E_NOINTERFACE`, `E_HANDLE`.
const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_HANDLE: i32 = 0x8007_0006_u32 as i32;

/// `__uuidof(IAmdExtAntiLagApi)`: `44085fbe-e839-40c5-bf38-0ebc5ab4d0a6`.
const IID_ANTI_LAG_API: GUID = GUID::from_u128(0x44085fbe_e839_40c5_bf38_0ebc5ab4d0a6);

/// `APIData_v1`'s `eMode`: on, off.
const MODE_ON: u32 = 1;
const MODE_OFF: u32 = 2;

/// `APIData_v1`: the mode and the frame rate limit.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DataV1 {
    size: u32,
    version: u32,
    mode: u32,
    /// `sControlStr`, a `const char*` the SDK leaves null (an address here,
    /// so the structure can be sent between threads).
    control: usize,
    control_length: u32,
    max_fps: u32,
}

impl DataV1 {
    fn new(mode: u32, max_fps: u32) -> DataV1 {
        DataV1 {
            size: size_of::<DataV1>() as u32,
            version: 1,
            mode,
            control: 0,
            control_length: 0,
            max_fps,
        }
    }
}

/// `APIData_v2::Flags`, a bit field (the compiler's order: the first field
/// in the lowest bit).
const SIGNAL_FG_FRAME_TYPE: u32 = 1 << 2;
const IS_INTERPOLATED_FRAME: u32 = 1 << 3;
const SIGNAL_END_OF_FRAME_IDX: u32 = 1 << 5;

/// `APIData_v2`: the frame generation's signals.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DataV2 {
    size: u32,
    version: u32,
    flags: u32,
    frame: u64,
    reserved: [u64; 19],
}

impl DataV2 {
    fn new(flags: u32) -> DataV2 {
        DataV2 { size: size_of::<DataV2>() as u32, version: 2, flags, frame: 0, reserved: [0; 19] }
    }
}

// (the header's own checks of its packing)
const _: () = assert!(size_of::<DataV1>() == 32 && size_of::<DataV2>() == 176);

/// What `IAmdExtAntiLagApi::UpdateAntiLagState` is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Data {
    /// A null pointer: the latency-reducing delay (none while off).
    Delay,
    V1(DataV1),
    V2(DataV2),
}

/// The driver's Anti-Lag interface; a trait so the order of the calls can
/// be tested without the driver.
pub(crate) trait Driver: Send + Sync {
    /// `UpdateAntiLagState`.
    fn update_state(&self, data: Data) -> i32;
    /// `IUnknown::Release`: the count left.
    fn release(&self) -> u32;
}

/// The SDK's `Context` and its functions, over a driver interface.
pub(crate) struct Sdk<D: Driver> {
    api: Option<D>,
    /// `m_enabled` and `m_maxFPS`: the state last given to the driver.
    state: Mutex<(bool, u32)>,
}

impl<D: Driver> Sdk<D> {
    /// The SDK's `Initialize`, once the driver has handed over its
    /// interface: Anti-Lag 2 off, no limit. The interface is released if
    /// the driver refuses that.
    pub(crate) fn initialize(api: D) -> Result<Sdk<D>, i32> {
        let status = api.update_state(Data::V1(DataV1::new(MODE_OFF, 0)));
        let sdk = Sdk { api: Some(api), state: Mutex::new((false, 0)) };
        if status != S_OK {
            sdk.deinitialize();
            return Err(status);
        }
        Ok(sdk)
    }

    /// The SDK's `DeInitialize`: the interface's count left.
    pub(crate) fn deinitialize(mut self) -> u32 {
        self.api.take().map_or(0, |api| api.release())
    }

    /// The SDK's `Update`, once a frame just before the input is read: the
    /// state when it changed, then the delay. The delay is called without
    /// the state's lock, so a present on another thread is never held by it.
    pub(crate) fn update(&self, enable: bool, max_fps: u32) -> i32 {
        let Some(api) = &self.api else { return E_NOINTERFACE };
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if *state != (enable, max_fps) {
                *state = (enable, max_fps);
                // (the SDK does not look at this call's result either)
                api.update_state(Data::V1(DataV1::new(if enable { MODE_ON } else { MODE_OFF }, max_fps)));
            }
        }
        match api.update_state(Data::Delay) {
            S_OK | S_FALSE => S_OK,
            status => status,
        }
    }

    fn signal(&self, flags: u32) -> i32 {
        match &self.api {
            Some(api) => api.update_state(Data::V2(DataV2::new(flags))),
            None => E_NOINTERFACE,
        }
    }

    /// The SDK's `MarkEndOfFrameRendering`.
    pub(crate) fn mark_end_of_frame_rendering(&self) -> i32 {
        self.signal(SIGNAL_END_OF_FRAME_IDX)
    }

    /// The SDK's `SetFrameGenFrameType`.
    pub(crate) fn set_frame_gen_frame_type(&self, interpolated: bool) -> i32 {
        self.signal(SIGNAL_FG_FRAME_TYPE | if interpolated { IS_INTERPOLATED_FRAME } else { 0 })
    }

    /// Whether the driver was last told Anti-Lag 2 is on.
    fn enabled(&self) -> bool {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).0
    }
}

/// `IAmdExtAntiLagApi`'s table: `IUnknown`'s three, then `UpdateAntiLagState`.
#[repr(C)]
struct Vtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    update_anti_lag_state: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
}

/// The driver's interface itself.
struct Amd(*mut c_void);

// SAFETY: a COM object of the driver's, whose calls the SDK makes from the
// game's, the render and the presentation threads.
unsafe impl Send for Amd {}
// SAFETY: as above.
unsafe impl Sync for Amd {}

impl Amd {
    fn vtbl(&self) -> &Vtbl {
        // SAFETY: a live COM object, whose first word is its table.
        unsafe { &**(self.0 as *const *const Vtbl) }
    }
}

impl Driver for Amd {
    fn update_state(&self, data: Data) -> i32 {
        let call = self.vtbl().update_anti_lag_state;
        // SAFETY: the interface, and null or a structure of the version it
        // names, alive through the call.
        unsafe {
            match data {
                Data::Delay => call(self.0, std::ptr::null_mut()),
                Data::V1(mut d) => call(self.0, (&raw mut d).cast()),
                Data::V2(mut d) => call(self.0, (&raw mut d).cast()),
            }
        }
    }

    fn release(&self) -> u32 {
        // SAFETY: the interface, released once (`Sdk::deinitialize` takes it).
        unsafe { (self.vtbl().release)(self.0) }
    }
}

/// The SDK's `Initialize` with the host device: the driver's extension from
/// `amdxc64.dll`, only if the driver has already loaded it, as the header
/// does.
fn load() -> Result<Sdk<Amd>, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    let card = super::card::get().ok_or("no device yet")?;
    // AMD's extension is never handed another vendor's device: the module
    // may be in the process for an AMD card beside the host's (a Ryzen's
    // graphics next to an NVIDIA card).
    if vendor() != Some(AMD) {
        return Err(format!("the card is not AMD's (vendor {:#06x})", vendor().unwrap_or(0)));
    }
    // SAFETY: a terminated name; the module is not loaded here.
    let module = unsafe { GetModuleHandleA(c"amdxc64.dll".as_ptr().cast()) };
    if module.is_null() {
        return Err(format!(
            "amdxc64.dll is not loaded (HRESULT {E_HANDLE:#x}): the card's driver is not AMD's, or runs under a translation layer"
        ));
    }
    // SAFETY: a loaded module and a terminated name.
    let create = unsafe { GetProcAddress(module, c"AmdExtD3DCreateInterface".as_ptr().cast()) }
        .ok_or("amdxc64.dll has no AmdExtD3DCreateInterface")?;
    // SAFETY: the extension's export, with its signature from the header
    // (`__cdecl`, which is the one convention on x64).
    let create: unsafe extern "C" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
        unsafe { std::mem::transmute(create) };
    let mut api = std::ptr::null_mut();
    // SAFETY: the host device as the outer object, an interface's id and a
    // place for it.
    let status = unsafe { create(card.device.as_raw(), &IID_ANTI_LAG_API, &mut api) };
    if status != S_OK || api.is_null() {
        if !api.is_null() {
            Amd(api).release();
        }
        return Err(format!("the driver has no Anti-Lag 2 interface (AmdExtD3DCreateInterface: HRESULT {:#x})", status as u32));
    }
    Sdk::initialize(Amd(api)).map_err(|status| format!("the driver refused Anti-Lag 2's first state (HRESULT {:#x})", status as u32))
}

/// Which low latency mode runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Latency {
    None = 0,
    Reflex = 1,
    AntiLag2 = 2,
    /// Intel's Xe Low Latency, only with XeSS-FG's swap
    /// chain ([`super::xefg`]), which needs it; off Intel cards XeLL alone is
    /// not offered by Intel's library.
    XeLL = 3,
}

/// PCI vendor ids.
pub(super) const NVIDIA: u32 = 0x10de;
pub(super) const AMD: u32 = 0x1002;

/// Which of the two low latency modes runs, by what is asked for and the
/// host card's vendor (`None` unknown): never both. Asked for both, Reflex
/// runs on NVIDIA's cards and Anti-Lag 2 on AMD's; on any other card
/// Reflex (as before Anti-Lag 2 was there), and neither has a driver there.
fn choose(vendor: Option<u32>, reflex: bool, anti_lag: bool) -> Latency {
    match (reflex, anti_lag) {
        (false, false) => Latency::None,
        (true, false) => Latency::Reflex,
        (false, true) => Latency::AntiLag2,
        (true, true) if vendor == Some(AMD) => Latency::AntiLag2,
        (true, true) => Latency::Reflex,
    }
}

/// The low latency mode that runs with XeSS-FG's swap chain
/// presenting or not (`xefg`): with it XeLL alone, Reflex and Anti-Lag 2
/// off whatever is asked; without it [`choose`]'s.
fn latency_with_xefg(xefg: bool, chosen: Latency) -> Latency {
    if xefg { Latency::XeLL } else { chosen }
}

/// The host card's vendor, asked once.
fn vendor() -> Option<u32> {
    static VENDOR: OnceLock<u32> = OnceLock::new();
    // (Not kept while there is no device yet.)
    VENDOR.get().copied().or_else(|| super::card::get().map(|card| *VENDOR.get_or_init(|| card.vendor)))
}

/// Whether Anti-Lag 2 was looked for and is not there (card, driver or
/// translation layer).
fn failed() -> bool {
    matches!(SDK.get(), Some(Err(_)))
}

/// The choice, from what both modes are asked for and whether Anti-Lag 2
/// is there (one that failed to load leaves the place to Reflex); said in
/// the log when both are asked for, once each time that changes.
fn arbitrate() -> Latency {
    let reflex = super::reflex::asked();
    let anti_lag = WANTED.load(Relaxed);
    let failed = failed();
    let both = reflex && anti_lag;
    // (the card is asked only when it decides)
    let vendor = if both { vendor() } else { None };
    let chosen = choose(vendor, reflex, anti_lag && !failed);
    static SAID: AtomicU8 = AtomicU8::new(Latency::None as u8);
    let say = if both { chosen as u8 } else { Latency::None as u8 };
    if SAID.swap(say, Relaxed) != say && both {
        let id = vendor.unwrap_or(0);
        match chosen {
            Latency::AntiLag2 => tracing::info!("low latency: Reflex and Anti-Lag 2 both asked for: Anti-Lag 2 runs on this AMD card, Reflex stays off"),
            _ if failed => tracing::info!(
                vendor = format_args!("{id:#06x}"),
                "low latency: Reflex and Anti-Lag 2 both asked for: Anti-Lag 2 is not there on this card/driver, Reflex is tried in its place"
            ),
            _ if vendor == Some(NVIDIA) => tracing::info!(
                "low latency: Reflex and Anti-Lag 2 both asked for: Reflex runs on this NVIDIA card, Anti-Lag 2 stays off"
            ),
            _ => tracing::info!(
                vendor = format_args!("{id:#06x}"),
                "low latency: Reflex and Anti-Lag 2 both asked for: this card is neither NVIDIA's nor AMD's; Reflex is tried (its driver may not be there), Anti-Lag 2 stays off"
            ),
        }
    }
    chosen
}

/// Whether Anti-Lag 2 is asked for and not given way to Reflex (nor
/// to XeLL, while XeSS-FG's swap chain presents).
fn runs() -> bool {
    WANTED.load(Relaxed) && !super::xell::at_work() && latency_with_xefg(super::generate::by_intel(), arbitrate()) == Latency::AntiLag2
}

/// For [`super::reflex`], which is off then: it runs, and the driver has it. (Nothing but a look at a switch while it is not asked for.)
pub(super) fn at_work() -> bool {
    WANTED.load(Relaxed) && matches!(SDK.get(), Some(Ok(_))) && runs()
}

/// What is asked for: on or off (off at the start), and the frame rate
/// limit (0 none).
static WANTED: AtomicBool = AtomicBool::new(false);
static MAX_FPS: AtomicU32 = AtomicU32::new(0);

/// The SDK, or why there is none; looked for when Anti-Lag 2 is first
/// asked for (not loaded at all while it stays off).
static SDK: OnceLock<Result<Sdk<Amd>, String>> = OnceLock::new();

/// Asks for Anti-Lag 2 on or off, from any thread at any time; taken at the
/// title's next tick.
pub(crate) fn set(on: bool) {
    WANTED.store(on, Relaxed);
}

/// Asks for a frame rate limit by the driver while Anti-Lag 2 is on (0
/// none).
pub(crate) fn set_max_fps(fps: u32) {
    MAX_FPS.store(fps, Relaxed);
}

/// For the settings menu: how Anti-Lag 2 stands now (empty: off, or at work).
pub(crate) fn status() -> String {
    if !WANTED.load(Relaxed) {
        return String::new();
    }
    // (not there is said first: Reflex asked for too does not hide it)
    if let Some(Err(why)) = SDK.get() {
        return format!("Anti-Lag 2 is not there: {why}");
    }
    if super::generate::by_intel() {
        return "Off while XeSS makes pictures: that comes with Intel's own low latency.".into();
    }
    match (runs(), SDK.get()) {
        (false, _) => "Off: Reflex runs on this card.".into(),
        (_, None) => "From the next frame on.".into(),
        _ => String::new(),
    }
}

/// The SDK while it is to be called: Anti-Lag 2 runs, or ran and is to be
/// told it is off.
fn sdk(on: bool) -> Option<&'static Sdk<Amd>> {
    // (A tick before there is a device: the next asks again.)
    if on && SDK.get().is_none() && super::card::get().is_none() {
        return None;
    }
    let sdk = if on {
        SDK.get_or_init(|| {
            let sdk = load();
            match &sdk {
                Ok(_) => tracing::info!("Anti-Lag 2: the driver's interface is there (amdxc64.dll)"),
                Err(why) => tracing::info!("Anti-Lag 2: not available on this card/driver ({why})"),
            }
            sdk
        })
    } else {
        SDK.get()?
    };
    sdk.as_ref().ok()
}

/// Since the last line: delays, their microseconds and the longest; calls
/// the driver refused.
static DELAYS: AtomicU64 = AtomicU64::new(0);
static DELAYED_US: AtomicU64 = AtomicU64::new(0);
static LONGEST_US: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

fn counted(status: i32) {
    if status != S_OK {
        REFUSED.fetch_add(1, Relaxed);
    }
}

/// In front of [`super::reflex`]'s look at who has the tick: the driver's interface is looked for here, so that Reflex is off
/// from the first tick on where this runs.
pub(super) fn gets_ready() {
    if runs() {
        let _ = sdk(true);
    }
}

/// The title's update thread is about to run a game tick, which reads the
/// input: the SDK's `Update`, with its delay.
pub(super) fn before_input() {
    let on = runs();
    let Some(sdk) = sdk(on) else { return };
    if !on && !sdk.enabled() {
        return;
    }
    let max_fps = if on { MAX_FPS.load(Relaxed) } else { 0 };
    // (only this thread gives the state: what it was is what it reads here)
    if on && !sdk.enabled() {
        tracing::info!(
            max_fps,
            "Anti-Lag 2: on; the update thread waits before each game tick for as long as AMD's driver says"
        );
    }
    let before = Instant::now();
    let status = sdk.update(on, max_fps);
    if on {
        let waited = before.elapsed().as_micros() as u64;
        DELAYS.fetch_add(1, Relaxed);
        DELAYED_US.fetch_add(waited, Relaxed);
        LONGEST_US.fetch_max(waited, Relaxed);
    } else {
        tracing::info!("Anti-Lag 2: off");
    }
    counted(status);
}

/// The SDK while the driver has Anti-Lag 2 on.
fn enabled() -> Option<&'static Sdk<Amd>> {
    SDK.get()?.as_ref().ok().filter(|sdk| sdk.enabled())
}

/// The title presents: all its frame's work has been submitted; the SDK's
/// `MarkEndOfFrameRendering`, before the present (frame generation's
/// first) is made.
pub(crate) fn end_of_frame() {
    if let Some(sdk) = enabled() {
        counted(sdk.mark_end_of_frame_rendering());
    }
}

/// Frame generation is about to present one of its pictures: generated
/// (`interpolated`) or the title's own. The SDK's `SetFrameGenFrameType`.
pub(crate) fn frame_type(interpolated: bool) {
    if let Some(sdk) = enabled() {
        counted(sdk.set_frame_gen_frame_type(interpolated));
    }
}

/// What the player asks for. (`None` would be: there is no switch for it here. There always is.)
pub(super) fn requested() -> Option<bool> {
    Some(WANTED.load(Relaxed))
}

/// The driver has it on now.
pub(super) fn active() -> bool {
    enabled().is_some()
}

/// The log's line of what was counted since the last, while it is on.
pub(super) fn line() -> Option<String> {
    enabled()?;
    let delays = DELAYS.swap(0, Relaxed);
    let waited = DELAYED_US.swap(0, Relaxed);
    Some(format!(
        "Anti-Lag 2 since the last line: {} delays before a game tick, {:.1} ms on average, the longest {:.1} ms; calls refused {}",
        delays,
        waited as f64 / 1e3 / delays.max(1) as f64,
        LONGEST_US.swap(0, Relaxed) as f64 / 1e3,
        REFUSED.swap(0, Relaxed),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A stand-in for the driver: what it was given, in order.
    #[derive(Clone, Default)]
    struct Recorder {
        calls: Arc<Mutex<Vec<Data>>>,
        released: Arc<AtomicU32>,
        refuse_first: bool,
    }

    impl Driver for Recorder {
        fn update_state(&self, data: Data) -> i32 {
            let mut calls = self.calls.lock().unwrap();
            calls.push(data);
            // (the delay answers S_FALSE, which the SDK takes as success)
            match data {
                _ if self.refuse_first && calls.len() == 1 => E_NOINTERFACE,
                Data::Delay => S_FALSE,
                _ => S_OK,
            }
        }
        fn release(&self) -> u32 {
            self.released.fetch_add(1, Relaxed);
            0
        }
    }

    impl Recorder {
        fn take(&self) -> Vec<Data> {
            std::mem::take(&mut self.calls.lock().unwrap())
        }
    }

    fn v1(mode: u32, max_fps: u32) -> Data {
        Data::V1(DataV1::new(mode, max_fps))
    }

    fn v2(flags: u32) -> Data {
        Data::V2(DataV2::new(flags))
    }

    #[test]
    fn the_structures_are_the_headers() {
        let d = DataV1::new(MODE_ON, 60);
        assert_eq!((d.size, d.version, d.mode, d.control_length, d.max_fps), (32, 1, 1, 0, 60));
        assert_eq!(d.control, 0);
        let d = DataV2::new(SIGNAL_END_OF_FRAME_IDX);
        assert_eq!((d.size, d.version, d.flags, d.frame), (176, 2, 0b10_0000, 0));
        assert_eq!(std::mem::offset_of!(DataV2, frame), 16);
        assert_eq!(std::mem::offset_of!(DataV1, control), 16);
        assert_eq!(IID_ANTI_LAG_API, GUID::from_values(0x44085fbe, 0xe839, 0x40c5, [0xbf, 0x38, 0x0e, 0xbc, 0x5a, 0xb4, 0xd0, 0xa6]));
    }

    #[test]
    fn initialize_starts_off_and_releases_on_refusal() {
        let r = Recorder::default();
        let sdk = Sdk::initialize(r.clone()).unwrap();
        assert_eq!(r.take(), [v1(MODE_OFF, 0)]);
        assert!(!sdk.enabled());
        assert_eq!(sdk.deinitialize(), 0);
        assert_eq!(r.released.load(Relaxed), 1);

        let r = Recorder { refuse_first: true, ..Recorder::default() };
        assert_eq!(Sdk::initialize(r.clone()).err(), Some(E_NOINTERFACE));
        assert_eq!(r.released.load(Relaxed), 1);
    }

    #[test]
    fn update_gives_the_state_only_when_it_changes_then_the_delay() {
        let r = Recorder::default();
        let sdk = Sdk::initialize(r.clone()).unwrap();
        r.take();
        // (S_FALSE from the delay is success)
        assert_eq!(sdk.update(true, 0), S_OK);
        assert_eq!(r.take(), [v1(MODE_ON, 0), Data::Delay]);
        assert_eq!(sdk.update(true, 0), S_OK);
        assert_eq!(r.take(), [Data::Delay]);
        sdk.update(true, 60);
        assert_eq!(r.take(), [v1(MODE_ON, 60), Data::Delay]);
        sdk.update(false, 0);
        assert_eq!(r.take(), [v1(MODE_OFF, 0), Data::Delay]);
        assert!(!sdk.enabled());
    }

    #[test]
    fn no_interface_no_calls() {
        let sdk: Sdk<Recorder> = Sdk { api: None, state: Mutex::new((false, 0)) };
        assert_eq!(sdk.update(true, 0), E_NOINTERFACE);
        assert_eq!(sdk.mark_end_of_frame_rendering(), E_NOINTERFACE);
        assert_eq!(sdk.set_frame_gen_frame_type(true), E_NOINTERFACE);
    }

    #[test]
    fn frame_generation_signals() {
        let r = Recorder::default();
        let sdk = Sdk::initialize(r.clone()).unwrap();
        r.take();
        sdk.mark_end_of_frame_rendering();
        sdk.set_frame_gen_frame_type(true);
        sdk.set_frame_gen_frame_type(false);
        assert_eq!(r.take(), [v2(1 << 5), v2((1 << 2) | (1 << 3)), v2(1 << 2)]);
    }

    /// A frame as the layer drives it: the update before the tick reads the
    /// input, the end of the frame at the title's present, then with frame
    /// generation (2x) a frame type before each picture shown: the generated
    /// one first, the title's own after.
    #[test]
    fn a_frames_calls_in_order() {
        let r = Recorder::default();
        let sdk = Sdk::initialize(r.clone()).unwrap();
        let mut want = vec![v1(MODE_OFF, 0)];
        for frame in 0..3 {
            sdk.update(true, 0); // before_input
            if frame == 0 {
                want.push(v1(MODE_ON, 0));
            }
            want.push(Data::Delay);
            sdk.mark_end_of_frame_rendering(); // end_of_frame
            want.push(v2(SIGNAL_END_OF_FRAME_IDX));
            for interpolated in [true, false] {
                sdk.set_frame_gen_frame_type(interpolated); // frame_type
                want.push(v2(SIGNAL_FG_FRAME_TYPE | if interpolated { IS_INTERPOLATED_FRAME } else { 0 }));
            }
        }
        assert_eq!(r.take(), want);
    }

    #[test]
    fn reflex_and_anti_lag_never_together() {
        use Latency::*;
        for vendor in [Some(NVIDIA), Some(AMD), Some(0x8086), Option::None] {
            assert_eq!(choose(vendor, false, false), None);
            assert_eq!(choose(vendor, true, false), Reflex);
            assert_eq!(choose(vendor, false, true), AntiLag2);
        }
        assert_eq!(choose(Some(NVIDIA), true, true), Reflex);
        assert_eq!(choose(Some(AMD), true, true), AntiLag2);
        assert_eq!(choose(Some(0x8086), true, true), Reflex);
        assert_eq!(choose(Option::None, true, true), Reflex);
        // (Anti-Lag 2 that failed to load is not asked of `choose`: Reflex
        // keeps its place, on an AMD card too)
        let failed = true;
        assert_eq!(choose(Some(AMD), true, true && !failed), Reflex);
        assert_eq!(choose(Some(AMD), false, true && !failed), None);
    }

    /// While XeSS-FG's swap chain presents, XeLL alone runs,
    /// whatever Reflex and Anti-Lag 2 ask, on any card (Intel's 0x8086
    /// included); without it the choice is as before.
    #[test]
    fn xell_alone_while_xess_fg_presents() {
        use super::Latency::{AntiLag2, None, Reflex, XeLL};
        const INTEL: u32 = 0x8086;
        for vendor in [Some(NVIDIA), Some(AMD), Some(INTEL), Option::None] {
            for (reflex, anti_lag) in [(false, false), (true, false), (false, true), (true, true)] {
                let chosen = choose(vendor, reflex, anti_lag);
                assert_eq!(latency_with_xefg(true, chosen), XeLL, "{vendor:?} {reflex} {anti_lag}");
                assert_eq!(latency_with_xefg(false, chosen), chosen);
            }
        }
        assert_eq!(latency_with_xefg(false, choose(Some(AMD), true, true)), AntiLag2);
        assert_eq!(latency_with_xefg(false, choose(Some(INTEL), true, false)), Reflex);
        assert_eq!(latency_with_xefg(false, choose(Some(INTEL), false, false)), None);
    }
}
