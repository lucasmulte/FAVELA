//! FAVELA (14/12/2026): the benchmark's camera route, version 1. With
//! `LARP_BENCH_ROUTE` set to a route file ([`route`]) and a copy of the
//! player's data (`LARP_DATA_DIR`), the engine waits for the player to be
//! in the world, flies a script camera of the title's along each scene's
//! path ([`camera`]: the character stays where the save left it, hidden and
//! held still), lets each scene settle before measuring it, records every
//! real frame of the measured seconds (`larp_gpu::bench`), and when the
//! route ends writes what it measured and ends the title with a code of its
//! own ([`DONE`], [`DONE_WITH_FAULTS`], [`ABORTED`], [`FAILED`],
//! [`NO_CAMERA`]). Without
//! `LARP_BENCH_ROUTE` nothing of this runs.
//!
//! What it writes in `LARP_BENCH_OUT` (else `<LARP_DATA_DIR>\benchmark`):
//! - `quadros.csv`: one row per real frame measured: its scene, when its
//!   present returned and the time since the one before (µs), the generated
//!   frames shown with it (counted, no time of their own), the host
//!   pipelines still queued, and the flags (1 focus lost, 2 pause or menu,
//!   4 pipelines queued, 8 title ending, 16 camera off its path, 32 player
//!   off its anchor), the draws recorded for it and the scene's try;
//! - `eventos.csv`: scene marks, the flags' changes, saves, the camera;
//! - `status.json`: where it is, each second (written aside, then renamed);
//! - `resultado.json`: per scene and in total, the numbers of [`stats`] and
//!   each scene's verdict (valid, not measured, invalid) and why.
//!
//! Scenes with an `ancora` ([`anchor`], FAVELA 19/12) are a ruler for an A/B:
//! the player is put at one place and held there, the clock and the weather
//! are read back, and only a scene that is where the route says is measured.
//! One that is not by its most settling time ends the run with
//! [`NOT_REACHED`] and why; what was reached is in `resultado.json` either
//! way, with the draws per frame and, if asked, pictures in `capturas`.
//!
//! A scene counts only if, all through its measured seconds, the window was
//! in front and not minimised, the title was in play, not ending, and the
//! camera rendered where it was asked to; a scene with host pipelines still
//! being made is "not measured". The first spoilt scene ends the run
//! (`LARP_BENCH_CONTINUAR=1`: it goes on, for engineering). A file `cancel`
//! in the output folder ends it too ([`ABORTED`]).
//!
//! Switches: `LARP_BENCH_META_FPS` (the target, over the route's
//! `meta_fps`), `LARP_BENCH_META_TOL` (default 1.05), `LARP_BENCH_ROT`
//! (`graus`/`radianos`: else learnt), `LARP_BENCH_MODO=jogador` (no script
//! camera: the fallback), `LARP_BENCH_RESERVA=0` (no fallback when the
//! script camera fails: the run fails), `LARP_BENCH_CAMERA_S` (how long the
//! script camera is waited for, once a run: 20 s; then the fallback),
//! `LARP_BENCH_LOAD_SCENE=1` (the title's load scene at each cut, unproven),
//! `LARP_BENCH_ALTERNA` (switches alternated inside each scene, both sides
//! measured in the same opening, each scene its own if so asked:
//! [`larp_gpu::alternate`], and what the frames' rows then say more:
//! [`ALTERNATED`]), `LARP_BENCH_ALTERNA_SEMENTE` (what the order of the sides
//! is drawn from), `LARP_BENCH_ALTERNA_BLOCO` (how long each side holds).
//!
//! The camera's job is watched each look ([`camera::decide`]), while
//! settling and while measuring: a script executor that never ticks it (5
//! s), stops (2 s) or drops it, or no script camera by the deadline, hands
//! the route to the fallback at once; a fallback that moves no player for
//! 5 s, or a script camera made before it that no script let go and still
//! renders, ends the run with [`NO_CAMERA`] and why. These times count only
//! while the title runs in front ([`camera::JobClock`]: not with the window
//! behind or minimised, a pause or menu, or no frame presented for 0.5 s).
//!
//! The player's benchmark (FAVELA 20/12, [`product`], `LARP_BENCH_PRODUTO=1`;
//! `LARP_BENCH_ROUTE` names one of the routes inside the program): the input
//! locked, a panel over the game (`larp_gpu::bench_panel`), each scene tried
//! twice, the window waited for when it loses the focus, a last screen with
//! the figures, and the result's version 2 with what the PC is, what it used
//! ([`meters`]), the settings as they ran and whether the result may be
//! compared ([`report`]). `resultado.sha256` is that of `resultado.json`.
//!
//! Lines of proof are under `larp_gpu::host` (`bench: ...`).

pub mod anchor;
pub mod camera;
pub mod meters;
pub mod product;
pub mod report;
pub mod route;
pub mod sha;
pub mod stats;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use larp_gpu::achievements::json::quote;
use larp_gpu::alternate;
use larp_gpu::bench as rec;
use larp_gpu::bench_panel::{self as panel, Step as Shown};

use camera::State;
use meters::{Meters, Reading, Usage};
use route::{Route, Scene};
use stats::{Sample, Stats, Verdict};

/// The route ended and every scene counts.
pub const DONE: u32 = 40;
/// The route ended, but some scene does not count (or the start was not the
/// expected one, or the fallback camera ran).
pub const DONE_WITH_FAULTS: u32 = 41;
/// The route was stopped: a scene was spoilt, or the launcher cancelled.
pub const ABORTED: u32 = 42;
/// The route could not run: no route, no data copy, no world.
pub const FAILED: u32 = 43;
/// The route could not run: no script camera and no fallback (why in
/// `resultado.json`, with what the script executor saw).
pub const NO_CAMERA: u32 = 44;
/// An anchored scene was not reached: the player, the clock or the weather
/// is not as the route asks (why in `resultado.json`).
pub const NOT_REACHED: u32 = 45;

/// How long the world is waited for at most.
const WORLD_TIMEOUT: Duration = Duration::from_secs(900);
/// How often the runner looks.
const LOOK: Duration = Duration::from_millis(100);
/// Pipelines must have been all made for this long before measuring.
const PIPELINES_QUIET: Duration = Duration::from_secs(3);
/// A camera read-back older than this does not count.
const CHECK_STALE: Duration = Duration::from_millis(1500);
/// A scene's clock or weather that is not as asked is asked for again this often.
const WORLD_AGAIN: Duration = Duration::from_secs(5);
/// A picture not written in this time is not waited for any more.
const CAPTURE_WAIT: Duration = Duration::from_secs(25);
/// How long the lists of the last frames of a scene that alternates switches are given to run.
const WORK_LANDS: Duration = Duration::from_millis(400);
/// The player's benchmark: how many times a scene is tried, how often the window may lose the
/// focus in a measured scene and how long it is waited for, how many scenes in a row may fail.
const TRIES: usize = 2;
const MOST_FOCUS_LOSSES: u32 = 2;
const FOCUS_WAIT: Duration = Duration::from_secs(60);
const MOST_BAD_IN_A_ROW: u32 = 3;
/// How often the title's idle camera is kept away while a scene settles.
const NUDGE_EVERY: Duration = Duration::from_secs(12);
/// How long the last screen stays.
const LAST_SCREEN: Duration = Duration::from_secs(15);
/// A player in a vehicle is given this long to be out of it (the save's first seconds).
const OUT_OF_VEHICLE: Duration = Duration::from_secs(10);
/// About how much longer than it asks a scene takes to settle, until one did: for the time left.
const SETTLES_OVER: f64 = 4.0;
/// A scene for the processor waits for its people and vehicles to stop growing, looked at over
/// this long, and no longer than this past its settling time.
const CROWD_OVER: f64 = 10.0;
const CROWD_WAIT: f64 = 30.0;
/// The most frames per second room is taken for.
const MOST_FPS: f64 = 500.0;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Starts the route on a thread of its own if `LARP_BENCH_ROUTE` is set:
/// called once what carries out the mods' orders is there.
pub fn start() {
    let Some(route) = env("LARP_BENCH_ROUTE") else { return };
    product::runner_started();
    tracing::info!(target: "larp_gpu::host", "bench: route {route} asked (LARP_BENCH_ROUTE)");
    let _ = std::thread::Builder::new().name("larp-bench".into()).spawn(move || {
        let mut run = Run::new(PathBuf::from(route));
        let code = run.go();
        run.finish(code);
    });
}

/// An event of the run.
struct Event {
    t_us: u64,
    scene: usize,
    kind: &'static str,
    detail: String,
}

/// A try of a scene: its verdict's word, its code and why.
struct Try {
    word: &'static str,
    code: &'static str,
    why: String,
}

/// What a scene gave.
struct SceneResult {
    id: String,
    name: String,
    name_en: String,
    /// Why it does not count, in a word (empty: it does).
    code: &'static str,
    tries: Vec<Try>,
    usage: Usage,
    gauges: &'static str,
    /// What limited it, and its vehicles and people on the average.
    limit: Option<&'static str>,
    crowd: Option<(f64, f64)>,
    replaces: Option<String>,
    asked_s: f64,
    settled_s: f64,
    verdict: Verdict,
    stats: Option<Stats>,
    frames: Vec<rec::Frame>,
    seconds: f64,
    flags: [usize; 6],
    population: [Option<(u64, u64)>; 2],
    clock: Option<(u32, u32)>,
    weather: Option<i32>,
    camera: String,
    anchor: Option<AnchorResult>,
    captures_asked: u32,
    captures: Vec<String>,
}

/// An anchored scene's player: asked, and as the title had it before and after.
struct AnchorResult {
    asked: anchor::Anchor,
    /// Why it was not reached, if it was not.
    missed: Option<String>,
    begin: Option<anchor::Reached>,
    end: Option<anchor::Reached>,
}

struct Run {
    route_path: PathBuf,
    out: PathBuf,
    /// Whether anything may be written: only in `LARP_BENCH_OUT` or the data
    /// copy (`LARP_DATA_DIR`), never in a folder of the working directory.
    may_write: bool,
    route: Option<Route>,
    events: Vec<Event>,
    scenes: Vec<SceneResult>,
    frames_csv: Option<std::io::BufWriter<std::fs::File>>,
    /// The switches alternated inside each scene, if any are (`LARP_BENCH_ALTERNA`).
    alternates: Option<Alternates>,
    frame_index: u64,
    started_unix_ms: u64,
    phase: &'static str,
    scene_at: usize,
    phase_since: Instant,
    /// The wall clock's start (FAVELA 20/12): it never stops, whatever the phase.
    wall_start: Instant,
    /// The time left as last shown, and when: it only goes down ([`Run::left_s`]).
    left_shown: std::cell::Cell<Option<(Instant, f64)>>,
    last_status: Instant,
    why: String,
    start_check: Option<([f32; 3], [f32; 3], f32, bool)>,
    target_fps: Option<f64>,
    tolerance: f64,
    keep_going: bool,
    saving: bool,
    /// The fallback may be taken (`LARP_BENCH_RESERVA` not 0).
    fallback: bool,
    /// The script camera is waited for this long (once a run).
    camera_deadline: Duration,
    /// The camera's job's clock: it runs only while the title runs in front.
    job_clock: camera::JobClock,
    /// The anchored scenes not reached.
    unreached: Vec<String>,
    /// The player's benchmark ([`product`]).
    product: bool,
    /// What identifies the route's text.
    route_sha: String,
    /// Why the run ended as it did, in a word.
    code: &'static str,
    meters: Meters,
    reading: Reading,
    /// What was read in the scene being measured.
    usage: Usage,
    limits: Vec<&'static str>,
    crowds: Vec<(u64, u64)>,
    /// The scene being tried is tried again, and which try it is.
    again: bool,
    try_number: usize,
    /// The last screen is up: the panel is not drawn over it.
    last_is_up: bool,
    focus_losses: u32,
    facts: rec::Facts,
    /// The title drew at another size from one measured second to the next.
    varied: bool,
    /// Host pipelines made in this opening when the first scene was measured.
    pipelines_made: Option<u64>,
    hz: Option<u32>,
    last_nudge: Instant,
    wrote: bool,
}

