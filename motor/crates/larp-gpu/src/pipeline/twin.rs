//! FAVELA (23/12/2026), for our own measuring only: a second host pipeline
//! for each one a measured scene draws or dispatches with, its programs taken
//! from another folder (`LARP_SHADER_TWIN=<folder>`, and `LARP_SHADER_TWIN_2`
//! to `_4` for three forms more; off unless set, and nothing without a route
//! whose `LARP_BENCH_ALTERNA` names the same switch).
//!
//! What it is for: a form of the translator (another way to write a guard, 16
//! bits, another optimizer, a program written by hand) costs or gains some
//! tenths of a millisecond, less than two openings of the title differ by.
//! Here both forms are made in one opening, and the side of the block
//! ([`crate::alternate`]) says which of the two a bind sets. The folder holds
//! what `LARP_SHADER_SAVE=<folder>` writes with the form's switches on: the
//! code of each program (`<hash>.<stage>.dxil`; `-quad` and `-plain` after the
//! stage for its quad mask variant and for its translation without promoted
//! views) and its face beside it (`.face`, [`crate::shader_replace::face_of`]:
//! everything the host binds for it).
//!
//! Only what is bound the same way is taken: the same face (or, for a file
//! without one, no resource the host does not declare), the same signatures,
//! the same thread group. The pipeline of the title is not touched: its root
//! signature, its bindings and its names serve both, and only the state object
//! set differs. A program without a file, with the same code or refused runs
//! its own code on both sides, and is counted ([`Summary`]).
//!
//! The twins are made by threads of our own below the title's priority, from
//! the first scene that wants them on ([`want`]); the runner measures once
//! none is owed ([`pending`]), and a bind that finds its twin not made yet is
//! counted apart ([`Side::Missing`]), so a frame that was not wholly of its
//! side is known. Their blobs go to the pipeline cache as any other's: made
//! again in the next opening they are read, not compiled.
//!
//! A program written by hand and wrong can hang the card, as with
//! `LARP_SHADER_REPLACE`: never for the player.
//!
//! Our own code (GPL-3.0-or-later, as the rest of the engine).

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::AcqRel, Ordering::Acquire, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;

use larp_shader::emit::HostShader;
use larp_shader::{Container, DxilProgram, FourCC, ShaderKind};
use windows::Win32::Graphics::Direct3D12::ID3D12PipelineState;

use super::host::{GraphicsState, HostPipeline};
use super::make::Pending;
use super::{Shader, Translated, takes_extra_root};
use crate::alternate::{self, Set, TWINS};
use crate::shader_replace;

/// The folder of each of [`TWINS`], each named as the variable that holds it:
/// none unless a route of this opening turns it.
fn folders() -> &'static [Option<PathBuf>; TWINS.len()] {
    static FOLDERS: OnceLock<[Option<PathBuf>; TWINS.len()]> = OnceLock::new();
    FOLDERS.get_or_init(|| TWINS.map(|s| folder(alternate::listed(s), std::env::var_os(alternate::name(s)))))
}

fn folder(listed: bool, value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|v| listed && !matches!(v.to_string_lossy().trim(), "" | "0")).map(PathBuf::from)
}

/// Whether this opening has twins at all.
#[inline]
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = folders().iter().any(Option::is_some);
        if on {
            for (switch, folder) in TWINS.iter().zip(folders()) {
                if let Some(folder) = folder {
                    tracing::info!(target: "larp_gpu::host", "{}={}: a second pipeline with that folder's programs, alternated in the route's scenes (measurement only)", alternate::name(*switch), folder.display());
                }
            }
        }
        on
    })
}

/// Why a route that turns `switches` cannot run (none: it can): the folder of
/// a twin's switch among them is not said, or has no program.
pub(crate) fn cannot(switches: Set) -> Option<String> {
    TWINS.into_iter().filter(|&s| switches.has(s)).find_map(|s| {
        let name = alternate::name(s);
        let Some(folder) = folder(true, std::env::var_os(name)) else {
            return Some(format!("{name} nao diz a pasta dos programas do lado B"));
        };
        let has = std::fs::read_dir(&folder)
            .is_ok_and(|all| all.flatten().any(|e| e.path().extension().is_some_and(|x| x == "dxil")));
        (!has).then(|| format!("{name}: a pasta {} nao existe ou nao tem programa (.dxil)", folder.display()))
    })
}

/// What a bind was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    /// Nothing to choose: no twin's switch is turned now, or it has no twin.
    Alone,
    /// It has a twin, and its own code was given.
    Own,
    /// Its twin was given.
    Twin,
    /// Its twin was to be given and is not made yet: its own code was.
    Missing,
}

