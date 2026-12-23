//! The vendor profile: one table of the defaults the layer's per-vendor levers take by the host
//! card's maker, the proof line that lists them, and `LARP_VENDOR_AS`, a test's switch that makes
//! every rule by maker or chip follow another card than the real one.
//!
//! Port of the Kelvaroq contributors' `kelvaroq-gpu/src/host/vendor_profile.rs` and
//! `vendor_profile/pose.rs` (fablinoo/kelvaroq 0.3.1-test.46, `8550a11`), GPL-3.0-or-later;
//! adapted on 2026-12-16 for FAVELA: the levers are this tree's (the vendor items of the Kelvaroq
//! inventory, `muse\relatorios\fornecedores-2026-12-16.md`), the vendor and generation helpers stay
//! [`crate::amdgen`]'s, and `KELVAROQ_AMD_TRIAL` is not ported.
//!
//! Every lever here that a maker turns on by default is UNTESTED on that maker's cards: the
//! layer's test bench is an NVIDIA card, where `LARP_VENDOR_AS` only shows that the gate turns
//! the code on, that it runs, and that the real card's defaults are unchanged.

use std::sync::OnceLock;

use crate::amdgen::{AmdGen, VENDOR_AMD, VENDOR_INTEL, VENDOR_NVIDIA, Vendor};

/// The switch that poses the profile as another card (unset by default).
pub(crate) const POSE_SWITCH: &str = "LARP_VENDOR_AS";

// The usual chip of each maker for a pose that names no chip, and the chips a word names.
const NAVI_21: u32 = 0x73bf;
const NAVI_31: u32 = 0x744c;
const NAVI_48: u32 = 0x7550;
const RTX_5080: u32 = 0x2c02;
const ARC_B580: u32 = 0xe20b;

fn usual(vendor: u32) -> Option<u32> {
    match vendor {
        VENDOR_AMD => Some(NAVI_31),
        VENDOR_NVIDIA => Some(RTX_5080),
        VENDOR_INTEL => Some(ARC_B580),
        _ => None,
    }
}

/// What a `LARP_VENDOR_AS` value asks: `amd`, `intel`, `nvidia` (that maker's usual chip),
/// `amd:rdna2`, `amd:rdna3`, `amd:rdna4`, or `<vendor>:<device>` in hex (`0x1002:0x744c`).
/// `None`: unset, empty or not understood (the real card).
pub(crate) fn asked_pose(value: Option<&str>) -> Option<(u32, u32)> {
    let value = value?.trim().to_ascii_lowercase();
    let (maker, chip) = match value.split_once(':') {
        Some((maker, chip)) => (maker.trim(), Some(chip.trim())),
        None => (value.as_str(), None),
    };
    let hex = |s: &str| u32::from_str_radix(s.strip_prefix("0x").unwrap_or(s), 16).ok().filter(|&id| id != 0 && id <= 0xffff);
    let vendor = match maker {
        "" => return None,
        "amd" => VENDOR_AMD,
        "nvidia" => VENDOR_NVIDIA,
        "intel" => VENDOR_INTEL,
        id => hex(id)?,
    };
    let device = match chip {
        None => usual(vendor)?,
        Some("rdna2") if vendor == VENDOR_AMD => NAVI_21,
        Some("rdna3") if vendor == VENDOR_AMD => NAVI_31,
        Some("rdna4") if vendor == VENDOR_AMD => NAVI_48,
        Some(id) => hex(id)?,
    };
    Some((vendor, device))
}

/// The pose `LARP_VENDOR_AS` asks for this run (read once).
pub(crate) fn pose() -> Option<(u32, u32)> {
    #[cfg(test)]
    if let Some(p) = TEST_POSE.get() {
        return p;
    }
    static POSE: OnceLock<Option<(u32, u32)>> = OnceLock::new();
    *POSE.get_or_init(|| {
        let value = std::env::var(POSE_SWITCH).ok();
        let pose = asked_pose(value.as_deref());
        if pose.is_none()
            && let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty())
        {
            tracing::warn!(
                target: "larp_gpu::host",
                "vendor profile: {POSE_SWITCH}={value} not understood (amd, nvidia, intel, amd:rdna2, amd:rdna3, \
                 amd:rdna4, or <vendor>:<device> in hex): the real card's profile"
            );
        }
        pose
    })
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_POSE: std::cell::Cell<Option<Option<(u32, u32)>>> = const { std::cell::Cell::new(None) };
}

