//! Where the title's recording threads take their next item, for one exact
//! executable. What is changed there and why is in `apps/larp`
//! `record_order.rs` (`LARP_RECORD_ORDER`).
//!
//! The render thread (`frame_run_render_phases`, +0x43c38a0) puts the
//! frame's parallel items into a ring of 128 pointers, in the order their
//! lists are sent in, then one null for each recording thread. A recording
//! thread (+0x43c4140) takes a token of the ring's semaphore, locks the
//! ring, moves the head one on, loads the pointer there, takes one from the
//! count and unlocks. Only then does it look at the item's signal, and
//! sleeps until it is released.
//!
//! A pointer in the ring is an *execution record*: one of an array of 128
//! ([`RecordOrder::execs`]), filled from its start in the order of the
//! sends, so a lower address is an older item.

use crate::subrender::Site;

/// An execution record's size, where it points to its item, and its byte
/// that turns 1 when the item has been recorded (+0x4deb5a0; cleared by
/// +0x55cc030 as the record is filled).
pub const EXEC_SIZE: usize = 0x30;
pub const EXEC_ITEM: usize = 0;
pub const EXEC_DONE: usize = 0x20;

/// An item's signal (null: it waits for nothing), its function and its id.
/// A signal's first four bytes are a counter that is negative once it is
/// released. The item is given back, and its first field written over, as
/// soon as it has been recorded: read it only for a record still in the
/// ring.
pub const ITEM_SIGNAL: usize = 0;
pub const ITEM_FUNCTION: usize = 8;
pub const ITEM_ID: usize = 0x1C;

/// An item by its function (offset in the image) and its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Task {
    pub function: usize,
    pub id: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct RecordOrder {
    /// `mov r14, [rbp + 8*rax]`: rax the head, rbp the ring, rbx the lock,
    /// which is held. A call to the unlock follows, so no volatile register
    /// is needed after it but rcx, which holds the lock's address.
    pub take: Site,
    /// The code the reading above rests on, compared and left as it is: the
    /// loads of the lock's and the ring's address, the head's step up to
    /// `take`, and the count's.
    pub bases: Site,
    pub step: Site,
    pub counted: Site,
    pub lock: usize,
    pub ring: usize,
    pub head: usize,
    pub count: usize,
    /// How many recording threads the items under way are for.
    pub threads: usize,
    pub execs: usize,
    /// Ray tracing's list, about 19 ms. Its function is posted with another
    /// id elsewhere (+0x3c9510, 0x25), which is not this item.
    pub ray_tracing: Task,
    /// The second longest, about 14 ms.
    pub second: Task,
    /// The third, about 10 ms. It writes and reads back a global another
    /// item's code shares (+0x8617f20) and reads one +0xd3ac70 makes
    /// (+0x8618300), with no signal between them: never moved.
    pub third: Task,
    /// The item that waits for the update's own signals (+0x527b80).
    pub wait: Task,
    /// Functions whose item, where it is older than ray tracing's, must have
    /// been recorded before that one goes ahead of its turn: of the items the
    /// title posts, those whose code writes a global that ray tracing's reads,
    /// or the reverse, as far as direct calls show. Left out are the
    /// allocators', the locks', what is kept for each thread and what is made
    /// once under a lock. No signal stands between them: what orders them is
    /// only how long before they are taken. +0xfdaad0 puts into the same queue
    /// (+0x75d5b54), and it and +0x4adb60 write a global (+0x7b97550) that
    /// ray tracing's reads through a table of functions. +0x2246990 turns a
    /// pair of buffers over (+0x7651188), but in both traces it ran on the
    /// render thread, which waits for every record before it: it is listed in
    /// case a frame's table puts it in the ring.
    pub before_ray_tracing: &'static [usize],
    /// The same for the second longest. +0xc4ce50 is the one that costs: like
    /// the second, it can reach +0x5200150, which sends 0x40 bytes of a
    /// global (+0xa92d540) and clears them, so whichever is recorded first
    /// gets them; and it takes numbers from the same counter (+0x766b550) in
    /// the one frame it is asked for a picture. +0x6b6700 and +0xd299f0 reach
    /// +0x5200150 too: the title posts one or the other, by an option
    /// (+0x84dda00, bit 0). +0x2246990 and +0x2246a40 as above.
    pub before_second: &'static [usize],
    /// The same for other items, by their functions, lowest first: those that
    /// share data with each, whichever of the two writes it. An empty list:
    /// none does (`LARP_THIN_TASKS` may write such an item's calls down from
    /// the first one on). Many read the pair of buffers +0x2246990 alone turns
    /// over (+0x7651188, and nine of them +0x6b4d758 too): it is listed as
    /// above. What each shares was read global by global. Not
    /// told here, for the order of the two makes no difference to it: an id
    /// that is looked up once (+0x760e1e2, all that +0x111c540 shares), a flag
    /// that is only ever set (+0x78a9bd0, all that +0x1353d40 shares), and for
    /// the third longest the counter that gives numbers out (+0x71be5a8), a
    /// lock (+0xa9246f0), what is made once under a guard (+0x8d42ab8,
    /// +0x99fd478) and the state of the random numbers (+0xab4e7c0).
    pub shares: &'static [(usize, &'static [usize])],
    /// An item by its function, lowest first, and the older ones that share
    /// data with it and were recorded before it was begun in four frames of ten
    /// or more of each of two traces of the title (the balcony, 20/12; in most
    /// of these pairs in every frame). No signal says so: it is how long the
    /// items before it take. With those taking less (`LARP_THIN_TASKS`) the two
    /// would meet where they did not, so `LARP_RECORD_BEHIND` has the younger
    /// one wait. What two items share was found as for `shares`, and a pair
    /// whose order makes no difference is left out as there: what is made once
    /// (under a guard, +0x98cc200; as it is first asked for, +0x9ab3b70), the
    /// book of the memory's pages behind its lock (+0x71b63b8), and a table in
    /// which each recording thread has a place (+0x8fcf8e0). +0xd299f0 is told
    /// as +0x6b6700, for which the title posts it by an option. The pairs that
    /// share data and are not told here meet in most frames as it is.
    pub behind: &'static [(usize, &'static [usize])],
}

