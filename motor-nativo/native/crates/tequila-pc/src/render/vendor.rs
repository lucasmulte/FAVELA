//! What AMD's and Intel's cards get otherwise than NVIDIA's in this renderer beside what [`super::rays`] and [`super::guard`] do for them. Brought over
//! from FAVELA's engine (`crates/larp-gpu/src/vendor_profile.rs` and `rt/cards.rs`), GPL-3.0-or-later; whose findings each one is stands with it.
//!
//! None of this ran on a card of AMD's or Intel's here: UNTESTED there. On NVIDIA's all of it is off unless its switch says `1`.
//!
//! * `LARP_RT_GATHER_BARRIER`, `LARP_RT_PRIMARY_ISOLATE`: all that was written is there before the two gathers whose groups the card counts by itself, and
//!   what they wrote before anything behind them. An RX 7900 GRE was lost in the primary one without it, and an Arc hung within a second of the first
//!   (the Kelvaroq contributors, fablinoo/kelvaroq 0.3.1-test.46, `rt_gathers`, GPL-3.0-or-later).
//! * `LARP_ARC_EXPOSURE_WAIT` (Intel): the same before the program that measures the exposure, behind the sums (the same, `host/arc/exposure.rs`). Before
//!   the sums themselves every card waits ([`super::recorder`], `sums_exposure`).
//! * `LARP_RT_EMPTY_TRIANGLE` (AMD): the structure without instances holds one tiny triangle far outside the world. One of no instances is address zero to
//!   AMD's driver, and a program that reads its data lost the card there (skuza-oss/vodka #3699, 585c9b7c, GPL-3.0-or-later).
//! * `LARP_COPY_QUEUE_BARRIER` (`0`: AMD; counts only with `LARP_PC_EH_REPAIRS=0`, for [`super::eh_repairs`] leaves them out on every maker's cards):
//!   no global barrier in the lists that copy the files' textures, on a queue that only copies. One there hung the
//!   copy engine of AMD's cards and removed the device in the classic renderers (Mandy 00899e89, underlight3d, GPL-3.0-or-later). What builds on another
//!   texture is in a list handed in after that one's then.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

const AMD: u32 = 0x1002;
const INTEL: u32 = 0x8086;

/// `IrradianceCache_GatherVBuffer_WithFar` and `Primary_GatherVBuffer_WithFar`.
const IRRADIANCE_GATHER: u64 = 0xb58e_b3ca_6ee4_6427;
const PRIMARY_GATHER: u64 = 0x3592_426e_3e91_42d8;
/// What measures the exposure from the sums.
const EXPOSURE_METER: u64 = 0xe622_b718_b6d9_b057;

const GATHERS: u8 = 1;
const ISOLATES: u8 = 2;
const METER: u8 = 4;
const TRIANGLE: u8 = 8;
/// No barriers in lists for a copy queue.
const NO_COPY_BARRIERS: u8 = 16;

/// What holds on the renderer's card. (Nothing until there is one: whatever is asked before runs as on NVIDIA's.)
static RULES: AtomicU8 = AtomicU8::new(0);

/// AMD's cards of the first generation with none of this: they trace no rays (RX 5000).
fn first_navi(device: u32) -> bool {
    matches!(device, 0x7310..=0x731f | 0x7340..=0x734f | 0x7360..=0x736f)
}

/// The rules on a card, `asked`: what each switch says.
fn rules(vendor: u32, device: u32, asked: impl Fn(&str) -> Option<bool>) -> u8 {
    let gathers = vendor == INTEL || vendor == AMD && !first_navi(device);
    // (Of RDNA 4 only the RX 9070's chip is known to want the primary one by itself.)
    let isolates = gathers && !(vendor == AMD && matches!(device, 0x7590..=0x759f));
    let gathers = asked("LARP_RT_GATHER_BARRIER").unwrap_or(gathers);
    [
        (GATHERS, gathers),
        (ISOLATES, asked("LARP_RT_PRIMARY_ISOLATE").unwrap_or(gathers && isolates)),
        (METER, asked("LARP_ARC_EXPOSURE_WAIT").unwrap_or(vendor == INTEL)),
        (TRIANGLE, asked("LARP_RT_EMPTY_TRIANGLE").unwrap_or(vendor == AMD)),
        (NO_COPY_BARRIERS, asked("LARP_COPY_QUEUE_BARRIER").map_or(vendor == AMD, |on| !on)),
    ]
    .into_iter()
    .fold(0, |all, (rule, on)| if on { all | rule } else { all })
}

