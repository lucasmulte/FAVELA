//! Translated shaders kept on disk (decision 0003): under the configured
//! cache folder, keyed by the container's content, by the translator
//! that translated it (the BLAKE3 of its sources and settings, [`build`]),
//! and by the rules by hash that apply to the container's program
//! (`larp_shader::emit::rules_for`), so a changed translator never serves
//! an old translation, one that did not change keeps its translations
//! through a rebuild, and a rule by hash edited, added or removed translates
//! again only the programs it applies to. Entries go through
//! `larp-pipeline`'s content-addressed cache, which writes them
//! atomically; an entry that does not read back is translated again.
//!
//! The entry is our own encoding of [`HostShader`]: a field added to it
//! must be added to `encode` and `decode` too (entries of older builds
//! are ignored anyway).

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use larp_pipeline::{Cache, Converter};
use larp_shader::emit::{HostShader, StaticSampler, UserData};
use larp_shader::resource::RootIndexedView;
use larp_shader::{HwStage, RootType};

static CACHE: OnceLock<Cache> = OnceLock::new();
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
/// Translations made but not stored (the cache folder full, locked or read-only): handed back
/// from memory for this run ([`cached_with`]). Adapted from Whiskey v0.1.1 by frizzynero
/// (nerofrizzy/Whiskey, GPL-3.0-or-later), as released in skuza-oss/vodka v0.7.1 (0585b408).
static STORE_FAILURES: AtomicU64 = AtomicU64::new(0);
static WARN_WRITE: std::sync::Once = std::sync::Once::new();

/// Translations made this run that could not be stored in the shader cache.
#[allow(dead_code)]
pub(crate) fn store_failures() -> u64 {
    STORE_FAILURES.load(Ordering::Relaxed)
}

/// `shader`, made but not stored by the cache (`error`): counted and said once a run.
fn store_failed(error: &dyn std::fmt::Display, shader: HostShader) -> HostShader {
    STORE_FAILURES.fetch_add(1, Ordering::Relaxed);
    MISSES.fetch_add(1, Ordering::Relaxed);
    WARN_WRITE.call_once(|| {
        tracing::warn!(
            target: "larp_gpu::host",
            %error,
            "shader cache: a translation could not be stored (disk full, folder locked or read-only); \
             kept in memory for this run, the game goes on (translated again next run)"
        );
    });
    shader
}

/// Keeps translated shaders in `dir` from now on.
pub fn use_shader_cache(dir: PathBuf) {
    match Cache::open(dir) {
        Ok(cache) => {
            let _ = CACHE.set(cache);
        }
        Err(e) => tracing::warn!(error = %e, "shader cache: cannot be opened, every shader is translated afresh"),
    }
}

/// Shaders found in the cache and translated since the start.
pub(crate) fn counts() -> (u64, u64) {
    (HITS.load(Ordering::Relaxed), MISSES.load(Ordering::Relaxed))
}
//~ ray tracing

/// `f`, with every translation it makes on this thread in the walks form of a program with a
/// walk (`larp_shader::emit::sites::keeping_walks`): no `find` and no plan, so fast, and keyed
/// and kept as where walks are kept (one entry with a run without rays).
pub(crate) fn walks_form<R>(f: impl FnOnce() -> R) -> R {
    larp_shader::emit::sites::keeping_walks(f)
}

/// Translations of the queries form of a program with a walk made on a title thread
/// ([`TitleSide`]): to stay 0 (said in the "host pipelines: all made" line).
pub(crate) static QUERIES_ON_TITLE: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// This thread is the title's, asking for a host pipeline ([`TitleSide`]).
    static TITLE_SIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Marks this thread as the title's while it lives (put back as it was on drop, a panic
/// too): a translation of the queries form of a program with a walk made here is counted
/// ([`QUERIES_ON_TITLE`]) and said, as it must never be.
pub(crate) struct TitleSide(bool);

impl TitleSide {
    pub(crate) fn new() -> Self {
        TitleSide(TITLE_SIDE.replace(true))
    }
}

impl Drop for TitleSide {
    fn drop(&mut self) {
        TITLE_SIDE.set(self.0);
    }
}

/// Whether this thread is marked the title's ([`TitleSide`]).
pub(crate) fn title_side() -> bool {
    TITLE_SIDE.get()
}

/// Before a translation of `container` that was not in the cache: counted and said if it is
/// the queries form of a program with a walk on a title thread (in the walks form
/// `sites::walker` is false: `keeping_walks`).
fn queries_on_title(container: &[u8]) {
    if title_side() && larp_shader::emit::sites::walker(container) {
        let n = QUERIES_ON_TITLE.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 || n.is_power_of_two() {
            tracing::error!(
                translations = n,
                "ray tracing: a program with a walk translated with its queries on the title's thread (never meant to be)"
            );
        }
    }
}

/// The error of a translation made past the room of its lane conditions, which is not kept
/// ([`Translate::convert`]): the translation is handed back all the same ([`cached`]).
const NOT_KEPT: &str = "translated past the room of its lane conditions: not kept";

/// What became of a translation just made on this thread, as to keeping it ([`made_now`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Made {
    /// Kept, as any translation.
    Kept,
    /// Its lane conditions ran past the room of a program of many walks, and it has its
    /// queries all the same: not written (another run may make it otherwise), nothing in its
    /// place.
    NotKept,
    /// It fell back to its walks past that room (`LARP_RT_LANES_SECONDS`, `LARP_RT_LANES_MB`):
    /// not written; in its place the marker that says so, with the room ([`fell_back`]), so
    /// that later runs with the same room take its walks at once ([`cached_with`]). The time
    /// is the wall clock's unless `LARP_RT_LANES_CLOCK=thread` counts it of the thread that
    /// plans (FAVELA 23/12), so a busy machine can mark a program a quiet one would fit; the
    /// marker stands until the room, that clock, the translator or the cache changes (a second
    /// more in `LARP_RT_LANES_SECONDS` tries every marked program's queries again).
    FellBack,
}

/// [`Made`] of the translation just made on this thread (taken: also called before it, to
/// clear what an earlier one left): `larp_shader::emit::sites::take_room_ran_out` and
/// `larp_shader::emit::with_queries`.
fn made_now() -> Made {
    made_of(larp_shader::emit::sites::take_room_ran_out(), larp_shader::emit::with_queries())
}

/// [`Made`] of a translation whose lane conditions ran past the room of a program of many
/// walks (`ran_out`) or not, made with its queries (`queries`) or not.
fn made_of(ran_out: bool, queries: bool) -> Made {
    match (ran_out, queries) {
        (false, _) => Made::Kept,
        (true, true) => Made::NotKept,
        (true, false) => Made::FellBack,
    }
}

/// The first bytes of the marker of a translation that fell back to its walks past the room
/// of its lane conditions ([`fell_back`]); never those of a translation ([`MAGIC`]).
const FELL_BACK: &[u8; 4] = b"VSHW";

/// The marker kept in place of a translation of the queries form of a program with a walk
/// that fell back to its walks past the room of its lane conditions, `room` (seconds, MB:
/// `larp_shader::emit::sites::lanes_room`): [`FELL_BACK`], the two numbers, and what it means
/// in words. The key of such a program has the room too (`sites::feed`), so with another room
/// it is not even looked at; the room in it is checked all the same ([`marked_room`]).
fn fell_back(room: (u64, u64)) -> Vec<u8> {
    let mut out = FELL_BACK.to_vec();
    out.extend(room.0.to_le_bytes());
    out.extend(room.1.to_le_bytes());
    out.extend(format!("fell back past the limits ({} s, {} MB)", room.0, room.1).bytes());
    out
}

/// The room of a marker ([`fell_back`]); `None` for anything else (a translation).
fn marked_room(bytes: &[u8]) -> Option<(u64, u64)> {
    let rest = bytes.strip_prefix(FELL_BACK)?;
    let seconds = u64::from_le_bytes(rest.get(..8)?.try_into().ok()?);
    let mb = u64::from_le_bytes(rest.get(8..16)?.try_into().ok()?);
    Some((seconds, mb))
}

