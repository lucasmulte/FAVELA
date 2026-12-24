//! DXIL emission (decision 0003, step 3): a console vertex, pixel, compute
//! or mesh shader as a PC DXIL container (SM 6.6) that host D3D12 accepts.
//! Compute shaders keep the console's thread-group size; one that depends
//! on the lane layout (cross-lane operations) declares the console's wave
//! size (`WaveSize`), so the host device must support it.
//!
//! What the host binds for a translated shader ([`HostShader`]):
//!
//! * **User data** at `b0, space 0` (32-bit root constants or a constant
//!   buffer, per stage): dword `index` holds a root parameter's value, as
//!   [`UserData`] lists. A root-constant dword is the constant. A view
//!   table (CBV/SRV/UAV) is the byte offset of its list in
//!   `t<`[`SLOT_TABLES`]`>` times 8 (below); a sampler table is the byte
//!   offset of its first descriptor in its heap, the descriptor index times
//!   16 (the console's descriptor size). The code adds offsets in the
//!   console's units (32 bytes a view descriptor, 16 a sampler). The heap
//!   bases of dynamic resources are 0 and not listed.
//! * **Descriptors** through SM 6.6 `ResourceDescriptorHeap[]` and
//!   `SamplerDescriptorHeap[]`. The root signature needs
//!   `CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED` and `SAMPLER_HEAP_DIRECTLY_INDEXED`.
//!   - A view descriptor loaded through a root parameter of type `Table` is
//!     the view at the heap slot the host wrote in dword (address / 32) of
//!     the raw buffer `t<`[`SLOT_TABLES`]`>` in [`ROOT_CBV_SPACE`] (listed
//!     in [`HostShader::root_srvs`]): the stage's lists of host view slots,
//!     one per view table.
//!   - A table's constant view is no descriptor of its own: the dword of
//!     its list says where its constants lie, in the raw view of the title
//!     memory the card reads in place ([`heap_view_slot`], by offset:
//!     [`CONSTANTS_IN_HEAP`]) or at the start of a raw view the host made
//!     for them, and the scalar loads of the console code read raw bytes
//!     there.
//!   - A sampler descriptor through a table, and any descriptor through the
//!     heap itself (root types `ResourceHeap`, `SamplerHeap`: an index the
//!     program computes), is at the index the console address gives: the
//!     host heaps keep the title's order for the title's own slots. A
//!     computed view index is clamped to [`view_title_limit`], the null
//!     slot that ends the title's slots in the host heap.
//! * **Immediate samplers** as static samplers `s<n>, space 0`, `n` the
//!   position in [`HostShader::samplers`] (the console sampler words) and
//!   [`HostShader::static_samplers`] (the same decoded into a D3D12 static
//!   sampler description). Comparison sampling: an
//!   immediate sampler it uses has a comparison filter there (bit 0x80);
//!   a heap sampler it uses must be a comparison sampler on the host.
//! * **Root CBVs and root SRVs** (raw buffers) as root descriptors
//!   `b<i>` / `t<i>` in [`ROOT_CBV_SPACE`], `i` the title's root parameter
//!   index ([`HostShader::root_cbvs`], [`HostShader::root_srvs`]); the
//!   address the title sets is the buffer's.
//! * **Vertex fetch**. The title's mesh and
//!   vertex programs fetch vertices themselves with typed-format loads
//!   (`tbuffer_load_format_*`): the format (8_8_8_8 unorm, 16_16 snorm,
//!   2_10_10_10 unorm, 8_8_8_8 and 16_16_16_16 uint...) is in the
//!   instruction, so the translation reads raw bytes and converts them
//!   itself. Their descriptors are built around a root SRV (stride 1, no
//!   record limit): the host binds the root SRV `t<slot>` above with the
//!   address the title sets, nothing more. The vertex index, the stride
//!   and the attribute offset are the shader's own arithmetic on data in
//!   that buffer (per-stream headers), not descriptor fields.
//! * **Buffer views in the heap** are declared by how the shader reads
//!   them: raw (ByteAddressBuffer) for dword loads and stores, atomics and
//!   typed-format loads without an index; structured with the used-resource
//!   entry's stride when indexed; typed with four 32-bit float channels for
//!   `buffer_load_format_*` and `buffer_store_format_*`. The host's view at
//!   that index must be of that kind and start at the console descriptor's
//!   base address (raw: `R32_TYPELESS` with the raw flag), whatever kind the
//!   title's view description says. Typed-format loads from heap
//!   descriptors (1,024 world compute programs, ray-tracing material
//!   resolves) read raw views this way.
//!
//! * **Texture atomics** use a scalar integer UAV. The host binds R32_UINT
//!   for 32-bit operations and R32G32_UINT for 64-bit operations. The latter
//!   require SM 6.6 atomic support on typed and descriptor-heap resources.
//!
//! Entry points: [`translate`] (container bytes as the title passes them
//! at pipeline creation → [`HostShader`]), [`emit`] (the same with the
//! earlier stages already run). The root constants of each stage must
//! cover [`HostShader::user_data_dwords`]. Stability: these types and the
//! binding scheme are what pipeline creation builds on; changes are
//! announced.
//! * **Signatures** as the console container has them (same semantics,
//!   registers and masks), so the input layout and stage linking are the
//!   title's; pixel outputs are plain 32-bit values.
//! * **Mesh shaders** ([`HwStage::Ms`], `ms_6_6`): user data and
//!   descriptors as above (the root constants visible to the mesh stage);
//!   the pipeline is a mesh pipeline (pipeline-state stream, no input
//!   layout) with the title's pixel shader. The thread group is the
//!   console's in lanes (`[numthreads]` in the DXIL), the vertex and
//!   primitive maxima its own, triangles only, no wave size required. The
//!   console numbers groups in x only: the draw path passes the title's
//!   count as `DispatchMesh(x, 1, 1)`. Per-primitive outputs (`PSG1`) are
//!   the console's, without `SV_PrimitiveID` and `SV_CullPrimitive` (the
//!   console never exports them).
//! * **Rectangle lists** ([`rect_list_gs`], `gs_6_6`): the console draws a
//!   rectangle from three vertices; the host has no such topology. A
//!   pipeline the title makes for rectangles (topology type 19) gets a
//!   geometry shader of ours between the translated vertex and pixel
//!   shaders and draws triangle lists with the title's own vertex counts.
//!   It binds nothing.

mod alike;
mod bitcode;
/// Typed buffer accesses run on the host GPU (normalized codes, d16 data).
#[cfg(test)]
mod buffer_tests;

/// The DefragHeap programs in lane pairs, run on the host GPU.
#[cfg(test)]
mod defrag_tests;
/// The particle visibility program with the split-wave hazard check (VODKA v0.7.1 port).
#[cfg(test)]
mod visibility_tests;
/// The float forms of `LARP_NVIDIA_FLOAT` against the exact forms, on the card.
#[cfg(test)]
mod float_forms_tests;
/// The native 16-bit codegen (full and safe) against the exact path, operation by operation,
/// on the card (FAVELA 16/12).
#[cfg(test)]
mod fp16_forms_tests;
/// The 16/12 batch's translator switches against their translations off (CPU and WARP).
#[cfg(test)]
mod lote_tests;
pub(crate) mod by_hash;
pub use by_hash::{code_key, cube_arrays, makeup, road_gradients, water_fallback, rules_for, shadow_pairs};
//~ ray tracing
pub use by_hash::{classifier_uint, compare_reduction, shadow_loops_open, shadow_wavewide};
//~ end
pub mod sites;
mod container;
mod counted;
#[cfg(any(feature = "host", all(test, windows)))]
pub mod host;
mod lower;
mod made;
/// The mesh programs whose meshlets can be drawn in pieces (`LARP_MESHLET_CUT`, FAVELA s28-malha32, 23/12).
pub mod meshcut;
/// The title's meshlet buffers cut into pieces, for those.
pub mod meshlets;
/// Programs lowered under the opt-in passes, validated by `dxil.dll` (CPU only).
#[cfg(all(test, windows))]
mod opt_validate;
/// What the zero guard of `v_mul_legacy_f32` costs on the card, form by form (FAVELA s27-shader, 22/12).
#[cfg(all(test, windows))]
mod guarda_bench;
/// FAVELA s28-pixel (23/12): `LARP_MASK_BY_PATH`, `LARP_PS_KILL` and `LARP_PS_HALVES`, and the
/// listing of saved programs with and without them.
#[cfg(test)]
mod pixel_mask_tests;
/// What a raw read of a row costs on the card by what it says it begins on (FAVELA s28-dicas, 22/12).
#[cfg(all(test, windows))]
mod align_bench;
/// What reading the title's heap by whole rows gives on the card (FAVELA s28-linha, 23/12).
#[cfg(all(test, windows))]
mod rows_bench;
mod own_bits;
mod rect;
mod sampler;
mod shader;
mod threading;
pub mod validator;
mod wave;

use crate::dxbc::{Container, FourCC};
use crate::native::{HwStage, NativeProgram, RootType};
use crate::{ShaderError, io, ir, resource, structure};

pub use sampler::StaticSampler;
pub use lower::{
    bvh_fences_enabled, coherent_views, heap_first_lane, heap_nonuniform_programs, host_amd, host_intel,
    host_native_fp16, host_uses_wave32, mesh_counts_exact, mesh_counts_key, set_host_amd, set_host_intel,
    mesh_counts_fold, mesh_counts_lean, MESH_COUNTS_FOLDED, MESH_COUNTS_FOLD_BACK,
    set_host_max_wave, set_host_native_fp16,
    list_word_root, promote_room_exact, promote_table_cbv, promote_table_srv, promoted_srv_fill, set_host_rdna2, user_zero, wave32_relax, with_list_word_limit,
    lane_constants_raw, promote_by_chain,
    READ_CHECK_DWORDS, READ_CHECK_ENTRIES, ReadChecked, read_check, read_check_read, read_check_sites,
    with_promotion_limit,
    lists_in_draws_only, lote, lote_counts, lote_switches, with_lote_switches, LOTE_COUNTS,
};
//~ ray tracing
pub use lower::rq_branch;
pub use lower::{mesh_fold_held, set_host_min_wave};
//~ end
pub use rect::rect_list_gs;
pub use shader::{
    BYTES_IN_HEAP, CONSTANTS_IN_HEAP, CONSTANTS_REACH, MEMORY_FAULTS, MEMORY_PAGES, PROMOTED_CBV_BASE, PROMOTED_SRV, ROOT_CBV_SPACE, SAMPLER_SPACE, SLOT_FAULTS, SLOT_MEMORY, SLOT_SHIFTS, SLOT_STRIDES,
    LIST_BLOCK_MOST, SLOT_LIST_BLOCK, SLOT_MESHLET_CUT, SLOT_STRIDES_COUNT, SLOT_TABLES, SHIFT_IN_WORD, SHIFT_IN_WORD_AT, USER_DATA_SPACE, USER_GROUP_BASE, USER_LIST_WORD, USER_MEMORY_BASE, USER_QUAD_MASK, USER_ZERO,
    USER_VIEW_ADDRESS, USER_VIEW_BIAS, VIEW_INTEGER, VIEW_SIGNED, VIEW_STRIDE_BITS, heap_view_slot, row_view_slot, set_view_heap_limit, set_view_title_limit, view_heap_limit, view_title_limit,
};
pub use shader::{LOOP_REPORT_ENTRIES, loop_report_read, loop_report_slot};

/// The loop limit without an override: 2^20.
pub const DEFAULT_LOOP_LIMIT: u32 = lower::LOOP_LIMIT;

/// The iteration count after which a translated loop is left, per lane and
/// per entry into the loop: [`DEFAULT_LOOP_LIMIT`].
///
/// With the `diagnostics` feature, `LARP_SHADER_LOOP_LIMIT` (decimal or
/// `0x` hex, at least 1) sets it instead. A loop that hits the limit in
/// every lane of a full-screen pass still runs for seconds (2^20 times a
/// 4K screen is about 10^13 iterations); a much lower limit shows whether
/// such loops are what makes a frame slow. The value is part of the
/// translation, so the shader cache must key on it (`larp-gpu`'s does).
pub fn loop_limit() -> u32 {
    static LIMIT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        if cfg!(feature = "diagnostics") {
            parse_loop_limit(std::env::var("LARP_SHADER_LOOP_LIMIT").ok().as_deref())
        } else {
            lower::LOOP_LIMIT
        }
    })
}

/// Whether a lane stopped by the iteration limit ([`loop_limit`]) says so:
/// with the `diagnostics` feature and `LARP_LOOP_REPORT` set (not `0`),
/// the back edge that stops it stores the program's hash and the loop
/// header's console offset into the host's report buffer
/// ([`loop_report_slot`], `shader::Shader::report_loop`), and the host says
/// each loop once (`larp-gpu`'s `loopreport`). So one run names every
/// program whose loop ends at the limit and not by its own test: a
/// translation that does not end (a value two host waves do not share), or
/// a count read from data the host has not got. The store changes the
/// translation, so the switch is part of the shader cache's key
/// ([`crate::SWITCHES`]); a pixel program with it writes a view, which the
/// card may run without early depth tests.
pub fn loop_report() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        cfg!(feature = "diagnostics") && std::env::var_os("LARP_LOOP_REPORT").is_some_and(|v| v != "0")
    })
}

/// Whether this process runs under Wine (ntdll exports `wine_get_version`), as `larp-gpu`'s
/// `host::on_wine` tells: the default of the translator switches measured on Windows only.
fn on_wine() -> bool {
    static WINE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WINE.get_or_init(|| {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
            // SAFETY: plain lookups in ntdll, always loaded.
            unsafe {
                let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
                !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
            }
        }
        #[cfg(not(windows))]
        {
            false
        }
    })
}

/// A translator switch that is on by default on Windows and off under Wine (vkd3d-proton):
/// `1` turns it on, `0` off, anything else (or unset) leaves the default.
fn windows_switch(name: &str) -> bool {
    match std::env::var(name).ok().as_deref().map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => !on_wine(),
    }
}

/// `LARP_LOOP_EXIT`: a loop whose back edge is a block of its own (a latch reached from one
/// branch whose other side leaves the loop) meets its iteration limit ([`loop_limit`]) in that
/// branch and leaves through the loop's own exit, as a loop whose branch goes straight back
/// already does, instead of returning from the program at the latch. That return inside each
/// loop made AMD's compiler keep the values of the whole program live through its loops
/// (CS_Gather_Classified_19: 256 VGPRs and spills, 144 without). A lane stopped by the limit
/// then goes on after the loop (a pixel lane is no longer discarded there). On by default on
/// Windows (measured on an RX 7900 XT), off under Wine (never measured under vkd3d-proton);
/// `0` / `1` say otherwise. Part of the translation: the shader cache keys on it
/// ([`crate::SWITCHES`], and its value as this host takes it). Ported from cool_fox 6becc5fc2.
pub fn loop_exit() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| windows_switch("LARP_LOOP_EXIT"))
}

/// `LARP_JOIN_EDGES`: empty edge blocks are left out of the module
/// ([`bitcode::Module::skip_empty_edges`]), so that a loop whose exits all lead to one join
/// has one exit block, as DXC's code has, not one empty block per exit, which the AMD
/// compiler joined behind per-lane flags (CS 8cb27ccf 144 -> 72 VGPRs, 57724872 96 -> 45).
/// Exact: no instruction moves. On by default on Windows (measured on an RX 7900 XT), off
/// under Wine (never measured under vkd3d-proton); `0` / `1` say otherwise. Part of the
/// translation: the shader cache keys on it ([`crate::SWITCHES`], and its value as this host
/// takes it). Ported from cool_fox 1e316adbe.
pub fn join_edges() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| windows_switch("LARP_JOIN_EDGES"))
}

/// The clean-up passes that run over a translated program before it is
/// written (`bitcode::opt`): a set of that module's pass bits. Every pass
/// is exact, so the switch is for telling a translator fault from a
/// clean-up fault, and for measuring what the clean-up is worth.
/// `LARP_SHADER_OPT`:
/// - unset: the default passes (`bitcode::opt::DEFAULT`, 127: every pass but
///   128 and 256).
/// - `0`: none (the module as the lowering made it).
/// - a number (decimal or `0x` hex): those passes; 1 dead code, 2 constants
///   and identities, 4 one instruction for one value, 8 what a branch taken
///   says about its condition, 16 one read for one place within a block,
///   32 a first-lane read of two host waves without the round that asks
///   which half has a lane (where every lane has one).
///   64 one read for one place of a buffer the program cannot change,
///   over the blocks above it. 128 loop-invariant code motion out of
///   natural loops (`LARP_LICM_CBUF` says which constant buffer rows may
///   leave a block run on some rounds), 256 a barrier left out where an
///   earlier one of its block holds its mode with nothing between them
///   (both off unless asked: `255` is the default and 128, `383` the default
///   and 256, `511` every pass of before). FAVELA: 512 the host's table reads
///   and the arithmetic of their places that sibling branches repeat, moved up
///   to the block above them, discards or not (`bitcode::opt::SIBLINGS`, off
///   unless asked: `639` the default and 512, `1023` every pass over the module).
///   FAVELA (22/12, off unless asked): 16384 a float class test of a constant mask
///   as one comparison (`bitcode::opt::CLASS`).
///
/// Part of the translation: the shader cache keys on it (`larp-gpu`'s
/// does).
pub fn shader_opt() -> u32 {
    #[cfg(test)]
    if let Some(passes) = TEST_SHADER_OPT.with(std::cell::Cell::get) {
        return passes & bitcode::opt::ALL;
    }
    static PASSES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *PASSES.get_or_init(|| parse_shader_opt(std::env::var("LARP_SHADER_OPT").ok().as_deref()))
}

// The test-only override of `shader_opt` (`TEST_SHADER_OPT`, its use above,
// `with_shader_opt`): after Darner crates/darner-shader/src/emit/mod.rs:972-999
// (GPL-3.0-or-later; mirror commit 6b36cf8534a5, 2026-12-08). Darner is a modified
// version of earlier GPL-3.0-or-later work; its authors are named in its CREDITS.md.
// Licensed under GPL-3.0-or-later (see LICENSE).
#[cfg(test)]
thread_local! {
    static TEST_SHADER_OPT: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with `shader_opt()` overridden to `passes` on the current thread
/// (tests only; restores the previous override on unwind).
#[cfg(test)]
pub(crate) fn with_shader_opt<R>(passes: u32, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<u32>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_SHADER_OPT.with(|c| c.set(self.0));
        }
    }
    let prev = TEST_SHADER_OPT.with(|c| c.replace(Some(passes)));
    let _guard = Reset(prev);
    f()
}

/// `LARP_SHADER_OPT`'s value; the default passes when it is unset or
/// unreadable.
fn parse_shader_opt(value: Option<&str>) -> u32 {
    shader_opt_asked(value).map_or(bitcode::opt::DEFAULT, |n| n & bitcode::opt::ALL)
}

/// The number `LARP_SHADER_OPT` gives, whatever its bits.
fn shader_opt_asked(value: Option<&str>) -> Option<u32> {
    let v = value?.trim();
    match v.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => v.parse().ok(),
    }
}

/// The bits of `LARP_SHADER_OPT`'s value that are none of its passes, which [`shader_opt`] leaves
/// out.
fn shader_opt_left_out(value: Option<&str>) -> u32 {
    shader_opt_asked(value).map_or(0, |n| n & !bitcode::opt::ALL)
}

/// What the environment asks of the translator by a name it takes no more (FAVELA, 23/12,
/// s28-guardas), for the log to say: the bits of `LARP_SHADER_OPT` that are none of its passes, and
/// whether `LARP_LEGACY_AFTER` is asked for ([`ZeroRule`] has what it did). Nothing here changes a
/// translation.
pub fn asked_in_vain() -> (u32, bool) {
    let var = |name: &str| std::env::var(name).ok();
    let after = var("LARP_LEGACY_AFTER").is_some_and(|v| !matches!(v.trim(), "" | "0"));
    (shader_opt_left_out(var("LARP_SHADER_OPT").as_deref()), after)
}

/// What the opt-in passes did since the process started, in the translations
/// made in this run (one served from the disk cache runs no pass): loads of
/// the counters, never reset. Counts of moves, drops and proofs made, not of
/// distinct instructions, loops or programs: an instruction moved out of an
/// inner loop and then out of the outer one counts twice, and a program whose
/// registers are tracked more than once (a re-formed or wave-wide one) counts
/// its proofs each time. By index: 0 moves loop-invariant code motion made
/// (each, whatever its reason; `LARP_SHADER_OPT` 128), 1 preheaders it made on
/// a conditional entry edge, 2 integer divisions by a constant and 3 constant
/// buffer rows it moved out of a block run on some rounds (`LARP_LICM_CBUF`),
/// 4 descriptor handles it so moved (`LARP_LICM_CBUF=3`), 5 barriers left out
/// (`LARP_SHADER_OPT` 256), 6 proofs that a waterfall loop over an M0 register
/// index runs once per lane (`LARP_MOVREL_WATERFALL=1`).
pub fn opt_hits() -> [u64; 7] {
    let [moved, splits, divs, rows, handles, barriers] = bitcode::opt::hits();
    [moved, splits, divs, rows, handles, barriers, resource::movrel_proven()]
}

/// AMD RDNA native float lowering bits (`LARP_RDNA_FLOAT`; all on AMD by default, 0 on other GPUs;
/// on a 32-lane host such as NVIDIA only when `LARP_RDNA_FLOAT` asks for them).
pub mod rdna {
    /// `v_max_f32` / `v_min_f32`: emit single `FMax`/`FMin` without `-0.0` fixup.
    pub const MAX_MIN: u32 = 1;
    /// `v_mul_legacy_f32` / `v_mad_legacy_f32`: elide zero-check when operands are provably finite or non-zero.
    pub const LEGACY: u32 = 2;
    /// `v_med3_f32` between two ordered finite constants: emit `FMin(FMax(v, lo), hi)`.
    pub const MED3: u32 = 4;
    /// `v_fract_f32`: emit single `Frc` without `< 1.0` clamp.
    pub const FRACT: u32 = 8;
    /// `v_mad_f32` / `v_mac_f32` / `v_madak_f32` / `v_madmk_f32`: emit single `dx.op.tertiary.f32(FMad)`.
    pub const FMAD: u32 = 16;
    /// `v_sin_f32` / `v_cos_f32`: streamlined RDNA turns trig (opt-in only via `LARP_RDNA_FLOAT`).
    pub const TRIG: u32 = 32;
    /// `v_mul_legacy_f32` / `v_mad_legacy_f32`: taint-based guard elision (opt-in only via `LARP_RDNA_FLOAT`).
    pub const LEGACY_FAST: u32 = 64;
    /// With [`LEGACY`]: the legacy product keeps the console's zero. It is +0 exactly where
    /// a factor is 0, asked of the factors: a plain product only where neither factor can
    /// be 0 (0 times -1 is -0 plain, +0 on the console), and one comparison where one of
    /// them cannot. Not one of [`ALL`]; part of [`NVIDIA`].
    ///
    /// FAVELA: after ReVIctory `victory-shader/src/emit/mod.rs` (`rdna::ZERO_SIGN`) and
    /// `lower/operands.rs` (`legacy_mul`), GPL-3.0-or-later, themselves from Lesloo/longroad
    /// 630bdb4 and HUAXIANs/VIctory-RTX 7ef45ba4.
    pub const ZERO_SIGN: u32 = 128;
    /// Safe default mask on AMD: exact RDNA lowering + `FMad` fusion.
    pub const ALL: u32 = MAX_MIN | LEGACY | MED3 | FRACT | FMAD;
    /// The forms `LARP_NVIDIA_FLOAT=1` writes on a host of 32-lane waves ([`super::nvidia_float`]):
    /// never [`FRACT`] (hosts whose `Frc` gives 1.0) and not [`FMAD`] (the console's
    /// `v_mad_f32` is not fused, the host's `FMad` may be).
    pub const NVIDIA: u32 = MAX_MIN | LEGACY | MED3 | ZERO_SIGN;
    /// Full mask including opt-in experimental bits.
    pub const MASK: u32 = ALL | TRIG | LEGACY_FAST | ZERO_SIGN;
}

/// `LARP_NVIDIA_FLOAT=1` (off unless set; FAVELA, 09/12/2026): on a host of 32-lane waves that
/// is not AMD (NVIDIA), [`rdna_float`] is [`rdna::NVIDIA`] where `LARP_RDNA_FLOAT` does not say
/// otherwise. It changes every translation: the shader cache keys on [`rdna_float`]
/// (`larp-gpu`'s `shader_cache.rs`), so a cache made without it is not read with it.
///
/// After ReVIctory's `VICTORY_HOST_FLOAT` (`victory-shader/src/emit/mod.rs`, GPL-3.0-or-later).
/// The forms' bits against the exact forms' on the card: `float_forms_tests`.
pub fn nvidia_float() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse_nvidia_float(std::env::var("LARP_NVIDIA_FLOAT").ok().as_deref()))
}

/// `LARP_NVIDIA_FLOAT`'s value: on only for `1`. Pure, for testing.
fn parse_nvidia_float(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// `LARP_LEGACY_Z` (FAVELA, 13/12/2026; off unless set): the console's legacy product
/// (`v_mul_legacy_f32`, `v_mad_legacy_f32`: 0 times anything is +0) written as the plain
/// product plus +0.0 (`fmul` then `fadd` with no fast-math flag, which the driver fuses into one
/// FFMA) where both factors are taken to be finite, instead of two comparisons, an `or` and a
/// `select` around the product. Of two finite factors, a zero one gives a zero product of
/// either sign, and adding +0.0 makes it +0, as the console gives; any other product is left as
/// it is by the addition. Which factors count as finite:
/// - `1`: those [`bitcode::Module::is_provably_finite_f32`] bounds (the same proof as the
///   finite non-negative case before it). Exact, but for one sign: a product of two non-zero
///   factors that underflows to -0 becomes +0 where the driver does not fuse the two.
/// - `2`: those [`bitcode::Module::may_be_nonfinite_tex`] clears: as `3`, with every texture
///   read (`sample*`, `textureLoad`) counted as possibly infinite or no number. Approximate.
/// - `3`: those [`bitcode::Module::may_be_nonfinite`] clears (the risk heuristic of
///   `LEGACY_FAST`: every buffer, constant and interpolant read counts as finite, and a sum or
///   product of finite values too, overflow aside). Approximate: an infinity or a NaN read
///   from memory, times 0, gives a NaN where the console gives 0.
/// - unset, `0` or anything else: off (the translator's proof line in `larp-gpu` says which).
///
/// It changes every translation that has a legacy product: part of [`crate::SWITCHES`].
/// The forms' bits against the exact forms' on the card: `float_forms_tests`.
pub fn legacy_z() -> u8 {
    #[cfg(test)]
    if let Some(z) = LEGACY_Z_FOR_TEST.get() {
        return z;
    }
    static Z: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *Z.get_or_init(|| parse_legacy_z(std::env::var("LARP_LEGACY_Z").ok().as_deref()).unwrap_or(0))
}

/// `LARP_LEGACY_Z`'s value: `0` unset or empty, `1` to `3` as given; `None` for anything
/// else (taken as off). Pure, for testing.
fn parse_legacy_z(value: Option<&str>) -> Option<u8> {
    match value.map(str::trim) {
        None | Some("") | Some("0") => Some(0),
        Some("1") => Some(1),
        Some("2") => Some(2),
        Some("3") => Some(3),
        Some(_) => None,
    }
}

#[cfg(test)]
thread_local! {
    /// See [`with_legacy_z`].
    static LEGACY_Z_FOR_TEST: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`legacy_z`] giving `z` on this thread, whatever the environment (the tests
/// of the forms' bits).
#[cfg(test)]
pub(crate) fn with_legacy_z<R>(z: u8, f: impl FnOnce() -> R) -> R {
    let before = LEGACY_Z_FOR_TEST.replace(Some(z));
    let r = f();
    LEGACY_Z_FOR_TEST.set(before);
    r
}

/// FAVELA (16/12, fa-luz-compute): the programs of the light and temporal compute family
/// (`muse/relatorios/fa-luz-compute-fase1-2026-12-16.md`) that `LARP_LEGACY_KPOS=familia` names:
/// FinalGather 2dc364df and 940c2635, ScreenProbes_TemporalResolve 34fb51b8, Gather_Classified
/// 8a7b6807, c7feccae and bc6ca78d, TemporalResolve2 71883e40, TemporalResolve c89f7bd3 and
/// 34992f2b, GenerateMaterialMasks f0c91b4d.
pub const LEGACY_KPOS_FAMILY: &[u64] = &[
    0x2dc3_64df_5d32_78b8,
    0x940c_2635_dc13_12f4,
    0x34fb_51b8_a031_2e82,
    0x8a7b_6807_6089_f7a8,
    0xc7fe_ccae_4e01_e454,
    0xbc6c_a78d_5425_c179,
    0x7188_3e40_620a_567a,
    0xc89f_7bd3_8af4_f529,
    0x3499_2f2b_65a7_89a5,
    0xf0c9_1b4d_2578_f5bf,
];

/// `LARP_LEGACY_KPOS`'s reading: off, every program, or the programs listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyKpos {
    Off,
    All,
    Programs(Vec<u64>),
}

/// `LARP_LEGACY_KPOS`'s value: program hashes (16 hex digits, separated by commas, spaces or
/// semicolons), `familia` for [`LEGACY_KPOS_FAMILY`], `todos` (or `all`) for every program.
/// Unreadable entries are left out. Unset, empty or nothing readable: off. Pure, for testing.
fn parse_legacy_kpos(value: Option<&str>) -> LegacyKpos {
    let mut out = Vec::new();
    for item in value.unwrap_or("").split([',', ';', ' ', '\t']).map(str::trim).filter(|s| !s.is_empty()) {
        if item.eq_ignore_ascii_case("todos") || item.eq_ignore_ascii_case("all") {
            return LegacyKpos::All;
        } else if item.eq_ignore_ascii_case("familia") || item.eq_ignore_ascii_case("family") {
            out.extend_from_slice(LEGACY_KPOS_FAMILY);
        } else if let Ok(h) = u64::from_str_radix(item.trim_start_matches("0x").trim_start_matches('#'), 16) {
            out.push(h);
        }
    }
    out.sort_unstable();
    out.dedup();
    if out.is_empty() { LegacyKpos::Off } else { LegacyKpos::Programs(out) }
}

/// `LARP_LEGACY_KPOS` (FAVELA, 16/12/2026; off unless set): the console's legacy product
/// (`v_mul_legacy_f32`, `v_mad_legacy_f32`: 0 times anything is +0) of a factor that is a
/// constant, finite, normal and positive `k`, and any other factor `x`, written as
/// `k * (x + 0.0)` (an `fadd` then an `fmul`, no fast-math flag) instead of a comparison of `x`
/// with 0, the product and a `select`. Exact to the bit, whatever `x` is and whether or not the
/// driver fuses anything (an addition before a product cannot become one multiply-add):
/// - `x` = ±0 (or a denormal the host flushes): `x + 0.0` is +0, and `k * +0` is +0, as the
///   console gives;
/// - any other `x` (an infinity, a NaN and a denormal the host keeps included): `x + 0.0` is
///   `x` itself, so the product is the plain `k * x`, as the console gives where no factor is 0
///   (the sign of an underflow included: it is the same product).
///
/// A negative constant is left out (`k * +0` would be -0). The comparison of the base and the
/// addition flush a denormal alike (the same denormal mode of the program).
pub fn legacy_kpos() -> &'static LegacyKpos {
    #[cfg(test)]
    if let Some(k) = LEGACY_KPOS_FOR_TEST.with(|c| c.borrow().clone()) {
        return Box::leak(Box::new(k));
    }
    static K: std::sync::OnceLock<LegacyKpos> = std::sync::OnceLock::new();
    K.get_or_init(|| parse_legacy_kpos(std::env::var("LARP_LEGACY_KPOS").ok().as_deref()))
}

/// Whether [`legacy_kpos`] is on for the program `hash`. 0 (no program entered) is in no list.
pub fn legacy_kpos_for(hash: u64) -> bool {
    legacy_kpos_in(legacy_kpos(), hash)
}

fn legacy_kpos_in(k: &LegacyKpos, hash: u64) -> bool {
    match k {
        LegacyKpos::Off => false,
        LegacyKpos::All => true,
        LegacyKpos::Programs(list) => hash != 0 && list.binary_search(&hash).is_ok(),
    }
}