/// The card every rule by maker or chip follows: the pose, else the real `(vendor, device)`.
pub(crate) fn posed(vendor: u32, device: u32) -> (u32, u32) {
    pose().unwrap_or((vendor, device))
}

/// The vendor of the card the host device is tried on first ([`crate::cardpick`]), the one it is
/// made on in the usual case, asked before the device is made (no device), posed: for the
/// settings that must be decided before the device (device-removed data). 0 where none.
pub(crate) fn vendor_before_device() -> u32 {
    static VENDOR: OnceLock<u32> = OnceLock::new();
    *VENDOR.get_or_init(|| {
        if let Some((vendor, _)) = pose() {
            return vendor;
        }
        if cfg!(test) {
            return 0;
        }
        crate::cardpick::first().map_or(0, |d| crate::cardpick::real_ids(&d).0)
    })
}

/// A lever's default on a maker's cards.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Setting {
    On,
    Off,
}

use Setting::{Off, On};

/// The per-vendor levers of this table (the vendor items of the Kelvaroq inventory).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Lever {
    /// A1: the title's SHADER_RESOURCE layout kept (`crate::barriers::keep_srv_layout`).
    KeepSrvLayout,
    /// I3: barriers ahead of the title's exposure sums and meter (`exposure_waits`).
    ArcExposureWait,
    /// I5: device-removed data `auto` when `LARP_D3D12_DRED` is unset (`crate::host::dred_on`).
    DredAuto,
    /// A3: pipelines the driver's compiler faulted on, set aside across runs
    /// (`crate::pipeline::blobs`).
    CompilerSetAside,
    /// AMD8, INT8: a program does not trace a structure nothing has built (`crate::rt::cards`).
    RtDropUnbuilt,
    /// AMD7: a top level is built whole where the title updates it (`crate::rt::cards`).
    RtFullTop,
    /// AMD10: an update keeps the compaction flag its structure was built with (`crate::rt::cards`).
    RtUpdateFlags,
    /// INT11: the empty top level's build is waited for (`crate::rt::cards`).
    RtEmptyWait,
    /// The empty top level holds a triangle no ray meets (`crate::rt::cards`).
    RtEmptyTriangle,
}

/// One row: the lever, its switch (a value `0`/`1` wins over the row), and its default on AMD,
/// Intel, NVIDIA and other cards.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Row {
    pub(crate) lever: Lever,
    pub(crate) switch: &'static str,
    pub(crate) columns: [Setting; 4],
}

/// The table. The RT gathers' barriers go by chip, not by maker ([`rt_gathers`]).
#[rustfmt::skip]
pub(crate) const TABLE: [Row; 9] = [
    //                                                                 AMD  Intel NVIDIA other
    Row { lever: Lever::KeepSrvLayout, switch: "LARP_KEEP_SRV_LAYOUT", columns: [On, Off, Off, Off] },
    Row { lever: Lever::ArcExposureWait, switch: "LARP_ARC_EXPOSURE_WAIT", columns: [Off, On, Off, Off] },
    Row { lever: Lever::DredAuto, switch: "LARP_DRED_AUTO_VENDOR", columns: [Off, On, Off, Off] },
    Row { lever: Lever::CompilerSetAside, switch: "LARP_COMPILER_SET_ASIDE", columns: [On, Off, Off, Off] },
    Row { lever: Lever::RtDropUnbuilt, switch: "LARP_DROP_UNBUILT_RT", columns: [On, On, Off, Off] },
    Row { lever: Lever::RtFullTop, switch: "LARP_RT_FULL_TLAS", columns: [On, Off, Off, Off] },
    Row { lever: Lever::RtUpdateFlags, switch: "LARP_RT_UPDATE_FLAGS", columns: [On, Off, Off, Off] },
    Row { lever: Lever::RtEmptyWait, switch: "LARP_RT_EMPTY_WAIT", columns: [Off, On, Off, Off] },
    Row { lever: Lever::RtEmptyTriangle, switch: "LARP_RT_EMPTY_TRIANGLE", columns: [On, Off, Off, Off] },
];

impl Lever {
    fn row(self) -> &'static Row {
        TABLE.iter().find(|r| r.lever == self).expect("every lever has a row in the table")
    }

    /// The lever's switch.
    pub(crate) fn switch(self) -> &'static str {
        self.row().switch
    }
}

