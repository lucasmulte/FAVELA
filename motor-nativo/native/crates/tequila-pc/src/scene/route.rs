//! Golden Hour's bench route (`LARP_BENCH_ROUTE=<file>`) on this engine: a fixed flight, timed frame by frame. `route/bench.rs` is
//! larp-frontier's `larp-script/src/gameplay/bench.rs` as Golden Hour has it, not changed (GPL-3.0-or-later), so both builds are measured by the
//! same code. This file gives it what it asks of its host. The camera is the scene's own ([`super::camera`]); the rest are the title's natives.
//!
//! Ported from Golden Hour (SenorFinn, GPL-3.0-or-later) via LarpSandwich Native (MishuMocha, GPL-3.0-or-later); the bench route itself is
//! larp-frontier's (CuddlyBlanket and contributors, GPL-3.0-or-later). Added here: `LARP_BENCH_END=quit` (also `LARP_SCENE_END=quit`) ends
//! the title cleanly after the route (exit code 0, logs and `LARP_FRAME_TIMES_CSV` flushed), and the route's phase/zone is given to
//! [`crate::render::frame_times`].
//!
//! A run: `bin\larp.exe -skipToIIS` with `LARP_BENCH_ROUTE=<route file>` (and optionally `LARP_BENCH_END=quit`,
//! `LARP_FRAME_TIMES_CSV=<csv>`, `LARP_BENCH_SHOTS=1` + `LARP_SCREENSHOTS=<dir>`). `-skipToIIS` skips the title's intro; the title still has
//! to reach the world (a save in `LARP_DATA_DIR`/the player's data folder, and `LARP_INPUT_SCRIPT` with `menu` steps pressing A if it rests
//! in its menus). The route waits for `PLAYER_PED_ID` and `IS_SCREEN_FADED_IN`, then starts its first zone.
//! Without `LARP_BENCH_ROUTE` none of this is installed.
use std::cell::Cell;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{
    AtomicBool, AtomicU64, AtomicUsize,
    Ordering::{AcqRel, Acquire, Relaxed, Release},
};

use super::camera::{self, Pose};
use super::natives::{Native, Natives};
use super::world::{World, cells};

mod bench;

const PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
static HALTED: AtomicBool = AtomicBool::new(false);
/// `LARP_BENCH_END=quit` (or `LARP_SCENE_END=quit`): end the title after the route.
static QUIT: AtomicBool = AtomicBool::new(false);
/// Optional burst context `(zone_index_1based, zone_name, frame_index_0based)` when `LARP_BENCH_BURST` is enabled;
/// `None` preserves the stock single-shot `zoneNN.png` naming.
static SHOT_HOOK: OnceLock<fn(Option<(usize, &str, usize)>)> = OnceLock::new();

thread_local! {
    /// The natives of the tick under way. Only non-null while [`tick`] is on the call stack;
    /// cleared unconditionally on exit or unwind by [`NowGuard`].
    static NOW: Cell<*const Natives<'static>> = const { Cell::new(std::ptr::null()) };
    /// Where the player was told to stand last.
    static STOOD: Cell<[f32; 3]> = const { Cell::new([0.0; 3]) };
    static POSE: Cell<Pose> = const { Cell::new(Pose { at: [0.0; 3], pitch: 0.0, heading: 0.0, fov: 50.0 }) };
}

/// Clears `NOW` when [`tick`] returns or unwinds so the TLS pointer never dangles.
struct NowGuard;

impl Drop for NowGuard {
    fn drop(&mut self) {
        NOW.with(|now| now.set(std::ptr::null()));
    }
}

fn log(text: &str) {
    tracing::info!("{text}");
}

fn point(xy: u64, z: u64) -> [f32; 3] {
    [f32::from_bits(xy as u32), f32::from_bits((xy >> 32) as u32), f32::from_bits(z as u32)]
}

/// The turn as the route has it (radians: pitch, roll, heading), as the scene's camera wants it.
fn turned(pose: Pose, turn: [f32; 3]) -> Pose {
    Pose { pitch: turn[0].to_degrees(), heading: turn[2].to_degrees(), ..pose }
}

