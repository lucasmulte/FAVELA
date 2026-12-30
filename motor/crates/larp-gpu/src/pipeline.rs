//! Pipeline states. Both descriptions start as on PC: the root signature,
//! then the shader stages (five for graphics, one for compute); streams
//! carry the rest of the graphics state as subobjects of the standard
//! types.
//!
//! Host pipelines are made on a pipeline's first draw, not at creation:
//! The title creates some 60,000 pipelines in its first 20
//! seconds and draws with a few dozen (decision 0007, step 3). Shader
//! containers are shared by content hash and translated once, on first
//! use (decision 0003).
//!
//! shortcut: only vertex plus pixel pipelines from streams and compute
//! pipelines get host pipelines; mesh, tessellation and geometry stages,
//! and the plain graphics description, keep their containers only. The 32-byte
//! packet after the header stays zero: titles only copy it inline, which
//! our null command-list limits keep from running.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::HashMap;
use std::mem::offset_of;
use std::sync::{Arc, Mutex, OnceLock};

use crate::object::{self, E_INVALIDARG, HRESULT, Iid, Object, PIPELINE, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

/// The title's entry-point name from a shader container, including
/// `_Wrapped` (`PS_<name>_<hash>_Wrapped`). Moved here from `make.rs` for
/// `crate::cullfirst` (larpcity/larp#6576).
pub(crate) fn entry_name(container: &[u8]) -> Option<&str> {
    const END: &[u8] = b"_Wrapped";
    let end = container.windows(END.len()).position(|w| w == END)? + END.len();
    let start = container[..end]
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
        .map_or(0, |i| i + 1);
    std::str::from_utf8(&container[start..end]).ok()
}

const PIPELINE_IIDS: [Iid; 4] = [
    guid(
        0x765a30f3,
        0xf624,
        0x4c6f,
        [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
pub(crate) struct Bytecode {
    code: *const u8,
    size: usize,
}

#[repr(C)]
pub(crate) struct GraphicsHead {
    root: This,
    /// Vertex, pixel, domain, hull, geometry.
    stages: [Bytecode; 5],
}

#[repr(C)]
pub(crate) struct ComputeHead {
    root: This,
    stage: Bytecode,
}

/// A shader container a title passed, shared by every pipeline with the
/// same bytes.
pub(crate) struct Shader {
    pub(crate) stage: &'static str,
    /// The first 8 bytes of its BLAKE3, as logged.
    pub(crate) hash: String,
    /// A program in the title's dependent depth/culling chain
    /// (`crate::cullfirst`, `LARP_CULL_FIRST`).
    pub(crate) cull: bool,
    container: Vec<u8>,
    translated: OnceLock<Option<Translated>>,
    /// A pixel program's quad mask variant ([`Shader::quad_translated`]).
    quad: OnceLock<Option<Translated>>,
    /// The translation and the quad mask variant with no table constant
    /// view promoted ([`Shader::unpromoted`]), made only where asked.
    unpromoted: [OnceLock<Option<Translated>>; 2],
    /// FAVELA: a compute program's part in the ambient light
    /// ([`Shader::ambient`]).
    ambient: OnceLock<Option<crate::ambient::Role>>,
}

impl std::fmt::Debug for Shader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.stage, self.hash)
    }
}

/// The list words a translation reads as root constants (`LARP_LIST_WORD_ROOT`).
fn list_words(host: &larp_shader::emit::HostShader) -> usize {
    let word = larp_shader::RootType::Other(larp_shader::emit::USER_LIST_WORD);
    host.user_data.iter().filter(|u| u.root == word).count()
}

/// Whether a translation takes root signature room that the one without
/// promotions gives back ([`Shader::unpromoted`]): promoted table constant
/// views (`LARP_PROMOTE_TABLE_CBV`), list words read as root constants
/// (`LARP_LIST_WORD_ROOT`), or a block of list words (`LARP_LIST_BLOCK`),
/// whose root view costs a dword more than the lists' table. Asked in one
/// place, so that who decides to go back (`host::HostPipeline::new`) and
/// who makes the way back agree: with the words left out of the second, a
/// pipeline of words alone past the 64 dwords went back to the same
/// translation, its root signature was refused and its draws were dropped.
pub(crate) fn takes_extra_root(host: &larp_shader::emit::HostShader) -> bool {
    !host.promoted_cbvs.is_empty() || !host.list_block.is_empty() || list_words(host) > 0
}

/// Every container seen, by full content hash.
static SHADERS: Mutex<Option<HashMap<[u8; 32], Arc<Shader>>>> = Mutex::new(None);

/// For the memory lines: containers kept and their bytes, translations
/// kept and the bytes of their host code. None of them is ever let go.
static KEPT: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// What the shader table keeps in memory: containers and their bytes,
/// translations and their bytes.
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn kept() -> [u64; 4] {
    use std::sync::atomic::Ordering::Relaxed;
    [
        KEPT[0].load(Relaxed),
        KEPT[1].load(Relaxed),
        KEPT[2].load(Relaxed),
        KEPT[3].load(Relaxed),
    ]
}

/// The shared container for `bytes`.
fn shader(stage: &'static str, bytes: &[u8]) -> Arc<Shader> {
    // FAVELA (19/12): without the screen effects the player leaves out (`crate::camera`).
    if let Some(new) = crate::camera::without(bytes) {
        return shader_hashed(stage, &new, blake3::hash(&new));
    }
    shader_hashed(stage, bytes, blake3::hash(bytes))
}

/// `full` was computed from these bytes, not from a pipeline's short recorded name.
fn shader_hashed(stage: &'static str, bytes: &[u8], full: blake3::Hash) -> Arc<Shader> {
    let shader = {
        let mut shaders = SHADERS.lock().unwrap_or_else(|e| e.into_inner());
        shaders
            .get_or_insert_with(HashMap::new)
            .entry(*full.as_bytes())
            .or_insert_with(|| {
                KEPT[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                KEPT[1].fetch_add(bytes.len() as u64, std::sync::atomic::Ordering::Relaxed);
                Arc::new(Shader {
                    stage,
                    hash: full.to_hex()[..16].to_owned(),
                    cull: crate::cullfirst::on() && crate::cullfirst::of_container(stage, bytes),
                    container: bytes.to_vec(),
                    translated: OnceLock::new(),
                    quad: OnceLock::new(),
                    unpromoted: Default::default(),
                    ambient: OnceLock::new(),
                })
            })
            .clone()
    };
    warn_ignored_culling_skip_hash(&shader);
    shader
}

/// A translated shader and the console resources its code reads.
pub(crate) struct Translated {
    pub(crate) host: larp_shader::emit::HostShader,
    pub(crate) used: Vec<larp_shader::UsedResource>,
    /// Whether the shader's code can store to buffer memory ([`stores`]);
    /// true when its code is not known.
    pub(crate) stores: bool,
    /// Whether it can store through raw addresses ([`stores_by_address`]);
    /// true when its code is not known.
    pub(crate) stores_by_address: bool,
    /// Whether it can store to textures through unordered access
    /// ([`stores_images`]); true when its code is not known.
    pub(crate) stores_images: bool,
    /// A compute program's thread-group size on the console (`numthreads`;
    /// a host group runs one console group, whatever its own size).
    pub(crate) threads: Option<[u32; 3]>,
    /// Its code is a replacement's (`crate::shader_replace`), not the translation's.
    pub(crate) replaced: bool,
}

impl Shader {
    /// FAVELA: the title's name for it, from its container (`crate::facewatch`; read anew each time).
    pub(crate) fn title_name(&self) -> Option<&str> {
        entry_name(&self.container)
    }

    /// FAVELA: its part in the ambient light, if it has one, looked for in
    /// its container at the first ask (its first dispatch).
    pub(crate) fn ambient(&self) -> Option<crate::ambient::Role> {
        *self.ambient.get_or_init(|| crate::ambient::role(&self.container))
    }

    /// The translation, made on first use; a shader that does not
    /// translate is logged once.
    pub(crate) fn translated(&self) -> Option<&Translated> {
        timed(
            &self.translated,
            || {
                // (what an earlier translation on this thread left, a panicking one among them: the
                // split-wave line below is this program's alone, VODKA v0.7.1 port)
                let _ = larp_shader::emit::split_pairs_taken();
                let zone = larp_tracy::zone!("shader translation", "{} {}", self.stage, self.hash);
                let mut done = translate(&self.container, false);
                drop(zone);
                // A program that does not translate, with a replacement whose interface is made
                // from the console layout (`shader_replace::without_translation`).
                let mut without = false;
                if let Err(e) = &done
                    && let Some(t) = untranslated(&self.container, &self.hash, self.stage)
                {
                    tracing::debug!(
                        stage = self.stage,
                        hash = %self.hash,
                        error = %e,
                        "shader: does not translate, its replacement is used without a translation"
                    );
                    done = Ok(t);
                    without = true;
                }
                // `LARP_SHADER_SAVE=<dir>`: each shader as the title gave it (`.cdxil`) and as
                // translated (`.dxil`), by the hash crash reports name it with
                if let Some(dir) = std::env::var_os("LARP_SHADER_SAVE") {
                    let dir = std::path::PathBuf::from(dir);
                    let _ = std::fs::create_dir_all(&dir);
                    let stem = format!("{}.{}", self.hash, self.stage);
                    let _ = std::fs::write(dir.join(format!("{stem}.cdxil")), &self.container);
                    if let Ok(t) = &done {
                        // (and what the host binds for it beside it, which `twin` compares)
                        crate::shader_replace::save(&dir, &stem, &t.host);
                    }
                }
                // Our own code for the program in place of the translation's, its bindings the
                // translation's (`shader_replace`); after the save, which keeps the translator's
                // output.
                // A program with a replacement: translated without promoted table constant
                // views (`LARP_PROMOTE_TABLE_CBV`). The replacement reads its table views
                // through the lists, as the translation did without them: with them, one
                // whose constant views were all promoted would bind lists the host no longer
                // declares and be refused, and one taken would leave the promoted root views
                // bound for nothing. List words read as root constants (`LARP_LIST_WORD_ROOT`)
                // the same: with all of them in the root the lists are not declared either, and
                // a replaced program has no other translation to give the room back with
                // ([`Shader::unpromoted`]).
                if let Ok(t) = &done
                    && takes_extra_root(&t.host)
                    && crate::shader_replace::has(&self.hash, self.stage)
                {
                    match translate_unpromoted(&self.container, false) {
                        Ok(plain) => done = Ok(plain),
                        Err(e) => tracing::warn!(
                            target: "larp_gpu::host",
                            stage = self.stage,
                            hash = %self.hash,
                            error = %e,
                            "shader: no translation without promoted constant views for its replacement; the \
                             replacement is tried against the one with them"
                        ),
                    }
                }
                match &mut done {
                    Ok(t) => {
                        let applied = crate::shader_replace::apply(&self.hash, self.stage, &mut t.host);
                        t.replaced = applied.is_some();
                        if without && applied.is_none() {
                            done = Err("it does not translate, and its replacement was refused".to_owned());
                        }
                    }
                    Err(_) => crate::shader_replace::untranslated(&self.hash, self.stage),
                }
                // FAVELA (s28-gipreco): our own code for a few programs of the global
                // illumination (`LARP_GI_ULTRA_OWN`, off), with all the translation binds.
                if let Ok(t) = &mut done
                    && self.stage == "compute"
                    && !t.replaced
                {
                    crate::gi_own::apply(&self.hash, &mut t.host);
                }
                if let Ok(t) = &done {
                    crate::halves::translated(&self.hash, self.stage, &t.host);
                    #[cfg(feature = "diagnostics")]
                    if let [made, left] = t.host.lds_meetings
                        && made + left > 0
                    {
                        use std::sync::atomic::Ordering::Relaxed;
                        LDS_MEETINGS[0].fetch_add(1, Relaxed);
                        LDS_MEETINGS[1].fetch_add(u64::from(made), Relaxed);
                        LDS_MEETINGS[2].fetch_add(u64::from(left), Relaxed);
                        tracing::debug!(
                            hash = %self.hash,
                            made,
                            left,
                            "console waves in two host waves: LDS meetings made, and left out where no LDS write lies \
                             since they met"
                        );
                    }
                    KEPT[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    KEPT[3].fetch_add(t.host.dxil.len() as u64, std::sync::atomic::Ordering::Relaxed);
                }
                match &done {
                    Ok(t) => tracing::trace!(
                        stage = self.stage,
                        hash = %self.hash,
                        user_data = t.host.user_data.len(),
                        samplers = t.host.samplers.len(),
                        "shader: translated"
                    ),
                    // One of the title's known ones (#81): counted, and said in one line for all
                    // (larpcity/larp 5dcff1e).
                    Err(e) if known::harmless(self.stage, &self.hash, e) => {
                        tracing::debug!(
                            stage = self.stage,
                            hash = %self.hash,
                            error = %e,
                            "shader: does not translate, its pipelines' draws are dropped (known, harmless, see #81)"
                        );
                        known::met();
                    }
                    Err(e) => tracing::warn!(
                        stage = self.stage,
                        hash = %self.hash,
                        error = %e,
                        "shader: does not translate, its pipelines' draws are dropped"
                    ),
                }
                // VODKA v0.7.1 (0585b408): a console wave split in two host waves with a hazard
                // (a barrier in a loop lanes leave on their own, several returning LDS counter
                // atomics): run as lane pairs, kept split, or refused (`LARP_SPLIT_PAIRS*`).
                if let Some((hazard, outcome)) = larp_shader::emit::split_pairs_taken() {
                    tracing::info!(
                        target: "larp_gpu::host",
                        hash = %self.hash,
                        "shader: split console wave, {hazard}: {outcome}"
                    );
                }
                if let Some(e) = larp_shader::emit::live_quads_fell_back() {
                    tracing::debug!(
                        hash = %self.hash,
                        error = %e,
                        "killed lanes: leave at the kill in this program, which does not translate with them going on \
                         with their quad"
                    );
                }
                #[cfg(feature = "diagnostics")]
                if done.is_ok() && self.stage == "pixel" {
                    let kills = larp_shader::emit::live_quad_kills(&self.container);
                    if kills > 0 {
                        use std::sync::atomic::Ordering::Relaxed;
                        LIVE_QUADS[0].fetch_add(1, Relaxed);
                        LIVE_QUADS[1].fetch_add(kills as u64, Relaxed);
                        tracing::trace!(hash = %self.hash, kills, "killed lanes go on with their quad");
                    }
                }
                #[cfg(feature = "diagnostics")]
                if done.is_ok() {
                    use std::sync::atomic::Ordering::Relaxed;
                    for (k, n) in larp_shader::emit::lane_reads(&self.container).into_iter().enumerate() {
                        if n > 0 {
                            LANE_READS[2 * k].fetch_add(1, Relaxed);
                            LANE_READS[2 * k + 1].fetch_add(n as u64, Relaxed);
                        }
                    }
                }
                done.ok()
            },
        )
    }

    /// The translation (`quad`: the quad mask variant) with no table
    /// constant view promoted to a root CBV (`LARP_PROMOTE_TABLE_CBV`), for
    /// a pipeline whose stages together would not fit the host's root
    /// signature with their promotions (`host::HostPipeline::new`), and with
    /// no list word read as a root constant (`LARP_LIST_WORD_ROOT`), which
    /// takes room there too: the translation itself where it has neither (a
    /// replaced program's among them), else one made on first use (cached
    /// apart, `shader_cache::host_shader_unpromoted`). Said once per program.
    pub(crate) fn unpromoted(&self, quad: bool) -> Option<&Translated> {
        let t = if quad { self.quad_translated()? } else { self.translated()? };
        if !takes_extra_root(&t.host) || t.replaced {
            return Some(t);
        }
        timed(&self.unpromoted[usize::from(quad)], || match translate_unpromoted(&self.container, quad) {
            Ok(plain) => {
                tracing::info!(
                    target: "larp_gpu::host",
                    stage = self.stage,
                    hash = %self.hash,
                    quad,
                    promoted = t.host.promoted_cbvs.len(),
                    list_words = list_words(&t.host),
                    "shader: translated again without promoted constant views, for a pipeline whose root \
                     signature would not hold them or that runs without them"
                );
                self.save_form(twin::Form { quad, plain: true }, &plain);
                Some(plain)
            }
            Err(e) => {
                tracing::warn!(
                    target: "larp_gpu::host",
                    stage = self.stage,
                    hash = %self.hash,
                    error = %e,
                    "shader: does not translate without promoted constant views"
                );
                None
            }
        })
    }

    /// A pixel program's quad mask variant, made on first use: its translation
    /// that begins by killing the pixels the draw's quad sample mask leaves out
    /// and is depth-tested after it runs
    /// (`larp_shader::emit::translate_quad_masked`). None for other stages, for
    /// a program that does not translate, and for one whose code is a
    /// replacement's (a replacement has no variant): its draws with a quad
    /// sample mask are drawn whole. Each is said once.
    pub(crate) fn quad_translated(&self) -> Option<&Translated> {
        timed(
            &self.quad,
            || {
                if self.stage != "pixel" || self.translated()?.replaced {
                    if self.stage == "pixel" {
                        tracing::warn!(
                            hash = %self.hash,
                            "quad mask variant: none for a replaced pixel program, its draws with a quad sample \
                             mask are drawn whole"
                        );
                    }
                    return None;
                }
                let zone = larp_tracy::zone!("shader translation (quad mask variant)", "{}", self.hash);
                let done = translate(&self.container, true);
                drop(zone);
                match done {
                    Ok(t) => {
                        let first = depth_first(&self.container);
                        let stores = t.stores || t.stores_images;
                        tracing::trace!(
                            hash = %self.hash,
                            depth_tested_first_on_the_console = first,
                            stores,
                            "quad mask variant: translated"
                        );
                        #[cfg(feature = "diagnostics")]
                        crate::draw::quad_variant_translated(first, stores);
                        self.save_form(twin::Form { quad: true, plain: false }, &t);
                        Some(t)
                    }
                    Err(e) => {
                        tracing::warn!(
                            hash = %self.hash,
                            error = %e,
                            "quad mask variant: does not translate, draws with a quad sample mask are drawn whole"
                        );
                        None
                    }
                }
            },
        )
    }

    /// With `LARP_SHADER_SAVE`, `t`, another of its translations, beside the first ([`Shader::translated`]).
    fn save_form(&self, form: twin::Form, t: &Translated) {
        if let Some(dir) = std::env::var_os("LARP_SHADER_SAVE") {
            let dir = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            crate::shader_replace::save(&dir, &form.stem(&self.hash, self.stage), &t.host);
        }
    }
}

/// The time taken to have a shader's translation (or its quad mask
/// variant's), in ns since the start: by the thread that made it (with the
/// cache's read and the console program's parse; a variant's includes its
/// program's translation where that was made for it), and by threads that
/// waited for another's to be made. Read by the "host pipelines: all made" line.
pub(crate) static TRANSLATION_NS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// `cell`'s translation, made by `init` on first use, its time counted in
/// [`TRANSLATION_NS`] unless it was there already.
fn timed(cell: &OnceLock<Option<Translated>>, init: impl FnOnce() -> Option<Translated>) -> Option<&Translated> {
    if let Some(t) = cell.get() {
        return t.as_ref();
    }
    let began = std::time::Instant::now();
    let mut made_here = false;
    let t = cell.get_or_init(|| {
        made_here = true;
        init()
    });
    let ns = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
    TRANSLATION_NS[usize::from(!made_here)].fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
    t.as_ref()
}

/// Whether the console depth-tests the pixel program of `container` before it
/// runs (its depth control's test-before-the-program bit, 12, with no depth,
/// stencil or coverage export, bits 0 to 2 and 8). For the diagnostics'
/// counts: the translation declares such a program early depth and stencil
/// to the host unless its outputs' kinds forbid it (`larp_shader`
/// `lower::early_depth`), and its quad mask variant does not.
fn depth_first(container: &[u8]) -> bool {
    use larp_shader::{Container, FourCC, HwStage, native::StageIo};
    let Some(programs) = Container::parse(container)
        .ok()
        .and_then(|c| larp_shader::native_programs(c.part(FourCC::DXIL)?.data).ok())
    else {
        return false;
    };
    programs.iter().any(|p| {
        matches!((p.stage, &p.io), (HwStage::Ps, StageIo::Ps { db_shader_control, .. })
            if db_shader_control & 1 << 12 != 0 && db_shader_control & (0b111 | 1 << 8) == 0)
    })
}

/// The pixel stage of the quad mask variant of a pipeline that has none, for
/// its first stage `first` (`larp_shader::emit::quad_mask_ps`): it reads
/// nothing of the title's and stores nothing.
pub(crate) fn quad_mask_stage(first: &Shader) -> Option<Arc<Shader>> {
    let host = match larp_shader::emit::quad_mask_ps(&first.translated()?.host.dxil) {
        Ok(host) => host,
        Err(e) => {
            tracing::warn!(first = %first.hash, error = %e, "quad mask variant: no pixel stage made");
            return None;
        }
    };
    let translated = OnceLock::new();
    let _ = translated.set(Some(Translated {
        host,
        used: Vec::new(),
        stores: false,
        stores_by_address: false,
        stores_images: false,
        threads: None,
        replaced: false,
    }));
    Some(Arc::new(Shader {
        stage: "pixel",
        // (not a program's hash: nothing is found by it)
        hash: format!("{}-quad-mask", first.hash),
        cull: false,
        container: Vec::new(),
        translated,
        quad: OnceLock::new(),
        unpromoted: Default::default(),
        ambient: OnceLock::new(),
    }))
}

/// The stages `shaders` of a mesh pipeline with the mesh one in its variant that
/// draws its meshlets in pieces ([`meshlet_cut_stage`]): what [`make`] makes the
/// pipeline's own variant from. None where the program has no such variant.
pub(crate) fn meshlet_cut_stages(shaders: &[Arc<Shader>]) -> Option<Vec<Arc<Shader>>> {
    shaders.iter().map(|s| if s.stage == "mesh" { meshlet_cut_stage(s) } else { Some(s.clone()) }).collect()
}

/// The mesh program `mesh` with, as its translation, the variant that draws its
/// meshlets in pieces (`shader_cache::host_shader_meshlet_cut`, `LARP_MESHLET_CUT`):
/// one for all the pipelines with the program, under the program's name, and kept as
/// the program is ([`SHADERS`]). None (said once) where it does not translate so, and
/// for a replaced program. Translated here, on the worker that makes the pipeline.
fn meshlet_cut_stage(mesh: &Arc<Shader>) -> Option<Arc<Shader>> {
    // By the program's address: a program is never let go.
    static STAGES: Mutex<Option<HashMap<usize, Option<Arc<Shader>>>>> = Mutex::new(None);
    let program = Arc::as_ptr(mesh) as usize;
    let stages = || STAGES.lock().unwrap_or_else(|e| e.into_inner());
    let known = stages().as_ref().and_then(|s| s.get(&program).cloned());
    if let Some(stage) = known {
        return stage;
    }
    let made = meshlet_cut_translated(mesh);
    // (two workers may have made it at once: the first one's stays)
    stages().get_or_insert_with(HashMap::new).entry(program).or_insert(made).clone()
}

/// [`meshlet_cut_stage`], made.
fn meshlet_cut_translated(mesh: &Shader) -> Option<Arc<Shader>> {
    if mesh.translated()?.replaced {
        return None;
    }
    let translate = |unpromoted: bool| {
        translate_meshlet_cut(&mesh.container, unpromoted)
            .inspect_err(|e| {
                tracing::warn!(
                    target: "larp_gpu::host",
                    hash = %mesh.hash,
                    unpromoted,
                    error = %e,
                    "LARP_MESHLET_CUT: a mesh program does not translate for meshlets in pieces; its draws are whole"
                );
            })
            .ok()
    };
    let cut = translate(false)?;
    // (the way back of a pipeline past the root signature's 64 dwords, [`Shader::unpromoted`]:
    // made here, as there it would be the program's plain translation, which draws whole meshlets)
    let unpromoted: [OnceLock<Option<Translated>>; 2] = Default::default();
    if takes_extra_root(&cut.host) {
        let _ = unpromoted[0].set(translate(true));
    }
    Some(Arc::new(Shader {
        stage: mesh.stage,
        hash: mesh.hash.clone(),
        cull: mesh.cull,
        container: mesh.container.clone(),
        translated: OnceLock::from(Some(cut)),
        quad: OnceLock::new(),
        unpromoted,
        ambient: OnceLock::new(),
    }))
}

/// For a program that does not translate, what its replacement binds when
/// the folder has one with an interface (`shader_replace::without_translation`),
/// and the console resources its code reads, as [`translate`] gives them.
fn untranslated(container: &[u8], hash: &str, stage: &str) -> Option<Translated> {
    use larp_shader::{Container, FourCC};
    let c = Container::parse(container).ok()?;
    let programs = larp_shader::native_programs(c.part(FourCC::DXIL)?.data).ok()?;
    use larp_shader::HwStage;
    let native = programs.iter().find(|p| matches!(p.stage, HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs))?;
    let host = crate::shader_replace::without_translation(hash, stage, native)?;
    Some(native_half(host, programs))
}

/// The translation of `container`, or with `quad_masked` its quad mask variant
/// (`larp_shader::emit::translate_quad_masked`).
fn translate(container: &[u8], quad_masked: bool) -> Result<Translated, String> {
    use larp_shader::{Container, FourCC};
    // The translation depends on it (a view index past a capped heap).
    crate::descriptor::host::probe_view_limit();
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let programs = match c.part(FourCC::DXIL) {
        Some(part) => larp_shader::native_programs(part.data).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    let host = if quad_masked {
        crate::shader_cache::host_shader_quad_masked(container)?
    } else {
        crate::shader_cache::host_shader(container)?
    };
    Ok(native_half(host, programs))
}

/// [`translate`] with no table constant view promoted
/// (`shader_cache::host_shader_unpromoted`).
fn translate_unpromoted(container: &[u8], quad_masked: bool) -> Result<Translated, String> {
    use larp_shader::{Container, FourCC};
    crate::descriptor::host::probe_view_limit();
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let programs = match c.part(FourCC::DXIL) {
        Some(part) => larp_shader::native_programs(part.data).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    let host = crate::shader_cache::host_shader_unpromoted(container, quad_masked)?;
    Ok(native_half(host, programs))
}

/// [`translate`] in the variant that draws meshlets in pieces
/// (`shader_cache::host_shader_meshlet_cut`).
fn translate_meshlet_cut(container: &[u8], unpromoted: bool) -> Result<Translated, String> {
    use larp_shader::{Container, FourCC};
    crate::descriptor::host::probe_view_limit();
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let programs = match c.part(FourCC::DXIL) {
        Some(part) => larp_shader::native_programs(part.data).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    let host = crate::shader_cache::host_shader_meshlet_cut(container, unpromoted)?;
    Ok(native_half(host, programs))
}

/// [`Translated`] of `host` and the console programs of its container.
fn native_half(host: larp_shader::emit::HostShader, programs: Vec<larp_shader::NativeProgram>) -> Translated {
    use larp_shader::HwStage;
    let stores = programs.is_empty() || programs.iter().any(stores);
    let stores_by_address = programs.is_empty() || programs.iter().any(stores_by_address);
    let stores_images = programs.is_empty() || programs.iter().any(stores_images);
    let threads = programs.iter().find_map(|p| match p.io {
        larp_shader::native::StageIo::Cs(cs) => Some(cs.threads),
        _ => None,
    });
    let used = programs
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs
            )
        })
        .map(|p| p.used)
        .unwrap_or_default();
    Translated { host, used, stores, stores_by_address, stores_images, threads, replaced: false }
}

/// The console's ray-tracing structure builder (`XboxBvhBuilder.dll`; its programs are the
/// ones with a spilled user-data table) never runs: its calls are answered by host structures
/// (`crate::bvh`), so its stages are dispatched only when those calls are not hooked. Its
/// pipelines are created by the DLL as any other; none gets a host pipeline, and a dispatch of
/// one is dropped (`draw.rs`).
/// Whether `shaders` are a pipeline of the structure builder.
fn of_builder(shaders: &[Arc<Shader>]) -> bool {
    use larp_shader::{Container, FourCC};
    let [shader] = shaders else { return false };
    if shader.stage != "compute" {
        return false;
    }
    let Ok(c) = Container::parse(&shader.container) else {
        return false;
    };
    c.part(FourCC::DXIL)
        .and_then(|part| larp_shader::native_programs(part.data).ok())
        .is_some_and(|programs| programs.iter().any(larp_shader::spill::is_spilled))
}

/// Whether the title's pipeline `this` is one of the structure builder's.
pub(crate) fn is_builder(this: This) -> bool {
    !this.is_null() && pipeline(this).builder
}

/// Whether a console program can store to buffer memory: it has a buffer,
/// typed-buffer, scalar-memory, flat or global store or atomic, or code
/// that is not all known (an instruction of those kinds outside our table,
/// an indirect jump, code that does not decode). Stores to textures
/// (image instructions) and to the program's own scratch memory do not
/// count: neither reaches a buffer's host copy. After upstream #413,
/// which leaves scalar-memory stores out and counts image stores.
fn stores(program: &larp_shader::NativeProgram) -> bool {
    use larp_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return true;
    };
    code.iter().any(|i| {
        let name = i.name();
        match i.encoding {
            Encoding::Mubuf
            | Encoding::Mtbuf
            | Encoding::Smem
            | Encoding::Flat
            | Encoding::Global => name.is_none_or(|n| {
                (n.contains("store") || n.contains("atomic")) && !n.contains("scratch")
            }),
            Encoding::Sop1 => name.is_none_or(|n| matches!(n, "s_setpc_b64" | "s_swappc_b64")),
            _ => false,
        }
    })
}

/// Whether a console program can store to a texture through unordered
/// access: an image store or atomic, or code that does not decode. With
/// [`stores`] these are all of a program's unordered-access writes.
fn stores_images(program: &larp_shader::NativeProgram) -> bool {
    use larp_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return true;
    };
    code.iter().any(|i| {
        matches!(i.encoding, Encoding::Mimg) && i.name().is_none_or(|n| n.contains("store") || n.contains("atomic"))
    })
}

/// Whether a console program can store through a raw address (title
/// memory by address, `memory.rs`): a flat, global or scalar-memory store
/// or atomic, or code that is not all known. A program that reads by
/// address and stores only through its views writes no copy of title
/// memory by address.
fn stores_by_address(program: &larp_shader::NativeProgram) -> bool {
    use larp_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return true;
    };
    code.iter().any(|i| {
        let name = i.name();
        match i.encoding {
            Encoding::Smem | Encoding::Flat | Encoding::Global => {
                name.is_none_or(|n| (n.contains("store") || n.contains("atomic")) && !n.contains("scratch"))
            }
            Encoding::Sop1 => name.is_none_or(|n| matches!(n, "s_setpc_b64" | "s_swappc_b64")),
            _ => false,
        }
    })
}