/// The walks form of a program to take where its marker says its queries fell back with the
/// room of this run ([`cached_with`]).
type Walks<'a> = Option<&'a dyn Fn() -> Result<HostShader, String>>;
//~ end

/// What identifies this translator: the BLAKE3 of its sources
/// (`larp_shader::sources`: the rules by hash are not among them, each
/// program's key takes its own, [`cached`]), of this file (the entries' encoding),
/// and of the translation settings it runs with (the loop limit, the view heap's null slot and the
/// end of the title's slots there, the clean-up passes, and every
/// `LARP_` switch a translation reads, `larp_shader::SWITCHES`).
fn build() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| {
        let limit = larp_shader::emit::loop_limit();
        if limit != larp_shader::emit::DEFAULT_LOOP_LIMIT {
            tracing::info!(
                limit,
                "LARP_SHADER_LOOP_LIMIT: translated loops stop sooner"
            );
        }
        // FAVELA (23/12, s28-guardas): what is asked of the translator by names it takes no more. A
        // plan written for an older build would measure less than it says, and nothing would tell.
        {
            let (bits, after) = larp_shader::emit::asked_in_vain();
            if bits != 0 {
                tracing::warn!(
                    target: "larp_gpu::host",
                    left_out = bits,
                    taken = larp_shader::emit::shader_opt(),
                    "LARP_SHADER_OPT: some of its bits are none of its passes and do nothing (8192, 32768 and 65536 are LARP_ZERO_RULE_ONCE now, 1024 to 4096 LARP_EARLY_READS' own)"
                );
            }
            if after {
                tracing::warn!(
                    target: "larp_gpu::host",
                    "LARP_LEGACY_AFTER is not taken any more and does nothing: LARP_ZERO_RULE_ONCE=todos,p0,depois does what it did, and the proofs besides"
                );
            }
        }
        // FAVELA (lote do tradutor 13/12): the proof line of the translator's switches.
        tracing::info!(
            target: "larp_gpu::host",
            fma_split = larp_shader::emit::fma_split_mode(),
            fog_tile_bounds = larp_shader::emit::fog_tile_bounds(),
            water_resolve = larp_shader::emit::water_resolve(),
            shadow_pairs = larp_shader::emit::shadow_pairs(),
//~ ray tracing
            shadow_wavewide = larp_shader::emit::shadow_wavewide(),
            shadow_loops_open = larp_shader::emit::shadow_loops_open(),
            classifier_uint = larp_shader::emit::classifier_uint(),
            compare_reduction = larp_shader::emit::compare_reduction(),
//~ end
            decal_cb = larp_shader::emit::decal_cb(),
            legacy_z = larp_shader::emit::legacy_z(),
            legacy_kpos = ?larp_shader::emit::legacy_kpos(),
            xchg_banks = larp_shader::emit::xchg_banks(),
            shader_opt = larp_shader::emit::shader_opt(),
            promote_table_cbv = larp_shader::emit::promote_table_cbv(),
            user_zero = larp_shader::emit::user_zero(),
            rq_branch = larp_shader::emit::rq_branch(),
            // FAVELA (claude-lote 16/12): the batch of fork ideas, each off unless asked for.
            inline_shifts = larp_shader::emit::lote_switches() & larp_shader::emit::lote::INLINE_SHIFTS != 0,
            legacy_denom_floor = larp_shader::emit::lote_switches() & larp_shader::emit::lote::LEGACY_DENOM_FLOOR != 0,
            bvh_same_page = larp_shader::emit::lote_switches() & larp_shader::emit::lote::BVH_SAME_PAGE != 0,
            memory_fast_fault = larp_shader::emit::lote_switches() & larp_shader::emit::lote::MEMORY_FAST_FAULT != 0,
            list_word_root = larp_shader::emit::list_word_root(),
            lds_join = ?larp_shader::emit::lds_join(),
            pairs_over_split = ?larp_shader::emit::pairs_over_split(),
            quad_exact = ?larp_shader::emit::quad_exact_asked(),
            makeup = ?larp_shader::emit::makeup(),
            cube_arrays = larp_shader::emit::cube_arrays(),
            road_gradients = larp_shader::emit::road_gradients(),
            water_fallback = larp_shader::emit::water_fallback(),
            list_block = larp_shader::emit::lote_switches() & larp_shader::emit::lote::LIST_BLOCK != 0,
            promote_room_exact = larp_shader::emit::promote_room_exact(),
            promote_table_srv = larp_shader::emit::promote_table_srv(),
            promote_by_chain = larp_shader::emit::promote_by_chain(),
            lane_constants_raw = larp_shader::emit::lane_constants_raw(),
            read_check = larp_shader::emit::read_check(),
            "shader translator: unfused multiply-adds (LARP_FMA_SPLIT), fog tile bounds (LARP_FOG_TILE_BOUNDS), water resolve (LARP_WATER_RESOLVE), \
             rounded min/max mips, SSR pre-passes wave-wide, f16 to nearest even without the bit path, \
             mesh groups folded to one wave of 32"
        );
        // FAVELA s28-pixel: the start line of `LARP_MASK_BY_PATH`, `LARP_PS_KILL` and `LARP_PS_HALVES`
        let by_path = larp_shader::emit::mask_by_path();
        let (kills, halves) = (larp_shader::emit::ps_kill(), larp_shader::emit::ps_halves());
        if by_path.pixels || by_path.programs != larp_shader::emit::Programs::None || kills != 0 || halves != 0 {
            tracing::info!(
                target: "larp_gpu::host",
                pixels = by_path.pixels,
                programs = ?by_path.programs,
                kills,
                halves,
                "shader translator: lane masks by the path of the lane (LARP_MASK_BY_PATH), where a pixel \
                 program's dead quads leave (LARP_PS_KILL) and its 16-bit floats made of f32 ones \
                 (LARP_PS_HALVES)"
            );
        }
        // FAVELA 23/12 (`desenhos`)
        let [word_root, block] = larp_shader::emit::lists_in_draws_only();
        if word_root || block {
            tracing::info!(
                target: "larp_gpu::host",
                list_word_root = word_root,
                list_block = block,
                "shader translator: list words out of the lists in the draws' programs alone; the compute programs as \
                 without the switch"
            );
        }
        if *larp_shader::emit::early_reads() != larp_shader::emit::Programs::None {
            tracing::info!(
                target: "larp_gpu::host",
                programs = ?larp_shader::emit::early_reads(),
                how = larp_shader::emit::early_reads_how(),
                "shader translator: LARP_EARLY_READS: in these compute programs, reads taken up out of the branches \
                 that hold them back"
            );
        }
        if *larp_shader::emit::early_reads_mesh() != larp_shader::emit::Programs::None {
            tracing::info!(
                target: "larp_gpu::host",
                programs = ?larp_shader::emit::early_reads_mesh(),
                how = larp_shader::emit::early_reads_mesh_how(),
                "shader translator: LARP_EARLY_READS_MESH: in these mesh programs, reads taken up out of the branches \
                 that hold them back"
            );
        }
//~ ray tracing
        if larp_shader::emit::gi_ultra_cache() {
            tracing::info!(
                target: "larp_gpu::host",
                "shader translator: LARP_GI_ULTRA_CACHE: the reflections' temporal resolves (71883e40, 34992f2b) \
                 with 4,608 bytes of group memory, 16 entries a column"
            );
        }
        if larp_shader::emit::gi_ultra_filter() {
            tracing::info!(
                target: "larp_gpu::host",
                "shader translator: LARP_GI_ULTRA_FILTER: the reflections' spatial filters (63381c32, ff6fdf23) \
                 write each pixel from its own texel when the trace is as wide as the screen"
            );
        }
        if larp_shader::emit::gi_ultra_tiles().corner {
            tracing::info!(
                target: "larp_gpu::host",
                "shader translator: LARP_GI_ULTRA_TILES: the same filters take a tile's corner in pixels, not in \
                 pixels over two, when the trace is as wide as the screen"
            );
        }
        if let Some(asked) = larp_shader::emit::gi_ultra_tiles_refused() {
            tracing::warn!(
                target: "larp_gpu::host",
                asked,
                filter = larp_shader::emit::gi_ultra_filter(),
                "LARP_GI_ULTRA_TILES does nothing: it takes 1, corner or record, and needs LARP_GI_ULTRA_FILTER on"
            );
        }
        let prefilter = larp_shader::emit::gi_ultra_prefilter();
        if prefilter != larp_shader::emit::Prefilter::Title {
            tracing::info!(
                target: "larp_gpu::host",
                how = ?prefilter,
                "shader translator: LARP_GI_ULTRA_PREFILTER: the light probes' prefilter (5ed77e9e), Wide: with \
                 14,336 bytes of group memory, which hold a probe of 32 x 32; Skip: without the two smaller maps"
            );
        }
        if larp_shader::emit::light_atlas_groups() {
            tracing::info!(
                target: "larp_gpu::host",
                "shader translator: LARP_LIGHT_ATLAS_GROUPS: the particle light atlas' arguments (dc20f390) \
                 in rows of 32,768 groups at most, not 65,536"
            );
        }
        if *larp_shader::emit::tuned_programs() != larp_shader::emit::Programs::None {
            tracing::info!(
                target: "larp_gpu::host",
                programs = ?larp_shader::emit::tuned_programs(),
                "shader translator: LARP_TUNED_PROGRAMS: these compute programs run a form written for 32-lane waves"
            );
        }
//~ end
        let mut hash = blake3::Hasher::new();
//~ ray tracing
        for source in larp_shader::sources().iter().copied().chain([include_str!("shader_cache.rs")]) {
            let source = larp_shader::without_marked(source);
            hash.update(&(source.len() as u64).to_le_bytes());
//~ was
//        for source in larp_shader::sources().iter().copied().chain([include_str!("shader_cache.rs")]) {
//            hash.update(&(source.len() as u64).to_le_bytes());
//~ end
            hash.update(source.as_bytes());
        }
        // (Porte de larpcity/larp 4a6c376, GPL-3.0-or-later, adaptado em 2026-12-09 para
        // FAVELA: a versao do pacote saiu da chave; so as fontes dizem o tradutor.)
        hash.update(&limit.to_le_bytes());
        // So are the view heap's null slot (it differs by host GPU) and the
        // null slot that ends the title's slots there (it follows from the
        // host's own regions, `descriptor/host.rs`): a translation cached
        // with another clamp must not be served.
        crate::descriptor::host::probe_view_limit();
        hash.update(&larp_shader::emit::view_heap_limit().to_le_bytes());
        hash.update(&larp_shader::emit::view_title_limit().to_le_bytes());
        // And whether the host runs waves of 32 (wave64 programs are made
        // for them then), host-dependent RDNA shader codegen settings, and the
        // switches whose default differs under Wine (`LARP_LOOP_EXIT`,
        // `LARP_JOIN_EDGES`).
        hash.update(&[
            u8::from(larp_shader::emit::host_uses_wave32()),
            u8::from(larp_shader::emit::bvh_fences_enabled()),
            u8::from(larp_shader::emit::host_amd()),
            u8::from(larp_shader::emit::host_native_fp16()),
            u8::from(larp_shader::emit::heap_first_lane()),
            larp_shader::emit::fast_math(),
            u8::from(larp_shader::emit::native_fp16()),
            u8::from(larp_shader::emit::f16_nearest()),
            u8::from(larp_shader::emit::smart_barrier()),
            u8::from(larp_shader::emit::wave32_relax()),
            u8::from(larp_shader::emit::loop_exit()),
            u8::from(larp_shader::emit::join_edges()),
        ]);
        // FAVELA (13/12): the float forms' whole mask (it was one byte of the list above).
        hash.update(&larp_shader::emit::rdna_float().to_le_bytes());
        // And the programs whose heap indices are marked non-uniform: their default list
        // depends on the host (RDNA 2), not only on LARP_HEAP_NONUNIFORM.
        for program in larp_shader::emit::heap_nonuniform_programs() {
            hash.update(&program.to_le_bytes());
        }
        // So are the switches a translation reads: without them here a
        // run with a translator switch set is served the translations an
        // earlier run of the same executable cached with the switch unset.
        for name in larp_shader::SWITCHES {
            hash.update(name.as_bytes());
            hash.update(b"=");
            if let Some(value) = std::env::var_os(name) {
                hash.update(value.as_encoded_bytes());
            }
            hash.update(&[0]);
        }
        // And the AMD/Intel ports' switches as they come out on this host, their vendor defaults
        // included (the host device is made by now, as for the fences above): nothing where they
        // take nothing, so the key holds a value only on a host or run they change something for
        // (`LARP_NO_LIVE_QUADS`, `LARP_COHERENT_VIEWS`; larp-amd, FAVELA 14/12).
        if let Some(value) = larp_shader::emit::no_live_quads_key() {
            hash.update(b"LARP_NO_LIVE_QUADS=");
            hash.update(value.as_bytes());
            hash.update(&[0]);
        }
        if larp_shader::emit::coherent_views() {
            hash.update(b"LARP_COHERENT_VIEWS=1\0");
        }
        // `LARP_MESH_COUNTS`'s AMD default (item A7, FAVELA 17/12): nothing where it is off.
        if let Some(value) = larp_shader::emit::mesh_counts_key() {
            hash.update(b"LARP_MESH_COUNTS_HOST=");
            hash.update(value.as_bytes());
            hash.update(&[0]);
        }
        // `LARP_ROW_VIEWS` as it comes out on this card (FAVELA 23/12, s28-linha): a translation made
        // with it reads a slot of the view heap that a host it is not for hands out to other views.
        // Nothing where it is off.
        if larp_shader::emit::row_views_wanted() {
            hash.update(b"LARP_ROW_VIEWS_HOST=1\0");
        }
//~ ray tracing
        // Mesh programs kept unfolded (a card of waves narrower than 32): nothing elsewhere.
        if larp_shader::emit::mesh_fold_held() {
            hash.update(b"MESH_FOLD_HELD=1\0");
        }
//~ was
//~ end
        // FAVELA pilha (17/12, FILA-GPU 1n): the translator switches on by default, by their
        // EFFECTIVE value: the raw variables above are the same (unset) whether the default is on
        // or off, so without these an older cache would serve translations made with them off.
        hash_effective_defaults(
            &mut hash,
            larp_shader::emit::list_word_root(),
            larp_shader::emit::rq_branch(),
            larp_shader::emit::native_fp16_programs(),
        );
        // And which clean-up passes ran over the translated code.
        hash.update(&larp_shader::emit::shader_opt().to_le_bytes());
        *hash.finalize().as_bytes()
    })
}