impl Run {
    fn new(route_path: PathBuf) -> Self {
        let out = env("LARP_BENCH_OUT").map(PathBuf::from).or_else(|| env("LARP_DATA_DIR").map(|d| PathBuf::from(d).join("benchmark")));
        let may_write = out.is_some();
        let now = Instant::now();
        Run {
            route_path,
            out: out.unwrap_or_default(),
            may_write,
            route: None,
            events: Vec::new(),
            scenes: Vec::new(),
            frames_csv: None,
            alternates: None,
            frame_index: 0,
            started_unix_ms: unix_ms(),
            phase: "comecando",
            scene_at: 0,
            phase_since: now,
            wall_start: now,
            left_shown: std::cell::Cell::new(None),
            last_status: now.checked_sub(Duration::from_secs(2)).unwrap_or(now),
            why: String::new(),
            start_check: None,
            target_fps: None,
            tolerance: env("LARP_BENCH_META_TOL").and_then(|t| t.parse().ok()).filter(|t: &f64| (1.0..=2.0).contains(t)).unwrap_or(1.05),
            keep_going: env("LARP_BENCH_CONTINUAR").is_some_and(|v| v == "1"),
            saving: false,
            fallback: !product::on() && env("LARP_BENCH_RESERVA").is_none_or(|v| v != "0"),
            camera_deadline: env("LARP_BENCH_CAMERA_S")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|s| (5.0..=600.0).contains(s))
                .map_or(if product::on() { camera::PRODUCT_DEADLINE } else { camera::DEADLINE }, Duration::from_secs_f64),
            job_clock: camera::JobClock::default(),
            unreached: Vec::new(),
            product: product::on(),
            route_sha: String::new(),
            code: "",
            meters: Meters::new(),
            reading: Reading::default(),
            usage: Usage::default(),
            limits: Vec::new(),
            crowds: Vec::new(),
            again: false,
            try_number: 1,
            last_is_up: false,
            focus_losses: 0,
            facts: rec::Facts::default(),
            varied: false,
            pipelines_made: None,
            hz: None,
            last_nudge: now,
            wrote: false,
        }
    }

    fn event(&mut self, kind: &'static str, detail: String) {
        tracing::info!(target: "larp_gpu::host", "bench: {kind} {detail}");
        self.events.push(Event { t_us: rec::now_us(), scene: self.scene_at, kind, detail });
    }

    fn set_phase(&mut self, phase: &'static str) {
        self.phase = phase;
        self.phase_since = Instant::now();
        self.status(true);
    }

    fn cancelled(&self) -> bool {
        product::cancel_asked() || (self.may_write && self.out.join("cancel").exists())
    }

    fn say_cancelled(&mut self) {
        (self.code, self.why) = if product::cancel_asked() {
            ("cancelado", product::CANCELLED.into())
        } else {
            ("cancelado_lancador", "cancelado (arquivo cancel)".into())
        };
    }

    /// Seconds of the route gone by: the scenes before this one, and what of it is measured.
    fn measured_s(&self) -> f64 {
        let Some(r) = &self.route else { return 0.0 };
        if matches!(self.phase, "terminando" | "fim") {
            return self.scenes.iter().map(|s| s.asked_s).sum();
        }
        let before: f64 = r.scenes.iter().take(self.scene_at).map(|s| s.duration_s).sum();
        let now = if self.phase == "medindo" { self.phase_since.elapsed().as_secs_f64() } else { 0.0 };
        before + now.min(r.scenes.get(self.scene_at).map_or(0.0, |s| s.duration_s))
    }

    /// Seconds really gone by since the run began: wall clock, always moving (the measured time
    /// stands still while the world opens, scenes settle or the title waits for the window).
    fn elapsed_s(&self) -> f64 {
        self.wall_start.elapsed().as_secs_f64()
    }

    /// The plan's estimate of the time left: what the scenes still to measure ask, plus the
    /// settling and travel they have taken so far (their mean excess over what they ask).
    fn left_plan_s(&self) -> Option<f64> {
        let r = self.route.as_ref()?;
        if matches!(self.phase, "comecando" | "esperando_mundo" | "terminando" | "fim") {
            return None;
        }
        // (What the scenes took over what they ask for, so far; the first ones: a guess.)
        let over: Vec<f64> = self.scenes.iter().zip(&r.scenes).filter(|(s, _)| s.stats.is_some()).map(|(s, asked)| s.settled_s - asked.settle_s).collect();
        let over = if over.is_empty() { SETTLES_OVER } else { (over.iter().sum::<f64>() / over.len() as f64).max(0.0) };
        let settles = |s: &Scene| s.settle_s + over;
        let here = self.phase_since.elapsed().as_secs_f64();
        let this = r.scenes.get(self.scene_at)?;
        let now = if self.phase == "medindo" { (this.duration_s - here).max(0.0) } else { (settles(this) - here).max(0.0) + this.duration_s };
        Some(now + r.scenes.iter().skip(self.scene_at + 1).map(|s| s.duration_s + settles(s)).sum::<f64>())
    }

    /// About how much longer. FAVELA (20/12): it only goes down, a second a second, whatever the
    /// plan's figure does (a long settling or a stall used to push it up or hold it); it does not
    /// go under what the scenes still to measure ask for.
    fn left_s(&self) -> Option<f64> {
        let plan = self.left_plan_s()?;
        let r = self.route.as_ref()?;
        let now = Instant::now();
        let floor: f64 = r.scenes.iter().skip(self.scene_at).map(|s| s.duration_s).sum::<f64>()
            - if self.phase == "medindo" { self.phase_since.elapsed().as_secs_f64().min(r.scenes.get(self.scene_at).map_or(0.0, |s| s.duration_s)) } else { 0.0 };
        let shown = match self.left_shown.get() {
            Some((at, v)) => plan.min((v - now.duration_since(at).as_secs_f64()).max(0.0)),
            None => plan,
        }
        .max(floor.max(0.0));
        self.left_shown.set(Some((now, shown)));
        Some(shown)
    }

    /// The panel as it stands (the player's benchmark).
    fn show(&self) {
        if !self.product || self.last_is_up {
            return;
        }
        let step = match self.phase {
            _ if self.cancelled() => Shown::Cancelling,
            "comecando" | "esperando_mundo" => Shown::Opening,
            "medindo" => Shown::Measuring,
            "esperando_foco" => Shown::Focus,
            "terminando" | "fim" => Shown::Ending,
            _ => Shown::Preparing,
        };
        let route = self.route.as_ref();
        let scene = route.and_then(|r| r.scenes.get(self.scene_at));
        let bytes = |mb: f64| (mb * 1_048_576.0) as u64;
        let card = if self.facts.card_memory > 0 { self.facts.card_memory } else { rec::facts().card_memory };
        let (image, generation) = larp_gpu::overlay::perf::image_now();
        panel::show_live(&panel::Live {
            step,
            name: scene.map_or(String::new(), |s| panel::said(&s.name, &s.name_en).to_owned()),
            scene: self.scene_at + 1,
            scenes: route.map_or(0, |r| r.scenes.len()),
            again: self.again,
            measured_s: self.measured_s(),
            total_s: route.map_or(0.0, Route::total_s),
            marks: route.map_or(Vec::new(), |r| {
                r.scenes
                    .iter()
                    .scan(0.0, |t, s| {
                        *t += s.duration_s;
                        Some(*t)
                    })
                    .collect()
            }),
            left_s: self.left_s(),
            elapsed_s: self.elapsed_s(),
            image,
            generation,
            cpu: self.reading.cpu_pct.map(|v| v as f32),
            card: self.reading.card_pct.map(|v| v as f32),
            memory: self.reading.ram_mb.map(bytes),
            video: self.reading.vram_mb.map(|v| (bytes(v), card)),
            fps: self.reading.fps,
        });
    }

    /// The second's reading, the status file and the panel, each second (or now, with the last
    /// reading there is).
    fn status(&mut self, now: bool) {
        if self.meters.due() {
            self.reading = self.meters.read();
            if self.phase == "medindo" {
                self.usage.add(&self.reading);
                self.limits.extend(self.reading.limit);
                self.crowds.extend(crate::mods_engine::population());
                let facts = rec::facts();
                // (The output too: a window made larger or smaller by the system's own keys.)
                let changed = |was: &rec::Facts| facts.render != was.render || facts.output != was.output;
                self.varied |= self.facts.render.is_some() && changed(&self.facts);
                self.facts = facts;
            }
        }
        if !now && self.last_status.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_status = Instant::now();
        self.show();
        if !self.may_write {
            return;
        }
        let (scenes, scene) = match &self.route {
            Some(r) => (r.scenes.len(), r.scenes.get(self.scene_at).map(|s| (s.id.clone(), s.duration_s))),
            None => (0, None),
        };
        let text = format!(
            "{{\"versao\":2,\"rodada\":{},\"fase\":{},\"tentativa\":{},\"medido_s\":{:.1},\"total_s\":{},\"restante_estimado_s\":{},\
             \"uso\":{{\"cpu_pct\":{},\"gpu_pct\":{},\"ram_mb\":{},\"vram_mb\":{},\"vram_orcamento_mb\":{}}},\"fps\":{},\
             \"cena\":{},\"cenas\":{},\"cena_id\":{},\"duracao_cena_s\":{},\"segundos_na_fase\":{:.1},\"camera\":{},\"updated_unix_ms\":{}}}\n",
            quote(&product::round()),
            quote(self.phase),
            self.try_number,
            self.measured_s(),
            self.route.as_ref().map_or(0.0, Route::total_s),
            self.left_s().map_or("null".into(), |s| format!("{s:.0}")),
            figure(self.reading.cpu_pct, 1),
            figure(self.reading.card_pct, 1),
            figure(self.reading.ram_mb, 0),
            figure(self.reading.vram_mb, 0),
            figure(self.reading.vram_budget_mb, 0),
            figure(self.reading.fps, 1),
            self.scene_at + 1,
            scenes,
            scene.as_ref().map_or("null".into(), |(id, _)| quote(id)),
            scene.map_or("null".into(), |(_, d)| format!("{d}")),
            self.phase_since.elapsed().as_secs_f64(),
            quote(&camera_word(&camera::shared().state)),
            unix_ms()
        );
        let path = self.out.join("status.json");
        let tmp = self.out.join("status.json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    /// The whole run: the exit code.
    fn go(&mut self) -> u32 {
        // (Without a data copy and without `LARP_BENCH_OUT` nothing is
        // written anywhere: the refusal is said in the log only.)
        if !self.may_write {
            self.why = "sem LARP_DATA_DIR: o benchmark so roda numa copia dos dados do jogador (nada gravado: sem LARP_BENCH_OUT)".into();
            self.code = "dados";
            return FAILED;
        }
        if let Err(e) = std::fs::create_dir_all(&self.out) {
            self.why = format!("a pasta de saida {} nao pode ser criada: {e}", self.out.display());
            return FAILED;
        }
        // (The launcher makes the player's output folder anew for each run: a `cancel` there already is
        // this run's, asked for while the game was still loading.)
        if !self.product {
            let _ = std::fs::remove_file(self.out.join("cancel"));
        }
        self.status(true);
        // Never on the player's own data, never beside another automatic run.
        if env("LARP_DATA_DIR").is_none() {
            self.why = "sem LARP_DATA_DIR: o benchmark so roda numa copia dos dados do jogador".into();
            self.code = "dados";
            return FAILED;
        }
        for other in ["LARP_PREVIEW_CAPTURE", "LARP_MODS_PROVA"] {
            if env(other).is_some_and(|v| v != "0") {
                self.why = format!("{other} esta ligado junto com o benchmark");
                return FAILED;
            }
        }
        // (A route inside the program, by its name; else a file, for our own measuring.)
        let inside = self.route_path.to_str().and_then(product::embedded);
        self.code = "rota";
        let text = match inside {
            Some(text) => Ok(text.to_owned()),
            None if self.product => Err(std::io::Error::other("nao e uma das rotas do FAVELA")),
            None => std::fs::read_to_string(&self.route_path),
        };
        self.route_sha = text.as_deref().map(product::fingerprint).unwrap_or_default();
        let route = match text {
            Ok(text) => match route::parse(text.trim_start_matches('\u{feff}')) {
                Ok(r) => r,
                Err(e) => {
                    self.why = format!("rota invalida: {e}");
                    return FAILED;
                }
            },
            Err(e) => {
                self.why = format!("a rota {} nao pode ser lida: {e}", self.route_path.display());
                return FAILED;
            }
        };
        self.code = "";
        self.target_fps = env("LARP_BENCH_META_FPS").and_then(|f| f.parse().ok()).filter(|f: &f64| *f > 0.0).or(route.target_fps);
        let longest = route.scenes.iter().map(|s| s.duration_s).fold(0.0, f64::max);
        rec::arm(((longest + 2.0) * MOST_FPS) as usize);
        self.event(
            "rota",
            format!("{} rev {} ({} cena(s), {} s medidos)", route.id, route.revision, route.scenes.len(), route.total_s()),
        );
        // Switches alternated inside each scene (engineering only: `product` takes the name away).
        // A name, a pair or a scene not known ends the run: it would measure something else than asked.
        if let Some(asked) = env("LARP_BENCH_ALTERNA") {
            let (seed, pace) = (env("LARP_BENCH_ALTERNA_SEMENTE"), env("LARP_BENCH_ALTERNA_BLOCO"));
            match Alternates::asked(&asked, seed.as_deref(), pace.as_deref(), self.started_unix_ms, &route) {
                Ok(alternates) => {
                    self.event("alterna", format!("LARP_BENCH_ALTERNA: {}, semente {}", alternates.text(), alternates.seed));
                    self.alternates = Some(alternates);
                }
                Err(why) => {
                    self.why = format!("LARP_BENCH_ALTERNA: {why}");
                    return FAILED;
                }
            }
        }
        self.route = Some(route.clone());
        match std::fs::File::create(self.out.join("quadros.csv")) {
            Ok(f) => {
                let mut w = std::io::BufWriter::new(f);
                let _ = writeln!(w, "{}", head_of_frames(&route, self.started_unix_ms, self.alternates.as_ref()));
                self.frames_csv = Some(w);
            }
            Err(e) => {
                self.why = format!("quadros.csv nao pode ser criado: {e}");
                return FAILED;
            }
        }
        // The player in the world, without a break, for the route's wait.
        self.set_phase("esperando_mundo");
        let began = Instant::now();
        let mut since: Option<Instant> = None;
        loop {
            std::thread::sleep(LOOK);
            self.status(false);
            if self.cancelled() {
                self.say_cancelled();
                return ABORTED;
            }
            if crate::modules::lifecycle::title_ending() {
                self.why = "o titulo encerrou antes do mundo".into();
                self.code = "titulo_encerrou";
                return ABORTED;
            }
            if crate::mechanics::player::playing() && crate::mods_engine::player_present() {
                let at = *since.get_or_insert_with(Instant::now);
                if at.elapsed().as_secs_f64() >= route.world_wait_s {
                    break;
                }
            } else {
                since = None;
            }
            if began.elapsed() > WORLD_TIMEOUT {
                self.why = format!("o jogador nao ficou no mundo em {} s", WORLD_TIMEOUT.as_secs());
                self.code = "mundo";
                return FAILED;
            }
        }
        let here = crate::mods_engine::player_position();
        self.event("mundo", format!("o jogador esta no mundo ha {} s; posicao {here:?}", route.world_wait_s));
        if let (Some((want, tolerance)), Some(here)) = (route.start, here) {
            let d = ((here[0] - want[0]).powi(2) + (here[1] - want[1]).powi(2) + (here[2] - want[2]).powi(2)).sqrt();
            let fits = d <= tolerance;
            self.start_check = Some((here, want, d, fits));
            self.event("inicio", format!("{:.1} m do ponto esperado (tolerancia {tolerance} m): {}", d, if fits { "confere" } else { "NAO confere" }));
        }
        // (An anchor holds a player on foot alone: said now, not after the scene's tries.)
        if self.product {
            let began = Instant::now();
            while crate::mods_engine::bench_player_in_vehicle() == Some(true) {
                if began.elapsed() > OUT_OF_VEHICLE {
                    self.why = "o save comeca dentro de um veiculo: salve a pe e tente de novo".into();
                    self.code = "em_veiculo";
                    return NOT_REACHED;
                }
                if self.cancelled() {
                    self.say_cancelled();
                    return ABORTED;
                }
                std::thread::sleep(LOOK);
                self.status(false);
            }
        }
        // The camera, cut to the first scene's path.
        let base = crate::mods_engine::base();
        {
            let mut s = camera::shared();
            s.cut = Some(route.scenes[0].camera.clone());
            s.ready = false;
            s.hide_player = true;
        }
        if let Err(e) = camera::start(base, self.fallback, route.game_view) {
            self.why = format!("a camera nao comecou: {e}");
            self.code = "camera";
            return NO_CAMERA;
        }
        self.event(
            "camera_inicio",
            format!(
                "{} (prazo da camera de script {:.0} s; reserva {})",
                camera_word(&camera::shared().state),
                self.camera_deadline.as_secs_f64(),
                if self.fallback { "permitida" } else { "desligada" }
            ),
        );
        if self.product {
            return self.product_scenes(&route);
        }
        let mut aborted = false;
        for (k, scene) in route.scenes.iter().enumerate() {
            self.scene_at = k;
            match self.scene(k, scene) {
                Ok(()) => {}
                Err(code) => {
                    aborted = true;
                    if code == FAILED || code == NO_CAMERA || code == NOT_REACHED {
                        return code;
                    }
                    break;
                }
            }
            let last = self.scenes.last();
            if !self.keep_going && last.is_some_and(|r| matches!(r.verdict, Verdict::Invalid(_))) {
                self.why = format!("cena {} invalida: {}", scene.id, last.map_or("", |r| r.verdict.why()));
                aborted = true;
                break;
            }
        }
        if aborted {
            if self.why.is_empty() {
                self.why = "interrompida".into();
            }
            return ABORTED;
        }
        if !self.unreached.is_empty() {
            self.why = format!("cena(s) nao alcancada(s): {}", self.unreached.join("; "));
            return NOT_REACHED;
        }
        // (The gameplay camera counts where the route asks for it.)
        let as_asked = |s: &State| matches!(s, State::Live(..)) || (route.game_view && matches!(s, State::Glide(_)));
        let faults = self.scenes.iter().any(|r| r.verdict != Verdict::Valid)
            || self.start_check.is_some_and(|c| !c.3)
            || !as_asked(&camera::shared().state);
        if faults {
            let mut why = Vec::new();
            let bad: Vec<String> = self.scenes.iter().filter(|r| r.verdict != Verdict::Valid).map(|r| format!("{} {}", r.id, r.verdict.word())).collect();
            if !bad.is_empty() {
                why.push(bad.join(", "));
            }
            if self.start_check.is_some_and(|c| !c.3) {
                why.push("posicao inicial nao confere".into());
            }
            if !as_asked(&camera::shared().state) {
                why.push(format!("camera: {}", camera_word(&camera::shared().state)));
            }
            self.why = why.join("; ");
            DONE_WITH_FAULTS
        } else {
            DONE
        }
    }

    /// The player's benchmark: every scene in its order, each with its tries.
    fn product_scenes(&mut self, route: &Route) -> u32 {
        let mut bad = 0;
        for (k, scene) in route.scenes.iter().enumerate() {
            self.scene_at = k;
            if let Err(code) = self.tries(k, scene) {
                return code;
            }
            let Some(last) = self.scenes.last() else { continue };
            if last.verdict == Verdict::Valid {
                bad = 0;
                continue;
            }
            bad += 1;
            let (word, why) = (last.code, last.verdict.why().to_owned());
            if k == 0 && word == "camera" && !matches!(camera::shared().state, State::Live(..)) {
                (self.code, self.why) = ("camera", format!("a camera de script nao nasceu em {TRIES} tentativas: {why}"));
                return NO_CAMERA;
            }
            if k == 0 && matches!(word, "ancora" | "relogio" | "clima") {
                (self.code, self.why) = (if why.contains("veiculo") { "em_veiculo" } else { "cenas" }, format!("a primeira cena nao foi alcancada: {why}"));
                return NOT_REACHED;
            }
            if bad >= MOST_BAD_IN_A_ROW {
                (self.code, self.why) = ("cenas", format!("{bad} cenas seguidas sem valer; a ultima, {}: {why}", scene.id));
                return DONE_WITH_FAULTS;
            }
        }
        let bad: Vec<String> = self.scenes.iter().filter(|r| r.verdict != Verdict::Valid).map(|r| format!("{} ({})", r.id, r.code)).collect();
        if bad.is_empty() {
            return DONE;
        }
        (self.code, self.why) = ("cenas", format!("cena(s) que nao valeram: {}", bad.join(", ")));
        DONE_WITH_FAULTS
    }

    /// Scene `k`, tried until it counts, [`TRIES`] times at most; a try spoilt by the focus is no
    /// try, but the window may lose it [`MOST_FOCUS_LOSSES`] times a run at most.
    fn tries(&mut self, k: usize, scene: &Scene) -> Result<(), u32> {
        let mut tries: Vec<Try> = Vec::new();
        let mut spoilt = 0;
        self.again = false;
        loop {
            let before = self.scenes.len();
            self.try_number = tries.len() + 1;
            let ended = self.scene(k, scene);
            if self.scenes.len() == before {
                return ended;
            }
            let Some(last) = self.scenes.last_mut() else { return ended };
            tries.push(Try { word: last.verdict.word(), code: last.code, why: last.verdict.why().to_owned() });
            let (valid, code) = (last.verdict == Verdict::Valid, last.code);
            let focus = !valid && code == "foco";
            if !valid && !focus {
                spoilt += 1;
            }
            let over = valid || ended.is_err() || spoilt >= TRIES || (focus && self.focus_losses >= MOST_FOCUS_LOSSES);
            if over {
                last.tries = tries;
                self.write_results("parcial");
                self.again = false;
                ended?;
                if focus {
                    (self.code, self.why) = ("foco", format!("a janela perdeu o foco mais de {MOST_FOCUS_LOSSES} vezes durante a medida"));
                    return Err(ABORTED);
                }
                return Ok(());
            }
            self.scenes.pop();
            self.event("cena_de_novo", format!("{} ({code}): {}", scene.id, tries.last().map_or("", |t| t.why.as_str())));
            if focus {
                self.focus_losses += 1;
                self.wait_focus()?;
            } else {
                self.again = true;
                if code == "camera" {
                    if let Err(e) = camera::again() {
                        self.event("camera_de_novo", e);
                    }
                    self.job_clock = camera::JobClock::default();
                }
            }
        }
    }

    /// The window is waited for, [`FOCUS_WAIT`] at most: the run ends if it does not come back.
    fn wait_focus(&mut self) -> Result<(), u32> {
        let was = self.phase;
        self.set_phase("esperando_foco");
        let began = Instant::now();
        loop {
            let (ours, minimized) = focus();
            if ours && !minimized {
                self.set_phase(was);
                return Ok(());
            }
            if self.cancelled() {
                self.say_cancelled();
                return Err(ABORTED);
            }
            if began.elapsed() >= FOCUS_WAIT {
                (self.code, self.why) = ("foco", format!("a janela ficou {} s fora da frente", FOCUS_WAIT.as_secs()));
                return Err(ABORTED);
            }
            std::thread::sleep(LOOK);
            self.status(false);
        }
    }

    /// The title's idle camera kept away: the right stick moved a hair, one way and back, at most
    /// so often (the script camera shows meanwhile: the picture does not move).
    fn nudge(&mut self, now: bool) {
        if self.product && (now || self.last_nudge.elapsed() >= NUDGE_EVERY) {
            crate::preview_capture::nudge_once();
            self.last_nudge = Instant::now();
        }
    }

    /// The camera's job, watched ([`camera::decide`]): the fallback taken
    /// now, or the run ended with [`NO_CAMERA`] and why.
    fn watch_camera(&mut self) -> Result<(), u32> {
        // (Its times count only while the title runs in front: an alt-tab, a
        // pause or menu, or a hitch is no stop of an executor.)
        let (ours_in_front, minimized) = focus();
        let running = camera::running(
            ours_in_front,
            minimized,
            crate::mousehook::pause_cause().is_some(),
            crate::modules::lifecycle::title_ending(),
            rec::since_present(),
        );
        let clock = &mut self.job_clock;
        clock.look(Instant::now(), running);
        let (state, mut w) = {
            let s = camera::shared();
            let outside = s.outside_since.filter(|_| camera::outside_wanted() || matches!(s.state, State::Glide(_)));
            let w = camera::Watch {
                kind: camera::Kind::of(&s.state),
                fallback: self.fallback,
                outside_for: clock.outside_for(outside),
                since_start: clock.since_start(s.started),
                deadline: self.camera_deadline,
                ticks: s.ticks,
                since_tick: clock.since_tick(s.ticks),
                gone_for: None,
                glide_age: clock.glide_age(s.glide_moves),
                stuck_cam: s.unreleased,
            };
            (s.state.clone(), w)
        };
        if let State::Failed(why) = &state {
            self.why = format!("sem camera: {why}; {}", executor_seen());
            return Err(NO_CAMERA);
        }
        // (The player's benchmark gives each try its whole time: an executor slow to come by
        // while the world loads is no failure yet.)
        if self.product && w.kind == camera::Kind::Starting && w.since_start < w.deadline {
            return Ok(());
        }
        // (Out of the queue and not ticking: the executor dropped it. Asked
        // only while the script executor has the job.)
        let watched = w.outside_for.is_none() && matches!(w.kind, camera::Kind::Starting | camera::Kind::Live);
        let gone = watched && !camera::job_waits() && w.since_tick.is_none_or(|t| t > Duration::from_secs(1));
        w.gone_for = clock.gone_for(gone);
        let counted = format!("relogio do job {:.1} s com o titulo rodando na frente", clock.active().as_secs_f64());
        match camera::decide(&w) {
            camera::Step::Fine => Ok(()),
            camera::Step::Glide(why) => {
                if camera::force_glide(&why) {
                    self.event("camera_reserva", format!("{why}; {}; {counted}", executor_seen()));
                }
                Ok(())
            }
            camera::Step::Fail(why) => {
                let camera_why = match &state {
                    State::Glide(first) => format!("sem camera de script ({first}) e sem reserva: {why}"),
                    _ => why.clone(),
                };
                camera::force_fail(&camera_why);
                self.why = format!("sem camera: {camera_why}; {}; {counted}", executor_seen());
                self.event("camera_falhou", self.why.clone());
                Err(NO_CAMERA)
            }
        }
    }

    /// Whether the camera renders as asked now (the fallback counts as such).
    fn camera_ok(&self) -> bool {
        let s = camera::shared();
        let fresh = s.check.is_some_and(|(at, c)| c.ok && at.elapsed() < CHECK_STALE);
        match s.state {
            State::Live(..) => s.ready && fresh && s.fails_in_row < 2,
            State::Glide(_) => s.ready && fresh,
            _ => false,
        }
    }

    fn sample(&self) -> Sample {
        let (ours_in_front, minimized) = focus();
        Sample {
            ours_in_front,
            minimized,
            pause: crate::mousehook::pause_cause(),
            ending: crate::modules::lifecycle::title_ending(),
            camera_ok: self.camera_ok(),
            anchor_ok: camera::anchored(&camera::shared(), CHECK_STALE).is_ok(),
        }
    }

    /// The saves the title writes, as events (the autosave falls inside
    /// scenes: marked, not taken away).
    fn watch_saves(&mut self) {
        let saving = !crate::modules::xgamesave::idle();
        if saving != self.saving {
            self.saving = saving;
            self.event(if saving { "save_inicio" } else { "save_fim" }, String::new());
        }
    }

    /// Scene `k`: set, settled, measured. `Err(code)`: the run stops.
    fn scene(&mut self, k: usize, scene: &Scene) -> Result<(), u32> {
        // Its world: weather, clock, densities, rain, radar; the camera cut.
        crate::mods_engine::bench_forget_weather();
        set_weather(scene);
        set_clock(scene);
        {
            let mut s = camera::shared();
            if k > 0 || self.product {
                s.cut = Some(scene.camera.clone());
                s.ready = false;
            }
            s.t0 = None;
            s.density = scene.density;
            s.rain = scene.rain;
            s.radar = scene.radar;
            s.anchor = scene.anchor.clone();
            s.reached = None;
            s.replaced = 0;
            s.hide_player = scene.anchor.as_ref().is_none_or(|a| !a.show);
        }
        self.event(
            "cena_ajuste",
            format!(
                "{} ({}): clima {:?}, relogio {:?}, chuva {:?}, densidade {:?}, radar {:?}{}{}",
                scene.id,
                scene.name,
                scene.weather.map(crate::mods::weather_name),
                scene.clock,
                scene.rain,
                scene.density,
                scene.radar,
                scene.replaces.as_ref().map_or(String::new(), |r| format!("; substitui {r}")),
                scene.anchor.as_ref().map_or(String::new(), |a| format!("; ancora {}", a.to_json()))
            ),
        );
        // (Which of two pipelines a bind sets: the second ones are made from here on, while it
        // settles.)
        let plan = self.alternates.as_ref().and_then(|a| a.plan_of(&scene.id));
        let twins = plan.is_some_and(|p| p.twins());
        if twins {
            rec::want_twins();
        }
        // Settled: its least time, pipelines all made for a while, in play,
        // the camera where it is asked to be.
        self.set_phase("assentando");
        self.nudge(true);
        let mut lost: Option<String> = None;
        let mut away_since: Option<Instant> = None;
        let mut crowd: Vec<(f64, u64)> = Vec::new();
        let mut began = Instant::now();
        let mut quiet_since: Option<Instant> = None;
        // (An anchored scene warms up from when it is reached, not from the cut.)
        let mut reached_since: Option<Instant> = None;
        let mut world_asked = Instant::now();
        let settled = loop {
            std::thread::sleep(LOOK);
            self.status(false);
            self.watch_saves();
            if self.cancelled() {
                self.say_cancelled();
                return Err(ABORTED);
            }
            if crate::modules::lifecycle::title_ending() {
                self.why = "o titulo encerrou".into();
                self.code = "titulo_encerrou";
                return Err(ABORTED);
            }
            self.nudge(false);
            if let Err(code) = self.watch_camera() {
                if !self.product {
                    return Err(code);
                }
                lost = Some(std::mem::take(&mut self.why));
                break false;
            }
            // (Nothing is measured yet: the window is waited for, and the scene settles anew.)
            if self.product {
                let (ours, minimized) = focus();
                // (No window is in front for a moment while the system goes from one to another.)
                let since = if ours && !minimized { None } else { Some(*away_since.get_or_insert_with(Instant::now)) };
                away_since = since;
                if since.is_some_and(|t| t.elapsed() >= Duration::from_millis(500)) {
                    let left = Instant::now();
                    self.wait_focus()?;
                    began += left.elapsed();
                    (quiet_since, reached_since, away_since) = (None, None, None);
                }
            }
            if rec::pipelines_queued() == 0 && (!twins || rec::twins_pending() == 0) {
                quiet_since.get_or_insert_with(Instant::now);
            } else {
                quiet_since = None;
            }
            let load_ok = camera::shared().load_scene != Some(false) || began.elapsed().as_secs_f64() > scene.settle_max_s * 0.75;
            let s = self.sample();
            let mut warm = began.elapsed().as_secs_f64() >= scene.settle_s;
            if scene.anchor.is_some() || self.product {
                match not_reached(scene) {
                    None => {
                        let since = *reached_since.get_or_insert_with(|| {
                            tracing::info!(target: "larp_gpu::host", "bench: anchor of {} reached after {:.1} s", scene.id, began.elapsed().as_secs_f64());
                            Instant::now()
                        });
                        warm = since.elapsed().as_secs_f64() >= scene.settle_s;
                    }
                    Some(_) => {
                        reached_since = None;
                        warm = false;
                        if world_asked.elapsed() >= WORLD_AGAIN {
                            world_asked = Instant::now();
                            if !weather_fits(scene) {
                                set_weather(scene);
                            }
                            if !clock_fits(scene) {
                                set_clock(scene);
                            }
                        }
                    }
                }
            }
            // (A scene for the processor measures its crowd: not while it is still growing, though
            // not for ever either.)
            if self.product && scene.gauges == "cpu" {
                match reached_since.map(|t| t.elapsed().as_secs_f64()) {
                    Some(since) => {
                        if crowd.last().is_none_or(|&(t, _)| since - t >= 0.5) {
                            crowd.extend(crate::mods_engine::population().map(|(v, p)| (since, v + p)));
                        }
                        warm = warm && (meters::steady(&crowd, CROWD_OVER) || since >= scene.settle_s + CROWD_WAIT);
                    }
                    None => crowd.clear(),
                }
            }
            let ready = warm
                && quiet_since.is_some_and(|q| q.elapsed() >= PIPELINES_QUIET)
                && stats::flags_of(&s) == 0
                && load_ok;
            if ready {
                break true;
            }
            if began.elapsed().as_secs_f64() >= scene.settle_max_s {
                self.event(
                    "nao_assentou",
                    format!(
                        "{}: pipelines na fila {}, flags {} (1 foco, 2 pausa, 8 fim, 16 camera, 32 ancora), carga de cena {:?}{}",
                        scene.id,
                        rec::pipelines_queued(),
                        stats::flags_of(&s),
                        camera::shared().load_scene,
                        if twins { format!(", gemeos por fazer {}", rec::twins_pending()) } else { String::new() }
                    ),
                );
                break false;
            }
        };
        let settled_s = began.elapsed().as_secs_f64();
        let population_before = crate::mods_engine::population();
        let clock = crate::mods_engine::clock_now();
        let weather = crate::mods_engine::weather_forced();
        let camera_word_now = camera_word(&camera::shared().state);
        let reached = || camera::shared().reached.map(|(_, r)| r);
        let begin_reached = reached();
        if !settled {
            // (The anchor is said first: what else held the scene is in `eventos.csv`.)
            let missed = if scene.anchor.is_some() || self.product { not_reached(scene) } else { None };
            let (verdict, code) = match (&lost, &missed) {
                (Some(why), _) => (Verdict::Unmeasured(why.clone()), "camera"),
                (None, Some(why)) => (Verdict::Unmeasured(format!("cena nao alcancada: {why}")), not_reached_code(scene)),
                (None, None) => {
                    let pipelines = if rec::pipelines_queued() > 0 { rec::PIPELINES } else { 0 };
                    (stats::verdict(false, false, &[], 0, 0), stats::code_of(stats::flags_of(&self.sample()) | pipelines, 0))
                }
            };
            let captures = match &missed {
                Some(_) if scene.captures > 0 => self.capture(&format!("{}-nao-alcancada", scene.id), 1),
                _ => Vec::new(),
            };
            self.scenes.push(SceneResult {
                id: scene.id.clone(),
                name: scene.name.clone(),
                name_en: scene.name_en.clone(),
                code,
                tries: Vec::new(),
                usage: Usage::default(),
                gauges: scene.gauges,
                limit: None,
                crowd: None,
                replaces: scene.replaces.clone(),
                asked_s: scene.duration_s,
                settled_s,
                verdict,
                stats: None,
                frames: Vec::new(),
                seconds: 0.0,
                flags: [0; 6],
                population: [population_before, None],
                clock,
                weather,
                camera: camera_word_now,
                anchor: scene.anchor.clone().map(|asked| AnchorResult { asked, missed: missed.clone(), begin: begin_reached, end: None }),
                captures_asked: scene.captures,
                captures,
            });
            if let Some(why) = missed {
                self.event("cena_nao_alcancada", format!("{}: {why}", scene.id));
                if !self.product {
                    self.unreached.push(format!("{}: {why}", scene.id));
                }
            }
            self.write_results("parcial");
            if !self.unreached.is_empty() && !self.keep_going {
                self.why = format!("cena nao alcancada: {}", self.unreached.join("; "));
                return Err(NOT_REACHED);
            }
            return Ok(());
        }
        // Measured: the path's clock starts with the scene's mark.
        self.nudge(true);
        self.pipelines_made.get_or_insert_with(|| rec::facts().pipelines_made);
        if self.hz.is_none() {
            self.hz = report::refresh_hz();
        }
        let sync = rec::facts().sync;
        self.meters.pace = self.hz.filter(|_| sync > 0).map(|hz| f64::from(hz) / f64::from(sync));
        self.set_phase("medindo");
        {
            let mut s = camera::shared();
            s.t0 = Some(Instant::now());
            s.checks = 0;
            s.fails = 0;
            s.worst_m = 0.0;
        }
        self.usage = Usage::default();
        self.limits.clear();
        self.crowds.clear();
        self.meters.restart();
        if twins {
            for said in rec::twins_said() {
                self.event("gemeos", format!("{} {said}", scene.id));
            }
        }
        if let Some((pace, seed)) = self.alternates.as_ref().map(|a| (a.pace, a.seed)) {
            alternate::arm(pace, seed, plan);
            let said = plan.map_or("nada".into(), |p| format!("{} {}", p.text(), alternate::order(pace, seed, k as u32 + 1, scene.duration_s)));
            self.event("alterna_ordem", format!("{} {said}", scene.id));
        }
        let begin_us = rec::begin_scene(k as u32 + 1);
        self.event("cena_inicio", format!("{} t_us={begin_us} populacao {population_before:?} relogio {clock:?} clima {weather:?}{}", scene.id, begin_reached.map_or(String::new(), |r| format!(" alcancado {}", r.to_json()))));
        let start = Instant::now();
        let mut sampled = 0u8;
        let mut last_flags = 0u8;
        let mut cut_short = false;
        let mut stop: Option<u32> = None;
        while start.elapsed().as_secs_f64() < scene.duration_s {
            let flags = stats::flags_of(&self.sample());
            rec::set_flags(flags);
            sampled |= flags;
            if flags != last_flags {
                self.event("flags", format!("{flags} (1 foco, 2 pausa {:?}, 8 fim, 16 camera, 32 ancora {:?})", crate::mousehook::pause_cause(), camera::anchored(&camera::shared(), CHECK_STALE).err()));
                last_flags = flags;
            }
            if flags != 0 && !self.keep_going {
                cut_short = true;
                break;
            }
            if self.cancelled() {
                self.say_cancelled();
                cut_short = true;
                stop = Some(ABORTED);
                break;
            }
            if let Err(code) = self.watch_camera() {
                cut_short = true;
                if self.product {
                    lost = Some(std::mem::take(&mut self.why));
                } else {
                    stop = Some(code);
                }
                break;
            }
            self.watch_saves();
            // (Not in its last moments: what it writes and draws must not lengthen the scene.)
            if scene.duration_s - start.elapsed().as_secs_f64() > 0.15 {
                self.status(false);
            }
            // (To the scene's end and no farther: its length is the same on every PC.)
            let left = scene.duration_s - start.elapsed().as_secs_f64();
            std::thread::sleep(LOOK.min(Duration::from_secs_f64(left.max(0.0))));
        }
        let recorded = rec::end_scene();
        rec::set_flags(0);
        let seconds = recorded.end_us.saturating_sub(recorded.begin_us) as f64 / 1e6;
        let population_after = crate::mods_engine::population();
        let (checks, fails, worst) = {
            let s = camera::shared();
            (s.checks, s.fails, s.worst_m)
        };
        self.event(
            "cena_fim",
            format!(
                "{} t_us={} quadros={} {:.2} s populacao {population_after:?}; camera {checks} conferencias, {fails} falhas, pior {worst:.2} m",
                scene.id,
                recorded.end_us,
                recorded.frames.len(),
                seconds
            ),
        );
        let lost_frames = recorded.overflow + recorded.missed;
        let mut verdict = stats::verdict(true, cut_short, &recorded.frames, sampled, lost_frames);
        let mut code = match &verdict {
            Verdict::Valid => "",
            _ if stop.is_some() && self.cancelled() => "cancelado",
            _ if lost.is_some() => "camera",
            _ => stats::code_of(recorded.frames.iter().fold(sampled, |all, f| all | f.flags), lost_frames),
        };
        if let Some(why) = lost.take() {
            verdict = Verdict::Invalid(why);
        }
        let end_reached = reached();
        let missed = if scene.anchor.is_some() || self.product { not_reached(scene) } else { None };
        if verdict == Verdict::Valid
            && let Some(why) = &missed
        {
            verdict = Verdict::Invalid(format!("a cena mudou enquanto era medida: {why}"));
            code = not_reached_code(scene);
        }
        let st = stats::compute(&recorded.frames, seconds, Some(recorded.begin_us), self.target_fps, self.tolerance);
        if verdict == Verdict::Valid
            && let Some(why) = draws_off(scene.draws, st.draws.map(|d| d.median))
        {
            verdict = Verdict::Invalid(why);
            code = "desenhos";
        }
        tracing::info!(
            target: "larp_gpu::host",
            "bench: scene {} {}: {} real frames in {:.2} s = {:.2} fps real ({:.2} shown), median {:.2} ms, p99 {:?} ms, {} draws a frame ({})",
            k + 1,
            scene.id,
            st.frames,
            seconds,
            st.fps_real,
            st.fps_shown,
            st.median_ms,
            st.p99_ms,
            st.draws.map_or(0, |d| d.median),
            verdict.word()
        );
        // What the card and the recording threads did for each frame, once the last ones' lists ran.
        let mut work = HashMap::new();
        if plan.is_some() {
            std::thread::sleep(WORK_LANDS);
            work = rec::take_work();
            let known = recorded.frames.iter().filter(|f| work.contains_key(&f.number)).count();
            self.event(
                "alterna_trabalho",
                format!(
                    "{}: {known} de {} quadros com o trabalho da placa e a gravacao{}",
                    scene.id,
                    recorded.frames.len(),
                    if known == 0 { " (pede LARP_CARD_TIMES_LITE=1)" } else { "" }
                ),
            );
        }
        self.write_frames(k, &scene.id, &recorded.frames, work);
        // (After the measured seconds: a frame read back is not a frame to time.)
        let captures = if stop.is_none() { self.capture(&scene.id, scene.captures) } else { Vec::new() };
        self.scenes.push(SceneResult {
            id: scene.id.clone(),
            name: scene.name.clone(),
            name_en: scene.name_en.clone(),
            code,
            tries: Vec::new(),
            usage: self.usage,
            gauges: scene.gauges,
            limit: meters::limited(&self.limits),
            crowd: (!self.crowds.is_empty()).then(|| {
                let n = self.crowds.len() as f64;
                let sum = self.crowds.iter().fold((0, 0), |a, c| (a.0 + c.0, a.1 + c.1));
                (sum.0 as f64 / n, sum.1 as f64 / n)
            }),
            replaces: scene.replaces.clone(),
            asked_s: scene.duration_s,
            settled_s,
            flags: stats::flag_counts(&recorded.frames),
            verdict,
            stats: Some(st),
            frames: recorded.frames,
            seconds,
            population: [population_before, population_after],
            clock,
            weather,
            camera: format!("{camera_word_now}; {checks} conferencias, {fails} falhas, pior {worst:.2} m"),
            anchor: scene.anchor.clone().map(|asked| AnchorResult { asked, missed, begin: begin_reached, end: end_reached }),
            captures_asked: scene.captures,
            captures,
        });
        self.write_results("parcial");
        match stop {
            Some(code) => Err(code),
            None => Ok(()),
        }
    }

    /// `count` pictures of the scene as it stands, PNGs in `capturas`, one
    /// after the other; the files written.
    fn capture(&mut self, name: &str, count: u32) -> Vec<String> {
        let mut done = Vec::new();
        if count == 0 || !self.may_write {
            return done;
        }
        self.set_phase("capturando");
        for n in 1..=count {
            let file = format!("{name}-{n:02}.png");
            let path = self.out.join("capturas").join(&file);
            let _ = std::fs::remove_file(&path);
            larp_gpu::photo::request_with(path.clone(), None, larp_gpu::photo::Options::PREVIEW);
            let asked = Instant::now();
            while larp_gpu::photo::stage(&path).is_some() && asked.elapsed() < CAPTURE_WAIT {
                if self.cancelled() || crate::modules::lifecycle::title_ending() {
                    break;
                }
                std::thread::sleep(LOOK);
                self.status(false);
            }
            if path.exists() {
                done.push(format!("capturas/{file}"));
            } else {
                self.event("captura_falhou", file);
            }
        }
        done
    }

    /// `work`: what was done for each of the title's frames (nothing: not known), each given to one
    /// row at the most.
    fn write_frames(&mut self, k: usize, id: &str, frames: &[rec::Frame], mut work: HashMap<u64, rec::Work>) {
        let Some(w) = self.frames_csv.as_mut() else { return };
        for f in frames {
            self.frame_index += 1;
            let _ = write!(w, "{},{},{},R,{},{},{},{},{},{},{}", self.frame_index, k + 1, id, f.t_us, f.interval_us, f.generated, f.pipelines, f.flags, f.draws, self.try_number);
            let _ = match &self.alternates {
                Some(a) => writeln!(w, "{}", alternated_fields(f, work.remove(&f.number), |block| alternate::side_of(a.seed, k as u32 + 1, block - 1))),
                None => writeln!(w),
            };
        }
        let _ = w.flush();
    }

    /// `resultado.json` (and `eventos.csv`), as they stand.
    fn write_results(&mut self, state: &str) {
        if !self.may_write {
            return;
        }
        let mut ev = String::from("t_us,cena,tipo,detalhe\n");
        for e in &self.events {
            let _ = writeln!(ev, "{},{},{},{}", e.t_us, e.scene + 1, e.kind, csv_field(&e.detail));
        }
        let _ = std::fs::write(self.out.join("eventos.csv"), ev);
        let text = self.result_json(state);
        // (A word without a code: the run goes on.)
        let so_far = code_of(state).is_none().then(|| self.if_cancelled());
        self.wrote = product::put(&self.out, &text, so_far);
    }

    /// The result if the run were cancelled now and its process ended by force.
    fn if_cancelled(&mut self) -> String {
        let was = (self.code, std::mem::replace(&mut self.why, product::CANCELLED.into()));
        self.code = "cancelado";
        let text = self.result_json(state_of(ABORTED));
        (self.code, self.why) = was;
        text
    }

    /// The scenes `of` together (every frame of each, never a mean of means) and what they used;
    /// none unless all of them count.
    fn together(&self, of: &[&SceneResult]) -> Option<(Stats, Usage)> {
        if of.is_empty() || of.iter().any(|r| r.verdict != Verdict::Valid) {
            return None;
        }
        let all: Vec<rec::Frame> = of.iter().flat_map(|r| r.frames.iter().copied()).collect();
        let mut usage = Usage::default();
        of.iter().for_each(|r| usage.join(&r.usage));
        Some((stats::compute(&all, of.iter().map(|r| r.seconds).sum(), None, self.target_fps, self.tolerance), usage))
    }

    /// Every scene of the route was measured and counts.
    fn whole(&self) -> bool {
        self.route.as_ref().is_some_and(|r| r.scenes.len() == self.scenes.len()) && self.scenes.iter().all(|s| s.verdict == Verdict::Valid)
    }

    /// What decides whether the result may be compared ([`report::validity`]).
    fn seen(&self, values: &[crate::settings::BenchValue]) -> report::Seen {
        let mut usage = Usage::default();
        self.scenes.iter().for_each(|s| usage.join(&s.usage));
        report::Seen {
            revision: self.route.as_ref().map_or(String::new(), |r| r.revision.clone()),
            foreign: self.route_path.to_str().and_then(product::embedded).is_none(),
            cancelled: self.code.starts_with("cancelado"),
            whole: self.whole(),
            measured_s: self.scenes.iter().map(|s| s.seconds).sum(),
            route_s: self.route.as_ref().map_or(0.0, Route::total_s),
            scene_off: self.scenes.iter().any(|s| s.verdict == Verdict::Valid && !(-0.001..=0.2).contains(&(s.seconds - s.asked_s))),
            no_panel: !self.product || !panel::wanted(),
            pipelines_made: self.pipelines_made.unwrap_or(0),
            varied: self.varied,
            limit: report::limit_fps(values).is_some(),
            sync: self.facts.sync > 0,
            again: self.scenes.iter().any(|s| s.tries.iter().filter(|t| t.code != "foco").count() > 1),
            focus_back: self.focus_losses > 0,
            usage,
        }
    }

    /// A total of the result: the scenes it is of, their numbers and what they used.
    fn total_json(&self, of: &[&SceneResult]) -> String {
        let (stats, usage) = self.together(of).map_or(("null".into(), "null".into()), |(s, u)| (s.to_json(), u.to_json()));
        let valid = of.iter().filter(|r| r.verdict == Verdict::Valid).map(|r| quote(&r.id)).collect::<Vec<_>>().join(",");
        format!("{{\"cenas_validas\":[{valid}],\"estatisticas\":{stats},\"uso\":{usage}}}")
    }

    /// The result's version 2 parts, from `rodada` to `validade`, each followed by a comma.
    fn second_version(&self) -> String {
        let values = crate::settings::bench_values();
        let seen = self.seen(&values);
        let frames: usize = self.scenes.iter().map(|s| s.frames.len()).sum();
        let generated: u64 = self.scenes.iter().flat_map(|s| &s.frames).map(|f| u64::from(f.generated)).sum();
        let shown_each = (frames > 0).then(|| 1.0 + generated as f64 / frames as f64);
        let (version, commit, exe) = program();
        let all: Vec<&SceneResult> = self.scenes.iter().collect();
        let short = match &self.route {
            // (The scenes it has in common with the short route: their count is the short route's.)
            Some(r) if product::short_of(&r.id).is_some() => {
                let whole = product::short_of(&r.id).map_or(0, product::scenes_of);
                let n = whole.min(all.len());
                let block = if n == whole && n > 0 { self.total_json(&all[..n]) } else { "null".into() };
                format!("\"total_2min\":{block},")
            }
            _ => String::new(),
        };
        let made = self.pipelines_made;
        format!(
            "\"rodada\":{},\"motivo_codigo\":{},\"rota_sha256\":{},\"motor\":{{\"versao\":{},\"commit\":{},\"exe_sha256\":{}}},\
             \"produto\":{},\"painel\":{{\"versao\":{},\"visivel\":{}}},\"entrada_bloqueada\":{},\"imagem\":{},\"ajustes\":{},\"sistema\":{},\
             \"cache\":{{\"pipelines_feitos_na_abertura\":{},\"frio\":{}}},{short}\"validade\":{},",
            quote(&product::round()),
            quote(self.code),
            quote(&self.route_sha),
            quote(&version),
            commit.map_or("null".into(), |c| quote(&c)),
            exe.map_or("null".into(), |e| quote(&e)),
            self.product,
            panel::VERSION,
            self.product && panel::wanted(),
            product::locked(),
            report::picture_json(&self.facts, &values, self.varied, shown_each, self.hz),
            report::settings_json(&values),
            meters::system_json(&if self.facts.card.is_empty() { rec::facts() } else { self.facts.clone() }),
            made.map_or("null".into(), |m| m.to_string()),
            made.is_some_and(|m| m > report::COLD),
            report::validity_json(&report::validity(&seen))
        )
    }

    /// The last screen, with what was measured, for [`LAST_SCREEN`] (Alt+F4 or the launcher's
    /// cancel: no longer). A run with a scene that does not count has no figures of the whole: how
    /// much of it counts is said instead, with each scene's own.
    fn last_screen(&mut self) {
        let all: Vec<&SceneResult> = self.scenes.iter().collect();
        let total = if self.whole() { self.together(&all) } else { None };
        let valid = self.scenes.iter().filter(|r| r.verdict == Verdict::Valid);
        let values = crate::settings::bench_values();
        let validity = report::validity(&self.seen(&values));
        let route = self.route.as_ref();
        let lines = self
            .scenes
            .iter()
            .map(|r| panel::Line {
                name: panel::said(&r.name, &r.name_en).to_owned(),
                fps: r.stats.as_ref().filter(|_| r.verdict == Verdict::Valid).map(|s| s.fps_real),
                low: r.stats.as_ref().and_then(|s| s.low_1).map(|l| l.fps),
            })
            .collect();
        let last = report::last_screen(&report::Ended {
            total: total.as_ref().map(|(s, u)| (s, u)),
            valid: (valid.clone().count(), route.map_or(0, |r| r.scenes.len())),
            valid_s: valid.map(|r| r.asked_s).sum(),
            route_s: route.map_or(0.0, Route::total_s),
            revision: route.map_or("", |r| r.revision.as_str()),
            scenes: lines,
            facts: &self.facts,
            values: &values,
            validity: &validity,
            wrote: self.wrote,
        });
        if !panel::show_final(&last) {
            return;
        }
        let began = Instant::now();
        self.last_is_up = true;
        while began.elapsed() < LAST_SCREEN && !self.cancelled() && !crate::modules::lifecycle::title_ending() {
            std::thread::sleep(LOOK);
            self.status(false);
        }
    }

    fn result_json(&self, state: &str) -> String {
        let route = self.route.as_ref();
        let cam = camera::shared();
        let mut scenes = Vec::new();
        for r in &self.scenes {
            let pop = |p: Option<(u64, u64)>| p.map_or("null".into(), |(v, p)| format!("{{\"veiculos\":{v},\"pessoas\":{p}}}"));
            scenes.push(format!(
                "{{\"id\":{},\"nome\":{},\"nome_en\":{},\"mede\":{},\"limite\":{},\"populacao_media\":{},\"motivo_codigo\":{},\"tentativas\":[{}],\"uso\":{},\"substitui\":{},\"estado\":{},\"motivo\":{},\"duracao_pedida_s\":{},\"assentamento_s\":{:.1},\
                 \"segundos_medidos\":{:.3},\"quadros_com_flag\":{{\"foco_perdido\":{},\"pausa\":{},\"pipelines\":{},\"fim_do_titulo\":{},\"camera\":{},\"ancora\":{}}},\
                 \"populacao_inicio\":{},\"populacao_fim\":{},\"relogio_lido\":{},\"clima_lido\":{},\"camera\":{},\
                 \"ancora\":{},\"capturas_pedidas\":{},\"capturas\":[{}],\"estatisticas\":{}}}",
                quote(&r.id),
                quote(&r.name),
                quote(&r.name_en),
                quote(r.gauges),
                r.limit.map_or("null".into(), quote),
                r.crowd.map_or("null".into(), |(v, p)| format!("{{\"veiculos\":{v:.0},\"pessoas\":{p:.0}}}")),
                quote(r.code),
                r.tries
                    .iter()
                    .map(|t| format!("{{\"estado\":{},\"motivo_codigo\":{},\"motivo\":{}}}", quote(t.word), quote(t.code), quote(&t.why)))
                    .collect::<Vec<_>>()
                    .join(","),
                r.usage.to_json(),
                r.replaces.as_ref().map_or("null".into(), |s| quote(s)),
                quote(r.verdict.word()),
                quote(r.verdict.why()),
                r.asked_s,
                r.settled_s,
                r.seconds,
                r.flags[0],
                r.flags[1],
                r.flags[2],
                r.flags[3],
                r.flags[4],
                r.flags[5],
                pop(r.population[0]),
                pop(r.population[1]),
                r.clock.map_or("null".into(), |(h, m)| quote(&format!("{h:02}:{m:02}"))),
                r.weather.map_or("null".into(), |w| w.to_string()),
                quote(&r.camera),
                r.anchor.as_ref().map_or("null".into(), anchor_json),
                r.captures_asked,
                r.captures.iter().map(|c| quote(c)).collect::<Vec<_>>().join(","),
                r.stats.as_ref().map_or("null".into(), Stats::to_json),
            ));
        }
        // The total: every valid scene's frames together, over their seconds; in the player's
        // benchmark only when the whole route counts.
        let of: Vec<&SceneResult> = if self.product { self.scenes.iter().collect() } else { self.scenes.iter().filter(|r| r.verdict == Verdict::Valid).collect() };
        let total = if self.product && !self.whole() {
            let valid: Vec<String> = of.iter().filter(|r| r.verdict == Verdict::Valid).map(|r| quote(&r.id)).collect();
            format!("{{\"cenas_validas\":[{}],\"estatisticas\":null,\"uso\":null}}", valid.join(","))
        } else {
            self.total_json(&of)
        };
        let second = self.second_version();
        let start = self.start_check.map_or("null".into(), |(here, want, d, fits)| {
            format!(
                "{{\"lida\":[{:.1},{:.1},{:.1}],\"esperada\":[{:.1},{:.1},{:.1}],\"distancia_m\":{d:.1},\"confere\":{fits}}}",
                here[0], here[1], here[2], want[0], want[1], want[2]
            )
        });
        let notes: Vec<String> = cam.notes.iter().map(|n| quote(n)).collect();
        let (seen, returns, alone) = crate::mods_script::counters();
        let exe = std::env::current_exe().ok();
        let exe_size = exe.as_ref().and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len());
        let code = code_of(state);
        format!(
            "{{\"versao\":2,\"formato\":\"favela-bench-resultado\",{second}\"estado\":{},\"motivo\":{},\"codigo_saida\":{},\
             \"rota\":{},\"revisao\":{},\"nome\":{},{}\"inicio_unix_ms\":{},\"fim_unix_ms\":{},\
             \"exe\":{{{}\"bytes\":{exe_size}}},\"meta_fps\":{},\"tolerancia_meta\":{},\
             \"camera\":{{\"estado\":{},\"rotacao\":{},\"origem_rotacao\":{},\"dono_do_script\":{},\"refeita\":{},\
             \"conduzida_por\":{},\"passadas\":{},\"reserva_movimentos\":{},\"reserva_recusas\":{},\"notas\":[{}]}},\
             \"executor_scripts\":{{\"pronto\":{},\"rodadas\":{},\"script_call_externas\":{},\"retornos\":{},\"deixados\":{}}},\
             \"posicao_inicial\":{start},\
             \"quadros_gerados\":\"contados por quadro real (Streamline e XeSS-FG como relatam, o FG proprio como gera), sem tempo proprio\",\
             \"ambiente\":{{\"LARP_CROWD_DENSITY\":{},\"LARP_TRAFFIC_DENSITY\":{},\"LARP_FRAME_WARP\":{},\"LARP_D3D12_DRED\":{},\"LARP_BENCH_SEM_FOCO\":{}}},\
             \"cenas\":[{}],\"total\":{total},\"eventos\":{}}}\n",
            quote(state),
            quote(&self.why),
            code.map_or("null".into(), |c| c.to_string()),
            quote(route.map_or("", |r| r.id.as_str())),
            quote(route.map_or("", |r| r.revision.as_str())),
            quote(route.map_or("", |r| r.name.as_str())),
            // (No path of the player's in a result that may be shared.)
            if self.product { String::new() } else { format!("\"arquivo_rota\":{},", quote(&self.route_path.display().to_string())) },
            self.started_unix_ms,
            unix_ms(),
            if self.product { String::new() } else { format!("\"caminho\":{},", quote(&exe.map_or(String::new(), |p| p.display().to_string()))) },
            self.target_fps.map_or("null".into(), |f| f.to_string()),
            self.tolerance,
            quote(&camera_word(&cam.state)),
            quote(if cam.radians { "radianos" } else { "graus" }),
            quote(cam.units_from),
            cam.owner,
            cam.remade,
            quote(cam.driver),
            cam.ticks,
            cam.glide_moves,
            cam.glide_refused,
            notes.join(","),
            crate::mods_script::ready(),
            crate::mods_script::runs(),
            seen,
            returns,
            alone,
            env("LARP_CROWD_DENSITY").map_or("null".into(), |v| quote(&v)),
            env("LARP_TRAFFIC_DENSITY").map_or("null".into(), |v| quote(&v)),
            env("LARP_FRAME_WARP").map_or("null".into(), |v| quote(&v)),
            env("LARP_D3D12_DRED").map_or("null".into(), |v| quote(&v)),
            env("LARP_BENCH_SEM_FOCO").map_or("null".into(), |v| quote(&v)),
            scenes.join(","),
            self.events.len()
        )
    }

    /// The end: the camera let go, the files written, the title ended with
    /// the route's code.
    fn finish(&mut self, code: u32) {
        crate::mods_engine::bench_season(None);
        let state = state_of(code);
        self.set_phase("terminando");
        self.event("fim", format!("{state} (codigo {code}){}", if self.why.is_empty() { String::new() } else { format!(": {}", self.why) }));
        if let Some(mut w) = self.frames_csv.take() {
            let _ = w.flush();
        }
        self.write_results(state);
        if self.product && matches!(code, DONE | DONE_WITH_FAULTS) {
            product::result_is(code);
            self.last_screen();
        }
        camera::shared().stop = true;
        self.phase = "fim";
        self.phase_since = Instant::now();
        self.status(true);
        tracing::info!(target: "larp_gpu::host", "bench: done code={code} ({state}); results in {}", self.out.display());
        // (A moment for the camera's job to let go of the camera.)
        std::thread::sleep(Duration::from_millis(500));
        product::ending(code);
        crate::modules::lifecycle::set_exit_code(code);
        crate::modules::lifecycle::end_title("benchmark finished", Box::new(|| {}));
    }
}

