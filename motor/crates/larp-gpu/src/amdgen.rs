//! The host card's vendor, and an AMD card's generation by its PCI device id rather than by what
//! its driver offers.
//!
//! Port of iceboerg00/larp-amd `9e3068f7` ("AMD: the card's generation by its PCI device id, not
//! by its driver", larp-amd #80; `crates/larp-gpu/src/amdgen.rs`), GPL-3.0-or-later, adapted on
//! 2026-12-14 for FAVELA: the vendor helper ([`Vendor`]) that gates every vendor rule of the AMD
//! and Intel ports (`LARP_NO_LIVE_QUADS`, `LARP_COHERENT_VIEWS`, `LARP_COMPILER_GUARD`, the
//! pipeline worker cap, `LARP_AMD_LEAVE_OUT`) and the `LARP_AMD_GEN` override are ours.
//!
//! The RX 6000 workarounds (`LARP_HEAP_FIRST_LANE`, `LARP_HEAP_NONUNIFORM`) used to follow a
//! driver property alone: an AMD card whose driver offers no byte offset views
//! (`D3D12_OPTIONS22`) was taken for an RX 6000 card. An RX 9070 XT with the March 2026 driver
//! (Adrenalin 26.3.1, 32.0.23033.1002) offers none either, so it got the RX 6000 workarounds and
//! lost the device at the first cutscene (larp-amd #80). The card's device id says the generation
//! whatever the driver: the id ranges below are AMD's discrete Navi chips. An id outside them (a
//! card this table does not know) keeps the driver rule.
//!
//! FAVELA (22/12): the GPUs inside AMD's processors have their generation too, one id each, and
//! Navi 33's 0x73f0 (RX 7600M XT), which stands in the middle of the RX 6000's ids, is RDNA 3. The
//! ids are AMD's public ones (its Linux driver's list, `amdgpu_drv.c` and `amdgpu_discovery.c`,
//! MIT); 0x73f0 is also in skuza-oss/vodka 0.9.0 (`crates/larp-gpu/src/vendor.rs`),
//! GPL-3.0-or-later. UNTESTED on any of these chips.

/// The PCI vendor ids of the host cards the layer tells apart.
pub(crate) const VENDOR_NVIDIA: u32 = 0x10de;
pub(crate) const VENDOR_AMD: u32 = 0x1002;
pub(crate) const VENDOR_INTEL: u32 = 0x8086;

/// The vendor of the host card, by its PCI vendor id: what every vendor rule is gated on, so a
/// rule made for one vendor's driver changes nothing on another's card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Vendor {
    Nvidia,
    Amd,
    Intel,
    /// Another vendor, or no adapter to ask (WARP, a test without a device).
    Other,
}

impl Vendor {
    /// The vendor of PCI vendor id `id`.
    pub(crate) fn of(id: u32) -> Vendor {
        match id {
            VENDOR_NVIDIA => Vendor::Nvidia,
            VENDOR_AMD => Vendor::Amd,
            VENDOR_INTEL => Vendor::Intel,
            _ => Vendor::Other,
        }
    }

    /// The vendor of the host device's adapter, once it is made ([`crate::host::host_if_made`]:
    /// never makes it); [`Vendor::Other`] before or without one.
    pub(crate) fn of_host() -> Vendor {
        // (posed by `LARP_VENDOR_AS`, `crate::vendor_profile`: the rules' vendor)
        crate::host::host_if_made().and_then(|h| h.rule_vendor()).map_or(Vendor::Other, Vendor::of)
    }

    /// [`Vendor::of_host`], making the host device first if it is not made yet (outside tests,
    /// which never make it): for the pipeline workers and their creations, which only run with
    /// a device.
    pub(crate) fn of_host_now() -> Vendor {
        if cfg!(test) {
            return Vendor::of_host();
        }
        crate::host::host().and_then(|h| h.rule_vendor()).map_or(Vendor::Other, Vendor::of)
    }

