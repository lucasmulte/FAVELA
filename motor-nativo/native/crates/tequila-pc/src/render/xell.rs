//! Intel's Xe Low Latency by itself (`xell = on`, `libxell.dll` beside the upscaler's library), while XeSS makes no pictures.
//!
//! With XeSS' generated pictures the library is at work whatever the setting says ([`super::xefg`]: it generates nothing without it), with a context of
//! that swap chain's. Here it has one of our own: the library holds the game's tick until the card can take its frame, as NVIDIA's driver does, and is
//! told where a frame's simulation, its lists and its present begin and end, at the same places and with the same numbers ([`super::reflex`]). NVIDIA
//! Reflex and AMD's Anti-Lag 2 stay off then, never two of them. On a card the library does not take, the log says so once and those go on as asked.
//!
//! After FAVELA's engine, `crates/larp-gpu/src/xefg.rs` (GPL-3.0-or-later), and Intel's `xell.h` and `xell_d3d12.h` of the XeSS SDK. Nothing of Intel's
//! comes with this program: the library is the player's, in the folder `xess`. Not tried on an Intel card.
use std::ffi::{CStr, c_void};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::core::Interface;

type Handle = *mut c_void;

/// `xell_sleep_params_t`: the shortest frame in microseconds, and the mode's and the boost's bits.
#[repr(C)]
struct Sleep {
    least: u32,
    on: u32,
}

struct Api {
    create: unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32,
    mode: unsafe extern "C" fn(Handle, *const Sleep) -> i32,
    sleep: unsafe extern "C" fn(Handle, u32) -> i32,
    mark: unsafe extern "C" fn(Handle, u32, u32) -> i32,
    destroy: unsafe extern "C" fn(Handle) -> i32,
}

/// A context, which goes with the last who uses it.
struct Context {
    api: &'static Api,
    handle: usize,
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: a live context that nobody else has.
        let code = unsafe { (self.api.destroy)(self.handle as Handle) };
        if code < 0 {
            tracing::warn!("XeLL: its context does not go ({code})");
        }
    }
}

static WANTED: AtomicBool = AtomicBool::new(false);
static API: OnceLock<Result<Api, String>> = OnceLock::new();
/// It failed on this card: over for this run.
static FAILED: OnceLock<String> = OnceLock::new();
static NOW: Mutex<Option<Arc<Context>>> = Mutex::new(None);
/// Sleeps and their microseconds since the last line.
static COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The setting, from any thread at any time.
pub(crate) fn set(on: bool) {
    if WANTED.swap(on, Relaxed) && !on {
        leave();
    }
}

fn now() -> std::sync::MutexGuard<'static, Option<Arc<Context>>> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether it holds the ticks: asked for, no swap chain of XeSS' own has it, and the library took the card. (Nothing but a look at a switch while it is
/// not asked for.)
pub(super) fn at_work() -> bool {
    WANTED.load(Relaxed) && FAILED.get().is_none() && !super::generate::by_intel() && context().is_some()
}

fn context() -> Option<Arc<Context>> {
    let mut now = now();
    if now.is_none() && FAILED.get().is_none() {
        // (A tick before there is a device: the next asks again.)
        let card = super::card::get()?;
        match make(card.device.as_raw()) {
            Ok(made) => {
                tracing::info!("XeLL: Intel's low latency is at work by itself; Reflex and Anti-Lag 2 stay off");
                *now = Some(Arc::new(made));
            }
            Err(why) => {
                tracing::info!("XeLL: not there without XeSS' pictures: {why}");
                let _ = FAILED.set(why);
            }
        }
    }
    now.clone()
}

fn make(device: *mut c_void) -> Result<Context, String> {
    let api = API.get_or_init(load).as_ref().map_err(Clone::clone)?;
    let mut handle = null_mut();
    // SAFETY: the renderer's device, room for the context, and a structure as the header has it.
    unsafe {
        let code = (api.create)(device, &mut handle);
        if code < 0 || handle.is_null() {
            return Err(format!("the library does not take this card ({code})"));
        }
        let made = Context { api, handle: handle as usize };
        match (api.mode)(handle, &Sleep { least: 0, on: 1 }) {
            code if code < 0 => Err(format!("the library does not go on ({code})")),
            _ => Ok(made),
        }
    }
}

/// The context goes: it is not wanted any more, or a swap chain of XeSS' own is about to make one of its own for the same device.
pub(super) fn leave() {
    let Some(old) = now().take() else { return };
    // (A tick may be in its sleep just now; it holds the context until it wakes.)
    let until = Instant::now() + Duration::from_millis(200);
    while Arc::strong_count(&old) > 1 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Holds the tick of `frame` as long as the card can spare it.
pub(super) fn sleep(frame: u64) -> bool {
    // (Not under the lock: the marks of the frame before come from other threads meanwhile.)
    let Some(of) = now().clone() else { return false };
    let began = Instant::now();
    // SAFETY: a live context.
    let code = unsafe { (of.api.sleep)(of.handle as Handle, frame as u32) };
    COUNTS[0].fetch_add(1, Relaxed);
    COUNTS[1].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    code >= 0
}

/// `kind`: `xell_latency_marker_type_t`, whose first six are the driver's own.
pub(super) fn mark(frame: u64, kind: u32) -> bool {
    let Some(of) = now().clone() else { return false };
    // SAFETY: a live context.
    unsafe { (of.api.mark)(of.handle as Handle, frame as u32, kind) >= 0 }
}

/// For the menu: how it stands now (empty: off, or at work).
pub(crate) fn status() -> String {
    if !WANTED.load(Relaxed) || super::generate::by_intel() {
        return String::new();
    }
    match FAILED.get() {
        Some(why) => format!("XeLL is not there: {why}"),
        None => String::new(),
    }
}

/// What was counted since the last line; none while it does not hold the ticks.
pub(super) fn line() -> Option<String> {
    let [sleeps, us] = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
    (sleeps != 0).then(|| format!("XeLL: {sleeps} sleeps before a tick, {:.1} ms each", us as f64 / 1000.0 / sleeps as f64))
}

const LIBRARY: &str = "libxell.dll";

fn load() -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    let file = super::xess::folders().map(|folder| folder.join(LIBRARY)).find(|file| file.is_file());
    let file = file.ok_or_else(|| format!("{LIBRARY} is not in the folder xess beside the program, nor in LARP_XESS_PATH"))?;
    let wide: Vec<u16> = file.to_string_lossy().encode_utf16().chain([0]).collect();
    // SAFETY: a path with its end.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if module.is_null() {
        return Err(format!("{LIBRARY} does not load"));
    }
    let find = |name: &CStr| {
        // SAFETY: a loaded library and a name with its end.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }.map(|f| f as usize).ok_or_else(|| format!("it has no {}", name.to_string_lossy()))
    };
    macro_rules! f {
        ($name:literal) => {
            // SAFETY: the library's function, as its header declares it.
            unsafe { std::mem::transmute::<usize, _>(find($name)?) }
        };
    }
    Ok(Api {
        create: f!(c"xellD3D12CreateContext"),
        mode: f!(c"xellSetSleepMode"),
        sleep: f!(c"xellSleep"),
        mark: f!(c"xellAddMarkerData"),
        destroy: f!(c"xellDestroyContext"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_being_asked_for_it_is_no_ones_and_says_nothing() {
        assert_eq!(size_of::<Sleep>(), 8);
        assert!(!at_work() && !sleep(1) && !mark(1, 0) && status().is_empty() && line().is_none());
        leave();
    }
}