#[cfg(test)]
thread_local! {
    /// See [`with_legacy_kpos`].
    static LEGACY_KPOS_FOR_TEST: std::cell::RefCell<Option<LegacyKpos>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` with [`legacy_kpos`] giving `k` on this thread, whatever the environment.
#[cfg(test)]
pub(crate) fn with_legacy_kpos<R>(k: LegacyKpos, f: impl FnOnce() -> R) -> R {
    let before = LEGACY_KPOS_FOR_TEST.with(|c| c.replace(Some(k)));
    let r = f();
    LEGACY_KPOS_FOR_TEST.with(|c| c.replace(before));
    r
}

#[cfg(test)]
mod legacy_kpos_tests {
    use super::*;

    #[test]
    fn the_switch_reads_hashes_the_family_and_all() {
        assert_eq!(parse_legacy_kpos(None), LegacyKpos::Off);
        assert_eq!(parse_legacy_kpos(Some("")), LegacyKpos::Off);
        assert_eq!(parse_legacy_kpos(Some(" ,; x")), LegacyKpos::Off);
        assert_eq!(parse_legacy_kpos(Some("todos")), LegacyKpos::All);
        assert_eq!(parse_legacy_kpos(Some("2dc364df5d3278b8, ALL")), LegacyKpos::All);
        let mut fam = LEGACY_KPOS_FAMILY.to_vec();
        fam.sort_unstable();
        assert_eq!(parse_legacy_kpos(Some("familia")), LegacyKpos::Programs(fam.clone()));
        assert_eq!(parse_legacy_kpos(Some("FAMILY;#2dc364df5d3278b8")), LegacyKpos::Programs(fam));
        assert_eq!(parse_legacy_kpos(Some("0xc89f7bd38af4f529")), LegacyKpos::Programs(vec![0xc89f_7bd3_8af4_f529]));
        assert!(crate::SWITCHES.contains(&"LARP_LEGACY_KPOS"));
    }

    #[test]
    fn only_listed_programs_and_never_hash_zero() {
        let k = parse_legacy_kpos(Some("familia"));
        assert!(legacy_kpos_in(&k, 0x2dc3_64df_5d32_78b8));
        assert!(!legacy_kpos_in(&k, 0x2af1_5279_e972_b948));
        assert!(!legacy_kpos_in(&k, 0));
        assert!(legacy_kpos_in(&LegacyKpos::All, 0));
        assert!(!legacy_kpos_in(&LegacyKpos::Off, 0x2dc3_64df_5d32_78b8));
    }

    /// The form against the console's rule on the CPU (IEEE, no flush: a denormal is not 0 in
    /// the comparison and is kept by the addition, the host's two ways being alike), for every
    /// hard value and a sweep of bit patterns, for constants from the least normal to the
    /// greatest finite.
    #[test]
    fn the_form_is_the_legacy_product_bit_for_bit() {
        let legacy = |k: f32, x: f32| -> u32 { if k == 0.0 || x == 0.0 { 0 } else { (k * x).to_bits() } };
        let form = |k: f32, x: f32| -> u32 { (k * (x + 0.0)).to_bits() };
        let same = |a: u32, b: u32| a == b || (f32::from_bits(a).is_nan() && f32::from_bits(b).is_nan());
        let ks = [f32::MIN_POSITIVE, 1e-30, 0.5, 1.0, 255.0, 0.30103, 1e30, f32::MAX];
        let mut xs: Vec<u32> = vec![
            0, 0x8000_0000, 1, 0x8000_0001, 0x007F_FFFF, 0x807F_FFFF, 0x0080_0000, 0x8080_0000,
            0x7F80_0000, 0xFF80_0000, 0x7FC0_0000, 0xFFC0_0000, 0x7F80_0001, 0x7F7F_FFFF, 0xFF7F_FFFF,
            1.0f32.to_bits(), (-1.0f32).to_bits(), 1e-30f32.to_bits(), (-1e-30f32).to_bits(),
        ];
        let mut s: u32 = 0x9E37_79B9;
        for _ in 0..200_000 {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            xs.push(s);
        }
        for &k in &ks {
            assert!(k > 0.0 && k.is_normal());
            for &x in &xs {
                let x = f32::from_bits(x);
                assert!(same(form(k, x), legacy(k, x)), "k {k:e}, x {:#010x}", x.to_bits());
                // (`lower`: where `x` has no sign bit or is never zero, the plain `k * x` is
                // written instead, with no `+ 0.0`; it must be the legacy product too.)
                if x.is_sign_positive() || x != 0.0 {
                    assert!(same((k * x).to_bits(), legacy(k, x)), "plain k {k:e}, x {:#010x}", x.to_bits());
                }
            }
        }
        // A negative constant is not covered: `k * +0` is -0 where the console gives +0.
        assert_ne!(form(-1.0, -0.0), legacy(-1.0, -0.0));
    }
}

/// `LARP_XCHG_BANKS` (FAVELA, 13/12/2026; off unless `1`): a console wave64 program run as two
/// host waves of 32 that exchange values through group memory (`lower::Lower::exchange_halves`
/// and the lane read through it) writes its exchanges into two banks of dwords instead of one,
/// so that most exchanges need one group barrier instead of two: the barrier after the reads
/// goes where every way from those reads to the next write of the same bank passes another
/// group barrier, which the next exchange of the other bank always brings
/// ([`bitcode::banks`]). Which exchange takes which bank, and which keeps its second barrier,
/// is decided over the whole program once it is lowered. Exact: no read of a bank can meet a
/// later write of it without a barrier between them.
///
/// It changes every translation with such an exchange: part of [`crate::SWITCHES`].
pub fn xchg_banks() -> bool {
    #[cfg(test)]
    if let Some(on) = XCHG_BANKS_FOR_TEST.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse_xchg_banks(std::env::var("LARP_XCHG_BANKS").ok().as_deref()))
}

/// `LARP_XCHG_BANKS`'s value: on for `1` alone. Pure, for testing.
fn parse_xchg_banks(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

#[cfg(test)]
thread_local! {
    /// See [`with_xchg_banks`].
    static XCHG_BANKS_FOR_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`xchg_banks`] giving `on` on this thread, whatever the environment.
#[cfg(test)]
pub(crate) fn with_xchg_banks<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let before = XCHG_BANKS_FOR_TEST.replace(Some(on));
    let r = f();
    XCHG_BANKS_FOR_TEST.set(before);
    r
}

/// [`rdna_float`] of a host: `amd`, `wave32` (its waves are of 32 lanes), `LARP_RDNA_FLOAT`
/// read (`given`) and [`nvidia_float`]. Pure, for testing.
fn rdna_float_of(amd: bool, wave32: bool, given: Option<u32>, nvidia: bool) -> u32 {
    if !amd && !wave32 {
        return 0;
    }
    match given {
        Some(n) => n & rdna::MASK,
        None if amd => rdna::ALL,
        None if nvidia => rdna::NVIDIA,
        None => 0,
    }
}

#[cfg(test)]
thread_local! {
    /// See [`with_rdna_float`].
    static RDNA_FLOAT_FOR_TEST: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`rdna_float`] giving `mask` on this thread, whatever the host and the
/// environment (the tests of the forms' bits).
#[cfg(test)]
pub(crate) fn with_rdna_float<R>(mask: u32, f: impl FnOnce() -> R) -> R {
    let before = RDNA_FLOAT_FOR_TEST.replace(Some(mask));
    let r = f();
    RDNA_FLOAT_FOR_TEST.set(before);
    r
}

/// AMD RDNA native float lowering mask (`LARP_RDNA_FLOAT`, default `rdna::ALL` on AMD, `0` elsewhere).
///
/// FAVELA (adapted from larpcity 2502e452, `LARP_HOST_FLOAT`, GPL-3.0-or-later): on a host of
/// 32-lane waves (NVIDIA) the same forms are opt-in through `LARP_RDNA_FLOAT` (unset: `0`, the
/// exact forms). Their float bits can differ from the console's (the sign of a zero in
/// `max`/`min`, a NaN through `med3`): compare a capture on against off before making it a default.
/// The mask is part of the translation cache key (`shader_cache.rs`).
pub fn rdna_float() -> u32 {
    #[cfg(test)]
    if let Some(mask) = RDNA_FLOAT_FOR_TEST.get() {
        return mask;
    }
    let amd = lower::host_amd();
    let wave32 = lower::host_runs_wave32();
    if !amd && !wave32 {
        return 0;
    }
    static OVERRIDE: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    let ov = *OVERRIDE.get_or_init(|| {
        std::env::var("LARP_RDNA_FLOAT").ok().and_then(|v| {
            let v = v.trim();
            match v.strip_prefix("0x") {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => v.parse().ok(),
            }
        })
    });
    // (`LARP_NVIDIA_FLOAT=1`: the forms kept to the bit on a 32-lane host, [`rdna::NVIDIA`].)
    rdna_float_of(amd, wave32, ov, !amd && nvidia_float())
}

/// Per-instruction LLVM 3.7 fast-math flags for general FP32/FP16 ALU (`LARP_FAST_MATH`):
/// - `0`: off (strict IEEE 754)
/// - `1` / `2` (default on AMD): `0x18` (`nsz | arcp` — turns `v_rcp_f32` into 1 hardware reciprocal
///   and eliminates `-0.0` overhead while strictly preserving NaN and Inf)
/// - `3` / `fast`: `0x1F` (full fast-math, opt-in only)
/// Strict ops (`intersect`, `v_div_*`, un-elided `legacy_mul`) always stay at `flags = 0`.
pub fn fast_math() -> u8 {
    static OVERRIDE: std::sync::OnceLock<Option<u8>> = std::sync::OnceLock::new();
    let ov = *OVERRIDE.get_or_init(|| {
        match std::env::var("LARP_FAST_MATH").ok().as_deref().map(str::trim) {
            Some("0") | Some("off") => Some(0),
            Some("1") | Some("2") => Some(0x18),
            Some("3") | Some("fast") => Some(0x1F),
            _ => None,
        }
    });
    ov.unwrap_or_else(|| if lower::host_amd() { 0x18 } else { 0 })
}

/// Whether to use the 43-instruction software nearest-even f32->f16 conversion (`LARP_F16_NEAREST=1`)
/// instead of hardware 1-instruction `dx.op.legacyF32ToF16` / SM 6.2 `fptrunc` (default: false).
/// What `LARP_FMA_SPLIT` gives (skuza-oss/vodka #1225): `"tiled shadows"` (unset), `"all"`
/// or `"off"`, for the proof line of the translator's switches.
pub fn fma_split_mode() -> &'static str {
    match lower::fma_split() {
        0 => "off",
        1 => "tiled shadows",
        _ => "all",
    }
}

/// Whether `LARP_FOG_TILE_BOUNDS` is on (larpcity/larp #2998 via vodka #1225).
pub fn fog_tile_bounds() -> bool {
    by_hash::fog_tile_bounds()
}

/// Whether `LARP_DECAL_CB` is on (FAVELA): the two scalarized projected-decal programs in the
/// console's branches before the forms without early-outs or skips (`by_hash`).
pub fn decal_cb() -> bool {
    by_hash::decal_cb()
}

/// Whether `LARP_WATER_RESOLVE` is on (skuza-oss/vodka #533, Nerr/larp-nerr f73e22b): the water
/// reflections' temporal resolve at full resolution, in its program (`by_hash`) and its dispatch
/// (`larp-gpu` `draw.rs`).
pub fn water_resolve() -> bool {
    by_hash::water_resolve()
}

//~ ray tracing
/// Whether `LARP_GI_ULTRA_CACHE` is on: the reflections' temporal resolves with a cache of texels
/// that fits a trace at the screen's resolution (`by_hash/gi_ultra_cache.rs`).
pub fn gi_ultra_cache() -> bool {
    by_hash::gi_ultra_cache()
}

/// Whether `LARP_GI_ULTRA_FILTER` is on: the reflections' spatial filters write each pixel from
/// its own texel also at the screen's resolution (`by_hash/gi_ultra_filter.rs`).
pub fn gi_ultra_filter() -> bool {
    by_hash::gi_ultra_filter()
}

pub use by_hash::UltraTiles;

/// What `LARP_GI_ULTRA_TILES` has on: the reflections' spatial filters run over every tile, each at
/// its own place, also at the screen's resolution (`by_hash/gi_ultra_filter.rs`).
pub fn gi_ultra_tiles() -> UltraTiles {
    by_hash::gi_ultra_tiles()
}

/// What `LARP_GI_ULTRA_TILES` was set to, where it asks for something and nothing of it is on.
pub fn gi_ultra_tiles_refused() -> Option<String> {
    by_hash::gi_ultra_tiles_refused()
}

pub use by_hash::Prefilter;

/// What `LARP_GI_ULTRA_PREFILTER` makes of the program that filters a light probe's radiance
/// (`by_hash/gi_ultra_prefilter.rs`).
pub fn gi_ultra_prefilter() -> Prefilter {
    by_hash::gi_ultra_prefilter()
}

/// Whether `LARP_LIGHT_ATLAS_GROUPS` is on: the particle light atlas' dispatches in rows of at
/// most 32,768 groups (`by_hash/light_atlas_groups.rs`).
pub fn light_atlas_groups() -> bool {
    by_hash::light_atlas_groups()
}

//~ end
pub fn f16_nearest() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_F16_NEAREST")
            .ok()
            .as_deref()
            .map(str::trim)
            .is_some_and(|v| v == "1")
    })
}

/// Whether to emit SM 6.2 native 16-bit `half` DXIL operations for FP16 scalar, packed (`v_pk_*_f16`),
/// mixed FMA, and `d16` loads (`LARP_NATIVE_FP16=1`; opt-in, requires `Native16BitShaderOpsSupported`,
/// disabled when `LARP_F16_NEAREST=1`).
pub fn native_fp16() -> bool {
    if f16_nearest() || !lower::host_native_fp16() {
        return false;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_NATIVE_FP16")
            .ok()
            .as_deref()
            .map(str::trim)
            .is_some_and(|v| v == "1")
    })
}

/// FAVELA (16/12): the programs measured and checked with native 16-bit codegen on their own
/// (`muse/relatorios/fp16-nativo-abba-2026-12-16.md`): the pixel program 4a399c41 (its float16
/// arithmetic emulated costs 67 % of its time on NVIDIA) and the compute 71883e40
/// (TemporalResolve2). What `LARP_NATIVE_FP16_PROGRAMS=padrao` names.
pub const NATIVE_FP16_VETTED: &[u64] = &[0x4a39_9c41_7a23_9bc8, 0x7188_3e40_620a_567a];

/// FAVELA fa-gi (16/12): the GI programs whose 16-bit work is all exact in the safe form
/// (`LARP_NATIVE_FP16_SAFE`; only `v_cvt_f16_f32` of clamped values and `v_fma_mix_f32`, under
/// MODE's round to nearest even): 17e73620 (ScreenProbes PrefilterRadianceMips, 139 narrowings
/// by bits) and 0a5d4f90 (IntegrateIrradianceSH, 390). What `LARP_NATIVE_FP16_PROGRAMS=gi`
/// names (`muse/relatorios/fa-gi-2026-12-16.md`).
pub const NATIVE_FP16_GI: &[u64] = &[0x17e7_3620_4a05_a105, 0x0a5d_4f90_47b3_dce4];

/// `LARP_NATIVE_FP16_PROGRAMS`'s value: program hashes (the 16 hex digits a program is known by,
/// `by_hash::hash`), separated by commas, spaces or semicolons; `padrao` (or `default`) stands for
/// [`NATIVE_FP16_VETTED`], `gi` for [`NATIVE_FP16_GI`]. Unreadable entries are left out. Empty, `0`,
/// `off`, `nenhum` or `none`: none. FAVELA (16/12, build de teste do dono): unset is `padrao`
/// ([`native_fp16_programs`]).
fn parse_native_fp16_programs(value: Option<&str>) -> Vec<u64> {
    let mut out = Vec::new();
    for item in value.unwrap_or("").split([',', ';', ' ', '\t']).map(str::trim).filter(|s| !s.is_empty()) {
        if ["0", "off", "nenhum", "none"].iter().any(|w| item.eq_ignore_ascii_case(w)) {
            continue;
        }
        if item.eq_ignore_ascii_case("padrao") || item.eq_ignore_ascii_case("default") {
            out.extend_from_slice(NATIVE_FP16_VETTED);
        } else if item.eq_ignore_ascii_case("gi") {
            out.extend_from_slice(NATIVE_FP16_GI);
        } else if let Ok(h) = u64::from_str_radix(item.trim_start_matches("0x").trim_start_matches('#'), 16) {
            out.push(h);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The programs whose translation emits native 16-bit `half` operations when the global
/// [`native_fp16`] is off (`LARP_NATIVE_FP16_PROGRAMS`, opt-in, empty by default). The global
/// switch changes the image of at least one interface program (the "Space" key prompt of the
/// title screen), so the native forms go only where a program was measured and checked.
pub fn native_fp16_programs() -> &'static [u64] {
    #[cfg(test)]
    if let Some(list) = TEST_NATIVE_FP16_PROGRAMS.with(std::cell::Cell::get) {
        return list;
    }
    static LIST: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
    // FAVELA (16/12, build de teste do dono): on by default, the vetted list (measured −1.27 ms,
    // frame 512 byte for byte the same); `LARP_NATIVE_FP16_PROGRAMS=0` turns it off.
    LIST.get_or_init(|| parse_native_fp16_programs(Some(std::env::var("LARP_NATIVE_FP16_PROGRAMS").ok().as_deref().unwrap_or("padrao"))))
}

#[cfg(test)]
thread_local! {
    /// [`native_fp16_programs`] for the tests of this thread.
    pub(crate) static TEST_NATIVE_FP16_PROGRAMS: std::cell::Cell<Option<&'static [u64]>> = const { std::cell::Cell::new(None) };
}

/// Whether native 16-bit codegen is on for the program `hash`: on a host that offers it and
/// without `LARP_F16_NEAREST=1`, every program with `LARP_NATIVE_FP16=1`, else the programs of
/// `LARP_NATIVE_FP16_PROGRAMS`. 0 (no program entered) is never in the list.
pub fn native_fp16_for(hash: u64) -> bool {
    native_fp16_in(hash, native_fp16(), native_fp16_programs(), !f16_nearest() && lower::host_native_fp16())
}

/// [`native_fp16_for`] with its inputs given (`global`: [`native_fp16`]; `host`: whether the host
/// and `LARP_F16_NEAREST` allow native forms at all).
fn native_fp16_in(hash: u64, global: bool, list: &[u64], host: bool) -> bool {
    host && (global || (hash != 0 && list.binary_search(&hash).is_ok()))
}

/// FAVELA (16/12): the safe form of the native 16-bit codegen (`LARP_NATIVE_FP16_SAFE=1`, off by
/// default; it changes nothing where [`native_fp16_for`] is off). Native `half` stays only where
/// its result is the exact path's by construction: add, subtract, multiply, min/max, clamp,
/// compares, trunc/floor/ceil/rndne, and the conversions (`fpext` is exact; `fptrunc` rounds to
/// nearest even, as the exact path's narrowing does). What rounds otherwise goes the exact
/// path's way, in f32 and narrowed once (now by `fptrunc`): the fused multiply-adds (`FMad`, op
/// 46, which the driver may fuse or not), `v_rcp_f16` (a `half` division, the driver's
/// precision), sqrt/rsq/log/exp, an output modifier (`omod` after a `half` rounding is a second
/// rounding in the subnormal range), every arithmetic operation under MODE's round toward zero,
/// and d16 buffer loads through an integer view (the native form took them as floats).
pub fn native_fp16_safe() -> bool {
    if let Some(on) = NATIVE_FP16_SAFE_OVERRIDE.with(std::cell::Cell::get) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_NATIVE_FP16_SAFE")
            .ok()
            .as_deref()
            .map(str::trim)
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true"))
    })
}

thread_local! {
    /// [`native_fp16_safe`] for the translations of this thread ([`with_native_fp16_safe`]).
    static NATIVE_FP16_SAFE_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`native_fp16_safe`] set to `on` on this thread (tests and the differential
/// proof, which translate both sides in one process).
pub fn with_native_fp16_safe<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let old = NATIVE_FP16_SAFE_OVERRIDE.with(|c| c.replace(Some(on)));
    let r = f();
    NATIVE_FP16_SAFE_OVERRIDE.with(|c| c.set(old));
    r
}

/// FAVELA (22/12, pilha): with the safe form on, whether the programs `LARP_NATIVE_FP16_PROGRAMS`
/// lists keep the full form they are translated in without it (`LARP_NATIVE_FP16_LISTED_FULL=1`,
/// off by default; nothing without `LARP_NATIVE_FP16_SAFE=1`). The listed programs were measured
/// and checked in the full form; `LARP_NATIVE_FP16=1` with the safe form, meant for all the others,
/// took them out of it: more instructions than today's, and not today's results.
pub fn native_fp16_listed_full() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_NATIVE_FP16_LISTED_FULL.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse_native_fp16_listed_full(std::env::var("LARP_NATIVE_FP16_LISTED_FULL").ok().as_deref()))
}

/// `LARP_NATIVE_FP16_LISTED_FULL`'s value, read as `LARP_NATIVE_FP16_SAFE`'s is. Pure, for testing.
fn parse_native_fp16_listed_full(value: Option<&str>) -> bool {
    value.map(str::trim).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true"))
}

#[cfg(test)]
thread_local! {
    /// [`native_fp16_listed_full`] for the tests of this thread.
    pub(crate) static TEST_NATIVE_FP16_LISTED_FULL: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether the program `hash` takes the safe form of the native 16-bit codegen: every program
/// with [`native_fp16_safe`], but those listed with [`native_fp16_listed_full`].
pub fn native_fp16_safe_for(hash: u64) -> bool {
    native_fp16_safe_in(hash, native_fp16_safe(), native_fp16_listed_full(), native_fp16_programs())
}

/// [`native_fp16_safe_for`] with its inputs given. 0 (no program entered) is never in the list.
fn native_fp16_safe_in(hash: u64, safe: bool, listed_full: bool, list: &[u64]) -> bool {
    safe && !(listed_full && hash != 0 && list.binary_search(&hash).is_ok())
}

#[cfg(test)]
mod native_fp16_programs_tests {
    use super::*;

    #[test]
    fn the_list_reads_hashes_and_the_vetted_name() {
        assert!(parse_native_fp16_programs(None).is_empty());
        assert!(parse_native_fp16_programs(Some("")).is_empty());
        assert!(parse_native_fp16_programs(Some(" , ;")).is_empty());
        let mut vetted = NATIVE_FP16_VETTED.to_vec();
        vetted.sort_unstable();
        assert_eq!(parse_native_fp16_programs(Some("padrao")), vetted);
        assert_eq!(parse_native_fp16_programs(Some("DEFAULT")), vetted);
        assert_eq!(
            parse_native_fp16_programs(Some("71883e40620a567a, #4a399c417a239bc8;0x71883e40620a567a not-a-hash")),
            vetted,
            "prefixes and repeats; an unreadable entry is left out"
        );
        assert_eq!(parse_native_fp16_programs(Some("2af15279e972b948")), vec![0x2af1_5279_e972_b948]);
        let mut gi = NATIVE_FP16_GI.to_vec();
        gi.sort_unstable();
        assert_eq!(parse_native_fp16_programs(Some("GI")), gi);
        let mut both = [NATIVE_FP16_VETTED, NATIVE_FP16_GI].concat();
        both.sort_unstable();
        assert_eq!(parse_native_fp16_programs(Some("padrao,gi")), both);
    }

    #[test]
    fn only_listed_programs_get_native_forms_and_only_where_the_host_allows() {
        let list = parse_native_fp16_programs(Some("padrao"));
        let (pixel, compute, other) = (0x4a39_9c41_7a23_9bc8, 0x7188_3e40_620a_567a, 0x2af1_5279_e972_b948);
        assert!(native_fp16_in(pixel, false, &list, true));
        assert!(native_fp16_in(compute, false, &list, true));
        assert!(!native_fp16_in(other, false, &list, true), "a program outside the list is translated as before");
        assert!(!native_fp16_in(0, false, &list, true), "no program entered");
        assert!(!native_fp16_in(pixel, false, &list, false), "a host without native 16-bit ops");
        assert!(!native_fp16_in(pixel, false, &[], true), "empty by default: as before");
        assert!(native_fp16_in(other, true, &[], true), "the global switch still covers every program");
        assert!(!native_fp16_in(other, true, &[], false));
    }

    #[test]
    fn the_test_override_is_the_list_read() {
        static LIST: &[u64] = &[1, 2];
        TEST_NATIVE_FP16_PROGRAMS.set(Some(LIST));
        assert_eq!(native_fp16_programs(), LIST);
        TEST_NATIVE_FP16_PROGRAMS.set(None);
    }

    #[test]
    fn only_listed_programs_leave_the_safe_form_and_only_when_asked() {
        let list = parse_native_fp16_programs(Some("padrao"));
        let (pixel, compute, other) = (0x4a39_9c41_7a23_9bc8, 0x7188_3e40_620a_567a, 0x2af1_5279_e972_b948);
        for hash in [pixel, compute, other, 0] {
            assert!(native_fp16_safe_in(hash, true, false, &list), "off: the safe form is every program's, as before");
            assert!(!native_fp16_safe_in(hash, false, false, &list) && !native_fp16_safe_in(hash, false, true, &list), "nothing without the safe form");
        }
        assert!(!native_fp16_safe_in(pixel, true, true, &list) && !native_fp16_safe_in(compute, true, true, &list));
        assert!(native_fp16_safe_in(other, true, true, &list), "a program outside the list stays safe");
        assert!(native_fp16_safe_in(0, true, true, &[0]), "no program entered");
        assert!(native_fp16_safe_in(pixel, true, true, &[]), "an empty list keeps none");
    }

    #[test]
    fn the_listed_full_switch_is_read_and_keyed() {
        for on in ["1", " 1 ", "on", "TRUE"] {
            assert!(parse_native_fp16_listed_full(Some(on)), "{on:?}");
        }
        for off in [None, Some(""), Some("0"), Some("off"), Some("2")] {
            assert!(!parse_native_fp16_listed_full(off), "{off:?}");
        }
        assert!(crate::SWITCHES.contains(&"LARP_NATIVE_FP16_LISTED_FULL"), "the shader cache keys on it");
    }

    #[test]
    fn the_program_entered_is_looked_up_in_the_list_read() {
        static LIST: &[u64] = &[7];
        TEST_NATIVE_FP16_PROGRAMS.set(Some(LIST));
        TEST_NATIVE_FP16_LISTED_FULL.set(Some(true));
        assert!(with_native_fp16_safe(true, || !native_fp16_safe_for(7) && native_fp16_safe_for(8)));
        assert!(with_native_fp16_safe(false, || !native_fp16_safe_for(7) && !native_fp16_safe_for(8)));
        TEST_NATIVE_FP16_LISTED_FULL.set(Some(false));
        assert!(with_native_fp16_safe(true, || native_fp16_safe_for(7) && native_fp16_safe_for(8)));
        TEST_NATIVE_FP16_LISTED_FULL.set(None);
        TEST_NATIVE_FP16_PROGRAMS.set(None);
    }
}

/// FAVELA (16/12, `muse/relatorios/fa-telacheia-fase1-2026-12-16.md`): the pixel programs of the
/// deferred lighting by tiles (`PS_[NoDir_]PBR_MATERIAL_*`, drawn over `VS_TiledLighting`) with no
/// quad read, derivative or implicit-LOD sample, whose clustered light loop
/// [`bitcode::helper_exit`] makes uniform: STANDARD, NoDir STANDARD, NoDir CLEARCOAT,
/// TRANSLUCENCY, CLEARCOAT and NoDir SHEEN. What `LARP_PS_HELPER_EXIT=familia` names.
pub const PS_HELPER_EXIT_FAMILY: &[u64] = &[
    0x1cd9_bc63_4417_a981,
    0x48e7_4d16_cbfa_45e3,
    0x6495_2657_564a_c80b,
    0xa9a0_b814_cd93_8ec0,
    0xd45b_2b89_640b_f050,
    0x21e7_1a82_55a2_3fba,
];

/// `LARP_PS_HELPER_EXIT`'s value: `all` (every pixel program, as far as [`bitcode::helper_exit`]
/// finds it can), or program hashes (16 hex digits, separated by commas, spaces or semicolons),
/// where `familia` (or `family`) stands for [`PS_HELPER_EXIT_FAMILY`]. Unreadable entries are left
/// out. Unset or empty: none.
fn parse_ps_helper_exit(value: Option<&str>) -> (bool, Vec<u64>) {
    let mut all = false;
    let mut out = Vec::new();
    for item in value.unwrap_or("").split([',', ';', ' ', '\t']).map(str::trim).filter(|s| !s.is_empty()) {
        if item.eq_ignore_ascii_case("all") || item.eq_ignore_ascii_case("todos") {
            all = true;
        } else if item.eq_ignore_ascii_case("familia") || item.eq_ignore_ascii_case("family") {
            out.extend_from_slice(PS_HELPER_EXIT_FAMILY);
        } else if let Ok(h) = u64::from_str_radix(item.trim_start_matches("0x").trim_start_matches('#'), 16) {
            out.push(h);
        }
    }
    out.sort_unstable();
    out.dedup();
    (all, out)
}

/// `LARP_PS_HELPER_EXIT` (opt-in, empty by default): whether every pixel program is asked, and the
/// pixel programs whose helper lanes leave at the entry ([`bitcode::helper_exit`]).
pub fn ps_helper_exit() -> &'static (bool, Vec<u64>) {
    #[cfg(test)]
    if let Some(v) = TEST_PS_HELPER_EXIT.with(std::cell::Cell::get) {
        return v;
    }
    static V: std::sync::OnceLock<(bool, Vec<u64>)> = std::sync::OnceLock::new();
    V.get_or_init(|| parse_ps_helper_exit(std::env::var("LARP_PS_HELPER_EXIT").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    /// [`ps_helper_exit`] for the tests of this thread.
    pub(crate) static TEST_PS_HELPER_EXIT: std::cell::Cell<Option<&'static (bool, Vec<u64>)>> = const { std::cell::Cell::new(None) };
}

/// Whether [`bitcode::helper_exit`] is tried on the pixel program `hash`. 0 (no program entered)
/// is never in the list.
pub fn ps_helper_exit_for(hash: u64) -> bool {
    let (all, list) = ps_helper_exit();
    *all || (hash != 0 && list.binary_search(&hash).is_ok())
}

static PS_HELPER_EXIT_COUNTS: [std::sync::atomic::AtomicUsize; 3] =
    [const { std::sync::atomic::AtomicUsize::new(0) }; 3];

/// Counts what [`bitcode::helper_exit`] did ([`ps_helper_exit_counts`]).
pub(crate) fn count_ps_helper_exit(done: bitcode::helper_exit::HelperExit) {
    use bitcode::helper_exit::HelperExit;
    let k = match done {
        HelperExit::Done(_) => 0,
        HelperExit::QuadRead(_) => 1,
        HelperExit::NoHelperRead => 2,
    };
    PS_HELPER_EXIT_COUNTS[k].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The pixel programs `LARP_PS_HELPER_EXIT` asked so far in this process: helper lanes sent out at
/// the entry, left as they were for a quad read (derivatives, implicit LOD, quad operations,
/// `discard`, `WaveReadLaneAt`), left as they were with no helper read.
pub fn ps_helper_exit_counts() -> [usize; 3] {
    std::array::from_fn(|k| PS_HELPER_EXIT_COUNTS[k].load(std::sync::atomic::Ordering::Relaxed))
}

#[cfg(test)]
mod ps_helper_exit_tests {
    use super::*;

    #[test]
    fn the_list_reads_hashes_the_family_and_all() {
        assert_eq!(parse_ps_helper_exit(None), (false, vec![]));
        assert_eq!(parse_ps_helper_exit(Some(" , ;")), (false, vec![]));
        let mut fam = PS_HELPER_EXIT_FAMILY.to_vec();
        fam.sort_unstable();
        assert_eq!(parse_ps_helper_exit(Some("familia")), (false, fam.clone()));
        assert_eq!(parse_ps_helper_exit(Some("FAMILY, 0x1cd9bc634417a981")), (false, fam));
        assert_eq!(parse_ps_helper_exit(Some("all")).0, true);
        assert_eq!(parse_ps_helper_exit(Some("#7c649c422f6208e4 x")), (false, vec![0x7c64_9c42_2f62_08e4]));
    }

    #[test]
    fn only_listed_programs_and_never_none() {
        static V: (bool, Vec<u64>) = (false, Vec::new());
        TEST_PS_HELPER_EXIT.set(Some(&V));
        assert!(!ps_helper_exit_for(0x1cd9_bc63_4417_a981), "empty by default: as before");
        TEST_PS_HELPER_EXIT.set(None);
    }
}

/// FAVELA (16/12, fa-vegetacao): the folded vegetation meshes of the shadow cascades and the
/// foliage G-buffer (`muse/relatorios/fa-vegetacao-*-2026-12-16.md`): what
/// `LARP_FOLD_CACHE_PROGRAMS=vegetacao` names.
pub const FOLD_CACHE_VEGETATION: &[u64] = &[
    0xff2a_fa5e_9a46_0ff0,
    0x9b33_0a4c_15bc_3e97,
    0xdf4b_2c77_98c1_4c90,
    0xadc5_c689_b055_2cc2,
    0x89a6_2261_7919_c92a,
    0xb7a8_1f5b_96f4_ca93,
    // the other two shadow-cascade meshes of the family (same title shaders by name)
    0x4adf_a13b_ea1c_556a,
    0xfa74_6ce8_f67d_ac96,
];

/// `LARP_FOLD_CACHE_PROGRAMS`'s value: `todos` (or `all`) for every folded mesh, else program
/// hashes (16 hex digits) separated by commas, spaces or semicolons, `vegetacao` standing for
/// [`FOLD_CACHE_VEGETATION`]. Unreadable entries are left out. Unset or empty: none.
fn parse_fold_cache_programs(value: Option<&str>) -> (bool, Vec<u64>) {
    let (mut all, mut out) = (false, Vec::new());
    for item in value.unwrap_or("").split([',', ';', ' ', '\t']).map(str::trim).filter(|s| !s.is_empty()) {
        if item.eq_ignore_ascii_case("todos") || item.eq_ignore_ascii_case("all") {
            all = true;
        } else if item.eq_ignore_ascii_case("vegetacao") {
            out.extend_from_slice(FOLD_CACHE_VEGETATION);
        } else if let Ok(h) = u64::from_str_radix(item.trim_start_matches("0x").trim_start_matches('#'), 16) {
            out.push(h);
        }
    }
    out.sort_unstable();
    out.dedup();
    (all, out)
}

/// The programs whose folded wave32 mesh loop gets the uniform cache
/// ([`bitcode::Module::cache_fold_uniforms`]; `LARP_FOLD_CACHE_PROGRAMS`, opt-in, empty by
/// default): `(every folded mesh, the listed hashes)`.
pub fn fold_cache_programs() -> &'static (bool, Vec<u64>) {
    #[cfg(test)]
    if let Some(list) = TEST_FOLD_CACHE_PROGRAMS.with(std::cell::Cell::get) {
        return list;
    }
    static LIST: std::sync::OnceLock<(bool, Vec<u64>)> = std::sync::OnceLock::new();
    LIST.get_or_init(|| parse_fold_cache_programs(std::env::var("LARP_FOLD_CACHE_PROGRAMS").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    /// [`fold_cache_programs`] for the tests of this thread.
    pub(crate) static TEST_FOLD_CACHE_PROGRAMS: std::cell::Cell<Option<&'static (bool, Vec<u64>)>> = const { std::cell::Cell::new(None) };
}

/// Whether the folded mesh `hash` gets the uniform cache. 0 (no program entered) only with
/// `todos`.
pub fn fold_cache_for(hash: u64) -> bool {
    let (all, list) = fold_cache_programs();
    *all || (hash != 0 && list.binary_search(&hash).is_ok())
}

/// FAVELA (22/12, s27-malha): the mesh programs left out of the fold to one wave of 32
/// (`Shader::try_fold_mesh_wave32`; `LARP_MESH_FOLD_SKIP`, the words of
/// [`fold_cache_programs`], empty by default): `(every mesh, the listed hashes)`. A folded
/// group is one wave that goes round its body up to 4 times; left alone it is up to 4 waves
/// side by side, with the same outputs. For measuring one against the other on this card.
pub fn mesh_fold_skip() -> &'static (bool, Vec<u64>) {
    #[cfg(test)]
    if let Some(list) = TEST_MESH_FOLD_SKIP.with(std::cell::Cell::get) {
        return list;
    }
    static LIST: std::sync::OnceLock<(bool, Vec<u64>)> = std::sync::OnceLock::new();
    LIST.get_or_init(|| parse_fold_cache_programs(std::env::var("LARP_MESH_FOLD_SKIP").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    /// [`mesh_fold_skip`] for the tests of this thread.
    pub(crate) static TEST_MESH_FOLD_SKIP: std::cell::Cell<Option<&'static (bool, Vec<u64>)>> = const { std::cell::Cell::new(None) };
}

/// Whether mesh `hash` is left out of the fold. 0 (no program entered) only with `todos`.
pub fn mesh_fold_skip_for(hash: u64) -> bool {
    let (all, list) = mesh_fold_skip();
    *all || (hash != 0 && list.binary_search(&hash).is_ok())
}

/// FAVELA (22/12, s28-jam): the folded mesh programs whose passes run two at a time, side by side
/// in each thread ([`bitcode::jam`]; `LARP_MESH_FOLD_JAM`, the words of [`fold_cache_programs`]
/// and `1` for every one, empty by default): `(every mesh, the listed hashes)`. The same
/// outputs; a pass then waits for its memory reads together with its neighbour. With `x4` among
/// the words, four at a time ([`mesh_fold_jam_four`]).
pub fn mesh_fold_jam() -> &'static (bool, Vec<u64>) {
    #[cfg(test)]
    if let Some(list) = TEST_MESH_FOLD_JAM.with(std::cell::Cell::get) {
        return list;
    }
    static LIST: std::sync::OnceLock<(bool, Vec<u64>)> = std::sync::OnceLock::new();
    LIST.get_or_init(|| parse_mesh_fold_jam(std::env::var("LARP_MESH_FOLD_JAM").ok().as_deref()))
}

fn parse_mesh_fold_jam(value: Option<&str>) -> (bool, Vec<u64>) {
    match value.map(str::trim) {
        Some("1") => (true, Vec::new()),
        Some("0") => (false, Vec::new()),
        other => parse_fold_cache_programs(other),
    }
}

#[cfg(test)]
thread_local! {
    /// [`mesh_fold_jam`] for the tests of this thread.
    pub(crate) static TEST_MESH_FOLD_JAM: std::cell::Cell<Option<&'static (bool, Vec<u64>)>> = const { std::cell::Cell::new(None) };
}

/// Whether the programs of [`mesh_fold_jam`] run all four passes of 128 lanes at once (`x4` in
/// `LARP_MESH_FOLD_JAM`).
pub fn mesh_fold_jam_four() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_MESH_FOLD_JAM_FOUR.with(std::cell::Cell::get) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse_mesh_fold_jam_four(std::env::var("LARP_MESH_FOLD_JAM").ok().as_deref()))
}

fn parse_mesh_fold_jam_four(value: Option<&str>) -> bool {
    value.unwrap_or("").split([',', ';', ' ', '\t']).any(|w| w.trim().eq_ignore_ascii_case("x4"))
}

#[cfg(test)]
thread_local! {
    /// [`mesh_fold_jam_four`] for the tests of this thread.
    pub(crate) static TEST_MESH_FOLD_JAM_FOUR: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether the mesh program `hash` runs its passes two at a time. 0 (no program entered) only
/// with every one asked for.
pub fn mesh_fold_jam_for(hash: u64) -> bool {
    let (all, list) = mesh_fold_jam();
    *all || (hash != 0 && list.binary_search(&hash).is_ok())
}

/// `LARP_FIRST_LANE_ONCE` (FAVELA, 23/12/2026, s28-formas; off unless `1`): the loops that serve
/// the lanes by the first one's value run once, each lane with its own
/// ([`bitcode::Module::first_lane_loops_once`], the proof `LARP_MESH_FOLD_JAM` uses, here asked of
/// every program and with nothing else changed).
///
/// The console reads a descriptor from scalar registers, so where a branch of the lanes chose it,
/// its compiler loops: the first lane's dwords, a compare, the access for the lanes that hold the
/// same, and round again for the rest. Here the handle is the same for all of them however it was
/// chosen (a sampler of the host, say) and the access needs none of it, but the loop stayed: four
/// first-lane reads, the compares and the count of the turns for every sample; and, because each
/// sample is awaited inside its own loop, up to sixteen samples in a row that could wait together
/// waited one after the other. The vegetation's meshes and the sun shadow's have 5 to 16 of these
/// loops, four times over in the fold.
///
/// Exact: a lane's results are those of the turn that serves it, where the first lane's value is
/// its own. Part of [`crate::SWITCHES`].
pub fn first_lane_once() -> bool {
    #[cfg(test)]
    if let Some(on) = FIRST_LANE_ONCE_FOR_TEST.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse_first_lane_once(std::env::var("LARP_FIRST_LANE_ONCE").ok().as_deref()))
}

/// `LARP_FIRST_LANE_ONCE`'s value: on for `1` alone. Pure, for testing.
fn parse_first_lane_once(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

#[cfg(test)]
thread_local! {
    /// See [`with_first_lane_once`].
    static FIRST_LANE_ONCE_FOR_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`first_lane_once`] giving `on` on this thread, whatever the environment.
#[cfg(test)]
pub(crate) fn with_first_lane_once<R>(on: bool, f: impl FnOnce() -> R) -> R {
    crate::with_translation_setting(&FIRST_LANE_ONCE_FOR_TEST, Some(on), f)
}

static FIRST_LANES_ONCE: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// Counts the `loops` of a program that now run once ([`first_lanes_once`]).
fn note_first_lane_once(loops: u32) {
    for (sum, n) in FIRST_LANES_ONCE.iter().zip([u32::from(loops > 0), loops]) {
        sum.fetch_add(u64::from(n), std::sync::atomic::Ordering::Relaxed);
    }
}

/// What [`first_lane_once`] did in the translations made since the process started: the programs
/// it changed, and their loops that now run once.
pub fn first_lanes_once() -> [u64; 2] {
    std::array::from_fn(|k| FIRST_LANES_ONCE[k].load(std::sync::atomic::Ordering::Relaxed))
}

#[cfg(test)]
mod first_lane_once_tests {
    use super::*;

    #[test]
    fn the_switch_is_off_unless_one() {
        for off in [None, Some(""), Some("0"), Some("2"), Some("on")] {
            assert!(!parse_first_lane_once(off), "{off:?}");
        }
        assert!(parse_first_lane_once(Some("1")) && parse_first_lane_once(Some(" 1 ")));
        assert!(crate::SWITCHES.contains(&"LARP_FIRST_LANE_ONCE"), "the shader cache keys it");
        with_first_lane_once(true, || assert!(first_lane_once()));
        with_first_lane_once(false, || assert!(!first_lane_once()));
    }
}

/// The conversions `LARP_SHORT_RECIPES` writes short, as bits of [`short_recipes`].
pub mod recipe {
    /// `norm`: a normalized buffer code of up to 16 bits to the float nearest its quotient.
    pub const NORM: u32 = 1;
    /// `rcp`: the reciprocal rounded to nearest, where a rounding to a whole number reads it.
    pub const RCP: u32 = 2;
    /// `rtz`: an f32 narrowed to an f16 toward zero.
    pub const RTZ: u32 = 4;
    /// `rne`: an f32 narrowed to an f16 to nearest even.
    pub const RNE: u32 = 8;
    pub const ALL: u32 = NORM | RCP | RTZ | RNE;
}

/// `LARP_SHORT_RECIPES` (FAVELA, 23/12/2026, s28-formas; off unless set): four conversions the
/// console does in one instruction, which the translation writes in 17 to 31 operations so that
/// any host gives its bits, in 1 to 17 meant to give the same bits on a NVIDIA card. They lean on
/// what DXIL leaves to the host: that a multiply-add rounds once (NVIDIA's does; WARP's does
/// not), how far its reciprocal may be off, and that its narrowing goes to nearest even. Words
/// separated by commas: `norm`, `rcp`, `rtz`, `rne` ([`recipe`]), or `1` (`todos`, `all`) for the
/// four. Part of [`crate::SWITCHES`].
pub fn short_recipes() -> u32 {
    static MASK: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MASK.get_or_init(|| parse_short_recipes(std::env::var("LARP_SHORT_RECIPES").ok().as_deref()))
}

/// `LARP_SHORT_RECIPES`'s value; words not understood ask for nothing. Pure, for testing.
fn parse_short_recipes(value: Option<&str>) -> u32 {
    let of = |word: &str| match word.trim().to_ascii_lowercase().as_str() {
        "1" | "todos" | "all" => recipe::ALL,
        "norm" => recipe::NORM,
        "rcp" => recipe::RCP,
        "rtz" => recipe::RTZ,
        "rne" => recipe::RNE,
        _ => 0,
    };
    value.unwrap_or("").split(',').fold(0, |mask, word| mask | of(word))
}

#[cfg(test)]
thread_local! {
    /// See [`with_short_recipes`].
    static SHORT_RECIPES_FOR_TEST: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`short_recipe`] answering by `mask` on this thread, whatever the host and the
/// environment.
#[cfg(test)]
pub(crate) fn with_short_recipes<R>(mask: u32, f: impl FnOnce() -> R) -> R {
    crate::with_translation_setting(&SHORT_RECIPES_FOR_TEST, Some(mask), f)
}

/// How many of each conversion were written short in the translations made since the process
/// started, by the bits of [`recipe`].
static SHORT_RECIPES_WRITTEN: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// The conversions `LARP_SHORT_RECIPES` wrote short in the translations made since the process
/// started: normalized codes, reciprocals, halves toward zero and halves to nearest.
pub fn short_recipes_written() -> [u64; 4] {
    std::array::from_fn(|k| SHORT_RECIPES_WRITTEN[k].load(std::sync::atomic::Ordering::Relaxed))
}

/// Whether the conversion `which` ([`recipe`]) is written short here: asked for, on a host of
/// 32-lane waves that is neither AMD (which narrows in one instruction as it is) nor Intel. Asked
/// once for each conversion written, and counted.
fn short_recipe(which: u32) -> bool {
    #[cfg(test)]
    let asked = SHORT_RECIPES_FOR_TEST.get();
    #[cfg(not(test))]
    let asked: Option<u32> = None;
    let here = || lower::host_runs_wave32() && !host_amd() && !host_intel();
    let short = asked.unwrap_or_else(|| if here() { short_recipes() } else { 0 }) & which != 0;
    if short {
        SHORT_RECIPES_WRITTEN[which.trailing_zeros() as usize].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    short
}

#[cfg(test)]
mod short_recipes_tests {
    use super::*;

    #[test]
    fn off_by_default_and_by_name() {
        for none in [None, Some(""), Some("0"), Some("off"), Some("2"), Some("norma")] {
            assert_eq!(parse_short_recipes(none), 0, "{none:?}");
        }
        for all in ["1", "todos", " ALL ", "norm,rcp,rtz,rne"] {
            assert_eq!(parse_short_recipes(Some(all)), recipe::ALL, "{all:?}");
        }
        assert_eq!(parse_short_recipes(Some("norm, rtz")), recipe::NORM | recipe::RTZ);
        assert_eq!(parse_short_recipes(Some("rne,x")), recipe::RNE);
        assert!(crate::SWITCHES.contains(&"LARP_SHORT_RECIPES"), "the shader cache keys it");
        let before = short_recipes_written()[1];
        with_short_recipes(recipe::RCP, || assert!(short_recipe(recipe::RCP) && !short_recipe(recipe::NORM)));
        assert!(short_recipes_written()[1] > before, "counted");
        with_short_recipes(0, || assert!(!short_recipe(recipe::RCP)));
    }
}

/// What [`mesh_fold_jam`] did in the translations made since the process started.
#[derive(Debug, Clone, Default)]
pub struct MeshFoldJams {
    /// The programs whose passes run two at a time, and those of them that run four.
    pub programs: u64,
    pub four: u64,
    /// Their memory reads done once for both lanes, and once for each.
    pub once: u64,
    pub each: u64,
    /// The first-lane loops that now run once.
    pub loops_once: u64,
    /// The programs asked for that could not be written so, by why.
    pub refused: std::collections::BTreeMap<&'static str, u64>,
}

static MESH_FOLD_JAMS: std::sync::Mutex<Option<MeshFoldJams>> = std::sync::Mutex::new(None);

/// See [`MeshFoldJams`].
pub fn mesh_fold_jams() -> MeshFoldJams {
    MESH_FOLD_JAMS.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn note_mesh_fold_jam(again: bool, done: &Result<bitcode::jam::Jammed, &'static str>) {
    let mut all = MESH_FOLD_JAMS.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    match done {
        // (the reads of the first time: the second's are made of them)
        Ok(_) if again => all.four += 1,
        Ok(done) => {
            all.programs += 1;
            all.once += u64::from(done.once);
            all.each += u64::from(done.each);
            all.loops_once += u64::from(done.loops_once);
        }
        Err(why) => *all.refused.entry(why).or_default() += 1,
    }
}

#[cfg(test)]
mod mesh_fold_jam_tests {
    use super::*;

    #[test]
    fn empty_by_default_one_for_every_mesh_and_by_hash() {
        assert_eq!(parse_mesh_fold_jam(None), (false, vec![]));
        assert_eq!(parse_mesh_fold_jam(Some("0")), (false, vec![]));
        assert_eq!(parse_mesh_fold_jam(Some(" 1 ")), (true, vec![]));
        assert_eq!(parse_mesh_fold_jam(Some("todos")), (true, vec![]));
        assert_eq!(parse_mesh_fold_jam(Some("x4,todos")), (true, vec![]));
        assert_eq!(parse_mesh_fold_jam(Some("fd08d25a8c755b78, x4")), (false, vec![0xfd08_d25a_8c75_5b78]));
        assert!(parse_mesh_fold_jam_four(Some("x4,todos")) && parse_mesh_fold_jam_four(Some("fd08d25a8c755b78, x4")));
        assert!(!parse_mesh_fold_jam_four(Some("todos")) && !parse_mesh_fold_jam_four(None));
        assert_eq!(parse_mesh_fold_jam(Some("fd08d25a8c755b78")), (false, vec![0xfd08_d25a_8c75_5b78]));
        static NONE: (bool, Vec<u64>) = (false, Vec::new());
        TEST_MESH_FOLD_JAM.set(Some(&NONE));
        assert!(!mesh_fold_jam_for(0xfd08_d25a_8c75_5b78) && !mesh_fold_jam_for(0));
        let one = Box::leak(Box::new((false, vec![0xfd08_d25a_8c75_5b78])));
        TEST_MESH_FOLD_JAM.set(Some(one));
        assert!(mesh_fold_jam_for(0xfd08_d25a_8c75_5b78) && !mesh_fold_jam_for(0) && !mesh_fold_jam_for(1));
        TEST_MESH_FOLD_JAM.set(None);
        assert!(crate::SWITCHES.contains(&"LARP_MESH_FOLD_JAM"), "the shader cache keys it");
    }
}

/// FAVELA (22/12 and 23/12: s28-zero, s28-idiomas, s28-solto, s28-guardas): the programs whose
/// products under the console's zero rule are written plainly and asked about together
/// ([`bitcode::zero_rule`]; `LARP_ZERO_RULE_ONCE`, off by default). The words of its value, between
/// commas or spaces: `1` or `todos` (every program), a hash of 16 hex digits (that one), `-` and a
/// hash (not that one), and [`bitcode::zero_rule::Limits`]: `v` (values kept alive), `p` (products
/// to a question; `p0`: no questions), `r` (reads ahead of one) and `m` (what a stretch saves for
/// each hundred its question costs) with a number; `depois` or `after` (the zero asked of the
/// product where a rule stays), `cauto` or `wary` (the products with a factor that an ordinary 0
/// makes infinite keep their rule), and `mad` (every plain product a multiply-add).
///
/// `p0 depois` is what `LARP_LEGACY_AFTER` did (FAVELA, s28-solto) and the proofs besides, which it
/// had not: no question and no copy, a plain product where one is proven the same, and where a rule
/// stays, the product `m`, one comparison (`m` ordered and not equal to 0) and a `select` of `m` or
/// +0.0. Against the console's rule, for every pair of factors, that last form gives
/// (`the_zero_asked_of_the_product_differs_by_a_nan_carried_on_and_an_underflowed_zero`):
/// - a zero factor: +0, whether the plain product is a zero of either sign or no number;
/// - no zero factor and a product that is a number other than 0: the product;
/// - no zero factor and a product that underflows to a zero: +0, where the console gives the
///   product's own zero (-0 from factors of unlike signs);
/// - no zero factor and one of them no number: +0, where the console gives no number.
///
/// So with `depois` a NaN the console would carry on becomes +0: for where a difference that
/// cannot be seen is allowed (the owner's rule of 22/12). Not written for an AMD host, whose
/// driver runs `fcmp one` as unordered (`bitcode::pred::ONE`): the rule stays as it was there.
/// Without `depois` the values are the console's to the bit, but for the sign of a zero nothing
/// asks for, and of a zero left by a product too small for the card's floats.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ZeroRule {
    all: bool,
    only: Vec<u64>,
    not: Vec<u64>,
    limits: bitcode::zero_rule::Limits,
}

impl ZeroRule {
    fn parse(value: Option<&str>) -> Self {
        let hash = |w: &str| u64::from_str_radix(w.trim_start_matches("0x").trim_start_matches('#'), 16).ok();
        let mut rule = Self::default();
        for word in value.unwrap_or("").split([',', ';', ' ', '\t']).map(str::trim).filter(|w| !w.is_empty()) {
            let limit = |letter: char| word.strip_prefix(letter).and_then(|n| n.parse::<usize>().ok());
            let is = |words: &[&str]| words.iter().any(|w| word.eq_ignore_ascii_case(w));
            if is(&["1", "todos", "all"]) {
                rule.all = true;
            } else if word == "0" {
                rule.all = false;
            } else if is(&["depois", "after"]) {
                rule.limits.after = true;
            } else if is(&["cauto", "wary"]) {
                rule.limits.wary = true;
            } else if is(&["mad"]) {
                rule.limits.fused = true;
            } else if let Some(n) = limit('v') {
                rule.limits.live = n;
            } else if let Some(n) = limit('p') {
                rule.limits.products = n;
            } else if let Some(n) = limit('r') {
                rule.limits.reads = n;
            } else if let Some(n) = limit('m') {
                rule.limits.margin = n;
            } else if let Some(h) = word.strip_prefix('-').and_then(hash) {
                rule.not.push(h);
            } else if let Some(h) = hash(word) {
                rule.only.push(h);
            }
        }
        rule
    }

    /// Whether any program is asked for.
    pub fn asked(&self) -> bool {
        self.all || !self.only.is_empty()
    }

    /// The limits for program `hash`, if it is one of those asked for. 0 (no program entered)
    /// only with every one asked for.
    fn of(&self, hash: u64) -> Option<bitcode::zero_rule::Limits> {
        let on = (self.all || (hash != 0 && self.only.contains(&hash))) && !self.not.contains(&hash);
        on.then_some(self.limits)
    }
}

/// See [`ZeroRule`].
pub fn zero_rule_once() -> &'static ZeroRule {
    #[cfg(test)]
    if let Some(rule) = TEST_ZERO_RULE_ONCE.with(std::cell::Cell::get) {
        return rule;
    }
    static RULE: std::sync::OnceLock<ZeroRule> = std::sync::OnceLock::new();
    RULE.get_or_init(|| ZeroRule::parse(std::env::var("LARP_ZERO_RULE_ONCE").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    /// [`zero_rule_once`] for the tests of this thread.
    pub(crate) static TEST_ZERO_RULE_ONCE: std::cell::Cell<Option<&'static ZeroRule>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`zero_rule_once`] as `words` say on this thread, whatever the environment.
#[cfg(test)]
pub(crate) fn with_zero_rule_once<R>(words: &str, f: impl FnOnce() -> R) -> R {
    let rule: &'static ZeroRule = Box::leak(Box::new(ZeroRule::parse(Some(words))));
    crate::with_translation_setting(&TEST_ZERO_RULE_ONCE, Some(rule), f)
}

pub(crate) fn zero_rule_once_for(hash: u64) -> Option<bitcode::zero_rule::Limits> {
    zero_rule_once().of(hash).map(|limits| limits.on(host_amd()))
}

/// What [`zero_rule_once`] did in the translations made since the process started.
#[derive(Debug, Clone, Default)]
pub struct ZeroRules {
    /// The programs it changed.
    pub programs: u64,
    /// Products with nothing to ask, products asked about together, and those of both whose zero
    /// is made +0.
    pub plain: u64,
    pub asked: u64,
    pub signed: u64,
    /// The questions, the values they ask, and the instructions of the copies behind them.
    pub questions: u64,
    pub values: u64,
    pub again: u64,
    /// The memory reads brought ahead of a question.
    pub ahead: u64,
    /// Products that keep a rule of their own, and those of them with the zero asked of the
    /// product.
    pub left: u64,
    pub after: u64,
    /// The programs that could not be written so, by why.
    pub refused: std::collections::BTreeMap<&'static str, u64>,
}

static ZERO_RULES: std::sync::Mutex<Option<ZeroRules>> = std::sync::Mutex::new(None);

/// See [`ZeroRules`].
pub fn zero_rules() -> ZeroRules {
    ZERO_RULES.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn note_zero_rule_once(done: &Result<bitcode::zero_rule::Once, &'static str>) {
    let mut all = ZERO_RULES.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    match done {
        Ok(done) => {
            all.programs += u64::from(done.changed());
            for (sum, n) in [
                (&mut all.plain, done.plain),
                (&mut all.asked, done.asked),
                (&mut all.signed, done.signed),
                (&mut all.questions, done.stretches),
                (&mut all.values, done.values),
                (&mut all.again, done.again),
                (&mut all.ahead, done.ahead),
                (&mut all.left, done.left),
                (&mut all.after, done.after),
            ] {
                *sum += u64::from(n);
            }
        }
        Err(why) => *all.refused.entry(why).or_default() += 1,
    }
}

#[cfg(test)]
mod zero_rule_once_tests {
    use super::*;

    #[test]
    fn off_by_default_every_program_by_hash_all_but_one_and_the_limits() {
        const TILE: u64 = 0x915e_d81e_a580_a276;
        let of = |value: &str, hash: u64| ZeroRule::parse(Some(value)).of(hash);
        let usual = bitcode::zero_rule::Limits::default();
        assert_eq!(ZeroRule::parse(None), ZeroRule::default());
        assert!(!ZeroRule::default().asked() && ZeroRule::default().of(TILE).is_none());
        assert_eq!((of("0", TILE), of("", TILE), of("nada", TILE)), (None, None, None));
        assert_eq!((of("1", TILE), of(" todos ", 0), of("ALL", 7)), (Some(usual), Some(usual), Some(usual)));
        assert_eq!((of("915ed81ea580a276", TILE), of("#915ed81ea580a276 5", 5)), (Some(usual), Some(usual)));
        assert_eq!((of("915ed81ea580a276", 1), of("915ed81ea580a276", 0)), (None, None));
        assert_eq!((of("todos,-915ed81ea580a276", TILE), of("todos,-915ed81ea580a276", 1)), (None, Some(usual)));
        assert!(!ZeroRule::parse(Some("-915ed81ea580a276")).asked(), "nothing asked for, nothing left out");
        let limits = of("todos v12 p0 r3 m100", TILE).unwrap();
        assert_eq!((limits.live, limits.products, limits.reads, limits.margin), (12, 0, 3, 100));
        assert!(!usual.after && !usual.wary && !usual.fused && limits == of("m100 p0 v12 1 r3", 7).unwrap());
        assert!(of("1 depois", TILE).unwrap().after && of("1,After", TILE).unwrap().after);
        assert!(of("1 cauto", TILE).unwrap().wary && of("Wary all", TILE).unwrap().wary);
        assert!(of("1,mad", TILE).unwrap().fused && !of("1 depois cauto", TILE).unwrap().fused);
        assert_eq!(with_zero_rule_once("0", || (zero_rule_once_for(TILE), zero_rule_once().asked())), (None, false));
        assert_eq!(with_zero_rule_once("todos", || zero_rule_once_for(TILE)), Some(usual));
        assert!(crate::SWITCHES.contains(&"LARP_ZERO_RULE_ONCE"), "the shader cache keys it");
    }

    /// (AMD's driver runs the comparison of a product with 0 as unordered.)
    #[test]
    fn no_zero_is_asked_of_a_product_on_an_amd_host() {
        let limits = ZeroRule::parse(Some("todos depois mad")).of(1).unwrap();
        assert!(limits.after && limits.on(false) == limits);
        assert_eq!(limits.on(true), bitcode::zero_rule::Limits { after: false, ..limits });
    }

    /// The console's rule and the form that asks the zero of the product, on the processor (IEEE,
    /// no flush).
    fn legacy(a: f32, b: f32) -> u32 {
        if a == 0.0 || b == 0.0 { 0 } else { (a * b).to_bits() }
    }

    /// `m` where it is ordered and not equal to 0 (`fcmp one m, 0.0`), else +0.
    fn form(a: f32, b: f32) -> u32 {
        let m = a * b;
        if m < 0.0 || m > 0.0 { m.to_bits() } else { 0 }
    }

    /// One pair: what the form may differ by, and nothing else.
    fn checked(a: f32, b: f32) -> (bool, bool) {
        let (l, f) = (legacy(a, b), form(a, b));
        if a.is_nan() || b.is_nan() {
            // A zero factor gives +0 both ways; else the console carries the NaN on and the
            // form gives +0.
            assert_eq!(f, 0, "{:#010x} x {:#010x}", a.to_bits(), b.to_bits());
            if a == 0.0 || b == 0.0 {
                assert_eq!(l, 0);
                return (false, false);
            }
            assert!(f32::from_bits(l).is_nan());
            return (true, false);
        }
        if l == f {
            return (false, false);
        }
        // Only the sign of a zero that two non-zero factors underflow to.
        assert!(
            a != 0.0 && b != 0.0 && l == 0x8000_0000 && f == 0,
            "{:#010x} x {:#010x}: the console gives {l:#010x}, the form {f:#010x}",
            a.to_bits(),
            b.to_bits()
        );
        (false, true)
    }

    #[test]
    fn the_zero_asked_of_the_product_differs_by_a_nan_carried_on_and_an_underflowed_zero() {
        let hard: [u32; 22] = [
            0x0000_0000, 0x8000_0000, 0x3F80_0000, 0xBF80_0000, 0x3F00_0000, 0xC040_0000, 0x437F_0000, 0x7F7F_FFFF,
            0xFF7F_FFFF, 0x7F80_0000, 0xFF80_0000, 0x7FC0_0000, 0xFFC0_0000, 0x7F80_0001, 0x0000_0001, 0x8000_0001,
            0x007F_FFFF, 0x0080_0000, 0x8080_0000, 0x0DA2_4260, 0x8DA2_4260, 0x3F7F_FFFF,
        ];
        let (mut nans, mut zeros) = (0usize, 0usize);
        for &a in &hard {
            for &b in &hard {
                let (n, z) = checked(f32::from_bits(a), f32::from_bits(b));
                nans += usize::from(n);
                zeros += usize::from(z);
            }
        }
        // (Both differences are there among the hard values: the test says something.)
        assert!(nans > 0 && zeros > 0, "{nans} NaNs carried on, {zeros} underflowed zeros");
        // The cases the forms without a guard got wrong: 0 times an infinity, either way round.
        for (a, b) in [(0.0f32, f32::INFINITY), (f32::NEG_INFINITY, -0.0), (-0.0, f32::INFINITY), (f32::INFINITY, 0.0)] {
            assert_eq!(form(a, b), 0);
            assert_eq!(legacy(a, b), 0);
        }
        // And a sweep of bit patterns.
        let mut s: u32 = 0x9E37_79B9;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s
        };
        for _ in 0..200_000 {
            let (a, b) = (f32::from_bits(next()), f32::from_bits(next()));
            let _ = checked(a, b);
            // (And each against the hard values, where the differences live.)
            let _ = checked(a, f32::from_bits(hard[(next() % 22) as usize]));
        }
    }
}

/// What `LARP_MESH_FOLD_ONCE` asks for ([`mesh_fold_once`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MeshFoldOnce {
    /// Every folded mesh program, or the listed hashes.
    pub all: bool,
    pub programs: Vec<u64>,
    /// The registers a pass may come to hold (`regs<N>` among the words), where it is said.
    pub registers: Option<u32>,
}

impl MeshFoldOnce {
    /// The registers a pass may come to hold.
    pub fn most(&self) -> u32 {
        self.registers.unwrap_or(bitcode::once::REGISTERS)
    }
}

/// FAVELA (23/12, s28-malha15): the folded mesh programs that compute once, ahead of their passes,
/// what every pass computes alike ([`bitcode::once`]; `LARP_MESH_FOLD_ONCE`, the words of
/// [`fold_cache_programs`], `1` for every one, and `regs<N>`; empty by default). The same
/// outputs and no read of memory that was not made: a group waits once for what it waited for in
/// each of its passes, for registers that hold it through them. In the key of the mesh programs it
/// names, with the limit ([`by_hash::rules_for`]), and of no other.
pub fn mesh_fold_once() -> &'static MeshFoldOnce {
    #[cfg(test)]
    if let Some(asked) = TEST_MESH_FOLD_ONCE.with(std::cell::Cell::get) {
        return asked;
    }
    static ASKED: std::sync::OnceLock<MeshFoldOnce> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| parse_mesh_fold_once(std::env::var("LARP_MESH_FOLD_ONCE").ok().as_deref()))
}

fn parse_mesh_fold_once(value: Option<&str>) -> MeshFoldOnce {
    let words = || value.unwrap_or("").split([',', ';', ' ', '\t']).map(str::trim);
    let (all, programs) = parse_fold_cache_programs(value);
    // (`1` and `0` are words here, not hashes)
    let programs = programs.into_iter().filter(|&h| h > 1).collect();
    let registers = words().filter_map(|w| w.strip_prefix("regs")?.parse().ok()).next_back();
    MeshFoldOnce { all: all || words().any(|w| w == "1"), programs, registers }
}

#[cfg(test)]
thread_local! {
    /// [`mesh_fold_once`] for the tests of this thread.
    pub(crate) static TEST_MESH_FOLD_ONCE: std::cell::Cell<Option<&'static MeshFoldOnce>> = const { std::cell::Cell::new(None) };
}

/// The registers a pass of the mesh program `hash` may come to hold for what its passes compute
/// alike; none where it is not asked for. 0 (no program entered) only with every one asked for.
pub fn mesh_fold_once_for(hash: u64) -> Option<u32> {
    let asked = mesh_fold_once();
    (asked.all || (hash != 0 && asked.programs.binary_search(&hash).is_ok())).then(|| asked.most())
}

/// What [`mesh_fold_once`] did in the translations made since the process started.
#[derive(Debug, Clone, Default)]
pub struct MeshFoldOnces {
    pub programs: u64,
    /// The memory reads in the text of their passes, before and after, and of the code put ahead.
    pub reads: u64,
    pub left: u64,
    pub ahead: u64,
    /// The registers kept through the passes.
    pub kept: u64,
    /// The programs asked for that could not be written so, by why.
    pub refused: std::collections::BTreeMap<&'static str, u64>,
}

static MESH_FOLD_ONCES: std::sync::Mutex<Option<MeshFoldOnces>> = std::sync::Mutex::new(None);

/// See [`MeshFoldOnces`].
pub fn mesh_fold_onces() -> MeshFoldOnces {
    MESH_FOLD_ONCES.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn note_mesh_fold_once(done: &Result<bitcode::once::Once, &'static str>) {
    let mut all = MESH_FOLD_ONCES.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    match done {
        Ok(done) => {
            all.programs += 1;
            all.reads += u64::from(done.reads);
            all.left += u64::from(done.left);
            all.ahead += u64::from(done.ahead);
            all.kept += u64::from(done.kept);
        }
        Err(why) => *all.refused.entry(why).or_default() += 1,
    }
}

#[cfg(test)]
mod mesh_fold_once_tests {
    use super::*;

    #[test]
    fn empty_by_default_one_for_every_mesh_by_hash_and_with_a_limit() {
        let asked = |v: &str| parse_mesh_fold_once(Some(v));
        assert_eq!(parse_mesh_fold_once(None), MeshFoldOnce::default());
        assert_eq!(asked("0"), MeshFoldOnce::default());
        assert_eq!(asked(" , ;"), MeshFoldOnce::default());
        let every = MeshFoldOnce { all: true, ..Default::default() };
        assert_eq!(asked(" 1 "), every);
        assert_eq!(asked("todos"), every);
        assert_eq!(asked("1,regs150"), MeshFoldOnce { registers: Some(150), ..every.clone() });
        assert_eq!(asked("regs"), MeshFoldOnce::default());
        let listed = MeshFoldOnce { programs: vec![0xfd08_d25a_8c75_5b78], registers: Some(90), ..Default::default() };
        assert_eq!(asked("regs90 fd08d25a8c755b78"), listed);
        static NONE: MeshFoldOnce = MeshFoldOnce { all: false, programs: Vec::new(), registers: Some(90) };
        TEST_MESH_FOLD_ONCE.set(Some(&NONE));
        assert_eq!((mesh_fold_once_for(0xfd08_d25a_8c75_5b78), mesh_fold_once_for(0)), (None, None), "a limit asks for none");
        TEST_MESH_FOLD_ONCE.set(Some(Box::leak(Box::new(listed))));
        assert_eq!(mesh_fold_once_for(0xfd08_d25a_8c75_5b78), Some(90));
        assert_eq!((mesh_fold_once_for(0), mesh_fold_once_for(1)), (None, None));
        TEST_MESH_FOLD_ONCE.set(Some(Box::leak(Box::new(every))));
        assert_eq!(mesh_fold_once_for(0), Some(bitcode::once::REGISTERS));
        TEST_MESH_FOLD_ONCE.set(None);
        assert!(!crate::SWITCHES.contains(&"LARP_MESH_FOLD_ONCE"), "in the key of the programs it names alone (`rules_for`)");
    }
}

#[cfg(test)]
mod mesh_fold_skip_tests {
    use super::*;

    #[test]
    fn empty_by_default_and_by_hash() {
        static NONE: (bool, Vec<u64>) = (false, Vec::new());
        static ALL: (bool, Vec<u64>) = (true, Vec::new());
        TEST_MESH_FOLD_SKIP.set(Some(&NONE));
        assert!(!mesh_fold_skip_for(0xfd08_d25a_8c75_5b78) && !mesh_fold_skip_for(0));
        TEST_MESH_FOLD_SKIP.set(Some(&ALL));
        assert!(mesh_fold_skip_for(0xfd08_d25a_8c75_5b78) && mesh_fold_skip_for(0));
        let one = Box::leak(Box::new((false, vec![0xfd08_d25a_8c75_5b78])));
        TEST_MESH_FOLD_SKIP.set(Some(one));
        assert!(mesh_fold_skip_for(0xfd08_d25a_8c75_5b78) && !mesh_fold_skip_for(0) && !mesh_fold_skip_for(1));
        TEST_MESH_FOLD_SKIP.set(None);
        assert!(crate::SWITCHES.contains(&"LARP_MESH_FOLD_SKIP"), "the shader cache keys it");
    }
}

/// FAVELA (23/12, s28-nascentes): the programs whose infinities are stopped where they are made, so
/// that fewer of their products are asked about under the console's zero rule
/// ([`bitcode::finite`]; `LARP_FINITE_SOURCES`, off by default). The words of its value, between
/// commas or spaces: `1` or `todos` (every program), a hash of 16 hex digits (that one), `-` and a
/// hash (not that one), what is taken for granted: `n1` (nothing), `n2` (memory holds numbers;
/// the usual) or `n3` (a sum or a product of numbers is one, too), `nan` (the infinities the
/// program itself makes a NaN of are stopped too), and `dois` (a product that still asks about
/// both factors stays as it is, for a pass behind this one that asks about many together).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FiniteSources {
    all: bool,
    only: Vec<u64>,
    not: Vec<u64>,
    trust: bitcode::finite::Trust,
    nans: bool,
    two: bool,
}

impl FiniteSources {
    fn parse(value: Option<&str>) -> Self {
        let hash = |w: &str| u64::from_str_radix(w.trim_start_matches("0x").trim_start_matches('#'), 16).ok();
        let mut asked = Self::default();
        for word in value.unwrap_or("").split([',', ';', ' ', '\t']).map(str::trim).filter(|w| !w.is_empty()) {
            match word.to_ascii_lowercase().as_str() {
                "1" | "on" | "todos" | "all" => asked.all = true,
                "0" | "off" => asked.all = false,
                "n1" => asked.trust = bitcode::finite::Trust::Nothing,
                "n2" => asked.trust = bitcode::finite::Trust::Memory,
                "n3" => asked.trust = bitcode::finite::Trust::Sums,
                "nan" => asked.nans = true,
                "dois" => asked.two = true,
                word => {
                    if let Some(h) = word.strip_prefix('-').and_then(hash) {
                        asked.not.push(h);
                    } else if let Some(h) = hash(word) {
                        asked.only.push(h);
                    }
                }
            }
        }
        asked
    }

    /// Whether any program is asked for.
    pub fn asked(&self) -> bool {
        self.all || !self.only.is_empty()
    }

    /// What is taken for granted in program `hash`, if it is one of those asked for. 0 (no program
    /// entered) only with every one asked for.
    fn of(&self, hash: u64) -> Option<bitcode::finite::Trust> {
        let on = (self.all || (hash != 0 && self.only.contains(&hash))) && !self.not.contains(&hash);
        on.then_some(self.trust)
    }
}

/// See [`FiniteSources`].
pub fn finite_sources() -> &'static FiniteSources {
    #[cfg(test)]
    if let Some(asked) = TEST_FINITE_SOURCES.with(std::cell::Cell::get) {
        return asked;
    }
    static ASKED: std::sync::OnceLock<FiniteSources> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| FiniteSources::parse(std::env::var("LARP_FINITE_SOURCES").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    /// [`finite_sources`] for the tests of this thread.
    static TEST_FINITE_SOURCES: std::cell::Cell<Option<&'static FiniteSources>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`finite_sources`] reading `value` on this thread, whatever the environment.
#[cfg(test)]
pub(crate) fn with_finite_sources<R>(value: &str, f: impl FnOnce() -> R) -> R {
    let asked: &'static FiniteSources = Box::leak(Box::new(FiniteSources::parse(Some(value))));
    crate::with_translation_setting(&TEST_FINITE_SOURCES, Some(asked), f)
}

/// What the pass may do in program `hash`, whose output `position` is a vertex's position, and
/// which is one of `vertices` or not; `None`: it is not asked for.
fn finite_sources_for(hash: u64, position: Option<u32>, vertices: bool) -> Option<bitcode::finite::Limits> {
    let asked = finite_sources();
    let after = !asked.two && !host_amd();
    Some(bitcode::finite::Limits { trust: asked.of(hash)?, after, position, vertices, nans: asked.nans })
}

/// What [`finite_sources`] did in the translations made since the process started.
#[derive(Debug, Clone, Default)]
pub struct FiniteDone {
    /// The programs it changed.
    pub programs: u64,
    /// The sources stopped, the instructions that took, and the sources left because something
    /// asks for their infinity, or because the program makes a NaN of it.
    pub sources: u64,
    pub clamps: u64,
    pub asked: u64,
    pub nans: u64,
    /// The products under the zero rule: all of them, those with nothing to ask (and with `+ 0`
    /// for the sign of a zero), with one factor asked for two, with the zero asked of the product,
    /// and as they were.
    pub ruled: u64,
    pub plain: u64,
    pub signed: u64,
    pub one: u64,
    pub after: u64,
    pub left: u64,
    /// The values written that may be an infinity still.
    pub leaks: u64,
    /// The programs that could not be written so, by why.
    pub refused: std::collections::BTreeMap<&'static str, u64>,
}

static FINITE_DONE: std::sync::Mutex<Option<FiniteDone>> = std::sync::Mutex::new(None);

/// See [`FiniteDone`].
pub fn finite_done() -> FiniteDone {
    FINITE_DONE.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn note_finite_sources(done: &Result<bitcode::finite::Stopped, &'static str>) {
    let mut all = FINITE_DONE.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    match done {
        Ok(done) => {
            all.programs += u64::from(done.sources + done.plain + done.one + done.after > 0);
            for (sum, n) in [
                (&mut all.sources, done.sources),
                (&mut all.clamps, done.clamps),
                (&mut all.asked, done.asked),
                (&mut all.nans, done.nans),
                (&mut all.ruled, done.ruled),
                (&mut all.plain, done.plain),
                (&mut all.signed, done.signed),
                (&mut all.one, done.one),
                (&mut all.after, done.after),
                (&mut all.left, done.left),
                (&mut all.leaks, done.leaks),
            ] {
                *sum += u64::from(n);
            }
        }
        Err(why) => *all.refused.entry(*why).or_default() += 1,
    }
}

#[cfg(test)]
mod finite_sources_tests {
    use super::*;
    use bitcode::finite::Trust;

    #[test]
    fn off_by_default_every_program_by_hash_all_but_one_and_what_is_taken_for_granted() {
        const TILE: u64 = 0x915e_d81e_a580_a276;
        let of = |value: &str, hash: u64| FiniteSources::parse(Some(value)).of(hash);
        assert_eq!(FiniteSources::parse(None), FiniteSources::default());
        assert!(!FiniteSources::default().asked() && FiniteSources::default().of(TILE).is_none());
        for value in ["", "0", "off", "nada", "n2", "n3", "nan", "dois", "-915ed81ea580a276", "1,0"] {
            assert!(!FiniteSources::parse(Some(value)).asked() && of(value, TILE).is_none() && of(value, 0).is_none(), "{value:?}");
        }
        let usual = Some(Trust::Memory);
        assert_eq!((of("1", TILE), of(" todos ", 0), of("ALL", 7), of("on;n2", 7)), (usual, usual, usual, usual));
        assert_eq!((of("1 n1", TILE), of("N3,todos", TILE)), (Some(Trust::Nothing), Some(Trust::Sums)));
        assert_eq!((of("915ed81ea580a276", TILE), of("#915ed81ea580a276 5", 5)), (usual, usual));
        assert_eq!((of("915ed81ea580a276", 1), of("915ed81ea580a276", 0)), (None, None));
        assert_eq!((of("todos,-915ed81ea580a276", TILE), of("todos,-915ed81ea580a276", 1)), (None, usual));
        with_finite_sources("0", || assert!(finite_sources_for(TILE, None, false).is_none() && !finite_sources().asked()));
        with_finite_sources("n3 915ed81ea580a276", || {
            let limits = finite_sources_for(TILE, Some(2), true).expect("a program asked for");
            assert_eq!((limits.trust, limits.position, limits.after, limits.nans), (Trust::Sums, Some(2), !host_amd(), false));
            assert!(limits.vertices && finite_sources_for(0, None, false).is_none());
        });
        with_finite_sources("todos dois", || {
            assert!(finite_sources_for(TILE, None, false).is_some_and(|limits| !limits.after && !limits.nans));
        });
        with_finite_sources("todos,NaN", || {
            assert!(finite_sources_for(TILE, None, false).is_some_and(|limits| limits.nans && !limits.vertices));
        });
        assert!(crate::SWITCHES.contains(&"LARP_FINITE_SOURCES"), "the shader cache keys it");
    }
}

/// What `LARP_RAW_ALIGN` asks for ([`raw_align`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawAlign {
    /// Every program.
    pub all: bool,
    /// Or these, by hash, in order.
    pub programs: Vec<u64>,
    /// The reads that only a view's shift holds back too, each in two forms behind a test of it.
    pub guards: bool,
}

/// FAVELA (22/12, s28-dicas): the programs whose raw reads through the view heap say what they begin on
/// ([`bitcode::aligned`]; `LARP_RAW_ALIGN`, off by default). Four dwords from a multiple of 16
/// bytes lie in one row, which one fetch gives. The lowering says every offset is a multiple of 4,
/// as HLSL has to, and NVIDIA's compiler then fetches the dwords apart. The same reads of the
/// same bytes: only what is said of them changes.
pub fn raw_align() -> &'static RawAlign {
    #[cfg(test)]
    if let Some(asked) = TEST_RAW_ALIGN.with(std::cell::Cell::get) {
        return asked;
    }
    static ASKED: std::sync::OnceLock<RawAlign> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| parse_raw_align(std::env::var("LARP_RAW_ALIGN").ok().as_deref()))
}

/// `LARP_RAW_ALIGN`'s value: `1` (`on`, `todos`, `all`) for every program, else program hashes (16
/// hex digits) separated by commas, spaces or semicolons. With `ditas` (`told`) among the words,
/// only what is known before the program runs; of every program where nothing else is said, and of
/// none beside `0`, `off` or a hash that cannot be read. Unreadable words are left out; `0`, `off`,
/// empty or unset: none.
fn parse_raw_align(value: Option<&str>) -> RawAlign {
    let mut asked = RawAlign { guards: true, ..RawAlign::default() };
    let mut nothing_else = true;
    for word in value.unwrap_or("").split([',', ';', ' ', '\t']).map(str::trim).filter(|w| !w.is_empty()) {
        match word.to_ascii_lowercase().as_str() {
            "0" | "off" => nothing_else = false,
            "1" | "on" | "todos" | "all" => asked.all = true,
            "ditas" | "told" => asked.guards = false,
            word => {
                nothing_else = false;
                if let Ok(h) = u64::from_str_radix(word.trim_start_matches("0x").trim_start_matches('#'), 16) {
                    asked.programs.push(h);
                }
            }
        }
    }
    asked.all |= !asked.guards && nothing_else;
    asked.programs.sort_unstable();
    asked.programs.dedup();
    asked
}

#[cfg(test)]
thread_local! {
    /// [`raw_align`] for the tests of this thread.
    static TEST_RAW_ALIGN: std::cell::Cell<Option<&'static RawAlign>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`raw_align`] reading `value` on this thread, whatever the environment.
#[cfg(test)]
pub(crate) fn with_raw_align<R>(value: &str, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<&'static RawAlign>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_RAW_ALIGN.set(self.0);
        }
    }
    let asked: &'static RawAlign = Box::leak(Box::new(parse_raw_align(Some(value))));
    let _before = Reset(TEST_RAW_ALIGN.replace(Some(asked)));
    f()
}

/// Whether the reads of program `hash` say what they begin on, and if so with the tests of the
/// views' shifts or without. 0 (no program entered) only with every one asked for. Not for AMD or
/// Intel, whose compilers read a row at once as it is: the tests would only be more code.
pub fn raw_align_for(hash: u64) -> Option<bool> {
    let asked = raw_align();
    let named = asked.all || (hash != 0 && asked.programs.binary_search(&hash).is_ok());
    (named && !host_amd() && !host_intel()).then_some(asked.guards)
}

static RAW_ALIGN_DONE: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// What [`raw_align`] did in the translations made since the process started: the programs with a
/// read that says more, the reads that always say it, those that say it on one side of a test of a
/// view's shift, and the tests.
pub fn raw_align_done() -> [u64; 4] {
    std::array::from_fn(|k| RAW_ALIGN_DONE[k].load(std::sync::atomic::Ordering::Relaxed))
}

fn note_raw_align(said: bitcode::aligned::Said) {
    let counts = [u32::from(said.always + said.guarded > 0), said.always, said.guarded, said.tests];
    for (all, n) in RAW_ALIGN_DONE.iter().zip(counts) {
        all.fetch_add(u64::from(n), std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
mod raw_align_tests {
    use super::*;

    #[test]
    fn off_by_default_every_program_or_by_hash_with_or_without_the_tests() {
        let of = |value: &str| parse_raw_align(Some(value));
        let none = RawAlign { all: false, programs: vec![], guards: true };
        assert_eq!(parse_raw_align(None), none);
        for value in ["", "0", "off", " , ;", "x"] {
            assert_eq!(of(value), none, "{value:?}");
        }
        for value in ["1", " on ", "todos", "ALL"] {
            assert_eq!(of(value), RawAlign { all: true, ..none.clone() }, "{value:?}");
        }
        for value in ["told", "ditas", "1,told"] {
            assert_eq!(of(value), RawAlign { all: true, guards: false, ..none.clone() }, "{value:?}");
        }
        // (switched off, or a hash mistyped: no program, not all of them)
        for value in ["0,ditas", "told off", "ditas,x", "told;2dc364df5d3278bg"] {
            assert_eq!(of(value), RawAlign { guards: false, ..none.clone() }, "{value:?}");
        }
        let two = vec![0x2dc3_64df_5d32_78b8, 0x7c64_9c42_2f62_08e4];
        assert_eq!(of("7c649c422f6208e4, 0x2dc364df5d3278b8"), RawAlign { programs: two.clone(), ..none.clone() });
        assert_eq!(of("told;#7c649c422f6208e4 2dc364df5d3278b8"), RawAlign { programs: two, guards: false, ..none });
        assert!(crate::SWITCHES.contains(&"LARP_RAW_ALIGN"), "the shader cache keys it");
    }

    #[test]
    fn only_the_programs_asked_for() {
        const ONE: u64 = 0x2dc3_64df_5d32_78b8;
        for value in ["0", "0,ditas", "ditas,x"] {
            with_raw_align(value, || assert!(raw_align_for(ONE).is_none() && raw_align_for(0).is_none(), "{value:?}"));
        }
        with_raw_align("1", || assert!(raw_align_for(ONE) == Some(true) && raw_align_for(0) == Some(true)));
        with_raw_align("told", || assert_eq!(raw_align_for(ONE), Some(false)));
        with_raw_align("2dc364df5d3278b8", || {
            assert!(raw_align_for(ONE) == Some(true) && raw_align_for(0).is_none() && raw_align_for(1).is_none());
        });
    }
}

/// What `LARP_ROW_VIEWS` asks for ([`row_views`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowViews {
    /// Every program.
    pub all: bool,
    /// Or these, by hash, in order.
    pub programs: Vec<u64>,
    /// The fewest fetches a test of a list's word must spare.
    pub worth: u32,
}

impl RowViews {
    /// Whether any program is asked for.
    pub fn asked(&self) -> bool {
        self.all || !self.programs.is_empty()
    }
}

/// FAVELA (23/12, s28-linha): the programs that read the title's heap by whole rows
/// ([`bitcode::rows`]; `LARP_ROW_VIEWS`, off by default). NVIDIA's compiler fetches the dwords of a
/// raw read one by one, and a structure of 16 bytes at once. The same bytes, through a second view
/// of the heap ([`row_view_slot`]), behind a test of the word that says they lie there.
pub fn row_views() -> &'static RowViews {
    #[cfg(test)]
    if let Some(asked) = TEST_ROW_VIEWS.with(std::cell::Cell::get) {
        return asked;
    }
    static ASKED: std::sync::OnceLock<RowViews> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| parse_row_views(std::env::var("LARP_ROW_VIEWS").ok().as_deref()))
}

/// Whether some program of this process reads [`row_view_slot`], so that the host makes the view.
/// Not for AMD or Intel, whose compilers read a row at once as it is: the tests would only be more
/// code.
pub fn row_views_wanted() -> bool {
    row_views().asked() && !host_amd() && !host_intel()
}

/// `LARP_ROW_VIEWS`'s value: `1` (`on`, `todos`, `all`) for every program, else program hashes (16
/// hex digits) separated by commas, spaces or semicolons; and `w<n>` among them for the fewest
/// fetches a test must spare. Unreadable words are left out; `0`, `off`, empty or unset: none.
fn parse_row_views(value: Option<&str>) -> RowViews {
    let mut asked = RowViews { all: false, programs: Vec::new(), worth: bitcode::rows::WORTH };
    for word in value.unwrap_or("").split([',', ';', ' ', '\t']).map(str::trim).filter(|w| !w.is_empty()) {
        match word.to_ascii_lowercase().as_str() {
            "1" | "on" | "todos" | "all" => asked.all = true,
            word => {
                if let Some(n) = word.strip_prefix('w') {
                    asked.worth = n.parse().unwrap_or(asked.worth).max(1);
                } else if let Ok(h) = u64::from_str_radix(word.trim_start_matches("0x").trim_start_matches('#'), 16) {
                    // (0 is no program: the word that switches it off)
                    asked.programs.extend((h != 0).then_some(h));
                }
            }
        }
    }
    asked.programs.sort_unstable();
    asked.programs.dedup();
    asked
}

#[cfg(test)]
thread_local! {
    /// [`row_views`] for the tests of this thread.
    static TEST_ROW_VIEWS: std::cell::Cell<Option<&'static RowViews>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`row_views`] reading `value` on this thread, whatever the environment.
#[cfg(test)]
pub(crate) fn with_row_views<R>(value: &str, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<&'static RowViews>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_ROW_VIEWS.set(self.0);
        }
    }
    let asked: &'static RowViews = Box::leak(Box::new(parse_row_views(Some(value))));
    let _before = Reset(TEST_ROW_VIEWS.replace(Some(asked)));
    f()
}

/// If program `hash` reads the title's heap by rows, the fewest fetches a test must spare in it. 0
/// (no program entered) only with every one asked for.
pub fn row_views_for(hash: u64) -> Option<u32> {
    let asked = row_views();
    let named = asked.all || (hash != 0 && asked.programs.binary_search(&hash).is_ok());
    (named && row_views_wanted()).then_some(asked.worth)
}

static ROW_VIEWS_DONE: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];

/// What [`row_views`] did in the translations made since the process started: the programs with a
/// read made of rows, those reads, the dwords taken out of them (the fetches they were), the rows
/// (the fetches they are where the word names a place in the heap), and the tests.
pub fn row_views_done() -> [u64; 5] {
    std::array::from_fn(|k| ROW_VIEWS_DONE[k].load(std::sync::atomic::Ordering::Relaxed))
}

#[cfg(test)]
thread_local! {
    /// What was done in the last program this thread translated with [`row_views`].
    pub(crate) static LAST_ROWED: std::cell::Cell<bitcode::rows::Rowed> = std::cell::Cell::default();
}

fn note_row_views(done: bitcode::rows::Rowed) {
    #[cfg(test)]
    LAST_ROWED.set(done);
    let counts = [u32::from(done.tests > 0), done.reads, done.dwords, done.rows, done.tests];
    for (all, n) in ROW_VIEWS_DONE.iter().zip(counts) {
        all.fetch_add(u64::from(n), std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
mod row_views_tests {
    use super::*;

    #[test]
    fn off_by_default_every_program_or_by_hash() {
        let of = |value: &str| parse_row_views(Some(value));
        let none = RowViews { all: false, programs: vec![], worth: bitcode::rows::WORTH };
        assert_eq!(parse_row_views(None), none);
        for value in ["", "0", "off", " , ;", "x", "0,0x0"] {
            assert_eq!(of(value), none, "{value:?}");
        }
        for value in ["1", " on ", "todos", "ALL"] {
            assert_eq!(of(value), RowViews { all: true, ..none.clone() }, "{value:?}");
        }
        let two = vec![0x2dc3_64df_5d32_78b8, 0x7c64_9c42_2f62_08e4];
        assert_eq!(of("7c649c422f6208e4, 0x2dc364df5d3278b8"), RowViews { programs: two.clone(), ..none.clone() });
        assert_eq!(of("w4;#7c649c422f6208e4 2dc364df5d3278b8"), RowViews { programs: two, worth: 4, ..none.clone() });
        assert_eq!(of("1,W3"), RowViews { all: true, worth: 3, ..none.clone() });
        // (a number alone switches nothing on; none, or one that cannot be read, is the usual one)
        assert_eq!((of("w3").asked(), of("1 w0").worth, of("1 wx").worth), (false, 1, none.worth));
        assert!(crate::SWITCHES.contains(&"LARP_ROW_VIEWS"), "the shader cache keys it");
    }

    #[test]
    fn only_the_programs_asked_for() {
        const ONE: u64 = 0x2dc3_64df_5d32_78b8;
        for value in ["0", "off", "w2"] {
            with_row_views(value, || {
                assert!(!row_views_wanted() && row_views_for(ONE).is_none() && row_views_for(0).is_none(), "{value:?}");
            });
        }
        with_row_views("1", || assert!(row_views_for(ONE) == Some(bitcode::rows::WORTH) && row_views_for(0).is_some()));
        with_row_views("2dc364df5d3278b8,w3", || {
            assert!(row_views_wanted() && row_views_for(ONE) == Some(3));
            assert!(row_views_for(0).is_none() && row_views_for(1).is_none());
        });
    }

    /// The slot of the view of rows is one of the heap's own, and no other's.
    #[test]
    fn the_view_of_rows_has_a_slot_of_its_own() {
        assert!(row_view_slot() > loop_report_slot() + 1, "the host's empty structure lies after the loop report");
    }
}

/// Folded programs the uniform cache changed, and the words of shared memory it made, since
/// the process started (the proof line).
pub static FOLD_CACHE_PROGRAMS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// See [`FOLD_CACHE_PROGRAMS`]: instructions taken out of the loops (after merging).
pub static FOLD_CACHE_MOVED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// See [`FOLD_CACHE_PROGRAMS`]: words of shared memory.
pub static FOLD_CACHE_WORDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
mod fold_cache_programs_tests {
    use super::*;

    #[test]
    fn the_list_reads_hashes_the_vegetation_name_and_all() {
        assert_eq!(parse_fold_cache_programs(None), (false, vec![]));
        assert_eq!(parse_fold_cache_programs(Some(" ;, ")), (false, vec![]));
        let mut veg = FOLD_CACHE_VEGETATION.to_vec();
        veg.sort_unstable();
        assert_eq!(parse_fold_cache_programs(Some("vegetacao")), (false, veg.clone()));
        assert_eq!(parse_fold_cache_programs(Some("VEGETACAO, ff2afa5e9a460ff0")), (false, veg));
        assert_eq!(parse_fold_cache_programs(Some("todos")), (true, vec![]));
        assert_eq!(parse_fold_cache_programs(Some("#9b330a4c15bc3e97 nada")), (false, vec![0x9b33_0a4c_15bc_3e97]));
    }
}

/// Whether `s_barrier` omits the global UAV memory fence bit when CFG reachability proves no UAV
/// store/atomic can reach that barrier (`LARP_SMART_BARRIER=1`, opt-in).
pub fn smart_barrier() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_SMART_BARRIER")
            .ok()
            .as_deref()
            .map(str::trim)
            .is_some_and(|v| v == "1")
    })
}

/// `LARP_SHADER_LOOP_LIMIT`'s value; the default when it is unset,
/// unreadable or 0.
fn parse_loop_limit(value: Option<&str>) -> u32 {
    let parsed = value
        .map(str::trim)
        .and_then(|v| match v.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => v.parse().ok(),
        });
    match parsed {
        Some(n) if n > 0 => n,
        _ => lower::LOOP_LIMIT,
    }
}

/// The digest D3D12 checks in a DXBC container's header (bytes 4..20): the
/// hash of the container's bytes from 20 on, as translations carry it
/// (`container::hash`). For containers made elsewhere (shader replacement).
pub fn container_digest(container: &[u8]) -> [u8; 16] {
    container::hash(container.get(20..).unwrap_or_default())
}

/// A translated shader and what the host binds for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostShader {
    pub stage: HwStage,
    /// The DXIL container, hashed as D3D12 expects.
    pub dxil: Vec<u8>,
    /// The user-data dwords the shader reads.
    pub user_data: Vec<UserData>,
    /// Immediate samplers: the four sampler words of `s<n>`.
    pub samplers: Vec<[u32; 4]>,
    /// The same samplers decoded, `s<n>` at position n: the static sampler
    /// descriptions the host's root signature declares.
    pub static_samplers: Vec<StaticSampler>,
    /// Root CBVs the shader reads: root parameter indices, each bound as
    /// `b<index>` in [`ROOT_CBV_SPACE`].
    pub root_cbvs: Vec<u8>,
    /// Root SRVs (raw buffers) the shader reads: `t<index>` in
    /// [`ROOT_CBV_SPACE`].
    pub root_srvs: Vec<u8>,
    /// Root UAVs (raw buffers) the shader reads or writes: `u<index>` in
    /// [`ROOT_CBV_SPACE`].
    pub root_uavs: Vec<u8>,
    /// Heap descriptors that can be selected from root state at bind time.
    pub root_indexed_views: Vec<crate::resource::RootIndexedView>,
    /// Table descriptors (root parameter, dword in the table), in order,
    /// whose buffer the shader moves sixteen bits a channel through as
    /// unsigned integers, through an unsigned handle: every access through
    /// the place is a d16
    /// typed access (`buffer_load_format_d16_*`, `buffer_store_format_d16_*`)
    /// or a format load whose result the code reads only as halves, and the
    /// program picks nothing from that table at run time. On the console
    /// those 16 bits move as they are through a 16-bit integer view (the
    /// title's `R16G16B16A16_UINT` and `R16_UINT` buffers) and a 16-bit
    /// float one alike; an unsigned view carries them unchanged, and the
    /// host shows a 16-bit float or signed buffer view at these places as
    /// the unsigned format of the same layout.
    pub half_views: Vec<(u8, u32)>,
    /// The accesses lowered so, for the log.
    pub half_accesses: u32,
    /// A console wave64 compute program run as two host waves of 32 that meet at a group
    /// barrier around its LDS accesses (`lower::Lower::split_lds`): the meetings made, and
    /// those left out where no LDS write can lie since the halves last met
    /// (`lower::lds_left_out`). Zero for every other program.
    pub lds_meetings: [u32; 2],
    /// The tables' constant views the program reads, each one it loads from
    /// a fixed place in a table ([`SLOT_TABLES`]): root parameter, dword of
    /// the view in its table, the end of the bytes it reads there at
    /// offsets fixed in its code, and the number of its reads at offsets
    /// the code computes. For the host's diagnostics: the reads past a
    /// view's size.
    pub constant_reads: Vec<(u8, u32, u32, u32)>,
    /// The table entries (root parameter, entry) whose dword the program
    /// takes as a view's heap slot alone: it reads the view's descriptor as
    /// numbers (its size), or reads or writes the view through a handle that
    /// is no raw shader view's. With
    /// [`EVERY_ENTRY`] for the entry: any entry of the table (it reaches
    /// the table for such a use at a place its code does not fix). At
    /// every other entry the host may name a buffer view's bytes where they
    /// lie in place of a view ([`BYTES_IN_HEAP`]): the program makes only
    /// raw handles of it, which take the dword either way, or none.
    pub slot_views: Vec<(u8, u32)>,
    /// The table constant views promoted to root CBVs of their own
    /// (`LARP_PROMOTE_TABLE_CBV`, off by default): register
    /// `b<PROMOTED_CBV_BASE + k>` in [`ROOT_CBV_SPACE`], root parameter
    /// of the table, dword of the view in its table. The shader reads
    /// them with `cbufferLoadLegacy` (the constant cache) instead of
    /// through the table's list ([`SLOT_TABLES`]); the host binds the
    /// view's bytes at that register for every draw. Each register is
    /// also in [`Self::root_cbvs`]. After skuza-oss/vodka v0.7.2
    /// (60e4ffd2, Whiskey promoted bindings, GPL-3.0); only the static
    /// constant views are promoted here, and with `LARP_PROMOTE_TABLE_SRV_CB`
    /// the buffer views read only by scalar loads at fixed offsets, whose
    /// dword carries [`PROMOTED_SRV`].
    pub promoted_cbvs: Vec<(u8, u8, u32)>,
    /// The table entries (root parameter, entry) whose list word the program
    /// reads from a block of constants (`LARP_LIST_BLOCK`, off by default):
    /// dword `k` of `b<SLOT_LIST_BLOCK>` in [`ROOT_CBV_SPACE`] is the word of
    /// entry `k` here. The host writes the block at each bind. The register
    /// is also in [`Self::root_cbvs`]; empty: no block.
    pub list_block: Vec<(u8, u32)>,
}

/// The entry of [`HostShader::slot_views`] that stands for every entry of
/// its table.
pub const EVERY_ENTRY: u32 = u32::MAX;

impl HostShader {
    /// Size of the user-data buffer the shader declares, in dwords (a
    /// multiple of 4; 0 when it reads none). Root constants must cover it.
    pub fn user_data_dwords(&self) -> u32 {
        user_dwords(&self.user_data)
    }

    /// The dwords of the host's root signature this stage takes
    /// (`larp-gpu`'s `HostPipeline::new`): its user data as root
    /// constants, 2 for each root descriptor and 1 for each one-view
    /// table. A root signature holds 64.
    pub fn root_dwords(&self) -> u32 {
        root_dwords(self.user_data_dwords(), &self.root_cbvs, &self.root_srvs, &self.root_uavs)
    }
}

/// [`HostShader::user_data_dwords`] of `user_data`.
fn user_dwords(user_data: &[UserData]) -> u32 {
    user_data.iter().map(|u| u.index + 1).max().unwrap_or(0).next_multiple_of(4)
}

/// [`HostShader::root_dwords`]: `user` dwords of user data and these root
/// views. As the host makes them: one-view tables for our lists
/// ([`SLOT_TABLES`]) and the title's root UAVs, root descriptors for
/// everything else (the title's root CBVs and SRVs, the promoted table
/// constant views, our directory of memory, strides, shifts, fault notes,
/// ray tracing's structures, counts and positions).
fn root_dwords(user: u32, cbvs: &[u8], srvs: &[u8], uavs: &[u8]) -> u32 {
    let descriptor_uav = |s: u8| {
        s == SLOT_FAULTS
            || s == sites::SLOT_RT_COUNTS
            || s == sites::SLOT_POOL
            || s.checked_sub(sites::SLOT_INSTANCES).is_some_and(|k| k < sites::RTAS_VIEWS)
    };
    let srvs: u32 = srvs.iter().map(|&s| if s == SLOT_TABLES { 1 } else { 2 }).sum();
    let uavs: u32 = uavs.iter().map(|&s| if descriptor_uav(s) { 2 } else { 1 }).sum();
    user + 2 * cbvs.len() as u32 + srvs + uavs
}

#[cfg(test)]
mod root_dwords_tests {
    use super::*;

    #[test]
    fn tables_cost_one_and_root_descriptors_two() {
        assert_eq!(root_dwords(0, &[], &[], &[]), 0);
        // Our lists: a one-view table; our memory directory: a descriptor.
        assert_eq!(root_dwords(8, &[], &[SLOT_TABLES, SLOT_MEMORY], &[]), 8 + 1 + 2);
        // The title's root UAV: a table; fault notes, counts, positions: descriptors.
        assert_eq!(root_dwords(0, &[], &[], &[3]), 1);
        assert_eq!(root_dwords(0, &[], &[], &[SLOT_FAULTS, sites::SLOT_RT_COUNTS, sites::SLOT_POOL]), 6);
        assert_eq!(root_dwords(0, &[], &[], &[sites::SLOT_INSTANCES + sites::RTAS_VIEWS - 1]), 2);
        // Root CBVs, the promoted ones among them.
        assert_eq!(root_dwords(4, &[0, PROMOTED_CBV_BASE, PROMOTED_CBV_BASE + 1], &[], &[]), 4 + 6);
    }
}

/// One dword of user data and the root parameter that fills it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserData {
    /// Dword in the user-data buffer (the console's user-data index).
    pub index: u32,
    /// Root parameter index in the title's root signature.
    pub slot: u8,
    /// `Constants` or `Table` (see the module notes for the value).
    pub root: RootType,
    /// Dword within the parameter.
    pub dword: u32,
}

/// FAVELA s27-shader (22/12): the programs a switch names: none, every one, or a list of
/// hashes (sorted). See [`parse_programs`].
#[derive(Clone, PartialEq, Eq)]
pub enum Programs {
    None,
    All,
    These(Vec<u64>),
}

impl std::fmt::Debug for Programs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Programs::None => f.write_str("none"),
            Programs::All => f.write_str("all"),
            Programs::These(list) => f.write_str(&list.iter().map(|h| format!("{h:016x}")).collect::<Vec<_>>().join(",")),
        }
    }
}

impl Programs {
    /// Whether the program `hash` is named; 0 (no program entered) only by `All`.
    pub fn has(&self, hash: u64) -> bool {
        match self {
            Programs::None => false,
            Programs::All => true,
            Programs::These(list) => hash != 0 && list.binary_search(&hash).is_ok(),
        }
    }
}

/// A switch's program list: hashes (16 hex digits) separated by commas, semicolons or spaces;
/// `padrao` stands for `usual`, `todos` for every program. Empty, `0`, `off` or `nenhum`: none.
/// Unreadable entries are left out.
fn parse_programs(value: Option<&str>, usual: &[u64]) -> Programs {
    let mut out = Vec::new();
    for item in value.unwrap_or("").split([',', ';', ' ', '\t']).filter(|s| !s.is_empty()) {
        if ["todos", "all"].iter().any(|w| item.eq_ignore_ascii_case(w)) {
            return Programs::All;
        }
        if ["0", "off", "nenhum", "none"].iter().any(|w| item.eq_ignore_ascii_case(w)) {
            continue;
        }
        if ["1", "on", "padrao"].iter().any(|w| item.eq_ignore_ascii_case(w)) {
            out.extend_from_slice(usual);
        } else {
            // (a whole hash only: a shortened one would name no program and say nothing)
            let digits = item.trim_start_matches('#').trim_start_matches("0x");
            if let (16, Ok(h)) = (digits.len(), u64::from_str_radix(digits, 16)) {
                out.push(h);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    if out.is_empty() { Programs::None } else { Programs::These(out) }
}

/// What `LARP_LDS_JOIN=padrao` names: the programs whose meetings are most of what they wait
/// for (static counts of 22/12, by a mirror of the rule): CS_WriteRTClassificationResults (422
/// barriers to 20), CS_CalcRTClassificationListCounts (424 to 21),
/// CS_ComputeLuminanceBilateralGrid (18 to 2). Waits passed fall far less (about 14, 14 and 11 %):
/// the ones left stand in the loops.
pub const LDS_JOIN_USUAL: &[u64] = &[0x4e9b_58cc_637d_9272, 0x6735_3810_417f_6c19, 0xfd46_5200_3220_8bed];

/// `LARP_LDS_JOIN` (FAVELA s27-shader, 22/12; off unless set): in the programs named, a group
/// barrier the lowering made for the host waves of a split console wave to meet at is left out
/// where nothing on one side of it can disturb anything on the other
/// (`bitcode::meetings`). In the key of the programs it names ([`rules_for`]) and of no other.
pub fn lds_join() -> &'static Programs {
    static LIST: std::sync::OnceLock<Programs> = std::sync::OnceLock::new();
    LIST.get_or_init(|| parse_programs(std::env::var("LARP_LDS_JOIN").ok().as_deref(), LDS_JOIN_USUAL))
}

#[cfg(test)]
mod program_list_tests {
    use super::{LDS_JOIN_USUAL, Programs, parse_programs};

    #[test]
    fn lists_name_whole_hashes_only() {
        for none in [None, Some(""), Some("0"), Some("off"), Some("4e9b58cc"), Some("lixo")] {
            assert_eq!(parse_programs(none, LDS_JOIN_USUAL), Programs::None);
        }
        assert_eq!(parse_programs(Some("todos"), &[]), Programs::All);
        let these = parse_programs(Some("#67353810417f6c19, 0x4e9b58cc637d9272"), &[]);
        assert_eq!(format!("{these:?}"), "4e9b58cc637d9272,67353810417f6c19");
        assert!(these.has(0x4e9b_58cc_637d_9272) && !these.has(0) && !these.has(1));
        assert!(parse_programs(Some("padrao"), LDS_JOIN_USUAL).has(0xfd46_5200_3220_8bed));
    }
}

/// [`lds_join`] for the program `hash`.
pub fn lds_join_for(hash: u64) -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LDS_JOIN.with(std::cell::Cell::get) {
        return on;
    }
    lds_join().has(hash)
}

/// What `LARP_EARLY_READS=padrao` names: the compute programs whose reads stand furthest behind
/// branches, by the rough clock of `bitcode::opt::EARLY` weighed with their time on the card (three
/// places of the city, 22/12): of about 180 programs that change at all, the first few make most
/// of it. A guess to start from: the card has not been asked yet.
pub const EARLY_READS_USUAL: &[u64] = &[
    0x915e_d81e_a580_a276, 0xf0c9_1b4d_2578_f5bf, 0x2dc3_64df_5d32_78b8, 0xbad0_1f53_f532_48e5,
    0x2561_af95_77c4_7289, 0xaff8_936d_b591_82b7, 0x8bbc_bda6_008e_aa37, 0xfd46_5200_3220_8bed,
    0x5a51_983c_7d66_607b, 0x2f03_a2df_1050_3cef, 0x7188_3e40_620a_567a, 0x1171_43a2_78e9_a631,
    0xa53a_7977_fe76_2268, 0x488b_12f5_81b3_7bfc, 0xba8d_7e91_86d1_3c60, 0x6d7f_e774_5ab9_c6d8,
    0x34fb_51b8_a031_2e82, 0xf22a_76fc_b967_ee59, 0x940c_2635_dc13_12f4, 0x2fe0_7814_6e70_45ff,
    0x4e65_e428_0be4_7b4b, 0x7168_dd78_1ca7_efb9, 0x6a62_009b_c6a4_146e, 0x6bb4_93a3_9685_ddcc,
    0x4268_3eeb_ec08_1520, 0x7800_2af1_74ef_11fc, 0xab61_9d0b_7b76_84d2, 0x3b47_1c12_2be7_9b3e,
];

/// `LARP_EARLY_READS` (FAVELA s28-demora, 22/12; off unless set): in the compute programs named, the
/// reads that wait for a branch only because of where they stand go up above it
/// (`bitcode::opt::EARLY`). In the key of the programs it names ([`rules_for`]) and of no other.
pub fn early_reads() -> &'static Programs {
    static LIST: std::sync::OnceLock<Programs> = std::sync::OnceLock::new();
    LIST.get_or_init(|| parse_programs(std::env::var("LARP_EARLY_READS").ok().as_deref(), EARLY_READS_USUAL))
}

/// `LARP_EARLY_READS_HOW`: which reads [`early_reads`] is about. 1: those every lane above the
/// branch makes anyway. 2 (unset): those of a branch that may not be taken too, at one place for
/// the whole group, through a view that is read there anyway. 3: at a place of each lane's own too.
pub fn early_reads_how() -> u32 {
    static HOW: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *HOW.get_or_init(|| parse_early_reads_how(std::env::var("LARP_EARLY_READS_HOW").ok().as_deref()))
}

fn parse_early_reads_how(value: Option<&str>) -> u32 {
    match value.map(str::trim) {
        Some("1") => 1,
        Some("3") => 3,
        _ => 2,
    }
}

/// The passes of [`early_reads`] for the program `hash`; 0 where it is not named.
pub(crate) fn early_reads_passes(hash: u64) -> u32 {
    #[cfg(test)]
    if let Some(passes) = TEST_EARLY_READS.with(std::cell::Cell::get) {
        return passes;
    }
    if early_reads().has(hash) { early_passes(early_reads_how()) } else { 0 }
}

fn early_passes(how: u32) -> u32 {
    use bitcode::opt::{EARLY, EARLY_LANES, EARLY_UNIFORM};
    match how {
        1 => EARLY,
        3 => EARLY | EARLY_UNIFORM | EARLY_LANES,
        _ => EARLY | EARLY_UNIFORM,
    }
}

/// What `LARP_EARLY_READS_MESH=padrao` names: the mesh programs of two places of the city with
/// something to gain by the rough clock of `bitcode::opt::EARLY`, past the reads every lane makes
/// anyway (those a driver takes up by itself), weighed with the time on the card of the draws they
/// are in, their pixel programs' too (the map of 21/12: the balcony on Ultra, the gas station with
/// the sun's shadows on low, so that the shadow's programs weigh too little there). The rule: reach
/// 3 takes 0.05 or more of the clock of reach 1 off that reach 2 does not, for 30 guessed reads at
/// most. Left out are those whose branches are the material's to take (the wind of the vegetation,
/// above all): where none is taken, their reads would be for nothing.
///
/// By hand: `4adfa13b` and `fa746ce8`, two shadow meshes of the vegetation
/// ([`FOLD_CACHE_VEGETATION`]), are out though the rule has them (9 and 18 reads on a guess).
/// `b7a81f5b`, of that family too, is in: one read on a guess. The last three are in just under the
/// rule (0.037 to 0.039), for one or two reads on a guess in the first two, which are among the
/// draws that take longest. A guess to start from, as [`EARLY_READS_USUAL`] is.
pub const EARLY_READS_MESH_USUAL: &[u64] = &[
    0x29f7_805f_fefc_2e63, 0x867e_5203_05f7_03b2, 0xe59d_263e_a2af_2987, 0xda22_b2ad_fd4f_76d3,
    0x18bb_b989_c875_c8fb, 0xba98_65c7_1b8d_1947, 0xc894_89af_d89e_e7f0, 0x45f0_8139_6c2c_59ba,
    0x674e_860f_9713_b8ce, 0xb683_7618_1e9c_8b2f, 0xf0c7_efd2_aceb_2aaa, 0xc7ed_e3ef_60c9_fa72,
    0xb7a8_1f5b_96f4_ca93, 0x6b57_e37f_e499_c6e7, 0xba8d_52f4_ea1a_1bac, 0x8c8f_0165_ddd5_199d,
    0xdb87_5f50_a166_bd91, 0x3b40_8d7e_675f_ddc5, 0xcf43_bdbf_c75c_9296, 0x690b_1a0a_50bf_cbe1,
    0x38ad_582f_523f_d7cf, 0xdbbc_6ccc_5696_3935, 0x8883_8524_63c3_c70d, 0xaf6d_42b8_0481_c3a5,
    0xf698_acc9_d4fa_6bba, 0xadb3_ace5_98f9_5ee2, 0xea2e_adde_5509_0b27, 0x3c58_e939_3d9e_4736,
    0x5987_4b28_fd64_363d, 0xa03d_ed4d_f6fa_7f8e, 0x0bd4_d80a_d23b_106b, 0x480d_53fc_4810_7a50,
    0x1205_b8f2_c7f6_b1ad, 0xc962_201c_ddbd_d7dd, 0x9d63_a413_75b8_2d3e, 0x6308_3c77_7948_927a,
    0x857b_2e13_c9cc_107f, 0x53a2_a19c_f91c_6088, 0x3033_2cf8_7c4e_0eae, 0x4f23_fd8d_9948_2703,
    0x80e6_426b_cce9_ceb7, 0x005f_e88e_c1bd_c0c7, 0x0a2e_a81c_a59d_6510, 0xfd08_d25a_8c75_5b78,
    0x235e_5686_9c1e_a883,
];

/// `LARP_EARLY_READS_MESH` (FAVELA s28-malha15, 23/12; off unless set): [`early_reads`] in the mesh
/// programs named. Few mesh groups live on the card at a time (their outputs take the room), so a
/// draw too lasts as long as its groups wait for their reads. The matrices of a vertex's second,
/// third and fourth bone stand each behind the test of its weight, and so behind the bone before,
/// though their places are known long before. In the key of the programs it names
/// ([`rules_for`]) and of no other.
pub fn early_reads_mesh() -> &'static Programs {
    static LIST: std::sync::OnceLock<Programs> = std::sync::OnceLock::new();
    LIST.get_or_init(|| parse_programs(std::env::var("LARP_EARLY_READS_MESH").ok().as_deref(), EARLY_READS_MESH_USUAL))
}

/// `LARP_EARLY_READS_MESH_HOW`: which reads [`early_reads_mesh`] is about, by the numbers of
/// [`early_reads_how`]; 3 unless set (a bone's matrix is at a place of each lane's own).
pub fn early_reads_mesh_how() -> u32 {
    static HOW: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *HOW.get_or_init(|| parse_early_reads_mesh_how(std::env::var("LARP_EARLY_READS_MESH_HOW").ok().as_deref()))
}

fn parse_early_reads_mesh_how(value: Option<&str>) -> u32 {
    match value.map(str::trim) {
        Some("1") => 1,
        Some("2") => 2,
        _ => 3,
    }
}

/// The passes of [`early_reads_mesh`] for the program `hash`; 0 where it is not named.
pub(crate) fn early_reads_mesh_passes(hash: u64) -> u32 {
    #[cfg(test)]
    if let Some(passes) = TEST_EARLY_READS_MESH.with(std::cell::Cell::get) {
        return passes;
    }
    if early_reads_mesh().has(hash) { early_passes(early_reads_mesh_how()) } else { 0 }
}

/// What [`early_reads`] and [`early_reads_mesh`] did since the start, in the translations made in
/// this run (one read from the disk cache runs no pass): programs changed, reads that went up and
/// are made anyway, reads that went up out of a branch that may not be taken, and instructions of
/// their places that went with them.
pub fn early_reads_done() -> [u64; 4] {
    bitcode::opt::early_done()
}

/// Runs `f` with [`early_reads_passes`] saying `passes` for every program on the current thread
/// (tests only; restores what was before on unwind).
#[cfg(test)]
pub(crate) fn with_early_reads<R>(passes: u32, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<u32>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_EARLY_READS.with(|c| c.set(self.0));
        }
    }
    let _guard = Reset(TEST_EARLY_READS.with(|c| c.replace(Some(passes))));
    f()
}

/// [`with_early_reads`], for [`early_reads_mesh_passes`].
#[cfg(test)]
pub(crate) fn with_early_reads_mesh<R>(passes: u32, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<u32>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_EARLY_READS_MESH.with(|c| c.set(self.0));
        }
    }
    let _guard = Reset(TEST_EARLY_READS_MESH.with(|c| c.replace(Some(passes))));
    f()
}

#[cfg(test)]
mod early_reads_tests {
    use super::bitcode::opt::{ALL, EARLY, EARLY_LANES, EARLY_UNIFORM};
    use super::{EARLY_READS_USUAL, Programs, early_passes, parse_early_reads_how, parse_programs};

    #[test]
    fn nothing_is_named_unless_asked_and_the_reach_is_read_from_its_own_switch() {
        for none in [None, Some(""), Some("0"), Some("off"), Some("nenhum")] {
            assert_eq!(parse_programs(none, EARLY_READS_USUAL), Programs::None);
        }
        let usual = parse_programs(Some("padrao"), EARLY_READS_USUAL);
        let Programs::These(list) = &usual else { panic!("{usual:?}") };
        assert_eq!(list.len(), EARLY_READS_USUAL.len(), "a program named twice");
        assert!(usual.has(0x915e_d81e_a580_a276) && !usual.has(0));
        for (value, how) in [(None, 2), (Some(""), 2), (Some("lixo"), 2), (Some("2"), 2), (Some(" 1 "), 1), (Some("3"), 3)] {
            assert_eq!(parse_early_reads_how(value), how, "{value:?}");
        }
        assert_eq!([1, 2, 3].map(early_passes), [EARLY, EARLY | EARLY_UNIFORM, EARLY | EARLY_UNIFORM | EARLY_LANES]);
        assert_eq!(early_passes(3) & ALL, 0, "LARP_SHADER_OPT cannot ask for it");
    }

    /// `LARP_EARLY_READS_MESH`: off unless asked for, with a list and a reach of its own.
    #[test]
    fn the_meshes_have_a_list_and_a_reach_of_their_own() {
        use super::{
            EARLY_READS_MESH_USUAL, early_reads_mesh, early_reads_mesh_passes, parse_early_reads_mesh_how, with_early_reads_mesh,
        };
        for none in [None, Some(""), Some("0"), Some("off")] {
            assert_eq!(parse_programs(none, EARLY_READS_MESH_USUAL), Programs::None);
        }
        let usual = parse_programs(Some("padrao"), EARLY_READS_MESH_USUAL);
        let Programs::These(list) = &usual else { panic!("{usual:?}") };
        assert_eq!(list.len(), EARLY_READS_MESH_USUAL.len(), "a program named twice");
        assert!(usual.has(0x29f7_805f_fefc_2e63) && !usual.has(0));
        assert!(!usual.has(0x4adf_a13b_ea1c_556a) && !usual.has(0xfa74_6ce8_f67d_ac96), "the vegetation's shadow");
        assert!(EARLY_READS_MESH_USUAL.iter().all(|h| !EARLY_READS_USUAL.contains(h)));
        for (value, how) in [(None, 3), (Some(""), 3), (Some("lixo"), 3), (Some("1"), 1), (Some(" 2 "), 2), (Some("3"), 3)] {
            assert_eq!(parse_early_reads_mesh_how(value), how, "{value:?}");
        }
        assert_eq!((early_reads_mesh(), early_reads_mesh_passes(list[0])), (&Programs::None, 0), "off unless asked for");
        assert_eq!(with_early_reads_mesh(EARLY, || early_reads_mesh_passes(0)), EARLY);
        assert_eq!(early_reads_mesh_passes(0), 0);
    }
}

/// The programs `LARP_MASK_BY_PATH` names ([`mask_by_path`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaskByPath {
    /// Every pixel program.
    pub pixels: bool,
    /// These besides, of any stage.
    pub programs: Programs,
}

/// `LARP_MASK_BY_PATH` (FAVELA s28-pixel, 23/12; off unless set): in the programs named, a lane
/// mask (EXEC as an instruction's guard, a branch's condition, the mask of a select) is lowered
/// as what is left to ask of it in the lanes that get to where it is read
/// (`structure::Reordered::known`), not as the whole function of every compare it was made of.
///
/// The console keeps EXEC in a register: `s_andn2 exec, saved, exec` is one scalar instruction
/// for the wave. Here each lane works its bit out of the compares, and at the end of a ladder of
/// tests (which of twenty materials packs its extra channels) that bit is "none of the tests
/// before", asked again at each read of it, though the branches the lane came by have said all of
/// it: a car's pixel program had 1,600 `select i1` of 14,300 instructions, a quarter of the
/// card's own code for it, 480 of them for one mask (counted 23/12).
///
/// The same in every lane that gets there (the function is exact where the block's path
/// condition holds, and no other lane runs the block), over no value the mask did not read. (A lane
/// the iteration limit put out of a loop is one the path condition is wrong of; the guards and
/// branches made without this switch take it at its word too, `structure::Bools::given`.)
/// `1` (or `pixel`): every pixel program; `todos`: every program; or hashes. In the key of the
/// programs it names ([`rules_for`]) and of no other.
pub fn mask_by_path() -> &'static MaskByPath {
    static ASKED: std::sync::OnceLock<MaskByPath> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| parse_mask_by_path(std::env::var("LARP_MASK_BY_PATH").ok().as_deref()))
}

fn parse_mask_by_path(value: Option<&str>) -> MaskByPath {
    let words = |s: &str| ["1", "on", "padrao", "pixel"].iter().any(|w| s.eq_ignore_ascii_case(w));
    let all = value.unwrap_or("").split([',', ';', ' ', '\t']).filter(|s| !s.is_empty());
    let (pixels, others): (Vec<&str>, Vec<&str>) = all.partition(|s| words(s));
    MaskByPath { pixels: !pixels.is_empty(), programs: parse_programs(Some(&others.join(",")), &[]) }
}

/// [`mask_by_path`] for the program `hash`, a pixel program or not.
pub fn mask_by_path_for(hash: u64, pixel: bool) -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_MASK_BY_PATH.with(std::cell::Cell::get) {
        return on;
    }
    let asked = mask_by_path();
    asked.pixels && pixel || asked.programs.has(hash)
}

/// The bits of `LARP_PS_KILL` ([`ps_kill`]).
pub mod kill {
    /// A kill in a branch only some lanes of a quad took, where a lane cannot ask the others and
    /// all of them went on to the end: the killed ones are discarded there.
    pub const AT_ONCE: u8 = 1;
    /// A kill with next to nothing behind it: its quad is not asked there. The killed lanes go on
    /// to the export right behind, which discards them as it does with the switch off.
    pub const LAST: u8 = 2;
    /// The first join of the live mask past such a kill as `AT_ONCE`'s where the lanes of a quad are
    /// together again: the lanes of a quad with no live lane leave there. That the console has them
    /// out of EXEC by then (`s_wqm` of the live mask) is taken as given: nothing here looks for it.
    /// Not on an AMD host (`ps_kill_for`).
    pub const TOGETHER: u8 = 4;
    pub const ALL: u8 = AT_ONCE | LAST | TOGETHER;
}

/// `LARP_PS_KILL` (FAVELA s28-pixel, 23/12; off unless set): where a pixel program's killed lanes
/// stop, a sum of [`kill`]'s bits (`1` + `2` + `4`; `7` all of them).
///
/// The console clears the killed lanes from its live mask at the kill, leaves when the wave has
/// none left, and goes on with EXEC widened to the quads that still have one: the pixels of a dead
/// quad cost nothing from there on. Here a lane leaves with its quad where the four are together
/// at the kill (`Lower::quad_live`); a kill in a branch only some of them took (a leaf's alpha
/// test: a third of the way into a tree's program) left them all running to the end, and a kill
/// just before the export asked the quad (four lane reads) for nothing.
///
/// What is drawn is the same: a killed pixel writes nothing either way, and the ones that go on
/// for their quad's derivatives still do (a discarded pixel runs on as a helper). In the key of
/// the pixel programs ([`rules_for`]) and of no other. An AMD host does not get all of it
/// (`ps_kill_for`).
pub fn ps_kill() -> u8 {
    static ASKED: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    let asked = *ASKED.get_or_init(|| parse_ps_kill(std::env::var("LARP_PS_KILL").ok().as_deref()));
    ps_kill_for(asked, lower::host_amd())
}

/// What a host does of the bits `asked`: an AMD one leaves [`kill::TOGETHER`] out. That bit asks a
/// quad for its live lanes (`isHelperLane`, four `QuadReadLaneAt`) and has dead ones leave, in
/// programs that did not before: the form that removed AMD devices under Windows ([`NoLiveQuads`]),
/// which only the programs of a short list are kept from.
fn ps_kill_for(asked: u8, amd: bool) -> u8 {
    if amd { asked & !kill::TOGETHER } else { asked }
}

/// A sum of [`kill`]'s bits; anything else is off.
fn parse_ps_kill(value: Option<&str>) -> u8 {
    value.and_then(|v| v.trim().parse::<u8>().ok()).filter(|&v| v <= kill::ALL).unwrap_or(0)
}

/// [`ps_kill`] for this thread's tests or this run.
pub(crate) fn ps_kill_now() -> u8 {
    #[cfg(test)]
    if let Some(bits) = TEST_PS_KILL.with(std::cell::Cell::get) {
        return bits;
    }
    ps_kill()
}

/// The bits of `LARP_PS_HALVES` ([`ps_halves`]).
pub mod halves {
    /// An interpolated half (`v_interp_p2_f16`) is the f32 the host interpolates with the 13 bits a
    /// half has no room for cleared (MODE's round toward zero, which the title sets there) or as
    /// the host's conversion rounds it, and what reads it as an f32 takes the f32. Where that saves
    /// something (`inputs_pay`).
    pub const INPUTS: u8 = 1;
    /// An f32 narrowed to a native half that is a NaN is the host's NaN (the safe form,
    /// [`native_fp16_safe`](super::native_fp16_safe), puts the console's sign and payload back).
    pub const NANS: u8 = 2;
    pub const ALL: u8 = INPUTS | NANS;

    /// Whether [`INPUTS`] has anything to save where MODE rounds toward zero (`rtz`) or to nearest
    /// even and the program's halves are native ones or numbers: not to nearest even without native
    /// halves, nor on an AMD host without them, whose own conversion rounds toward zero in one
    /// operation (`Lower::f16_bits`), which the cut would only be added to.
    pub(crate) fn inputs_pay(rtz: bool, native: bool, amd: bool) -> bool {
        native || rtz && !amd
    }
}

/// `LARP_PS_HALVES` (FAVELA s28-pixel, 23/12; off unless set): how a pixel program's 16-bit floats
/// are made of f32 ones, a sum of [`halves`]' bits (`1` + `2`; `3` both).
///
/// The title interpolates most of a material's attributes as halves rounded toward zero, which no
/// host instruction does, so each of them went by the bits of the number: 26 operations with six
/// compares and six selects, at the head of the program, for every pixel. That was a fifth of the
/// instructions of a grass pixel, and the NaN put back after each `fptrunc` a fifth of a program
/// of 16-bit arithmetic (counted 23/12).
///
/// `1` gives the console's half bit for bit where it is a normal one (from 2^-14 on); below that it
/// may be its neighbour, 2^-24 away, and from 65,536 on it is infinite, not the largest half (only a
/// helper lane, which interpolates past the triangle's edge, can get there from vertices that are
/// halves). An attribute read flat keeps its bits as they are (it may be a packed number). `2`
/// changes only which NaN a NaN is. In the key of the pixel programs ([`rules_for`]) and of no other.
pub fn ps_halves() -> u8 {
    static ASKED: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| parse_ps_halves(std::env::var("LARP_PS_HALVES").ok().as_deref()))
}

/// A sum of [`halves`]' bits; anything else is off.
fn parse_ps_halves(value: Option<&str>) -> u8 {
    value.and_then(|v| v.trim().parse::<u8>().ok()).filter(|&v| v <= halves::ALL).unwrap_or(0)
}

/// [`ps_halves`] for this thread's tests or this run.
pub(crate) fn ps_halves_now() -> u8 {
    #[cfg(test)]
    if let Some(bits) = TEST_PS_HALVES.with(std::cell::Cell::get) {
        return bits;
    }
    ps_halves()
}

/// Runs `f` with [`ps_halves`] saying `bits` on the current thread (tests only).
#[cfg(test)]
pub(crate) fn with_ps_halves<R>(bits: u8, f: impl FnOnce() -> R) -> R {
    crate::with_translation_setting(&TEST_PS_HALVES, Some(bits), f)
}

/// What `LARP_MASK_BY_PATH`, `LARP_PS_KILL` and `LARP_PS_HALVES` did since the start, in the
/// translations made in this run (one read from the disk cache makes none): programs lowered with
/// masks by path, the steps their masks would have taken, the steps they took, kills discarded at
/// once, kills whose quad was not asked, places a dead quad now leaves from, interpolated halves
/// made without the bit path, and halves whose NaN is the host's.
static PIXEL_MASKS: [std::sync::atomic::AtomicU64; 8] = [const { std::sync::atomic::AtomicU64::new(0) }; 8];

/// [`PIXEL_MASKS`] as they stand.
pub fn pixel_masks_done() -> [u64; 8] {
    std::array::from_fn(|k| PIXEL_MASKS[k].load(std::sync::atomic::Ordering::Relaxed))
}

pub(crate) fn count_pixel_masks(done: [u64; 8]) {
    for (total, n) in PIXEL_MASKS.iter().zip(done) {
        if n != 0 {
            total.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// Runs `f` with [`mask_by_path_for`] saying `path` for every program and [`ps_kill`] saying
/// `kills` on the current thread (tests only).
#[cfg(test)]
pub(crate) fn with_pixel_masks<R>(path: bool, kills: u8, f: impl FnOnce() -> R) -> R {
    crate::with_translation_setting(&TEST_MASK_BY_PATH, Some(path), || {
        crate::with_translation_setting(&TEST_PS_KILL, Some(kills), f)
    })
}

/// `LARP_PAIRS_OVER_SPLIT` (FAVELA s27-shader, 22/12; off unless set): a console wave64 compute
/// program named, whose exact form for a host of 32-lane waves waits at more group barriers
/// than the title's, runs as lane pairs instead ([`lane_pairs`]: exact, no barrier of its own)
/// where it pairs. In the key of the programs it names ([`rules_for`]) and of no other.
pub fn pairs_over_split() -> &'static Programs {
    static LIST: std::sync::OnceLock<Programs> = std::sync::OnceLock::new();
    LIST.get_or_init(|| parse_programs(std::env::var("LARP_PAIRS_OVER_SPLIT").ok().as_deref(), PAIRS_OVER_SPLIT_USUAL))
}

/// What `LARP_PAIRS_OVER_SPLIT=padrao` names.
pub const PAIRS_OVER_SPLIT_USUAL: &[u64] = &[];

/// [`pairs_over_split`] for the program `hash`.
pub fn pairs_over_split_for(hash: u64) -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_PAIRS_OVER_SPLIT.with(std::cell::Cell::get) {
        return on;
    }
    pairs_over_split().has(hash)
}

//~ ray tracing
/// What `LARP_TUNED_PROGRAMS=padrao` names: the programs with a form written for them
/// (`by_hash/tuned.rs`) but the two that run in halves, which are the particles'
/// (`2561af9577c47289`, `660814153af43185`: by name or with `todos`). The sun shadows' classifiers,
/// with ray tracing and without (CS_WriteRTClassificationResults,
/// CS_WriteRasterClassificationResults, CS_CalcRTClassificationListCounts,
/// CS_CalcRasterClassificationListCounts), CS_ComputeLuminanceBilateralGrid, CS_VirtualTable_SortJobs,
/// CSGenerateHairIB, CS_MinMaxDilate5x5, and the two builds of CS_GenerateRayBinOffsets.
pub const TUNED_PROGRAMS_USUAL: &[u64] = &[
    0x4e9b_58cc_637d_9272, 0xb8f3_f797_9d6b_bc50, 0x6735_3810_417f_6c19, 0xeae3_498e_6553_afa8,
    0xfd46_5200_3220_8bed, 0xb131_7a69_b110_72be, 0x4842_6bae_580a_080c, 0x10ef_cf59_eb60_cca7,
    0x9d1d_228b_02e5_6a96, 0x2809_db6c_31de_483d,
];

/// `LARP_TUNED_PROGRAMS` (FAVELA s28-campeoes, 23/12; off unless set): of the programs with a form
/// written for hosts of 32-lane waves (`by_hash/tuned.rs`: the same results without the group
/// barriers, the group memory accesses, the repeated work and the waits for one read after another
/// that the title's code costs there), those named run it. In the key of the programs it names
/// ([`rules_for`]) and of no other.
pub fn tuned_programs() -> &'static Programs {
    static LIST: std::sync::OnceLock<Programs> = std::sync::OnceLock::new();
    LIST.get_or_init(|| parse_programs(std::env::var("LARP_TUNED_PROGRAMS").ok().as_deref(), TUNED_PROGRAMS_USUAL))
}

/// [`tuned_programs`] for the program `hash`.
pub fn tuned_for(hash: u64) -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_TUNED.with(std::cell::Cell::get) {
        return on;
    }
    tuned_programs().has(hash)
}

#[cfg(test)]
thread_local! {
    /// [`tuned_for`] for the tests of this thread.
    static TEST_TUNED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with [`tuned_for`] saying `on` for every program on the current thread.
#[cfg(test)]
pub(crate) fn with_tuned<R>(on: bool, f: impl FnOnce() -> R) -> R {
    crate::with_translation_setting(&TEST_TUNED, Some(on), f)
}

//~ end
thread_local! {
    /// The group barriers that wait in the last module finished on this thread.
    static WAITS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// [`lds_join_for`] and [`pairs_over_split_for`] for the tests of this thread.
    #[cfg(test)]
    static TEST_LDS_JOIN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    #[cfg(test)]
    static TEST_PAIRS_OVER_SPLIT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// [`early_reads_passes`] for the tests of this thread.
    #[cfg(test)]
    static TEST_EARLY_READS: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    /// [`with_pixel_masks`].
    #[cfg(test)]
    static TEST_MASK_BY_PATH: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    #[cfg(test)]
    static TEST_PS_KILL: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
    /// [`with_ps_halves`].
    #[cfg(test)]
    static TEST_PS_HALVES: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
    /// [`early_reads_mesh_passes`] for the tests of this thread.
    #[cfg(test)]
    static TEST_EARLY_READS_MESH: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn note_waits(n: u32) {
    WAITS.set(n);
}

pub(crate) fn waits() -> u32 {
    WAITS.get()
}

/// The form the last translation on this thread took, for the offline tools.
pub fn form_taken() -> &'static str {
    FORM.get().0
}

// FAVELA s27-shader (22/12): diagnosis only
thread_local! {
    /// While [`with_listing`] runs: the listing of the last module finished on this thread.
    static LISTING: std::cell::RefCell<Option<Option<(String, std::collections::BTreeMap<String, usize>, usize)>>> =
        const { std::cell::RefCell::new(None) };
}

/// `f`, and the text listing, instruction counts by kind and block count of the last module
/// it finished on this thread (`bitcode::listing`): for reading what the translator emits.
/// Nothing in the translation changes.
pub fn with_listing<R>(f: impl FnOnce() -> R) -> (R, Option<(String, std::collections::BTreeMap<String, usize>, usize)>) {
    LISTING.with(|l| *l.borrow_mut() = Some(None));
    let r = f();
    let got = LISTING.with(|l| l.borrow_mut().take()).flatten();
    (r, got)
}

/// Called as a module is finished: kept if [`with_listing`] asked for it.
pub(crate) fn listing_capture(m: &bitcode::Module) {
    LISTING.with(|l| {
        if let Some(slot) = l.borrow_mut().as_mut() {
            let (counts, blocks) = m.counts();
            *slot = Some((m.listing(), counts, blocks));
        }
    });
}

/// Translates the vertex, pixel, compute or mesh program of a console
/// shader container.
pub fn translate(container: &[u8]) -> Result<HostShader, ShaderError> {
    let first = translate_for_host(container);
    // A host whose widest waves are 64 lanes (AMD RDNA) runs waves of 32 too: a program
    // that does not translate for 64 lanes is translated once more with the forms for 32
    // lanes, the ones tested on NVIDIA. Every program that translates stays as it was.
    if matches!(first, Err(ShaderError::Unsupported { .. })) && lower::host_runs_wave64() && !host_uses_wave32() {
        if let Ok(shader) = lower::with_forced_wave32(|| translate_for_host(container)) {
            return Ok(shader);
        }
    }
    first
}

/// [`translate`] with the forms of the host's wave size (or those [`lower::with_forced_wave32`]
/// asks for).
fn translate_for_host(container: &[u8]) -> Result<HostShader, ShaderError> {
    let _zone = larp_tracy::zone!("shader: translate");
//~ ray tracing
    // (what this translation made and met is its own: a wave32 retry's too, [`translate`])
    QUERIES.set(false);
    let _ = sites::take_room_ran_out();
//~ end
    let c = Container::parse(container)?;
    let native = translated_program(&c)?;
    let p = crate::spill::build(&native)?;
    // Host ray queries in place of listed structure walks ([`sites`]); as before if that
    // form does not translate.
    if let Some(q) = sites::substituted(&c, &native, &p) {
        match translate_built(&c, &native, &q) {
//~ ray tracing
            Ok(shader) if FORM.get().1 == Fit::Exact => {
                QUERIES.set(true);
                return Ok(shader);
            }
            // A form short of exact with the queries where the walks have a nearer one ([`Fit`]:
            // exact, then approximate, then left at 64 lanes, which a host of 32-lane waves
            // refuses): the walks (a wave64 program whose substitution only an approximate form
            // lowers, or none but at 64 lanes).
            Ok(shader) => {
                let (form, wave) = (FORM.get(), WAVE.get());
                match translate_built(&c, &native, &p) {
                    Ok(walks) if FORM.get().1 < form.1 => {
                        let why = format!("translated with its walks: with the queries only {:?} ({})", form.1, form.0);
                        sites::note(by_hash::hash(&c), &why);
                        return Ok(walks);
                    }
                    _ => {
                        FORM.set(form);
                        WAVE.set(wave);
                        QUERIES.set(true);
                        return Ok(shader);
                    }
                }
            }
//~ was
//            Ok(shader) => return Ok(shader),
//~ end
            Err(e) => sites::note(by_hash::hash(&c), &format!("translated with its walks: {e}")),
        }
    }
    translate_built(&c, &native, &p)
}

/// [`translate`] of a pixel program's container, as the variant that takes the
/// quad sample mask: the program begins by killing every pixel whose bit of the
/// [`USER_QUAD_MASK`] dword is clear, and is depth-tested after it runs
/// (`lower::with_quad_mask`). Programs of other stages translate as by [`translate`].
pub fn translate_quad_masked(container: &[u8]) -> Result<HostShader, ShaderError> {
    lower::with_quad_mask(|| translate(container))
}

/// [`translate`] of a mesh program of [`meshcut`]'s table, as the variant that draws its
/// meshlets in pieces (`LARP_MESHLET_CUT`): a group of one host wave, [`meshcut::PIECE`]
/// vertices and triangles, that reads the meshlets from the root view [`SLOT_MESHLET_CUT`] (a
/// buffer of pieces of the host's, [`meshlets::cut`]) and all else as the program does. An error
/// for any other program, and for one that reads its meshlets in a way that view does not serve.
pub fn translate_meshlet_cut(container: &[u8]) -> Result<HostShader, ShaderError> {
    let what = |what| ShaderError::Unsupported { offset: 0, what };
    let c = Container::parse(container)?;
    let place = meshcut::meshlet_cut(by_hash::hash(&c)).ok_or(what("a program with no place in the table of pieces"))?;
    let shader = lower::with_meshlet_cut((place.table, place.entry), || translate(container))?;
    if !shader.root_srvs.contains(&SLOT_MESHLET_CUT) {
        return Err(what("a program for pieces that reads no meshlets"));
    }
    Ok(shader)
}

/// The pixel stage of the quad mask variant of a pipeline that has none (depth or
/// stencil only): it reads the position the first stage writes (`first`, its
/// translation's container, at the same row of its signature), kills the pixels
/// whose bit of the [`USER_QUAD_MASK`] dword is clear and writes no target.
pub fn quad_mask_ps(first: &[u8]) -> Result<HostShader, ShaderError> {
    let c = Container::parse(first)?;
    let outputs = match c.part(FourCC::OSG1) {
        Some(part) => signature(part.data)?,
        None => Vec::new(),
    };
    let mut position = outputs
        .into_iter()
        .find(|e| e.kind == 3)
        .ok_or(ShaderError::Malformed("a first stage that writes no position"))?;
    position.interp = 4;
    position.usage = 0;
    let mut s = shader::Shader::new(true);
    s.inputs = vec![position];
    let b = s.entry;
    let h = s.user_data_handle();
    s.user_data = 1;
    let mut user_data = vec![UserData { index: 0, slot: 0, root: RootType::Other(USER_QUAD_MASK), dword: 0 }];
    let mut row = s.m.i32(0);
    if lower::user_zero_wanted(HwStage::Ps) {
        // The mask at a row the driver does not know (`USER_ZERO`): the zero is dword 1.
        let r = s.op(b, "cbufferLoadLegacy.i32", bitcode::Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, row]);
        let zero = s.m.extract(b, r, 1);
        row = s.m.bin(b, bitcode::Bin::Add, row, zero);
        s.user_data = 2;
        user_data.push(UserData { index: 1, slot: 0, root: RootType::Other(shader::USER_ZERO), dword: 0 });
    }
    let r = s.op(b, "cbufferLoadLegacy.i32", bitcode::Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, row]);
    let mask = s.m.extract(b, r, 0);
    s.kill_by_quad_mask(b, 0, mask);
    s.m.terminate(b, bitcode::Term::Ret);
    Ok(HostShader {
        stage: HwStage::Ps,
        dxil: s.finish(),
        user_data,
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        promoted_cbvs: Vec::new(),
        list_block: Vec::new(),
        lds_meetings: [0; 2],
    })
}

/// The program of `c` that [`translate`] translates: its vertex, pixel, compute or mesh
/// program.
fn translated_program(c: &Container) -> Result<NativeProgram, ShaderError> {
    let dxil = c
        .part(FourCC::DXIL)
        .ok_or(ShaderError::Malformed("no DXIL part"))?;
    crate::native_programs(dxil.data)?
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Cs | HwStage::Ms
            )
        })
        .ok_or(ShaderError::Unsupported {
            offset: 0,
            what: "a container without a vertex, pixel, compute or mesh program",
        })
}

/// Whether [`translate`] of `container` can differ between builds with and without the
/// `diagnostics` feature: in a diagnostics build, for a program with a site with a candidate body
/// in [`sites`]' table, which such a build counts ([`sites::counted`], for no other program).
/// The translation reads the feature nowhere else but in [`loop_limit`], whose value is a setting
/// of its own. The shader cache keys on it.
pub fn differs_by_diagnostics(container: &[u8]) -> bool {
//~ ray tracing
    sites::counted()
        && sites::on_host()
        && Container::parse(container).is_ok_and(|c| translated_program(&c).is_ok_and(|p| sites::walks(&p.code)))
//~ was
//    sites::counted() && Container::parse(container).is_ok_and(|c| sites::has_bodies(by_hash::hash(&c)))
//~ end
}

/// The host vendors `LARP_NO_LIVE_QUADS`'s default tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuadsHost {
    Amd,
//~ ray tracing
    /// AMD past RDNA 2 (RX 7000 and 9000), or one not told apart: [`LATER_NO_LIVE_QUADS`] too.
    AmdLater,
//~ was
//~ end
    Intel,
    /// NVIDIA, or any other card: nothing by default.
    Other,
}

/// The host runs under Wine (`set_no_live_quads_wine`).
static QUADS_WINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tells the translator the host runs under Wine (Proton, vkd3d-proton): there an AMD card's
/// default list of `LARP_NO_LIVE_QUADS` is off, since it works around Windows' driver compiler,
/// which is not there, and its form showed coloured spots on lights under RADV (larp-amd
/// `434ceb09`, issue 632; larpcity/larp issue 1087). A value set still holds.
pub fn set_no_live_quads_wine(on: bool) {
    QUADS_WINE.store(on, std::sync::atomic::Ordering::Relaxed);
}

impl QuadsHost {
    fn now() -> QuadsHost {
        if lower::host_amd() {
            // Under Wine an AMD card takes nothing by default (`set_no_live_quads_wine`).
//~ ray tracing
            if QUADS_WINE.load(std::sync::atomic::Ordering::Relaxed) {
                QuadsHost::Other
            } else if lower::host_rdna2() {
                QuadsHost::Amd
            } else {
                QuadsHost::AmdLater
            }
//~ was
//            if QUADS_WINE.load(std::sync::atomic::Ordering::Relaxed) { QuadsHost::Other } else { QuadsHost::Amd }
//~ end
        } else if lower::host_intel() {
            QuadsHost::Intel
        } else {
            QuadsHost::Other
        }
    }
}

/// The pixel programs an AMD host translates with their killed lanes leaving at the kill when
/// `LARP_NO_LIVE_QUADS` is not set, in order: those device-removed reports name (two from larp's
/// issue 353, one from larp-amd's issue 119 on an RX 6600; 35dff73759428365 on RX 9000 in larp-amd
/// issues 476 and 479, b37565055f2f7d3b on RX 7000 in larp-amd issues 493 and 526). Every such
/// program (`all`) protects more, but its form makes AMD's driver compiler take hours on a first
/// start (larp-amd, measured 6 December 2026: hours for all, under 5 minutes for this list).
const DEFAULT_NO_LIVE_QUADS: [u64; 5] = [
    0x35df_f737_5942_8365,
    0x43fc_2af1_f709_20f1,
    0x59b1_ba49_4f18_c894,
    0xb375_6505_5f2f_7d3b,
    0xc10e_7d95_d826_6d2a,
];
//~ ray tracing

/// The pixel program taken besides [`DEFAULT_NO_LIVE_QUADS`] on an AMD host past RDNA 2: a
/// glass's. FAVELA (22/12), after skuza-oss/vodka 0.9.0 (`crates/larp-gpu/src/vendor.rs`
/// `kill_exclusions`, its #1928 and VGLALALA's vodka-rdna #87), GPL-3.0-or-later. UNTESTED here.
const LATER_NO_LIVE_QUADS: u64 = 0xc5d4_ff74_b695_d1f2;
//~ was
//~ end

/// What `LARP_NO_LIVE_QUADS` says of the pixel programs whose killed lanes go on with their quad
/// ([`structure::live_quad_sources`]): which of them are translated with those lanes leaving at
/// the kill instead ([`structure::without_live_quads`]), without the first form being tried.
///
/// Port of iceboerg00/larp-amd `5d8a17b0`, `1b44bb3d`, `a36fdaf6` (#353, #430: Dyll-Dot found
/// the form and wrote the switch) and of its Intel default (larp-amd `host.rs`, issues 619, 346,
/// 433), GPL-3.0-or-later; adapted on 2026-12-14 for FAVELA (the vendor is the translator's,
/// [`QuadsHost`], instead of a default written into the environment).
///
/// On AMD cards under Windows (RX 6800 XT, RX 6950 XT, RX 6600 and RX 9070 XT in larp-amd's
/// reports) a pixel program in the first form removed the device seconds into the world
/// (0x887A0006, a page fault at an address inside no allocation): its kill reads the live bit of
/// the four lanes of the quad (`isHelperLane`, four `QuadReadLaneAt`), and the lanes of a quad
/// without a live lane leave there. On Intel Arc the first form crashes `igc-default64.dll` while
/// pipelines are made (0x887A0020), and `all` is the default there. NVIDIA: nothing changes
/// unless the switch is set.
///
/// The other form is the one a program falls back to when the first does not translate: a killed
/// lane is no quad partner past the kill, so derivatives at the edge of an alpha-tested surface
/// can differ.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NoLiveQuads {
    /// Not set, or not readable: [`DEFAULT_NO_LIVE_QUADS`] on an AMD host, every such program on
    /// an Intel host, none on another.
    ByHost,
    /// `0`, `off`, `none`.
    None,
    /// `1`, `on`, `all`.
    All,
    /// A list of program hashes (16 hex digits each, by commas), in order.
    Named(Vec<u64>),
}

fn parse_no_live_quads(value: Option<&str>) -> NoLiveQuads {
    let v = value.map(str::trim).unwrap_or_default().to_ascii_lowercase();
    match v.as_str() {
        "" | "list" | "default" => NoLiveQuads::ByHost,
        "0" | "off" | "none" => NoLiveQuads::None,
        "1" | "on" | "all" => NoLiveQuads::All,
        list => {
            let hash = |h: &str| (h.len() == 16).then(|| u64::from_str_radix(h, 16).ok()).flatten();
            let named: Option<Vec<u64>> = list.split(',').map(str::trim).filter(|h| !h.is_empty()).map(hash).collect();
            match named {
                Some(mut named) if !named.is_empty() => {
                    named.sort_unstable();
                    named.dedup();
                    NoLiveQuads::Named(named)
                }
                // One name that is no hash: as not set, so a host keeps its default.
                _ => NoLiveQuads::ByHost,
            }
        }
    }
}

impl NoLiveQuads {
    /// Whether the pixel program `hash` is translated with its killed lanes leaving at the kill.
    fn takes(&self, host: QuadsHost, hash: u64) -> bool {
        match self {
            NoLiveQuads::ByHost => match host {
                QuadsHost::Amd => DEFAULT_NO_LIVE_QUADS.binary_search(&hash).is_ok(),
//~ ray tracing
                QuadsHost::AmdLater => hash == LATER_NO_LIVE_QUADS || DEFAULT_NO_LIVE_QUADS.binary_search(&hash).is_ok(),
//~ was
//~ end
                QuadsHost::Intel => true,
                QuadsHost::Other => false,
            },
            NoLiveQuads::None => false,
            NoLiveQuads::All => true,
            NoLiveQuads::Named(named) => named.binary_search(&hash).is_ok(),
        }
    }

    /// What the translation cache keys: nothing when no program is taken, so the keys of the
    /// hosts and runs it changes nothing for hold no value of it.
    fn key(&self, host: QuadsHost) -> Option<String> {
        let list = |l: &[u64]| l.iter().map(|h| format!("{h:016x}")).collect::<Vec<_>>().join(",");
        match self {
            NoLiveQuads::ByHost => match host {
                QuadsHost::Amd => Some(list(&DEFAULT_NO_LIVE_QUADS)),
//~ ray tracing
                QuadsHost::AmdLater => Some(format!("{},{LATER_NO_LIVE_QUADS:016x}", list(&DEFAULT_NO_LIVE_QUADS))),
//~ was
//~ end
                QuadsHost::Intel => Some("all".to_owned()),
                QuadsHost::Other => None,
            },
            NoLiveQuads::None => None,
            NoLiveQuads::All => Some("all".to_owned()),
            NoLiveQuads::Named(named) => Some(list(named)),
        }
    }
}

fn no_live_quads() -> &'static NoLiveQuads {
    static ASKED: std::sync::OnceLock<NoLiveQuads> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| parse_no_live_quads(std::env::var("LARP_NO_LIVE_QUADS").ok().as_deref()))
}

/// `LARP_NO_LIVE_QUADS` as it comes out on this host ([`NoLiveQuads`]), for the translation
/// cache's key and the log: `all`, a list of hashes, or nothing. The host's vendor is read at
/// each call (`set_host_amd`, `set_host_intel`, when the host device is made), not kept.
pub fn no_live_quads_key() -> Option<String> {
    no_live_quads().key(QuadsHost::now())
}

/// [`translate`] of the program built. A pixel program whose killed lanes go on with their
/// quad ([`structure::live_quad_sources`]) and does not translate so is translated with them
/// leaving at the kill ([`structure::without_live_quads`]), as before they went on; so is one
/// `LARP_NO_LIVE_QUADS` takes ([`NoLiveQuads`]), without the first form being tried.
fn translate_built(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<HostShader, ShaderError> {
    FELL_BACK.with(|f| f.set(None));
    if native.stage != HwStage::Ps {
        // Whole-quad mode is a pixel program's: no other stage has a kill that goes on.
        return structure::without_live_quads(|| translate_structured(c, native, p));
    }
    if no_live_quads().takes(QuadsHost::now(), by_hash::hash(c)) && !structure::live_quad_sources(p).is_empty() {
        return structure::without_live_quads(|| translate_structured(c, native, p));
    }
    match translate_structured(c, native, p) {
        Err(e) if !structure::live_quad_sources(p).is_empty() => {
            FELL_BACK.with(|f| f.set(Some(e)));
            structure::without_live_quads(|| translate_structured(c, native, p))
        }
        r => r,
    }
}

thread_local! {
    /// Why the last [`translate_built`] on this thread left its killed lanes leaving at the
    /// kill, if it did ([`live_quads_fell_back`]).
    static FELL_BACK: std::cell::Cell<Option<ShaderError>> = const { std::cell::Cell::new(None) };
//~ ray tracing
    /// The form the last [`emit_forms`] on this thread took the program in, and how near that
    /// is to the console's program ([`Fit`]): [`last_form`].
    static FORM: std::cell::Cell<(&'static str, Fit)> = const { std::cell::Cell::new(("as is", Fit::Exact)) };
    /// The wave size the last emission on this thread asked of the host ([`emit_program`]).
    static WAVE: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    /// The last [`translate_for_host`] on this thread made the form with the host's ray
    /// queries in place of the walks ([`with_queries`]).
    static QUERIES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
//~ end
}
//~ ray tracing

/// Whether the last translation made on this thread ([`translate`], [`translate_quad_masked`])
/// is the form with the host's ray queries in place of its walks ([`sites::substituted`]):
/// false for one that kept its walks, a program without any or one whose queries did not
/// translate (lane conditions past their room among the reasons,
/// [`sites::take_room_ran_out`]), or whose queries were only a form less near than its walks.
pub fn with_queries() -> bool {
    QUERIES.get()
}
//~ end
//~ ray tracing

/// How near a form of a program is to the console's program on this host ([`last_form`]):
/// the nearer first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// The program as the console runs it. (But for the derivatives of a compute program's
    /// samples where a lane of the quad is away, [`lower::quads_away`]: the form's name says
    /// so, and `LARP_QUAD_EXACT` asks for a form without that.)
    Exact,
    /// Each host wave's masks and lane reads its own, where the program's wave operations are
    /// not the allocation idiom (a tile-wide result becomes two half-tile ones).
    Approximate,
    /// Left at 64 lanes on a host of 32-lane waves, which refuses it (E_INVALIDARG): its
    /// dispatches are dropped.
    At64,
}

/// The form the last translation on this thread took its program in, how near that is to the
/// console's program, and the wave size it asks of the host.
pub fn last_form() -> (&'static str, Fit, Option<u32>) {
    let (form, fit) = FORM.get();
    (form, fit, WAVE.get())
}

/// [`Fit::At64`] for an emission left at 64 lanes on a host of 32-lane waves.
fn note_left_at_64(r: &Result<(Form, Option<u32>), ShaderError>, form: &'static str) {
    if matches!(r, Ok((_, Some(64)))) && host_uses_wave32() {
        WAVE.set(Some(64));
        FORM.set((form, Fit::At64));
    }
}
//~ end

/// Whether the last translation on this thread fell back to killed lanes leaving at the kill,
/// with the error of the attempt that had them go on; taken once.
pub fn live_quads_fell_back() -> Option<ShaderError> {
    FELL_BACK.take()
}

/// The kills of the last emission on this thread ([`emit`]) whose branch a lane takes by its
/// quad ([`structure::live_quad_sources`]): those where a quad with no live lane leaves, and
/// those where every lane goes on (the kill sits where a quad's lanes may be apart).
pub fn live_quads_lowered() -> [u32; 2] {
    lower::take_live_quads()
}

/// The kills of `container`'s pixel program whose killed lanes go on with their quad
/// ([`structure::live_quad_sources`]): mask operations whose result an `s_wqm` reads and whose
/// SCC a branch reads. Zero for any other program, and for one that does not build.
pub fn live_quad_kills(container: &[u8]) -> usize {
    let Ok(c) = Container::parse(container) else { return 0 };
    let Ok(native) = translated_program(&c) else { return 0 };
    if native.stage != HwStage::Ps {
        return 0;
    }
    let Ok(p) = crate::spill::build(&native) else { return 0 };
    let sources = structure::live_quad_sources(&p);
    let read: std::collections::HashSet<_> = p
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.name().starts_with("s_cbranch_scc"))
        .filter_map(|i| i.read(ir::Reg::Scc))
        .collect();
    p.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.write(ir::Reg::Scc).is_some_and(|s| read.contains(&s)))
        .filter(|i| i.writes.iter().any(|&(r, v)| matches!(r, ir::Reg::S(_)) && sources.contains(&v)))
        .count()
}

/// The instructions of `container`'s program that read other lanes as the console's lanes:
/// [pixel reads within a quad, compute samples with implicit derivatives, `ds_bpermute_b32` in a
/// compute wave of 64] ([`lower::lane_reads`]). Zeros for a program that does not build.
pub fn lane_reads(container: &[u8]) -> [usize; 3] {
    let Ok(c) = Container::parse(container) else { return [0; 3] };
    let Ok(native) = translated_program(&c) else { return [0; 3] };
    let Ok(p) = crate::spill::build(&native) else { return [0; 3] };
    lower::lane_reads(&p, native.stage, native.wave64)
}

/// [`translate_built`] of one structurisation.
fn translate_structured(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<HostShader, ShaderError> {
    // Structurisation first: tracing per-lane descriptors needs it (its
    // failure is reported after the earlier stages').
    let st = structure::structure(p);
    let res = resource::track(p, &native.layout, native.stage, st.as_ref().ok())?;
    let io = io::raise(p, native)?;
    let st = st?;
    emit(c, native, p, &st, &io, &res)
}

/// Emits a program whose earlier stages already ran.
pub fn emit(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<HostShader, ShaderError> {
    let _zone = larp_tracy::zone!("shader: emit");
    ir::with_gone(by_hash::stripped_gone(c), || {
        // larpcity/larp #4114 (GPL-3.0-or-later): a forward entry EXECZ guarding a single
        // group barrier has both sides meet at the barrier, and tests the same EXEC again
        // after it ([`ir::reconverge_entry_barrier`]).
        let rewritten = (native.stage == HwStage::Cs)
            .then(|| ir::reconverge_entry_barrier(p))
            .flatten()
            .and_then(|program| {
                // Splitting a scalar assignment and its use at the barrier hides
                // the original join. Test the same EXEC wave-wide on both sides
                // of the meeting, which every thread reaches unconditionally.
                let structured = if lower::escaping_execz_branches(p, st).contains(&0) {
                    let ir::Exit::Branch { taken: meeting, .. } = program.blocks[0].exit else { return None };
                    structure::structure_wide(&program, &[0, meeting].into_iter().collect()).ok()?
                } else {
                    structure::structure(&program).ok()?
                };
                let tracked = resource::track(&program, &native.layout, native.stage, Some(&structured)).ok()?;
                let raised = io::raise(&program, native).ok()?;
                Some((program, structured, raised, tracked))
            });
        let (p, st, io, res) = match rewritten.as_ref() {
            Some((program, structured, raised, tracked)) => (program, structured, raised, tracked),
            None => (p, st, io, res),
        };
        match emit_forms(c, native, p, st, io, res) {
            // A descriptor only measured: once more with eight-dword loads taken for 2D
            // images ([`lower::with_measured_descriptors`]).
            Err(ShaderError::Unsupported { what, .. }) if what == lower::ONLY_DATA => {
                lower::with_measured_descriptors(|| emit_forms(c, native, p, st, io, res))
            }
            r => r,
        }
    })
}

/// `LARP_QUAD_EXACT` (FAVELA, 22/12; off unless set): `todos`, or program hashes (16 hex
/// digits, separated by commas). In the key of the programs it names ([`rules_for`]).
///
/// The console's sampler takes a sample's derivatives from the registers of the four lanes of
/// a quad, those outside EXEC included. A compute program lowered with per-lane branches has
/// such a lane somewhere else, and what the host's `WaveReadLaneAt` gives for it is not
/// defined. In the programs named, the branches around such samples are taken by the whole
/// wave, as on the console, where an exact form comes of it; else they stay as they are.
fn quad_exact() -> &'static (bool, Vec<u64>) {
    static ON: std::sync::OnceLock<(bool, Vec<u64>)> = std::sync::OnceLock::new();
    ON.get_or_init(|| parse_quad_exact(std::env::var("LARP_QUAD_EXACT").ok().as_deref()))
}

/// [`quad_exact`]'s value: every program, and the ones named (sorted).
fn parse_quad_exact(value: Option<&str>) -> (bool, Vec<u64>) {
    let items = || value.unwrap_or("").split([',', ';', ' ']).map(str::trim).filter(|i| !i.is_empty());
    let mut named: Vec<u64> = items()
        .map(|i| i.trim_start_matches('#').trim_start_matches("0x"))
        .filter(|i| i.len() == 16)
        .filter_map(|i| u64::from_str_radix(i, 16).ok())
        .collect();
    named.sort_unstable();
    (items().any(|i| ["todos", "all", "1", "on"].iter().any(|w| i.eq_ignore_ascii_case(w))), named)
}

/// The switch as given, for the host's proof line: every program, and how many are named.
pub fn quad_exact_asked() -> (bool, usize) {
    let (all, named) = quad_exact();
    (*all, named.len())
}

/// [`quad_exact`] for the program `hash`.
pub(crate) fn quad_exact_for(hash: u64) -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_QUAD_EXACT.with(std::cell::Cell::get) {
        return on;
    }
    let (all, named) = quad_exact();
    *all || named.binary_search(&hash).is_ok()
}

#[cfg(test)]
thread_local! {
    /// [`quad_exact_for`] for the tests of this thread.
    static TEST_QUAD_EXACT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether a compute program has a sample that takes its derivatives from a quad.
fn has_quad_samples(native: &NativeProgram, p: &ir::Program) -> bool {
    native.stage == HwStage::Cs && lower::lane_reads(p, native.stage, native.wave64)[1] > 0
}

#[cfg(test)]
mod quad_exact_tests {
    use super::{TEST_QUAD_EXACT, last_form, lower, parse_quad_exact, set_host_max_wave, translate};

    /// The form and the code of `hash` with the switch on or off: its container from the
    /// folder `LARP_QUAD_DIR` (the title's, not in the repository; without it, `None`).
    fn made(hash: &str, on: bool) -> Option<(&'static str, u32, Vec<u8>)> {
        let dir = std::env::var_os("LARP_QUAD_DIR")?;
        let bytes = std::fs::read(std::path::Path::new(&dir).join(format!("{hash}.cdxil"))).expect("the container");
        set_host_max_wave(32);
        TEST_QUAD_EXACT.set(Some(on));
        let r = translate(&bytes);
        let (form, away) = (last_form().0, lower::quads_away());
        TEST_QUAD_EXACT.set(None);
        set_host_max_wave(0);
        Some((form, away, r.unwrap_or_else(|e| panic!("{hash}: {e:?}")).dxil))
    }

    /// The particles' light atlas: two of its samples stand behind a branch each lane takes on
    /// its own. Off, the form says it is not exact; on, no lane of a quad is away.
    #[test]
    fn the_light_atlas_reads_whole_quads_only_when_asked() {
        let Some((form, away, off)) = made("2561af9577c47289", false) else { return };
        assert!(away > 0 && form.contains("not exact"), "{form}, {away}");
        let (form, away, on) = made("2561af9577c47289", true).expect("the folder");
        assert!(away == 0 && form.contains("quads whole"), "{form}, {away}");
        assert!(on != off);
    }

    /// A program whose samples stand where every lane is comes out the same either way.
    #[test]
    fn a_program_with_whole_quads_stays_as_it_is() {
        let Some((_, away, off)) = made("58eaf4a171102e0a", false) else { return };
        assert_eq!(away, 0);
        assert!(made("58eaf4a171102e0a", true).expect("the folder").2 == off);
    }

    #[test]
    fn off_unless_all_or_whole_hashes_are_named() {
        for off in [None, Some(""), Some("0"), Some("2561af95")] {
            assert_eq!(parse_quad_exact(off), (false, vec![]));
        }
        assert_eq!(parse_quad_exact(Some("todos")), (true, vec![]));
        assert_eq!(
            parse_quad_exact(Some("0x2561af9577c47289, 0a5ecfee6b79e13b")),
            (false, vec![0x0a5e_cfee_6b79_e13b, 0x2561_af95_77c4_7289])
        );
    }
}

/// [`emit`]: the forms tried.
fn emit_forms(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<HostShader, ShaderError> {
    // (what an earlier program's lowering on this thread left behind)
    lower::take_needs();
    lower::take_live_quads();
//~ ray tracing
    FORM.set(("as is", Fit::Exact));
//~ end
    // the rules of this one program, for every form of it tried below
    let _rules = by_hash::enter(by_hash::rules(c));
    let hash = by_hash::hash(c);
    let _hash = by_hash::enter_hash(hash);
    // and its lowering details by its own hash ([`by_hash::Lowering`])
    let _lowering = by_hash::enter_lowering(by_hash::lowering(c));
    SPLIT_PAIRS.set(None);
    // FAVELA (`LARP_QUAD_EXACT`): a compute program's samples with derivatives read their quads
    // where every lane is, or the form is not taken; only an exact form without the card's
    // refusal replaces the one the program has without the switch.
    let whole = if quad_exact_for(hash) && has_quad_samples(native, p) {
        lower::with_whole_quads(|| choose_form(c, native, p, st, io, res)).ok().filter(|_| FORM.get().1 == Fit::Exact)
    } else {
        None
    };
    let chosen = match whole {
        Some(form) => {
            FORM.set((kept_text(format!("{}, quads whole", FORM.get().0)), Fit::Exact));
            form
        }
        None => {
            lower::take_needs();
            lower::take_live_quads();
            FORM.set(("as is", Fit::Exact));
            let form = choose_form(c, native, p, st, io, res)?;
            // (the name says what `Fit` does not: `Fit` picks between a program's forms with
            // host ray queries and with its walks, which read their quads alike)
            if lower::quads_away() > 0 {
                let (name, fit) = FORM.get();
                FORM.set((kept_text(format!("{name}, not exact: quads read where lanes are away")), fit));
            }
            form
        }
    };
    // FAVELA (`LARP_PAIRS_OVER_SPLIT`): lane pairs in place of an exact split form that waits at
    // barriers the title does not have.
    if pairs_over_split_for(hash)
        && native.stage == HwStage::Cs
        && native.wave64
        && host_uses_wave32()
        && FORM.get().1 == Fit::Exact
        && chosen.waits as usize > p.blocks.iter().flat_map(|b| &b.insts).filter(|i| i.name() == "s_barrier").count()
    {
        let wave = WAVE.get();
        match lane_pairs(c, native, p) {
            Ok((shader, w)) if w != Some(64) && waits() < chosen.waits => {
                FORM.set(("lane pairs (over the split form)", Fit::Exact));
                SPLIT_PAIRS.set(Some(("split-wave barriers", "run as lane pairs")));
                return Ok(shader);
            }
            Ok(_) => SPLIT_PAIRS.set(Some((
                "split-wave barriers",
                "the paired form asks for 64-lane waves or waits as often, split form kept",
            ))),
            Err(e) => {
                let why = match &e {
                    ShaderError::Unsupported { what, .. } => (*what).to_owned(),
                    e => e.to_string(),
                };
                SPLIT_PAIRS.set(Some(("split-wave barriers", kept_text(format!("lane pairs refused ({why}), split form kept")))));
            }
        }
        WAVE.set(wave);
    }
    // VODKA v0.7.1 (0585b408), from LarpCity #6131 (lysergia25, after brunofgmag's #4326) and
    // #6509 (Yahiake): only the winning attempt matters (an earlier attempt with a divergent
    // barrier may have been discarded). A console wave split into two 32-lane host waves
    // whose group barriers sit in a loop each lane leaves on its own can hang the group, and
    // one with several returning LDS counter atomics can see the two halves interleave in
    // different orders per counter (the particle emitters of CS_Visibility 369cbe906ea72764:
    // blinking, wrong-textured cards). Both are run as lane pairs instead, where they pair.
    if !split_pairs_on() || !(chosen.loop_barriers || chosen.split_lds_atomics) {
        return Ok(chosen.shader);
    }
    let paired = lane_pairs(c, native, p);
    let hazard = if chosen.loop_barriers {
        "a group barrier in a loop each lane leaves on its own"
    } else {
        "multiple returning LDS counter atomics"
    };
    if paired.as_ref().is_ok_and(|(_, wave)| *wave != Some(64)) {
//~ ray tracing
        FORM.set(("lane pairs (split-wave hazard)", Fit::Exact));
//~ end
        SPLIT_PAIRS.set(Some((hazard, "run as lane pairs")));
    } else if lower::host_runs_wave32() && !split_pairs_strict() {
        // (FAVELA: the split form stays, as before this port, unless `LARP_SPLIT_PAIRS_STRICT`)
        let why = match &paired {
            Ok(_) => "the paired form asks for 64-lane waves".to_owned(),
            Err(ShaderError::Unsupported { what, .. }) => (*what).to_owned(),
            Err(e) => e.to_string(),
        };
        SPLIT_PAIRS.set(Some((hazard, kept_text(format!("lane pairs refused ({why}), split form kept")))));
        return Ok(chosen.shader);
    }
    paired_or_refused_for(Ok(chosen.shader), Some(paired), hash, lower::host_runs_wave32(), hazard)
}

thread_local! {
    /// What the last [`emit_forms`] on this thread did about a split-wave hazard: the hazard
    /// and the outcome ([`split_pairs_taken`]).
    static SPLIT_PAIRS: std::cell::Cell<Option<(&'static str, &'static str)>> = const { std::cell::Cell::new(None) };
}

/// The split-wave hazard (VODKA v0.7.1 lane pairs) the last translation on this thread met,
/// and what was done about it; taken once. For the log line of the program's hash.
pub fn split_pairs_taken() -> Option<(&'static str, &'static str)> {
    SPLIT_PAIRS.take()
}

/// `LARP_SPLIT_PAIRS` (FAVELA, port of VODKA v0.7.1; on unless `0`): a console wave64 compute
/// program of one console wave split into two 32-lane host waves whose winning form holds a
/// group barrier in a loop each lane leaves on its own, or several returning LDS counter
/// atomics, is run as lane pairs ([`lane_pairs`]) where it pairs. `0` keeps the split form
/// for every program, as before. Read once; in [`crate::SWITCHES`].
fn split_pairs_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SPLIT_PAIRS").map_or(true, |v| v.trim() != "0"))
}

/// `LARP_SPLIT_PAIRS_STRICT` (FAVELA, port of VODKA v0.7.1; off unless `1`): on a host of
/// 32-lane waves, such a program that does not pair is refused (as upstream) instead of
/// keeping its split form: its pipeline fails and its dispatches are dropped. Off, the split
/// form stays and the refusal is only logged. Read once; in [`crate::SWITCHES`].
fn split_pairs_strict() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SPLIT_PAIRS_STRICT").is_ok_and(|v| v.trim() == "1"))
}

/// Keep the pairing decisions attached to their form through widening and retries.
/// They need not be serialized or carried across translations on a worker.
/// (VODKA v0.7.1 0585b408.)
struct Form {
    shader: HostShader,
    loop_barriers: bool,
    split_lds_atomics: bool,
    /// The group barriers it waits at.
    waits: u32,
}

impl Form {
    fn resolved(shader: HostShader) -> Self {
        Self { shader, loop_barriers: false, split_lds_atomics: false, waits: 0 }
    }
}

/// Whether `native` is a compute program of one console wave64 per thread group.
fn one_console_wave(native: &NativeProgram) -> bool {
    native.wave64 && matches!(native.io, crate::native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() == 64)
}

/// Adapted from LarpCity #6131 and #6509 (VODKA v0.7.1). Never use a known unsafe split form on
/// a 32-lane host. Preserve the existing fallback on a 64-lane host trying its 32-lane retry.
#[cfg(test)]
fn paired_or_refused(
    chosen: Result<HostShader, ShaderError>,
    paired: Option<Result<(HostShader, Option<u32>), ShaderError>>,
    hash: u64,
    host_wave32: bool,
) -> Result<HostShader, ShaderError> {
    paired_or_refused_for(chosen, paired, hash, host_wave32, "a group barrier in a loop each lane leaves on its own")
}

fn paired_or_refused_for(
    chosen: Result<HostShader, ShaderError>,
    paired: Option<Result<(HostShader, Option<u32>), ShaderError>>,
    hash: u64,
    host_wave32: bool,
    hazard: &str,
) -> Result<HostShader, ShaderError> {
    let why = match paired {
        None => return chosen,
        Some(Ok((shader, wave))) if wave != Some(64) => return Ok(shader),
        Some(_) if !host_wave32 => return chosen,
        Some(Err(e @ ShaderError::Unsupported { what: lower::ONLY_DATA, .. })) => return Err(e),
        Some(Ok(_)) => "the paired form asks for 64-lane waves".to_owned(),
        Some(Err(ShaderError::Unsupported { what, .. })) => what.to_owned(),
        Some(Err(e)) => e.to_string(),
    };
    SPLIT_PAIRS.set(Some((kept_text(hazard.to_owned()), "lane pairs refused, program refused (LARP_SPLIT_PAIRS_STRICT=1)")));
    Err(ShaderError::Unsupported {
        offset: 0,
        what: kept_text(format!(
            "program {hash:016x}: {hazard}, in a group of one \
             console wave run as two 32-lane host waves; lane pairs refused: {why}"
        )),
    })
}

/// `text` as the `&'static str` a [`ShaderError`] holds: each distinct text is allocated once
/// and kept for the life of the process (one per program [`paired_or_refused_for`] refuses).
fn kept_text(text: String) -> &'static str {
    static KEPT: std::sync::Mutex<std::collections::BTreeSet<&'static str>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    let mut kept = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(&known) = kept.get(text.as_str()) {
        return known;
    }
    let new: &'static str = Box::leak(text.into_boxed_str());
    kept.insert(new);
    new
}

