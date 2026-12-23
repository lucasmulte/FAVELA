//! FAVELA (22/12): which of the PC's graphics cards the host device is made on, and who really
//! made it.
//!
//! The host device was always made on the first card of DXGI's high-performance order that can run
//! the layer. That stays the choice. New here:
//!
//! - `LARP_ADAPTER` names the card: its place in the list the log prints (`graphics cards:`), its
//!   PCI ids (`8086:7d67`), or its maker (`intel`, `amd`, `nvidia`). It is tried first; a card
//!   that cannot run the layer, or a value that names no card of this PC, leaves the usual order.
//! - With nothing asked, an integrated GPU that Windows lists ahead of a dedicated card goes
//!   behind it. Never looked at where the first card is NVIDIA's (it makes no integrated GPU for
//!   a PC): those PCs keep DXGI's order as it is.
//! - Everything that looks at the card before the device is made (`crate::slfg`, `crate::extras`,
//!   `crate::vendor_profile`, the check before the title runs) asks here, so all of them speak of
//!   the card the device will be made on.
//! - The maker and chip the layer's rules follow are the ones Windows' kernel names
//!   (`D3DKMTQueryAdapterInfo`), not DXGI's: a DLL that poses an AMD or Intel card as an NVIDIA
//!   one (OptiScaler) changes DXGI's answer only. `LARP_REAL_VENDOR=0` goes back to DXGI's.
//!
//! The ideas are from other ports, the code is ours: a dedicated card ahead of an integrated one,
//! skuza-oss/vodka 0.9.0 (`crates/larp-gpu/src/host.rs`, `prefer_discrete`), GPL-3.0-or-later; a
//! card named by a switch, "less than half the memory" and the kernel's vendor, VIctory Bogdy
//! 2.7.0 (`crates/bogdy-gpu/src/adapter.rs`, `vendor.rs`), GPL-3.0-only.

use std::sync::Mutex;

use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS,
    DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIFactory6,
};

use crate::amdgen::{VENDOR_AMD, VENDOR_INTEL, VENDOR_NVIDIA};

/// The switch that names the card.
pub(crate) const SWITCH: &str = "LARP_ADAPTER";

/// A card as DXGI lists it.
#[derive(Clone)]
pub(crate) struct Listed {
    pub(crate) adapter: IDXGIAdapter1,
    /// `None`: DXGI would not describe it (it is tried all the same).
    pub(crate) desc: Option<DXGI_ADAPTER_DESC1>,
}

/// What the choice looks at of a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Traits {
    vendor: u32,
    device: u32,
    /// Its own memory, in bytes.
    own: u64,
}

/// What `LARP_ADAPTER` asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// Nothing (unset, empty or `auto`): the usual order.
    Auto,
    /// The card at this place of the printed list.
    Place(usize),
    /// The first card with these PCI ids.
    Ids(u32, u32),
    /// The first card of this maker.
    Maker(u32),
}

/// Reads a `LARP_ADAPTER` value; `Err`: not understood.
fn parse(value: Option<&str>) -> Result<Asked, ()> {
    let value = value.unwrap_or("").trim().to_ascii_lowercase();
    let hex = |s: &str| {
        let s = s.trim();
        u32::from_str_radix(s.strip_prefix("0x").unwrap_or(s), 16).ok().filter(|&id| id != 0 && id <= 0xffff).ok_or(())
    };
    match value.as_str() {
        "" | "auto" => Ok(Asked::Auto),
        "amd" => Ok(Asked::Maker(VENDOR_AMD)),
        "intel" => Ok(Asked::Maker(VENDOR_INTEL)),
        "nvidia" => Ok(Asked::Maker(VENDOR_NVIDIA)),
        other => match other.split_once(':') {
            Some((vendor, device)) => Ok(Asked::Ids(hex(vendor)?, hex(device)?)),
            None => other.parse().map(Asked::Place).map_err(|_| ()),
        },
    }
}

/// The place in `cards` of the card `asked` names, if it names one of them.
fn named(cards: &[Traits], asked: Asked) -> Option<usize> {
    match asked {
        Asked::Auto => None,
        Asked::Place(at) => (at < cards.len()).then_some(at),
        Asked::Ids(vendor, device) => cards.iter().position(|c| (c.vendor, c.device) == (vendor, device)),
        Asked::Maker(vendor) => cards.iter().position(|c| c.vendor == vendor),
    }
}

/// An integrated GPU declares a slice of the PC's memory as its own, at most this much unless
/// the player gave it more in the firmware.
const INTEGRATED_OWN: u64 = 2 << 30;