/// A host pipeline's twins, one a folder: made or not (`None` inside: it has
/// none, for good), and whether they were asked for.
pub(crate) struct Twins<T = ID3D12PipelineState> {
    asked: AtomicBool,
    made: [OnceLock<Option<T>>; TWINS.len()],
}

impl<T> Default for Twins<T> {
    fn default() -> Self {
        Twins { asked: AtomicBool::new(false), made: [const { OnceLock::new() }; TWINS.len()] }
    }
}

impl<T> Twins<T> {
    /// What a bind now is given, `own` being the pipeline's own.
    fn choose<'a>(&'a self, own: &'a T) -> (&'a T, Side) {
        match TWINS.iter().enumerate().find_map(|(at, &s)| Some((at, alternate::held(s)?))) {
            Some((at, turned)) => pick(self.made[at].get(), turned, own),
            None => (own, Side::Alone),
        }
    }
}

fn pick<'a, T>(made: Option<&'a Option<T>>, turned: bool, own: &'a T) -> (&'a T, Side) {
    match (made, turned) {
        (Some(Some(twin)), true) => (twin, Side::Twin),
        (Some(Some(_)), false) => (own, Side::Own),
        (None, true) => (own, Side::Missing),
        (Some(None), _) | (None, false) => (own, Side::Alone),
    }
}

impl HostPipeline {
    /// The state object a bind of it sets now, and whose it is.
    #[inline]
    pub(crate) fn bound(&self) -> (&ID3D12PipelineState, Side) {
        if on() { self.twins.choose(&self.pso) } else { (&self.pso, Side::Alone) }
    }
}

/// Binds since [`binds_taken`], as `alternate::Mark::twins` has them, on lines
/// of memory apart for the threads that record.
#[repr(align(64))]
struct Shard([AtomicU32; 3]);
static BINDS: [Shard; 16] = [const { Shard([const { AtomicU32::new(0) }; 3]) }; 16];

/// A bind was given `side`.
pub(crate) fn count(side: Side) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    thread_local! {
        static MINE: usize = NEXT.fetch_add(1, Relaxed) % BINDS.len();
    }
    let at = match side {
        Side::Alone => return,
        Side::Own => 0,
        Side::Twin => 1,
        Side::Missing => 2,
    };
    BINDS[MINE.with(|m| *m)].0[at].fetch_add(1, Relaxed);
}

/// The binds counted since it was last asked: given their own code, the twin's,
/// and those whose twin was missing.
pub(crate) fn binds_taken() -> [u32; 3] {
    let mut all = [0; 3];
    for shard in &BINDS {
        for (sum, n) in all.iter_mut().zip(&shard.0) {
            *sum += n.swap(0, Relaxed);
        }
    }
    all
}

/// Whether pipelines used from now on are given twins ([`want`]).
static WANTED: AtomicBool = AtomicBool::new(false);
/// Pipelines asked for and not answered yet.
static PENDING: AtomicU64 = AtomicU64::new(0);
/// Asked for since the start.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// From now on each pipeline drawn or dispatched with is given its twins: the
/// runner, before a scene that turns one settles (what the title drew while it
/// loaded is left alone).
pub(crate) fn want() {
    if on() && !WANTED.swap(true, Relaxed) {
        COST.lock().unwrap_or_else(|e| e.into_inner()).began = Some((Instant::now(), crate::host::private_resident()));
    }
}

/// Pipelines whose twins are owed.
pub(crate) fn pending() -> u64 {
    PENDING.load(Acquire)
}

/// `made`, the host pipeline of `p`, is used: its twins are made, once.
#[inline]
pub(crate) fn ask(p: &Arc<Pending>, made: &HostPipeline) {
    if !WANTED.load(Relaxed) || made.twins.asked.load(Relaxed) {
        return;
    }
    // (One that runs with its walks until its queries are made is another: `p` is asked for at the
    // first use of its own.)
    if !p.twin_parts().is_some_and(|parts| std::ptr::eq(parts.own, made)) || made.twins.asked.swap(true, AcqRel) {
        return;
    }
    PENDING.fetch_add(1, AcqRel);
    ASKED.fetch_add(1, Relaxed);
    start();
    let (queue, wake) = &QUEUE;
    queue.lock().unwrap_or_else(|e| e.into_inner()).push_back(p.clone());
    wake.notify_one();
}

/// `made` gets no twins: its programs are a form no folder holds (the title's meshlets in pieces,
/// `LARP_MESHLET_CUT`). A bind of it is then of no side, not one whose twin is missing.
pub(crate) fn has_none(made: &HostPipeline) {
    if !made.twins.asked.swap(true, AcqRel) {
        for twin in &made.twins.made {
            let _ = twin.set(None);
        }
    }
}

