//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)
//!
//! Port of larpcity/larp #6531 (300595df, ExzoTikStyle; supersedes #2001),
//! GPL-3.0: the console's words are sanitized into what D3D12 accepts, and
//! anisotropic samplers keep the point mips the console asked for where the
//! host supports them (`D3D12_OPTIONS19`). FAVELA: `LARP_ANISO_POINT_MIP=0`
//! keeps linear mips on every anisotropic sampler, as before.

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    border: [f32; 4],
}

impl Fields {
    /// Converts console sampler fields into a sanitized D3D12 descriptor.
    ///
    /// `aniso_point_mip`: whether the host supports anisotropic filtering
    /// with point mips ([`aniso_point_mip`]).
    fn host(&self, aniso_point_mip: bool) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        let aniso = self.mag >= 2 || self.min >= 2;
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            // Anisotropic with point mips where the host supports it
            // (`D3D12_OPTIONS19::AnisoFilterWithPointMipSupported`); else
            // with linear mips (`0x55`), the nearest legal filter.
            0x54 | u32::from(self.mip == 2 || !aniso_point_mip)
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        let min_lod = finite_lod(self.min_lod, 0.0);
        // Without a mip filter the console clamps sampling to `min_lod`.
        let max_lod = if self.mip == 0 {
            min_lod
        } else {
            finite_lod(self.max_lod, min_lod).max(min_lod)
        };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: address_mode(self.address[0]),
            AddressV: address_mode(self.address[1]),
            AddressW: address_mode(self.address[2]),
            MipLODBias: if self.bias.is_nan() {
                0.0
            } else {
                self.bias
                    .clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
            },
            MaxAnisotropy: if aniso {
                self.anisotropy.clamp(1, 16)
            } else {
                1
            },
            ComparisonFunc: if reduction == 1 {
                comparison_func(self.compare)
            } else {
                D3D12_COMPARISON_FUNC_NEVER
            },
            BorderColor: self.border.map(border_component),
            MinLOD: min_lod,
            MaxLOD: max_lod,
        }
    }
}

/// Queries `device` directly for `D3D12_OPTIONS19::AnisoFilterWithPointMipSupported`.
/// Older runtimes may reject `D3D12_FEATURE_D3D12_OPTIONS19`, which means no.
fn query_aniso_point_mip(device: &ID3D12Device) -> bool {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS19::default();
    // SAFETY: `device` is a live shared `ID3D12Device` COM reference upheld by
    // the caller, `options` is an initialized stack-local
    // `D3D12_FEATURE_DATA_D3D12_OPTIONS19` exclusively owned here, and the
    // `D3D12_FEATURE_D3D12_OPTIONS19` query matches its exact type and byte
    // size. Older runtimes may fail the query, which maps to unsupported.
    unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS19,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    }
    .is_ok()
        && options.AnisoFilterWithPointMipSupported.as_bool()
}

/// Whether `device` filters anisotropically with point mips
/// (`D3D12_OPTIONS19`, optional): queried once for the host device. Older
/// runtimes do not know the query, which means no.
pub(crate) fn aniso_point_mip(device: &ID3D12Device) -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        let wanted = point_mip_wanted(std::env::var("LARP_ANISO_POINT_MIP").ok().as_deref());
        let supported = wanted && query_aniso_point_mip(device);
        tracing::info!(
            wanted,
            supported,
            "samplers: anisotropic samplers with point mips as the console asks (D3D12_OPTIONS19, LARP_ANISO_POINT_MIP)"
        );
        supported
    })
}

/// `LARP_ANISO_POINT_MIP`: on unless `0`/`off`/`false`/`no`.
fn point_mip_wanted(value: Option<&str>) -> bool {
    crate::cardmem::switch_on(value)
}

/// `LARP_SECONDARY_MIP_BIAS`: what becomes of the second LOD bias word of the
/// title's samplers (word 12).
///
/// The title leaves the primary bias (word 11) at 0 and gives the bias its
/// upscaler asks for, `log2(render / output) - 1`, in word 12 of its material
/// samplers; its `manual_mip_bias` goes to the same word. Samplers for
/// post-processing carry 0. Without the word, materials are sampled for the
/// render size and look blurry once upscaled. The title makes the samplers
/// again when the render scale changes.
///
/// Ported from skuza-oss/vodka v0.9.0 (951d032 and its follow-ups,
/// GPL-3.0; see CREDITOS.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpscalerBias {
    /// Word 12 as the title gives it.
    Sharp,
    /// One level softer and never above 0, `log2(render / output)`: fine
    /// repeating textures shimmer less.
    Soft,
    /// Word 12 not read, as before.
    Off,
}

