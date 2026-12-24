//! The read check (`LARP_READ_CHECK=1`, any build): whether the root constant views bound for
//! promoted table views give the card what the tables' own views give
//! (`larp_shader::emit::read_check`).
//!
//! A translation made with the switch reads each promoted view both ways and stores both answers
//! into a buffer every view heap shows at one slot (`larp_shader::emit::loop_report_slot`,
//! [`show`]: the loop report's, which the switch gives way to). The buffer lies in memory the CPU
//! maps: [`report`], with the frame rate's lines, says each read whose answers differ the first
//! time it is found, counts the places whose answers were the same, and clears what it read, so an
//! entry two reads share shows both in turn.
//!
//! What a difference may be: the constant view older than the title's memory (a copy made before
//! the card or the title wrote it, or a barrier that left constants out), its bytes too few (the
//! table's view gives a value, the constant view zero), or a read past the title's view, which the
//! table's view answers with zero and the constant view with what lies there.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

use larp_shader::emit::{READ_CHECK_DWORDS, READ_CHECK_ENTRIES, ReadChecked};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::host;
use crate::hostmem::Pool;

const ENTRIES: usize = READ_CHECK_ENTRIES as usize;
const DWORDS: usize = READ_CHECK_DWORDS as usize;
const BYTES: u64 = (ENTRIES * DWORDS * 4) as u64;
/// The reads that differ said one by one at most; the line's count has them all.
const SAID: usize = 200;

struct Made {
    buffer: ID3D12Resource,
    data: usize,
}

// SAFETY: D3D12 objects are free-threaded; `data` is a persistent mapping.
unsafe impl Send for Made {}
// SAFETY: as above.
unsafe impl Sync for Made {}

static MADE: OnceLock<Option<Made>> = OnceLock::new();

fn made() -> Option<&'static Made> {
    MADE.get_or_init(|| {
        let (buffer, data) = host()?.shared_buffer(Pool::Diagnostics, BYTES)?;
        crate::host::name(&buffer, || "read check".into());
        tracing::info!(
            slot = larp_shader::emit::loop_report_slot(),
            "read check: promoted views are read both ways (LARP_READ_CHECK); this run is no measurement"
        );
        Some(Made { buffer, data: data as usize })
    })
    .as_ref()
}

/// Shows the check's buffer in view heap `heap` at the slot shaders store through, if the switch
/// is on and `first_dynamic`, the heap's first dynamic slot, puts that slot where shaders know it.
pub(crate) fn show(heap: &crate::descriptor::host::HostHeap, first_dynamic: u32) {
    if !larp_shader::emit::read_check() {
        return;
    }
    let slot = larp_shader::emit::loop_report_slot();
    if first_dynamic + 1 != slot {
        tracing::warn!(first_dynamic, slot, "read check: not shown in a view heap whose slots lie elsewhere");
        return;
    }
    if let Some(made) = made() {
        heap.raw_uav_at(slot, &made.buffer, 0, BYTES);
    }
}

/// How two answers to a read differ, for the line's counts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// The constant view gave zero, the table's view a value: bytes missing.
    ConstantZero,
    /// The table's view gave zero, the constant view a value: past the title's view.
    TableZero,
    /// Two values: one is older.
    Values,
}

/// What the check found since the start: a read is known by its program, its table's root
/// parameter, the view's dword in it and the byte read.
#[derive(Default)]
struct Seen {
    same: BTreeSet<(u64, u8, u32, u32)>,
    differ: BTreeMap<(u64, u8, u32, u32), u64>,
    kinds: [usize; 3],
    torn: u64,
}