static QUEUE: (Mutex<VecDeque<Arc<Pending>>>, Condvar) = (Mutex::new(VecDeque::new()), Condvar::new());

/// The threads that make them, started with the first one asked for.
fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 3).clamp(2, 8);
        let started = (0..threads)
            .filter(|i| std::thread::Builder::new().name(format!("larp-shader-twin-{i}")).spawn(work).is_ok())
            .count();
        tracing::info!(target: "larp_gpu::host", threads = started, "shader twins: made in the background from now on");
    });
}

fn work() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    // SAFETY: a plain call on our own thread's pseudo handle.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    // (Not the title pipeline's own name: a driver that dies on a twin says nothing of that one.)
    super::blobs::pipeline_key("shader twin");
    loop {
        let p = {
            let (queue, wake) = &QUEUE;
            let mut queue = queue.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(p) = queue.pop_front() {
                    break p;
                }
                queue = wake.wait(queue).unwrap_or_else(|e| e.into_inner());
            }
        };
        let _answered = Answered;
        make(&p);
    }
}

/// One is owed less, however its making ended.
struct Answered;

impl Drop for Answered {
    fn drop(&mut self) {
        PENDING.fetch_sub(1, AcqRel);
    }
}

/// What a host pipeline's twin is made from ([`Pending::twin_parts`]).
pub(super) struct Parts<'a> {
    pub(super) shaders: &'a [Arc<Shader>],
    pub(super) graphics: Option<&'a GraphicsState>,
    pub(super) quad: bool,
    pub(super) own: &'a HostPipeline,
}

fn make(p: &Pending) {
    let Some(parts) = p.twin_parts() else { return };
    for (at, folder) in folders().iter().enumerate() {
        let Some(folder) = folder else { continue };
        let began = Instant::now();
        let made = twin(at, folder, &parts);
        let mut cost = COST.lock().unwrap_or_else(|e| e.into_inner());
        if made.is_some() {
            let us = began.elapsed().as_micros() as u64;
            (cost.sum_us, cost.longest_us) = (cost.sum_us + us, cost.longest_us.max(us));
        }
        cost.last = Some(Instant::now());
        drop(cost);
        let _ = parts.own.twins.made[at].set(made);
    }
}

/// The state object of `parts`' pipeline with `folder`'s programs in place of
/// its own; none if none of its programs is another there.
fn twin(at: usize, folder: &Path, parts: &Parts) -> Option<ID3D12PipelineState> {
    let mut other = false;
    let mut with: Vec<Arc<Shader>> = Vec::with_capacity(parts.shaders.len());
    for s in parts.shaders {
        let code = parts.own.stages.iter().find(|stage| Arc::ptr_eq(&stage.shader, s)).and_then(|stage| {
            let form = Form::of(s, stage.quad, stage.unpromoted)?;
            let stem = form.stem(&s.hash, s.stage);
            let found = program(folder, &stem, s.stage, stage.translated());
            note(at, stem, &found);
            match found {
                Program::Other(code) => Some((form, code)),
                _ => None,
            }
        });
        with.push(match code {
            Some((form, code)) => {
                other = true;
                Arc::new(with_code(s, form, code))
            }
            None => s.clone(),
        });
    }
    let pipelines = &PIPELINES[at];
    if !other {
        pipelines[1].fetch_add(1, Relaxed);
        return None;
    }
    // (The same root signature object: what the list has set serves both.)
    let made = HostPipeline::new_like(&with, parts.graphics, parts.quad, Some(&parts.own.root)).filter(|m| bound_alike(m, parts.own));
    pipelines[if made.is_some() { 0 } else { 2 }].fetch_add(1, Relaxed);
    Some(made?.pso)
}

/// Whether two host pipelines take what is bound for them at the same places:
/// their root signatures are then of the same parameters.
fn bound_alike(a: &HostPipeline, b: &HostPipeline) -> bool {
    a.rects == b.rects
        && a.stages.len() == b.stages.len()
        && a.stages.iter().zip(&b.stages).all(|(a, b)| {
            (a.quad, a.unpromoted, a.user_data, a.list_block) == (b.quad, b.unpromoted, b.user_data, b.list_block)
                && (&a.root_cbvs, &a.promoted_cbvs, &a.root_srvs, &a.root_uavs)
                    == (&b.root_cbvs, &b.promoted_cbvs, &b.root_srvs, &b.root_uavs)
        })
}

/// Which of a shader's translations a stage runs: its quad mask variant's
/// (`quad`), and the one without promoted views (`plain`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Form {
    pub(crate) quad: bool,
    pub(crate) plain: bool,
}

