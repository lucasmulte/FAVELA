//! The bench route: a fixed flight through the world for the bench tool (`tools\bench.ps1 -Route`), so every run
//! of every build shows the same places for the same time. On with `LARP_BENCH_ROUTE=<file>` (the tool writes
//! the file from a tracks file: `ConvertTo-RouteFile` in `tools\common.ps1`); off, nothing here runs.
//!
//! A route is zones; a zone is a camera path flown in a set time, with the hour and the weather set at given
//! seconds. The game's own scripted camera is used (`CREATE_CAMERA_WITH_PARAMS`, `RENDER_SCRIPT_CAMS`) and the
//! world streams around it (`SET_FOCUS_POS_AND_VEL`); the player stands frozen where the save left them. Each
//! zone is held at its first point for the settle time, then timed: its start and its end are log lines, the
//! end with the zone's frames (script ticks, one a game frame), its average and its 1% low, which the tool
//! reads. Written for larp after the zone settings of the Virage benchmark's tracks (start, end, seconds,
//! hour, weather, recorded paths); none of its code is used.
//!
//! This file is also the whole of the stand-alone plugin for other builds (`crates/larp-bench-route`, a VISE
//! `.asi`, which includes it by path): it uses only its parent's `call`, `log`, `HALTED` and `PLAYER_PED_ID`.
//!
//! Ported unchanged from Golden Hour (SenorFinn, GPL-3.0-or-later) via LarpSandwich Native (MishuMocha,
//! GPL-3.0-or-later); larp-frontier (CuddlyBlanket and contributors, GPL-3.0-or-later) wrote the original for larp.
//! Host hooks added: the zone/phase column and flush of `LARP_FRAME_TIMES_CSV` (`crate::render::frame_times`),
//! and `LARP_BENCH_END=quit` ending the title in `route.rs` after [`finish`].
//!
//! The file, a line each (`#` starts a comment):
//!   route <name>
//!   start <seconds>      after the world is shown, before the first zone (20)
//!   settle <seconds>     held at a zone's first point before it is timed (8)
//!   fov <degrees>        (50)
//!   zone <name> <seconds>
//!   hold <seconds>       this zone's own settle time
//!   burst_at <seconds>   optional Fly start time for LARP_BENCH_BURST
//!   clock <at seconds> <hour>
//!   weather <at seconds> <hash>
//!   p <at seconds> <x> <y> <z> <pitch> <yaw>     the path, two points or more, in order; the angles in radians

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Mutex;
use std::sync::atomic::{
    AtomicBool,
    Ordering::{AcqRel, Acquire, Release},
};
use std::time::Instant;

use super::{PLAYER_PED_ID, call, log};
use crate::render::frame_times;

// Natives (GTA VI 1.0.2.1, `profiles/natives.1.0.2.1.json`); the argument slots read from each handler
// (docs/title-interfaces.md, "Bench route").
/// (type hash, position 2 slots, rotation 2 slots, fov f32, active, rotation order) -> camera.
const CREATE_CAMERA_WITH_PARAMS: u64 = 0xD81D_29F4_6746_6460;
/// (camera, flag).
const DESTROY_CAM: u64 = 0x2802_AEBA_B198_1F49;
/// (camera, on).
const SET_CAM_ACTIVE: u64 = 0x9EC7_FF37_78D6_A435;
/// (camera, position 2 slots, flag).
const SET_CAM_COORD: u64 = 0x611B_6219_0611_82BE;
/// (camera, rotation 2 slots, rotation order, flag).
const SET_CAM_ROT: u64 = 0xF528_78E6_9C20_597E;
/// (render, ease, ease ms, flag, flag, int).
const RENDER_SCRIPT_CAMS: u64 = 0x1B6B_D1B0_CCD7_EE98;
/// () -> bool.
const IS_SCREEN_FADED_IN: u64 = 0x0430_B50D_C806_5BD9;
/// (hour, minute, second, flag).
const SET_CLOCK_TIME: u64 = 0x04D2_1127_C5AD_3A60;
/// (weather hash, flag, flag, flag, f32 seconds, flag, flag).
const SET_WEATHER_TYPE: u64 = 0x01F6_A4A5_A6E8_B0E5;
/// (position 2 slots, velocity 2 slots).
const SET_FOCUS_POS_AND_VEL: u64 = 0x99BA_BF1D_DA09_1077;
/// ().
const CLEAR_FOCUS: u64 = 0x1B6C_1041_7933_5083;
/// (entity 2 slots, on).
const FREEZE_ENTITY_POSITION: u64 = 0x294E_68AB_8261_0485;
/// `DEFAULT_SCRIPTED_CAMERA`.
const SCRIPTED_CAMERA: u64 = 0x0192_86A9;

struct Zone {
    name: String,
    seconds: f32,
    /// Its own settle time, where it has one.
    hold: Option<f32>,
    /// Optional `Phase::Fly` timestamp (seconds) to begin `LARP_BENCH_BURST` capture.
    burst_at: Option<f32>,
    clock: Vec<(f32, u32)>,
    weather: Vec<(f32, u32)>,
    /// seconds, x, y, z, pitch, yaw.
    points: Vec<[f32; 6]>,
}

struct Route {
    name: String,
    start: f32,
    settle: f32,
    fov: f32,
    zones: Vec<Zone>,
}

enum Phase {
    /// Until the world is shown, then `start` seconds more.
    Wait(Option<Instant>),
    /// The zone held at its first point until the time.
    Settle(usize, Instant),
    /// The zone timed from the instant.
    Fly(usize, Instant),
    Done,
}