/// A descriptor used only as data is the one refusal that `emit` retries with
/// measured descriptors. Preserve its original location across unsuccessful forms.
/// (LarpCity #6509, Yahiake.)
fn lane_pair_data_refusal(paired: &Result<(HostShader, Option<u32>), ShaderError>) -> Option<(usize, &'static str)> {
    match paired {
        Err(ShaderError::Unsupported { offset, what }) if *what == lower::ONLY_DATA => Some((*offset, *what)),
        _ => None,
    }
}

fn settled<T>(r: Result<T, ShaderError>, paired_err: Option<(usize, &'static str)>) -> Result<T, ShaderError> {
    match (r, paired_err) {
        (Err(ShaderError::Unsupported { .. }), Some((offset, what))) => Err(ShaderError::Unsupported { offset, what }),
        (r, _) => r,
    }
}

/// [`emit_forms`]: the forms tried, the winning one with its pairing decisions.
fn choose_form(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<Form, ShaderError> {
    // larpcity/larp #4114 (GPL-3.0-or-later): a conditional scalar assignment is one per
    // console wave, not per thread: the whole-wave branch where a live numeric scalar joins
    // an EXECZ bypass edge ([`lower::escaping_execz_branches`]), unless a group barrier could
    // be bypassed.
    if let crate::native::StageIo::Cs(compute) = native.io {
        let mut wide = lower::escaping_execz_branches(p, st);
        wide.extend(st.wide.iter().copied());
        if !wide.is_empty() {
            // A branch inherited from st.wide need not have the single-block
            // arm of a scalar join. Check its entire region.
            if compute.threads.iter().product::<u32>() > (if native.wave64 { 64 } else { 32 })
                && (barrier_in_wide(p, st, &wide) || lower::unsafe_scalar_widening(p, &wide))
            {
                return Err(ShaderError::Unsupported { offset: 0, what: "a wave-wide EXECZ branch can bypass a group barrier" });
            }
            if native.wave64
                && host_uses_wave32()
                && compute.threads.iter().product::<u32>() > 64
                && wide.iter().any(|&block| block != 0)
                && lower::branch_regions(st, true)
                    .is_none_or(|regions| regions.iter().any(|(_, region)| wide.iter().any(|&block| region[block])))
            {
                return Err(ShaderError::Unsupported { offset: 0, what: "a split-wave scalar vote without group convergence" });
            }
            let exact = structure::structure_wide(p, &wide)?;
            let tracked = resource::track(p, &native.layout, native.stage, Some(&exact))?;
//~ ray tracing
            FORM.set(("wave-wide EXECZ scalar joins (#4114)", Fit::Exact));
//~ end
            return emit_program(c, native, p, &exact, io, &tracked).map(|(shader, _)| shader);
        }
    }
    // A program named in [`by_hash`]: each host wave as a wave of its own, where its wave-wide
    // values are the allocation idiom's ([`lower::wave_local`]), before the form that has the
    // two host waves exchange them.
    if by_hash::rule(c) == Some(by_hash::Rule::LocalWaves)
        && native.stage == HwStage::Cs
        && native.wave64
        && host_uses_wave32()
        && lower::wave_local(p, st).is_ok()
    {
        let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
        if matches!(&local, Ok((_, wave)) if *wave != Some(64)) {
//~ ray tracing
            FORM.set(("local waves, the idiom (by hash)", Fit::Exact));
//~ end
            return local.map(|(shader, _)| shader);
        }
    }
//~ ray tracing
    // FAVELA (`LARP_TUNED_PROGRAMS`): a program whose results do not depend on which lanes share a
    // wave ([`by_hash::Waves::Halves`]): each host wave as a wave of its own, the quads of its
    // samples with derivatives whole if a form comes of it.
    if by_hash::halves_alone(c) && native.stage == HwStage::Cs && native.wave64 && host_uses_wave32() {
        let form = || lower::with_halves_alone(|| widen(c, native, p, false));
        let done = |r: &Result<(Form, Option<u32>), ShaderError>| matches!(r, Ok((_, wave)) if *wave != Some(64));
        let mut local = lower::with_whole_quads(form);
        if !done(&local) {
            local = form();
        }
        if done(&local) {
            FORM.set(("local waves, each half's own (by hash)", Fit::Exact));
            return local.map(|(shader, _)| shader);
        }
    }
//~ end
    let original = emit_program(c, native, p, st, io, res);
    // A console wave64 compute program on a host that runs the console's waves (64 lanes,
    // AMD) refused where not every lane runs: once more without its early-outs, then
    // without its skips, as the 32-lane forms below do. Both forms are the program as it
    // is (EXEC still masks every vector instruction and effect, and a wave with no lane
    // left walks the region inert), so the cross-lane code then sits where every lane
    // runs. Only for programs that do not translate otherwise; every other program's
    // translation stays as it was. Without this, such programs (16-bit wave sums under a
    // per-lane branch, lane masks read as data) were dropped on such a host.
    if !host_uses_wave32()
        && native.stage == HwStage::Cs
        && native.wave64
        && matches!(&original, Err(ShaderError::Unsupported { what, .. }) if lower::needs_every_lane(what))
    {
        for form in [ir::without_early_outs(p), ir::without_skips(p, false), ir::without_skips(p, true)] {
            let Some(p) = form else { continue };
            let Ok(st) = structure::structure(&p) else { continue };
            let Ok(io) = io::raise(&p, native) else { continue };
            let Ok(res) = resource::track(&p, &native.layout, native.stage, Some(&st)) else { continue };
            let again = emit_program(c, native, &p, &st, &io, &res);
            if again.is_ok() {
//~ ray tracing
                FORM.set(("without early-outs or skips (64-lane host)", Fit::Exact));
//~ end
                return again.map(|(shader, _)| shader);
            }
        }
    }
    // A console wave64 compute program on a host of 32-lane waves that
    // still needs 64 lanes, or whose cross-lane code sits where not every
    // lane runs: once more with its early-outs left out
    // ([`ir::without_early_outs`]), which is what usually keeps the whole
    // body from being a block every lane runs.
    let stuck = match &original {
        Ok((_, wave)) => *wave == Some(64),
        Err(ShaderError::Unsupported { what, .. }) => lower::needs_every_lane(what),
        Err(_) => false,
    };
    // (a mask with lanes elsewhere is only helped by the exact forms: not by each half-wave
    // on its own)
    let exact_only = matches!(&original, Err(ShaderError::Unsupported { what, .. }) if *what == lower::MASK_ELSEWHERE);
    let mut paired_err = None;
    if stuck && native.stage == HwStage::Cs && native.wave64 && host_uses_wave32() {
        let done = |r: &Result<(Form, Option<u32>), ShaderError>| matches!(r, Ok((_, wave)) if *wave != Some(64));
        // A program named in [`by_hash`]: as the console runs it, two console lanes to a
        // host thread ([`lane_pairs`]).
        if by_hash::rule(c) == Some(by_hash::Rule::LanePairs) {
            let paired = lane_pairs(c, native, p);
            if matches!(&paired, Ok((_, wave)) if *wave != Some(64)) {
//~ ray tracing
                FORM.set(("lane pairs (by hash)", Fit::Exact));
//~ end
                return paired.map(|(shader, _)| Form::resolved(shader));
            }
            paired_err = lane_pair_data_refusal(&paired);
        }
        // Each host wave as a wave of its own (`lower::with_local_waves`),
        // for programs still stopped where not every lane runs. Where the
        // wave operations are the allocation idiom ([`lower::wave_local`])
        // that is exact. Other programs are taken the same way last of all,
        // each half-wave giving its own results (approximate: a tile-wide
        // result becomes two half-tile ones).
        let idiom = |p: &ir::Program, st: &structure::Structured| match lower::wave_local(p, st) {
            Ok(()) => true,
            Err(_) => false,
        };
        // The program in two other forms: without its early-outs, and
        // without any branch that only skips code no lane is left for.
        let form = |p: Option<ir::Program>| {
            p.and_then(|p| {
                let st = structure::structure(&p).ok()?;
                let io = io::raise(&p, native).ok()?;
                let res = resource::track(&p, &native.layout, native.stage, Some(&st)).ok()?;
                Some((p, st, io, res))
            })
        };
        // A program named in [`by_hash`]: as the console runs it. No skip is left out (a
        // lane the console keeps out of a region stays out of it), the per-lane branches
        // around its cross-lane code are the whole wave's ([`widen`]), and the two host
        // waves exchange there.
        if by_hash::rule(c) == Some(by_hash::Rule::WaveWide) {
            let again = widen(c, native, p, false);
            if done(&again) {
//~ ray tracing
                FORM.set(("wave-wide (by hash)", Fit::Exact));
//~ end
                return again.map(|(shader, _)| shader);
            }
        }
        // A program named in [`by_hash`]: as the console runs it. No skip is left out (a
        // lane the console keeps out of a region stays out of it), the per-lane branches
        // around its cross-lane code are the whole wave's ([`widen`]), the two host waves
        // exchange there, and first-lane reads of values made of scalars need no exchange
        // ([`lower::with_made`]).
        if by_hash::rule(c) == Some(by_hash::Rule::WaveWideMade) {
            let again = lower::with_made(|| widen(c, native, p, false));
            if done(&again) {
//~ ray tracing
                FORM.set(("wave-wide, made of scalars (by hash)", Fit::Exact));
//~ end
                return again.map(|(shader, _)| shader);
            }
        }
        // FAVELA (`LARP_DECAL_CB`, [`by_hash::decal_cb`]): the programs it names in the
        // console's branches (as [`by_hash::Rule::ConsoleBranches`] below) before the forms that
        // leave early-outs or skips out; refused, they go on as without the switch.
        if by_hash::rule(c) == Some(by_hash::Rule::ConsoleBranchesFirst) {
            let again = lower::with_console_branches(|| widen(c, native, p, true));
            if done(&again) {
//~ ray tracing
                FORM.set(("console branches first (by hash)", Fit::Exact));
//~ end
                return again.map(|(shader, _)| shader);
            }
        }
        let forms = [form(ir::without_early_outs(p)), form(ir::without_skips(p, false))];
        for f in &forms {
            if let Some((p, st, io, res)) = f {
                let again = emit_program(c, native, p, st, io, res);
                if done(&again) {
//~ ray tracing
                    FORM.set(("without early-outs or skips", Fit::Exact));
//~ end
                    return again.map(|(shader, _)| shader);
                }
            }
        }
        // exact first: each host wave on its own where that is exact (the idiom, every
        // form; no barriers), then the other exact forms; then approximate
        for exact in [true, false] {
            if !exact {
                // Before anything approximate, the exact forms that cost group barriers.
                // Every skip left out that the code after it cannot see
                // ([`ir::without_skips`], `deep`): most of the body is then code every
                // lane runs, where the two host waves can exchange.
                let deep = form(ir::without_skips(p, true));
                if let Some((p, st, io, res)) = &deep {
                    let again = emit_program(c, native, p, st, io, res);
                    if done(&again) {
//~ ray tracing
                        FORM.set(("without skips (deep)", Fit::Exact));
//~ end
                        return again.map(|(shader, _)| shader);
                    }
                }
                // A program named in [`by_hash`]: as the console runs it. The branches around
                // its wave-wide values are taken by the whole console wave ([`widen`], on the
                // program as it is: no skip is left out, so a wave with no lane left for a
                // region stays out of it as on the console), and the two host waves exchange
                // those values there.
                if by_hash::rule(c).is_some_and(by_hash::Rule::console_branches) {
                    let again = lower::with_console_branches(|| widen(c, native, p, true));
                    if done(&again) {
//~ ray tracing
                        FORM.set(("console branches (by hash)", Fit::Exact));
//~ end
                        return again.map(|(shader, _)| shader);
                    }
                }
            }
            if exact_only {
                continue;
            }
            // The program as it is before its other forms: a host wave on
            // its own may leave at an early-out as the console's wave does,
            // so nothing is gained by leaving the early-outs out, and
            // without them the lanes and groups the console drops after a
            // few loads walk every loop on whatever their records hold
            // (CS_Prop_BatchCull and CS_Tree_BatchCull: counts and offsets
            // read from the heap, in loops nested three deep).
            if idiom(p, st) == exact {
                let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                if done(&local) {
//~ ray tracing
                    FORM.set(if exact { ("local waves, the idiom", Fit::Exact) } else { ("local waves, not the idiom", Fit::Approximate) });
//~ end
                    return local.map(|(shader, _)| shader);
                }
            }
            for f in &forms {
                if let Some((p, st, io, res)) = f
                    && idiom(p, st) == exact
                {
                    let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                    if done(&local) {
//~ ray tracing
                        FORM.set(if exact { ("local waves, the idiom", Fit::Exact) } else { ("local waves, not the idiom", Fit::Approximate) });
//~ end
                        return local.map(|(shader, _)| shader);
                    }
                }
            }
        }
        if !exact_only {
            // Last: every mask and lane read per host wave.
            for f in &forms {
                if let Some((p, st, io, res)) = f {
                    let local = lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res));
                    if done(&local) {
//~ ray tracing
                        FORM.set(("local waves, any", Fit::Approximate));
//~ end
                        return local.map(|(shader, _)| shader);
                    }
                }
            }
            let local = lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res));
            if done(&local) {
//~ ray tracing
                FORM.set(("local waves, any", Fit::Approximate));
//~ end
                return local.map(|(shader, _)| shader);
            }
        }
        // Last of all: the per-lane branches around the places still stopped taken as the
        // console takes them, by the whole wave at once ([`widen`]), at two group barriers per
        // such branch, for a program every other form left at 64 lanes. It comes after every
        // other form because it puts group barriers inside branches and loops, and four runs
        // lost the card in a submission of two programs that had just moved to it
        // (`ptfx_CS_lightAtlas_Sprite` and `_Trail`); those programs are taken by an earlier
        // form and never get here. A program left at 64 lanes is refused by a host of 32-lane
        // waves (its pipeline fails, E_INVALIDARG on an RTX 5070), so it never runs either
        // way. On an RTX 5070 this brings `CS_Tiling_Generate_Opaque` and `CS_Visibility` to
        // 32 lanes.
        let deep = form(ir::without_skips(p, true));
        let bases = [
            deep.as_ref().map(|f| &f.0),
            forms[1].as_ref().map(|f| &f.0),
            forms[0].as_ref().map(|f| &f.0),
            Some(p),
        ];
        if let Some(base) = bases.into_iter().flatten().next() {
            let again = widen(c, native, base, false);
            if done(&again) {
//~ ray tracing
                FORM.set(("widened", Fit::Exact));
//~ end
                return again.map(|(shader, _)| shader);
            }
        }