impl Form {
    /// Of a stage of `s` that runs `quad` and `unpromoted` as `host::Stage` says them: one whose
    /// translation promotes nothing runs that one either way ([`Shader::unpromoted`]).
    fn of(s: &Shader, quad: bool, unpromoted: bool) -> Option<Form> {
        let t = if quad { s.quad_translated()? } else { s.translated()? };
        Some(Form { quad, plain: unpromoted && takes_extra_root(&t.host) && !t.replaced })
    }

    /// The name of its files, without an ending.
    pub(crate) fn stem(self, hash: &str, stage: &str) -> String {
        format!("{hash}.{stage}{}{}", if self.quad { "-quad" } else { "" }, if self.plain { "-plain" } else { "" })
    }
}

/// `s` with `code` in place of its translation's in `form`; its other
/// translations and all the host binds for it as they are. (Without its
/// container: nothing is translated from it.)
fn with_code(s: &Shader, form: Form, code: Vec<u8>) -> Shader {
    let mut code = Some(code);
    let mut cell = |from: &OnceLock<Option<Translated>>, of: Form| {
        let to = OnceLock::new();
        if let Some(Some(t)) = from.get() {
            let mut host = t.host.clone();
            if of == form
                && let Some(code) = code.take()
            {
                host.dxil = code;
            }
            let _ = to.set(Some(Translated {
                host,
                used: t.used.clone(),
                stores: t.stores,
                stores_by_address: t.stores_by_address,
                stores_images: t.stores_images,
                threads: t.threads,
                replaced: t.replaced,
            }));
        }
        to
    };
    Shader {
        stage: s.stage,
        hash: s.hash.clone(),
        cull: s.cull,
        container: Vec::new(),
        translated: cell(&s.translated, Form { quad: false, plain: false }),
        quad: cell(&s.quad, Form { quad: true, plain: false }),
        unpromoted: [
            cell(&s.unpromoted[0], Form { quad: false, plain: true }),
            cell(&s.unpromoted[1], Form { quad: true, plain: true }),
        ],
        ambient: OnceLock::new(),
    }
}

/// What a folder has for a program.
#[derive(Debug, PartialEq, Eq)]
enum Program {
    /// Other code, bound the same way.
    Other(Vec<u8>),
    Same,
    NoFile,
    /// Its code here is a replacement's (`LARP_SHADER_REPLACE`): on both sides.
    Replaced,
    Refused(String),
}

fn program(folder: &Path, stem: &str, stage: &str, own: &Translated) -> Program {
    if own.replaced {
        return Program::Replaced;
    }
    let Ok(code) = std::fs::read(folder.join(format!("{stem}.dxil"))) else { return Program::NoFile };
    if code == own.host.dxil {
        return Program::Same;
    }
    let face = std::fs::read_to_string(folder.join(format!("{stem}.face"))).ok();
    match fits(code, face.as_deref(), stage, &own.host) {
        Ok(code) => Program::Other(code),
        Err(why) => Program::Refused(why),
    }
}

/// `code` made ready to run where `own` does, or why it may not.
fn fits(mut code: Vec<u8>, face: Option<&str>, stage: &str, own: &HostShader) -> Result<Vec<u8>, String> {
    let kind = match stage {
        "vertex" => ShaderKind::Vertex,
        "pixel" => ShaderKind::Pixel,
        "compute" => ShaderKind::Compute,
        "mesh" => ShaderKind::Mesh,
        _ => return Err("a stage without twins".into()),
    };
    if let Some(face) = face
        && let Some(field) = shader_replace::faces_differ(face, &shader_replace::face_of(own))
    {
        return Err(format!("another interface: {field}"));
    }
    {
        let (new, old) = (parsed(&code)?, parsed(&own.dxil)?);
        if new.size != code.len() {
            return Err("a container cut short or followed by more".into());
        }
        let program = new.part(FourCC::DXIL).ok_or("no DXIL part")?;
        let program = DxilProgram::parse(program.data).map_err(|e| format!("a DXIL part that does not parse ({e})"))?;
        if program.kind != kind {
            return Err("a program of another stage".into());
        }
        if new.part(FourCC::RTS0).is_some() {
            return Err("a root signature of its own".into());
        }
        // (What a face says of its bindings is the translator's own word; without one the
        // container's is taken.)
        if face.is_none()
            && let Some(binding) = shader_replace::undeclared(&new, own)?
        {
            return Err(format!("it binds {binding}, which the host does not declare for it"));
        }
        for part in [FourCC::ISG1, FourCC::OSG1, FourCC::PSG1] {
            if elements(&new, part)? != elements(&old, part)? {
                return Err(format!("another signature ({part})"));
            }
        }
        if sizes(&new)? != sizes(&old)? {
            return Err("another thread group or mesh size".into());
        }
    }
    let digest = larp_shader::emit::container_digest(&code);
    code[4..20].copy_from_slice(&digest);
    Ok(code)
}