struct State {
    route: Route,
    phase: Phase,
    cam: u64,
    ped: [u64; 2],
    last: Instant,
    /// Where the camera was last tick (for the focus's velocity).
    at: [f32; 3],
    /// Frame times of the zone being timed, ms.
    frames: Vec<f32>,
    /// Those of every zone so far.
    all: Vec<f32>,
    /// How many clock and weather lines of the zone are done.
    clock_done: usize,
    weather_done: usize,
    /// Per-zone screenshot scheduling for single-shot (`LARP_BENCH_SHOTS=1`) and burst (`LARP_BENCH_BURST=<N>`).
    shots: ShotPlan,
}

/// Upper bound for `LARP_BENCH_BURST=<N>` consecutive capture frames per zone.
const MAX_BURST: usize = 32;
/// Minimum wrapped yaw delta (radians) to treat a path segment as an instantaneous camera snap.
const YAW_SNAP_RAD: f32 = 1.5;
/// Maximum segment duration (seconds) for an instantaneous yaw snap.
const YAW_SNAP_MAX_DT: f32 = 0.1;
/// Post-snap settle delay (seconds) after an instantaneous yaw jump completes before starting
/// a `Phase::Fly` burst, avoiding 180-deg median flips while preserving post-cut recovery checks.
const YAW_SNAP_POST_SETTLE_SECS: f32 = 0.08;

/// Shortest wrapped angular delta in `[-PI, PI]` between two yaw angles in radians.
fn shortest_yaw_delta(a: f32, b: f32) -> f32 {
    (b - a + PI).rem_euclid(TAU) - PI
}

/// Finds the first instantaneous yaw jump (`|delta_yaw| > 1.5 rad` in `< 0.1 s`) along `points`,
/// returning the timestamp `b[0]` (`t_snap_end`) where the jump completes.
fn detect_yaw_snap_time(points: &[[f32; 6]]) -> Option<f32> {
    for w in points.windows(2) {
        let dt = w[1][0] - w[0][0];
        if dt < YAW_SNAP_MAX_DT && shortest_yaw_delta(w[0][5], w[1][5]).abs() > YAW_SNAP_RAD {
            return Some(w[1][0]);
        }
    }
    None
}

/// Where a `LARP_BENCH_BURST=<N>` capture fires for a given zone.
#[derive(Clone, Copy, Debug, PartialEq)]
enum BurstSchedule {
    /// Stationary camera at `p(0)` during `Phase::Settle` (starting `1.5 s` before `Phase::Fly`).
    Settle,
    /// Active camera during `Phase::Fly` starting at `start_secs` (clamped to `0.0..=zone.seconds`).
    Fly(f32),
}

/// Resolves where `LARP_BENCH_BURST` should capture for `zone`:
/// explicit `burst_at` wins in `Phase::Fly`; otherwise a zone with an instantaneous yaw jump
/// (`> 1.5 rad` in `< 0.1 s`) captures in `Phase::Fly` at `(t_snap_end + 0.08).clamp(0.0, zone.seconds)`;
/// otherwise normal zones capture stationary in `Phase::Settle` (`1.5 s` before `Phase::Fly`).
fn resolve_burst_schedule(zone: &Zone, burst: usize) -> Option<BurstSchedule> {
    if burst == 0 {
        return None;
    }
    if let Some(at) = zone.burst_at {
        return Some(BurstSchedule::Fly(at.clamp(0.0, zone.seconds)));
    }
    if let Some(t_snap_end) = detect_yaw_snap_time(&zone.points) {
        return Some(BurstSchedule::Fly((t_snap_end + YAW_SNAP_POST_SETTLE_SECS).clamp(0.0, zone.seconds)));
    }
    Some(BurstSchedule::Settle)
}

/// Parses `LARP_BENCH_BURST`: unset/empty/0/invalid -> 0 (disabled, stock single-shot);
/// positive integers are clamped to `1..=32`.
fn parse_burst(raw: Option<&str>) -> usize {
    match raw.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(n) if n > 0 => n.clamp(1, MAX_BURST),
        _ => 0,
    }
}

/// `LARP_BENCH_BURST=<N>`: when combined with `LARP_BENCH_SHOTS=1`, captures `N` (`1..=32`)
/// consecutive frames per zone (stationary in `Phase::Settle` for normal zones, or post-snap /
/// explicit `burst_at` in `Phase::Fly`). Default OFF (`0`) when unset, with zero overhead in normal runs.
fn burst_count() -> usize {
    static BURST: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BURST.get_or_init(|| parse_burst(std::env::var("LARP_BENCH_BURST").ok().as_deref()))
}

/// Tracks per-zone screenshot triggers for single-shot (`burst == 0`, once near the end
/// of `Settle`) and burst (`burst > 0`, either stationary near the end of `Settle` or timed in `Fly`).
#[derive(Default)]
struct ShotPlan {
    /// Zones that already fired a single settle screenshot (`LARP_BENCH_SHOTS=1`, burst OFF).
    settle_done: usize,
    /// Active burst schedule for the current zone (`None` when single-shot or burst inactive).
    burst_schedule: Option<BurstSchedule>,
    /// Burst frames already triggered for the current zone.
    burst_taken: usize,
}

impl ShotPlan {
    fn on_zone_enter(&mut self) {
        self.burst_taken = 0;
        self.burst_schedule = None;
    }

    fn arm_burst(&mut self, schedule: Option<BurstSchedule>) {
        self.burst_taken = 0;
        self.burst_schedule = schedule;
    }

    fn take_settle(&mut self, shots_on: bool, burst: usize, zone: usize, near_end: bool) -> bool {
        if shots_on && burst == 0 && self.settle_done == zone && near_end {
            self.settle_done = zone + 1;
            true
        } else {
            false
        }
    }