fn asked(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Some(false),
        "1" | "on" | "true" | "yes" => Some(true),
        _ => None,
    }
}

/// The renderer's card is this one, before anything is made on it.
pub(super) fn for_card(vendor: u32, device: u32) {
    let all = rules(vendor, device, |name| asked(std::env::var(name).ok().as_deref()));
    RULES.store(all, Relaxed);
    if all != 0 {
        let on = |rule| all & rule != 0;
        tracing::info!(
            gathers = on(GATHERS), isolates = on(ISOLATES), meter = on(METER), triangle = on(TRIANGLE), no_copy_barriers = on(NO_COPY_BARRIERS),
            "PC renderer: what this maker's cards get otherwise (UNTESTED on AMD's and Intel's: LARP_RT_GATHER_BARRIER, LARP_RT_PRIMARY_ISOLATE, LARP_ARC_EXPOSURE_WAIT, LARP_RT_EMPTY_TRIANGLE, LARP_COPY_QUEUE_BARRIER)"
        );
    }
}

/// Whether everything is waited for before a dispatch of `program`, and behind it.
#[inline]
pub(super) fn waits(program: Option<u64>) -> [bool; 2] {
    match RULES.load(Relaxed) {
        0 => [false; 2],
        rules => waits_by(rules, program),
    }
}

fn waits_by(rules: u8, program: Option<u64>) -> [bool; 2] {
    let on = |rule| rules & rule != 0;
    match program {
        Some(PRIMARY_GATHER) => [on(GATHERS) || on(ISOLATES), on(ISOLATES)],
        Some(IRRADIANCE_GATHER) => [on(GATHERS); 2],
        Some(EXPOSURE_METER) => [on(METER), false],
        _ => [false; 2],
    }
}

#[cfg(test)]
thread_local! {
    /// The structure without instances has the triangle on this thread (tests).
    pub(super) static TEST_TRIANGLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The structure without instances is to have the triangle.
pub(super) fn triangle() -> bool {
    #[cfg(test)]
    if TEST_TRIANGLE.get() {
        return true;
    }
    RULES.load(Relaxed) & TRIANGLE != 0
}

/// Whether lists that copy the files' textures have barriers in them.
pub(super) fn copy_barriers() -> bool {
    RULES.load(Relaxed) & NO_COPY_BARRIERS == 0
}

const FAR: f32 = -1.0e6;
/// Where the instance stands behind the three corners.
pub(super) const INSTANCE: u64 = 64;

/// Three corners of twelve bytes each, and at [`INSTANCE`] the one instance of the structure at `bottom`.
pub(super) fn far_triangle(bottom: u64) -> [u8; 128] {
    let mut out = [0u8; 128];
    let corners = [[FAR, FAR, FAR], [FAR + 1.0, FAR, FAR], [FAR, FAR + 1.0, FAR]];
    for (at, v) in out.chunks_exact_mut(4).zip(corners.iter().flatten()) {
        at.copy_from_slice(&v.to_le_bytes());
    }
    let instance = &mut out[INSTANCE as usize..];
    for i in [0, 5, 10] {
        instance[i * 4..][..4].copy_from_slice(&1.0f32.to_le_bytes());
    }
    // (Every ray's mask meets it.)
    instance[48..52].copy_from_slice(&(0xFFu32 << 24).to_le_bytes());
    instance[56..64].copy_from_slice(&bottom.to_le_bytes());
    out
}

/// Its description, the corners at `at`.
pub(super) fn geometry(at: u64) -> D3D12_RAYTRACING_GEOMETRY_DESC {
    D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                VertexFormat: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32G32B32_FLOAT,
                VertexCount: 3,
                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: at, StrideInBytes: 12 },
                ..Default::default()
            },
        },
    }
}

/// What was built on the list before is there for what is built next.
///
/// # Safety
/// An open list.
pub(super) unsafe fn built(list: &ID3D12GraphicsCommandList7) {
    let all = [D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE,
        SyncAfter: D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE,
        AccessBefore: D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE,
        AccessAfter: D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ,
    }];
    let group = D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_GLOBAL,
        NumBarriers: 1,
        Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: all.as_ptr() },
    };
    // SAFETY: the caller's list, and a barrier that lives for the call.
    unsafe { list.Barrier(&[group]) };
}