#[repr(C)]
struct Pipeline {
    object: Object,
    packet: [u32; 8],
    /// Each used stage's container.
    shaders: Vec<Arc<Shader>>,
    /// Whether a list has bound it yet (its shaders are logged then).
    bound: std::sync::atomic::AtomicBool,
    /// What its host pipeline is made from, and the host pipeline once made
    /// (by a worker: the title may release the pipeline meanwhile).
    host: Arc<make::Pending>,
    /// Its quad mask variant's ([`quad_pipeline`]): the one queued at the
    /// start if the list had it (`make::listed`), else queued when a draw
    /// first asks for it.
    quad: OnceLock<Arc<make::Pending>>,
    /// Its variant that draws meshlets in pieces, and where its mesh program has what
    /// that asks of a draw ([`meshlet_cut`]); none for a pipeline that takes none.
    /// Looked at at its first mesh draw with `LARP_MESHLET_CUT`.
    cut: OnceLock<Option<MeshletCutOf>>,
    /// One of the ray-tracing structure builder's ([`of_builder`]): never made nor run.
    builder: bool,
    /// Precomputed result of `skipped_shader(&shaders).is_some()` so `is_skipped`
    /// is a 1-byte load on every draw/dispatch instead of scanning shader hashes.
    skipped: bool,
}
const _: () = assert!(offset_of!(Pipeline, packet) == 0x10);