    fn take_settle_burst(&mut self, shots_on: bool, burst: usize, near_end: bool) -> Option<usize> {
        if shots_on
            && burst > 0
            && matches!(self.burst_schedule, Some(BurstSchedule::Settle))
            && near_end
            && self.burst_taken < burst
        {
            let idx = self.burst_taken;
            self.burst_taken += 1;
            Some(idx)
        } else {
            None
        }
    }

    fn take_fly(&mut self, shots_on: bool, burst: usize, t: f32) -> Option<usize> {
        if shots_on
            && burst > 0
            && let Some(BurstSchedule::Fly(start)) = self.burst_schedule
            && t >= start
            && self.burst_taken < burst
        {
            let idx = self.burst_taken;
            self.burst_taken += 1;
            Some(idx)
        } else {
            None
        }
    }
}

/// `LARP_BENCH_SHOTS=1`: a screenshot at the end of each zone's hold (the camera at the zone's
/// first point, 1.5 s before it is timed), through [`super::SHOT_HOOK`]: the same picture of
/// every run, to compare builds and settings by. When `LARP_BENCH_BURST=<N>` is also set,
/// captures `N` consecutive frames per zone (stationary in `Phase::Settle` for normal zones, or
/// timed in `Phase::Fly` for yaw-snap / explicit `burst_at` zones).
fn shots() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_BENCH_SHOTS").is_ok_and(|v| v.trim() == "1"))
}

static ON: AtomicBool = AtomicBool::new(false);
/// The route reached its end (or failed), for `route.rs` to end the title when `LARP_BENCH_END=quit`.
static DONE: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Whether the route has just finished (or failed since the last call), once.
pub(super) fn take_done() -> bool {
    DONE.load(Acquire) && DONE.swap(false, AcqRel)
}

fn parse(text: &str) -> Result<Route, String> {
    let mut route = Route { name: String::from("route"), start: 20.0, settle: 8.0, fov: 50.0, zones: Vec::new() };
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        let mut w = line.split_whitespace();
        let Some(key) = w.next() else { continue };
        let rest: Vec<&str> = w.collect();
        let bad = || format!("line {}: {line}", n + 1);
        let num = |i: usize| rest.get(i).and_then(|s| s.parse::<f32>().ok()).filter(|v| v.is_finite()).ok_or_else(bad);
        match key {
            "route" => route.name = rest.join(" "),
            "start" => route.start = num(0)?.clamp(0.0, 600.0),
            "settle" => route.settle = num(0)?.clamp(0.0, 120.0),
            "fov" => route.fov = num(0)?.clamp(10.0, 120.0),
            "zone" => {
                let name = rest.first().ok_or_else(bad)?.to_string();
                let seconds = num(1)?;
                if !(1.0..=3600.0).contains(&seconds) {
                    return Err(bad());
                }
                route.zones.push(Zone {
                    name,
                    seconds,
                    hold: None,
                    burst_at: None,
                    clock: Vec::new(),
                    weather: Vec::new(),
                    points: Vec::new(),
                });
            }
            "hold" | "burst_at" | "clock" | "weather" | "p" => {
                let zone = route.zones.last_mut().ok_or_else(bad)?;
                match key {
                    "hold" => zone.hold = Some(num(0)?.clamp(0.0, 600.0)),
                    "burst_at" => zone.burst_at = Some(num(0)?.clamp(0.0, zone.seconds)),
                    "clock" => zone.clock.push((num(0)?, (num(1)? as u32).min(23))),
                    "weather" => zone.weather.push((num(0)?, rest.get(1).and_then(|s| s.parse::<u32>().ok()).ok_or_else(bad)?)),
                    _ => zone.points.push([num(0)?, num(1)?, num(2)?, num(3)?, num(4)?, num(5)?]),
                }
            }
            _ => return Err(bad()),
        }
    }
    if route.zones.is_empty() {
        return Err(String::from("no zones"));
    }
    for z in &mut route.zones {
        if z.points.len() < 2 || z.points.windows(2).any(|p| p[1][0] < p[0][0]) {
            return Err(format!("zone {}: a path of two points or more, in order of time, is needed", z.name));
        }
        // (Routes written in degrees looked at the sky and spun, and nobody noticed for days: the times they gave are of no view a player has.)
        if let Some(p) = z.points.iter().find(|p| p[4].abs() > FRAC_PI_2 + 0.01 || p[5].abs() > TAU + 0.01) {
            return Err(format!("zone {}: pitch {} and yaw {} are not in radians", z.name, p[4], p[5]));
        }
        z.clock.sort_by(|a, b| a.0.total_cmp(&b.0));
        z.weather.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    Ok(route)
}

/// Read once as the plugin starts (`super::load`): `LARP_BENCH_ROUTE`, a route file's path.
pub(super) fn load() {
    let Some(path) = std::env::var_os("LARP_BENCH_ROUTE").filter(|p| !p.is_empty()) else { return };
    load_file(std::path::Path::new(&path));
}

/// The route of a file made ready to fly (also the stand-alone plugin's way in: `crates/larp-bench-route`).
pub(super) fn load_file(path: &std::path::Path) {
    let route = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| parse(&t));
    match route {
        Ok(route) => {
            let seconds: f32 = route.zones.iter().map(|z| z.seconds + z.hold.unwrap_or(route.settle)).sum();
            log(&format!(
                "bench route: {} loaded, {} zones, about {:.0} s once in the world",
                route.name,
                route.zones.len(),
                seconds + route.start
            ));
            record();
            DONE.store(false, Release);
            frame_times::phase("wait");
            let now = Instant::now();
            *STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(State {
                route,
                phase: Phase::Wait(None),
                cam: 0,
                ped: [0, 0],
                last: now,
                at: [0.0; 3],
                frames: Vec::new(),
                all: Vec::new(),
                clock_done: 0,
                weather_done: 0,
                shots: ShotPlan::default(),
            });
            ON.store(true, Release);
        }
        Err(e) => {
            log(&format!("bench route: FAILED: {} not usable: {e}", path.display()));
            DONE.store(true, Release);
        }
    }
}

