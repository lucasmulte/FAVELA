//! `LARP_DXCACHE_WARM` (off by default): NVIDIA's shader cache opened while
//! the game loads, not in the middle of play.
//!
//! NVIDIA's driver keeps what it compiled in files of gigabytes
//! (`%LOCALAPPDATA%\NVIDIA\DXCache`) and maps and checks them only at the
//! first pipeline it has not made before. A run whose pipelines all come
//! from the layer's own store first asks for such a one in the world, and
//! that creation then holds everything that waits for the driver: VODKA's
//! authors saw 4 to 12 s on PCs whose cache is large. Here one pipeline of
//! the layer's, never drawn with and new in every run, is made on a thread of
//! its own at the start, so that the time goes by behind the loading screen.
//! The log says how long it took, which is how a PC shows whether it has the
//! problem.
//!
//! Adapted from skuza-oss/vodka 0.9.0 (`crates/larp-gpu/src/drivercache.rs`,
//! b968b0a and 0a38d9b, from @fromthemoonx's #4984; GPL-3.0-or-later): the
//! probe and the memory check only. Not ported: the trimmer that takes the
//! mapped files out of the working set again; `auto` leaves alone a PC in
//! whose free memory the cache does not fit instead.

use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMPUTE_PIPELINE_STATE_DESC, D3D12_ROOT_PARAMETER_TYPE_UAV, D3D12_SHADER_BYTECODE, ID3D12PipelineState,
};
use windows::core::s;

/// The free memory `auto` wants beside the cache.
const RAM_MARGIN: u64 = 512 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    /// On an NVIDIA card, whatever the memory.
    On,
    /// On an NVIDIA card whose cache fits in the free memory.
    Auto,
}

fn mode_of(value: Option<&str>) -> Mode {
    match value.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Mode::On,
        "auto" => Mode::Auto,
        _ => Mode::Off,
    }
}

/// Whether to make the pipeline, with `cache` and `free` bytes, none where
/// not known.
fn warms(mode: Mode, nvidia: bool, cache: Option<u64>, free: Option<u64>) -> bool {
    let fits = || match (cache, free) {
        (Some(cache), Some(free)) => cache != 0 && cache.checked_add(RAM_MARGIN).is_some_and(|needed| free >= needed),
        _ => false,
    };
    nvidia
        && match mode {
            Mode::Off => false,
            Mode::On => true,
            Mode::Auto => fits(),
        }
}

fn cache_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("NVIDIA").join("DXCache"))
}

/// The bytes of the files right in `dir` (their contents are not opened);
/// none where it cannot be read.
fn cache_bytes(dir: &Path) -> Option<u64> {
    let mut bytes = 0u64;
    for entry in std::fs::read_dir(dir).ok()?.take(65_536) {
        let metadata = entry.ok()?.metadata().ok()?;
        if metadata.is_file() {
            bytes = bytes.checked_add(metadata.len())?;
        }
    }
    Some(bytes)
}

/// Once, as the pipelines of earlier runs are queued.
pub(crate) fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let mode = mode_of(std::env::var("LARP_DXCACHE_WARM").ok().as_deref());
        if mode == Mode::Off {
            return;
        }
        if let Err(error) = std::thread::Builder::new().name("larp-dxcache-warm".into()).spawn(move || run(mode)) {
            tracing::warn!(target: "larp_gpu::host", %error, "NVIDIA's shader cache: no thread to open it early (LARP_DXCACHE_WARM)");
        }
    });
}

fn run(mode: Mode) {
    let nvidia = crate::extras::card_is_nvidia();
    let cache = if nvidia { cache_dir().and_then(|dir| cache_bytes(&dir)) } else { None };
    let free = crate::host::available_physical_ram();
    let warm = warms(mode, nvidia, cache, free);
    let began = Instant::now();
    let made = warm && compile_probe().is_ok();
    tracing::info!(
        target: "larp_gpu::host",
        ?mode,
        nvidia,
        cache_mb = cache.map(|b| b >> 20),
        free_mb = free.map(|b| b >> 20),
        warm,
        made,
        ms = began.elapsed().as_millis() as u64,
        "NVIDIA's shader cache opened before the world (LARP_DXCACHE_WARM): seconds here are a freeze the world would have had"
    );
}

/// A pipeline the driver has never made: the number it writes is new in
/// every run and stays in its code.
fn compile_probe() -> windows::core::Result<()> {
    let host = crate::host::host().ok_or_else(windows::core::Error::empty)?;
    let number = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_millis() as u32;
    let source =
        format!("RWByteAddressBuffer u : register(u0); [numthreads(1,1,1)] void main() {{ u.Store(0, {number}u); }}");
    let code = crate::host::compile(&source, s!("main"), s!("cs_5_1"))?;
    let params = [crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)];
    let root = crate::host::root_signature_from_params(&host.device, &params)?;
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(root)),
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
        ..Default::default()
    };
    // SAFETY: the signature and the shader's bytes live through the call.
    let made = unsafe { host.device.CreateComputePipelineState::<ID3D12PipelineState>(&desc) };
    drop(ManuallyDrop::into_inner(desc.pRootSignature));
    made.map(drop)
}

#[cfg(test)]
mod dxcachewarm_tests {
    use super::{Mode, cache_bytes, mode_of, warms};

    const GB: u64 = 1 << 30;

    #[test]
    fn off_unless_asked() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("maybe")] {
            assert_eq!(mode_of(off), Mode::Off);
        }
        assert_eq!(mode_of(Some(" 1 ")), Mode::On);
        assert_eq!(mode_of(Some("AUTO")), Mode::Auto);
    }

    #[test]
    fn auto_wants_nvidia_and_room_for_the_cache() {
        assert!(warms(Mode::Auto, true, Some(4 * GB), Some(5 * GB)));
        assert!(!warms(Mode::Auto, true, Some(4 * GB), Some(4 * GB)), "no margin left");
        assert!(!warms(Mode::Auto, true, Some(0), Some(32 * GB)), "no cache to open");
        assert!(!warms(Mode::Auto, true, None, Some(32 * GB)));
        assert!(!warms(Mode::Auto, true, Some(u64::MAX), Some(u64::MAX)));
        assert!(warms(Mode::On, true, None, None));
        for mode in [Mode::Off, Mode::On, Mode::Auto] {
            assert!(!warms(mode, false, Some(GB), Some(32 * GB)), "AMD and Intel have no such cache");
        }
        assert!(!warms(Mode::Off, true, Some(GB), Some(32 * GB)));
    }

    #[test]
    fn a_missing_folder_has_no_size() {
        assert_eq!(cache_bytes(std::path::Path::new("Z:/no/such/folder/DXCache")), None);
    }
}