/// `LARP_VENDOR_AS`, a test's switch of FAVELA's: another maker's rules on this card (`amd`, `intel`, `nvidia`, or `<vendor>:<device>` in hex). For the
/// rules here alone.
pub(super) fn posed(vendor: u32, device: u32) -> (u32, u32) {
    static AS: OnceLock<Option<(u32, u32)>> = OnceLock::new();
    AS.get_or_init(|| pose(&std::env::var("LARP_VENDOR_AS").ok()?)).unwrap_or((vendor, device))
}

fn pose(value: &str) -> Option<(u32, u32)> {
    let hex = |s: &str| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok();
    match value.trim().to_ascii_lowercase().as_str() {
        "amd" | "amd:rdna3" => Some((AMD, 0x744c)),
        "amd:rdna2" => Some((AMD, 0x73bf)),
        "amd:rdna4" => Some((AMD, 0x7550)),
        "intel" => Some((INTEL, 0xe20b)),
        "nvidia" => Some((super::driver_profile::NVIDIA, 0x2c02)),
        other => other.split_once(':').and_then(|(vendor, device)| Some((hex(vendor)?, hex(device)?))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidias_cards_get_nothing_and_the_others_what_is_known_of_them() {
        let nobody = |_: &str| None;
        assert_eq!(rules(0x10de, 0x2c58, nobody), 0);
        assert_eq!(rules(INTEL, 0xe20b, nobody), GATHERS | ISOLATES | METER);
        for known in [0x73bf, 0x744c, 0x7550, 0x150e] {
            assert_eq!(rules(AMD, known, nobody), GATHERS | ISOLATES | TRIANGLE | NO_COPY_BARRIERS, "{known:#x}");
        }
        assert_eq!(rules(AMD, 0x7590, nobody), GATHERS | TRIANGLE | NO_COPY_BARRIERS);
        assert_eq!(rules(AMD, 0x731f, nobody), TRIANGLE | NO_COPY_BARRIERS);
        // A switch goes before the maker, both ways.
        assert_eq!(rules(0x10de, 0x2c58, |_| Some(true)), GATHERS | ISOLATES | METER | TRIANGLE);
        assert_eq!(rules(AMD, 0x744c, |_| Some(false)), NO_COPY_BARRIERS);
        assert_eq!(rules(AMD, 0x744c, |name| (name == "LARP_COPY_QUEUE_BARRIER").then_some(true)), GATHERS | ISOLATES | TRIANGLE);
        assert_eq!(rules(INTEL, 0xe20b, |name| (name == "LARP_RT_GATHER_BARRIER").then_some(false)), METER);
        assert_eq!([Some("1"), Some(" off "), Some("maybe"), None].map(asked), [Some(true), Some(false), None, None]);
    }

    #[test]
    fn only_three_programs_are_waited_for() {
        let all = GATHERS | ISOLATES | METER;
        assert_eq!(waits_by(all, Some(PRIMARY_GATHER)), [true, true]);
        assert_eq!(waits_by(GATHERS, Some(PRIMARY_GATHER)), [true, false]);
        assert_eq!(waits_by(GATHERS, Some(IRRADIANCE_GATHER)), [true, true]);
        assert_eq!(waits_by(METER, Some(EXPOSURE_METER)), [true, false]);
        assert_eq!([waits_by(all, None), waits_by(all, Some(1)), waits_by(TRIANGLE, Some(PRIMARY_GATHER))], [[false; 2]; 3]);
    }

    #[test]
    fn the_triangle_is_far_and_its_instance_whole() {
        let bytes = far_triangle(0x1234_5678_9abc_de00);
        let float = |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!([0, 4, 8, 12, 28].map(float), [FAR, FAR, FAR, FAR + 1.0, FAR + 1.0]);
        // (A triangle of one point would be none: at that distance the numbers still tell them apart.)
        assert!(FAR + 1.0 != FAR);
        let at = INSTANCE as usize;
        assert_eq!([0, 20, 40].map(|i| float(at + i)), [1.0; 3]);
        assert_eq!(bytes[at + 51], 0xff);
        assert_eq!(u64::from_le_bytes(bytes[at + 56..at + 64].try_into().unwrap()), 0x1234_5678_9abc_de00);
        assert_eq!(INSTANCE % 16, 0);
    }

    #[test]
    fn a_pose_is_a_maker_or_a_card() {
        assert_eq!(["amd", " Intel ", "0x1002:0x7550", "nobody", ""].map(pose), [Some((AMD, 0x744c)), Some((INTEL, 0xe20b)), Some((AMD, 0x7550)), None, None]);
    }
}