/// What a result needs to be checked against, said once as the route is loaded: the program, every switch of
/// the environment the build reads (`LARP_`, `TEQUILA_`, and VISE's), and the game's settings that are not at their default
/// (`settings.ini` of the title's data folder, where `LARP_DATA_DIR` names it). Lines `bench route: program`,
/// `bench route: env` and `bench route: setting`.
fn record() {
    if let Ok(exe) = std::env::current_exe() {
        let bytes = std::fs::metadata(&exe).map_or(0, |m| m.len());
        log(&format!("bench route: program {} ({bytes} bytes)", exe.display()));
    }
    let mut vars: Vec<(String, String)> =
        std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.to_string_lossy().into_owned()))).filter(|(k, _)| k.starts_with("LARP_") || k.starts_with("TEQUILA_") || k.starts_with("VISE_")).collect();
    vars.sort();
    for (k, v) in &vars {
        log(&format!("bench route: env {k}={v}"));
    }
    let Some(data) = std::env::var_os("LARP_DATA_DIR").filter(|d| !d.is_empty()) else { return };
    let file = std::path::Path::new(&data).join("7952987A").join(crate::settings::file_name());
    let Ok(text) = std::fs::read_to_string(&file) else { return };
    let (mut section, mut set, mut all) = (String::new(), 0, 0);
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.to_string();
        } else if let Some((key, value)) = line.split_once('=').filter(|_| !line.starts_with(';') && !line.starts_with('#')) {
            let (key, value) = (key.trim(), value.split(';').next().unwrap_or("").trim());
            all += 1;
            if !value.eq_ignore_ascii_case("default") && !value.is_empty() {
                set += 1;
                log(&format!("bench route: setting [{section}] {key}={value}"));
            }
        }
    }
    log(&format!("bench route: settings file {}: {set} of {all} options set (the rest at the game's own value)", file.display()));
}

pub(super) fn on() -> bool {
    ON.load(Acquire)
}

fn f(v: f32) -> u64 {
    u64::from(v.to_bits())
}

fn v3(x: f32, y: f32, z: f32) -> [u64; 2] {
    [u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32), u64::from(z.to_bits())]
}

/// Where the camera is at `t` on the path: position, pitch, yaw (the yaw turned the short way round).
fn sample(points: &[[f32; 6]], t: f32) -> ([f32; 3], f32, f32) {
    let i = points.partition_point(|p| p[0] <= t).clamp(1, points.len() - 1);
    let (a, b) = (&points[i - 1], &points[i]);
    let span = b[0] - a[0];
    let k = if span > 0.0 { ((t - a[0]) / span).clamp(0.0, 1.0) } else { 1.0 };
    let mix = |i: usize| a[i] + (b[i] - a[i]) * k;
    let turn = (b[5] - a[5] + PI).rem_euclid(TAU) - PI;
    ([mix(1), mix(2), mix(3)], mix(4), a[5] + turn * k)
}

/// The camera put at a place, and the world's streaming with it.
fn place(s: &mut State, pos: [f32; 3], pitch: f32, yaw: f32, dt: f32) {
    let p = v3(pos[0], pos[1], pos[2]);
    let r = v3(pitch, 0.0, yaw);
    let _ = call(SET_CAM_COORD, &[s.cam, p[0], p[1], 0]);
    let _ = call(SET_CAM_ROT, &[s.cam, r[0], r[1], 2, 0]);
    let vel = if dt > 0.0 && dt < 1.0 {
        [(pos[0] - s.at[0]) / dt, (pos[1] - s.at[1]) / dt, (pos[2] - s.at[2]) / dt]
    } else {
        [0.0; 3]
    };
    // A jump between zones is no speed.
    let vel = if vel.iter().any(|v| v.abs() > 150.0) { [0.0; 3] } else { vel };
    let v = v3(vel[0], vel[1], vel[2]);
    let _ = call(SET_FOCUS_POS_AND_VEL, &[p[0], p[1], v[0], v[1]]);
    s.at = pos;
}

/// The zone's clock and weather lines due by `t`.
fn conditions(s: &mut State, zone: usize, t: f32) {
    let z = &s.route.zones[zone];
    while let Some(&(at, hour)) = z.clock.get(s.clock_done) {
        if at > t {
            break;
        }
        let _ = call(SET_CLOCK_TIME, &[u64::from(hour), 0, 0, 0]);
        s.clock_done += 1;
    }
    while let Some(&(at, hash)) = z.weather.get(s.weather_done) {
        if at > t {
            break;
        }
        if hash != 0 {
            // (type, now, hold, blend, seconds, ..): now and held, as VarIable Weather Everywhere holds one; without the
            // hold the game goes back to its own weather within the zone (found 2026-12-22 with the fog types).
            let _ = call(SET_WEATHER_TYPE, &[u64::from(hash), 1, 1, 0, f(0.0), 0, 0]);
        }
        s.weather_done += 1;
    }
}

