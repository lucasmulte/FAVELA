//! The benchmark's camera: a script camera of the title's, made and moved
//! by the title's own script commands ([`crate::natives::BENCH_NATIVES`])
//! on the mods' second executor ([`crate::mods_script`]), where a script of
//! the title's is on the thread and may own what it makes. Nothing here is
//! proven in FAVELA yet: every step is said in the log, and what the title
//! renders is read back ([`Check`]) before a frame of a scene counts.
//!
//! The way (our own code; ideas and the order of the calls only, credited):
//! ScriptHook VI's free camera (modpapi/scripthook-vi, GPL-3.0,
//! `trainer.hpp` `StepFreecam`: `CREATE_CAMERA` of `default_scripted_camera`
//! only on a tick whose script may own things, then `SET_CAM_ACTIVE`,
//! `RENDER_SCRIPT_CAMS`, and each tick `SET_CAM_COORD` / `SET_CAM_ROT` /
//! `SET_CAM_FOV`); Kerosene (ACDevkit/Kerosene, MIT, `src/freecam.cpp`: the
//! second camera type tried, the check that it renders within 2 m, the
//! streaming's focus each tick, telling degrees from radians by the gameplay
//! camera looking at the player); VISE (letilav0/VISE, MIT,
//! `docs/re-deep/cam-hud-streaming-1.0.2.1.md`: rotations in radians, the
//! field of view in degrees within 1..130, the trailing flag cells, the
//! handle a 32-bit number, the load scene's real stop).
//!
//! When no script camera renders, the fallback ("jogador"): the hidden
//! player, held still, is put along the path each frame with its own
//! function (as a teleport puts it), and the gameplay camera follows it;
//! its direction is then not the route's. Said in the result. The fallback
//! is carried out by the mods' own executor ([`outside_step`], from
//! `mods_engine::carry_out`, where a teleport is), not by the script
//! executor: it comes even when no script thread runs the camera's job.
//!
//! The runner watches the job ([`decide`]): no tick of the script executor
//! in 5 s, a gap of 2 s, the job gone from its queue, or no script camera
//! within `LARP_BENCH_CAMERA_S` (20 s) hands the route to the fallback at
//! once; no fallback moving the player 5 s later ends the run (code 44), as
//! does a script camera made before the fallback that no script let go and
//! still renders (the image would be it, frozen). These times count only
//! while the title runs in front ([`JobClock`]). The fallback is taken only
//! from `Starting`, under the lock the job's own move to `Live` takes, and
//! whichever executor hands the job over renames a live state to the
//! fallback's: the fallback never runs under the script camera's name.
//!
//! An anchored scene ([`super::anchor`]) holds the player at one place on
//! whichever executor ticks the job ([`Job::hold_anchor`]); the fallback then
//! keeps it there instead of flying it along the path.
//!
//! (The 14/12 A5 run: the job was dropped unrun after 10 s and every scene
//! waited its most settling time for a camera that never came.)

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use super::anchor::{self, Anchor, Reached};
use super::route::{self, Density, Focus, Pose, Resolved};
use crate::mods_engine::invoke;
use crate::mods_script::{self, Tick};

/// `joaat("default_scripted_camera")`, what the title's scripts pass to
/// `CREATE_CAMERA` (202 times in 80 programs), then the fly camera's.
pub const CAMERA_TYPES: [u32; 2] = [0x0192_86A9, 0xFFE1_773D];
/// The commands without which there is no script camera.
const NEEDED: [&str; 10] = [
    "CREATE_CAMERA",
    "SET_CAM_ACTIVE",
    "RENDER_SCRIPT_CAMS",
    "SET_CAM_COORD",
    "SET_CAM_ROT",
    "SET_CAM_FOV",
    "DOES_CAM_EXIST",
    "IS_CAM_RENDERING",
    "GET_FINAL_RENDERED_CAM_COORD",
    "SET_FOCUS_POS_AND_VEL",
];
/// How long a script that may own things is waited for.
const OWNER_WAIT_MS: u128 = 10_000;
/// How long a new camera may take to render before the next type is tried.
const RENDER_WAIT_MS: u128 = 1_500;
/// How often what renders is read back.
const CHECK_EVERY_MS: u128 = 500;
/// How far the rendered camera may be from where it was asked to be:
/// 2 m, and what it moves in a tenth of a second (the rendered frame is a
/// frame or two behind the ask).
const NEAR_M: f32 = 2.0;
const LAG_S: f32 = 0.1;
/// The same for a camera that stands still all through its path: it has no lag, and an anchored
/// scene's stands at the player's eyes, where the gameplay camera may well be within [`NEAR_M`]
/// (a small room): that one must not pass for it.
const NEAR_STILL_M: f32 = 0.3;
/// How many times a camera that was lost is made again in a scene.
const MOST_REMAKES: u32 = 3;
/// Read-backs in a row of a camera that stands but does not render, before it is made again.
const DARK_CHECKS: u32 = 3;
/// In the player's benchmark: a cut farther than this has the camera made again at its new
/// place, this long after it (the title's scripts for the place it left have let go by then).
const FAR_CUT_M: f32 = 50.0;
const FAR_CUT_AFTER: Duration = Duration::from_secs(2);
/// In the player's benchmark: how long each try of the script camera lasts.
pub const PRODUCT_DEADLINE: Duration = Duration::from_secs(60);
/// The fallback moves the player at most this often (once a frame or so).
const GLIDE_EVERY_MS: u128 = 15;
/// The heading of an anchored player is asked of the title this many times at most.
const MOST_TURNS: u32 = 20;
/// The ground's collision is asked for this often at the camera.
const COLLISION_EVERY_MS: u128 = 250;
/// The load scene's sphere (only with `LARP_BENCH_LOAD_SCENE=1`).
const LOAD_RADIUS_M: f32 = 150.0;

/// How the camera stands, for the runner and the result.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Not made yet.
    Starting,
    /// A script camera renders (handle, type).
    Live(u32, u32),
    /// No script camera: the fallback moves the player.
    Glide(String),
    /// Neither: why.
    Failed(String),
    Stopped,
}

/// The last read-back of what renders.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Check {
    pub exists: bool,
    pub rendering: bool,
    pub asked: [f32; 3],
    pub rendered: [f32; 3],
    pub distance_m: f32,
    pub ok: bool,
}

/// What the runner asks of the camera and the camera says back.
pub struct Shared {
    // Asked.
    /// A new scene's path: resolved on the title's thread at the next tick.
    pub cut: Option<route::Camera>,
    /// When the path's clock started (`None`: held at its first key).
    pub t0: Option<Instant>,
    pub density: Density,
    pub rain: Option<f32>,
    pub radar: Option<bool>,
    pub hide_player: bool,
    /// Where the player is held, if the scene says.
    pub anchor: Option<Anchor>,
    pub stop: bool,
    // Said.
    pub state: State,
    pub keys: Vec<Resolved>,
    pub focus: Focus,
    /// Whether the keys of the last cut are resolved, and how many height
    /// readings found no map.
    pub ready: bool,
    pub blind: usize,
    pub check: Option<(Instant, Check)>,
    /// Checks in the scene: done, failed in a row, failed, the largest distance.
    pub checks: u32,
    pub fails_in_row: u32,
    pub fails: u32,
    pub worst_m: f32,
    pub radians: bool,
    pub units_from: &'static str,
    pub owner: u32,
    /// Times the camera was made again: in this scene, and in all.
    pub remakes: u32,
    pub remade: u32,
    pub load_scene: Option<bool>,
    pub notes: Vec<String>,
    // The job's life (what the runner watches).
    /// When [`start`] was called.
    pub started: Option<Instant>,
    /// The job's ticks (by either executor) and when the last one began.
    pub ticks: u64,
    pub last_tick: Option<Instant>,
    /// Who ticks the job: the script executor or the mods' own.
    pub driver: &'static str,
    /// Since when the fallback is the mods' executor's.
    pub outside_since: Option<Instant>,
    /// The fallback's moves of the player, its refusals (in a vehicle, not
    /// build 1.0.2.1's), and when it last moved it.
    pub glide_moves: u64,
    pub glide_refused: u64,
    pub last_glide_ok: Option<Instant>,
    /// A script camera made before the fallback took over that no script
    /// let go yet and may still render (the image would be it, frozen, not
    /// the gameplay camera following the player): the run ends on it.
    pub unreleased: Option<u32>,
    /// What the title last said of the anchored player, and how many times it
    /// was put back in its place.
    pub reached: Option<(Instant, Reached)>,
    pub replaced: u64,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    cut: None,
    t0: None,
    density: Density { vehicles: None, random_vehicles: None, parked: None, peds: None, scenario_peds: None },
    rain: None,
    radar: None,
    hide_player: true,
    anchor: None,
    stop: false,
    state: State::Starting,
    keys: Vec::new(),
    focus: Focus::Camera,
    ready: false,
    blind: 0,
    check: None,
    checks: 0,
    fails_in_row: 0,
    fails: 0,
    worst_m: 0.0,
    radians: true,
    units_from: "VISE (radianos)",
    owner: 0,
    remakes: 0,
    remade: 0,
    load_scene: None,
    notes: Vec::new(),
    started: None,
    ticks: 0,
    last_tick: None,
    driver: "nenhum",
    outside_since: None,
    glide_moves: 0,
    glide_refused: 0,
    last_glide_ok: None,
    unreleased: None,
    reached: None,
    replaced: 0,
});