/// [`Pipeline::cut`]: the program's entry of `larp_shader::emit::meshcut`'s table, and
/// what the variant is made from.
type MeshletCutOf = (larp_shader::emit::meshcut::MeshletCut, Arc<make::Pending>);

/// Stage names, in description order.
const GRAPHICS_STAGES: [&str; 5] = ["vertex", "pixel", "domain", "hull", "geometry"];

fn pipeline<'a>(this: This) -> &'a Pipeline {
    // SAFETY: the title passes one of our pipelines.
    unsafe { &*this.cast::<Pipeline>() }
}

/// List method: logs each pipeline's shaders the first time a list binds
/// it, so a run lists the shaders its frames need first.
pub(crate) fn bound(this: This) {
    if this.is_null() {
        return;
    }
    let p = pipeline(this);
    if p.bound.load(std::sync::atomic::Ordering::Relaxed)
        || p.bound.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        return;
    }
    let frame = crate::frame::current();
    for shader in &p.shaders {
        tracing::trace!(pipeline = ?this, frame, stage = shader.stage, size = shader.container.len(), hash = %shader.hash, "pipeline: first bind");
    }
}

/// The host pipeline of a title pipeline; `None` if one of its shaders does
/// not translate, the host refuses it, or it is still being made (its first
/// use starts that, see [`make`]).
pub(crate) fn host_pipeline<'a>(this: This) -> Option<&'a host::HostPipeline> {
    if this.is_null() || no_draws() {
        return None;
    }
    used(&pipeline(this).host)
}