impl UpscalerBias {
    /// The mode of the switch's value: off unless it names one that is on.
    fn parse(value: Option<&str>) -> Self {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("sharp" | "1" | "on" | "true" | "yes") => Self::Sharp,
            Some("soft") => Self::Soft,
            _ => Self::Off,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Sharp => "sharp",
            Self::Soft => "soft",
            Self::Off => "off",
        }
    }

    /// What this mode makes of word 12, within the console field's signed 1.4
    /// range. Only a negative value is the upscaler's: a positive one is a
    /// sampler's own blur and is added whole unless off.
    fn of(self, secondary: f32) -> f32 {
        let given = if secondary.is_finite() { secondary } else { 0.0 };
        let taken = match self {
            Self::Off => return 0.0,
            // Before the clamp, so that a render of a third (-2.585) gives
            // log2(1/3) and not -1.
            Self::Soft if given < 0.0 => (given + 1.0).min(0.0),
            Self::Sharp | Self::Soft => given,
        };
        taken.clamp(-2.0, 31.0 / 16.0)
    }

    /// The two bias words as one; a sum with nothing in word 12 is the primary
    /// bias as it stands.
    fn sum(self, primary: f32, secondary: f32) -> f32 {
        let secondary = self.of(secondary);
        if secondary == 0.0 || primary.is_nan() {
            return if primary.is_nan() { secondary } else { primary };
        }
        primary + secondary
    }
}

/// The mode for this run, read and logged at the first console sampler.
fn upscaler_bias() -> UpscalerBias {
    static MODE: OnceLock<UpscalerBias> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = UpscalerBias::parse(std::env::var("LARP_SECONDARY_MIP_BIAS").ok().as_deref());
        tracing::info!(
            target: "larp_gpu::host",
            mode = mode.name(),
            "samplers: the title's upscaler LOD bias, word 12 (LARP_SECONDARY_MIP_BIAS)"
        );
        mode
    })
}

/// Logs each distinct word 12 the title gives once, whatever the mode: the
/// value says what the title asks for at this render scale.
fn note_secondary(primary: f32, secondary: f32, mode: UpscalerBias) {
    const MOST: usize = 32;
    static SEEN: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
    if secondary == 0.0 {
        return;
    }
    let mut seen = SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let bits = secondary.to_bits();
    if seen.len() >= MOST || seen.contains(&bits) {
        return;
    }
    seen.push(bits);
    tracing::info!(
        target: "larp_gpu::host",
        primary,
        secondary,
        mode = mode.name(),
        result = mode.sum(primary, secondary),
        "samplers: the title gave a secondary LOD bias (word 12)"
    );
}

/// `LARP_ANISO_16`: the title's anisotropic samplers filter at 16 taps along
/// the longer side instead of its own 2, 4 or 8. Off by default. Read once,
/// at the first sampler or pipeline: static samplers are part of the pipelines.
/// Which samplers are raised is larp-more-better's choice, as ported by
/// skuza-oss/vodka v0.9.0 (GPL-3.0; see CREDITOS.md).
fn aniso16() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_ANISO_16");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "samplers: the title's anisotropic samplers filter at 16x (LARP_ANISO_16)"
            );
        }
        on
    })
}

/// The anisotropy of a sampler with this `D3D12_FILTER`, `own` the title's:
/// with `on`, 16 for one that filters anisotropically (with linear or point
/// mips) and nothing else. Comparison, minimum and maximum ones stay.
fn ratio(filter: u32, own: u32, on: bool) -> u32 {
    if on && matches!(filter, 0x54 | 0x55) { 16 } else { own }
}

/// The anisotropy a static sampler of the title's is given. One of a single
/// tap stays: the console's point and linear ones may be written that way.
pub(crate) fn static_ratio(filter: u32, own: u32) -> u32 {
    ratio(filter, own, own > 1 && aniso16())
}

/// `desc`, a sampler the title makes while it runs, with the anisotropy asked for.
pub(crate) fn filtered(mut desc: D3D12_SAMPLER_DESC) -> D3D12_SAMPLER_DESC {
    desc.MaxAnisotropy = ratio(desc.Filter.0 as u32, desc.MaxAnisotropy, aniso16());
    desc
}

