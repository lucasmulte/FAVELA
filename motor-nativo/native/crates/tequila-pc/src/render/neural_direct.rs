//! The library of Darner's releases for neural rendering, called past NGX, which refuses it: nobody signed it. From Darner's `dlss/neural.rs`
//! (GPL-3.0-or-later).
//!
//! Asked where NGX has nothing that works; `LARP_DLSS5_DIRECT=0` leaves it out. In Darner's own renderer the card's device was lost with it within half
//! a minute unless Streamline presented the frames. Here, on an RTX 5070, it worked on 10,847 pictures of 2560x1440 in 75 s without that
//! (`neural_tests.rs`). If the device is lost all the same, the next start has neural rendering off (`neural::lost`). The file is the player's, is never
//! changed, and counts only if it is exactly the one Darner knows. It answers only a caller of a certain name, so the calls go through a small library of
//! ours (`forward/nvngx.rs`), which is in the program and is written beside it.
use std::ffi::c_void;
use std::path::PathBuf;

use windows::Win32::Graphics::Direct3D12::ID3D12Device;

pub(super) const SIZE: u64 = 276_162_560;

type Create = unsafe extern "C" fn(usize, *mut c_void, i32, *mut c_void, *mut *mut c_void) -> u32;
type Evaluate = unsafe extern "C" fn(usize, *mut c_void, *const c_void, *const c_void, *const c_void) -> u32;
type Release = unsafe extern "C" fn(usize, *mut c_void) -> u32;

/// The library's functions, and ours that call them.
pub(super) struct Direct {
    create: (Create, usize),
    evaluate: (Evaluate, usize),
    release: (Release, usize),
}

impl Direct {
    /// # Safety
    /// As for NGX's own: an open list, parameters of NGX's, a place for the answer.
    pub(super) unsafe fn create(&self, list: *mut c_void, feature: i32, params: *mut c_void, handle: *mut *mut c_void) -> u32 {
        // SAFETY: the caller's.
        unsafe { self.create.0(self.create.1, list, feature, params, handle) }
    }

    /// # Safety
    /// An open list, a handle of [`Direct::create`]'s, and parameters of NGX's.
    pub(super) unsafe fn evaluate(&self, list: *mut c_void, handle: *const c_void, params: *const c_void) -> u32 {
        // SAFETY: the caller's.
        unsafe { self.evaluate.0(self.evaluate.1, list, handle, params, std::ptr::null()) }
    }

    /// # Safety
    /// A handle of [`Direct::create`]'s that no list on its way uses.
    pub(super) unsafe fn release(&self, handle: *mut c_void) {
        // SAFETY: the caller's.
        unsafe { self.release.0(self.release.1, handle) };
    }
}

/// FAVELA: this copy never calls the library past NGX's refusal.
pub(super) fn wanted() -> bool {
    false
}

pub(super) fn get(_device: &ID3D12Device, _file: Option<PathBuf>) -> Result<&'static Direct, String> {
    Err("left out of this copy".into())
}
