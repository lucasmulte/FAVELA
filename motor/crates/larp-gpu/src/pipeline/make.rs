//! Host pipelines are made by workers, from the start on: every pipeline
//! the list of an earlier run names ([`listed`], `super::created`) and
//! every one the title creates is queued at once, and the title is kept at
//! its menu until the queue is empty ([`holding_input`]), with the count
//! across the top of the picture ([`progress`]). Translating a shader and
//! the host driver's compile take from milliseconds to seconds each, and
//! the title draws with any of its 84,000 pipelines with no word before:
//! made at the first draw, each held the title's thread for its making
//! (one run: 1,050 first uses in 19 minutes of driving, 809 made by
//! title threads).
//!
//! A draw or dispatch whose pipeline is still not made (a first run has no
//! list, and the title creates its second batch 23 s before its world)
//! asks for it ahead of the queue and waits ([`ready`]).
//!
//! By default, a graphics pipeline made before any draw asked for it is released as
//! soon as it is made ([`Pending::make`]): what its making leaves is its
//! cached blob on disk (`super::blobs`), compiled if the host had none or
//! refused the one it had, and the first draw with it makes it again from
//! that blob, in milliseconds, on the thread that asks ([`claim`]). Kept
//! alive, each of the 95,000 held its own cache of the driver's code and
//! its SPIR-V in the host's memory for the whole run (11.7 GB resident in
//! one run, the size of the blobs on disk), for the few thousand a
//! session draws with. Those few thousand are kept from their making on
//! where an earlier run drew with them (`super::created::drawn_before`).
//! Set `keep_graphics_pipelines = on` or `LARP_KEEP_GRAPHICS_PIPELINES=1`
//! to retain all pipelines through first use.
//!
//! A mesh draw of the main view whose pipeline no run drew with before is
//! left out while a worker makes it ([`left_for_later`], `crate::draw`).
//!
//! A compute pipeline is kept from its making on, as the title holds its
//! own: it creates each of its few thousand before its world. They are the
//! slowest to make again from a blob, a thread that dispatches with one not
//! made makes it itself, and a dispatch dropped meanwhile loses what later
//! passes and frames read ([`Pending::lasting`]).

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Shader;
use super::host::{GraphicsState, HostPipeline};

/// What a host pipeline is made from, and the host pipeline once made.
pub(crate) struct Pending {
    shaders: Vec<Arc<Shader>>,
    pub(crate) graphics: Option<Box<GraphicsState>>,
    queue_state: AtomicU8,
    /// The worker making it now, as its index plus one; 0 while no worker
    /// is ([`Queue::pop`] sets it, the worker clears it when done): whose
    /// priority a thread that waits for it raises ([`boost_maker`]).
    maker: AtomicU32,
    made: OnceLock<Option<HostPipeline>>,
    /// What identifies it across runs (shader containers and state).
    key: String,
    /// The frame a draw or dispatch first asked for it in ([`first_ask`]).
    asked: AtomicU64,
    /// It was made with nothing asking for it and released
    /// ([`Pending::make`]): the title's creation of it queues it no more
    /// ([`queue`]), the first draw or dispatch with it does.
    warmed: AtomicBool,
    /// Created by the title during its world's load (after the menu's hold,
    /// before the render phases): made and kept, since the world draws it
    /// within seconds ([`created`]).
    world: AtomicBool,
    /// Draws and dispatches dropped while it was being made: how many, the
    /// first and the last frame ([`note_dropped`]).
    #[cfg(feature = "diagnostics")]
    dropped: Mutex<Option<(u64, u64, u64)>>,
    /// A budgeted wait already dropped a draw or dispatch with this
    /// pipeline: never budget-drop it again (`ready` waits in full), so a
    /// one-time draw unknown to [`Pending::lasting`] can only be lost once
    /// per pipeline, not forever (#335).
    dropped_once: AtomicBool,
    /// The quad mask variant of this one's pipeline ([`Pending::quad_of`]),
    /// made with its graphics state.
    base: Option<Arc<Pending>>,
    /// The variant of this one's pipeline that draws meshlets in pieces
    /// ([`Pending::meshlet_cut_of`]), made with its graphics state.
    cut_of: Option<Arc<Pending>>,
    /// A quad mask variant queued on a guess (`LARP_QUAD_PREWARM=targets`,
    /// [`listed`]): made for its blob and released, as any listed one, until
    /// a draw asks for it; not kept as those an earlier run drew with are.
    guessed: AtomicBool,
    /// Its shaders that walk structures where walks are ray queries
    /// (`larp_shader::emit::sites::walker`), by place: looked at once, by
    /// the first thread that asks ([`Pending::walking`]).
    walker: OnceLock<Vec<usize>>,
    /// Its host pipeline with the walks kept (its shaders' walks twins,
    /// [`twin_of`]), made on the title's thread that asked while a worker
    /// makes the one with the queries in `made` ([`Pending::walks`]); only
    /// with `LARP_RT_WALKER_FIRST=1` ([`walks_first`]).
    walks: OnceLock<Option<HostPipeline>>,
    /// Its kind for the counts of a part and the time left
    /// (`crate::prep::kind_of`: graphics, mesh, compute, quad mask variant).
    kind: u8,
}

// SAFETY: D3D12 objects are free-threaded; the graphics state (whose input
// elements point into its own names) is only read after creation.
unsafe impl Send for Pending {}
// SAFETY: as above.
unsafe impl Sync for Pending {}

impl Pending {
    pub(crate) fn new(shaders: Vec<Arc<Shader>>, graphics: Option<Box<GraphicsState>>) -> Pending {
        let key = key_of(shaders.iter().map(|s| (s.stage, s.hash.as_str())), graphics.as_deref());
        let compute = matches!(shaders.as_slice(), [only] if only.stage == "compute");
        let kind = crate::prep::kind_of(compute, shaders.iter().any(|s| s.stage == "mesh"), false);
        Pending {
            shaders,
            graphics,
            queue_state: AtomicU8::new(NOT_QUEUED),
            maker: AtomicU32::new(0),
            made: OnceLock::new(),
            key,
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            world: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            dropped_once: AtomicBool::new(false),
            base: None,
            cut_of: None,
            guessed: AtomicBool::new(false),
            walker: OnceLock::new(),
            walks: OnceLock::new(),
            kind,
        }
    }

    /// What the quad mask variant of `base`'s host pipeline is made from
    /// (`super::quad_pipeline`): the same shaders and graphics state, and a key
    /// of its own.
    pub(crate) fn quad_of(base: &Arc<Pending>) -> Pending {
        Pending {
            shaders: base.shaders.clone(),
            graphics: None,
            queue_state: AtomicU8::new(NOT_QUEUED),
            maker: AtomicU32::new(0),
            made: OnceLock::new(),
            key: quad_key(&base.key),
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            world: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            dropped_once: AtomicBool::new(false),
            base: Some(base.clone()),
            cut_of: None,
            guessed: AtomicBool::new(false),
            walker: OnceLock::new(),
            walks: OnceLock::new(),
            kind: crate::prep::kind_of(false, false, true),
        }
    }

    /// What the variant of `base`'s host pipeline that draws meshlets in
    /// pieces is made from (`super::meshlet_cut_pipeline`): the same shaders,
    /// the mesh one in its variant once it is made
    /// (`super::meshlet_cut_stages`), the same graphics state, and a key of
    /// its own.
    pub(crate) fn meshlet_cut_of(base: &Arc<Pending>) -> Pending {
        let mut cut = Pending::new(base.shaders.clone(), None);
        cut.key = cut_key(&base.key);
        cut.cut_of = Some(base.clone());
        cut
    }

    /// What identifies it across runs ([`key_of`]).
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// Makes the host pipeline, and keeps it if it is a compute pipeline,
    /// if a draw has asked for it or if it cannot be made (which is kept
    /// as the answer); a graphics pipeline nothing has asked for is
    /// released, its blob on disk, and stands as not queued again. That
    /// choice is made under the queue's lock, where a first ask queues it
    /// ([`start`]): an ask before the choice is seen by it, and one after
    /// finds the pipeline not queued.
    fn make(&self) {
        if self.made.get().is_some() {
            return;
        }
        if let Some(why) = left_out(&self.shaders) {
            tracing::info!(pipeline = %self.key, reason = why, "pipeline: left out");
            let _ = self.made.set(None);
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
            return;
        }
        super::blobs::pipeline_key(&self.key);
        let host = || match &self.base {
            None => match &self.cut_of {
                None => HostPipeline::new(&self.shaders, self.graphics.as_deref(), false),
                Some(base) => super::meshlet_cut_stages(&self.shaders)
                    .and_then(|shaders| HostPipeline::new(&shaders, base.graphics.as_deref(), false)),
            },
            Some(base) => {
                let made = HostPipeline::new(&self.shaders, base.graphics.as_deref(), true);
                if let Some(p) = &made {
                    tracing::debug!(shaders = ?self.shaders, pixel_stage_added = p.quad_stage, "quad mask variant: made");
                    #[cfg(feature = "diagnostics")]
                    crate::draw::quad_variant_made(p.quad_stage);
                }
                made
            }
        };
        // A graphics pipeline nothing has asked for is made only for its
        // blob (released below), so not at all when its blob is there
        // already (`super::blobs::unless_on_disk`): at a start after the
        // first, the listed ones were all read and created from their blobs
        // and released again, 102,687 in 43 to 47 s of the menu's hold
        // (two runs: 17 GB of blobs read). A draw asking for it
        // since makes it now; one asking later finds it released.
        // In resident mode an existing blob must still become a live D3D12
        // object during warmup, including for a quad-mask variant.
        let compute = self.computes();
        // Ported from larpcity d241fd1 (GPL-3.0-or-later, hederbrian): a quad
        // mask variant is kept once made, under the same commit guard as the
        // drawn ones: the runs list a few hundred
        // (`super::created::note_quad`) and make them while the title is
        // held; released there, each was made again at its first draw, and
        // drawn whole with its base pipeline until then ([`ready`]), which
        // shows (dithered clouds flickering). Both retentions pause when the
        // Windows commit headroom falls below 4 GiB
        // ([`refresh_drawn_commit_guard`]).
        let commit_low = drawn_commit_low();
        let keep_quad =
            !compute && keeps_quad_variant(self.base.is_some() && !self.guessed.load(Ordering::Relaxed), commit_low);
        let keep_drawn = !compute && !commit_low && super::created::drawn_before(&self.key);
        // One the title created during its world's load (`LARP_KEEP_WORLD_LOAD`)
        // is made and kept too, as if a draw had asked for it, under the same
        // commit guard as the drawn ones and the quad mask variants.
        let world = !compute && kept_under_commit_guard(self.world.load(Ordering::Relaxed), commit_low);
        let keep_resident = compute || keep_quad || keep_graphics_pipelines() || keep_drawn || world;
        let warming = self.needs_blob_only(keep_resident);
        let (mut made, passed) = super::blobs::unless_on_disk(warming, host);
        if passed {
            if self.release_if_unasked(keep_resident) {
                let (lock, done) = &DONE;
                let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
                done.notify_all();
                return;
            }
            made = host();
        }
        if made.is_none() || !self.release_if_unasked(keep_resident) {
            if world && made.is_some() {
                WORLD_LOAD_KEPT.fetch_add(1, Ordering::Relaxed);
            }
            let kept = if compute { &KEPT_COMPUTE } else { &KEPT_FOR_DRAWS };
            let prev = kept.fetch_add(u64::from(made.is_some()), Ordering::Relaxed);
            if (keep_drawn || keep_quad || world) && made.is_some() && (prev + 1).is_multiple_of(DRAWN_COMMIT_CHECK_STRIDE) {
                refresh_drawn_commit_guard();
            }
            let queries = made.is_some();
            let _ = self.made.set(made);
            // A walker whose dispatches ran with its walks meanwhile ([`ready`]).
            if self.walks.get().is_some() {
                tracing::info!(
                    shaders = ?self.shaders,
                    made = queries,
                    "ray tracing: its pipeline with the queries is made; dispatches take it from now on (else its \
                     walks)"
                );
            }
        } else {
            RELEASED.fetch_add(1, Ordering::Relaxed);
            drop(made);
        }
        {
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
        }
        #[cfg(feature = "diagnostics")]
        if let Some((count, first, last)) = self.dropped.lock().unwrap_or_else(|e| e.into_inner()).take() {
            tracing::debug!(
                count,
                first,
                last,
                shaders = %self.named(),
                "pipeline: made after draws or dispatches with it were dropped while it was being made"
            );
        }
    }

    /// Leaves a disk-warmed pipeline available to be queued by its first
    /// draw. An ask racing the warmup observes this change under QUEUE.
    pub(super) fn release_if_unasked(&self, keep_resident: bool) -> bool {
        if keep_resident {
            return false;
        }
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if self.asked.load(Ordering::Relaxed) != u64::MAX {
            return false;
        }
        self.warmed.store(true, Ordering::Relaxed);
        self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
        true
    }

    pub(super) fn needs_blob_only(&self, keep_resident: bool) -> bool {
        !keep_resident && self.asked.load(Ordering::Relaxed) == u64::MAX
    }

    /// Whether it is a compute pipeline.
    fn computes(&self) -> bool {
        matches!(self.shaders.as_slice(), [only] if only.stage == "compute")
    }

    /// What the host driver compiles for it, one key per shader ([`Queue::pop`]):
    /// the shared container (never freed), and the low bit for a quad mask
    /// variant's pixel stage, which is a program of its own (as is the mesh
    /// stage that draws in pieces). (larpcity/larp 1243a7b, #4434.)
    fn stage_keys(&self) -> impl Iterator<Item = usize> + '_ {
        let own = match (&self.base, &self.cut_of) {
            (Some(_), _) => "pixel",
            (None, Some(_)) => "mesh",
            (None, None) => "",
        };
        self.shaders
            .iter()
            .map(move |s| Arc::as_ptr(s) as usize | usize::from(s.stage == own))
    }

    /// Its shaders that walk structures where walks are ray queries
    /// (`larp_shader::emit::sites::walker`; with rays off, none), by place.
    /// Looked at once, on the thread that asks first (outside the queue's
    /// lock: [`claim`] looks before it takes it).
    fn walking(&self) -> &[usize] {
        self.walker.get_or_init(|| {
            self.shaders
                .iter()
                .enumerate()
                .filter(|(_, s)| larp_shader::emit::sites::walker(&s.container))
                .map(|(i, _)| i)
                .collect()
        })
    }

    /// Whether one of its shaders walks ([`Pending::walking`]).
    fn walker(&self) -> bool {
        !self.walking().is_empty()
    }

    /// Whether making it would translate the queries of a shader of it
    /// that walks ([`Pending::walking`]): a translation the pipeline binds
    /// (for a pixel stage of a quad mask variant, its variant's too) is not
    /// made yet. Such a pipeline is never made on a title thread ([`claim`],
    /// [`ready`]). One whose walkers are translated (a pipeline made before
    /// and released, another with the same shaders) is made as any other:
    /// nothing of theirs is translated again.
    fn queries_untranslated(&self) -> bool {
        let quad = self.base.is_some();
        self.walking()
            .iter()
            .filter_map(|&i| self.shaders.get(i))
            .any(|s| s.translated.get().is_none() || (quad && s.stage == "pixel" && s.quad.get().is_none()))
    }

    /// Its host pipeline with the walks kept, made at the first ask on the
    /// asking thread: its shaders' walks twins ([`twin_of`]) translated
    /// with the walks (`shader_cache::walks_form`: no `find`, no plan, the
    /// key of a run without rays), then the host pipeline made outside that,
    /// so that its stages say they bind the walks (`walks_listed`). `None`
    /// if it is left out or cannot be made so.
    fn walks(&self, frame: u64) -> Option<&HostPipeline> {
        self.walks
            .get_or_init(|| {
                if left_out(&self.shaders).is_some() {
                    return None;
                }
                let _noted = crate::stall::doing(crate::stall::Doing::PipelineMake, frame);
                // (the watchdog is fed meanwhile: [`feeder`])
                let _making = WalksNow::new();
                let began = Instant::now();
                let quad = self.base.is_some();
                let graphics = match &self.base {
                    None => self.graphics.as_deref(),
                    Some(base) => base.graphics.as_deref(),
                };
                let walking = self.walking();
                let shaders: Vec<Arc<Shader>> =
                    self.shaders.iter().enumerate().map(|(i, s)| twin_of(s, walking.contains(&i))).collect();
                for (twin, s) in shaders.iter().zip(&self.shaders) {
                    if !Arc::ptr_eq(twin, s) {
                        crate::shader_cache::walks_form(|| {
                            translate_twin(
                                quad,
                                || {
                                    let _ = twin.translated();
                                },
                                || {
                                    let _ = twin.quad_translated();
                                },
                            )
                        });
                    }
                }
                let made = HostPipeline::new(&shaders, graphics, quad);
                WALKS_FIRST.fetch_add(1, Ordering::Relaxed);
                tracing::info!(
                    shaders = ?self.shaders,
                    ms = began.elapsed().as_millis() as u64,
                    made = made.is_some(),
                    "ray tracing: dispatched with its walks until a worker has made its pipeline with the queries"
                );
                made
            })
            .as_ref()
    }

    /// What a twin of its host pipeline is made from (`super::twin`), once that is made (never the
    /// one with the walks).
    pub(super) fn twin_parts(&self) -> Option<super::twin::Parts<'_>> {
        Some(super::twin::Parts {
            shaders: &self.shaders,
            graphics: self.base.as_deref().unwrap_or(self).graphics.as_deref(),
            quad: self.base.is_some(),
            own: self.made.get()?.as_ref()?,
        })
    }

    /// Whether what a draw or dispatch with it would have written can be
    /// lost for good when it is dropped ([`wait_lasting`]): a dispatch's
    /// results are read by later passes and frames, and the title's
    /// decoration bake draws its characters' skin once, while it loads.
    fn lasting(&self) -> bool {
        self.computes()
            || self.shaders.iter().any(|s| crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str()))
    }

    /// Its shaders with the title's names for them, from their containers
    /// (diagnostics).
    #[cfg(feature = "diagnostics")]
    fn named(&self) -> String {
        let named: Vec<String> = self
            .shaders
            .iter()
            .map(|s| format!("{} {} {}", s.stage, s.hash, super::entry_name(&s.container).unwrap_or("?")))
            .collect();
        named.join(", ")
    }
}

/// What identifies a title pipeline across runs: its shaders, by stage and
/// container hash, and all its graphics state holds.
pub(crate) fn key_of<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>, graphics: Option<&GraphicsState>) -> String {
    let mut key = blake3::Hasher::new();
    for (stage, hash) in shaders {
        key.update(stage.as_bytes());
        key.update(hash.as_bytes());
    }
    key.update(graphics.map(|g| g.describe()).unwrap_or_default().as_bytes());
    key.finalize().to_hex()[..32].to_owned()
}

/// A draw or dispatch with `p` was dropped while it was being made
/// (diagnostics): its first such drop is said at once, with the shaders'
/// names; how many there were, and in which frames, when it is made. (The
/// frame lines' counts of drops by reason cover one second in five.)
#[cfg(feature = "diagnostics")]
pub(crate) fn note_dropped(p: &Pending) {
    let frame = crate::frame::current();
    let mut dropped = p.dropped.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((count, _, last)) = dropped.as_mut() {
        *count += 1;
        *last = frame;
        return;
    }
    *dropped = Some((1, frame, frame));
    drop(dropped);
    tracing::debug!(
        frame,
        lasting = p.lasting(),
        shaders = %p.named(),
        "pipeline: a draw or dispatch dropped while it is being made (the first with this pipeline)"
    );
}

/// Why a pipeline has no host pipeline (diagnostics): its shaders that do
/// not translate, else "refused" or "being made"; `None` if it has one.
#[cfg(feature = "diagnostics")]
pub(crate) fn missing(p: &Pending) -> Option<String> {
    match p.made.get() {
        Some(Some(_)) => None,
        None => Some("being made".into()),
        Some(None) => {
            let failed: Vec<String> = p
                .shaders
                .iter()
                .filter(|s| matches!(s.translated.get(), Some(None)))
                .map(|s| format!("{} {}", s.stage, s.hash))
                .collect();
            Some(if failed.is_empty() {
                format!("refused {:?}", p.shaders)
            } else {
                failed.join(" + ")
            })
        }
    }
}

static KEEP_GRAPHICS_PIPELINES: OnceLock<bool> = OnceLock::new();

// The resident gameplay run reached about 65 GiB of process private commit.
// Warn about comparable workloads at startup without imposing a hard limit.
const STARTUP_COMMIT_HEADROOM_BYTES: u64 = 64 << 30;
const LOW_COMMIT_HEADROOM_BYTES: u64 = 8 << 30;
const COMMIT_SAMPLE_INTERVAL: Duration = Duration::from_secs(30);

/// Sets the startup policy before any host pipelines are created.
pub fn configure_graphics_pipeline_residency(keep: bool) {
    if KEEP_GRAPHICS_PIPELINES.set(keep).is_ok() {
        tracing::info!(keep_graphics_pipelines = keep, "pipelines: graphics pipeline residency");
        if keep {
            if let Some(commit) = SystemCommit::sample() {
                commit.report(STARTUP_COMMIT_HEADROOM_BYTES, "startup");
            } else {
                tracing::warn!("resident graphics pipelines: could not read Windows system commit");
            }
        }
    }
}

fn keep_graphics_pipelines() -> bool {
    KEEP_GRAPHICS_PIPELINES.get().copied().unwrap_or(false)
}

/// Below this Windows commit headroom the drawn pipelines
/// (`super::created::drawn_before`) and the quad mask variants are no
/// longer kept from their making on (larpcity d241fd1).
///
/// The guard itself (this floor, the stride, [`DRAWN_COMMIT_LOW`] and
/// [`refresh_drawn_commit_guard`]) is ported from larpcity 0ef11a7
/// (GPL-3.0-or-later, gamingwithhomie), which d241fd1 builds on.
const DRAWN_LOW_COMMIT_HEADROOM_BYTES: u64 = 4 << 30;
/// Resume that retention once the headroom is back to 6 GiB or more: 2 GiB
/// above the floor, so a reading near it does not switch the pause on and
/// off every sample (larpcity/larp#2469).
const DRAWN_RESUME_COMMIT_HEADROOM_BYTES: u64 = 6 << 30;
/// The headroom is sampled again every this many pipelines kept that way.
const DRAWN_COMMIT_CHECK_STRIDE: u64 = 64;

static DRAWN_COMMIT_LOW: AtomicBool = AtomicBool::new(false);
static DRAWN_COMMIT_WARNED: AtomicBool = AtomicBool::new(false);

fn drawn_commit_headroom_low(headroom_bytes: u64) -> bool {
    headroom_bytes < DRAWN_LOW_COMMIT_HEADROOM_BYTES
}

/// The first ask of the guard ([`drawn_commit_low`]): once it has run, some
/// retention under the guard is in use, and the progress thread samples the
/// commit for it ([`commit_sample_wanted`]).
static DRAWN_GUARD_FIRST: std::sync::Once = std::sync::Once::new();

/// Whether the drawn pipelines and quad mask variants are no longer kept,
/// the headroom sampled once at the first ask.
fn drawn_commit_low() -> bool {
    DRAWN_GUARD_FIRST.call_once(refresh_drawn_commit_guard);
    DRAWN_COMMIT_LOW.load(Ordering::Relaxed)
}

/// Whether the commit guard resumes a pause and counts what the page files
/// can still grow (`LARP_COMMIT_GUARD_RESUME`, on unless `0`): read once.
/// Off, the guard is as before: one low reading pauses the retention for
/// the rest of the run, and the headroom is the commit limit now less what
/// is in use. Port of larpcity/larp#2469 (BeegSchmooze), GPL-3.0.
fn commit_guard_resumes() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = crate::cardmem::switch_on(std::env::var("LARP_COMMIT_GUARD_RESUME").ok().as_deref());
        tracing::info!(
            on,
            "pipelines: the commit guard resumes once headroom is back and counts the page files' room to grow (LARP_COMMIT_GUARD_RESUME)"
        );
        on
    });
    *ON
}

/// Whether the progress thread samples the system commit: for the
/// warnings of full graphics retention, for the guard of the drawn
/// pipelines, quad mask variants and world's load once it is in use
/// (`guarded`), and while the guard is paused (only a sample resumes it).
/// After larpcity/larp#2469 (BeegSchmooze), GPL-3.0.
fn commit_sample_wanted(keep_graphics: bool, guarded: bool, paused: bool) -> bool {
    keep_graphics || guarded || paused
}

/// Whether the drawn-pipeline retention is paused after a reading of
/// `headroom_bytes`, given whether it was (`paused`): it pauses below the
/// floor, and resumes only from [`DRAWN_RESUME_COMMIT_HEADROOM_BYTES`] up.
/// A pause used to last the rest of the run, so one low reading (a browser
/// opening, or a page file Windows had not grown yet) stopped retention for
/// the whole session. Port of larpcity/larp#2469 (BeegSchmooze), GPL-3.0.
fn drawn_commit_paused(paused: bool, headroom_bytes: u64) -> bool {
    match paused {
        true => headroom_bytes < DRAWN_RESUME_COMMIT_HEADROOM_BYTES,
        false => drawn_commit_headroom_low(headroom_bytes),
    }
}

/// Reads the system commit and pauses or resumes the drawn-pipeline and
/// quad mask variant retention ([`apply_drawn_commit_guard`]).
fn refresh_drawn_commit_guard() {
    // The old guard never looked again once paused.
    if !commit_guard_resumes() && DRAWN_COMMIT_LOW.load(Ordering::Relaxed) {
        return;
    }
    // One refresh at a time, the sample taken under the lock: two callers
    // (workers, the progress thread) could otherwise store readings of
    // different moments out of order, and an older one clear a newer pause.
    let _one = GUARD_REFRESH.lock().unwrap_or_else(|e| e.into_inner());
    let Some(commit) = SystemCommit::sample() else {
        return;
    };
    apply_drawn_commit_guard(&commit);
}

/// Serializes [`refresh_drawn_commit_guard`] and the progress thread's
/// sample (larpcity/larp#2469).
static GUARD_REFRESH: Mutex<()> = Mutex::new(());

/// The pause or resume [`drawn_commit_paused`] gives for `commit`, said in
/// the log when it changes. Called with [`GUARD_REFRESH`] held.
fn apply_drawn_commit_guard(commit: &SystemCommit) {
    let was = DRAWN_COMMIT_LOW.load(Ordering::Relaxed);
    let paused = if commit_guard_resumes() {
        drawn_commit_paused(was, commit.headroom())
    } else {
        was || drawn_commit_headroom_low(commit.headroom())
    };
    if paused == was {
        return;
    }
    DRAWN_COMMIT_LOW.store(paused, Ordering::Relaxed);
    if paused && !DRAWN_COMMIT_WARNED.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            used_mib = commit.used >> 20,
            limit_mib = commit.limit >> 20,
            page_file_can_grow_mib = commit.growable() >> 20,
            headroom_mib = commit.headroom() >> 20,
            floor_mib = DRAWN_LOW_COMMIT_HEADROOM_BYTES >> 20,
            resume_mib = DRAWN_RESUME_COMMIT_HEADROOM_BYTES >> 20,
            resumes = commit_guard_resumes(),
            "pipelines: Windows commit headroom fell below 4 GiB; pausing drawn-pipeline and quad mask variant retention to avoid OOM until it is back to 6 GiB"
        );
    } else {
        tracing::info!(
            used_mib = commit.used >> 20,
            limit_mib = commit.limit >> 20,
            page_file_can_grow_mib = commit.growable() >> 20,
            headroom_mib = commit.headroom() >> 20,
            "pipelines: drawn-pipeline and quad mask variant retention {}",
            if paused {
                "paused again (Windows commit headroom below 4 GiB)"
            } else {
                "resumed (Windows commit headroom back to 6 GiB or more)"
            }
        );
    }
}

/// Whether a quad mask variant is kept resident once made: yes, unless the
/// Windows commit headroom fell below the drawn-pipeline floor
/// ([`refresh_drawn_commit_guard`]), which pauses this retention as it does
/// the drawn pipelines'.
fn keeps_quad_variant(is_quad_variant: bool, commit_low: bool) -> bool {
    kept_under_commit_guard(is_quad_variant, commit_low)
}

/// Whether a pipeline `wanted` resident is kept: not while the Windows
/// commit headroom is below the drawn-pipeline floor
/// ([`refresh_drawn_commit_guard`]). The one guard of the quad mask variants
/// ([`keeps_quad_variant`]) and of the world's load (`LARP_KEEP_WORLD_LOAD`,
/// [`world_load_may_mark`]).
fn kept_under_commit_guard(wanted: bool, commit_low: bool) -> bool {
    wanted && !commit_low
}

struct SystemCommit {
    used: u64,
    limit: u64,
    /// The commit limit the page files can grow to: the limit and what
    /// they can still grow ([`page_file_growth`]), read at one moment.
    /// Windows extends a page file below its maximum on demand, so part of
    /// it is commit the limit does not show yet; and as a file grows, the
    /// limit takes what the growth gives up, so the sum stays what it was
    /// and an older reading of it holds against a fresh limit. The limit
    /// itself with `LARP_COMMIT_GUARD_RESUME=0`. Port of larpcity/larp#2469
    /// (BeegSchmooze), GPL-3.0.
    ceiling: u64,
}

/// One page file: its size now, the most Windows may grow it to, and the
/// free space on its volume (all bytes).
#[derive(Clone, Copy, Debug)]
struct PageFile {
    size: u64,
    most: u64,
    volume_free: u64,
}

/// How much `files` can still grow: per file, its maximum less its size
/// now, never more than its volume's free space (a volume shared by two
/// files is counted once).
fn growth_of(files: &[(PageFile, char)]) -> u64 {
    let mut per_volume: Vec<(char, u64, u64)> = Vec::new();
    for &(f, volume) in files {
        let grows = f.most.saturating_sub(f.size);
        match per_volume.iter_mut().find(|v| v.0 == volume) {
            Some(v) => v.1 = v.1.saturating_add(grows),
            None => per_volume.push((volume, grows, f.volume_free)),
        }
    }
    per_volume.iter().fold(0u64, |sum, &(_, grows, free)| sum.saturating_add(grows.min(free)))
}

/// The drive letter of a page file named as the system names it
/// (`\??\C:\pagefile.sys`).
fn page_file_volume(name: &str) -> Option<char> {
    let path = name.strip_prefix("\\??\\").unwrap_or(name);
    let mut chars = path.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic() => Some(letter.to_ascii_uppercase()),
        _ => None,
    }
}

/// [`SystemCommit::ceiling`], `limit` (read now) and [`page_file_growth`]
/// added, read at most once every [`COMMIT_SAMPLE_INTERVAL`]: the guard is
/// refreshed from pipeline workers every [`DRAWN_COMMIT_CHECK_STRIDE`]
/// pipelines kept, and the page files' query with a free-space query per
/// volume is not for every one of those. The sum, not the growth, is kept:
/// a page file that grows after the reading moves commit from the growth
/// to the limit, and a kept growth added to the fresh limit would count it
/// twice.
fn commit_ceiling_cached(limit: u64) -> u64 {
    static LAST: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
    cached(&LAST, Instant::now(), COMMIT_SAMPLE_INTERVAL, || limit.saturating_add(page_file_growth()))
}

/// The value in `cell` if it was read less than `every` before `now`, else
/// `read()`, kept with `now`. Readers that find it due at once wait on the
/// lock and take the one fresh reading.
fn cached<T: Copy>(cell: &Mutex<Option<(Instant, T)>>, now: Instant, every: Duration, read: impl FnOnce() -> T) -> T {
    let mut last = cell.lock().unwrap_or_else(|e| e.into_inner());
    match *last {
        Some((at, value)) if now.saturating_duration_since(at) < every => value,
        _ => {
            let value = read();
            *last = Some((now, value));
            value
        }
    }
}

/// How much the system's page files can still grow (`SystemPageFileInformationEx`:
/// each file's size now and maximum, a system-managed one's included),
/// capped by its volume's free space. 0 if it cannot be read: the reading
/// without it, the safe side.
fn page_file_growth() -> u64 {
    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *const u16,
    }
    #[repr(C)]
    struct PageFileInformationEx {
        next_entry_offset: u32,
        total_size: u32,
        total_in_use: u32,
        peak_usage: u32,
        page_file_name: UnicodeString,
        minimum_size: u32,
        maximum_size: u32,
    }
    const SYSTEM_PAGE_FILE_INFORMATION_EX: u32 = 144;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(class: u32, info: *mut std::ffi::c_void, length: u32, returned: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(root: *const u16, free_to_caller: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
    use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
    // SAFETY: a plain query into a local.
    let page = unsafe {
        let mut info: SYSTEM_INFO = std::mem::zeroed();
        GetSystemInfo(&mut info);
        u64::from(info.dwPageSize)
    };
    /// `STATUS_INFO_LENGTH_MISMATCH`: the buffer is too small for the list.
    const LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
    // u64s keep the entries (pointers inside) aligned. 4 KiB holds about a
    // hundred files; a longer list is asked for again in a buffer its size.
    let mut buffer = vec![0u64; 512];
    let mut returned = 0u32;
    let mut status = 0;
    for _ in 0..3 {
        // SAFETY: the buffer and its byte length describe writable memory.
        status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PAGE_FILE_INFORMATION_EX,
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 8) as u32,
                &mut returned,
            )
        };
        if status != LENGTH_MISMATCH {
            break;
        }
        let wanted = (returned as usize).div_ceil(8).max(buffer.len() * 2);
        buffer = vec![0u64; wanted];
    }
    if status < 0 || returned == 0 || page == 0 {
        tracing::debug!(
            status = format_args!("{status:#x}"),
            returned,
            "pipelines: the page files' sizes are not read; the commit guard counts no growth"
        );
        return 0;
    }
    let bytes = (returned as usize).min(buffer.len() * 8);
    let base = buffer.as_ptr().cast::<u8>();
    let mut files = Vec::new();
    let entries = entry_offsets(bytes, size_of::<PageFileInformationEx>(), |at| {
        // SAFETY: inside the buffer: `entry_offsets` asks only where a whole
        // entry fits; its first field, 8-aligned.
        unsafe { base.add(at).cast::<u32>().read() }
    });
    for at in entries {
        // SAFETY: an entry the system wrote inside the buffer, 8-aligned.
        let entry = unsafe { &*base.add(at).cast::<PageFileInformationEx>() };
        if entry.page_file_name.buffer.is_null() {
            continue;
        }
        // SAFETY: the name the system points the entry at, `length` bytes.
        let name = unsafe {
            String::from_utf16_lossy(std::slice::from_raw_parts(
                entry.page_file_name.buffer,
                usize::from(entry.page_file_name.length) / 2,
            ))
        };
        if let Some(volume) = page_file_volume(&name) {
            let root: Vec<u16> = format!("{volume}:\\").encode_utf16().chain([0]).collect();
            let mut free = 0u64;
            // SAFETY: a NUL-terminated root and a local to write.
            let known =
                unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) } != 0;
            let file = PageFile {
                size: u64::from(entry.total_size) * page,
                most: u64::from(entry.maximum_size) * page,
                volume_free: if known { free } else { 0 },
            };
            files.push((file, volume));
        } else if !UNNAMED_SAID.swap(true, Ordering::Relaxed) {
            // The system names page files `\??\X:\...`; one named another
            // way (a volume device path) has its growth not counted.
            tracing::debug!(name = %name, "pipelines: a page file named without a drive letter; its growth is not counted");
        }
    }
    growth_of(&files)
}