/// The order to try `cards` (DXGI's high-performance order) in, as places in it: the one `asked`
/// names first; with none named, a first card that looks integrated behind the first that does not
/// (a first card DXGI would not describe, maker 0, keeps its place: nothing is known of it).
fn order(cards: &[Traits], asked: Asked) -> Vec<usize> {
    let mut out: Vec<usize> = (0..cards.len()).collect();
    let first = named(cards, asked).or_else(|| {
        let head = cards.first().filter(|c| !matches!(c.vendor, 0 | VENDOR_NVIDIA) && c.own <= INTEGRATED_OWN)?;
        cards.iter().position(|c| c.own / 2 > head.own)
    });
    if let Some(at) = first {
        out.remove(at);
        out.insert(0, at);
    }
    out
}

fn traits(card: &Listed) -> Traits {
    card.desc.as_ref().map_or(Traits { vendor: 0, device: 0, own: 0 }, |d| {
        let (vendor, device) = real_ids(d);
        Traits { vendor, device, own: d.DedicatedVideoMemory as u64 }
    })
}

/// The name DXGI gives a card.
pub(crate) fn name_of(desc: &DXGI_ADAPTER_DESC1) -> String {
    let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
    String::from_utf16_lossy(&desc.Description[..end]).trim().to_owned()
}

/// The PC's hardware cards in DXGI's high-performance order; empty without `IDXGIFactory6`.
fn listed() -> Vec<Listed> {
    let mut out = Vec::new();
    // SAFETY: plain DXGI enumeration that fills our structures.
    unsafe {
        let Ok(factory) = CreateDXGIFactory2::<IDXGIFactory6>(DXGI_CREATE_FACTORY_FLAGS(0)) else { return out };
        let mut at = 0;
        // The order ends at the first error.
        while let Ok(adapter) = factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(at, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE) {
            at += 1;
            let desc = adapter.GetDesc1().ok();
            if desc.is_some_and(|d| d.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0) {
                continue;
            }
            out.push(Listed { adapter, desc });
        }
    }
    out
}

/// The PC's hardware cards in the order the host device is tried on them.
pub(crate) fn cards() -> Vec<Listed> {
    let listed = listed();
    let traits: Vec<Traits> = listed.iter().map(traits).collect();
    let value = std::env::var(SWITCH).ok();
    let asked = parse(value.as_deref());
    let order = order(&traits, asked.unwrap_or(Asked::Auto));
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        let list: Vec<String> = listed
            .iter()
            .zip(&traits)
            .enumerate()
            .map(|(at, (card, t))| {
                let name = card.desc.as_ref().map_or_else(|| "not described".to_owned(), name_of);
                format!("{at}: {name} [{:04x}:{:04x}] {} MB", t.vendor, t.device, t.own >> 20)
            })
            .collect();
        tracing::info!(
            target: "larp_gpu::host",
            tried_first = order.first().copied(),
            "graphics cards: {} ({SWITCH}=<place>, <vendor>:<device>, intel, amd or nvidia picks one)",
            list.join("; ")
        );
        let named = asked.is_ok_and(|a| a == Asked::Auto || named(&traits, a).is_some());
        if !named {
            tracing::warn!(
                target: "larp_gpu::host",
                "graphics cards: {SWITCH}={} names no card of this PC: the usual choice",
                value.as_deref().unwrap_or("")
            );
        }
    });
    order.into_iter().map(|at| listed[at].clone()).collect()
}

/// The description of the card the host device is tried on first (the first DXGI describes);
/// `None` where DXGI gives no such order.
pub(crate) fn first() -> Option<DXGI_ADAPTER_DESC1> {
    cards().iter().find_map(|c| c.desc)
}

/// The PCI vendor and device of a card, from the kernel's answer `kernel` where it names a maker
/// of graphics cards, else DXGI's `dxgi`.
fn resolve(dxgi: (u32, u32), kernel: Option<(u32, u32)>) -> (u32, u32) {
    kernel.filter(|(vendor, _)| matches!(*vendor, VENDOR_AMD | VENDOR_INTEL | VENDOR_NVIDIA)).unwrap_or(dxgi)
}