    /// The name for the log.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Vendor::Nvidia => "NVIDIA",
            Vendor::Amd => "AMD",
            Vendor::Intel => "Intel",
            Vendor::Other => "other",
        }
    }
}

/// An AMD card generation the device id names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AmdGen {
    /// RX 5000 (Navi 10, 12, 14).
    Rdna1,
    /// RX 6000 (Navi 21, 22, 23, 24), and the Radeon 610M to 680M inside processors.
    Rdna2,
    /// RX 7000 (Navi 31, 32, 33), and the Radeon 740M to 780M inside processors.
    Rdna3,
    /// The Radeon 840M to 890M and 8040S to 8060S inside processors.
    Rdna35,
    /// RX 9000 (Navi 48, 44).
    Rdna4,
}

impl AmdGen {
    /// The name for the log.
    pub(crate) fn name(self) -> &'static str {
        match self {
            AmdGen::Rdna1 => "RDNA 1 (RX 5000)",
            AmdGen::Rdna2 => "RDNA 2 (RX 6000)",
            AmdGen::Rdna3 => "RDNA 3 (RX 7000)",
            AmdGen::Rdna35 => "RDNA 3.5 (inside processors)",
            AmdGen::Rdna4 => "RDNA 4 (RX 9000)",
        }
    }
}

/// The generation of the AMD card with PCI device id `device_id`, if the table knows it.
pub(crate) fn generation(device_id: u32) -> Option<AmdGen> {
    match device_id {
        // Navi 33 among the RX 6000's ids: RX 7600M XT, 7600S, 7700S.
        0x73f0 => Some(AmdGen::Rdna3),
        // Inside processors, RDNA 2: Rembrandt 0x1681 (660M, 680M), Mendocino 0x1506 (610M),
        // Raphael 0x164e and Granite Ridge 0x13c0 (desktop Ryzen), Van Gogh 0x163f and 0x1435
        // (Steam Deck).
        0x1681 | 0x1506 | 0x164e | 0x13c0 | 0x163f | 0x1435 => Some(AmdGen::Rdna2),
        // RDNA 3: Phoenix 0x15bf (760M, 780M) and 0x15c8 (740M), Hawk Point 0x1900 and 0x1901.
        0x15bf | 0x15c8 | 0x1900 | 0x1901 => Some(AmdGen::Rdna3),
        // RDNA 3.5: Strix Point 0x150e (880M, 890M), Krackan Point 0x1114 (840M, 860M), Strix
        // Halo 0x1586 (8040S, 8050S, 8060S).
        0x150e | 0x1114 | 0x1586 => Some(AmdGen::Rdna35),
        // Navi 10 (0x731f: RX 5700 XT), Navi 14 (0x7340s: RX 5500), Navi 12 (0x7360).
        0x7310..=0x737f => Some(AmdGen::Rdna1),
        // Navi 21 (0x73bf: RX 6800, 6800 XT, 6900 XT; 0x73a5: RX 6950 XT), Navi 22 (0x73df:
        // RX 6700 XT, 6750 XT), Navi 23 (0x73ff, 0x73ef: RX 6600, 6600 XT, 6650 XT), Navi 24
        // (0x743f: RX 6400, 6500 XT).
        0x73a0..=0x73ff | 0x7420..=0x743f => Some(AmdGen::Rdna2),
        // Navi 31 (0x744c: RX 7900 XTX, XT, GRE), Navi 32 (0x747e: RX 7700 XT, 7800 XT),
        // Navi 33 (0x7480: RX 7600, 7600 XT).
        0x7440..=0x749f => Some(AmdGen::Rdna3),
        // Navi 48 (0x7550: RX 9070, 9070 XT), Navi 44 (0x7590: RX 9060 XT).
        0x7500..=0x75ff => Some(AmdGen::Rdna4),
        _ => None,
    }
}