static UNNAMED_SAID: AtomicBool = AtomicBool::new(false);

/// Where the entries of a list the system wrote lie: `bytes` long, entries
/// of `entry` bytes, each giving (`next`, from its place) how far on the
/// next one begins (0: the last). Only entries that fit whole are given;
/// an offset that would not move past the entry (a loop or an overlap)
/// ends the walk.
fn entry_offsets(bytes: usize, entry: usize, next: impl Fn(usize) -> u32) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at.checked_add(entry).is_some_and(|end| end <= bytes) {
        out.push(at);
        let step = next(at) as usize;
        if step < entry {
            break;
        }
        at += step;
    }
    out
}

/// `LARP_FAST_COMMIT=1` (FAVELA fa-lote-forks 16/12; idea of larpcity/larp `8f9c7e96`, PR #6845,
/// gamingwithhomie and Sergey Aksenov, GPL-3.0; our own code): the system commit is read with
/// `GlobalMemoryStatusEx` (about a microsecond: the same limit, `ullTotalPageFile`, and what is
/// left of it, `ullAvailPageFile`) instead of `K32GetPerformanceInfo`, which walks every process
/// of the system (milliseconds with hundreds of them, under a lock) and is read at every 64
/// pipelines kept in the world's load; and the world's load stops reading it once its cap of
/// marks is full ([`world_load_admits`]), where the answer no longer changes. Off unless given.
fn fast_commit() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_FAST_COMMIT").is_ok_and(|v| {
            let v = v.trim();
            v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes")
        });
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_FAST_COMMIT=1: the system commit is read with GlobalMemoryStatusEx, and the world's load stops reading it once its cap is full"
            );
        }
        on
    })
}

impl SystemCommit {
    fn sample() -> Option<Self> {
        if fast_commit() {
            return Self::sample_fast();
        }
        Self::sample_by_processes()
    }

    /// [`Self::sample`] with `GlobalMemoryStatusEx` ([`fast_commit`]).
    fn sample_fast() -> Option<Self> {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: MEMORYSTATUSEX is plain data; all zero is a valid value.
        let mut mem = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..unsafe { std::mem::zeroed() } };
        // SAFETY: a MEMORYSTATUSEX with its length set.
        if unsafe { GlobalMemoryStatusEx(&mut mem) } == 0 || mem.ullTotalPageFile == 0 {
            return None;
        }
        let limit = mem.ullTotalPageFile;
        Some(Self {
            used: limit.saturating_sub(mem.ullAvailPageFile),
            limit,
            ceiling: if commit_guard_resumes() { commit_ceiling_cached(limit) } else { limit },
        })
    }

    /// [`Self::sample`] with `K32GetPerformanceInfo` (as before).
    fn sample_by_processes() -> Option<Self> {
        use windows_sys::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
        let size = size_of::<PERFORMANCE_INFORMATION>() as u32;
        let mut info = PERFORMANCE_INFORMATION {
            cb: size,
            ..Default::default()
        };
        // SAFETY: the buffer and its size describe a writable PERFORMANCE_INFORMATION.
        if unsafe { K32GetPerformanceInfo(&mut info, size) } == 0 || info.PageSize == 0 || info.CommitLimit == 0 {
            return None;
        }
        let limit = (info.CommitLimit as u64).saturating_mul(info.PageSize as u64);
        Some(Self {
            used: (info.CommitTotal as u64).saturating_mul(info.PageSize as u64),
            limit,
            ceiling: if commit_guard_resumes() { commit_ceiling_cached(limit) } else { limit },
        })
    }

    /// What the page files can still grow by, as of [`Self::ceiling`].
    fn growable(&self) -> u64 {
        self.ceiling.saturating_sub(self.limit)
    }

    /// The commit still to be had: up to the limit the page files can grow
    /// to (Windows grows them as commit nears the limit); never less than
    /// up to the limit now.
    fn headroom(&self) -> u64 {
        self.ceiling.max(self.limit).saturating_sub(self.used)
    }

    fn report(&self, threshold: u64, phase: &str) {
        let used_mib = self.used >> 20;
        let limit_mib = self.limit >> 20;
        let page_file_can_grow_mib = self.growable() >> 20;
        let headroom_mib = self.headroom() >> 20;
        if self.headroom() < threshold {
            tracing::warn!(
                phase, used_mib, limit_mib, page_file_can_grow_mib, headroom_mib,
                warning_below_mib = threshold >> 20,
                "resident graphics pipelines: Windows commit headroom is low. Close other apps, check the Windows page file, or disable pipeline retention and restart."
            );
        } else {
            tracing::info!(phase, used_mib, limit_mib, page_file_can_grow_mib, headroom_mib, "resident graphics pipelines: Windows system commit");
        }
    }
}

/// Graphics pipelines kept for draws, including those retained at warmup, compute
/// pipelines (all kept), and the graphics pipelines released as soon as
/// made because nothing had asked ([`Pending::make`]).
static KEPT_FOR_DRAWS: AtomicU64 = AtomicU64::new(0);
static KEPT_COMPUTE: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);

/// Signalled whenever a worker has made a pipeline.
static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// Waiting allowed per title frame, over all threads.
const WAIT_BUDGET: Duration = Duration::from_millis(500);

/// Pipelines queued and not made yet.
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Microseconds title threads spent in [`ready`] waiting for pipelines not
/// made yet, since the start (all threads together): the performance
/// panel's `Limit` row says "Shaders" only when draws wait, not while the
/// workers make pipelines no draw waits for (FAVELA, from the idea of
/// Androtim/MiniXS 49aed73, PR #502).
static TITLE_WAIT_US: AtomicU64 = AtomicU64::new(0);

/// [`TITLE_WAIT_US`].
pub(crate) fn title_wait_us() -> u64 {
    TITLE_WAIT_US.load(Ordering::Relaxed)
}

/// Pipelines queued and not made yet (for the frame line).
pub(crate) fn waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

/// Whether it was made as none: it cannot be made, and that is kept as the
/// answer ([`Pending::make`]).
pub(crate) fn cannot_be_made(p: &Pending) -> bool {
    matches!(p.made.get(), Some(None))
}

/// The host pipeline of `p`, one a draw can do without
/// (`super::meshlet_cut_pipeline`), if it is made; its first ask queues it
/// behind those the draws wait for. Never waits. (Of no title pipeline: none
/// of what the next start's list takes of a first ask, [`first_ask`], is
/// noted.)
pub(crate) fn if_made(p: &Arc<Pending>) -> Option<&HostPipeline> {
    if let Some(made) = p.made.get() {
        return made.as_ref();
    }
    if p.asked.load(Ordering::Relaxed) == u64::MAX
        && p.asked.compare_exchange(u64::MAX, crate::frame::current(), Ordering::Relaxed, Ordering::Relaxed).is_ok()
    {
        start(p, QUEUED);
    }
    None
}

/// The host pipeline if it is made (or is made within the frame's budget);
/// queues it on first use.
pub(crate) fn ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    if p.base.is_none()
        && let Some(made) = p.made.get()
    {
        // One kept from its making on is noted too: it keeps its place.
        if p.asked.load(Ordering::Relaxed) == u64::MAX {
            first_ask(p, crate::frame::current());
        }
        // (with `LARP_RT_WALKER_FIRST=1`, a walker whose pipeline with the
        // queries could not be made keeps its walks; otherwise, and for any
        // other, `made` as it is)
        return pick(Some(made), || walks_taken(walks_first(), || p.walker()), || p.walks(crate::frame::current()))
            .used();
    }
    let frame = crate::frame::current();
    // (Looked at before the ask is noted: a variant made comes this way too.)
    let was_made = p.made.get().is_some();
    if first_ask(p, frame) && in_play() {
        note_late_ask(p, was_made);
    }
    // (a translation of a walker's queries on this thread is counted and
    // said: never meant to be, `shader_cache::QUERIES_ON_TITLE`)
    let _title = crate::shader_cache::TitleSide::new();
    if p.made.get().is_none() {
        // A base pipeline of the title's dependent culling chain
        // (`crate::cullfirst`, `LARP_CULL_FIRST`) is never dropped on the
        // opt-in budget: the indirect draws read the counters it writes,
        // and a dropped producer leaves another frame's there (flicker).
        // It takes the default path, and waits past the frame's budget as a
        // lasting one does (larpcity/larp#6576).
        let cull_first = first_use_waits_in_full(p);
        let how = if cull_first {
            BudgetedWait::DefaultPath
        } else {
            budgeted_wait(
                p.lasting(),
                p.base.is_some(),
                // `LARP_PIPELINE_WAIT_REPEAT=1`: the budget holds for every ask
                // until the workers have made it ([`pipeline_wait_repeats`]).
                p.dropped_once.load(Ordering::Relaxed) && !pipeline_wait_repeats(),
                pipeline_wait_budget(),
                quad_variants_wait(),
            )
        };
        // A walker's queries are never translated on the title's thread
        // (they can take a minute): a worker makes them, ahead of the queue
        // and raised, and the title waits for it below, where it is never
        // claimed ([`claim`]) and nothing of the walker is translated here:
        // no frame without its rays. With `LARP_RT_WALKER_FIRST=1`
        // ([`walks_first`]) its dispatches run with its walks meanwhile
        // ([`Pending::walks`]; `made` set is the swap), or wait below if
        // those cannot be made. A quad mask variant drawn with its base
        // meanwhile is left so ([`walkers_way`]).
        if walkers_way(how, || p.queries_untranslated()) {
            start(p, REQUESTED);
            boost_maker(p);
            if walks_first() {
                match pick(p.made.get(), || true, || p.walks(frame)) {
                    Pick::Use(made) => return Some(made),
                    Pick::Nothing => return None,
                    Pick::Wait => {}
                }
            }
        }
        start(p, REQUESTED);
        let waiting_since = Instant::now();
        match how {
            BudgetedWait::SkipQuadVariant => {
                // `quad_mask` variant: `draw::State::quad_pipeline` seamlessly falls
                // back to the already-compiled `base` pipeline while workers compile
                // this variant in the background. Spend 0 ms of the frame's wait
                // budget so normal pipelines keep the full budget.
            }
            BudgetedWait::Wait(budget) => {
                wait_budgeted(p, frame, budget);
                if p.made.get().is_none() {
                    // This pipeline has now lost a draw to the budget once;
                    // the next ask waits in full (below), so an unknown
                    // one-time draw can only be lost once, never forever.
                    p.dropped_once.store(true, Ordering::Relaxed);
                }
            }
            BudgetedWait::DefaultPath => {
                if waits_for_all() {
                    wait_for(p, frame);
                } else {
                    wait(p, frame);
                    if p.made.get().is_none()
                        && (p.lasting() || cull_first)
                        && p.asked.load(Ordering::Relaxed) == frame
                    {
                        wait_lasting(p, frame);
                    }
                }
            }
        }
        TITLE_WAIT_US.fetch_add(waiting_since.elapsed().as_micros() as u64, Ordering::Relaxed);
    }
    pick(Some(p.made.get()?), || walks_taken(walks_first(), || p.walker()), || p.walks(frame)).used()
}

/// Whether `p`'s first use is never dropped on the frame's wait budget: a
/// base pipeline (not a quad mask variant, which falls back to its base) of
/// the title's dependent culling chain (`crate::cullfirst`). Derived from
/// the `Pending` itself so the test covers the decision [`ready`] makes.
/// Port of larpcity/larp#6576 (vanya890), GPL-3.0.
fn first_use_waits_in_full(p: &Pending) -> bool {
    p.base.is_none() && super::requires_cull_wait(&p.shaders)
}

/// Whether a pipeline made as none ([`pick`]) may take its walks: only with
/// `LARP_RT_WALKER_FIRST=1` (`first`, [`walks_first`]) and for a walker
/// (`walker`, asked only then). Otherwise nothing of a walker is translated
/// on the title's thread, and it has no pipeline, as before.
fn walks_taken(first: bool, walker: impl FnOnce() -> bool) -> bool {
    first && walker()
}

/// What [`ready`] hands a draw or dispatch.
#[derive(Debug, PartialEq, Eq)]
enum Pick<'a, T> {
    /// This pipeline.
    Use(&'a T),
    /// None yet: wait for it as for any.
    Wait,
    /// None: it cannot be made.
    Nothing,
}

impl<'a, T> Pick<'a, T> {
    /// The pipeline to use now, if any.
    fn used(self) -> Option<&'a T> {
        match self {
            Pick::Use(made) => Some(made),
            Pick::Wait | Pick::Nothing => None,
        }
    }
}

/// The pipeline for a draw or dispatch: `made`, the one made with the
/// queries if it is (`None`: being made; `Some(None)`: it cannot be); else,
/// for a walker (`walker`, asked only then), its walks (`walks`, asked only
/// for a walker without a pipeline made), if they can be made. A pipeline
/// without a walk has what it had before there was any of this.
fn pick<'a, T>(
    made: Option<&'a Option<T>>,
    walker: impl FnOnce() -> bool,
    walks: impl FnOnce() -> Option<&'a T>,
) -> Pick<'a, T> {
    match made {
        Some(Some(made)) => Pick::Use(made),
        Some(None) => {
            if walker() {
                walks().map_or(Pick::Nothing, Pick::Use)
            } else {
                Pick::Nothing
            }
        }
        None => {
            if walker() {
                walks().map_or(Pick::Wait, Pick::Use)
            } else {
                Pick::Wait
            }
        }
    }
}

/// Whether [`ready`] takes a walker's way for a pipeline not made yet
/// (`untranslated`: [`Pending::queries_untranslated`], asked only then):
/// any but a quad mask variant left to its base for now
/// ([`BudgetedWait::SkipQuadVariant`]), which waits for nothing and whose
/// draws take the base's pipeline (with its queries once made), as before.
fn walkers_way(wait: BudgetedWait, untranslated: impl FnOnce() -> bool) -> bool {
    wait != BudgetedWait::SkipQuadVariant && untranslated()
}

/// `LARP_RT_WALKER_FIRST=1` (off unless set; option A): the draws and
/// dispatches of a walker whose pipeline with the queries is not made yet
/// run with its walks meanwhile ([`Pending::walks`], made on the asking
/// thread in the walks form: no `find`, no plan), and take the one with the
/// queries once a worker has made it (the swap). With RT Cores the walks
/// trace nothing (nothing builds the console's structures,
/// `crate::rt::RtMode`): its rays are missing until the swap.
///
/// Off (option B, the default): they wait for the pipeline with the
/// queries, made by a worker (never claimed, [`claim`]; nothing of the
/// walker is translated on the title's thread), so no frame lacks its rays.
/// That holds the title for as long as the worker takes (up to
/// `LARP_RT_LANES_SECONDS` for a program of many walks, at once where a
/// fallback past that room is marked in the shader cache) where its
/// watchdog is fed ([`waits_for_all`]); elsewhere the waits are the
/// frame's ([`wait`], [`wait_lasting`]) and a dispatch not made by then is
/// dropped, as any: so without the heartbeat each frame spends its wait
/// budget (500 ms, all threads together) on such a walker until a worker
/// has made it, as on any compute pipeline a worker makes (slow frames for
/// up to `LARP_RT_LANES_SECONDS`, not a stuck title; before, a graphics
/// walker was made on the title's thread, holding it for that time). A
/// walker whose pipeline with the queries cannot be made has none, as
/// before.
fn walks_first() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_walks_first(std::env::var("LARP_RT_WALKER_FIRST").ok().as_deref());
        tracing::info!(
            on,
            "ray tracing: a program with a walk runs with its walks until a worker has made its queries \
             (LARP_RT_WALKER_FIRST=1); otherwise it waits for them"
        );
        on
    })
}

fn parse_walks_first(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| v.trim() == "1")
}

/// What [`Pending::walks`] translates of a walks twin, in the walks form:
/// always its own translation (`plain`; the vertex or mesh stage of a quad
/// mask variant binds it, and the variant's pixel stage made for a pipeline
/// without one is made from it, `super::quad_mask_stage`), and for a quad
/// mask variant (`quad`) its variant too (`quad_variant`; none but a pixel
/// program's). What the host pipeline asks of the twin then is made, never
/// translated outside the walks form.
fn translate_twin(quad: bool, plain: impl FnOnce(), quad_variant: impl FnOnce()) {
    plain();
    if quad {
        quad_variant();
    }
}

/// The walks twin of `s` if it walks (`walks`: where walks are ray queries,
/// [`Pending::walking`]): the same stage, hash and container, with a
/// translation of its own ([`Pending::walks`] makes it with the walks
/// kept), so that the stage of the pipeline with the walks binds what that
/// translation binds and never asks for the shader's own (its queries,
/// which a worker translates). One per shader for the run. Any other
/// shader: itself.
fn twin_of(s: &Arc<Shader>, walks: bool) -> Arc<Shader> {
    if !walks {
        return s.clone();
    }
    // (by the shader's address, the shader kept with its twin: never let go,
    // so the address names no other)
    type Twins = HashMap<usize, (Arc<Shader>, Arc<Shader>)>;
    static TWINS: Mutex<Option<Twins>> = Mutex::new(None);
    let mut twins = TWINS.lock().unwrap_or_else(|e| e.into_inner());
    twins
        .get_or_insert_with(HashMap::new)
        .entry(Arc::as_ptr(s) as usize)
        .or_insert_with(|| {
            let twin = Arc::new(Shader {
                stage: s.stage,
                hash: s.hash.clone(),
                cull: s.cull,
                container: s.container.clone(),
                translated: OnceLock::new(),
                quad: OnceLock::new(),
                unpromoted: Default::default(),
                ambient: OnceLock::new(),
            });
            (s.clone(), twin)
        })
        .1
        .clone()
}

/// Host pipelines made with the walks for a dispatch while a worker made
/// the one with the queries ([`Pending::walks`]).
static WALKS_FIRST: AtomicU64 = AtomicU64::new(0);

/// Title threads making a pipeline with the walks now ([`Pending::walks`]):
/// the watchdog is fed meanwhile ([`feeder`]).
static WALKS_NOW: AtomicU64 = AtomicU64::new(0);

/// Counted in [`WALKS_NOW`] while it lives.
struct WalksNow;

impl WalksNow {
    fn new() -> Self {
        WALKS_NOW.fetch_add(1, Ordering::Relaxed);
        feeder();
        WalksNow
    }
}

impl Drop for WalksNow {
    fn drop(&mut self) {
        WALKS_NOW.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Notes the first draw or dispatch that asks for `p`, for the next start:
/// a graphics pipeline is then kept from its making on, if it is among the
/// most used (`super::created::drawn_before`), and a quad mask variant is
/// made with its pipeline ([`listed`]). Whether this was the first.
fn first_ask(p: &Pending, frame: u64) -> bool {
    if p.asked.load(Ordering::Relaxed) != u64::MAX
        || p.asked.compare_exchange(u64::MAX, frame, Ordering::Relaxed, Ordering::Relaxed).is_err()
    {
        return false;
    }
    if let Some(base) = &p.base {
        super::created::note_quad(&base.key);
    }
    if !p.computes() {
        super::created::note_drawn(&p.key);
        // (shadows and depth: kept first with `LARP_KEEP_ORDER=1`)
        if p.graphics.as_deref().is_some_and(|g| g.targets.NumRenderTargets == 0) {
            super::created::note_drawn_depth(&p.key);
        }
    }
    true
}

/// Quad mask variants a draw first asked for in play and found made
/// ([`note_late_ask`]): none of them late, beside those that were.
static VARIANTS_READY: AtomicU64 = AtomicU64::new(0);

/// A draw asked in play for `p` for the first time: if it was not made
/// (`was_made`), why it is late, in the ledger ([`crate::prep::motivo`]).
fn note_late_ask(p: &Pending, was_made: bool) {
    if was_made && p.base.is_some() {
        VARIANTS_READY.fetch_add(1, Ordering::Relaxed);
    }
    if let Some(why) = why_late(p, was_made) {
        crate::prep::late(why, Some(&p.key));
    }
}

/// [`crate::prep::motivo`] of `p`.
fn why_late(p: &Pending, was_made: bool) -> Option<crate::prep::Tardio> {
    let warmed = p.warmed.load(Ordering::Relaxed);
    let beyond = warmed && p.base.is_none() && super::created::drawn_beyond_budget(&p.key);
    crate::prep::motivo(p.base.is_some(), was_made, warmed, beyond)
}

/// Whether a draw with `p` is left out of this frame: `p` is not made, a
/// draw with it can be lost (not [`Pending::lasting`]) and so can this one
/// (`can`, asked only then). A worker makes it then, ahead of the queue,
/// and nothing waits.
pub(crate) fn left_for_later(p: &Arc<Pending>, can: impl FnOnce() -> bool) -> bool {
    if p.made.get().is_some() || p.lasting() || p.queries_untranslated() || !can() {
        return false;
    }
    if first_ask(p, crate::frame::current()) {
        if in_play() {
            crate::prep::late(crate::prep::Tardio::MeshOmitido, Some(&p.key));
        }
        let so_far = LEFT_FOR_LATER.fetch_add(1, Ordering::Relaxed) + 1;
        if so_far == 1 || so_far.is_multiple_of(100) {
            tracing::info!(pipelines = so_far, "pipelines: mesh draws left out while a worker makes their pipeline");
        }
    }
    start(p, REQUESTED);
    p.made.get().is_none()
}

/// Pipelines a draw was left out for ([`left_for_later`]).
static LEFT_FOR_LATER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BudgetedWait {
    SkipQuadVariant,
    Wait(Duration),
    DefaultPath,
}

fn budgeted_wait(
    lasting: bool,
    is_quad_variant: bool,
    dropped_once: bool,
    budget: Option<Duration>,
    quad_waits: bool,
) -> BudgetedWait {
    match budget {
        Some(_) if !lasting && is_quad_variant => BudgetedWait::SkipQuadVariant,
        // No budget asked for: the variant is still not waited for unless
        // asked ([`quad_variants_wait`]).
        None if !lasting && is_quad_variant && !quad_waits => BudgetedWait::SkipQuadVariant,
        Some(d) if !lasting && !dropped_once => BudgetedWait::Wait(d),
        _ => BudgetedWait::DefaultPath,
    }
}

/// Whether a draw waits for its quad mask variant to be made
/// (`LARP_QUAD_VARIANT_WAIT=1`; off unless set). The title uses the mask to
/// fade objects in and out, and a variant is only made ahead when an earlier
/// run drew with it, so play keeps meeting new ones: each was compiled on
/// the title's recording thread and the frame stood for it (07/12, a first
/// run on NVIDIA: mesh pipelines made anew took 334 ms on average and up to
/// 10 s; in the five freezes watched, 0.12 to 1.7 s, a thread of the title's
/// was making one for 75 to 98 % of the time, and over five minutes 16
/// pipelines were made anew while 14 new variants were noted). Not waited
/// for, the draw runs with the title's own pipeline, whole instead of faded,
/// for the frames a worker takes.
fn quad_variants_wait() -> bool {
    static WAIT: OnceLock<bool> = OnceLock::new();
    *WAIT.get_or_init(|| {
        let wait = std::env::var("LARP_QUAD_VARIANT_WAIT").is_ok_and(|v| v.trim() == "1");
        tracing::info!(
            wait,
            "pipelines: draws wait for their quad mask variant (LARP_QUAD_VARIANT_WAIT); otherwise drawn whole while a worker makes it"
        );
        wait
    })
}

/// Whether a non-lasting graphics pipeline keeps the per-frame wait budget
/// (`LARP_PIPELINE_WAIT_MS`) at every ask until the workers have made it
/// (`LARP_PIPELINE_WAIT_REPEAT=1`, off unless set), instead of waiting in
/// full from its second ask on (the `dropped_once` guard, #335). After
/// ReLarpory 6d7e99a (GPL-3.0-or-later, benni2250), which drops the guard
/// for good: here it stays the default, because with the budget on the draws
/// with such a pipeline are left out of every frame until it is made, not
/// only of the first.
fn pipeline_wait_repeats() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_wait_repeat(std::env::var("LARP_PIPELINE_WAIT_REPEAT").ok().as_deref());
        if on {
            tracing::info!(
                "pipelines: the per-frame wait budget holds for every ask until made (LARP_PIPELINE_WAIT_REPEAT)"
            );
        }
        on
    })
}

fn parse_wait_repeat(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| v.trim() == "1")
}

fn parse_wait_budget(raw: Option<&str>) -> Option<Duration> {
    let ms = raw?.trim().parse::<u64>().ok()?;
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// Opt-in per-frame wait budget (`LARP_PIPELINE_WAIT_MS=<ms>`) for
/// non-lasting graphics pipelines. Unset or 0 keeps the default wait path.
fn pipeline_wait_budget() -> Option<Duration> {
    static BUDGET: OnceLock<Option<Duration>> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let budget = parse_wait_budget(std::env::var("LARP_PIPELINE_WAIT_MS").ok().as_deref());
        if let Some(d) = budget {
            tracing::info!(
                budget_ms = d.as_millis() as u64,
                "pipelines: graphics pipelines use opt-in per-frame wait budget (LARP_PIPELINE_WAIT_MS)"
            );
        }
        budget
    })
}

/// Whether a draw or dispatch whose pipeline is being made waits for it,
/// however long that takes: nothing is dropped for a pipeline that is
/// being made. On where the title's watchdog can be fed
/// ([`feed_watchdog_at`]: this build of the title); otherwise the frame's
/// budget ([`wait`]) and the waits past it ([`wait_lasting`]).
///
/// Two cold runs dropped the first frames of work the title
/// sets up once and then carries from frame to frame (hair strands, the
/// sky's and the lights' caches), and stayed wrong minutes after every
/// pipeline was made (hair broken, the scene darker); a warm run,
/// same build, dropped almost nothing and was right. A warm run's late
/// pipeline is rare (18 first drops in all of it) and costs one load or
/// compile (a tenth of a second mostly; graphics ones are made on the
/// waiting thread), so it is waited for too.
fn waits_for_all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = HEARTBEAT.load(Ordering::Relaxed) != 0;
        tracing::info!(
            on,
            "pipelines: draws and dispatches wait for every pipeline being made, however long (where the title's \
             watchdog is fed)"
        );
        on
    })
}

/// The title's watchdog heartbeat (0: not known for this build).
static HEARTBEAT: AtomicUsize = AtomicUsize::new(0);

/// The title's watchdog heartbeat is at `at` (`larp_loader::watchdog_heartbeat`).
pub(crate) fn feed_watchdog_at(at: usize) {
    HEARTBEAT.store(at, Ordering::Relaxed);
    feeder();
}

/// Whether the watchdog is fed for the whole run and not only while a title
/// thread waits for a pipeline: with GPU-based validation on
/// (`LARP_D3D12_GBV` with the debug layer; `crate::host`). Validation
/// patches every shader, a pipeline's first use then takes a third of a
/// second to a second with no title thread in [`wait_for`], and the
/// world's first frame outlasts the watchdog's 30 seconds (one run
/// was ended by the watchdog). A frame's time under validation
/// says nothing the watchdog should judge.
fn feeds_always() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("LARP_D3D12_DEBUG").is_some()
            && std::env::var_os("LARP_D3D12_GBV").is_some()
    })
}

/// Title threads waiting in [`wait_for`] now.
static IN_WAIT: AtomicU64 = AtomicU64::new(0);

/// A stretch of time in which title threads waited for pipelines
/// ([`wait_for`]), from the first wait to the last one's end with less
/// than a second between waits.
struct Episode {
    began: Instant,
    frame: u64,
    /// Library loads and compiles so far when it began, and those made by
    /// title threads ([`MADE_HERE`]).
    made: u64,
    here: u64,
    waits: u64,
    longest: Duration,
    /// When the last wait ended (`None` while one is under way).
    ended: Option<Instant>,
    /// When it was last said while under way ([`tell_episode`]).
    told: Option<Instant>,
}

static EPISODE: Mutex<Option<Episode>> = Mutex::new(None);

/// Library loads and compiles so far.
fn made_so_far() -> u64 {
    super::blobs::MADE.load(Ordering::Relaxed) + super::blobs::LOADED.load(Ordering::Relaxed)
}

/// Episodes under a second, and their milliseconds (said in the
/// "host pipelines: all made" line).
static SHORT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Waits for `p` until it is made: on this thread if no worker has taken
/// it, else until the worker is done. The watchdog is fed meanwhile
/// ([`feeder`]).
///
/// A compute pipeline is made here too, not put at the front of the queue
/// for a worker: in one cold run a thread that waited hid the title's next
/// dispatch, so one pipeline was made at a time (240 compute
/// pipelines, one or two in flight, 7 of the 8 workers idle). With every
/// pipeline queued at creation ([`created`]) the workers are all busy, and
/// a pipeline put at the front waited for one of them to come free; made
/// here, the title's next need is a compiler of its own beside the
/// workers. (The budgeted waits leave compute to the workers: a compile
/// can take many seconds, and those waits can end.)
fn wait_for(p: &Arc<Pending>, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait until made");
    feeder();
    if IN_WAIT.fetch_add(1, Ordering::Relaxed) == 0 {
        let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
        match episode.as_mut() {
            Some(e) => e.ended = None,
            None => {
                *episode = Some(Episode {
                    began: Instant::now(),
                    frame,
                    made: made_so_far(),
                    here: MADE_HERE.load(Ordering::Relaxed),
                    waits: 0,
                    longest: Duration::ZERO,
                    ended: None,
                    told: None,
                })
            }
        }
    }
    let started = Instant::now();
    let here = claim(p);
    if here {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineMake, frame);
        make_here(p);
    } else {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineWait, frame);
        // A worker took it ([`claim`] saw it taken, and [`Queue::pop`] set
        // its maker under the same lock): it runs below normal, this thread
        // does not, so it is raised for as long as it makes it.
        let _waiting = super::bgcores::Waiting::new(let_workers_go);
        boost_maker(p);
        let (lock, done) = &DONE;
        let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut said = Duration::from_secs(60);
        while p.made.get().is_none() {
            held = done.wait_timeout(held, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
            if started.elapsed() >= said {
                said *= 2;
                tracing::warn!(
                    s = started.elapsed().as_secs(),
                    being_made = waiting(),
                    shaders = ?p.shaders,
                    "pipeline: a draw or dispatch is still waiting for it"
                );
            }
        }
    }
    let waited = started.elapsed();
    if long_in_play(waited, HOLD.load(Ordering::Relaxed)) {
        crate::prep::late(crate::prep::Tardio::Espera250, None);
        // Said for the first 16 and then at each power of two: which pipeline
        // a frame of the world stood for, and whether this thread made it.
        static SAID: AtomicU64 = AtomicU64::new(0);
        let nth = SAID.fetch_add(1, Ordering::Relaxed) + 1;
        if nth <= 16 || nth.is_power_of_two() {
            tracing::info!(
                ms = waited.as_millis() as u64,
                made_by_this_thread = here,
                compute = p.computes(),
                lasting = p.lasting(),
                shaders = ?p.shaders,
                nth,
                "pipeline: a draw or dispatch waited for its pipeline in play"
            );
        }
    }
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = episode.as_mut() {
        e.waits += 1;
        e.longest = e.longest.max(waited);
        if IN_WAIT.fetch_sub(1, Ordering::Relaxed) == 1 {
            e.ended = Some(Instant::now());
        }
    } else {
        IN_WAIT.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A wait for a pipeline long enough to be seen as a hitch.
const LONG_WAIT: Duration = Duration::from_millis(250);

/// Whether a wait of `waited` is said in the log ([`wait_for`]): a long one
/// once the title has its input (while it is held at its menu every draw
/// waits for the pipelines being made, and the count across the top says so).
fn long_in_play(waited: Duration, holding: bool) -> bool {
    !holding && waited >= LONG_WAIT
}

/// Ends the episode if no wait is under way and the last ended a second
/// ago or more: said in a line if it took a second or more.
fn end_episode() {
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_ref() else { return };
    let Some(ended) = e.ended else { return };
    if IN_WAIT.load(Ordering::Relaxed) != 0 || ended.elapsed() < Duration::from_secs(1) {
        return;
    }
    let took = ended.duration_since(e.began);
    if took >= Duration::from_secs(1) {
        tracing::debug!(
            frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
            first_frame = e.frame,
            s = format_args!("{:.1}", took.as_secs_f64()),
            pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
            waits = e.waits,
            longest_s = format_args!("{:.1}", e.longest.as_secs_f64()),
            still_being_made = waiting(),
            "pipelines: title threads waited for pipelines being made"
        );
    } else {
        SHORT[0].fetch_add(1, Ordering::Relaxed);
        SHORT[1].fetch_add(took.as_millis() as u64, Ordering::Relaxed);
    }
    *episode = None;
}

/// Says an episode under way every 30 s (its end is said by
/// [`end_episode`]; in one run it never ended, and no single wait reached
/// the minute that [`wait_for`] warns at): how long so far, the pipelines
/// made meanwhile (by anyone: loaded or compiled), and who is making what.
fn tell_episode() {
    const EVERY: Duration = Duration::from_secs(30);
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_mut() else { return };
    if e.told.unwrap_or(e.began).elapsed() < EVERY {
        return;
    }
    e.told = Some(Instant::now());
    let workers = WORKERS.load(Ordering::Relaxed);
    let busy = BUSY.load(Ordering::Relaxed);
    tracing::debug!(
        s = e.began.elapsed().as_secs(),
        first_frame = e.frame,
        frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
        pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
        made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
        waits_ended = e.waits,
        title_threads_waiting = IN_WAIT.load(Ordering::Relaxed),
        title_threads_making = HERE_NOW.load(Ordering::Relaxed),
        workers_making = busy,
        workers_parked = PARKED.load(Ordering::Relaxed),
        workers_idle = workers.saturating_sub(busy + PARKED.load(Ordering::Relaxed)),
        being_made = waiting(),
        "pipelines: title threads are waiting for pipelines being made (every 30 s while it lasts)"
    );
}

/// Starts, once, the thread that feeds the title's watchdog twice a second
/// while pipelines are queued or being made ([`WAITING`]) or a title thread
/// waits for one, or all the time ([`feeds_always`]) (its heartbeat changes,
/// as when the title advances: the watchdog ends the title after 30 seconds
/// without a change), and ends the wait episodes ([`end_episode`]).
///
/// While the queue is not empty, and not only while a title thread waits
/// in here: at its start the title maps its memory pool for some hundred
/// frames' worth of time without ending a frame, in no call of ours, and
/// that stretch grows with what the workers compile beside it (2.3 s with
/// every pipeline loaded from its blob in one run; with the blobs refused
/// and compiled anew, 88 s in another, and three more were ended by
/// the watchdog 30 s into it with no wait of ours under way).
fn feeder() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("larp-watchdog-feed".into()).spawn(|| {
            let mut fed = false;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let at = HEARTBEAT.load(Ordering::Relaxed);
                if at != 0
                    && (WAITING.load(Ordering::Relaxed) != 0
                        || IN_WAIT.load(Ordering::Relaxed) != 0
                        || WALKS_NOW.load(Ordering::Relaxed) != 0
                        || AT_PHASES.load(Ordering::Relaxed)
                        || feeds_always())
                {
                    // SAFETY: the heartbeat of this build of the title
                    // (`larp_loader::watchdog_heartbeat`), an aligned
                    // 8-byte value in its mapped data; the title only
                    // stores times there and compares them.
                    unsafe { (*(at as *const AtomicU64)).fetch_add(1, Ordering::Relaxed) };
                    FEEDS.fetch_add(1, Ordering::Relaxed);
                    if !fed {
                        fed = true;
                        if feeds_always() {
                            tracing::info!("title's watchdog: fed for the whole run (GPU-based validation is on)");
                        } else {
                            tracing::info!("title's watchdog: fed while pipelines are being made");
                        }
                    }
                }
                end_episode();
                tell_episode();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "title's watchdog: no thread to feed it");
        }
    });
}