/// The camera's job: ticked by the script executor until the fallback is
/// the mods' executor's ([`OUTSIDE`]), then by that one.
static JOB: Mutex<Option<Job>> = Mutex::new(None);
/// The fallback is carried out by the mods' executor ([`outside_step`]).
static OUTSIDE: AtomicBool = AtomicBool::new(false);
/// The script executor's job's name.
pub const JOB_NAME: &str = "bench_camera";

/// The job, if no one else ticks it now.
fn try_job() -> Option<MutexGuard<'static, Option<Job>>> {
    match JOB.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Whether the mods' executor must come by for the fallback.
pub fn outside_wanted() -> bool {
    OUTSIDE.load(Ordering::Relaxed)
}

/// The fallback handed to the mods' executor (the script executor's job
/// lets its camera go and ends at its next tick).
fn go_outside(s: &mut Shared) {
    if !OUTSIDE.swap(true, Ordering::AcqRel) {
        s.outside_since = Some(Instant::now());
        note(s, "the fallback is carried out by the mods' executor (the title's task queue), not by the script executor".into());
    }
}

/// The runner gives up on the script camera: the fallback, now, with why.
/// Only from `Starting`, under the same lock the job's [`Job::verify`]
/// takes: a camera that went live since the runner looked keeps the route
/// (the fallback is never carried out under the script camera's name).
/// Whether the fallback was taken.
pub fn force_glide(why: &str) -> bool {
    let mut s = shared();
    if !matches!(s.state, State::Starting) {
        let line = format!("{why}: not taken, the camera is {:?} now", s.state);
        note(&mut s, line);
        return false;
    }
    s.state = State::Glide(why.to_owned());
    note(&mut s, format!("{why}: the fallback moves the hidden player along the path (the gameplay camera follows it)"));
    go_outside(&mut s);
    true
}

/// The runner gives up on the camera and on the fallback.
pub fn force_fail(why: &str) {
    let mut s = shared();
    if !matches!(s.state, State::Stopped) {
        s.state = State::Failed(why.to_owned());
        note(&mut s, format!("{why}: no camera"));
    }
}

/// Whether the script executor still holds the camera's job.
pub fn job_waits() -> bool {
    mods_script::waits(JOB_NAME)
}

/// The state's kind, for [`decide`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Starting,
    Live,
    Glide,
    Over,
}

impl Kind {
    pub fn of(state: &State) -> Kind {
        match state {
            State::Starting => Kind::Starting,
            State::Live(..) => Kind::Live,
            State::Glide(_) => Kind::Glide,
            State::Failed(_) | State::Stopped => Kind::Over,
        }
    }
}

/// What the runner sees of the camera's job, each look.
#[derive(Debug, Clone)]
pub struct Watch {
    pub kind: Kind,
    /// The fallback may be taken (`LARP_BENCH_RESERVA` not 0).
    pub fallback: bool,
    /// The fallback is the mods' executor's, for this long.
    pub outside_for: Option<Duration>,
    /// Since [`start`].
    pub since_start: Duration,
    /// The script camera is waited for this long at most (once a run).
    pub deadline: Duration,
    pub ticks: u64,
    pub since_tick: Option<Duration>,
    /// The job is out of the script executor's queue (and not ticking) for this long.
    pub gone_for: Option<Duration>,
    /// How old the fallback's last move of the player is.
    pub glide_age: Option<Duration>,
    /// A script camera made before the fallback that no script let go and
    /// still renders ([`Shared::unreleased`]).
    pub stuck_cam: Option<u32>,
}

/// What the runner does about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Fine,
    /// The fallback now (why).
    Glide(String),
    /// No camera and no fallback: the run ends (why).
    Fail(String),
}

/// No tick of the script executor in this long after [`start`]: it is not
/// coming.
pub const FIRST_TICK_WAIT: Duration = Duration::from_secs(5);
/// A gap between ticks this long: the script executor stopped.
pub const TICK_GAP: Duration = Duration::from_secs(2);
/// The job out of the queue for this long: gone (it is out for a moment
/// while the executor runs it).
pub const GONE_FOR: Duration = Duration::from_millis(300);
/// The fallback must have moved the player within this long.
pub const GLIDE_PROOF: Duration = Duration::from_secs(5);
/// The script camera's deadline unless `LARP_BENCH_CAMERA_S` says.
pub const DEADLINE: Duration = Duration::from_secs(20);

/// The title presented no frame in this long: it does not run (a hitch).
pub const PRESENT_GAP: Duration = Duration::from_millis(500);

/// Whether the title runs in front now, for [`JobClock`]: the window ours
/// and not minimised, no pause or menu, not ending, and a frame presented
/// within [`PRESENT_GAP`] (`None`: not known, taken as presented).
pub fn running(ours_in_front: bool, minimized: bool, paused: bool, ending: bool, since_present: Option<Duration>) -> bool {
    ours_in_front && !minimized && !paused && !ending && since_present.is_none_or(|d| d < PRESENT_GAP)
}

/// The runner's clock of the camera's job: it runs only while the title
/// runs in front ([`running`]), so an alt-tab, a pause or menu, or a hitch
/// of the title is no stop of an executor. The durations of a [`Watch`] are
/// read on it, each from the runner's look at which what it times last
/// changed (a look every 100 ms or so).
#[derive(Debug, Default)]
pub struct JobClock {
    active: Duration,
    last_look: Option<Instant>,
    start: Option<(Instant, Duration)>,
    tick: Option<(u64, Duration)>,
    glide: Option<(u64, Duration)>,
    outside: Option<(Instant, Duration)>,
    gone: Option<((), Duration)>,
}

impl JobClock {
    /// A look at `now`; `running`: whether the title runs in front now (the
    /// time since the last look counts only then).
    pub fn look(&mut self, now: Instant, running: bool) {
        if running && let Some(last) = self.last_look {
            self.active += now.saturating_duration_since(last);
        }
        self.last_look = Some(now);
    }

    /// The time counted so far.
    pub fn active(&self) -> Duration {
        self.active
    }

    /// The time counted since `key` was first seen as it is (`None`: none).
    fn since<K: PartialEq + Copy>(slot: &mut Option<(K, Duration)>, key: Option<K>, active: Duration) -> Option<Duration> {
        let Some(key) = key else {
            *slot = None;
            return None;
        };
        match slot {
            Some((k, at)) if *k == key => Some(active.saturating_sub(*at)),
            _ => {
                *slot = Some((key, active));
                Some(Duration::ZERO)
            }
        }
    }

    /// Since the job was started ([`Shared::started`]).
    pub fn since_start(&mut self, started: Option<Instant>) -> Duration {
        Self::since(&mut self.start, started, self.active).unwrap_or_default()
    }

    /// Since the job's tick count last changed (`None`: no tick yet).
    pub fn since_tick(&mut self, ticks: u64) -> Option<Duration> {
        Self::since(&mut self.tick, (ticks > 0).then_some(ticks), self.active)
    }

    /// Since the fallback last moved the player (`None`: never).
    pub fn glide_age(&mut self, moves: u64) -> Option<Duration> {
        Self::since(&mut self.glide, (moves > 0).then_some(moves), self.active)
    }

    /// Since the fallback is the mods' executor's (`None`: it is not).
    pub fn outside_for(&mut self, since: Option<Instant>) -> Option<Duration> {
        Self::since(&mut self.outside, since, self.active)
    }

    /// Since the job is seen out of the script executor's queue (`None`: it is not).
    pub fn gone_for(&mut self, gone: bool) -> Option<Duration> {
        Self::since(&mut self.gone, gone.then_some(()), self.active)
    }
}

fn secs(d: Duration) -> String {
    format!("{:.1} s", d.as_secs_f64())
}

/// The runner's decision on the camera's job (pure: tested).
pub fn decide(w: &Watch) -> Step {
    match w.kind {
        Kind::Over => Step::Fine,
        Kind::Live => {
            let stopped = w.gone_for.is_some_and(|g| g >= GONE_FOR) || w.since_tick.is_some_and(|t| t >= TICK_GAP);
            if w.outside_for.is_none() && stopped {
                Step::Fail(format!(
                    "o executor de scripts parou com a camera de script viva ({} passadas, a ultima ha {})",
                    w.ticks,
                    w.since_tick.map_or("nunca".into(), secs)
                ))
            } else {
                Step::Fine
            }
        }
        Kind::Glide => match w.outside_for {
            Some(f) if f >= GLIDE_PROOF && w.glide_age.is_none_or(|a| a >= GLIDE_PROOF) => Step::Fail(match w.glide_age {
                None => format!("a reserva nao moveu o jogador em {} (jogador em veiculo, ou a fila dos mods sem passada)", secs(f)),
                Some(a) => format!("a reserva parou de mover o jogador ha {}", secs(a)),
            }),
            // (The image would be that camera, frozen: not the fallback's.)
            Some(f) if f >= GLIDE_PROOF && w.stuck_cam.is_some() => Step::Fail(format!(
                "a camera de script {:#x} feita antes da reserva ainda renderiza ha {}: nenhum script a soltou (a imagem nao seria a da reserva)",
                w.stuck_cam.unwrap_or(0),
                secs(f)
            )),
            _ => Step::Fine,
        },
        Kind::Starting => {
            let why = if w.gone_for.is_some_and(|g| g >= GONE_FOR) {
                Some(format!("o job da camera saiu do executor de scripts ({} passadas)", w.ticks))
            } else if w.ticks == 0 && w.since_start >= FIRST_TICK_WAIT {
                Some(format!("nenhuma passada do executor de scripts em {}", secs(w.since_start)))
            } else if let Some(t) = w.since_tick.filter(|t| *t >= TICK_GAP) {
                Some(format!("o executor de scripts parou ha {} ({} passadas)", secs(t), w.ticks))
            } else if w.since_start >= w.deadline {
                Some(format!("nenhuma camera de script renderizou em {} ({} passadas)", secs(w.deadline), w.ticks))
            } else {
                None
            };
            match why {
                None => Step::Fine,
                Some(why) if w.fallback => Step::Glide(why),
                Some(why) => Step::Fail(format!("{why}; sem reserva (LARP_BENCH_RESERVA=0)")),
            }
        }
    }
}