/// Average frames a second, the 1% low (the frames a second of the slowest hundredth of the frames, together),
/// the slowest frame in ms, and the frame time's median and 99th percentile in ms.
fn numbers(frames: &[f32]) -> (f32, f32, f32, f32, f32) {
    if frames.is_empty() {
        return (0.0, 0.0, 0.0, 0.0, 0.0);
    }
    let total: f32 = frames.iter().sum();
    let mut sorted = frames.to_vec();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let n = sorted.len().div_ceil(100);
    let slow: f32 = sorted[..n].iter().sum();
    // Sorted slowest first: the 99th percentile is a hundredth of the way in.
    let (median, p99) = (sorted[sorted.len() / 2], sorted[(sorted.len() / 100).min(sorted.len() - 1)]);
    (frames.len() as f32 * 1000.0 / total.max(0.001), n as f32 * 1000.0 / slow.max(0.001), sorted[0], median, p99)
}

fn enter(s: &mut State, zone: usize, now: Instant) {
    let first = s.route.zones[zone].points[0];
    if s.cam == 0 {
        let p = v3(first[1], first[2], first[3]);
        let r = v3(first[4], 0.0, first[5]);
        let cam = call(CREATE_CAMERA_WITH_PARAMS, &[SCRIPTED_CAMERA, p[0], p[1], r[0], r[1], f(s.route.fov), 1, 2]).map_or(0, |r| r[0] & 0xFFFF_FFFF);
        if cam == 0 || cam == 0xFFFF_FFFF {
            log("bench route: FAILED: the game gave no camera");
            finish(s);
            return;
        }
        s.cam = cam;
        let _ = call(SET_CAM_ACTIVE, &[cam, 1]);
        let _ = call(RENDER_SCRIPT_CAMS, &[1, 0, 0, 1, 0, 0]);
        let _ = call(FREEZE_ENTITY_POSITION, &[s.ped[0], s.ped[1], 1]);
    }
    s.clock_done = 0;
    s.weather_done = 0;
    if shots() {
        let burst = burst_count();
        s.shots.arm_burst(resolve_burst_schedule(&s.route.zones[zone], burst));
    } else {
        s.shots.on_zone_enter();
    }
    s.at = [first[1], first[2], first[3]];
    conditions(s, zone, 0.0);
    place(s, [first[1], first[2], first[3]], first[4], first[5], 0.0);
    let z = &s.route.zones[zone];
    let hold = z.hold.unwrap_or(s.route.settle);
    log(&format!("bench route: zone {} {}: loading ({hold:.0} s), then {:.0} s", zone + 1, z.name, z.seconds));
    frame_times::phase(&format!("settle:{}", z.name));
    s.phase = Phase::Settle(zone, now + std::time::Duration::from_secs_f32(hold));
}

/// The game's own camera back, the player let go.
fn finish(s: &mut State) {
    if s.cam != 0 {
        let _ = call(RENDER_SCRIPT_CAMS, &[0, 0, 0, 1, 0, 0]);
        let _ = call(SET_CAM_ACTIVE, &[s.cam, 0]);
        let _ = call(DESTROY_CAM, &[s.cam, 0]);
        let _ = call(CLEAR_FOCUS, &[]);
        let _ = call(FREEZE_ENTITY_POSITION, &[s.ped[0], s.ped[1], 0]);
        s.cam = 0;
    }
    frame_times::phase("done");
    s.phase = Phase::Done;
    ON.store(false, Release);
    DONE.store(true, Release);
}