/// Times the watchdog was fed ([`feeder`]).
static FEEDS: AtomicU64 = AtomicU64::new(0);

/// The waits past the frame's budget ([`wait_lasting`]) go only to work
/// the title asks for once (as first made they did not):
///
/// - Only in the frame a pipeline is first asked for. A program the title
///   runs every frame asks again in the next one and loses one frame's
///   output; one it runs once has no next frame. At world entry in one cold run
///   753 pipelines' lasting work and 562 others
///   were dropped in one frame; "made after drops" showed most of them
///   running every frame (CS_ComputeImposterTransform: 16,294 dispatches
///   dropped over 54 frames), and 15 of the 17 waits were lost, at
///   4 s a frame, until the 60 s the run had were gone.
/// - The pipeline waited for goes to the front of the queue: it waited
///   behind the 1,145 asked for before it, which a 4 s wait cannot outlast.
/// - In place of 60 s per run: waits bank a quarter of the time that
///   passes, up to this, so later once-work (a character baked as it
///   streams in) still finds some, and frames are held for no more than a
///   quarter of any long stretch.
const LASTING_BANK: Duration = Duration::from_secs(8);

/// Puts `p`, asked for and not taken by a worker yet, at the front of the queue.
fn bump(p: &Arc<Pending>) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if p.queue_state.load(Ordering::Relaxed) == REQUESTED {
        // The entry further back is passed over once a worker has taken it.
        queue.requested.push_front(p.clone());
    }
}

/// A draw or dispatch keeps what it would write when its pipeline is still
/// being made:
///
/// - A graphics pipeline no worker has taken yet is made by the title's
///   thread that waits for it, within the frame's wait ([`wait`]), not
///   behind the queued ones. In one run the workers were
///   at the compute programs a change had made new (1,757 queued), and the
///   decoration bake's first draw (`PS_BakeDecorations`) waited
///   its 500 ms for one of them to come free and was dropped: its pipeline
///   was made 0.8 s after its first bind, the driver's part in 11 ms.
///   Graphics pipelines took a driver at most 2.1 s in those runs
///   (90% under 0.45 s); compute pipelines up to 14 s (90% under 2.6 s),
///   and are left to the workers.
/// - A draw or dispatch whose loss lasts ([`Pending::lasting`]) waits on
///   past the frame's wait ([`wait_lasting`]).
///
/// Takes `p` from the queue for the calling thread to make, if it is queued
/// and no worker has taken it ([`Queue::pop`] passes it over then); whether
/// it did.
fn claim(p: &Pending) -> bool {
    // A walker's queries are a worker's to translate, never a title
    // thread's ([`ready`]): it is waited for. (Looked at before the lock:
    // the first look parses its containers.)
    if p.queries_untranslated() {
        return false;
    }
    let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let state = p.queue_state.load(Ordering::Relaxed);
    if state != QUEUED && state != REQUESTED {
        return false;
    }
    p.queue_state.store(MAKING, Ordering::Relaxed);
    TAKEN.fetch_add(1, Ordering::Relaxed);
    true
}

/// Makes `p` on this thread ([`claim`]ed): counted as a worker counts it,
/// and the last one made says the queue ran out as a worker would (in one run
/// title threads made the last ones of world entry, and the "all
/// made" line after it never came).
fn make_here(p: &Pending) {
    // (It may wait for a shader a worker translates: that one on any core.)
    let _waiting = super::bgcores::Waiting::new(let_workers_go);
    HERE_NOW.fetch_add(1, Ordering::Relaxed);
    // (a panic is caught: [`HERE_NOW`] comes down whatever happens)
    let ns = make_caught(p, "a title thread");
    HERE_NOW.fetch_sub(1, Ordering::Relaxed);
    MADE_HERE.fetch_add(1, Ordering::Relaxed);
    finished(p, ns);
}

/// Pipelines made by the title's threads that waited for them ([`claim`]).
static MADE_HERE: AtomicU64 = AtomicU64::new(0);
/// Title threads making a pipeline now ([`make_here`]), workers making one
/// now, and workers started ([`workers`]).
static HERE_NOW: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
static WORKERS: AtomicU64 = AtomicU64::new(0);

/// Pipelines being made now, by workers and by title threads.
pub(crate) fn making_now() -> u64 {
    BUSY.load(Ordering::Relaxed) + HERE_NOW.load(Ordering::Relaxed)
}

/// What all of a frame's waits past its budget may take ([`wait_lasting`]).
const LASTING_FRAME: Duration = Duration::from_secs(4);

/// Waits on for `p` after the frame's budget ([`wait`]) when what its draw
/// or dispatch writes would be lost for good: up to [`LASTING_FRAME`] for
/// all of a frame's such waits together, and what is banked
/// ([`LASTING_BANK`]), so no frame is held anywhere near the title's watchdog (about 30 s
/// without its main thread advancing, `larp-loader` `hooks`). A compute
/// pipeline is waited for, not made here: one can take a driver many
/// seconds, and a wait can end.
fn wait_lasting(p: &Arc<Pending>, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait past the frame's budget");
    /// The frame `frame_spent` is of; what was taken of it; what is
    /// banked ([`LASTING_BANK`]) and when that was last counted.
    struct Spent {
        frame: u64,
        frame_spent: Duration,
        bank: Option<(Duration, Instant)>,
    }
    static SPENT: Mutex<Spent> = Mutex::new(Spent {
        frame: u64::MAX,
        frame_spent: Duration::ZERO,
        bank: None,
    });
    let left = {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame != frame {
            (spent.frame, spent.frame_spent) = (frame, Duration::ZERO);
        }
        let now = Instant::now();
        let (banked, at) = spent.bank.unwrap_or((LASTING_BANK, now));
        let room = (banked + now.duration_since(at) / 4).min(LASTING_BANK);
        spent.bank = Some((room, now));
        let left = LASTING_FRAME.saturating_sub(spent.frame_spent).min(room);
        spent.frame_spent += left;
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = banked.saturating_sub(left);
        }
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    if !p.computes() && claim(p) {
        make_here(p);
    } else {
        bump(p);
        until_made(p, left);
    }
    let waited = started.elapsed().min(left);
    {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame == frame {
            spent.frame_spent = spent.frame_spent.saturating_sub(left - waited);
        }
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = (*banked + (left - waited)).min(LASTING_BANK);
        }
    }
    let kept = p.made.get().is_some();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::debug!(
            frame,
            ms = waited.as_millis() as u64,
            kept,
            "pipeline: a draw or dispatch whose loss would last waited for it past the frame's budget (the first)"
        );
    });
    KEPT[usize::from(!kept)].fetch_add(1, Ordering::Relaxed);
    KEPT_MS.fetch_add(waited.as_millis() as u64, Ordering::Relaxed);
}

/// Waits past the frames' budgets ([`wait_lasting`]) that ended with the
/// pipeline made, and those that did not; and their milliseconds.
static KEPT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static KEPT_MS: AtomicU64 = AtomicU64::new(0);

/// Waits until `p` is made or `left` has passed. At each wake the worker
/// making it, once one has taken it, is raised to normal priority
/// ([`boost_maker`]), outside `DONE`'s lock; `made` is looked at under the
/// lock before each wait, and set before the lock is taken to notify, so no
/// notification is missed. A pipeline still queued when the wait begins has
/// no maker to raise, and the next wake may be its own completion: the
/// worker that takes it raises itself then, the ask being made before
/// ([`boost_on_pop`]).
fn until_made(p: &Pending, left: Duration) {
    let started = Instant::now();
    let _waiting = super::bgcores::Waiting::new(let_workers_go);
    let (lock, done) = &DONE;
    loop {
        boost_maker(p);
        let held = lock.lock().unwrap_or_else(|e| e.into_inner());
        if p.made.get().is_some() {
            break;
        }
        let rest = left.saturating_sub(started.elapsed());
        if rest.is_zero() {
            break;
        }
        let _ = done.wait_timeout(held, rest).unwrap_or_else(|e| e.into_inner());
    }
}

/// The key of the quad mask variant of the pipeline with `key`.
fn quad_key(key: &str) -> String {
    blake3::hash(format!("{key} quad mask").as_bytes()).to_hex()[..32].to_owned()
}

/// The key of the variant that draws meshlets in pieces of the pipeline
/// with `key`.
fn cut_key(key: &str) -> String {
    blake3::hash(format!("{key} meshlet cut").as_bytes()).to_hex()[..32].to_owned()
}

/// Title pipelines by key: the title's creation of one the list named
/// gets the one queued or made already, and so does a second creation of
/// the same.
static SHARED: Mutex<Option<HashMap<String, Arc<Pending>>>> = Mutex::new(None);

/// The one pipeline with `p`'s key.
pub(crate) fn shared(p: Pending) -> Arc<Pending> {
    shared_new(p).0
}

/// [`shared`], and whether the key was new.
fn shared_new(p: Pending) -> (Arc<Pending>, bool) {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    let map = shared.get_or_insert_with(HashMap::new);
    if let Some(known) = map.get(&p.key) {
        return (known.clone(), false);
    }
    let p = Arc::new(p);
    map.insert(p.key.clone(), p.clone());
    (p, true)
}

/// Hands `p` to the workers unless it is queued or made, or one of its
/// shaders is skipped (`LARP_SKIP_PIPELINES`).
fn queue(p: &Arc<Pending>) {
    // One made and released already has its blob: its first draw makes it,
    // unless the title created it during its world's load: a blob on disk
    // is not a live pipeline, so that one is made and kept now.
    if queue_skips_warmed(p.warmed.load(Ordering::Relaxed), p.world.load(Ordering::Relaxed)) {
        return;
    }
    if super::skipped_shader(&p.shaders).is_none() && !p.shaders.is_empty() {
        start(p, QUEUED);
    }
}

/// Whether [`queue`] leaves a pipeline to its first draw: one warmed from
/// its blob and released, unless it is kept for the world's load.
fn queue_skips_warmed(warmed: bool, world: bool) -> bool {
    warmed && !world
}

// Synthetic catalog registrations have no device or shader replacement
// service. Keep the real registration path but do not spawn GPU workers
// which would consume the pending catalog and change unrelated test counts.
#[cfg(test)]
thread_local! {
    static CATALOG_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(super) fn catalog_only<T>(register: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            CATALOG_ONLY.set(self.0);
        }
    }
    let _reset = Reset(CATALOG_ONLY.replace(true));
    register()
}

/// At the title's creation of a pipeline: the one with its key, queued for
/// the workers. The first creation starts the listed ones ([`listed`]).
pub(crate) fn created(p: Pending) -> Arc<Pending> {
    #[cfg(test)]
    if CATALOG_ONLY.get() {
        return Arc::new(p);
    }
    static LISTED: std::sync::Once = std::sync::Once::new();
    LISTED.call_once(listed);
    CREATED[usize::from(p.computes())].fetch_add(1, Ordering::Relaxed);
    let (p, new) = shared_new(p);
    if new && PHASES_DONE.load(Ordering::Relaxed) {
        crate::prep::late(crate::prep::Tardio::CriacaoNova, Some(&p.key));
    }
    // The world's load (after the menu's hold, before the render phases):
    // kept once made (`LARP_KEEP_WORLD_LOAD=1`, opt-in). Otherwise these
    // are made and let go with nothing asking, and the world's first frames
    // make them again at their draws (139 in the first second of one run, a
    // 1.6 s frame).
    if keep_world_load()
        && !p.computes()
        && in_world_load(
            PHASES_HOOKED.load(Ordering::Relaxed),
            HOLD.load(Ordering::Relaxed),
            PHASES_DONE.load(Ordering::Relaxed),
            HOLD_ENDED_MS.load(Ordering::Relaxed),
            crate::host::now_ms(),
        )
        && world_load_admits(&p)
    {
        p.world.store(true, Ordering::Relaxed);
    }
    queue(&p);
    // `LARP_QUAD_PREWARM`: a creation before the render phases (the menu's
    // set, the world's load) has its quad mask variant queued with it, so
    // that the hold and the load make both, and keep it (`keeps_quad_variant`,
    // under the commit guard). Without it, on a start with no list of
    // variants (a new install) each variant's first draw finds none: drawn
    // whole with its base pipeline until the workers have made it
    // (`BudgetedWait::SkipQuadVariant`, the dithered fade-in flickering), or
    // made on the draw thread with `LARP_QUAD_VARIANT_WAIT=1`. `shared` and
    // the queue hand back the one already queued or made, so a variant is
    // never queued twice.
    if quad_prewarm() == QuadPrewarm::All
        && !PHASES_DONE.load(Ordering::Relaxed)
        && let Some(g) = p.graphics.as_deref()
        && g.takes_quad_mask()
    {
        let q = shared(Pending::quad_of(&p));
        if q.made.get().is_none() {
            queue(&q);
            QUAD_AT_CREATION.fetch_add(1, Ordering::Relaxed);
        }
    }
    p
}

// The world's load (`LARP_KEEP_WORLD_LOAD`): ported from larpcity
// e18ef2a (GPL-3.0-or-later, morphberry).
/// Pipelines made and kept because the title created them during its
/// world's load ([`Pending::world`]).
static WORLD_LOAD_KEPT: AtomicU64 = AtomicU64::new(0);

// The cap's tiers and the place taken at once: port of larpcity/larp #6458
// (41ad4993, aptenstudio), GPL-3.0, without its change of the default.
// FAVELA: the switch stays opt-in (`1`), and past the floor only with the
// driver's shader memory at 1 GiB or more: every pipeline kept holds its
// program there beside the drawn ones (`LARP_KEEP_DRAWN`, 2,500 at the
// default 512 MiB), and a full one removes the device, which the commit
// headroom does not see. Upstream measured nothing to gain with a full draw
// history, which this tree keeps by default.

/// The fewest creations the world's load marks to keep, and the most when
/// the Windows commit headroom is under every one of [`WORLD_LOAD_TIERS`] or
/// unknown, or the driver's shader memory is under 1 GiB or unknown: the
/// world's first second made 139 at their draws in one run, so this covers
/// the entry burst while bounding what an 8-12 GB card or a 16-32 GB PC
/// holds extra.
const WORLD_LOAD_FLOOR: usize = 256;

/// The larger caps, the highest first: from this much Windows commit
/// headroom (bytes), at most this many creations.
const WORLD_LOAD_TIERS: [(u64, usize); 2] = [(16 << 30, 1024), (8 << 30, 512)];

/// The least driver shader memory (MiB, `larp nv-profile`) for a cap past
/// [`WORLD_LOAD_FLOOR`].
const WORLD_LOAD_TIER_HEAP_MB: u32 = 1024;

/// The most creations the world's load marks to keep, for the Windows commit
/// headroom when the menu's hold ended and the driver's shader memory: the
/// cap of the first of [`WORLD_LOAD_TIERS`] the headroom reaches, with 1 GiB
/// of shader memory or more; else (or either unread) [`WORLD_LOAD_FLOOR`].
fn world_load_cap(headroom_bytes: Option<u64>, shader_heap_mb: Option<u32>) -> usize {
    if shader_heap_mb.is_none_or(|mb| mb < WORLD_LOAD_TIER_HEAP_MB) {
        return WORLD_LOAD_FLOOR;
    }
    headroom_bytes
        .and_then(|headroom| WORLD_LOAD_TIERS.iter().find(|(from, _)| headroom >= *from))
        .map_or(WORLD_LOAD_FLOOR, |(_, cap)| *cap)
}

/// [`world_load_cap`] as read when the hold ended ([`note_hold_ended`]); the
/// floor until then, so a creation that sees the window open before it sees
/// this store is bounded by the floor.
static WORLD_LOAD_CAP: AtomicUsize = AtomicUsize::new(WORLD_LOAD_FLOOR);

/// Creations the world's load has marked ([`world_load_admits`]).
static WORLD_LOAD_MARKED: AtomicU64 = AtomicU64::new(0);

/// Whether one more creation in the world's load may be marked to keep: not
/// past [`WORLD_LOAD_CAP`], and not once Windows commit headroom is low (the
/// same 4 GiB floor that pauses drawn-pipeline retention).
fn world_load_admits(p: &Pending) -> bool {
    if p.world.load(Ordering::Relaxed) {
        return true;
    }
    let cap = WORLD_LOAD_CAP.load(Ordering::Relaxed);
    let marked = WORLD_LOAD_MARKED.load(Ordering::Relaxed);
    // `LARP_FAST_COMMIT=1`: with the cap full the answer is no whatever the commit says
    // ([`world_load_may_mark`]): it is not read again for it.
    if fast_commit() && !under_world_load_cap(marked, cap) {
        return false;
    }
    // Not while paused: no mark is made then, so `marked` stays where it is
    // and every creation would sample the commit again; the progress
    // thread resumes the guard (larpcity/larp#2469).
    if marked.is_multiple_of(DRAWN_COMMIT_CHECK_STRIDE) && !DRAWN_COMMIT_LOW.load(Ordering::Relaxed) {
        refresh_drawn_commit_guard();
    }
    if !world_load_may_mark(marked, cap, DRAWN_COMMIT_LOW.load(Ordering::Relaxed)) {
        return false;
    }
    take_world_load_place(&WORLD_LOAD_MARKED, cap)
}

/// Counts one more creation in `marked` if that leaves it within `cap`,
/// and says whether it did. Threads that ask at once for the last place
/// get it once: the count never passes the cap, so the end-of-load line's
/// `world_load_marked` is the number marked.
fn take_world_load_place(marked: &AtomicU64, cap: usize) -> bool {
    marked
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| under_world_load_cap(n, cap).then_some(n + 1))
        .is_ok()
}

/// [`world_load_admits`] for `marked` creations so far, the cap and the
/// commit guard.
fn world_load_may_mark(marked: u64, cap: usize, commit_low: bool) -> bool {
    kept_under_commit_guard(under_world_load_cap(marked, cap), commit_low)
}

/// Whether `marked` creations so far leave room for one more under `cap`.
fn under_world_load_cap(marked: u64, cap: usize) -> bool {
    usize::try_from(marked).is_ok_and(|marked| marked < cap)
}

/// Whether `LARP_KEEP_WORLD_LOAD` keeps the pipelines made for the world's
/// load: opt-in, only when it is `1`.
fn parse_keep_world_load(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

fn keep_world_load() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_keep_world_load(std::env::var("LARP_KEEP_WORLD_LOAD").ok().as_deref()))
}

/// The detour of the title's render-phase build is placed
/// ([`render_phases_hooked`]): only then does [`wait_until_all_made`] run,
/// so only then can [`PHASES_DONE`] close the world-load window.
static PHASES_HOOKED: AtomicBool = AtomicBool::new(false);

/// When (host ms) the menu's hold ended; 0 while it has not.
static HOLD_ENDED_MS: AtomicU64 = AtomicU64::new(0);

/// The longest the world-load window stays open after the hold, in case the
/// render phases are never built (a title left at its menu).
const WORLD_LOAD_WINDOW_MS: u64 = 600_000;

/// The menu's hold ended: sets the world load's cap for the commit headroom
/// and the shader memory now ([`world_load_cap`]) and opens the world-load
/// window ([`in_world_load`]). Neither unless `LARP_KEEP_WORLD_LOAD=1`.
fn note_hold_ended() {
    if keep_world_load() {
        let heap_mb = super::created::shader_heap_mb().flatten();
        let cap = world_load_cap(SystemCommit::sample().map(|c| c.headroom()), heap_mb);
        WORLD_LOAD_CAP.store(cap, Ordering::Relaxed);
        HOLD_ENDED_MS.store(crate::host::now_ms().max(1), Ordering::Relaxed);
    }
}

/// Called when the detour of the title's render-phase build is placed.
pub(crate) fn render_phases_hooked() {
    PHASES_HOOKED.store(true, Ordering::Relaxed);
}

/// Whether a creation now falls in the world's load: the render-phase
/// detour is placed, the hold is over, the phases are not built yet, and
/// the hold ended less than [`WORLD_LOAD_WINDOW_MS`] ago. Without the
/// detour nothing would close the window, so it never opens.
fn in_world_load(hooked: bool, hold: bool, phases_done: bool, hold_ended_ms: u64, now_ms: u64) -> bool {
    hooked && !hold && !phases_done && hold_ended_ms != 0 && now_ms.saturating_sub(hold_ended_ms) < WORLD_LOAD_WINDOW_MS
}

/// Queues every pipeline the list of earlier runs names
/// (`super::created`), on a thread of its own, and starts the progress
/// ([`progress`]). The title creates its first pipelines in its first
/// seconds, before its menu; from then the workers have the whole set, the
/// second batch included, which the title itself creates only when its
/// world loads.
///
/// Prewarm quad mask variants ([`Pending::quad_of`]) only for pipeline
/// keys a previous draw requested. Many pipelines share render targets
/// with fading draws but never use the mask. A first request for a new
/// variant is handled by [`ready`], including its usual cache lookup.
/// `LARP_QUAD_PREWARM=1` ([`quad_prewarm`]) adds the variant of every
/// pipeline that can take the mask; `LARP_QUAD_PREWARM=targets` that of
/// every one that can and draws to a target set one of those draws did
/// ([`GraphicsState::target_set`]), for its blob only (`Pending::guessed`).
fn listed() {
    // `LARP_DXCACHE_WARM` (off by default): on a thread of its own.
    crate::dxcachewarm::start();
    HOLD.store(true, Ordering::Relaxed);
    part_counts_begin();
    let spawned = std::thread::Builder::new().name("larp-pipelines-listed".into()).spawn(|| {
        let began = Instant::now();
        let bytes = super::created::container_bytes();
        let mut stored = super::created::ListedShaders::new(&bytes);
        let with_variant = super::created::quads();
        let prewarm = quad_prewarm();
        let [mut queued, mut variants, mut without_shader] = [0u64; 3];
        // `LARP_QUAD_PREWARM=targets`: the target sets of those with a
        // variant, and every other one that can take the mask.
        let mut target_sets = HashSet::new();
        let mut may_fade = Vec::new();
        super::created::visit_list(|listed| {
            let shaders: Option<Vec<Arc<Shader>>> = listed
                .shaders
                .iter()
                .map(|(stage, hash)| stored.resolve(stage, hash))
                .collect();
            let Some(shaders) = shaders else {
                without_shader += 1;
                return;
            };
            let p = shared(Pending::new(shaders, listed.graphics()));
            queue(&p);
            queued += 1;
            // `LARP_QUAD_PREWARM=1`: also every pipeline that can take the
            // quad sample mask (the title's dithered fade-in), not only those
            // an earlier run's draw asked a variant of. Guessing is why it is
            // opt-in: guessed variants caused real creations on warm starts.
            // `takes_quad_mask` keeps the guess to pipelines that can take
            // the mask at all.
            if let Some(g) = p.graphics.as_deref() {
                if with_variant.contains(p.key()) || (prewarm == QuadPrewarm::All && g.takes_quad_mask()) {
                    queue(&shared(Pending::quad_of(&p)));
                    variants += 1;
                    if prewarm == QuadPrewarm::Targets {
                        target_sets.insert(g.target_set());
                    }
                } else if prewarm == QuadPrewarm::Targets && g.takes_quad_mask() {
                    may_fade.push(p.clone());
                }
            }
        });
        let guessed = guess_quad_variants(&target_sets, may_fade);
        if prewarm == QuadPrewarm::Targets {
            tracing::info!(
                target_sets = target_sets.len(),
                guessed,
                "pipelines (LARP_QUAD_PREWARM=targets): quad mask variants of those drawing to a target set a variant \
                 was drawn with are made for their blobs"
            );
        }
        tracing::info!(
            listed = queued + without_shader,
            queued,
            quad_mask_variants = variants,
            without_a_stored_shader = without_shader,
            ms = began.elapsed().as_millis() as u64,
            "pipelines: those of the title's creations in earlier runs are queued"
        );
        // FAVELA: no list is the first opening of this cache, whose load has two parts (`crate::splash`).
        crate::splash::listed(queued + without_shader);
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread to queue the listed ones");
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    }
    progress();
}

/// `LARP_QUAD_PREWARM=1`: [`listed`] and [`created`] also prewarm the quad
/// mask variant of every pipeline that can take the mask
/// (`GraphicsState::takes_quad_mask`), not only those a draw asked for in an
/// earlier run. Opt-in: upstream's #109 narrowed the startup prewarm to
/// previously used variants because guessing caused real creations on warm
/// starts. Since v1.2.1 every quad mask variant made is kept resident while
/// the commit headroom holds (`keeps_quad_variant`), so the guessed ones cost
/// memory too; the drawn-pipeline commit guard pauses that.
fn quad_prewarm() -> QuadPrewarm {
    static ON: OnceLock<QuadPrewarm> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_quad_prewarm(std::env::var("LARP_QUAD_PREWARM").ok().as_deref());
        match on {
            QuadPrewarm::All => tracing::info!(
                "pipelines (LARP_QUAD_PREWARM): quad mask variants of every depth-tested triangle pipeline are prewarmed"
            ),
            QuadPrewarm::Targets => tracing::info!(
                "pipelines (LARP_QUAD_PREWARM=targets): quad mask variants of the listed pipelines that draw to a \
                 target set a variant was drawn with are made for their blobs"
            ),
            QuadPrewarm::Off => {}
        }
        on
    })
}

/// Which quad mask variants [`listed`] queues beside those earlier runs drew
/// with (`LARP_QUAD_PREWARM`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuadPrewarm {
    /// None.
    Off,
    /// `1`: that of every pipeline that can take the mask, kept once made.
    All,
    /// `targets`: that of every one that can and draws to a target set a
    /// variant was drawn with, made for its blob and released. After
    /// skuza-oss/vodka's `listed` (GPL-3.0), which queues the variant of
    /// each listed pipeline drawing to such a set: there, 382 of the 451
    /// pipelines with a variant drew to the two six-target sets of the
    /// title's G-buffer, which 6,924 listed creations draw to. A variant's
    /// first draw then loads its blob (80 ms on average) instead of
    /// compiling it anew (334 ms on average, up to 10 s), the frames it is
    /// drawn without ([`crate::draw`], `LARP_QUAD_CUT`).
    Targets,
}

/// The value of `LARP_QUAD_PREWARM`: `1` or `targets`; anything else off.
fn parse_quad_prewarm(value: Option<&str>) -> QuadPrewarm {
    match value.map(str::trim) {
        Some("1") => QuadPrewarm::All,
        Some(v) if v.eq_ignore_ascii_case("targets") => QuadPrewarm::Targets,
        _ => QuadPrewarm::Off,
    }
}

/// `LARP_QUAD_PREWARM=targets`: queues the quad mask variant of each of
/// `may_fade` that draws to one of `target_sets`, on a guess
/// ([`Pending::guessed`]: made for its blob, then released unless a draw
/// asked for it meanwhile). How many were queued.
fn guess_quad_variants(target_sets: &HashSet<super::host::TargetSet>, may_fade: Vec<Arc<Pending>>) -> u64 {
    let mut guessed = 0;
    for p in may_fade {
        if !p.graphics.as_deref().is_some_and(|g| target_sets.contains(&g.target_set())) {
            continue;
        }
        let q = shared(Pending::quad_of(&p));
        if q.made.get().is_none() && q.asked.load(Ordering::Relaxed) == u64::MAX {
            q.guessed.store(true, Ordering::Relaxed);
            queue(&q);
            guessed += 1;
        }
    }
    guessed
}

/// Quad mask variants queued with their pipeline's creation before the
/// render phases (`LARP_QUAD_PREWARM`).
static QUAD_AT_CREATION: AtomicU64 = AtomicU64::new(0);

/// Whether [`listed`] has queued all it had.
static LISTED_QUEUED: AtomicBool = AtomicBool::new(false);

/// Whether the title is kept at its menu ([`holding_input`]).
static HOLD: AtomicBool = AtomicBool::new(false);

/// Whether the title gets no input yet: from its first creation of a
/// pipeline until the workers' queue has been empty for [`crate::prep::PART1_EMPTY`]
/// with the listed pipelines queued. The title's menu shows and its world
/// does not start; the menu's own first batch is created within 4 s of
/// the first creation (58,003 graphics pipelines), far
/// faster than the workers make it, so a queue that long empty has no
/// more coming before a button is pressed. Held once: the pipelines the title creates
/// later (the second batch of a first run, with no list; tens in play)
/// are made beside the title.
///
/// FAVELA (20/12/2026): with the progress inside the game's own loading screen
/// (`crate::splash::no_jogo`) the input is the title's as soon as the list is
/// queued ([`solta_cedo`]): it goes by itself to its loading screen, and the
/// wait for every pipeline is the one at its render phases
/// ([`wait_until_all_made`]). [`HOLD`] still says that the first part is being
/// made, for the workers, the count and the saves.
pub fn holding_input() -> bool {
    HOLD.load(Ordering::Relaxed)
        && !solta_cedo(
            crate::splash::no_jogo(),
            PHASES_HOOKED.load(Ordering::Relaxed),
            LISTED_QUEUED.load(Ordering::Relaxed),
            early_input(),
        )
}

/// Whether the first part is still being made, whoever has the input: what
/// [`holding_input`] was before the title had its input early.
pub fn first_part_making() -> bool {
    HOLD.load(Ordering::Relaxed)
}

/// Whether the title has its input before its pipelines are made: only where
/// the render phases hold its world (`hooked`), once the list is all queued
/// (`listed`), in the new style, and not with `LARP_SPLASH_EARLY_INPUT=0`.
fn solta_cedo(no_jogo: bool, hooked: bool, listed: bool, switch: bool) -> bool {
    no_jogo && hooked && listed && switch
}

/// `LARP_SPLASH_EARLY_INPUT` (default on).
fn early_input() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::splash::chave(std::env::var("LARP_SPLASH_EARLY_INPUT").ok().as_deref()))
}

/// [`crate::pipeline::hold_end`].
pub(crate) fn hold_end() -> std::sync::MutexGuard<'static, ()> {
    static ENDING: Mutex<()> = Mutex::new(());
    ENDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// [`crate::pipeline::left_to_make`].
pub(crate) fn left_to_make() -> u64 {
    WAITING.load(Ordering::Relaxed) + making_now()
}

/// Whether the end of the first part is left to the wait at the render phases:
/// the title reached them with the first part still being made.
fn hold_goes_on(in_phases: bool) -> bool {
    in_phases && crate::splash::no_jogo()
}

/// The first part is over: once, whoever says it first (the progress thread,
/// or the wait at the render phases). Whether it was still on.
fn end_hold(made: u64) -> bool {
    if !HOLD.load(Ordering::Relaxed) {
        return false;
    }
    note_hold_ended();
    if !HOLD.swap(false, Ordering::Relaxed) {
        return false;
    }
    tracing::info!(
        made,
        resident_graphics = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
        loaded_with_blob = super::blobs::LOADED.load(Ordering::Relaxed),
        skipped_with_blob = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
        created_without_blob = super::blobs::MADE.load(Ordering::Relaxed),
        worker_priority_boosts = BOOSTS.load(Ordering::Relaxed),
        "pipelines: every queued one is made, the title gets its input"
    );
    if quad_prewarm() == QuadPrewarm::All {
        tracing::info!(
            quad_variants_at_creation = QUAD_AT_CREATION.load(Ordering::Relaxed),
            "pipelines (LARP_QUAD_PREWARM): quad mask variants queued with their pipeline's creation"
        );
    }
    if std::env::var_os("LARP_PRELOAD").is_some_and(|v| !v.is_empty() && v != "0") {
        preload_done(made);
    }
    true
}

/// The title's render phases are built ([`wait_until_all_made`] returned):
/// its creations from then are in play.
static PHASES_DONE: AtomicBool = AtomicBool::new(false);

/// The queue [`wait_until_all_made`] finds at its start from which the splash
/// screen comes back (a first opening's second batch is some 21,000; a warm
/// cache finds none).
const SECOND_BATCH_FROM: u64 = 2_000;

/// Whether the title stands in [`wait_until_all_made`] (its watchdog is
/// fed meanwhile, [`feeder`]).
static AT_PHASES: AtomicBool = AtomicBool::new(false);