fn parsed(bytes: &[u8]) -> Result<Container<'_>, String> {
    Container::parse(bytes).map_err(|e| format!("a container that does not parse ({e})"))
}

fn word(data: &[u8], at: usize) -> Result<u32, String> {
    data.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes"))).ok_or_else(|| "a part cut short".into())
}

/// An element of a signature: its name, then its stream, index, system value,
/// type and register, its mask, its least precision.
type Element = (Vec<u8>, [u32; 5], u8, u32);

/// The elements of `c`'s signature `part` (none without it), in an order of
/// their own, but for which of their components the program reads or never
/// writes, which is its own affair. The part: a count and where the elements
/// begin, 32 bytes each.
fn elements(c: &Container, part: FourCC) -> Result<Vec<Element>, String> {
    let Some(part) = c.part(part) else { return Ok(Vec::new()) };
    let data = part.data;
    let first = word(data, 4)? as usize;
    let mut all = (0..word(data, 0)? as usize)
        .map(|i| -> Result<Element, String> {
            let at = first + i * 32;
            let w = |k: usize| word(data, at + 4 * k);
            let name = data.get(w(1)? as usize..).ok_or("a part cut short")?;
            let name = name.split(|&b| b == 0).next().unwrap_or_default().to_ascii_uppercase();
            let mask = *data.get(at + 24).ok_or("a part cut short")?;
            Ok((name, [w(0)?, w(2)?, w(3)?, w(4)?, w(5)?], mask, w(7)?))
        })
        .collect::<Result<Vec<_>, _>>()?;
    all.sort();
    Ok(all)
}

/// A program's thread group, and a mesh program's most vertices and primitives
/// and its topology (`PSV0`'s runtime info, from its version 2 on).
fn sizes(c: &Container) -> Result<([u32; 3], [u32; 2], u32), String> {
    let data = c.part(FourCC::PSV0).ok_or("no PSV0 part")?.data;
    if word(data, 0)? < 48 {
        return Err("a PSV0 part without the thread group".into());
    }
    let at = |k: usize| word(data, 4 + k);
    let threads = [at(36)?, at(40)?, at(44)?];
    // (the first bytes are each stage's own: a mesh program's alone are read)
    const MESH: u32 = 13;
    if at(24)? & 0xFF != MESH {
        return Ok((threads, [0; 2], 0));
    }
    let most = at(12)?;
    Ok((threads, [most & 0xFFFF, most >> 16], at(24)? >> 24))
}

/// What a folder gave, for [`Summary`]: each program once, by its file's name.
type Programs = HashMap<(usize, String), (usize, String)>;
static PROGRAMS: Mutex<Option<Programs>> = Mutex::new(None);
/// By folder, the pipelines with a twin, those with none of their programs
/// another there, and those the host refused.
static PIPELINES: [[AtomicU32; 3]; TWINS.len()] = [const { [const { AtomicU32::new(0) }; 3] }; TWINS.len()];

fn note(at: usize, stem: String, found: &Program) {
    let (kind, why) = match found {
        Program::Other(_) => (0, String::new()),
        Program::Same => (1, String::new()),
        Program::NoFile => (2, String::new()),
        Program::Replaced => (3, String::new()),
        Program::Refused(why) => (4, why.clone()),
    };
    PROGRAMS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert((at, stem), (kind, why));
}

/// What making them took.
struct Cost {
    /// When they were first wanted, and the process's memory then.
    began: Option<(Instant, u64)>,
    last: Option<Instant>,
    sum_us: u64,
    longest_us: u64,
}
static COST: Mutex<Cost> = Mutex::new(Cost { began: None, last: None, sum_us: 0, longest_us: 0 });

/// What became of a folder's programs and of the pipelines of the scenes so
/// far, and what it took (all folders together).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub switch: &'static str,
    /// Programs with other code, the same code, no file, a replacement on both
    /// sides, and refused.
    pub programs: [u32; 5],
    /// Why some were refused, the most common first.
    pub refused: Vec<(String, u32)>,
    /// Pipelines with a twin, without one, refused by the host, and owed.
    pub pipelines: [u32; 4],
    /// Milliseconds: from when they were first wanted to the last made, the
    /// sum over the threads, the longest one.
    pub ms: [u64; 3],
    /// The process's memory now over what it was before the first, in MB (the
    /// title's own growth with it).
    pub grown_mb: i64,
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [other, same, none, replaced, refused] = self.programs;
        let [with, alone, by_host, owed] = self.pipelines;
        write!(
            f,
            "{}: programas outros {other} iguais {same} sem arquivo {none} trocados {replaced} recusados {refused}; \
             pipelines com gemeo {with} sem {alone} recusadas {by_host} faltando {owed}; preparo {} ms (soma {} ms, maior {} ms), memoria {:+} MB",
            self.switch, self.ms[0], self.ms[1], self.ms[2], self.grown_mb
        )?;
        for (why, n) in &self.refused {
            write!(f, "; recusa {n}x {why}")?;
        }
        Ok(())
    }
}

