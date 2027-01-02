// VODKA Continued, 2026-12-30 (#943: hombagay and Han5uk3), GPL-3.0-or-later. Adapted there from Nerr/larp-nerr f73e22b via aqu1nex.
// Changed for the FAVELA engine, 2027-01-02: reads Tequila's records, and leaves lists that are too long to `parts.rs`.
// SPDX-License-Identifier: GPL-3.0-or-later
//! The water's reflections at full detail (Ultra global illumination, or reflections in full detail).
//!
//! `CS_TemporalResolve2_Water` puts the traced reflections together for the water to show. The title keeps two records of how many groups that takes, one
//! for reflections traced at half the size and one, 64 bytes before it, for the full size. It names the first even when only the second has been filled.
//! The program then runs for no group at all, and the water has no reflections to show. Its shader is right for the full size already (larp-shader,
//! `by_hash/code.rs`).
use std::sync::OnceLock;

use super::*;

/// `CS_TemporalResolve2_Water`.
const RESOLVE: u64 = 0x9a33_a94e_2820_9a2f;
/// The full size's record lies so many bytes before the half size's.
const RECORD_DISTANCE: u64 = 64;
/// Three numbers of groups.
const RECORD_BYTES: u64 = 12;
/// The table, and in it the traced reflections, which are read, and the pictures that are written: the program chooses one of the two by its constants, and
/// they have one size.
const TABLE: u8 = 1;
const TRACED: u32 = 104 / 8;
const WRITTEN: [u32; 2] = [128 / 8, 144 / 8];

type Extent = (u32, u32);
type Layout = (Option<Extent>, Option<Extent>, bool);

/// The record to dispatch by in place of the engine's, and how many groups it has at the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Full {
    pub(super) address: u64,
    pub(super) groups: u64,
}

/// `LARP_PC_WATER_FULL_RECORD=0`: the record the engine names, whatever the size.
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::super::dlss_inputs::says("LARP_PC_WATER_FULL_RECORD"))
}

/// The size of the level a view shows, if it is of a flat texture. `shape` and `view` are D3D12's descriptions as words.
fn level(shape: &[u32; 14], view: Option<&[u32; 10]>, write: bool) -> Option<Extent> {
    const RESOURCE_2D: u32 = 3;
    const VIEW_2D: u32 = 4;
    if shape[0] != RESOURCE_2D || shape[5] != 0 || shape[4] == 0 || shape[6] == 0 {
        return None;
    }
    let mip = match view {
        None => 0,
        Some(v) if v[1] == VIEW_2D => v[if write { 2 } else { 4 }],
        Some(_) => return None,
    };
    // (No count at all stands for every level there can be.)
    let levels = shape[7] >> 16;
    if levels != 0 && mip >= levels {
        return None;
    }
    let of = |n: u32| n.checked_shr(mip).map(|n| n.max(1));
    Some((of(shape[4])?, of(shape[6])?))
}

fn extent(says: Says, write: bool) -> Option<Extent> {
    let texture = |name: Name| match name.what()? {
        What::Texture { desc, .. } => Some(desc),
        What::Buffer { .. } => None,
    };
    match says {
        Says::Shader { resource, desc } if !write => level(&texture(resource)?, desc.as_ref(), write),
        Says::Unordered { resource, desc } if write => level(&texture(resource)?, desc.as_ref(), write),
        Says::Placed { unordered, resource, desc } if unordered == write => level(&resource, desc.first_chunk(), write),
        _ => None,
    }
}

/// Four groups of 8x8 for each tile of 16x16.
fn groups((width, height): Extent) -> u64 {
    u64::from(width.div_ceil(16)) * u64::from(height.div_ceil(16)) * 4
}

/// Where the record of the full size is, if the reflections were traced at the size they are written in. `None` as well if it would lie before the buffer the
/// engine named (`offset`: how far into it the engine's record is, if it named one and not only an address).
fn full_record(address: u64, offset: Option<u32>, traced: Extent, written: Extent) -> Option<u64> {
    let at = address.checked_sub(RECORD_DISTANCE)?;
    let inside = offset.is_none_or(|offset| u64::from(offset) >= RECORD_DISTANCE);
    (traced == written && inside && at != 0 && at.is_multiple_of(4)).then_some(at)
}

/// Whether nobody has told of this layout yet. No more are told of than there is room for.
fn first(seen: &[OnceLock<Layout>], layout: Layout) -> bool {
    for slot in seen {
        let mut new = false;
        let saved = slot.get_or_init(|| {
            new = true;
            layout
        });
        if *saved == layout {
            return new;
        }
    }
    false
}

impl Recorder {
    /// [`Self::dispatch`] by a record `offset` bytes into a buffer of the engine's.
    ///
    /// # Safety
    /// As [`Self::dispatch`] and [`Self::arguments_in`].
    pub(crate) unsafe fn dispatch_in(&mut self, buffer: usize, offset: u32) {
        // SAFETY: the caller's.
        unsafe {
            let address = self.arguments_in(buffer, offset);
            self.arguments_offset = Some(offset);
            self.dispatch([0; 3], Some(address));
        }
        self.arguments_offset = None;
    }