/// Each script tick (`super::tick`) while a route is loaded.
pub(super) fn tick() {
    let mut guard = STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(s) = guard.as_mut() else { return };
    let now = Instant::now();
    let frame = now.duration_since(s.last).as_secs_f32();
    s.last = now;
    if super::HALTED.load(Acquire) && !matches!(s.phase, Phase::Done) {
        log("bench route: FAILED: a native faulted inside the game");
        frame_times::phase("failed");
        frame_times::flush();
        s.phase = Phase::Done;
        ON.store(false, Release);
        DONE.store(true, Release);
        return;
    }
    match s.phase {
        Phase::Wait(shown) => {
            let ped = call(PLAYER_PED_ID, &[]).map_or([0, 0], |r| [r[0], r[1]]);
            let faded_in = call(IS_SCREEN_FADED_IN, &[]).is_some_and(|r| r[0] & 0xFF != 0);
            if ped == [0, 0] || !faded_in {
                s.phase = Phase::Wait(None);
                return;
            }
            s.ped = ped;
            match shown {
                None => {
                    log(&format!("bench route: the world is shown; the first zone in {:.0} s", s.route.start));
                    s.phase = Phase::Wait(Some(now));
                }
                Some(since) if now.duration_since(since).as_secs_f32() >= s.route.start => enter(s, 0, now),
                Some(_) => {}
            }
        }
        Phase::Settle(zone, until) => {
            let first = s.route.zones[zone].points[0];
            place(s, [first[1], first[2], first[3]], first[4], first[5], frame);
            if shots() {
                let near_end = now + std::time::Duration::from_millis(1500) >= until;
                let burst = burst_count();
                if burst == 0 {
                    if s.shots.take_settle(true, 0, zone, near_end)
                        && let Some(shot) = super::SHOT_HOOK.get()
                    {
                        shot(None);
                        log(&format!("bench route: zone {} {} picture", zone + 1, s.route.zones[zone].name));
                    }
                } else if let Some(frame_idx) = s.shots.take_settle_burst(true, burst, near_end)
                    && let Some(shot) = super::SHOT_HOOK.get()
                {
                    let zone_name = &s.route.zones[zone].name;
                    shot(Some((zone + 1, zone_name, frame_idx)));
                    if frame_idx == 0 {
                        log(&format!(
                            "bench route: zone {} {} settle burst start ({burst} frames)",
                            zone + 1,
                            zone_name
                        ));
                    }
                }
            }
            if now >= until {
                s.frames.clear();
                log(&format!("bench route: zone {} {} start", zone + 1, s.route.zones[zone].name));
                frame_times::phase(&s.route.zones[zone].name);
                s.phase = Phase::Fly(zone, now);
            }
        }
        Phase::Fly(zone, since) => {
            let t = now.duration_since(since).as_secs_f32();
            s.frames.push(frame * 1000.0);
            conditions(s, zone, t);
            let (pos, pitch, yaw) = sample(&s.route.zones[zone].points, t);
            place(s, pos, pitch, yaw, frame);
            if shots() {
                let burst = burst_count();
                if burst > 0
                    && let Some(frame_idx) = s.shots.take_fly(true, burst, t)
                    && let Some(shot) = super::SHOT_HOOK.get()
                {
                    let zone_name = &s.route.zones[zone].name;
                    shot(Some((zone + 1, zone_name, frame_idx)));
                    if frame_idx == 0 {
                        log(&format!(
                            "bench route: zone {} {} burst start at {t:.2} s ({burst} frames)",
                            zone + 1,
                            zone_name
                        ));
                    }
                }
            }
            if t >= s.route.zones[zone].seconds {
                let (average, low, worst, median, p99) = numbers(&s.frames);
                log(&format!(
                    "bench route: zone {} {} end: {} frames in {t:.1} s, {average:.1} fps average, 1% low {low:.1} fps, worst frame {worst:.0} ms, median {median:.1} ms, 99th percentile {p99:.1} ms",
                    zone + 1,
                    s.route.zones[zone].name,
                    s.frames.len()
                ));
                let done = std::mem::take(&mut s.frames);
                s.all.extend(done);
                frame_times::flush();
                if zone + 1 < s.route.zones.len() {
                    enter(s, zone + 1, now);
                } else {
                    let (average, low, worst, median, p99) = numbers(&s.all);
                    let seconds: f32 = s.all.iter().sum::<f32>() / 1000.0;
                    log(&format!(
                        "bench route: finished: {} zones, {} frames in {seconds:.1} s, {average:.1} fps average, 1% low {low:.1} fps, worst frame {worst:.0} ms, median {median:.1} ms, 99th percentile {p99:.1} ms",
                        s.route.zones.len(),
                        s.all.len()
                    ));
                    finish(s);
                }
            }
        }
        Phase::Done => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_file_is_read() {
        let r = parse("route test\nstart 5\nzone a 60 # one\nhold 30\nclock 30 22\nclock 0 12\nweather 0 1632247697\np 0 1 2 3 0 3\np 60 11 2 3 0 -3\n").unwrap();
        assert_eq!((r.name.as_str(), r.start, r.zones.len()), ("test", 5.0, 1));
        assert_eq!(r.zones[0].clock, vec![(0.0, 12), (30.0, 22)]);
        assert_eq!(r.zones[0].hold, Some(30.0));
        let (pos, _, yaw) = sample(&r.zones[0].points, 30.0);
        assert!((pos[0] - 6.0).abs() < 1e-3);
        // 3 to -3 turns through half a circle, not back through 0.
        assert!((yaw - PI).abs() < 1e-3);
        // Degrees are refused, not flown.
        assert!(parse("zone a 60\np 0 1 2 3 0 170\np 60 1 2 3 0 170\n").is_err_and(|why| why.contains("radians")));
        assert!(parse("zone a 60\np 0 1 2 3 0 0\n").is_err());
        assert!(parse("p 0 1 2 3 0 0\n").is_err());
        assert!(parse("zone a 60\np 10 1 2 3 0 0\np 5 1 2 3 0 0\n").is_err());
        assert!(parse("# empty\n").is_err());
    }

    #[test]
    fn the_one_percent_low_is_the_slowest_hundredth() {
        let mut frames = vec![10.0_f32; 198];
        frames.extend([50.0, 50.0]);
        let (average, low, worst, median, p99) = numbers(&frames);
        // The two slow frames are the slowest hundredth itself: the 99th percentile is the next one down.
        assert!((median - 10.0).abs() < 0.01 && (p99 - 10.0).abs() < 0.01);
        frames.push(50.0);
        assert!((numbers(&frames).4 - 50.0).abs() < 0.01);
        assert!((average - 200.0 * 1000.0 / 2080.0).abs() < 0.01);
        assert!((low - 20.0).abs() < 0.01);
        assert!((worst - 50.0).abs() < 0.01);
    }

    #[test]
    fn bench_burst_unset_is_single_shot_and_burst_4_fires_four_unique_frames() {
        // Parsing & clamping to 1..=32 (0 when unset/empty/0/invalid).
        assert_eq!(parse_burst(None), 0);
        assert_eq!(parse_burst(Some("")), 0);
        assert_eq!(parse_burst(Some("0")), 0);
        assert_eq!(parse_burst(Some("abc")), 0);
        assert_eq!(parse_burst(Some("-5")), 0);
        assert_eq!(parse_burst(Some("1")), 1);
        assert_eq!(parse_burst(Some("4")), 4);
        assert_eq!(parse_burst(Some("16")), 16);
        assert_eq!(parse_burst(Some("32")), 32);
        assert_eq!(parse_burst(Some("99")), 32);

        // 1) LARP_BENCH_BURST unset (0): identical single-shot behavior once near settle end, 0 shots in Fly.
        let mut single = ShotPlan::default();
        let mut single_paths = Vec::new();
        let root = std::env::temp_dir().join(format!("tequila-bench-burst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut single_index = 0usize;
        for (zone, _name) in [(0usize, "traffic-lookback-snap"), (1usize, "beach")] {
            single.on_zone_enter();
            assert!(!single.take_settle(true, 0, zone, false));
            assert!(single.take_settle(true, 0, zone, true));
            single_index += 1;
            single_paths.push(super::super::prepare_shot_path(&root, single_index).unwrap());
            // Subsequent settle ticks and all active Fly ticks must not fire again.
            assert!(!single.take_settle(true, 0, zone, true));
            for i in 0..8 {
                assert_eq!(single.take_fly(true, 0, i as f32 * 0.016), None);
            }
        }
        assert_eq!(single_paths, vec![root.join("zone01.png"), root.join("zone02.png")]);

        // 2) LARP_BENCH_BURST=4 on normal zones (no yaw snap, no burst_at): fires 4 consecutive
        //    stationary frames in Phase::Settle (near_end = true) and does NOT fire again in Phase::Fly.
        let burst = parse_burst(Some("4"));
        let mut plan = ShotPlan::default();
        let mut burst_paths = Vec::new();
        for (zone, name) in [(0usize, "downtown-day"), (1usize, "beach")] {
            plan.arm_burst(Some(BurstSchedule::Settle));
            // Single-shot path stays off when burst > 0; burst waits until near_end in Settle.
            assert!(!plan.take_settle(true, burst, zone, false));
            assert!(!plan.take_settle(true, burst, zone, true));
            assert_eq!(plan.take_settle_burst(true, burst, false), None);
            let mut fired = Vec::new();
            for _ in 0..8 {
                if let Some(frame_idx) = plan.take_settle_burst(true, burst, true) {
                    fired.push(frame_idx);
                    burst_paths.push(super::super::prepare_burst_shot_path(&root, zone + 1, name, frame_idx).unwrap());
                }
            }
            assert_eq!(fired, vec![0, 1, 2, 3]);
            // Must NOT fire again during Phase::Fly.
            for i in 0..8 {
                assert_eq!(plan.take_fly(true, burst, i as f32 * 0.016), None);
            }
            // shots_on=false never fires even with burst > 0.
            plan.arm_burst(Some(BurstSchedule::Settle));
            assert_eq!(plan.take_settle_burst(false, burst, true), None);
        }
        let unique: std::collections::HashSet<_> = burst_paths.iter().collect();
        assert_eq!(burst_paths.len(), 8);
        assert_eq!(unique.len(), 8, "burst filenames must never clobber: {burst_paths:?}");
        assert_eq!(
            burst_paths[..4],
            [
                root.join("01_downtown-day_f00.png"),
                root.join("01_downtown-day_f01.png"),
                root.join("01_downtown-day_f02.png"),
                root.join("01_downtown-day_f03.png"),
            ]
        );
        assert_eq!(
            burst_paths[4..],
            [
                root.join("02_beach_f00.png"),
                root.join("02_beach_f01.png"),
                root.join("02_beach_f02.png"),
                root.join("02_beach_f03.png"),
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn burst_at_token_parses_and_overrides_yaw_snap() {
        let r = parse(
            "route test\n\
             zone snap-override 6\n\
             burst_at 1.25\n\
             p 0 0 0 0 0 -0.09\n\
             p 2.5 1 0 0 0 -0.09\n\
             p 2.55 2 0 0 0 3.05\n\
             p 6 3 0 0 0 3.05\n",
        )
        .unwrap();
        let z = &r.zones[0];
        assert_eq!(z.burst_at, Some(1.25));
        // Explicit burst_at must be honored verbatim in Phase::Fly and must NOT fire in Settle.
        let schedule = resolve_burst_schedule(z, 16);
        assert_eq!(schedule, Some(BurstSchedule::Fly(1.25)));

        let mut plan = ShotPlan::default();
        plan.arm_burst(schedule);
        assert_eq!(plan.take_settle_burst(true, 4, true), None);
        assert_eq!(plan.take_fly(true, 4, 0.0), None);
        assert_eq!(plan.take_fly(true, 4, 1.24), None);
        assert_eq!(plan.take_fly(true, 4, 1.25), Some(0));
        assert_eq!(plan.take_fly(true, 4, 1.27), Some(1));
        assert_eq!(plan.take_fly(true, 4, 1.29), Some(2));
        assert_eq!(plan.take_fly(true, 4, 1.31), Some(3));
        assert_eq!(plan.take_fly(true, 4, 1.33), None);

        // Out-of-zone or non-numeric burst_at is rejected; > zone.seconds clamps to zone.seconds.
        assert!(parse("burst_at 1.0\nzone a 5\np 0 0 0 0 0 0\np 5 1 0 0 0 0\n").is_err());
        assert!(parse("zone a 5\nburst_at nope\np 0 0 0 0 0 0\np 5 1 0 0 0 0\n").is_err());
        let clamped = parse("zone a 5\nburst_at 99\np 0 0 0 0 0 0\np 5 1 0 0 0 0\n").unwrap();
        assert_eq!(clamped.zones[0].burst_at, Some(5.0));
    }

    #[test]
    fn burst_starts_post_snap_on_instantaneous_yaw_jumps() {
        // 1) visual-audit Zone 10 (`traffic-lookback-snap`): 2.50 -> 2.55 s snap -> 2.63 s Fly start.
        let r_audit = parse(
            "route visual\n\
             zone traffic-lookback-snap 6\n\
             p 0 -957.895 310.802 23.170 -0.104720 -0.080582\n\
             p 1 -953.947 360.634 22.195 -0.104720 -0.094230\n\
             p 2.5 -946.826 435.178 18.082 -0.104720 -0.094570\n\
             p 2.55 -946.580 437.661 17.927 -0.104720 3.047022\n\
             p 6.0 -932.739 609.496 14.716 -0.104720 -0.095068\n",
        )
        .unwrap();
        let z_audit = &r_audit.zones[0];
        assert_eq!(z_audit.burst_at, None);
        assert_eq!(detect_yaw_snap_time(&z_audit.points), Some(2.55));
        let Some(BurstSchedule::Fly(start_audit)) = resolve_burst_schedule(z_audit, 16) else {
            panic!("expected Fly burst schedule on yaw-snap zone");
        };
        assert!((start_audit - 2.63).abs() < 1e-4, "expected 2.63, got {start_audit}");

        // Must stay idle in Settle and during the 2.50->2.55 snap, firing only post-snap (>= 2.63 s).
        let mut plan = ShotPlan::default();
        plan.arm_burst(Some(BurstSchedule::Fly(start_audit)));
        assert_eq!(plan.take_settle_burst(true, 8, true), None);
        assert_eq!(plan.take_fly(true, 8, 0.0), None);
        assert_eq!(plan.take_fly(true, 8, 2.50), None);
        assert_eq!(plan.take_fly(true, 8, 2.55), None);
        assert_eq!(plan.take_fly(true, 8, 2.62), None);
        let mut fired_t = Vec::new();
        for step in 0..12 {
            let t = 2.63 + step as f32 * 0.016;
            if let Some(idx) = plan.take_fly(true, 8, t) {
                fired_t.push((idx, t));
            }
        }
        assert_eq!(fired_t.len(), 8);
        assert!(fired_t.first().unwrap().1 >= 2.63, "burst must start post-snap");

        // 2) corner-smoke Zone 1 (`traffic-lookback-smoke`): 10.00 -> 10.05 s snap -> 10.13 s Fly start.
        let r_smoke = parse(
            "route corner-smoke\n\
             zone traffic-lookback-smoke 25\n\
             p 0 -957.895 310.802 23.170 -0.104720 -0.080582\n\
             p 10.0 -939.775 509.756 14.550 -0.104720 -0.073897\n\
             p 10.05 -939.775 509.756 14.550 -0.104720 3.067696\n\
             p 25.0 -909.145 858.155 24.144 -0.104720 -0.127985\n",
        )
        .unwrap();
        let z_smoke = &r_smoke.zones[0];
        assert_eq!(detect_yaw_snap_time(&z_smoke.points), Some(10.05));
        let Some(BurstSchedule::Fly(start_smoke)) = resolve_burst_schedule(z_smoke, 16) else {
            panic!("expected Fly burst schedule on corner-smoke yaw-snap zone");
        };
        assert!((start_smoke - 10.13).abs() < 1e-4, "expected 10.13, got {start_smoke}");

        // 3) Post-snap start clamps cleanly to zone.seconds if snap is near the end.
        let r_clamp = parse(
            "route edge\n\
             zone late-snap 3\n\
             p 0 0 0 0 0 0.0\n\
             p 2.95 1 0 0 0 0.0\n\
             p 2.98 2 0 0 0 3.10\n\
             p 3.0 3 0 0 0 3.10\n",
        )
        .unwrap();
        assert_eq!(resolve_burst_schedule(&r_clamp.zones[0], 8), Some(BurstSchedule::Fly(3.0)));
    }

    #[test]
    fn burst_uses_stationary_settle_for_smooth_zones_and_noop_when_disabled() {
        // Smooth slow 180-deg turn (>= 0.1 s), small fast wiggle (<= 1.5 rad), and continuous +/-PI wrap.
        let r = parse(
            "route smooth\n\
             zone gentle 10\n\
             p 0 0 0 0 0 0.0\n\
             p 1.0 1 0 0 0 3.10\n\
             p 1.05 2 0 0 0 -3.10\n\
             p 2.0 3 0 0 0 0.0\n\
             p 2.05 4 0 0 0 0.8\n\
             p 10.0 5 0 0 0 0.8\n",
        )
        .unwrap();
        let z = &r.zones[0];
        assert_eq!(detect_yaw_snap_time(&z.points), None);
        assert_eq!(resolve_burst_schedule(z, 16), Some(BurstSchedule::Settle));

        // Normal zone fires stationary Settle burst once and never again in Fly.
        let mut plan = ShotPlan::default();
        plan.arm_burst(resolve_burst_schedule(z, 4));
        assert_eq!(plan.take_settle_burst(true, 4, false), None);
        let settle_fired: Vec<usize> = (0..6).filter_map(|_| plan.take_settle_burst(true, 4, true)).collect();
        assert_eq!(settle_fired, vec![0, 1, 2, 3]);
        assert_eq!(plan.take_fly(true, 4, 0.0), None);
        assert_eq!(plan.take_fly(true, 4, 5.0), None);

        // Disabled burst (0) returns None and never triggers Settle burst or Fly burst.
        assert_eq!(resolve_burst_schedule(z, 0), None);
        plan.arm_burst(Some(BurstSchedule::Fly(2.0)));
        assert_eq!(plan.take_fly(true, 0, 2.5), None);
        assert_eq!(plan.take_fly(false, 16, 2.5), None);
        plan.arm_burst(Some(BurstSchedule::Settle));
        assert_eq!(plan.take_settle_burst(true, 0, true), None);
        assert_eq!(plan.take_settle_burst(false, 16, true), None);
    }

    #[test]
    fn hdr_bend_env_parsing_defaults_off_and_accepts_truthy_words() {
        for off in [None, Some(""), Some("   "), Some("0"), Some(" 0 "), Some("false"), Some("FALSE"), Some("off"), Some("no"), Some("2"), Some("invalid")] {
            assert!(!super::super::parse_hdr_bend(off), "expected false for {off:?}");
        }
        for on in [Some("1"), Some(" 1 "), Some("true"), Some("TRUE"), Some("True"), Some("on"), Some("ON"), Some("yes"), Some("Yes")] {
            assert!(super::super::parse_hdr_bend(on), "expected true for {on:?}");
        }
    }
}