/// What `bench.rs` calls the title's natives by. Its camera is one of the scene's, so what it asks of a camera goes there.
fn call(hash: u64, args: &[u64]) -> Option<[u64; 4]> {
    let now = NOW.with(Cell::get);
    if now.is_null() {
        return None;
    }
    // SAFETY: `NOW` is thread-local, points to the live `&Natives<'_>` parameter of the enclosing
    // `tick()` frame on this thread, and is cleared before `tick()` returns by `NowGuard`. `Natives`
    // only borrows `static HOOK` by shared reference, so no aliasing mutability occurs.
    let n = unsafe { &*now };
    let show = |pose: Pose| {
        POSE.with(|p| p.set(pose));
        camera::show(n, &pose).map_err(|why| tracing::error!("bench route: {why}")).ok()
    };
    let (native, argc, retc) = match hash {
        // CREATE_CAMERA_WITH_PARAMS: kind, place, turn, field of view.
        0xD81D_29F4_6746_6460 => {
            if args.len() < 6 {
                return None;
            }
            let pose = Pose { at: point(args[1], args[2]), fov: f32::from_bits(args[5] as u32), ..POSE.with(Cell::get) };
            return show(turned(pose, point(args[3], args[4]))).map(|()| [1, 0, 0, 0]);
        }
        // SET_CAM_COORD, SET_CAM_ROT (always one after the other).
        0x611B_6219_0611_82BE => {
            if args.len() < 3 {
                return None;
            }
            POSE.with(|p| p.set(Pose { at: point(args[1], args[2]), ..p.get() }));
            return Some([0; 4]);
        }
        0xF528_78E6_9C20_597E => {
            if args.len() < 3 {
                return None;
            }
            return show(turned(POSE.with(Cell::get), point(args[1], args[2]))).map(|()| [0; 4]);
        }
        // SET_CAM_ACTIVE, RENDER_SCRIPT_CAMS, DESTROY_CAM.
        0x9EC7_FF37_78D6_A435 | 0x1B6B_D1B0_CCD7_EE98 => return Some([0; 4]),
        0x2802_AEBA_B198_1F49 => {
            camera::end(n);
            return Some([0; 4]);
        }
        PLAYER_PED_ID => (Native::PlayerPedId, 0, 2),
        0x0430_B50D_C806_5BD9 => (Native::IsScreenFadedIn, 0, 1),
        0x04D2_1127_C5AD_3A60 => (Native::SetClockTime, 4, 0),
        0x01F6_A4A5_A6E8_B0E5 => (Native::SetWeatherType, 7, 0),
        0x99BA_BF1D_DA09_1077 => (Native::SetFocusPosAndVel, 4, 0),
        0x1B6C_1041_7933_5083 => (Native::ClearFocus, 0, 0),
        0x294E_68AB_8261_0485 => (Native::FreezeEntityPosition, 3, 0),
        _ => return None,
    };
    if args.len() > 16 {
        return None;
    }
    let r = n.call(native, &mut cells(args), argc, retc);
    Some([r.0[0], r.0[1], 0, 0])
}

fn asked_from(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty())
}

/// A route is asked for.
pub(super) fn asked() -> bool {
    // (FAVELA's own benchmark has the same variable.)
    asked_from(std::env::var_os("LARP_BENCH_ROUTE").as_deref()) && !crate::funcoes::bench::asked()
}

/// Creates `folder` if missing and returns the `zoneNN.png` path for 1-based `index`.
fn prepare_shot_path(folder: &Path, index: usize) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    Ok(folder.join(format!("zone{index:02}.png")))
}

/// Sanitizes a route zone name for use in screenshot filenames.
fn sanitize_zone_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if clean.is_empty() { String::from("zone") } else { clean }
}

/// Creates `folder` if missing and returns the `<zoneNN>_<zone>_f<frameNN>.png` path for burst capture
/// (`LARP_BENCH_SHOTS=1` + `LARP_BENCH_BURST=<N>`).
fn prepare_burst_shot_path(folder: &Path, zone_index: usize, zone_name: &str, frame_index: usize) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let safe = sanitize_zone_name(zone_name);
    Ok(folder.join(format!("{zone_index:02}_{safe}_f{frame_index:02}.png")))
}