/// `p`'s host pipeline, if it is made, for a draw or dispatch: its twins are made from then on
/// where a route alternates one ([`twin`]).
fn used(p: &Arc<make::Pending>) -> Option<&host::HostPipeline> {
    let made = make::ready(p)?;
    if twin::on() {
        twin::ask(p, made);
    }
    Some(made)
}

/// `LARP_NO_DRAWS=1` (diagnostic only, off by default; FAVELA 16/12): no title pipeline gets a
/// host pipeline, so nothing is translated or compiled and every draw, mesh dispatch and dispatch
/// of the title is dropped (the screen stays black). The title's own code, its streaming, its
/// memory and the layer's other services (uploads, copies, structure builds, presentation) run as
/// before: the frame time then is the CPU floor no graphics work can lower. Idea from iamdarshg/
/// kelvaroq `native/patches/0061-no-draw.patch` (`VICTORY_NO_DRAWS`, after Cold Project VI's switch
/// of the same name; GPL-3.0); our own code. Proof line (warn, once): `LARP_NO_DRAWS=1: ...`.
pub(crate) fn no_draws() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = no_draws_from(std::env::var("LARP_NO_DRAWS").ok().as_deref());
        if on {
            tracing::warn!(
                target: "larp_gpu::host",
                "LARP_NO_DRAWS=1: no host pipelines, nothing translated, every draw and dispatch of the title dropped (diagnostic: the CPU floor)"
            );
        }
        on
    })
}

