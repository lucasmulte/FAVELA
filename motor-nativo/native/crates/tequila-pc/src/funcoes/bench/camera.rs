//! The benchmark's camera: this engine's own scene camera (`scene/camera.rs`, a script camera of
//! the title's made by the title's own code) flown along the route's path from the title's script
//! tick. What the title renders is read back ([`Check`]) before a frame of a scene counts.
//!
//! The runner watches the ticks ([`decide`]): none in 5 s, a gap of 2 s, or no camera within the
//! deadline ends the run (code 44) and says why. These times count only while the title runs in
//! front ([`JobClock`]). There is no fallback here (the other engine moves the hidden player with
//! the gameplay camera behind it when the title gives it no camera); what [`decide`] knows of one
//! stays, for its words are the result's.
//!
//! An anchored scene ([`super::anchor`]) holds the player at one place meanwhile.
//!
//! Taken over from the FAVELA engine that translates the title (`larp-hle`, `bench/camera.rs`,
//! GPL-3.0-or-later). What the title is asked is behind [`Titulo`] (`scene/ferramenta.rs`).

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::anchor::{self, Anchor, Reached};
use super::route::{self, Density, Focus, Pose, Resolved};

/// The camera's kind, as the result says it (`joaat("default_scripted_camera")`).
pub const CAMERA_TYPE: u32 = 0x0192_86A9;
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
/// In the player's benchmark: how long each try of the script camera lasts.
pub const PRODUCT_DEADLINE: Duration = Duration::from_secs(60);
/// The fallback moves the player at most this often (once a frame or so).
const GLIDE_EVERY_MS: u128 = 15;
/// The heading of an anchored player is asked of the title this many times at most.
const MOST_TURNS: u32 = 20;
/// The ground's collision is asked for this often at the camera.
const COLLISION_EVERY_MS: u128 = 250;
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
    unreleased: None,
    reached: None,
    replaced: 0,
});

/// The runner gives up on the camera and on the fallback.
pub fn force_fail(why: &str) {
    let mut s = shared();
    if !matches!(s.state, State::Stopped) {
        s.state = State::Failed(why.to_owned());
        note(&mut s, format!("{why}: no camera"));
    }
}

/// The script tick is there (it does not go away by itself; a gap is told by [`TICK_GAP`]).
pub fn job_waits() -> bool {
    crate::scene::ferramenta::ticks()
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
                Some(why) => Step::Fail(format!("{why}; este motor nao tem camera reserva")),
            }
        }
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
    tracing::info!("bench: camera: {line}");
    if s.notes.len() < 64 {
        s.notes.push(line);
    }
}

