//! `LARP_RT_ROOM` (on, cards of 10 GiB and more): the room the title gives what moves among the
//! things rays can hit, the highest quality's at the two middle qualities of its ray tracing too.
//!
//! The title chooses it once by the quality (+0x325E740, called at +0xBFB0D8). At the highest it has
//! room for 1,024 objects that move, 0x600000 corners of theirs in a frame and 700 MiB of structures;
//! at the two below for 384, 0x300000 and 500 MiB (250 on the small console); at the lowest for 384,
//! 0x100000 and 250. What does not fit in a frame is refused (+0x751C0): that car or person is in no
//! reflection and no shadow of the ray tracing, and one that is too much for the corners closes the
//! room to all behind it. So in a crowded street the lower qualities leave things out that the
//! highest has, and others from one frame to the next.
//!
//! Here the function is asked once more, for the highest quality's room, where a middle quality was
//! chosen. The one other thing it writes, whether animated things count at all (+0x840D8E2, its last
//! store), is put back to what it is for the quality chosen, so what the player chose stays. Until the
//! title's own room is full the same objects are in it. It costs some 200 MiB of video memory from the
//! start, by the title's numbers. What keeps the title's room:
//! - The lowest quality: it would cost 450 MiB, and whoever chooses it wants the least work.
//! - A title that takes itself for the small console (its function gives 250 MiB then, not 500):
//!   other buffers of its ray tracing are smaller there, and the large room beside them was not shown
//!   to be safe.
//! - A card of less than 10 GiB, or one not known. One sold with 10 GB mostly says a little less, so
//!   in practice this is for 12 GB and more.
//!
//! How full it gets is said by [`super::more_pools`] (`LARP_POOL_WATCH`).
//!
//! From larp-more-better 0.9.0 (GPL-3.0-or-later), by way of Tequila 0.7.2 and NEAT's `ray_pool.rs`;
//! read again in the title's instructions, the code is ours.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::Image;

pub const SWITCH: &str = "LARP_RT_ROOM";

/// The one call of the function that chooses, and the function: `(quality)`, 0 to 3.
pub const CALL: (usize, [u8; 5]) = (0xBF_B0D8, [0xE8, 0x63, 0x36, 0x66, 0x02]);
const CHOOSE: usize = 0x325_E740;
/// The function whole, by [`super::fnv`].
const CHOOSE_CODE: (usize, u64) = (0xEF, 0x9E30_02EE_3D94_CBBB);
/// Whether there is room for the 1,024 (u8), and for how many corners in a frame (u32).
pub const MANY: usize = 0x842_07D8;
pub const CORNERS: usize = 0x842_07DC;
/// The memory for its structures (u64), and what a middle quality has of it on the large console.
const BUDGET: usize = 0x842_07E0;
const MIDDLE_BUDGET: u64 = 0x1F40_0000;
/// Whether animated things count (u8): `mov [ANIMATED], al; add rsp, 28h; ret`, the function's end.
const ANIMATED: usize = 0x840_D8E2;
const LAST: (usize, &[u8]) = (0x325_E824, &[0x88, 0x05, 0xB8, 0xF0, 0x1A, 0x05, 0x48, 0x83, 0xC4, 0x28, 0xC3]);

const HIGHEST: u32 = 3;
/// The least video memory for the large room.
const ROOMY_MB: u64 = 10 * 1024;

static BASE: AtomicUsize = AtomicUsize::new(0);

/// The quality the room is asked for on a card of `mb`, where the title gave `budget` for `quality`.
fn asked(quality: u32, budget: u64, mb: Option<u64>) -> u32 {
    let more = matches!(quality, 1 | 2) && budget == MIDDLE_BUDGET && mb.is_some_and(|mb| mb >= ROOMY_MB);
    if more { HIGHEST } else { quality }
}

extern "system" fn choose(quality: u32) {
    let base = BASE.load(Ordering::Acquire);
    // (The title makes its device and its first resources well before this. A card not known all the
    // same counts as a small one: `video_mb=0` in the line below.)
    let mb = larp_hle::adapter_memory_mb();
    // SAFETY: the function this call named, compared at the start, with its own argument, on the thread
    // that made the call. It only writes what every quality writes, so a second call takes the first
    // one's place whole; then its last store again. Its budget is a u64 of the title's.
    let room = unsafe {
        let title = std::mem::transmute::<usize, extern "system" fn(u32)>(base + CHOOSE);
        title(quality);
        let room = asked(quality, ((base + BUDGET) as *const u64).read_volatile(), mb);
        if room != quality {
            title(room);
            ((base + ANIMATED) as *mut u8).write_volatile(u8::from(quality == HIGHEST));
        }
        room
    };
    tracing::info!(target: "larp_gpu::host", quality, room, video_mb = mb.unwrap_or(0), "title guard: ray tracing's room for what moves, by the quality `room` ({SWITCH})");
}

/// # Safety
/// As [`super::install`].
pub unsafe fn install(image: Image) -> Result<(), String> {
    if !image.hashes_to(CHOOSE, CHOOSE_CODE.0, CHOOSE_CODE.1) {
        return Err(super::other_code(CHOOSE));
    }
    if let Some(why) = image.other(&[(CALL.0, &CALL.1), LAST]) {
        return Err(why);
    }
    BASE.store(image.base, Ordering::Release);
    // SAFETY: a direct call of the mapped image, compared just now; the hook has the signature.
    unsafe { larp_loader::call_site(image.base + CALL.0, &CALL.1, choose as *const () as usize) }.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_and_the_last_store_name_what_they_should() {
        let to = |at: usize, d: &[u8]| at.wrapping_add_signed(i32::from_le_bytes(d.try_into().unwrap()) as isize);
        assert_eq!(to(CALL.0 + 5, &CALL.1[1..]), CHOOSE);
        assert_eq!(to(LAST.0 + 6, &LAST.1[2..6]), ANIMATED);
        assert_eq!(CHOOSE + CHOOSE_CODE.0, LAST.0 + LAST.1.len(), "the whole function");
    }

    #[test]
    fn only_a_middle_quality_on_a_large_card_and_console_has_more_room() {
        let of = |budget, mb| [0, 1, 2, 3].map(|q| asked(q, budget, mb));
        assert_eq!(of(MIDDLE_BUDGET, Some(24_000)), [0, 3, 3, 3]);
        assert_eq!(of(MIDDLE_BUDGET, Some(8_188)), [0, 1, 2, 3], "a small card");
        assert_eq!(of(MIDDLE_BUDGET, None), [0, 1, 2, 3], "a card not known");
        assert_eq!(of(0xFA0_0000, Some(24_000)), [0, 1, 2, 3], "the small console");
    }
}