//~ ray tracing
        // FAVELA: and the skips around loops left out too ([`ir::without_skips_of_loops`]), for
        // the programs named in [`by_hash`]: the cascade shadows' tile classification and
        // CS_SortRayTiles, whose pipelines an RTX 5090 refused (E_INVALIDARG): their dispatches
        // were dropped.
        if by_hash::loop_skips(c) {
            for deep in [false, true] {
                if let Some((p, st, io, res)) = form(ir::without_skips_of_loops(p, deep)) {
                    let again = emit_program(c, native, &p, &st, &io, &res);
                    if done(&again) {
                        FORM.set(("without skips of loops (by hash)", Fit::Exact));
                        return again.map(|(shader, _)| shader);
                    }
                }
            }
        }
//~ end
    }
    // SCC of a mask operation joined with a scalar test behind a per-lane skip (the 32-lane
    // trace programs): right once the wave takes that skip together ([`widen`]; the
    // lowering has named the skipped blocks).
    let original = match original {
        Err(ShaderError::Unsupported { what, .. })
            if native.stage == HwStage::Cs && (what == lower::LANE_MASK || what == lower::QUAD_AWAY) =>
        {
            let again = widen(c, native, p, false);
            match again {
                Ok(_) => again,
                Err(_) => emit_program(c, native, p, st, io, res),
            }
        }
        other => other,
    };