/// The PCI vendor and device the layer's rules follow for the card `desc` describes: the kernel's
/// ([`resolve`]), unless `LARP_REAL_VENDOR` is off. Asked once for each card.
pub(crate) fn real_ids(desc: &DXGI_ADAPTER_DESC1) -> (u32, u32) {
    type Known = Vec<([i64; 3], (u32, u32))>;
    static KNOWN: Mutex<Known> = Mutex::new(Vec::new());
    let dxgi = (desc.VendorId, desc.DeviceId);
    let luid = desc.AdapterLuid;
    let key = [i64::from(luid.HighPart) << 32 | i64::from(luid.LowPart), i64::from(dxgi.0), i64::from(dxgi.1)];
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, ids)) = known.iter().find(|(k, _)| *k == key) {
        return ids;
    }
    let off = crate::vendor_profile::asked(std::env::var("LARP_REAL_VENDOR").ok().as_deref()) == Some(false);
    let ids = if off || crate::host::on_wine() { dxgi } else { resolve(dxgi, kernel_ids(luid)) };
    if ids != dxgi {
        tracing::warn!(
            target: "larp_gpu::host",
            "graphics cards: DXGI says [{:04x}:{:04x}] for \"{}\", Windows' kernel says [{:04x}:{:04x}]: something poses this \
             card as another; the layer's rules follow the kernel's (LARP_REAL_VENDOR=0: DXGI's)",
            dxgi.0,
            dxgi.1,
            name_of(desc),
            ids.0,
            ids.1
        );
    }
    known.push((key, ids));
    ids
}