    /// The record for program `hash` to go by instead of the one at `address`. `None`: that one is right, or the other cannot be used.
    ///
    /// # Safety
    /// See [`Self::begin`].
    pub(super) unsafe fn water_record(&mut self, pipe: Pipe, hash: Option<u64>, address: u64) -> Option<Full> {
        if hash != Some(RESOLVE) || !on() {
            return None;
        }
        // SAFETY: the caller's. The table is brought up to date first, as for any dispatch: before that it says what the last one had.
        let (traced, written) = unsafe {
            let roots = pipe.roots(self.ctx)?;
            let i = roots.table_at(TABLE)?;
            self.table(pipe, 1, i, &roots);
            let traced = self.says(pipe, TABLE, TRACED).and_then(|says| extent(says, false));
            let mut written = None;
            for entry in WRITTEN {
                written = written.or(self.says(pipe, TABLE, entry).and_then(|says| extent(says, true)));
            }
            (traced, written)
        };
        let (address, offset) = (self.r.space.title_address(address), self.arguments_offset);
        let full = traced
            .zip(written)
            .and_then(|(traced, written)| Some(Full { address: full_record(address, offset, traced, written)?, groups: groups(written) }))
            .filter(|full| self.may_stand_in(full.address, address, offset.is_some()));
        static SEEN: [OnceLock<Layout>; 16] = [const { OnceLock::new() }; 16];
        if first(&SEEN, (traced, written, full.is_some())) {
            tracing::info!("PC renderer: the water's reflections: traced at {traced:?}, written at {written:?}, {}", if full.is_some() { "by the full size's record" } else { "by the record the engine names" });
        }
        if traced.is_none() || written.is_none() {
            self.r.why("the water's reflections, whose sizes could not be read");
        }
        full
    }

    /// Whether the record at `at` may stand in for the one at `address`: it has memory, and is in the same buffer. Where the engine `named` only an address,
    /// that is the card's buffer: nothing says where the engine's own begins in it.
    fn may_stand_in(&self, at: u64, address: u64, named: bool) -> bool {
        const WHO: &str = "arguments of the card's";
        let space = &self.r.space;
        self.reach(WHO, address, RECORD_BYTES);
        if named {
            self.reach(WHO, at, RECORD_BYTES);
            return space.backed(at, RECORD_BYTES);
        }
        space.in_one_buffer(at, address, RECORD_BYTES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture(width: u32, height: u32) -> [u32; 14] {
        let mut shape = [0; 14];
        (shape[0], shape[4], shape[6], shape[7]) = (3, width, height, 1 | 4 << 16);
        shape
    }

    #[test]
    fn a_view_shows_the_size_of_its_own_level() {
        let shape = texture(1120, 624);
        assert_eq!(level(&shape, None, false), Some((1120, 624)));
        for write in [false, true] {
            let at = if write { 2 } else { 4 };
            let mut view = [0; 10];
            view[1] = 4;
            assert_eq!(level(&shape, Some(&view), write), Some((1120, 624)));
            view[at] = 1;
            assert_eq!(level(&shape, Some(&view), write), Some((560, 312)));
            for missing in [4, 32] {
                view[at] = missing;
                assert_eq!(level(&shape, Some(&view), write), None);
            }
            (view[at], view[1]) = (0, 5);
            assert_eq!(level(&shape, Some(&view), write), None);
        }
        assert_eq!(level(&[0; 14], None, false), None);
    }

    #[test]
    fn a_placed_texture_is_read_only_as_what_it_is_bound_as() {
        let mut desc = [0; 16];
        desc[1] = 4;
        let says = |unordered| Says::Placed { unordered, resource: texture(960, 544), desc };
        for write in [false, true] {
            assert_eq!(extent(says(write), write), Some((960, 544)));
            assert_eq!(extent(says(!write), write), None);
        }
        assert_eq!(extent(Says::Constant { address: 1, size: 1 }, false), None);
    }

    #[test]
    fn only_the_full_size_takes_the_record_in_front() {
        let full = (1120, 624);
        assert_eq!(full_record(4096 + 64, None, full, full), Some(4096));
        for traced in [(560, 312), (560, 624), (1120, 312)] {
            assert_eq!(full_record(4096 + 64, None, traced, full), None);
        }
        for address in [0, 63, 64, 4096 + 65] {
            assert_eq!(full_record(address, None, full, full), None);
        }
        // A buffer that begins at 4096, right behind another one in the same memory.
        for (offset, record) in [(0, None), (32, None), (60, None), (64, Some(4096)), (128, Some(4160))] {
            assert_eq!(full_record(4096 + u64::from(offset), Some(offset), full, full), record, "{offset}");
        }
    }

    #[test]
    fn a_list_of_groups_is_counted_by_whole_tiles() {
        for size in [(960, 544), (1120, 624), (1920, 1080), (2560, 1440)] {
            assert!(groups(size) <= PART.into(), "{size:?}");
        }
        assert_eq!(groups((3840, 2160)).div_ceil(PART.into()), 2);
        assert_eq!(groups((17, 1)), 8);
    }

    #[test]
    fn each_layout_is_told_of_once() {
        let seen = [const { OnceLock::new() }; 2];
        let (half, full) = (Some((560, 312)), Some((1120, 624)));
        assert!(first(&seen, (half, full, false)));
        assert!(!first(&seen, (half, full, false)));
        assert!(first(&seen, (full, full, true)));
        assert!(!first(&seen, (None, full, false)));
    }
}