/// What each scene alternates (`LARP_BENCH_ALTERNA`).
struct Alternates {
    /// What the order of each scene's blocks is drawn from.
    seed: u64,
    /// How long each is.
    pace: alternate::Pace,
    /// By scene, as [`alternate::parse_scenes`] gives them.
    plans: Vec<(String, alternate::Plan)>,
}

impl Alternates {
    /// `text` for `route`, `seed` as `LARP_BENCH_ALTERNA_SEMENTE` has it (else when the run
    /// began) and `pace` as `LARP_BENCH_ALTERNA_BLOCO` has it.
    fn asked(text: &str, seed: Option<&str>, pace: Option<&str>, started_unix_ms: u64, route: &Route) -> Result<Alternates, String> {
        let seed = match seed {
            Some(seed) => seed.parse().map_err(|_| "LARP_BENCH_ALTERNA_SEMENTE nao e um numero inteiro".to_owned())?,
            None => started_unix_ms,
        };
        let pace = match pace {
            Some(pace) => alternate::Pace::parse(pace).map_err(|why| format!("LARP_BENCH_ALTERNA_BLOCO: {why}"))?,
            None => alternate::Pace::USUAL,
        };
        let plans = alternate::parse_scenes(text)?;
        for (at, (scene, _)) in plans.iter().enumerate() {
            if scene != alternate::ANY_SCENE && !route.scenes.iter().any(|s| s.id == *scene) {
                return Err(format!("a rota nao tem a cena {scene:?}"));
            }
            // (An id is once in a route: a second plan for it would never run.)
            if plans[..at].iter().any(|(before, _)| before == scene) {
                return Err(format!("a cena {scene:?} esta duas vezes"));
            }
        }
        let all = alternate::all_of(&plans);
        if let Some(why) = rec::twins_cannot(all).or_else(|| alternate::cannot(all)) {
            return Err(why);
        }
        Ok(Alternates { seed, pace, plans })
    }