/// Returns when no pipeline is queued or being made: called on the
/// title's thread where the title itself waits for all its pipeline jobs,
/// at the end of the routine that builds its render phases
/// (`frame_render_phases_create`).
/// That routine's constructors create the
/// title's second batch, some 23,500 pipelines, after the start is
/// pressed, and then wait with no limit for the console's compiles; here
/// a creation returns at once, so that wait is over at once and the world
/// started 23 s later with the batch still being made. In a run whose
/// list named the batch ([`listed`]) the queue is empty by then, and this
/// returns at once; in a first run the title stands on its loading screen
/// until the batch is made, the count at the top ([`progress`]).
pub fn wait_until_all_made() {
    let began = Instant::now();
    feeder();
    if world_cap().is_some() {
        // The cap is lifted ([`in_world`]): workers it left waiting take
        // the queue now. Set under the queue's lock, which a worker holds
        // from its look at the cap to its wait: none misses it.
        {
            let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            AT_PHASES.store(true, Ordering::Relaxed);
        }
        AVAILABLE.notify_all();
    } else {
        AT_PHASES.store(true, Ordering::Relaxed);
    }
    // Every core for what is being made (`LARP_BG_ECORES`), too: as for a
    // title thread that waits, until every pipeline is made.
    let _waiting = super::bgcores::Waiting::new(let_workers_go);
    // Workers the first part's end parked take the queue again.
    wake_parked();
    // `LARP_PREP_ENTRY=1`: what earlier plays drew in the world's first
    // 90 s is made and kept before the title goes on ([`queue_entry_set`]).
    let entry = queue_entry_set();
    let waiting = WAITING.load(Ordering::Relaxed);
    let second = matches!(crate::prep::stage(), crate::prep::Stage::Part2 { .. });
    tracing::info!(
        "prep: workers part=2 active={} parked={} queued={waiting} entry_queued={entry}",
        WORKERS.load(Ordering::Relaxed).saturating_sub(PARKED.load(Ordering::Relaxed)),
        PARKED.load(Ordering::Relaxed)
    );
    // FAVELA: a first opening's second batch (tens of thousands) has the
    // splash screen again, with its count, as the first part had (up since
    // the detour's call when it could: `crate::prep::phases_begin`).
    if waiting >= crate::splash::batch_from(SECOND_BATCH_FROM) || second {
        crate::splash::second_batch(waiting);
    }
    // Held until nothing is queued or being made, of any kind, for a moment
    // (late additions of the phases; not when nothing was there at the
    // start, as a warm opening finds it), or the title ends. Nothing lets
    // go by time while a pipeline is being made ([`crate::prep::stall_check`]).
    let debounce = waiting > 0 || second;
    let mut watch = Watch::new(2);
    let mut empty_since: Option<Instant> = None;
    let left_early = loop {
        let now = Instant::now();
        let estado = estado_now(2, &mut empty_since, now, debounce);
        if crate::prep::pode_liberar(&estado).is_ok() {
            break None;
        }
        match watch.look(now) {
            crate::prep::StallDoes::Leave => {
                tracing::info!("prep: part 2 left, the game is closing");
                break Some(("ending", estado));
            }
            crate::prep::StallDoes::Release => break Some(("stall_release", estado)),
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    crate::prep::set_notice(crate::prep::Notice::BigShader, false);
    AT_PHASES.store(false, Ordering::Relaxed);
    let parts = crate::prep::parts();
    let made = FINISHED.load(Ordering::Relaxed).saturating_sub(PHASES_BASE.load(Ordering::Relaxed));
    if let Some((reason, estado)) = left_early {
        say_left_with_work(2, reason, &estado);
        if reason == "stall_release" {
            crate::splash::parou();
        }
    } else if parts >= 2 || HOLD.load(Ordering::Relaxed) {
        let counted = crate::prep::phases_began_at().map_or(0, |t| t.elapsed().as_millis() as u64);
        say_released(2, made, &format!(" screen={} counted_ms={counted}", crate::splash::covering()));
    }
    // FAVELA (20/12): the first part ends here too where the title came this
    // far with it still being made ([`hold_goes_on`]).
    if end_hold(made) {
        tracing::info!("prep: the first part ended with the title's render phases (one wait for both)");
    }
    crate::splash::second_batch_done();
    MISSES_AT_PLAY.store(crate::shader_cache::counts().1, Ordering::Relaxed);
    PHASES_DONE.store(true, Ordering::Relaxed);
    tracing::info!(
        queued_at_its_start = waiting,
        ms = began.elapsed().as_millis() as u64,
        "pipelines: the title's render phases are built, it was held until every queued pipeline was made"
    );
    if keep_world_load() {
        tracing::info!(
            world_load_kept = WORLD_LOAD_KEPT.load(Ordering::Relaxed),
            world_load_marked = WORLD_LOAD_MARKED.load(Ordering::Relaxed),
            world_load_cap = WORLD_LOAD_CAP.load(Ordering::Relaxed),
            "pipelines (LARP_KEEP_WORLD_LOAD): the world's load is over"
        );
    }
}

/// What holds part `part` now ([`crate::prep::pode_liberar`]): `empty_since`
/// is kept here from look to look; without `debounce` an empty queue counts
/// as empty long enough at once.
fn estado_now(part: u8, empty_since: &mut Option<Instant>, now: Instant, debounce: bool) -> crate::prep::Estado {
    let waiting = WAITING.load(Ordering::Relaxed);
    let making = making_now();
    let empty_for = if waiting == 0 && making == 0 {
        let since = *empty_since.get_or_insert(now);
        if debounce { now.saturating_duration_since(since) } else { Duration::from_secs(3600) }
    } else {
        *empty_since = None;
        Duration::ZERO
    };
    let mut left = left_now();
    if waiting == 0 && making == 0 && left.iter().any(|&n| n > 0) {
        // (never meant to be: the counts by kind move with the count; set
        // back to what the queue holds rather than hold the title for ever)
        let queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let truth = queue.live_by_kind();
        for (k, n) in truth.iter().enumerate() {
            LEFT[k].store(*n, Ordering::Relaxed);
        }
        drop(queue);
        tracing::error!(?left, ?truth, "prep: counts by kind leaked with nothing queued, set back");
        left = truth;
    }
    crate::prep::Estado {
        part,
        waiting,
        making,
        listed_queued: LISTED_QUEUED.load(Ordering::Relaxed),
        empty_for,
        left,
        walkers_pending: WALKS_NOW.load(Ordering::Relaxed),
    }
}

/// The stall check of a part ([`crate::prep::stall_check`]) and what it
/// does besides: the screen's notice, the stacks, a leaked count set back.
struct Watch {
    st: crate::prep::StallState,
    part: u8,
    /// When the queue was last counted for a leak (at most once a second).
    counted: Option<Instant>,
}

impl Watch {
    fn new(part: u8) -> Watch {
        Watch { st: crate::prep::StallState::new(Instant::now()), part, counted: None }
    }

    fn look(&mut self, now: Instant) -> crate::prep::StallDoes {
        use crate::prep::StallDoes;
        let waiting = WAITING.load(Ordering::Relaxed);
        // (one taken and not made yet counts as being made: a worker between
        // its pop and its count of the busy, [`TAKEN`])
        let making = making_now().max(TAKEN.load(Ordering::Relaxed));
        // The queue is counted only when it may have leaked: something
        // counted, nothing being made, nothing made for 5 s.
        let live = (making == 0
            && waiting > 0
            && self.st.still_s(now) >= 5
            && self.counted.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(1)))
        .then(|| {
            self.counted = Some(now);
            QUEUE.lock().unwrap_or_else(|e| e.into_inner()).live_by_kind().iter().sum::<u64>()
        });
        let snapshot = crate::prep::Snapshot {
            waiting,
            making,
            live,
            finished: FINISHED.load(Ordering::Relaxed),
            ending: crate::prep::ending(),
        };
        let does = crate::prep::stall_check(&mut self.st, snapshot, now, crate::prep::stall_release());
        match does {
            StallDoes::BigShader => {
                crate::prep::set_notice(crate::prep::Notice::BigShader, true);
                tracing::info!(part = self.part, waiting, making, "prep: a pipeline takes long (60 s with none made); the preparation goes on");
            }
            StallDoes::Stalled => {
                tracing::warn!(
                    part = self.part,
                    waiting,
                    making,
                    s = self.st.still_s(now),
                    "prep: stall, no pipeline made for 10 min while one is being made; nothing is let go (hold Esc 2 s to see the game)"
                );
                crate::stall::say("prep: stall");
                crate::stall::stacks_once("prep: stall");
            }
            StallDoes::Leaked { resync_to } => resync_count(waiting, resync_to),
            StallDoes::Release => {
                tracing::warn!(part = self.part, s = self.st.still_s(now), "prep: LARP_PREP_STALL_RELEASE_S: let go with no pipeline made for that long");
            }
            StallDoes::Wait | StallDoes::Leave => {}
        }
        if !self.st.big_shader() {
            crate::prep::set_notice(crate::prep::Notice::BigShader, false);
        }
        does
    }
}

/// The count said `waiting` while the queue held `live` and nothing was
/// being made: set back to what the queue holds, under its lock (nothing
/// is queued or taken meanwhile), by kind.
fn resync_count(waiting: u64, live: u64) {
    let queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    // (nothing is taken meanwhile, under the lock: one taken since the look
    // is being made, and the count is right)
    if making_now() != 0 || TAKEN.load(Ordering::Relaxed) != 0 {
        return;
    }
    let by = queue.live_by_kind();
    let truth: u64 = by.iter().sum();
    WAITING.store(truth, Ordering::Relaxed);
    for (k, n) in by.iter().enumerate() {
        LEFT[k].store(*n, Ordering::Relaxed);
    }
    drop(queue);
    tracing::error!("prep: count leaked waiting={waiting} resynced_to={truth} (looked {live})");
}

/// Workers busy, summed at each look of the progress thread in a part, and
/// the looks; the fewest the memory gate allowed in it.
static BUSY_SAMPLES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static GATE_MIN_SEEN: AtomicUsize = AtomicUsize::new(usize::MAX);

/// A part begins: its averages begin again.
fn part_counts_begin() {
    BUSY_SAMPLES[0].store(0, Ordering::Relaxed);
    BUSY_SAMPLES[1].store(0, Ordering::Relaxed);
    GATE_MIN_SEEN.store(usize::MAX, Ordering::Relaxed);
}

/// The line of proof of a part let go with its queue empty.
fn say_released(part: u8, made: u64, extra: &str) {
    let left = left_now();
    let (_, misses) = crate::shader_cache::counts();
    let (load_ms, new_ms) = super::blobs::create_ms_avg();
    let looks = BUSY_SAMPLES[1].load(Ordering::Relaxed);
    let workers_avg = if looks == 0 { 0.0 } else { BUSY_SAMPLES[0].load(Ordering::Relaxed) as f64 / looks as f64 };
    let started = STARTED_WORKERS.load(Ordering::Relaxed);
    let gate_min = GATE_MIN_SEEN.load(Ordering::Relaxed).min(started);
    let eta = crate::prep::eta_err_pct().map_or_else(|| "-".to_owned(), |e| format!("{e:.0}"));
    tracing::info!(
        "prep: part {part} released, queue empty part={part} of={} reason={} s={:.0} made={made} queued={} making={} \
         left=graphics:{},mesh:{},compute:{},quad:{} walkers={} refused={} panicked={} workers_avg={workers_avg:.1} \
         gate_min={gate_min} blob_writes_queued_mb={:.1} list_unsaved={} translation_misses={misses} \
         load_ms_avg={load_ms:.1} new_ms_avg={new_ms:.1} eta_err_pct={eta}{extra}",
        crate::prep::parts(),
        crate::prep::reason_name(),
        crate::prep::part_seconds(),
        WAITING.load(Ordering::Relaxed),
        making_now(),
        left[0],
        left[1],
        left[2],
        left[3],
        WALKS_NOW.load(Ordering::Relaxed),
        REFUSED.load(Ordering::Relaxed),
        PANICKED.load(Ordering::Relaxed),
        super::blobs::queued_write_bytes() as f64 / 1e6,
        super::created::waiting(),
    );
}

/// A part let go without [`crate::prep::pode_liberar`] (the title ending,
/// the diagnostics switch): said, with what was left.
fn say_left_with_work(part: u8, reason: &str, e: &crate::prep::Estado) {
    let why = crate::prep::pode_liberar(e).err().map_or_else(|| "-".to_owned(), |m| m.to_string());
    tracing::warn!(
        "prep: released with work left reason={reason} part={part} queued={} making={} left=graphics:{},mesh:{},compute:{},quad:{} held_by={why}",
        e.waiting,
        e.making,
        e.left[0],
        e.left[1],
        e.left[2],
        e.left[3],
    );
}

/// Pipelines made of those ever queued (by workers and by title threads).
static FINISHED: AtomicU64 = AtomicU64::new(0);

/// `p` left the queue made, in `ns` (by a worker or a title thread).
fn finished(p: &Pending, ns: u64) {
    FINISHED.fetch_add(1, Ordering::Relaxed);
    let _ = TAKEN.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
    let _ = LEFT[usize::from(p.kind)].fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
    crate::prep::made(p.kind, ns);
    if matches!(p.made.get(), Some(None)) {
        REFUSED.fetch_add(1, Ordering::Relaxed);
    }
    // (saturating: a count set back to the truth after a leak, `resync_count`,
    // never wraps under a pipeline a worker was just taking)
    if WAITING.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| Some(n.saturating_sub(1))) == Ok(1) {
        say_drained();
    }
}

/// `p` is new to the queue: counted until [`finished`].
fn counted_in(p: &Pending) {
    PEAK.fetch_max(WAITING.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
    LEFT[usize::from(p.kind)].fetch_add(1, Ordering::Relaxed);
}

/// Pipelines taken from the queue (a worker's pop, [`next`], or a title
/// thread's [`claim`], both under the queue's lock) and not [`finished`]
/// yet: what the queue no longer holds and is still counted, being made or
/// about to be (a worker between its pop and [`BUSY`]). The stall check's
/// look at a leaked count sees these as being made, so a count is never set
/// back under a pipeline a worker has just taken ([`Watch::look`]).
static TAKEN: AtomicU64 = AtomicU64::new(0);

/// Queued and not made, by kind (`crate::prep::KIND_NAMES`): what holds a
/// part ([`crate::prep::pode_liberar`]) and what the time left is of.
static LEFT: [AtomicU64; crate::prep::KINDS] = [const { AtomicU64::new(0) }; crate::prep::KINDS];
/// Made as none (left out, or the host refused it), and given up after a
/// panic while being made ([`made_after_panic`]): counted so that a queue of
/// 0 says every one is answered.
static REFUSED: AtomicU64 = AtomicU64::new(0);
static PANICKED: AtomicU64 = AtomicU64::new(0);

/// Queued and not made, by kind.
fn left_now() -> [u64; crate::prep::KINDS] {
    std::array::from_fn(|k| LEFT[k].load(Ordering::Relaxed))
}

/// `p` panicked while being made: it is answered as one that cannot be
/// made, and whoever waits for it is woken.
fn made_after_panic(p: &Pending, on: &str) {
    let _ = p.made.set(None);
    PANICKED.fetch_add(1, Ordering::Relaxed);
    {
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
    }
    tracing::error!(pipeline = %p.key, on, "prep: worker panicked while making a pipeline");
}

/// Makes `p` here, a panic caught (answered by [`made_after_panic`]): the
/// ns it took.
fn make_caught(p: &Pending, on: &str) -> u64 {
    make_caught_with(p, on, || p.make())
}

/// [`make_caught`] with `make` for its making.
fn make_caught_with(p: &Pending, on: &str, make: impl FnOnce()) -> u64 {
    let began = Instant::now();
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)).is_err() {
        made_after_panic(p, on);
    }
    u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// The count since the phases began (`crate::prep::phases_begin`): the
/// screen of the second part counts what the title creates.
static PHASES_BASE: AtomicU64 = AtomicU64::new(0);

/// The detour of the render phases is called (`crate::prep::phases_begin`):
/// the second part's count begins here, and the workers that the first
/// part's end parked come back.
pub(crate) fn phases_began() {
    PHASES_BASE.store(FINISHED.load(Ordering::Relaxed), Ordering::Relaxed);
    part_counts_begin();
    wake_parked();
}


/// The memory gate's look, four times a second from the progress thread:
/// the physical memory free each time, the commit headroom every 2 s
/// ([`crate::prep::memgate_next`]).
struct Gate {
    commit: Option<(Instant, u64)>,
}

impl Gate {
    fn new() -> Gate {
        Gate { commit: None }
    }

    fn look(&mut self, now: Instant) {
        let max = STARTED_WORKERS.load(Ordering::Relaxed);
        if !crate::prep::memgate_on() || max == 0 {
            return;
        }
        let headroom = match self.commit {
            Some((at, h)) if now.saturating_duration_since(at) < Duration::from_secs(2) => h,
            _ => {
                let h = SystemCommit::sample().map_or(u64::MAX, |c| c.headroom());
                self.commit = Some((now, h));
                h
            }
        };
        let Some(avail) = available_physical() else { return };
        let now_allowed = ALLOWED.load(Ordering::Relaxed).min(max);
        let next = crate::prep::memgate_next(now_allowed, max, avail, headroom);
        if next == now_allowed {
            return;
        }
        ALLOWED.store(if next >= max { usize::MAX } else { next }, Ordering::Relaxed);
        crate::prep::set_notice(crate::prep::Notice::SlowMemory, next < max);
        tracing::info!(
            "prep: memory gate allowed={next} of={max} avail_phys_mb={} commit_headroom_mb={}",
            avail >> 20,
            if headroom == u64::MAX { u64::MAX } else { headroom >> 20 }
        );
        if next > now_allowed {
            wake_parked();
        }
    }
}

/// The physical memory free now.
fn available_physical() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    // SAFETY: `dwLength` is initialized to the struct's exact size.
    (unsafe { GlobalMemoryStatusEx(&mut mem) } != 0).then_some(mem.ullAvailPhys)
}

/// The saves of the list asked from the progress thread, not only by the
/// host's sweep (M3a.5), at most one each 4 s ([`crate::prep::SaveSoon`]):
/// once the title's creations stand still for 4 s in the first part, when
/// it gets its input, at the detour of the phases and 5 s later, and every
/// 20 s while a part is prepared.
struct Saves {
    soon: crate::prep::SaveSoon,
    created: (u64, Instant, bool),
    phases: u8,
    last: Option<Instant>,
}

impl Saves {
    fn new() -> Saves {
        Saves { soon: crate::prep::SaveSoon::default(), created: (0, Instant::now(), true), phases: 0, last: None }
    }

    fn ask(&mut self, now: Instant, why: &str) {
        if self.soon.ask(now) {
            self.last = Some(now);
            tracing::debug!(why, "prep: the list is saved soon");
            super::blobs::save_soon_now();
        }
    }

    fn look(&mut self, now: Instant, hold: bool, in_phases: bool) {
        let created = CREATED[0].load(Ordering::Relaxed) + CREATED[1].load(Ordering::Relaxed);
        if created != self.created.0 {
            self.created = (created, now, false);
        } else if hold && !self.created.2 && now.saturating_duration_since(self.created.1) >= Duration::from_secs(4) {
            self.created.2 = true;
            self.ask(now, "the title's creations stand still");
        }
        if let Some(began) = crate::prep::phases_began_at() {
            let since = now.saturating_duration_since(began);
            if self.phases == 0 {
                self.phases = 1;
                self.ask(now, "the phases begin");
            } else if self.phases == 1 && since >= Duration::from_secs(5) {
                self.phases = 2;
                self.ask(now, "5 s into the phases");
            }
        }
        if (hold || in_phases) && self.last.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(20)) {
            self.ask(now, "every 20 s of a part");
        }
    }

    fn hold_released(&mut self, now: Instant) {
        // (the 4 s gap would skip it right after another: this one counts)
        self.soon = crate::prep::SaveSoon::default();
        self.ask(now, "the title gets its input");
    }
}

/// The world's first stretch whose first asks `LARP_PREP_ENTRY=1` notes and
/// makes before the next opening's second part ends.
const ENTRY_WINDOW: Duration = Duration::from_secs(90);

/// `LARP_PREP_ENTRY=1`: opt-in.
fn prep_entry() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PREP_ENTRY").is_ok_and(|v| v.trim() == "1"))
}

/// Pipelines the entry set queued ([`queue_entry_set`]).
static ENTRY_QUEUED: AtomicU64 = AtomicU64::new(0);

/// `LARP_PREP_ENTRY=1`, at the render phases' barrier: every pipeline the
/// last plays first drew in the world's first 90 s (`super::created::entry_keys`)
/// and that is known now but not made is made and kept, as one of the
/// world's load is ([`Pending::world`]), so the barrier waits for it. How
/// many were queued.
fn queue_entry_set() -> u64 {
    if !prep_entry() {
        return 0;
    }
    let keys = super::created::entry_keys();
    if keys.is_empty() {
        tracing::info!("prep (LARP_PREP_ENTRY): no entry set yet (the next play marks it)");
        return 0;
    }
    let found: Vec<Arc<Pending>> = {
        let shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        shared
            .as_ref()
            .map(|m| keys.iter().filter_map(|k| m.get(k)).filter(|p| p.made.get().is_none() && !p.computes()).cloned().collect())
            .unwrap_or_default()
    };
    let commit_low = drawn_commit_low();
    let mut queued = 0;
    for p in &found {
        if kept_under_commit_guard(true, commit_low) {
            p.world.store(true, Ordering::Relaxed);
            queue(p);
            queued += 1;
        }
    }
    ENTRY_QUEUED.fetch_add(queued, Ordering::Relaxed);
    tracing::info!(entry_keys = keys.len(), known_not_made = found.len(), queued, commit_low, "prep (LARP_PREP_ENTRY): the world's entry set is made before the title goes on");
    queued
}

/// What `crate::shader_cache` had translated when the phases ended: the
/// translations in play are those since.
static MISSES_AT_PLAY: AtomicU64 = AtomicU64::new(u64::MAX);

/// The line of the late ones of this run (every 5 minutes in play, and at
/// the end, `super::blobs::end`), and the ledger written (`tardios.txt`).
pub(crate) fn say_late(at: &str) {
    use crate::prep::Tardio;
    let counts = crate::prep::late_counts();
    let n = |t: Tardio| counts[Tardio::ALL.iter().position(|&x| x == t).unwrap_or(0)];
    let misses = crate::shader_cache::counts().1;
    let base = MISSES_AT_PLAY.load(Ordering::Relaxed);
    let translations = if base == u64::MAX { 0 } else { misses.saturating_sub(base) };
    // FAVELA (30/12): as cargas do disco com o jogo já aberto, em qualquer thread: quantas, a soma e a
    // mais longa em ms.
    let (disk_loads, disk_ms, disk_longest_ms) = super::blobs::loads_in_play();
    tracing::info!(
        "prep: late this run new_creations={} from_blob={} beyond_budget={} new_variants={} new_translations={translations} \
         mesh_left_out={} waits_250ms={} entry_queued={} variants_from_disk={} variants_ready={} \
         disk_loads={disk_loads} disk_load_ms={disk_ms:.1} disk_load_longest_ms={disk_longest_ms:.1} at={at}",
        n(Tardio::CriacaoNova),
        n(Tardio::DoBlob),
        n(Tardio::DoBlobForaDoOrcamento),
        n(Tardio::VarianteNova),
        n(Tardio::MeshOmitido),
        n(Tardio::Espera250),
        ENTRY_QUEUED.load(Ordering::Relaxed),
        n(Tardio::VarianteDoDisco),
        VARIANTS_READY.load(Ordering::Relaxed),
    );
    if PHASES_DONE.load(Ordering::Relaxed) {
        crate::prep::save_tardios();
    }
}

/// Whether a first ask now is in play: the title has its input and its
/// render phases are built.
pub(super) fn in_play() -> bool {
    PHASES_DONE.load(Ordering::Relaxed) && !HOLD.load(Ordering::Relaxed)
}

/// Starts the thread that shows the queue's progress across the top of
/// the picture while pipelines are being made, a bar and "made / of" for
/// the batch since the queue was last empty (while the title is held, and
/// later for a batch of `SHOWN_FROM` or more), and that ends the hold.
fn progress() {
    /// A batch smaller than this after the hold is not shown: a handful
    /// would flash the bar.
    const SHOWN_FROM: u64 = 10;
    /// The same in play, where nobody waits for the batch: a new place
    /// queues tens of mesh pipelines at once ([`left_for_later`]).
    const SHOWN_IN_PLAY_FROM: u64 = 500;
    let spawned = std::thread::Builder::new().name("larp-pipelines-progress".into()).spawn(|| {
        // What was finished when the batch began, and since when the queue is empty.
        let mut batch_from = FINISHED.load(Ordering::Relaxed);
        let mut empty_since: Option<Instant> = None;
        let mut shown: Option<(u64, u64)> = None;
        let mut last_commit_sample = Instant::now();
        let mut commit_warning_active = false;
        let mut gate = Gate::new();
        let mut hold_watch = Watch::new(1);
        let mut saves = Saves::new();
        let mut play_since: Option<Instant> = None;
        let mut last_late: Option<Instant> = None;
        let mut entry_marked = false;
        let mut top_bars = 0u64;
        let mut was_hold = HOLD.load(Ordering::Relaxed);
        let mut told_early = false;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            // The guard of the drawn pipelines is looked at here too, every
            // sample, not only from the workers' strides: a pause ends once
            // the headroom is back, and while paused no worker keeps a
            // pipeline to look again (larpcity/larp#2469, BeegSchmooze,
            // GPL-3.0). Off with `LARP_COMMIT_GUARD_RESUME=0`.
            let resumes = commit_guard_resumes();
            let guarded = resumes && DRAWN_GUARD_FIRST.is_completed();
            let paused = resumes && DRAWN_COMMIT_LOW.load(Ordering::Relaxed);
            if commit_sample_wanted(keep_graphics_pipelines(), guarded, paused)
                && last_commit_sample.elapsed() >= COMMIT_SAMPLE_INTERVAL
            {
                last_commit_sample = Instant::now();
                let _one = GUARD_REFRESH.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(commit) = SystemCommit::sample() {
                    if keep_graphics_pipelines() {
                        let low = commit.headroom() < LOW_COMMIT_HEADROOM_BYTES;
                        if low && !commit_warning_active {
                            commit.report(LOW_COMMIT_HEADROOM_BYTES, "running");
                        }
                        commit_warning_active = low;
                    }
                    if guarded || paused {
                        apply_drawn_commit_guard(&commit);
                    }
                }
            }
            let now = Instant::now();
            // The memory gate (`LARP_MEMGATE`): fewer workers take work while
            // memory runs short.
            gate.look(now);
            let waiting = WAITING.load(Ordering::Relaxed);
            let hold = HOLD.load(Ordering::Relaxed);
            // The title's render phases, from the detour's call (before the
            // title creates them) to their end.
            let in_phases = AT_PHASES.load(Ordering::Relaxed) || crate::prep::in_phases();
            if hold || in_phases {
                BUSY_SAMPLES[0].fetch_add(BUSY.load(Ordering::Relaxed), Ordering::Relaxed);
                BUSY_SAMPLES[1].fetch_add(1, Ordering::Relaxed);
                GATE_MIN_SEEN.fetch_min(ALLOWED.load(Ordering::Relaxed), Ordering::Relaxed);
            }
            // In the second part the count is of what came since the detour's
            // call: the bar counts the title's creations while it makes them.
            let made = if in_phases && !hold {
                FINISHED.load(Ordering::Relaxed).saturating_sub(PHASES_BASE.load(Ordering::Relaxed))
            } else {
                FINISHED.load(Ordering::Relaxed).saturating_sub(batch_from)
            };
            let of = made + waiting;
            // The time left (`crate::prep::Eta`): none while the second part counts.
            // (FAVELA 20/12: in the game's own loading screen the second part's
            // is foreseen from the start, and counts as left until it is known.)
            let no_jogo = crate::splash::no_jogo();
            let counting = !no_jogo && matches!(crate::prep::stage(), crate::prep::Stage::Part2 { counting: true });
            let mut left = left_now();
            left[0] += crate::splash::por_vir();
            crate::prep::eta_tick(left, counting);
            if hold && !told_early && !holding_input() {
                told_early = true;
                tracing::info!(made, waiting, "pipelines: the title has its input before its pipelines are made; its world waits for them at its render phases (LARP_SPLASH_EARLY_INPUT=0: not)");
            }
            // The list is saved without the host's sweep (M3a.5).
            saves.look(now, hold, in_phases);
            // In play: the late ones, every 5 minutes; with
            // `LARP_PREP_ENTRY=1`, the end of the world's first 90 s marked.
            if PHASES_DONE.load(Ordering::Relaxed) {
                let since = *play_since.get_or_insert(now);
                if last_late.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(300))
                    && now.saturating_duration_since(since) >= Duration::from_secs(300)
                {
                    last_late = Some(now);
                    say_late("every 5 min");
                }
                if !entry_marked && now.saturating_duration_since(since) >= ENTRY_WINDOW {
                    entry_marked = true;
                    if prep_entry() {
                        super::created::note_entry_end();
                    }
                }
            }
            if hold && !hold_goes_on(in_phases) {
                let estado = estado_now(1, &mut empty_since, now, true);
                let early = match hold_watch.look(now) {
                    crate::prep::StallDoes::Leave => Some("ending"),
                    crate::prep::StallDoes::Release => Some("stall_release"),
                    _ => None,
                };
                if early.is_some() || crate::prep::pode_liberar(&estado).is_ok() {
                    // (The title may reach its phases at this moment: then the
                    // end is theirs.)
                    let _ending = hold_end();
                    if !hold_goes_on(crate::prep::in_phases()) {
                        match early {
                            Some(reason) => say_left_with_work(1, reason, &estado),
                            None => say_released(1, made, ""),
                        }
                        if early == Some("stall_release") {
                            crate::splash::parou();
                        }
                        crate::prep::set_notice(crate::prep::Notice::BigShader, false);
                        end_hold(made);
                        // FAVELA: the game's window opens now (`crate::splash`).
                        crate::splash::ready();
                    }
                }
            }
            let hold = HOLD.load(Ordering::Relaxed);
            if std::mem::replace(&mut was_hold, hold) && !hold {
                saves.hold_released(now);
            }
            if waiting == 0 && !hold && !in_phases {
                batch_from = FINISHED.load(Ordering::Relaxed);
                if shown.take().is_some() {
                    crate::overlay::hide_top();
                }
                continue;
            }
            // FAVELA: the splash screen has the count while it covers the game,
            // in the first part (the hold) and in the second (the title at its
            // phases, from before it creates them).
            if (hold || in_phases) && crate::splash::count(made, of) {
                continue;
            }
            let from = if in_phases { SHOWN_FROM } else { SHOWN_IN_PLAY_FROM };
            if (hold || shown.is_some() || of >= from) && shown != Some((made, of)) {
                if shown.is_none() {
                    top_bars += 1;
                    if top_bars <= 20 || top_bars.is_multiple_of(100) {
                        tracing::info!(made, of, hold, in_phases, nth = top_bars, "overlay: top bar shown");
                    }
                }
                shown = Some((made, of));
                crate::overlay::show_at_top(progress_panel(made, of));
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread for their progress, the title is not held at its menu");
        note_hold_ended();
        HOLD.store(false, Ordering::Relaxed);
        crate::splash::ready();
    }
}

/// The progress panel: the count, a bar under it, and what to do meanwhile.
fn progress_panel(made: u64, of: u64) -> crate::overlay::Panel {
    use crate::overlay::{Band, Panel, Row, Span, Tone};
    const COLUMNS: u16 = 50;
    let title = larp_core::i18n::text("overlay.compiling_pipelines");
    let hint = larp_core::i18n::text("overlay.compiling_hint");
    let count = format!("{made} / {of}");
    let count_w = larp_core::i18n::display_width(&count) as u16;
    let filled = if of == 0 { u16::MAX } else { (made * u64::from(u16::MAX) / of) as u16 };
    Panel {
        columns: COLUMNS,
        rows: vec![
            Row {
                band: Band::Plain,
                spans: vec![
                    Span { column: 0, text: title.into(), tone: Tone::Text },
                    Span { column: COLUMNS.saturating_sub(count_w), text: count, tone: Tone::Value },
                ],
            },
            Row { band: Band::Meter { parts: vec![(filled, [120, 170, 255])], mark: None, thick: 4 }, spans: Vec::new() },
            Row { band: Band::Plain, spans: vec![Span { column: 0, text: hint.into(), tone: Tone::Dim }] },
        ],
    }
}

/// Title pipelines created (with shaders): graphics and mesh, compute.
static CREATED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The frame a wait budget belongs to (none before the first wait) and what
/// was waited of it, or is taken by a thread waiting now.
type FrameSpent = (Option<u64>, Duration);

/// Waits for `p` while frame `frame` has budget left ([`WAIT_BUDGET`]).
///
/// The frame's budget is one for all threads together: a thread that
/// waits takes what is left of it and gives back what it did not use.
/// Counted only when a wait had ended, the budget was one per thread: each
/// of the title's five recording threads began its first wait of a frame
/// with nothing counted yet and waited the whole half second, 2.5 s of
/// waiting in every frame in which pipelines were being made (several runs:
/// "2504 ms waiting for pipelines" in each such frame).
///
/// The budget is the newest frame's: a thread still recording an older
/// frame when a newer one has begun gets nothing. Reset for it, the count
/// went back to that older frame, the next thread on the newer frame reset
/// it again, and each of them waited a whole budget. Port of
/// larpcity/larp#4283 (jfm1894), GPL-3.0.
fn run_with_frame_budget(
    spent_lock: &Mutex<FrameSpent>,
    budget: Duration,
    frame: u64,
    f: impl FnOnce(Duration),
) {
    let left = {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        match spent.0 {
            Some(newest) if frame < newest => Duration::ZERO,
            Some(newest) if frame == newest => {
                let left = budget.saturating_sub(spent.1);
                spent.1 += left;
                left
            }
            // No frame yet, or a newer one: its budget begins, taken whole.
            _ => {
                *spent = (Some(frame), budget);
                budget
            }
        }
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    f(left);
    let waited = started.elapsed().min(left);
    {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        // A frame that began meanwhile has its own budget.
        if spent.0 == Some(frame) {
            spent.1 = spent.1.saturating_sub(left - waited);
        }
    }
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(
        crate::copystat::C::PipelineWaitUs,
        started.elapsed().as_micros() as u64,
    );
}

fn wait(p: &Pending, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait in the frame's budget");
    // The frame the budget belongs to, and what was waited of it (or is
    // taken by a thread waiting now).
    static SPENT: Mutex<FrameSpent> = Mutex::new((None, Duration::ZERO));
    run_with_frame_budget(&SPENT, WAIT_BUDGET, frame, |left| {
        // (A graphics pipeline takes a driver well under the budget mostly;
        // one made here can take longer, and the frame's budget is spent then.)
        if !p.computes() && claim(p) {
            make_here(p);
        } else {
            until_made(p, left);
        }
    });
}

/// Waits up to `budget` per title frame (shared across all threads) for a
/// worker to finish `p`, never calling `make_here()` on the title thread.
fn wait_budgeted(p: &Pending, frame: u64, budget: Duration) {
    let _zone = larp_tracy::zone!("pipeline: budgeted worker wait");
    static SPENT: Mutex<FrameSpent> = Mutex::new((None, Duration::ZERO));
    run_with_frame_budget(&SPENT, budget, frame, |left| {
        until_made(p, left);
    });
}

/// Where a pipeline stands with the makers.
const NOT_QUEUED: u8 = 0;
/// Listed, or created by the title, and asked for by nothing yet.
const QUEUED: u8 = 1;
/// A draw or dispatch asks for it now ([`ready`]): ahead of the queued.
const REQUESTED: u8 = 2;
const MAKING: u8 = 3;

/// How far into the graphics lane [`Queue::pop`] looks for a pipeline
/// whose new shaders no other worker is compiling: a material's variants
/// run to more than 64 in the world's load (a model of the queue over its
/// 22,882 pipelines left 441 such starts at 64, 4 at 256). (larpcity/larp
/// 1243a7b, #4434.)
const GRAPHICS_SCAN: usize = 256;

struct Queue {
    /// Compute pipelines, made ahead of the graphics variants: the slowest
    /// to make start with every worker free, not as the last few. (Each
    /// lane in the order queued: largest shaders first took a quarter
    /// longer, 2,164 s against 1,731 s for the whole set made anew.)
    compute_queued: VecDeque<Arc<Pending>>,
    queued: VecDeque<Arc<Pending>>,
    requested: VecDeque<Arc<Pending>>,
    /// Every shader a popped pipeline had ([`Pending::stage_keys`]): the
    /// first pipeline with one has the driver compile it.
    started: BTreeSet<usize>,
    /// Of those, the ones the first pipeline is still being made with, and
    /// by which worker: until that worker pops again ([`Queue::done`]).
    compiling: Vec<(usize, usize)>,
    /// Workers making a pipeline nothing asked for, taken under the world's
    /// cap ([`world_cap_now`]): until they pop again ([`Queue::done`]).
    capped: Vec<usize>,
}

impl Queue {
    const fn new() -> Self {
        Self {
            compute_queued: VecDeque::new(),
            queued: VecDeque::new(),
            requested: VecDeque::new(),
            started: BTreeSet::new(),
            compiling: Vec::new(),
            capped: Vec::new(),
        }
    }

    /// The pipelines it really holds, queued or asked for, each once, by
    /// kind (an entry claimed or taken since is passed over at its pop).
    fn live_by_kind(&self) -> [u64; crate::prep::KINDS] {
        let mut seen = HashSet::new();
        let mut by = [0u64; crate::prep::KINDS];
        for p in self.compute_queued.iter().chain(&self.queued).chain(&self.requested) {
            let state = p.queue_state.load(Ordering::Relaxed);
            if (state == QUEUED || state == REQUESTED) && seen.insert(Arc::as_ptr(p) as usize) {
                by[usize::from(p.kind)] += 1;
            }
        }
        by
    }

    /// Worker `worker` made what it popped last (or leaves).
    fn done(&mut self, worker: usize) {
        self.compiling.retain(|&(w, _)| w != worker);
        self.capped.retain(|&w| w != worker);
    }

    /// Queues a pipeline, or puts a queued one among those asked for.
    /// Returns whether it is new to the queue, or `None` if nothing changed.
    fn push(&mut self, p: &Arc<Pending>, priority: u8) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        if prev >= priority {
            return None;
        }
        p.queue_state.store(priority, Ordering::Relaxed);
        if priority == REQUESTED {
            self.requested.push_back(p.clone());
        } else if p.computes() {
            self.compute_queued.push_back(p.clone());
        } else {
            self.queued.push_back(p.clone());
        }
        Some(prev == NOT_QUEUED)
    }

    /// The next pipeline for worker `worker` to make, marked as being made
    /// by it ([`Pending::maker`]) under the queue's lock. (The workers take
    /// through [`Queue::pop_capped`].)
    #[cfg(test)]
    fn pop(&mut self, worker: usize) -> Option<Arc<Pending>> {
        self.pop_capped(worker, None).map(|(p, _)| p)
    }

    /// [`Queue::pop`], with at most `cap` workers making a pipeline nothing
    /// asked for (`None`: no cap): one a draw asked for is taken whatever
    /// the cap, so the cap never holds back what a draw waits for. With
    /// whether it was taken under the cap.
    fn pop_capped(&mut self, worker: usize, cap: Option<usize>) -> Option<(Arc<Pending>, bool)> {
        self.done(worker);
        // A requested entry can have been claimed by a title thread ([`claim`]).
        let requested = std::iter::from_fn(|| self.requested.pop_front())
            .find(|p| p.queue_state.load(Ordering::Relaxed) == REQUESTED);
        let (p, capped) = match requested {
            Some(p) => (p, false),
            None => {
                if cap.is_some_and(|cap| self.capped.len() >= cap) {
                    return None;
                }
                // A queued entry can have been asked for since, and claimed.
                let p = std::iter::from_fn(|| self.compute_queued.pop_front())
                    .find(|p| p.queue_state.load(Ordering::Relaxed) == QUEUED)
                    .or_else(|| self.pop_graphics())?;
                (p, cap.is_some())
            }
        };
        if capped {
            self.capped.push(worker);
        }
        for key in p.stage_keys() {
            if self.started.insert(key) {
                self.compiling.push((worker, key));
            }
        }
        p.queue_state.store(MAKING, Ordering::Relaxed);
        p.maker.store(worker_id(worker), Ordering::Release);
        Some((p, capped))
    }

    /// The first queued graphics pipeline none of whose shaders another
    /// worker is compiling for the first time, within [`GRAPHICS_SCAN`] of
    /// the front; else the front one. The host driver compiles each new
    /// shader at the pipeline it first comes with and reuses it whatever
    /// the partner or state (NVIDIA, cold cache: 5.0 s for a pipeline with
    /// a new mesh and pixel shader, 37 ms with both compiled), and the title
    /// creates a material's variants one after another. Taken in order, 12
    /// workers started 5,943 of the world load's 22,882 pipelines while one
    /// of their shaders was being compiled elsewhere, and the driver compiled
    /// it again: 8,354 s of process time; 7 such starts and 7,164 s (-14 %)
    /// with this (larpcity/larp 1243a7b, #4434, measured there).
    /// Only the order changes, never what is made.
    fn pop_graphics(&mut self) -> Option<Arc<Pending>> {
        // A queued entry can have been asked for since, and claimed.
        while self.queued.front().is_some_and(|p| p.queue_state.load(Ordering::Relaxed) != QUEUED) {
            self.queued.pop_front();
        }
        let compiling = &self.compiling;
        let at = if compiling.is_empty() {
            0
        } else {
            self.queued
                .iter()
                .take(GRAPHICS_SCAN)
                .position(|p| {
                    p.queue_state.load(Ordering::Relaxed) == QUEUED
                        && !p.stage_keys().any(|k| compiling.iter().any(|&(_, c)| c == k))
                })
                .unwrap_or(0)
        };
        self.queued.remove(at)
    }
}
static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
static AVAILABLE: Condvar = Condvar::new();

/// Queues `p`, or puts it ahead of the queued for a draw that asks. Queue
/// changes and worker claims happen under the same lock.
fn start(p: &Arc<Pending>, priority: u8) {
    // An ask looks under the lock ([`Queue::push`]): a worker may be about
    // to release the pipeline it is making ([`Pending::make`]).
    if priority != REQUESTED && p.queue_state.load(Ordering::Relaxed) >= priority {
        return;
    }
    if !workers() {
        if p.queue_state.swap(MAKING, Ordering::Relaxed) == NOT_QUEUED {
            // (no worker: a walker's queries are made on a thread of their
            // own, never on what may be a title thread; [`ready`] waits for
            // it meanwhile, or runs it with its walks, [`walks_first`])
            let made = p.clone();
            make_off_title(p.queries_untranslated(), move || made.make());
        }
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(new) = queue.push(p, priority) {
        if new {
            counted_in(p);
        }
        AVAILABLE.notify_one();
    }
}

/// Makes a pipeline where there is no worker ([`start`]): here, as before,
/// unless it would translate a walker's queries (`walker`), which are made
/// on a thread of their own (here only if none can be started: said).
fn make_off_title(walker: bool, make: impl FnOnce() + Send + 'static) {
    if !walker {
        make();
        return;
    }
    let make = Arc::new(Mutex::new(Some(make)));
    let theirs = make.clone();
    let spawned = std::thread::Builder::new().name("larp-pipelines-walker".into()).spawn(move || {
        let taken = theirs.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(make) = taken {
            make();
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "ray tracing: no thread to make a walker's queries on, made here");
        let taken = make.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(make) = taken {
            make();
        }
    }
}

/// The next pipeline for worker `worker`, and whether it was taken under
/// the world's cap ([`world_cap_now`]).
fn next(worker: usize) -> (Arc<Pending>, bool) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let had_capped = queue.capped.contains(&worker);
        if let Some((p, capped)) = queue.pop_capped(worker, world_cap_now()) {
            TAKEN.fetch_add(1, Ordering::Relaxed);
            // Its place under the cap is free: a worker the cap left
            // waiting may take one now.
            if had_capped && !capped {
                AVAILABLE.notify_one();
            }
            return (p, capped);
        }
        queue = AVAILABLE.wait(queue).unwrap_or_else(|e| e.into_inner());
    }
}

// The world's cap (`LARP_PIPELINE_WORLD_CAP`): adapted from Androtim/MiniXS
// 2bf3d24 (#465), b33d725 (#501) and c7ae275 (#490),
// crates/larp-gpu/src/pipeline/make.rs (`in_world_worker_cap`,
// `set_worker_priority`), GPL-3.0-or-later. There a worker past the cap
// parks whatever is queued; here the cap is on what is taken, and only on
// pipelines nothing asked for, so a draw's ask is never parked behind it.

/// `LARP_PIPELINE_WORLD_CAP`: with the title in its world
/// ([`in_world_now`]), at most this many workers make pipelines nothing
/// asked for (the earlier runs' list, the title's creations not drawn yet,
/// quad mask variants), at the lowest priority; the rest take only what a
/// draw asks for, at their usual priority and boost. Off by default: a
/// worker of the cap at the lowest priority can hold what a draw's pipeline
/// waits for (a shader both use, translated once on whichever thread comes
/// first; the driver's compiler), which no boost reaches.
fn world_cap() -> Option<usize> {
    static CAP: OnceLock<Option<usize>> = OnceLock::new();
    *CAP.get_or_init(|| {
        let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
        let raw = std::env::var("LARP_PIPELINE_WORLD_CAP").ok();
        let cap = parse_world_cap(raw.as_deref(), logical);
        if let Some(cap) = cap {
            tracing::info!(
                cap,
                logical,
                "pipelines (LARP_PIPELINE_WORLD_CAP): in the world, at most this many workers make pipelines nothing asked for, at the lowest priority"
            );
        } else if raw.as_deref().is_some_and(|v| !v.trim().is_empty() && !is_off(v)) {
            tracing::warn!(value = raw.as_deref().unwrap_or(""), "pipelines: LARP_PIPELINE_WORLD_CAP not understood, no cap");
        }
        cap
    })
}

fn is_off(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "off" | "no" | "false")
}

