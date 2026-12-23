//! FAVELA (22/12): what the host's ray tracing does otherwise on AMD and Intel cards.
//!
//! Every rule is off on an NVIDIA card unless its switch says `1`, so the owner's RTX 5090 records
//! the lists it did before. None was run on a card of AMD or Intel: UNTESTED there.
//!
//! - `LARP_DROP_UNBUILT_RT=1`: a dispatch or draw that would trace a top level bound to it, in the
//!   title's structure memory, that does not stand there (not built yet, or its build refused), or
//!   that reads title memory by address and traces no host structure, is left out instead of run:
//!   other ports lost the card there (0x887A0006). Unset, AMD's and Intel's cards only count the
//!   times (`count`): the second rule may take a program that walks nothing, and what is left out
//!   keeps its old picture. A structure picked from the view heap is not looked at. Adapted from
//!   skuza-oss/vodka 0.9.0 (`crates/larp-gpu/src/rt.rs`, `drop_unbuilt`), GPL-3.0-or-later.
//! - `LARP_RT_FULL_TLAS` (AMD): a top level the title updates is built whole, in the same place,
//!   with a scratch of ours of the full build's size (the title gave an update's). A build whole is
//!   always allowed where an update is (D3D12's ray tracing specification, `PERFORM_UPDATE`).
//! - `LARP_RT_UPDATE_FLAGS` (AMD): the specification wants an update's flags to be those of the
//!   build it stands on; the compaction flag is put as it was there.
//! - `LARP_RT_EMPTY_WAIT` (Intel): a barrier behind the build of the empty top level. (That Intel
//!   needs one is VIctory Bogdy's note, GPL-3.0-only; the code is ours.)
//! - `LARP_RT_EMPTY_TRIANGLE` (AMD): the empty top level holds one tiny triangle far outside the
//!   world, which practically no ray meets: a top level of no instances is address zero to AMD's driver, and a
//!   program that reads its data lost the card there. (The finding and the idea are
//!   skuza-oss/vodka's #3699, commit 585c9b7c, GPL-3.0-or-later; the code is ours.)
//! - `LARP_RDNA2_RT` (RDNA 2 alone): the copies of the positions end before the builds begin, no
//!   more than [`RDNA2_TOGETHER`] builds run at once, and the card writes the compacted sizes in
//!   its own memory, copied behind the builds to where the CPU reads them. Adapted from
//!   skuza-oss/vodka 0.9.0 (commits 8c73a03 and d3f3e83, its #4910 and #4979), GPL-3.0-or-later.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::amdgen::{AmdGen, Vendor};
use crate::vendor_profile::{Lever, asked, state};

/// What happens to a program that would trace what nothing has built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unbuilt {
    /// It runs, as it always did.
    Run,
    /// It runs and is counted (`count`).
    Count,
    /// It is left out.
    Drop,
}

fn unbuilt_for(value: Option<&str>, by_card: bool) -> Unbuilt {
    if value.is_some_and(|v| v.trim().eq_ignore_ascii_case("count")) {
        return Unbuilt::Count;
    }
    match asked(value) {
        Some(true) => Unbuilt::Drop,
        None if by_card => Unbuilt::Count,
        _ => Unbuilt::Run,
    }
}

pub(super) fn unbuilt() -> Unbuilt {
    static RULE: OnceLock<Unbuilt> = OnceLock::new();
    *RULE.get_or_init(|| {
        unbuilt_for(std::env::var(Lever::RtDropUnbuilt.switch()).ok().as_deref(), state(Lever::RtDropUnbuilt))
    })
}

/// A program met what nothing has built ([`Unbuilt::Drop`] or [`Unbuilt::Count`]): said at 1, 2, 4, ...
pub(super) fn met_unbuilt(hash: &str, what: &str, rule: Unbuilt) {
    static MET: AtomicU64 = AtomicU64::new(0);
    let times = MET.fetch_add(1, Ordering::Relaxed) + 1;
    if times.is_power_of_two() {
        tracing::warn!(
            target: "larp_gpu::host",
            times,
            hash,
            what,
            left_out = rule == Unbuilt::Drop,
            "host ray tracing: a program would trace what nothing has built (LARP_DROP_UNBUILT_RT; said at 1, 2, 4, ... times)"
        );
    }
}

/// A rule's state, read and said once.
fn once(cell: &OnceLock<bool>, lever: Lever, what: &str) -> bool {
    *cell.get_or_init(|| {
        let on = state(lever);
        if on {
            tracing::info!(target: "larp_gpu::host", "host ray tracing: {what} ({})", lever.switch());
        }
        on
    })
}