/// The translator switches that are on by default (FAVELA pilha, 17/12), as they come out on
/// this run: `LARP_LIST_WORD_ROOT`, `LARP_RQ_BRANCH` and the per-program FP16 list
/// (`LARP_NATIVE_FP16_PROGRAMS`, `padrao` when unset). Part of [`build`].
fn hash_effective_defaults(hash: &mut blake3::Hasher, list_word_root: bool, rq_branch: bool, fp16_programs: &[u64]) {
    hash.update(b"EFFECTIVE LARP_LIST_WORD_ROOT=");
    hash.update(&[u8::from(list_word_root), 0]);
    hash.update(b"EFFECTIVE LARP_RQ_BRANCH=");
    hash.update(&[u8::from(rq_branch), 0]);
    hash.update(b"EFFECTIVE LARP_NATIVE_FP16_PROGRAMS=");
    hash.update(&(fp16_programs.len() as u64).to_le_bytes());
    for program in fp16_programs {
        hash.update(&program.to_le_bytes());
    }
    hash.update(&[0]);
}

#[cfg(test)]
mod effective_default_tests {
    use super::hash_effective_defaults;

    fn key(list_word_root: bool, rq_branch: bool, fp16: &[u64]) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash_effective_defaults(&mut hash, list_word_root, rq_branch, fp16);
        *hash.finalize().as_bytes()
    }

    #[test]
    fn each_effective_default_changes_the_key() {
        let on = key(true, true, &[1, 2]);
        assert_eq!(on, key(true, true, &[1, 2]));
        assert_ne!(on, key(false, true, &[1, 2]), "LARP_LIST_WORD_ROOT");
        assert_ne!(on, key(true, false, &[1, 2]), "LARP_RQ_BRANCH");
        assert_ne!(on, key(true, true, &[]), "LARP_NATIVE_FP16_PROGRAMS off");
        assert_ne!(on, key(true, true, &[1]), "LARP_NATIVE_FP16_PROGRAMS list");
    }

    /// The trap of FILA-GPU 1n: with the variables unset, the raw part of the key is the same in
    /// the old build (switches off by default) and in the pilha (on by default). The effective
    /// part is what tells them apart: the old key had none, and the old translator's values (off,
    /// no FP16 list) give another key than the pilha's (on, the vetted list) too.
    #[test]
    fn default_on_and_the_old_build_without_the_switch_key_differently() {
        let raw = |hash: &mut blake3::Hasher| {
            for name in ["LARP_LIST_WORD_ROOT", "LARP_RQ_BRANCH", "LARP_NATIVE_FP16_PROGRAMS"] {
                hash.update(name.as_bytes());
                hash.update(b"=");
                hash.update(&[0]);
            }
        };
        let mut old = blake3::Hasher::new();
        raw(&mut old);
        let old = *old.finalize().as_bytes();
        let mut pilha = blake3::Hasher::new();
        raw(&mut pilha);
        hash_effective_defaults(&mut pilha, true, true, larp_shader::emit::NATIVE_FP16_VETTED);
        let pilha = *pilha.finalize().as_bytes();
        assert_ne!(old, pilha);
        let mut old_values = blake3::Hasher::new();
        raw(&mut old_values);
        hash_effective_defaults(&mut old_values, false, false, &[]);
        assert_ne!(*old_values.finalize().as_bytes(), pilha);
    }
}

