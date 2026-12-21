//! FAVELA: no sound from the title in the launcher's preparation of the shaders
//! (`larp_gpu::prep_only`, `LARP_PREP_ONLY=1`).
//!
//! The title plays through the host's own XAudio2 (`xaudio2_9.dll`, passed through,
//! `crate::host`). In the mode its `XAudio2Create` is bound to [`create`] here, which makes
//! the engine as ever and then puts the title's mastering voice (all its sound goes through
//! it) at volume 0 for good: `IXAudio2::CreateMasteringVoice` in the engine's table of
//! methods is ours, which sets the new voice's volume to 0, and the voice's `SetVolume` is
//! ours too, which always sets 0.
//!
//! Not the session's volume (the system's mixer): Windows keeps that per program across runs,
//! and the game played afterwards is the same program. Nothing of this is bound outside the
//! mode.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use larp_pe::ImportSymbol;

/// `IXAudio2::CreateMasteringVoice`'s place in the engine's table of methods (after
/// `IUnknown`'s three, `RegisterForCallbacks`, `UnregisterForCallbacks`, `CreateSourceVoice`
/// and `CreateSubmixVoice`).
const CREATE_MASTERING_VOICE: usize = 7;
/// `IXAudio2Voice::SetVolume`'s place in a voice's table (no `IUnknown`).
const SET_VOLUME: usize = 12;

type Create = unsafe extern "system" fn(*mut *mut c_void, u32, u32) -> i32;
type CreateWithVersion = unsafe extern "system" fn(*mut *mut c_void, u32, u32, u32) -> i32;
type CreateMastering =
    unsafe extern "system" fn(*mut c_void, *mut *mut c_void, u32, u32, u32, *const u16, *const c_void, u32) -> i32;
type SetVolume = unsafe extern "system" fn(*mut c_void, f32, u32) -> i32;

static REAL_CREATE: AtomicUsize = AtomicUsize::new(0);
static REAL_CREATE_WITH_VERSION: AtomicUsize = AtomicUsize::new(0);
static REAL_CREATE_MASTERING: AtomicUsize = AtomicUsize::new(0);
static REAL_SET_VOLUME: AtomicUsize = AtomicUsize::new(0);

/// Which of XAudio2's creation functions `symbol` of `dll` is, if any: 1 `XAudio2Create`
/// (by name or ordinal 1), 2 `XAudio2CreateWithVersionInfo`.
pub(crate) fn creation(dll: &str, symbol: &ImportSymbol) -> Option<u8> {
    if !dll.to_ascii_lowercase().starts_with("xaudio2_9") {
        return None;
    }
    match symbol {
        ImportSymbol::Name { name, .. } if name == "XAudio2Create" => Some(1),
        ImportSymbol::Name { name, .. } if name == "XAudio2CreateWithVersionInfo" => Some(2),
        ImportSymbol::Ordinal(1) => Some(1),
        _ => None,
    }
}

/// What a title import of `symbol` from `dll`, the host's `real`, is bound to instead: ours,
/// for XAudio2's creation in the launcher's preparation; none otherwise.
pub(crate) fn instead(dll: &str, symbol: &ImportSymbol, real: usize) -> Option<usize> {
    if !larp_gpu::prep_only::on() {
        return None;
    }
    match creation(dll, symbol)? {
        1 => {
            REAL_CREATE.store(real, Ordering::Release);
            Some(create as *const () as usize)
        }
        _ => {
            REAL_CREATE_WITH_VERSION.store(real, Ordering::Release);
            Some(create_with_version as *const () as usize)
        }
    }
}

unsafe extern "system" fn create(out: *mut *mut c_void, flags: u32, processor: u32) -> i32 {
    // SAFETY: the host's `XAudio2Create`, stored before this was bound.
    let real: Create = unsafe { std::mem::transmute::<usize, Create>(REAL_CREATE.load(Ordering::Acquire)) };
    // SAFETY: the title's own arguments, forwarded.
    let hr = unsafe { real(out, flags, processor) };
    if hr >= 0 && !out.is_null() {
        // SAFETY: the engine the call just gave.
        unsafe { quiet_engine(*out) };
    }
    hr
}

unsafe extern "system" fn create_with_version(out: *mut *mut c_void, flags: u32, processor: u32, version: u32) -> i32 {
    // SAFETY: the host's `XAudio2CreateWithVersionInfo`, stored before this was bound.
    let real: CreateWithVersion =
        unsafe { std::mem::transmute::<usize, CreateWithVersion>(REAL_CREATE_WITH_VERSION.load(Ordering::Acquire)) };
    // SAFETY: the title's own arguments, forwarded.
    let hr = unsafe { real(out, flags, processor, version) };
    if hr >= 0 && !out.is_null() {
        // SAFETY: the engine the call just gave.
        unsafe { quiet_engine(*out) };
    }
    hr
}