fn column(vendor: u32) -> usize {
    match Vendor::of(vendor) {
        Vendor::Amd => 0,
        Vendor::Intel => 1,
        Vendor::Nvidia => 2,
        Vendor::Other => 3,
    }
}

/// A switch's value as asked: `0`/`off`/`false`/`no` off, `1`/`on`/`true`/`yes` on, else none.
pub(crate) fn asked(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Some(false),
        "1" | "on" | "true" | "yes" => Some(true),
        _ => None,
    }
}

/// Whether `lever` is on with its switch at `value` on a card of `vendor`: the switch if it says
/// `0` or `1`, else the table.
pub(crate) fn state_in(lever: Lever, value: Option<&str>, vendor: u32) -> bool {
    asked(value).unwrap_or(lever.row().columns[column(vendor)] == On)
}

/// The vendor the profile follows: the host device's adapter, posed ([`posed`]); before the
/// device, the adapter it is usually made on ([`vendor_before_device`]).
pub(crate) fn vendor() -> u32 {
    #[cfg(test)]
    if let Some(p) = TEST_POSE.get() {
        return p.map_or(0, |p| p.0);
    }
    match crate::host::host_if_made().and_then(|h| h.adapter_ids()) {
        Some((vendor, _)) => vendor,
        None => vendor_before_device(),
    }
}

/// [`state_in`] for this run: the lever's switch from the environment, the profile's vendor.
pub(crate) fn state(lever: Lever) -> bool {
    state_in(lever, std::env::var(lever.switch()).ok().as_deref(), vendor())
}

/// The RT gathers' ordering by default on a card of PCI vendor `vendor` and device `device`:
/// `[regular, isolate]`, the barriers around the live gathers (`LARP_RT_GATHER_BARRIER`) and the
/// primary gather's isolation, a full barrier before and after it (`LARP_RT_PRIMARY_ISOLATE`).
///
/// From the Kelvaroq contributors' `rt_gathers` (its comment, the only hardware numbers of these
/// items, AFFIRMED there, never measured here): both on RDNA 2 and RDNA 3, an RX 7900 GRE lost its
/// card on the primary gather's indirect execution with both off (their test.41 and test.43);
/// RDNA 4 the barriers, the isolation on Navi 48 only; Intel, every chip, both, as an Arc hung
/// (`DXGI_ERROR_DEVICE_HUNG`) within a second of the first indirect primary gather on entering
/// the world (their test.43 to 45). RDNA 1 and other makers: none; an AMD chip of no number
/// here, both (22/12).
pub(crate) fn rt_gathers(vendor: u32, device: u32) -> [bool; 2] {
    match Vendor::of(vendor) {
        Vendor::Intel => [true, true],
        Vendor::Amd => match crate::amdgen::generation(device) {
            // (FAVELA, 22/12: and the GPUs inside processors, RDNA 3.5 with RDNA 3, UNTESTED.)
            // (And one whose number is not known, most likely newer than the table: the guards cost
            // a wait, their lack was a lost card. One without ray tracing never gets to them.)
            Some(AmdGen::Rdna2 | AmdGen::Rdna3 | AmdGen::Rdna35) | None => [true, true],
            Some(AmdGen::Rdna4) => [true, device == NAVI_48],
            Some(AmdGen::Rdna1) => [false, false],
        },
        _ => [false, false],
    }
}

/// The title's live irradiance gather (`IrradianceCache_GatherVBuffer_WithFar`) and primary gather
/// (`Primary_GatherVBuffer_WithFar`): the same larp hashes as `crate::bvh`'s walkers.
pub(crate) const GATHER_WITH_FAR: &str = "b58eb3ca6ee46427";
pub(crate) const PRIMARY_WITH_FAR: &str = "3592426e3e9142d8";

/// The barriers around an indirect dispatch of program `hash` that traces host structures
/// (`traces`), with the regular barriers `gather` and the primary's isolation `primary` on or not:
/// `(before, after)`. The primary gather isolated: a full barrier before and after. Else, with
/// the regular barriers, a full barrier before either gather, and after the irradiance gather.
/// From the Kelvaroq contributors' `raytracing/irradiance.rs` (GPL-3.0-or-later).
pub(crate) fn gather_barriers_with(hash: &str, traces: bool, gather: bool, primary: bool) -> [bool; 2] {
    if !traces || !matches!(hash, PRIMARY_WITH_FAR | GATHER_WITH_FAR) {
        return [false, false];
    }
    if hash == PRIMARY_WITH_FAR && primary {
        return [true, true];
    }
    if !gather {
        return [false, false];
    }
    [true, hash == GATHER_WITH_FAR]
}