/// [`Summary`] of each folder there is, said in the log too.
pub(crate) fn summaries() -> Vec<Summary> {
    let (began, last, sum_us, longest_us) = {
        let c = COST.lock().unwrap_or_else(|e| e.into_inner());
        (c.began, c.last, c.sum_us, c.longest_us)
    };
    let took = began.zip(last).map_or(0, |((from, _), to)| to.saturating_duration_since(from).as_millis() as u64);
    let grown = began.map_or(0, |(_, before)| crate::host::private_resident() as i64 - before as i64);
    let programs = PROGRAMS.lock().unwrap_or_else(|e| e.into_inner());
    let folders = folders().iter().enumerate().filter(|(_, folder)| folder.is_some());
    let all: Vec<Summary> = folders
        .map(|(at, _)| {
            let mut s = Summary { switch: alternate::name(TWINS[at]), ms: [took, sum_us / 1000, longest_us / 1000], grown_mb: grown >> 20, ..Summary::default() };
            let mut refused: HashMap<&str, u32> = HashMap::new();
            for (_, (kind, why)) in programs.iter().flatten().filter(|((of, _), _)| *of == at) {
                s.programs[*kind] += 1;
                if !why.is_empty() {
                    *refused.entry(why).or_default() += 1;
                }
            }
            s.refused = refused.into_iter().map(|(why, n)| (why.to_owned(), n)).collect();
            s.refused.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            s.refused.truncate(6);
            let [with, alone, by_host] = PIPELINES[at].each_ref().map(|n| n.load(Relaxed));
            s.pipelines = [with, alone, by_host, pending() as u32];
            s
        })
        .collect();
    drop(programs);
    for s in &all {
        tracing::info!(target: "larp_gpu::host", asked = ASKED.load(Relaxed), "shader twins: {s}");
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A container of `parts`, its digest not set.
    fn container(parts: &[(FourCC, Vec<u8>)]) -> Vec<u8> {
        let head = 0x20 + 4 * parts.len();
        let size = head + parts.iter().map(|(_, d)| 8 + d.len()).sum::<usize>();
        let mut c = b"DXBC".to_vec();
        c.extend([0; 16]);
        c.extend([1, 0, 0, 0]);
        c.extend((size as u32).to_le_bytes());
        c.extend((parts.len() as u32).to_le_bytes());
        let mut at = head;
        for (_, d) in parts {
            c.extend((at as u32).to_le_bytes());
            at += 8 + d.len();
        }
        for (name, d) in parts {
            c.extend(name.0);
            c.extend((d.len() as u32).to_le_bytes());
            c.extend(d);
        }
        c
    }

    fn words(all: &[u32]) -> Vec<u8> {
        all.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// A signature of one element `TEXCOORD<index>`, with the masks given.
    fn signature(index: u32, mask: u8, reads: u8) -> Vec<u8> {
        let mut s = words(&[1, 8, 0, 40, index, 0, 3, 0]);
        s.extend([mask, reads, 0, 0]);
        s.extend(words(&[0]));
        s.extend(b"TEXCOORD\0\0\0\0");
        s
    }

    /// `PSV0` of a program of kind `kind` with a thread group, without resources.
    fn psv(kind: u32, threads: [u32; 3], most: u32) -> Vec<u8> {
        let [x, y, z] = threads;
        words(&[48, 0, 0, 0, most, 0, 0, kind, 0, 0, x, y, z, 0])
    }

    /// The program header a DXIL part begins with, and the first word of a bitcode.
    fn dxil(kind: u32) -> Vec<u8> {
        let mut d = words(&[kind << 16 | 0x66, 7]);
        d.extend(b"DXIL");
        d.extend(words(&[0x106, 16, 4]));
        d.extend([0x42, 0x43, 0xC0, 0xDE]);
        d
    }

    const COMPUTE: u32 = 5;
    const PIXEL: u32 = 0;
    const MESH: u32 = 13;

    fn compute(threads: [u32; 3]) -> Vec<u8> {
        container(&[(FourCC::DXIL, dxil(COMPUTE)), (FourCC::PSV0, psv(COMPUTE, threads, 0))])
    }

    fn host(stage: larp_shader::HwStage, dxil: Vec<u8>) -> HostShader {
        HostShader {
            stage,
            dxil,
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: vec![1],
            root_srvs: vec![2],
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 3,
            lds_meetings: [1, 2],
            constant_reads: vec![(1, 8, 64, 5)],
            slot_views: Vec::new(),
            promoted_cbvs: Vec::new(),
            list_block: Vec::new(),
        }
    }

    #[test]
    fn a_bind_takes_the_side_of_its_block() {
        let (own, twin) = (1, Some(2));
        assert_eq!(pick(Some(&twin), true, &own), (&2, Side::Twin));
        assert_eq!(pick(Some(&twin), false, &own), (&1, Side::Own));
        assert_eq!(pick(Some(&None), true, &own), (&1, Side::Alone));
        assert_eq!(pick(None, true, &own), (&1, Side::Missing));
        assert_eq!(pick(None, false, &own), (&1, Side::Alone));
        // Nothing is turned outside a scene.
        let twins = Twins::<u32>::default();
        let _ = twins.made[0].set(twin);
        let _one = alternate::ONE_SCENE.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(twins.choose(&own), (&1, Side::Alone));
    }

    #[test]
    fn the_folder_is_taken_only_where_its_switch_is_turned() {
        let some = || Some(OsString::from("D:/x"));
        assert_eq!(folder(true, some()), Some(PathBuf::from("D:/x")));
        assert_eq!(folder(false, some()), None);
        assert_eq!(folder(true, None), None);
        assert_eq!(folder(true, Some("0".into())), None);
        assert_eq!(folder(true, Some(" ".into())), None);
        // Not in a test's own environment: nothing of this is on.
        assert!(!on() && pending() == 0 && summaries().is_empty());
        assert_eq!(cannot(Set::default()), None);
        assert_eq!(cannot(Set::of(alternate::Switch::BorrowCopies)), None);
        // Asked for without its folder: whose is missing is said.
        let why = cannot(Set::of(TWINS[1])).unwrap();
        assert!(why.contains(alternate::name(TWINS[1])), "{why}");
    }

    #[test]
    fn every_twin_has_a_switch_of_its_own_name() {
        for (k, &s) in TWINS.iter().enumerate() {
            let suffix = if k == 0 { String::new() } else { format!("_{}", k + 1) };
            assert_eq!(alternate::name(s), format!("LARP_SHADER_TWIN{suffix}"));
        }
    }

    #[test]
    fn a_program_bound_the_same_way_is_taken_and_signed() {
        let own = host(larp_shader::HwStage::Cs, compute([8, 8, 1]));
        let face = shader_replace::face_of(&own);
        let mut other = own.clone();
        // (what is only counted may differ)
        (other.half_accesses, other.lds_meetings, other.constant_reads[0].3) = (0, [0; 2], 9);
        assert_eq!(shader_replace::face_of(&other), face);
        let mut code = compute([8, 8, 1]);
        code[4] = 0xFF;
        let taken = fits(code.clone(), Some(&face), "compute", &own).unwrap();
        assert_eq!(taken[4..20], larp_shader::emit::container_digest(&code));
        assert_eq!(taken[20..], code[20..]);
        // Without a face its own list of bindings is looked at: it has none.
        assert!(fits(code.clone(), None, "compute", &own).is_ok());
        other.root_srvs.push(7);
        let why = fits(code, Some(&shader_replace::face_of(&other)), "compute", &own).unwrap_err();
        assert!(why.contains("root_srvs"), "{why}");
    }

    #[test]
    fn another_shape_is_refused() {
        let own = host(larp_shader::HwStage::Cs, compute([8, 8, 1]));
        for (what, code) in [
            ("group", compute([8, 4, 1])),
            ("another stage", container(&[(FourCC::DXIL, dxil(PIXEL)), (FourCC::PSV0, psv(PIXEL, [0; 3], 0))])),
            ("root signature", container(&[(FourCC::DXIL, dxil(COMPUTE)), (FourCC::RTS0, vec![0; 4]), (FourCC::PSV0, psv(COMPUTE, [8, 8, 1], 0))])),
            ("PSV0", container(&[(FourCC::DXIL, dxil(COMPUTE))])),
            ("DXIL", container(&[(FourCC::PSV0, psv(COMPUTE, [8, 8, 1], 0))])),
            ("cut short", [compute([8, 8, 1]), vec![0; 4]].concat()),
            ("parse", b"nothing".to_vec()),
        ] {
            let why = fits(code, None, "compute", &own).unwrap_err();
            assert!(why.contains(what), "{what}: {why}");
        }
        let pixel = |s: Vec<u8>| container(&[(FourCC::DXIL, dxil(PIXEL)), (FourCC::ISG1, s), (FourCC::PSV0, psv(PIXEL, [0; 3], 0))]);
        let own = host(larp_shader::HwStage::Ps, pixel(signature(1, 7, 7)));
        // (which components it reads is its own affair)
        assert!(fits(pixel(signature(1, 7, 3)), None, "pixel", &own).is_ok());
        assert!(fits(pixel(signature(2, 7, 7)), None, "pixel", &own).unwrap_err().contains("ISG1"));
        assert!(fits(pixel(signature(1, 3, 3)), None, "pixel", &own).unwrap_err().contains("ISG1"));
        let mesh = |most| container(&[(FourCC::DXIL, dxil(MESH)), (FourCC::PSV0, psv(MESH, [32, 1, 1], most))]);
        let own = host(larp_shader::HwStage::Ms, mesh(64 | 126 << 16));
        assert!(fits(mesh(64 | 126 << 16), None, "mesh", &own).is_ok());
        assert!(fits(mesh(64 | 124 << 16), None, "mesh", &own).is_err());
    }

    #[test]
    fn only_the_form_a_stage_runs_gets_the_other_code() {
        let t = |code: u8| Translated {
            host: host(larp_shader::HwStage::Ps, vec![code]),
            used: Vec::new(),
            stores: true,
            stores_by_address: false,
            stores_images: true,
            threads: None,
            replaced: false,
        };
        let set = |code| {
            let cell = OnceLock::new();
            let _ = cell.set(Some(t(code)));
            cell
        };
        let s = Shader {
            stage: "pixel",
            hash: "0123456789abcdef".into(),
            cull: false,
            container: vec![9; 40],
            translated: set(1),
            quad: set(2),
            unpromoted: [OnceLock::new(), set(4)],
            ambient: OnceLock::new(),
        };
        let of = |s: &Shader| {
            [&s.translated, &s.quad, &s.unpromoted[0], &s.unpromoted[1]].map(|c| c.get().and_then(|t| t.as_ref()).map(|t| t.host.dxil[0]))
        };
        assert_eq!(of(&with_code(&s, Form { quad: false, plain: false }, vec![7])), [Some(7), Some(2), None, Some(4)]);
        assert_eq!(of(&with_code(&s, Form { quad: true, plain: false }, vec![7])), [Some(1), Some(7), None, Some(4)]);
        let new = with_code(&s, Form { quad: true, plain: true }, vec![7]);
        assert_eq!(of(&new), [Some(1), Some(2), None, Some(7)]);
        assert_eq!((new.stage, new.hash.as_str(), new.container.len()), ("pixel", "0123456789abcdef", 0));
        // It promotes nothing: with or without its promotions it runs the same one.
        assert_eq!(Form::of(&s, true, true), Some(Form { quad: true, plain: false }));
        assert_eq!(Form { quad: true, plain: true }.stem("ab", "pixel"), "ab.pixel-quad-plain");
        assert_eq!(Form { quad: false, plain: false }.stem("ab", "mesh"), "ab.mesh");
    }

    #[test]
    fn a_folder_answers_for_each_program() {
        let dir = std::env::temp_dir().join(format!("larp-twin-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut own = Translated {
            host: host(larp_shader::HwStage::Cs, compute([8, 8, 1])),
            used: Vec::new(),
            stores: false,
            stores_by_address: false,
            stores_images: false,
            threads: Some([8, 8, 1]),
            replaced: false,
        };
        assert_eq!(program(&dir, "a.compute", "compute", &own), Program::NoFile);
        shader_replace::save(&dir, "a.compute", &own.host);
        assert_eq!(program(&dir, "a.compute", "compute", &own), Program::Same);
        let mut other = own.host.clone();
        other.dxil[4] = 1;
        shader_replace::save(&dir, "a.compute", &other);
        assert!(matches!(program(&dir, "a.compute", "compute", &own), Program::Other(_)));
        other.root_uavs.push(3);
        shader_replace::save(&dir, "a.compute", &other);
        assert!(matches!(program(&dir, "a.compute", "compute", &own), Program::Refused(why) if why.contains("root_uavs")));
        own.replaced = true;
        assert_eq!(program(&dir, "a.compute", "compute", &own), Program::Replaced);
        // What does not translate leaves no file.
        let before = std::fs::read_dir(&dir).unwrap().count();
        assert!(shader_replace::save_forms(&dir, b"nothing", "b").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), before);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn binds_are_summed_over_the_threads_and_taken_once() {
        let _one = alternate::ONE_SCENE.lock().unwrap_or_else(|e| e.into_inner());
        let _ = binds_taken();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for side in [Side::Alone, Side::Own, Side::Twin, Side::Twin, Side::Missing] {
                        count(side);
                    }
                });
            }
        });
        assert_eq!(binds_taken(), [4, 8, 4]);
        assert_eq!(binds_taken(), [0; 3]);
    }
}
