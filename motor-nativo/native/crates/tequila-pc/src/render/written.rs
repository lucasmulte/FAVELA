//! How much of a buffer the engine has written when it unlocks it.
//!
//! The engine has large buffers that it fills from the first byte on every frame, as far as it has something to put there, and it unlocks them without
//! a word about how far that was. All of such a buffer was read and compared for the card then ([`super::buffers`]): of 14 MiB in a frame 12 were as
//! they had been. The functions here fill theirs in one go (a copy of so many entries, or a loop over them), and how many entries it was still stands
//! where they had it from at the unlock. What lies behind is as it was at the unlock before, or as it was when the buffer was made, and that the card has.
//!
//! So a buffer is copied as far as it was written only if it lies where it did ([`Left::knows`]): the first unlock after it was made goes whole.
//!
//! `LARP_PC_RENDER_WRITTEN=0`: all of them is looked at, as of any other buffer. `=check`: looks at each whether the card has all of it afterwards
//! (slow; the `buffers:` line says what came of it, and each that is wrong is an error in the log).
//!
//! From Mandy (OreoFR, `render/written.rs`, `6ef00b43`), with the places NEAT knows beside its own (clemthohere, `render/written.rs`, `ffa39a9`), both
//! GPL-3.0-or-later. Each place here was read in the engine's code: what it writes begins at the first byte and has no gaps. One of NEAT's is left out,
//! the rows about geometry (`+0x16F0421`), which are written from many places.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::title::get;

/// How many entries there are.
enum Many {
    /// In the title's data, 32 bits.
    At(usize),
    /// What the caller has in ebx at the unlock, or in si.
    InEbx,
    InSi,
}
use Many::{At, InEbx, InSi};

/// Behind the call of the unlock; how many entries; bytes of one.
const FILLERS: [(usize, Many, u32); 10] = [
    // Instances for rays, by the function that makes ready what a structure is built from: it leaves out those the rays are not to meet.
    // (With `LARP_PC_TLAS_TRIM=0` only. Else `hooks::instances_unlock` has this call, and says itself how far the list was written.)
    (0x7_58E8, InEbx, 0x40),
    // For each of these, which of the scene's things it is.
    (0x16E_FF00, InEbx, 2),
    // How what moves in a file's structure is turned.
    (0x16F_03A0, At(0x840_DCAC), 8),
    // The pass that collects the instances for rays: tables the engine copies out of its own memory.
    (0x16F_0544, InSi, 0x44),
    (0x16F_0668, At(0x840_644C), 0x30),
    (0x16F_0735, At(0x840_645C), 4),
    (0x16F_0805, At(0x840_6484), 0x14),
    (0x16F_1E59, At(0x840_C804), 0xB0),
    (0xB5_C87A, At(0x983_C150), 0x40),
    (0x27B_0487, At(0x78A_99B0), 0x200),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Way {
    Whole,
    Parts,
    Checked,
}

fn way() -> Way {
    static WAY: OnceLock<Way> = OnceLock::new();
    *WAY.get_or_init(|| way_of(std::env::var("LARP_PC_RENDER_WRITTEN").ok().as_deref()))
}

fn way_of(value: Option<&str>) -> Way {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => Way::Whole,
        Some("check") => Way::Checked,
        _ => Way::Parts,
    }
}

/// The bytes from the first on that the engine has written, by where it called the unlock from (`back`, an address in the title that begins at `base`)
/// and what it had in rbx and rsi there. `None`: not known.
///
/// # Safety
/// The title's program lies at `base`.
pub(super) unsafe fn bytes(base: usize, back: usize, rbx: usize, rsi: usize) -> Option<u64> {
    if way() == Way::Whole {
        return None;
    }
    let (_, many, each) = FILLERS.iter().find(|f| f.0 == back.wrapping_sub(base))?;
    let many = match *many {
        // SAFETY: the caller's: data of the title's, which the thread that calls has just used.
        At(rva) => unsafe { get::<u32>(base + rva) },
        InEbx => rbx as u32,
        InSi => u32::from(rsi as u16),
    };
    // (The engine reckons with 32 bits. More than the buffer has is the caller's to leave.)
    Some(u64::from(many) * u64::from(*each))
}