/// The RT gathers' switches for this run, read once: `[regular, isolate]` (`LARP_RT_GATHER_BARRIER`,
/// `LARP_RT_PRIMARY_ISOLATE`: `0` off, `1` on, else by chip, [`rt_gathers`]), with their proof lines.
fn gathers_on() -> [bool; 2] {
    static ON: OnceLock<[bool; 2]> = OnceLock::new();
    *ON.get_or_init(|| {
        let (vendor, device) = crate::host::host_if_made().and_then(|h| h.adapter_ids()).unwrap_or((vendor(), 0));
        let [by_chip, isolated] = rt_gathers(vendor, device);
        let regular = asked(std::env::var("LARP_RT_GATHER_BARRIER").ok().as_deref()).unwrap_or(by_chip);
        let isolate = asked(std::env::var("LARP_RT_PRIMARY_ISOLATE").ok().as_deref()).unwrap_or(regular && isolated);
        let untested = if matches!(Vendor::of(vendor), Vendor::Amd | Vendor::Intel) { ", UNTESTED on this maker's cards" } else { "" };
        tracing::info!(
            target: "larp_gpu::host",
            regular,
            isolate,
            "host ray tracing: barriers around the RT gathers' indirect dispatches on [{vendor:04x}:{device:04x}] \
             (LARP_RT_GATHER_BARRIER, LARP_RT_PRIMARY_ISOLATE: by chip, AMD but RDNA 1, and Intel{untested})"
        );
        [regular, isolate]
    })
}

/// [`gather_barriers_with`] for this run.
pub(crate) fn gather_barriers(hash: &str, traces: bool) -> [bool; 2] {
    if !traces || !matches!(hash, PRIMARY_WITH_FAR | GATHER_WITH_FAR) {
        return [false, false];
    }
    let [gather, primary] = gathers_on();
    let out = gather_barriers_with(hash, traces, gather, primary);
    if out[0] {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::info!(target: "larp_gpu::host", program = hash, "host ray tracing: the first barrier around an RT gather recorded");
        });
    }
    out
}

/// The title's exposure sums and meter (the Kelvaroq contributors' `host/arc/exposure.rs`, the same
/// hash scheme as larp's).
pub(crate) const EXPOSURE_SUMS: &str = "214cae4f6e1ef745";
pub(crate) const EXPOSURE_METER: &str = "e622b718b6d9b057";

/// What goes before a dispatch of program `hash` with the exposure wait on: `[flush, wait]`. Before
/// the sums both, before the meter the flush, else none.
pub(crate) fn exposure_waits_for(hash: &str) -> [bool; 2] {
    if hash.eq_ignore_ascii_case(EXPOSURE_SUMS) {
        [true, true]
    } else if hash.eq_ignore_ascii_case(EXPOSURE_METER) {
        [true, false]
    } else {
        [false, false]
    }
}

/// [`exposure_waits_for`] for this run, with `LARP_ARC_EXPOSURE_WAIT` (Intel on, UNTESTED there).
pub(crate) fn exposure_waits(hash: &str) -> [bool; 2] {
    let waits = exposure_waits_for(hash);
    if waits == [false, false] {
        return waits;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    let on = *ON.get_or_init(|| {
        let on = state(Lever::ArcExposureWait);
        tracing::info!(
            target: "larp_gpu::host",
            on,
            vendor = format_args!("{:#06x}", vendor()),
            "Arc exposure wait: barriers ahead of the title's exposure sums and meter (LARP_ARC_EXPOSURE_WAIT: Intel on, \
             UNTESTED on Intel cards; 0 off, 1 on)"
        );
        on
    });
    if !on {
        return [false, false];
    }
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::info!(target: "larp_gpu::host", program = hash, "Arc exposure wait: the first barriers recorded ahead of an exposure dispatch");
    });
    waits
}