//~ ray tracing
    note_left_at_64(&original, "left at 64 lanes");
//~ end
    let original = original.map(|(shader, _)| shader);
    // Retry unsupported programs only. Threading can separate an unknown
    // register value from its apparent use on a mutually exclusive path.
    if !matches!(original, Err(ShaderError::Unsupported { .. })) {
        return settled(original, paired_err);
    }
    let edges = threading::constant_edges(p, st);
    if edges.is_empty() {
        return settled(original, paired_err);
    }
    let threaded = (|| -> Result<(Form, Option<u32>), ShaderError> {
        let p = ir::thread_edges(p, &edges)?;
        let st = structure::structure(&p)?;
        let io = io::raise(&p, native)?;
        let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
        emit_program(c, native, &p, &st, &io, &res)
    })();
//~ ray tracing
    note_left_at_64(&threaded, "left at 64 lanes, edges threaded");
    settled(threaded.map(|(shader, _)| shader), paired_err)
//~ was
//    settled(threaded.map(|(shader, _)| shader), paired_err)
//~ end
}

/// Whether a group barrier (`s_barrier`) is in a widened branch's region or its loop header
/// reached again from that region. With an indirect exit, any group barrier is considered
/// guarded. (larpcity/larp, GPL-3.0-or-later, as #4114 uses it.)
fn barrier_in_wide(p: &ir::Program, st: &structure::Structured, wide: &std::collections::HashSet<usize>) -> bool {
    let barrier = |blk: &ir::Block| blk.insts.iter().any(|i| i.name() == "s_barrier");
    if wide.is_empty() || !p.blocks.iter().any(barrier) {
        return false;
    }
    let Some(regions) = lower::branch_regions(st, true) else {
        return true;
    };
    let can_reach = |starts: &[usize], target: usize| -> bool {
        let mut seen = vec![false; st.exits.len()];
        let mut stack = Vec::new();
        for &from in starts {
            match st.exits.get(from) {
                Some(&structure::LaneExit::Jump(t)) => stack.push(t),
                Some(&structure::LaneExit::Branch { taken, not_taken, .. }) => {
                    stack.push(taken);
                    stack.push(not_taken);
                }
                Some(&structure::LaneExit::Indirect) => return true,
                _ => {}
            }
        }
        while let Some(u) = stack.pop() {
            if u == target || u >= seen.len() {
                return true;
            }
            if seen[u] {
                continue;
            }
            seen[u] = true;
            match st.exits[u] {
                structure::LaneExit::Jump(t) => stack.push(t),
                structure::LaneExit::Branch { taken, not_taken, .. } => {
                    stack.push(taken);
                    stack.push(not_taken);
                }
                structure::LaneExit::Indirect => return true,
                _ => {}
            }
        }
        false
    };
    regions.into_iter().filter(|(b, _)| wide.contains(b)).any(|(d, region)| {
        region.iter().enumerate().any(|(blk, &inside)| inside && p.blocks.get(blk).is_some_and(barrier))
            || (p.blocks.get(d).is_some_and(barrier)
                && (region.get(d).copied().unwrap_or(true) || {
                    let starts: Vec<usize> =
                        (0..st.exits.len()).filter(|&b| b == d || region.get(b).copied().unwrap_or(true)).collect();
                    can_reach(&starts, d)
                }))
    })
}