/// [`no_draws`] for a value of `LARP_NO_DRAWS`: on only for `1`.
fn no_draws_from(v: Option<&str>) -> bool {
    v.map(str::trim) == Some("1")
}

/// Whether a draw with `this`, one that can be left out of a frame if `can`
/// says so, is: its host pipeline is not made, and a worker makes it
/// ([`make::left_for_later`]).
pub(crate) fn left_for_later(this: This, can: impl FnOnce() -> bool) -> bool {
    // (`LARP_NO_DRAWS`: nothing is queued to be made; the draw is dropped where it is prepared.)
    !this.is_null() && !no_draws() && !pipeline(this).skipped && make::left_for_later(&pipeline(this).host, can)
}

/// The quad mask variant of a title pipeline's host pipeline: its pixel
/// program's variant in place of the program (`Shader::quad_translated`), or a
/// pixel stage that kills by the mask where it has none, and the sample mask
/// all enabled (the quad mask takes the pipeline's place). Queued on first use;
/// `None` while it is being made, or if it cannot be made.
pub(crate) fn quad_pipeline<'a>(this: This) -> Option<&'a host::HostPipeline> {
    if this.is_null() {
        return None;
    }
    let p = pipeline(this);
    used(p.quad.get_or_init(|| make::shared(make::Pending::quad_of(&p.host))))
}

/// Whether the quad mask variant of a title pipeline's host pipeline was
/// queued and cannot be made: [`quad_pipeline`] answers `None` for good, not
/// only while a worker makes it.
pub(crate) fn quad_cannot_be_made(this: This) -> bool {
    !this.is_null() && pipeline(this).quad.get().is_some_and(|q| make::cannot_be_made(q))
}

/// Where the mesh program of a title pipeline has what its variant for meshlets in
/// pieces asks of a draw (`crate::meshcuts`, `LARP_MESHLET_CUT`), `made` being the
/// pipeline's own host pipeline. None where it takes no variant: another program than
/// the table's or a replaced one, a pipeline whose order of triangles shows
/// (`host::GraphicsState::order_shows`: a draw of several groups has the first piece of
/// each before the second of any) or that stores, and one past the most variants.
pub(crate) fn meshlet_cut(this: This, made: &host::HostPipeline) -> Option<larp_shader::emit::meshcut::MeshletCut> {
    meshlet_cut_of(this, made).map(|cut| cut.0)
}

/// The host pipeline of that variant if it is made; queued at the first ask, and not
/// waited for.
pub(crate) fn meshlet_cut_pipeline<'a>(this: This, made: &host::HostPipeline) -> Option<&'a host::HostPipeline> {
    let cut = make::if_made(&meshlet_cut_of(this, made)?.1)?;
    if twin::on() {
        twin::has_none(cut);
    }
    Some(cut)
}

fn meshlet_cut_of<'a>(this: This, made: &host::HostPipeline) -> Option<&'a MeshletCutOf> {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    /// The variants made at the most: each is one more mesh program in the driver's
    /// shader memory.
    const MOST: usize = 1024;
    static VARIANTS: AtomicUsize = AtomicUsize::new(0);
    if this.is_null() {
        return None;
    }
    let p = pipeline(this);
    p.cut
        .get_or_init(|| {
            let mesh = p.shaders.iter().find(|s| s.stage == "mesh")?;
            let place = larp_shader::emit::meshcut::meshlet_cut(u64::from_str_radix(&mesh.hash, 16).ok()?)?;
            // (of the other stages: no mesh program of the table writes memory)
            let stores = |s: &host::Stage| {
                let t = s.translated();
                s.shader.stage != "mesh" && (t.stores || t.stores_by_address || t.stores_images)
            };
            let takes = !made.rects
                && !mesh.translated()?.replaced
                && !made.stages.iter().any(stores)
                && p.host.graphics.as_deref().is_some_and(|g| !g.order_shows());
            if !takes || VARIANTS.fetch_add(1, Relaxed) >= MOST {
                return None;
            }
            Some((place, make::shared(make::Pending::meshlet_cut_of(&p.host))))
        })
        .as_ref()
}

/// Host pipelines queued and not made yet.
pub(crate) fn making() -> u64 {
    make::waiting()
}

/// Host pipelines, for the performance panel: made (compiled by the
/// driver) and loaded from the library since the start; being made now (our
/// translation and the driver's compile), and queued and not made yet.
pub(crate) fn host_counts() -> [u64; 4] {
    use std::sync::atomic::Ordering::Relaxed;
    [blobs::MADE.load(Relaxed), blobs::LOADED.load(Relaxed), make::making_now(), make::waiting()]
}

/// Microseconds title threads have waited for pipelines not made yet, since
/// the start (`make::title_wait_us`).
pub(crate) fn title_wait_us() -> u64 {
    make::title_wait_us()
}

/// Draws and dispatches dropped since the last [`take_drops`], by reason
/// (diagnostics).
#[cfg(feature = "diagnostics")]
static DROPS: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

/// Shader hashes as printed in the pipeline diagnostics.
fn parse_skip_hashes(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|hash| !hash.is_empty())
        .filter_map(|hash| {
            if hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                Some(hash.to_ascii_lowercase())
            } else {
                tracing::warn!(
                    hash,
                    "LARP_SKIP_PIPELINES: expects 16-digit shader hashes, this one is ignored"
                );
                None
            }
        })
        .collect()
}

/// Whether a pipeline contains any shader in the dependent culling chain
/// (`crate::cullfirst`): never skipped by the diagnostic lists, never
/// dropped on the wait budget at its first use (larpcity/larp#6576).
pub(crate) fn requires_cull_wait(shaders: &[Arc<Shader>]) -> bool {
    shaders.iter().any(|shader| shader.cull)
}

fn ignored_culling_skip_hash<'a>(shader: &'a Shader, hashes: &[String]) -> Option<&'a str> {
    (shader.cull && hashes.contains(&shader.hash)).then_some(shader.hash.as_str())
}

fn skip_hashes() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        let value = std::env::var("LARP_SKIP_PIPELINES").unwrap_or_default();
        parse_skip_hashes(&value)
    })
}

fn warn_ignored_culling_skip_hash(shader: &Shader) {
    static WARNED_CULL_SKIP: OnceLock<()> = OnceLock::new();
    if let Some(hash) = ignored_culling_skip_hash(shader, skip_hashes()) {
        WARNED_CULL_SKIP.get_or_init(|| {
            tracing::warn!(
                hash,
                "pipelines: LARP_SKIP_PIPELINES entry is ignored for a dependent culling pipeline while \
                 LARP_CULL_FIRST is enabled; set LARP_CULL_FIRST=0 to allow diagnostic skipping (said once)"
            );
        });
    }
}

fn skipped_shader_from<'a>(shaders: &'a [Arc<Shader>], hashes: &[String]) -> Option<&'a str> {
    if hashes.is_empty() || requires_cull_wait(shaders) {
        return None;
    }
    shaders
        .iter()
        .find(|shader| hashes.contains(&shader.hash))
        .map(|shader| shader.hash.as_str())
}

