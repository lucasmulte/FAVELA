//! FAVELA: the title's script tick, for the benchmark and the launcher's previews ([`crate::funcoes`]). They have no hand on the title's natives
//! themselves: what they ask goes through here, on the script thread whose tick it is.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::{AcqRel, Acquire, Relaxed, Release}};

use super::camera;
use super::natives::{BenchNative, Native, Natives};
use super::world::{World as _, cells, vector};
use crate::funcoes::bench::anchor::Reached;
use crate::funcoes::bench::camera::Titulo;
use crate::funcoes::bench::route::{Density, Pose};
use crate::funcoes::bench::{self, motor};
use crate::funcoes::previas;

/// The script tick is placed, for one of them.
static PLACED: AtomicBool = AtomicBool::new(false);
static TICKS: AtomicU64 = AtomicU64::new(0);
/// The title's idle camera was seen since that was last asked.
static IDLE: AtomicBool = AtomicBool::new(false);

/// Whether one of them runs in this start.
pub(crate) fn asked() -> bool {
    bench::asked() || previas::asked()
}

pub(crate) fn ticks() -> bool {
    PLACED.load(Acquire)
}

pub(crate) fn count() -> u64 {
    TICKS.load(Relaxed)
}

pub(crate) fn idle_seen() -> bool {
    IDLE.swap(false, AcqRel)
}

/// Before the title runs: the hook, the camera and the title's own functions compared. Without them the run ends by itself and says why.
pub(super) fn install(base: usize, info: &larp_pe::ImageInfo) {
    motor::check(base);
    let camera = || if bench::asked() { camera::install(base, info.size_of_image as usize) } else { Ok(()) };
    match super::natives::install(crate::title::BUILD, base, info).and_then(|()| camera()) {
        Ok(()) => PLACED.store(true, Release),
        Err(why) => tracing::error!("bench: the title's script tick is not there: {why}"),
    }
}

/// Each script tick.
pub(super) fn tick(n: &Natives<'_>) {
    if !PLACED.load(Acquire) {
        return;
    }
    TICKS.fetch_add(1, Relaxed);
    if motor::idle_camera_is_kept_away() && n.idle_camera() {
        IDLE.store(true, Release);
        n.end_idle_camera();
    }
    if !bench::asked() {
        return;
    }
    motor::weather_step();
    if let Some((hour, minute)) = motor::clock_due() {
        n.set_clock(hour, minute);
    }
    bench::camera::tick(&Title(n));
}

struct Title<'a>(&'a Natives<'a>);

impl Title<'_> {
    fn of_player(&self, native: BenchNative) -> Option<u32> {
        let me = self.0.player();
        (me != [0, 0]).then(|| self.0.bench(native, &mut cells(&me), 2, 1)).flatten().map(|r| r.0[0] as u32)
    }
}

fn three(c: &[u64; 16]) -> [f32; 3] {
    [f32::from_bits(c[0] as u32), f32::from_bits((c[0] >> 32) as u32), f32::from_bits(c[1] as u32)]
}

impl Titulo for Title<'_> {
    fn show(&self, pose: &Pose) -> Result<(), String> {
        camera::show(self.0, &camera::Pose { at: pose.pos, pitch: pose.rot_deg[0], heading: pose.rot_deg[2], fov: pose.fov.clamp(1.0, 130.0) })
    }
    fn end_camera(&self) {
        camera::end(self.0);
    }
    fn rendered(&self) -> Option<[f32; 3]> {
        self.0.camera()
    }
    fn switching(&self) -> bool {
        self.0.bench(BenchNative::IsPlayerSwitchInProgress, &mut cells(&[]), 0, 1).is_some_and(|r| r.0[0] & 0xFF != 0)
    }
    fn focus(&self, at: [f32; 3], speed: [f32; 3]) {
        let (at, speed) = (vector(at), vector(speed));
        self.0.call(Native::SetFocusPosAndVel, &mut cells(&[at[0], at[1], speed[0], speed[1]]), 4, 0);
    }
    fn clear_focus(&self) {
        self.0.call(Native::ClearFocus, &mut cells(&[]), 0, 0);
    }
    fn density(&self, d: &Density) {
        for (native, share) in [
            (Native::SetVehicleDensityThisFrame, d.vehicles),
            (Native::SetRandomVehicleDensityThisFrame, d.random_vehicles),
            (Native::SetParkedVehicleDensityThisFrame, d.parked),
            (Native::SetPedDensityThisFrame, d.peds),
            (Native::SetScenarioPedDensityThisFrame, d.scenario_peds),
        ] {
            if let Some(share) = share {
                self.0.call(native, &mut cells(&[u64::from(share.to_bits())]), 1, 0);
            }
        }
    }
    fn rain(&self, rain: f32) {
        self.0.bench(BenchNative::SetRain, &mut cells(&[u64::from(rain.to_bits())]), 1, 0);
    }
    fn collision(&self, at: [f32; 3]) {
        motor::request_collision(at);
    }
    fn ground_map(&self, x: f32, y: f32) -> Option<f32> {
        motor::ground_map(x, y)
    }
    fn put_player(&self, at: [f32; 3]) -> bool {
        motor::put_player(at)
    }
    fn hold_player(&self, still: bool) -> bool {
        motor::hold_player(still)
    }
    fn show_player(&self, on: bool) {
        let me = self.0.player();
        if me != [0, 0] && self.0.player_shown(me) != on {
            self.0.player_visible(me, on);
        }
    }
    fn turn_player(&self, radians: f32) {
        let me = self.0.player();
        if me != [0, 0] {
            self.0.bench(BenchNative::SetEntityHeading, &mut cells(&[me[0], me[1], u64::from(radians.to_bits())]), 3, 0);
        }
    }
    fn radar(&self, on: bool) -> bool {
        self.0.bench(BenchNative::SetShowMinimapOverride, &mut cells(&[u64::from(on)]), 1, 0).is_some()
    }
    fn player(&self) -> Option<[f32; 3]> {
        motor::player_position()
    }
    fn in_vehicle(&self) -> Option<bool> {
        motor::in_vehicle()
    }
    fn reached(&self) -> Reached {
        let pos = motor::player_position();
        let interior = self.of_player(BenchNative::GetInteriorFromEntity);
        let of_interior = |native: BenchNative| interior.and_then(|i| self.0.bench(native, &mut cells(&[u64::from(i)]), 1, 1)).map(|r| r.0[0] & 0xFF != 0);
        let inside = of_interior(BenchNative::IsValidInterior);
        Reached {
            pos,
            heading: self.of_player(BenchNative::GetEntityHeading).map(|h| f32::from_bits(h).to_degrees().rem_euclid(360.0)).filter(|h| h.is_finite()),
            in_vehicle: motor::in_vehicle(),
            // (From half a metre over the player's place: under a roof, the floor.)
            ground: pos.and_then(|[x, y, z]| motor::ground_under([x, y, z + 0.5])),
            interior: interior.map(|i| i as i32),
            inside,
            interior_ready: if inside == Some(true) { of_interior(BenchNative::IsInteriorReady) } else { None },
            room: self.of_player(BenchNative::GetRoomKeyFromEntity),
            camera: self.0.camera(),
            camera_rot: self.0.bench(BenchNative::GetFinalRenderedCamRot, &mut cells(&[2]), 1, 2).map(|r| three(&r.0)),
        }
    }
}