    fn plan_of(&self, scene: &str) -> Option<alternate::Plan> {
        alternate::plan_of(&self.plans, scene, 0)
    }

    /// The one plan every scene has, if one was given for all.
    fn for_all(&self) -> Option<alternate::Plan> {
        match &self.plans[..] {
            [(scene, plan)] if scene == alternate::ANY_SCENE => Some(*plan),
            _ => None,
        }
    }

    /// As it is asked for.
    fn text(&self) -> String {
        let each = || self.plans.iter().map(|(scene, plan)| format!("{scene}={}", plan.text())).collect::<Vec<_>>().join(",");
        self.for_all().map_or_else(each, |plan| plan.text())
    }

    /// What the first line of `quadros.csv` says of it.
    fn head(&self) -> String {
        let plans = match self.for_all() {
            Some(p) => {
                let [a, b] = p.values.map(u8::from);
                format!("alterna={}; valor_a={a}; valor_b={b}", p.switches.text())
            }
            None => format!("alterna_cenas={}", self.text()),
        };
        format!("; {plans}; semente={}; bloco_us={}; assenta_us={}", self.seed, self.pace.block_us, self.pace.settle_us)
    }
}

/// The columns `quadros.csv` has more while switches are alternated.
///
/// As the frame was presented: the block, the side (`A`, `B`), the switches' value, `1` in the
/// block's first moments (not to be counted), the reads `LARP_BUILD_READS_DIRECT` made, how many of
/// the scene's switches were asked for in the block, and the binds of a pipeline with a twin
/// (`LARP_SHADER_TWIN`): given its own code, given the twin's, and to be given a twin not made.
///
/// As the title made it ([`rec::Work`], with `LARP_CARD_TIMES_LITE=1`; zeros: not known): its number,
/// the card's time in its lists on the graphics queue and on the compute one, from the first one's
/// start to the last one's end, how many they were; the block and the side it was RECORDED under
/// (0 and `M`: under more than one); and when its first list was opened, its last closed and its
/// last submission sent, on the clock of `t_us`.
const ALTERNATED: &str = ",ab_bloco,ab_lado,ab_valor,ab_assenta,ab_leituras,ab_visto,ab_gemeo_a,ab_gemeo_b,ab_gemeo_falta\
    ,quadro_titulo,placa_us,placa_comp_us,placa_extensao_us,placa_listas,ab_grava_bloco,ab_grava_lado,grava_ini_us,grava_fim_us,envio_fim_us";