/// The translation of a console shader container, from the cache when
/// there is one.
pub(crate) fn host_shader(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::translate(c).map_err(|e| e.to_string());
    translation(container, "shader.dxil", translate)
}

/// The quad mask variant of a pixel program's translation
/// (`larp_shader::emit::translate_quad_masked`), from the cache when there
/// is one: an entry of its own, beside the program's translation.
pub(crate) fn host_shader_quad_masked(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::translate_quad_masked(c).map_err(|e| e.to_string());
    translation(container, "shader-quad-mask.dxil", translate)
}

/// [`host_shader`], or with `quad_masked` [`host_shader_quad_masked`],
/// with no table constant view promoted to a root CBV
/// (`larp_shader::emit::with_promotion_limit`, as with
/// `LARP_PROMOTE_TABLE_CBV=0`): for a program whose replacement reads its
/// table views, and for a pipeline whose stages together would not fit
/// the root signature with their promotions (`crate::pipeline`). An
/// entry of its own, beside the program's translation.
pub(crate) fn host_shader_unpromoted(container: &[u8], quad_masked: bool) -> Result<HostShader, String> {
    use larp_shader::emit::with_promotion_limit;
    if quad_masked {
        let translate =
            |c: &[u8]| with_promotion_limit(0, || larp_shader::emit::translate_quad_masked(c)).map_err(|e| e.to_string());
        translation(container, "shader-quad-mask-unpromoted.dxil", translate)
    } else {
        let translate = |c: &[u8]| with_promotion_limit(0, || larp_shader::emit::translate(c)).map_err(|e| e.to_string());
        translation(container, "shader-unpromoted.dxil", translate)
    }
}

/// The variant of a mesh program that draws its meshlets in pieces
/// (`larp_shader::emit::translate_meshlet_cut`, `LARP_MESHLET_CUT`), or
/// with `unpromoted` the same as [`host_shader_unpromoted`] makes a
/// translation, from the cache when there is one: entries of their own,
/// beside the program's translation.
pub(crate) fn host_shader_meshlet_cut(container: &[u8], unpromoted: bool) -> Result<HostShader, String> {
    use larp_shader::emit::{translate_meshlet_cut, with_promotion_limit};
    if unpromoted {
        let translate = |c: &[u8]| with_promotion_limit(0, || translate_meshlet_cut(c)).map_err(|e| e.to_string());
        translation(container, "shader-meshlet-cut-unpromoted.dxil", translate)
    } else {
        let translate = |c: &[u8]| translate_meshlet_cut(c).map_err(|e| e.to_string());
        translation(container, "shader-meshlet-cut.dxil", translate)
    }
}

fn translation(
    container: &[u8],
    id: &'static str,
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    match CACHE.get() {
        Some(cache) => cached(
            cache,
            id,
            build(),
            larp_shader::emit::host_uses_wave32(),
            larp_shader::emit::differs_by_diagnostics(container),
            &larp_shader::emit::rules_for(container),
            container,
            translate,
        ),
        None => translate(container),
    }
}

/// The cache entry's converter: the build, host wave mode, diagnostics mark,
/// rules and container in ([`KEYED`] bytes before the container), the encoded
/// translation out. `ran` tells a miss from a hit.
struct Translate<F> {
    /// The converter's name: the translation or its quad mask variant.
    id: &'static str,
    translate: F,
    ran: AtomicBool,
    /// The translation just made and encoded, for [`cached_with`] to hand back if the cache
    /// cannot store it (Whiskey v0.1.1, frizzynero).
    kept: std::sync::Mutex<Option<HostShader>>,
//~ ray tracing
    /// A translation made but not written ([`Translate::made`]), for [`cached`] to hand back.
    held: std::sync::Mutex<Option<HostShader>>,
    /// What became of the translation just made on this thread ([`made_now`]); taken before
    /// it too, to clear it.
    made: fn() -> Made,
    /// The room of lane conditions of this run, for the marker of one that fell back
    /// ([`fell_back`]).
    room: (u64, u64),
//~ end
}

impl<F: Fn(&[u8]) -> Result<HostShader, String> + Send + Sync> Converter for Translate<F> {
    fn id(&self) -> &'static str {
        self.id
    }
    fn version(&self) -> u32 {
        // Version 1 did not distinguish translations made for 32-lane hosts.
        2
    }
    fn convert(&self, input: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.ran.store(true, Ordering::Relaxed);
//~ ray tracing
        let _ = (self.made)();
        queries_on_title(&input[KEYED..]);
        let shader = (self.translate)(&input[KEYED..]).map_err(anyhow::Error::msg)?;
        // (past the room of its lane conditions: never written, handed back by `cached`; with
        // its queries, nothing in its place, so the next run translates it again; fallen back
        // to its walks, the marker that says so with the room)
        match (self.made)() {
            Made::Kept => {}
            Made::NotKept => {
                *self.held.lock().unwrap_or_else(|e| e.into_inner()) = Some(shader);
                anyhow::bail!(NOT_KEPT);
            }
            Made::FellBack => {
                *self.held.lock().unwrap_or_else(|e| e.into_inner()) = Some(shader);
                return Ok(fell_back(self.room));
            }
        }
//~ was
//        let shader = (self.translate)(&input[KEYED..]).map_err(anyhow::Error::msg)?;
//~ end
        let _zone = larp_tracy::zone!("shader cache: encode");
        let bytes = encode(&shader);
        *self.kept.lock().unwrap_or_else(|e| e.into_inner()) = Some(shader);
        Ok(bytes)
    }
}

/// The key's bytes before the container: the build, the host wave mode, the
/// diagnostics mark and the rules.
const KEYED: usize = 32 + 1 + 1 + 32;

/// `diagnostics`: whether this build's translation of the container is one a
/// build without the diagnostics feature does not make
/// (`larp_shader::emit::differs_by_diagnostics`). Only those entries are
/// kept apart: every other translation is the same in both builds, which
/// share them. `rules`: the digest of the rules by hash that apply to the
/// container's program (`larp_shader::emit::rules_for`).
fn cached(
    cache: &Cache,
    id: &'static str,
    build: &[u8; 32],
    wave32: bool,
    diagnostics: bool,
    rules: &[u8; 32],
    container: &[u8],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
//~ ray tracing
    let room = larp_shader::emit::sites::lanes_room();
    // (where the marker of a fallback past this room stands for the queries form: the walks
    // form, keyed and kept as where walks are kept, `walks_form`; no marker is ever there)
    let walks = || {
        walks_form(|| {
            cached_with(
                cache,
                id,
                build,
                wave32,
                larp_shader::emit::differs_by_diagnostics(container),
                &larp_shader::emit::rules_for(container),
                container,
                &translate,
                made_now,
                room,
                None,
            )
        })
    };
    cached_with(cache, id, build, wave32, diagnostics, rules, container, &translate, made_now, room, Some(&walks))
}

