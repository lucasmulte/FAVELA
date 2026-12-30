//! Our implementation of the Xbox system API surface.
//!
//! A title imports from three kinds of DLLs, and each gets its own policy:
//!
//! | kind | examples | handled by |
//! |------|----------|------------|
//! | Windows API sets the console shares with PC | `api-ms-win-core-synch-*`, `ws2_32.dll` | host pass-through, overridden here where console behaviour differs (paths, memory) |
//! | console-only system APIs | `xgameruntime.dll`, `xmem.dll`, `d3d12_xs.dll` | implemented here, in [`modules`] |
//! | anything else | | an unimplemented-import stub from the loader |
//!
//! Resolution order for every import: an implementation in [`modules`],
//! then the host if [`HostPolicy`] allows that DLL, then `Missing`.

/// Asserts a struct's size and field offsets against the Xbox console ABI.
#[cfg(test)]
macro_rules! assert_layout {
    ($t:ty, $size:expr, { $($field:ident: $offset:expr),* $(,)? }) => {{
        assert_eq!(::core::mem::size_of::<$t>(), $size, "size of {}", stringify!($t));
        $(
            assert_eq!(
                ::core::mem::offset_of!($t, $field),
                $offset,
                "{}.{}",
                stringify!($t),
                stringify!($field)
            );
        )*
    }};
}

/// FAVELA (14/12): the benchmark's camera route (`LARP_BENCH_ROUTE`).
pub mod bench;
mod audio_class;
pub mod audio_watch;
mod quiet_audio;
pub mod exit_item;
pub mod firstperson;
pub mod mechanics;
pub mod menu_jogo;
mod host;
pub mod modules;
pub mod mods;
pub mod mods_engine;
pub mod mods_janela;
pub mod mods_lista;
pub mod mods_peds;
pub mod mods_prova;
pub mod mods_script;
pub mod mods_vehicles;
pub mod natives;
pub mod mousehook;
pub mod online;
pub mod pause_sair;
pub mod population;
pub mod preview_capture;
mod registry;
pub mod rainfix;
pub mod rainrange;
pub mod runtime;
pub mod settings;
pub mod voz;
pub mod wanted;

pub use host::HostPolicy;
pub use registry::{HleExport, HleModule, registry};
pub use larp_gpu::adapter_memory_mb;
pub use larp_gpu::alternate;
pub use larp_gpu::bvh;
pub use larp_gpu::cardmem;
pub use larp_gpu::safestart;
pub use larp_gpu::speedset;
pub use larp_gpu::cardzones;
pub use larp_gpu::cpustages;
pub use larp_gpu::dlss;
pub use larp_gpu::dlssfg;
pub use larp_gpu::rr;
pub use larp_gpu::nr;
pub use larp_gpu::ffx;
pub use larp_gpu::fsr;
pub use larp_gpu::xess;
pub use larp_gpu::xefg;
pub use larp_gpu::icon;
pub use larp_gpu::sharpen;
pub use larp_gpu::slfg;
pub use larp_gpu::splash;
pub use larp_gpu::{prep, prep_only};
pub use larp_gpu::console;
pub use larp_gpu::{RtMode, ask_host_ray_tracing, host_ray_tracing, host_ray_tracing_mode};
pub use larp_gpu::{HostCheck, check_host_device};
pub use larp_gpu::copyback;
#[cfg(windows)]
pub use larp_gpu::write_dump;
pub use larp_gpu::descriptor::translate_as_host;
pub use larp_gpu::recordcores;
pub use larp_gpu::reflex;
pub use larp_gpu::parallelpair;
pub use larp_gpu::{fence::wait_on_address, opt_fence_wait};
pub use larp_gpu::antilag;
pub use modules::xmem::alias_pool_pages;
pub use larp_gpu::title_wc_heap;
pub use larp_gpu::wcdemand;
pub use larp_gpu::descriptor::view_slot_freed;
pub use larp_gpu::descriptor::view_slot_freeing;
pub use larp_gpu::heapfeed;
pub use larp_gpu::mips;
pub use larp_gpu::slotfree;
#[cfg(feature = "diagnostics")]
pub use larp_gpu::tableslots;
pub use larp_gpu::rootsize;
pub use larp_gpu::pager;
pub use larp_gpu::pieces;
pub use larp_gpu::streamed;
pub use larp_gpu::tablefill;
pub use larp_gpu::list::thin;
pub use larp_gpu::texevents;
pub use larp_gpu::texjobs;
pub use larp_gpu::timeline;
pub use larp_gpu::wcheap;

use larp_loader::{ImportResolver, Provenance, Resolution};
use larp_pe::ImportSymbol;

/// Resolves a title's imports against our runtime and the host.
#[derive(Debug, Default)]
pub struct HleResolver {
    pub host: HostPolicy,
}

impl HleResolver {
    pub fn new(host: HostPolicy) -> Self {
        HleResolver { host }
    }

    /// Where an import would come from, without binding anything.
    pub fn classify(&self, dll: &str, symbol: &ImportSymbol) -> Option<Provenance> {
        match self.resolve(dll, symbol) {
            Resolution::Found { provenance, .. } => Some(provenance),
            Resolution::Missing => None,
        }
    }
}

impl ImportResolver for HleResolver {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        // Ordinal imports look up `#n`.
        if let Some(address) = registry::lookup(dll, &symbol.to_string()) {
            return Resolution::Found {
                address,
                provenance: Provenance::Hle,
            };
        }
        match self.host.resolve(dll, symbol) {
            Some(address) => Resolution::Found {
                address,
                provenance: Provenance::Host,
            },
            None => Resolution::Missing,
        }
    }
}
