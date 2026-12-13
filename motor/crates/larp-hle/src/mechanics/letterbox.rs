//! No cinema bars, build 1.0.2.1 only: the row `no_letterbox` of the F10 tab Mecânicas
//! (`LARP_NO_LETTERBOX`), off by default.
//!
//! From skuza-oss/vodka PR #340 ("Remove letterboxing", weedude12, GPL-3.0); the place in the
//! game's code was found by DriveLab (codefloe.com/eswrg1243124srg/DriveLab, MIT,
//! `src/helpers/test_letterbox_code.py`). The instruction that makes the bars' height,
//! `vmulps xmm0, xmm2, xmm0` (`c5 e8 59 c0`) at title+0x1914942, becomes
//! `vxorps xmm0, xmm2, xmm2` (`c5 e8 57 c2`): the height is always 0, so no bar is made and none
//! slides in, and the scene already drawn behind them shows, not stretched. The intro's title
//! cards are a movie with the bars in its frames and keep them.
//!
//! FAVELA: the bytes before, at and after the instruction are compared at every start, the option
//! on or off, so the row can say when the build differs; the two bytes are written only with the
//! option on at the start (game code is not rewritten while the game runs: a change waits for the
//! next start).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use super::{INSTALLED, NOT_TRIED, REFUSED};

/// The instruction that makes the bars' height.
pub(crate) const SITE: usize = 0x0191_4942;
/// What is compared: the instruction before (`vmovsd xmm2, [rip+..]`), the one patched, the one
/// after (`vmovlps [rip+..], xmm0`).
pub(crate) const GUARDS: [(usize, &[u8]); 3] = [
    (0x0191_4932, &[0xC5, 0xFB, 0x10, 0x15, 0x92, 0xCD, 0xFA, 0x07]),
    (SITE, &[0xC5, 0xE8, 0x59, 0xC0]),
    (0x0191_4946, &[0xC5, 0xF8, 0x13, 0x05, 0x8A, 0xCD, 0xFA, 0x07]),
];
/// The instruction's last two bytes, before and after: `vmulps xmm0, xmm2, xmm0` to
/// `vxorps xmm0, xmm2, xmm2`.
const FROM: [u8; 2] = [0x59, 0xC0];
const TO: [u8; 2] = [0x57, 0xC2];

/// What the row asks for (the file at the start, the menus after).
static WANTED: AtomicBool = AtomicBool::new(false);
/// The bars' height is 0 in this run.
static PATCHED: AtomicBool = AtomicBool::new(false);
static STATE: AtomicU8 = AtomicU8::new(NOT_TRIED);

/// Sets the row (`super::set`); it reaches the game at the next start.
pub fn set(on: bool) {
    WANTED.store(on, Ordering::Release);
}

/// How the row stands, for the menus.
pub fn status() -> String {
    super::status_text(&STATE, PATCHED.load(Ordering::Acquire))
}

/// The row does nothing in this run (another build): said by the menus.
pub fn refuse(why: &str) {
    STATE.store(REFUSED, Ordering::Release);
    tracing::debug!(why, "cinema bars: not patched");
}

/// The first place of [`GUARDS`] whose bytes differ in `image` (`rva`, length: the bytes there,
/// `None` outside it), as `(rva, found)`; `None` when all are the build's.
fn differing(image: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Option<(usize, Option<Vec<u8>>)> {
    GUARDS.iter().find_map(|&(rva, bytes)| {
        let found = image(rva, bytes.len());
        (found.as_deref() != Some(bytes)).then_some((rva, found))
    })
}

/// Compares the bars' instruction and, with the row on, makes their height 0 (`super::install`).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    // SAFETY: reads of the caller's mapped code, inside its `.text` (the build's places).
    let image = |rva: usize, n: usize| Some(unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec());
    if let Some((rva, found)) = differing(&image) {
        STATE.store(REFUSED, Ordering::Release);
        tracing::warn!(
            "cinema bars: title+{rva:#x} is {found:02x?}, not build 1.0.2.1's: the option does nothing"
        );
        return;
    }
    STATE.store(INSTALLED, Ordering::Release);
    if !WANTED.load(Ordering::Acquire) {
        return;
    }
    // SAFETY: the bytes around and at the site compared above, no title code runs yet; the
    // write keeps the instruction's length (4 bytes, the last two changed).
    match unsafe { larp_loader::patch(base + SITE + 2, &FROM, &TO) } {
        Ok(()) => {
            PATCHED.store(true, Ordering::Release);
            tracing::info!("cinema bars: removed, their height made 0 at title+{SITE:#x} (vmulps -> vxorps; found by DriveLab)");
        }
        Err(e) => {
            STATE.store(REFUSED, Ordering::Release);
            tracing::warn!("cinema bars: not patched: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_compared_are_the_bytes_of_the_players_1_0_2_1_image_and_any_byte_off_is_refused() {
        // Read in the player's own image (game_scarlett_master.exe, 12/12/2026).
        let read: [(usize, &[u8]); 3] = [
            (0x191_4932, &[0xc5, 0xfb, 0x10, 0x15, 0x92, 0xcd, 0xfa, 0x07]),
            (0x191_4942, &[0xc5, 0xe8, 0x59, 0xc0]),
            (0x191_4946, &[0xc5, 0xf8, 0x13, 0x05, 0x8a, 0xcd, 0xfa, 0x07]),
        ];
        assert_eq!(GUARDS, read);
        assert_eq!(GUARDS[1].1[2..], FROM);
        let image = |but: Option<(usize, usize)>| {
            move |rva: usize, n: usize| -> Option<Vec<u8>> {
                let (r, bytes) = GUARDS.iter().find(|(r, _)| *r == rva)?;
                let mut bytes = bytes.to_vec();
                if let Some((at, i)) = but
                    && at == *r
                {
                    bytes[i] ^= 1;
                }
                bytes.get(..n).map(<[u8]>::to_vec)
            }
        };
        assert_eq!(differing(&image(None)), None);
        for (rva, bytes) in GUARDS {
            for i in [0, bytes.len() - 1] {
                assert_eq!(differing(&image(Some((rva, i)))).map(|d| d.0), Some(rva), "{rva:#x} byte {i}");
            }
        }
        assert!(differing(&|_, _| None).is_some());
    }
}