pub(super) fn full_top() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    once(&ON, Lever::RtFullTop, "top levels are built whole, never updated")
}

pub(super) fn update_flags() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    once(&ON, Lever::RtUpdateFlags, "an update keeps its structure's compaction flag")
}

pub(super) fn empty_wait() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    once(&ON, Lever::RtEmptyWait, "the empty top level's build is waited for")
}

pub(super) fn empty_triangle() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    once(&ON, Lever::RtEmptyTriangle, "the empty top level holds a triangle no ray meets")
}

/// A top level the title itself builds of no instances, on a card where ours is given a triangle:
/// said at 1, 2, 4, ... It is left as it is until a player's log says that the title makes any.
pub(super) fn met_empty_top() {
    static MET: AtomicU64 = AtomicU64::new(0);
    let times = MET.fetch_add(1, Ordering::Relaxed) + 1;
    if times.is_power_of_two() {
        tracing::warn!(
            target: "larp_gpu::host",
            times,
            "host ray tracing: the title built a top level of no instances (LARP_RT_EMPTY_TRIANGLE is for the layer's own; said at 1, 2, 4, ... times)"
        );
    }
}

/// Where that triangle lies on each axis, in metres, and its size: 1,700 km from the world and off
/// its axes, where a ray would need that reach and that one direction.
const FAR: f32 = -1.0e6;
const FAR_SIZE: f32 = 1.0;

/// Its three corners (12 bytes each), then, at [`FAR_INSTANCE`], the one instance of the bottom
/// level at `bottom` (`D3D12_RAYTRACING_INSTANCE_DESC`: a 3x4 transform, here none; the mask in
/// the first word's top byte, so that a driver does not take the instance for none; no flags).
pub(super) const FAR_INSTANCE: usize = 64;
pub(super) fn far_triangle(bottom: u64) -> [u8; 128] {
    let mut out = [0u8; 128];
    let corners = [[FAR, FAR, FAR], [FAR + FAR_SIZE, FAR, FAR], [FAR, FAR + FAR_SIZE, FAR]];
    for (i, v) in corners.iter().flatten().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    let instance = &mut out[FAR_INSTANCE..];
    for i in [0, 5, 10] {
        instance[i * 4..i * 4 + 4].copy_from_slice(&1.0f32.to_le_bytes());
    }
    instance[48..52].copy_from_slice(&(0xFFu32 << 24).to_le_bytes());
    instance[56..64].copy_from_slice(&bottom.to_le_bytes());
    out
}

/// Whether the update of a top level that stands with `standing` bytes is made a full build of
/// `full` bytes: only where that fits where it stands.
pub(super) fn whole(on: bool, top: bool, standing: Option<u64>, full: u64) -> bool {
    on && top && standing.is_some_and(|s| s >= full)
}

/// An update's flags with the bit `compaction` as its structure was built (`built_with`).
pub(super) fn matched(flags: u32, compaction: u32, built_with: bool) -> u32 {
    if built_with { flags | compaction } else { flags & !compaction }
}

/// The builds an RDNA 2 card runs at once ([`rdna2`]).
pub(super) const RDNA2_TOGETHER: u32 = 4;

fn rdna2_for(value: Option<&str>, vendor: u32, device: u32) -> bool {
    asked(value).unwrap_or_else(|| {
        let asked_gen = crate::amdgen::parse_asked(std::env::var("LARP_AMD_GEN").ok().as_deref());
        crate::amdgen::generation_for(Vendor::of(vendor), device, asked_gen) == Some(AmdGen::Rdna2)
    })
}

pub(super) fn rdna2() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let (vendor, device) = crate::host::host_if_made().and_then(|h| h.adapter_ids()).unwrap_or((0, 0));
        let on = rdna2_for(std::env::var("LARP_RDNA2_RT").ok().as_deref(), vendor, device);
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                together = RDNA2_TOGETHER,
                "host ray tracing: the RDNA 2 rules, on [{vendor:04x}:{device:04x}] (LARP_RDNA2_RT; UNTESTED by us)"
            );
        }
        on
    })
}