/// The two lines `quadros.csv` begins with. With switches alternated they say which, their two
/// values, the seed and the blocks' measures, and name the columns more ([`ALTERNATED`]).
fn head_of_frames(route: &Route, started_unix_ms: u64, alternates: Option<&Alternates>) -> String {
    let (said, columns) = alternates.map_or((String::new(), ""), |a| (a.head(), ALTERNATED));
    format!(
        "# favela-bench v1; rota={}; revisao={}; inicio_unix_ms={started_unix_ms}; tempos em microssegundos do relogio do gravador{said}\n\
         quadro,cena,cena_id,tipo,t_us,intervalo_us,gerados,pipelines_fila,flags,desenhos,tentativa{columns}",
        route.id, route.revision
    )
}

/// The end of a frame's row while switches are alternated ([`ALTERNATED`]). `side_of`: the side of a
/// block of the scene, from 1.
fn alternated_fields(f: &rec::Frame, work: Option<rec::Work>, side_of: impl Fn(u32) -> u8) -> String {
    let word = |side: u8| if side == 0 { "A" } else { "B" };
    let m = &f.ab;
    let side = if m.block == 0 { "" } else { word(m.side) };
    let w = work.unwrap_or_default();
    let (block, recorded) = match w.blocks {
        [0, 0] => (0, ""),
        [first, last] if first == last => (first, word(side_of(first))),
        _ => (0, "M"),
    };
    let [own, twin, missing] = m.twins;
    format!(
        ",{},{side},{},{},{},{},{own},{twin},{missing},{},{},{},{},{},{block},{recorded},{},{},{}",
        m.block,
        u8::from(m.value),
        u8::from(m.settling),
        m.reads,
        m.seen,
        f.number,
        w.card_us[0],
        w.card_us[1],
        w.span_us,
        w.lists,
        w.opened_us,
        w.closed_us,
        w.sent_us
    )
}