/// A phase handed to the fallback: the camera to let go, if one was made.
fn to_glide(phase: Phase) -> (Phase, Option<u32>) {
    match phase {
        Phase::Verify(cam, _) | Phase::Live(cam) => (Phase::Glide, Some(cam)),
        Phase::Done => (Phase::Done, None),
        _ => (Phase::Glide, None),
    }
}

/// The shared state.
pub fn shared() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The pose now of the path the runner gave.
pub fn pose_now(s: &Shared) -> Option<Pose> {
    if s.keys.is_empty() {
        return None;
    }
    let t = s.t0.map_or(0.0, |t0| t0.elapsed().as_secs_f64());
    Some(route::pose_at(&s.keys, t))
}

fn note(s: &mut Shared, line: String) {
    tracing::info!(target: "larp_gpu::host", "bench: camera: {line}");
    if s.notes.len() < 64 {
        s.notes.push(line);
    }
}

/// How rotations are given to the title: `LARP_BENCH_ROT=graus` /
/// `radianos`, else learnt from the gameplay camera (VISE's radians when it
/// cannot tell).
fn units_asked() -> Option<bool> {
    match std::env::var("LARP_BENCH_ROT").ok()?.trim() {
        "graus" | "degrees" => Some(false),
        "radianos" | "radians" => Some(true),
        _ => None,
    }
}

fn load_scene_asked() -> bool {
    std::env::var("LARP_BENCH_LOAD_SCENE").is_ok_and(|v| v.trim() == "1")
}

/// The way rotation `rot` (pitch, roll, heading; `degrees` or radians)
/// looks.
fn forward(rot: [f32; 3], degrees: bool) -> [f32; 3] {
    let k = if degrees { std::f32::consts::PI / 180.0 } else { 1.0 };
    let (yaw, pitch) = (rot[2] * k, rot[0] * k);
    [-yaw.sin() * pitch.cos(), yaw.cos() * pitch.cos(), pitch.sin()]
}

