//! `LARP_HAIR_TABLES`: the hair's colour tables are read when their copy is
//! recorded, not when the list is submitted. Off by default.
//!
//! Every frame the title fills two small textures from a buffer: the colour
//! rows of the characters in view. A character's rows change places as others
//! come and go. The title may write the next frame's rows into the same buffer
//! before this frame's list is submitted (it does near 30 frames a second),
//! and a copy that reads the buffer at submission then pairs this frame's row
//! numbers with the next frame's colours: hair flashes grey or in another's
//! colour for a frame.
//!
//! The descriptor table of the hair's resolve says which two textures they are
//! ([`note_with`]); every later copy from a buffer into one of them is read as
//! it is recorded (`crate::list`).
//!
//! Ported from skuza-oss/vodka v0.9.0 (31c12b6, 2d2073b; #4932, #1881 and
//! larpcity/larp #3450; GPL-3.0, see CREDITOS.md).

use std::sync::atomic::{
    AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::{Mutex, OnceLock};

use crate::descriptor::View;

/// The programs of the hair's resolve, by the hash of their containers.
const RESOLVE: [&str; 8] = [
    "1c8165626a581de4",
    "0ccc14877cbec21e",
    "a83a0864ccef9b67",
    "738350c1a01b713a",
    "d240837d597ce9d1",
    "f7fecc64e2b98ed5",
    "0c0380d9ec648626",
    "54bcc8478432ba15",
];

/// Where the resolve's first table holds the two views, in bytes.
pub(crate) const VIEWS_AT: [u64; 2] = [31 * 32, 32 * 32];

/// `LARP_HAIR_TABLES=1`, read once.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_HAIR_TABLES");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "hair tables: the copies into the hair's colour tables are read as they are recorded (LARP_HAIR_TABLES)"
            );
        }
        on
    })
}

/// The two textures as the last resolve named them (0: none yet).
///
/// [`Tables::holds`] takes no lock, for the threads that record.
/// [`Tables::note_with`] and [`Tables::forget`] go by `lock` and `forgets`: a
/// view looked up just before its texture was released is not kept.
struct Tables {
    slots: [AtomicUsize; 2],
    forgets: AtomicU64,
    lock: Mutex<()>,
}

static TABLES: Tables = Tables::new();

impl Tables {
    const fn new() -> Tables {
        Tables {
            slots: [const { AtomicUsize::new(0) }; 2],
            forgets: AtomicU64::new(0),
            lock: Mutex::new(()),
        }
    }

    /// The views are read outside the lock (the descriptors have their own),
    /// again if a texture was released meanwhile, and not kept if one was then
    /// too: the next frame's resolve names them again.
    fn note_with(&self, mut read_views: impl FnMut() -> [Option<View>; 2]) {
        for _ in 0..2 {
            let before = self.forgets.load(Acquire);
            let views = read_views();
            let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            if self.forgets.load(Acquire) != before {
                continue;
            }
            for (table, view) in self.slots.iter().zip(views) {
                if let Some(View::Shader(resource, _)) = view {
                    table.store(resource, Release);
                }
            }
            return;
        }
    }

    fn holds(&self, resource: usize) -> bool {
        resource != 0 && self.slots.iter().any(|t| t.load(Relaxed) == resource)
    }

    /// The title released `resource`: a new object at its address is no table
    /// until a resolve names it.
    fn forget(&self, resource: usize) {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.forgets.fetch_add(1, Release);
        for table in &self.slots {
            if table.load(Relaxed) == resource {
                table.store(0, Release);
            }
        }
    }
}

/// Whether the program `hash` is one of the hair's resolve.
pub(crate) fn resolves(hash: &str) -> bool {
    RESOLVE.contains(&hash)
}

/// The hair's resolve runs with the views `read_views` finds at [`VIEWS_AT`].
pub(crate) fn note_with(read_views: impl FnMut() -> [Option<View>; 2]) {
    TABLES.note_with(read_views);
}

/// The title released the object `resource`.
pub(crate) fn forget(resource: usize) {
    if resource != 0 && on() {
        TABLES.forget(resource);
    }
}

/// Whether a copy from a buffer into `resource` is read as it is recorded: one
/// into a table's texture. A destination given by a footprint is a buffer.
pub(crate) fn read_at_recording(footprint: bool, resource: usize) -> bool {
    let read = on() && !footprint && TABLES.holds(resource);
    if read {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::info!(target: "larp_gpu::host", "hair tables: the first copy read as it was recorded");
        });
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shader(resource: usize) -> Option<View> {
        Some(View::Shader(resource, None))
    }

    #[test]
    fn off_unless_asked_for() {
        assert!(!on());
        TABLES.note_with(|| [shader(0x7a10), None]);
        assert!(TABLES.holds(0x7a10) && !read_at_recording(false, 0x7a10));
        TABLES.forget(0x7a10);
    }

    #[test]
    fn only_the_textures_the_last_resolve_named_are_tables() {
        let tables = Tables::new();
        assert!(!tables.holds(0) && !tables.holds(0x10));
        tables.note_with(|| [shader(0x10), shader(0x20)]);
        assert!(tables.holds(0x10) && tables.holds(0x20) && !tables.holds(0x30));
        // A view that is missing or of another kind leaves the one known.
        tables.note_with(|| [None, Some(View::Constant(0x30, 256))]);
        assert!(tables.holds(0x10) && tables.holds(0x20) && !tables.holds(0x30));
        // Made again by the title: the new one, no longer the old.
        tables.note_with(|| [shader(0x40), None]);
        assert!(tables.holds(0x40) && !tables.holds(0x10));
    }

    #[test]
    fn a_released_table_is_forgotten_and_only_it() {
        let tables = Tables::new();
        tables.note_with(|| [shader(0x10), shader(0x20)]);
        tables.forget(0x10);
        assert!(!tables.holds(0x10) && tables.holds(0x20));
        tables.forget(0x30);
        assert!(tables.holds(0x20));
        tables.note_with(|| [shader(0x10), None]);
        assert!(tables.holds(0x10));
    }

    #[test]
    fn a_table_released_while_it_was_looked_up_is_not_kept() {
        let tables = Tables::new();
        let mut looks = 0;
        tables.note_with(|| {
            looks += 1;
            if looks == 1 {
                tables.forget(0x90);
                [shader(0x90), shader(0xa0)]
            } else {
                [None, shader(0xa0)]
            }
        });
        assert_eq!(looks, 2);
        assert!(!tables.holds(0x90) && tables.holds(0xa0));
        // Released at both looks: nothing is kept.
        tables.note_with(|| {
            tables.forget(0xb0);
            [shader(0xb0), None]
        });
        assert!(!tables.holds(0xb0));
    }

    #[test]
    fn a_table_copy_keeps_the_rows_it_had_when_recorded() {
        for len in [1, 31, 256, 4096, 38_400] {
            let mut rows = vec![0x11u8; len];
            let mut upload = vec![0xa5u8; len + 2];
            crate::host::fill_at_recording(upload[1..].as_mut_ptr(), rows.as_ptr(), len);
            // The title writes the next frame's rows there before the submission.
            rows.fill(0x22);
            assert!(upload[1..=len].iter().all(|&b| b == 0x11), "{len}: the next frame's rows");
            assert_eq!((upload[0], upload[len + 1]), (0xa5, 0xa5));
        }
    }

    #[test]
    fn a_resolve_is_told_by_its_whole_hash() {
        assert!(RESOLVE.iter().all(|h| h.len() == 16 && resolves(h)));
        assert!(!resolves("1c81") && !resolves("") && !resolves("9a33a94e28209a2f"));
    }
}