/// `resultado.json` written aside and put in its place, and its SHA-256 beside it; whether it was.
fn write_result(out: &std::path::Path, text: &str) -> bool {
    let tmp = out.join("resultado.json.tmp");
    std::fs::write(&tmp, text).is_ok()
        && std::fs::rename(&tmp, out.join("resultado.json")).is_ok()
        && std::fs::write(out.join("resultado.sha256"), sha::hex(text.as_bytes())).is_ok()
}

/// A figure for the status file: `null` if it was not read.
fn figure(v: Option<f64>, places: usize) -> String {
    v.filter(|v| v.is_finite()).map_or("null".into(), |v| format!("{v:.places$}"))
}

/// The program: its version and its commit as `VERSAO.txt` beside it has them, and its SHA-256.
/// Read once.
fn program() -> (String, Option<String>, Option<String>) {
    static READ: std::sync::OnceLock<(String, Option<String>, Option<String>)> = std::sync::OnceLock::new();
    READ.get_or_init(|| {
        let exe = std::env::current_exe().ok();
        let text = exe.as_ref().and_then(|e| std::fs::read(e.parent()?.join("VERSAO.txt")).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let (version, commit) = version_of(&text);
        (version, commit, exe.as_deref().and_then(sha::of_file))
    })
    .clone()
}

/// The first line of a `VERSAO.txt`, and its `commit=`. Pure.
fn version_of(text: &str) -> (String, Option<String>) {
    let mut lines = text.trim_start_matches('\u{feff}').lines().map(str::trim);
    let version = lines.next().unwrap_or("").to_owned();
    let commit = lines.find_map(|l| l.strip_prefix("commit=")).map(|c| c.trim().to_owned()).filter(|c| c.len() >= 7 && c.bytes().all(|b| b.is_ascii_hexdigit()));
    (version, commit)
}

/// The result's word for exit code `code`.
fn state_of(code: u32) -> &'static str {
    match code {
        DONE => "concluido",
        DONE_WITH_FAULTS => "concluido_com_falhas",
        ABORTED => "abortado",
        NO_CAMERA => "sem_camera",
        NOT_REACHED => "cena_nao_alcancada",
        _ => "falhou",
    }
}

/// The exit code of the result's word (none while it runs).
fn code_of(state: &str) -> Option<u32> {
    [DONE, DONE_WITH_FAULTS, ABORTED, FAILED, NO_CAMERA, NOT_REACHED].into_iter().find(|&c| state_of(c) == state)
}

/// What the script executor saw, in a line (for a reason).
fn executor_seen() -> String {
    let (seen, returns, alone) = crate::mods_script::counters();
    let s = camera::shared();
    format!(
        "executor de scripts: pronto {}, {} rodada(s) de jobs, {seen} script_call externas, {returns} retorno(s), {alone} deixado(s); camera: {} passada(s), por {}",
        crate::mods_script::ready(),
        crate::mods_script::runs(),
        s.ticks,
        s.driver
    )
}

fn camera_word(state: &State) -> String {
    match state {
        State::Starting => "comecando".into(),
        State::Live(cam, kind) => format!("camera de script {cam:#x} (tipo {kind:#010x})"),
        State::Glide(why) => format!("reserva: jogador movido, camera de jogo ({why})"),
        State::Failed(why) => format!("sem camera ({why})"),
        State::Stopped => "desligada".into(),
    }
}

