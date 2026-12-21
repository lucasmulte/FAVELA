//! The host's XAudio2, through which only the title's videos (Bink) play: its critical errors
//! and gaps, told when they happen.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// `IXAudio2`'s table: `Release`, `RegisterForCallbacks`, `GetPerformanceData`.
const RELEASE: usize = 2;
const REGISTER: usize = 3;
const PERFORMANCE: usize = 11;

type Create = unsafe extern "system" fn(*mut *mut c_void, u32, u32) -> i32;
type CreateWithVersion = unsafe extern "system" fn(*mut *mut c_void, u32, u32, u32) -> i32;
type Release = unsafe extern "system" fn(*mut c_void) -> u32;

static REAL_CREATE: AtomicUsize = AtomicUsize::new(0);
static REAL_CREATE_WITH_VERSION: AtomicUsize = AtomicUsize::new(0);
static REAL_RELEASE: AtomicUsize = AtomicUsize::new(0);
/// The live engines and their gaps last told.
static ENGINES: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

fn engines() -> MutexGuard<'static, Vec<(usize, u32)>> {
    ENGINES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Our `IXAudio2EngineCallback`.
#[repr(C)]
struct Callback {
    table: &'static [usize; 3],
}

/// `XAUDIO2_PERFORMANCE_DATA` (packed to 1 byte by Windows; every field lies aligned).
#[repr(C)]
#[derive(Default)]
struct Performance {
    cycles: [u64; 2],
    /// Least and most cycles of a quantum, memory, latency, gaps, then counts of voices.
    words: [u32; 12],
}
const LATENCY: usize = 3;
const GLITCHES: usize = 4;

unsafe extern "system" fn pass(_: *mut c_void) {}

unsafe extern "system" fn critical(_: *mut c_void, error: i32) {
    tracing::warn!(target: "larp_gpu::host", error = %format_args!("{:#010x}", error as u32), "audio: XAudio2 (the title's videos) lost its device");
}

/// What a title import of XAudio2's creation is bound to (`kind` as `quiet_audio::creation`
/// says), if the output is watched.
pub(crate) fn instead(kind: u8, real: usize) -> Option<usize> {
    if !super::watch_on() {
        return None;
    }
    if kind == 1 {
        REAL_CREATE.store(real, Ordering::Release);
        Some(create as *const () as usize)
    } else {
        REAL_CREATE_WITH_VERSION.store(real, Ordering::Release);
        Some(create_with_version as *const () as usize)
    }
}

unsafe extern "system" fn create(out: *mut *mut c_void, flags: u32, processor: u32) -> i32 {
    // SAFETY: the host's `XAudio2Create`, stored before this was bound, and its caller's arguments.
    unsafe {
        let real: Create = std::mem::transmute(REAL_CREATE.load(Ordering::Acquire));
        let hr = real(out, flags, processor);
        made(hr, out);
        hr
    }
}

unsafe extern "system" fn create_with_version(out: *mut *mut c_void, flags: u32, processor: u32, version: u32) -> i32 {
    // SAFETY: as `create`, of `XAudio2CreateWithVersionInfo`.
    unsafe {
        let real: CreateWithVersion = std::mem::transmute(REAL_CREATE_WITH_VERSION.load(Ordering::Acquire));
        let hr = real(out, flags, processor, version);
        made(hr, out);
        hr
    }
}

/// # Safety
/// `out` is null or, if `hr` is a success, holds a live engine.
unsafe fn made(hr: i32, out: *mut *mut c_void) {
    static CALLBACK: OnceLock<Callback> = OnceLock::new();
    static TABLE: OnceLock<[usize; 3]> = OnceLock::new();
    if hr < 0 {
        tracing::warn!(target: "larp_gpu::host", error = %format_args!("{:#010x}", hr as u32), "audio: XAudio2 (the title's videos) could not be made");
        return;
    }
    let pass = pass as *const () as usize;
    let callback = CALLBACK.get_or_init(|| Callback { table: TABLE.get_or_init(|| [pass, pass, critical as *const () as usize]) });
    // SAFETY: the engine just made; the callback lives for ever.
    unsafe {
        if out.is_null() || (*out).is_null() {
            return;
        }
        let engine = *out;
        let table = *(engine as *const *mut usize);
        let register: unsafe extern "system" fn(*mut c_void, *const Callback) -> i32 = std::mem::transmute(*table.add(REGISTER));
        register(engine, callback);
        // An engine whose end is not seen could not be asked safely later.
        if crate::quiet_audio::patch(table.add(RELEASE), release as *const () as usize, &REAL_RELEASE) {
            engines().push((engine as usize, 0));
        }
    }
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // Held over the real one: `tell` never asks an engine that ends.
    let mut engines = engines();
    // SAFETY: the engine's own method, kept by `patch`.
    let left = unsafe {
        let real: Release = std::mem::transmute(REAL_RELEASE.load(Ordering::Acquire));
        real(this)
    };
    if left == 0 {
        engines.retain(|(e, _)| *e != this as usize);
    }
    left
}

/// Tells of new gaps of the live engines.
pub(super) fn tell() {
    for (engine, told) in engines().iter_mut() {
        let mut data = Performance::default();
        // SAFETY: a live engine: its end waits for the lock held here.
        unsafe {
            let table = *(*engine as *const *const usize);
            let performance: unsafe extern "system" fn(*mut c_void, *mut Performance) = std::mem::transmute(*table.add(PERFORMANCE));
            performance(*engine as *mut c_void, &mut data);
        }
        let glitches = data.words[GLITCHES];
        if std::mem::replace(told, glitches) != glitches {
            tracing::info!(target: "larp_gpu::host", glitches, latency = data.words[LATENCY], "audio: gaps in XAudio2 (the title's videos) so far");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_performance_data_is_as_long_as_windows_has_it() {
        assert_eq!(size_of::<Performance>(), 64);
    }

    /// The host's XAudio2, made and ended through ours. Nothing is played.
    #[test]
    #[ignore = "needs xaudio2_9.dll"]
    fn an_engine_is_watched_until_it_ends() {
        let real = crate::host::function("xaudio2_9.dll", "XAudio2Create").expect("xaudio2_9.dll");
        let ours = instead(1, real).expect("the watch is on by default");
        let mut engine = std::ptr::null_mut();
        // SAFETY: `create` has the signature of `XAudio2Create`; the engine is ended once.
        unsafe {
            let create: Create = std::mem::transmute(ours);
            assert!(create(&mut engine, 0, 1) >= 0);
            assert_eq!(engines().len(), 1);
            tell();
            let end: Release = std::mem::transmute(*(*(engine as *const *const usize)).add(RELEASE));
            assert_eq!(end(engine), 0);
        }
        assert!(engines().is_empty());
    }
}
