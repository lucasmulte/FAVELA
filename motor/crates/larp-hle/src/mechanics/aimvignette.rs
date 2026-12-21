//! No vignette while aiming or moving fast, build 1.0.2.1 only: the row `aim_vignette` of the F10
//! tab Imagem (`LARP_AIM_VIGNETTE`), the game's own (on) by default.
//!
//! Each frame the game looks at the camera's state and, while aiming or moving fast, lays a modifier
//! of the time of day's over the picture (`SPOTMETER_aiming`, `SPOTMETER_fast`): a black vignette,
//! and another spot the exposure is metered on. A short `jne` ahead of each of the two blocks skips
//! it when the state is another; with the row off both become `jmp`, so neither block runs. Where
//! the two are was found by ZiZc3's VI-Patch (PS5 build) and taken to this build by Darner
//! (TrustNo1, GPL-3.0), as released in skuza-oss/vodka; the code here is ours.
//!
//! As the cinema bars (`super::letterbox`): the bytes are compared at every start, so the row can say
//! when the build differs, and written only with the row off at the start, both or neither.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use super::{INSTALLED, NOT_TRIED, REFUSED};

/// The test ahead of each block, ending in the `jne rel8` that skips it.
pub(crate) const GUARDS: [(usize, &[u8]); 2] = [
    // cmp byte [rip+..], 1; jne +27h
    (0x0049_6AAF, &[0x80, 0x3D, 0xF6, 0x0F, 0x70, 0x07, 0x01, 0x75, 0x27]),
    // test al, 40h; sete cl; or cl, bl; test cl, 1; jne +43h
    (0x0049_6B47, &[0xA8, 0x40, 0x0F, 0x94, 0xC1, 0x08, 0xD9, 0xF6, 0xC1, 0x01, 0x75, 0x43]),
];
const JNE: u8 = 0x75;
const JMP: u8 = 0xEB;

/// What the row asks for: the game's own vignette kept.
static KEPT: AtomicBool = AtomicBool::new(true);
/// The blocks are skipped in this run.
static PATCHED: AtomicBool = AtomicBool::new(false);
static STATE: AtomicU8 = AtomicU8::new(NOT_TRIED);

/// Sets the row (`crate::settings`); it reaches the game at the next start.
pub fn keep(kept: bool) {
    KEPT.store(kept, Ordering::Release);
}

/// How the row stands, for the menus.
pub fn status() -> String {
    super::status_text(&STATE, PATCHED.load(Ordering::Acquire))
}

/// The row does nothing in this run (another build): said by the menus.
pub fn refuse(why: &str) {
    STATE.store(REFUSED, Ordering::Release);
    tracing::debug!(why, "aiming vignette: not patched");
}

/// Where each guard's `jne` is, and its two bytes.
fn jumps() -> [(usize, [u8; 2]); 2] {
    GUARDS.map(|(rva, bytes)| {
        let at = bytes.len() - 2;
        (rva + at, [bytes[at], bytes[at + 1]])
    })
}

/// Compares the two guards and, with the row off, has both blocks skipped (`super::install`).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    for (rva, bytes) in GUARDS {
        // SAFETY: a read of the caller's mapped code, inside its `.text` (the build's place).
        let found = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) };
        if found != bytes {
            STATE.store(REFUSED, Ordering::Release);
            tracing::warn!("aiming vignette: title+{rva:#x} is {found:02x?}, not build 1.0.2.1's: the option does nothing");
            return;
        }
    }
    STATE.store(INSTALLED, Ordering::Release);
    if KEPT.load(Ordering::Acquire) {
        return;
    }
    let [(first, a), (second, b)] = jumps();
    // SAFETY: both places compared above, no title code runs yet; each write is a whole `jne rel8`
    // made a `jmp rel8` of the same displacement.
    let done = unsafe {
        larp_loader::patch(base + first, &a, &[JMP, a[1]]).and_then(|()| {
            larp_loader::patch(base + second, &b, &[JMP, b[1]]).inspect_err(|_| {
                // Neither alone.
                let _ = larp_loader::patch(base + first, &[JMP, a[1]], &a);
            })
        })
    };
    match done {
        Ok(()) => {
            PATCHED.store(true, Ordering::Release);
            tracing::info!("aiming vignette: left out (aim_vignette): jne -> jmp at title+{first:#x} and title+{second:#x}");
        }
        Err(e) => {
            STATE.store(REFUSED, Ordering::Release);
            tracing::warn!("aiming vignette: not patched: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_guard_ends_in_a_short_jump_forward_over_its_block() {
        let [(first, a), (second, b)] = jumps();
        assert_eq!((first, second), (0x49_6AB6, 0x49_6B51));
        for j in [a, b] {
            assert!(j[0] == JNE && j[1] > 0 && j[1] < 0x80);
        }
        // The first block ends before the second's guard begins.
        assert!(first + 2 + usize::from(a[1]) <= GUARDS[1].0);
    }
}