/// The proof line: the maker the profile follows, each lever's state (`*` where its switch set
/// it), the RT gathers', and the pose.
pub(crate) fn line(vendor: u32, device: u32, value: impl Fn(&str) -> Option<String>) -> String {
    let mut levers: Vec<String> = TABLE
        .iter()
        .map(|row| {
            let v = value(row.switch);
            let set = if asked(v.as_deref()).is_some() { "*" } else { "" };
            format!("{}={}{set}", row.switch, u8::from(state_in(row.lever, v.as_deref(), vendor)))
        })
        .collect();
    let gathers = rt_gathers(vendor, device);
    for (k, switch) in ["LARP_RT_GATHER_BARRIER", "LARP_RT_PRIMARY_ISOLATE"].into_iter().enumerate() {
        let v = value(switch);
        let set = if asked(v.as_deref()).is_some() { "*" } else { "" };
        levers.push(format!("{switch}={}{set}", u8::from(asked(v.as_deref()).unwrap_or(gathers[k]))));
    }
    let simulated = value(POSE_SWITCH)
        .filter(|v| asked_pose(Some(v.as_str())).is_some())
        .map(|v| format!(" SIMULATED ({POSE_SWITCH}={})", v.trim()))
        .unwrap_or_default();
    let untested = match Vendor::of(vendor) {
        Vendor::Amd | Vendor::Intel => " - the defaults of this maker are UNTESTED on its cards (tested on NVIDIA only)",
        _ => "",
    };
    format!(
        "vendor profile: {} [{vendor:04x}:{device:04x}]{simulated} ({}; a switch set to 0 or 1, marked *, wins over the \
         profile){untested}",
        Vendor::of(vendor).name(),
        levers.join(" ")
    )
}