/// The value of `LARP_PIPELINE_WORLD_CAP`: unset, empty, `0`/`off`: no cap;
/// `on`: [`default_world_cap`]; a number: that many (1 to 32).
fn parse_world_cap(value: Option<&str>, logical: usize) -> Option<usize> {
    let value = value.map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty())?;
    if is_off(&value) {
        return None;
    }
    match value.as_str() {
        "on" | "yes" | "true" => Some(default_world_cap(logical)),
        n => n.parse::<usize>().ok().filter(|&n| n > 0).map(|n| n.min(32)),
    }
}

/// The cap with `LARP_PIPELINE_WORLD_CAP=on`: a sixth of the logical
/// processors, 1 to 3 (MiniXS b33d725).
fn default_world_cap(logical: usize) -> usize {
    (logical / 6).clamp(1, 3)
}

/// Whether the title is in its world: its render phases are built
/// ([`wait_until_all_made`] returned), it is not building them again and
/// not held at its menu. Before that, and whenever the title waits for
/// every queued pipeline, there is no cap.
fn in_world(hold: bool, at_phases: bool, phases_done: bool) -> bool {
    phases_done && !hold && !at_phases
}

pub(super) fn in_world_now() -> bool {
    in_world(
        HOLD.load(Ordering::Relaxed),
        AT_PHASES.load(Ordering::Relaxed),
        PHASES_DONE.load(Ordering::Relaxed),
    )
}

/// The world's cap now ([`world_cap`]): `None` outside the world.
fn world_cap_now() -> Option<usize> {
    world_cap().filter(|_| in_world_now())
}

/// How many workers make pipelines: three quarters of the logical
/// processors, 2 to 24. A worker is busy for the whole of a compile (the
/// driver's compiler runs on the calling thread), and the whole set is
/// made while the title stands at its menu ([`holding_input`]), where it
/// has little to do itself. On a 32-thread PC (16 cores) the
/// driver's compiles run side by side, at a cost each: the 176 compute
/// pipelines over 0.2 s that one run made one or two at a time took 344 s
/// there, 427 s with eight in flight (1.24 times as long each)
/// and 710 s with 24 (an offline warm of that time on an empty cache, our
/// translation on the same threads, 2.06 times): 8 / 1.24 = 6.5 and
/// 24 / 2.06 = 11.7 compiles' worth at once. Offline, 32 threads made the
/// 83,579 listed pipelines anew in 253 s.
///
/// Fewer on a PC with less memory ([`default_workers_for`]), and more
/// while the title is held at its menu ([`hold_workers_for`]): the second
/// count, of which those past the first leave when the hold ends.
/// `LARP_PRELOAD_THREADS` (or `LARP_PRELOAD_CPU`) sets one count for both:
/// `low`, `medium`, `high`, `max` or a number. Such a count is not cut to
/// what the memory lets ([`memory_cap`]): the launcher asks `high`, and on
/// this PC (63 GB, cap 16) that would take workers away for nothing. The
/// memory gate holds every count instead, asked or not
/// ([`crate::prep::memgate_next`], [`ALLOWED`]): it parks workers only when
/// memory runs short.
///
/// `LARP_PIPELINE_WORKERS` is a name for the same count, read first (larp-amd fdfe2bd8). On an
/// AMD card a count not asked is at most [`AMD_WORKER_CAP`] ([`vendor_capped`]).
fn worker_count() -> (usize, usize) {
    let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
    let ram_gib = total_ram_gib();
    let env_val = std::env::var("LARP_PIPELINE_WORKERS")
        .or_else(|_| std::env::var("LARP_PRELOAD_THREADS"))
        .or_else(|_| std::env::var("LARP_PRELOAD_CPU"))
        .ok();
    let asked = asked_workers(env_val.as_deref(), logical);
    let vendor = crate::amdgen::Vendor::of_host_now();
    let counts = vendor_capped(counts_for(asked, logical, ram_gib), asked.is_some(), vendor);
    let intel_cap = (vendor == crate::amdgen::Vendor::Intel && asked.is_none()).then(|| {
        let shared = crate::host::host().is_some_and(|h| crate::cardcaps::is_shared_memory(&h.device));
        intel_worker_cap(shared, ram_gib)
    });
    let most = intel_cap.unwrap_or(usize::MAX);
    let (workers, while_held) = (counts.0.min(most), counts.1.min(most));
    tracing::info!(
        target: "larp_gpu::host",
        workers,
        while_held,
        logical,
        ram_gib = ?ram_gib,
        memory_gate = crate::prep::memgate_on(),
        vendor = vendor.name(),
        amd_cap = (vendor == crate::amdgen::Vendor::Amd && asked.is_none()).then_some(AMD_WORKER_CAP),
        intel_cap = ?intel_cap,
        "host pipeline workers: started (LARP_PIPELINE_WORKERS / LARP_PRELOAD_THREADS; at most 8 by default on AMD, 2 to 6 on Intel)"
    );
    (workers, while_held)
}

/// The most pipeline workers an AMD card gets by default: AMD's driver compiler (amdxc64) crashed
/// more often with many pipelines compiled at once. Port of iceboerg00/larp-amd 76d0bb80 (from
/// gamingwithhomie/larp v1.1.12-amd, larp #208), GPL-3.0-or-later.
const AMD_WORKER_CAP: usize = 8;

/// The most pipeline workers an Intel card gets where no count was asked (a word that is no count,
/// as `auto`, asks none): its compiler takes much of the PC's memory for each pipeline in flight.
/// Two on an integrated GPU (`shared`: its memory is the PC's), else by the PC's memory. The
/// numbers are VIctory Bogdy 2.7.0's, the code ours; FAVELA (22/12), UNTESTED on an Arc card.
fn intel_worker_cap(shared: bool, ram_gib: Option<u64>) -> usize {
    match ram_gib {
        _ if shared => 2,
        // (a PC sold with 16 GB says 15, one with 24 says 23)
        None | Some(0..=16) => 3,
        Some(17..=24) => 4,
        Some(_) => 6,
    }
}

/// The worker counts `counts` for a card of `vendor`: on AMD, where the count was not asked
/// (`asked`), both at most [`AMD_WORKER_CAP`]; anything asked, and every other card, as they are.
fn vendor_capped(counts: (usize, usize), asked: bool, vendor: crate::amdgen::Vendor) -> (usize, usize) {
    if asked || vendor != crate::amdgen::Vendor::Amd {
        return counts;
    }
    (counts.0.min(AMD_WORKER_CAP), counts.1.min(AMD_WORKER_CAP))
}

/// The count `LARP_PRELOAD_THREADS` asks (`value`) on `logical` processors.
fn asked_workers(value: Option<&str>, logical: usize) -> Option<usize> {
    match value.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("low") => Some((logical / 4).max(1)),
        Some("medium" | "med") => Some((logical / 2).max(2)),
        Some("high") => Some((logical * 3 / 4).clamp(2, 24)),
        Some("max" | "full") => Some(logical.clamp(2, 32)),
        Some(n) => n.parse::<usize>().ok().map(|v| v.clamp(1, 32)),
        None => None,
    }
}

/// The workers outside a part and in one: what was asked for both, else
/// the defaults for the processors and memory.
fn counts_for(asked: Option<usize>, logical: usize, ram_gib: Option<u64>) -> (usize, usize) {
    match asked {
        Some(n) => (n, n),
        None => (default_workers_for(logical, ram_gib), hold_workers_for(logical, ram_gib)),
    }
}

/// Installed physical RAM in GiB (rounded down), or `None` if unavailable.
fn total_ram_gib() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    // SAFETY: `dwLength` is initialized to the struct's exact size.
    if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 && mem.ullTotalPhys > 0 {
        Some(mem.ullTotalPhys >> 30)
    } else {
        None
    }
}

/// Default pipeline compiler worker count: scaled to CPU threads AND capped by
/// physical RAM so concurrent D3D12 driver compiles (~400–600 MB working set each)
/// do not exhaust system memory or thrash the pagefile on 16–32 GiB PCs.
///
/// Measured on 12 threads with 32 GiB, the whole set made anew (83,961
/// pipelines, the driver's own cache empty): 8 workers 2,104 s and 9.9 GB
/// private at most, 9 workers 1,854 s and 9.5 GB, 12 workers 1,723 s and
/// 11.5 GB with 13 GB of the PC's memory still free.
fn default_workers_for(logical: usize, ram_gib: Option<u64>) -> usize {
    let cpu_target = (logical * 3 / 4).clamp(2, 24);
    cpu_target.min(memory_cap(ram_gib)).max(2)
}

/// The most workers a PC's memory lets compile at once.
fn memory_cap(ram_gib: Option<u64>) -> usize {
    // (A PC sold with n GiB reports a little under it: 31 for 32.)
    match ram_gib {
        Some(gb) if gb <= 16 => 4,
        Some(gb) if gb <= 24 => 6,
        Some(gb) if gb <= 32 => 12,
        Some(gb) if gb <= 64 => 16,
        Some(_) => 24,
        None => 8,
    }
}

/// How many workers make pipelines while the title is held at its menu
/// ([`holding_input`]): one for each logical processor, up to 24 and to what
/// the memory lets ([`memory_cap`]). The title draws its menu and nothing
/// else then, and the workers stay below its threads' priority.
fn hold_workers_for(logical: usize, ram_gib: Option<u64>) -> usize {
    logical.clamp(2, 24).min(memory_cap(ram_gib)).max(default_workers_for(logical, ram_gib))
}

/// Whether worker `index` stands aside: one of those only the hold has
/// ([`hold_workers_for`]), while no part is prepared (`preparing`).
fn leaves(index: usize, steady: usize, preparing: bool) -> bool {
    index >= steady && !preparing
}

/// Whether a part of the opening is prepared now: the hold at the menu, or
/// the title's render phases from the detour's call to their end.
fn preparing() -> bool {
    HOLD.load(Ordering::Relaxed) || AT_PHASES.load(Ordering::Relaxed) || crate::prep::in_phases()
}

/// Whether worker `i` (of `steady` outside a part) parks before taking
/// work: one only a part has, outside one ([`leaves`]), or one past what the
/// memory gate allows now ([`ALLOWED`]) or the user's limit on the processor
/// does ([`cpu_allowed`]).
fn parks(i: usize, steady: usize) -> bool {
    parks_with(i, steady, preparing(), ALLOWED.load(Ordering::Relaxed).min(cpu_allowed()))
}

/// The logical processors, once.
fn logical_processors() -> usize {
    static LOGICAL: OnceLock<usize> = OnceLock::new();
    *LOGICAL.get_or_init(|| std::thread::available_parallelism().map_or(4, |n| n.get()))
}

/// How many workers the user's limit on the processor lets take work
/// (`crate::prep::cpu_limit`; `usize::MAX` at 100%).
fn cpu_allowed() -> usize {
    crate::prep::cpu_workers(crate::prep::cpu_limit(), logical_processors())
}

/// The workers that take work under the memory gate and a limit of `pct`
/// percent, of `started` started.
fn active_under(pct: u8, started: usize, gate: usize, logical: usize) -> usize {
    started.min(gate).min(crate::prep::cpu_workers(pct, logical))
}

/// The user's limit on the processor went from `old` to `new` percent: those
/// it lets back are woken at once, those past it park at their next pipeline
/// ([`parks`]); the estimate of the time left follows (`crate::prep::eta_rescale`).
pub(super) fn cpu_limit_changed(old: u8, new: u8) {
    let started = STARTED_WORKERS.load(Ordering::Relaxed);
    let gate = ALLOWED.load(Ordering::Relaxed);
    let logical = logical_processors();
    let (before, after) = (active_under(old, started, gate, logical), active_under(new, started, gate, logical));
    if new > old {
        wake_parked();
    }
    crate::prep::eta_rescale(before, after);
    tracing::info!(
        target: "larp_gpu::host",
        "prep: cpu limit {new}% -> workers active={after} of={started} (was {old}%: {before}; logical={logical})"
    );
}

/// [`parks`], pure: `preparing` a part, `allowed` by the memory gate.
fn parks_with(i: usize, steady: usize, preparing: bool, allowed: usize) -> bool {
    leaves(i, steady, preparing) || i >= allowed
}

/// Workers parked now ([`park`]).
static PARKED: AtomicU64 = AtomicU64::new(0);

/// Workers started and not parked now (`crate::prep_only`'s status).
pub(crate) fn workers_active() -> u64 {
    WORKERS.load(Ordering::Relaxed).saturating_sub(PARKED.load(Ordering::Relaxed))
}
static PARK: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// Parks worker `i` until it may work again ([`parks`]): its place under
/// the world's cap is given up first; it still counts among the workers.
/// Woken by [`wake_parked`], and looks again each second.
fn park(i: usize, steady: usize) {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done(i);
    if world_cap().is_some() {
        // (its place under the world's cap, if it had one)
        AVAILABLE.notify_one();
    }
    PARKED.fetch_add(1, Ordering::Relaxed);
    let (lock, wake) = &PARK;
    let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
    while parks(i, steady) {
        held = wake.wait_timeout(held, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
    }
    drop(held);
    PARKED.fetch_sub(1, Ordering::Relaxed);
}

/// Parked workers look again now (a part begins, the memory gate opens).
fn wake_parked() {
    let (lock, wake) = &PARK;
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    wake.notify_all();
}

/// How many workers the memory gate lets take work (`usize::MAX`: all;
/// `LARP_MEMGATE=0`: never fewer). Set by the progress thread
/// ([`crate::prep::memgate_next`]).
static ALLOWED: AtomicUsize = AtomicUsize::new(usize::MAX);
/// The workers started ([`workers`]), for the memory gate's most.
static STARTED_WORKERS: AtomicUsize = AtomicUsize::new(0);

/// Starts the workers ([`worker_count`]) on first use.
fn workers() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(|| {
        let mut running = false;
        let (steady, while_held) = worker_count();
        for i in 0..while_held {
            let spawned = std::thread::Builder::new()
                .name(format!("larp-pipelines-{i}"))
                .spawn(move || {
                    register_worker(i);
                    // Its lock and mark ([`PRIORITY_LOCKS`], [`BOOSTED`]); a
                    // worker past them has its own, which no waiter raises by.
                    let spare = (Mutex::new(()), AtomicU8::new(BOOST_NONE));
                    let (lock, mark) = match (PRIORITY_LOCKS.get(i), BOOSTED.get(i)) {
                        (Some(lock), Some(mark)) => (lock, mark),
                        _ => (&spare.0, &spare.1),
                    };
                    let mut raised: Option<OwnPriority> = None;
                    // The cores it leaves to the PC now ([`apply_headroom`]).
                    let mut headroom = 0usize;
                    loop {
                        // Parked, not gone: one only the hold has, between
                        // the parts and in play, comes back for the second
                        // part; any past what the memory gate allows waits
                        // for memory ([`parks`]).
                        if parks(i, steady) {
                            park(i, steady);
                            continue;
                        }
                        let asked = Instant::now();
                        let (p, capped) = next(i);
                        // A draw asked for it before this worker took it: a
                        // title thread may be waiting for it since it was
                        // queued, and found no maker to raise then
                        // ([`until_made`] raises at each wake, and the next
                        // wake may be this pipeline made). Raised from the
                        // start, and set back after it ([`after_made`]).
                        if boost_on_pop(lock, mark, &p, || set_own_thread_priority(true)) {
                            BOOSTS.fetch_add(1, Ordering::Relaxed);
                        }
                        // Below the title's own threads (loading, recording),
                        // but not while it is held at its menu, where it has
                        // little to do ([`raise_in_hold`]); the lowest for one
                        // taken under the world's cap ([`world_cap`]); not
                        // over a raise a waiter made meanwhile
                        // ([`set_own_priority`]).
                        let want = own_priority(raised_now(preparing(), raise_in_hold()), capped);
                        raised = set_own_priority(lock, mark, raised, want, |level| {
                            set_own_thread_level(level);
                        });
                        // Fewer cores while the loading screen is in front, if
                        // asked; never for a pipeline a draw waits for (raised
                        // for it, at its pop or by the waiter meanwhile): that
                        // one keeps every core, the wait being what slows the
                        // load most.
                        let waited = mark.load(Ordering::Acquire) == BOOST_RAISED;
                        // In the world, off the frame's cores for one no draw
                        // asked for (`LARP_BG_ECORES`). Changed, the cores
                        // left above are to be chosen again.
                        let place = if super::bgcores::pipelines() {
                            let turned = super::bgcores::worker(i, lock, || {
                                mark.load(Ordering::Acquire) != BOOST_RAISED
                                    // (one that can be let off)
                                    && WORKER_HANDLES.get(i).is_some_and(|h| h.load(Ordering::Acquire) != 0)
                                    && p.asked.load(Ordering::Relaxed) == u64::MAX
                                    && in_world_now()
                            });
                            if turned.changed {
                                headroom = 0;
                            }
                            turned.place
                        } else {
                            None
                        };
                        let any_core = waited || place.is_some();
                        headroom = apply_headroom(headroom, if any_core { 0 } else { HEADROOM.load(Ordering::Relaxed) });
                        let began = Instant::now();
                        BUSY.fetch_add(1, Ordering::Relaxed);
                        let made_ns = {
                            // Cleared however `make` ends: no stale maker
                            // for a waiter to raise. A panic is caught: the
                            // pipeline is answered as none, its waiters woken
                            // ([`made_after_panic`]), and the counts below run.
                            let _making = Making::new(&p.maker, worker_id(i));
                            make_caught(&p, "a worker")
                        };
                        BUSY.fetch_sub(1, Ordering::Relaxed);
                        drop(place);
                        // Raised by a waiter: only the worker sets itself
                        // back, at its next pipeline ([`after_made`]).
                        raised = after_made(lock, mark, raised);
                        let ns = |d: Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
                        WORKER_NS[0].fetch_add(ns(began - asked), Ordering::Relaxed);
                        WORKER_NS[1].fetch_add(ns(began.elapsed()), Ordering::Relaxed);
                        finished(&p, made_ns);
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "host pipeline workers: one not started");
            } else {
                WORKERS.fetch_add(1, Ordering::Relaxed);
                STARTED_WORKERS.fetch_add(1, Ordering::Relaxed);
                running = true;
            }
        }
        // The user's limit on the processor, from the settings file (FAVELA 13/12).
        let pct = crate::prep::cpu_limit();
        let started = STARTED_WORKERS.load(Ordering::Relaxed);
        let active = active_under(pct, started, ALLOWED.load(Ordering::Relaxed), logical_processors());
        tracing::info!(
            target: "larp_gpu::host",
            "prep: cpu limit {pct}% -> workers active={active} of={started} (prep_cpu_limit; logical={})",
            logical_processors()
        );
        running
    })
}

/// Whether the workers run at normal priority while the title is held at
/// its menu ([`holding_input`]), and below normal only from then on.
/// `LARP_PIPELINE_HOLD_PRIORITY=normal|below`.
fn raise_in_hold() -> bool {
    static RAISE: OnceLock<bool> = OnceLock::new();
    *RAISE.get_or_init(|| parse_raise_in_hold(std::env::var("LARP_PIPELINE_HOLD_PRIORITY").ok().as_deref()))
}

fn parse_raise_in_hold(value: Option<&str>) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("normal" | "1") => true,
        Some("below" | "below_normal" | "0") => false,
        _ => RAISE_IN_HOLD_DEFAULT,
    }
}

const RAISE_IN_HOLD_DEFAULT: bool = false;

/// Whether a worker runs at normal priority for the pipeline it makes next.
fn raised_now(holding: bool, raise_in_hold: bool) -> bool {
    holding && raise_in_hold
}

/// The cores the workers leave to the rest of the PC now ([`set_headroom`]):
/// 0 for none.
static HEADROOM: AtomicUsize = AtomicUsize::new(0);

/// While the loading screen is in front (`on`), the workers leave `cores`
/// of the fastest cores to the rest of the PC (the desktop, the mouse):
/// each sets its own CPU sets before its next pipeline ([`apply_headroom`]),
/// a soft affinity the system may still pass over. Off, they have every
/// core again. Off unless `LARP_SPLASH_HEADROOM` asks (`crate::splash`);
/// never a lower priority or an efficiency mode, which would slow the load
/// as minimizing the screen does.
pub(super) fn set_headroom(on: bool, cores: usize) {
    let want = if on { cores } else { 0 };
    if HEADROOM.swap(want, Ordering::Relaxed) != want {
        tracing::info!(cores = want, "host pipeline workers: cores left to the PC while the loading screen is in front (0: every core is theirs again)");
    }
}

/// One logical processor in the system's CPU sets (`GetSystemCpuSetInformation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CpuSet {
    id: u32,
    group: u16,
    /// Its core in its group (`CoreIndex`): the same for a core's two threads.
    core: u8,
    /// `EfficiencyClass`: higher is faster (the performance cores of a hybrid processor).
    class: u8,
}

/// The CPU sets in `bytes` as `GetSystemCpuSetInformation` writes them:
/// records of their own size (`Size`, `Type`; for type 0, `Id` at 8,
/// `Group` at 12, `CoreIndex` at 15, `EfficiencyClass` at 18). Pure.
fn parse_cpu_sets(bytes: &[u8]) -> Vec<CpuSet> {
    let u32_at = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let mut sets = Vec::new();
    let mut at = 0usize;
    while at + 8 <= bytes.len() {
        let size = u32_at(at) as usize;
        if size < 8 || at + size > bytes.len() {
            break;
        }
        if u32_at(at + 4) == 0 && size >= 19 {
            sets.push(CpuSet {
                id: u32_at(at + 8),
                group: u16::from_le_bytes([bytes[at + 12], bytes[at + 13]]),
                core: bytes[at + 15],
                class: bytes[at + 18],
            });
        }
        at += size;
    }
    sets
}

/// The CPU sets a worker keeps when it leaves `cores` cores to the rest of
/// the PC: all but those of the last `cores` of the fastest cores (the
/// highest efficiency class: the performance cores of a hybrid processor;
/// any core of another), both threads of each. Never more than a quarter
/// of the fastest cores nor an eighth of all of them, so the load is never
/// slowed much and the workers keep most of the fastest: 2 on a 275HX
/// (8P+16E), at most 1 on 8 to 15 cores, none on fewer. None when there is
/// nothing to leave. Pure.
fn headroom_sets(sets: &[CpuSet], cores: usize) -> Option<Vec<u32>> {
    if cores == 0 {
        return None;
    }
    let mut all: Vec<(u16, u8)> = sets.iter().map(|s| (s.group, s.core)).collect();
    all.sort_unstable();
    all.dedup();
    let fastest = sets.iter().map(|s| s.class).max()?;
    let mut fast: Vec<(u16, u8)> = sets.iter().filter(|s| s.class == fastest).map(|s| (s.group, s.core)).collect();
    fast.sort_unstable();
    fast.dedup();
    let cores = cores.min(fast.len() / 4).min(all.len() / 8);
    if cores == 0 || all.len() < cores + 2 {
        return None;
    }
    let left: Vec<(u16, u8)> = fast.iter().rev().take(cores).copied().collect();
    let keep: Vec<u32> = sets.iter().filter(|s| !left.contains(&(s.group, s.core))).map(|s| s.id).collect();
    (!keep.is_empty()).then_some(keep)
}

/// The system's CPU sets, read once; none if they could not be.
fn cpu_sets() -> Option<&'static [CpuSet]> {
    static SETS: OnceLock<Option<Vec<CpuSet>>> = OnceLock::new();
    SETS.get_or_init(|| {
        use windows_sys::Win32::System::SystemInformation::GetSystemCpuSetInformation;
        let mut length = 0u32;
        // SAFETY: asks only for the length (no buffer).
        unsafe { GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &mut length, std::ptr::null_mut(), 0) };
        if length == 0 || length > 1 << 20 {
            return None;
        }
        // (In u64s: the records are aligned as the system wants them.)
        let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
        let mut written = 0u32;
        // SAFETY: a buffer of at least `length` bytes, its length given.
        let ok = unsafe { GetSystemCpuSetInformation(buffer.as_mut_ptr().cast(), length, &mut written, std::ptr::null_mut(), 0) } != 0;
        if !ok {
            return None;
        }
        let bytes: Vec<u8> = buffer.iter().flat_map(|w| w.to_le_bytes()).take(written.min(length) as usize).collect();
        let sets = parse_cpu_sets(&bytes);
        tracing::info!(
            sets = sets.len(),
            classes = ?sets.iter().map(|s| s.class).collect::<BTreeSet<_>>(),
            "host pipeline workers: the processor's CPU sets (for the cores left while the loading screen is in front)"
        );
        Some(sets)
    })
    .as_deref()
}

/// Sets the calling worker's CPU sets for `want` cores left (from
/// [`HEADROOM`]) if it changed since `applied` (the count it had): all but
/// the cores left ([`headroom_sets`]), or any core again. The count it has
/// now.
fn apply_headroom(applied: usize, want: usize) -> usize {
    if want == applied {
        return applied;
    }
    let ids = if want == 0 { Some(Vec::new()) } else { cpu_sets().and_then(|sets| headroom_sets(sets, want)) };
    // Nothing to leave on this processor: as it is.
    let Some(ids) = ids else { return want };
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadSelectedCpuSets};
    let list = if ids.is_empty() { std::ptr::null() } else { ids.as_ptr() };
    // SAFETY: our own thread's pseudo handle and a list of its length (none: any core).
    let ok = unsafe { SetThreadSelectedCpuSets(GetCurrentThread(), list, ids.len() as u32) } != 0;
    if !ok {
        tracing::debug!(cores = want, "host pipeline workers: a worker's CPU sets were not set");
    }
    want
}

// Worker boosts: ported from larpcity ecbd66eb (GPL-3.0-or-later,
// Dr.Jumbled), the boost part only (the warm manifest, the seeded catalog
// and the root signature cache are left out).
/// Workers a waiting thread can raise ([`boost_maker`]); any past these
/// keep their own priority throughout.
const BOOSTABLE: usize = 64;

/// Each worker's thread, duplicated with only the rights to set and read
/// its priority ([`register_worker`]); 0 before it starts or if that
/// failed. Never closed: a waiter may hold one it just read, and a closed
/// handle's value can be reused for another object; a thread that left
/// keeps a valid handle its priority calls fail on.
static WORKER_HANDLES: [AtomicUsize; BOOSTABLE] = [const { AtomicUsize::new(0) }; BOOSTABLE];