/// The scene's weather, held (the mods' own "weather_pick").
fn set_weather(scene: &Scene) {
    if let Some(w) = scene.weather {
        // (The season's kinds are not in the menu's list: said beside the press.)
        let season = w.checked_sub(crate::mods::WEATHERS.len());
        crate::mods_engine::bench_season(season);
        press_pick("weather_pick", if season.is_some() { 0 } else { w });
    }
}

/// The scene's clock, held (the mods' own "freeze_time" and "hour_pick").
fn set_clock(scene: &Scene) {
    if let Some((h, m)) = scene.clock {
        crate::mods_engine::bench_hold_clock(h, m);
        if let Some(i) = crate::mods::index_of("freeze_time") {
            let _ = crate::mods::set(i, true);
        }
        press_pick("hour_pick", h as usize);
    }
}

/// Whether the title holds the weather the scene asked for (read back).
fn weather_fits(scene: &Scene) -> bool {
    scene.weather.is_none() || crate::mods_engine::weather_picked().is_some_and(|k| crate::mods_engine::weather_forced() == Some(k))
}

fn clock_fits(scene: &Scene) -> bool {
    scene.clock.is_none_or(|want| crate::mods_engine::clock_now().is_some_and(|now| anchor::clock_fits(want, now)))
}

/// Why the title is not where the anchored scene asks; none once it is.
fn not_reached(scene: &Scene) -> Option<String> {
    let mut why = Vec::new();
    if let Err(e) = camera::anchored(&camera::shared(), CHECK_STALE) {
        why.push(e);
    }
    if !clock_fits(scene) {
        why.push(format!("relogio em {:?}, pedido {:?}", crate::mods_engine::clock_now(), scene.clock));
    }
    if !weather_fits(scene) {
        why.push(format!(
            "clima do titulo {:?}, pedido {:?} (tipo {:?})",
            crate::mods_engine::weather_forced(),
            scene.weather.map(crate::mods::weather_name),
            crate::mods_engine::weather_picked()
        ));
    }
    (!why.is_empty()).then(|| why.join("; "))
}

/// Which of them keeps the scene from being reached, in a word ([`not_reached`]).
fn not_reached_code(scene: &Scene) -> &'static str {
    if camera::anchored(&camera::shared(), CHECK_STALE).is_err() {
        "ancora"
    } else if !clock_fits(scene) {
        "relogio"
    } else {
        "clima"
    }
}

/// Why `median` draws a frame are not the scene's, where it says how many.
fn draws_off(asked: Option<(u32, u32)>, median: Option<u32>) -> Option<String> {
    let ((lo, hi), median) = (asked?, median?);
    (!(lo..=hi).contains(&median)).then(|| format!("mediana de {median} desenhos por quadro, fora de {lo}..{hi}: o titulo esta noutro estado"))
}

fn anchor_json(a: &AnchorResult) -> String {
    let one = |r: &Option<anchor::Reached>| r.as_ref().map_or("null".into(), anchor::Reached::to_json);
    let off = |r: &Option<anchor::Reached>| r.as_ref().and_then(|r| a.asked.distance(r)).filter(|d| d.is_finite()).map_or("null".into(), |d| format!("{d:.3}"));
    format!(
        "{{\"pedida\":{},\"alcancada\":{},\"motivo\":{},\"distancia_inicio_m\":{},\"distancia_fim_m\":{},\"inicio\":{},\"fim\":{}}}",
        a.asked.to_json(),
        a.missed.is_none(),
        quote(a.missed.as_deref().unwrap_or("")),
        off(&a.begin),
        off(&a.end),
        one(&a.begin),
        one(&a.end)
    )
}

/// Value `value` chosen on mod `key` and pressed (the mods' own orders, as
/// the mods' test run gives them).
fn press_pick(key: &str, value: usize) {
    let Some(i) = crate::mods::index_of(key) else { return };
    crate::mods::choose(i, value);
    match crate::mods::press(i) {
        Ok(_) => {}
        Err(state) => tracing::warn!(target: "larp_gpu::host", "bench: {key}:{value} refused ({state:?})"),
    }
}

/// A CSV field: quoted when it has a comma, a quote or a line break.
fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_owned() }
}

/// `LARP_BENCH_SEM_FOCO=1`: another window may be in front while a scene is
/// measured (the person at the PC works on). Only for arms compared with
/// arms run the same way: a covered window is not presented as one in front
/// is. The result says it was on (`ambiente`).
fn without_focus() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_BENCH_SEM_FOCO").is_ok_and(|v| v.trim() == "1"))
}

/// Whether the window in front is one of ours, whatever the switches say.
pub(crate) fn in_front() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut process = 0u32;
    // SAFETY: plain queries of the window in front.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
    process == std::process::id()
}

/// Whether the window in front is one of ours (or need not be,
/// [`without_focus`]), and whether it is minimised.
fn focus() -> (bool, bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, IsIconic};
    // SAFETY: plain queries of the window in front.
    let (ours, minimized) = unsafe {
        let window = GetForegroundWindow();
        let mut process = 0u32;
        GetWindowThreadProcessId(window, &mut process);
        (process == std::process::id(), !window.is_null() && IsIconic(window) != 0)
    };
    if ours || !without_focus() {
        return (ours, minimized);
    }
    (true, ours_minimized())
}