/// Returns a strictly monotonically increasing target swapchain frame number (`>= base` and `> prev`)
/// so consecutive burst ticks never capture the same frame twice.
fn next_burst_frame_from(last: &AtomicU64, base: u64) -> u64 {
    last.try_update(AcqRel, Acquire, |prev| Some(base.max(prev.saturating_add(1))))
        .map(|prev| base.max(prev.saturating_add(1)))
        .unwrap_or(base)
}

/// Parses `LARP_BENCH_HDR_BEND`: `"1"`, `"true"`, `"on"`, `"yes"` (trimmed, ASCII case-insensitive)
/// enable HDR >203 nits highlight shoulder compression (`photo = true` / `bend = true`);
/// unset/empty/`"0"`/`"false"`/other default to `false` (preserving stock single-shot encoding).
fn parse_hdr_bend(raw: Option<&str>) -> bool {
    let Some(v) = raw.map(str::trim) else {
        return false;
    };
    v == "1"
        || v.eq_ignore_ascii_case("true")
        || v.eq_ignore_ascii_case("on")
        || v.eq_ignore_ascii_case("yes")
}

/// `LARP_BENCH_HDR_BEND=1`: enables HDR >203 nits highlight shoulder compression (`KNEE = 0.5`)
/// on benchmark screenshots instead of hard-clipping to white. Parsed once on first shot
/// (zero per-frame env lookup; zero overhead when `LARP_BENCH_SHOTS` is unset).
fn hdr_bend() -> bool {
    static BEND: OnceLock<bool> = OnceLock::new();
    *BEND.get_or_init(|| parse_hdr_bend(std::env::var("LARP_BENCH_HDR_BEND").ok().as_deref()))
}

/// `LARP_BENCH_SHOTS=1`: the picture of each zone goes to `LARP_SCREENSHOTS`, as Golden Hour's do, by the zones' order.
/// When `LARP_BENCH_BURST=<N>` is active (`burst = Some(...)`), saves `N` consecutive native swapchain PNGs per zone
/// as `<zoneNN>_<zone>_f<frameNN>.png` without overwriting earlier frames.
fn shot(burst: Option<(usize, &str, usize)>) {
    static TAKEN: AtomicUsize = AtomicUsize::new(0);
    static LAST_BURST_FRAME: AtomicU64 = AtomicU64::new(0);
    let Some(folder) = std::env::var_os("LARP_SCREENSHOTS").filter(|v| !v.is_empty()).map(PathBuf::from) else {
        return;
    };
    let bend = hdr_bend();
    match burst {
        None => {
            let index = TAKEN.fetch_add(1, Relaxed) + 1;
            match prepare_shot_path(&folder, index) {
                Ok(path) => {
                    crate::render::pictures::want_with_photo(&path, bend);
                }
                Err(why) => {
                    tracing::warn!("bench route: could not create screenshot folder {}: {why}", folder.display());
                }
            }
        }
        Some((zone_index, zone_name, frame_index)) => {
            match prepare_burst_shot_path(&folder, zone_index, zone_name, frame_index) {
                Ok(path) => {
                    let base = crate::render::pictures::next_frame();
                    let target = next_burst_frame_from(&LAST_BURST_FRAME, base);
                    crate::render::pictures::keep_with_photo(&path, target, false, bend);
                }
                Err(why) => {
                    tracing::warn!("bench route: could not create screenshot folder {}: {why}", folder.display());
                }
            }
        }
    }
}

/// `LARP_BENCH_END=quit`: the title ends after the route. (`LARP_SCENE_END=quit` is taken as the same wish.)
fn quits() -> bool {
    let end = if std::env::var_os("LARP_BENCH_END").is_some_and(|v| !v.is_empty()) {
        larp_core::switch::word("LARP_BENCH_END", &["quit", "stay"])
    } else {
        larp_core::switch::word("LARP_SCENE_END", &["quit", "stay"])
    };
    end == Some("quit")
}

pub(super) fn load() {
    let _ = SHOT_HOOK.set(shot);
    let quit = quits();
    QUIT.store(quit, Release);
    if quit {
        tracing::info!("bench route: the title ends when the route does (LARP_BENCH_END=quit)");
    }
    bench::load();
}