/// Maps a console address mode (`1..=5`) to host D3D12, falling back to `CLAMP`.
fn address_mode(mode: u32) -> D3D12_TEXTURE_ADDRESS_MODE {
    match mode {
        1..=5 => D3D12_TEXTURE_ADDRESS_MODE(mode as i32),
        _ => D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
    }
}

/// Maps a console comparison function (`1..=8`) to host D3D12, falling back to `NEVER`.
fn comparison_func(func: u32) -> D3D12_COMPARISON_FUNC {
    match func {
        1..=8 => D3D12_COMPARISON_FUNC(func as i32),
        _ => D3D12_COMPARISON_FUNC_NEVER,
    }
}

/// Sanitizes an LOD bound for D3D12, substituting `fallback` for `NaN` and clamping infinities.
fn finite_lod(value: f32, fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(-D3D12_FLOAT32_MAX, D3D12_FLOAT32_MAX)
    }
}

/// Sanitizes a border color component for D3D12, replacing `NaN` with `0.0` and clamping to `[0.0, 1.0]`.
fn border_component(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(
            D3D12_MIN_BORDER_COLOR_COMPONENT,
            D3D12_MAX_BORDER_COLOR_COMPONENT,
        )
    }
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
///
/// `aniso_point_mip`: as [`aniso_point_mip`] reports.
pub(crate) fn console(words: &[u32; 27], aniso_point_mip: bool) -> D3D12_SAMPLER_DESC {
    console_with(words, aniso_point_mip, upscaler_bias())
}