/// [`cached`], with `made` saying what became of a translation just made ([`made_now`]),
/// `room` the room of lane conditions of this run (`larp_shader::emit::sites::lanes_room`),
/// and `walks` what to take where the entry is the marker of a fallback past that room
/// ([`fell_back`]; `None`: translated again).
#[allow(clippy::too_many_arguments)]
fn cached_with(
    cache: &Cache,
    id: &'static str,
    build: &[u8; 32],
    wave32: bool,
    diagnostics: bool,
    rules: &[u8; 32],
    container: &[u8],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
    made: fn() -> Made,
    room: (u64, u64),
    walks: Walks<'_>,
) -> Result<HostShader, String> {
//~ end
    let input = [&build[..], &[u8::from(wave32)], &[u8::from(diagnostics)], &rules[..], container].concat();
    debug_assert_eq!(input.len(), KEYED + container.len());
    let converter = Translate {
        id,
        translate,
        ran: AtomicBool::new(false),
        kept: std::sync::Mutex::new(None),
//~ ray tracing
        held: std::sync::Mutex::new(None),
        made,
        room,
//~ end
    };
    for _ in 0..2 {
//~ ray tracing
        let looked = cache.get_or_convert(&converter, &input);
        let kept = converter.kept.lock().unwrap_or_else(|e| e.into_inner()).take();
        let held = converter.held.lock().unwrap_or_else(|e| e.into_inner()).take();
        let path = match looked {
            Ok(path) => match held {
                // (translated, and the marker of a fallback past the room written in its
                // place: [`Translate::convert`])
                Some(shader) => {
                    MISSES.fetch_add(1, Ordering::Relaxed);
                    tracing::info!(
                        path = %path.display(),
                        seconds = room.0,
                        mb = room.1,
                        "shader cache: translated with its walks past the room of its lane conditions; marked \
                         so, later runs with this room (LARP_RT_LANES_SECONDS, LARP_RT_LANES_MB) take its walks \
                         at once (another room tries its queries again)"
                    );
                    return Ok(shader);
                }
                None => path,
            },
            // (translated, and not written: [`Translate::convert`])
            Err(e) => match held {
                Some(shader) => {
                    MISSES.fetch_add(1, Ordering::Relaxed);
                    tracing::info!("shader cache: {NOT_KEPT}");
                    return Ok(shader);
                }
                // (translated, and the cache could not store it: from memory, Whiskey v0.1.1)
                None => match kept {
                    Some(shader) => return Ok(store_failed(&format_args!("{e:#}"), shader)),
                    None => return Err(format!("{e:#}")),
                },
            },
        };
        let bytes = {
            let _zone = larp_tracy::zone!("shader cache: read");
            std::fs::read(&path).ok()
        };
        // The marker of a fallback past the room: with this run's room, the walks form at
        // once (no attempt at the queries); with another (or nothing to take), translated
        // again.
        if let Some(marked) = bytes.as_deref().and_then(marked_room) {
            if let (true, Some(walks)) = (marked == room, walks) {
                tracing::debug!(
                    path = %path.display(),
                    seconds = room.0,
                    mb = room.1,
                    "shader cache: its queries fell back past this room before; its walks at once"
                );
                // (said where its rays are bound, `rt::ray_program`: nothing else says why)
                larp_shader::emit::sites::note_fell_back(container, room);
                return walks();
            }
            tracing::debug!(path = %path.display(), ?marked, ?room, "shader cache: a fallback past another room, translated again");
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let read = bytes.and_then(|b| decode(&b));
//~ was
//        let path = cache
//            .get_or_convert(&converter, &input)
//            .map_err(|e| format!("{e:#}"))?;
//        let read = {
//            let _zone = larp_tracy::zone!("shader cache: read");
//            std::fs::read(&path).ok().and_then(|b| decode(&b))
//        };
//~ end
        if let Some(shader) = read {
            let (counter, what) = if converter.ran.load(Ordering::Relaxed) {
                (&MISSES, "translated and cached")
            } else {
                (&HITS, "from the cache")
            };
            counter.fetch_add(1, Ordering::Relaxed);
            tracing::trace!(path = %path.display(), "shader cache: {what}");
            return Ok(shader);
        }
        // (just translated, and its entry does not read back: the translation in memory)
        if let Some(shader) = kept {
            tracing::debug!(path = %path.display(), "shader cache: entry just written does not read back, kept in memory");
            let _ = std::fs::remove_file(&path);
            return Ok(store_failed(&"the entry just written does not read back", shader));
        }
        tracing::debug!(path = %path.display(), "shader cache: entry unreadable, translated again");
        let _ = std::fs::remove_file(&path);
    }
    MISSES.fetch_add(1, Ordering::Relaxed);
    (converter.translate)(container)
}

const MAGIC: &[u8; 4] = b"VSH1";
const STAGES: [HwStage; 8] = [
    HwStage::Ls,
    HwStage::Hs,
    HwStage::Es,
    HwStage::Gs,
    HwStage::Vs,
    HwStage::Ps,
    HwStage::Ms,
    HwStage::Cs,
];

fn root_code(r: RootType) -> u32 {
    match r {
        RootType::Constants => 0,
        RootType::Descriptor => 1,
        RootType::Table => 2,
        RootType::ImmediateSampler => 3,
        RootType::ResourceHeap => 4,
        RootType::SamplerHeap => 5,
        RootType::Other(x) => 6 + x,
    }
}

fn root_type(code: u32) -> RootType {
    match code {
        0 => RootType::Constants,
        1 => RootType::Descriptor,
        2 => RootType::Table,
        3 => RootType::ImmediateSampler,
        4 => RootType::ResourceHeap,
        5 => RootType::SamplerHeap,
        x => RootType::Other(x - 6),
    }
}

/// Little-endian words and length-prefixed lists.
fn encode(s: &HostShader) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let word = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    let stage = STAGES.iter().position(|&x| x == s.stage).unwrap_or(0) as u32;
    word(&mut out, stage);
    word(&mut out, s.dxil.len() as u32);
    out.extend(&s.dxil);
    word(&mut out, s.user_data.len() as u32);
    for u in &s.user_data {
        for v in [u.index, u32::from(u.slot), root_code(u.root), u.dword] {
            word(&mut out, v);
        }
    }
    word(&mut out, s.samplers.len() as u32);
    for sampler in &s.samplers {
        for &v in sampler {
            word(&mut out, v);
        }
    }
    word(&mut out, s.static_samplers.len() as u32);
    for t in &s.static_samplers {
        let [u, v, w] = t.address;
        let words = [
            t.filter,
            u,
            v,
            w,
            t.mip_lod_bias.to_bits(),
            t.max_anisotropy,
            t.comparison,
            t.border,
            t.min_lod.to_bits(),
            t.max_lod.to_bits(),
        ];
        for v in words {
            word(&mut out, v);
        }
    }
    for slots in [&s.root_cbvs, &s.root_srvs, &s.root_uavs] {
        word(&mut out, slots.len() as u32);
        out.extend(slots);
    }
    word(&mut out, s.root_indexed_views.len() as u32);
    for view in &s.root_indexed_views {
        for value in [
            u32::from(view.table_slot),
            u32::from(view.constant_slot),
            view.constant_dword,
            view.byte_offset,
            u32::from(view.shift),
        ] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.half_views.len() as u32);
    for &(slot, dword) in &s.half_views {
        word(&mut out, u32::from(slot));
        word(&mut out, dword);
    }
    word(&mut out, s.half_accesses);
    for n in s.lds_meetings {
        word(&mut out, n);
    }
    word(&mut out, s.constant_reads.len() as u32);
    for &(slot, dword, end, computed) in &s.constant_reads {
        for value in [u32::from(slot), dword, end, computed] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.slot_views.len() as u32);
    for &(slot, entry) in &s.slot_views {
        word(&mut out, u32::from(slot));
        word(&mut out, entry);
    }
    // Promoted table constant views (`LARP_PROMOTE_TABLE_CBV`): the
    // plan the host binds by, beside the DXIL that declares the
    // registers. At the end, so an older entry (without it) fails to
    // decode whole and is translated again.
    word(&mut out, s.promoted_cbvs.len() as u32);
    for &(reg, slot, dword) in &s.promoted_cbvs {
        for value in [u32::from(reg), u32::from(slot), dword] {
            word(&mut out, value);
        }
    }
    // The block of list words (`LARP_LIST_BLOCK`), as the promoted views.
    word(&mut out, s.list_block.len() as u32);
    for &(slot, entry) in &s.list_block {
        word(&mut out, u32::from(slot));
        word(&mut out, entry);
    }
    out
}

