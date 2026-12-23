//! FAVELA (22/12): what the host card offers, in one line of the log, and whether its memory is
//! the PC's.
//!
//! The line is what a tester on a card we do not have sends back: each thing the layer or the
//! title leans on, as the driver answers it. Only a record: nothing is chosen from it here. The
//! idea of asking them all once at the start is from VIctory Bogdy 2.7.0
//! (`crates/bogdy-gpu/src/caps.rs`), GPL-3.0-only; the code is ours.

use windows::Win32::Graphics::Direct3D12::*;

/// A driver's answers. `None`: it did not answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Caps {
    /// `0x66` is 6.6.
    shader_model: Option<i32>,
    mesh_shaders: Option<bool>,
    /// 11 is tier 1.1.
    raytracing: Option<i32>,
    barycentrics: Option<bool>,
    waves: Option<(u32, u32)>,
    int64: Option<bool>,
    native_16bit: Option<bool>,
    enhanced_barriers: Option<bool>,
    tiled: Option<i32>,
    heap_tier: Option<i32>,
    /// The card's memory is the PC's, and whether the processor's caches see it.
    shared_memory: Option<(bool, bool)>,
    /// The processor writes the card's memory whole (resizable BAR, or shared memory).
    upload_heaps: Option<bool>,
    byte_offset_views: Option<bool>,
}

fn ask<T: Default>(device: &ID3D12Device, feature: D3D12_FEATURE) -> Option<T> {
    ask_with(device, feature, T::default())
}

fn ask_with<T>(device: &ID3D12Device, feature: D3D12_FEATURE, mut answer: T) -> Option<T> {
    // SAFETY: every caller here pairs the feature with its own structure.
    unsafe { device.CheckFeatureSupport(feature, (&raw mut answer).cast(), size_of::<T>() as u32) }.ok()?;
    Some(answer)
}

/// Whether the card's memory is the PC's (`D3D12_FEATURE_DATA_ARCHITECTURE1.UMA`), and coherent.
fn shared_memory(device: &ID3D12Device) -> Option<(bool, bool)> {
    ask::<D3D12_FEATURE_DATA_ARCHITECTURE1>(device, D3D12_FEATURE_ARCHITECTURE1)
        .map(|a| (a.UMA.as_bool(), a.CacheCoherentUMA.as_bool()))
}

/// Whether the memory of the card `device` is made on is the PC's own (an integrated GPU):
/// `LARP_UMA` (`1`, `0`; a test's switch) where it says, else the driver. No answer: it is not.
pub(crate) fn is_shared_memory(device: &ID3D12Device) -> bool {
    crate::vendor_profile::asked(std::env::var("LARP_UMA").ok().as_deref())
        .unwrap_or_else(|| shared_memory(device).is_some_and(|(uma, _)| uma))
}

pub(crate) fn query(device: &ID3D12Device) -> Caps {
    // The driver answers the highest model it has of those at or under the one asked; an older
    // runtime refuses one it does not know.
    let shader_model = [D3D_SHADER_MODEL_6_9, D3D_SHADER_MODEL_6_8, D3D_SHADER_MODEL_6_7, D3D_SHADER_MODEL_6_6]
        .into_iter()
        .find_map(|asked| {
            ask_with(device, D3D12_FEATURE_SHADER_MODEL, D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: asked })
        })
        .map(|m| m.HighestShaderModel.0);
    let o = ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS>(device, D3D12_FEATURE_D3D12_OPTIONS);
    let o1 = ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS1>(device, D3D12_FEATURE_D3D12_OPTIONS1);
    Caps {
        shader_model,
        mesh_shaders: ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS7>(device, D3D12_FEATURE_D3D12_OPTIONS7)
            .map(|o| o.MeshShaderTier != D3D12_MESH_SHADER_TIER_NOT_SUPPORTED),
        raytracing: ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS5>(device, D3D12_FEATURE_D3D12_OPTIONS5).map(|o| o.RaytracingTier.0),
        barycentrics: ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS3>(device, D3D12_FEATURE_D3D12_OPTIONS3)
            .map(|o| o.BarycentricsSupported.as_bool()),
        waves: o1.map(|o| (o.WaveLaneCountMin, o.WaveLaneCountMax)),
        int64: o1.map(|o| o.Int64ShaderOps.as_bool()),
        native_16bit: ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS4>(device, D3D12_FEATURE_D3D12_OPTIONS4)
            .map(|o| o.Native16BitShaderOpsSupported.as_bool()),
        enhanced_barriers: ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS12>(device, D3D12_FEATURE_D3D12_OPTIONS12)
            .map(|o| o.EnhancedBarriersSupported.as_bool()),
        tiled: o.map(|o| o.TiledResourcesTier.0),
        heap_tier: o.map(|o| o.ResourceHeapTier.0),
        shared_memory: shared_memory(device),
        upload_heaps: ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS16>(device, D3D12_FEATURE_D3D12_OPTIONS16)
            .map(|o| o.GPUUploadHeapSupported.as_bool()),
        // `D3D12_OPTIONS22`: its second word is `CreateByteOffsetViewsSupported`.
        byte_offset_views: ask::<[i32; 4]>(device, D3D12_FEATURE(65)).map(|o| o[1] != 0),
    }
}

/// The card as the line names it.
pub(crate) struct Card<'a> {
    pub(crate) name: &'a str,
    pub(crate) ids: (u32, u32),
    /// Its generation's name, or that the tables do not know it.
    pub(crate) generation: &'a str,
    pub(crate) driver: &'a str,
    /// Its own memory and what it may borrow of the PC's, in MB.
    pub(crate) memory: (u64, u64),
}