/// Puts `ours` in `slot` of a table of methods (in the DLL's read-only data), keeping what was
/// there in `real` (once: a table already ours is left). Whether it is ours.
///
/// # Safety
/// `slot` is an entry of a live table of methods.
pub(crate) unsafe fn patch(slot: *mut usize, ours: usize, real: &AtomicUsize) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    // SAFETY: the caller's slot.
    if unsafe { slot.read() } == ours {
        return true;
    }
    let mut old = 0;
    // SAFETY: one pointer of a mapped image's page.
    if unsafe { VirtualProtect(slot.cast(), size_of::<usize>(), PAGE_READWRITE, &mut old) } == 0 {
        tracing::warn!(target: "larp_gpu::host", "audio: XAudio2's table of methods is not writable (the preparation is not muted, or the videos' sound is not watched)");
        return false;
    }
    // SAFETY: the slot, writable now; the real method kept before ours is seen.
    unsafe {
        real.store(slot.read(), Ordering::Release);
        slot.write(ours);
        VirtualProtect(slot.cast(), size_of::<usize>(), old, &mut old);
    }
    true
}

/// The engine's mastering voices will be made at volume 0.
///
/// # Safety
/// `engine` is null or an `IXAudio2`.
unsafe fn quiet_engine(engine: *mut c_void) {
    if engine.is_null() {
        return;
    }
    // SAFETY: a COM object starts with its table of methods.
    unsafe {
        let table = *(engine as *const *mut usize);
        patch(table.add(CREATE_MASTERING_VOICE), create_mastering_voice as *const () as usize, &REAL_CREATE_MASTERING);
    }
}

unsafe extern "system" fn create_mastering_voice(
    this: *mut c_void,
    out: *mut *mut c_void,
    channels: u32,
    rate: u32,
    flags: u32,
    device: *const u16,
    effects: *const c_void,
    category: u32,
) -> i32 {
    // SAFETY: the engine's own method, kept by `patch` before ours was put in.
    let real: CreateMastering =
        unsafe { std::mem::transmute::<usize, CreateMastering>(REAL_CREATE_MASTERING.load(Ordering::Acquire)) };
    // SAFETY: the title's own arguments, forwarded.
    let hr = unsafe { real(this, out, channels, rate, flags, device, effects, category) };
    if hr >= 0 && !out.is_null() {
        // SAFETY: the voice the call just made.
        unsafe {
            let voice = *out;
            if !voice.is_null() {
                let table = *(voice as *const *mut usize);
                if patch(table.add(SET_VOLUME), set_volume as *const () as usize, &REAL_SET_VOLUME) {
                    set_volume(voice, 0.0, 0);
                    static SAID: std::sync::Once = std::sync::Once::new();
                    SAID.call_once(|| tracing::info!(target: "larp_gpu::host", "prep-only: the title's sound is muted (its mastering voice at volume 0)"));
                }
            }
        }
    }
    hr
}

unsafe extern "system" fn set_volume(voice: *mut c_void, _volume: f32, operation: u32) -> i32 {
    // SAFETY: the voice's own method, kept by `patch` before ours was put in.
    let real: SetVolume = unsafe { std::mem::transmute::<usize, SetVolume>(REAL_SET_VOLUME.load(Ordering::Acquire)) };
    // SAFETY: the title's voice; always silent.
    unsafe { real(voice, 0.0, operation) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_xaudio2s_creation_is_taken() {
        let name = |n: &str| ImportSymbol::Name { hint: 0, name: n.into() };
        assert_eq!(creation("xaudio2_9.dll", &name("XAudio2Create")), Some(1));
        assert_eq!(creation("XAudio2_9.DLL", &ImportSymbol::Ordinal(1)), Some(1));
        assert_eq!(creation("xaudio2_9.dll", &name("XAudio2CreateWithVersionInfo")), Some(2));
        assert_eq!(creation("xaudio2_9.dll", &name("CreateAudioReverb")), None);
        assert_eq!(creation("kernel32.dll", &name("XAudio2Create")), None);
        // Outside the mode (these tests never set it) nothing is bound instead.
        assert_eq!(instead("xaudio2_9.dll", &name("XAudio2Create"), 0x1234), None);
    }

    /// A table of methods is patched once, the real method kept.
    #[test]
    fn a_table_is_patched_once() {
        static REAL: AtomicUsize = AtomicUsize::new(0);
        let mut table: Box<[usize; 16]> = Box::new(std::array::from_fn(|i| 0x1000 + i));
        let slot = &raw mut table[SET_VOLUME];
        // SAFETY: a slot of the table above.
        assert!(unsafe { patch(slot, 0xBEEF, &REAL) });
        assert_eq!(table[SET_VOLUME], 0xBEEF);
        assert_eq!(REAL.load(Ordering::Relaxed), 0x1000 + SET_VOLUME);
        let slot = &raw mut table[SET_VOLUME];
        // SAFETY: as above.
        assert!(unsafe { patch(slot, 0xBEEF, &REAL) });
        assert_eq!(REAL.load(Ordering::Relaxed), 0x1000 + SET_VOLUME, "the real one is not lost");
    }
}