/// Boost state per worker in [`BOOSTED`]: unboosted, provisionally
/// checking ownership under [`PRIORITY_LOCKS`], or raised to normal priority.
/// Separating `BOOST_CHECKING` from `BOOST_RAISED` keeps `after_made`
/// lock-free when unboosted without letting a stale waiter's provisional
/// check make a live waiter (or `boost_on_pop`) skip raising on its
/// lock-free fast path.
const BOOST_NONE: u8 = 0;
const BOOST_CHECKING: u8 = 1;
const BOOST_RAISED: u8 = 2;

/// Workers raised to normal priority by a thread waiting for the pipeline
/// they make ([`boost_maker`]), until they set themselves back
/// ([`after_made`]). Set and cleared only under the worker's lock
/// ([`PRIORITY_LOCKS`]); read without it only to skip taking it.
static BOOSTED: [AtomicU8; BOOSTABLE] = [const { AtomicU8::new(BOOST_NONE) }; BOOSTABLE];

/// Taken around each change of worker `i`'s priority and of its mark in
/// [`BOOSTED`], by the worker and by the threads that raise it: every
/// priority call on one worker is ordered by it, so a worker never sets
/// itself back over a raise it has not seen, and a raise never lands after
/// the worker is done with the pipeline it was for. Not taken by a worker
/// whose priority stays as it knows it, nor by a waiter that finds it marked.
static PRIORITY_LOCKS: [Mutex<()>; BOOSTABLE] = [const { Mutex::new(()) }; BOOSTABLE];

/// Worker `i`'s id in [`Pending::maker`]: its index plus one.
fn worker_id(i: usize) -> u32 {
    u32::try_from(i + 1).unwrap_or(u32::MAX)
}

/// A worker's own priority for the pipeline it makes ([`own_priority`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OwnPriority {
    /// One taken under the world's cap ([`world_cap`]).
    Lowest,
    BelowNormal,
    /// While the title is held at its menu, if asked ([`raised_now`]).
    Normal,
}

/// A worker's own priority: normal if raised ([`raised_now`]), the lowest
/// for a pipeline taken under the world's cap, else below normal.
fn own_priority(raised: bool, capped: bool) -> OwnPriority {
    if raised {
        OwnPriority::Normal
    } else if capped {
        OwnPriority::Lowest
    } else {
        OwnPriority::BelowNormal
    }
}

/// Sets the calling worker's own priority: normal, or below normal.
/// Whether it was set.
fn set_own_thread_priority(normal: bool) -> bool {
    set_own_thread_level(if normal { OwnPriority::Normal } else { OwnPriority::BelowNormal })
}

/// Sets the calling worker's own priority. Whether it was set.
fn set_own_thread_level(level: OwnPriority) -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_LOWEST,
        THREAD_PRIORITY_NORMAL,
    };
    let priority = match level {
        OwnPriority::Lowest => THREAD_PRIORITY_LOWEST,
        OwnPriority::BelowNormal => THREAD_PRIORITY_BELOW_NORMAL,
        OwnPriority::Normal => THREAD_PRIORITY_NORMAL,
    };
    // SAFETY: a plain call on our own thread's pseudo handle.
    unsafe { SetThreadPriority(GetCurrentThread(), priority) != 0 }
}

/// Keeps worker `i`'s thread handle for [`boost_maker`] (on the worker's own thread).
fn register_worker(i: usize) {
    use windows_sys::Win32::Foundation::{DuplicateHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_LIMITED_INFORMATION,
    };
    let Some(slot) = WORKER_HANDLES.get(i) else { return };
    let mut handle: HANDLE = std::ptr::null_mut();
    // SAFETY: duplicates this thread's pseudo handle into a real one, for
    // this process, with no options.
    let duplicated = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            GetCurrentThread(),
            GetCurrentProcess(),
            &mut handle,
            THREAD_SET_LIMITED_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION,
            0,
            0,
        )
    } != 0;
    if duplicated {
        slot.store(handle as usize, Ordering::Release);
    } else {
        tracing::debug!(worker = i, "host pipeline workers: no handle to raise one by, waits on it are not boosted");
    }
}

/// The worker a thread waiting for a pipeline raises: the one making it
/// (`maker`, its index plus one, [`Pending::maker`]), unless it is made or
/// past [`BOOSTABLE`].
fn boost_target(maker: u32, made: bool) -> Option<usize> {
    let i = usize::try_from(maker).ok()?.checked_sub(1)?;
    (!made && i < BOOSTABLE).then_some(i)
}

/// Raises a worker (`raise`) and marks it raised (`mark`), under its lock
/// (`lock`), if it is not marked yet and still makes the pipeline the raise
/// is for (`still_making`): whether it raised it. A `raise` that fails
/// (false) leaves it unmarked. Once at most, never retried: the worker
/// clears the mark and sets itself back only under the same lock
/// ([`after_made`], [`set_own_priority`]), so no raise lands unmarked after
/// it set itself back, and none outlasts the pipeline it was for.
///
/// `BOOST_CHECKING` is stored before `still_making` looks, as the worker
/// gives the pipeline up ([`Making`]) before it looks at the mark
/// ([`after_made`]), all sequentially consistent: either the worker sees
/// `!= BOOST_NONE` and waits for the lock to clear it, or `still_making`
/// sees the pipeline given up and the mark returns to `BOOST_NONE` with no
/// raise. Because the lock-free fast path only skips on `BOOST_RAISED`, a
/// stale waiter checking an already-finished pipeline never causes a
/// concurrent live waiter or `boost_on_pop` to skip raising.
fn raise_marked(
    lock: &Mutex<()>,
    mark: &AtomicU8,
    still_making: impl FnOnce() -> bool,
    raise: impl FnOnce() -> bool,
) -> bool {
    if mark.load(Ordering::Acquire) == BOOST_RAISED {
        return false;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.load(Ordering::Relaxed) == BOOST_RAISED {
        return false;
    }
    mark.store(BOOST_CHECKING, Ordering::SeqCst);
    if still_making() && raise() {
        mark.store(BOOST_RAISED, Ordering::SeqCst);
        return true;
    }
    mark.store(BOOST_NONE, Ordering::SeqCst);
    false
}

/// A worker's priority as it knows it (`raised`, [`raised_now`]) after a
/// pipeline: forgotten if a waiter raised it meanwhile (`mark`), so the
/// worker sets it again before its next pipeline. Waiters only raise; only
/// the worker lowers itself. Its lock (`lock`) is taken only when
/// `mark != BOOST_NONE`.
fn after_made<T: Copy>(lock: &Mutex<()>, mark: &AtomicU8, raised: Option<T>) -> Option<T> {
    if mark.load(Ordering::SeqCst) == BOOST_NONE {
        return raised;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.swap(BOOST_NONE, Ordering::SeqCst) == BOOST_RAISED { None } else { raised }
}

/// Sets a worker's own priority (`set`, normal if true) to `want` for its
/// next pipeline, unless it has it already as it knows it (`raised`), or a
/// waiter raised it (`mark`): raised, it stays so until [`after_made`].
/// The priority it knows then. Under its lock (`lock`) only to change it,
/// so no waiter's raise falls between the look at the mark and the change.
fn set_own_priority<T: Copy + PartialEq>(
    lock: &Mutex<()>,
    mark: &AtomicU8,
    raised: Option<T>,
    want: T,
    set: impl FnOnce(T),
) -> Option<T> {
    if raised == Some(want) {
        return raised;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.load(Ordering::Relaxed) == BOOST_RAISED {
        return raised;
    }
    set(want);
    Some(want)
}

/// Raises a worker that just took `p` ([`Queue::pop`]) itself (`raise`), if
/// a draw asked for `p` before ([`ready`] marks the ask before it queues it,
/// under the queue's lock): whether it did ([`raise_marked`]). A thread that
/// waits for `p` and looks at its maker later ([`boost_maker`]) finds it
/// marked and leaves it.
fn boost_on_pop(lock: &Mutex<()>, mark: &AtomicU8, p: &Pending, raise: impl FnOnce() -> bool) -> bool {
    p.asked.load(Ordering::Relaxed) != u64::MAX && raise_marked(lock, mark, || true, raise)
}

/// Raises the worker making `p` (`raise`, given its index), through its
/// lock and mark in `locks` and `marks` ([`raise_marked`]): whether it did.
/// Its maker is looked at again under the lock, so a worker that finished
/// `p` or gave it up to another meanwhile is left as it is.
fn boost_maker_in(p: &Pending, locks: &[Mutex<()>], marks: &[AtomicU8], raise: impl FnOnce(usize) -> bool) -> bool {
    let target = || boost_target(p.maker.load(Ordering::SeqCst), p.made.get().is_some());
    let Some(i) = target() else { return false };
    let (Some(lock), Some(mark)) = (locks.get(i), marks.get(i)) else { return false };
    raise_marked(lock, mark, || target() == Some(i), || raise(i))
}

/// Raises the worker making `p` to normal priority, for a thread that waits
/// for it: a below-normal worker is otherwise preempted by the title's own
/// threads while the title's render thread waits on it (priority
/// inversion). Once per worker until it sets itself back ([`after_made`]);
/// never one that is done with `p` ([`boost_maker_in`]).
fn boost_maker(p: &Pending) {
    let raised = boost_maker_in(p, &PRIORITY_LOCKS, &BOOSTED, |i| {
        let handle = WORKER_HANDLES[i].load(Ordering::Acquire);
        // SAFETY: a handle of ours with the right to set the priority, never closed.
        handle != 0
            && unsafe {
                use windows_sys::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_NORMAL};
                // (And on every core again, if kept off the frame's.)
                super::bgcores::let_go(i, handle as *mut std::ffi::c_void);
                SetThreadPriority(handle as windows_sys::Win32::Foundation::HANDLE, THREAD_PRIORITY_NORMAL) != 0
            }
    });
    if raised {
        BOOSTS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Lets every worker kept off the frame's cores (`LARP_BG_ECORES`) run on
/// any, each under its lock ([`super::bgcores::let_go`]).
fn let_workers_go() {
    for (i, (lock, handle)) in PRIORITY_LOCKS.iter().zip(&WORKER_HANDLES).enumerate() {
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let handle = handle.load(Ordering::Acquire);
        if handle != 0 {
            // SAFETY: a handle of ours with the right to set its cores, never
            // closed, and its worker's lock is held.
            unsafe { super::bgcores::let_go(i, handle as *mut std::ffi::c_void) };
        }
    }
}

/// Workers raised by a waiting thread ([`boost_maker`]), since the start.
static BOOSTS: AtomicU64 = AtomicU64::new(0);

/// Gives up a pipeline's maker (`slot`, [`Pending::maker`]) when the worker
/// whose id it holds (`id`, [`worker_id`]) is done with it, however
/// [`Pending::make`] ends. Left to another worker that took it since: one
/// released unasked ([`Pending::release_if_unasked`]) can be asked for,
/// queued and taken again before the worker that released it gets here.
struct Making<'a> {
    slot: &'a AtomicU32,
    id: u32,
}

impl<'a> Making<'a> {
    fn new(slot: &'a AtomicU32, id: u32) -> Self {
        Self { slot, id }
    }
}

impl Drop for Making<'_> {
    fn drop(&mut self) {
        // Sequentially consistent, before the worker looks at its mark
        // ([`raise_marked`]).
        let _ = self.slot.compare_exchange(self.id, 0, Ordering::SeqCst, Ordering::SeqCst);
    }
}


/// The workers' time since the start, in ns: waiting for a pipeline to
/// make, and making them (of which the translations' and the host's are
/// `TRANSLATION_NS` and the blobs' counts). Read by [`say_drained`].
static WORKER_NS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The most pipelines waiting at once since the workers last ran out.
static PEAK: AtomicU64 = AtomicU64::new(0);

/// The workers ran out of work: the "host pipelines: all made" line, after
/// a batch of 10 or more.
fn say_drained() {
    use super::blobs::{LOADED, MADE};
    if PEAK.swap(0, Ordering::Relaxed) >= 10 {
        tracing::debug!(
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed),
            made_with_walks_first = WALKS_FIRST.load(Ordering::Relaxed),
            queries_translated_by_title_threads = crate::shader_cache::QUERIES_ON_TITLE.load(Ordering::Relaxed),
            kept_for_draws = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
            kept_compute = KEPT_COMPUTE.load(Ordering::Relaxed),
            released_unasked = RELEASED.load(Ordering::Relaxed),
            not_made_blob_on_disk = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
            lasting_waits_kept = KEPT[0].load(Ordering::Relaxed),
            lasting_waits_lost = KEPT[1].load(Ordering::Relaxed),
            lasting_wait_ms = KEPT_MS.load(Ordering::Relaxed),
            created_graphics = CREATED[0].load(Ordering::Relaxed),
            created_compute = CREATED[1].load(Ordering::Relaxed),
            short_wait_episodes = SHORT[0].load(Ordering::Relaxed),
            short_wait_episode_ms = SHORT[1].load(Ordering::Relaxed),
            watchdog_feeds = FEEDS.load(Ordering::Relaxed),
            resident_gb = format_args!("{:.1}", crate::host::private_resident() as f64 / 1e9),
            workers_waiting_s = WORKER_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            workers_making_s = WORKER_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            translating_s = super::TRANSLATION_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            waiting_for_translations_s =
                super::TRANSLATION_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            "host pipelines: all made"
        );
    }
}

/// Breakable-glass alpha prepass pixel shader that crashes AMD's `amdxc64`
/// shader compiler on RX 9060 XT / 9070 XT (RDNA 4), and hangs it on RDNA 2. Skipped on
/// AMD GPUs unless `LARP_AMD_GLASS_PREPASS=1`, but on RDNA 3 (RX 7000), where it is made since
/// 22/12 unless `0`: without it the breakable glass has no depth of its own. (The rule by
/// generation is skuza-oss/vodka 0.9.0's, `vendor.rs`, GPL-3.0-or-later; UNTESTED here.)
const AMD_GLASS_PREPASS: &str = "cad3ecfdcdcf2a7d";

/// FAVELA (30/12, `LARP_RTX50_SKIP_GLASS=1`, off): the breakable-glass program Clancy's
/// `pipelines.rs` (GPL-3.0-or-later) leaves out on RTX 50 cards, where its author saw it hang the card
/// (0x887A0006) in car crashes. For finding out only: its glass is missing from the picture.
const RTX50_GLASS: &str = "aad44729dfb5ab59";

/// Shader hashes whose pipelines are skipped via `LARP_LEAVE_OUT=<hash>[,...]`, and [`RTX50_GLASS`]
/// where it is asked for.
fn leave_out() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        std::env::var("LARP_LEAVE_OUT")
            .unwrap_or_default()
            .split(',')
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .chain((larp_core::switch::asked("LARP_RTX50_SKIP_GLASS") == Some(true)).then(|| RTX50_GLASS.to_owned()))
            .collect()
    })
}

/// Whether [`AMD_GLASS_PREPASS`] is left out on a card of `vendor` and PCI device id `device`, with
/// `LARP_AMD_GLASS_PREPASS` at `value`.
fn glass_left_out_for(value: Option<&str>, vendor: crate::amdgen::Vendor, device: u32) -> bool {
    use crate::amdgen::{AmdGen, Vendor};
    vendor == Vendor::Amd
        && match value.map(str::trim) {
            Some("1") => false,
            Some("0") => true,
            _ => {
                let asked = crate::amdgen::parse_asked(std::env::var("LARP_AMD_GEN").ok().as_deref());
                crate::amdgen::generation_for(vendor, device, asked) != Some(AmdGen::Rdna3)
            }
        }
}

fn amd_glass_left_out(shaders: &[Arc<Shader>]) -> bool {
    if !shaders.iter().any(|s| s.hash.eq_ignore_ascii_case(AMD_GLASS_PREPASS)) {
        return false;
    }
    static OUT: OnceLock<bool> = OnceLock::new();
    *OUT.get_or_init(|| {
        let ids = crate::host::host().and_then(|h| h.adapter_ids());
        let vendor = ids.map_or(crate::amdgen::Vendor::Other, |(vendor, _)| crate::amdgen::Vendor::of(vendor));
        let out = glass_left_out_for(
            std::env::var("LARP_AMD_GLASS_PREPASS").ok().as_deref(),
            vendor,
            ids.map_or(0, |(_, device)| device),
        );
        tracing::info!(
            target: "larp_gpu::host",
            left_out = out,
            "the breakable glass's depth pass (LARP_AMD_GLASS_PREPASS: made on RX 7000 and other makers' cards)"
        );
        out
    })
}

/// Mesh program at whose `DispatchMesh` AMD's RX 9000 driver loses the device (page fault,
/// 0x887A0006): every GPU crash record with breadcrumbs from an RX 9000 card that stopped at one
/// of two programs stopped at this one or at [`AMD_MESH_ASKED`] (larp-amd #65 on an RX 9060 XT,
/// the gun shop; wizardslop #10). Left out by default on an RX 9000 card ([`amd_leave_out`]).
///
/// `LARP_AMD_LEAVE_OUT`: port of iceboerg00/larp-amd a8ec6b5a (cherry-pick of 6d86e7c7),
/// GPL-3.0-or-later; adapted on 2026-12-14 for FAVELA (the card's generation from
/// `crate::amdgen`, the proof line under `larp_gpu::host`).
const AMD_MESH_RX9000: &str = "06a8af4c912176a2";

/// The other mesh program such records stopped at (larp-amd #68 on an RX 9070 XT). Fewer reports:
/// left out only when `LARP_AMD_LEAVE_OUT` names it.
const AMD_MESH_ASKED: &str = "4cc64e0e379e2541";

/// The programs `LARP_AMD_LEAVE_OUT` leaves out on an AMD card: unset or `default`,
/// [`AMD_MESH_RX9000`] on an RX 9000 card and none on others; `off` (or `0`, `none`), none; else a
/// list of `default`, `on` (or `1`: that program on any AMD card, an RX 7000 too) and 16-digit
/// hashes, as `default,4cc64e0e379e2541`. A list without `default` replaces it.
fn amd_leave_out_list(value: Option<&str>, rx9000: bool) -> Vec<String> {
    let value = value.map(str::trim).filter(|v| !v.is_empty()).unwrap_or("default");
    if matches!(value.to_ascii_lowercase().as_str(), "off" | "0" | "none") {
        return Vec::new();
    }
    let mut list = Vec::new();
    for token in value.split(',').map(|t| t.trim().to_ascii_lowercase()) {
        let add = match token.as_str() {
            "default" if rx9000 => AMD_MESH_RX9000.to_owned(),
            "default" => continue,
            "on" | "1" => AMD_MESH_RX9000.to_owned(),
            h if h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()) => token,
            _ => continue,
        };
        if !list.contains(&add) {
            list.push(add);
        }
    }
    list
}

/// [`amd_leave_out_list`] for a card of `vendor` with PCI device id `device`: none on a card that
/// is not AMD's, whatever is asked.
fn amd_leave_out_for(value: Option<&str>, vendor: crate::amdgen::Vendor, device: u32) -> Vec<String> {
    if vendor != crate::amdgen::Vendor::Amd {
        return Vec::new();
    }
    amd_leave_out_list(value, crate::amdgen::rx9000(device))
}

/// [`amd_leave_out_for`] for this host, said once in the log (`larp_gpu::host`).
fn amd_leave_out() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        let made = if cfg!(test) { crate::host::host_if_made() } else { crate::host::host() };
        let (vendor, device) = made
            .and_then(|h| h.adapter_ids())
            .map_or((crate::amdgen::Vendor::Other, 0), |(v, d)| (crate::amdgen::Vendor::of(v), d));
        let list = amd_leave_out_for(std::env::var("LARP_AMD_LEAVE_OUT").ok().as_deref(), vendor, device);
        tracing::info!(
            target: "larp_gpu::host",
            vendor = vendor.name(),
            device = %format_args!("{device:#06x}"),
            left_out = ?list,
            "pipelines: AMD programs left out (LARP_AMD_LEAVE_OUT: default 06a8af4c912176a2 on RX 9000 only; none on other cards)"
        );
        list
    })
}

/// Why [`amd_leave_out`] leaves `hash` out, for the log.
fn amd_leave_out_why(hash: &str) -> &'static str {
    match hash {
        AMD_MESH_RX9000 => {
            "AMD RX 9000: the driver loses the device at this mesh program's dispatch (LARP_AMD_LEAVE_OUT=off draws it)"
        }
        AMD_MESH_ASKED => "AMD: named in LARP_AMD_LEAVE_OUT (mesh program of a second crash record)",
        _ => "AMD: named in LARP_AMD_LEAVE_OUT",
    }
}

/// The driver-crash workarounds that leave a pipeline out: never overridden
/// by the culling guard.
fn crash_left_out(shaders: &[Arc<Shader>]) -> Option<&'static str> {
    if let Some(s) = shaders.iter().find(|s| amd_leave_out().iter().any(|h| s.hash.eq_ignore_ascii_case(h))) {
        return Some(amd_leave_out_why(&s.hash.to_ascii_lowercase()));
    }
    if amd_glass_left_out(shaders) {
        return Some("AMD amdxc64 breakable-glass prepass crash workaround (LARP_AMD_GLASS_PREPASS=1 keeps it)");
    }
    None
}

/// [`left_out`] with its inputs given. A crash workaround (`crash`) stays
/// authoritative; the culling guard (`crate::cullfirst`) overrides only the
/// diagnostic `LARP_LEAVE_OUT`, so a producer of the culling chain cannot
/// stay absent from it (larpcity/larp#6576).
fn left_out_from(shaders: &[Arc<Shader>], leave_out: &[String], crash: Option<&'static str>) -> Option<&'static str> {
    if crash.is_some() {
        return crash;
    }
    if super::requires_cull_wait(shaders) {
        return None;
    }
    if !leave_out.is_empty() && shaders.iter().any(|s| leave_out.contains(&s.hash)) {
        return Some("named in LARP_LEAVE_OUT");
    }
    None
}

/// The `LARP_LEAVE_OUT` hash the culling guard overrides for `shaders`, if any.
fn ignored_culling_leave_out_hash<'a>(shaders: &'a [Arc<Shader>], hashes: &[String]) -> Option<&'a str> {
    if hashes.is_empty() || !super::requires_cull_wait(shaders) {
        return None;
    }
    shaders.iter().find(|s| hashes.contains(&s.hash)).map(|s| s.hash.as_str())
}

fn left_out(shaders: &[Arc<Shader>]) -> Option<&'static str> {
    static WARNED_CULL_LEAVE_OUT: OnceLock<()> = OnceLock::new();
    let hashes = leave_out();
    let crash = crash_left_out(shaders);
    if crash.is_none()
        && let Some(hash) = ignored_culling_leave_out_hash(shaders, hashes)
    {
        WARNED_CULL_LEAVE_OUT.get_or_init(|| {
            tracing::warn!(
                hash,
                "pipelines: LARP_LEAVE_OUT entry is ignored for a dependent culling pipeline while LARP_CULL_FIRST \
                 is enabled; set LARP_CULL_FIRST=0 to allow diagnostic skipping (said once)"
            );
        });
    }
    left_out_from(shaders, hashes, crash)
}

/// `LARP_PRELOAD=1` (off unless set): the run only makes the pipelines the
/// list of earlier runs names, then leaves before any input, once the
/// list and the blobs are on disk; the next start finds them all and its
/// hold at the menu is short. `LARP_PRELOAD_FLUSH_S` (default 120): how long
/// it waits at most for the blob writer before leaving.
fn preload_done(made: u64) {
    super::blobs::save_created();
    // The blobs are written by their own thread: until it has none left.
    let limit = Duration::from_secs(
        std::env::var("LARP_PRELOAD_FLUSH_S").ok().and_then(|s| s.parse().ok()).unwrap_or(PRELOAD_FLUSH_S),
    );
    let began = Instant::now();
    while !flushed(super::blobs::queued_writes(), began.elapsed(), limit) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let not_written = super::blobs::queued_writes();
    tracing::info!(made, blobs_not_written = not_written, "pipelines: preload done, leaving");
    std::process::exit(0);
}

const PRELOAD_FLUSH_S: u64 = 120;

/// Whether a preload run leaves: the blob writer has none queued (and had
/// a moment to be handed the last), or `limit` has passed. With a fixed
/// wait of 10 s a run of 12 workers left 5,722 of 74,632 blobs unwritten.
fn flushed(queued: u64, waited: Duration, limit: Duration) -> bool {
    waited >= limit || (queued == 0 && waited >= Duration::from_secs(1).min(limit))
}
#[cfg(test)]
mod tests {
    use super::*;

    /// `LARP_FAST_COMMIT`: the cheap reading gives the limit and the commit the per-process one
    /// gives, give or take what changed between the two calls.
    #[test]
    fn fast_commit_sample_matches_the_per_process_one() {
        let (Some(slow), Some(fast)) = (SystemCommit::sample_by_processes(), SystemCommit::sample_fast()) else {
            panic!("a commit reading failed");
        };
        let near = |a: u64, b: u64, by: u64| a.abs_diff(b) <= by;
        assert!(near(slow.limit, fast.limit, 256 << 20), "limits {} and {}", slow.limit, fast.limit);
        assert!(near(slow.used, fast.used, 2 << 30), "commit {} and {}", slow.used, fast.used);
    }

    /// larpcity/larp#6576: only a base culling pipeline skips the budget;
    /// its quad mask variant (the real `Pending::quad_of`) and an ordinary
    /// pipeline keep it.
    #[test]
    fn culling_chain_bypasses_first_use_wait_budget_only_for_base_pipeline() {
        let base = Arc::new(Pending::new(vec![shader_with_cull("compute", "cull", true)], None));
        assert!(first_use_waits_in_full(&base));
        let quad = Pending::quad_of(&base);
        assert!(!first_use_waits_in_full(&quad));
        let ordinary = Pending::new(vec![shader_with_cull("compute", "ordinary", false)], None);
        assert!(!first_use_waits_in_full(&ordinary));
    }

    #[test]
    fn culling_guard_identifies_only_leave_out_hashes_it_ignores() {
        let culling = [shader_with_cull("compute", "0123456789abcdef", true)];
        let matching = vec!["0123456789abcdef".to_owned()];
        assert_eq!(ignored_culling_leave_out_hash(&culling, &matching), Some("0123456789abcdef"));

        let unrelated = [shader_with_cull("compute", "0123456789abcdef", false)];
        assert_eq!(ignored_culling_leave_out_hash(&unrelated, &matching), None);

        let other_hash = vec!["fedcba9876543210".to_owned()];
        assert_eq!(ignored_culling_leave_out_hash(&culling, &other_hash), None);
    }

    #[test]
    fn culling_chain_overrides_leave_out_but_not_crash_workarounds() {
        const GLASS: &str = "AMD amdxc64 breakable-glass prepass crash workaround (LARP_AMD_GLASS_PREPASS=1 keeps it)";
        let cull = [shader_with_cull("compute", "0123456789abcdef", true)];
        let hashes = vec!["0123456789abcdef".to_owned()];
        assert_eq!(left_out_from(&cull, &hashes, None), None);
        assert_eq!(left_out_from(&cull, &[], Some(GLASS)), Some(GLASS));

        let ordinary = [shader_with_cull("compute", "0123456789abcdef", false)];
        assert_eq!(left_out_from(&ordinary, &hashes, None), Some("named in LARP_LEAVE_OUT"));
        assert_eq!(left_out_from(&ordinary, &[], Some(GLASS)), Some(GLASS));
        assert_eq!(left_out_from(&ordinary, &[], None), None);
    }

    /// FAVELA 13/12: the user's limit on the processor bounds the workers that take work, as
    /// the memory gate does: at 50% of 16 logical processors 8 of 12 started take work, the
    /// rest park at their next pipeline; at 100% all do; never fewer than 2.
    #[test]
    fn the_cpu_limit_parks_the_workers_past_its_share() {
        assert_eq!(active_under(100, 12, usize::MAX, 16), 12);
        assert_eq!(active_under(50, 12, usize::MAX, 16), 8);
        assert_eq!(active_under(80, 24, usize::MAX, 24), 19);
        assert_eq!(active_under(90, 24, usize::MAX, 24), 22);
        assert_eq!(active_under(50, 12, 4, 16), 4, "the memory gate's bound when lower");
        assert_eq!(active_under(50, 12, usize::MAX, 2), 2, "never below 2");
        // Live: a worker past the share parks before its next pipeline, one inside it does not.
        let allowed = usize::MAX.min(crate::prep::cpu_workers(50, 16));
        assert!(parks_with(8, 12, true, allowed));
        assert!(!parks_with(7, 12, true, allowed));
        assert!(!parks_with(11, 12, true, usize::MAX.min(crate::prep::cpu_workers(100, 16))));
    }

    /// A CPU set record as `GetSystemCpuSetInformation` writes it (32 bytes).
    fn cpu_set_record(id: u32, group: u16, logical: u8, core: u8, class: u8) -> Vec<u8> {
        let mut r = vec![0u8; 32];
        r[0..4].copy_from_slice(&32u32.to_le_bytes());
        r[4..8].copy_from_slice(&0u32.to_le_bytes());
        r[8..12].copy_from_slice(&id.to_le_bytes());
        r[12..14].copy_from_slice(&group.to_le_bytes());
        r[14] = logical;
        r[15] = core;
        r[18] = class;
        r
    }

    /// A Core Ultra 9 275HX as the system lists it: 8 performance cores
    /// (class 1, one thread each) then 16 efficiency cores (class 0).
    fn arrow_lake() -> Vec<CpuSet> {
        let mut bytes = Vec::new();
        for i in 0..24u8 {
            bytes.extend(cpu_set_record(256 + u32::from(i), 0, i, i, u8::from(i < 8)));
        }
        parse_cpu_sets(&bytes)
    }

    #[test]
    fn the_cpu_sets_are_read_as_the_system_writes_them() {
        let sets = arrow_lake();
        assert_eq!(sets.len(), 24);
        assert_eq!(sets[0], CpuSet { id: 256, group: 0, core: 0, class: 1 });
        assert_eq!(sets[23], CpuSet { id: 279, group: 0, core: 23, class: 0 });
        // A record of another type is passed over, a cut one ends the list.
        let mut bytes = cpu_set_record(300, 0, 0, 0, 0);
        bytes[4] = 1;
        bytes.extend(cpu_set_record(301, 0, 1, 1, 0));
        bytes.extend(&cpu_set_record(302, 0, 2, 2, 0)[..20]);
        assert_eq!(parse_cpu_sets(&bytes).iter().map(|s| s.id).collect::<Vec<_>>(), [301]);
        assert!(parse_cpu_sets(&[0u8; 7]).is_empty());
        assert!(parse_cpu_sets(&[0u8; 64]).is_empty());
    }

    #[test]
    fn the_workers_leave_the_last_performance_cores_and_keep_the_rest() {
        let sets = arrow_lake();
        // Two performance cores left: 22 of 24 kept, the efficiency cores all.
        let keep = headroom_sets(&sets, 2).unwrap();
        assert_eq!(keep.len(), 22);
        assert!(!keep.contains(&(256 + 6)) && !keep.contains(&(256 + 7)));
        assert!(keep.contains(&256) && keep.contains(&(256 + 5)) && keep.contains(&(256 + 8)) && keep.contains(&(256 + 23)));
        // None asked: nothing to set.
        assert_eq!(headroom_sets(&sets, 0), None);
        // More asked: never more than a quarter of the performance cores
        // (never all of them, never the efficiency cores alone).
        assert_eq!(headroom_sets(&sets, 8).unwrap(), headroom_sets(&sets, 2).unwrap());
        // A processor of one kind, 8 cores of two threads each: only the
        // last core (an eighth of them), both its threads.
        let processor = |cores: u8| {
            let mut bytes = Vec::new();
            for i in 0..cores * 2 {
                bytes.extend(cpu_set_record(u32::from(i), 0, i, i / 2 * 2, 0));
            }
            parse_cpu_sets(&bytes)
        };
        assert_eq!(headroom_sets(&processor(8), 2).unwrap(), (0..14).collect::<Vec<u32>>());
        // 16 such cores: the two last.
        assert_eq!(headroom_sets(&processor(16), 2).unwrap(), (0..28).collect::<Vec<u32>>());
        // 4 or 6 cores: none left (the load would be a third slower or more).
        assert_eq!(headroom_sets(&processor(4), 2), None);
        assert_eq!(headroom_sets(&processor(6), 2), None);
        // A hybrid of 6 performance and 8 efficiency cores: one performance core.
        let mut bytes = Vec::new();
        for i in 0..14u8 {
            bytes.extend(cpu_set_record(u32::from(i), 0, i, i, u8::from(i < 6)));
        }
        let keep = headroom_sets(&parse_cpu_sets(&bytes), 2).unwrap();
        assert_eq!(keep.len(), 13);
        assert!(!keep.contains(&5) && keep.contains(&4) && keep.contains(&13));
        // Too few cores to leave any.
        let mut bytes = Vec::new();
        for i in 0..3u8 {
            bytes.extend(cpu_set_record(u32::from(i), 0, i, i, 0));
        }
        assert_eq!(headroom_sets(&parse_cpu_sets(&bytes), 2), None);
        assert_eq!(headroom_sets(&[], 2), None);
    }

    #[test]
    fn the_world_load_marks_at_most_its_cap_and_none_when_commit_is_low() {
        for cap in [256, 512, 1024] {
            let last = u64::try_from(cap).unwrap() - 1;
            assert!(world_load_may_mark(0, cap, false), "cap {cap}");
            assert!(world_load_may_mark(last, cap, false), "cap {cap}: the last one");
            assert!(!world_load_may_mark(last + 1, cap, false), "cap {cap}: past it");
            assert!(!world_load_may_mark(0, cap, true), "cap {cap}: commit low");
        }
        // A larger cap admits what a smaller one refuses.
        assert!(!world_load_may_mark(256, 256, false));
        assert!(world_load_may_mark(256, 512, false));
    }