pub(crate) fn line(card: &Card, c: &Caps) -> String {
    let yes = |b: Option<bool>| b.map_or("?", |b| if b { "yes" } else { "NO" });
    let tier = |t: Option<i32>| t.map_or("?".to_owned(), |t| t.to_string());
    format!(
        "card offers: {} [{:04x}:{:04x}] {}, driver {}; memory own {} MB, shared {} MB, integrated {}; shader model {}, mesh \
         shaders {}, ray tracing {}, barycentrics {}, waves {}, int64 {}, 16-bit {}, enhanced barriers {}, tiled resources {}, \
         heap tier {}, card memory written by the processor {}, byte offset views {}",
        card.name,
        card.ids.0,
        card.ids.1,
        card.generation,
        card.driver,
        card.memory.0,
        card.memory.1,
        yes(c.shared_memory.map(|(uma, _)| uma)),
        c.shader_model.map_or("?".to_owned(), |m| format!("{}.{}", m >> 4, m & 0xf)),
        yes(c.mesh_shaders),
        c.raytracing.map_or("?".to_owned(), |t| if t == 0 { "NO".to_owned() } else { format!("{}.{}", t / 10, t % 10) }),
        yes(c.barycentrics),
        c.waves.map_or("?".to_owned(), |(min, max)| format!("{min} to {max}")),
        yes(c.int64),
        yes(c.native_16bit),
        yes(c.enhanced_barriers),
        tier(c.tiled),
        tier(c.heap_tier),
        yes(c.upload_heaps),
        yes(c.byte_offset_views),
    )
}

/// What the player loses on a card that lacks something the title uses: one warning each.
pub(crate) fn lacks(c: &Caps) -> Vec<&'static str> {
    let mut out = Vec::new();
    if c.mesh_shaders == Some(false) {
        out.push("this card has no mesh shaders: what the title draws with them is missing (it needs a DirectX 12 Ultimate card)");
    }
    if c.barycentrics == Some(false) {
        out.push(
            "this card has no barycentrics (SV_Barycentrics), which some of the title's pixel programs read: those pipelines are \
             refused by the driver and what they draw is missing",
        );
    }
    if c.raytracing.is_some_and(|t| t < D3D12_RAYTRACING_TIER_1_1.0) {
        out.push("this card has no ray tracing 1.1: ray traced light, shadows and reflections stay off");
    }
    if c.upload_heaps == Some(false) && c.shared_memory.is_some_and(|(uma, _)| !uma) {
        out.push(
            "the processor does not see this card's whole memory: Resizable BAR (Smart Access Memory) is off in the firmware, or \
             the driver does not offer it. The game runs; an Arc card loses the most without it",
        );
    }
    out
}

/// Says [`line`] and [`lacks`] for the host device.
pub(crate) fn say(device: &ID3D12Device, card: &Card) {
    let caps = query(device);
    tracing::info!(target: "larp_gpu::host", "{}", line(card, &caps));
    for lack in lacks(&caps) {
        tracing::warn!(target: "larp_gpu::host", "card offers: {lack}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Intel GPU of the project's PC: what it answered on 22/12 (models, mesh shaders, ray
    /// tracing, barycentrics, waves, int64, barriers), the rest made up.
    const INTEL_HERE: Caps = Caps {
        shader_model: Some(0x68),
        mesh_shaders: Some(true),
        raytracing: Some(11),
        barycentrics: Some(false),
        waves: Some((8, 32)),
        int64: Some(true),
        native_16bit: Some(true),
        enhanced_barriers: Some(true),
        tiled: Some(3),
        heap_tier: Some(2),
        shared_memory: Some((true, true)),
        upload_heaps: Some(true),
        byte_offset_views: None,
    };

    #[test]
    fn the_line_says_each_answer() {
        let card = Card {
            name: "Intel(R) Graphics",
            ids: (0x8086, 0x7d67),
            generation: "Xe-LPG (inside Core Ultra 100/200)",
            driver: "32.0.101.9261",
            memory: (128, 47_843),
        };
        let l = line(&card, &INTEL_HERE);
        for part in [
            "Intel(R) Graphics [8086:7d67] Xe-LPG",
            "own 128 MB, shared 47843 MB, integrated yes",
            "shader model 6.8, mesh shaders yes, ray tracing 1.1, barycentrics NO, waves 8 to 32",
            "byte offset views ?",
        ] {
            assert!(l.contains(part), "{part}: {l}");
        }
        assert!(line(&card, &Caps::default()).contains("shader model ?, mesh shaders ?, ray tracing ?"));
    }

    #[test]
    fn a_warning_for_each_thing_that_is_missing() {
        assert_eq!(lacks(&INTEL_HERE).len(), 1);
        assert!(lacks(&INTEL_HERE)[0].contains("barycentrics"));
        // A full card: none. No answer is no lack.
        let full = Caps { barycentrics: Some(true), shared_memory: Some((false, false)), waves: Some((32, 32)), ..INTEL_HERE };
        assert!(lacks(&full).is_empty());
        assert!(lacks(&Caps::default()).is_empty());
        // A GTX 10: no mesh shaders, no ray tracing; and no resizable BAR.
        let gtx = Caps { mesh_shaders: Some(false), raytracing: Some(0), upload_heaps: Some(false), ..full };
        assert_eq!(lacks(&gtx).len(), 3);
    }
}