/// [`console`] with the use of word 12 given.
fn console_with(words: &[u32; 27], aniso_point_mip: bool, mode: UpscalerBias) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    note_secondary(f(11), f(12), mode);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: mode.sum(f(11), f(12)),
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host(aniso_point_mip)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Creates an isolated D3D12 device (default adapter, then WARP) without
    /// touching `crate::host` or `aniso_point_mip`'s `OnceLock`, returning
    /// `None` when no D3D12 device is available.
    fn bare_d3d12_device() -> Option<ID3D12Device> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4,
        };

        let mut device: Option<ID3D12Device> = None;
        // SAFETY: `None` selects the default adapter and `&mut device` is a
        // valid stack out-pointer for the newly created COM interface.
        if unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.is_ok()
            && let Some(device) = device
        {
            return Some(device);
        }
        let mut warp: Option<ID3D12Device> = None;
        // SAFETY: valid DXGI flags and stack out-pointers; `adapter` stays
        // live through `D3D12CreateDevice`.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
            let adapter: IDXGIAdapter1 = factory.EnumWarpAdapter().ok()?;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut warp).ok()?;
        }
        warp
    }

    #[test]
    fn only_anisotropic_samplers_are_raised_to_16() {
        for filter in [0x54, 0x55] {
            assert_eq!(ratio(filter, 4, true), 16);
            assert_eq!(ratio(filter, 4, false), 4);
        }
        // point, linear, comparison, minimum and maximum anisotropic
        for filter in [0x0, 0x14, 0x15, 0x95, 0xd4, 0xd5, 0x155, 0x1d5] {
            assert_eq!(ratio(filter, 4, true), 4, "{filter:#x}");
        }
        // Off (as in every test run): the title's own.
        assert_eq!(static_ratio(0x55, 8), 8);
        let desc = D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER_ANISOTROPIC,
            MaxAnisotropy: 2,
            ..Default::default()
        };
        assert_eq!(filtered(desc).MaxAnisotropy, 2);
    }

    #[test]
    fn the_upscaler_bias_is_off_unless_asked_for() {
        for value in [None, Some(""), Some("0"), Some("off"), Some("blurry")] {
            assert_eq!(UpscalerBias::parse(value), UpscalerBias::Off, "{value:?}");
        }
        assert_eq!(UpscalerBias::parse(Some(" Sharp ")), UpscalerBias::Sharp);
        assert_eq!(UpscalerBias::parse(Some("1")), UpscalerBias::Sharp);
        assert_eq!(UpscalerBias::parse(Some("soft")), UpscalerBias::Soft);
    }

    /// Off gives the descriptor of before to the bit; sharp adds the title's
    /// word 12, soft one level less of it.
    #[test]
    fn the_two_bias_words_are_summed_as_the_mode_says() {
        let mut w = [0u32; 27];
        for (primary, secondary, sharp, soft, off) in [
            (0.0f32, -1.5f32, -1.5f32, -0.5f32, 0.0f32),
            (-0.25, -2.0, -2.25, -1.25, -0.25),
            (-0.0, -0.0, -0.0, -0.0, -0.0),
            (0.0, -1.0, -1.0, 0.0, 0.0),
            // A positive one is not the upscaler's.
            (1.0, 3.0, 2.9375, 2.9375, 1.0),
            (f32::NAN, -4.0, -2.0, -2.0, 0.0),
            (0.5, f32::INFINITY, 0.5, 0.5, 0.5),
            (f32::NAN, f32::NAN, 0.0, 0.0, 0.0),
            (15.0, 1.0, D3D12_MIP_LOD_BIAS_MAX, D3D12_MIP_LOD_BIAS_MAX, 15.0),
            (-15.0, -2.0, D3D12_MIP_LOD_BIAS_MIN, -16.0, -15.0),
        ] {
            w[11] = primary.to_bits();
            w[12] = secondary.to_bits();
            for (mode, expected) in [
                (UpscalerBias::Sharp, sharp),
                (UpscalerBias::Soft, soft),
                (UpscalerBias::Off, off),
            ] {
                let bias = console_with(&w, true, mode).MipLODBias;
                assert_eq!(bias.to_bits(), expected.to_bits(), "{mode:?} {primary} {secondary}: {bias}");
            }
        }
    }

    /// The bias at each DLSS mode from the word the title writes there.
    #[test]
    fn each_mode_follows_the_render_scale() {
        for (scale, sharp, soft) in [
            (1.0f32, -1.0f32, 0.0f32),   // DLAA
            (2.0 / 3.0, -1.585, -0.585), // Quality
            (0.58, -1.786, -0.786),      // Balanced
            (0.5, -2.0, -1.0),           // Performance
        ] {
            let mut w = [0u32; 27];
            w[12] = (scale.log2() - 1.0).to_bits();
            for (mode, expected) in [(UpscalerBias::Sharp, sharp), (UpscalerBias::Soft, soft)] {
                let bias = console_with(&w, true, mode).MipLODBias;
                assert!((bias - expected).abs() < 0.001, "{mode:?} {scale}: {bias}");
            }
        }
    }

    #[test]
    fn console_descriptions_decode() {
        let mut w = [0u32; 27];
        w[1] = 1; // bilinear magnification
        w[2] = 0; // point minification
        w[3] = 2; // linear mips
        w[6..9].copy_from_slice(&[3, 3, 3]);
        w[10] = 1000.0f32.to_bits();
        let d = console(&w, true);
        assert_eq!(d.Filter.0, 0x5, "min point, mag and mip linear");
        assert_eq!(d.AddressW, D3D12_TEXTURE_ADDRESS_MODE_CLAMP);
        assert_eq!(d.MaxLOD, 1000.0);
        // A less-or-equal test makes a comparison sampler; never and always do not.
        w[16] = 4;
        assert_eq!(console(&w, true).Filter.0, 0x85);
        assert_eq!(
            console(&w, true).ComparisonFunc,
            D3D12_COMPARISON_FUNC_LESS_EQUAL
        );
        w[16] = 1;
        assert_eq!(console(&w, true).Filter.0, 0x5);
        w[16] = 8;
        assert_eq!(console(&w, true).Filter.0, 0x5);
        assert_eq!(console(&w, true).ComparisonFunc, D3D12_COMPARISON_FUNC_NEVER);
    }

    #[test]
    fn anisotropy_is_clamped_to_d3d12_limits() {
        let mut w = [0u32; 27];
        w[1] = 2; // anisotropic magnification
        for (requested, expected) in [(0, 1), (1, 1), (16, 16), (17, 16)] {
            w[13] = requested;
            assert_eq!(console(&w, true).MaxAnisotropy, expected);
        }

        w[1] = 1; // non-anisotropic filters always use the D3D12 minimum
        w[13] = 17;
        assert_eq!(console(&w, true).MaxAnisotropy, 1);
    }

    #[test]
    fn anisotropic_samplers_keep_point_mips_where_the_host_can() {
        let mut w = [0u32; 27];
        w[1] = 3; // anisotropic bilinear magnification
        w[2] = 3; // and minification
        w[13] = 8;
        for (mip, supported, filter) in [
            (1, true, 0x54),
            (1, false, 0x55),
            (2, true, 0x55),
            (2, false, 0x55),
            (0, true, 0x54),
            (0, false, 0x55),
        ] {
            w[3] = mip;
            let d = console(&w, supported);
            assert_eq!(
                d.Filter.0, filter,
                "mip filter {mip}, point-mip support {supported}"
            );
            assert_eq!(d.MaxAnisotropy, 8);
        }
        w[3] = 1;
        w[16] = 4; // less or equal: a comparison sampler
        assert_eq!(console(&w, true).Filter.0, 0xd4);
        assert_eq!(console(&w, false).Filter.0, 0xd5);
        w[16] = 0;
        w[5] = 2; // maximum reduction
        assert_eq!(console(&w, true).Filter.0, 0x1d4);
        assert_eq!(console(&w, false).Filter.0, 0x1d5);
        w[5] = 1; // minimum reduction
        assert_eq!(console(&w, true).Filter.0, 0x154);
        assert_eq!(console(&w, false).Filter.0, 0x155);
    }

    #[test]
    fn the_host_takes_its_anisotropic_samplers() {
        let Some(device) = bare_d3d12_device() else {
            eprintln!("skipped: no D3D12 device available");
            return;
        };
        let supported = query_aniso_point_mip(&device);
        let mut w = [0u32; 27];
        (w[1], w[2], w[3], w[13]) = (3, 3, 1, 16);
        let point_mip = console(&w, supported);
        assert_eq!(point_mip.Filter.0, if supported { 0x54 } else { 0x55 });

        w[3] = 2;
        let linear_mip = console(&w, supported);
        assert_eq!(linear_mip.Filter.0, 0x55);

        let mut bad = [0u32; 27];
        bad[6..9].copy_from_slice(&[0, 6, 99]);
        bad[9] = f32::NAN.to_bits();
        bad[10] = f32::INFINITY.to_bits();
        bad[11] = f32::NAN.to_bits();
        bad[16] = u32::MAX;
        let sanitized = console(&bad, supported);

        let heap_desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER,
            NumDescriptors: 1,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
            NodeMask: 0,
        };
        // SAFETY: `device` is a live `ID3D12Device` created above, and `heap`
        // owns a 1-slot sampler heap whose start handle is valid for
        // `CreateSampler`.
        unsafe {
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&heap_desc)
                .expect("create sampler descriptor heap");
            let slot = heap.GetCPUDescriptorHandleForHeapStart();
            device.CreateSampler(&point_mip, slot);
            device.CreateSampler(&linear_mip, slot);
            device.CreateSampler(&sanitized, slot);
            let reason = device.GetDeviceRemovedReason();
            assert!(
                reason.is_ok(),
                "point-mip support {supported}: {reason:?}"
            );
        }
    }

    #[test]
    fn mip_none_clamps_to_min_lod_and_inverted_lod_range_clamps() {
        let mut w = [0u32; 27];
        w[3] = 0; // mip none
        w[9] = 3.0f32.to_bits();
        w[10] = 8.0f32.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (3.0, 3.0));

        w[9] = f32::NAN.to_bits();
        w[10] = 8.0f32.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (0.0, 0.0));

        w[9] = f32::INFINITY.to_bits();
        w[10] = 8.0f32.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (D3D12_FLOAT32_MAX, D3D12_FLOAT32_MAX));

        w[3] = 2; // linear mips
        w[9] = 4.0f32.to_bits();
        w[10] = 1.0f32.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (4.0, 4.0));

        w[9] = f32::NAN.to_bits();
        w[10] = f32::INFINITY.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (0.0, D3D12_FLOAT32_MAX));

        w[9] = 2.5f32.to_bits();
        w[10] = f32::NAN.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (2.5, 2.5));

        w[9] = f32::NEG_INFINITY.to_bits();
        w[10] = f32::NEG_INFINITY.to_bits();
        let d = console(&w, true);
        assert_eq!(
            (d.MinLOD, d.MaxLOD),
            (-D3D12_FLOAT32_MAX, -D3D12_FLOAT32_MAX)
        );
    }

    #[test]
    fn bias_address_and_comparison_stay_in_host_bounds() {
        let mut w = [0u32; 27];
        w[6..9].copy_from_slice(&[0, 6, 3]);
        w[11] = 24.0f32.to_bits();
        w[16] = 99;
        let d = console(&w, true);
        assert_eq!(d.MipLODBias, D3D12_MIP_LOD_BIAS_MAX);
        assert_eq!(
            [d.AddressU, d.AddressV, d.AddressW],
            [D3D12_TEXTURE_ADDRESS_MODE_CLAMP; 3]
        );
        assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_NEVER);

        w[11] = (-24.0f32).to_bits();
        w[5] = 1; // minimum reduction
        w[16] = 4; // less-or-equal, ignored when reduction != 1
        let d = console(&w, true);
        assert_eq!(d.MipLODBias, D3D12_MIP_LOD_BIAS_MIN);
        assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_NEVER);

        w[11] = f32::NAN.to_bits();
        w[5] = 0; // plain mode, reduction == 1 from compare == 4
        w[6..9].copy_from_slice(&[1, 4, 5]);
        w[16] = 4;
        let d = console(&w, true);
        assert_eq!(d.MipLODBias, 0.0);
        assert_eq!(
            [d.AddressU, d.AddressV, d.AddressW],
            [
                D3D12_TEXTURE_ADDRESS_MODE_WRAP,
                D3D12_TEXTURE_ADDRESS_MODE_BORDER,
                D3D12_TEXTURE_ADDRESS_MODE_MIRROR_ONCE,
            ]
        );
        assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_LESS_EQUAL);
    }

    #[test]
    fn comparison_func_rejects_out_of_range_values() {
        assert_eq!(comparison_func(0), D3D12_COMPARISON_FUNC_NEVER);
        for valid in 1..=8 {
            assert_eq!(comparison_func(valid), D3D12_COMPARISON_FUNC(valid as i32));
        }
        assert_eq!(comparison_func(9), D3D12_COMPARISON_FUNC_NEVER);
        assert_eq!(comparison_func(u32::MAX), D3D12_COMPARISON_FUNC_NEVER);

        let mut w = [0u32; 27];
        for valid_compare in 2..=7 {
            w[16] = valid_compare;
            let d = console(&w, true);
            assert_eq!(
                d.ComparisonFunc,
                D3D12_COMPARISON_FUNC(valid_compare as i32)
            );
            assert_eq!(
                (d.Filter.0 >> 7) & 3,
                1,
                "compare={valid_compare} must select comparison reduction"
            );
        }
        for invalid in [0u32, 1, 8, 9, 10, u32::MAX] {
            w[16] = invalid;
            let d = console(&w, true);
            assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_NEVER);
            assert_eq!(
                (d.Filter.0 >> 7) & 3,
                0,
                "compare={invalid} must not set comparison reduction"
            );
        }
    }

    #[test]
    fn border_color_components_sanitize_nan_inf_and_out_of_range() {
        let mut w = [0u32; 27];
        w[6..9].copy_from_slice(&[4, 4, 4]); // BORDER
        for (i, value) in [f32::NAN, f32::NEG_INFINITY, f32::INFINITY, 2.5]
            .into_iter()
            .enumerate()
        {
            w[17 + i] = value.to_bits();
        }
        let d = console(&w, true);
        assert_eq!(
            [d.AddressU, d.AddressV, d.AddressW],
            [D3D12_TEXTURE_ADDRESS_MODE_BORDER; 3]
        );
        assert_eq!(d.BorderColor, [0.0, 0.0, 1.0, 1.0]);

        for (i, value) in [-0.25f32, 0.0, 0.5, 1.0].into_iter().enumerate() {
            w[17 + i] = value.to_bits();
        }
        let d = console(&w, true);
        assert_eq!(d.BorderColor, [0.0, 0.0, 0.5, 1.0]);
    }

    #[test]
    fn point_mip_switch_reads_off_words() {
        assert!(point_mip_wanted(None));
        assert!(point_mip_wanted(Some("1")));
        for off in ["0", "off", "FALSE", " no "] {
            assert!(!point_mip_wanted(Some(off)), "{off}");
        }
    }

    #[test]
    fn max_anisotropy_clamps_boundary_values() {
        let mut w = [0u32; 27];
        w[1] = 3; // anisotropic bilinear magnification
        w[2] = 3; // and minification
        for (raw, expected) in [(0, 1), (1, 1), (16, 16), (17, 16)] {
            w[13] = raw;
            assert_eq!(
                console(&w, true).MaxAnisotropy,
                expected,
                "anisotropic raw anisotropy {raw}"
            );
        }

        // Non-anisotropic samplers ignore console anisotropy and clamp to 1.
        w[1] = 1; // bilinear
        w[2] = 1;
        w[13] = 16;
        assert_eq!(console(&w, true).MaxAnisotropy, 1);
    }
}