/// The title ends after the route has finished (or failed): logs and the frame-time CSV are flushed by [`crate::system::end`].
fn end_if_asked() {
    if QUIT.load(Acquire) && QUIT.swap(false, AcqRel) {
        tracing::info!("bench route: the title ends (LARP_BENCH_END=quit)");
        crate::render::frame_times::flush();
        crate::system::end("the bench route has ended");
    }
}

/// Each script tick.
pub(super) fn tick(n: &Natives<'_>) {
    if bench::take_done() {
        end_if_asked();
        return;
    }
    if !bench::on() {
        return;
    }
    if n.idle_camera() {
        n.end_idle_camera();
    }
    // (The save's place, for a route that is to look at it.)
    let shown = n.call(Native::IsScreenFadedIn, &mut cells(&[]), 0, 1).0[0] & 0xFF != 0;
    let player = n.player();
    let at = if shown && player != [0, 0] { n.coords(player) } else { [0.0; 3] };
    if at != [0.0; 3] && (0..3).any(|i| (at[i] - STOOD.with(Cell::get)[i]).abs() > 1.0) {
        STOOD.with(|s| s.set(at));
        tracing::info!("bench route: the player stands at {:.2} {:.2} {:.2}", at[0], at[1], at[2]);
    }
    {
        NOW.with(|now| now.set(std::ptr::from_ref(n).cast()));
        let _guard = NowGuard;
        bench::tick();
    }
    if bench::take_done() {
        end_if_asked();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asked_is_off_when_unset_or_empty_and_on_when_set() {
        assert!(!asked_from(None));
        assert!(!asked_from(Some(OsStr::new(""))));
        assert!(asked_from(Some(OsStr::new("route.txt"))));
    }

    #[test]
    fn turned_converts_radians_to_degrees() {
        let base = Pose { at: [1.0, 2.0, 3.0], pitch: 0.0, heading: 0.0, fov: 50.0 };
        let out = turned(base, [std::f32::consts::FRAC_PI_4, 0.5, std::f32::consts::FRAC_PI_2]);
        assert!((out.pitch - 45.0).abs() < 1e-4);
        assert!((out.heading - 90.0).abs() < 1e-4);
        assert_eq!(out.at, base.at);
        assert_eq!(out.fov, base.fov);
    }

    #[test]
    fn prepare_shot_path_creates_missing_directory_and_formats_zone_names() {
        let root = std::env::temp_dir().join(format!("tequila-route-shots-{}", std::process::id()));
        let nested = root.join("sub").join("shots");
        let _ = std::fs::remove_dir_all(&root);
        assert!(!nested.exists());

        let first = prepare_shot_path(&nested, 1).expect("create missing dir");
        assert!(nested.is_dir());
        assert_eq!(first, nested.join("zone01.png"));

        let tenth = prepare_shot_path(&nested, 10).expect("reuse existing dir");
        assert_eq!(tenth, nested.join("zone10.png"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn burst_shot_paths_are_unique_and_frames_are_monotonic() {
        let root = std::env::temp_dir().join(format!("tequila-route-burst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        let mut seen = std::collections::HashSet::new();
        for (zone_idx, zone_name) in [(1, "traffic-lookback-snap"), (2, "downtown/wet:night")] {
            for frame_idx in 0..4 {
                let path = prepare_burst_shot_path(&root, zone_idx, zone_name, frame_idx).expect("burst path");
                assert!(seen.insert(path.clone()), "duplicate burst filename: {}", path.display());
            }
        }
        assert!(seen.contains(&root.join("01_traffic-lookback-snap_f00.png")));
        assert!(seen.contains(&root.join("01_traffic-lookback-snap_f03.png")));
        assert!(seen.contains(&root.join("02_downtown_wet_night_f00.png")));
        assert!(seen.contains(&root.join("02_downtown_wet_night_f03.png")));

        // Monotonic frame scheduler guarantees distinct consecutive swapchain frames even when base repeats.
        let last = AtomicU64::new(0);
        let frames: Vec<u64> = [100, 100, 100, 101, 105].into_iter().map(|b| next_burst_frame_from(&last, b)).collect();
        assert_eq!(frames, vec![100, 101, 102, 103, 105]);

        let _ = std::fs::remove_dir_all(&root);
    }
}
