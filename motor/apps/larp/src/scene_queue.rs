//! The title's scene queue, watched (`LARP_SCENE_QUEUE_WATCH=1`, off unless set; build 1.0.2.1).
//!
//! The title keeps the objects of its scenes in a queue of 32-byte entries at +0x940bff0. It has
//! room for 47,500, and the cursor (the address the next entry goes to) lies right after them, at
//! +0x957f170. The append (+0x25e6310, `lock xadd` of 0x20 on the cursor) asks for no room, so
//! entry 47,501 is written over the cursor itself; the compactor (+0xd31110) then takes an object's
//! address for the queue's end and moves entries through the rest of the image's data. All of it
//! is read in the title's own instructions. That a run of ours comes near the end is not known:
//! that is what this is for. It reads the cursor a thousand times a second on a thread of its own
//! and says each new most; nothing of the title is written, and nothing is mended.
//!
//! The defect was found by alien, PengVIn patch 973e0a6 (GPL-3.0-or-later), after a crash in a
//! cutscene; the patch moves the queue. The code here is ours.

use std::time::Duration;

const SWITCH: &str = "LARP_SCENE_QUEUE_WATCH";
const QUEUE: usize = 0x940_BFF0;
const CURSOR: usize = 0x957_F170;
const ENTRY: usize = 0x20;
const ROOM: usize = (CURSOR - QUEUE) / ENTRY;

/// Where the title names the two addresses: the append's `lock xadd [cursor], rax`, and the
/// compactor's `mov rax, [cursor]` and `lea rcx, [queue]`.
const SITES: [(usize, &[u8]); 3] = [
    (0x25E_6326, &[0xF0, 0x48, 0x0F, 0xC1, 0x05, 0x41, 0x8E, 0xF9, 0x06]),
    (0xD3_1119, &[0x48, 0x8B, 0x05, 0x50, 0xE0, 0x84, 0x08]),
    (0xD3_1124, &[0x48, 0x8D, 0x0D, 0xC5, 0xAE, 0x6D, 0x08]),
];

/// The entries in the queue by its cursor; none where the cursor is not an entry's address in it
/// or the end of it. `Err`: the cursor is no address of the queue's at all.
fn entries(cursor: usize, queue: usize) -> Result<usize, usize> {
    match cursor.checked_sub(queue) {
        Some(at) if at.is_multiple_of(ENTRY) && at / ENTRY <= ROOM => Ok(at / ENTRY),
        _ => Err(cursor),
    }
}

/// Whether a new most of `n` entries is said after `said`: past it by a twentieth of the room.
fn worth_saying(n: usize, said: usize) -> bool {
    n >= said + ROOM / 20 || (n == ROOM && said < ROOM)
}

/// Starts the watch over the image mapped at `base` where it is asked for and the image is this build.
///
/// # Safety
/// The whole image is mapped at `base` for as long as the process runs.
pub unsafe fn install(base: usize, size: usize) {
    if !larp_core::switch::on(SWITCH) {
        return;
    }
    let same = |&(at, bytes): &(usize, &[u8])| {
        // SAFETY: inside the image, checked first.
        at + bytes.len() <= size && unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) } == bytes
    };
    if CURSOR + 8 > size || !SITES.iter().all(same) {
        tracing::warn!(target: "larp_gpu::host", "scene queue: not this build's code; not watched ({SWITCH})");
        return;
    }
    tracing::info!(target: "larp_gpu::host", room = ROOM, "scene queue: watched ({SWITCH}); each new most is said");
    let watch = move || {
        let (mut said, mut started, mut lost) = (0, false, false);
        loop {
            // SAFETY: the title's aligned eight bytes, mapped for good; it writes them whole.
            let cursor = unsafe { ((base + CURSOR) as *const usize).read_volatile() };
            match entries(cursor, base + QUEUE) {
                Ok(n) => {
                    started = true;
                    if worth_saying(n, said) {
                        said = n;
                        tracing::info!(target: "larp_gpu::host", entries = n, percent = n * 100 / ROOM, "scene queue: a new most");
                    }
                }
                // (Before the title sets it up the cursor is zero.)
                Err(cursor) if started && !lost => {
                    lost = true;
                    tracing::error!(
                        target: "larp_gpu::host",
                        cursor = format_args!("{cursor:#x}"),
                        most = said,
                        "scene queue: its cursor is no address of the queue's: it ran over"
                    );
                }
                Err(_) => {}
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    if let Err(e) = std::thread::Builder::new().name("scene queue watch".into()).spawn(watch) {
        tracing::warn!(target: "larp_gpu::host", error = %e, "scene queue: no thread to watch it");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_lies_right_after_the_last_entry() {
        assert_eq!(ROOM, 47_500);
        assert_eq!(QUEUE + ROOM * ENTRY, CURSOR);
        // The three instructions name the two addresses.
        for ((at, bytes), names) in SITES.into_iter().zip([CURSOR, CURSOR, QUEUE]) {
            let d = i32::from_le_bytes(bytes[bytes.len() - 4..].try_into().unwrap());
            assert_eq!(at + bytes.len() + d as usize, names);
        }
    }

    #[test]
    fn the_entries_are_told_by_the_cursor() {
        let queue = 0x1_4940_BFF0;
        assert_eq!(entries(queue, queue), Ok(0));
        assert_eq!(entries(queue + 3 * ENTRY, queue), Ok(3));
        assert_eq!(entries(queue + ROOM * ENTRY, queue), Ok(ROOM));
        assert_eq!(entries(0, queue), Err(0), "not set up yet");
        assert!(entries(queue + (ROOM + 1) * ENTRY, queue).is_err());
        assert!(entries(0x7_7A3B_4C58, queue).is_err(), "an object's address written over it");
    }

    #[test]
    fn a_new_most_is_said_by_twentieths_and_at_the_end() {
        assert!(!worth_saying(0, 0) && !worth_saying(ROOM / 20 - 1, 0));
        assert!(worth_saying(ROOM / 20, 0));
        assert!(!worth_saying(3000, 2375) && worth_saying(4750, 2375));
        assert!(worth_saying(ROOM, ROOM - 5) && !worth_saying(ROOM, ROOM));
    }
}