/// `p` (a console wave64 compute program on a host of 32-lane waves) with the per-lane
/// branches around its cross-lane code taken wave-wide ([`structure::structure_wide`]): the
/// lowering names the blocks where the two host waves must meet and could not
/// (`lower::take_needs`), the branches whose regions hold them are widened, and so on until
/// it translates or a branch cannot be widened. Only where a thread group is one console
/// wave: with several, the waves of a group would decide differently and a barrier inside
/// such a branch would wait for threads that never come.
///
/// `per_lane_resources`: the resources are tracked on the per-lane form of the program
/// instead of the widened one. A waterfall loop is proven on what a lane knows where it
/// enters the loop ([`resource::track`]); inside a widened branch a lane knows nothing of
/// its own EXEC bit, the proof fails, and the loop's first-lane read would be exchanged
/// between the host waves inside a loop each lane leaves on its own. The loop is the same
/// console code either way: a lane in EXEC is served on the pass that reads its own value,
/// and a lane outside EXEC (which the per-lane form does not bring there) has every
/// instruction of the loop masked off and leaves after one pass.
fn widen(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    per_lane_resources: bool,
) -> Result<(Form, Option<u32>), ShaderError> {
    const NOT: ShaderError = ShaderError::Unsupported {
        offset: 0,
        what: "wave-wide branches in a thread group of several console waves",
    };
    match native.io {
        // (a program whose waves are the host's meets no one: no barrier, any group)
        crate::native::StageIo::Cs(_) if !(native.wave64 && host_uses_wave32()) => {}
        crate::native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() == 64 => {}
        _ => return Err(NOT),
    }
    let mut wide = std::collections::HashSet::new();
    let per_lane = if per_lane_resources {
        let st = structure::structure(p)?;
        Some(resource::track(p, &native.layout, native.stage, Some(&st))?)
    } else {
        None
    };
    // larpcity/larp #3265 (GPL-3.0-or-later): the first stuck round also widens the inner
    // lane-mask branches ([`inner_lane_branches`]) as a guess, on trial in the next round:
    // kept if it translates, else dropped and that round made again without it. The same
    // translation, in fewer rounds.
    let mut may_guess = true;
    let mut guessed: Vec<usize> = Vec::new();
    loop {
        let made = structure::structure_wide(p, &wide).and_then(|st| {
            let tracked = match &per_lane {
                Some(_) => None,
                None => Some(resource::track(p, &native.layout, native.stage, Some(&st))?),
            };
            Ok((st, tracked))
        });
        let (st, tracked) = match made {
            Ok(made) => made,
            Err(_) if !guessed.is_empty() => {
                // (the passes refused the round with the guess: again without it)
                let trial = std::mem::take(&mut guessed);
                wide.retain(|b| !trial.contains(b));
                continue;
            }
            Err(e) => return Err(e),
        };
        let io = io::raise(p, native)?;
        let res = match (&per_lane, &tracked) {
            (Some(res), _) | (None, Some(res)) => res,
            (None, None) => unreachable!("tracked when there is no per-lane form"),
        };
        lower::take_needs();
        let r = emit_program(c, native, p, &st, &io, res);
        let needs = lower::take_needs();
        // (or translated for 64-lane waves still: shared memory read and written where not
        // every lane runs, whose blocks the lowering names too)
        let stuck = matches!(&r, Err(ShaderError::Unsupported { what, .. })
                if lower::needs_every_lane(what) || *what == lower::LANE_MASK && !needs.is_empty())
            || matches!(&r, Ok((_, Some(64)))) && !needs.is_empty();
        if !guessed.is_empty() && (stuck || r.is_err()) {
            let trial = std::mem::take(&mut guessed);
            wide.retain(|b| !trial.contains(b));
            continue;
        }
        if !stuck {
            // The console-wave form ([`lower::with_made`]) gives every thread the console
            // wave's scalars only if none written where some lanes run is read where the
            // others run too (a thread that skipped the writer would hold another value):
            // refused otherwise.
            if lower::made_on() && r.is_ok() {
                let escapes = lower::scalar_escapes(p, &st);
                if escapes.is_none_or(|e| !e.is_empty()) {
                    // A speculative widening can also fail the final scalar check.
                    if !guessed.is_empty() {
                        let trial = std::mem::take(&mut guessed);
                        wide.retain(|b| !trial.contains(b));
                        continue;
                    }
                    return Err(ShaderError::Unsupported {
                        offset: 0,
                        what: "a scalar written where some lanes run, read where the others run",
                    });
                }
            }
            return r;
        }
        let around = lower::branches_around_of(p, &st, res, &needs).unwrap_or_default();
        let more: Vec<usize> = around.iter().copied().filter(|b| !wide.contains(b)).collect();
//~ ray tracing
        let more = widenable(p, more);
//~ end
        if more.is_empty() {
            return r;
        }
        if std::mem::take(&mut may_guess) {
            guessed = inner_lane_branches(p, &st, &around, &needs);
            guessed.retain(|b| !wide.contains(b));
//~ ray tracing
            guessed = widenable(p, guessed);
//~ end
        }
        wide.extend(more);
        wide.extend(guessed.iter().copied());
    }
}