/// Whether the gameplay camera at `cam`, turned `rot`, looking at `target`
/// says its rotations are radians (`Some(true)`), degrees, or cannot tell.
pub fn units_vote(cam: [f32; 3], rot: [f32; 3], target: [f32; 3]) -> Option<bool> {
    let d = [target[0] - cam[0], target[1] - cam[1], target[2] + 0.4 - cam[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if !(0.5..200.0).contains(&len) {
        return None;
    }
    let d = d.map(|c| c / len);
    let dot = |f: [f32; 3]| f[0] * d[0] + f[1] * d[1] + f[2] * d[2];
    let (deg, rad) = (dot(forward(rot, true)), dot(forward(rot, false)));
    if (deg - rad).abs() < 0.4 {
        return None;
    }
    if rad > 0.8 && rad > deg {
        Some(true)
    } else if deg > 0.8 && deg > rad {
        Some(false)
    } else {
        None
    }
}

/// How far from where it was asked to be a camera of path `keys`, moving at `speed`, may render.
fn allowed_m(keys: &[Resolved], speed: f32) -> f32 {
    let still = keys.first().is_some_and(|first| keys.iter().all(|k| k.pos == first.pos));
    if still { NEAR_STILL_M } else { NEAR_M + speed * LAG_S }
}

fn cells([x, y, z]: [f32; 3]) -> [u64; 2] {
    [u64::from(x.to_bits()) | u64::from(y.to_bits()) << 32, u64::from(z.to_bits())]
}

fn vector(c: &[u64]) -> [f32; 3] {
    [f32::from_bits(c[0] as u32), f32::from_bits((c[0] >> 32) as u32), f32::from_bits(c[1] as u32)]
}

fn float(f: f32) -> u64 {
    u64::from(f.to_bits())
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// A heading in degrees as the title's entities take it: radians, -π..π.
fn radians_of(degrees: f32) -> f32 {
    ((degrees + 180.0).rem_euclid(360.0) - 180.0).to_radians()
}

/// What the title says of the player now, and of the camera that rendered.
///
/// # Safety
/// On a thread of the title's, in one of the two executors.
unsafe fn read_player(base: usize) -> Reached {
    let pos = crate::mods_engine::player_position();
    // SAFETY: the caller's promise; each command takes these cells and only reads.
    unsafe {
        let one = |name: &str, args: &[u64]| crate::natives::handler(name).and_then(|_| invoke(base, name, args).ok());
        let me = crate::mods_engine::bench_player_ref().ok();
        let of_me = |name: &str| me.and_then(|m| one(name, &m)).map(|r| r[0] as u32);
        let interior = of_me("GET_INTERIOR_FROM_ENTITY").map(|i| i as i32);
        let inside = interior.and_then(|i| one("IS_VALID_INTERIOR", &[u64::from(i as u32)])).map(|r| r[0] as u8 != 0);
        let interior_ready = interior
            .filter(|_| inside == Some(true))
            .and_then(|i| one("IS_INTERIOR_READY", &[u64::from(i as u32)]))
            .map(|r| r[0] as u8 != 0);
        Reached {
            pos,
            heading: of_me("GET_ENTITY_HEADING").map(|h| f32::from_bits(h).to_degrees().rem_euclid(360.0)).filter(|h| h.is_finite()),
            in_vehicle: crate::mods_engine::bench_player_in_vehicle(),
            // (From half a metre over the player's place: under a roof, the floor.)
            ground: pos.and_then(|[x, y, z]| crate::mods_engine::bench_ground_under([x, y, z + 0.5])),
            interior,
            inside,
            interior_ready,
            room: of_me("GET_ROOM_KEY_FROM_ENTITY"),
            camera: one("GET_FINAL_RENDERED_CAM_COORD", &[]).map(|c| vector(&c)),
            camera_rot: one("GET_FINAL_RENDERED_CAM_ROT", &[2]).map(|c| vector(&c)),
        }
    }
}

/// Whether the player is held at the scene's anchor now, as the title says;
/// else why not (`Ok` for a scene without one).
pub fn anchored(s: &Shared, stale: Duration) -> Result<(), String> {
    let Some(a) = &s.anchor else { return Ok(()) };
    match &s.reached {
        Some((at, r)) if at.elapsed() < stale => anchor::verdict(a, r, matches!(s.state, State::Glide(_))),
        Some(_) => Err("o titulo parou de dizer onde o personagem esta".into()),
        None => Err("o titulo ainda nao disse onde o personagem esta".into()),
    }
}

/// What a camera job keeps between its ticks.
struct Job {
    phase: Phase,
    began: Instant,
    kind: usize,
    votes: (u32, u32),
    probes: u32,
    units_known: bool,
    last_check: Instant,
    last_glide: Instant,
    last_collision: Instant,
    last_load: Instant,
    player_hidden: bool,
    radar_set: Option<bool>,
    loading: bool,
    fallback_allowed: bool,
    stop_since: Option<Instant>,
    /// A camera made before the fallback was handed over: let go by the
    /// script executor's next tick that may own it.
    release: Option<u32>,
    /// The anchor held now, when it was last held, asked its collision and read.
    anchor: Option<Anchor>,
    last_hold: Option<Instant>,
    last_ground: Option<Instant>,
    last_read: Option<Instant>,
    turns: u32,
    /// The last cut was a far one, then: the camera is to be made again.
    far_cut: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Start,
    /// A camera made at this moment, waiting to render.
    Verify(u32, Instant),
    Live(u32),
    Glide,
    Done,
}

/// Starts the camera's job on the script executor. `fallback`: the player
/// is moved when no script camera renders. `game_view`: the route asks for
/// the gameplay camera behind the anchored player (`"vista": "jogo"`).
pub fn start(base: usize, fallback: bool, game_view: bool) -> Result<(), String> {
    let found = crate::natives::bench_handlers(base);
    let missing: Vec<&str> = NEEDED.iter().copied().filter(|n| !found.contains_key(n)).collect();
    let now = Instant::now();
    let mut job = Job {
        phase: Phase::Start,
        began: now,
        kind: 0,
        votes: (0, 0),
        probes: 0,
        units_known: false,
        last_check: now,
        last_glide: now,
        last_collision: now,
        last_load: now,
        player_hidden: false,
        radar_set: None,
        loading: false,
        fallback_allowed: fallback,
        stop_since: None,
        release: None,
        anchor: None,
        last_hold: None,
        last_ground: None,
        last_read: None,
        turns: 0,
        far_cut: None,
    };
    let executor = mods_script::ready();
    let mut outside = false;
    {
        let mut s = shared();
        s.started = Some(now);
        s.ticks = 0;
        s.last_tick = None;
        if let Some(radians) = units_asked() {
            s.radians = radians;
            s.units_from = "LARP_BENCH_ROT";
            job.units_known = true;
        }
        let why = if game_view {
            Some((true, "vista de jogo pedida pela rota".to_owned()))
        } else if std::env::var("LARP_BENCH_MODO").is_ok_and(|m| m.trim() == "jogador") {
            Some((true, "LARP_BENCH_MODO=jogador".to_owned()))
        } else if !missing.is_empty() {
            Some((false, format!("script commands not found in this copy: {}", missing.join(", "))))
        } else if !executor {
            Some((false, "the script executor is not there (LARP_MODS_SCRIPT=0, or another build)".to_owned()))
        } else {
            None
        };
        if let Some((asked, why)) = why {
            if asked || fallback {
                note(&mut s, format!("{why}: no script camera, the hidden player is moved along the path (or held at its anchor)"));
                job.phase = Phase::Glide;
                s.state = State::Glide(why);
                go_outside(&mut s);
                outside = true;
            } else {
                note(&mut s, format!("{why}: no camera"));
                s.state = State::Failed(why.clone());
                return Err(why);
            }
        }
    }
    *JOB.lock().unwrap_or_else(|e| e.into_inner()) = Some(job);
    if outside {
        return Ok(());
    }
    // SAFETY: a job of the script executor runs on its thread (`Tick`).
    let Err(e) = mods_script::post(JOB_NAME, Box::new(|t| unsafe { executor_tick(t) })) else { return Ok(()) };
    let why = format!("the script executor refused the camera's job ({e})");
    let mut s = shared();
    if fallback {
        note(&mut s, format!("{why}: no script camera, the hidden player is moved along the path"));
        s.state = State::Glide(why);
        go_outside(&mut s);
        drop(s);
        if let Some(job) = JOB.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            job.phase = Phase::Glide;
        }
        Ok(())
    } else {
        note(&mut s, format!("{why}: no camera"));
        s.state = State::Failed(why.clone());
        Err(why)
    }
}

/// The script camera tried anew after it failed (the player's benchmark, whose route has no
/// fallback): the job starts over, and is given to the script executor again if it dropped it.
/// A camera it had is let go as the next is made.
pub fn again() -> Result<(), String> {
    {
        let mut g = JOB.lock().unwrap_or_else(|e| e.into_inner());
        let job = g.as_mut().ok_or("no camera job was started")?;
        if let Phase::Verify(cam, _) | Phase::Live(cam) = job.phase {
            job.release = Some(cam);
        }
        (job.phase, job.kind, job.began, job.far_cut) = (Phase::Start, 0, Instant::now(), None);
        job.player_hidden = false;
    }
    {
        let mut s = shared();
        s.state = State::Starting;
        s.started = Some(Instant::now());
        (s.ticks, s.last_tick, s.check, s.remakes) = (0, None, None, 0);
        note(&mut s, "the script camera is tried again".into());
    }
    if !job_waits() {
        // SAFETY: a job of the script executor runs on its thread (`Tick`).
        mods_script::post(JOB_NAME, Box::new(|t| unsafe { executor_tick(t) })).map_err(str::to_owned)?;
    }
    Ok(())
}

/// The script executor's tick of the camera's job: true once it is over
/// (the fallback handed to the mods' executor, or stopped).
///
/// # Safety
/// On a [`Tick`]'s thread.
unsafe fn executor_tick(t: &Tick) -> bool {
    // (Ticked by the mods' executor now: tried again at the next tick.)
    let Some(mut g) = try_job() else { return false };
    let Some(job) = g.as_mut() else { return true };
    if OUTSIDE.load(Ordering::Acquire) {
        // (Whichever executor comes first takes the camera made, if any.)
        job.take_over();
        // SAFETY: the caller's promise.
        return unsafe { job.hand_over(t.base) };
    }
    // SAFETY: the caller's promise.
    unsafe { job.tick(t.base, false) }
}

/// The mods' executor's tick of the fallback (from `mods_engine::carry_out`,
/// on the title's thread where a teleport is carried out). Nothing unless
/// the fallback was handed over.
///
/// # Safety
/// On a thread of the title's, in the mods' executor.
pub unsafe fn outside_step(base: usize) {
    if !OUTSIDE.load(Ordering::Acquire) || base == 0 {
        return;
    }
    let Some(mut g) = try_job() else { return };
    let Some(job) = g.as_mut() else {
        OUTSIDE.store(false, Ordering::Release);
        return;
    };
    job.take_over();
    // SAFETY: the caller's promise.
    if unsafe { job.tick(base, true) } {
        OUTSIDE.store(false, Ordering::Release);
    }
}

impl Job {
    /// The phase handed to the fallback; a camera made is kept to be let go
    /// by the script executor ([`Job::hand_over`]).
    fn take_over(&mut self) {
        let (phase, cam) = to_glide(self.phase);
        self.phase = phase;
        let mut s = shared();
        if cam.is_some() {
            self.release = cam;
            s.unreleased = cam;
        }
        // (Never the fallback under the script camera's name: a camera that
        // went live as the fallback was handed over is let go, and said.)
        if phase == Phase::Glide && matches!(s.state, State::Starting | State::Live(..)) {
            let why = format!("handed to the fallback while the camera was {:?}", s.state);
            note(&mut s, format!("{why}: the fallback's name, not the script camera's"));
            s.state = State::Glide(why);
        }
    }

    /// The script executor's last ticks once the fallback is the mods'
    /// executor's: a camera it made is let go (on a tick whose script may own
    /// it, within 2 s); true once done.
    ///
    /// # Safety
    /// On a [`Tick`]'s thread.
    unsafe fn hand_over(&mut self, base: usize) -> bool {
        let Some(cam) = self.release else { return true };
        // SAFETY: the caller's promise; a camera is let go by a script that may own it.
        unsafe {
            if mods_script::owner(base) != 0 {
                let _ = invoke(base, "RENDER_SCRIPT_CAMS", &[0, 0, 0, 1, 0, 0]);
                let _ = invoke(base, "DESTROY_CAM", &[u64::from(cam), 0]);
                self.release = None;
                let mut s = shared();
                if s.unreleased == Some(cam) {
                    s.unreleased = None;
                }
                note(&mut s, format!("{cam:#x} let go for the fallback"));
                return true;
            }
        }
        let since = shared().outside_since.map_or(Duration::ZERO, |t| t.elapsed());
        if since < Duration::from_secs(2) {
            return false;
        }
        self.release = None;
        // (`Shared::unreleased` stays: the fallback's ticks see whether it still renders.)
        note(&mut shared(), format!("{cam:#x} not let go: no script that may own it came by in 2 s"));
        true
    }

    /// One tick (`outside`: by the mods' executor, the fallback only): true
    /// once the job is over.
    ///
    /// # Safety
    /// On a [`Tick`]'s thread, or (`outside`) a thread of the title's in the
    /// mods' executor.
    unsafe fn tick(&mut self, base: usize, outside: bool) -> bool {
        {
            let mut s = shared();
            s.ticks += 1;
            s.last_tick = Some(Instant::now());
            s.driver = if outside { "executor dos mods (fila 4 do titulo)" } else { "executor de scripts" };
        }
        // A new path: its heights from the title's map (on this thread).
        let cut = shared().cut.take();
        if let Some(camera) = cut {
            // SAFETY: on the title's script thread.
            let (keys, blind) = route::resolve(&camera, &mut |x, y| unsafe { crate::mods_engine::bench_ground_height(x, y) });
            let mut s = shared();
            let far = match (s.keys.first(), keys.first()) {
                (Some(was), Some(is)) => distance(was.pos, is.pos) > FAR_CUT_M,
                _ => false,
            };
            self.far_cut = (far && larp_gpu::bench::product()).then(Instant::now);
            s.remakes = 0;
            s.focus = camera.focus;
            s.keys = keys;
            s.blind = blind;
            s.ready = true;
            s.check = None;
            s.checks = 0;
            s.fails = 0;
            s.fails_in_row = 0;
            s.worst_m = 0.0;
            if blind > 0 {
                let line = format!("{blind} height reading(s) of the new path found no height map (counted from 0)");
                note(&mut s, line);
            }
            if let Some(k) = s.keys.first().copied() {
                let line = format!("path cut to ({:.1}, {:.1}, {:.1}), {} key(s)", k.pos[0], k.pos[1], k.pos[2], s.keys.len());
                note(&mut s, line);
            }
            drop(s);
            self.loading = false;
            if load_scene_asked() && !outside {
                // SAFETY: as the caller says.
                unsafe { self.start_load_scene(base) };
            }
        }
        let (stop, pose, density, rain, radar, hide, focus) = {
            let s = shared();
            (s.stop, pose_now(&s), s.density, s.rain, s.radar, s.hide_player, s.focus)
        };
        if stop {
            // SAFETY: as the caller says.
            return unsafe { self.stop(base, outside) };
        }
        let now = Instant::now();
        // SAFETY: as the caller says.
        let held = unsafe { self.hold_anchor(base, now) };
        // SAFETY: as the caller says, for every command below (each takes these cells).
        unsafe {
            if !outside && self.phase != Phase::Done && self.phase != Phase::Glide && !self.units_known {
                self.learn_units(base);
            }
            match self.phase {
                // (Made once the units are known, or after the probes: VISE's radians.)
                Phase::Start if self.units_known || self.probes >= 120 => self.make(base, pose),
                Phase::Start => {}
                Phase::Verify(cam, made) => {
                    self.place(cam, pose);
                    self.verify(base, cam, made, pose);
                }
                Phase::Live(cam) => {
                    self.place(cam, pose);
                    self.world(pose, density, rain, focus, now, true);
                    if self.far_cut.is_some_and(|t| t.elapsed() >= FAR_CUT_AFTER) && mods_script::owner(base) != 0 {
                        self.far_cut = None;
                        self.remake(base, cam, "a far cut: made again at its new place");
                    } else if now.duration_since(self.last_check).as_millis() >= CHECK_EVERY_MS {
                        self.last_check = now;
                        self.check(cam, pose);
                    }
                }
                Phase::Glide => {
                    if self.anchor.is_some() {
                        // (The gameplay camera stands behind the player held at its anchor.)
                        if let Some((ok, at)) = held {
                            let mut s = shared();
                            let asked = self.anchor.as_ref().map_or([f32::NAN; 3], |a| a.player);
                            let rendered = at.unwrap_or([f32::NAN; 3]);
                            s.check = Some((now, Check { exists: ok, rendering: ok, asked, rendered, distance_m: distance(asked, rendered), ok }));
                            if ok {
                                s.glide_moves += 1;
                                s.last_glide_ok = Some(now);
                            } else {
                                s.glide_refused += 1;
                            }
                        }
                    } else if let Some(p) = pose
                        && now.duration_since(self.last_glide).as_millis() >= GLIDE_EVERY_MS
                    {
                        self.last_glide = now;
                        let moved = crate::mods_engine::bench_glide_player(p.pos);
                        let mut s = shared();
                        s.check = Some((now, Check { exists: moved, rendering: moved, asked: p.pos, rendered: p.pos, distance_m: 0.0, ok: moved }));
                        if moved {
                            s.glide_moves += 1;
                            s.last_glide_ok = Some(now);
                            if s.glide_moves == 1 {
                                let line = format!("the fallback moved the player to ({:.1}, {:.1}, {:.1}) ({})", p.pos[0], p.pos[1], p.pos[2], s.driver);
                                note(&mut s, line);
                            }
                        } else {
                            s.glide_refused += 1;
                            if s.glide_refused <= 3 || s.glide_refused % 500 == 0 {
                                let line = format!("the fallback could not move the player ({} time(s): in a vehicle, or not build 1.0.2.1's)", s.glide_refused);
                                note(&mut s, line);
                            }
                        }
                    }
                    // (The streaming's focus is the player here: not asked of the title.)
                    self.world(pose, density, rain, Focus::Camera, now, false);
                    // A camera made before the fallback, not let go yet: read only
                    // (no script owns it here); once it no longer renders, the
                    // gameplay camera is what the title shows.
                    let unreleased = shared().unreleased;
                    if let Some(cam) = unreleased
                        && now.duration_since(self.last_check).as_millis() >= CHECK_EVERY_MS
                    {
                        self.last_check = now;
                        let c = self.read_back(cam, None);
                        if !c.rendering {
                            let mut s = shared();
                            if s.unreleased == Some(cam) {
                                s.unreleased = None;
                                note(&mut s, format!("{cam:#x} (not let go) no longer renders (exists {}): the gameplay camera shows", c.exists));
                            }
                        }
                    }
                }
                Phase::Done => {}
            }
            // (The fallback's player is hidden too, as the module and
            // `LARP_BENCH_MODO` say: it is moved along the camera's path.)
            if hide != self.player_hidden
                && matches!(self.phase, Phase::Live(_) | Phase::Glide)
                && let Ok(me) = crate::mods_engine::bench_player_ref()
            {
                let _ = invoke(base, "SET_ENTITY_VISIBLE", &[me[0], me[1], u64::from(!hide)]);
                crate::mods_engine::bench_hold_player(hide);
                self.player_hidden = hide;
                note(&mut shared(), format!("the player {}", if hide { "hidden and held still" } else { "shown" }));
            }
            if !outside
                && radar != self.radar_set
                && let Some(show) = radar
                && mods_script::owner(base) != 0
                && invoke(base, "_SET_SHOW_MINIMAP_OVERRIDE", &[u64::from(show)]).is_ok()
            {
                self.radar_set = radar;
                note(&mut shared(), format!("radar override {show} (unproven native 0xA1EA197B49682366)"));
            }
            if !outside && self.loading && now.duration_since(self.last_load).as_millis() >= CHECK_EVERY_MS / 2 {
                self.last_load = now;
                self.poll_load_scene(base);
            }
        }
        false
    }

    /// The player held at the scene's anchor: put there when it is off, held
    /// still, the ground's collision asked for, turned as asked; and twice a
    /// second what the title says of it, for the runner. `None` when nothing
    /// was done this tick; else whether the player is held, and where it is.
    ///
    /// # Safety
    /// As [`Job::tick`].
    unsafe fn hold_anchor(&mut self, base: usize, now: Instant) -> Option<(bool, Option<[f32; 3]>)> {
        {
            let s = shared();
            if s.anchor != self.anchor {
                self.anchor = s.anchor.clone();
                (self.last_hold, self.last_ground, self.last_read, self.turns) = (None, None, None, 0);
            }
        }
        let a = self.anchor.clone()?;
        let due = |last: Option<Instant>, every: u128| last.is_none_or(|t| now.duration_since(t).as_millis() >= every);
        if self.phase == Phase::Done || !due(self.last_hold, GLIDE_EVERY_MS) {
            return None;
        }
        self.last_hold = Some(now);
        let at = crate::mods_engine::player_position();
        let off = at.map_or(f32::INFINITY, |p| distance(p, a.player));
        // SAFETY: as the caller says; each deed checks the player itself.
        unsafe {
            let on_foot = crate::mods_engine::bench_player_in_vehicle() == Some(false);
            let held = if !on_foot {
                false
            } else if !off.is_finite() || off > a.tolerance_m * 0.5 {
                let moved = crate::mods_engine::bench_glide_player(a.player);
                if moved {
                    let mut s = shared();
                    s.replaced += 1;
                    if s.replaced == 1 {
                        let line = format!("the player is put at its anchor ({:.1}, {:.1}, {:.1})", a.player[0], a.player[1], a.player[2]);
                        note(&mut s, line);
                    }
                }
                moved
            } else {
                crate::mods_engine::bench_hold_player(true).is_some()
            };
            if due(self.last_ground, COLLISION_EVERY_MS) {
                self.last_ground = Some(now);
                crate::mods_engine::bench_request_collision(a.player);
            }
            if due(self.last_read, CHECK_EVERY_MS) {
                self.last_read = Some(now);
                let r = read_player(base);
                if on_foot
                    && let (Some(want), Some(is)) = (a.heading, r.heading)
                    && anchor::turn(is, want) > anchor::HEADING_WITHIN * 0.5
                    && self.turns < MOST_TURNS
                    && let Ok(me) = crate::mods_engine::bench_player_ref()
                {
                    self.turns += 1;
                    let _ = invoke(base, "SET_ENTITY_HEADING", &[me[0], me[1], float(radians_of(want))]);
                }
                shared().reached = Some((now, r));
            }
            Some((held, crate::mods_engine::player_position()))
        }
    }

    /// Learns degrees or radians from the gameplay camera looking at the
    /// player (a few ticks; VISE's radians when it cannot tell).
    unsafe fn learn_units(&mut self, base: usize) {
        self.probes += 1;
        let me = crate::mods_engine::player_position();
        // SAFETY: the caller's promise; each command takes these cells.
        let vote = unsafe {
            let gameplay = crate::natives::handler("IS_GAMEPLAY_CAM_RENDERING").is_some()
                && invoke(base, "IS_GAMEPLAY_CAM_RENDERING", &[]).is_ok_and(|r| r[0] as u8 != 0);
            match me {
                Some(me) if gameplay => {
                    let cam = invoke(base, "GET_GAMEPLAY_CAM_COORD", &[]).ok().map(|c| vector(&c));
                    let rot = invoke(base, "GET_GAMEPLAY_CAM_ROT", &[2]).ok().map(|c| vector(&c));
                    cam.zip(rot).and_then(|(c, r)| units_vote(c, r, me))
                }
                _ => None,
            }
        };
        match vote {
            Some(true) => self.votes.0 += 1,
            Some(false) => self.votes.1 += 1,
            None => {}
        }
        let (rad, deg) = self.votes;
        let decided = if rad >= 6 && rad > deg * 4 {
            Some(true)
        } else if deg >= 6 && deg > rad * 4 {
            Some(false)
        } else {
            None
        };
        if decided.is_some() || self.probes >= 120 {
            self.units_known = true;
            let mut s = shared();
            if let Some(radians) = decided {
                s.radians = radians;
                s.units_from = "aprendido da camera de jogo";
            }
            let line = format!(
                "rotations given in {} ({}; votes radians {rad}, degrees {deg})",
                if s.radians { "radians" } else { "degrees" },
                s.units_from
            );
            note(&mut s, line);
        }
    }

    fn rot_cells(rot_deg: [f32; 3]) -> [u64; 2] {
        let radians = shared().radians;
        cells(if radians { rot_deg.map(f32::to_radians) } else { rot_deg })
    }

    /// Makes a script camera of the next type, on a tick whose script may own it.
    unsafe fn make(&mut self, base: usize, pose: Option<Pose>) {
        let Some(pose) = pose else { return };
        // SAFETY: the caller's promise.
        unsafe {
            if crate::natives::handler("IS_PLAYER_SWITCH_IN_PROGRESS").is_some()
                && invoke(base, "IS_PLAYER_SWITCH_IN_PROGRESS", &[]).is_ok_and(|r| r[0] as u8 != 0)
            {
                return;
            }
            let owner = mods_script::owner(base);
            let product = larp_gpu::bench::product();
            if owner == 0 {
                let wait = if product { PRODUCT_DEADLINE.as_millis() } else { OWNER_WAIT_MS };
                if self.began.elapsed().as_millis() > wait {
                    self.give_up("no script that may own a camera came by in 10 s");
                }
                return;
            }
            // (One the job had before it was started over, [`again`].)
            if let Some(old) = self.release.take() {
                let _ = invoke(base, "RENDER_SCRIPT_CAMS", &[0, 0, 0, 1, 0, 0]);
                let _ = invoke(base, "DESTROY_CAM", &[u64::from(old), 0]);
            }
            // (The player's benchmark has the same types tried to the end of its time: a place
            // still loading may refuse the first ones.)
            if product && self.kind >= CAMERA_TYPES.len() && self.began.elapsed() < PRODUCT_DEADLINE {
                self.kind = 0;
            }
            let Some(&kind) = CAMERA_TYPES.get(self.kind) else {
                self.give_up("no camera type rendered");
                return;
            };
            let cam = invoke(base, "CREATE_CAMERA", &[u64::from(kind), 1]).map(|r| r[0] as u32).unwrap_or(0);
            let exists = cam != 0 && invoke(base, "DOES_CAM_EXIST", &[u64::from(cam)]).is_ok_and(|r| r[0] as u8 != 0);
            {
                let mut s = shared();
                s.owner = owner;
                note(&mut s, format!("CREATE_CAMERA({kind:#010x}) under script owner {owner} gave {cam:#x} (exists: {exists})"));
            }
            if !exists {
                self.kind += 1;
                return;
            }
            self.place(cam, Some(pose));
            let _ = invoke(base, "SET_CAM_ACTIVE", &[u64::from(cam), 1]);
            let _ = invoke(base, "RENDER_SCRIPT_CAMS", &[1, 0, 0, 1, 0, 0]);
            self.phase = Phase::Verify(cam, Instant::now());
        }
    }

    /// A new camera renders (within the wait), or the next type is tried.
    unsafe fn verify(&mut self, base: usize, cam: u32, made: Instant, pose: Option<Pose>) {
        let waited = made.elapsed().as_millis();
        if waited < 400 {
            return;
        }
        // SAFETY: the caller's promise.
        let c = unsafe { self.read_back(cam, pose) };
        if c.ok {
            let mut s = shared();
            // (`Live` too: a camera lost and made again.)
            if OUTSIDE.load(Ordering::Acquire) || !matches!(s.state, State::Starting | State::Live(..)) {
                // (The runner handed the route to the fallback since this
                // tick began: the camera is let go at the next tick.)
                let line = format!("{cam:#x} rendered after the fallback was taken ({:?}): let go, not live", s.state);
                note(&mut s, line);
                return;
            }
            s.state = State::Live(cam, CAMERA_TYPES[self.kind]);
            s.check = Some((Instant::now(), c));
            note(
                &mut s,
                format!(
                    "{cam:#x} renders: asked ({:.1}, {:.1}, {:.1}), rendered ({:.1}, {:.1}, {:.1}), {:.2} m, IS_CAM_RENDERING {}",
                    c.asked[0], c.asked[1], c.asked[2], c.rendered[0], c.rendered[1], c.rendered[2], c.distance_m, c.rendering
                ),
            );
            self.phase = Phase::Live(cam);
            self.player_hidden = false;
        // SAFETY: the caller's promise.
        } else if waited > RENDER_WAIT_MS && unsafe { mods_script::owner(base) } != 0 {
            // SAFETY: the caller's promise; a camera is let go by a script that may own it.
            unsafe {
                let _ = invoke(base, "RENDER_SCRIPT_CAMS", &[0, 0, 0, 1, 0, 0]);
                let _ = invoke(base, "DESTROY_CAM", &[u64::from(cam), 0]);
            }
            note(
                &mut shared(),
                format!("{cam:#x} did not render in {RENDER_WAIT_MS} ms (exists {}, rendering {}, {:.1} m off); destroyed", c.exists, c.rendering, c.distance_m),
            );
            self.kind += 1;
            self.phase = Phase::Start;
        }
    }

    /// The camera at `pose`.
    unsafe fn place(&mut self, cam: u32, pose: Option<Pose>) {
        let Some(p) = pose else { return };
        let pos = cells(p.pos);
        let rot = Self::rot_cells(p.rot_deg);
        let base = crate::mods_engine::base();
        // SAFETY: the caller's promise.
        unsafe {
            let _ = invoke(base, "SET_CAM_COORD", &[u64::from(cam), pos[0], pos[1], 0]);
            let _ = invoke(base, "SET_CAM_ROT", &[u64::from(cam), rot[0], rot[1], 2, 0]);
            let _ = invoke(base, "SET_CAM_FOV", &[u64::from(cam), float(p.fov.clamp(1.0, 130.0))]);
        }
    }

    /// The world around the camera: the streaming's focus, the ground's
    /// collision, the player under it (with "camera+jogador"), the
    /// densities and the rain of this frame.
    unsafe fn world(&mut self, pose: Option<Pose>, density: Density, rain: Option<f32>, focus: Focus, now: Instant, set_focus: bool) {
        let base = crate::mods_engine::base();
        // SAFETY: the caller's promise.
        unsafe {
            if let Some(p) = pose {
                if set_focus {
                    let at = cells(p.pos);
                    let vel = cells(p.vel);
                    let _ = invoke(base, "SET_FOCUS_POS_AND_VEL", &[at[0], at[1], vel[0], vel[1]]);
                }
                if now.duration_since(self.last_collision).as_millis() >= COLLISION_EVERY_MS {
                    self.last_collision = now;
                    crate::mods_engine::bench_request_collision(p.pos);
                }
                if focus == Focus::CameraAndPlayer && now.duration_since(self.last_glide).as_millis() >= GLIDE_EVERY_MS {
                    self.last_glide = now;
                    // (Below the camera, out of its view.)
                    crate::mods_engine::bench_glide_player([p.pos[0], p.pos[1], p.pos[2] - 3.0]);
                }
            }
            for (name, value) in [
                ("SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME", density.vehicles),
                ("SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME", density.random_vehicles),
                ("SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME", density.parked),
                ("SET_PED_DENSITY_MULTIPLIER_THIS_FRAME", density.peds),
                ("SET_SCENARIO_PED_DENSITY_MULTIPLIER_THIS_FRAME", density.scenario_peds),
                ("SET_RAIN", rain),
            ] {
                if let Some(v) = value {
                    let _ = invoke(base, name, &[float(v)]);
                }
            }
        }
    }

    /// What renders, read back.
    unsafe fn read_back(&self, cam: u32, pose: Option<Pose>) -> Check {
        let base = crate::mods_engine::base();
        // SAFETY: the caller's promise.
        unsafe {
            let exists = invoke(base, "DOES_CAM_EXIST", &[u64::from(cam)]).is_ok_and(|r| r[0] as u8 != 0);
            let rendering = exists && invoke(base, "IS_CAM_RENDERING", &[u64::from(cam)]).is_ok_and(|r| r[0] as u8 != 0);
            let rendered = invoke(base, "GET_FINAL_RENDERED_CAM_COORD", &[]).map(|c| vector(&c)).unwrap_or([f32::NAN; 3]);
            let (asked, speed) = pose.map_or(([f32::NAN; 3], 0.0), |p| (p.pos, (p.vel[0].powi(2) + p.vel[1].powi(2) + p.vel[2].powi(2)).sqrt()));
            let distance_m = distance(asked, rendered);
            let near = distance_m.is_finite() && distance_m <= allowed_m(&shared().keys, speed);
            // (Where the rendered place was read, it decides; else the title's own word.)
            let ok = exists && if distance_m.is_finite() { near } else { rendering };
            Check { exists, rendering, asked, rendered, distance_m, ok }
        }
    }

    /// A read-back of a live camera, kept for the runner; a camera lost is
    /// made again (a few times).
    unsafe fn check(&mut self, cam: u32, pose: Option<Pose>) {
        // SAFETY: the caller's promise.
        let c = unsafe { self.read_back(cam, pose) };
        let mut s = shared();
        s.check = Some((Instant::now(), c));
        s.checks += 1;
        if c.distance_m.is_finite() {
            s.worst_m = s.worst_m.max(c.distance_m);
        }
        if c.ok {
            s.fails_in_row = 0;
        } else {
            s.fails += 1;
            s.fails_in_row += 1;
            if s.fails <= 5 || s.fails % 50 == 0 {
                let line = format!(
                    "check failed: exists {}, rendering {}, asked ({:.1}, {:.1}, {:.1}), rendered ({:.1}, {:.1}, {:.1}), {:.1} m",
                    c.exists, c.rendering, c.asked[0], c.asked[1], c.asked[2], c.rendered[0], c.rendered[1], c.rendered[2], c.distance_m
                );
                note(&mut s, line);
            }
        }
        if s.checks % 20 == 1 {
            tracing::info!(
                target: "larp_gpu::host",
                "bench: camera check {}: ok {}, rendering {}, {:.2} m off (worst {:.2} m, {} failed)",
                s.checks,
                c.ok,
                c.rendering,
                c.distance_m,
                s.worst_m,
                s.fails
            );
        }
        if !c.exists {
            if s.remakes < MOST_REMAKES {
                s.remakes += 1;
                s.remade += 1;
                let line = format!("camera {cam:#x} is gone (its script ended?); made again ({} of {MOST_REMAKES})", s.remakes);
                note(&mut s, line);
                drop(s);
                self.kind = 0;
                self.began = Instant::now();
                self.phase = Phase::Start;
            } else {
                drop(s);
                self.give_up("the camera was lost more than 3 times");
            }
        } else if !c.ok && !c.rendering && s.fails_in_row >= DARK_CHECKS && s.remakes < MOST_REMAKES {
            // The camera stands but the title shows another: a script of its own turned the
            // script cameras off (a scene 100 m away), and nothing turns them on again.
            drop(s);
            let base = crate::mods_engine::base();
            // SAFETY: the caller's promise.
            unsafe {
                if mods_script::owner(base) != 0 {
                    self.remake(base, cam, "it stands but no longer renders: made again");
                }
            }
        }
    }

    /// Camera `cam` let go and another made in its place from the next tick on.
    ///
    /// # Safety
    /// As [`Job::tick`], on a tick whose script may own what it makes.
    unsafe fn remake(&mut self, base: usize, cam: u32, why: &str) {
        // SAFETY: the caller's promise.
        unsafe {
            let _ = invoke(base, "RENDER_SCRIPT_CAMS", &[0, 0, 0, 1, 0, 0]);
            let _ = invoke(base, "DESTROY_CAM", &[u64::from(cam), 0]);
        }
        {
            let mut s = shared();
            s.remakes += 1;
            s.remade += 1;
            s.fails_in_row = 0;
            s.check = None;
            let line = format!("camera {cam:#x}: {why} ({} in this scene, {} in all)", s.remakes, s.remade);
            note(&mut s, line);
        }
        (self.kind, self.began, self.phase) = (0, Instant::now(), Phase::Start);
    }

    unsafe fn start_load_scene(&mut self, base: usize) {
        let Some(p) = pose_now(&shared()) else { return };
        // SAFETY: the caller's promise; it ties itself to the script that asks.
        unsafe {
            if mods_script::owner(base) == 0 || crate::natives::handler("NEW_LOAD_SCENE_START_SPHERE").is_none() {
                return;
            }
            let at = cells(p.pos);
            let started = invoke(base, "NEW_LOAD_SCENE_START_SPHERE", &[at[0], at[1], float(LOAD_RADIUS_M), 0]).is_ok_and(|r| r[0] as u8 != 0);
            self.loading = started;
            let mut s = shared();
            s.load_scene = Some(false);
            note(&mut s, format!("load scene asked at the cut: started {started} (unproven, LARP_BENCH_LOAD_SCENE=1)"));
        }
    }

    unsafe fn poll_load_scene(&mut self, base: usize) {
        // SAFETY: the caller's promise.
        unsafe {
            let loaded = invoke(base, "IS_LOAD_SCENE_LOADED", &[]).is_ok_and(|r| r[0] as u8 != 0);
            if loaded {
                let _ = invoke(base, "LOAD_SCENE_STOP", &[]);
                self.loading = false;
                let mut s = shared();
                s.load_scene = Some(true);
                note(&mut s, "load scene: loaded, stopped".into());
            }
        }
    }

    /// No script camera: the fallback, or nothing.
    fn give_up(&mut self, why: &str) {
        let mut s = shared();
        if OUTSIDE.load(Ordering::Acquire) {
            // (The fallback is already taken, with its own why.)
            self.phase = Phase::Glide;
            note(&mut s, format!("{why} (the fallback was already taken)"));
            return;
        }
        if self.fallback_allowed {
            s.state = State::Glide(why.to_owned());
            self.phase = Phase::Glide;
            note(&mut s, format!("{why}: the fallback moves the hidden player along the path (the gameplay camera follows it; unproven)"));
            go_outside(&mut s);
        } else {
            s.state = State::Failed(why.to_owned());
            self.phase = Phase::Done;
            note(&mut s, format!("{why}: no camera"));
        }
    }

    /// The camera let go (on a tick whose script may own it), the focus
    /// cleared: true once done (or after 2 s of trying).
    unsafe fn stop(&mut self, base: usize, outside: bool) -> bool {
        // SAFETY: the caller's promise.
        unsafe {
            let cam = match self.phase {
                Phase::Live(c) | Phase::Verify(c, _) if !outside => Some(c),
                _ => None,
            };
            // (Asked only on the script executor, with a camera to let go.)
            let owner = cam.is_some() && mods_script::owner(base) != 0;
            let since = *self.stop_since.get_or_insert_with(Instant::now);
            if cam.is_some() && !owner && since.elapsed().as_secs() < 2 {
                return false;
            }
            if let Some(cam) = cam.filter(|_| owner) {
                let _ = invoke(base, "RENDER_SCRIPT_CAMS", &[0, 0, 0, 1, 0, 0]);
                let _ = invoke(base, "DESTROY_CAM", &[u64::from(cam), 0]);
            }
            if !outside && crate::natives::handler("CLEAR_FOCUS").is_some() {
                let _ = invoke(base, "CLEAR_FOCUS", &[]);
            }
            if !outside && self.loading {
                let _ = invoke(base, "LOAD_SCENE_STOP", &[]);
            }
        }
        let mut s = shared();
        s.state = State::Stopped;
        note(&mut s, "stopped".into());
        self.phase = Phase::Done;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_units_are_told_by_where_the_gameplay_camera_looks() {
        // The camera 4 m south of the player, looking north and a little down.
        let cam = [0.0, -4.0, 1.5];
        let me = [0.0, 0.0, 0.5];
        let pitch = -0.1f32;
        assert_eq!(units_vote(cam, [pitch, 0.0, 0.0], me), None, "heading 0 looks north either way");
        // The player 4 m away at heading 120° (south-west): 2.094 as radians, 120 as degrees.
        let me_sw = [-3.464, -6.0, 1.1];
        assert_eq!(units_vote(cam, [0.0, 0.0, 120f32.to_radians()], me_sw), Some(true));
        assert_eq!(units_vote(cam, [0.0, 0.0, 120.0], me_sw), Some(false));
        assert_eq!(units_vote(cam, [0.0, 0.0, 0.0], [0.0, -4.0, 1.1]), None, "too close to tell");
    }

    fn watch(kind: Kind, since_start_s: f64) -> Watch {
        Watch {
            kind,
            fallback: true,
            outside_for: None,
            since_start: Duration::from_secs_f64(since_start_s),
            deadline: DEADLINE,
            ticks: 0,
            since_tick: None,
            gone_for: None,
            glide_age: None,
            stuck_cam: None,
        }
    }

    fn ticking(mut w: Watch, ticks: u64, since_tick_s: f64) -> Watch {
        w.ticks = ticks;
        w.since_tick = Some(Duration::from_secs_f64(since_tick_s));
        w
    }

    #[test]
    fn the_a5_run_goes_to_the_fallback_in_5_s_not_40_min() {
        // (The A5 run: the job never ticked, 42 875 returns left alone.)
        assert_eq!(decide(&watch(Kind::Starting, 4.9)), Step::Fine);
        let step = decide(&watch(Kind::Starting, 5.0));
        assert!(matches!(&step, Step::Glide(why) if why.contains("nenhuma passada")), "{step:?}");
        // Without the fallback: the run ends, saying why.
        let mut w = watch(Kind::Starting, 5.0);
        w.fallback = false;
        assert!(matches!(decide(&w), Step::Fail(why) if why.contains("nenhuma passada") && why.contains("RESERVA=0")));
    }

    #[test]
    fn a_job_dropped_by_the_executor_goes_to_the_fallback() {
        let mut w = ticking(watch(Kind::Starting, 1.0), 3, 0.1);
        w.gone_for = Some(Duration::from_millis(200));
        assert_eq!(decide(&w), Step::Fine, "out of the queue for a moment: the executor runs it");
        w.gone_for = Some(GONE_FOR);
        assert!(matches!(decide(&w), Step::Glide(why) if why.contains("saiu do executor")));
    }

    #[test]
    fn an_executor_that_stops_or_never_gives_a_camera_goes_to_the_fallback() {
        assert_eq!(decide(&ticking(watch(Kind::Starting, 12.0), 900, 1.9)), Step::Fine);
        assert!(matches!(decide(&ticking(watch(Kind::Starting, 12.0), 900, 2.0)), Step::Glide(why) if why.contains("parou")));
        // Ticking all along, no script camera by the deadline (owner, units, two types tried).
        assert_eq!(decide(&ticking(watch(Kind::Starting, 19.9), 4000, 0.01)), Step::Fine);
        assert!(matches!(decide(&ticking(watch(Kind::Starting, 20.0), 4000, 0.01)), Step::Glide(why) if why.contains("20.0 s")));
        let mut w = ticking(watch(Kind::Starting, 8.0), 4000, 0.01);
        w.deadline = Duration::from_secs(8);
        assert!(matches!(decide(&w), Step::Glide(_)), "LARP_BENCH_CAMERA_S");
    }

    #[test]
    fn a_live_camera_whose_executor_stops_ends_the_run() {
        assert_eq!(decide(&ticking(watch(Kind::Live, 300.0), 50_000, 0.01)), Step::Fine);
        assert!(matches!(decide(&ticking(watch(Kind::Live, 300.0), 50_000, 2.5)), Step::Fail(why) if why.contains("camera de script viva")));
        let mut w = ticking(watch(Kind::Live, 300.0), 50_000, 0.5);
        w.gone_for = Some(Duration::from_secs(1));
        assert!(matches!(decide(&w), Step::Fail(_)));
    }

    #[test]
    fn a_fallback_that_moves_no_player_ends_the_run_in_5_s() {
        let mut w = watch(Kind::Glide, 30.0);
        w.outside_for = Some(Duration::from_secs(4));
        assert_eq!(decide(&w), Step::Fine, "its first moves may take a moment");
        w.outside_for = Some(GLIDE_PROOF);
        assert!(matches!(decide(&w), Step::Fail(why) if why.contains("nao moveu")));
        w.glide_age = Some(Duration::from_millis(20));
        assert_eq!(decide(&w), Step::Fine);
        // Mid-run: the player in a vehicle, or the mods' executor gone quiet.
        w.outside_for = Some(Duration::from_secs(120));
        w.glide_age = Some(Duration::from_secs(5));
        assert!(matches!(decide(&w), Step::Fail(why) if why.contains("parou de mover")));
        // (The script executor's ticks say nothing of the fallback.)
        let w = ticking(w, 10, 60.0);
        assert!(matches!(decide(&w), Step::Fail(_)));
    }

    #[test]
    fn a_script_camera_left_rendering_under_the_fallback_ends_the_run() {
        let mut w = watch(Kind::Glide, 30.0);
        w.glide_age = Some(Duration::from_millis(20));
        w.stuck_cam = Some(0x77);
        w.outside_for = Some(Duration::from_secs(4));
        assert_eq!(decide(&w), Step::Fine, "the script executor has 2 s to let it go");
        w.outside_for = Some(GLIDE_PROOF);
        assert!(matches!(decide(&w), Step::Fail(why) if why.contains("0x77") && why.contains("nenhum script")));
        w.stuck_cam = None;
        assert_eq!(decide(&w), Step::Fine);
    }

    #[test]
    fn the_job_clock_stands_still_while_the_title_does_not_run_in_front() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let mut c = JobClock::default();
        c.look(at(0), true);
        assert_eq!(c.since_start(Some(t)), Duration::ZERO);
        assert_eq!(c.since_tick(0), None, "no tick yet");
        assert_eq!(c.since_tick(7), Some(Duration::ZERO));
        c.look(at(1000), true);
        assert_eq!(c.since_tick(7), Some(Duration::from_millis(1000)));
        // A pause, an alt-tab or a hitch of 30 s: not counted.
        c.look(at(31_000), false);
        assert_eq!(c.since_tick(7), Some(Duration::from_millis(1000)));
        c.look(at(31_500), true);
        assert_eq!(c.since_tick(7), Some(Duration::from_millis(1500)));
        assert_eq!(c.since_start(Some(t)), Duration::from_millis(1500));
        // A new tick: from naught again.
        assert_eq!(c.since_tick(8), Some(Duration::ZERO));
        assert_eq!(c.gone_for(false), None);
        assert_eq!(c.gone_for(true), Some(Duration::ZERO));
        c.look(at(31_800), true);
        assert_eq!(c.gone_for(true), Some(Duration::from_millis(300)));
        assert_eq!(c.gone_for(false), None);
        assert_eq!(c.gone_for(true), Some(Duration::ZERO), "gone again: timed afresh");
        assert_eq!(c.outside_for(None), None);
        assert_eq!(c.glide_age(0), None);
        // What stands still: behind, minimised, paused, ending, no frame for 0.5 s.
        assert!(running(true, false, false, false, Some(Duration::from_millis(16))));
        assert!(running(true, false, false, false, None), "not known: taken as presented");
        assert!(!running(false, false, false, false, None));
        assert!(!running(true, true, false, false, None));
        assert!(!running(true, false, true, false, None));
        assert!(!running(true, false, false, true, None));
        assert!(!running(true, false, false, false, Some(PRESENT_GAP)));
    }

    #[test]
    fn the_fallback_is_not_taken_over_a_camera_gone_live() {
        // (The runner saw `Starting`; the job made the camera live meanwhile.)
        let mut s = shared();
        let (state, notes) = (s.state.clone(), s.notes.len());
        s.state = State::Live(0x99, CAMERA_TYPES[0]);
        drop(s);
        assert!(!force_glide("prazo"));
        assert!(!outside_wanted(), "the fallback is not handed over");
        assert_eq!(shared().state, State::Live(0x99, CAMERA_TYPES[0]));
        // Handed over all the same (the job went live inside its tick, after
        // its look at the hand-over): renamed the fallback's, the camera kept
        // to be let go and watched until it no longer renders.
        let now = Instant::now();
        let mut job = Job {
            phase: Phase::Live(0x99),
            began: now,
            kind: 0,
            votes: (0, 0),
            probes: 0,
            units_known: true,
            last_check: now,
            last_glide: now,
            last_collision: now,
            last_load: now,
            player_hidden: false,
            radar_set: None,
            loading: false,
            fallback_allowed: true,
            stop_since: None,
            release: None,
            anchor: None,
            last_hold: None,
            last_ground: None,
            last_read: None,
            turns: 0,
            far_cut: None,
        };
        job.take_over();
        assert_eq!(job.phase, Phase::Glide);
        assert_eq!(job.release, Some(0x99));
        assert!(matches!(&shared().state, State::Glide(why) if why.contains("Live")));
        assert_eq!(shared().unreleased, Some(0x99));
        let mut s = shared();
        s.state = state;
        s.unreleased = None;
        s.notes.truncate(notes);
    }

    #[test]
    fn an_ended_camera_is_left_to_its_state() {
        assert_eq!(decide(&watch(Kind::Over, 999.0)), Step::Fine);
        assert_eq!(Kind::of(&State::Failed("x".into())), Kind::Over);
        assert_eq!(Kind::of(&State::Stopped), Kind::Over);
        assert_eq!(Kind::of(&State::Glide("x".into())), Kind::Glide);
        assert_eq!(Kind::of(&State::Live(1, 2)), Kind::Live);
        assert_eq!(Kind::of(&State::Starting), Kind::Starting);
    }

    #[test]
    fn a_phase_handed_to_the_fallback_lets_its_camera_go() {
        let t = Instant::now();
        assert_eq!(to_glide(Phase::Start), (Phase::Glide, None));
        assert_eq!(to_glide(Phase::Verify(0x55, t)), (Phase::Glide, Some(0x55)));
        assert_eq!(to_glide(Phase::Live(0x66)), (Phase::Glide, Some(0x66)));
        assert_eq!(to_glide(Phase::Glide), (Phase::Glide, None));
        assert_eq!(to_glide(Phase::Done), (Phase::Done, None), "a stopped job stays stopped");
    }

    #[test]
    fn the_gameplay_camera_near_the_player_does_not_pass_for_a_still_camera() {
        let key = |t: f64, x: f32| Resolved { t, pos: [x, 0.0, 67.3], heading: 0.0, pitch: 0.0, fov: 60.0 };
        let still = allowed_m(&[key(0.0, 5.0), key(30.0, 5.0)], 0.0);
        // (A gameplay camera pushed by a wall to 1.2 m behind the eyes.)
        assert!(still < 1.2 && still > 0.1, "{still}");
        // A moving one keeps the room its lag needs, at its ends too.
        assert_eq!(allowed_m(&[key(0.0, 5.0), key(30.0, 50.0)], 0.0), NEAR_M);
        assert!((allowed_m(&[key(0.0, 5.0), key(30.0, 50.0)], 10.0) - 3.0).abs() < 1e-5);
        assert_eq!(allowed_m(&[], 0.0), NEAR_M);
    }

    #[test]
    fn headings_go_to_the_title_in_radians() {
        use std::f32::consts::PI;
        assert!((radians_of(90.0) - PI / 2.0).abs() < 1e-5);
        assert!((radians_of(270.0) + PI / 2.0).abs() < 1e-5);
        assert!((radians_of(360.0)).abs() < 1e-5);
        assert!((radians_of(331.2) - (-28.8f32).to_radians()).abs() < 1e-4);
    }

    #[test]
    fn vectors_go_into_cells_as_the_title_takes_them() {
        let c = cells([1.0, -2.0, 3.5]);
        assert_eq!(vector(&c), [1.0, -2.0, 3.5]);
        assert_eq!(c[1] >> 32, 0);
        assert!(distance([0.0, 0.0, 0.0], [3.0, 4.0, 0.0]) - 5.0 < 1e-6);
    }
}