    // After larpcity/larp #6458 (aptenstudio).
    #[test]
    fn world_load_places_taken_at_once_never_pass_the_cap() {
        // Eight threads ask for a place at the same moment, with fewer
        // places than threads: as many get one as there are places, and
        // the count ends at the cap, whichever thread is first.
        const THREADS: usize = 8;
        for cap in [1usize, 3, 7] {
            for _ in 0..200 {
                let marked = AtomicU64::new(0);
                let start = std::sync::Barrier::new(THREADS);
                let got: usize = std::thread::scope(|s| {
                    let asking: Vec<_> = (0..THREADS)
                        .map(|_| {
                            s.spawn(|| {
                                start.wait();
                                usize::from(take_world_load_place(&marked, cap))
                            })
                        })
                        .collect();
                    asking.into_iter().map(|t| t.join().expect("a thread that asks for a place")).sum()
                });
                assert_eq!(got, cap, "cap {cap}: places given");
                assert_eq!(marked.load(Ordering::Relaxed), cap as u64, "cap {cap}: the count");
            }
        }
        // One thread: a place while one is left, none after, and the count stays.
        let marked = AtomicU64::new(0);
        assert!(take_world_load_place(&marked, 2));
        assert!(take_world_load_place(&marked, 2));
        assert!(!take_world_load_place(&marked, 2));
        assert!(!take_world_load_place(&marked, 2));
        assert_eq!(marked.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn world_load_cap_scales_with_commit_headroom_and_shader_memory() {
        const GIB: u64 = 1 << 30;
        let heap = Some(1024);
        assert_eq!(world_load_cap(None, heap), 256, "unread: the floor");
        assert_eq!(world_load_cap(Some(0), heap), 256);
        assert_eq!(world_load_cap(Some(8 * GIB - 1), heap), 256);
        assert_eq!(world_load_cap(Some(8 * GIB), heap), 512);
        assert_eq!(world_load_cap(Some(16 * GIB - 1), heap), 512);
        assert_eq!(world_load_cap(Some(16 * GIB), heap), 1024);
        assert_eq!(world_load_cap(Some(u64::MAX), Some(2048)), 1024);
        // FAVELA: at the driver's default shader memory, or unknown, the floor
        // whatever the headroom.
        assert_eq!(world_load_cap(Some(u64::MAX), None), 256);
        assert_eq!(world_load_cap(Some(u64::MAX), Some(512)), 256);
        assert_eq!(world_load_cap(Some(u64::MAX), Some(1023)), 256);
    }

    #[test]
    fn a_warmed_pipeline_is_queued_again_only_for_the_world_load() {
        assert!(!queue_skips_warmed(false, false));
        assert!(!queue_skips_warmed(false, true));
        assert!(queue_skips_warmed(true, false));
        assert!(!queue_skips_warmed(true, true));
    }

    #[test]
    fn world_load_window_needs_the_detour_and_closes() {
        let ended = 10_000;
        // Open: detour placed, hold over, phases not built, within the window.
        assert!(in_world_load(true, false, false, ended, ended + 5_000));
        // No detour (no hook for this build, or not placed): never opens.
        assert!(!in_world_load(false, false, false, ended, ended + 5_000));
        // Still at the menu's hold, or the hold never ended.
        assert!(!in_world_load(true, true, false, ended, ended + 5_000));
        assert!(!in_world_load(true, false, false, 0, 5_000));
        // The render phases are built: closed.
        assert!(!in_world_load(true, false, true, ended, ended + 5_000));
        // Past the time limit: closed.
        assert!(in_world_load(true, false, false, ended, ended + WORLD_LOAD_WINDOW_MS - 1));
        assert!(!in_world_load(true, false, false, ended, ended + WORLD_LOAD_WINDOW_MS));
    }

    #[test]
    fn keep_world_load_is_off_unless_one() {
        assert!(!parse_keep_world_load(None));
        assert!(parse_keep_world_load(Some("1")));
        assert!(parse_keep_world_load(Some(" 1 ")));
        assert!(!parse_keep_world_load(Some("")));
        assert!(!parse_keep_world_load(Some("junk")));
        assert!(!parse_keep_world_load(Some("0")));
        assert!(!parse_keep_world_load(Some(" 0 ")));
    }

    #[test]
    fn quad_mask_variants_stay_resident_only_while_commit_headroom_holds() {
        assert!(keeps_quad_variant(true, false));
        // Low Windows commit headroom pauses their retention, as the drawn pipelines'.
        assert!(!keeps_quad_variant(true, true));
        assert!(!keeps_quad_variant(false, false));
        assert!(!keeps_quad_variant(false, true));
        assert!(drawn_commit_headroom_low(DRAWN_LOW_COMMIT_HEADROOM_BYTES - 1));
        assert!(!drawn_commit_headroom_low(DRAWN_LOW_COMMIT_HEADROOM_BYTES));
    }

    #[test]
    fn the_wait_budget_repeats_only_when_asked() {
        assert!(!parse_wait_repeat(None));
        assert!(!parse_wait_repeat(Some("0")));
        assert!(!parse_wait_repeat(Some("")));
        assert!(parse_wait_repeat(Some("1")));
        assert!(parse_wait_repeat(Some(" 1 ")));
        // Asked: a pipeline that lost a draw to the budget keeps the budget.
        let b = Some(Duration::from_millis(8));
        assert_eq!(budgeted_wait(false, false, false, b, false), BudgetedWait::Wait(Duration::from_millis(8)));
        // Not asked: it waits in full from then on.
        assert_eq!(budgeted_wait(false, false, true, b, false), BudgetedWait::DefaultPath);
    }

    #[test]
    fn quad_mask_variants_are_not_waited_for_by_default() {
        let b = Some(Duration::from_millis(8));
        for budget in [None, b] {
            for dropped_once in [false, true] {
                assert_eq!(budgeted_wait(false, true, dropped_once, budget, false), BudgetedWait::SkipQuadVariant);
                // A lasting variant (a bake target) keeps the default wait.
                assert_eq!(budgeted_wait(true, true, dropped_once, budget, false), BudgetedWait::DefaultPath);
            }
        }
        // Other pipelines are unchanged by it.
        assert_eq!(budgeted_wait(false, false, false, None, false), BudgetedWait::DefaultPath);
        assert_eq!(budgeted_wait(true, false, false, None, false), BudgetedWait::DefaultPath);
        assert_eq!(
            budgeted_wait(false, false, false, b, false),
            BudgetedWait::Wait(Duration::from_millis(8))
        );
    }

    #[test]
    fn commit_headroom_saturates_at_zero() {
        let commit = SystemCommit {
            used: 60 << 30,
            limit: 64 << 30,
            ceiling: 64 << 30,
        };
        assert_eq!(commit.headroom(), 4 << 30);
        let over_limit = SystemCommit { used: 65 << 30, ..commit };
        assert_eq!(over_limit.headroom(), 0);
    }

    // Tests from larpcity/larp#2469 (BeegSchmooze), GPL-3.0, adapted.
    #[test]
    fn a_paused_guard_is_sampled_with_every_retention_setting_off() {
        assert!(commit_sample_wanted(false, false, true));
        assert!(!commit_sample_wanted(false, false, false));
        assert!(commit_sample_wanted(true, false, false));
        assert!(commit_sample_wanted(false, true, false));
    }

    #[test]
    fn the_page_file_query_runs_once_per_interval_however_often_it_is_asked() {
        let cell = Mutex::new(None);
        let reads = std::cell::Cell::new(0u32);
        let read = || {
            reads.set(reads.get() + 1);
            u64::from(reads.get()) << 30
        };
        let start = Instant::now();
        let every = Duration::from_secs(30);
        // 1,000 stride checks inside one interval: one query.
        for k in 0..1000u64 {
            assert_eq!(cached(&cell, start + Duration::from_millis(k * 20), every, read), 1 << 30);
        }
        assert_eq!(reads.get(), 1);
        // Due again at the interval: read once more, then kept.
        assert_eq!(cached(&cell, start + every, every, read), 2 << 30);
        assert_eq!(cached(&cell, start + every + Duration::from_secs(1), every, read), 2 << 30);
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn headroom_counts_what_the_page_file_can_still_grow() {
        const GIB: u64 = 1 << 30;
        // larpcity #2446: 32 GB RAM, page file 8 GB now of 24 GB at most,
        // 37.4 of 40.1 GB committed.
        let pf = PageFile { size: 8 * GIB, most: 24 * GIB, volume_free: 500 * GIB };
        let growable = growth_of(&[(pf, 'C')]);
        assert_eq!(growable, 16 * GIB);
        let commit = SystemCommit { used: 37_387 << 20, limit: 40_084 << 20, ceiling: (40_084 << 20) + growable };
        assert!(commit.headroom() > 18 * GIB);
        assert!(!drawn_commit_headroom_low(commit.headroom()));
        assert_eq!(commit.growable(), 16 * GIB);
        // A fixed page file (maximum = size) adds nothing; a full volume caps the growth.
        assert_eq!(growth_of(&[(PageFile { most: 8 * GIB, ..pf }, 'C')]), 0);
        assert_eq!(growth_of(&[(PageFile { volume_free: 3 * GIB, ..pf }, 'C')]), 3 * GIB);
        // Two files on one volume share its free space; another volume adds its own.
        let d = PageFile { size: GIB, most: 5 * GIB, volume_free: 2 * GIB };
        assert_eq!(growth_of(&[(PageFile { volume_free: 10 * GIB, ..pf }, 'C'), (d, 'C')]), 10 * GIB);
        assert_eq!(growth_of(&[(pf, 'C'), (d, 'D')]), 18 * GIB);
        // Nothing read: nothing added.
        assert_eq!(growth_of(&[]), 0);
    }

    #[test]
    fn page_file_names_give_their_drive() {
        assert_eq!(page_file_volume("\\??\\C:\\pagefile.sys"), Some('C'));
        assert_eq!(page_file_volume("d:\\pagefile.sys"), Some('D'));
        assert_eq!(page_file_volume("\\Device\\HarddiskVolume3\\pagefile.sys"), None);
        assert_eq!(page_file_volume(""), None);
    }

    #[test]
    fn a_page_file_grown_after_the_reading_is_not_counted_twice() {
        const GIB: u64 = 1 << 30;
        // Read: limit 40 GiB, the page file can grow 16 GiB more.
        let ceiling = 40 * GIB + 16 * GIB;
        // Windows then grows the file by 4 GiB: a fresh limit of 44 GiB,
        // 50 GiB in use. The kept ceiling still holds: 6 GiB left, not 10.
        let grown = SystemCommit { used: 50 * GIB, limit: 44 * GIB, ceiling };
        assert_eq!(grown.headroom(), 6 * GIB);
        assert_eq!(grown.growable(), 12 * GIB);
        // A limit past the kept ceiling (a page file made larger since)
        // counts as it is.
        let raised = SystemCommit { used: 50 * GIB, limit: 60 * GIB, ceiling };
        assert_eq!(raised.headroom(), 10 * GIB);
        assert_eq!(raised.growable(), 0);
    }

    #[test]
    fn the_page_file_list_is_walked_only_over_whole_entries() {
        // Entries of 48 bytes; `next` gives each entry's offset to the next.
        let chain = |nexts: &'static [(usize, u32)]| move |at: usize| nexts.iter().find(|n| n.0 == at).map_or(0, |n| n.1);
        // Nothing written.
        assert_eq!(entry_offsets(0, 48, chain(&[])), Vec::<usize>::new());
        // Less than one entry.
        assert_eq!(entry_offsets(40, 48, chain(&[])), Vec::<usize>::new());
        // One entry, the last.
        assert_eq!(entry_offsets(48, 48, chain(&[(0, 0)])), vec![0]);
        // Three chained.
        assert_eq!(entry_offsets(160, 48, chain(&[(0, 56), (56, 56), (112, 0)])), vec![0, 56, 112]);
        // The second entry is cut off by the end of what was written.
        assert_eq!(entry_offsets(80, 48, chain(&[(0, 56)])), vec![0]);
        // An offset that does not move past its entry (a loop, an overlap).
        assert_eq!(entry_offsets(200, 48, chain(&[(0, 8)])), vec![0]);
        // An offset far past the end.
        assert_eq!(entry_offsets(100, 48, chain(&[(0, u32::MAX)])), vec![0]);
    }

    #[test]
    fn the_page_file_query_reads_on_this_machine() {
        // Whatever the setup, the query answers without fault.
        let _ = page_file_growth();
    }

    #[test]
    fn the_commit_pause_ends_once_headroom_is_back_above_the_band() {
        const GIB: u64 = 1 << 30;
        // Running: pauses below 4 GiB only.
        assert!(!drawn_commit_paused(false, 5 * GIB));
        assert!(!drawn_commit_paused(false, 4 * GIB));
        assert!(drawn_commit_paused(false, 4 * GIB - 1));
        // Paused: stays paused inside the band, resumes from 6 GiB.
        assert!(drawn_commit_paused(true, 2 * GIB));
        assert!(drawn_commit_paused(true, 5 * GIB));
        assert!(drawn_commit_paused(true, 6 * GIB - 1));
        assert!(!drawn_commit_paused(true, 6 * GIB));
        assert!(!drawn_commit_paused(true, 16 * GIB));
        // larpcity #2446's run: one sample at 2.6 GiB, then the page file grows.
        let mut paused = false;
        let mut seen = Vec::new();
        for headroom_mib in [9000u64, 2696, 3500, 5000, 7000, 7500, 4500, 3000] {
            paused = drawn_commit_paused(paused, headroom_mib << 20);
            seen.push(paused);
        }
        assert_eq!(seen, [false, true, true, true, false, false, false, true]);
    }

    #[test]
    fn only_disk_warmed_unasked_pipelines_become_eligible_for_recreation() {
        let base = Arc::new(Pending::new(Vec::new(), None));
        let quad = Pending::quad_of(&base);
        for pipeline in [&*base, &quad] {
            pipeline.queue_state.store(MAKING, Ordering::Relaxed);
            assert!(!pipeline.release_if_unasked(true));
            assert!(!pipeline.warmed.load(Ordering::Relaxed));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), MAKING);

            pipeline.asked.store(0, Ordering::Relaxed);
            assert!(!pipeline.release_if_unasked(false));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), MAKING);

            pipeline.asked.store(u64::MAX, Ordering::Relaxed);
            assert!(pipeline.release_if_unasked(false));
            assert!(pipeline.warmed.load(Ordering::Relaxed));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
        }
    }

    /// Uma variante só é atrasada se não está pronta quando o primeiro desenho a pede, e a que já foi
    /// feita para o disco não é nova.
    #[test]
    fn a_variant_made_is_not_late_and_one_on_disk_is_not_new() {
        use crate::prep::Tardio;
        let base = Arc::new(Pending::new(Vec::new(), None));
        let quad = Pending::quad_of(&base);
        assert_eq!(why_late(&quad, false), Some(Tardio::VarianteNova));
        assert_eq!(why_late(&base, false), None, "contada onde o jogo a cria");
        // Feita antes só para o arquivo e solta (`release_if_unasked`).
        assert!(quad.release_if_unasked(false));
        assert_eq!(why_late(&quad, false), Some(Tardio::VarianteDoDisco));
        // Pronta: conta como pronta e não entra na lista das atrasadas.
        let late = || crate::prep::late_counts()[3..5].iter().sum::<u64>();
        assert_eq!(why_late(&quad, true), None);
        let (ready, before) = (VARIANTS_READY.load(Ordering::Relaxed), late());
        note_late_ask(&quad, true);
        note_late_ask(&base, true);
        assert_eq!((VARIANTS_READY.load(Ordering::Relaxed), late()), (ready + 1, before));
    }

    #[test]
    fn parse_wait_budget_handles_opt_in_values() {
        assert_eq!(parse_wait_budget(None), None);
        assert_eq!(parse_wait_budget(Some("")), None);
        assert_eq!(parse_wait_budget(Some("0")), None);
        assert_eq!(parse_wait_budget(Some(" 0 ")), None);
        assert_eq!(parse_wait_budget(Some("-5")), None);
        assert_eq!(parse_wait_budget(Some("invalid")), None);
        assert_eq!(parse_wait_budget(Some("8")), Some(Duration::from_millis(8)));
        assert_eq!(parse_wait_budget(Some(" 12 ")), Some(Duration::from_millis(12)));
    }

    #[test]
    fn parse_quad_prewarm_takes_one_or_targets() {
        assert_eq!(parse_quad_prewarm(None), QuadPrewarm::Off);
        assert_eq!(parse_quad_prewarm(Some("")), QuadPrewarm::Off);
        assert_eq!(parse_quad_prewarm(Some("0")), QuadPrewarm::Off);
        assert_eq!(parse_quad_prewarm(Some("true")), QuadPrewarm::Off);
        assert_eq!(parse_quad_prewarm(Some("11")), QuadPrewarm::Off);
        assert_eq!(parse_quad_prewarm(Some("1")), QuadPrewarm::All);
        assert_eq!(parse_quad_prewarm(Some(" 1 ")), QuadPrewarm::All);
        assert_eq!(parse_quad_prewarm(Some("targets")), QuadPrewarm::Targets);
        assert_eq!(parse_quad_prewarm(Some(" Targets ")), QuadPrewarm::Targets);
    }

    #[test]
    fn default_workers_are_capped_by_memory_and_never_exceed_the_processors_share() {
        // 12 threads: 9 by the processors, 8 with 32 GiB (reported as 31).
        assert_eq!(default_workers_for(12, Some(31)), 9);
        assert_eq!(default_workers_for(12, Some(32)), 9);
        assert_eq!(default_workers_for(24, Some(31)), 12);
        assert_eq!(default_workers_for(12, Some(15)), 4);
        assert_eq!(default_workers_for(12, Some(23)), 6);
        assert_eq!(default_workers_for(12, Some(63)), 9);
        assert_eq!(default_workers_for(12, None), 8);
        // A large PC keeps what it had without the cap.
        assert_eq!(default_workers_for(32, Some(63)), 16);
        assert_eq!(default_workers_for(32, Some(127)), 24);
        assert_eq!(default_workers_for(64, Some(255)), 24);
        // Never fewer than 2, and memory never raises the count.
        assert_eq!(default_workers_for(1, Some(7)), 2);
        assert_eq!(default_workers_for(4, Some(127)), 3);
    }

    fn pending(stage: &'static str, name: &str, bytes: usize) -> Arc<Pending> {
        let shader = Arc::new(Shader {
            stage,
            hash: name.to_owned(),
            cull: false,
            container: vec![0; bytes],
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            unpromoted: Default::default(),
            ambient: OnceLock::new(),
        });
        Arc::new(Pending::new(vec![shader], None))
    }

    fn drained(queue: &mut Queue) -> Vec<String> {
        std::iter::from_fn(|| queue.pop(0)).map(|p| p.shaders[0].hash.clone()).collect()
    }

    #[test]
    fn queue_makes_asked_first_then_compute_then_graphics() {
        let mut queue = Queue::new();
        let [v1, c1, v2, c2] =
            [pending("vertex", "v1", 10), pending("compute", "c1", 10), pending("vertex", "v2", 10), pending("compute", "c2", 10)];
        for p in [&v1, &c1, &v2, &c2] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        // Queued again changes nothing; asked for, it goes ahead of all.
        assert_eq!(queue.push(&v1, QUEUED), None);
        assert_eq!(queue.push(&v2, REQUESTED), Some(false));
        assert_eq!(drained(&mut queue), ["v2", "c1", "c2", "v1"]);
        assert_eq!(v1.queue_state.load(Ordering::Relaxed), MAKING);
    }

    fn shader(stage: &'static str, name: &str) -> Arc<Shader> {
        shader_with_cull(stage, name, false)
    }

    fn shader_with_cull(stage: &'static str, name: &str, cull: bool) -> Arc<Shader> {
        Arc::new(Shader {
            stage,
            hash: name.to_owned(),
            cull,
            container: Default::default(),
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            unpromoted: Default::default(),
            ambient: OnceLock::new(),
        })
    }

    /// What worker `worker` pops, by its shaders' names.
    fn took(queue: &mut Queue, worker: usize) -> String {
        let p = queue.pop(worker).expect("a pipeline queued");
        p.shaders.iter().map(|s| s.hash.as_str()).collect::<Vec<_>>().join("+")
    }

    /// (larpcity/larp 1243a7b, #4434.)
    #[test]
    fn graphics_lane_passes_over_a_shader_another_worker_compiles_first() {
        let [m1, m2, m3, m4] = ["m1", "m2", "m3", "m4"].map(|n| shader("mesh", n));
        let [pa, pb, pc, pd, pe, pf, pg] = ["pa", "pb", "pc", "pd", "pe", "pf", "pg"].map(|n| shader("pixel", n));
        let of = |m: &Arc<Shader>, p: &Arc<Shader>| Arc::new(Pending::new(vec![m.clone(), p.clone()], None));
        let mut queue = Queue::new();
        let [a1, a2, b1, c1] = [of(&m1, &pa), of(&m1, &pb), of(&m2, &pc), of(&m3, &pd)];
        for p in [&a1, &a2, &b1, &c1] {
            queue.push(p, QUEUED);
        }
        assert_eq!(took(&mut queue, 0), "m1+pa");
        // m1 is being compiled by worker 0: a2 waits, not compiled twice.
        assert_eq!(took(&mut queue, 1), "m2+pc");
        // One asked for by a draw goes first all the same.
        let asked = of(&m1, &pe);
        queue.push(&asked, REQUESTED);
        assert_eq!(took(&mut queue, 2), "m1+pe");
        // Worker 0 made a1: m1 is compiled, a2 is next again, in order.
        assert_eq!(took(&mut queue, 0), "m1+pb");
        assert_eq!(took(&mut queue, 1), "m3+pd");
        // With none to pass to, the front one is made anyway.
        let [e1, e2] = [of(&m4, &pf), of(&m4, &pg)];
        queue.push(&e1, QUEUED);
        queue.push(&e2, QUEUED);
        assert_eq!(took(&mut queue, 0), "m4+pf");
        assert_eq!(took(&mut queue, 1), "m4+pg");
        assert!(queue.pop(2).is_none());
        // A quad mask variant shares its base's mesh program, not its pixel one.
        let quad = Pending::quad_of(&a1);
        let [base, variant] = [a1.stage_keys().collect::<Vec<_>>(), quad.stage_keys().collect::<Vec<_>>()];
        assert_eq!(base[0], variant[0]);
        assert_ne!(base[1], variant[1]);
        // One that draws in pieces, the other way round; and it is a pipeline of its own.
        let cut = Pending::meshlet_cut_of(&a1);
        let pieces = cut.stage_keys().collect::<Vec<_>>();
        assert_ne!(base[0], pieces[0]);
        assert_eq!(base[1], pieces[1]);
        assert!(cut.key != a1.key && cut.key != quad.key && cut.base.is_none());
    }

    #[test]
    fn queue_passes_over_one_a_title_thread_claimed() {
        let mut queue = Queue::new();
        let [a, b] = [pending("compute", "a", 2), pending("compute", "b", 1)];
        queue.push(&a, QUEUED);
        queue.push(&b, QUEUED);
        a.queue_state.store(MAKING, Ordering::Relaxed);
        assert_eq!(drained(&mut queue), ["b"]);
    }

    #[test]
    fn a_walker_is_never_claimed_by_a_title_thread() {
        let mut queue = Queue::new();
        let w = pending("compute", "walker", 4);
        let _ = w.walker.set(vec![0]);
        assert!(w.walker() && w.queries_untranslated());
        assert_eq!(queue.push(&w, REQUESTED), Some(true));
        assert!(!claim(&w), "a title thread never makes a walker");
        assert_eq!(w.queue_state.load(Ordering::Relaxed), REQUESTED);
        // (a worker takes it, and is its maker)
        assert_eq!(drained(&mut queue), ["walker"]);
        assert_eq!(w.maker.load(Ordering::Relaxed), worker_id(0));
    }

    #[test]
    fn a_program_without_a_walk_is_claimed_as_before() {
        // (not looked at, and looked at: no walk)
        let [unknown, plain] = [pending("compute", "unknown", 4), pending("vertex", "plain", 4)];
        let _ = plain.walker.set(Vec::new());
        for p in [&unknown, &plain] {
            let mut queue = Queue::new();
            queue.push(p, REQUESTED);
            assert!(claim(p));
            assert_eq!(p.queue_state.load(Ordering::Relaxed), MAKING);
            assert!(drained(&mut queue).is_empty(), "passed over once claimed");
        }
        // (no container with a node test: no walker, rays or not; looked at by the claim)
        assert_eq!(unknown.walker.get(), Some(&Vec::new()));
        assert!(!unknown.walker() && !unknown.queries_untranslated());
    }

    /// A walker whose shaders are translated already (a pipeline made before and released,
    /// another with its shaders) translates nothing when made: claimed and made as any other,
    /// with its queries at once, not with its walks.
    #[test]
    fn a_walker_with_its_queries_translated_is_made_as_any_other() {
        let mut queue = Queue::new();
        let w = pending("compute", "translated", 4);
        let _ = w.walker.set(vec![0]);
        queue.push(&w, REQUESTED);
        assert!(!claim(&w));
        let _ = w.shaders[0].translated.set(None);
        assert!(!w.queries_untranslated());
        assert!(claim(&w));
        assert_eq!(w.queue_state.load(Ordering::Relaxed), MAKING);
        assert!(drained(&mut queue).is_empty());
    }

    /// The quad mask variant of a walker binds its pixel program's variant: untranslated
    /// until that is made too. Its vertex stage binds the plain translation alone.
    #[test]
    fn a_quad_variant_of_a_walker_needs_its_variants_translation() {
        let ps = pending("pixel", "ps", 4);
        let variant = Arc::new(Pending::quad_of(&ps));
        let _ = variant.walker.set(vec![0]);
        let _ = ps.walker.set(vec![0]);
        assert!(variant.queries_untranslated() && ps.queries_untranslated());
        let _ = ps.shaders[0].translated.set(None);
        assert!(!ps.queries_untranslated());
        assert!(variant.queries_untranslated(), "its variant is not made yet");
        assert!(!claim(&variant));
        let _ = ps.shaders[0].quad.set(None);
        assert!(!variant.queries_untranslated());

        let vs = pending("vertex", "vs", 4);
        let variant = Arc::new(Pending::quad_of(&vs));
        let _ = variant.walker.set(vec![0]);
        assert!(variant.queries_untranslated());
        let _ = vs.shaders[0].translated.set(None);
        assert!(!variant.queries_untranslated(), "a vertex stage has no variant");
    }

    /// A quad mask variant left to its base ([`BudgetedWait::SkipQuadVariant`]) takes no
    /// walker's way (not even looked at): its draws take the base's pipeline, as before.
    /// Any other pipeline not made does, if its queries are not translated.
    #[test]
    fn a_quad_variant_left_to_its_base_takes_no_walkers_way() {
        fn not_asked() -> bool {
            panic!("a variant left to its base is not looked at")
        }
        assert!(!walkers_way(BudgetedWait::SkipQuadVariant, not_asked));
        for wait in [BudgetedWait::DefaultPath, BudgetedWait::Wait(Duration::from_millis(5))] {
            assert!(walkers_way(wait, || true), "{wait:?}");
            assert!(!walkers_way(wait, || false), "{wait:?}");
        }
    }

    /// A twin made for the walks has its own translation made in the walks form, whatever
    /// the pipeline: a vertex or mesh stage of a quad mask variant binds it too.
    #[test]
    fn the_walks_twin_is_translated_whole() {
        for quad in [false, true] {
            let done = std::cell::RefCell::new(Vec::new());
            translate_twin(quad, || done.borrow_mut().push("plain"), || done.borrow_mut().push("quad"));
            let expected: &[&str] = if quad { &["plain", "quad"] } else { &["plain"] };
            assert_eq!(done.into_inner(), expected, "quad {quad}");
        }
    }

    /// Option B unless `LARP_RT_WALKER_FIRST=1` asks for A.
    #[test]
    fn walks_first_only_if_asked() {
        assert!(!parse_walks_first(None));
        assert!(!parse_walks_first(Some("0")));
        assert!(!parse_walks_first(Some("")));
        assert!(!parse_walks_first(Some("yes")));
        assert!(parse_walks_first(Some("1")));
        assert!(parse_walks_first(Some(" 1 ")));
    }

    /// Option B (the default): a walker never takes its walks, so nothing of it is made on
    /// the title's thread; it waits for its pipeline with the queries, and one made as none
    /// is none, as before. Whether it walks is not even looked at.
    #[test]
    fn by_default_a_walker_waits_for_its_queries() {
        fn not_asked() -> bool {
            panic!("whether it walks is not looked at without LARP_RT_WALKER_FIRST")
        }
        fn never<'a>() -> Option<&'a u32> {
            panic!("no walks form without LARP_RT_WALKER_FIRST")
        }
        assert!(!walks_taken(false, not_asked));
        assert!(walks_taken(true, || true));
        assert!(!walks_taken(true, || false));
        let queries = 1u32;
        assert_eq!(pick(None, || walks_taken(false, not_asked), never), Pick::Wait);
        assert_eq!(pick::<u32>(Some(&None), || walks_taken(false, not_asked), never), Pick::Nothing);
        assert_eq!(pick(Some(&Some(queries)), || walks_taken(false, not_asked), never), Pick::Use(&queries));
    }

    /// Option A (`LARP_RT_WALKER_FIRST=1`, where `walker` says true for a walker).
    #[test]
    fn a_walker_runs_with_its_walks_until_its_queries_are_made() {
        let (queries, walks) = (1u32, 2u32);
        fn never<'a>() -> Option<&'a u32> {
            panic!("the walks are made only for a walker without its queries")
        }
        fn not_asked() -> bool {
            panic!("whether it walks is asked only without its queries")
        }
        // Made with the queries: that one, walker or not, nothing else looked at.
        assert_eq!(pick(Some(&Some(queries)), not_asked, never), Pick::Use(&queries));
        // Being made: a walker runs with its walks, any other waits as before.
        assert_eq!(pick(None, || true, || Some(&walks)), Pick::Use(&walks));
        assert_eq!(pick(None, || false, never), Pick::Wait);
        // Its walks not made: it waits (never claimed, [`claim`]).
        assert_eq!(pick::<u32>(None, || true, || None), Pick::Wait);
        // Its queries cannot be made: a walker keeps its walks, any other has none.
        assert_eq!(pick(Some(&None), || true, || Some(&walks)), Pick::Use(&walks));
        assert_eq!(pick::<u32>(Some(&None), || true, || None), Pick::Nothing);
        assert_eq!(pick(Some(&None), || false, never), Pick::Nothing);
        assert_eq!(Pick::Use(&walks).used(), Some(&walks));
        assert_eq!(Pick::<'_, u32>::Wait.used(), None);
        assert_eq!(Pick::<'_, u32>::Nothing.used(), None);
    }

    /// Without workers a pipeline is made where it is asked for, as before, unless it would
    /// translate a walker's queries: those are made on a thread of their own.
    #[test]
    fn without_workers_a_walker_is_made_off_the_asking_thread() {
        let here = std::thread::current().id();
        let ran = Arc::new(Mutex::new(None));
        let theirs = ran.clone();
        make_off_title(false, move || *theirs.lock().unwrap() = Some(std::thread::current().id()));
        assert_eq!(*ran.lock().unwrap(), Some(here), "made here before it returned");
        let (tx, rx) = std::sync::mpsc::channel();
        make_off_title(true, move || tx.send(std::thread::current().id()).unwrap());
        let there = rx.recv_timeout(Duration::from_secs(30)).expect("made");
        assert_ne!(there, here);
    }

    #[test]
    fn a_walks_twin_is_one_per_shader_and_leaves_the_shader_untranslated() {
        let p = pending("compute", "twinned", 6);
        let s = &p.shaders[0];
        // Without a walk: the shader itself.
        assert!(Arc::ptr_eq(&twin_of(s, false), s));
        let twin = twin_of(s, true);
        assert!(!Arc::ptr_eq(&twin, s));
        assert_eq!((twin.stage, twin.hash.as_str(), &twin.container), (s.stage, s.hash.as_str(), &s.container));
        assert!(Arc::ptr_eq(&twin_of(s, true), &twin), "one for the run");
        assert!(twin.translated.get().is_none() && twin.quad.get().is_none());
        assert!(s.translated.get().is_none() && s.quad.get().is_none());
        // (no walk where rays are off, as in these tests)
        assert!(p.walking().is_empty());
    }

    /// FAVELA 20/12: the title's input before its pipelines are made: only in
    /// the game's own loading screen, where its render phases hold its world,
    /// with the list queued, and not with the switch off.
    #[test]
    fn the_input_is_the_titles_early_only_where_the_phases_hold_its_world() {
        assert!(solta_cedo(true, true, true, true));
        for off in 0..4 {
            let on = |i: i32| i != off;
            assert!(!solta_cedo(on(0), on(1), on(2), on(3)), "{off}");
        }
        // (A test is not in that style: the end of the first part is never left to the phases.)
        assert!(!hold_goes_on(true) && !hold_goes_on(false));
    }

    #[test]
    fn hold_priority_switch_parses() {
        assert!(parse_raise_in_hold(Some("normal")));
        assert!(parse_raise_in_hold(Some(" 1 ")));
        assert_eq!(parse_raise_in_hold(Some("other")), RAISE_IN_HOLD_DEFAULT);
        assert!(!parse_raise_in_hold(Some("Below")));
        assert_eq!(parse_raise_in_hold(None), RAISE_IN_HOLD_DEFAULT);
    }

    #[test]
    fn the_hold_has_a_worker_for_each_processor_within_the_memory_and_the_extra_leave_after() {
        assert_eq!(hold_workers_for(12, Some(31)), 12);
        assert_eq!(hold_workers_for(12, Some(15)), 4);
        assert_eq!(hold_workers_for(12, Some(23)), 6);
        assert_eq!(hold_workers_for(16, Some(31)), 12);
        assert_eq!(hold_workers_for(32, Some(63)), 16);
        assert_eq!(hold_workers_for(64, Some(255)), 24);
        assert_eq!(hold_workers_for(1, None), 2);
        for (logical, ram) in [(1, None), (4, Some(7)), (12, Some(31)), (32, Some(127)), (128, Some(15))] {
            assert!(hold_workers_for(logical, ram) >= default_workers_for(logical, ram), "{logical} {ram:?}");
        }
        // Workers 0..9 stay; 9..12 leave once the hold is over, not before.
        assert!(!leaves(8, 9, false));
        assert!(!leaves(9, 9, true));
        assert!(leaves(9, 9, false));
        assert!(leaves(11, 9, false));
    }

    #[test]
    fn a_preload_run_leaves_when_the_writer_has_none_queued_or_at_its_limit() {
        let s = Duration::from_secs;
        assert!(!flushed(5, s(0), s(120)));
        assert!(!flushed(5, s(119), s(120)));
        assert!(flushed(5, s(120), s(120)));
        // Not in its first second: the last blobs may not be queued yet.
        assert!(!flushed(0, Duration::from_millis(500), s(120)));
        assert!(flushed(0, s(1), s(120)));
        assert!(flushed(0, s(0), s(0)));
    }

    #[test]
    fn a_wait_is_said_only_when_long_and_in_play() {
        assert!(long_in_play(LONG_WAIT, false));
        assert!(long_in_play(Duration::from_secs(5), false));
        assert!(!long_in_play(LONG_WAIT - Duration::from_millis(1), false));
        assert!(!long_in_play(Duration::from_secs(5), true));
    }

    #[test]
    fn world_cap_is_off_unless_set() {
        assert_eq!(parse_world_cap(None, 32), None);
        assert_eq!(parse_world_cap(Some(""), 32), None);
        assert_eq!(parse_world_cap(Some(" 0 "), 32), None);
        assert_eq!(parse_world_cap(Some("off"), 32), None);
        assert_eq!(parse_world_cap(Some("nonsense"), 32), None);
        assert_eq!(parse_world_cap(Some("ON"), 32), Some(3));
        assert_eq!(parse_world_cap(Some("on"), 12), Some(2));
        assert_eq!(parse_world_cap(Some("1"), 32), Some(1));
        assert_eq!(parse_world_cap(Some("4"), 32), Some(4));
        assert_eq!(parse_world_cap(Some("99"), 32), Some(32));
    }

    /// (The cap of MiniXS b33d725's `in_world_worker_cap` tests.)
    #[test]
    fn default_world_cap_is_a_sixth_of_the_logical_processors_one_to_three() {
        assert_eq!(default_world_cap(1), 1);
        assert_eq!(default_world_cap(8), 1);
        assert_eq!(default_world_cap(11), 1);
        assert_eq!(default_world_cap(12), 2);
        assert_eq!(default_world_cap(18), 3);
        assert_eq!(default_world_cap(32), 3);
        assert_eq!(default_world_cap(64), 3);
    }

    #[test]
    fn the_world_is_after_the_phases_and_not_while_held_or_at_them() {
        assert!(in_world(false, false, true));
        assert!(!in_world(false, false, false));
        assert!(!in_world(true, false, true));
        assert!(!in_world(false, true, true));
    }

    #[test]
    fn world_cap_never_holds_back_what_a_draw_asked_for() {
        let mut queue = Queue::new();
        let [s1, s2, s3, asked] =
            [pending("vertex", "s1", 10), pending("compute", "s2", 10), pending("vertex", "s3", 10), pending("vertex", "asked", 10)];
        for p in [&s1, &s2, &s3] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        // Worker 0 takes one nothing asked for: the cap of 1 is full.
        let (first, capped) = queue.pop_capped(0, Some(1)).expect("queued");
        assert!(capped);
        assert_eq!(first.shaders[0].hash, "s2");
        assert!(queue.pop_capped(1, Some(1)).is_none(), "the cap is full");
        // A draw asks: any worker takes it, cap or not, and not as capped.
        assert_eq!(queue.push(&asked, REQUESTED), Some(true));
        let (taken, capped) = queue.pop_capped(1, Some(1)).expect("asked for");
        assert!(!capped);
        assert_eq!(taken.shaders[0].hash, "asked");
        // Worker 0 done: its place is free for the next.
        assert!(queue.pop_capped(2, Some(1)).is_none(), "worker 0 still holds the place");
        let (next, capped) = queue.pop_capped(0, Some(1)).expect("queued");
        assert!(capped);
        assert_eq!(next.shaders[0].hash, "s1");
        // A worker leaving frees its place too.
        queue.done(0);
        assert_eq!(queue.capped, Vec::<usize>::new());
        // No cap: as `pop`, nothing counted.
        let (last, capped) = queue.pop_capped(3, None).expect("queued");
        assert!(!capped);
        assert_eq!(last.shaders[0].hash, "s3");
        assert!(queue.capped.is_empty());
    }

    #[test]
    fn a_worker_is_lowest_only_for_a_capped_pipeline_and_raised_wins() {
        assert_eq!(own_priority(false, false), OwnPriority::BelowNormal);
        assert_eq!(own_priority(false, true), OwnPriority::Lowest);
        assert_eq!(own_priority(true, false), OwnPriority::Normal);
        assert_eq!(own_priority(true, true), OwnPriority::Normal);
    }

    #[test]
    fn workers_are_raised_only_while_the_title_is_held_and_only_if_asked() {
        assert!(raised_now(true, true));
        assert!(!raised_now(false, true));
        assert!(!raised_now(true, false));
        assert!(!raised_now(false, false));
    }

    #[test]
    fn quad_mask_variants_skip_wait_budget_while_normal_pipelines_keep_dropped_once_guard() {
        let b = Some(Duration::from_millis(8));
        // Unset budget keeps the default path where variants are waited for.
        for lasting in [false, true] {
            for is_quad in [false, true] {
                for dropped_once in [false, true] {
                    assert_eq!(budgeted_wait(lasting, is_quad, dropped_once, None, true), BudgetedWait::DefaultPath);
                }
            }
        }
        // By default only a variant that is not lasting is not waited for.
        for dropped_once in [false, true] {
            assert_eq!(budgeted_wait(false, true, dropped_once, None, false), BudgetedWait::SkipQuadVariant);
            assert_eq!(budgeted_wait(false, false, dropped_once, None, false), BudgetedWait::DefaultPath);
            assert_eq!(budgeted_wait(true, true, dropped_once, None, false), BudgetedWait::DefaultPath);
        }
        // Lasting pipelines always keep the default wait path.
        assert_eq!(budgeted_wait(true, false, false, b, false), BudgetedWait::DefaultPath);
        assert_eq!(budgeted_wait(true, true, false, b, false), BudgetedWait::DefaultPath);
        // Non-lasting quad_mask variants skip spending wait budget (base fallback).
        assert_eq!(budgeted_wait(false, true, false, b, false), BudgetedWait::SkipQuadVariant);
        assert_eq!(budgeted_wait(false, true, true, b, false), BudgetedWait::SkipQuadVariant);
        // Normal non-lasting pipelines spend budget once, then fall back to DefaultPath.
        assert_eq!(
            budgeted_wait(false, false, false, b, false),
            BudgetedWait::Wait(Duration::from_millis(8))
        );
        assert_eq!(budgeted_wait(false, false, true, b, false), BudgetedWait::DefaultPath);
    }

    // Tests from larpcity/larp#4283 (jfm1894), GPL-3.0.
    #[test]
    fn a_thread_still_on_an_older_frame_takes_none_of_a_newer_frames_budget() {
        let budget = Duration::from_millis(500);
        let spent: Mutex<FrameSpent> = Mutex::new((None, Duration::ZERO));
        // Frame 11 waits and uses nearly nothing: all but that is given back.
        let mut ran = 0;
        run_with_frame_budget(&spent, budget, 11, |left| {
            assert_eq!(left, budget);
            ran += 1;
        });
        let after_11 = *spent.lock().unwrap();
        assert_eq!(after_11.0, Some(11));
        assert!(after_11.1 < budget);
        // A late thread of frame 10 gets no wait and leaves frame 11's
        // count as it is (it used to reset it and wait a whole budget).
        run_with_frame_budget(&spent, budget, 10, |_| ran += 1);
        assert_eq!(ran, 1, "the older frame waited");
        assert_eq!(*spent.lock().unwrap(), after_11);
        // Frame 11 goes on with what it has left, not a fresh budget.
        run_with_frame_budget(&spent, budget, 11, |left| {
            assert_eq!(left, budget - after_11.1);
            ran += 1;
        });
        assert_eq!(ran, 2);
        // A newer frame begins with a whole budget.
        run_with_frame_budget(&spent, budget, 12, |left| {
            assert_eq!(left, budget);
            ran += 1;
        });
        assert_eq!(ran, 3);
        assert_eq!(spent.lock().unwrap().0, Some(12));
    }

    #[test]
    fn a_frame_whose_budget_is_taken_gives_a_second_thread_nothing() {
        let budget = Duration::from_millis(500);
        let spent: Mutex<FrameSpent> = Mutex::new((None, Duration::ZERO));
        // While one thread waits with the whole budget, another of the same
        // frame finds none left and does not wait.
        run_with_frame_budget(&spent, budget, 7, |left| {
            assert_eq!(left, budget);
            run_with_frame_budget(&spent, budget, 7, |_| panic!("a second budget in one frame"));
        });
    }

    #[test]
    fn boost_targets_only_a_worker_making_a_pipeline_not_yet_made() {
        // No worker (queued, or a title thread makes it).
        assert_eq!(boost_target(0, false), None);
        assert_eq!(boost_target(1, false), Some(0));
        assert_eq!(boost_target(BOOSTABLE as u32, false), Some(BOOSTABLE - 1));
        // Made already: nothing to wait for.
        assert_eq!(boost_target(3, true), None);
        // Past the handles kept: left at its own priority.
        assert_eq!(boost_target(BOOSTABLE as u32 + 1, false), None);
        assert_eq!(boost_target(u32::MAX, false), None);
    }

    /// One worker's lock and mark ([`PRIORITY_LOCKS`], [`BOOSTED`]).
    fn priority_slot() -> (Mutex<()>, AtomicU8) {
        (Mutex::new(()), AtomicU8::new(BOOST_NONE))
    }

    /// Runs `f` on another thread while `lock` is held here: what it
    /// returned, or `None` if it waited for the lock (5 s).
    fn without_lock<T: Send>(lock: &Mutex<()>, f: impl FnOnce() -> T + Send) -> Option<T> {
        let held = lock.lock().unwrap();
        std::thread::scope(|s| {
            let (sent, got) = std::sync::mpsc::channel();
            s.spawn(move || {
                let _ = sent.send(f());
            });
            let got = got.recv_timeout(Duration::from_secs(5)).ok();
            drop(held);
            got
        })
    }

    #[test]
    fn boost_is_raised_once_and_only_the_worker_sets_itself_back() {
        let (lock, mark) = priority_slot();
        // Not raised, and at the priority it knows: the worker keeps it,
        // without taking its lock.
        assert_eq!(without_lock(&lock, || after_made(&lock, &mark, Some(false))), Some(Some(false)));
        let kept = without_lock(&lock, || set_own_priority(&lock, &mark, Some(false), false, |_| panic!("kept")));
        assert_eq!(kept, Some(Some(false)));
        // The first waiter raises it; later ones find it marked, and leave
        // it without taking the lock.
        let mut raises = 0;
        assert!(raise_marked(&lock, &mark, || true, || {
            raises += 1;
            true
        }));
        assert_eq!(raises, 1);
        let later = without_lock(&lock, || raise_marked(&lock, &mark, || true, || panic!("raised already")));
        assert_eq!(later, Some(false));
        // Raised: the worker does not set itself back over it...
        assert_eq!(set_own_priority(&lock, &mark, None, false, |_| panic!("raised by a waiter")), None);
        // ...until done with the pipeline: forgotten, so set again before
        // the next, and only once.
        assert_eq!(after_made(&lock, &mark, Some(false)), None);
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);
        assert_eq!(after_made(&lock, &mark, Some(false)), Some(false));
        let mut set = Vec::new();
        assert_eq!(set_own_priority(&lock, &mark, None, false, |normal| set.push(normal)), Some(false));
        assert_eq!(set, [false]);
        // A raise that fails (the thread is gone) leaves it unmarked.
        assert!(!raise_marked(&lock, &mark, || true, || false));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);
    }

    /// Each place the worker's finishing can fall around a waiter's raise:
    /// the raise is made at most once (`raise` is `FnOnce`), never retried,
    /// and never left on a worker that no longer knows it is raised.
    #[test]
    fn a_raise_never_retries_or_outlasts_the_pipeline_it_was_for() {
        let id = worker_id(0);
        let still = |maker: &AtomicU32| boost_target(maker.load(Ordering::SeqCst), false) == Some(0);

        // Finished before the waiter took the lock: no raise, no mark.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        drop(Making::new(&maker, id));
        assert!(!raise_marked(&lock, &mark, || still(&maker), || panic!("no raise for a pipeline given up")));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // Finished between the waiter's mark and its look: the worker sees
        // the mark and waits for the lock; the look sees the pipeline given
        // up, so no raise, and the mark is taken back before the worker
        // gets the lock. The worker keeps the priority it knows.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        let (did, after) = std::thread::scope(|s| {
            let mut worker = None;
            let did = raise_marked(
                &lock,
                &mark,
                || {
                    assert_eq!(mark.load(Ordering::SeqCst), BOOST_CHECKING, "checking before the look");
                    assert!(lock.try_lock().is_err(), "looked at under the lock");
                    drop(Making::new(&maker, id));
                    worker = Some(s.spawn(|| after_made(&lock, &mark, Some(false))));
                    still(&maker)
                },
                || panic!("no raise for a pipeline given up"),
            );
            (did, worker.unwrap().join().unwrap())
        });
        assert_eq!((did, after), (false, Some(false)));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // Finished during the raise: the worker waits for the lock, then
        // clears the mark and forgets its priority, so it sets itself back
        // before its next pipeline. Raised once.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        let mut raises = 0;
        let (did, after) = std::thread::scope(|s| {
            let mut worker = None;
            let did = raise_marked(&lock, &mark, || still(&maker), || {
                raises += 1;
                drop(Making::new(&maker, id));
                worker = Some(s.spawn(|| after_made(&lock, &mark, Some(false))));
                true
            });
            (did, worker.unwrap().join().unwrap())
        });
        assert_eq!((did, after, raises), (true, None, 1));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // The worker setting itself below normal for a pipeline while a
        // waiter raises it for that pipeline: whichever takes the lock
        // first, it ends raised and marked.
        for worker_first in [true, false] {
            let (lock, mark) = priority_slot();
            let normal = AtomicBool::new(true);
            let set = |n: bool| normal.store(n, Ordering::SeqCst);
            let raise = || {
                normal.store(true, Ordering::SeqCst);
                true
            };
            let raised = if worker_first {
                let raised = set_own_priority(&lock, &mark, None, false, set);
                assert!(raise_marked(&lock, &mark, || true, raise));
                raised
            } else {
                assert!(raise_marked(&lock, &mark, || true, raise));
                set_own_priority(&lock, &mark, None, false, set)
            };
            assert!(
                normal.load(Ordering::SeqCst) && mark.load(Ordering::SeqCst) == BOOST_RAISED,
                "worker_first={worker_first}"
            );
            // Set back after that pipeline.
            assert_eq!(after_made(&lock, &mark, raised), None);
            assert_eq!(set_own_priority(&lock, &mark, None, false, set), Some(false));
            assert!(!normal.load(Ordering::SeqCst));
        }
    }

    /// A stale waiter provisionally checking a finished pipeline must not make
    /// a concurrent live waiter (or `boost_on_pop`) skip raising the worker for
    /// its new pipeline on the lock-free fast path.
    #[test]
    fn a_stale_waiter_checking_does_not_skip_a_live_waiter() {
        let (lock, mark) = priority_slot();
        let raises = AtomicU64::new(0);
        let (in_check_tx, in_check_rx) = std::sync::mpsc::channel();
        let (live_entered_tx, live_entered_rx) = std::sync::mpsc::channel();
        let (live_done_tx, live_done_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let (stale_did, live_did) = std::thread::scope(|s| {
            let (lock, mark, raises) = (&lock, &mark, &raises);
            let stale = s.spawn(move || {
                raise_marked(
                    lock,
                    mark,
                    || {
                        in_check_tx.send(()).unwrap();
                        let _ = release_rx.recv_timeout(Duration::from_secs(5));
                        false
                    },
                    || panic!("stale waiter must not raise"),
                )
            });
            in_check_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(mark.load(Ordering::SeqCst), BOOST_CHECKING);
            let live = s.spawn(move || {
                live_entered_tx.send(()).unwrap();
                let did = raise_marked(
                    lock,
                    mark,
                    || true,
                    || {
                        raises.fetch_add(1, Ordering::SeqCst);
                        true
                    },
                );
                let _ = live_done_tx.send(did);
                did
            });
            live_entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            // While `stale` holds `lock` with `mark == BOOST_CHECKING`, `live` must wait on
            // `lock` rather than returning `false` on the lock-free fast path.
            assert_eq!(
                live_done_rx.recv_timeout(Duration::from_millis(30)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout),
                "live waiter returned early while stale waiter held BOOST_CHECKING"
            );
            release_tx.send(()).unwrap();
            let live_did = live_done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(live.join().unwrap(), live_did);
            (stale.join().unwrap(), live_did)
        });
        assert!(!stale_did);
        assert!(live_did, "live waiter must raise once stale waiter rolls back");
        assert_eq!(raises.load(Ordering::SeqCst), 1);
    }

    /// A worker making pipelines one after another against a waiter that
    /// raises it all the time: while it makes one, it is marked or at the
    /// priority it knows (a raise it does not know of would be kept for
    /// good); and once nothing raises it, it is back below normal.
    #[test]
    fn raises_and_set_backs_on_one_worker_never_leave_it_raised() {
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(0);
        let normal = AtomicBool::new(false);
        let stop = AtomicBool::new(false);
        let raises = AtomicU64::new(0);
        let started = std::sync::Barrier::new(2);
        let id = worker_id(0);
        let raised = std::thread::scope(|s| {
            let waiter = s.spawn(|| {
                started.wait();
                while !stop.load(Ordering::SeqCst) {
                    let target = || boost_target(maker.load(Ordering::SeqCst), false);
                    if target() == Some(0)
                        && raise_marked(&lock, &mark, || target() == Some(0), || {
                            normal.store(true, Ordering::SeqCst);
                            true
                        })
                    {
                        raises.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
            started.wait();
            let mut raised = None;
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut iter = 0u32;
            while iter < 20_000 || (raises.load(Ordering::Relaxed) == 0 && Instant::now() < deadline) {
                maker.store(id, Ordering::Release);
                raised = set_own_priority(&lock, &mark, raised, false, |n| normal.store(n, Ordering::SeqCst));
                {
                    let _making = Making::new(&maker, id);
                    if iter >= 20_000 && raises.load(Ordering::Relaxed) == 0 {
                        std::thread::yield_now();
                    }
                    let _held = lock.lock().unwrap();
                    assert!(
                        mark.load(Ordering::SeqCst) == BOOST_RAISED || raised == Some(normal.load(Ordering::SeqCst)),
                        "raised without the worker knowing it"
                    );
                }
                raised = after_made(&lock, &mark, raised);
                iter += 1;
            }
            stop.store(true, Ordering::SeqCst);
            waiter.join().unwrap();
            assert!(raises.load(Ordering::Relaxed) > 0, "the waiter raised it at least once");
            raised
        });
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE, "no mark outlasts the last pipeline");
        set_own_priority(&lock, &mark, raised, false, |n| normal.store(n, Ordering::SeqCst));
        assert!(!normal.load(Ordering::SeqCst), "back below normal");
    }

    /// A waiter that looked at the maker of the pipeline it waits for, but
    /// takes the worker's lock only after that worker finished it or gave
    /// it up to another: it leaves the worker as it is.
    #[test]
    fn a_waiter_leaves_a_worker_that_finished_or_gave_up_its_pipeline() {
        let locks = [const { Mutex::new(()) }; 4];
        let marks = [const { AtomicU8::new(BOOST_NONE) }; 4];
        for switched in [false, true] {
            let p = pending("pixel", "awaited", 0);
            p.maker.store(worker_id(2), Ordering::Release);
            let raised = Mutex::new(Vec::new());
            let did = std::thread::scope(|s| {
                let held = locks[2].lock().unwrap();
                let waiter = s.spawn(|| {
                    boost_maker_in(&p, &locks, &marks, |i| {
                        raised.lock().unwrap().push(i);
                        true
                    })
                });
                // Time for the waiter to look and wait for the lock; one that
                // looks later finds the same and leaves worker 2 as well.
                std::thread::sleep(Duration::from_millis(20));
                if switched {
                    // Released unasked, asked for and taken by worker 3
                    // before worker 2's guard drops.
                    let _making = Making::new(&p.maker, worker_id(2));
                    p.maker.store(worker_id(3), Ordering::Release);
                } else {
                    let _ = p.made.set(None);
                    drop(Making::new(&p.maker, worker_id(2)));
                }
                drop(held);
                waiter.join().unwrap()
            });
            let raised = raised.into_inner().unwrap();
            assert_eq!(marks[2].load(Ordering::SeqCst), BOOST_NONE, "switched={switched}: worker 2 not raised");
            // A waiter that looked after the switch raises worker 3, which makes `p` now.
            assert!(raised.iter().all(|&i| switched && i == 3), "switched={switched}: {raised:?}");
            assert_eq!(did, !raised.is_empty());
            assert_eq!(p.maker.load(Ordering::Acquire), if switched { worker_id(3) } else { 0 });
            marks.iter().for_each(|m| m.store(BOOST_NONE, Ordering::SeqCst));
        }
        // Made before the first look: nothing to raise.
        let p = pending("pixel", "made", 0);
        p.maker.store(worker_id(1), Ordering::Release);
        let _ = p.made.set(None);
        assert!(!boost_maker_in(&p, &locks, &marks, |_| panic!("made already")));
        // Past the slots: never raised.
        let past = pending("pixel", "past the slots", 0);
        past.maker.store(worker_id(9), Ordering::Release);
        assert!(!boost_maker_in(&past, &locks, &marks, |_| panic!("no slot, no raise")));
    }

    /// A pipeline a draw asked for while it was still queued: a thread that
    /// waited for it from then (`wait_budgeted`, [`until_made`]) found no
    /// maker to raise, and might not wake again before it is made. The
    /// worker that takes it raises itself, once; the waiter then leaves it.
    #[test]
    fn a_worker_raises_itself_for_a_pipeline_asked_for_before_it_took_it() {
        let locks = [const { Mutex::new(()) }; 4];
        let boosted = [const { AtomicU8::new(BOOST_NONE) }; 4];
        let mut queue = Queue::new();
        let [asked, unasked] = [pending("pixel", "asked", 0), pending("vertex", "unasked", 0)];
        // As `ready` does: the ask is marked, then the pipeline queued.
        asked.asked.store(7, Ordering::Relaxed);
        assert_eq!(queue.push(&unasked, QUEUED), Some(true));
        assert_eq!(queue.push(&asked, REQUESTED), Some(true));
        // A waiter now finds no maker.
        assert_eq!(boost_target(asked.maker.load(Ordering::Acquire), false), None);

        let first = queue.pop(2).unwrap();
        assert!(Arc::ptr_eq(&first, &asked));
        let mut raises = 0;
        assert!(
            boost_on_pop(&locks[2], &boosted[2], &first, || {
                raises += 1;
                true
            }),
            "raised at the pop"
        );
        assert_eq!(raises, 1);
        assert_eq!(boosted[2].load(Ordering::SeqCst), BOOST_RAISED);
        // The waiter's next look finds it raised already, and leaves it.
        assert_eq!(boost_target(first.maker.load(Ordering::Acquire), false), Some(2));
        assert!(!boost_maker_in(&first, &locks, &boosted, |_| panic!("raised already")));
        // Set back after it, as after a waiter's raise.
        assert_eq!(after_made(&locks[2], &boosted[2], Some(false)), None);
        assert_eq!(boosted[2].load(Ordering::SeqCst), BOOST_NONE);

        // One nothing asked for keeps the worker where it is.
        let second = queue.pop(1).unwrap();
        assert!(Arc::ptr_eq(&second, &unasked));
        assert!(!boost_on_pop(&locks[1], &boosted[1], &second, || panic!("not asked for")));
        assert_eq!(boosted[1].load(Ordering::SeqCst), BOOST_NONE);
    }

    #[test]
    fn a_popped_pipeline_names_its_worker_until_it_is_done() {
        let mut queue = Queue::new();
        let [v, c] = [pending("vertex", "v", 0), pending("compute", "c", 0)];
        for p in [&v, &c] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        assert_eq!(v.maker.load(Ordering::Acquire), 0);
        let first = queue.pop(3).unwrap();
        assert!(Arc::ptr_eq(&first, &c));
        assert_eq!(c.maker.load(Ordering::Acquire), 4);
        assert_eq!(boost_target(c.maker.load(Ordering::Acquire), false), Some(3));
        {
            let _making = Making::new(&c.maker, worker_id(3));
        }
        assert_eq!(c.maker.load(Ordering::Acquire), 0);
        // Cleared on a panic out of `make` too.
        let second = queue.pop(0).unwrap();
        assert_eq!(second.maker.load(Ordering::Acquire), worker_id(0));
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _making = Making::new(&second.maker, worker_id(0));
            panic!("make failed");
        }));
        assert!(unwound.is_err());
        assert_eq!(v.maker.load(Ordering::Acquire), 0);
    }

    /// A worker that released its pipeline unasked ([`Pending::release_if_unasked`])
    /// can see it asked for, queued and taken by another worker before its
    /// own guard drops: the guard leaves the new worker's id, so a thread
    /// waiting for the pipeline raises the worker that makes it.
    #[test]
    fn a_departing_worker_clears_only_its_own_maker() {
        let mut queue = Queue::new();
        let p = pending("pixel", "released and taken again", 0);
        assert_eq!(queue.push(&p, QUEUED), Some(true));
        let taken = queue.pop(2).unwrap();
        {
            let _making = Making::new(&taken.maker, worker_id(2));
            assert!(taken.release_if_unasked(false));
            taken.asked.store(5, Ordering::Relaxed);
            assert_eq!(queue.push(&taken, REQUESTED), Some(true));
            let again = queue.pop(5).unwrap();
            assert!(Arc::ptr_eq(&again, &taken));
        }
        assert_eq!(taken.maker.load(Ordering::Acquire), worker_id(5), "the successor's id is kept");
        assert_eq!(boost_target(taken.maker.load(Ordering::Acquire), false), Some(5));
        // The successor's own guard clears it.
        drop(Making::new(&taken.maker, worker_id(5)));
        assert_eq!(taken.maker.load(Ordering::Acquire), 0);
    }

    #[test]
    fn worker_panic_releases_waiters_and_count() {
        let p = pending("vertex", "panics", 10);
        let waiting = WAITING.load(Ordering::Relaxed);
        let left = left_now();
        let panicked = PANICKED.load(Ordering::Relaxed);
        counted_in(&p);
        assert_eq!(WAITING.load(Ordering::Relaxed), waiting + 1);
        // A title thread waits for it as `wait_for` does.
        let waiter = {
            let p = p.clone();
            std::thread::spawn(move || {
                let (lock, done) = &DONE;
                let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
                let began = Instant::now();
                while p.made.get().is_none() {
                    held = done.wait_timeout(held, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
                    assert!(began.elapsed() < Duration::from_secs(10), "the waiter was never woken");
                }
            })
        };
        std::thread::sleep(Duration::from_millis(30));
        let ns = make_caught_with(&p, "a test", || panic!("a pipeline that panics while made"));
        finished(&p, ns);
        waiter.join().expect("the waiter returns");
        assert!(matches!(p.made.get(), Some(None)), "answered as one that cannot be made");
        assert_eq!(PANICKED.load(Ordering::Relaxed), panicked + 1);
        assert_eq!(WAITING.load(Ordering::Relaxed), waiting);
        assert_eq!(left_now(), left);
    }

    #[test]
    fn left_counts_balance_start_finished() {
        let mesh = Arc::new(Pending::new(vec![shader("mesh", "lm"), shader("pixel", "lp")], None));
        let ps = [pending("vertex", "lv", 1), pending("compute", "lc", 1), mesh.clone(), Arc::new(Pending::quad_of(&mesh))];
        assert_eq!(ps.iter().map(|p| p.kind).collect::<Vec<_>>(), [0, 2, 1, 3]);
        let before = left_now();
        let waiting = WAITING.load(Ordering::Relaxed);
        for p in &ps {
            counted_in(p);
        }
        let during = left_now();
        for k in 0..crate::prep::KINDS {
            assert_eq!(during[k], before[k] + 1, "{}", crate::prep::KIND_NAMES[k]);
        }
        for p in &ps {
            finished(p, 1_000);
        }
        assert_eq!(left_now(), before);
        assert_eq!(WAITING.load(Ordering::Relaxed), waiting);
        // Never under zero: a count set back after a leak does not wrap.
        let lone = pending("vertex", "lone", 1);
        let saved = WAITING.swap(0, Ordering::Relaxed);
        finished(&lone, 1);
        assert_eq!(WAITING.load(Ordering::Relaxed), 0);
        WAITING.store(saved, Ordering::Relaxed);
    }

    #[test]
    fn taken_counts_a_claim_until_finished() {
        // Taken from the queue and not made yet: no longer in it, still being
        // made for the stall check's look at a leaked count.
        let p = pending("vertex", "taken", 4);
        let _ = p.walker.set(Vec::new());
        let mut queue = Queue::new();
        queue.push(&p, QUEUED);
        counted_in(&p);
        let taken = TAKEN.load(Ordering::Relaxed);
        assert!(claim(&p));
        assert_eq!(TAKEN.load(Ordering::Relaxed), taken + 1);
        assert_eq!(queue.live_by_kind(), [0; crate::prep::KINDS], "the queue no longer holds it");
        finished(&p, 1);
        assert_eq!(TAKEN.load(Ordering::Relaxed), taken);
    }

    #[test]
    fn workers_park_not_leave() {
        // One only the hold has (index 9 of 9 outside a part): parked between
        // the parts and in play, working in either part.
        assert!(parks_with(9, 9, false, usize::MAX));
        assert!(!parks_with(9, 9, true, usize::MAX));
        assert!(!parks_with(8, 9, false, usize::MAX));
        // The memory gate parks those past what it allows, in a part too.
        assert!(parks_with(4, 9, true, 4));
        assert!(!parks_with(3, 9, true, 4));
        assert!(parks_with(2, 9, false, 2));
    }

    #[test]
    fn world_cap_with_parked_workers() {
        let mut queue = Queue::new();
        let [a, b] = [pending("vertex", "wa", 1), pending("vertex", "wb", 1)];
        queue.push(&a, QUEUED);
        queue.push(&b, QUEUED);
        let (_, capped) = queue.pop_capped(0, Some(1)).expect("queued");
        assert!(capped);
        assert!(queue.pop_capped(1, Some(1)).is_none());
        // Worker 0 parks (`park` gives its place up): another takes one.
        queue.done(0);
        assert!(queue.pop_capped(1, Some(1)).is_some_and(|(_, capped)| capped));
        // At the phases there is no cap: parked workers coming back take all.
        assert!(!in_world(false, true, true));
        assert!(!in_world(true, false, true));
        assert_eq!(queue.live_by_kind(), [0; crate::prep::KINDS]);
    }

    /// larp-amd 76d0bb80: at most 8 workers by default on AMD; asked counts and other vendors
    /// as they are.
    #[test]
    fn amd_worker_cap_by_vendor_unless_asked() {
        use crate::amdgen::Vendor;
        assert_eq!(vendor_capped((18, 24), false, Vendor::Amd), (8, 8));
        assert_eq!(vendor_capped((6, 12), false, Vendor::Amd), (6, 8));
        assert_eq!(vendor_capped((18, 24), true, Vendor::Amd), (18, 24));
        for other in [Vendor::Nvidia, Vendor::Intel, Vendor::Other] {
            assert_eq!(vendor_capped((18, 24), false, other), (18, 24), "{other:?}");
        }
    }

    #[test]
    fn intel_worker_cap_by_memory() {
        assert_eq!(intel_worker_cap(true, Some(64)), 2);
        assert_eq!([None, Some(15), Some(16)].map(|ram| intel_worker_cap(false, ram)), [3; 3]);
        assert_eq!([Some(23), Some(31), Some(63)].map(|ram| intel_worker_cap(false, ram)), [4, 6, 6]);
        assert_eq!(asked_workers(Some("auto"), 24), None, "auto: by the card");
        assert_eq!(asked_workers(Some("high"), 24), Some(18), "the launcher's count is kept");
    }

    #[test]
    fn the_glass_is_made_on_rx7000_and_never_left_out_elsewhere() {
        use crate::amdgen::Vendor;
        for rdna3 in [0x744c, 0x747e, 0x73f0, 0x7480] {
            assert!(!glass_left_out_for(None, Vendor::Amd, rdna3), "{rdna3:#x}");
            assert!(glass_left_out_for(Some("0"), Vendor::Amd, rdna3));
        }
        // RX 6800, RX 9070 XT, RX 9060 XT, a card the table does not know.
        for other in [0x73bf, 0x7550, 0x7590, 0x0001] {
            assert!(glass_left_out_for(None, Vendor::Amd, other), "{other:#x}");
            assert!(!glass_left_out_for(Some("1"), Vendor::Amd, other));
        }
        for vendor in [Vendor::Nvidia, Vendor::Intel, Vendor::Other] {
            for value in [None, Some("0"), Some("1")] {
                assert!(!glass_left_out_for(value, vendor, 0x2c18), "{vendor:?}");
            }
        }
    }

    /// larp-amd a8ec6b5a's cases, and FAVELA's vendor gate: never on another vendor's card.
    #[test]
    fn amd_leave_out_defaults_and_switch() {
        let rx9000 = |v: Option<&str>| amd_leave_out_list(v, true);
        let other = |v: Option<&str>| amd_leave_out_list(v, false);
        assert_eq!(rx9000(None), vec![AMD_MESH_RX9000]);
        assert_eq!(rx9000(Some("")), vec![AMD_MESH_RX9000]);
        assert_eq!(rx9000(Some("default")), vec![AMD_MESH_RX9000]);
        assert!(other(None).is_empty());
        assert!(other(Some("default")).is_empty());
        assert!(rx9000(Some("off")).is_empty());
        assert!(rx9000(Some(" 0 ")).is_empty());
        assert!(rx9000(Some("None")).is_empty());
        assert_eq!(other(Some("on")), vec![AMD_MESH_RX9000]);
        assert_eq!(other(Some("1")), vec![AMD_MESH_RX9000]);
        assert_eq!(rx9000(Some("default,4cc64e0e379e2541")), vec![AMD_MESH_RX9000, AMD_MESH_ASKED]);
        assert_eq!(other(Some("default,4CC64E0E379E2541")), vec![AMD_MESH_ASKED]);
        assert_eq!(rx9000(Some("4cc64e0e379e2541")), vec![AMD_MESH_ASKED]);
        assert_eq!(other(Some("on,4cc64e0e379e2541")), vec![AMD_MESH_RX9000, AMD_MESH_ASKED]);
        assert_eq!(rx9000(Some("default,on,06a8af4c912176a2,xyz,1234")), vec![AMD_MESH_RX9000]);
        // By card: an RX 9070 XT leaves it out, an RX 7800 XT draws it, an NVIDIA or Intel card
        // (whatever its device id, whatever is asked) leaves nothing out.
        use crate::amdgen::Vendor;
        assert_eq!(amd_leave_out_for(None, Vendor::Amd, 0x7550), vec![AMD_MESH_RX9000]);
        assert!(amd_leave_out_for(None, Vendor::Amd, 0x747e).is_empty());
        for vendor in [Vendor::Nvidia, Vendor::Intel, Vendor::Other] {
            assert!(amd_leave_out_for(None, vendor, 0x7550).is_empty(), "{vendor:?}");
            assert!(amd_leave_out_for(Some("on,4cc64e0e379e2541"), vendor, 0x7550).is_empty(), "{vendor:?}");
        }
    }

    #[test]
    fn worker_count_high_is_gated_not_capped() {
        // The launcher's `high` on 24 processors and 15 GiB: 18, not the memory's 4.
        assert_eq!(counts_for(asked_workers(Some("high"), 24), 24, Some(15)), (18, 18));
        assert_eq!(counts_for(asked_workers(Some(" MAX "), 24), 24, Some(63)), (24, 24));
        assert_eq!(counts_for(asked_workers(Some("6"), 24), 24, Some(63)), (6, 6));
        // Not asked: the defaults, within the memory.
        assert_eq!(counts_for(asked_workers(None, 24), 24, Some(15)), (4, 4));
        // The gate holds them when memory runs short.
        assert_eq!(crate::prep::memgate_next(18, 18, 1 << 30, 40 << 30), 9);
    }

    #[test]
    fn the_queue_counts_what_it_really_holds_once() {
        let mut queue = Queue::new();
        let [a, b, c] = [pending("vertex", "qa", 1), pending("compute", "qb", 1), pending("vertex", "qc", 1)];
        for p in [&a, &b, &c] {
            queue.push(p, QUEUED);
        }
        // Asked for: in two lanes, counted once.
        queue.push(&a, REQUESTED);
        assert_eq!(queue.live_by_kind(), [2, 0, 1, 0]);
        // Claimed by a title thread: no more.
        c.queue_state.store(MAKING, Ordering::Relaxed);
        assert_eq!(queue.live_by_kind(), [1, 0, 1, 0]);
    }
}