/// Says the profile once, when the host device is made on a card of `real` (vendor, device).
pub(crate) fn settle(real: (u32, u32)) {
    static SAID: OnceLock<()> = OnceLock::new();
    SAID.get_or_init(|| {
        let (vendor, device) = posed(real.0, real.1);
        tracing::info!(target: "larp_gpu::host", "{}", line(vendor, device, |name| std::env::var(name).ok()));
        if let Some(pose) = pose() {
            tracing::warn!(
                target: "larp_gpu::host",
                "vendor profile: SIMULATED, {} [{:04x}:{:04x}] posed on a card of vendor [{:04x}] ({POSE_SWITCH}, a \
                 test's switch, unset by default): every rule by maker or chip follows the posed card; the adapter's \
                 choice, the wave width, the makers' runtimes (DLSS, Streamline, Reflex, Anti-Lag 2, XeSS, XeLL, \
                 XeFG), the samplers' place and the driver keep the real card; the real driver compiles and runs the \
                 posed maker's programs",
                Vendor::of(pose.0).name(),
                pose.0,
                pose.1,
                real.0
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poses() {
        assert_eq!(asked_pose(None), None);
        assert_eq!(asked_pose(Some("")), None);
        assert_eq!(asked_pose(Some("amd")), Some((VENDOR_AMD, NAVI_31)));
        assert_eq!(asked_pose(Some(" Intel ")), Some((VENDOR_INTEL, ARC_B580)));
        assert_eq!(asked_pose(Some("amd:rdna2")), Some((VENDOR_AMD, NAVI_21)));
        assert_eq!(asked_pose(Some("amd:rdna4")), Some((VENDOR_AMD, NAVI_48)));
        assert_eq!(asked_pose(Some("0x1002:0x747e")), Some((VENDOR_AMD, 0x747e)));
        assert_eq!(asked_pose(Some("intel:rdna2")), None);
        assert_eq!(asked_pose(Some("banana")), None);
        assert_eq!(asked_pose(Some("0x1234")), None);
    }

    #[test]
    fn table_defaults_and_switches() {
        for lever in
            [Lever::KeepSrvLayout, Lever::CompilerSetAside, Lever::RtFullTop, Lever::RtUpdateFlags, Lever::RtEmptyTriangle]
        {
            assert!(state_in(lever, None, VENDOR_AMD));
            for v in [VENDOR_INTEL, VENDOR_NVIDIA, 0] {
                assert!(!state_in(lever, None, v), "{lever:?} {v:#x}");
            }
        }
        for lever in [Lever::ArcExposureWait, Lever::DredAuto, Lever::RtEmptyWait] {
            assert!(state_in(lever, None, VENDOR_INTEL));
            for v in [VENDOR_AMD, VENDOR_NVIDIA, 0] {
                assert!(!state_in(lever, None, v), "{lever:?} {v:#x}");
            }
        }
        assert!([VENDOR_AMD, VENDOR_INTEL].iter().all(|&v| state_in(Lever::RtDropUnbuilt, None, v)));
        assert!([VENDOR_NVIDIA, 0].iter().all(|&v| !state_in(Lever::RtDropUnbuilt, None, v)));
        assert!(state_in(Lever::KeepSrvLayout, Some("1"), VENDOR_NVIDIA));
        assert!(!state_in(Lever::KeepSrvLayout, Some("0"), VENDOR_AMD));
        assert!(state_in(Lever::KeepSrvLayout, Some("maybe"), VENDOR_AMD));
    }

    #[test]
    fn gathers_by_chip() {
        assert_eq!(rt_gathers(VENDOR_NVIDIA, 0x2c02), [false, false]);
        assert_eq!(rt_gathers(VENDOR_INTEL, 0x56a0), [true, true]);
        assert_eq!(rt_gathers(VENDOR_AMD, 0x744c), [true, true]);
        assert_eq!(rt_gathers(VENDOR_AMD, 0x73bf), [true, true]);
        assert_eq!(rt_gathers(VENDOR_AMD, 0x7550), [true, true]);
        assert_eq!(rt_gathers(VENDOR_AMD, 0x7590), [true, false]);
        assert_eq!(rt_gathers(VENDOR_AMD, 0x731f), [false, false]);
        // No number of the table (here an older one, which traces no rays): guarded.
        assert_eq!(rt_gathers(VENDOR_AMD, 0x1636), [true, true]);
        assert_eq!(rt_gathers(VENDOR_AMD, 0x7fff), [true, true]);
        // RX 7600M XT, Radeon 680M, 780M and 890M.
        for id in [0x73f0, 0x1681, 0x15bf, 0x150e] {
            assert_eq!(rt_gathers(VENDOR_AMD, id), [true, true], "{id:#06x}");
        }
        assert_eq!(rt_gathers(VENDOR_NVIDIA, 0x2c18), [false, false]);
    }

    #[test]
    fn gather_barriers_by_program() {
        // Off, or not tracing host structures, or another program: none.
        assert_eq!(gather_barriers_with(PRIMARY_WITH_FAR, true, false, false), [false, false]);
        assert_eq!(gather_barriers_with(PRIMARY_WITH_FAR, false, true, true), [false, false]);
        assert_eq!(gather_barriers_with("0873f80dd84a3c5c", true, true, true), [false, false]);
        // Regular: before both, after the irradiance gather only.
        assert_eq!(gather_barriers_with(PRIMARY_WITH_FAR, true, true, false), [true, false]);
        assert_eq!(gather_barriers_with(GATHER_WITH_FAR, true, true, false), [true, true]);
        // The primary isolated: before and after, with or without the regular ones.
        assert_eq!(gather_barriers_with(PRIMARY_WITH_FAR, true, false, true), [true, true]);
        assert_eq!(gather_barriers_with(GATHER_WITH_FAR, true, false, true), [false, false]);
    }

    #[test]
    fn exposure_by_program() {
        assert_eq!(exposure_waits_for("214cae4f6e1ef745"), [true, true]);
        assert_eq!(exposure_waits_for("E622B718B6D9B057"), [true, false]);
        assert_eq!(exposure_waits_for("d511f57ab09c0a90"), [false, false]);
    }

    #[test]
    fn the_line() {
        let none = |_: &str| None;
        let l = line(VENDOR_NVIDIA, 0x2c02, none);
        assert!(l.contains("LARP_KEEP_SRV_LAYOUT=0 "), "{l}");
        assert!(!l.contains("UNTESTED"), "{l}");
        assert!(!l.contains("SIMULATED"), "{l}");
        let posed = |n: &str| (n == POSE_SWITCH).then(|| "amd".to_owned());
        let l = line(VENDOR_AMD, NAVI_31, posed);
        assert!(l.contains("LARP_KEEP_SRV_LAYOUT=1 ") && l.contains("LARP_RT_PRIMARY_ISOLATE=1"), "{l}");
        assert!(l.contains("SIMULATED (LARP_VENDOR_AS=amd)") && l.contains("UNTESTED"), "{l}");
        let forced = |n: &str| (n == "LARP_ARC_EXPOSURE_WAIT").then(|| "1".to_owned());
        assert!(line(VENDOR_NVIDIA, 0x2c02, forced).contains("LARP_ARC_EXPOSURE_WAIT=1*"));
    }
}