impl Seen {
    /// Notes a read; how its answers differ, the first time they do.
    fn note(&mut self, r: &ReadChecked) -> Option<Kind> {
        let place = (r.program, r.table, r.dword, r.offset);
        if r.same() {
            self.same.insert(place);
            return None;
        }
        let times = self.differ.entry(place).or_insert(0);
        *times += 1;
        if *times > 1 {
            return None;
        }
        let kind = match (r.constant, r.raw) {
            (0, _) => Kind::ConstantZero,
            (_, 0) => Kind::TableZero,
            _ => Kind::Values,
        };
        self.kinds[kind as usize] += 1;
        Some(kind)
    }
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

/// Says the promoted reads whose two answers differed since the last report, and how many places
/// ran with the same.
pub(crate) fn report() {
    let Some(Some(made)) = MADE.get() else { return };
    let data = made.data as *mut u32;
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(Seen::default);
    for entry in 0..ENTRIES {
        // SAFETY: the mapping of ENTRIES entries. Shaders store into it while it is read and
        // cleared: an entry read or cleared in the middle of a store is told by its mark, and its
        // read stores again the next time it runs.
        let d: [u32; DWORDS] = std::array::from_fn(|i| unsafe { data.add(entry * DWORDS + i).read_volatile() });
        if d == [0; DWORDS] {
            continue;
        }
        for i in 0..DWORDS {
            // SAFETY: as above.
            unsafe { data.add(entry * DWORDS + i).write_volatile(0) };
        }
        let Some(r) = larp_shader::emit::read_check_read(d) else {
            seen.torn += 1;
            continue;
        };
        if let Some(kind) = seen.note(&r)
            && seen.differ.len() <= SAID
        {
            tracing::warn!(
                hash = format_args!("{:016x}", r.program),
                table = r.table,
                dword = r.dword,
                srv = r.srv,
                offset = r.offset,
                constant = format_args!("{:#010x}", r.constant),
                table_view = format_args!("{:#010x}", r.raw),
                ?kind,
                "read check: a promoted view gave the card another value than its table's view (said once per read)"
            );
        }
    }
    let programs = seen.same.iter().map(|p| p.0).collect::<BTreeSet<_>>().len();
    let wrong = seen.differ.keys().map(|p| p.0).collect::<BTreeSet<_>>().len();
    let [translated, left_out] = larp_shader::emit::read_check_sites();
    let [zeros, past, values] = seen.kinds;
    tracing::info!(
        same = seen.same.len(),
        programs,
        differ = seen.differ.len(),
        programs_differ = wrong,
        constant_zero = zeros,
        table_zero = past,
        two_values = values,
        torn = seen.torn,
        translated,
        left_out,
        "read check: places of promoted views read the same both ways since the start, their programs; places that \
         differed, their programs, and how; entries read in the middle of a store; reads translated with the check, \
         and left out of it"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_that_differs_is_said_once_and_counted_by_how() {
        let mut seen = Seen::default();
        let read = |offset, constant, raw| ReadChecked {
            program: 7,
            table: 1,
            dword: 16,
            srv: true,
            offset,
            constant,
            raw,
        };
        assert_eq!(seen.note(&read(0, 5, 5)), None);
        assert_eq!(seen.note(&read(0, 0, 0)), None);
        assert_eq!(seen.note(&read(4, 0, 5)), Some(Kind::ConstantZero));
        assert_eq!(seen.note(&read(4, 0, 6)), None, "the same read again");
        assert_eq!(seen.note(&read(8, 5, 0)), Some(Kind::TableZero));
        assert_eq!(seen.note(&read(12, 5, 6)), Some(Kind::Values));
        assert_eq!((seen.same.len(), seen.differ.len(), seen.kinds), (1, 3, [1, 1, 1]));
        assert_eq!(seen.differ[&(7, 1, 16, 4)], 2);
    }

    /// The buffer holds what the programs store: an entry a power of two of bytes, the last one
    /// within the view.
    #[test]
    fn the_buffer_holds_every_entry() {
        assert!(ENTRIES.is_power_of_two() && DWORDS.is_power_of_two());
        assert_eq!(BYTES, 1 << 20);
    }
}