fn decode(bytes: &[u8]) -> Option<HostShader> {
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let (head, rest) = self.0.split_at_checked(n)?;
            self.0 = rest;
            Some(head)
        }
        fn word(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
        }
        fn list(&mut self) -> Option<Vec<u8>> {
            let n = self.word()? as usize;
            Some(self.take(n)?.to_vec())
        }
    }
    let mut r = Reader(bytes);
    if r.take(4)? != MAGIC {
        return None;
    }
    let stage = *STAGES.get(r.word()? as usize)?;
    let dxil = r.list()?;
    let n = r.word()? as usize;
    let mut user_data = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        user_data.push(UserData {
            index: r.word()?,
            slot: u8::try_from(r.word()?).ok()?,
            root: root_type(r.word()?),
            dword: r.word()?,
        });
    }
    let n = r.word()? as usize;
    let mut samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        samplers.push([r.word()?, r.word()?, r.word()?, r.word()?]);
    }
    let n = r.word()? as usize;
    let mut static_samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        static_samplers.push(StaticSampler {
            filter: r.word()?,
            address: [r.word()?, r.word()?, r.word()?],
            mip_lod_bias: f32::from_bits(r.word()?),
            max_anisotropy: r.word()?,
            comparison: r.word()?,
            border: r.word()?,
            min_lod: f32::from_bits(r.word()?),
            max_lod: f32::from_bits(r.word()?),
        });
    }
    let root_cbvs = r.list()?;
    let root_srvs = r.list()?;
    let root_uavs = r.list()?;
    let n = r.word()? as usize;
    let mut root_indexed_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        root_indexed_views.push(RootIndexedView {
            table_slot: u8::try_from(r.word()?).ok()?,
            constant_slot: u8::try_from(r.word()?).ok()?,
            constant_dword: r.word()?,
            byte_offset: r.word()?,
            shift: u8::try_from(r.word()?).ok().filter(|&s| s < 32)?,
        });
    }
    let n = r.word()? as usize;
    let mut half_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        half_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let half_accesses = r.word()?;
    let lds_meetings = [r.word()?, r.word()?];
    let n = r.word()? as usize;
    let mut constant_reads = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        constant_reads.push((u8::try_from(r.word()?).ok()?, r.word()?, r.word()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut slot_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        slot_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut promoted_cbvs = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        promoted_cbvs.push((
            u8::try_from(r.word()?).ok()?,
            u8::try_from(r.word()?).ok()?,
            r.word()?,
        ));
    }
    let n = r.word()? as usize;
    let mut list_block = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        list_block.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    r.0.is_empty().then_some(HostShader {
        stage,
        dxil,
        user_data,
        samplers,
        static_samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views,
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
        promoted_cbvs,
        list_block,
    })
}

#[cfg(test)]
#[path = "../../larp-shader/tests/page_boundaries/dispatch.rs"]
mod page_boundary;

#[cfg(test)]
#[test]
#[ignore = "requires D3D12 with shader model 6.6"]
fn page_boundary_shader_cache_replays_dispatch() {
    use larp_shader::emit::{self, host::Host};

    let host = Host::new().expect("D3D12 host");
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("larp-shader-boundary-{}-{unique}", std::process::id()));
    let cache = Cache::open(&dir).expect("create empty shader cache");
    let lookup = |cache: &Cache, container: &[u8], translate: fn(&[u8]) -> Result<HostShader, String>| {
        let build = build();
        cached(
            cache,
            "shader.dxil",
            build,
            emit::host_uses_wave32(),
            emit::differs_by_diagnostics(container),
            &emit::rules_for(container),
            container,
            translate,
        )
        .expect("load shader translation")
    };

    let before = counts();
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |bytes| emit::translate(bytes).map_err(|e| e.to_string()))
    });
    assert_eq!(counts(), (before.0, before.1 + 1), "cold dispatch must translate");

    let cache = Cache::open(&dir).expect("reopen populated shader cache");
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |_| panic!("disk cache did not serve the translation"))
    });
    assert_eq!(counts(), (before.0 + 1, before.1 + 1), "warm dispatch must load from disk");
    std::fs::remove_dir_all(dir).expect("remove test shader cache");
}

// Porte de larpcity/larp 29ca0f9 (GPL-3.0-or-later), adaptado em 2026-12-09 para FAVELA: so a
// entrada cujo digest de regras muda e traduzida de novo; as outras seguem servidas do disco.
#[cfg(test)]
#[test]
fn scoped_rules_invalidation_preserves_unaffected_cache_entries() {
    use std::sync::atomic::AtomicUsize;

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("larp-shader-scoped-{}-{unique}", std::process::id()));
    let cache = Cache::open(&dir).expect("open scoped cache");

    let stub = |tag: u8| -> HostShader {
        HostShader {
            stage: HwStage::Cs,
            dxil: vec![0x44, 0x58, 0x42, 0x43, tag],
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0, 0],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            promoted_cbvs: Vec::new(),
            list_block: Vec::new(),
        }
    };

    let build_digest = [0xAAu8; 32];
    let containers: [&[u8]; 4] = [
        b"bucket-rayquery",
        b"bucket-alike",
        b"bucket-own-bits",
        b"bucket-plain",
    ];
    let base_rules: [[u8; 32]; 4] = [[1u8; 32], [2u8; 32], [3u8; 32], [0u8; 32]];

    let run_pass = |rules: &[[u8; 32]; 4]| -> usize {
        let misses = AtomicUsize::new(0);
        for (i, &c) in containers.iter().enumerate() {
            let tag = i as u8;
            let got = cached(&cache, "shader.dxil", &build_digest, true, false, &rules[i], c, |_| {
                misses.fetch_add(1, Ordering::Relaxed);
                Ok(stub(tag))
            })
            .expect("cached lookup");
            assert_eq!(got.dxil, vec![0x44, 0x58, 0x42, 0x43, tag]);
        }
        misses.load(Ordering::Relaxed)
    };

    // Cold pass: all 4 entries miss.
    assert_eq!(run_pass(&base_rules), 4);
    // Warm pass: all 4 hit on disk.
    assert_eq!(run_pass(&base_rules), 0);

    // A change in one scoped bucket translates again only that entry; 3 stay warm.
    for bucket in 0..3 {
        let mut mutated = base_rules;
        mutated[bucket][0] ^= 0xFF;
        assert_eq!(run_pass(&mutated), 1, "bucket {bucket} flip must miss exactly 1 entry");
        // The same rules again: all from disk.
        assert_eq!(run_pass(&mutated), 0);
    }

    // An edit of an auxiliary source changes neither the build nor the rules: no miss.
    assert_eq!(run_pass(&base_rules), 0);
    std::fs::remove_dir_all(dir).expect("remove test scoped cache");
}
//~ ray tracing