/// Whether a window of ours is minimised (it is not the one in front).
fn ours_minimized() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsIconic, IsWindowVisible};
    unsafe extern "system" fn look(window: windows_sys::Win32::Foundation::HWND, found: isize) -> i32 {
        // SAFETY: plain queries of a window; `found` is the caller's bool, alive through the call.
        unsafe {
            let mut process = 0u32;
            GetWindowThreadProcessId(window, &mut process);
            if process == std::process::id() && IsWindowVisible(window) != 0 && IsIconic(window) != 0 {
                *(found as *mut bool) = true;
                return 0;
            }
        }
        1
    }
    let mut found = false;
    // SAFETY: `look` takes the address of `found`, which outlives the call.
    unsafe { EnumWindows(Some(look), &raw mut found as isize) };
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_end_has_its_own_code_and_word() {
        let codes = [DONE, DONE_WITH_FAULTS, ABORTED, FAILED, NO_CAMERA, NOT_REACHED];
        for (i, a) in codes.iter().enumerate() {
            assert_eq!(code_of(state_of(*a)), Some(*a));
            for b in &codes[i + 1..] {
                assert_ne!(a, b);
                assert_ne!(state_of(*a), state_of(*b));
            }
            // Distinct from the title's 0 and the preparation's codes (0..7).
            assert!(*a >= 40);
        }
        assert_eq!(code_of("parcial"), None);
    }

    #[test]
    fn a_scene_with_other_draws_than_its_own_does_not_count() {
        assert_eq!(draws_off(None, Some(2000)), None);
        assert_eq!(draws_off(Some((5500, 7500)), Some(6400)), None);
        assert!(draws_off(Some((5500, 7500)), Some(2000)).unwrap().contains("2000"));
    }

    #[test]
    fn an_anchor_s_result_says_what_was_reached() {
        let asked = anchor::Anchor { player: [1.0, 2.0, 3.0], heading: None, tolerance_m: 0.5, place: Some(anchor::Place::Interior), show: false };
        let begin = anchor::Reached { pos: Some([1.0, 2.0, 7.0]), ..Default::default() };
        let a = AnchorResult { asked, missed: Some("longe \"demais\"".into()), begin: Some(begin), end: None };
        let v = larp_gpu::achievements::json::parse(&anchor_json(&a)).expect("JSON");
        assert_eq!(v.get("distancia_inicio_m").and_then(|d| d.as_f64()), Some(4.0));
        assert_eq!(v.get("motivo").and_then(|d| d.as_str()), Some("longe \"demais\""));
        assert!(v.get("alcancada").is_some() && v.get("fim").is_some());
    }

    #[test]
    fn a_csv_field_is_quoted_only_when_needed() {
        assert_eq!(csv_field("centro"), "centro");
        assert_eq!(csv_field("a, b"), "\"a, b\"");
        assert_eq!(csv_field("say \"x\""), "\"say \"\"x\"\"\"");
    }

    fn a_run(scenes: usize) -> Run {
        let mut run = Run::new(PathBuf::from(product::LONG));
        run.product = true;
        let text = product::embedded(product::LONG).unwrap();
        let route = route::parse(text).unwrap();
        for s in route.scenes.iter().take(scenes) {
            let frames: Vec<rec::Frame> = (0..600).map(|i| rec::Frame { t_us: i * 33_333, interval_us: 33_333, generated: 1, ..rec::Frame::default() }).collect();
            let mut usage = Usage::default();
            usage.add(&Reading { cpu_pct: Some(40.0), card_pct: Some(95.0), ..Reading::default() });
            run.scenes.push(SceneResult {
                id: s.id.clone(),
                name: s.name.clone(),
                name_en: s.name_en.clone(),
                code: "",
                tries: vec![Try { word: "valida", code: "", why: String::new() }],
                usage,
                gauges: s.gauges,
                limit: Some("gpu"),
                crowd: Some((12.0, 30.4)),
                replaces: None,
                asked_s: 20.0,
                settled_s: s.settle_s + 5.0,
                verdict: Verdict::Valid,
                stats: Some(stats::compute(&frames, 20.0, Some(0), None, 1.05)),
                frames,
                seconds: 20.0,
                flags: [0; 6],
                population: [None, None],
                clock: Some((13, 0)),
                weather: Some(1),
                camera: String::new(),
                anchor: None,
                captures_asked: 0,
                captures: Vec::new(),
            });
        }
        run.route_sha = product::fingerprint(text);
        run.route = Some(route);
        run
    }

    #[test]
    fn the_players_result_says_all_the_contract_asks_and_no_path() {
        use larp_gpu::achievements::json::{Value, parse};
        let mut run = a_run(30);
        run.scene_at = 29;
        let text = run.result_json("concluido");
        let v = parse(&text).expect("JSON");
        assert!(v.get("arquivo_rota").is_none() && v.get("exe").is_some_and(|e| e.get("caminho").is_none()));
        assert!(!text.contains(":\\\\") && !text.to_lowercase().contains("users"), "{text}");
        assert_eq!(v.get("total").and_then(|t| t.get("estatisticas")).and_then(|s| s.get("quadros_reais")).and_then(Value::as_f64), Some(18000.0));
        assert_eq!(v.get("total_2min").and_then(|t| t.get("estatisticas")).and_then(|s| s.get("quadros_reais")).and_then(Value::as_f64), Some(3600.0));
        assert!(matches!(v.get("total_2min").and_then(|t| t.get("cenas_validas")), Some(Value::Arr(a)) if a.len() == 6));
        assert_eq!(v.get("total").and_then(|t| t.get("uso")).and_then(|u| u.get("gpu_pct")).and_then(|g| g.get("amostras")).and_then(Value::as_f64), Some(30.0));
        let Some(Value::Arr(scenes)) = v.get("cenas") else { panic!("{text}") };
        assert_eq!(scenes[1].get("mede").and_then(Value::as_str), Some("cpu"));
        assert_eq!(scenes[1].get("limite").and_then(Value::as_str), Some("gpu"));
        assert_eq!(scenes[1].get("populacao_media").and_then(|p| p.get("pessoas")).and_then(Value::as_f64), Some(30.0));
        // A route under test is never compared.
        let validity = v.get("validade").unwrap();
        assert_eq!(validity.get("comparavel").and_then(Value::as_bool), Some(false));
        assert!(matches!(validity.get("impede"), Some(Value::Arr(a)) if a.len() == 1 && a[0].as_str() == Some("rota_provisoria")), "{text}");
        // One scene that does not count: no total, the rest of the scenes said.
        run.scenes[2].verdict = Verdict::Invalid("x".into());
        let v = parse(&run.result_json("concluido_com_falhas")).expect("JSON");
        assert!(matches!(v.get("total").and_then(|t| t.get("estatisticas")), Some(Value::Null)));
        assert!(matches!(v.get("total_2min").and_then(|t| t.get("estatisticas")), Some(Value::Null)));
        assert!(matches!(v.get("total").and_then(|t| t.get("cenas_validas")), Some(Value::Arr(a)) if a.len() == 29));
        // Ended by force from here: what it had, as a cancelled run's, and nothing of the run changes.
        let v = parse(&run.if_cancelled()).expect("JSON");
        assert_eq!(v.get("estado").and_then(Value::as_str), Some("abortado"));
        assert_eq!(v.get("motivo_codigo").and_then(Value::as_str), Some("cancelado"));
        assert_eq!(v.get("codigo_saida").and_then(Value::as_f64), Some(42.0));
        assert!(matches!(v.get("cenas"), Some(Value::Arr(a)) if a.len() == 30));
        assert_eq!(v.get("validade").and_then(|c| c.get("comparavel")).and_then(Value::as_bool), Some(false));
        assert!(run.code.is_empty() && run.why.is_empty());
        // Stopped before the block's end: none. The short route never has one.
        assert!(parse(&a_run(3).result_json("abortado")).is_some_and(|v| matches!(v.get("total_2min"), Some(Value::Null))));
        let mut short = a_run(6);
        short.route = Some(route::parse(product::embedded(product::SHORT).unwrap()).unwrap());
        let v = parse(&short.result_json("concluido")).expect("JSON");
        assert!(v.get("total_2min").is_none());
        assert_eq!(v.get("total").and_then(|t| t.get("estatisticas")).and_then(|s| s.get("quadros_reais")).and_then(Value::as_f64), Some(3600.0));
    }

    /// What the launcher and the comparison page are tried with: whole results written by the
    /// runner's own functions, over frames and readings made up here. In a process of its own, with
    /// `LARP_BENCH_PRODUTO=1`, `LARP_BENCH_RODADA` and `LARP_TEST_BENCH_PARA`, the folder to write in.
    #[test]
    #[ignore = "writes results for the launcher's and the page's tests (LARP_TEST_BENCH_PARA)"]
    fn results_for_the_launcher_and_the_page() {
        let to = PathBuf::from(std::env::var_os("LARP_TEST_BENCH_PARA").expect("LARP_TEST_BENCH_PARA"));
        crate::settings::put_in_place("upscaler = dlss\nupscaler_mode = balanced\n");
        let facts = rec::Facts {
            card: "NVIDIA GeForce RTX 4070 Laptop GPU".into(),
            ids: [4318, 10336],
            card_memory: 8 << 30,
            output: (3840, 2160),
            render: Some((2227, 1253)),
            rays: "on",
            upscaler: "dlss",
            reconstruction: true,
            ..rec::Facts::default()
        };
        // Each: its folder, its route, the scenes it got to, the frames generated with each real
        // one, its end. `-final`: the route's own text as it will be once proved, revision 2.
        for (name, id, scenes, generated, end) in [
            ("curta-rc", product::SHORT, 6, 0u8, DONE),
            ("completa-rc", product::LONG, 30, 1, DONE),
            ("curta-final", product::SHORT, 6, 0, DONE),
            ("completa-final", product::LONG, 30, 1, DONE),
            ("curta-cancelada", product::SHORT, 2, 0, ABORTED),
            ("curta-falha", product::SHORT, 6, 0, DONE_WITH_FAULTS),
        ] {
            let text = product::embedded(id).unwrap();
            let text = if name.ends_with("final") { text.replace("\"2-rc1\"", "\"2\"") } else { text.to_owned() };
            let route = route::parse(&text).unwrap();
            let dir = to.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            if name.ends_with("final") {
                std::fs::write(dir.join(format!("{id}.json")), &text).unwrap();
            }
            let mut run = a_run(scenes);
            run.route_path = PathBuf::from(id);
            run.out = dir.clone();
            run.may_write = true;
            run.route_sha = product::fingerprint(&text);
            run.facts = facts.clone();
            run.facts.generator = (generated != 0).then_some("dlss");
            run.hz = Some(120);
            run.pipelines_made = Some(12);
            let mut csv = std::io::BufWriter::new(std::fs::File::create(dir.join("quadros.csv")).unwrap());
            let _ = writeln!(csv, "{}", head_of_frames(&route, run.started_unix_ms, None));
            run.frames_csv = Some(csv);
            let mut scenes = std::mem::take(&mut run.scenes);
            let mut at = 1_000_000u64;
            for (k, s) in scenes.iter_mut().enumerate() {
                // (About 20.05 s of uneven frames, another pace each scene, some of them slow.)
                let pace = 24_000 + 900 * (k as u32 % 13);
                let (mut frames, mut sum) = (Vec::new(), 0u64);
                while sum < 20_050_000 {
                    let i = frames.len() as u32;
                    let interval = if i % 151 == 150 { pace * 5 / 2 } else { pace + i * 7919 % 4001 };
                    sum += u64::from(interval);
                    at += u64::from(interval);
                    frames.push(rec::Frame { t_us: at, interval_us: interval, generated, draws: 5_000, ..rec::Frame::default() });
                }
                at += 30_000_000;
                s.seconds = 20.05 + f64::from(k as u32 % 3) * 0.04;
                s.stats = Some(stats::compute(&frames, s.seconds, Some(0), Some(30.0), 1.05));
                s.usage = Usage::default();
                for i in 0..20 {
                    let i = f64::from(i);
                    s.usage.add(&Reading {
                        cpu_pct: Some(40.0 + i / 3.0),
                        cpu_system_pct: Some(46.0 + i / 3.0),
                        card_pct: Some(90.0 + i / 2.7),
                        ram_mb: Some(14_000.4 + i),
                        ram_system_mb: Some(21_000.0 + i),
                        vram_mb: Some(7_000.6 + i),
                        vram_budget_mb: Some(7_400.0),
                        vram_shared_mb: Some(310.0),
                        temperature_c: Some(70.0 + i / 5.0),
                        ..Reading::default()
                    });
                }
                s.limit = Some(if s.gauges == "cpu" { "cpu" } else { "gpu" });
                run.try_number = 1;
                run.write_frames(k, &s.id, &frames, HashMap::new());
                s.frames = frames;
            }
            if end == DONE_WITH_FAULTS {
                scenes[3].verdict = Verdict::Unmeasured("a cena nao assentou".into());
                (scenes[3].code, scenes[3].stats) = ("nao_assentou", None);
            }
            run.scene_at = scenes.len() - 1;
            run.scenes = scenes;
            run.route = Some(route);
            if end == ABORTED {
                (run.code, run.why) = ("cancelado", product::CANCELLED.into());
            }
            run.event("rota", "feita por um teste".into());
            run.write_results(state_of(end));
            assert!(run.wrote, "{name}");
        }
    }

    #[test]
    fn the_bar_moves_with_the_measured_time_alone() {
        let mut run = a_run(2);
        run.scene_at = 2;
        run.phase = "assentando";
        assert_eq!(run.measured_s(), 40.0, "preparing: it stands still");
        let left = run.left_s().unwrap();
        // This scene and the rest: each its 20 s, what it asks to settle and 5 s more.
        let rest: f64 = run.route.as_ref().unwrap().scenes[2..].iter().map(|s| s.duration_s + s.settle_s + 5.0).sum();
        assert!((left - rest).abs() < 1.0, "{left} {rest}");
        run.phase = "medindo";
        run.phase_since = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
        assert!((run.measured_s() - 45.0).abs() < 0.5);
        run.phase_since = Instant::now().checked_sub(Duration::from_secs(50)).unwrap();
        assert_eq!(run.measured_s(), 60.0, "never past the scene");
        // The time left never goes up, and the wall clock moves on while nothing is measured.
        run.phase = "assentando";
        run.phase_since = Instant::now();
        run.left_shown.set(None);
        let first = run.left_s().unwrap();
        run.phase_since = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
        let again = run.left_s().unwrap();
        assert!(again <= first, "{again} {first}");
        assert!(run.left_s().unwrap() >= run.route.as_ref().unwrap().scenes[2..].iter().map(|s| s.duration_s).sum::<f64>() - 1.0);
        run.wall_start = Instant::now().checked_sub(Duration::from_secs(90)).unwrap();
        assert!((run.elapsed_s() - 90.0).abs() < 0.5);
        run.phase = "fim";
        assert_eq!(run.measured_s(), 40.0, "cancelled: what was measured");
        assert_eq!(run.left_s(), None);
    }

    #[test]
    fn the_version_file_is_read_as_it_is() {
        assert_eq!(version_of("\u{feff}favela-0.7.0-1\r\nbenchmark=1\r\ncommit=bfe3362abc\r\n"), ("favela-0.7.0-1".into(), Some("bfe3362abc".into())));
        assert_eq!(version_of("favela-x\ncommit=nao"), ("favela-x".into(), None));
        assert_eq!(version_of(""), (String::new(), None));
        assert_eq!((figure(None, 1), figure(Some(f64::NAN), 1), figure(Some(41.25), 1)), ("null".into(), "null".into(), "41.2".into()));
    }

    #[test]
    fn the_frames_file_names_the_side_only_while_a_switch_is_alternated() {
        let route = route::parse(product::embedded(product::LONG).unwrap()).unwrap();
        let plain = head_of_frames(&route, 9, None);
        assert!(plain.ends_with(",desenhos,tentativa") && !plain.contains("alterna"));
        let asked = |text: &str| Alternates::asked(text, Some("42"), None, 9, &route);
        let with = head_of_frames(&route, 9, Some(&asked("LARP_BUILD_READS_DIRECT").unwrap()));
        assert!(with.contains("; alterna=LARP_BUILD_READS_DIRECT; valor_a=0; valor_b=1; semente=42; bloco_us=2500000; assenta_us=500000\n"), "{with}");
        assert_eq!(with.lines().count(), 2);
        let short = Alternates::asked("LARP_BUILD_READS_DIRECT", Some("42"), Some("1000/300"), 9, &route).unwrap();
        assert!(short.head().ends_with("; semente=42; bloco_us=1000000; assenta_us=300000"), "{}", short.head());
        // (The columns before stay where they were, for the readers there are.)
        let columns = with.lines().nth(1).unwrap();
        assert!(columns.starts_with(plain.lines().nth(1).unwrap()));
        assert!(columns.contains(",tentativa,ab_bloco,ab_lado,ab_valor,ab_assenta,ab_leituras,") && columns.ends_with(",envio_fim_us") && !columns.contains(' '));
        // Presented under B in block 3, and recorded under A in the one before.
        let frame = rec::Frame {
            number: 77,
            ab: alternate::Mark { block: 3, side: 1, value: true, settling: false, reads: 5120, seen: 2, twins: [4, 90, 0] },
            ..rec::Frame::default()
        };
        let work = rec::Work { card_us: [23_100, 40], span_us: 24_000, lists: 61, blocks: [2, 2], opened_us: 100, closed_us: 19_000, sent_us: 20_500 };
        let side_of = |block: u32| u8::from(block == 3);
        let row = alternated_fields(&frame, Some(work), side_of);
        assert_eq!(row, ",3,B,1,0,5120,2,4,90,0,77,23100,40,24000,61,2,A,100,19000,20500");
        assert_eq!(row.matches(',').count(), columns.matches(',').count() - plain.lines().nth(1).unwrap().matches(',').count());
        // A turn in the middle of its recording: neither side's.
        let row = alternated_fields(&frame, Some(rec::Work { blocks: [2, 3], ..work }), side_of);
        assert!(row.contains(",61,0,M,100,"), "{row}");
        assert_eq!(alternated_fields(&rec::Frame::default(), None, side_of), ",0,,0,0,0,0,0,0,0,0,0,0,0,0,0,,0,0,0");
    }

    /// Each scene of a route its own switches: said so in the file's head, and refused where the
    /// route has no such scene or the same twice.
    #[test]
    fn a_scene_alternates_its_own_switches() {
        let route = route::parse(product::embedded(product::LONG).unwrap()).unwrap();
        let [first, second, third] = [0, 1, 2].map(|at| route.scenes[at].id.clone());
        let text = format!("{first}=LARP_BUILD_READS_DIRECT+LARP_TAKEN_GAP, {second}=LARP_BORROW_COPIES:0/0");
        let some = Alternates::asked(&text, None, None, 9, &route).unwrap();
        assert_eq!((some.seed, some.for_all()), (9, None));
        assert_eq!(some.plan_of(&first).unwrap().text(), "LARP_BUILD_READS_DIRECT+LARP_TAKEN_GAP:0/1");
        assert_eq!(some.plan_of(&second).unwrap().values, [false, false]);
        assert_eq!(some.plan_of(&third), None);
        let said = format!("; alterna_cenas={first}=LARP_BUILD_READS_DIRECT+LARP_TAKEN_GAP:0/1,{second}=LARP_BORROW_COPIES:0/0; semente=9; ");
        assert!(some.head().starts_with(&said), "{}", some.head());
        // (What it says of itself is what it is asked with.)
        assert_eq!(Alternates::asked(&some.text(), None, None, 9, &route).unwrap().text(), some.text());
        for (wrong, seed, pace) in [
            (format!("{first}-x=LARP_BORROW_COPIES"), None, None),
            (format!("{first}=LARP_BORROW_COPIES,{first}=LARP_TAKEN_GAP"), None, None),
            ("LARP_D16".to_owned(), None, None),
            ("LARP_BORROW_COPIES".to_owned(), Some("1.5"), None),
            ("LARP_BORROW_COPIES".to_owned(), None, Some("1000")),
            // (No folder of programs is given to this process.)
            ("LARP_SHADER_TWIN".to_owned(), None, None),
        ] {
            assert!(Alternates::asked(&wrong, seed, pace, 9, &route).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_run_without_a_data_copy_refuses_and_says_why() {
        // (The test process has no LARP_DATA_DIR; the output goes to a folder of its own.)
        if std::env::var_os("LARP_DATA_DIR").is_some() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("larp-bench-test-{}", std::process::id()));
        let mut run = Run::new(PathBuf::from("nowhere.json"));
        if std::env::var_os("LARP_BENCH_OUT").is_none() {
            // Nothing given to write in: refused, and nothing written (no
            // folder of the working directory).
            assert!(!run.may_write);
            assert_eq!(run.go(), FAILED);
            assert!(run.why.contains("LARP_DATA_DIR"), "{}", run.why);
            run.write_results(state_of(FAILED));
            run.status(true);
            assert!(!run.cancelled());
        }
        let mut run = Run::new(PathBuf::from("nowhere.json"));
        run.out = dir.clone();
        run.may_write = true;
        assert_eq!(run.go(), FAILED);
        assert!(run.why.contains("LARP_DATA_DIR"), "{}", run.why);
        run.write_results(state_of(FAILED));
        let text = std::fs::read_to_string(dir.join("resultado.json")).unwrap();
        let v = larp_gpu::achievements::json::parse(&text).expect("JSON");
        assert_eq!(v.get("estado").and_then(|s| s.as_str()), Some("falhou"));
        assert_eq!(v.get("codigo_saida").and_then(|c| c.as_f64()), Some(f64::from(FAILED)));
        assert_eq!(v.get("versao").and_then(|c| c.as_f64()), Some(2.0));
        assert_eq!(v.get("motivo_codigo").and_then(|c| c.as_str()), Some("dados"));
        for key in ["rodada", "rota_sha256", "motor", "painel", "imagem", "ajustes", "sistema", "cache", "validade", "cenas", "total"] {
            assert!(v.get(key).is_some(), "{key}");
        }
        // The file beside it is its fingerprint.
        assert_eq!(std::fs::read_to_string(dir.join("resultado.sha256")).unwrap(), sha::hex(text.as_bytes()));
        let _ = std::fs::remove_dir_all(dir);
    }
}