fn skipped_shader(shaders: &[Arc<Shader>]) -> Option<&str> {
    skipped_shader_from(shaders, skip_hashes())
}

#[cfg(test)]
mod cullfirst_tests {
    use super::*;

    fn shader(hash: &str, cull: bool) -> Arc<Shader> {
        Arc::new(Shader {
            stage: "compute",
            hash: hash.to_owned(),
            cull,
            container: Vec::new(),
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            unpromoted: Default::default(),
            ambient: OnceLock::new(),
        })
    }

    #[test]
    fn culling_chain_pipelines_cannot_be_skipped_by_hash() {
        let shader = shader("0123456789abcdef", true);
        let hashes = vec![shader.hash.clone()];
        assert!(requires_cull_wait(std::slice::from_ref(&shader)));
        assert_eq!(skipped_shader_from(&[shader], &hashes), None);
    }

    #[test]
    fn unrelated_pipelines_keep_the_existing_hash_skip_behavior() {
        let shader = shader("0123456789abcdef", false);
        let hashes = vec![shader.hash.clone()];
        assert!(!requires_cull_wait(std::slice::from_ref(&shader)));
        assert_eq!(skipped_shader_from(&[shader], &hashes), Some("0123456789abcdef"));
    }

    #[test]
    fn culling_guard_identifies_only_matching_hashes_it_ignores() {
        let culling = shader("0123456789abcdef", true);
        let matching = vec![culling.hash.clone()];
        assert_eq!(ignored_culling_skip_hash(&culling, &matching), Some("0123456789abcdef"));

        let unrelated = shader("0123456789abcdef", false);
        assert_eq!(ignored_culling_skip_hash(&unrelated, &matching), None);

        let other_hash = vec!["fedcba9876543210".to_owned()];
        assert_eq!(ignored_culling_skip_hash(&culling, &other_hash), None);
    }
}

pub(crate) fn is_skipped(this: This) -> bool {
    !this.is_null() && pipeline(this).skipped
}

/// Counts a draw or dispatch of `this` intentionally skipped or dropped
/// for want of a host pipeline (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn note_drop(this: This) {
    let why = if this.is_null() {
        Some("no pipeline set".to_owned())
    } else {
        let p = pipeline(this);
        skipped_shader(&p.shaders)
            .map(|hash| format!("skipped shader {hash}"))
            .or_else(|| {
                let why = make::missing(&p.host);
                if why.as_deref() == Some("being made") {
                    make::note_dropped(&p.host);
                }
                why
            })
    };
    if let Some(why) = why {
        note_why_of(this, why);
    }
}

/// Counts a draw or dispatch dropped for `why` (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn note_why(why: String) {
    note_why_of(std::ptr::null_mut(), why);
}

/// [`note_why`] for a draw or dispatch of `this`: its listing line names
/// the pipeline's programs (and whether they are the structure builder's).
#[cfg(feature = "diagnostics")]
pub(crate) fn note_why_of(this: This, why: String) {
    crate::capture::op(0, || {
        let mut line = format!("DROPPED {why}");
        if !this.is_null() {
            let p = pipeline(this);
            for shader in &p.shaders {
                line.push_str(" | ");
                line.push_str(&shader.hash);
                if p.builder {
                    line.push_str(" (the structure builder's)");
                }
            }
        }
        line
    });
    let mut drops = DROPS.lock().unwrap_or_else(|e| e.into_inner());
    *drops.get_or_insert_with(HashMap::new).entry(why).or_default() += 1;
}

/// The drops counted since the last call, most first (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn take_drops() -> Vec<(String, u64)> {
    let drops = DROPS.lock().unwrap_or_else(|e| e.into_inner()).take();
    let mut drops: Vec<(String, u64)> = drops.into_iter().flatten().collect();
    // Frame reports only show the first 40 reasons. Keep ties ordered so
    // a HashMap iteration order change cannot change which reasons appear.
    drops.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    drops
}

/// The stage's container, if it has one.
fn copy(stage: &'static str, code: &Bytecode) -> Option<Arc<Shader>> {
    if code.code.is_null() || code.size == 0 {
        return None;
    }
    // SAFETY: the title passes `size` bytes of shader code.
    Some(shader(stage, unsafe {
        std::slice::from_raw_parts(code.code, code.size)
    }))
}

fn hand_out(
    shaders: Vec<Arc<Shader>>,
    graphics: Option<Box<host::GraphicsState>>,
    mut record: created::Record,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::trace!(?shaders, "pipeline: created");
    let host = make::Pending::new(shaders.clone(), graphics);
    let builder = of_builder(&shaders);
    // The structure builder's are never made; every other is queued for
    // the workers now, and listed for the next start.
    let host = if builder || shaders.is_empty() {
        Arc::new(host)
    } else {
        for s in &shaders {
            record.shader(s);
        }
        created::note(host.key(), &record, &shaders);
        make::created(host)
    };
    let quad = OnceLock::new();
    let pipeline = Box::new(Pipeline {
        object: Object::new(&FUNCTIONS),
        packet: [0; 8],
        host,
        quad,
        cut: OnceLock::new(),
        builder,
        skipped: skipped_shader(&shaders).is_some(),
        shaders,
        bound: std::sync::atomic::AtomicBool::new(false),
    });
    object::hand_out(PIPELINE, pipeline, iid, &PIPELINE_IIDS, out)
}

/// Device method.
pub(crate) extern "system" fn create_graphics(
    _: This,
    desc: *const GraphicsHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    let stages = GRAPHICS_STAGES.iter().zip(&desc.stages);
    let shaders = stages.filter_map(|(s, c)| copy(s, c)).collect();
    hand_out(shaders, None, created::Record::new(false), iid, out)
}

/// Device method.
pub(crate) extern "system" fn create_compute(
    _: This,
    desc: *const ComputeHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    hand_out(
        copy("compute", &desc.stage).into_iter().collect(),
        None,
        created::Record::new(false),
        iid,
        out,
    )
}

/// Device method 0x1f0: the plain compute description plus console
/// extensions `(desc, extension count, extensions, iid, out)`.
/// shortcut: the extensions (console shader settings) are ignored, as is
/// the rest of the description.
pub(crate) extern "system" fn create_compute_x(
    this: This,
    desc: *const ComputeHead,
    _extensions: u32,
    _extended: *const u8,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    create_compute(this, desc, iid, out)
}

/// A pipeline described as a stream: its size and the subobjects, each a
/// type then its data, padded to 8 bytes before the next subobject.
#[repr(C)]
pub(crate) struct StreamDesc {
    size: usize,
    stream: *const u8,
}

/// A subobject type's size (type included), and the stage it is if it is a
/// shader. The console numbers amplification and mesh shaders 23 and 24
/// (PC: 24 and 25); its own types from 25 on are not sized yet.
fn subobject(kind: u32) -> Option<(usize, Option<&'static str>)> {
    let stage = |name| Some((24, Some(name)));
    match kind {
        1 => stage("vertex"),
        2 => stage("pixel"),
        3 => stage("domain"),
        4 => stage("hull"),
        5 => stage("geometry"),
        6 => stage("compute"),
        23 => stage("amplification"),
        24 => stage("mesh"),
        0 => Some((16, None)),
        12 | 19 => Some((24, None)),
        7 | 15 => Some((40, None)),
        8 => Some((336, None)),
        10 => Some((48, None)),
        11 => Some((56, None)),
        17 => Some((16, None)),
        21 => Some((64, None)),
        22 => Some((32, None)),
        9 | 13 | 14 | 16 | 18 | 20 => Some((8, None)),
        _ => None,
    }
}

/// Bytes of a subobject the reader uses, excluding its trailing alignment.
/// Blend and sample-description subobjects are padded to 8 bytes for the next
/// subobject, but the final subobject need not include that padding.
fn subobject_data_size(kind: u32, padded_size: usize) -> usize {
    let data_size = match kind {
        8 => std::mem::size_of::<windows::Win32::Graphics::Direct3D12::D3D12_BLEND_DESC>(),
        17 => std::mem::size_of::<windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC>(),
        _ => return padded_size,
    };
    4 + data_size
}