fn allowed_m(keys: &[Resolved], speed: f32) -> f32 {
    let still = keys.first().is_some_and(|first| keys.iter().all(|k| k.pos == first.pos));
    if still { NEAR_STILL_M } else { NEAR_M + speed * LAG_S }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// A heading in degrees as the title's entities take it: radians, -π..π.
fn radians_of(degrees: f32) -> f32 {
    ((degrees + 180.0).rem_euclid(360.0) - 180.0).to_radians()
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

/// What the camera asks of the title, on its script thread.
pub trait Titulo {
    /// The picture is taken from there, asked each tick.
    fn show(&self, pose: &Pose) -> Result<(), String>;
    fn end_camera(&self);
    /// Where the last picture was taken from.
    fn rendered(&self) -> Option<[f32; 3]>;
    /// The title moves its player to another place by itself (a camera made now would be lost).
    fn switching(&self) -> bool;
    fn focus(&self, at: [f32; 3], speed: [f32; 3]);
    fn clear_focus(&self);
    fn density(&self, density: &Density);
    fn rain(&self, rain: f32);
    fn collision(&self, at: [f32; 3]);
    fn ground_map(&self, x: f32, y: f32) -> Option<f32>;
    /// The player, on foot, put there and held still; whether it was.
    fn put_player(&self, at: [f32; 3]) -> bool;
    fn hold_player(&self, still: bool) -> bool;
    fn show_player(&self, on: bool);
    fn turn_player(&self, radians: f32);
    fn radar(&self, on: bool) -> bool;
    fn player(&self) -> Option<[f32; 3]>;
    fn in_vehicle(&self) -> Option<bool>;
    fn reached(&self) -> Reached;
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Start,
    /// Shown since then, and not seen to render yet.
    Verify(Instant),
    Live,
    Done,
}

/// What the camera keeps between its ticks.
struct Job {
    phase: Phase,
    began: Instant,
    kept: Kept,
}

/// ... of which nothing is worth more than being done again.
#[derive(Default)]
struct Kept {
    last_check: Option<Instant>,
    last_glide: Option<Instant>,
    last_collision: Option<Instant>,
    hidden: Option<bool>,
    radar: Option<bool>,
    anchor: Option<Anchor>,
    last_hold: Option<Instant>,
    last_ground: Option<Instant>,
    last_read: Option<Instant>,
    turns: u32,
    said: u32,
}

static JOB: Mutex<Option<Job>> = Mutex::new(None);

fn job() -> MutexGuard<'static, Option<Job>> {
    JOB.lock().unwrap_or_else(|e| e.into_inner())
}

/// How long a new camera may take to render before that is said.
const RENDER_WAIT_MS: u128 = 1_500;
/// ... and how long it is shown before what renders is looked at.
const RENDER_LEAST_MS: u128 = 400;

fn due(last: Option<Instant>, every: u128, now: Instant) -> bool {
    last.is_none_or(|t| now.duration_since(t).as_millis() >= every)
}

/// Starts the camera on the script tick. `game_view`: the route asks for the gameplay camera
/// behind the anchored player (`"vista": "jogo"`), which this engine does not have.
pub fn start(base: usize, _fallback: bool, game_view: bool) -> Result<(), String> {
    if base == 0 || !job_waits() {
        return Err("the title's script tick is not there (another build, or another program changed that place)".into());
    }
    if game_view {
        return Err("a vista de jogo da rota nao existe neste motor".into());
    }
    let now = Instant::now();
    {
        let mut s = shared();
        (s.state, s.started, s.ticks, s.last_tick, s.driver) = (State::Starting, Some(now), 0, None, "executor de scripts");
        (s.stop, s.remakes, s.remade) = (false, 0, 0);
        (s.radians, s.units_from) = (true, "camera do motor nativo");
    }
    *job() = Some(Job { phase: Phase::Start, began: now, kept: Kept::default() });
    Ok(())
}

/// Lets the camera go and tries it anew.
pub fn again() -> Result<(), String> {
    let mut g = job();
    let job = g.as_mut().ok_or("no camera was started")?;
    (job.phase, job.began) = (Phase::Start, Instant::now());
    job.kept.hidden = None;
    drop(g);
    let mut s = shared();
    (s.state, s.started) = (State::Starting, Some(Instant::now()));
    (s.ticks, s.last_tick, s.check, s.remakes) = (0, None, None, 0);
    s.remade += 1;
    note(&mut s, "the script camera is tried again".into());
    Ok(())
}

/// The fallback of the other engine: never here.
pub fn outside_wanted() -> bool {
    false
}

pub fn force_glide(why: &str) -> bool {
    let mut s = shared();
    let line = format!("{why}: this engine has no other camera");
    note(&mut s, line);
    false
}

/// A tick of the title's script thread.
pub(crate) fn tick(t: &dyn Titulo) {
    let Ok(mut g) = JOB.try_lock() else { return };
    let Some(job) = g.as_mut() else { return };
    if job.tick(t) {
        *g = None;
    }
}

impl Job {
    /// True once it is over.
    fn tick(&mut self, t: &dyn Titulo) -> bool {
        let now = Instant::now();
        let cut = {
            let mut s = shared();
            s.ticks += 1;
            s.last_tick = Some(now);
            s.cut.take()
        };
        if let Some(camera) = cut {
            // (Not under the lock: the title's height map is asked.)
            let (keys, blind) = route::resolve(&camera, &mut |x, y| t.ground_map(x, y));
            let mut s = shared();
            (s.keys, s.focus, s.blind, s.ready) = (keys, camera.focus, blind, true);
            (s.check, s.checks, s.fails, s.fails_in_row, s.worst_m, s.remakes) = (None, 0, 0, 0, 0.0, 0);
            if blind > 0 {
                note(&mut s, format!("{blind} heights of the path have no height map under them"));
            }
        }
        let (stop, over, pose, density, rain, radar, hide, focus) = {
            let s = shared();
            (s.stop, matches!(s.state, State::Failed(_)), pose_now(&s), s.density, s.rain, s.radar, s.hide_player, s.focus)
        };
        if stop || over {
            self.stop(t, over);
            return true;
        }
        self.hold_anchor(t, now);
        let Some(pose) = pose else { return false };
        match self.phase {
            Phase::Start => {
                if t.switching() {
                    return false;
                }
                // (One it had before it was started over.)
                t.end_camera();
                match t.show(&pose) {
                    Ok(()) => self.phase = Phase::Verify(now),
                    Err(why) => {
                        self.kept.said += 1;
                        if self.kept.said <= 3 {
                            note(&mut shared(), format!("no camera yet: {why}"));
                        }
                    }
                }
            }
            Phase::Verify(made) => {
                let _ = t.show(&pose);
                self.verify(t, &pose, made);
            }
            Phase::Live => {
                if let Err(why) = t.show(&pose) {
                    let mut s = shared();
                    s.remakes += 1;
                    s.remade += 1;
                    s.check = None;
                    note(&mut s, format!("the camera is gone ({why}): made again"));
                    self.phase = Phase::Start;
                    return false;
                }
                if due(self.kept.last_check, CHECK_EVERY_MS, now) {
                    self.kept.last_check = Some(now);
                    check(t, &pose);
                }
            }
            Phase::Done => return true,
        }
        self.world(t, &pose, &density, rain, focus, now);
        if self.kept.hidden != Some(hide) && self.phase == Phase::Live {
            t.hold_player(hide);
            self.kept.hidden = Some(hide);
            note(&mut shared(), format!("the player {}", if hide { "hidden and held still" } else { "shown" }));
        }
        // (Asked each tick: the title counts the hidings by the script that asked, and the tick runs on whichever comes first.)
        if self.phase == Phase::Live {
            t.show_player(!hide);
        }
        if let Some(show) = radar.filter(|_| radar != self.kept.radar)
            && t.radar(show)
        {
            self.kept.radar = radar;
            note(&mut shared(), format!("radar override {show}"));
        }
        false
    }

    /// A new camera renders, or that it does not is said.
    fn verify(&mut self, t: &dyn Titulo, pose: &Pose, made: Instant) {
        let waited = made.elapsed().as_millis();
        if waited < RENDER_LEAST_MS {
            return;
        }
        let c = read_back(t, pose);
        let mut s = shared();
        if c.ok {
            s.state = State::Live(1, CAMERA_TYPE);
            s.check = Some((Instant::now(), c));
            note(
                &mut s,
                format!(
                    "it renders: asked ({:.1}, {:.1}, {:.1}), rendered ({:.1}, {:.1}, {:.1}), {:.2} m",
                    c.asked[0], c.asked[1], c.asked[2], c.rendered[0], c.rendered[1], c.rendered[2], c.distance_m
                ),
            );
            self.phase = Phase::Live;
        } else if waited > RENDER_WAIT_MS {
            note(&mut s, format!("it did not render in {RENDER_WAIT_MS} ms ({:.1} m off): made again", c.distance_m));
            self.phase = Phase::Start;
        }
    }

    /// The world around the camera: the streaming's focus, the ground's collision, the player under
    /// it (with "camera+jogador"), the densities and the rain of this frame.
    fn world(&mut self, t: &dyn Titulo, pose: &Pose, density: &Density, rain: Option<f32>, focus: Focus, now: Instant) {
        let k = &mut self.kept;
        t.focus(pose.pos, pose.vel);
        if due(k.last_collision, COLLISION_EVERY_MS, now) {
            k.last_collision = Some(now);
            t.collision(pose.pos);
        }
        if focus == Focus::CameraAndPlayer && k.anchor.is_none() && due(k.last_glide, GLIDE_EVERY_MS, now) {
            k.last_glide = Some(now);
            // (Below the camera, out of its view.)
            t.put_player([pose.pos[0], pose.pos[1], pose.pos[2] - 3.0]);
        }
        t.density(density);
        if let Some(rain) = rain {
            t.rain(rain);
        }
    }

    /// The player held at the scene's anchor: put there when it is off, held still, the ground's
    /// collision asked for, turned as asked; and twice a second what the title says of it, for the
    /// runner (of a scene without an anchor nothing is asked).
    fn hold_anchor(&mut self, t: &dyn Titulo, now: Instant) {
        let k = &mut self.kept;
        {
            let s = shared();
            if s.anchor != k.anchor {
                k.anchor = s.anchor.clone();
                (k.last_hold, k.last_ground, k.last_read, k.turns) = (None, None, None, 0);
            }
        }
        let Some(a) = k.anchor.clone() else { return };
        if !due(k.last_hold, GLIDE_EVERY_MS, now) {
            return;
        }
        k.last_hold = Some(now);
        let off = t.player().map_or(f32::INFINITY, |p| distance(p, a.player));
        let on_foot = t.in_vehicle() == Some(false);
        if on_foot && (!off.is_finite() || off > a.tolerance_m * 0.5) {
            if t.put_player(a.player) {
                let mut s = shared();
                s.replaced += 1;
                if s.replaced == 1 {
                    let line = format!("the player is put at its anchor ({:.1}, {:.1}, {:.1})", a.player[0], a.player[1], a.player[2]);
                    note(&mut s, line);
                }
            }
        } else if on_foot {
            t.hold_player(true);
        }
        if due(k.last_ground, COLLISION_EVERY_MS, now) {
            k.last_ground = Some(now);
            t.collision(a.player);
        }
        if due(k.last_read, CHECK_EVERY_MS, now) {
            k.last_read = Some(now);
            let r = t.reached();
            if on_foot
                && let (Some(want), Some(is)) = (a.heading, r.heading)
                && anchor::turn(is, want) > anchor::HEADING_WITHIN * 0.5
                && k.turns < MOST_TURNS
            {
                k.turns += 1;
                t.turn_player(radians_of(want));
            }
            shared().reached = Some((now, r));
        }
    }

    fn stop(&mut self, t: &dyn Titulo, failed: bool) {
        t.end_camera();
        t.clear_focus();
        if self.kept.hidden == Some(true) || self.kept.anchor.is_some() {
            t.hold_player(false);
            t.show_player(true);
        }
        self.phase = Phase::Done;
        let mut s = shared();
        if !failed {
            s.state = State::Stopped;
        }
        note(&mut s, "stopped".into());
    }
}

/// What renders, read back.
fn read_back(t: &dyn Titulo, pose: &Pose) -> Check {
    let rendered = t.rendered().unwrap_or([f32::NAN; 3]);
    let speed = (pose.vel[0].powi(2) + pose.vel[1].powi(2) + pose.vel[2].powi(2)).sqrt();
    let distance_m = distance(pose.pos, rendered);
    let ok = distance_m.is_finite() && distance_m <= allowed_m(&shared().keys, speed);
    Check { exists: true, rendering: ok, asked: pose.pos, rendered, distance_m, ok }
}

/// A read-back of a live camera, kept for the runner.
fn check(t: &dyn Titulo, pose: &Pose) {
    let c = read_back(t, pose);
    let mut s = shared();
    s.check = Some((Instant::now(), c));
    s.checks += 1;
    if c.distance_m.is_finite() {
        s.worst_m = s.worst_m.max(c.distance_m);
    }
    if c.ok {
        s.fails_in_row = 0;
        return;
    }
    s.fails += 1;
    s.fails_in_row += 1;
    if s.fails <= 5 || s.fails % 50 == 0 {
        let line = format!(
            "check failed: asked ({:.1}, {:.1}, {:.1}), rendered ({:.1}, {:.1}, {:.1}), {:.1} m",
            c.asked[0], c.asked[1], c.asked[2], c.rendered[0], c.rendered[1], c.rendered[2], c.distance_m
        );
        note(&mut s, line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(matches!(decide(&w), Step::Fail(why) if why.contains("nenhuma passada") && why.contains("reserva")));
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
    fn an_ended_camera_is_left_to_its_state() {
        assert_eq!(decide(&watch(Kind::Over, 999.0)), Step::Fine);
        assert_eq!(Kind::of(&State::Failed("x".into())), Kind::Over);
        assert_eq!(Kind::of(&State::Stopped), Kind::Over);
        assert_eq!(Kind::of(&State::Glide("x".into())), Kind::Glide);
        assert_eq!(Kind::of(&State::Live(1, 2)), Kind::Live);
        assert_eq!(Kind::of(&State::Starting), Kind::Starting);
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

    /// The title as the camera asks it, with what was asked of it written down.
    #[derive(Default)]
    struct Fake {
        at: std::cell::Cell<Option<[f32; 3]>>,
        player: std::cell::Cell<[f32; 3]>,
        did: std::cell::RefCell<Vec<String>>,
        lost: std::cell::Cell<bool>,
    }

    impl Fake {
        fn say(&self, what: &str) {
            self.did.borrow_mut().push(what.to_owned());
        }
        fn count(&self, what: &str) -> usize {
            self.did.borrow().iter().filter(|d| d.starts_with(what)).count()
        }
    }

    impl Titulo for Fake {
        fn show(&self, pose: &Pose) -> Result<(), String> {
            if self.lost.get() {
                return Err("none".into());
            }
            self.at.set(Some(pose.pos));
            Ok(())
        }
        fn end_camera(&self) {
            self.say("end");
        }
        fn rendered(&self) -> Option<[f32; 3]> {
            self.at.get()
        }
        fn switching(&self) -> bool {
            false
        }
        fn focus(&self, _: [f32; 3], _: [f32; 3]) {}
        fn clear_focus(&self) {
            self.say("clear");
        }
        fn density(&self, _: &Density) {}
        fn rain(&self, _: f32) {}
        fn collision(&self, _: [f32; 3]) {}
        fn ground_map(&self, _: f32, _: f32) -> Option<f32> {
            Some(10.0)
        }
        fn put_player(&self, at: [f32; 3]) -> bool {
            self.say("put");
            self.player.set(at);
            true
        }
        fn hold_player(&self, still: bool) -> bool {
            self.say(if still { "hold" } else { "free" });
            true
        }
        fn show_player(&self, on: bool) {
            self.say(if on { "shown" } else { "hidden" });
        }
        fn turn_player(&self, _: f32) {}
        fn radar(&self, _: bool) -> bool {
            true
        }
        fn player(&self) -> Option<[f32; 3]> {
            Some(self.player.get())
        }
        fn in_vehicle(&self) -> Option<bool> {
            Some(false)
        }
        fn reached(&self) -> Reached {
            Reached { pos: Some(self.player.get()), in_vehicle: Some(false), ..Reached::default() }
        }
    }

    /// The camera of the first scene of the long route: made, seen to render, watched, lost and
    /// made again, and everything given back at the end. (The one test that has the shared state.)
    #[test]
    fn a_scene_is_flown_and_everything_is_given_back() {
        let route = route::parse(super::super::product::embedded(super::super::product::LONG).unwrap()).unwrap();
        let scene = route.scenes.iter().find(|s| s.anchor.is_some()).expect("an anchored scene");
        let fake = Fake::default();
        let mut job = Job { phase: Phase::Start, began: Instant::now(), kept: Kept::default() };
        {
            let mut s = shared();
            s.state = State::Starting;
            s.cut = Some(scene.camera.clone());
            s.anchor = scene.anchor.clone();
            s.hide_player = true;
        }
        assert!(!job.tick(&fake));
        assert!(matches!(job.phase, Phase::Verify(_)) && shared().ready);
        assert_eq!((fake.count("put"), fake.player.get()), (1, scene.anchor.as_ref().unwrap().player));
        job.phase = Phase::Verify(Instant::now().checked_sub(Duration::from_millis(500)).unwrap());
        assert!(!job.tick(&fake));
        assert_eq!(shared().state, State::Live(1, CAMERA_TYPE));
        assert!(!job.tick(&fake));
        assert!(shared().check.is_some_and(|(_, c)| c.ok) && fake.count("hidden") > 0);
        fake.lost.set(true);
        assert!(!job.tick(&fake));
        assert_eq!((job.phase, shared().remakes), (Phase::Start, 1));
        shared().stop = true;
        assert!(job.tick(&fake));
        assert_eq!(shared().state, State::Stopped);
        assert_eq!((fake.count("free"), fake.count("shown"), fake.count("clear")), (1, 1, 1));
        let mut s = shared();
        (s.stop, s.anchor, s.state, s.ready) = (false, None, State::Starting, false);
        s.keys.clear();
        s.notes.clear();
    }
}