/// A translation past the room of its lane conditions is never written: one with its queries
/// leaves nothing in its place, one fallen back to its walks the marker that says so, which
/// later lookups with the same room take as the walks form. Every other one is written and
/// read as before.
#[cfg(test)]
mod kept_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn stub(tag: u8) -> HostShader {
        HostShader {
            stage: HwStage::Cs,
            dxil: vec![0x44, 0x58, 0x42, 0x43, tag],
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0, 0],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            promoted_cbvs: Vec::new(),
            list_block: Vec::new(),
        }
    }

    /// The block of list words (`LARP_LIST_BLOCK`) comes back as it was written, and an
    /// entry cut before it is not taken for one without a block.
    #[test]
    fn the_block_of_list_words_is_kept() {
        let mut shader = stub(7);
        shader.root_cbvs = vec![larp_shader::emit::SLOT_LIST_BLOCK];
        shader.list_block = vec![(1, 0), (1, 300), (4, 2)];
        let bytes = encode(&shader);
        assert_eq!(decode(&bytes).expect("decodes"), shader);
        assert!(decode(&bytes[..bytes.len() - 4 * 7]).is_none());
    }

    fn kept() -> Made {
        Made::Kept
    }

    fn not_kept() -> Made {
        Made::NotKept
    }

    fn fell() -> Made {
        Made::FellBack
    }

    /// The room by default (`LARP_RT_LANES_SECONDS`, `LARP_RT_LANES_MB`).
    const ROOM: (u64, u64) = (60, 4096);

    /// An empty cache of its own.
    fn cache(name: &str) -> (Cache, std::path::PathBuf) {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-shader-{name}-{}-{unique}", std::process::id()));
        (Cache::open(&dir).expect("open the cache"), dir)
    }

    /// The files under `dir` (entries; no temporary one is left).
    fn files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        let mut dirs = vec![dir.to_path_buf()];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).expect("read the cache").flatten() {
                let path = e.path();
                if path.is_dir() { dirs.push(path) } else { out.push(path) }
            }
        }
        out
    }

    /// Looks `container` up with `rules` and `room`, translating it to `stub(tag)` (counted in
    /// `translated`), `made` saying what became of it, `walks` what to take for a marker.
    #[allow(clippy::too_many_arguments)]
    fn look_with(
        cache: &Cache,
        rules: &[u8; 32],
        container: &[u8],
        tag: u8,
        made: fn() -> Made,
        translated: &AtomicUsize,
        room: (u64, u64),
        walks: Walks<'_>,
    ) -> HostShader {
        cached_with(cache, "shader.dxil", &[0xBB; 32], true, false, rules, container, |_| {
            translated.fetch_add(1, Ordering::Relaxed);
            Ok(stub(tag))
        }, made, room, walks)
        .expect("the lookup")
    }

    /// [`look_with`] the room by default and no walks form to take.
    fn look(cache: &Cache, rules: &[u8; 32], container: &[u8], tag: u8, made: fn() -> Made, translated: &AtomicUsize) -> HostShader {
        look_with(cache, rules, container, tag, made, translated, ROOM, None)
    }

    /// The key `cached_with` gives `container` with `rules`.
    fn entry(cache: &Cache, rules: &[u8; 32], container: &[u8]) -> std::path::PathBuf {
        let input = [&[0xBB; 32][..], &[1], &[0], &rules[..], container].concat();
        let converter = Translate {
            id: "shader.dxil",
            translate: |_: &[u8]| -> Result<HostShader, String> { Ok(stub(0)) },
            ran: AtomicBool::new(false),
            kept: std::sync::Mutex::new(None),
            held: std::sync::Mutex::new(None),
            made: kept,
            room: ROOM,
        };
        cache.path_for(&larp_pipeline::CacheKey::new(&converter, &input))
    }

    /// Adapted from Whiskey v0.1.1 (frizzynero, GPL-3.0-or-later) via VODKA v0.7.1: a cache
    /// that cannot store the translation (its entry's folder taken by a file, as a full or
    /// read-only disk refuses the write) hands back the translation just made, once, and the
    /// next look translates again (nothing was stored).
    #[test]
    fn a_translation_the_cache_cannot_store_is_handed_back_from_memory() {
        let (cache, dir) = cache("store-fails");
        let path = entry(&cache, &[9; 32], b"unstorable");
        let parent = path.parent().expect("an entry has a folder");
        let _ = std::fs::remove_dir_all(parent);
        std::fs::create_dir_all(parent.parent().expect("the shard's folder")).expect("make the cache's folders");
        std::fs::write(parent, b"in the way").expect("block the entry's folder");
        let translated = AtomicUsize::new(0);
        let before = store_failures();
        let got = look(&cache, &[9; 32], b"unstorable", 3, kept, &translated);
        assert_eq!(got, stub(3), "the translation, from memory");
        assert_eq!(translated.load(Ordering::Relaxed), 1, "translated once");
        assert_eq!(store_failures(), before + 1, "counted as not stored");
        let again = look(&cache, &[9; 32], b"unstorable", 3, kept, &translated);
        assert_eq!(again, stub(3));
        assert_eq!(translated.load(Ordering::Relaxed), 2, "nothing stored: translated again");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What the two signals of a translation just made say of keeping it.
    #[test]
    fn made_is_kept_unless_the_room_ran_out() {
        assert_eq!(made_of(false, false), Made::Kept, "with its walks, within its room (or no walk)");
        assert_eq!(made_of(false, true), Made::Kept, "with its queries, within its room");
        assert_eq!(made_of(true, true), Made::NotKept, "with its queries past the room");
        assert_eq!(made_of(true, false), Made::FellBack, "fell back to its walks past the room");
        // (nothing translated on this thread: kept, and taken)
        assert_eq!(made_now(), Made::Kept);
    }

    #[test]
    fn a_translation_with_its_queries_past_the_lanes_room_is_not_written() {
        let (cache, dir) = cache("unkept");
        let made = AtomicUsize::new(0);
        let got = look(&cache, &[7; 32], b"queries", 1, not_kept, &made);
        assert_eq!(got.dxil, stub(1).dxil, "handed back all the same");
        assert!(files(&dir).is_empty(), "nothing written");
        // (the next lookup translates again)
        let got = look(&cache, &[7; 32], b"queries", 1, not_kept, &made);
        assert_eq!(got.dxil, stub(1).dxil);
        assert_eq!(made.load(Ordering::Relaxed), 2);
        assert!(files(&dir).is_empty());
        std::fs::remove_dir_all(dir).expect("remove the cache");
    }

    #[test]
    fn the_walks_form_is_kept_when_the_queries_form_is_not() {
        let (cache, dir) = cache("walks-kept");
        let (walks, queries) = ([1u8; 32], [2u8; 32]);
        let made = [AtomicUsize::new(0), AtomicUsize::new(0)];
        for _ in 0..2 {
            assert_eq!(look(&cache, &walks, b"walker", 1, kept, &made[0]).dxil, stub(1).dxil);
            assert_eq!(look(&cache, &queries, b"walker", 2, not_kept, &made[1]).dxil, stub(2).dxil);
        }
        assert_eq!(made[0].load(Ordering::Relaxed), 1, "the walks form from the disk the second time");
        assert_eq!(made[1].load(Ordering::Relaxed), 2, "the queries form translated each time");
        assert_eq!(files(&dir).len(), 1);
        std::fs::remove_dir_all(dir).expect("remove the cache");
    }

    /// (rule 3: what is within its room is written as before, byte for byte, and read back
    /// from the disk; no walks form is ever taken for it)
    #[test]
    fn a_translation_within_its_room_is_written_as_before() {
        let (cache, dir) = cache("kept");
        let made = AtomicUsize::new(0);
        let never = || -> Result<HostShader, String> { panic!("no marker: never the walks form") };
        assert_eq!(look_with(&cache, &[3; 32], b"plain", 3, kept, &made, ROOM, Some(&never)).dxil, stub(3).dxil);
        let written = files(&dir);
        assert_eq!(written.len(), 1);
        assert_eq!(std::fs::read(&written[0]).expect("the entry"), encode(&stub(3)));
        // (as `cached` names it: the same key as before)
        assert_eq!(entry(&cache, &[3; 32], b"plain"), written[0]);
        assert_eq!(look_with(&cache, &[3; 32], b"plain", 3, kept, &made, ROOM, Some(&never)).dxil, stub(3).dxil);
        // (and with another room: a translation is no marker)
        assert_eq!(look_with(&cache, &[3; 32], b"plain", 3, kept, &made, (5, 64), Some(&never)).dxil, stub(3).dxil);
        assert_eq!(made.load(Ordering::Relaxed), 1, "from the disk after the first time");
        std::fs::remove_dir_all(dir).expect("remove the cache");
    }

    #[test]
    fn a_translation_that_fails_is_still_an_error() {
        let (cache, dir) = cache("fails");
        for made in [kept as fn() -> Made, not_kept, fell] {
            let got = cached_with(&cache, "shader.dxil", &[0xBB; 32], true, false, &[4; 32], b"bad", |_| Err("no".into()), made, ROOM, None);
            assert!(got.is_err());
        }
        assert!(files(&dir).is_empty());
        std::fs::remove_dir_all(dir).expect("remove the cache");
    }

    /// A marker is never read as a translation, nor a translation as a marker.
    #[test]
    fn the_marker_says_its_room_and_nothing_else() {
        let marker = fell_back((60, 4096));
        assert_eq!(marked_room(&marker), Some((60, 4096)));
        assert!(decode(&marker).is_none());
        assert!(String::from_utf8_lossy(&marker).contains("fell back past the limits (60 s, 4096 MB)"));
        assert_eq!(marked_room(&fell_back((7, 9))), Some((7, 9)));
        assert_eq!(marked_room(&encode(&stub(1))), None);
        assert_eq!(marked_room(&marker[..12]), None, "cut short");
        assert_eq!(marked_room(b""), None);
    }

    /// The translation of the queries form that fell back to its walks past the room: handed
    /// back, and the marker with the room written in its place (not the translation).
    #[test]
    fn a_fallback_past_the_lanes_room_is_marked() {
        let (cache, dir) = cache("marked");
        let made = AtomicUsize::new(0);
        let got = look(&cache, &[7; 32], b"walker", 5, fell, &made);
        assert_eq!(got.dxil, stub(5).dxil, "handed back all the same");
        let written = files(&dir);
        assert_eq!(written, [entry(&cache, &[7; 32], b"walker")], "under its own key");
        let bytes = std::fs::read(&written[0]).expect("the marker");
        assert_eq!(bytes, fell_back(ROOM));
        assert!(decode(&bytes).is_none(), "no translation was written");
        std::fs::remove_dir_all(dir).expect("remove the cache");
    }

    /// With the room it was marked with, a later lookup makes no attempt at the queries: the
    /// walks form is taken at once, the marker left as it is.
    #[test]
    fn the_marker_is_honoured_with_the_same_room() {
        let (cache, dir) = cache("honoured");
        let made = AtomicUsize::new(0);
        look(&cache, &[7; 32], b"walker", 5, fell, &made);
        let took = AtomicUsize::new(0);
        let walks = || -> Result<HostShader, String> {
            took.fetch_add(1, Ordering::Relaxed);
            Ok(stub(9))
        };
        for _ in 0..2 {
            let got = look_with(&cache, &[7; 32], b"walker", 5, fell, &made, ROOM, Some(&walks));
            assert_eq!(got.dxil, stub(9).dxil, "the walks form");
        }
        assert_eq!(made.load(Ordering::Relaxed), 1, "no translation attempted after the first");
        assert_eq!(took.load(Ordering::Relaxed), 2);
        assert_eq!(std::fs::read(entry(&cache, &[7; 32], b"walker")).expect("the marker"), fell_back(ROOM));
        // (an error of the walks form is the lookup's)
        let failing = || -> Result<HostShader, String> { Err("the walks did not translate".into()) };
        let got = cached_with(&cache, "shader.dxil", &[0xBB; 32], true, false, &[7; 32], b"walker", |_| Ok(stub(5)), fell, ROOM, Some(&failing));
        assert_eq!(got.err().as_deref(), Some("the walks did not translate"));
        std::fs::remove_dir_all(dir).expect("remove the cache");
    }

    /// With another room (either number), the marker is not taken: the queries are tried
    /// again, and what that gives is kept as it says (a translation, or a marker of the new
    /// room). Without a walks form to take, a marker is translated again too.
    #[test]
    fn the_marker_is_ignored_when_the_room_differs() {
        let never = || -> Result<HostShader, String> { panic!("another room: never the walks form") };
        for other in [(30, 4096), (60, 2048), (0, 4096)] {
            let (cache, dir) = cache("other-room");
            let made = AtomicUsize::new(0);
            look(&cache, &[7; 32], b"walker", 5, fell, &made);
            // (within the other room it translates with its queries: written as any)
            let got = look_with(&cache, &[7; 32], b"walker", 6, kept, &made, other, Some(&never));
            assert_eq!(got.dxil, stub(6).dxil, "{other:?}");
            assert_eq!(made.load(Ordering::Relaxed), 2, "{other:?}: tried again");
            let path = entry(&cache, &[7; 32], b"walker");
            assert_eq!(std::fs::read(&path).expect("the entry"), encode(&stub(6)), "{other:?}");
            // (fallen back again with the other room: the marker of that room)
            std::fs::write(&path, fell_back(ROOM)).expect("the marker back");
            look_with(&cache, &[7; 32], b"walker", 7, fell, &made, other, Some(&never));
            assert_eq!(std::fs::read(&path).expect("the marker"), fell_back(other), "{other:?}");
            assert_eq!(made.load(Ordering::Relaxed), 3, "{other:?}");
            std::fs::remove_dir_all(dir).expect("remove the cache");
        }
        let (cache, dir) = cache("no-walks");
        let made = AtomicUsize::new(0);
        look(&cache, &[7; 32], b"walker", 5, fell, &made);
        assert_eq!(look(&cache, &[7; 32], b"walker", 8, kept, &made).dxil, stub(8).dxil);
        assert_eq!(made.load(Ordering::Relaxed), 2);
        std::fs::remove_dir_all(dir).expect("remove the cache");
    }

    /// What `cached` itself takes for a marker of this run's room: the walks form, looked up
    /// as where walks are kept (`walks_form`: the key without the program's rules of rays,
    /// here those of no rules) and kept there, so the next lookup reads it from the disk.
    #[test]
    fn cached_takes_the_walks_form_under_its_own_key() {
        let (cache, dir) = cache("cached-walks");
        let container: &[u8] = b"no container";
        let queries = entry(&cache, &[7; 32], container);
        std::fs::create_dir_all(queries.parent().expect("its folder")).expect("the folder");
        std::fs::write(&queries, fell_back(larp_shader::emit::sites::lanes_room())).expect("the marker");
        let made = AtomicUsize::new(0);
        for _ in 0..2 {
            let got = cached(&cache, "shader.dxil", &[0xBB; 32], true, false, &[7; 32], container, |_| {
                // (translated in the walks form, `walks_form`, never the queries: the marker)
                assert!(larp_shader::emit::sites::keeps_walks(), "the walks form");
                made.fetch_add(1, Ordering::Relaxed);
                Ok(stub(4))
            });
            assert!(!larp_shader::emit::sites::keeps_walks(), "only while it translates");
            assert_eq!(got.expect("the lookup").dxil, stub(4).dxil);
        }
        assert_eq!(made.load(Ordering::Relaxed), 1, "the walks form translated once, then from the disk");
        let walks = entry(&cache, &larp_shader::emit::rules_for(container), container);
        assert_ne!(walks, queries);
        assert_eq!(std::fs::read(&walks).expect("the walks form"), encode(&stub(4)));
        assert_eq!(std::fs::read(&queries).expect("the marker"), fell_back(larp_shader::emit::sites::lanes_room()));
        std::fs::remove_dir_all(dir).expect("remove the cache");
    }

    #[test]
    fn the_title_side_is_marked_while_it_lives() {
        assert!(!title_side());
        {
            let _title = TitleSide::new();
            assert!(title_side());
            {
                let _again = TitleSide::new();
            }
            assert!(title_side(), "an inner mark puts back what was");
            assert!(!std::thread::spawn(title_side).join().expect("another thread"));
        }
        assert!(!title_side());
        let panicked = std::panic::catch_unwind(|| {
            let _title = TitleSide::new();
            panic!("a title thread that panics");
        });
        assert!(panicked.is_err());
        assert!(!title_side());
        // (no walker where rays are off: nothing counted)
        let _title = TitleSide::new();
        let before = QUERIES_ON_TITLE.load(Ordering::Relaxed);
        queries_on_title(b"not a container");
        assert_eq!(QUERIES_ON_TITLE.load(Ordering::Relaxed), before);
    }
}
//~ end