/// Counts a build in `since` (those since the last barrier), and says whether a barrier goes before
/// it for running no more than `most` at once (0: no limit). `waited`: one was put before it anyway.
pub(super) fn too_many(since: &mut u32, most: u32, waited: bool) -> bool {
    let wait = !waited && most != 0 && *since >= most;
    *since = if wait || waited { 1 } else { *since + 1 };
    wait
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::amdgen::{VENDOR_AMD, VENDOR_INTEL, VENDOR_NVIDIA};

    #[test]
    fn unbuilt_by_switch_and_card() {
        assert_eq!(unbuilt_for(None, true), Unbuilt::Count, "AMD and Intel: nothing is left out unless asked");
        assert_eq!(unbuilt_for(None, false), Unbuilt::Run);
        assert_eq!(unbuilt_for(Some("0"), true), Unbuilt::Run);
        assert_eq!(unbuilt_for(Some("1"), false), Unbuilt::Drop);
        assert_eq!(unbuilt_for(Some(" Count "), true), Unbuilt::Count);
    }

    #[test]
    fn a_top_level_is_built_whole_only_where_it_fits() {
        assert!(whole(true, true, Some(4096), 4096));
        assert!(!whole(true, true, Some(4095), 4096), "a compacted one");
        assert!(!whole(true, true, None, 4096), "none stands there: it is a full build already");
        assert!(!whole(true, false, Some(4096), 4096), "a bottom level");
        assert!(!whole(false, true, Some(4096), 4096));
    }

    #[test]
    fn an_update_takes_its_structure_s_flag() {
        assert_eq!(matched(0x21, 0x2, true), 0x23);
        assert_eq!(matched(0x23, 0x2, false), 0x21);
        assert_eq!(matched(0x23, 0x2, true), 0x23);
    }

    /// The bytes as the two builds read them: three corners that are a triangle, then one
    /// instance as D3D12 lays it out.
    #[test]
    fn the_far_triangle_is_what_the_builds_read() {
        use windows::Win32::Graphics::Direct3D12::D3D12_RAYTRACING_INSTANCE_DESC;
        const BOTTOM: u64 = 0x1234_5678_9abc_de00;
        let bytes = far_triangle(BOTTOM);
        let number = |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let corner = |i: usize| [number(i * 12), number(i * 12 + 4), number(i * 12 + 8)];
        assert_eq!(corner(0), [FAR; 3]);
        assert_eq!(corner(1), [FAR + FAR_SIZE, FAR, FAR]);
        assert_eq!(corner(2), [FAR, FAR + FAR_SIZE, FAR]);
        assert!(corner(0) != corner(1) && corner(0) != corner(2), "told apart as f32 that far out");
        assert_eq!(FAR_INSTANCE % 16, 0, "an instance's address is a multiple of 16");
        assert_eq!(FAR_INSTANCE + std::mem::size_of::<D3D12_RAYTRACING_INSTANCE_DESC>(), bytes.len());
        // SAFETY: the instance's bytes, all inside the array, read unaligned; plain numbers.
        let instance: D3D12_RAYTRACING_INSTANCE_DESC =
            unsafe { std::ptr::read_unaligned(bytes[FAR_INSTANCE..].as_ptr().cast()) };
        assert_eq!(instance.Transform, [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        assert_eq!(instance._bitfield1, 0xff00_0000, "the mask is every bit, the id 0");
        assert_eq!(instance._bitfield2, 0, "no flags");
        assert_eq!(instance.AccelerationStructure, BOTTOM);
    }

    #[test]
    fn the_rdna_2_rules_are_rdna_2_s_alone() {
        // RX 6700 XT, RX 6800 XT, Radeon 680M.
        for id in [0x73df, 0x73bf, 0x1681] {
            assert!(rdna2_for(None, VENDOR_AMD, id), "{id:#06x}");
        }
        // RX 7900 XTX, RX 7600M XT, 780M, 890M, RX 9070 XT, RX 9060 XT, RX 5700 XT, one not known.
        for id in [0x744c, 0x73f0, 0x15bf, 0x150e, 0x7550, 0x7590, 0x731f, 0x1234] {
            assert!(!rdna2_for(None, VENDOR_AMD, id), "{id:#06x}");
        }
        assert!(!rdna2_for(None, VENDOR_NVIDIA, 0x2c18), "the owner's RTX 5090");
        assert!(!rdna2_for(None, VENDOR_NVIDIA, 0x73df));
        assert!(!rdna2_for(None, VENDOR_INTEL, 0xe20b));
        assert!(rdna2_for(Some("1"), VENDOR_NVIDIA, 0x2c18));
        assert!(!rdna2_for(Some("0"), VENDOR_AMD, 0x73df));
    }

    #[test]
    fn no_more_than_the_limit_at_once() {
        let run = |most, waited: &[bool]| {
            let mut since = 0;
            waited.iter().map(|&w| too_many(&mut since, most, w)).collect::<Vec<_>>()
        };
        assert_eq!(run(0, &[false; 9]), [false; 9], "no limit: no barrier of ours");
        assert_eq!(run(4, &[false; 9]), [false, false, false, false, true, false, false, false, true]);
        // A barrier that was there anyway starts the count again.
        assert_eq!(run(2, &[false, false, true, false, false]), [false, false, false, false, true]);
    }
}
