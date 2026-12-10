//! `LARP_MENU_JOGO_PROBE=1` (off unless given; reads and logs, writes
//! nothing): are the places of the title's options menu where the notes say
//! they are, in this executable?
//!
//! The emulator's own options are to become rows of the title's options
//! menu. Everything known of how the title builds that menu comes from
//! notes on the same build ([`super::probe_table`]); none of it was ever
//! compared with our image. This compares each place, says in the log which
//! differ, and writes the code the notes leave undescribed (for it to be
//! read apart). At the title's first asking of its settings manager it also
//! says where the manager's table of functions and some of its functions
//! lie.
//!
//! One run that reaches the title's first frames is enough (the places are
//! compared before the title runs; the manager's line follows at its first
//! asking, and is absent if the settings manager's hook was not placed):
//! nothing is hooked or changed by this.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// A place of the title's image and what the notes say of it.
pub(super) struct Item {
    pub(super) name: &'static str,
    pub(super) rva: usize,
    pub(super) kind: Kind,
}

pub(super) enum Kind {
    /// Bytes of instructions.
    Code(&'static [u8]),
    /// Bytes of data.
    Bytes(&'static [u8]),
    /// A data word of 32 bits.
    U32(u32),
    /// A pointer in the image's data, to this RVA of the image.
    Target(usize),
    /// Nothing is expected: this many bytes go to the log.
    Dump(usize),
}

/// What became of an item.
#[derive(Debug, PartialEq)]
pub(super) enum Seen {
    /// As the notes say.
    Same,
    /// Not: what is there.
    Differs(Vec<u8>),
    /// Not in the image.
    Outside,
    /// Written to the log.
    Dumped(Vec<u8>),
}

/// The bytes an item is to have, for an image mapped at `base` (none for a
/// dump).
fn expected(kind: &Kind, base: usize) -> Option<Vec<u8>> {
    match kind {
        Kind::Code(bytes) | Kind::Bytes(bytes) => Some(bytes.to_vec()),
        Kind::U32(v) => Some(v.to_le_bytes().to_vec()),
        Kind::Target(rva) => Some(((base + rva) as u64).to_le_bytes().to_vec()),
        Kind::Dump(_) => None,
    }
}

/// How many bytes of the image an item is.
fn length(kind: &Kind) -> usize {
    match kind {
        Kind::Code(bytes) | Kind::Bytes(bytes) => bytes.len(),
        Kind::U32(_) => 4,
        Kind::Target(_) => 8,
        Kind::Dump(n) => *n,
    }
}

/// Looks at `item` through `read` (an RVA and how many bytes; `None` if they
/// are not in the image), for an image mapped at `base`.
pub(super) fn look(item: &Item, base: usize, read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Seen {
    let Some(found) = read(item.rva, length(&item.kind)) else {
        return Seen::Outside;
    };
    match expected(&item.kind, base) {
        None => Seen::Dumped(found),
        Some(want) if want == found => Seen::Same,
        Some(_) => Seen::Differs(found),
    }
}

/// `bytes` for the log: two hex digits each, sixteen to a line, each line
/// after the RVA of its first.
fn hex(rva: usize, bytes: &[u8]) -> String {
    bytes
        .chunks(16)
        .enumerate()
        .map(|(i, line)| format!("\n  +{:#09x}: {}", rva + 16 * i, line.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")))
        .collect()
}

pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_MENU_JOGO_PROBE").is_ok_and(|v| v.trim() == "1"))
}

/// The title's image (0 until [`install`] ran with the switch on) and its
/// size.
static BASE: AtomicUsize = AtomicUsize::new(0);
static SIZE: AtomicUsize = AtomicUsize::new(0);

/// The mapped image's size, from its headers.
///
/// # Safety
/// `base` is a mapped image.
unsafe fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers: `e_lfanew` at 0x3c, and the
    // 64-bit optional header's `SizeOfImage` at NT headers + 0x50.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

/// Compares every place of the table with the image and says what it found.
///
/// # Safety
/// `base` is the mapped title image.
pub(super) unsafe fn install(base: usize) {
    if !on() {
        return;
    }
    // SAFETY: the caller's mapped image.
    let size = unsafe { image_size(base) };
    let read = |rva: usize, n: usize| {
        // SAFETY: inside the mapped image, whose headers gave its size.
        rva.checked_add(n).is_some_and(|end| end <= size).then(|| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec())
    };
    let (mut same, mut differ, mut outside, mut dumped) = (0, 0, 0, 0);
    for item in super::probe_table::ITEMS.iter().chain(super::probe_more::ITEMS) {
        match look(item, base, &read) {
            Seen::Same => same += 1,
            Seen::Differs(found) => {
                differ += 1;
                let want = expected(&item.kind, base).unwrap_or_default();
                tracing::warn!(
                    "menu probe: {} at +{:#x} DIFFERS: found {found:02x?}, the notes say {want:02x?}",
                    item.name,
                    item.rva
                );
            }
            Seen::Outside => {
                outside += 1;
                tracing::warn!("menu probe: {} at +{:#x} is not in the image", item.name, item.rva);
            }
            Seen::Dumped(bytes) => {
                dumped += 1;
                tracing::info!("menu probe: {} ({} bytes):{}", item.name, bytes.len(), hex(item.rva, &bytes));
            }
        }
    }
    tracing::info!(
        base = format_args!("{base:#x}"),
        size = format_args!("{size:#x}"),
        "menu probe: {same} places as the notes say, {differ} differ, {outside} outside the image, {dumped} written out (LARP_MENU_JOGO_PROBE=1; nothing is changed)"
    );
    SIZE.store(size, Ordering::Relaxed);
    BASE.store(base, Ordering::Release);
}

/// Where the notes put the manager's table of functions, the function in
/// its slot 0x48 (the current block), and the global that leads to the
/// manager.
const MANAGER_VTABLE: usize = 0x619_4cc0;
const CURRENT_GETTER: usize = 0x507_3a10;
const MANAGER_GLOBAL: usize = 0xaad_3ce0;

/// At the title's asking of its settings manager (`manager`), once: where
/// its table of functions and the functions of the slots the notes name lie,
/// against the notes.
///
/// # Safety
/// `manager` is the title's settings manager.
pub(crate) unsafe fn manager_asked(manager: usize) {
    static SAID: AtomicBool = AtomicBool::new(false);
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || SAID.load(Ordering::Relaxed) || SAID.swap(true, Ordering::Relaxed) {
        return;
    }
    let size = SIZE.load(Ordering::Relaxed);
    let inside = |at: usize, n: usize| at >= base && at.checked_add(n).is_some_and(|end| end <= base + size);
    // SAFETY: the manager is an object of the title's: its first word is its
    // table of functions.
    let vtable = unsafe { (manager as *const usize).read_unaligned() };
    let slot = |at: usize| {
        // SAFETY: a slot of a table of functions inside the image.
        inside(vtable.wrapping_add(at), 8).then(|| unsafe { (vtable.wrapping_add(at) as *const usize).read_unaligned() }.wrapping_sub(base))
    };
    // The global the notes say leads to the manager ([[base + global] + 8]).
    // Only the global itself is read, which lies in the image: where it
    // points is not ours to trust (a read there could fault on the title's
    // thread), so what it holds is said, to be compared with the manager.
    // SAFETY: inside the image.
    let global = inside(base + MANAGER_GLOBAL, 8).then(|| unsafe { ((base + MANAGER_GLOBAL) as *const usize).read_unaligned() });
    tracing::info!(
        manager = format_args!("{manager:#x}"),
        vtable = format_args!("+{:#x}", vtable.wrapping_sub(base)),
        vtable_as_noted = vtable.wrapping_sub(base) == MANAGER_VTABLE,
        slot_40_set = format_args!("{:x?}", slot(0x40)),
        slot_48_current = format_args!("{:x?}", slot(0x48)),
        slot_48_as_noted = slot(0x48) == Some(CURRENT_GETTER),
        slot_f8_feature_test = format_args!("{:x?}", slot(0xf8)),
        global_holds = format_args!("{global:x?}"),
        "menu probe: the title's settings manager"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: usize = 0x1_4000_0000;

    /// A false image of 0x40 bytes: 0x10.. holds 1 2 3 4, 0x20.. a pointer to
    /// `BASE + 0x1234`.
    fn read(rva: usize, n: usize) -> Option<Vec<u8>> {
        let mut image = vec![0u8; 0x40];
        image[0x10..0x14].copy_from_slice(&[1, 2, 3, 4]);
        image[0x20..0x28].copy_from_slice(&((BASE + 0x1234) as u64).to_le_bytes());
        image.get(rva..rva.checked_add(n)?).map(<[u8]>::to_vec)
    }

    fn item(rva: usize, kind: Kind) -> Item {
        Item { name: "a place", rva, kind }
    }

    #[test]
    fn bytes_that_are_there_are_the_same_and_one_off_differs() {
        assert_eq!(look(&item(0x10, Kind::Code(&[1, 2, 3, 4])), BASE, &read), Seen::Same);
        assert_eq!(look(&item(0x10, Kind::Bytes(&[1, 2, 3])), BASE, &read), Seen::Same);
        assert_eq!(look(&item(0x10, Kind::Code(&[1, 2, 3, 5])), BASE, &read), Seen::Differs(vec![1, 2, 3, 4]));
        assert_eq!(look(&item(0x11, Kind::Code(&[1, 2, 3, 4])), BASE, &read), Seen::Differs(vec![2, 3, 4, 0]));
    }

    #[test]
    fn a_word_and_a_pointer_are_compared_as_the_image_holds_them() {
        assert_eq!(look(&item(0x10, Kind::U32(0x0403_0201)), BASE, &read), Seen::Same);
        assert_eq!(look(&item(0x10, Kind::U32(0x0102_0304)), BASE, &read), Seen::Differs(vec![1, 2, 3, 4]));
        assert_eq!(look(&item(0x20, Kind::Target(0x1234)), BASE, &read), Seen::Same);
        assert!(matches!(look(&item(0x20, Kind::Target(0x1235)), BASE, &read), Seen::Differs(_)));
        // Another base: the pointer is not that image's.
        assert!(matches!(look(&item(0x20, Kind::Target(0x1234)), BASE + 0x1_0000, &read), Seen::Differs(_)));
    }

    #[test]
    fn what_is_not_in_the_image_is_said_so_and_a_dump_expects_nothing() {
        assert_eq!(look(&item(0x3e, Kind::U32(0)), BASE, &read), Seen::Outside);
        assert_eq!(look(&item(usize::MAX, Kind::Dump(4)), BASE, &read), Seen::Outside);
        assert_eq!(look(&item(0x10, Kind::Dump(6)), BASE, &read), Seen::Dumped(vec![1, 2, 3, 4, 0, 0]));
    }

    #[test]
    fn the_table_has_no_place_twice_by_name_and_nothing_empty() {
        let items = super::super::probe_table::ITEMS;
        assert!(items.len() > 100);
        let mut names: Vec<&str> = items.iter().map(|i| i.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), items.len(), "a name twice");
        for i in items {
            assert!(i.rva != 0 && length(&i.kind) != 0, "{}", i.name);
            assert!(i.rva < 0x1000_0000, "{}: an RVA, not an address", i.name);
            if let Kind::Target(rva) = i.kind {
                assert!(rva < 0x1000_0000, "{}", i.name);
            }
        }
    }

    #[test]
    fn bytes_go_to_the_log_sixteen_to_a_line() {
        let bytes: Vec<u8> = (0u8..17).collect();
        assert_eq!(hex(0x239_d470, &bytes), "\n  +0x239d470: 00 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f\n  +0x239d480: 10");
    }
}