/// The exclusive end of a subobject. A missing alignment tail is allowed
/// only when the subobject's data ends exactly at the end of the stream.
fn subobject_end(at: usize, padded_size: usize, data_size: usize, total: usize) -> Option<usize> {
    let data_end = at.checked_add(data_size)?;
    let padded_end = at.checked_add(padded_size)?;
    if padded_end <= total {
        Some(padded_end)
    } else {
        (data_end == total).then_some(data_end)
    }
}
/// Device method: a pipeline from a stream; the shaders are kept, and the
/// graphics state for the host pipeline.
pub(crate) extern "system" fn create_stream(
    _: This,
    desc: *const StreamDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    if desc.stream.is_null() {
        return E_INVALIDARG;
    }
    let mut shaders = Vec::new();
    let mut graphics = host::GraphicsState::default();
    let mut record = created::Record::new(true);
    let mut at = 0;
    while desc
        .size
        .checked_sub(at)
        .is_some_and(|remaining| remaining >= 8)
    {
        // SAFETY: inside the stream the title passes.
        let kind = unsafe { desc.stream.add(at).cast::<u32>().read_unaligned() };
        let Some((size, stage)) = subobject(kind) else {
            tracing::warn!(
                kind,
                at,
                "pipeline subobject: of unknown size, the rest of the description is ignored"
            );
            break;
        };
        let data_size = subobject_data_size(kind, size);
        let Some(end) = subobject_end(at, size, data_size, desc.size) else {
            tracing::warn!(
                kind,
                at,
                size,
                data_size,
                total = desc.size,
                "pipeline subobject: truncated, the description is rejected"
            );
            return E_INVALIDARG;
        };
        if let Some(stage) = stage {
            // SAFETY: a shader subobject has its bytecode at +8.
            let code = unsafe { &*desc.stream.add(at + 8).cast::<Bytecode>() };
            shaders.extend(copy(stage, code));
        }
        // SAFETY: the subobject's data bytes, `data_size`, were checked above.
        unsafe {
            if graphics.read(kind, desc.stream.add(at)) {
                record.subobject(kind, desc.stream.add(at), data_size);
            }
        }
        at = end;
    }
    hand_out(shaders, Some(Box::new(graphics)), record, iid, out)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &PIPELINE_IIDS).then_some(this);
    object::answer(PIPELINE, iid, found, out)
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Pipeline>(this)
}

/// IUnknown 3, object 4, device child 1, pipeline 3.
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<PIPELINE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    Table(f)
};

mod bgcores;
mod blobs;
pub(crate) mod samplers;
pub(crate) use blobs::{WindowsIdentity, set_windows_identity, windows_folder};
mod created;
mod firstbind;
pub(crate) mod host;
mod known;
mod make;
/// FAVELA (23/12), measuring only: a second pipeline with another folder's programs (`LARP_SHADER_TWIN`).
pub(crate) mod twin;

/// Has the blobs' writer append to the lists of the title's creations
/// (`blobs::save_soon`); called by the host's sweep.
pub(crate) fn save_lists_soon() {
    blobs::save_soon();
}

/// The pipelines' part of the report when the host device is removed
/// (`blobs::removal_note`).
pub(crate) fn removal_note() -> String {
    blobs::removal_note()
}

/// `dump` prints every thread's stack (`larp_loader::dump_stacks`); the
/// stall observer calls it once a run, at its second report of a stall
/// (`crate::stall`).
pub fn stacks_at_stall(dump: fn()) {
    crate::stall::stacks_with(dump);
}

pub use make::configure_graphics_pipeline_residency;
pub use created::configure_shader_heap;
pub(crate) use created::shader_heap_mb;

/// While the loading screen is in front (`on`), the pipeline workers leave
/// `cores` of the fastest cores to the rest of the PC; off, they have every
/// core again (`make::set_headroom`, `crate::splash`).
pub(crate) fn leave_cores(on: bool, cores: usize) {
    make::set_headroom(on, cores);
}

/// Called by a storage worker before each read (`larp-hle`'s `dstorage`):
/// in the title's world it keeps to the cores the frame needs least, where
/// `LARP_BG_ECORES` asks for it.
pub fn storage_worker_cores() {
    bgcores::storage(make::in_world_now());
}

/// The user's limit on the processor went from `old` to `new` percent
/// (`crate::prep::set_cpu_limit`): the workers past it park at their next
/// pipeline, those it lets back are woken (`make::cpu_limit_changed`).
pub(crate) fn cpu_limit_changed(old: u8, new: u8) {
    make::cpu_limit_changed(old, new);
}

/// Keeps compiled host pipelines, and the list of the pipelines the title
/// creates, in `dir` (a folder of the cache) across runs.
pub fn use_pipeline_cache(dir: std::path::PathBuf) {
    blobs::use_pipeline_cache(dir);
}

/// The title's watchdog heartbeat is at `at` (`larp_loader::watchdog_heartbeat`):
/// while the title's threads wait for pipelines it is fed ([`make`]).
pub fn feed_watchdog_at(at: usize) {
    make::feed_watchdog_at(at);
}

/// Whether the first part's pipelines are still being made, though the title
/// may have its input already (`make::first_part_making`).
pub fn first_part_making() -> bool {
    make::first_part_making()
}

/// Whether the title is kept at its menu while its pipelines are made
/// (`make::holding_input`).
pub fn holding_input() -> bool {
    make::holding_input()
}

/// Holds the calling title thread until every queued pipeline is made
/// (`make::wait_until_all_made`).
pub fn wait_until_all_made() {
    make::wait_until_all_made();
}

/// The detour that calls [`wait_until_all_made`] is placed
/// (`make::render_phases_hooked`).
pub fn render_phases_hooked() {
    make::render_phases_hooked();
    crate::prep::hooked();
}

/// Before the host device is made (`blobs::prepare_host`).
pub(crate) fn prepare_host() {
    blobs::prepare_host();
}

/// At the end of a run: the pipelines' blobs still queued are written
/// (`blobs::end`), and the title's creations the lists on disk lack
/// (`created::save`).
pub fn save_pipeline_cache() {
    blobs::end();
    blobs::save_created();
}

/// Blobs still queued for the disk (`blobs::queued_writes`), for `crate::prep_only`'s end.
pub(crate) fn blob_writes_queued() -> u64 {
    blobs::queued_writes()
}

/// Pipeline workers taking work now (`make::workers_active`), for `crate::prep_only`'s status.
pub(crate) fn workers_active() -> u64 {
    make::workers_active()
}

/// The diagnostics report's line of the pipeline blobs (`blobs::report`).
#[cfg(feature = "diagnostics")]
pub(crate) fn blobs_report() {
    blobs::report();
}

/// Pixel programs translated (or taken from the cache) whose killed lanes go on with their
/// quad, and their kills (`larp_shader::emit::live_quad_kills`).
#[cfg(feature = "diagnostics")]
static LIVE_QUADS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// Compute programs translated (or taken from the cache), not replaced, whose console waves run
/// as two host waves that meet around their LDS accesses, with their meetings made and left out
/// (`larp_shader::emit::HostShader::lds_meetings`).
#[cfg(feature = "diagnostics")]
static LDS_MEETINGS: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// The diagnostics report's line of [`LDS_MEETINGS`].
#[cfg(feature = "diagnostics")]
pub(crate) fn lds_meetings_report() {
    use std::sync::atomic::Ordering::Relaxed;
    tracing::debug!(
        "compute programs whose console waves are two host waves meeting around their LDS accesses: {} \
         translated since the start, {} meetings made in them and {} left out where no LDS write lies since \
         they met (each named in a line \"console waves in two host waves\")",
        LDS_MEETINGS[0].load(Relaxed),
        LDS_MEETINGS[1].load(Relaxed),
        LDS_MEETINGS[2].load(Relaxed)
    );
}

/// Programs translated (or taken from the cache) that read other lanes as the console's lanes, and
/// those instructions, by kind (`larp_shader::emit::lane_reads`): pixel reads within a quad,
/// compute samples with implicit derivatives, `ds_bpermute_b32` in a compute wave of 64.
#[cfg(feature = "diagnostics")]
static LANE_READS: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];

/// The diagnostics report's line of [`LANE_READS`].
#[cfg(feature = "diagnostics")]
pub(crate) fn lane_reads_report() {
    use std::sync::atomic::Ordering::Relaxed;
    let n = |k: usize| LANE_READS[k].load(Relaxed);
    tracing::debug!(
        "cross-lane reads as the console's, translated since the start: pixel programs reading within their \
         quads through quad operations (helper lanes included) {} ({} reads); compute programs sampling by \
         gradients from their quads {} ({} samples); compute programs permuting within each half of a wave of \
         64 {} ({} permutes)",
        n(0),
        n(1),
        n(2),
        n(3),
        n(4),
        n(5)
    );
}