/// The branches on a lane mask (`s_cbranch_execz`, `execnz`, `vccz`, `vccnz`) inside the
/// region of a branch of `around` (per-lane branches of `st` about to be taken wave-wide,
/// [`lower::lane_regions`]) whose own region in `p`'s control flow (the blocks reached from
/// the branch before its immediate post-dominator) holds a block of `needs`: those that
/// [`widen`]'s later rounds may find per-lane, one ring at a time.
fn inner_lane_branches(
    p: &ir::Program,
    st: &structure::Structured,
    around: &[usize],
    needs: &[usize],
) -> Vec<usize> {
    let regions = lower::lane_regions(st).unwrap_or_default();
    let inside = |d: usize| {
        regions
            .iter()
            .any(|(a, r)| around.contains(a) && r.get(d).copied().unwrap_or(false))
    };
    let lane_mask = |d: usize| {
        matches!(p.blocks[d].exit, ir::Exit::Branch { .. })
            && matches!(
                p.blocks[d].insts.last().map(|i| i.name()),
                Some("s_cbranch_execz" | "s_cbranch_execnz" | "s_cbranch_vccz" | "s_cbranch_vccnz")
            )
    };
    let candidates: Vec<usize> = (0..p.blocks.len())
        .filter(|&d| !around.contains(&d) && lane_mask(d) && inside(d))
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    // (on `p`'s own control flow: the regions of `st` above are on the structured graph, whose
    // edges differ where branches are wide)
    let n = p.blocks.len();
    let pdom = lower::PostDominators::of(n, |b| p.blocks[b].exit.successors());

    candidates
        .into_iter()
        .filter(|&d| {
            // the immediate post-dominator: the strict one every other strict one post-dominates
            // (none for a block with no path to an exit, which keeps the full set: its walk is
            // bounded by `seen` alone and can only guess more, which the trial round covers)
            let strict: Vec<usize> = (0..n).filter(|&x| x != d && pdom.post(d, x)).collect();
            let ipdom = strict
                .iter()
                .copied()
                .find(|&x| strict.iter().all(|&y| y == x || pdom.post(x, y)));
            let mut seen = vec![false; n];
            let mut stack: Vec<usize> = p.blocks[d].exit.successors().iter().copied().collect();
            while let Some(b) = stack.pop() {
                if Some(b) == ipdom || b == d || std::mem::replace(&mut seen[b], true) {
                    continue;
                }
                if needs.contains(&b) {
                    return true;
                }
                stack.extend(p.blocks[b].exit.successors().iter().copied());
            }
            false
        })
        .collect()
}