pub(crate) const RECORD_ORDER: RecordOrder = RecordOrder {
    take: Site { rva: 0x43C_42D1, old: &[0x4C, 0x8B, 0x74, 0xC5, 0x00] },
    bases: Site {
        rva: 0x43C_4207,
        old: &[0x48, 0x8D, 0x1D, 0x22, 0x7C, 0x87, 0x05, 0x48, 0x8D, 0x2D, 0x1B, 0x78, 0x87, 0x05],
    },
    step: Site {
        rva: 0x43C_42B1,
        old: &[
            0x8B, 0x05, 0x95, 0x7B, 0x87, 0x05, // mov eax, [head]
            0xFF, 0xC0, // inc eax
            0x89, 0x05, 0x8D, 0x7B, 0x87, 0x05, // mov [head], eax
            0x3D, 0x80, 0x00, 0x00, 0x00, // cmp eax, 128
            0x74, 0x5C, // je: the head is 0
            0x8B, 0x05, 0x80, 0x7B, 0x87, 0x05, // mov eax, [head]
            0x48, 0x89, 0xD9, // mov rcx, rbx
            0x48, 0x98, // cdqe
        ],
    },
    counted: Site { rva: 0x43C_42D6, old: &[0xFF, 0x0D, 0x74, 0x7B, 0x87, 0x05] },
    lock: 0x9C3_BE30,
    ring: 0x9C3_BA30,
    head: 0x9C3_BE4C,
    count: 0x9C3_BE50,
    threads: 0x9C3_D7DC,
    execs: 0x9C3_BE60,
    ray_tracing: Task { function: 0x93_CD10, id: 0x4E },
    second: Task { function: 0x15B_4AA0, id: 1 },
    third: Task { function: 0x125_8AD0, id: 0xB },
    wait: Task { function: 0x52_7B80, id: 0x5A },
    before_ray_tracing: &[0x4A_DB60, 0xFD_AAD0, 0x224_6990],
    before_second: &[
        0x4A_DB60, 0x6B_6700, 0xC4_CE50, 0xD2_99F0, 0xD3_AC60, 0xFD_AAD0, 0x107_CBB0, 0x224_6990, 0x224_6A40,
    ],
    shares: &[
        (0x47_DF60, &[]),
        (0xD6_06A0, &[0x224_6990]),
        (0xD8_5520, &[0x224_6990]),
        (0xD8_B440, &[0x224_6990]),
        (0xDB_6500, &[]),
        (0xDC_0120, &[0x224_6990]),
        (0xDC_05C0, &[0x224_6990]),
        (0xE5_0C80, &[0x224_6990]),
        (0xEC_9F30, &[0x224_6990]),
        (0xF0_8D20, &[0x224_6990]),
        (0xF2_3EA0, &[0x224_6990]),
        (0x111_C540, &[0x224_6990]),
        (0x119_1BF0, &[0x224_6990]),
        (0x11C_E190, &[0x224_6990]),
        (0x122_D9C0, &[0x224_6990]),
        (
            0x125_8AD0,
            &[
                0x55_7A90, 0xA8_DD00, 0xCE_F7E0, 0xD3_AC60, 0x107_CBB0, 0x130_4DD0, 0x224_6990, 0x224_6A40,
            ],
        ),
        (0x135_3D40, &[0x224_6990]),
    ],
    behind: &[
        (
            0x4A_DB60,
            &[
                0x44_13B0, 0x6B_6700, 0x98_6AE0, 0xC4_CE50, 0xD3_AC60, 0x107_CBB0, 0x132_B9A0,
            ],
        ),
        (0x55_7A90, &[0xA8_DD00, 0xC4_CE50]),
        (0x6B_6700, &[0xC4_CE50]),
        (0x93_CD10, &[0x9A_D240]),
        (0xC4_CE50, &[0x44_13B0, 0x9A_D240, 0xA8_DD00, 0xCE_F7E0, 0x107_CBB0]),
        (0xCE_F7E0, &[0xC0_2530]),
        (0xD2_99F0, &[0xC4_CE50]),
        (
            0xFD_AAD0,
            &[
                0x44_13B0, 0x6B_6700, 0xC4_CE50, 0xD3_AC60, 0x107_CBB0, 0x132_B9A0,
            ],
        ),
        (0x115_44B0, &[0x55_7A90]),
        (0x125_8AD0, &[0x55_7A90, 0xA8_DD00, 0xCE_F7E0, 0xD3_AC60, 0x107_CBB0]),
        (
            0x130_4DD0,
            &[
                0x44_13B0, 0x55_7A90, 0x98_6AE0, 0xC4_CE50, 0xD0_1B10, 0x107_CBB0,
            ],
        ),
        (0x15B_4AA0, &[0x6B_6700, 0xC4_CE50, 0xD2_99F0, 0xD3_AC60, 0x107_CBB0]),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the 32-bit displacement `at` bytes into a site, the last of
    /// its instruction, aims.
    fn aim(site: &Site, at: usize) -> usize {
        let disp = i32::from_le_bytes(site.old[at..at + 4].try_into().unwrap());
        (site.rva + at + 4).wrapping_add_signed(disp as isize)
    }

    /// The addresses are the ones the compared bytes name, and the four
    /// sites are one run of code around the load.
    #[test]
    fn the_table_names_the_ring_its_own_bytes_name() {
        let t = &RECORD_ORDER;
        assert_eq!((aim(&t.bases, 3), aim(&t.bases, 10)), (t.lock, t.ring));
        for at in [2, 10, 23] {
            assert_eq!(aim(&t.step, at), t.head, "{at}");
        }
        assert_eq!(aim(&t.counted, 2), t.count);
        assert_eq!(t.step.rva + t.step.old.len(), t.take.rva);
        assert_eq!(t.take.rva + t.take.old.len(), t.counted.rva);
        // The ring's 128 pointers end where its lock begins.
        assert_eq!(t.ring + 128 * 8, t.lock);
    }

    /// None of the long items waits for itself or for another of them: the
    /// title's order between those is never what holds one back.
    #[test]
    fn no_long_item_is_one_that_must_come_first() {
        let t = &RECORD_ORDER;
        let others = t.shares.iter().map(|&(_, list)| list);
        for list in [t.before_ray_tracing, t.before_second].into_iter().chain(others) {
            assert!(list.is_sorted_by(|a, b| a < b));
            for long in [t.ray_tracing, t.second, t.third, t.wait] {
                assert!(!list.contains(&long.function), "{:#x}", long.function);
            }
        }
    }

    /// What is told of an item is told once, and of the two that have a list
    /// of their own nothing is told again.
    #[test]
    fn what_an_item_shares_is_told_in_one_place() {
        let t = &RECORD_ORDER;
        assert!(t.shares.is_sorted_by(|a, b| a.0 < b.0));
        assert!(t.shares.iter().any(|&(function, list)| function == t.third.function && !list.is_empty()));
        for &(function, list) in t.shares {
            assert!(![t.ray_tracing, t.second, t.wait].iter().any(|long| long.function == function));
            assert!(!list.contains(&function), "{function:#x}");
        }
    }

    /// The light item and the one that turns its texture's pointer over are
    /// queued in either order, and the light one binds what the other has
    /// turned over: neither may be held behind the other here.
    #[test]
    fn no_item_is_held_behind_itself_or_the_light_one_behind_the_pointers() {
        let t = &RECORD_ORDER;
        assert!(t.behind.is_sorted_by(|a, b| a.0 < b.0));
        let older = |of: usize| t.behind.iter().find(|entry| entry.0 == of).map(|entry| entry.1).unwrap_or_default();
        for &(function, these) in t.behind {
            assert!(!these.is_empty() && these.is_sorted_by(|a, b| a < b), "{function:#x}");
            // (Nor behind ray tracing's, which may be taken ahead of its turn, or the one that
            // waits for the update.)
            assert!([function, t.ray_tracing.function, t.wait.function].iter().all(|f| !these.contains(f)), "{function:#x}");
        }
        assert!(!older(0x4A_DB60).contains(&t.second.function) && !older(t.second.function).contains(&0x4A_DB60));
    }

    #[test]
    fn only_the_build_the_table_is_for_has_it() {
        let hooks = crate::hooks::hooks("b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93");
        assert!(hooks.is_some_and(|h| h.record_order.is_some()));
        assert!(crate::hooks::hooks("00").is_none());
    }
}