/// What was left out, and what [`Way::Checked`] saw.
#[derive(Default)]
pub(super) struct Left {
    /// By address, how long: buffers whose every byte came to the card since they were made there.
    whole: Mutex<HashMap<u64, u64>>,
    unlocks: AtomicU64,
    bytes: AtomicU64,
    /// By address: what the card has there, if no more than what is copied came to it.
    has: Mutex<HashMap<u64, Vec<u8>>>,
    looked: AtomicU64,
    wrong: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Left {
    /// Whether the card has all of the buffer at `address` as the unlock before this one left it. If not it is to come whole now, and is known then.
    pub(super) fn knows(&self, address: u64, len: u64) -> bool {
        lock(&self.whole).insert(address, len) == Some(len)
    }

    /// `written` of the `len` bytes at `address` were copied, from `from`.
    ///
    /// # Safety
    /// `from` is readable for `len` bytes.
    pub(super) unsafe fn out(&self, address: u64, from: usize, written: u64, len: u64) {
        if written < len {
            self.unlocks.fetch_add(1, Relaxed);
            self.bytes.fetch_add(len - written, Relaxed);
        }
        if way() == Way::Checked {
            // SAFETY: the caller's.
            self.look(address, unsafe { std::slice::from_raw_parts(from as *const u8, len as usize) }, written as usize);
        }
    }

    fn look(&self, address: u64, now: &[u8], written: usize) {
        let mut all = lock(&self.has);
        let Some(has) = all.get_mut(&address).filter(|h| h.len() == now.len()) else {
            all.insert(address, now.to_vec());
            return;
        };
        self.looked.fetch_add(1, Relaxed);
        has[..written].copy_from_slice(&now[..written]);
        if has[..] != *now {
            let at = has.iter().zip(now).position(|(a, b)| a != b).unwrap_or_default();
            if self.wrong.fetch_add(1, Relaxed) < 20 {
                tracing::error!("PC renderer: a buffer of {} bytes at {address:#x} has changed at {at:#x}, behind the {written:#x} the engine was to have written", now.len());
            }
            has.copy_from_slice(now);
        }
    }

    /// These bytes came to the card from elsewhere than a place we know (all of a buffer, or a part of it): what is there now is no change behind anybody's back.
    ///
    /// # Safety
    /// `from` is readable for `len` bytes.
    pub(super) unsafe fn came(&self, address: u64, from: usize, len: u64) {
        if way() == Way::Checked {
            // SAFETY: the caller's.
            self.also(address, unsafe { std::slice::from_raw_parts(from as *const u8, len as usize) });
        }
    }

    fn also(&self, address: u64, bytes: &[u8]) {
        let end = address + bytes.len() as u64;
        for (&at, has) in lock(&self.has).iter_mut() {
            let (first, past) = (at.max(address), (at + has.len() as u64).min(end));
            if first < past {
                has[(first - at) as usize..(past - at) as usize].copy_from_slice(&bytes[(first - address) as usize..(past - address) as usize]);
            }
        }
    }

    /// A buffer is made at `address`, or the card did not get what it should have, or something else lies there now.
    pub(super) fn made(&self, address: u64) {
        lock(&self.whole).remove(&address);
        if way() == Way::Checked {
            lock(&self.has).remove(&address);
        }
    }

    pub(super) fn line(&self) -> String {
        let [unlocks, bytes, looked, wrong] = [&self.unlocks, &self.bytes, &self.looked, &self.wrong].map(|v| v.load(Relaxed));
        let checked = if way() == Way::Checked { format!(", {looked} looked at: {wrong} had changed behind it") } else { String::new() };
        format!("; {unlocks} copied as far as the engine wrote ({} MiB not even looked at{checked})", bytes >> 20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_far_it_is_is_told_by_where_the_unlock_was_called() {
        // (A title of the test's: only its data, at the places above.)
        let base = 0x10_0000usize;
        for (back, rbx, rsi, want) in [
            (0x7_58E8, 3, 9, Some(0xC0)),
            (0x7_58E8, 0, 9, Some(0)),
            (0x7_58E8, 7 << 32 | 2, 9, Some(0x80)),
            (0x16E_FF00, 5, 9, Some(10)),
            (0x16F_0544, 9, 0x5_0002, Some(2 * 0x44)),
            (0x7_58E9, 3, 3, None),
            (0x4E8_ABE0, 3, 3, None),
        ] {
            // SAFETY: none of these reads the title.
            assert_eq!(unsafe { bytes(base, base + back, rbx, rsi) }, want, "{back:#x}");
        }
        // SAFETY: as above.
        assert_eq!(unsafe { bytes(base, 0x5000, 3, 3) }, None);
        let words = [7u32, 3];
        let base = (words.as_ptr() as usize).wrapping_sub(0x840_644C);
        // SAFETY: the word is the test's.
        assert_eq!(unsafe { bytes(base, base.wrapping_add(0x16F_0668), 1, 1) }, Some(7 * 0x30));
    }

    #[test]
    fn a_buffer_goes_whole_the_first_time_it_lies_somewhere() {
        let left = Left::default();
        assert_eq!([64, 64, 64, 32, 32].map(|len| left.knows(0x1000, len)), [false, true, true, false, true]);
        left.made(0x1000);
        assert_eq!([0x1000, 0x1000, 0x2000].map(|at| left.knows(at, 32)), [false, true, false]);
    }

    #[test]
    fn a_change_behind_what_was_written_is_seen() {
        let left = Left::default();
        let seen = || (left.looked.load(Relaxed), left.wrong.load(Relaxed));
        let mut now = [1u8; 64];
        left.look(0x1000, &now, 16);
        assert_eq!(seen(), (0, 0), "all of it was copied when it was made");
        now[..16].fill(2);
        left.look(0x1000, &now, 16);
        assert_eq!(seen(), (1, 0));
        now[20] = 3;
        left.look(0x1000, &now, 16);
        assert_eq!(seen(), (2, 1));
        left.look(0x1000, &now, 0);
        assert_eq!(seen(), (3, 1), "told once");
        left.look(0x1000, &now[..32], 0);
        assert_eq!(seen(), (3, 1), "another buffer there");
    }

    #[test]
    fn what_came_some_other_way_is_no_change_behind_it() {
        let left = Left::default();
        let seen = || (left.looked.load(Relaxed), left.wrong.load(Relaxed));
        let mut now = [1u8; 64];
        left.look(0x1000, &now, 16);
        // All of it, then a part of it with what lies before the buffer, then what lies past it.
        now.fill(2);
        left.also(0x1000, &now);
        now[..40].fill(3);
        left.also(0xFF8, &[3; 48]);
        left.also(0x1040, &[9; 8]);
        left.look(0x1000, &now, 0);
        assert_eq!(seen(), (1, 0));
        now[50] = 4;
        left.also(0x1000, &now[..50]);
        left.look(0x1000, &now, 0);
        assert_eq!(seen(), (2, 1));
    }

    #[test]
    fn one_word_turns_it_off() {
        assert_eq!([None, Some(""), Some("1"), Some("0"), Some(" Off "), Some("check")].map(way_of), [Way::Parts, Way::Parts, Way::Parts, Way::Whole, Way::Whole, Way::Checked]);
    }

    /// Each place is behind a call of the engine's unlock, and what is to say how many is what the code before it goes by.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_program_calls_its_unlock_there() {
        const UNLOCK: usize = 0x4E8_ABD0;
        let base = crate::engine::program_tests::lay_out().base;
        for (back, many, _) in &FILLERS {
            // SAFETY: the test's copy of the program.
            let code = unsafe { std::slice::from_raw_parts((base + back - 0x200) as *const u8, 0x200) };
            let away = i32::from_le_bytes(code[0x1FC..].try_into().unwrap());
            assert_eq!((code[0x1FB], back.wrapping_add_signed(away as isize)), (0xE8, UNLOCK), "+{back:#x}");
            if let At(rva) = many {
                // An instruction whose last four bytes say where the number is.
                let names = |end: usize| (back - 0x200 + end).wrapping_add_signed(i32::from_le_bytes(code[end - 4..end].try_into().unwrap()) as isize) == *rva;
                assert!((4..0x1FB).any(names), "+{back:#x} does not look at +{rva:#x}");
            }
        }
    }
}