//~ ray tracing

/// Of the blocks `more` whose branches [`widen`] would take wave-wide, those it may: not the
/// loop head P of a host ray query (the block of its [`sites::Kind::Proceed`]). P's test is
/// each lane's own and the substitution narrows EXEC nowhere: taken by the whole wave, every
/// lane in EXEC would go into the candidate's code while any lane's query has a candidate, and
/// a lane whose query has ended would call the candidate getters and the commit on it, its
/// body's code writing over its registers. With none left, [`widen`] stops where it is.
fn widenable(p: &ir::Program, more: Vec<usize>) -> Vec<usize> {
    let proceeds = |b: usize| {
        p.blocks[b].insts.iter().any(|i| sites::Synthetic::of(&i.machine).is_some_and(|s| s.kind == sites::Kind::Proceed))
    };
    more.into_iter().filter(|&b| !proceeds(b)).collect()
}

/// Whether `p` holds a host ray query's instructions ([`sites::substituted`]).
fn holds_queries(p: &ir::Program) -> bool {
    p.blocks.iter().flat_map(|b| &b.insts).any(|i| sites::Synthetic::of(&i.machine).is_some())
}
//~ end

/// The bits of a corner's vertex index in a mesh primitive export. The hardware's export
/// gives each corner ten bits: a 9-bit index and above it the corner's edge flag (bits 9,
/// 19 and 29), which is no part of the index. `LARP_MESH_EDGE_FLAGS=1` reads it so;
/// without it all ten bits are taken as the index, and a primitive with an edge flag set
/// names a vertex past the declared count and is culled.
fn corner_index_mask() -> u32 {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("LARP_MESH_EDGE_FLAGS").is_some_and(|v| v == "1")) {
        0x1FF
    } else {
        0x3FF
    }
}

/// A console wave64 compute program for a host of 32-lane waves, exact and without a group
/// barrier in its body: the program as the console runs it, each host thread running two
/// console lanes.
///
/// Every branch on a lane mask is taken by the whole wave ([`structure::structure_wide`]
/// with all of them), so the lanes of a wave stay together from the first instruction to the
/// last as on the console, EXEC is a guard on each vector instruction, and a scalar register
/// holds the wave's one value. Lowered as for a host of 64-lane waves, that is the console's
/// program lane for lane. [`lower::with_lane_pairs`] then gives each host thread lanes `n` and
/// `n + 32` of a console wave: a host wave of 32 holds all 64, and a ballot, a reduction, a
/// first-lane read is the console wave's without anything crossing between host waves.
///
/// For a thread group of whole console waves that uses no group memory (the console waves of
/// a group then share nothing; each is a host wave of the group's `threads / 2` host
/// threads). A single console wave may also use group memory, since both lanes
/// of each pair access it in console instruction order within one host wave (VODKA v0.7.1).
fn lane_pairs(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<(HostShader, Option<u32>), ShaderError> {
//~ ray tracing
    // A host ray query's loop runs per lane: widened here, a lane whose query has ended would
    // go on into its candidate's code with the other lane of its pair.
    if holds_queries(p) {
        return Err(ShaderError::Unsupported { offset: 0, what: "host ray queries with two console lanes to a host thread" });
    }
//~ end
    let per_lane = structure::structure(p)?;
    let wide: std::collections::HashSet<usize> =
        (0..p.blocks.len()).filter(|&b| per_lane.wave_any.get(b).copied().flatten().is_some()).collect();
    let st = structure::structure_wide(p, &wide)?;
    let io = io::raise(p, native)?;
    let res = resource::track(p, &native.layout, native.stage, Some(&st))?;
    lower::take_needs();
    let r = lower::with_lane_pairs(|| emit_program(c, native, p, &st, &io, &res));
    lower::take_needs();
    r.map(|(form, wave)| (form.shader, wave))
}

/// The translated program, and the wave size it requires of the host.
fn emit_program(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<(Form, Option<u32>), ShaderError> {
    let sig = |fourcc| -> Result<Vec<container::SigElement>, ShaderError> {
        match c.part(fourcc) {
            Some(part) => signature(part.data),
            None => Ok(Vec::new()),
        }
    };
    let pixel = native.stage == HwStage::Ps;
    let mut inputs = sig(FourCC::ISG1)?;
    let mut outputs = sig(FourCC::OSG1)?;
    // Interpolation as the console container's PSV0 declares it, falling back
    // to DXC's defaults when no PSV0 is present; pixel inputs that are read
    // also get the mode their barycentrics say.
    let psv_modes = c
        .part(FourCC::PSV0)
        .and_then(|p| psv_interps(p.data, pixel));
    let interpolated = if pixel { &mut inputs } else { &mut outputs };
    for e in interpolated {
        let from_psv = psv_modes.as_ref().and_then(|m| {
            let key = match e.row {
                Some(r) => (true, r, e.col, 0),
                None => (false, 0, 0, e.kind),
            };
            m.get(&key).copied().filter(|&mode| mode != 0)
        });
        e.interp = from_psv.unwrap_or(match (e.kind, e.comp) {
            (3, _) => 4,
            // Constant, as DXC declares it (the AMD compiler crashed on a
            // front face without a mode).
            (13, _) => 1,
            // Until a read says which mode (`lower`).
            (28, _) => 2,
            (0 | 6 | 7, 9) => 2,
            (0, _) => 1,
            _ => 0,
        });
    }
    // With a conservative depth output (SV_DepthLessEqual, GreaterEqual) DXIL
    // wants the position centroid (or per sample), as DXC declares it then.
    if pixel && outputs.iter().any(|e| matches!(e.kind, 18 | 19)) {
        for e in inputs.iter_mut().filter(|e| e.kind == 3) {
            if !matches!(e.interp, 5 | 7) {
                e.interp = 5;
            }
        }
    }
    // Per-primitive outputs are constant. The console never exports a
    // primitive id or cull flag a mesh shader writes (it culls with the
    // primitive export), so those rows are left out.
    let mut prims = sig(FourCC::PSG1)?;
    prims.retain(|e| !matches!(e.kind, 10 | 30));
    for e in &mut prims {
        e.interp = 1;
    }
    // A mesh group's id arrives multiplied by max(threads, vertices,
    // primitives) (the code divides by that); the thread count is in PSV0
    // from runtime info version 2 on.
    // shortcut: older containers fall back to the group's lane count, right
    // when the HLSL group fills its waves (the title's do).
    let mesh_stride = match &native.io {
        crate::native::StageIo::Ms(ms) => {
            let psv = c.part(FourCC::PSV0).map(|p| p.data);
            let threads = psv
                .filter(|d| crate::dxbc::u32_at(d, 0).is_ok_and(|n| n >= 48))
                .and_then(|d| crate::dxbc::u32_at(d, 4 + 36).ok());
            threads.map_or(ms.threads, |t| {
                t.max(ms.max_vertices).max(ms.max_primitives)
            })
        }
        _ => 0,
    };
    let parts = lower::Parts {
        native,
        p,
        st,
        io,
        res,
        inputs,
        outputs,
        prims,
        mesh_stride,
    };
    let lowered = || {
        lower::forget_quads_away();
        lower::with_idle_lds_reads(by_hash::idle_lds_reads(c), || lower::lower(&parts))
    };
    // (`LARP_PROMOTE_BY_CHAIN`: the places are ranked once for the lowerings below, and once
    // more where the block of list words is given up: a word read from the list waits longer)
    let _ranking = lower::by_chain_wanted().then(lower::Kept::new);
    let mut l = lowered()?;
    // Promoted table constant views (`LARP_PROMOTE_TABLE_CBV`) where the
    // stage's real root signature cost passes its room (the planner only
    // estimates it): lowered again with fewer, the least read left out,
    // down to none (the translation as with the switch off), so no
    // pipeline fails for them.
    if let Some((_, cap)) = lower::promotion_room(native.stage) {
        let cost = |l: &lower::Lowered| root_dwords(user_dwords(&l.user_data), &l.root_cbvs, &l.root_srvs, &l.root_uavs);
        // List words read as root constants (`LARP_LIST_WORD_ROOT`) go
        // first, the least read left out, down to none; then the promoted
        // views, as before.
        let words = |l: &lower::Lowered| l.user_data.iter().filter(|u| u.root == RootType::Other(USER_LIST_WORD)).count();
        // A word left out goes to the block of constants (`LARP_LIST_BLOCK`),
        // whose root view costs a dword more than the lists' table: where the
        // stage does not fit with it and no word left, it is lowered as with
        // that switch off, so no promoted view is given up for the block.
        // With `LARP_PROMOTE_BY_CHAIN` the promoted views ranked last go before the block,
        // down to one: what they save is less than the lists read again for want of it.
        // (`None`: no limit of these is set, so one in force around this translation stays, as
        // that of the unpromoted translations.)
        let again = |views: Option<usize>, block: bool, kept: Option<usize>| {
            let lists = || {
                lower::with_list_block_allowed(block, || match kept {
                    Some(most) => lower::with_list_word_limit(most, lowered),
                    None => lowered(),
                })
            };
            match views {
                Some(most) => lower::with_promotion_limit(most, lists),
                None => lists(),
            }
        };
        let mut kept = words(&l);
        let mut block = true;
        let mut views = None;
        loop {
            while kept > 0 && cost(&l) > cap {
                kept = kept.saturating_sub(((cost(&l) - cap) as usize).max(1));
                l = again(views, block, Some(kept))?;
                kept = kept.min(words(&l));
            }
            if cost(&l) <= cap || l.list_block.is_empty() {
                break;
            }
            if lower::by_chain_wanted() && l.promoted_cbvs.len() > 1 {
                let over = (cost(&l) - cap).div_ceil(2) as usize;
                views = Some(l.promoted_cbvs.len().saturating_sub(over).max(1));
                l = again(views, block, Some(kept))?;
                kept = kept.min(words(&l));
                continue;
            }
            block = false;
            l = again(views, block, None)?;
            kept = words(&l);
        }
        let mut most = l.promoted_cbvs.len();
        while most > 0 && cost(&l) > cap {
            let over = (cost(&l) - cap).div_ceil(2) as usize;
            most = most.saturating_sub(over.max(1));
            l = again(Some(most), block, Some(kept))?;
            most = most.min(l.promoted_cbvs.len());
        }
    }
    note_promotions(&l);
    let wave_size = l.wave_size;
    let shader = HostShader {
        stage: native.stage,
        dxil: l.dxil,
        user_data: l.user_data,
        static_samplers: l
            .samplers
            .iter()
            .enumerate()
//~ ray tracing
            .map(|(n, &w)| StaticSampler::immediate(w, l.cmp_samplers >> n & 1 != 0))
//~ was
//            .map(|(n, &w)| {
//                let mut s = StaticSampler::from_words(w);
//                if l.cmp_samplers >> n & 1 != 0 {
//                    s.filter |= 0x80;
//                }
//                s
//            })
//~ end
            .collect(),
        samplers: l.samplers,
        root_cbvs: l.root_cbvs,
        root_srvs: l.root_srvs,
        root_uavs: l.root_uavs,
        root_indexed_views: res.root_indexed_views.clone(),
        half_views: l.half_views,
        half_accesses: l.half_accesses,
        lds_meetings: l.lds_meetings,
        constant_reads: l.constant_reads,
        slot_views: l.slot_views,
        promoted_cbvs: l.promoted_cbvs,
        list_block: l.list_block,
    };
//~ ray tracing
    WAVE.set(wave_size);
//~ end
    Ok((Form { shader, loop_barriers: l.loop_barriers, split_lds_atomics: l.split_lds_atomics, waits: l.waits }, wave_size))
}

/// Since the start, of the programs translated here (not those served from
/// the shader cache): programs with a promoted table view, constant views
/// and shader resource views promoted (`LARP_PROMOTE_TABLE_CBV`,
/// `LARP_PROMOTE_TABLE_SRV_CB`), and the promotable places of each kind the
/// stage's room left out ([`promotion_counts`]).
static PROMOTIONS: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];

/// Counts a lowered program's promotions in [`PROMOTIONS`].
fn note_promotions(l: &lower::Lowered) {
    use std::sync::atomic::Ordering::Relaxed;
    let srvs = l.promoted_cbvs.iter().filter(|p| p.2 & PROMOTED_SRV != 0).count() as u64;
    let cbvs = l.promoted_cbvs.len() as u64 - srvs;
    let [eligible_cbvs, eligible_srvs] = l.promotion_eligible.map(u64::from);
    if cbvs + srvs > 0 {
        PROMOTIONS[0].fetch_add(1, Relaxed);
    }
    PROMOTIONS[1].fetch_add(cbvs, Relaxed);
    PROMOTIONS[2].fetch_add(srvs, Relaxed);
    PROMOTIONS[3].fetch_add(eligible_cbvs.saturating_sub(cbvs), Relaxed);
    PROMOTIONS[4].fetch_add(eligible_srvs.saturating_sub(srvs), Relaxed);
}

/// The counts of [`PROMOTIONS`] since the start: programs translated with
/// a promoted table view, table constant views promoted, table shader
/// resource views promoted, and promotable constant views and shader
/// resource views left to their tables for the stage's room. Translations
/// served from the shader cache are not counted.
pub fn promotion_counts() -> [u64; 5] {
    PROMOTIONS.each_ref().map(|c| c.load(std::sync::atomic::Ordering::Relaxed))
}

/// Per-element interpolation modes from a console container's `PSV0` part,
/// keyed by `(allocated, row, col, unallocated_kind)`.
fn psv_interps(
    d: &[u8],
    inputs: bool,
) -> Option<std::collections::HashMap<(bool, u32, u8, u8), u8>> {
    use crate::dxbc::u32_at;
    let info_sz = u32_at(d, 0).ok()? as usize;
    if info_sz < 36 || 4 + info_sz > d.len() {
        return None;
    }
    let in_el = usize::from(*d.get(4 + 28)?);
    let out_el = usize::from(*d.get(4 + 29)?);
    let mut pos = 4 + info_sz;
    let res_cnt = u32_at(d, pos).ok()? as usize;
    pos += 4;
    if res_cnt > 0 {
        let res_sz = u32_at(d, pos).ok()? as usize;
        pos = pos.checked_add(4)?.checked_add(res_cnt.checked_mul(res_sz)?)?;
    }
    let str_len = u32_at(d, pos).ok()? as usize;
    pos = pos.checked_add(4)?.checked_add(str_len)?;
    let idx_cnt = u32_at(d, pos).ok()? as usize;
    pos = pos.checked_add(4)?.checked_add(idx_cnt.checked_mul(4)?)?;
    if pos >= d.len() {
        return Some(std::collections::HashMap::new());
    }
    let el_sz = u32_at(d, pos).ok()? as usize;
    pos += 4;
    if el_sz < 14 {
        return None;
    }
    let (start, count) = if inputs { (0, in_el) } else { (in_el, out_el) };
    let end = start.checked_add(count)?;
    if pos.checked_add(end.checked_mul(el_sz)?)? > d.len() {
        return None;
    }
    let mut out = std::collections::HashMap::with_capacity(count);
    for k in start..end {
        let e = &d[pos + k * el_sz..pos + (k + 1) * el_sz];
        let alloc = e[10] >> 6 & 1 != 0;
        let key = if alloc {
            (true, u32::from(e[9]), (e[10] >> 4) & 3, 0)
        } else {
            (false, 0, 0, e[11])
        };
        out.insert(key, e[13]);
    }
    Some(out)
}

/// The rows of an `ISG1`/`OSG1` part.
fn signature(part: &[u8]) -> Result<Vec<container::SigElement>, ShaderError> {
    use crate::dxbc::u32_at;
    let count = u32_at(part, 0)? as usize;
    let base = u32_at(part, 4)? as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let at = base + 32 * i;
        let name_at = u32_at(part, at + 4)? as usize;
        let name = part
            .get(name_at..)
            .and_then(|s| s.split(|&b| b == 0).next())
            .ok_or(ShaderError::Malformed("signature name out of bounds"))?;
        let mask = *part
            .get(at + 24)
            .ok_or(ShaderError::Malformed("truncated"))?;
        if u32_at(part, at + 28)? != 0 {
            return Err(ShaderError::Unsupported {
                offset: 0,
                what: "a minimum-precision signature element",
            });
        }
        if u32_at(part, at)? != 0 {
            return Err(ShaderError::Unsupported {
                offset: 0,
                what: "a signature element of another stream",
            });
        }
        let kind = match u32_at(part, at + 12)? {
            0 => 0,
            1 => 3,
            2 => 6,
            3 => 7,
            4 => 4,
            5 => 5,
            6 => 1,
            7 => 10,
            8 => 2,
            9 => 13,
            10 => 12,
            64 => 16,
            65 => 17,
            66 => 14,
            67 => 19,
            68 => 18,
            69 => 20,
            70 => 15,
            23 => 28, // barycentrics
            25 => 30, // cull primitive
            _ => {
                return Err(ShaderError::Unsupported {
                    offset: 0,
                    what: "a system value in the signature",
                });
            }
        };
        // 16-bit elements are declared 32-bit; reading or writing one
        // converts (16-bit values travel packed on the console).
        let raw = u32_at(part, at + 16)?;
        let comp = match (kind, raw) {
            // DXIL declares the front face a uint (the validator insists).
            (13, _) => 5,
            (_, 1 | 4) => 5,
            (_, 2 | 5) => 4,
            (_, 3 | 6) => 9,
            (_, c) => {
                return Err(ShaderError::Unsupported {
                    offset: 0,
                    what: match c {
                        0 => "a signature element of unknown type",
                        _ => "a 64-bit signature element",
                    },
                });
            }
        };
        let register = u32_at(part, at + 20)?;
        out.push(container::SigElement {
            name: String::from_utf8_lossy(name).into_owned(),
            index: u32_at(part, at + 8)?,
            kind,
            comp,
            interp: 0,
            row: (register != u32::MAX).then_some(register),
            col: mask.trailing_zeros().min(3) as u8,
            cols: mask.count_ones().max(1) as u8,
            usage: 0,
            half: (4..=6).contains(&raw),
        });
    }
    Ok(out)
}

// Adapted from VODKA v0.7.1 (0585b408) tests, LarpCity #6131 / #6509 (GPL-3.0).
#[cfg(test)]
mod paired_retry_tests {
    use super::*;

    /// A minimal translated program: what these decisions weigh is which result the program
    /// carries, not what it holds.
    fn host_shader() -> HostShader {
        HostShader {
            stage: HwStage::Cs,
            dxil: Vec::new(),
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            promoted_cbvs: Vec::new(),
            list_block: Vec::new(),
        }
    }

    /// What the lane-pair capture keeps: a refusal naming a descriptor read only as data
    /// ([`lower::ONLY_DATA`]) -- the one refusal [`emit`] retries with
    /// [`lower::with_measured_descriptors`] -- at the place it was refused at. Every other
    /// refusal names nothing that retry acts on, and a success refuses nothing, so neither
    /// is kept.
    #[test]
    fn lane_pair_capture_keeps_only_data_at_its_place() {
        let data_refused = Err(ShaderError::Unsupported {
            offset: 0x2F,
            what: lower::ONLY_DATA,
        });
        assert_eq!(
            lane_pair_data_refusal(&data_refused),
            Some((0x2F, lower::ONLY_DATA)),
            "the data refusal is kept, at the place it was refused at",
        );
        // Another refusal names nothing the retry acts on.
        let other_refused = Err(ShaderError::Unsupported {
            offset: 0x18,
            what: lower::MASK_ELSEWHERE,
        });
        assert_eq!(
            lane_pair_data_refusal(&other_refused),
            None,
            "a refusal naming anything else is not kept",
        );
        // A success refuses nothing.
        let done = Ok((host_shader(), Some(32)));
        assert_eq!(lane_pair_data_refusal(&done), None, "a success refuses nothing");
    }

    /// The final form's own refusal, for the [`settled`] tests.
    fn own_refusal() -> Result<HostShader, ShaderError> {
        Err(ShaderError::Unsupported {
            offset: 0x18,
            what: lower::MASK_ELSEWHERE,
        })
    }

    /// The final result with the lane-pair refusal preferred: the [`lower::ONLY_DATA`]
    /// refusal stands in for the final form's own refusal -- [`emit`] retries it
    /// alone, and `MEASURED` is set only there -- at the place the lane-pair form was
    /// refused at. Everything else stands as it is.
    #[test]
    fn settled_prefers_the_lane_pair_data_refusal() {
        let paired = Some((0x2F, lower::ONLY_DATA));
        // The retry acts on the lane-pair refusal, so it is the one that stands.
        assert_eq!(
            settled(own_refusal(), paired),
            Err(ShaderError::Unsupported {
                offset: 0x2F,
                what: lower::ONLY_DATA,
            }),
            "the lane-pair data refusal stands, at its own place",
        );
        // With no lane-pair refusal, the final form's own refusal stands as it is.
        assert_eq!(
            settled(own_refusal(), None),
            own_refusal(),
            "with nothing to prefer, the final form's refusal stands",
        );
        // A success is never stood in for.
        assert_eq!(settled(Ok(host_shader()), paired), Ok(host_shader()), "a success stands");
        // The retry acts on an `Unsupported` refusal alone: any other result stands as it is.
        assert_eq!(
            settled::<HostShader>(
                Err(ShaderError::Isa {
                    offset: 0x4,
                    reason: "bad isa",
                }),
                paired,
            ),
            Err(ShaderError::Isa {
                offset: 0x4,
                reason: "bad isa",
            }),
            "a refusal that is not `Unsupported` stands",
        );
    }
    #[test]
    fn emit_forms_preserves_only_data_refusal_for_measured_retry() {
        let paired = Some(Err(ShaderError::Unsupported {
            offset: 0x2F,
            what: lower::ONLY_DATA,
        }));
        assert_eq!(
            paired_or_refused(Ok(host_shader()), paired, 0x1234, true),
            Err(ShaderError::Unsupported {
                offset: 0x2F,
                what: lower::ONLY_DATA,
            }),
            "emit_forms must preserve the paired form data-only refusal for the measured retry",
        );
    }

    #[test]
    fn emit_forms_keeps_wave64_fallback_when_lane_pair_data_is_refused() {
        let paired = Some(Err(ShaderError::Unsupported {
            offset: 0x2F,
            what: lower::ONLY_DATA,
        }));
        let result = paired_or_refused(Ok(host_shader()), paired, 0x1234, false);
        assert!(matches!(result, Ok(shader) if shader.stage == HwStage::Cs));
    }
}

#[cfg(test)]
mod no_live_quads_tests {
    //! Port of larp-amd `5d8a17b0`/`1b44bb3d`/`a36fdaf6`'s tests (GPL-3.0-or-later), with the
    //! vendor gating of FAVELA (14/12): AMD the list, Intel `all`, NVIDIA nothing.
    use super::{DEFAULT_NO_LIVE_QUADS, NoLiveQuads, QuadsHost, parse_no_live_quads};

    const A: u64 = 0xc10e_7d95_d826_6d2a;
    const B: u64 = 0x43fc_2af1_f709_20f1;
    const OTHER: u64 = 0x0123_4567_89ab_cdef;

    #[test]
    fn unset_takes_the_list_on_amd_every_program_on_intel_and_none_on_nvidia() {
        assert!(DEFAULT_NO_LIVE_QUADS.windows(2).all(|w| w[0] < w[1]), "the default list is searched: keep it in order");
        for unset in [None, Some(""), Some("  "), Some("list"), Some("default")] {
            let asked = parse_no_live_quads(unset);
            assert_eq!(asked, NoLiveQuads::ByHost);
            for program in DEFAULT_NO_LIVE_QUADS {
                assert!(asked.takes(QuadsHost::Amd, program));
                assert!(asked.takes(QuadsHost::Intel, program));
                assert!(!asked.takes(QuadsHost::Other, program));
            }
            assert!(!asked.takes(QuadsHost::Amd, OTHER));
            assert!(asked.takes(QuadsHost::Intel, OTHER));
            assert!(!asked.takes(QuadsHost::Other, OTHER));
        }
    }

    #[test]
    fn off_takes_none_and_all_takes_every_program_whatever_the_host() {
        for off in ["0", "off", "none", " OFF "] {
            let asked = parse_no_live_quads(Some(off));
            assert_eq!(asked, NoLiveQuads::None, "{off:?}");
            for host in [QuadsHost::Amd, QuadsHost::Intel, QuadsHost::Other] {
                assert!(!asked.takes(host, A));
            }
        }
        for all in ["1", "on", "all", "All"] {
            let asked = parse_no_live_quads(Some(all));
            assert_eq!(asked, NoLiveQuads::All, "{all:?}");
            for host in [QuadsHost::Amd, QuadsHost::Intel, QuadsHost::Other] {
                assert!(asked.takes(host, A) && asked.takes(host, OTHER));
            }
        }
    }

    #[test]
    fn a_list_takes_the_programs_it_names_only_on_any_host() {
        let asked = parse_no_live_quads(Some(" C10E7D95D8266D2A , 43fc2af1f70920f1,c10e7d95d8266d2a,"));
        assert_eq!(asked, NoLiveQuads::Named(vec![B, A]));
        for host in [QuadsHost::Amd, QuadsHost::Intel, QuadsHost::Other] {
            assert!(asked.takes(host, A) && asked.takes(host, B));
            assert!(!asked.takes(host, A + 1));
        }
    }

    #[test]
    fn a_value_that_is_no_list_of_hashes_is_as_unset() {
        for bad in ["yes", "c10e7d95", "c10e7d95d8266d2a,xyz", "c10e7d95d8266d2a;43fc2af1f70920f1", ","] {
            assert_eq!(parse_no_live_quads(Some(bad)), NoLiveQuads::ByHost, "{bad:?}");
        }
    }

    /// The cache's key holds the switch only where it takes a program: an NVIDIA host with it
    /// unset keys nothing (its translations are those of before the port), and a host it changes
    /// something for is never served the other form's.
    #[test]
    fn the_cache_key_differs_exactly_where_the_translations_do() {
        let key = |value: Option<&str>, host: QuadsHost| parse_no_live_quads(value).key(host);
        assert_eq!(key(None, QuadsHost::Other), None);
        assert_eq!(key(Some("0"), QuadsHost::Other), None);
        assert_eq!(key(Some("0"), QuadsHost::Amd), None);
        assert_eq!(key(Some("0"), QuadsHost::Intel), None);
        assert_eq!(
            key(None, QuadsHost::Amd).as_deref(),
            Some("35dff73759428365,43fc2af1f70920f1,59b1ba494f18c894,b37565055f2f7d3b,c10e7d95d8266d2a")
        );
        assert_eq!(
            key(Some("c10e7d95d8266d2a,b37565055f2f7d3b,59b1ba494f18c894,43fc2af1f70920f1,35dff73759428365"), QuadsHost::Other),
            key(None, QuadsHost::Amd)
        );
        assert_eq!(key(None, QuadsHost::Intel).as_deref(), Some("all"));
        assert_eq!(key(Some("ALL"), QuadsHost::Other), key(None, QuadsHost::Intel));
        assert_ne!(key(Some("1"), QuadsHost::Amd), key(None, QuadsHost::Amd));
        for value in [None, Some("0"), Some("all"), Some("c10e7d95d8266d2a"), Some("junk")] {
            for host in [QuadsHost::Amd, QuadsHost::Intel, QuadsHost::Other] {
                let asked = parse_no_live_quads(value);
                let takes_some = asked.takes(host, A) || asked.takes(host, B) || asked.takes(host, OTHER);
                assert_eq!(asked.key(host).is_some(), takes_some, "{value:?} {host:?}");
            }
        }
    }
//~ ray tracing

    #[test]
    fn the_glass_is_taken_on_amd_past_rdna2_only() {
        let unset = parse_no_live_quads(None);
        assert!(unset.takes(QuadsHost::AmdLater, super::LATER_NO_LIVE_QUADS));
        assert!(DEFAULT_NO_LIVE_QUADS.iter().all(|&h| unset.takes(QuadsHost::AmdLater, h)));
        assert!(!unset.takes(QuadsHost::AmdLater, OTHER));
        for host in [QuadsHost::Amd, QuadsHost::Other] {
            assert!(!unset.takes(host, super::LATER_NO_LIVE_QUADS), "{host:?}");
        }
        assert!(!parse_no_live_quads(Some("0")).takes(QuadsHost::AmdLater, super::LATER_NO_LIVE_QUADS));
        assert_ne!(unset.key(QuadsHost::AmdLater), unset.key(QuadsHost::Amd));
        assert_eq!(unset.key(QuadsHost::Other), None, "NVIDIA keys nothing");
    }
//~ was
//~ end
}