/// The PCI ids Windows' kernel has for the adapter at `luid` (`KMTQAITYPE_PHYSICALADAPTERDEVICEIDS`
/// of the public `d3dkmthk.h`); `None` where it does not say.
fn kernel_ids(luid: LUID) -> Option<(u32, u32)> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::core::{s, w};

    #[repr(C)]
    struct OpenFromLuid {
        luid: LUID,
        adapter: u32,
    }
    #[repr(C)]
    struct Query {
        adapter: u32,
        kind: i32,
        data: *mut core::ffi::c_void,
        size: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct DeviceIds {
        physical_adapter: u32,
        vendor: u32,
        device: u32,
        sub_vendor: u32,
        sub_system: u32,
        revision: u32,
        bus: u32,
    }
    const PHYSICAL_ADAPTER_DEVICE_IDS: i32 = 31;
    type Call<T> = unsafe extern "system" fn(*mut T) -> i32;

    if luid.LowPart == 0 && luid.HighPart == 0 {
        return None;
    }
    // SAFETY: the three exports of gdi32 take one pointer to the structure named here (the last,
    // `D3DKMT_CLOSEADAPTER`, is the handle alone) and return an NTSTATUS; the handle opened is
    // closed once.
    unsafe {
        let gdi = LoadLibraryW(w!("gdi32.dll")).ok()?;
        let open: Call<OpenFromLuid> = std::mem::transmute(GetProcAddress(gdi, s!("D3DKMTOpenAdapterFromLuid"))?);
        let query: Call<Query> = std::mem::transmute(GetProcAddress(gdi, s!("D3DKMTQueryAdapterInfo"))?);
        let close: Call<u32> = std::mem::transmute(GetProcAddress(gdi, s!("D3DKMTCloseAdapter"))?);
        let mut opened = OpenFromLuid { luid, adapter: 0 };
        if open(&mut opened) < 0 {
            return None;
        }
        let mut ids = DeviceIds::default();
        let mut asked = Query {
            adapter: opened.adapter,
            kind: PHYSICAL_ADAPTER_DEVICE_IDS,
            data: (&raw mut ids).cast(),
            size: size_of::<DeviceIds>() as u32,
        };
        let answered = query(&mut asked) >= 0;
        close(&mut opened.adapter);
        (answered && ids.vendor != 0).then_some((ids.vendor, ids.device))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;
    const RTX_5090_LAPTOP: Traits = Traits { vendor: VENDOR_NVIDIA, device: 0x2c18, own: 24 * GB };
    const INTEL_HERE: Traits = Traits { vendor: VENDOR_INTEL, device: 0x7d67, own: 128 << 20 };
    const RX_7800: Traits = Traits { vendor: VENDOR_AMD, device: 0x747e, own: 16 * GB };
    const RADEON_610M: Traits = Traits { vendor: VENDOR_AMD, device: 0x164e, own: 512 << 20 };
    const ARC_B580: Traits = Traits { vendor: VENDOR_INTEL, device: 0xe20b, own: 12 * GB };
    const RX_9060: Traits = Traits { vendor: VENDOR_AMD, device: 0x7590, own: 8 * GB };
    const RTX_3090: Traits = Traits { vendor: VENDOR_NVIDIA, device: 0x2204, own: 24 * GB };

    #[test]
    fn values() {
        assert_eq!(parse(None), Ok(Asked::Auto));
        assert_eq!(parse(Some(" Auto ")), Ok(Asked::Auto));
        assert_eq!(parse(Some("1")), Ok(Asked::Place(1)));
        assert_eq!(parse(Some("8086:7D67")), Ok(Asked::Ids(0x8086, 0x7d67)));
        assert_eq!(parse(Some("0x1002:0x744c")), Ok(Asked::Ids(0x1002, 0x744c)));
        assert_eq!(parse(Some("Intel")), Ok(Asked::Maker(VENDOR_INTEL)));
        for bad in ["banana", "8086:", ":7d67", "-1", "12345:1"] {
            assert_eq!(parse(Some(bad)), Err(()), "{bad}");
        }
    }

    #[test]
    fn nothing_asked_keeps_dxgi_s_order() {
        // This PC, and every PC whose first card is NVIDIA's, whatever stands behind it.
        assert_eq!(order(&[RTX_5090_LAPTOP, INTEL_HERE], Asked::Auto), [0, 1]);
        let small = Traits { own: GB, ..RTX_5090_LAPTOP };
        assert_eq!(order(&[small, RX_7800], Asked::Auto), [0, 1]);
        // Two dedicated cards, the first with less memory: DXGI's order.
        assert_eq!(order(&[RX_9060, RTX_3090], Asked::Auto), [0, 1]);
        // Alone, or none.
        assert_eq!(order(&[INTEL_HERE], Asked::Auto), [0]);
        assert_eq!(order(&[], Asked::Auto), [0usize; 0]);
        // A first card DXGI would not describe.
        assert_eq!(order(&[Traits { vendor: 0, device: 0, own: 0 }, INTEL_HERE], Asked::Auto), [0, 1]);
        // Two integrated GPUs of a size.
        assert_eq!(order(&[INTEL_HERE, INTEL_HERE], Asked::Auto), [0, 1]);
    }

    #[test]
    fn an_integrated_gpu_listed_first_goes_behind_the_dedicated_card() {
        assert_eq!(order(&[RADEON_610M, RX_7800], Asked::Auto), [1, 0]);
        assert_eq!(order(&[INTEL_HERE, RTX_5090_LAPTOP], Asked::Auto), [1, 0]);
        assert_eq!(order(&[INTEL_HERE, ARC_B580, RX_7800], Asked::Auto), [1, 0, 2]);
    }

    #[test]
    fn the_card_asked_is_tried_first_and_the_others_after_it() {
        let here = [RTX_5090_LAPTOP, INTEL_HERE];
        assert_eq!(order(&here, Asked::Place(1)), [1, 0]);
        assert_eq!(order(&here, Asked::Ids(0x8086, 0x7d67)), [1, 0]);
        assert_eq!(order(&here, Asked::Maker(VENDOR_INTEL)), [1, 0]);
        // The integrated GPU asked for stays first, ahead of a dedicated card.
        assert_eq!(order(&[RADEON_610M, RX_7800], Asked::Place(0)), [0, 1]);
        // None of this PC's: the usual order.
        assert_eq!(order(&here, Asked::Place(7)), [0, 1]);
        assert_eq!(order(&here, Asked::Maker(VENDOR_AMD)), [0, 1]);
        assert_eq!(named(&here, Asked::Maker(VENDOR_AMD)), None);
    }

    #[test]
    fn the_kernel_s_ids_win_where_it_names_a_maker() {
        // An AMD card posed as an RTX 4090.
        assert_eq!(resolve((VENDOR_NVIDIA, 0x2684), Some((VENDOR_AMD, 0x744c))), (VENDOR_AMD, 0x744c));
        // Nothing posed, no answer, or an answer that is no maker's: DXGI's.
        let here = (VENDOR_NVIDIA, 0x2c18);
        assert_eq!(resolve(here, Some(here)), here);
        assert_eq!(resolve(here, None), here);
        assert_eq!(resolve(here, Some((0x1414, 0x8c))), here);
    }

    /// `cargo test -p larp-gpu cardpick -- --ignored --nocapture`: this PC's cards.
    #[test]
    #[ignore = "asks this PC's cards (DXGI and the kernel; no device is made)"]
    fn this_pc_s_cards() {
        for card in listed() {
            let d = card.desc.expect("a description");
            let kernel = kernel_ids(d.AdapterLuid);
            println!("{} dxgi {:04x}:{:04x} kernel {kernel:x?}", name_of(&d), d.VendorId, d.DeviceId);
            assert_eq!(kernel, Some((d.VendorId, d.DeviceId)));
        }
    }
}