/// What `LARP_AMD_GEN` asks (FAVELA): `auto` (or unset, or a word not understood) the device id
/// table ([`generation`]); `rdna1` .. `rdna4` (or `1` .. `4`, and `rdna3.5`) that generation whatever the id, for
/// a card the table does not know or names wrongly; `none` no generation (the driver rule alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AskedGen {
    Auto,
    Fixed(Option<AmdGen>),
}

/// Reads a `LARP_AMD_GEN` value.
pub(crate) fn parse_asked(value: Option<&str>) -> AskedGen {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("rdna1" | "1") => AskedGen::Fixed(Some(AmdGen::Rdna1)),
        Some("rdna2" | "2") => AskedGen::Fixed(Some(AmdGen::Rdna2)),
        Some("rdna3" | "3") => AskedGen::Fixed(Some(AmdGen::Rdna3)),
        Some("rdna3.5" | "3.5") => AskedGen::Fixed(Some(AmdGen::Rdna35)),
        Some("rdna4" | "4") => AskedGen::Fixed(Some(AmdGen::Rdna4)),
        Some("none" | "driver") => AskedGen::Fixed(None),
        _ => AskedGen::Auto,
    }
}

/// The generation of an AMD card with `device_id` as `asked` says ([`parse_asked`]); `None` on a
/// card of another vendor whatever is asked.
pub(crate) fn generation_for(vendor: Vendor, device_id: u32, asked: AskedGen) -> Option<AmdGen> {
    if vendor != Vendor::Amd {
        return None;
    }
    match asked {
        AskedGen::Auto => generation(device_id),
        AskedGen::Fixed(g) => g,
    }
}

/// Whether the RX 6000 workarounds go on: by the generation where the table knows the card, else
/// (an unknown id, RDNA 1) by the driver rule, no byte offset views.
pub(crate) fn rdna2_workarounds(generation: Option<AmdGen>, byte_offset_views: bool) -> bool {
    match generation {
        Some(AmdGen::Rdna2) => true,
        Some(AmdGen::Rdna3 | AmdGen::Rdna35 | AmdGen::Rdna4) => false,
        Some(AmdGen::Rdna1) | None => !byte_offset_views,
    }
}

/// Whether the driver is older than those larp-amd tested with: an RDNA 3 or RDNA 4 card whose
/// driver offers no byte offset views (every driver of 2026-11 offers them on these cards; the
/// 26.3.1 of larp-amd #80 does not).
pub(crate) fn driver_too_old(generation: Option<AmdGen>, byte_offset_views: bool) -> bool {
    matches!(generation, Some(AmdGen::Rdna3 | AmdGen::Rdna35 | AmdGen::Rdna4)) && !byte_offset_views
}

/// The user-mode driver version `IDXGIAdapter::CheckInterfaceSupport` gives, as Windows writes
/// it (32.0.32029.2010).
pub(crate) fn driver_version(umd: i64) -> String {
    let v = umd as u64;
    format!("{}.{}.{}.{}", v >> 48, (v >> 32) & 0xffff, (v >> 16) & 0xffff, v & 0xffff)
}