/// The diagnostics report's line of [`LIVE_QUADS`].
#[cfg(feature = "diagnostics")]
pub(crate) fn live_quads_report() {
    use std::sync::atomic::Ordering::Relaxed;
    tracing::debug!(
        "pixel programs whose killed lanes go on with their quad (structure::live_quad_sources): {} \
         translated since the start, {} kills in them (each named in a line \"killed lanes go on \
         with their quad\")",
        LIVE_QUADS[0].load(Relaxed),
        LIVE_QUADS[1].load(Relaxed)
    );
}

#[cfg(test)]
mod stream_tests {
    use super::{subobject_data_size, subobject_end};

    #[test]
    fn stream_subobject_bounds_allow_only_missing_final_padding() {
        // Blend (336 padded, 332 read) and sample description (16 padded,
        // 12 read) may omit their final 4-byte alignment tail.
        assert_eq!(subobject_data_size(8, 336), 332);
        assert_eq!(subobject_data_size(17, 16), 12);
        assert_eq!(subobject_end(0, 336, 332, 336), Some(336));
        assert_eq!(subobject_end(0, 336, 332, 332), Some(332));
        assert_eq!(subobject_end(0, 16, 12, 12), Some(12));

        // Rasterizer's 48 bytes are its 4-byte type plus 44-byte data, not
        // trailing padding; other subobjects have no optional tail either.
        assert_eq!(subobject_data_size(10, 48), 48);
        assert_eq!(subobject_data_size(9, 8), 8);
        assert_eq!(subobject_end(0, 48, 48, 48), Some(48));
        assert_eq!(subobject_end(0, 8, 8, 8), Some(8));
        assert_eq!(subobject_end(8, 8, 8, 16), Some(16));

        // Partial padding is not enough to start another subobject.
        assert_eq!(subobject_end(0, 336, 332, 333), None);
        assert_eq!(subobject_end(0, 336, 332, 335), None);
        assert_eq!(subobject_end(0, 336, 332, 331), None);
        assert_eq!(subobject_end(0, 16, 12, 13), None);
        assert_eq!(subobject_end(0, 16, 12, 15), None);

        // Checked arithmetic still rejects wrapped offsets and ends.
        assert_eq!(subobject_end(usize::MAX, 8, 4, usize::MAX), None);
        assert_eq!(subobject_end(usize::MAX - 3, 8, 4, usize::MAX), None);
    }
}

/// FAVELA: called in the detour of the title's render phases, before the
/// title creates them (`crate::prep::phases_begin`): on a first opening
/// the screen of the second part comes up now.
pub fn phases_begin() {
    crate::prep::phases_begin();
}

/// FAVELA: the title is ending (`larp-hle`'s lifecycle, `end_title`):
/// nothing waits for the preparation any more (`crate::prep`).
pub fn ending_begins() {
    crate::prep::ending_begins();
}

/// The detour of the render phases is called (`crate::prep::phases_begin`):
/// the second part's count begins, and parked workers come back
/// (`make::phases_began`).
pub(crate) fn phases_began() {
    make::phases_began();
}

/// FAVELA (20/12): held while the hold at the menu ends, or the title's render
/// phases begin: one is seen whole by the other (`make::progress`,
/// `crate::prep::phases_begin`).
pub(crate) fn hold_end() -> std::sync::MutexGuard<'static, ()> {
    make::hold_end()
}

/// What is queued or being made now.
pub(crate) fn left_to_make() -> u64 {
    make::left_to_make()
}

/// Whether the queue still holds the title back, at its menu or in its render
/// phases, whoever has the input (`make::HOLD`).
pub(crate) fn title_waits() -> bool {
    make::holding_input() || crate::prep::in_phases()
}

/// The folder the pipelines and their lists are kept in, if any
/// (`blobs::dir`), for `crate::prep`'s journal.
pub(crate) fn cache_dir() -> Option<&'static std::path::PathBuf> {
    blobs::dir()
}

/// The name of this card's and driver's folder of blobs, if they are kept
/// on disk (`blobs::entries`), for `crate::prep`'s journal.
pub(crate) fn blob_folder() -> Option<String> {
    blobs::entries().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod root_room_tests {
    use super::*;
    use larp_shader::RootType;
    use larp_shader::emit::{HostShader, USER_LIST_WORD, UserData};

    fn blank() -> HostShader {
        HostShader {
            stage: larp_shader::HwStage::Ps,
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

    /// A translation that reads `own` dwords of the title's user data, then `words` list words
    /// as root constants, with `promoted` constant views in the root.
    fn translation(own: u32, words: u32, promoted: u8) -> Translated {
        let mut host = blank();
        host.user_data = (0..own)
            .map(|index| UserData { index, slot: 0, root: RootType::Table, dword: index })
            .chain((0..words).map(|w| UserData {
                index: own + w,
                slot: 1,
                root: RootType::Other(USER_LIST_WORD),
                dword: w * 8,
            }))
            .collect();
        for k in 0..promoted {
            let slot = larp_shader::emit::PROMOTED_CBV_BASE + k;
            host.root_cbvs.push(slot);
            host.promoted_cbvs.push((slot, 1, u32::from(k) * 8));
        }
        Translated {
            host,
            used: Vec::new(),
            stores: false,
            stores_by_address: false,
            stores_images: false,
            threads: None,
            replaced: false,
        }
    }

    /// A program with these two translations already made.
    fn program(stage: &'static str, with: Translated, without: Translated) -> Shader {
        let unpromoted: [OnceLock<Option<Translated>>; 2] = Default::default();
        let _ = unpromoted[0].set(Some(without));
        Shader {
            stage,
            hash: String::new(),
            cull: false,
            container: Vec::new(),
            translated: OnceLock::from(Some(with)),
            quad: OnceLock::new(),
            unpromoted,
            ambient: OnceLock::new(),
        }
    }

    /// A pipeline past the 64 dwords for its list words alone, no constant view promoted: the
    /// translations it goes back to have no list word and fit. (They were the same ones: the
    /// host refused the root signature and every draw of the pipeline was dropped.)
    #[test]
    fn list_words_alone_past_the_root_have_a_way_back() {
        let stages = [
            // (more than its share by itself, with nothing of ours to give back)
            program("vertex", translation(40, 0, 0), translation(40, 0, 0)),
            program("pixel", translation(16, 20, 0), translation(16, 0, 0)),
        ];
        let with: u32 = stages.iter().map(|s| s.translated().expect("made").host.root_dwords()).sum();
        assert!(with > 64, "{with}: the case is not the one meant");
        assert!(stages.iter().any(|s| takes_extra_root(&s.translated().expect("made").host)));
        let back: Vec<_> = stages.iter().map(|s| s.unpromoted(false).expect("made")).collect();
        assert!(back.iter().all(|t| list_words(&t.host) == 0), "a list word is still in the root");
        let without: u32 = back.iter().map(|t| t.host.root_dwords()).sum();
        assert!(without <= 64, "{without} dwords after going back");
    }

    /// Promoted views go back as before, with or without list words beside them; a translation
    /// with neither, or a replacement's, stays itself.
    #[test]
    fn only_what_takes_room_is_translated_again() {
        for (words, promoted) in [(0, 2), (3, 2), (3, 0)] {
            let s = program("pixel", translation(8, words, promoted), translation(8, 0, 0));
            let back = s.unpromoted(false).expect("made");
            assert!(!takes_extra_root(&back.host), "{words} words, {promoted} promoted");
        }
        // (a block of list words alone, too)
        let mut block = translation(8, 0, 0);
        block.host.list_block = vec![(1, 0)];
        let s = program("pixel", block, translation(8, 0, 0));
        assert!(s.unpromoted(false).expect("made").host.list_block.is_empty());
        let s = program("pixel", translation(8, 0, 0), translation(9, 0, 0));
        assert_eq!(s.unpromoted(false).expect("made").host.user_data.len(), 8);
        let mut replaced = translation(8, 3, 0);
        replaced.replaced = true;
        let s = program("pixel", replaced, translation(8, 0, 0));
        assert_eq!(list_words(&s.unpromoted(false).expect("made").host), 3);
    }
}

#[cfg(test)]
mod no_draws_tests {
    use super::no_draws_from;

    #[test]
    fn no_draws_only_for_one() {
        assert!(no_draws_from(Some("1")));
        assert!(no_draws_from(Some(" 1 ")));
        for off in [None, Some(""), Some("0"), Some("on"), Some("true")] {
            assert!(!no_draws_from(off), "{off:?}");
        }
    }
}
