//! FAVELA (22/12): an Intel card's generation by its PCI device id, as `crate::amdgen` does for
//! AMD's: an Arc A, an Arc B and the GPU inside a Core processor are three different chips on
//! three different paths of Intel's driver, and every Intel rule took them for one.
//!
//! The ids are Intel's public ones (its Linux drivers' lists, `include/drm/intel/pciids.h`, MIT);
//! the high byte names the family in all of them. The idea of telling them apart by it is also in
//! VIctory Bogdy 2.7.0 (`crates/bogdy-gpu/src/intel.rs`), GPL-3.0-only; the code is ours.

use crate::amdgen::Vendor;

/// An Intel GPU family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IntelGen {
    /// UHD and Iris Xe of the Core processors of 2020 to 2023, and the Iris Xe Max card.
    XeLp,
    /// Arc A (Alchemist): A310 to A770, their mobile and Pro cards.
    XeHpg,
    /// The GPU inside the Core Ultra 100 and 200 (Meteor Lake, Arrow Lake), some sold as "Arc".
    XeLpg,
    /// Arc B (Battlemage): B570, B580 and the Pro cards.
    Xe2Hpg,
    /// The GPU inside the Core Ultra 200V (Lunar Lake): Arc 130V and 140V.
    Xe2Lpg,
    /// The GPU inside the Core Ultra 300 (Panther Lake, Wildcat Lake).
    Xe3,
}

impl IntelGen {
    /// The name for the log.
    pub(crate) fn name(self) -> &'static str {
        match self {
            IntelGen::XeLp => "Xe-LP (UHD, Iris Xe)",
            IntelGen::XeHpg => "Xe-HPG (Arc A)",
            IntelGen::XeLpg => "Xe-LPG (inside Core Ultra 100/200)",
            IntelGen::Xe2Hpg => "Xe2-HPG (Arc B)",
            IntelGen::Xe2Lpg => "Xe2-LPG (inside Core Ultra 200V)",
            IntelGen::Xe3 => "Xe3 (inside Core Ultra 300)",
        }
    }
}

/// The family of the Intel GPU with PCI device id `device_id`, if the table knows it.
pub(crate) fn generation(device_id: u32) -> Option<IntelGen> {
    match device_id >> 8 {
        // Tiger Lake 0x9a49, Rocket Lake 0x4c8a, Alder Lake 0x4680 and 0x46a6, Raptor Lake
        // 0xa780 and 0xa7a0, DG1 0x4905.
        0x9a | 0x4c | 0x46 | 0xa7 | 0x49 => Some(IntelGen::XeLp),
        // A770 0x56a0, A750 0x56a1, A580 0x56a2, A380 0x56a5, A310 0x56a6, A770M 0x5690.
        0x56 => Some(IntelGen::XeHpg),
        // Meteor Lake 0x7d55 and 0x7d45, Arrow Lake 0x7d67, 0x7d51 and 0x7d41.
        0x7d => Some(IntelGen::XeLpg),
        // B580 0xe20b, B570 0xe20c, Pro B50 and B60 0xe212 and 0xe211.
        0xe2 => Some(IntelGen::Xe2Hpg),
        // Lunar Lake 0x64a0 and 0x6420.
        0x64 => Some(IntelGen::Xe2Lpg),
        // Panther Lake 0xb080 to 0xb0b0, Wildcat Lake 0xfd80.
        0xb0 | 0xfd => Some(IntelGen::Xe3),
        _ => None,
    }
}

/// The family of the card `(vendor, device_id)` as `asked` (`LARP_INTEL_GEN`) says: `auto`, unset
/// or a word not understood, the table's ([`generation`]); a family's word, that one; `none`, no
/// family. `None` on another maker's card whatever is asked.
pub(crate) fn generation_for(vendor: Vendor, device_id: u32, asked: Option<&str>) -> Option<IntelGen> {
    if vendor != Vendor::Intel {
        return None;
    }
    match asked.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("xelp") => Some(IntelGen::XeLp),
        Some("xehpg" | "arca") => Some(IntelGen::XeHpg),
        Some("xelpg") => Some(IntelGen::XeLpg),
        Some("xe2hpg" | "arcb") => Some(IntelGen::Xe2Hpg),
        Some("xe2lpg") => Some(IntelGen::Xe2Lpg),
        Some("xe3") => Some(IntelGen::Xe3),
        Some("none") => None,
        _ => generation(device_id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_id_of_each_family() {
        for (id, family) in [
            (0x9a49, IntelGen::XeLp),  // Tiger Lake
            (0x4680, IntelGen::XeLp),  // UHD 770
            (0xa7a0, IntelGen::XeLp),  // Raptor Lake
            (0x56a0, IntelGen::XeHpg), // Arc A770
            (0x5690, IntelGen::XeHpg), // Arc A770M
            (0x7d55, IntelGen::XeLpg), // Meteor Lake
            (0x7d67, IntelGen::XeLpg), // Arrow Lake, the project's PC
            (0xe20b, IntelGen::Xe2Hpg), // Arc B580
            (0x64a0, IntelGen::Xe2Lpg), // Lunar Lake
            (0xb080, IntelGen::Xe3),   // Panther Lake
        ] {
            assert_eq!(generation(id), Some(family), "{id:#06x}");
        }
        // UHD 630 (2017) and an id of nobody's.
        assert_eq!(generation(0x3e92), None);
        assert_eq!(generation(0), None);
    }

    #[test]
    fn other_makers_have_no_intel_family() {
        // The project's RTX 5090 Laptop, and an AMD id in the same range as an Intel one.
        assert_eq!(generation_for(Vendor::Nvidia, 0x2c18, None), None);
        assert_eq!(generation_for(Vendor::Nvidia, 0x56a0, Some("arca")), None);
        assert_eq!(generation_for(Vendor::Amd, 0x64a0, None), None);
    }

    #[test]
    fn asked_family() {
        assert_eq!(generation_for(Vendor::Intel, 0x7d67, None), Some(IntelGen::XeLpg));
        assert_eq!(generation_for(Vendor::Intel, 0x7d67, Some(" ArcB ")), Some(IntelGen::Xe2Hpg));
        assert_eq!(generation_for(Vendor::Intel, 0x7d67, Some("none")), None);
        assert_eq!(generation_for(Vendor::Intel, 0x7d67, Some("junk")), Some(IntelGen::XeLpg));
    }
}
