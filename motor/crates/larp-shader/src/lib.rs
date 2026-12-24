//! Xbox Series shaders to host shaders.
//!
//! An Xbox Series shader is a standard DXBC container ([`dxbc`]). Its `DXIL`
//! part ([`dxil`]) may carry Xbox additions around the LLVM bitcode: an
//! `XDAT` table before it indexing blobs after it, among them `xbop`
//! (compiler options) and the zlib-compressed GFX10 code. The bitcode may use
//! console-only intrinsics, so the GFX10 code is translated in general.

pub mod bvh;
pub mod dxbc;
pub mod dxil;
pub mod emit;
pub mod gfx10;
pub mod io;
pub mod ir;
pub mod native;
pub mod resource;
pub mod spill;
pub mod structure;

pub use dxbc::{Container, FourCC, Part};
pub use dxil::{DxilProgram, ShaderKind, XboxExtras};
pub use native::{
    HwStage, NativeProgram, ResourceType, RootParam, RootType, UsedResource, native_programs,
};

// Adapted from hodenbaer's VODKA #1505 (bbc4959765855a2c1938f800e5d4c37eae6aa3af), as
// released in skuza-oss/vodka v0.7.1 (0585b408) (GPL-3.0).
/// Pipeline workers catch translation panics and reuse the thread
/// (`larp-gpu`'s `make_caught_with`). Restore each temporary mode on unwind too,
/// before another shader on the same worker can inherit it.
pub(crate) fn with_translation_setting<T: Copy + 'static, R>(
    key: &'static std::thread::LocalKey<std::cell::Cell<T>>,
    value: T,
    f: impl FnOnce() -> R,
) -> R {
    struct Restore<'a, T: Copy>(&'a std::cell::Cell<T>, T);
    impl<T: Copy> Drop for Restore<'_, T> {
        fn drop(&mut self) {
            self.0.set(self.1);
        }
    }

    key.with(|cell| {
        let _restore = Restore(cell, cell.replace(value));
        f()
    })
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShaderError {
    #[error("not a DXBC container")]
    NotDxbc,
    #[error("malformed shader: {0}")]
    Malformed(&'static str),
    #[error("GFX10 code at {offset:#x}: {reason}")]
    Isa { offset: usize, reason: &'static str },
    /// Valid code the translator cannot handle yet: an opcode name or a construct.
    #[error("GFX10 code at {offset:#x}: {what} is not supported")]
    Unsupported { offset: usize, what: &'static str },
}

// Porte de larpcity/larp 4a6c376 e 6a792ee (GPL-3.0-or-later), adaptado em 2026-12-09 para
// FAVELA: as fontes do tradutor em tres listas ([`sources`], [`scoped_sources`],
// [`aux_sources`]); `tests/sources.rs` confere que cada arquivo esta em exatamente uma.
/// Sources of parts only some programs reach, kept out of every translation's key
/// ([`sources`]) and taken by the key of the programs that reach them instead
/// ([`emit::rules_for`]): `emit/alike.rs` for the programs of `by_hash::ALIKE`,
/// `emit/own_bits.rs` for wave64 compute programs of more than 32 threads on a host of
/// 32-lane waves.
pub(crate) const SCOPED_ALIKE: &str = include_str!("emit/alike.rs");
pub(crate) const SCOPED_OWN_BITS: &str = include_str!("emit/own_bits.rs");

/// The translator's own sources, by which translations kept on disk tell
/// whether this translator made them (`larp-gpu` `shader_cache`): a
/// rebuild that changed no file here keeps them (the fork larp-amd,
/// 4436f8f1). Every source file of the crate but:
/// - the data files of the rules by hash (`emit/by_hash/*.rs` and
///   `emit/sites/table.rs`, the tables read by the code of `emit::by_hash`
///   and `emit::sites`): each translation is kept by what of them applies to
///   its program instead ([`emit::rules_for`]);
/// - the parts only some programs reach ([`scoped_sources`]): in the key of
///   those programs alone ([`emit::rules_for`]);
/// - what no translation runs ([`aux_sources`]): tests, the host test runner,
///   the validator's wrapper and the rectangle geometry shader.
//~ ray tracing
///
/// A file here may hold parts marked as the ray tracing's ([`without_marked`]): they change no
/// translation while walks are kept ([`emit::sites::trace_on_host`]), and the key of one made
/// with queries has them by itself (`emit::sites::feed`), so what is kept on disk is told by
/// the files as they are without those parts.
pub fn sources() -> &'static [&'static str] {
//~ was
//pub fn sources() -> &'static [&'static str] {
//~ end
    &[
        include_str!("bvh.rs"),
        include_str!("dxbc.rs"),
        include_str!("dxil.rs"),
        include_str!("emit/bitcode.rs"),
        include_str!("emit/bitcode/aligned.rs"),
        include_str!("emit/bitcode/banks.rs"),
        include_str!("emit/bitcode/finite.rs"),
        include_str!("emit/bitcode/helper_exit.rs"),
        include_str!("emit/bitcode/jam.rs"),
        include_str!("emit/bitcode/meetings.rs"),
        include_str!("emit/bitcode/once.rs"),
        include_str!("emit/bitcode/opt.rs"),
        include_str!("emit/bitcode/opt/early.rs"),
        include_str!("emit/bitcode/opt/foldcache.rs"),
        include_str!("emit/bitcode/pairs.rs"),
        include_str!("emit/bitcode/rows.rs"),
        include_str!("emit/bitcode/zero_rule.rs"),
        include_str!("emit/by_hash.rs"),
        include_str!("emit/container.rs"),
        include_str!("emit/counted.rs"),
        include_str!("emit/halves.rs"),
        include_str!("emit/intersect.rs"),
        include_str!("emit/lower.rs"),
        include_str!("emit/lower/chain.rs"),
        include_str!("emit/lower/perm.rs"),
        include_str!("emit/lower/readcheck.rs"),
        include_str!("emit/made.rs"),
        include_str!("emit/meshcut.rs"),
        include_str!("emit/mod.rs"),
        include_str!("emit/sampler.rs"),
        include_str!("emit/shader.rs"),
        include_str!("emit/sites.rs"),
        include_str!("emit/threading.rs"),
        include_str!("emit/wave.rs"),
        include_str!("gfx10/fields.rs"),
        include_str!("gfx10/mod.rs"),
        include_str!("gfx10/opcodes.rs"),
        include_str!("gfx10/sp3.rs"),
        include_str!("io.rs"),
        include_str!("ir.rs"),
        include_str!("lib.rs"),
        include_str!("native.rs"),
        include_str!("resource.rs"),
        include_str!("spill.rs"),
        include_str!("structure.rs"),
    ]
}

/// The sources of parts only some programs reach, in the key of those programs alone
/// ([`emit::rules_for`]) and not in every translation's ([`sources`]): `emit/alike.rs` and
/// `emit/own_bits.rs` by a digest of their own (`SCOPED_ALIKE`, `SCOPED_OWN_BITS`);
/// `emit/rayquery.rs`, `emit/sites/find.rs` and `emit/sites/run.rs`, which only a program
/// whose walks are host ray queries reaches, by the digest `emit::sites::feed` takes of them.
pub fn scoped_sources() -> &'static [&'static str] {
    &[
        SCOPED_ALIKE,
        SCOPED_OWN_BITS,
        include_str!("emit/rayquery.rs"),
        include_str!("emit/sites/find.rs"),
        include_str!("emit/sites/run.rs"),
    ]
}

/// The crate's sources that no translation runs ([`emit::translate`],
/// [`emit::translate_quad_masked`]), in no key: the modules only tests compile, the host
/// D3D12 test runner (`emit/host.rs`), the DXIL validator's wrapper (`emit/validator.rs`),
/// the rectangle geometry shader made per pipeline (`emit/rect.rs`) and the cutter of meshlet
/// buffers, which works on the title's data (`emit/meshlets.rs`).
pub fn aux_sources() -> &'static [&'static str] {
    &[
        include_str!("emit/align_bench.rs"),
        include_str!("emit/bitcode/aligned/aligned_tests.rs"),
        include_str!("emit/bitcode/finite/finite_tests.rs"),
        include_str!("emit/bitcode/jam/jam_tests.rs"),
        include_str!("emit/bitcode/listing.rs"),
        include_str!("emit/bitcode/meetings/fuzz.rs"),
        include_str!("emit/bitcode/once/once_tests.rs"),
        include_str!("emit/bitcode/opt/opt_tests.rs"),
        include_str!("emit/bitcode/rows/rows_tests.rs"),
        include_str!("emit/bitcode/zero_rule/hard_tests.rs"),
        include_str!("emit/bitcode/zero_rule/zero_rule_tests.rs"),
        include_str!("emit/buffer_tests.rs"),
        include_str!("emit/defrag_tests.rs"),
        include_str!("emit/visibility_tests.rs"),
        include_str!("emit/float_forms_tests.rs"),
        include_str!("emit/fp16_forms_tests.rs"),
        include_str!("emit/guarda_bench.rs"),
        include_str!("emit/lote_tests.rs"),
        include_str!("emit/meshlets.rs"),
        include_str!("emit/opt_validate.rs"),
        include_str!("emit/pixel_mask_tests.rs"),
        include_str!("emit/rows_bench.rs"),
        include_str!("resource/movrel_tests.rs"),
        include_str!("emit/host.rs"),
        include_str!("emit/rect.rs"),
        include_str!("emit/sites/tests.rs"),
        include_str!("emit/validator.rs"),
        include_str!("ir/tests.rs"),
    ]
}