/// Whether an AMD card's PCI device id is an RX 9000 card (RDNA 4: Navi 48 0x7550, Navi 44
/// 0x7590), by the id and not by its driver (larp-amd `a8ec6b5a`, `LARP_AMD_LEAVE_OUT`).
pub(crate) fn rx9000(device_id: u32) -> bool {
    generation(device_id) == Some(AmdGen::Rdna4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_by_pci_id() {
        assert_eq!(Vendor::of(0x10de), Vendor::Nvidia);
        assert_eq!(Vendor::of(0x1002), Vendor::Amd);
        assert_eq!(Vendor::of(0x8086), Vendor::Intel);
        assert_eq!(Vendor::of(0x1414), Vendor::Other); // Microsoft (WARP)
        assert_eq!(Vendor::of(0), Vendor::Other);
    }

    #[test]
    fn generation_by_device_id() {
        // Cards of the reports.
        assert_eq!(generation(0x7550), Some(AmdGen::Rdna4)); // RX 9070 XT (larp-amd #80: PCI 1002:7550)
        assert_eq!(generation(0x7590), Some(AmdGen::Rdna4)); // RX 9060 XT
        assert_eq!(generation(0x744c), Some(AmdGen::Rdna3)); // RX 7900 XTX
        assert_eq!(generation(0x747e), Some(AmdGen::Rdna3)); // RX 7800 XT
        assert_eq!(generation(0x7480), Some(AmdGen::Rdna3)); // RX 7600
        assert_eq!(generation(0x73bf), Some(AmdGen::Rdna2)); // RX 6800 XT, 6900 XT
        assert_eq!(generation(0x73a5), Some(AmdGen::Rdna2)); // RX 6950 XT
        assert_eq!(generation(0x73df), Some(AmdGen::Rdna2)); // RX 6700 XT, 6750 XT
        assert_eq!(generation(0x73ff), Some(AmdGen::Rdna2)); // RX 6600 XT
        assert_eq!(generation(0x73ef), Some(AmdGen::Rdna2)); // RX 6650 XT
        assert_eq!(generation(0x743f), Some(AmdGen::Rdna2)); // RX 6500 XT
        assert_eq!(generation(0x731f), Some(AmdGen::Rdna1)); // RX 5700 XT
        assert_eq!(generation(0x7340), Some(AmdGen::Rdna1)); // RX 5500 XT (Navi 14)
        assert_eq!(generation(0x7360), Some(AmdGen::Rdna1)); // Navi 12
        // Ids the table does not know keep the driver rule: the Vega inside older processors too.
        assert_eq!(generation(0x1638), None); // Ryzen 5000G
        assert_eq!(generation(0x7380), None);
        assert_eq!(generation(0x0000), None);
        // An NVIDIA or Intel device id in the same numeric range is never asked: `generation_for`.
        assert_eq!(generation_for(Vendor::Nvidia, 0x7550, AskedGen::Auto), None);
        assert_eq!(generation_for(Vendor::Intel, 0x7550, AskedGen::Auto), None);
        assert_eq!(generation_for(Vendor::Amd, 0x7550, AskedGen::Auto), Some(AmdGen::Rdna4));
    }

    #[test]
    fn rx7600m_xt_is_rdna3_and_its_neighbours_are_not() {
        assert_eq!(generation(0x73f0), Some(AmdGen::Rdna3));
        assert_eq!(generation(0x73ef), Some(AmdGen::Rdna2)); // RX 6650 XT
        assert_eq!(generation(0x73ff), Some(AmdGen::Rdna2)); // RX 6600 XT
        assert!(!rdna2_workarounds(generation(0x73f0), false));
        // The project's RTX 5090 Laptop, and an NVIDIA card posed with the id.
        assert_eq!(generation_for(Vendor::Nvidia, 0x2c18, AskedGen::Auto), None);
        assert_eq!(generation_for(Vendor::Nvidia, 0x73f0, AskedGen::Auto), None);
    }

    #[test]
    fn the_gpus_inside_processors_have_their_generation() {
        assert_eq!(generation(0x1681), Some(AmdGen::Rdna2)); // Radeon 680M
        assert_eq!(generation(0x164e), Some(AmdGen::Rdna2)); // Ryzen 7000 desktop
        assert_eq!(generation(0x163f), Some(AmdGen::Rdna2)); // Steam Deck
        assert_eq!(generation(0x15bf), Some(AmdGen::Rdna3)); // Radeon 780M
        assert_eq!(generation(0x1900), Some(AmdGen::Rdna3)); // Radeon 780M, Hawk Point
        assert_eq!(generation(0x150e), Some(AmdGen::Rdna35)); // Radeon 890M
        assert_eq!(generation(0x1586), Some(AmdGen::Rdna35)); // Radeon 8060S
        assert!(!rx9000(0x150e));
    }

    #[test]
    fn rx9070xt_with_an_old_driver_is_not_taken_for_rx6000() {
        // larp-amd #80: the OPTIONS22 guess alone (no byte offset views) said RDNA 2.
        let g = generation_for(Vendor::Amd, 0x7550, AskedGen::Auto);
        assert!(!rdna2_workarounds(g, false));
        assert!(driver_too_old(g, false));
    }

    #[test]
    fn rdna2_workarounds_by_card_then_driver() {
        assert!(!rdna2_workarounds(Some(AmdGen::Rdna4), false));
        assert!(!rdna2_workarounds(Some(AmdGen::Rdna4), true));
        assert!(!rdna2_workarounds(Some(AmdGen::Rdna3), false));
        // An RX 6000 card has them on, whatever its driver offers.
        assert!(rdna2_workarounds(Some(AmdGen::Rdna2), false));
        assert!(rdna2_workarounds(Some(AmdGen::Rdna2), true));
        // Unknown ids and RDNA 1: the driver rule, as before.
        assert!(rdna2_workarounds(None, false));
        assert!(!rdna2_workarounds(None, true));
        assert!(rdna2_workarounds(Some(AmdGen::Rdna1), false));
    }

    #[test]
    fn old_driver_warned_on_rx7000_and_rx9000_only() {
        assert!(driver_too_old(Some(AmdGen::Rdna4), false));
        assert!(driver_too_old(Some(AmdGen::Rdna3), false));
        assert!(!driver_too_old(Some(AmdGen::Rdna4), true));
        assert!(!driver_too_old(Some(AmdGen::Rdna2), false));
        assert!(!driver_too_old(None, false));
    }

    #[test]
    fn asked_generation_overrides_the_table_on_amd_only() {
        assert_eq!(parse_asked(None), AskedGen::Auto);
        assert_eq!(parse_asked(Some("auto")), AskedGen::Auto);
        assert_eq!(parse_asked(Some("junk")), AskedGen::Auto);
        assert_eq!(parse_asked(Some(" RDNA3 ")), AskedGen::Fixed(Some(AmdGen::Rdna3)));
        assert_eq!(parse_asked(Some("2")), AskedGen::Fixed(Some(AmdGen::Rdna2)));
        assert_eq!(parse_asked(Some("none")), AskedGen::Fixed(None));
        assert_eq!(parse_asked(Some("rdna3.5")), AskedGen::Fixed(Some(AmdGen::Rdna35)));
        // A chip the table does not know, said to be RDNA 3.
        assert_eq!(generation_for(Vendor::Amd, 0x7380, parse_asked(Some("rdna3"))), Some(AmdGen::Rdna3));
        // `none`: the driver rule even for a card the table knows.
        assert_eq!(generation_for(Vendor::Amd, 0x7550, parse_asked(Some("none"))), None);
        // Another vendor's card has no AMD generation whatever is asked.
        assert_eq!(generation_for(Vendor::Nvidia, 0x2b85, parse_asked(Some("rdna2"))), None);
    }

    #[test]
    fn rx9000_by_device_id() {
        assert!(rx9000(0x7550)); // RX 9070 XT, 9070 (Navi 48)
        assert!(rx9000(0x7590)); // RX 9060 XT (Navi 44)
        assert!(!rx9000(0x744c)); // RX 7900 XTX (Navi 31)
        assert!(!rx9000(0x747e)); // RX 7800 XT (Navi 32)
        assert!(!rx9000(0x73df)); // RX 6700 XT (Navi 22)
        assert!(!rx9000(0x73bf)); // RX 6800 XT (Navi 21)
    }

    #[test]
    fn driver_version_as_windows_writes_it() {
        let v = |a: u64, b: u64, c: u64, d: u64| (a << 48 | b << 32 | c << 16 | d) as i64;
        assert_eq!(driver_version(v(32, 0, 32029, 2010)), "32.0.32029.2010");
        assert_eq!(driver_version(v(32, 0, 23033, 1002)), "32.0.23033.1002");
        assert_eq!(driver_version(v(32, 0, 21045, 29003)), "32.0.21045.29003");
    }
}