//~ ray tracing
/// `source` as it was before its marked parts: lines between `//~ ray tracing` and `//~ was`
/// go, the lines from there to `//~ end` lose the `//` they start with.
pub fn without_marked(source: &str) -> std::borrow::Cow<'_, str> {
    const MARK: &str = "//~ ray tracing";
    if !source.lines().any(|l| l.trim() == MARK) {
        return source.into();
    }
    let mut out = String::with_capacity(source.len());
    let mut part = 0;
    for line in source.split_inclusive('\n') {
        match (part, line.trim()) {
            (0, MARK) => part = 1,
            (1, "//~ was") => part = 2,
            (1 | 2, "//~ end") => part = 0,
            (0, _) => out.push_str(line),
            (2, _) => out.push_str(line.strip_prefix("//").unwrap_or(line)),
            _ => {}
        }
    }
    out.into()
}

/// The switches the translation of a shader reads (`LARP_...`): part of
/// what a kept translation was made with.
//~ was
///// The switches the translation of a shader reads (`LARP_...`): part of
///// what a kept translation was made with.
//~ end
pub const SWITCHES: &[&str] = &[
    "LARP_BVH_FENCES",
    "LARP_BVH_SAME_PAGE",
    "LARP_COHERENT_VIEWS",
    "LARP_F16_NEAREST",
    "LARP_FAST_MATH",
    "LARP_FINITE_SOURCES",
    "LARP_FIRST_LANE_ONCE",
    "LARP_FMA_SPLIT",
    "LARP_HEAP_FIRST_LANE",
    "LARP_HEAP_NONUNIFORM",
    "LARP_HOST_WAVE",
    "LARP_INLINE_SHIFTS",
    "LARP_JOIN_EDGES",
    "LARP_LANE_CONSTANTS_RAW",
    "LARP_LEGACY_DENOM_FLOOR",
    "LARP_LEGACY_KPOS",
    "LARP_LEGACY_Z",
    "LARP_LICM_CBUF",
    "LARP_LIST_BLOCK",
    "LARP_LIST_WORD_ROOT",
    "LARP_LOOP_EXIT",
    "LARP_LOOP_REPORT",
    "LARP_MEMORY_FAST_FAULT",
    "LARP_MESH_COUNTS",
    "LARP_MESH_COUNTS_FOLD",
    "LARP_MESH_EDGE_FLAGS",
    "LARP_MESH_FOLD_HOIST",
    "LARP_MESH_FOLD_SKIP",
    "LARP_MESH_FOLD_JAM",
    "LARP_FOLD_CACHE_PROGRAMS",
    "LARP_MOVREL_WATERFALL",
    "LARP_NATIVE_FP16",
    "LARP_NATIVE_FP16_LISTED_FULL",
    "LARP_NATIVE_FP16_PROGRAMS",
    "LARP_NATIVE_FP16_SAFE",
    "LARP_PROMOTE_BY_CHAIN",
    "LARP_PROMOTE_ROOM_EXACT",
    "LARP_PROMOTE_TABLE_CBV",
    "LARP_PROMOTE_TABLE_SRV_CB",
    "LARP_PS_HELPER_EXIT",
    "LARP_NO_LIVE_QUADS",
    "LARP_RAW_ALIGN",
    "LARP_RDNA_FLOAT",
    "LARP_READ_CHECK",
    "LARP_ROW_VIEWS",
    "LARP_RQ_BRANCH",
    "LARP_SHADER_LOOP_LIMIT",
    "LARP_SHADER_OPT",
    "LARP_SHORT_RECIPES",
    "LARP_SMART_BARRIER",
    "LARP_SPLIT_PAIRS",
    "LARP_SPLIT_PAIRS_STRICT",
    "LARP_USER_ZERO",
    "LARP_WAVE32_RELAX",
    "LARP_XCHG_BANKS",
    "LARP_ZERO_RULE_ONCE",
];
