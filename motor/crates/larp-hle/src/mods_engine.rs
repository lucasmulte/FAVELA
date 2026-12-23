//! What carries out the orders of the mods ([`crate::mods`]): the title's
//! own functions, called on a thread of the title's that has its task
//! queues, in the queue the title's own cheats are run in.
//!
//! The title hands work to a thread's queues with one function,
//! `queue(phase, closure)`, called from some 2,300 places by its update and
//! its workers. The loader puts [`queue_called`] in front of it
//! (`apps/larp/src/hooks.rs`). When the menu has given an order, or a
//! switch that is on is due to be set again, the first such call on a
//! thread with queues hands the title a closure of ours for phase 4, and
//! the title runs it there: [`run`], which is where every function of the
//! title's is called. Nothing is called from the menu's thread, nor from
//! any thread without the title's queues and thread-local block.
//!
//! `LARP_MODS_TICK=1`: the orders are carried out at the start of the
//! title's game tick instead ([`tick`], from the tick's hook), on the update
//! thread, without the queue. Untried, as is the queue: the first run in
//! the title is the test of both.
//!
//! Ported, with changes, from ReVIctory (`crates/victory-hle/src/title_cheats.rs`
//! and `crates/victory-loader/src/queue_hook.rs`: the queue, its closure,
//! the test for a thread's queues) and from XTrainerVI, a modified Z-ROX by
//! Zettrox (`crates/xtvi-rt/src/engine.rs`: what each function takes and
//! what a mod calls), both GPL-3.0-or-later. Changed on 2026-12-09 for
//! FAVELA: the title's bytes are not kept (hashes of the user's own copy,
//! [`crate::mods::Site`]), the orders come from the F10 menu, the queue's
//! function is reached through the loader's detour.
//!
//! Some deeds take more than one call of ours: a vehicle whose model still
//! loads, a teleport whose ground is not there yet, a weather to let go once
//! there is a player again. Those wait in [`Pending`], each with its own
//! [`Wait`] (how often it is tried, and for how long), and while any waits
//! the call-ins wake for it as they do for an order. A deed that runs out
//! of time, or whose player is gone, or that "all off" finds waiting, is
//! given up with what it held given back (the model's request; the place
//! the player was at).
//!
//! Story mode only. None of the title's cheat table is used (it marks the
//! profile as having cheated): the functions are called themselves.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use crate::mods::{self, MODS, Order, Site, sites};

/// `queue(phase, closure)`: the closure goes to the calling thread's task
/// queue for `phase`, or runs at once when the thread is in that phase.
pub const QUEUE: Site = Site { name: "RunInPhase", rva: 0x002E_5B80, hash: 0xb0cd_e913_e0ec_c356 };
/// How many bytes of [`QUEUE`] its first whole instructions take (four
/// pushes): what a detour moves.
pub const QUEUE_DISPLACED: usize = 5;
/// The copy of a closure whose capture is four bytes, and a function that
/// does nothing: a closure's `manage` and `finish`.
const COPY_U32: Site = Site { name: "ClosureCopyU32", rva: 0x013B_41F0, hash: 0x8eb4_9ff4_e214_6cd7 };
const NOTHING: Site = Site { name: "Nothing", rva: 0x0000_4380, hash: 0x8eec_b4fe_296a_b9aa };
/// The queue the title's own cheats go to.
const PHASE: i32 = 4;
/// `[+0xAB56E40 + 4 * phase]`: the queue a phase without one of its own uses.
const PHASE_FALLBACK: usize = 0x0AB5_6E40;
/// In a thread's block of the title's thread-local data: whether it is set
/// up, and its table of queues.
const TLS_READY: usize = 0x8;
const TLS_QUEUES: usize = 0x1400;

/// The local player's person (a pointer; 0 while loading and in menus), and
/// an entity's id in it.
const PLAYER: usize = 0x0AB5_6E38;
const ENTITY_ID: usize = 0x9C;
/// The vehicle the player is in (a pointer; 0 on foot).
const PLAYER_VEHICLE: usize = 0x0AB7_60C8;
/// A person's states of dying: from this on a heal does not bring it back.
const DOWNED: u8 = 4;
const DYING: u8 = 5;
/// The kinds of damage a person has a multiplier for.
const DAMAGE_KINDS: i32 = 19;
/// In an inventory: what the infinite-ammo functions take.
const INVENTORY_QUERY: usize = 0x190;
/// In a person's component 15: its flags, and "the clip is never used up".
const COMPONENT_15_FLAGS: usize = 0x15D4;
const INFINITE_CLIP: u32 = 0x800;
/// The config flag "stamina never drains".
const FLAG_INFINITE_STAMINA: u32 = 540;
/// In a player's component 51: how fast it runs (1.0 as the title has it).
const RUN_MULTIPLIER: usize = 0x1C0;
const FAST_RUN: f32 = 1.5;
/// The most stars the title gives.
const MOST_WANTED: i32 = 6;
/// The clock: its hour (an `i32`).
const CLOCK_HOUR: usize = 0x0AB5_CDC0 + 0x10;
/// The hours "next time of day" goes through.
const HOURS: [i32; 4] = [8, 12, 19, 0];
/// Not 0 while another system of the title's owns the time scale.
const TIME_WARP_BLOCKED: usize = 0x098F_8278;
const SLOW: f32 = 0.3;
/// The switches that are on are set again this often: a mission, or a new
/// person after a death, undoes them.
const AGAIN_MS: u64 = 1000;
/// The most stars "one star more" sets: the title's own most ([`MOST_WANTED`],
/// as `wanted.rs` reads levels up to it), which is not raised.
const MOST_STARS: u32 = MOST_WANTED as u32;

// Vehicles (XTrainerVI `xtvi-rt/src/engine.rs` `set_vehicle_damage_proof`,
// `set_forward_speed`, `flip_upright`, and ReVIctory `title_cheats.rs`
// `set_vehicle_godmode`; GPL-3.0-or-later: the places, the offsets and what
// each function is for. Added for FAVELA on 2026-12-10.)
/// In an entity: its kind (a byte), 2 for a vehicle.
const ENTITY_KIND: usize = 0x30;
const KIND_IS_VEHICLE: u8 = 2;
/// The entities' component world (a pointer) the health component's maker
/// takes (the same place in both sources).
const ECS_WORLD: usize = 0x0AB5_6E30;
/// In a vehicle's health component: the bits that make it take no damage.
const VEHICLE_DAMAGE_PROOF: usize = 0x2B0;
const DAMAGE_PROOF_ALL: u8 = 0b111;
/// In an entity's table of functions: the one that turns it.
const VTABLE_SET_HEADING: usize = 0x180;
/// The speed the boost gives a vehicle along the way it faces, in m/s
/// (about 160 km/h).
const BOOST: f32 = 45.0;

// The weather (XTrainerVI `engine.rs` `set_weather_now`, ReVIctory
// `title_cheats.rs`; GPL-3.0-or-later).
/// How many kinds of weather the title has (a `u32`), and the one held
/// (an `i32`; -1 with the title's own cycle).
const WEATHER_COUNT: usize = 0x0AB4_5E80;
const WEATHER_FORCED: usize = 0x0AB4_61CC;
/// The kinds "next weather" goes through, by the hash of their names, in
/// the menu's order ([`mods::WEATHERS`]). One the title does not have is
/// passed over.
const WEATHERS: [u32; 15] = {
    let mut all = [0u32; 15];
    let mut i = 0;
    while i < 15 {
        all[i] = mods::WEATHERS[i].1;
        i += 1;
    }
    all
};

// The pools of persons and of vehicles, and an entity (XTrainerVI
// `xtvi-layout/src/game.rs` and `engine.rs` `clear_area`; GPL-3.0-or-later).
const PED_POOL: usize = 0x0ABB_6918;
const VEHICLE_POOL: usize = 0x0ABB_E8C8;
/// In a pool: where its slots are, a slot's size, how many there are and
/// how many are taken, the slots' flags (a `u32` each) and the bits of them
/// that are all set in a slot that is taken.
const POOL_STORAGE: usize = 0x00;
const POOL_STRIDE: usize = 0x08;
const POOL_CAPACITY: usize = 0x0C;
const POOL_USED: usize = 0x10;
const POOL_FLAGS: usize = 0x28;
const POOL_LIVE_MASK: usize = 0x30;
/// No pool of the title's is larger: one that says it is, is not read.
const MOST_SLOTS: usize = 1 << 17;
/// In an entity: its place (`f32` x, y, z within a cell, then the cell's
/// x and y as `i16`; a cell is [`POSITION_CELL`] wide), and what it is of
/// the world's population (bits 18 to 21: 1 to 5 is the street's own).
const ENTITY_POSITION: usize = 0x70;
const POSITION_CELL: f32 = 32.0;
const ENTITY_POPULATION: usize = 0xE8;
/// "Clear the area": how far, and the most taken away at one press (a
/// person's removal does work at once, next to the title's own threads).
const CLEAR_RADIUS: f32 = 60.0;
const MOST_VEHICLES: usize = 30;
const MOST_PEDS: usize = 10;

// A vehicle from the factory (ReVIctory `spawn_vehicle_by_hash`;
// GPL-3.0-or-later).
/// A model's id that is no model's.
const NO_MODEL: u32 = 0x3F_FFFF;
/// In a model: what it is a model of (its low three bits; 5 a vehicle),
/// and the bottom of its box.
const MODEL_KIND: usize = 153;
const KIND_VEHICLE: u64 = 5;
const MODEL_BOTTOM: usize = 0x38;
/// In a person: the way it faces, in the plane (two `f32`).
const FORWARD: usize = 0x50;
/// In an entity (a vehicle the factory made, the player's person): bit 0
/// holds it still. (ReVIctory `title_cheats.rs` 28-29, `set_entity_frozen`,
/// GPL-3.0-or-later; for a person not seen in the game yet. The byte is the
/// low one of [`ENTITY_POPULATION`]'s word, whose bits 18 to 21 it leaves.)
const ENTITY_FROZEN: usize = 0xE8;
/// The vehicle's description for the factory: its size here (the larger of
/// the two sources').
const DESC_LEN: usize = 0x800;
/// How far in front of the player the vehicle is put (nobody is seated).
const AHEAD: f32 = 6.5;
/// After a vehicle is asked of the factory, no other is for this long: the
/// factory answers later, and two asked for at once stand in one place.
const SPAWN_GAP_MS: u64 = 1500;
/// The pool keeps more than this many slots free, or no vehicle is asked for.
const SPARE_VEHICLES: u64 = 4;
/// A model is waited for this long, looked at this often.
const MODEL_WAIT_MS: u64 = 8000;
const MODEL_STEP_MS: u64 = 250;
/// The models "spawn a vehicle" goes through, by the 64-bit hash of their
/// names: sanchez, ambulance, banshee, buffalo, dominator, coquette, sultan,
/// granger, maverick. (The names are those of the scripthook-vi / modpapi
/// name lists, CC BY 4.0; the first is also one of the title's own.) One the
/// title does not have is passed over.
const VEHICLES: [u64; 9] = [
    0x10D3_23D5_55AC_74DB,
    0x3B06_70BE_A710_2573,
    0x4892_BE1F_9E76_DE37,
    0x4A10_7770_FE63_D53A,
    0x01A1_AE9A_B238_0F78,
    0xEAAF_21F3_8026_627D,
    0x17E4_7FD6_41C9_4862,
    0x1226_EFAF_EE3C_CE80,
    0x7261_F9EA_A39B_720E,
];

// Weapons (XTrainerVI `add_weapon_item` and its request's layout;
// GPL-3.0-or-later).
/// The registry of items (a pointer; 0 until loaded), and the value that
/// says "no transaction".
const ITEMDEF_REGISTRY: usize = 0x0ABB_75A0;
const INV_TXN_NONE: usize = 0x0AB3_CD80;
/// In an item's record: what kind of item; a weapon's.
const ITEM_KIND: usize = 0x10;
const KIND_WEAPON: u32 = 0xE68A_4A98;
/// What the weapons' store gives for a weapon (`WeaponInfo_Find`) is an
/// entry, its information a pointer in it; in the information, the kinds of
/// rounds it takes (a pointer to a list of pointers) and how many there are
/// (a `u16`); in a kind's record (a pointer, in each of the list's), its
/// item's hash; in an item's record, its flags, whose bit 0 says it is
/// never given. A weapon whose rounds are no item to give (one held in the
/// hand, and the like) is asked for with none: the title refuses it with
/// any. (ReVIctory `weapon_entry_ammo_info` and `is_grantable_ammo_item`,
/// GPL-3.0-or-later; the title's own callers of `WeaponInfo_Find` go through
/// the entry's 0x28 and test the count at 0x118 too.)
const ENTRY_INFO: usize = 0x28;
const INFO_AMMO_LIST: usize = 0x110;
const INFO_AMMO_COUNT: usize = 0x118;
const AMMO_META: usize = 0x28;
const META_HASH: usize = 0x20;
const ITEM_FLAGS: usize = 0x18;
const ITEM_NOT_GIVEN: u64 = 1;
/// The request to add a weapon: its size, and in it the weapon, why it is
/// given (as one picked up), its rounds, and "any slot the title chooses".
/// Nothing else of it is set: not what would draw the weapon, nor what
/// would have it take the place of one carried.
const WEAPON_REQUEST_LEN: usize = 0x90;
const WEAPON_ANSWER_LEN: usize = 0x70;
const REQUEST_WEAPON: usize = 0x64;
const REQUEST_REASON: usize = 0x70;
const REQUEST_ROUNDS: usize = 0x74;
const REQUEST_SLOT: usize = 0x78;
const REASON_PICKUP: u32 = 0xBC93_F7C8;
const ANY_SLOT: u32 = 0xA121_2100;
const ROUNDS: i32 = 250;
/// What "give weapons" gives, by the hash of the item's name
/// (`WEAPONSPEC_<kind>_DEFAULT`; the kinds' names are those of the
/// scripthook-vi / modpapi name lists, CC BY 4.0): service pistol, hunting
/// rifle, micro SMG, pump-action shotgun, carbine, hunter sniper rifle, bat,
/// knife, grenade, molotov. One the title does not know, or will not let
/// the player carry now, is passed over.
const WEAPONS: [u32; 10] = [
    0x6370_1876,
    0x7708_0F3E,
    0x241C_85A2,
    0xF238_661C,
    0x298D_4E30,
    0x3DB0_3763,
    0x29E4_8687,
    0x6B99_2EEE,
    0xC24E_18BF,
    0x517A_B3F0,
];
/// Never given: the title's three hidden weapons, and the empty hands.
const NEVER_GIVEN: [u32; 4] = [0x86C4_F67D, 0x0621_0773, 0x3858_6BE1, 0x5595_784F];

// To the waypoint (XTrainerVI `teleport_to_waypoint` and `finish_teleport`;
// GPL-3.0-or-later).
/// The waypoints (a pointer), and in them the player's own: its blip (a
/// pointer; 0 with none), whether it is set (a byte), and its x and y.
const WAYPOINT_MGR: usize = 0x074F_C268;
const WAYPOINT_BLIP: usize = 0x08;
const WAYPOINT_X: usize = 0x14;
const WAYPOINT_Y: usize = 0x18;
const WAYPOINT_SET: usize = 0x2E;
const WAYPOINT_LEN: usize = 0x30;
/// No place of the title's world is farther than this from its middle.
const FAR: f32 = 100_000.0;
/// In an entity's table of functions: the one that moves it.
const VTABLE_SET_POSITION: usize = 0x178;
/// The player is held this far over the height map (or at the second
/// height, where the map has none) while the ground loads; the ground is
/// looked for from this far above that, and the player set this far above
/// what is found.
const HOLD_ABOVE: f32 = 10.0;
const HOLD_BLIND: f32 = 1000.0;
const PROBE_ABOVE: f32 = 50.0;
const ABOVE_GROUND: f32 = 1.0;
/// The ground is waited for this long, looked for this often.
const TELEPORT_WAIT_MS: u64 = 5000;
const TELEPORT_STEP_MS: u64 = 100;

// Cutscenes (XTrainerVI `read_scenes`, `is_cutscene`, `skip_cutscenes`;
// GPL-3.0-or-later).
/// The scenes' manager (a pointer) and its lock.
const ANIM_SCENE_MGR: usize = 0x0A9E_CAC8;
const ANIM_SCENE_LOCK: usize = 0x0800_3018;
/// In the manager: how many groups its map of scenes has (a `u32`), and
/// the groups. A group: a byte for each of its slots (from 0x80 on the slot
/// is empty), then the slots, each a scene's id (a `u32`) and, 8 bytes in,
/// the scene.
const SCENE_GROUP_COUNT: usize = 0x08;
const SCENE_GROUPS: usize = 0x10;
const GROUP_SLOTS: usize = 16;
const GROUP_LEN: usize = GROUP_SLOTS + GROUP_SLOTS * 16;
/// More groups than this is no map of scenes; no more scenes than this are
/// taken from it.
const MOST_GROUPS: usize = 64;
const MOST_SCENES: usize = 32;
/// In a scene: its definition, its state (6 starting, 7 leading in, 8
/// playing), its flags (a byte) and in them "skipped already". In a
/// definition: its flags (their low byte), and in them "can be skipped" and
/// "is a cutscene".
const SCENE_DEF: usize = 0x08;
const SCENE_STATE: usize = 0x43C;
const SCENE_FLAGS: usize = 0x496;
const SCENE_SKIPPED: u8 = 0x40;
const DEF_FLAGS: usize = 0x158;
const DEF_CUTSCENE: u8 = 0x04 | 0x40;

static BASE: AtomicUsize = AtomicUsize::new(0);
static TLS_BLOCK: OnceLock<fn() -> usize> = OnceLock::new();
/// Whether the closure's helpers are where build 1.0.2.1 has them.
static QUEUE_OK: AtomicBool = AtomicBool::new(false);
/// A closure of ours is with the title and has not run yet.
static HANDED: AtomicBool = AtomicBool::new(false);
/// When (in ms since the start) the switches are set again next.
static AGAIN_AT: AtomicU64 = AtomicU64::new(0);
/// Whether a closure's helpers are where build 1.0.2.1 has them: asked by
/// what hands the title closures of its own (the vehicle factory's).
static HELPERS_OK: AtomicBool = AtomicBool::new(false);
/// Where in [`WEATHERS`] and in [`VEHICLES`] the last press stopped
/// (`usize::MAX`: nowhere yet).
static WEATHER_AT: AtomicUsize = AtomicUsize::new(usize::MAX);
static SPAWN_AT: AtomicUsize = AtomicUsize::new(usize::MAX);
/// A weather of ours is held: "all off" lets it go.
static WEATHER_HELD: AtomicBool = AtomicBool::new(false);
/// When (in ms since the start) a vehicle was last asked of the factory; 0:
/// never.
static SPAWN_ASKED_MS: AtomicU64 = AtomicU64::new(0);
/// The deeds that are not done yet.
static PENDING: Mutex<Pending> =
    Mutex::new(Pending { spawn: None, teleport: None, weather: None, off: Vec::new(), enter: None, proofed: Vec::new(), scale: None });
/// When (in ms since the start) the first of them is due; 0 with none.
static PENDING_AT: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// `LARP_MODS_TICK=1`: on the game tick, not through the queue.
pub fn on_tick() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_MODS_TICK").is_some_and(|v| v == "1"))
}

/// The title's image is at `base` and one of the two call-ins is in place
/// (`queue`: the detour of [`QUEUE`]; else the game tick's): from now on
/// the menu's orders are carried out. `tls_block` gives the calling
/// thread's block of the title's thread-local data. False, and nothing is
/// carried out, where the closure's helpers are not build 1.0.2.1's.
pub fn start(base: usize, queue: bool, tls_block: fn() -> usize) -> bool {
    let helpers = mods::there(base, &COPY_U32) && mods::there(base, &NOTHING);
    if queue && !helpers {
        println!("mods           the queue's helpers are not where build 1.0.2.1 has them: no mod is carried out");
        return false;
    }
    let _ = TLS_BLOCK.set(tls_block);
    QUEUE_OK.store(queue && helpers, Ordering::Release);
    HELPERS_OK.store(helpers, Ordering::Release);
    BASE.store(base, Ordering::Release);
    mods::set_wired(true);
    // SAFETY: called while the image is installed, before any title thread
    // runs (`apps/larp` `hooks::mods`).
    unsafe { crate::mods_script::install(base, tls_block) };
    println!(
        "mods           orders are carried out {}",
        if queue { "in the title's task queue 4 (its own cheats' queue)" } else { "at the title's game tick (LARP_MODS_TICK=1)" }
    );
    crate::mods_prova::start();
    // FAVELA (14/12): the benchmark's camera route, with `LARP_BENCH_ROUTE` only.
    crate::bench::start();
    true
}

/// Whether there is something to do now: an order, switches due again, a
/// deed that is not done yet and is due its next try, or a job of the
/// script executor no script ran in time (dropped and said).
fn wanted() -> bool {
    if mods::orders_wait() || sized() || becoming() || crate::mods_script::overdue() || lists_pending() || crate::bench::camera::outside_wanted() || every_frame() {
        return true;
    }
    let (on, next) = (mods::any_on(), PENDING_AT.load(Ordering::Relaxed));
    (on || next != 0) && due(now_ms(), on, AGAIN_AT.load(Ordering::Relaxed), next)
}

/// The menu's lists are still looked at ([`crate::mods_lista`]), with the
/// command that answers there (else nothing is to be done for them).
fn lists_pending() -> bool {
    crate::mods_lista::pending() && crate::natives::handler("IS_MODEL_VALID").is_some() && player_present()
}

/// [`wanted`] without an order, at `now`: switches are on and due again at
/// `again`, or the first of the deeds not done yet is due at `next` (0:
/// there is none).
fn due(now: u64, on: bool, again: u64, next: u64) -> bool {
    (on && now >= again) || (next != 0 && now >= next)
}

/// In front of every call of the title's [`QUEUE`] function, on the calling
/// thread. Costs three atomic loads unless there is something to do.
pub fn queue_called() {
    if !QUEUE_OK.load(Ordering::Relaxed) || !wanted() {
        return;
    }
    thread_local! {
        static INSIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if INSIDE.with(|i| i.replace(true)) {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        if thread_has_queues() && !HANDED.swap(true, Ordering::AcqRel) {
            hand();
        }
    });
    INSIDE.with(|i| i.set(false));
}

/// At the start of the title's game tick, on the update thread
/// (`LARP_MODS_TICK=1`): the orders are carried out here and now.
pub fn tick() {
    if QUEUE_OK.load(Ordering::Relaxed) || BASE.load(Ordering::Relaxed) == 0 || !wanted() {
        return;
    }
    let _ = std::panic::catch_unwind(carry_out);
}

fn peek<const N: usize>(at: usize) -> Option<u64> {
    let mut bytes = [0u8; N];
    mods::here(at, &mut bytes).then(|| bytes.iter().rev().fold(0, |all, &b| all << 8 | u64::from(b)))
}

/// Whether the calling thread has the title's queue for [`PHASE`] (its own,
/// or the one the phase falls back to): only such a thread's call hands
/// work to the title.
fn thread_has_queues() -> bool {
    let (Some(block), base) = (TLS_BLOCK.get().map(|f| f()), BASE.load(Ordering::Acquire)) else {
        return false;
    };
    let fallback = peek::<4>(base + PHASE_FALLBACK + PHASE as usize * 4).map(|v| v as u32 as i32);
    block_has_queues(block, fallback, &mods::here)
}

fn block_has_queues(block: usize, fallback: Option<i32>, read: mods::Read) -> bool {
    let number = |at: usize, n: usize| -> Option<usize> {
        let mut bytes = [0u8; 8];
        read(at, &mut bytes[..n]).then(|| u64::from_le_bytes(bytes) as usize)
    };
    let ready = || -> Option<bool> {
        let set_up = number(block + TLS_READY, 1)? != 0;
        let queues = number(block + TLS_QUEUES, 8)?;
        let mut queue = number(queues + PHASE as usize * 8, 8)?;
        if queue == 0
            && let Some(other) = fallback.filter(|f| (0..32).contains(f))
        {
            queue = number(queues + other as usize * 8, 8)?;
        }
        Some(set_up && queues != 0 && queue != 0)
    };
    block != 0 && ready().unwrap_or(false)
}

/// A closure as the title's task queues take it.
#[repr(C)]
struct Closure {
    data: *const u8,
    invoke: usize,
    manage: usize,
    finish: usize,
}

/// Hands the title a closure of ours for [`PHASE`]: it copies the capture
/// (four bytes, which say nothing) and runs [`run`] in that phase.
fn hand() {
    let base = BASE.load(Ordering::Acquire);
    let capture: u32 = 0;
    let closure = Closure {
        data: (&capture as *const u32).cast(),
        invoke: run as *const () as usize,
        manage: base + COPY_U32.rva,
        finish: base + NOTHING.rva,
    };
    // SAFETY: the queue's function and the closure's helpers were compared
    // with build 1.0.2.1's ([`start`], and the detour's own comparison); the
    // title copies the capture before it returns. The call passes through
    // our detour again, which the thread's guard lets through.
    unsafe {
        let queue: extern "system" fn(i32, *const Closure) -> usize = std::mem::transmute(base + QUEUE.rva);
        queue(PHASE, &closure);
    }
}

/// The closure, run by the title in [`PHASE`].
extern "system" fn run(_capture: *const u32) {
    let _ = std::panic::catch_unwind(carry_out);
    HANDED.store(false, Ordering::Release);
}

/// Every order given, then the switches that are on, set again: on a thread
/// of the title's, where its functions may be called.
fn carry_out() {
    let base = BASE.load(Ordering::Acquire);
    let now = now_ms();
    // (A deed that is not done yet wakes this more often than the switches
    // are due: they are set again at their own pace only.)
    let again = now >= AGAIN_AT.load(Ordering::Relaxed);
    if again {
        AGAIN_AT.store(now + AGAIN_MS, Ordering::Relaxed);
    }
    let orders = mods::take_orders();
    // SAFETY: each function was compared with build 1.0.2.1's before its mod
    // could be switched ([`mods::press`] takes none that is not there), and
    // this is a thread of the title's in its own queue or tick.
    unsafe {
        let ped = player(base);
        for order in orders {
            let (i, on, once) = match order {
                Order::Set(i, on) => (i, on, false),
                Order::Do(i) => (i, true, true),
                Order::LetGo => {
                    let_go(base, ped, now, None);
                    continue;
                }
                Order::LetGoTab(extreme) => {
                    let_go(base, ped, now, Some(extreme));
                    continue;
                }
                Order::Pick(i, value) => {
                    let key = MODS[i].key;
                    match pick(base, ped, key, value) {
                        // (Handed to the script executor: its job says how it went.)
                        Ok(()) if crate::mods_script::waits(key) => {
                            println!("mods           {key}: under way ({value:#x}); the script executor says how it goes");
                            mods::report(key, true, "under way");
                        }
                        Ok(()) => {
                            println!("mods           {key}: done ({value:#x})");
                            mods::report(key, true, "done");
                        }
                        Err(why) => {
                            println!("mods           {key}: not done ({why})");
                            mods::report(key, false, why);
                        }
                    }
                    continue;
                }
                Order::Observe(with_natives) => {
                    observe(base, ped, with_natives);
                    continue;
                }
            };
            let key = MODS[i].key;
            let done = set_or_do(base, ped, key, on, once);
            match done {
                Ok(()) => {
                    let said = if key == "become_original" && crate::mods_script::waits("become") {
                        // (Handed to the script executor, as `become` is.)
                        "under way"
                    } else if once {
                        "done"
                    } else if on {
                        "on"
                    } else {
                        "off"
                    };
                    println!("mods           {key}: {said}");
                    mods::report(key, true, said);
                    if !once {
                        // (Switched on, or off, now: an "off" that waited is no more.)
                        pending().off.retain(|o| o.i != i);
                    }
                }
                // A switch the menu set off stays off there: its "off" is tried again.
                Err(why) if !on && !once => {
                    println!("mods           {key}: not off yet ({why}); tried again");
                    mods::report(key, false, why);
                    let mut p = pending();
                    p.off.retain(|o| o.i != i);
                    p.off.push(Off { i, next: now + AGAIN_MS, tries: u32::from(!only_waits(why)) });
                    PENDING_AT.store(p.next(), Ordering::Relaxed);
                }
                Err(why) => {
                    println!("mods           {key}: not done ({why})");
                    mods::report(key, false, why);
                    mods::undo(&[order]);
                }
            }
        }
        pending_steps(base, ped, now);
        // (The menu's lists lose the models this copy has not, a few hundred a tick.)
        if ped.is_some() && crate::mods_lista::pending() {
            crate::mods_lista::look(crate::mods_lista::AT_ONCE, |key| {
                // SAFETY: as above; the command takes a model's key.
                invoke(base, "IS_MODEL_VALID", &[key]).ok().map(|r| r[0] as u8 != 0)
            });
        }
        become_step(base, ped, now);
        // (A job no script thread ran in time is dropped and said.)
        crate::mods_script::look_after();
        // (FAVELA 14/12: the benchmark's fallback, the hidden player moved
        // along the route, is carried out here, not on the script executor.)
        crate::bench::camera::outside_step(base);
        if sized() {
            keep_size(ped);
        }
        if let Some(ped) = ped
            && again
        {
            for i in mods::switched_on() {
                let _ = apply(base, ped, MODS[i].key, true, false);
            }
        }
        // P5 (M-M9, M-M4): what holds only for the frame it is said in, said again.
        if ped.is_some() && every_frame() {
            per_frame(base);
        }
    }
}

/// P5 (M-M9, M-M4): the people's density chosen (its index in
/// [`mods::DENSITIES`]; 0: the title's own) and the camera held calm: what
/// the title takes for one frame only, so said at every turn.
static PED_DENSITY_AT: AtomicUsize = AtomicUsize::new(0);
static CAM_CALM: AtomicBool = AtomicBool::new(false);

/// Whether anything is said at every turn ([`per_frame`]).
fn every_frame() -> bool {
    PED_DENSITY_AT.load(Ordering::Relaxed) != 0 || CAM_CALM.load(Ordering::Relaxed)
}

/// What holds for one frame said again: the people's density, the camera's
/// shaking stopped.
///
/// # Safety
/// As [`apply`].
unsafe fn per_frame(base: usize) {
    // SAFETY: as the caller says; each command takes these cells.
    unsafe {
        let at = PED_DENSITY_AT.load(Ordering::Relaxed);
        if let Some(&density) = mods::DENSITIES.get(at).filter(|_| at != 0) {
            let cell = u64::from(density.to_bits());
            let _ = invoke(base, "SET_PED_DENSITY_MULTIPLIER_THIS_FRAME", &[cell]);
            let _ = invoke(base, "SET_SCENARIO_PED_DENSITY_MULTIPLIER_THIS_FRAME", &[cell]);
        }
        if CAM_CALM.load(Ordering::Relaxed) {
            let _ = invoke(base, "STOP_GAMEPLAY_CAM_SHAKING", &[1]);
            let _ = invoke(base, "SET_GAMEPLAY_CAM_SHAKE_AMPLITUDE", &[u64::from(0.0f32.to_bits())]);
        }
    }
}

/// Why a mod of the player's person is not carried out with none.
const NO_PLAYER: &str = "no player yet (loading, or a menu)";
/// Why "slow motion" is not set while the title owns the time scale.
const TIME_TAKEN: &str = "the title has the time scale now";
/// A switch's "off" that failed for another reason than these is tried this
/// many times at most (once every [`AGAIN_MS`]); then it is given up and
/// the switch shows on again.
const OFF_TRIES: u32 = 30;

/// Whether an "off" that failed for `why` only waits for something that
/// comes (a player, the time scale back): such a try is not counted.
fn only_waits(why: &str) -> bool {
    why == NO_PLAYER || why == TIME_TAKEN
}

/// Mod `key` on or off (`once`: done once), with the player's person `ped`
/// if there is one: each where it can be.
///
/// # Safety
/// As [`apply`]; `ped` is the live player, if there is one.
unsafe fn set_or_do(base: usize, ped: Option<usize>, key: &str, on: bool, once: bool) -> Result<(), &'static str> {
    // SAFETY: as the caller says.
    unsafe {
        match ped {
            _ if !needs_player(key) || (!on && !once && off_without_player(key)) => apply_anywhere(base, key, on),
            Some(ped) => apply(base, ped, key, on, once),
            None => Err(NO_PLAYER),
        }
    }
}

/// Whether mod `key` is of the player's person: one that is not is carried
/// out with no player too (a cutscene may have none).
fn needs_player(key: &str) -> bool {
    key != "skip_cutscene"
}

/// Whether switch `key` is set off without the player's person: its "off"
/// is the world's (the traffic, the time scale, the most stars), so a
/// loading screen does not keep it on.
fn off_without_player(key: &str) -> bool {
    matches!(key, "no_traffic" | "slow_motion" | "never_wanted")
}

/// A mod that needs no player ([`needs_player`]), or a switch's "off" that
/// needs none ([`off_without_player`]).
///
/// # Safety
/// As [`apply`], without the player.
unsafe fn apply_anywhere(base: usize, key: &str, on: bool) -> Result<(), &'static str> {
    use mods::sites::*;
    // SAFETY: as the caller says; each type is the function's, as XTrainerVI
    // and ReVIctory call it.
    unsafe {
        match key {
            "skip_cutscene" => skip_cutscene(base),
            "no_traffic" if !on => {
                command(base, &CMD_RESET_TRAFFIC, &[]);
                command(base, &CMD_RESET_PARKED, &[]);
                Ok(())
            }
            "slow_motion" if !on => {
                if peek::<1>(base + TIME_WARP_BLOCKED) != Some(0) {
                    return Err(TIME_TAKEN);
                }
                at::<extern "system" fn(f32)>(base, &TIME_SCALE_SET)(1.0);
                LAST_SCALE.store(1.0f32.to_bits(), Ordering::Relaxed);
                Ok(())
            }
            // (B47: the cap the title had before ours, or the one the player chose, back.)
            "never_wanted" if !on => {
                let to = cap_after_never_wanted();
                at::<extern "system" fn(i32)>(base, &WANTED_SET_MAX_LEVEL)(to);
                Ok(())
            }
            _ => Err("nothing carries this mod out yet"),
        }
    }
}

/// The "offs" that wait ([`Off`]), each tried if it is due: those that are
/// done, or no longer wanted (the switch is on again), are gone after; one
/// tried [`OFF_TRIES`] times is given up, and its switch shows on again.
///
/// # Safety
/// As [`pending_steps`].
unsafe fn off_steps(base: usize, ped: Option<usize>, offs: Vec<Off>, now: u64) -> Vec<Off> {
    let on = mods::switched_on();
    let mut left = Vec::new();
    for mut o in offs {
        if on.contains(&o.i) {
            continue;
        }
        if now < o.next {
            left.push(o);
            continue;
        }
        let key = MODS[o.i].key;
        // SAFETY: as the caller says.
        match unsafe { set_or_do(base, ped, key, false, false) } {
            Ok(()) => println!("mods           {key}: off"),
            Err(why) => {
                o.tries += u32::from(!only_waits(why));
                if o.tries >= OFF_TRIES {
                    println!("mods           {key}: not off ({why}); given up, it shows on again");
                    mods::undo(&[Order::Set(o.i, false)]);
                } else {
                    o.next = now + AGAIN_MS;
                    left.push(o);
                }
            }
        }
    }
    left
}

/// The local player's person, if there is one.
unsafe fn player(base: usize) -> Option<usize> {
    peek::<8>(base + PLAYER).map(|p| p as usize).filter(|&p| p != 0 && peek::<4>(p + ENTITY_ID).is_some())
}

unsafe fn at<F: Copy>(base: usize, site: &Site) -> F {
    debug_assert_eq!(std::mem::size_of::<F>(), std::mem::size_of::<usize>());
    // SAFETY: a function pointer type of the size of an address, by the caller.
    unsafe { std::mem::transmute_copy(&(base + site.rva)) }
}

/// Whether `p` could be a pointer of the title's at all: what the title
/// gives as one is read (never called with, never written to) only if so.
fn plausible(p: usize) -> bool {
    (0x1_0000..0x7FFF_FFFF_0000).contains(&p)
}

/// The pointer at `address`, if it is readable and could be one.
fn pointer(address: usize) -> Option<usize> {
    peek::<8>(address).map(|p| p as usize).filter(|&p| plausible(p))
}

/// The `f32` at `address`, if it is readable.
fn float(address: usize) -> Option<f32> {
    peek::<4>(address).map(|bits| f32::from_bits(bits as u32))
}

/// `N` bytes of `bytes` from `offset` on.
fn le<const N: usize>(bytes: &[u8], offset: usize) -> [u8; N] {
    std::array::from_fn(|k| bytes[offset + k])
}

/// Four floats as the title's functions take a vector: read with aligned moves.
#[repr(C, align(16))]
struct Float4([f32; 4]);

/// A block of the title's, aligned as its own are.
#[repr(C, align(16))]
struct Block<const N: usize>([u8; N]);

/// The next of `list` after place `after` (from the first, with none) that
/// `fits`, going round once at most: its place. What "next weather" and
/// "spawn a vehicle" choose with.
fn next_of<T: Copy>(list: &[T], after: Option<usize>, mut fits: impl FnMut(T) -> bool) -> Option<usize> {
    let first = after.map_or(0, |a| a.wrapping_add(1));
    (0..list.len()).map(|step| first.wrapping_add(step) % list.len()).find(|&i| fits(list[i]))
}

/// How a deed that is not done at once is tried again: from `since`, every
/// `every` ms, for `limit` ms at most. The clock is the caller's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wait {
    since: u64,
    next: u64,
    every: u64,
    limit: u64,
}

/// What a [`Wait`] says at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    /// Not due yet.
    NotYet,
    /// Due: try now.
    Try,
    /// Its time is over: give it up.
    Late,
}

impl Wait {
    fn new(now: u64, every: u64, limit: u64) -> Self {
        Self { since: now, next: now + every, every, limit }
    }

    fn turn(&mut self, now: u64) -> Turn {
        if now.saturating_sub(self.since) >= self.limit {
            Turn::Late
        } else if now < self.next {
            Turn::NotYet
        } else {
            self.next = now + self.every;
            Turn::Try
        }
    }
}

/// A vehicle whose model still loads: the request that keeps the model
/// coming (ours until given back; boxed, so that it stays where the title
/// was told it is), the model, and the player it is for.
struct Spawn {
    request: Box<Block<16>>,
    model: u64,
    id: u32,
    ped: usize,
    ped_id: u32,
    wait: Wait,
}

/// A teleport whose ground is not there yet: the player (or its vehicle) held still
/// ([`ENTITY_FROZEN`]) at `high` over (`x`, `y`), `back`, where it was, and
/// whether it was held still before (then it is left so).
struct Teleport {
    ped: usize,
    ped_id: u32,
    /// What is moved: the player's person, or the vehicle it is in; its
    /// entity id; and its own function for that (the person's, or the
    /// vehicles').
    mover: usize,
    mover_id: u32,
    by: Site,
    x: f32,
    y: f32,
    high: f32,
    /// B43: the height of the place kept, if it is one.
    kept: Option<f32>,
    back: [f32; 3],
    was_frozen: bool,
    wait: Wait,
}

/// A switch the menu set off (mod `i`) whose "off" could not be carried
/// out yet: tried again at `next`, `tries` counted so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Off {
    i: usize,
    next: u64,
    tries: u32,
}

/// The deeds that are not done yet: one of each kind at most, and the
/// switches' "offs" that wait.
struct Pending {
    spawn: Option<Spawn>,
    teleport: Option<Teleport>,
    /// The weather we hold is to be let go, at this time or after it (once
    /// there is a player).
    weather: Option<u64>,
    off: Vec<Off>,
    /// The player to be put in the vehicle `spawn_model` made.
    enter: Option<Enter>,
    /// The vehicles "indestructible vehicle" made so ([`vehicle_proof`]):
    /// given their own proof bits back when it is switched off.
    proofed: Vec<Proofed>,
    /// B45: the game's speed is to be set back to 1, at this time or after.
    scale: Option<u64>,
}

/// A vehicle whose proof bits "indestructible vehicle" set: where it was,
/// its entity id, and the proof bits it had of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Proofed {
    vehicle: usize,
    id: u32,
    own: u8,
}

impl Pending {
    /// When the first of them is due; 0 with none.
    fn next(&self) -> u64 {
        [
            self.spawn.as_ref().map(|s| s.wait.next),
            self.teleport.as_ref().map(|t| t.wait.next),
            self.weather,
            self.enter.as_ref().map(|e| e.wait.next),
            self.scale,
        ]
            .into_iter()
            .chain(self.off.iter().map(|o| Some(o.next)))
            .flatten()
            .min()
            .map_or(0, |due| due.max(1))
    }
}

fn pending() -> MutexGuard<'static, Pending> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the player is still person `was`, with entity id `was_id`.
fn same_player(ped: Option<usize>, was: usize, was_id: u32) -> bool {
    ped == Some(was) && peek::<4>(was + ENTITY_ID) == Some(u64::from(was_id))
}

/// Whether what teleport `t` moves is still the player's: its person, and
/// the vehicle it was in, if it was in one.
fn still_there(base: usize, ped: Option<usize>, t: &Teleport) -> bool {
    same_player(ped, t.ped, t.ped_id) && (t.mover == t.ped || peek::<8>(base + PLAYER_VEHICLE) == Some(t.mover as u64))
}

/// A teleport given up while not [`still_there`]: the vehicle it held still
/// (the player left it, or was taken out of it, over the waypoint) is put
/// back where it was and let move, if it is still that vehicle. The title
/// never clears that byte of ours: left so, the vehicle would hang in the air
/// for good. A person that is gone is left as the title leaves it.
///
/// # Safety
/// As [`pending_steps`].
unsafe fn release_vehicle(base: usize, ped: Option<usize>, t: &Teleport) {
    let same_vehicle = t.mover != t.ped
        && ped.is_some()
        && peek::<4>(t.mover + ENTITY_ID) == Some(u64::from(t.mover_id))
        && peek::<1>(t.mover + ENTITY_KIND) == Some(u64::from(KIND_IS_VEHICLE));
    if same_vehicle {
        // SAFETY: as the caller says; the vehicle is the one the teleport
        // moved (its id and its kind), whose own `SetPosition` was compared
        // with build 1.0.2.1's when it was asked for.
        unsafe { put_back(base, t) };
        println!("mods           teleport_waypoint: the vehicle left over the waypoint is put back where it was");
    }
}

/// The deeds that are not done yet, each tried if it is due: those that
/// are done or given up are gone after.
///
/// # Safety
/// As [`apply`]; `ped` is the live player, if there is one.
unsafe fn pending_steps(base: usize, ped: Option<usize>, now: u64) {
    if PENDING_AT.load(Ordering::Relaxed) == 0 {
        return;
    }
    // (Taken out while the title is called: no lock is held over its functions.)
    let (spawn, teleport, weather, off, enter, scale) = {
        let mut p = pending();
        (p.spawn.take(), p.teleport.take(), p.weather.take(), std::mem::take(&mut p.off), p.enter.take(), p.scale.take())
    };
    // SAFETY: as the caller says.
    let (spawn, teleport, weather, off, enter) = unsafe {
        (
            spawn.and_then(|s| spawn_step(base, ped, s, now)),
            teleport.and_then(|t| teleport_step(base, ped, t, now)),
            weather.and_then(|when| weather_step(base, ped, when, now)),
            off_steps(base, ped, off, now),
            enter.and_then(|e| enter_step(base, ped, e, now)),
        )
    };
    // SAFETY: as the caller says.
    let scale = scale.and_then(|when| unsafe { scale_step(base, when, now) });
    let mut p = pending();
    p.spawn = spawn;
    p.teleport = teleport;
    p.weather = weather;
    if p.scale.is_none() {
        p.scale = scale;
    }
    // (The factory may have answered meanwhile: its newer vehicle is the one.)
    if p.enter.is_none() {
        p.enter = enter;
    }
    // (Nothing else adds an "off" while the lock was let go: this is the
    // only thread that carries orders out. Kept anyway, one per switch.)
    for o in off {
        if !p.off.iter().any(|q| q.i == o.i) {
            p.off.push(o);
        }
    }
    PENDING_AT.store(p.next(), Ordering::Relaxed);
}

/// The menu's "all off": a vehicle still loading is not made (its model's
/// request is given back), a teleport waiting for its ground puts the
/// player back where it was (or the vehicle it left, [`release_vehicle`]),
/// a weather of ours is let go, and the vehicles made indestructible get
/// their own proof bits back. P5 (B45, B11, M-M2 to M-M10): the game's
/// speed and the car's power back, the tyres and the gravity of the
/// vehicles left behind, the cap of stars, the recharge, the densities,
/// the rain and the wind, the enemies' damage. `tab` (B06, C7): only the
/// mods' tab's (`Some(false)`) or the extreme tab's (`Some(true)`); `None`:
/// both.
///
/// # Safety
/// As [`pending_steps`].
unsafe fn let_go(base: usize, ped: Option<usize>, now: u64, tab: Option<bool>) {
    let (mods_tab, extreme_tab) = (tab != Some(true), tab != Some(false));
    let (spawn, teleport) = if mods_tab {
        let mut p = pending();
        if WEATHER_HELD.load(Ordering::Relaxed) {
            p.weather = Some(now.max(1));
        }
        // (B45: the game's speed back, once the title lets it be set.)
        if f32::from_bits(LAST_SCALE.load(Ordering::Relaxed)) != 1.0 {
            p.scale = Some(now.max(1));
        }
        let taken = (p.spawn.take(), p.teleport.take());
        PENDING_AT.store(p.next(), Ordering::Relaxed);
        taken
    } else {
        (None, None)
    };
    if mods_tab {
        PED_DENSITY_AT.store(0, Ordering::Relaxed);
    }
    // SAFETY: as the caller says; the request is the one the title was given.
    unsafe {
        if let Some(mut s) = spawn {
            release_model(base, &mut s.request);
            println!("mods           spawn_vehicle: given up (all off)");
        }
        if let Some(t) = teleport {
            if still_there(base, ped, &t) {
                put_back(base, &t);
            } else {
                release_vehicle(base, ped, &t);
            }
            println!("mods           teleport_waypoint: given up (all off); back where it was");
        }
        // The vehicles made indestructible get their own proof bits back (the
        // switch's "off" did it already, unless it could not).
        if let Some(ped) = ped {
            if mods_tab {
                restore_proofed(base);
                restore_touched(base, &TYRED, "SET_VEHICLE_TYRES_CAN_BURST");
                let_go_values(base);
            }
            if extreme_tab {
                restore_touched(base, &FLOATED, "SET_VEHICLE_GRAVITY");
                // (The extreme tab: its own size, and itself again.)
                if SIZE.swap(0x3F80_0000, Ordering::Relaxed) != 0x3F80_0000 {
                    SIZED.store(true, Ordering::Relaxed);
                }
                if BONE_SIZED.load(Ordering::Relaxed) {
                    post_bone_size(1.0);
                }
                let own = ORIGINAL_MODEL.load(Ordering::Relaxed);
                if own != 0 && TRANSFORMED.load(Ordering::Relaxed) && !becoming() {
                    match start_become(base, ped, own) {
                        Ok(()) => println!("mods           become: back to itself (all off)"),
                        Err(why) => println!("mods           become: not back to itself ({why})"),
                    }
                }
            }
        }
    }
}

/// The values of the mods' tab that hold something of the title's given
/// back at "all off" (each only where it was changed; a command missing is
/// passed over).
///
/// # Safety
/// As [`apply`].
unsafe fn let_go_values(base: usize) {
    // SAFETY: as the caller says; each command takes these cells, and the
    // car's reference is the one its power was given with, on that car still.
    unsafe {
        if let Some(car) = POWERED.lock().unwrap_or_else(|e| e.into_inner()).take()
            && touched_still_there(&car)
        {
            let _ = invoke(base, "MODIFY_VEHICLE_TOP_SPEED", &[car.r[0], car.r[1], u64::from(0.0f32.to_bits())]);
            println!("mods           vehicle_power: back to the car's own (all off)");
        }
        if WANTED_CAP_PICKED.swap(-1, Ordering::Relaxed) >= 0 && !mods::is_on("never_wanted") {
            let to = cap_keep().give_back();
            let _ = invoke(base, "SET_MAX_WANTED_LEVEL", &[to as u32 as u64]);
        }
        if RECHARGED.swap(false, Ordering::Relaxed)
            && let Ok(player) = invoke(base, "GET_PLAYER_INDEX", &[])
        {
            let _ = invoke(base, "SET_PLAYER_HEALTH_RECHARGE_MULTIPLIER", &[player[0] & 0xFFFF_FFFF, u64::from(1.0f32.to_bits())]);
        }
        if TRAFFIC_HELD.swap(false, Ordering::Relaxed) && !mods::is_on("no_traffic") {
            let one = u64::from(1.0f32.to_bits());
            command(base, &sites::CMD_SET_TRAFFIC, &[one]);
            command(base, &sites::CMD_SET_PARKED, &[one]);
        }
        if WEATHER_OVERRIDE.swap(false, Ordering::Relaxed) {
            let _ = invoke(base, "CLEAR_OVERRIDE_WEATHER", &[]);
        }
        if ENEMIES_CHANGED.swap(false, Ordering::Relaxed) {
            let _ = invoke(base, "RESET_AI_MELEE_WEAPON_DAMAGE_MODIFIER", &[]);
        }
    }
}

/// B45: the game's speed set back to 1 once the title lets it be set (it
/// owns the time scale in some scenes), at `when` or after.
///
/// # Safety
/// As [`pending_steps`].
unsafe fn scale_step(base: usize, when: u64, now: u64) -> Option<u64> {
    // (Slow motion switched on again owns the scale: nothing to give back.)
    if mods::is_on("slow_motion") {
        return None;
    }
    if now < when {
        return Some(when);
    }
    if peek::<1>(base + TIME_WARP_BLOCKED) != Some(0) {
        return Some(now + AGAIN_MS);
    }
    // SAFETY: as the caller says; the function takes the scale.
    unsafe { at::<extern "system" fn(f32)>(base, &sites::TIME_SCALE_SET)(1.0) };
    LAST_SCALE.store(1.0f32.to_bits(), Ordering::Relaxed);
    println!("mods           game_speed: back to 1× (all off)");
    None
}

/// The weather we hold is let go, once it is `when` and there is a player.
///
/// # Safety
/// As [`pending_steps`].
unsafe fn weather_step(base: usize, ped: Option<usize>, when: u64, now: u64) -> Option<u64> {
    if now < when {
        return Some(when);
    }
    if ped.is_none() {
        return Some(now + AGAIN_MS);
    }
    // SAFETY: as the caller says; the function takes nothing.
    unsafe { at::<extern "system" fn()>(base, &sites::WEATHER_CLEAR_PERSIST)() };
    WEATHER_HELD.store(false, Ordering::Relaxed);
    println!("mods           the weather held is let go (all off)");
    None
}

/// What a script command of the title's is called with: its arguments and
/// results in slots of 8 bytes (an integer, a bool or an `f32` in a slot's
/// low bytes), and how many there are of each.
#[repr(C)]
struct Ctx {
    args: *mut u64,
    result: *mut u64,
    arg_count: u32,
    result_count: u32,
}

#[repr(C, align(16))]
struct Slots<const N: usize>([u64; N]);

/// Script command `site` of the title's, with `args`: what it gives back.
/// The handler takes and leaves the title's script lock itself. (As
/// XTrainerVI's `command.rs` calls one, GPL-3.0-or-later: a copy of the
/// arguments aligned to 16, eight slots for results whether any is given
/// or not, and a count of arguments that is never negative: with one that
/// is, a handler writes its own name over the arguments and does nothing.)
///
/// # Safety
/// As [`apply`]; `site` and its `_ID` are build 1.0.2.1's, and `args` are
/// what that command takes.
unsafe fn command(base: usize, site: &Site, args: &[u64]) -> [u64; 8] {
    let mut copy = Slots([0u64; 32]);
    let n = args.len().min(copy.0.len());
    copy.0[..n].copy_from_slice(&args[..n]);
    let mut result = Slots([0u64; 8]);
    let mut ctx = Ctx { args: copy.0.as_mut_ptr(), result: result.0.as_mut_ptr(), arg_count: n as u32, result_count: 0 };
    // SAFETY: as the caller says; the context and its two blocks live over the call.
    unsafe { at::<extern "system" fn(*mut Ctx)>(base, site)(&mut ctx) };
    result.0
}

/// The slots of the pool at `pool` that are taken: where each one's entity
/// is. Empty where anything of the pool is not readable or not as a pool is.
fn live_slots(read: mods::Read, pool: usize) -> Vec<usize> {
    let number = |address: usize, n: usize| -> Option<usize> {
        let mut bytes = [0u8; 8];
        read(address, &mut bytes[..n]).then(|| u64::from_le_bytes(bytes) as usize)
    };
    let slots = || -> Option<Vec<usize>> {
        let storage = number(pool + POOL_STORAGE, 8).filter(|&p| plausible(p))?;
        let stride = number(pool + POOL_STRIDE, 4).filter(|s| (1..=0x1_0000).contains(s))?;
        let capacity = number(pool + POOL_CAPACITY, 4).filter(|&c| c <= MOST_SLOTS)?;
        let flags = number(pool + POOL_FLAGS, 8).filter(|&p| plausible(p))?;
        // (No bit to look at would say every slot is taken.)
        let mask = number(pool + POOL_LIVE_MASK, 4).filter(|&m| m != 0)? as u32;
        let mut all = vec![0u8; capacity * 4];
        if !read(flags, &mut all[..]) {
            return None;
        }
        Some(
            all.chunks_exact(4)
                .enumerate()
                .filter(|(_, f)| mask & !u32::from_le_bytes([f[0], f[1], f[2], f[3]]) == 0)
                .map(|(i, _)| storage + stride * i)
                .collect(),
        )
    };
    if !plausible(pool) {
        return Vec::new();
    }
    slots().unwrap_or_default()
}

/// Where in the world the entity at `entity` is, if that is readable.
fn world_position(read: mods::Read, entity: usize) -> Option<[f32; 3]> {
    let mut b = [0u8; 16];
    if !read(entity + ENTITY_POSITION, &mut b) {
        return None;
    }
    let within = |offset: usize| f32::from_le_bytes(le(&b, offset));
    let cell = |offset: usize| f32::from(i16::from_le_bytes(le(&b, offset)));
    let place = [within(0) + POSITION_CELL * cell(12), within(4) + POSITION_CELL * cell(14), within(8)];
    place.iter().all(|c| c.is_finite()).then_some(place)
}

/// Whether an entity whose population word is `population` is the street's
/// own (not a mission's, not the player's).
fn is_ambient(population: u32) -> bool {
    (1..=5).contains(&((population >> 18) & 0xF))
}

/// The street's own vehicles and persons within [`CLEAR_RADIUS`] of the
/// player taken away, [`MOST_VEHICLES`] and [`MOST_PEDS`] at most: how many
/// of each. Never the player, its vehicle, what a script owns, a vehicle
/// with someone in it who is not the street's, a person the title says is
/// not to be deleted; and nothing of which any of that cannot be read.
/// (XTrainerVI's `clear_area`, GPL-3.0-or-later.)
///
/// # Safety
/// As [`apply`].
unsafe fn clear_area(base: usize, ped: usize) -> Result<(usize, usize), &'static str> {
    let centre = world_position(&mods::here, ped).ok_or("the character's place is not readable")?;
    let near = |entity: usize| {
        world_position(&mods::here, entity)
            .is_some_and(|p| p.iter().zip(&centre).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() <= CLEAR_RADIUS * CLEAR_RADIUS)
    };
    let (mut vehicles, mut peds) = (0, 0);
    // SAFETY: as the caller says; each entity is a taken slot of its pool,
    // and what is read of it was readable just before.
    unsafe {
        let owner = at::<extern "system" fn(usize) -> usize>(base, &sites::ENTITY_SCRIPT_OWNER);
        let ambient =
            |entity: usize| peek::<4>(entity + ENTITY_POPULATION).is_some_and(|p| is_ambient(p as u32)) && owner(entity) == 0;
        // (Its own vehicle not known: no vehicle is taken away.)
        if let Some(keep) = peek::<8>(base + PLAYER_VEHICLE).map(|v| v as usize)
            && let Some(pool) = pointer(base + VEHICLE_POOL)
        {
            let occupied = at::<extern "system" fn(u32) -> u8>(base, &sites::VEHICLE_NONRANDOM_OCCUPANT);
            let delete = at::<extern "system" fn(usize, u32)>(base, &sites::VEHICLE_DELETE);
            for vehicle in live_slots(&mods::here, pool) {
                if vehicles == MOST_VEHICLES {
                    break;
                }
                if vehicle == keep || vehicle == ped || !near(vehicle) || !ambient(vehicle) {
                    continue;
                }
                let Some(id) = peek::<4>(vehicle + ENTITY_ID) else { continue };
                if occupied(id as u32) == 0 {
                    delete(vehicle, 0);
                    vehicles += 1;
                }
            }
        }
        if let Some(pool) = pointer(base + PED_POOL) {
            let deletable = at::<extern "system" fn(usize, u8, u8, u8, u8, u8, u8) -> u8>(base, &sites::PED_CAN_BE_DELETED);
            let delete = at::<extern "system" fn(usize, u8)>(base, &sites::PED_DELETE);
            for person in live_slots(&mods::here, pool) {
                if peds == MOST_PEDS {
                    break;
                }
                if person == ped || !near(person) || !ambient(person) {
                    continue;
                }
                if deletable(person, 0, 0, 0, 0, 0, 0) != 0 {
                    delete(person, 0);
                    peds += 1;
                }
            }
        }
    }
    Ok((vehicles, peds))
}

/// The model of hash `hash`, if the title has it and it is a vehicle's: the
/// model, and its id.
///
/// # Safety
/// As [`apply`].
unsafe fn model_of(base: usize, hash: u64) -> Option<(usize, u32)> {
    let mut id = NO_MODEL;
    // SAFETY: as the caller says; the id is written where it is told to.
    let info = unsafe { at::<extern "system" fn(u64, *mut u32, u8) -> usize>(base, &sites::MODEL_LOOKUP)(hash, &mut id, 0) };
    let id = id & NO_MODEL;
    (plausible(info) && id != NO_MODEL && peek::<1>(info + MODEL_KIND).is_some_and(|kind| kind & 7 == KIND_VEHICLE))
        .then_some((info, id))
}

/// Whether the pool of vehicles has room for one more, with slots to spare.
fn room_for_vehicle(base: usize) -> bool {
    pointer(base + VEHICLE_POOL)
        .and_then(|pool| peek::<4>(pool + POOL_CAPACITY).zip(peek::<4>(pool + POOL_USED)))
        .is_some_and(|(capacity, used)| capacity > used + SPARE_VEHICLES)
}

/// Whether the model `request` asks for is loaded.
///
/// # Safety
/// As [`apply`]; `request` is one the title was given.
unsafe fn model_loaded(base: usize, request: &Block<16>) -> bool {
    // SAFETY: as the caller says.
    unsafe { at::<extern "system" fn(*const u8) -> u8>(base, &sites::MODEL_REQUEST_LOADED)(request.0.as_ptr()) != 0 }
}

/// `request` given back to the title (an empty one is taken too).
///
/// # Safety
/// As [`model_loaded`].
unsafe fn release_model(base: usize, request: &mut Block<16>) {
    // SAFETY: as the caller says.
    unsafe { at::<extern "system" fn(*mut u8)>(base, &sites::MODEL_REQUEST_RELEASE)(request.0.as_mut_ptr()) }
}

/// `(x, y)` at length one; straight ahead where it has no length to speak of.
fn unit(x: f32, y: f32) -> (f32, f32) {
    let length = (x * x + y * y).sqrt();
    if length.is_finite() && length > 0.01 { (x / length, y / length) } else { (0.0, 1.0) }
}

/// The height a vehicle is put at: on the ground the title gives at its
/// place, if that is a height near the player's; else at the player's. The
/// bottom of the model's box is under its middle by `bottom` (taken only
/// within what a vehicle's can be).
fn rest_height(ground: f32, player: f32, bottom: Option<f32>) -> f32 {
    let bottom = bottom.filter(|b| (-5.0..=0.5).contains(b)).unwrap_or(-0.75);
    if ground.is_finite() && (ground - player).abs() < 25.0 { ground - bottom + 0.12 } else { player - bottom + 0.25 }
}

/// The description of a vehicle for the factory, over what the title's own
/// constructor left in `desc`: the model, what it is (kind 5, made by 7),
/// its axes (right, forward, up) and its place, and the factory's switches.
/// (The fields ReVIctory's `spawn_vehicle_by_hash` sets, GPL-3.0-or-later.)
fn describe_vehicle(desc: &mut [u8; DESC_LEN], id: u32, (fx, fy): (f32, f32), [x, y, z]: [f32; 3]) {
    desc[0x730..0x732].copy_from_slice(&0x10u16.to_le_bytes());
    desc[0x630..0x634].copy_from_slice(&id.to_le_bytes());
    desc[0x634..0x63C].copy_from_slice(&0x0000_0007_0000_0005u64.to_le_bytes());
    let rows = [fy, -fx, 0.0, 0.0, fx, fy, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 0.0];
    for (n, value) in rows.iter().enumerate() {
        desc[0x650 + n * 4..][..4].copy_from_slice(&value.to_le_bytes());
    }
    for one in [0x691, 0x695, 0x696, 0x6C6] {
        desc[one] = 1;
    }
    desc[0x6E0] = 6;
}

/// The vehicle's description, aligned as the title's is.
#[repr(C, align(32))]
struct Desc([u8; DESC_LEN]);

/// A vehicle of model `model` (id `id`, loaded) asked of the title's
/// factory, [`AHEAD`] of the player: the factory makes it and puts it in
/// the world itself, later, and then calls [`on_spawned`]. Nobody is seated
/// in it. (ReVIctory's `spawn_vehicle_by_hash`, GPL-3.0-or-later: the
/// sequence of the title's own vehicle cheat, without the cheat.)
///
/// # Safety
/// As [`apply`]; the model is loaded and its request still held; the
/// closures' helpers are build 1.0.2.1's.
unsafe fn create_vehicle(base: usize, ped: usize, model: u64, id: u32) -> Result<(), &'static str> {
    // SAFETY: as the caller says.
    unsafe { create_vehicle_at(base, ped, model, id, None) }
}

/// As [`create_vehicle`], at `place` (where, and the way it faces) if
/// given: then also while the player is in a vehicle (one made beside it).
///
/// # Safety
/// As [`create_vehicle`].
unsafe fn create_vehicle_at(
    base: usize,
    ped: usize,
    model: u64,
    id: u32,
    place: Option<([f32; 3], (f32, f32))>,
) -> Result<(), &'static str> {
    // SAFETY: as the caller says; every block given to the title lives over
    // the call it is given to, and the title copies the closures' capture.
    unsafe {
        if place.is_none() && peek::<8>(base + PLAYER_VEHICLE) != Some(0) {
            return Err("the character is in a vehicle");
        }
        let Some((info, _)) = model_of(base, model).filter(|&(_, again)| again == id) else {
            return Err("the vehicle's model is gone");
        };
        if !room_for_vehicle(base) {
            return Err("no room for another vehicle");
        }
        let mut here = Float4([0.0; 4]);
        at::<extern "system" fn(*mut Float4)>(base, &sites::PLAYER_WORLD_POS)(&mut here);
        let [px, py, pz, _] = here.0;
        if !(px.is_finite() && py.is_finite() && pz.is_finite()) {
            return Err("the character's place is not readable");
        }
        let ((x, y), (fx, fy)) = match place {
            Some(([x, y, _], facing)) => ((x, y), facing),
            None => {
                let (fx, fy) = unit(float(ped + FORWARD).unwrap_or(0.0), float(ped + FORWARD + 4).unwrap_or(0.0));
                ((px + fx * AHEAD, py + fy * AHEAD), (fx, fy))
            }
        };
        let ground = at::<extern "system" fn(f32, f32) -> f32>(base, &sites::GROUND_Z_XY)(x, y);
        let z = rest_height(ground, pz, float(info + MODEL_BOTTOM));

        let mut desc = Desc([0; DESC_LEN]);
        at::<extern "system" fn(*mut u8)>(base, &sites::VEH_PARAMS_CTOR)(desc.0.as_mut_ptr());
        describe_vehicle(&mut desc.0, id, (fx, fy), [x, y, z]);
        let d = desc.0.as_mut_ptr();

        let (capture, zero) = (0u32, [0u64; 4]);
        let closure = |invoke: usize| Closure {
            data: (&capture as *const u32).cast(),
            invoke,
            manage: base + COPY_U32.rva,
            finish: base + NOTHING.rva,
        };
        let (made, refused) = (closure(on_spawned as *const () as usize), closure(on_refused as *const () as usize));
        let asked = at::<extern "system" fn(*const Closure, *const Closure, *mut u8, *const [u64; 4]) -> i32>(
            base,
            &sites::VEH_FACTORY_QUEUE,
        )(&made, &refused, d, &zero);

        // The description is taken apart at once, as the title's cheat does.
        d.add(0x350).cast::<u64>().write_unaligned(0x16);
        at::<extern "system" fn(*mut u8)>(base, &sites::VEH_PARAMS_SUB_DTOR)(d.add(0x280));
        d.add(0x158).cast::<u64>().write_unaligned(0x10);
        at::<extern "system" fn(usize)>(base, &sites::VEH_PARAMS_RELEASE)(d.add(0x130).cast::<usize>().read_unaligned());
        if asked == -1 {
            return Err("the title refused the vehicle here");
        }
        SPAWN_ASKED_MS.store(now_ms().max(1), Ordering::Relaxed);
        Ok(())
    }
}

/// Whether a vehicle asked of the factory at `asked` (0: never) is too
/// recent at `now` for another ([`SPAWN_GAP_MS`]).
fn spawn_too_soon(now: u64, asked: u64) -> bool {
    asked != 0 && now < asked.saturating_add(SPAWN_GAP_MS)
}

/// Flags byte `flags` of an entity ([`ENTITY_FROZEN`]) with it held still,
/// or let move; nothing else of it changes.
fn frozen_byte(flags: u8, still: bool) -> u8 {
    if still { flags | 1 } else { flags & !1 }
}

/// Entity `entity` held still, or let move: whether it was held still
/// before; `None` (and nothing written) where the byte is not readable.
///
/// # Safety
/// `entity` is a live entity of the title's (a vehicle, a person).
unsafe fn hold_still(entity: usize, still: bool) -> Option<bool> {
    let flags = peek::<1>(entity + ENTITY_FROZEN)? as u8;
    // SAFETY: as the caller says, and this byte of it readable just now.
    unsafe { ((entity + ENTITY_FROZEN) as *mut u8).write_volatile(frozen_byte(flags, still)) };
    Some(flags & 1 != 0)
}

/// The factory's answer, on a thread of the title's: the vehicle is in the
/// world. It is let move (the factory leaves it held still).
extern "system" fn on_spawned(_capture: *const u32, _asked: i32, vehicle: usize) {
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: a vehicle the title has just made.
        if plausible(vehicle) && unsafe { hold_still(vehicle, false) }.is_some() {
            println!("mods           spawn_vehicle: the vehicle is in the world");
            // (P5, M-M5: kept for "take away what I made".)
            if let Some(id) = peek::<4>(vehicle + ENTITY_ID) {
                note_made(&mut made_vehicles(), (vehicle, id as u32));
            }
            spawned(vehicle);
        }
    });
}

/// The factory's other answer: no vehicle.
extern "system" fn on_refused(_capture: *const u32) {
    let _ = std::panic::catch_unwind(|| {
        ENTER_MODEL.store(0, Ordering::Relaxed);
        ENTER_REPLACES.lock().unwrap_or_else(|e| e.into_inner()).take();
        println!("mods           spawn_vehicle: the title's factory made no vehicle");
    });
}

/// A vehicle whose model still loads, tried: made once the model is there,
/// given up after [`MODEL_WAIT_MS`] or when its player is gone. Either way
/// the model's request is given back.
///
/// # Safety
/// As [`pending_steps`].
unsafe fn spawn_step(base: usize, ped: Option<usize>, s: Spawn, now: u64) -> Option<Spawn> {
    // SAFETY: as the caller says.
    let left = unsafe { spawn_try(base, ped, s, now) };
    // (Given up: no vehicle comes for `spawn_model` to put the player in.)
    if left.is_none() && pending_spawn_failed() {
        ENTER_MODEL.store(0, Ordering::Relaxed);
    }
    left
}

/// Whether the last try of a vehicle that loaded asked nothing of the factory.
fn pending_spawn_failed() -> bool {
    SPAWN_FAILED.swap(false, Ordering::Relaxed)
}

/// The last [`spawn_try`] gave its vehicle up without asking the factory.
static SPAWN_FAILED: AtomicBool = AtomicBool::new(false);

/// [`spawn_step`]'s try.
///
/// # Safety
/// As [`pending_steps`].
unsafe fn spawn_try(base: usize, ped: Option<usize>, mut s: Spawn, now: u64) -> Option<Spawn> {
    // SAFETY: as the caller says; the request is the one the title was given.
    unsafe {
        if !same_player(ped, s.ped, s.ped_id) {
            release_model(base, &mut s.request);
            SPAWN_FAILED.store(true, Ordering::Relaxed);
            println!("mods           spawn_vehicle: given up (the character is gone)");
            return None;
        }
        // On foot only, as when it was asked for: not in front of a car that drives.
        if peek::<8>(base + PLAYER_VEHICLE) != Some(0) {
            release_model(base, &mut s.request);
            SPAWN_FAILED.store(true, Ordering::Relaxed);
            println!("mods           spawn_vehicle: given up (the character is in a vehicle)");
            return None;
        }
        // (Looked at once more when its time is over: the title may have
        // stood still through the wait.)
        match s.wait.turn(now) {
            Turn::NotYet => Some(s),
            Turn::Late if !model_loaded(base, &s.request) => {
                release_model(base, &mut s.request);
                SPAWN_FAILED.store(true, Ordering::Relaxed);
                println!("mods           spawn_vehicle: given up (the model did not load in {} s)", MODEL_WAIT_MS / 1000);
                None
            }
            Turn::Try if !model_loaded(base, &s.request) => Some(s),
            Turn::Try | Turn::Late => {
                let made = create_vehicle(base, s.ped, s.model, s.id);
                release_model(base, &mut s.request);
                match made {
                    Ok(()) => println!("mods           spawn_vehicle: asked of the title's factory"),
                    Err(why) => {
                        SPAWN_FAILED.store(true, Ordering::Relaxed);
                        println!("mods           spawn_vehicle: not done ({why})")
                    }
                }
                None
            }
        }
    }
}

/// The request to add weapon `hash` with `rounds` to an inventory, as one
/// picked up, in whatever slot the title chooses. (The layout XTrainerVI's
/// `add_weapon_item` fills, GPL-3.0-or-later.)
fn weapon_request(hash: u32, rounds: i32) -> Block<WEAPON_REQUEST_LEN> {
    let mut request = Block([0u8; WEAPON_REQUEST_LEN]);
    request.0[REQUEST_WEAPON..][..4].copy_from_slice(&hash.to_le_bytes());
    request.0[REQUEST_REASON..][..4].copy_from_slice(&REASON_PICKUP.to_le_bytes());
    request.0[REQUEST_ROUNDS..][..4].copy_from_slice(&rounds.to_le_bytes());
    request.0[REQUEST_SLOT..][..4].copy_from_slice(&ANY_SLOT.to_le_bytes());
    request
}

/// The hash of the item of the first kind of rounds the weapon of entry
/// `entry` (what `WeaponInfo_Find` gives) takes; `None` for one that takes
/// none, or where it is not readable. (ReVIctory `weapon_entry_ammo_info`,
/// GPL-3.0-or-later.)
fn ammo_item(read: mods::Read, entry: usize) -> Option<u32> {
    let pointer_at = |at: usize| -> Option<usize> {
        let mut bytes = [0u8; 8];
        read(at, &mut bytes).then(|| u64::from_le_bytes(bytes) as usize).filter(|&p| plausible(p))
    };
    let info = pointer_at(entry + ENTRY_INFO)?;
    let mut count = [0u8; 2];
    if !read(info + INFO_AMMO_COUNT, &mut count) || u16::from_le_bytes(count) == 0 {
        return None;
    }
    let first = pointer_at(pointer_at(info + INFO_AMMO_LIST)?)?;
    let meta = pointer_at(first + AMMO_META)?;
    let mut hash = [0u8; 4];
    read(meta + META_HASH, &mut hash).then(|| u32::from_le_bytes(hash)).filter(|&h| h != 0)
}

/// The player's own waypoint in the waypoints at `manager`: its x and y, if
/// one is set.
fn waypoint(read: mods::Read, manager: usize) -> Option<(f32, f32)> {
    let mut slot = [0u8; WAYPOINT_LEN];
    if !read(manager, &mut slot) {
        return None;
    }
    if u64::from_le_bytes(le(&slot, WAYPOINT_BLIP)) == 0 && slot[WAYPOINT_SET] == 0 {
        return None;
    }
    let (x, y) = (f32::from_le_bytes(le(&slot, WAYPOINT_X)), f32::from_le_bytes(le(&slot, WAYPOINT_Y)));
    (x.is_finite() && y.is_finite() && x.abs() < FAR && y.abs() < FAR).then_some((x, y))
}

/// The height the player is held at while the ground under a waypoint
/// loads, from what the height map says is there (0, or no number, where
/// it says nothing).
fn hold_height(map: f32) -> f32 {
    if map.is_finite() && map != 0.0 && map.abs() < FAR { map + HOLD_ABOVE } else { HOLD_BLIND }
}

/// Entity `entity` to `place` in the world, at once, with its own function
/// for it `by` (a person's, [`sites::ENTITY_SET_POSITION`]; a vehicle's,
/// [`sites::VEHICLE_SET_POSITION`], which takes who is in it along).
///
/// # Safety
/// As [`apply`]; `entity` is a live person or vehicle whose own function for
/// it `by` is.
unsafe fn set_position(base: usize, by: &Site, entity: usize, [x, y, z]: [f32; 3]) {
    let place = Float4([x, y, z, 0.0]);
    // SAFETY: as the caller says; both take the same (XTrainerVI calls both so).
    unsafe { at::<extern "system" fn(usize, *const Float4, u8, u8, u8)>(base, by)(entity, &place, 1, 1, 1) };
}

/// A teleport whose ground is not there yet, tried: the ground's collision
/// is asked for (a request lasts one update), the ground looked for, and
/// the player set on it and let move; held still and up again where there
/// is none yet; and put back where it was after [`TELEPORT_WAIT_MS`] (the
/// sources let it fall then). (XTrainerVI's `finish_teleport`; held still
/// as ReVIctory's waypoint teleport holds it, so that it does not fall and
/// gather speed between two tries; both GPL-3.0-or-later.)
///
/// A player that is gone is left as the title leaves it: its person may be
/// gone too, and one that is no longer the player's is not written to. A
/// vehicle it held still that the player left is let go
/// ([`release_vehicle`]).
///
/// # Safety
/// As [`pending_steps`].
unsafe fn teleport_step(base: usize, ped: Option<usize>, mut t: Teleport, now: u64) -> Option<Teleport> {
    if !still_there(base, ped, &t) {
        println!("mods           teleport_waypoint: given up (the character, or its vehicle, is gone)");
        // SAFETY: as the caller says.
        unsafe { release_vehicle(base, ped, &t) };
        return None;
    }
    // SAFETY: as the caller says; the person is the live player, and each
    // vector lives over the call it is given to.
    unsafe {
        let turn = t.wait.turn(now);
        if turn == Turn::NotYet {
            return Some(t);
        }
        // (Tried once more when its time is over: the title may have stood
        // still through the wait.)
        let held = Float4([t.x, t.y, t.high, 0.0]);
        at::<extern "system" fn(*const Float4)>(base, &sites::COLLISION_REQUEST_AT)(&held);
        let from = Float4([t.x, t.y, t.kept.map_or(t.high + PROBE_ABOVE, |k| k + KEPT_PROBE_ABOVE), 0.0]);
        let (mut z, mut normal) = (0.0f32, Float4([0.0; 4]));
        let found = at::<extern "system" fn(*const Float4, *mut f32, *mut Float4) -> u8>(base, &sites::GROUND_Z_PROBE)(
            &from,
            &mut z,
            &mut normal,
        );
        let ground = (found != 0 && z.is_finite() && z.abs() < FAR).then_some(z);
        if let Landing::At(z) = landing(t.kept, ground, turn == Turn::Late) {
            set_position(base, &t.by, t.mover, [t.x, t.y, z]);
            let_move(&t);
            println!("mods           teleport: on the ground ({z:.1})");
            mods::report("teleport_waypoint", true, "on the ground");
            None
        } else if turn == Turn::Late {
            put_back(base, &t);
            println!(
                "mods           teleport_waypoint: the ground did not load in {} s; back where it was",
                TELEPORT_WAIT_MS / 1000
            );
            None
        } else {
            // (Held still again first: ReVIctory does so at every try.)
            hold_still(t.mover, true);
            set_position(base, &t.by, t.mover, [t.x, t.y, t.high]);
            Some(t)
        }
    }
}

/// The player of teleport `t` let move, unless it was held still before
/// the teleport (then it is left so).
///
/// # Safety
/// As [`set_position`], of the teleport's person.
unsafe fn let_move(t: &Teleport) {
    if !t.was_frozen {
        // SAFETY: as the caller says.
        unsafe { hold_still(t.mover, false) };
    }
}

/// The player of teleport `t` back where it was, the ground's collision
/// there asked for first: it may have been let go of meanwhile (the request
/// is served at the title's next update, so this makes a fall less likely
/// and not impossible).
///
/// # Safety
/// As [`set_position`], of the teleport's person.
unsafe fn put_back(base: usize, t: &Teleport) {
    let [x, y, z] = t.back;
    let there = Float4([x, y, z, 0.0]);
    // SAFETY: as the caller says; the vector lives over the call.
    unsafe {
        at::<extern "system" fn(*const Float4)>(base, &sites::COLLISION_REQUEST_AT)(&there);
        set_position(base, &t.by, t.mover, t.back);
        let_move(t);
    }
}

/// Whether a scene is a cutscene that plays and was not skipped: by its
/// definition's flags, its state and its own flags.
fn is_cutscene(def_flags: u8, state: u32, flags: u8) -> bool {
    def_flags & DEF_CUTSCENE != 0 && (6..=8).contains(&state) && flags & SCENE_SKIPPED == 0
}

/// The ids of the cutscenes that play, of the scenes' manager at `manager`,
/// into `into` ([`MOST_SCENES`] at most; `into` has room for them). Reads
/// memory and nothing else: this runs with the manager's lock held.
fn cutscene_ids(read: mods::Read, manager: usize, into: &mut Vec<u32>) {
    let (mut count, mut groups) = ([0u8; 4], [0u8; 8]);
    if !read(manager.wrapping_add(SCENE_GROUP_COUNT), &mut count) || !read(manager.wrapping_add(SCENE_GROUPS), &mut groups) {
        return;
    }
    let (count, groups) = (u32::from_le_bytes(count) as usize, u64::from_le_bytes(groups) as usize);
    if count > MOST_GROUPS || !plausible(groups) {
        return;
    }
    for g in 0..count {
        let mut group = [0u8; GROUP_LEN];
        if !read(groups.wrapping_add(g * GROUP_LEN), &mut group) {
            continue;
        }
        for slot in 0..GROUP_SLOTS {
            if group[slot] >= 0x80 {
                continue;
            }
            let entry = GROUP_SLOTS + slot * 16;
            let id = u32::from_le_bytes(le(&group, entry));
            let scene = u64::from_le_bytes(le(&group, entry + 8)) as usize;
            let (mut def, mut state, mut flags, mut def_flags) = ([0u8; 8], [0u8; 4], [0u8; 1], [0u8; 1]);
            if !plausible(scene)
                || !read(scene + SCENE_DEF, &mut def)
                || !read(scene + SCENE_STATE, &mut state)
                || !read(scene + SCENE_FLAGS, &mut flags)
            {
                continue;
            }
            let def = u64::from_le_bytes(def) as usize;
            if !plausible(def) || !read(def + DEF_FLAGS, &mut def_flags) {
                continue;
            }
            if is_cutscene(def_flags[0], u32::from_le_bytes(state), flags[0]) && into.len() < MOST_SCENES && !into.contains(&id) {
                into.push(id);
            }
        }
    }
}

/// A scene by its id, as the title's functions take one.
#[repr(C, align(16))]
struct SceneRef([u32; 4]);

/// The cutscenes that play are skipped, each only if the title itself says
/// it can be (its definition lets it, its script has allowed it, it is not
/// in its last seconds): with the command a mission's own script runs when
/// the player holds the button. Nothing is forced: the scene's "the script
/// allows the skip" is never written. (XTrainerVI's `skip_cutscenes`
/// without its `force`, GPL-3.0-or-later.)
///
/// # Safety
/// As [`apply`], without the player.
unsafe fn skip_cutscene(base: usize) -> Result<(), &'static str> {
    let Some(manager) = pointer(base + ANIM_SCENE_MGR) else {
        return Err("no cutscene is playing");
    };
    let lock = base + ANIM_SCENE_LOCK;
    let mut ids = Vec::with_capacity(MOST_SCENES);
    let mut guard = 0usize;
    // SAFETY: as the caller says. Between the lock's two calls memory is
    // read and nothing else, and nothing leaves early: a panic of ours is
    // caught, so that the lock is always left.
    unsafe {
        at::<extern "system" fn(*mut usize, usize)>(base, &sites::READ_LOCK_ENTER)(&mut guard, lock);
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cutscene_ids(&mods::here, manager, &mut ids)));
        at::<extern "system" fn(usize)>(base, &sites::READ_LOCK_LEAVE)(lock);
        if read.is_err() {
            return Err("the title's scenes could not be read");
        }
        if ids.is_empty() {
            return Err("no cutscene is playing");
        }
        let can = at::<extern "system" fn(*const SceneRef) -> u8>(base, &sites::ANIM_SCENE_CAN_SKIP);
        let skip = at::<extern "system" fn(*const SceneRef)>(base, &sites::ANIM_SCENE_SKIP);
        let mut skipped = 0;
        for id in ids {
            let scene = SceneRef([0, 0, id, 0]);
            if can(&scene) != 0 {
                skip(&scene);
                skipped += 1;
            }
        }
        if skipped == 0 {
            return Err("the title does not let this cutscene be skipped yet");
        }
        println!("mods           skip_cutscene: {skipped} scene(s) skipped");
    }
    Ok(())
}

/// Mod `key` on or off (`once`: done once) for the player's person `ped`.
///
/// # Safety
/// On a thread of the title's that may call its functions; `ped` is the
/// live player; the mod's functions are build 1.0.2.1's.
unsafe fn apply(base: usize, ped: usize, key: &str, on: bool, once: bool) -> Result<(), &'static str> {
    use mods::sites::*;
    type Ped = extern "system" fn(usize);
    // SAFETY: as the caller says; each type is the function's, as XTrainerVI
    // and ReVIctory call it.
    unsafe {
        let id = ((ped + ENTITY_ID) as *const u32).read_unaligned();
        match key {
            "heal" => {
                let state = at::<extern "system" fn(u32) -> u8>(base, &PED_DEATH_STATE)(id);
                if state >= DYING {
                    return Err("the character is dying or dead");
                }
                if state == DOWNED {
                    at::<Ped>(base, &PED_REVIVE_DOWNED)(ped);
                    at::<extern "system" fn(usize, u32)>(base, &PED_SET_DOWNED)(ped, 0);
                }
                let most = at::<extern "system" fn(usize) -> f32>(base, &PED_GET_MAX_HEALTH)(ped);
                at::<extern "system" fn(usize, f32, u8)>(base, &PED_SET_HEALTH)(ped, most, 1);
            }
            "invincible" => {
                let set = at::<extern "system" fn(usize, i32, f32)>(base, &PED_SET_DAMAGE_MULTIPLIER);
                // (Off: the kinds a protection still takes away stay away.)
                let kept: Vec<i32> =
                    if on { Vec::new() } else { mods::PROOF_KINDS.iter().filter(|(k, _)| mods::is_on(k)).map(|&(_, kind)| kind).collect() };
                for kind in 0..DAMAGE_KINDS {
                    set(ped, kind, if on || kept.contains(&kind) { 0.0 } else { 1.0 });
                }
            }
            // (FAVELA 2026-12-13: one kind of damage taken away, as "invincible"
            // takes all; while it is on, "off" leaves the kind to it.)
            proof if proof_kind(proof).is_some() => {
                let kind = proof_kind(proof).unwrap_or(0);
                if !on && mods::is_on("invincible") {
                    return Ok(());
                }
                at::<extern "system" fn(usize, i32, f32)>(base, &PED_SET_DAMAGE_MULTIPLIER)(ped, kind, if on { 0.0 } else { 1.0 });
            }
            // (P5, M-M8: the title's own pause of the clock where its command is
            // found: it stops for good and lets go clean; else held each second.)
            "freeze_time" if !on => {
                FROZEN_AT.store(NOT_FROZEN, Ordering::Relaxed);
                if CLOCK_PAUSED.swap(false, Ordering::Relaxed) {
                    invoke(base, "PAUSE_CLOCK", &[0, 0])?;
                }
            }
            "freeze_time" if CLOCK_PAUSED.load(Ordering::Relaxed) && !bench_holds_clock() => {}
            "freeze_time" if !bench_holds_clock() && crate::natives::handler("PAUSE_CLOCK").is_some() => {
                invoke(base, "PAUSE_CLOCK", &[1, 0])?;
                CLOCK_PAUSED.store(true, Ordering::Relaxed);
                println!("mods           freeze_time: the title's clock is paused");
            }
            "freeze_time" => {
                // (FAVELA 14/12: the benchmark's clock for its scene, `bench_hold_clock`.)
                let bench = BENCH_CLOCK.load(Ordering::Relaxed);
                if bench != NOT_FROZEN && FROZEN_AT.swap(bench, Ordering::Relaxed) != bench {
                    println!("mods           freeze_time: held at {:02}:{:02} (benchmark)", bench / 60, bench % 60);
                }
                let mut held = FROZEN_AT.load(Ordering::Relaxed);
                if held == NOT_FROZEN {
                    let Some(hour) = peek::<4>(base + CLOCK_HOUR).map(|h| h as u32).filter(|h| *h < 24) else {
                        return Err("the clock is not readable");
                    };
                    // (The minutes, read beside the hour where they are a number of minutes; else the
                    // hour's start. Read only: no script command is called before the test run's last part.)
                    let minutes = peek::<4>(base + CLOCK_HOUR + 4).map(|m| m as u32).filter(|m| *m < 60).unwrap_or(0);
                    held = hour * 60 + minutes;
                    FROZEN_AT.store(held, Ordering::Relaxed);
                    println!("mods           freeze_time: held at {:02}:{:02}", held / 60, held % 60);
                }
                at::<extern "system" fn(i32, i32, i32)>(base, &CLOCK_SET_TIME)((held / 60) as i32, (held % 60) as i32, 0);
            }
            // (M2: the title's script commands, found by their own hash, [`crate::natives`].)
            "no_ragdoll" => {
                let me = player_ref(base, ped)?;
                invoke(base, "SET_PED_CAN_RAGDOLL", &[me[0], me[1], u64::from(!on)])?;
            }
            // (B48: each says what all of "invisible", "police ignore",
            // "everyone ignores" and "ghost" still on ask for, so turning one
            // off never undoes what another holds.)
            "invisible" => {
                let me = player_ref(base, ped)?;
                let now = presence(&|k| mods::is_on(k));
                invoke(base, "SET_ENTITY_VISIBLE", &[me[0], me[1], u64::from(now.visible)])?;
            }
            "police_ignore" => {
                let me = player_ref(base, ped)?;
                let now = presence(&|k| mods::is_on(k));
                invoke(base, "SET_POLICE_IGNORE_PLAYER", &[me[0], me[1], u64::from(now.police_ignore)])?;
            }
            "everyone_ignore" => {
                let me = player_ref(base, ped)?;
                let now = presence(&|k| mods::is_on(k));
                invoke(base, "SET_EVERYONE_IGNORE_PLAYER", &[me[0], me[1], u64::from(now.everyone_ignore)])?;
            }
            "seatbelt" => {
                let me = player_ref(base, ped)?;
                invoke(base, "SET_PED_CAN_BE_KNOCKED_OFF_VEHICLE", &[me[0], me[1], u64::from(on)])?;
            }
            // (B11: off, every vehicle it made so gets its tyres back, the
            // ones left behind too, and with the player on foot.)
            "tyres_proof" if !on => restore_touched(base, &TYRED, "SET_VEHICLE_TYRES_CAN_BURST"),
            "tyres_proof" => {
                // (Set on the vehicle the player is in, again every second, as "indestructible vehicle".)
                touch_vehicle(base, &TYRED, "SET_VEHICLE_TYRES_CAN_BURST", 0)?;
            }
            "vehicle_fix_full" => {
                let v = vehicle_ref(base)?.ok_or("the character is in no vehicle")?;
                invoke(base, "SET_VEHICLE_FIXED", &[v[0], v[1]])?;
                invoke(base, "SET_VEHICLE_DIRT_LEVEL", &[v[0], v[1], u64::from(0.0f32.to_bits())])?;
            }
            // (The extreme tab, FAVELA 2026-12-13.)
            "become_original" => {
                let own = ORIGINAL_MODEL.load(Ordering::Relaxed);
                if own == 0 || !TRANSFORMED.load(Ordering::Relaxed) {
                    return Err("the player is itself already");
                }
                start_become(base, ped, own)?;
            }
            "vehicle_jump" => {
                let Some(vehicle) = player_vehicle(base) else {
                    return Err("the character is in no vehicle");
                };
                let vehicle_id = ((vehicle + ENTITY_ID) as *const u32).read_unaligned();
                let physics = at::<extern "system" fn(u32) -> usize>(base, &PHYSICS_COMPONENT)(vehicle_id);
                if !plausible(physics) {
                    return Err("the vehicle has no physics now");
                }
                let (fx, fy) = unit(float(vehicle + FORWARD).unwrap_or(0.0), float(vehicle + FORWARD + 4).unwrap_or(0.0));
                let speed = Float4([fx * JUMP_AHEAD, fy * JUMP_AHEAD, JUMP_UP, 0.0]);
                at::<extern "system" fn(usize, *const Float4)>(base, &PHYSICS_SET_VELOCITY)(physics, &speed);
            }
            // (B11, as the tyres.)
            "vehicle_no_gravity" if !on => restore_touched(base, &FLOATED, "SET_VEHICLE_GRAVITY"),
            "vehicle_no_gravity" => {
                // (Set on the vehicle the player is in, again every second.)
                touch_vehicle(base, &FLOATED, "SET_VEHICLE_GRAVITY", 0)?;
            }
            // P5 (M-M2, M-M4, M-M5, M-M6, M-M9, M-M10).
            "police_radio_off" if !on => {}
            "police_radio_off" => {
                invoke(base, "CANCEL_ALL_POLICE_REPORTS", &[])?;
            }
            "no_random_cops" => {
                invoke(base, "SET_CREATE_RANDOM_COPS", &[u64::from(!on)])?;
            }
            "no_trains" => {
                invoke(base, "SET_RANDOM_TRAINS", &[u64::from(!on)])?;
            }
            "no_cam_shake" => {
                CAM_CALM.store(on, Ordering::Relaxed);
                if on {
                    invoke(base, "STOP_GAMEPLAY_CAM_SHAKING", &[1])?;
                    invoke(base, "SET_GAMEPLAY_CAM_SHAKE_AMPLITUDE", &[u64::from(0.0f32.to_bits())])?;
                }
            }
            "lightning_now" => {
                invoke(base, "FORCE_LIGHTNING_FLASH", &[])?;
            }
            "delete_spawned" => {
                let (peds, vehicles) = delete_spawned(base);
                if peds + vehicles == 0 {
                    return Err("nothing you made is left");
                }
                println!("mods           delete_spawned: {peds} person(s) and {vehicles} vehicle(s) taken away");
            }
            "enter_nearest" => enter_nearest(base, ped)?,
            "ghost" => {
                let me = player_ref(base, ped)?;
                let now = presence(&|k| mods::is_on(k));
                invoke(base, "SET_ENTITY_VISIBLE", &[me[0], me[1], u64::from(now.visible)])?;
                invoke(base, "SET_EVERYONE_IGNORE_PLAYER", &[me[0], me[1], u64::from(now.everyone_ignore)])?;
                invoke(base, "SET_POLICE_IGNORE_PLAYER", &[me[0], me[1], u64::from(now.police_ignore)])?;
            }
            "enter_last_vehicle" => {
                let me = player_ref(base, ped)?;
                let r = invoke(base, "GET_PLAYERS_LAST_VEHICLE", &[])?;
                if r[0] == 0 && r[1] == 0 {
                    return Err("the character has no last vehicle");
                }
                invoke(base, "SET_PED_INTO_VEHICLE", &[me[0], me[1], r[0], r[1], DRIVER_SEAT])?;
            }
            "infinite_ammo" => {
                let inventory = at::<extern "system" fn(u32) -> usize>(base, &INVENTORY_GET)(id);
                if inventory == 0 {
                    return Err("the character has no inventory");
                }
                at::<extern "system" fn(usize, u8)>(base, &INV_SET_INFINITE_CLIP)(inventory + INVENTORY_QUERY, u8::from(on));
                at::<extern "system" fn(usize, u8)>(base, &INV_SET_INFINITE_AMMO)(inventory + INVENTORY_QUERY, u8::from(on));
                let component = at::<extern "system" fn(usize) -> usize>(base, &PED_COMPONENT_15)(ped);
                if component != 0 {
                    let flags = (component + COMPONENT_15_FLAGS) as *mut u32;
                    let now = flags.read_unaligned();
                    flags.write_unaligned(if on { now | INFINITE_CLIP } else { now & !INFINITE_CLIP });
                }
            }
            "infinite_stamina" => {
                at::<extern "system" fn(usize, u32, u8)>(base, &PED_SET_CONFIG_FLAG)(ped, FLAG_INFINITE_STAMINA, u8::from(on));
            }
            "fast_run" => {
                let component = at::<extern "system" fn(u32) -> usize>(base, &PED_COMPONENT_51)(id);
                if component == 0 {
                    return Err("the character has no player component");
                }
                ((component + RUN_MULTIPLIER) as *mut f32).write_unaligned(if on { FAST_RUN } else { 1.0 });
            }
            "clear_wanted" => at::<extern "system" fn(usize, i32, u8, u8, u8)>(base, &SET_WANTED)(ped, 0, 1, 1, 1),
            // (Its "off", and that of the two below, is [`apply_anywhere`]'s.)
            "never_wanted" | "slow_motion" | "no_traffic" if !on => return apply_anywhere(base, key, on),
            "never_wanted" => {
                // (B47: what the title capped the stars at, read before ours.)
                read_title_cap(base);
                at::<extern "system" fn(usize, i32, u8, u8, u8)>(base, &SET_WANTED)(ped, 0, 1, 1, 1);
                at::<extern "system" fn(i32)>(base, &WANTED_SET_MAX_LEVEL)(0);
                cap_keep().wrote(0);
            }
            "next_time" => {
                let Some(hour) = peek::<4>(base + CLOCK_HOUR).map(|h| h as u32 as i32).filter(|h| (0..24).contains(h)) else {
                    return Err("the clock is not readable");
                };
                let to = next_hour(hour);
                at::<extern "system" fn(i32, i32, i32)>(base, &CLOCK_SET_TIME)(to, 0, 0);
                // (B44: "freeze time" holds the new hour from now on.)
                FROZEN_AT.store(frozen_after_set(FROZEN_AT.load(Ordering::Relaxed), to), Ordering::Relaxed);
            }
            "slow_motion" => {
                if peek::<1>(base + TIME_WARP_BLOCKED) != Some(0) {
                    return Err(TIME_TAKEN);
                }
                at::<extern "system" fn(f32)>(base, &TIME_SCALE_SET)(SLOW);
                LAST_SCALE.store(SLOW.to_bits(), Ordering::Relaxed);
            }
            "repair_vehicle" => {
                let Some(vehicle) = peek::<8>(base + PLAYER_VEHICLE).map(|v| v as usize).filter(|&v| v != 0) else {
                    return Err("the character is in no vehicle");
                };
                at::<Ped>(base, &VEHICLE_REQUEST_FIX)(vehicle);
            }
            // (XTrainerVI's `set_weather_now`, GPL-3.0-or-later: the kind's
            // index, the forced one reset, then set now and held.)
            "next_weather" => {
                let Some(count) = peek::<4>(base + WEATHER_COUNT).filter(|c| (1..4096).contains(c)) else {
                    return Err("the title has no weather table yet");
                };
                let held = peek::<4>(base + WEATHER_FORCED).map(|f| f as u32 as i32);
                let index = at::<extern "system" fn(u32) -> i32>(base, &WEATHER_INDEX);
                let after = Some(WEATHER_AT.load(Ordering::Relaxed)).filter(|&a| a < WEATHERS.len());
                let fits = |hash: u32| {
                    let kind = index(hash);
                    kind >= 0 && (kind as u64) < count && Some(kind) != held
                };
                let Some(chosen) = next_of(&WEATHERS, after, fits) else {
                    return Err("the title has none of the known weathers");
                };
                let kind = index(WEATHERS[chosen]);
                if kind < 0 || kind as u64 >= count {
                    return Err("the title has none of the known weathers");
                }
                at::<extern "system" fn(u8)>(base, &WEATHER_RESET_FORCED)(1);
                at::<extern "system" fn(u32, u32)>(base, &WEATHER_SET_NOW_PERSIST)(kind as u32, 0);
                WEATHER_AT.store(chosen, Ordering::Relaxed);
                WEATHER_HELD.store(true, Ordering::Relaxed);
                // (An "all off" still waiting to let the weather go would let this one go.)
                pending().weather = None;
                println!("mods           next_weather: the {}. of the known kinds (the title's kind {kind}), held", chosen + 1);
            }
            "natural_weather" => {
                at::<extern "system" fn()>(base, &WEATHER_CLEAR_PERSIST)();
                WEATHER_HELD.store(false, Ordering::Relaxed);
            }
            // (XTrainerVI's "no traffic", GPL-3.0-or-later: the density of
            // the cars that drive and of those that park, held at nothing
            // until reset. Cars already out drive on.)
            "no_traffic" => {
                let nothing = u64::from(0.0f32.to_bits());
                command(base, &CMD_SET_TRAFFIC, &[nothing]);
                command(base, &CMD_SET_PARKED, &[nothing]);
            }
            "clear_area" => {
                let (vehicles, peds) = clear_area(base, ped)?;
                println!("mods           clear_area: {vehicles} vehicle(s) and {peds} person(s) taken away");
            }
            "spawn_vehicle" => {
                if !HELPERS_OK.load(Ordering::Acquire) {
                    return Err("a closure's helpers are not where build 1.0.2.1 has them");
                }
                if pending().spawn.is_some() {
                    return Err("a vehicle is on its way already");
                }
                if spawn_too_soon(now_ms(), SPAWN_ASKED_MS.load(Ordering::Relaxed)) {
                    return Err("a vehicle was just asked for");
                }
                if peek::<8>(base + PLAYER_VEHICLE) != Some(0) {
                    return Err("the character is in a vehicle");
                }
                if !room_for_vehicle(base) {
                    return Err("no room for another vehicle");
                }
                let after = Some(SPAWN_AT.load(Ordering::Relaxed)).filter(|&a| a < VEHICLES.len());
                let Some(chosen) = next_of(&VEHICLES, after, |hash| model_of(base, hash).is_some()) else {
                    return Err("this copy of the title has none of the known vehicles");
                };
                SPAWN_AT.store(chosen, Ordering::Relaxed);
                let model = VEHICLES[chosen];
                let Some((_, model_id)) = model_of(base, model) else {
                    return Err("the vehicle's model is gone");
                };
                // The request is held until the vehicle is asked for (or given up).
                let mut request = Box::new(Block([0u8; 16]));
                at::<extern "system" fn(*mut u8, u32)>(base, &MODEL_REQUEST_BLOCKING)(request.0.as_mut_ptr(), model_id);
                if model_loaded(base, &request) {
                    let made = create_vehicle(base, ped, model, model_id);
                    release_model(base, &mut request);
                    made?;
                    println!("mods           spawn_vehicle: the {}. of the known models, asked of the title's factory", chosen + 1);
                } else {
                    let mut p = pending();
                    p.spawn = Some(Spawn {
                        request,
                        model,
                        id: model_id,
                        ped,
                        ped_id: id,
                        wait: Wait::new(now_ms(), MODEL_STEP_MS, MODEL_WAIT_MS),
                    });
                    PENDING_AT.store(p.next(), Ordering::Relaxed);
                    println!(
                        "mods           spawn_vehicle: the {}. of the known models loads (waited for up to {} s)",
                        chosen + 1,
                        MODEL_WAIT_MS / 1000
                    );
                }
            }
            // (XTrainerVI's `give_weapon` over a fixed list, GPL-3.0-or-later.
            // Nothing is drawn: several draws in one tick end the title.)
            "give_weapons" => {
                let inventory = at::<extern "system" fn(u32) -> usize>(base, &INVENTORY_GET)(id);
                if inventory == 0 {
                    return Err("the character has no inventory");
                }
                let Some(registry) = pointer(base + ITEMDEF_REGISTRY) else {
                    return Err("the title's items are not loaded yet");
                };
                let Some(none) = peek::<4>(base + INV_TXN_NONE).map(|n| n as u32) else {
                    return Err("the title's inventories are not readable");
                };
                let find = at::<extern "system" fn(usize, u32) -> usize>(base, &ITEMDEF_FIND);
                let info_of = at::<extern "system" fn(u32) -> usize>(base, &WEAPON_INFO_FIND);
                let takes = at::<extern "system" fn(usize, usize, u8) -> u8>(base, &INV_CAN_ADD_WEAPON);
                let add = at::<extern "system" fn(usize, *mut u32, *const u8, *mut u8)>(base, &INV_ADD_WEAPON);
                let mut given = 0;
                for hash in WEAPONS {
                    if NEVER_GIVEN.contains(&hash) {
                        continue;
                    }
                    // (Not an item of this title's, or not a weapon: passed over.)
                    let record = find(registry, hash);
                    if !plausible(record) || peek::<4>(record + ITEM_KIND) != Some(u64::from(KIND_WEAPON)) {
                        continue;
                    }
                    // (Its data not loaded, or the title would not let it be carried now: passed over.)
                    let info = info_of(hash);
                    if !plausible(info) || takes(inventory + INVENTORY_QUERY, info, 0) == 0 {
                        continue;
                    }
                    // Rounds only where they are an item the title gives (none for a bat).
                    let gives_rounds = ammo_item(&mods::here, info).is_some_and(|ammo| {
                        let item = find(registry, ammo);
                        plausible(item) && peek::<1>(item + ITEM_FLAGS).is_some_and(|f| f & ITEM_NOT_GIVEN == 0)
                    });
                    let request = weapon_request(hash, if gives_rounds { ROUNDS } else { 0 });
                    let mut answer = Block([0u8; WEAPON_ANSWER_LEN]);
                    let mut transaction = none;
                    add(inventory + INVENTORY_QUERY, &mut transaction, request.0.as_ptr(), answer.0.as_mut_ptr());
                    if transaction != 0 && transaction != none {
                        given += 1;
                    }
                }
                if given == 0 {
                    return Err("the title took none of the weapons here");
                }
                println!("mods           give_weapons: {given} weapon(s) asked for");
            }
            // (XTrainerVI's `teleport_to_waypoint`, GPL-3.0-or-later: held
            // over the place until its ground is there. In a vehicle, the
            // vehicle is moved, with who is in it, by its own function: the
            // vehicles' `SetPosition`, in XTrainerVI and ReVIctory both.)
            "teleport_waypoint" => {
                let Some((x, y)) = pointer(base + WAYPOINT_MGR).and_then(|manager| waypoint(&mods::here, manager)) else {
                    return Err("no waypoint on the map");
                };
                start_teleport(base, ped, id, x, y, None)?;
            }
            // (Healed as "heal" does, but never brought back from down: the
            // switch keeps the health whole, once a second.)
            "infinite_health" if !on => {}
            "infinite_health" => {
                let state = at::<extern "system" fn(u32) -> u8>(base, &PED_DEATH_STATE)(id);
                if state >= DOWNED {
                    return Err("the character is down");
                }
                let most = at::<extern "system" fn(usize) -> f32>(base, &PED_GET_MAX_HEALTH)(ped);
                at::<extern "system" fn(usize, f32, u8)>(base, &PED_SET_HEALTH)(ped, most, 1);
            }
            // (XTrainerVI's `WANTED_SET_LEVEL` and ReVIctory's "clear wanted"
            // call the same function: a level up to the title's most.)
            "wanted_up" | "wanted_down" => {
                let Some(level) = crate::wanted::level_now() else {
                    return Err("the wanted level is not readable in this copy");
                };
                let to = if key == "wanted_up" {
                    if mods::switched_on().iter().any(|&i| MODS[i].key == "never_wanted") {
                        return Err("never wanted is on");
                    }
                    if level >= MOST_STARS {
                        return Err("already at the most stars");
                    }
                    stars_up(level)
                } else {
                    stars_down(level).ok_or("no stars to take")?
                };
                at::<extern "system" fn(usize, i32, u8, u8, u8)>(base, &SET_WANTED)(ped, to as i32, 1, 1, 1);
                println!("mods           {key}: {level} -> {to} star(s)");
            }
            // (Set on the vehicle the player is in, again every second: one
            // left keeps it while the switch is on. Off: each vehicle it made
            // so gets back the bits it had of its own, a mission's too.)
            "vehicle_god" if !on => restore_proofed(base),
            "vehicle_god" => {
                if let Some(vehicle) = player_vehicle(base) {
                    vehicle_proof(base, vehicle)?;
                }
            }
            "vehicle_boost" => {
                let Some(vehicle) = player_vehicle(base) else {
                    return Err("the character is in no vehicle");
                };
                let vehicle_id = ((vehicle + ENTITY_ID) as *const u32).read_unaligned();
                let physics = at::<extern "system" fn(u32) -> usize>(base, &PHYSICS_COMPONENT)(vehicle_id);
                if !plausible(physics) {
                    return Err("the vehicle has no physics now");
                }
                let Some(ahead) = facing(vehicle) else {
                    return Err("the way the vehicle faces is not readable");
                };
                let speed = Float4([ahead[0] * BOOST, ahead[1] * BOOST, ahead[2] * BOOST, 0.0]);
                at::<extern "system" fn(usize, *const Float4)>(base, &PHYSICS_SET_VELOCITY)(physics, &speed);
            }
            "flip_vehicle" => {
                let Some(vehicle) = player_vehicle(base) else {
                    return Err("the character is in no vehicle");
                };
                // Its own function for it is the one this build's vehicles have.
                if pointer(vehicle).and_then(|table| peek::<8>(table + VTABLE_SET_HEADING)) != Some((base + CVEHICLE_SET_HEADING.rva) as u64) {
                    return Err("the vehicle is not turned as build 1.0.2.1's are");
                }
                let (Some(fx), Some(fy)) = (float(vehicle + FORWARD), float(vehicle + FORWARD + 4)) else {
                    return Err("the way the vehicle faces is not readable");
                };
                at::<extern "system" fn(usize, f32)>(base, &CVEHICLE_SET_HEADING)(vehicle, heading_of(fx, fy));
                at::<extern "system" fn(usize)>(base, &VEHICLE_PLACE_ON_GROUND)(vehicle);
            }
            "skip_cutscene" => skip_cutscene(base)?,
            _ => return Err("nothing carries this mod out yet"),
        }
    }
    let _ = once;
    Ok(())
}

/// The stars "one star more" sets, from `level`.
fn stars_up(level: u32) -> u32 {
    (level + 1).min(MOST_STARS)
}

/// The stars "one star less" sets, from `level`: none with none.
fn stars_down(level: u32) -> Option<u32> {
    level.checked_sub(1)
}

/// The vehicle the player is in, if it is one (its kind) and readable.
fn player_vehicle(base: usize) -> Option<usize> {
    pointer(base + PLAYER_VEHICLE)
        .filter(|&v| peek::<1>(v + ENTITY_KIND) == Some(u64::from(KIND_IS_VEHICLE)) && peek::<4>(v + ENTITY_ID).is_some())
}

/// A direction of length one, from what an entity has as the way it faces;
/// none where it is no number or far from one long.
fn unit3([x, y, z]: [f32; 3]) -> Option<[f32; 3]> {
    let length = (x * x + y * y + z * z).sqrt();
    (length.is_finite() && (0.5..2.0).contains(&length)).then(|| [x / length, y / length, z / length])
}

/// The way the entity at `entity` faces, of length one.
fn facing(entity: usize) -> Option<[f32; 3]> {
    unit3([float(entity + FORWARD)?, float(entity + FORWARD + 4)?, float(entity + FORWARD + 8)?])
}

/// The heading (radians) of a way facing (`fx`, `fy`) in the plane, as the
/// title's `SetHeading` takes it (XTrainerVI's `heading_of`).
fn heading_of(fx: f32, fy: f32) -> f32 {
    let heading = (-fx).atan2(fy);
    if heading.is_finite() { heading } else { 0.0 }
}

/// The vehicle at `vehicle` takes no damage: the proof bits of its health
/// component (made where it has none yet). A vehicle whose bits this sets
/// is kept in [`Pending::proofed`] with the bits it had of its own; one
/// that had them all already (a mission's) is not ours, and left so.
///
/// # Safety
/// As [`apply`]; `vehicle` is the player's live vehicle.
unsafe fn vehicle_proof(base: usize, vehicle: usize) -> Result<(), &'static str> {
    let id = peek::<4>(vehicle + ENTITY_ID).ok_or("the vehicle is not readable")? as u32;
    // SAFETY: as the caller says; each type is the function's, as XTrainerVI
    // and ReVIctory call it, and the byte is written only where it was read.
    unsafe {
        let Some(world) = pointer(base + ECS_WORLD) else {
            return Err("the title's entities are not ready");
        };
        let component = at::<extern "system" fn(usize, usize) -> usize>(base, &sites::HEALTH_COMPONENT_CREATE)(world, vehicle);
        if !plausible(component) {
            return Err("the vehicle has no health component");
        }
        let Some(bits) = peek::<1>(component + VEHICLE_DAMAGE_PROOF).map(|b| b as u8) else {
            return Err("the vehicle's health is not readable");
        };
        let want = bits | DAMAGE_PROOF_ALL;
        if want != bits {
            ((component + VEHICLE_DAMAGE_PROOF) as *mut u8).write_volatile(want);
            note_proofed(&mut pending().proofed, Proofed { vehicle, id, own: bits & DAMAGE_PROOF_ALL });
        }
    }
    Ok(())
}

/// `new` kept in `list` of the vehicles made indestructible, unless it is
/// there already (then the bits it had first are kept).
fn note_proofed(list: &mut Vec<Proofed>, new: Proofed) {
    if !list.iter().any(|p| p.vehicle == new.vehicle && p.id == new.id) {
        list.push(new);
    }
}

/// A vehicle's proof byte `bits` with its own proof bits `own` back, and
/// the rest of the byte as it is.
fn proof_restored(bits: u8, own: u8) -> u8 {
    (bits & !DAMAGE_PROOF_ALL) | (own & DAMAGE_PROOF_ALL)
}

/// "Indestructible vehicle" off: each vehicle it made so that is still that
/// vehicle (its id, its kind) gets its own proof bits back; the list is
/// emptied (one gone is forgotten).
///
/// # Safety
/// As [`apply`].
unsafe fn restore_proofed(base: usize) {
    // (Taken out while the title is called: no lock is held over its functions.)
    let proofed = std::mem::take(&mut pending().proofed);
    for p in proofed {
        let same = peek::<4>(p.vehicle + ENTITY_ID) == Some(u64::from(p.id))
            && peek::<1>(p.vehicle + ENTITY_KIND) == Some(u64::from(KIND_IS_VEHICLE));
        if !same {
            continue;
        }
        // SAFETY: as the caller says; the function's type is the one
        // XTrainerVI and ReVIctory call it with, and the byte is written only
        // where it was read.
        unsafe {
            let component = at::<extern "system" fn(u32) -> usize>(base, &sites::HEALTH_COMPONENT)(p.id);
            if !plausible(component) {
                continue;
            }
            let Some(bits) = peek::<1>(component + VEHICLE_DAMAGE_PROOF).map(|b| b as u8) else {
                continue;
            };
            let want = proof_restored(bits, p.own);
            if want != bits {
                ((component + VEHICLE_DAMAGE_PROOF) as *mut u8).write_volatile(want);
            }
        }
    }
}

/// The hour "next time of day" sets, from `hour`: the next of [`HOURS`].
fn next_hour(hour: i32) -> i32 {
    match hour {
        0..=7 => HOURS[0],
        8..=11 => HOURS[1],
        12..=18 => HOURS[2],
        _ => HOURS[3],
    }
}

// ---------------------------------------------------------------------------
// P5 (F10 input plan, 16/12): what the switches and values of the mods leave
// on the title's things, kept so that "off" and "all off" give it back (B11,
// B45, B47, B48), and the new mods' own (M-M2 to M-M10).

/// A vehicle a switch changed: where it was, its entity id, and the
/// reference the script commands took it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Touched {
    vehicle: usize,
    id: u32,
    r: [u64; 2],
}

/// B11: the vehicles "bulletproof tyres" and "no gravity" changed, given
/// back when switched off (or at "all off"), the ones left behind too.
static TYRED: Mutex<Vec<Touched>> = Mutex::new(Vec::new());
static FLOATED: Mutex<Vec<Touched>> = Mutex::new(Vec::new());
/// B45: the car "more top speed" gave more to, and the game's speed set last.
static POWERED: Mutex<Option<Touched>> = Mutex::new(None);
static LAST_SCALE: AtomicU32 = AtomicU32::new(0x3F80_0000);
/// M-M8: the clock paused by the title's own command.
static CLOCK_PAUSED: AtomicBool = AtomicBool::new(false);
/// What the new values changed, to be given back at "all off".
static RECHARGED: AtomicBool = AtomicBool::new(false);
static TRAFFIC_HELD: AtomicBool = AtomicBool::new(false);
static WEATHER_OVERRIDE: AtomicBool = AtomicBool::new(false);
static ENEMIES_CHANGED: AtomicBool = AtomicBool::new(false);
/// M-M2: the most stars the player chose (-1: none).
static WANTED_CAP_PICKED: AtomicI32 = AtomicI32::new(-1);

fn locked<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `new` kept in `list` unless it is there already.
fn note_touched(list: &mut Vec<Touched>, new: Touched) {
    if !list.iter().any(|t| t.vehicle == new.vehicle && t.id == new.id) {
        list.push(new);
    }
}

/// The references of `list` whose vehicle is still that vehicle (`there`).
fn alive_refs(list: &[Touched], there: impl Fn(&Touched) -> bool) -> Vec<[u64; 2]> {
    list.iter().filter(|t| there(t)).map(|t| t.r).collect()
}

/// Whether the vehicle `t` changed is still that vehicle (its id, its kind).
fn touched_still_there(t: &Touched) -> bool {
    peek::<4>(t.vehicle + ENTITY_ID) == Some(u64::from(t.id)) && peek::<1>(t.vehicle + ENTITY_KIND) == Some(u64::from(KIND_IS_VEHICLE))
}

/// Command `name` (a vehicle's reference, then a bool) with `value` on the
/// vehicle the player is in, kept in `list`: nothing on foot.
///
/// # Safety
/// As [`apply`].
unsafe fn touch_vehicle(base: usize, list: &'static Mutex<Vec<Touched>>, name: &str, value: u64) -> Result<(), &'static str> {
    let Some(car) = player_vehicle(base) else { return Ok(()) };
    // SAFETY: as the caller says; the command takes the reference and a bool.
    unsafe {
        let Some(r) = vehicle_ref(base)? else { return Ok(()) };
        invoke(base, name, &[r[0], r[1], value])?;
        if let Some(id) = peek::<4>(car + ENTITY_ID) {
            note_touched(&mut locked(list), Touched { vehicle: car, id: id as u32, r });
        }
    }
    Ok(())
}

/// B11: command `name` with 1 (as the title has it) on every vehicle of
/// `list` that is still there; the list emptied.
///
/// # Safety
/// As [`apply`].
unsafe fn restore_touched(base: usize, list: &'static Mutex<Vec<Touched>>, name: &str) {
    let taken = std::mem::take(&mut *locked(list));
    for r in alive_refs(&taken, touched_still_there) {
        // SAFETY: as the caller says; the reference is the one the vehicle was changed by, on that vehicle still.
        let _ = unsafe { invoke(base, name, &[r[0], r[1], 1]) };
    }
}

/// B44: what "freeze time" holds once the clock was set to `hour`.
fn frozen_after_set(frozen: u32, hour: i32) -> u32 {
    if frozen == NOT_FROZEN { NOT_FROZEN } else { hour.rem_euclid(24) as u32 * 60 }
}

/// M-M8: what "freeze time" holds once `hours` were added to the clock.
fn frozen_after_add(frozen: u32, hours: i32) -> u32 {
    if frozen == NOT_FROZEN { NOT_FROZEN } else { (i64::from(frozen) + i64::from(hours) * 60).rem_euclid(24 * 60) as u32 }
}

/// B48: whether the player is seen, and by whom it is let be, as all of
/// "invisible", "police ignore", "everyone ignores" and "ghost" that are on
/// ask (`on`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Presence {
    visible: bool,
    police_ignore: bool,
    everyone_ignore: bool,
}

fn presence(on: &dyn Fn(&str) -> bool) -> Presence {
    let ghost = on("ghost");
    Presence {
        visible: !(on("invisible") || ghost),
        police_ignore: on("police_ignore") || ghost,
        everyone_ignore: on("everyone_ignore") || ghost,
    }
}

/// B47, M-M2: the cap of stars the title set (a mission's), kept so that
/// ours is undone to it: the last one read that was not ours nor 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct CapKeep {
    title: Option<i32>,
    ours: Option<i32>,
}

impl CapKeep {
    /// The cap read now.
    fn read(&mut self, now: i32) {
        if (1..=MOST_WANTED).contains(&now) && Some(now) != self.ours {
            self.title = Some(now);
        }
    }

    /// Ours written.
    fn wrote(&mut self, cap: i32) {
        self.ours = Some(cap);
    }

    /// Ours let go: the cap to set back (the most, with none read).
    fn give_back(&mut self) -> i32 {
        self.ours = None;
        self.title.unwrap_or(MOST_WANTED)
    }
}

static CAP: Mutex<CapKeep> = Mutex::new(CapKeep { title: None, ours: None });

fn cap_keep() -> MutexGuard<'static, CapKeep> {
    locked(&CAP)
}

/// The cap the title has now, read where its command is found (B47).
///
/// # Safety
/// As [`apply`].
unsafe fn read_title_cap(base: usize) {
    if crate::natives::handler("GET_MAX_WANTED_LEVEL").is_none() {
        return;
    }
    // SAFETY: as the caller says; the command takes nothing.
    if let Ok(r) = unsafe { invoke(base, "GET_MAX_WANTED_LEVEL", &[]) } {
        cap_keep().read(r[0] as u32 as i32);
    }
}

/// B47: the cap "never wanted" leaves when switched off: the player's own
/// (M-M2) if chosen, else the title's before ours.
fn cap_after_never_wanted() -> i32 {
    let picked = WANTED_CAP_PICKED.load(Ordering::Relaxed);
    let mut keep = cap_keep();
    if picked >= 0 {
        keep.wrote(picked);
        picked
    } else {
        keep.give_back()
    }
}

/// M-M7: the settings file's key of the places kept.
pub(crate) const PLACES_KEY: &str = "mods_places";
static PLACES_READ: AtomicBool = AtomicBool::new(false);

/// The places kept, read from the settings file once it has them (C10);
/// a place kept in this run is never replaced by the file's.
fn places() -> MutexGuard<'static, [Option<[f32; 3]>; mods::PLACES as usize]> {
    let mut kept = locked(&PLACES);
    if !PLACES_READ.load(Ordering::Relaxed)
        && let Some(text) = crate::settings::own_get(PLACES_KEY)
    {
        PLACES_READ.store(true, Ordering::Relaxed);
        for (slot, read) in kept.iter_mut().zip(parse_places(&text)) {
            if slot.is_none() {
                *slot = read;
            }
        }
    }
    kept
}

/// The places as the settings file keeps them: `x,y,z` each, `-` for none, joined with `;`.
fn places_text(places: &[Option<[f32; 3]>]) -> String {
    places
        .iter()
        .map(|p| p.map_or_else(|| "-".to_owned(), |[x, y, z]| format!("{x:.2},{y:.2},{z:.2}")))
        .collect::<Vec<_>>()
        .join(";")
}

/// The places [`places_text`] wrote (one not read is none).
fn parse_places(text: &str) -> Vec<Option<[f32; 3]>> {
    text.split(';')
        .take(mods::PLACES as usize)
        .map(|p| {
            let v: Vec<f32> = p.split(',').filter_map(|n| n.trim().parse().ok()).filter(|n: &f32| n.is_finite()).collect();
            <[f32; 3]>::try_from(v.as_slice()).ok().filter(|c| c.iter().all(|n| n.abs() < FAR))
        })
        .collect()
}

/// B43: where a teleport lands, with `kept` the height of a place kept,
/// `ground` the ground found (if any), `late` its time over.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Landing {
    At(f32),
    Wait,
}

/// How far from a place's kept height its floor may be.
const KEPT_WITHIN: f32 = 3.0;
/// How far above a place's kept height its floor is looked for from.
const KEPT_PROBE_ABOVE: f32 = 2.0;

fn landing(kept: Option<f32>, ground: Option<f32>, late: bool) -> Landing {
    match (kept, ground) {
        (Some(k), Some(g)) if (g - k).abs() <= KEPT_WITHIN => Landing::At(g + ABOVE_GROUND),
        // (No floor near it in time: the height kept, as it was saved.)
        (Some(k), _) if late => Landing::At(k),
        (None, Some(g)) => Landing::At(g + ABOVE_GROUND),
        _ => Landing::Wait,
    }
}

/// B18: whether the vehicle left for a swapped one is taken away: only the
/// street's own, no script's, with nobody of a story in it.
fn may_take_replaced(ambient: bool, owned: bool, occupied: bool) -> bool {
    ambient && !owned && !occupied
}

/// M-M5: the persons and vehicles our mods made (at most [`MOST_MADE`] of each).
static MADE_PEDS: Mutex<Vec<[u64; 2]>> = Mutex::new(Vec::new());
static MADE_VEHICLES: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
const MOST_MADE: usize = 32;

fn made_peds() -> MutexGuard<'static, Vec<[u64; 2]>> {
    locked(&MADE_PEDS)
}

fn made_vehicles() -> MutexGuard<'static, Vec<(usize, u32)>> {
    locked(&MADE_VEHICLES)
}

/// `new` kept in `list` (the oldest forgotten past [`MOST_MADE`]).
fn note_made<T: PartialEq>(list: &mut Vec<T>, new: T) {
    if list.contains(&new) {
        return;
    }
    if list.len() >= MOST_MADE {
        list.remove(0);
    }
    list.push(new);
}

/// M-M5: what our mods made taken away: the persons still there, by the
/// title's command; the vehicles that are still those vehicles, not the
/// player's, no script's and with nobody of a story in them, by the
/// function "clear the area" uses (where it is build 1.0.2.1's). How many of each.
///
/// # Safety
/// As [`apply`].
unsafe fn delete_spawned(base: usize) -> (usize, usize) {
    use mods::sites::{ENTITY_SCRIPT_OWNER, VEHICLE_DELETE, VEHICLE_NONRANDOM_OCCUPANT};
    let (peds, vehicles) = (std::mem::take(&mut *made_peds()), std::mem::take(&mut *made_vehicles()));
    let mut taken = (0, 0);
    // SAFETY: as the caller says; each command takes these cells (a
    // reference by its address for the deletion), and each function is
    // called only where it is build 1.0.2.1's.
    unsafe {
        for r in peds {
            if invoke(base, "DOES_ENTITY_EXIST", &[r[0], r[1]]).is_ok_and(|e| e[0] as u8 != 0) {
                let mut handle = r;
                if invoke(base, "DELETE_PED", &[handle.as_mut_ptr() as u64]).is_ok() {
                    taken.0 += 1;
                }
            }
        }
        if [VEHICLE_DELETE, VEHICLE_NONRANDOM_OCCUPANT, ENTITY_SCRIPT_OWNER].iter().all(|s| mods::there(base, s)) {
            let player_car = peek::<8>(base + PLAYER_VEHICLE).map(|v| v as usize);
            let occupied = at::<extern "system" fn(u32) -> u8>(base, &VEHICLE_NONRANDOM_OCCUPANT);
            let owner = at::<extern "system" fn(usize) -> usize>(base, &ENTITY_SCRIPT_OWNER);
            let delete = at::<extern "system" fn(usize, u32)>(base, &VEHICLE_DELETE);
            for (vehicle, id) in vehicles {
                let same = touched_still_there(&Touched { vehicle, id, r: [0, 0] });
                if same && player_car != Some(vehicle) && occupied(id) == 0 && owner(vehicle) == 0 {
                    delete(vehicle, 0);
                    taken.1 += 1;
                }
            }
        }
    }
    taken
}

/// How far the nearest vehicle is looked for.
const NEAREST_WITHIN: f32 = 15.0;

/// M-M6: the seat taken in a vehicle with `passengers` seats besides the
/// driver's: the driver's if free, else the first free one.
fn first_free_seat(passengers: u32, free: impl Fn(u64) -> bool) -> Option<u64> {
    std::iter::once(DRIVER_SEAT).chain((0..passengers.min(16)).map(u64::from)).find(|&seat| free(seat))
}

/// M-M6: the player put in the nearest vehicle, at the wheel or in the
/// first free seat.
///
/// # Safety
/// As [`apply`]; `ped` is the live player.
unsafe fn enter_nearest(base: usize, ped: usize) -> Result<(), &'static str> {
    if peek::<8>(base + PLAYER_VEHICLE) != Some(0) {
        return Err("the character is in a vehicle already");
    }
    let here = world_position(&mods::here, ped).ok_or("the character's place is not readable")?;
    // SAFETY: as the caller says; each command takes these cells.
    unsafe {
        let me = player_ref(base, ped)?;
        let [a, b] = vector_cells(here);
        let v = invoke(base, "GET_CLOSEST_VEHICLE", &[a, b, u64::from(NEAREST_WITHIN.to_bits()), 0, CLOSEST_ANY])?;
        if v[0] == 0 && v[1] == 0 {
            return Err("no vehicle near");
        }
        let passengers = invoke(base, "GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS", &[v[0], v[1]]).map_or(0, |r| r[0] as u32);
        let free = |seat: u64| {
            // SAFETY: as above.
            invoke(base, "IS_VEHICLE_SEAT_FREE", &[v[0], v[1], seat]).is_ok_and(|r| r[0] as u8 != 0)
        };
        let seat = first_free_seat(passengers, free).ok_or("no free seat in the nearest vehicle")?;
        invoke(base, "SET_PED_INTO_VEHICLE", &[me[0], me[1], v[0], v[1], seat])?;
        println!("mods           enter_nearest: in seat {}", seat as i64);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// FAVELA 2026-12-13 (M1-M3): values chosen in the menu, the title's script
// commands, places kept, a vehicle of any model with the player in it, and
// what the test run looks at.

/// The kind of damage protection `key` takes away ([`mods::PROOF_KINDS`]).
fn proof_kind(key: &str) -> Option<i32> {
    mods::PROOF_KINDS.iter().find(|(k, _)| *k == key).map(|&(_, kind)| kind)
}

/// The time "freeze time" holds, in minutes since midnight; [`NOT_FROZEN`]: none.
static FROZEN_AT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(NOT_FROZEN);
const NOT_FROZEN: u32 = u32::MAX;
/// The driver's seat, as `SET_PED_INTO_VEHICLE` takes it.
const DRIVER_SEAT: u64 = -1i64 as u64;
/// What `GET_CLOSEST_VEHICLE` is asked to look at (any vehicle, empty or not).
const CLOSEST_ANY: u64 = 70;
/// How far from where the factory put it a vehicle made is looked for.
const CLOSEST_WITHIN: f32 = 8.0;
/// How long after the factory's answer the player is put in its vehicle,
/// and how long that is tried for.
const ENTER_AFTER_MS: u64 = 300;
const ENTER_WAIT_MS: u64 = 4000;

/// The places "save place" kept (x, y, z), for this run.
static PLACES: Mutex<[Option<[f32; 3]>; mods::PLACES as usize]> = Mutex::new([None; mods::PLACES as usize]);

/// Script command `name` of the title's with `args` (in cells), through its
/// handler as [`crate::natives`] found it: what it gives back.
///
/// # Safety
/// As [`apply`]; `args` are what the command takes (its references live).
pub(crate) unsafe fn invoke(base: usize, name: &str, args: &[u64]) -> Result<[u64; 8], &'static str> {
    let Some(n) = crate::natives::native(name) else { return Err("no such script command") };
    let Some(rva) = crate::natives::handler(name) else { return Err("this copy of the title has no such script command") };
    if args.len() != n.args as usize {
        return Err("the script command takes other arguments");
    }
    let mut copy = Slots([0u64; 32]);
    copy.0[..args.len()].copy_from_slice(args);
    let mut result = Slots([0u64; 8]);
    let mut ctx = Ctx { args: copy.0.as_mut_ptr(), result: result.0.as_mut_ptr(), arg_count: n.args, result_count: 0 };
    // SAFETY: as the caller says; the handler was found by its own hash and
    // begins as handlers do; the context and its blocks live over the call.
    unsafe {
        let handler: extern "system" fn(*mut Ctx) = std::mem::transmute(base + rva);
        handler(&mut ctx);
    }
    Ok(result.0)
}

/// The player's reference as the script commands take it (two cells), kept
/// while the player is the same person: asked of the title once for it,
/// not at every call (references are of a pool that can run out).
static PLAYER_REF: Mutex<Option<(usize, u32, [u64; 2])>> = Mutex::new(None);
/// The reference of the vehicle the player is in, kept while it is the same.
static VEHICLE_REF: Mutex<Option<(usize, u32, [u64; 2])>> = Mutex::new(None);

/// The player's reference.
///
/// # Safety
/// As [`apply`]; `ped` is the live player.
unsafe fn player_ref(base: usize, ped: usize) -> Result<[u64; 2], &'static str> {
    let id = peek::<4>(ped + ENTITY_ID).ok_or("the character's state is not readable")? as u32;
    let mut kept = PLAYER_REF.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((p, i, r)) = *kept
        && p == ped
        && i == id
    {
        return Ok(r);
    }
    // SAFETY: as the caller says; the command takes nothing.
    let r = unsafe { invoke(base, "PLAYER_PED_ID", &[]) }?;
    let r = [r[0], r[1]];
    if r == [0, 0] {
        return Err("the title gave the player no reference");
    }
    println!("mods           natives: the player's reference is {:#x}:{:#x}", r[0], r[1]);
    *kept = Some((ped, id, r));
    Ok(r)
}

/// The reference of the vehicle the player is in; none on foot.
///
/// # Safety
/// As [`apply`].
unsafe fn vehicle_ref(base: usize) -> Result<Option<[u64; 2]>, &'static str> {
    let Some(vehicle) = player_vehicle(base) else { return Ok(None) };
    let id = peek::<4>(vehicle + ENTITY_ID).ok_or("the vehicle's state is not readable")? as u32;
    let mut kept = VEHICLE_REF.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((v, i, r)) = *kept
        && v == vehicle
        && i == id
    {
        return Ok(Some(r));
    }
    // SAFETY: as the caller says; the command takes nothing.
    let r = unsafe { invoke(base, "GET_PLAYERS_LAST_VEHICLE", &[]) }?;
    let r = [r[0], r[1]];
    if r == [0, 0] {
        return Err("the title gave the vehicle no reference");
    }
    *kept = Some((vehicle, id, r));
    Ok(Some(r))
}

/// A vector as the script commands take it: x and y in one cell, z in the next.
fn vector_cells([x, y, z]: [f32; 3]) -> [u64; 2] {
    [u64::from(x.to_bits()) | u64::from(y.to_bits()) << 32, u64::from(z.to_bits())]
}

/// A vector as the script commands give it back.
fn cells_vector(c: &[u64]) -> [f32; 3] {
    [f32::from_bits(c[0] as u32), f32::from_bits((c[0] >> 32) as u32), f32::from_bits(c[1] as u32)]
}

/// The weather of hash `hash` set now and held. (XTrainerVI's
/// `set_weather_now`, GPL-3.0-or-later: the kind's index, the forced one
/// reset, then set now and held.)
///
/// # Safety
/// As [`apply`].
unsafe fn set_weather(base: usize, hash: u32) -> Result<i32, &'static str> {
    let Some(count) = peek::<4>(base + WEATHER_COUNT).filter(|c| (1..4096).contains(c)) else {
        return Err("the title has no weather table yet");
    };
    // SAFETY: as the caller says.
    unsafe {
        let kind = at::<extern "system" fn(u32) -> i32>(base, &sites::WEATHER_INDEX)(hash);
        if kind < 0 || kind as u64 >= count {
            return Err("the title has no such weather");
        }
        hold_weather(base, kind as u32);
        Ok(kind)
    }
}

/// The weather of the title's kind `kind` set now and held.
///
/// # Safety
/// As [`apply`]; `kind` is one of the title's.
unsafe fn hold_weather(base: usize, kind: u32) {
    // SAFETY: as the caller says.
    unsafe {
        at::<extern "system" fn(u8)>(base, &sites::WEATHER_RESET_FORCED)(1);
        at::<extern "system" fn(u32, u32)>(base, &sites::WEATHER_SET_NOW_PERSIST)(kind, 0);
    }
    WEATHER_HELD.store(true, Ordering::Relaxed);
    pending().weather = None;
}

/// The title's weather types: where their table is, a record's bytes, where
/// in it the preset's and the kind's name's addresses are, the preset's rain,
/// and the first type of the season's cycle (vodka's `rain.rs`, GPL-3.0).
const WEATHER_TYPES: usize = 0x0AB4_5EB8;
const WEATHER_TYPE_BYTES: usize = 0x38;
const WEATHER_TYPE_PRESET: usize = 0x28;
const WEATHER_TYPE_KIND: usize = 0x30;
const WEATHER_PRESET_RAIN: usize = 0x18;
const WEATHER_FIRST_SEASON: usize = 17;

/// The scene's season weather, what its "weather_pick" presses take: its place
/// in [`mods::SEASON_WEATHERS`], plus 1 (0: none, the press's own choice).
static BENCH_SEASON: AtomicUsize = AtomicUsize::new(0);

/// The type chosen for each of [`mods::SEASON_WEATHERS`], plus 1 (0: not yet):
/// a scene that comes back gets the same one, whatever was done to its record.
static SEASON_TYPES: [AtomicUsize; mods::SEASON_WEATHERS.len()] = [const { AtomicUsize::new(0) }; mods::SEASON_WEATHERS.len()];

/// The benchmark's "weather_pick" presses take the season's weather `place` of
/// [`mods::SEASON_WEATHERS`] from now on (none: the menu's own).
pub fn bench_season(place: Option<usize>) {
    BENCH_SEASON.store(place.map_or(0, |p| p + 1), Ordering::Relaxed);
}

/// The season's type of kind `hash` and the rain its data asks for now: the
/// first that asks for none, else the first there is; then always that one.
fn season_type(base: usize, hash: u32) -> Result<(u32, f32), &'static str> {
    let count = peek::<4>(base + WEATHER_COUNT).filter(|c| (1..4096).contains(c)).ok_or("the title has no weather table yet")? as usize;
    let table = peek::<8>(base + WEATHER_TYPES).filter(|&t| t != 0).ok_or("the title has no weather table yet")? as usize;
    let field = |kind: usize, at: usize| peek::<8>(table + kind * WEATHER_TYPE_BYTES + at).map(|a| a as usize).filter(|&a| a != 0);
    let rain = |kind: usize| field(kind, WEATHER_TYPE_PRESET).and_then(|p| peek::<4>(p + WEATHER_PRESET_RAIN)).map_or(0.0, |r| f32::from_bits(r as u32));
    let kept = mods::SEASON_WEATHERS.iter().position(|w| w.1 == hash).map(|i| &SEASON_TYPES[i]);
    let chosen = kept.map(|k| k.load(Ordering::Relaxed)).filter(|&k| k != 0).map(|k| k - 1).or_else(|| {
        let mut all = (WEATHER_FIRST_SEASON..count).filter(|&k| field(k, WEATHER_TYPE_KIND).and_then(peek::<4>) == Some(u64::from(hash)));
        let first = all.next()?;
        Some(if rain(first) <= 0.0 { first } else { all.find(|&k| rain(k) <= 0.0).unwrap_or(first) })
    });
    let chosen = chosen.filter(|&k| k < count).ok_or("the title's season has no such weather")?;
    if let Some(kept) = kept {
        kept.store(chosen + 1, Ordering::Relaxed);
    }
    Ok((chosen as u32, rain(chosen)))
}

/// A teleport to (`x`, `y`) started: the player (or the vehicle it is in)
/// held over the place until the ground is there ([`teleport_step`]).
/// (XTrainerVI's `teleport_to_waypoint`, GPL-3.0-or-later; in a vehicle,
/// the vehicle is moved with who is in it, by its own function, as in
/// XTrainerVI and ReVIctory.)
///
/// # Safety
/// As [`apply`]; `ped` is the live player, `id` its entity id.
/// `kept`: the height of a place kept (B43): held there, its floor looked
/// for within [`KEPT_WITHIN`] of it, and that height taken if none is found.
unsafe fn start_teleport(base: usize, ped: usize, id: u32, x: f32, y: f32, kept: Option<f32>) -> Result<(), &'static str> {
    use mods::sites::*;
    if pending().teleport.is_some() {
        return Err("a teleport is under way already");
    }
    let (mover, by) = match peek::<8>(base + PLAYER_VEHICLE) {
        Some(0) => (ped, ENTITY_SET_POSITION),
        Some(_) if !mods::there(base, &VEHICLE_SET_POSITION) => {
            return Err("leave the vehicle first (this copy's vehicles are not moved as build 1.0.2.1's)");
        }
        Some(_) => match player_vehicle(base) {
            Some(vehicle) => (vehicle, VEHICLE_SET_POSITION),
            None => return Err("leave the vehicle first"),
        },
        None => return Err("the character's vehicle is not readable"),
    };
    // Its own function for it is the one this build's persons (or vehicles) have.
    if pointer(mover).and_then(|table| peek::<8>(table + VTABLE_SET_POSITION)) != Some((base + by.rva) as u64) {
        return Err("the character is not moved as build 1.0.2.1's is");
    }
    let Some(back) = world_position(&mods::here, mover) else {
        return Err("the character's place is not readable");
    };
    let Some(mover_id) = peek::<4>(mover + ENTITY_ID).map(|id| id as u32) else {
        return Err("the character's state is not readable");
    };
    // SAFETY: as the caller says.
    unsafe {
        // Held still while it waits over the place, as ReVIctory holds it: not
        // let fall, and gather speed, between two tries.
        let Some(was_frozen) = hold_still(mover, true) else {
            return Err("the character's state is not readable");
        };
        let high = match kept.filter(|z| z.is_finite() && z.abs() < FAR) {
            Some(z) => z + ABOVE_GROUND,
            None => hold_height(at::<extern "system" fn(f32, f32) -> f32>(base, &HEIGHTMAP_HEIGHT)(x, y)),
        };
        set_position(base, &by, mover, [x, y, high]);
        let mut p = pending();
        p.teleport = Some(Teleport {
            ped,
            ped_id: id,
            mover,
            mover_id,
            by,
            x,
            y,
            high,
            kept: kept.filter(|z| z.is_finite() && z.abs() < FAR),
            back,
            was_frozen,
            wait: Wait::new(now_ms(), TELEPORT_STEP_MS, TELEPORT_WAIT_MS),
        });
        PENDING_AT.store(p.next(), Ordering::Relaxed);
    }
    println!("mods           teleport: over ({x:.0}, {y:.0}); the ground is waited for (up to {} s)", TELEPORT_WAIT_MS / 1000);
    Ok(())
}

/// Mod `key` with the value chosen, `value` ([`mods::choice_value`]), with
/// the player's person `ped` if there is one.
///
/// # Safety
/// As [`apply`]; `ped` is the live player, if there is one.
unsafe fn pick(base: usize, ped: Option<usize>, key: &str, value: u64) -> Result<(), &'static str> {
    use mods::sites::*;
    let ped = ped.ok_or(NO_PLAYER)?;
    let id = peek::<4>(ped + ENTITY_ID).ok_or("the character's state is not readable")? as u32;
    let at_most = |list: usize| -> Result<usize, &'static str> {
        usize::try_from(value).ok().filter(|v| *v < list).ok_or("no such value")
    };
    // SAFETY: as the caller says; each type is the function's.
    unsafe {
        match key {
            "wanted_level" => {
                let level = at_most(MOST_STARS as usize + 1)? as i32;
                if level > 0 && mods::is_on("never_wanted") {
                    return Err("never wanted is on");
                }
                at::<extern "system" fn(usize, i32, u8, u8, u8)>(base, &SET_WANTED)(ped, level, 1, 1, 1);
            }
            "weather_pick" if BENCH_SEASON.load(Ordering::Relaxed) != 0 => {
                let place = BENCH_SEASON.load(Ordering::Relaxed) - 1;
                let (name, hash) = mods::SEASON_WEATHERS[place.min(mods::SEASON_WEATHERS.len() - 1)];
                let (kind, rain) = season_type(base, hash)?;
                hold_weather(base, kind);
                WEATHER_PICKED.store(kind as i32, Ordering::Relaxed);
                // (What the title's own data asks for, read where it stands: 0 is
                // a wet weather with no falling rain, `LARP_RAIN_FIX`.)
                tracing::info!(target: "larp_gpu::host", "weather_pick: {name}: the title's kind {kind}, rain {rain} in its data now, held");
            }
            "weather_pick" => {
                let (name, hash) = mods::WEATHERS[at_most(mods::WEATHERS.len())?];
                let kind = set_weather(base, hash)?;
                WEATHER_PICKED.store(kind, Ordering::Relaxed);
                println!("mods           weather_pick: {name} (the title's kind {kind}), held");
            }
            "hour_pick" => {
                let hour = at_most(24)? as i32;
                at::<extern "system" fn(i32, i32, i32)>(base, &CLOCK_SET_TIME)(hour, 0, 0);
                FROZEN_AT.store(frozen_after_set(FROZEN_AT.load(Ordering::Relaxed), hour), Ordering::Relaxed);
            }
            "game_speed" => {
                let speed = mods::SPEEDS[at_most(mods::SPEEDS.len())?];
                if mods::is_on("slow_motion") {
                    return Err("slow motion is on");
                }
                if peek::<1>(base + TIME_WARP_BLOCKED) != Some(0) {
                    return Err(TIME_TAKEN);
                }
                at::<extern "system" fn(f32)>(base, &TIME_SCALE_SET)(speed);
                LAST_SCALE.store(speed.to_bits(), Ordering::Relaxed);
            }
            "save_place" => {
                let slot = (value as usize).checked_sub(1).filter(|s| *s < mods::PLACES as usize).ok_or("no such place")?;
                let here = world_position(&mods::here, player_vehicle(base).unwrap_or(ped)).ok_or("the character's place is not readable")?;
                let text = {
                    let mut places = places();
                    places[slot] = Some(here);
                    places_text(&places[..])
                };
                println!("mods           save_place: place {} is ({:.1}, {:.1}, {:.1})", slot + 1, here[0], here[1], here[2]);
                // (P5, M-M7: kept in the settings file for the next runs; C10.)
                crate::settings::own_set(PLACES_KEY, &text);
            }
            "go_place" => {
                let slot = (value as usize).checked_sub(1).filter(|s| *s < mods::PLACES as usize).ok_or("no such place")?;
                let Some([x, y, z]) = places()[slot] else {
                    return Err("nothing kept in that place yet");
                };
                // (B43: the height kept too: the floor it was on, not the roof.)
                start_teleport(base, ped, id, x, y, Some(z))?;
            }
            "vehicle_power" => {
                let percent = mods::POWERS[at_most(mods::POWERS.len())?];
                let v = vehicle_ref(base)?.ok_or("the character is in no vehicle")?;
                invoke(base, "MODIFY_VEHICLE_TOP_SPEED", &[v[0], v[1], u64::from(percent.to_bits())])?;
                // (B45: the car given more is kept, for "all off" to give it back.)
                let mut last = POWERED.lock().unwrap_or_else(|e| e.into_inner());
                *last = player_vehicle(base).and_then(|car| Some(Touched { vehicle: car, id: peek::<4>(car + ENTITY_ID)? as u32, r: v }));
                if percent == 0.0 {
                    *last = None;
                }
            }
            // P5 (M-M2): the most stars, the title's own cap given back at "—".
            "wanted_cap" => {
                let at = at_most(8)?;
                read_title_cap(base);
                let to = if at == 0 {
                    WANTED_CAP_PICKED.store(-1, Ordering::Relaxed);
                    if mods::is_on("never_wanted") {
                        return Ok(());
                    }
                    cap_keep().give_back()
                } else {
                    let cap = at as i32 - 1;
                    WANTED_CAP_PICKED.store(cap, Ordering::Relaxed);
                    if mods::is_on("never_wanted") {
                        return Err("never wanted is on");
                    }
                    cap
                };
                invoke(base, "SET_MAX_WANTED_LEVEL", &[to as u32 as u64])?;
                if at != 0 {
                    cap_keep().wrote(to);
                }
                println!("mods           wanted_cap: the most stars are {to}");
            }
            // P5 (M-M3).
            "health_recharge" => {
                let times = mods::RECHARGES[at_most(mods::RECHARGES.len())?];
                let player = invoke(base, "GET_PLAYER_INDEX", &[])?[0];
                invoke(base, "SET_PLAYER_HEALTH_RECHARGE_MULTIPLIER", &[player & 0xFFFF_FFFF, u64::from(times.to_bits())])?;
                RECHARGED.store(times != 1.0, Ordering::Relaxed);
            }
            // P5 (M-M8): hours added to the clock (the one "freeze time" holds too).
            "advance_hours" => {
                let hours = mods::ADVANCE_HOURS[at_most(mods::ADVANCE_HOURS.len())?];
                invoke(base, "ADD_TO_CLOCK_TIME", &[hours as u32 as u64, 0, 0])?;
                FROZEN_AT.store(frozen_after_add(FROZEN_AT.load(Ordering::Relaxed), hours), Ordering::Relaxed);
            }
            // P5 (M-M9): the traffic's density held (its commands, as "no traffic").
            "traffic_density" => {
                let density = mods::DENSITIES[at_most(mods::DENSITIES.len())?];
                let cell = u64::from(density.to_bits());
                command(base, &CMD_SET_TRAFFIC, &[cell]);
                command(base, &CMD_SET_PARKED, &[cell]);
                TRAFFIC_HELD.store(density != 1.0, Ordering::Relaxed);
            }
            "ped_density" => {
                let at = at_most(mods::DENSITIES.len())?;
                PED_DENSITY_AT.store(at, Ordering::Relaxed);
                per_frame(base);
            }
            // P5 (M-M10): rain and wind held, the title's own again at "—".
            "rain_level" | "wind" => {
                let (list, name) =
                    if key == "rain_level" { (&mods::RAIN_LEVELS[..], "SET_RAIN") } else { (&mods::WIND_SPEEDS[..], "SET_WIND_SPEED") };
                let at = at_most(list.len())?;
                if at == 0 {
                    invoke(base, "CLEAR_OVERRIDE_WEATHER", &[])?;
                    WEATHER_OVERRIDE.store(false, Ordering::Relaxed);
                } else {
                    invoke(base, name, &[u64::from(list[at].to_bits())])?;
                    WEATHER_OVERRIDE.store(true, Ordering::Relaxed);
                }
            }
            // P5 (M-M11; unavailable until the test run proves it, `mods::NOT_YET`).
            "enemy_damage" => {
                let at = at_most(mods::ENEMY_DAMAGE.len())?;
                if at == 0 {
                    invoke(base, "RESET_AI_MELEE_WEAPON_DAMAGE_MODIFIER", &[])?;
                } else {
                    invoke(base, "SET_AI_MELEE_WEAPON_DAMAGE_MODIFIER", &[u64::from(mods::ENEMY_DAMAGE[at].to_bits())])?;
                }
                ENEMIES_CHANGED.store(at != 0, Ordering::Relaxed);
            }
            "engine" => {
                let on = at_most(2)? == 0;
                let v = vehicle_ref(base)?.ok_or("the character is in no vehicle")?;
                invoke(base, "SET_VEHICLE_ENGINE_ON", &[v[0], v[1], u64::from(on), 1, 0])?;
            }
            "spawn_model" => spawn_model(base, ped, id, value)?,
            "add_vehicle" => spawn_model_with(base, ped, id, value, false, None)?,
            "swap_vehicle" => {
                let old = player_vehicle(base).ok_or("the character is in no vehicle")?;
                let old_id = peek::<4>(old + ENTITY_ID).ok_or("the vehicle's state is not readable")? as u32;
                let place = beside(old).ok_or("the vehicle's place is not readable")?;
                spawn_model_with(base, ped, id, value, true, Some((place, (old, old_id))))?;
            }
            "become" => start_become(base, ped, value)?,
            "spawn_ped" => start_spawn_ped(base, ped, value)?,
            "player_size" => {
                let size = mods::SIZES[at_most(mods::SIZES.len())?];
                if size_way() == SIZE_BY_AXES && axes_of(&mods::here, ped).is_none() {
                    return Err("the character's axes are not where they are looked for");
                }
                SIZE.store(size.to_bits(), Ordering::Relaxed);
                // (Back to its own size: set once more at the next turn, then left alone.)
                SIZED.store(true, Ordering::Relaxed);
                println!("mods           player_size: {:.0}% (made by {})", size * 100.0, size_way_name());
                post_size();
                post_bone_size(size);
            }
            _ => return Err("nothing carries this mod out yet"),
        }
    }
    Ok(())
}

/// The player is put in the vehicle the factory made for `spawn_model`
/// (by the title's script commands), once it is there: what is waited for.
#[derive(Debug, Clone, Copy)]
struct Enter {
    model: u64,
    vehicle: usize,
    vehicle_id: u32,
    /// The vehicle the player left for this one (`swap_vehicle`): taken
    /// away once the player is in the new one, unless a script owns it.
    replaces: Option<(usize, u32)>,
    wait: Wait,
}

/// The vehicle `spawn_model` asked for, waiting for the factory's answer:
/// its model (0: none waits).
static ENTER_MODEL: AtomicU64 = AtomicU64::new(0);
/// The vehicle `swap_vehicle` replaces, while its new one is waited for.
static ENTER_REPLACES: Mutex<Option<(usize, u32)>> = Mutex::new(None);

/// A vehicle of model `model` (a key of [`crate::mods_vehicles`]) asked of
/// the title's factory, ahead of the player, as `spawn_vehicle` asks for
/// one of its own; the player is put in it after, where the script commands
/// for that are found.
///
/// # Safety
/// As [`apply`]; `ped` is the live player, `id` its entity id.
unsafe fn spawn_model(base: usize, ped: usize, id: u32, model: u64) -> Result<(), &'static str> {
    // SAFETY: as the caller says.
    unsafe { spawn_model_with(base, ped, id, model, true, None) }
}

/// As [`spawn_model`]: the player put in it if `enter`; at `place` (beside
/// the vehicle `replaces`, which is taken away after) if given.
///
/// # Safety
/// As [`spawn_model`].
unsafe fn spawn_model_with(
    base: usize,
    ped: usize,
    id: u32,
    model: u64,
    enter: bool,
    swap: Option<(([f32; 3], (f32, f32)), (usize, u32))>,
) -> Result<(), &'static str> {
    use mods::sites::*;
    if !HELPERS_OK.load(Ordering::Acquire) {
        return Err("a closure's helpers are not where build 1.0.2.1 has them");
    }
    if pending().spawn.is_some() {
        return Err("a vehicle is on its way already");
    }
    if spawn_too_soon(now_ms(), SPAWN_ASKED_MS.load(Ordering::Relaxed)) {
        return Err("a vehicle was just asked for");
    }
    if swap.is_none() && peek::<8>(base + PLAYER_VEHICLE) != Some(0) {
        return Err("the character is in a vehicle");
    }
    if !room_for_vehicle(base) {
        return Err("no room for another vehicle");
    }
    // SAFETY: as the caller says.
    unsafe {
        let Some((_, model_id)) = model_of(base, model) else {
            return Err("this copy of the title has no such vehicle");
        };
        let into = enter && mods::SPAWN_INTO.iter().all(|n| crate::natives::handler(n).is_some());
        if swap.is_some() && !into {
            return Err("this copy cannot put the player in the new vehicle");
        }
        *ENTER_REPLACES.lock().unwrap_or_else(|e| e.into_inner()) = swap.map(|(_, old)| old);
        let mut request = Box::new(Block([0u8; 16]));
        at::<extern "system" fn(*mut u8, u32)>(base, &MODEL_REQUEST_BLOCKING)(request.0.as_mut_ptr(), model_id);
        if into {
            ENTER_MODEL.store(model, Ordering::Relaxed);
        }
        if model_loaded(base, &request) || swap.is_some() {
            // (A swap does not wait for its model over several tries: the model is
            // asked for blockingly, and a model not there yet is refused.)
            if !model_loaded(base, &request) {
                release_model(base, &mut request);
                ENTER_MODEL.store(0, Ordering::Relaxed);
                ENTER_REPLACES.lock().unwrap_or_else(|e| e.into_inner()).take();
                return Err("the vehicle's model is still loading: press again in a moment");
            }
            let made = create_vehicle_at(base, ped, model, model_id, swap.map(|(place, _)| place));
            release_model(base, &mut request);
            if made.is_err() {
                ENTER_MODEL.store(0, Ordering::Relaxed);
                ENTER_REPLACES.lock().unwrap_or_else(|e| e.into_inner()).take();
            }
            made?;
            println!("mods           spawn_model: {model:#018x} asked of the title's factory");
        } else {
            let mut p = pending();
            p.spawn = Some(Spawn { request, model, id: model_id, ped, ped_id: id, wait: Wait::new(now_ms(), MODEL_STEP_MS, MODEL_WAIT_MS) });
            PENDING_AT.store(p.next(), Ordering::Relaxed);
            println!("mods           spawn_model: {model:#018x} loads (waited for up to {} s)", MODEL_WAIT_MS / 1000);
        }
    }
    Ok(())
}

/// The factory made `vehicle` (on a thread of the title's): if
/// `spawn_model` waits for it, the player is to be put in it.
fn spawned(vehicle: usize) {
    let model = ENTER_MODEL.swap(0, Ordering::Relaxed);
    if model == 0 {
        return;
    }
    let Some(vehicle_id) = peek::<4>(vehicle + ENTITY_ID).map(|i| i as u32) else { return };
    let now = now_ms();
    let replaces = ENTER_REPLACES.lock().unwrap_or_else(|e| e.into_inner()).take();
    let mut p = pending();
    p.enter = Some(Enter {
        model,
        vehicle,
        vehicle_id,
        replaces,
        wait: Wait { since: now, next: now + ENTER_AFTER_MS, every: ENTER_AFTER_MS, limit: ENTER_WAIT_MS },
    });
    PENDING_AT.store(p.next(), Ordering::Relaxed);
}

/// The player put in the vehicle `spawn_model` made: its reference looked
/// for where it is, by its model, then the player seated as its driver.
///
/// # Safety
/// As [`pending_steps`].
unsafe fn enter_step(base: usize, ped: Option<usize>, mut e: Enter, now: u64) -> Option<Enter> {
    match e.wait.turn(now) {
        Turn::NotYet => return Some(e),
        Turn::Late => {
            println!("mods           spawn_model: the player was not put in the vehicle in {} s", ENTER_WAIT_MS / 1000);
            return None;
        }
        Turn::Try => {}
    }
    let Some(ped) = ped else { return Some(e) };
    if peek::<4>(e.vehicle + ENTITY_ID) != Some(u64::from(e.vehicle_id)) {
        println!("mods           spawn_model: the vehicle made is gone");
        return None;
    }
    if peek::<8>(base + PLAYER_VEHICLE).is_some_and(|v| v as usize == e.vehicle) {
        println!("mods           spawn_model: the player is in the vehicle");
        // SAFETY: as the caller says.
        unsafe { take_replaced(base, e.replaces) };
        return None;
    }
    let Some(place) = world_position(&mods::here, e.vehicle) else { return Some(e) };
    // SAFETY: as the caller says; the references are the title's own, just given.
    let done = unsafe {
        (|| -> Result<(), &'static str> {
            let me = player_ref(base, ped)?;
            let [a, b] = vector_cells(place);
            let v = invoke(base, "GET_CLOSEST_VEHICLE", &[a, b, u64::from(CLOSEST_WITHIN.to_bits()), e.model, CLOSEST_ANY])?;
            if v[0] == 0 && v[1] == 0 {
                return Err("the title found no such vehicle there yet");
            }
            invoke(base, "SET_PED_INTO_VEHICLE", &[me[0], me[1], v[0], v[1], DRIVER_SEAT])?;
            Ok(())
        })()
    };
    match done {
        Ok(()) => {
            println!("mods           spawn_model: the player is put in the vehicle");
            mods::report("spawn_model", true, "the player is in the vehicle");
            // SAFETY: as the caller says.
            unsafe { take_replaced(base, e.replaces) };
            None
        }
        Err(why) => {
            println!("mods           spawn_model: not in the vehicle yet ({why})");
            Some(e)
        }
    }
}

/// Whether the title has a player now (memory only: for the test run).
pub fn player_present() -> bool {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: memory is only read.
    base != 0 && unsafe { player(base) }.is_some()
}

// FAVELA (14/12): what the benchmark's camera route (`crate::bench`) reads
// and calls. Memory reads, and the title's own functions the deeds above
// already call; nothing here runs without `LARP_BENCH_ROUTE`.

/// The title's image (0 before [`start`]).
pub(crate) fn base() -> usize {
    BASE.load(Ordering::Acquire)
}

/// Where the player is (memory only).
pub fn player_position() -> Option<[f32; 3]> {
    let base = base();
    // SAFETY: memory is only read.
    let ped = (base != 0).then(|| unsafe { player(base) }).flatten()?;
    world_position(&mods::here, ped)
}

/// Vehicles and persons in the title's pools now (slots taken), if readable.
pub fn population() -> Option<(u64, u64)> {
    let base = base();
    if base == 0 {
        return None;
    }
    let vehicles = pool_use(pointer(base + VEHICLE_POOL))?.0;
    let persons = pool_use(pointer(base + PED_POOL))?.0;
    Some((vehicles, persons))
}

/// The title's clock as it stands (hour, minute), if readable.
pub fn clock_now() -> Option<(u32, u32)> {
    let base = base();
    if base == 0 {
        return None;
    }
    let hour = peek::<4>(base + CLOCK_HOUR).map(|h| h as u32).filter(|h| *h < 24)?;
    let minute = peek::<4>(base + CLOCK_HOUR + 4).map(|m| m as u32).filter(|m| *m < 60).unwrap_or(0);
    Some((hour, minute))
}

/// The weather held (the title's kind; -1 with its own cycle), if readable.
pub fn weather_forced() -> Option<i32> {
    let base = base();
    (base != 0).then(|| peek::<4>(base + WEATHER_FORCED).map(|f| f as u32 as i32)).flatten()
}

/// The title's kind of the weather "weather_pick" last held (-1: none since
/// [`bench_forget_weather`]): what the benchmark compares [`weather_forced`] with.
static WEATHER_PICKED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// The weather last picked, as the title's kind; none if none was since [`bench_forget_weather`].
pub fn weather_picked() -> Option<i32> {
    Some(WEATHER_PICKED.load(Ordering::Relaxed)).filter(|&k| k >= 0)
}

/// The benchmark is about to pick a scene's weather: the one before does not count as it.
pub fn bench_forget_weather() {
    WEATHER_PICKED.store(-1, Ordering::Relaxed);
}

/// The time "freeze_time" holds while the benchmark runs (minutes of the
/// day; [`NOT_FROZEN`]: the time the switch found).
static BENCH_CLOCK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(NOT_FROZEN);

/// Whether the benchmark asks for an hour of its own: the clock is then held
/// at it each second, not paused where it stands.
fn bench_holds_clock() -> bool {
    BENCH_CLOCK.load(Ordering::Relaxed) != NOT_FROZEN
}

/// "freeze_time" holds `hour`:`minute` from its next setting on (it is set
/// again every [`AGAIN_MS`] while on): the benchmark's clock per scene.
pub fn bench_hold_clock(hour: u32, minute: u32) {
    BENCH_CLOCK.store((hour % 24) * 60 + minute % 60, Ordering::Relaxed);
}

/// The height map's height at (`x`, `y`) (the title's own function, as a
/// teleport reads it); `None` where it says nothing.
///
/// # Safety
/// On a thread of the title's, after [`start`].
pub(crate) unsafe fn bench_ground_height(x: f32, y: f32) -> Option<f32> {
    let base = base();
    if base == 0 || !mods::there(base, &sites::HEIGHTMAP_HEIGHT) {
        return None;
    }
    // SAFETY: as the caller says; build 1.0.2.1's function (its hash).
    let h = unsafe { at::<extern "system" fn(f32, f32) -> f32>(base, &sites::HEIGHTMAP_HEIGHT)(x, y) };
    (h.is_finite() && h != 0.0 && h.abs() < FAR).then_some(h)
}

/// The ground's collision at `place` asked for (a request lasts one update).
///
/// # Safety
/// As [`bench_ground_height`].
pub(crate) unsafe fn bench_request_collision([x, y, z]: [f32; 3]) {
    let base = base();
    if base == 0 || !mods::there(base, &sites::COLLISION_REQUEST_AT) {
        return;
    }
    let there = Float4([x, y, z, 0.0]);
    // SAFETY: as the caller says; the vector lives over the call.
    unsafe { at::<extern "system" fn(*const Float4)>(base, &sites::COLLISION_REQUEST_AT)(&there) };
}

/// The height of the ground loaded under `place`, if any is (the title's own
/// probe, as a teleport's [`teleport_step`] calls it).
///
/// # Safety
/// As [`bench_ground_height`].
pub(crate) unsafe fn bench_ground_under([x, y, z]: [f32; 3]) -> Option<f32> {
    let base = base();
    if base == 0 || !mods::there(base, &sites::GROUND_Z_PROBE) {
        return None;
    }
    let from = Float4([x, y, z, 0.0]);
    let (mut ground, mut normal) = (0.0f32, Float4([0.0; 4]));
    // SAFETY: as the caller says; each vector lives over the call.
    let found = unsafe {
        at::<extern "system" fn(*const Float4, *mut f32, *mut Float4) -> u8>(base, &sites::GROUND_Z_PROBE)(&from, &mut ground, &mut normal)
    };
    (found != 0 && ground.is_finite() && ground.abs() < FAR).then_some(ground)
}

/// Whether the player is in a vehicle; `None` where it is not readable.
pub(crate) fn bench_player_in_vehicle() -> Option<bool> {
    let base = base();
    (base != 0).then(|| peek::<8>(base + PLAYER_VEHICLE).map(|v| v != 0)).flatten()
}

/// The player's reference as script commands take it.
///
/// # Safety
/// As [`bench_ground_height`].
pub(crate) unsafe fn bench_player_ref() -> Result<[u64; 2], &'static str> {
    let base = base();
    // SAFETY: as the caller says.
    let ped = unsafe { player(base) }.ok_or(NO_PLAYER)?;
    // SAFETY: as the caller says; the live player.
    unsafe { player_ref(base, ped) }
}

/// The player held still (or let move), as a teleport holds it: whether it
/// was held before.
///
/// # Safety
/// As [`bench_ground_height`].
pub(crate) unsafe fn bench_hold_player(still: bool) -> Option<bool> {
    let base = base();
    // SAFETY: as the caller says.
    let ped = unsafe { player(base) }?;
    // SAFETY: the live player.
    unsafe { hold_still(ped, still) }
}

/// The player (on foot, held still) put at `place` with its own function
/// for it, as a teleport puts it: the benchmark's fallback when no script
/// camera renders (the gameplay camera then follows the player). False
/// where the player is in a vehicle or is not moved as build 1.0.2.1's is.
///
/// # Safety
/// As [`bench_ground_height`].
pub(crate) unsafe fn bench_glide_player(place: [f32; 3]) -> bool {
    use mods::sites::ENTITY_SET_POSITION;
    let base = base();
    // SAFETY: as the caller says.
    let Some(ped) = (unsafe { player(base) }) else { return false };
    if peek::<8>(base + PLAYER_VEHICLE) != Some(0)
        || pointer(ped).and_then(|table| peek::<8>(table + VTABLE_SET_POSITION)) != Some((base + ENTITY_SET_POSITION.rva) as u64)
    {
        return false;
    }
    // SAFETY: the live player on foot, whose own function this is.
    unsafe {
        hold_still(ped, true);
        set_position(base, &ENTITY_SET_POSITION, ped, place);
    }
    true
}

/// The pool at `pool`'s slots taken and its slots, if readable.
fn pool_use(pool: Option<usize>) -> Option<(u64, u64)> {
    let pool = pool?;
    peek::<4>(pool + POOL_USED).zip(peek::<4>(pool + POOL_CAPACITY))
}

/// How the player, the world and the mods stand, in one line of the log:
/// what the test run reads a mod's effect from. Memory, and the title's
/// functions that only read; the script commands too with `with_natives`.
///
/// # Safety
/// As [`apply`]; `ped` is the live player, if there is one.
unsafe fn observe(base: usize, ped: Option<usize>, with_natives: bool) {
    let mut line = String::from("mods           observe:");
    let Some(ped) = ped else {
        println!("{line} no player");
        return;
    };
    use std::fmt::Write;
    // SAFETY: as the caller says.
    unsafe {
        let most = at::<extern "system" fn(usize) -> f32>(base, &sites::PED_GET_MAX_HEALTH)(ped);
        let _ = write!(line, " max_health={most:.0}");
        let id = peek::<4>(ped + ENTITY_ID).unwrap_or(0) as u32;
        let state = at::<extern "system" fn(u32) -> u8>(base, &sites::PED_DEATH_STATE)(id);
        let _ = write!(line, " death_state={state}");
        if let Some(p) = world_position(&mods::here, ped) {
            let _ = write!(line, " pos=({:.1},{:.1},{:.1})", p[0], p[1], p[2]);
        }
        let _ = write!(line, " wanted={:?}", crate::wanted::level_now());
        let _ = write!(line, " hour={:?}", peek::<4>(base + CLOCK_HOUR).map(|h| h as u32));
        let _ = write!(line, " weather_forced={:?}", peek::<4>(base + WEATHER_FORCED).map(|f| f as u32 as i32));
        let _ = write!(line, " time_warp_blocked={:?}", peek::<1>(base + TIME_WARP_BLOCKED));
        let vehicle = player_vehicle(base);
        let _ = write!(line, " vehicle={}", vehicle.map_or("none".to_owned(), |v| format!("{v:#x}")));
        if let Some((used, cap)) = pool_use(pointer(base + VEHICLE_POOL)) {
            let _ = write!(line, " vehicles={used}/{cap}");
        }
        if let Some((used, cap)) = pool_use(pointer(base + PED_POOL)) {
            let _ = write!(line, " persons={used}/{cap}");
        }
        let run = at::<extern "system" fn(u32) -> usize>(base, &sites::PED_COMPONENT_51)(id);
        if plausible(run) {
            let _ = write!(line, " run={:?}", float(run + RUN_MULTIPLIER));
        }
        let c15 = at::<extern "system" fn(usize) -> usize>(base, &sites::PED_COMPONENT_15)(ped);
        if plausible(c15) {
            let _ = write!(line, " infinite_clip={:?}", peek::<4>(c15 + COMPONENT_15_FLAGS).map(|f| f as u32 & INFINITE_CLIP != 0));
        }
        if let Some(v) = vehicle {
            let _ = write!(line, " vehicle_proof={:?}", peek::<1>(v + VEHICLE_DAMAGE_PROOF).map(|b| b as u8 & DAMAGE_PROOF_ALL));
        }
        if let Some(rows) = axes_of(&mods::here, ped) {
            let l = rows[0].iter().map(|c| c * c).sum::<f32>().sqrt();
            let _ = write!(line, " size={l:.2}");
        }
        let _ = write!(line, " transformed={}", transformed());
        let on: Vec<&str> = mods::switched_on().iter().map(|&i| MODS[i].key).collect();
        let _ = write!(line, " on=[{}]", on.join(","));
        if with_natives {
            match player_ref(base, ped) {
                Err(why) => {
                    let _ = write!(line, " | natives: {why}");
                }
                Ok(me) => {
                    let _ = write!(line, " | natives:");
                    let one = |name: &str, args: &[u64]| invoke(base, name, args).ok();
                    if let Some(h) = one("GET_ENTITY_HEALTH", &[me[0], me[1]]) {
                        let _ = write!(line, " health={}", h[0] as u32 as i32);
                    }
                    if let Some(h) = one("GET_ENTITY_MAX_HEALTH", &[me[0], me[1], 0]) {
                        let _ = write!(line, " max={}", h[0] as u32 as i32);
                    }
                    if let Some(w) = one("GET_PLAYER_WANTED_LEVEL", &[me[0], me[1]]) {
                        let _ = write!(line, " wanted={}", w[0] as u32 as i32);
                    }
                    if let (Some(h), Some(m)) = (one("GET_CLOCK_HOURS", &[]), one("GET_CLOCK_MINUTES", &[])) {
                        let _ = write!(line, " clock={:02}:{:02}", h[0] as u32, m[0] as u32);
                    }
                    if let Some(t) = one("GET_GAME_TIMER", &[]) {
                        let _ = write!(line, " timer={}", t[0] as u32);
                    }
                    if let Some(c) = one("GET_ENTITY_COORDS", &[me[0], me[1], 1]) {
                        let p = cells_vector(&c);
                        let _ = write!(line, " coords=({:.1},{:.1},{:.1})", p[0], p[1], p[2]);
                    }
                    if let Some(s) = one("GET_ENTITY_SPEED", &[me[0], me[1]]) {
                        let _ = write!(line, " speed={:.1}", f32::from_bits(s[0] as u32));
                    }
                    // (What becoming someone changed, read back from the title.)
                    if let Some(m) = one("GET_ENTITY_MODEL", &[me[0], me[1]]) {
                        let _ = write!(line, " model={:#018x}", m[0]);
                    }
                    if let Some((count, head)) = model_changes(base) {
                        let _ = write!(line, " model_changes={count}/{head}");
                    }
                    if let Some(i) = one("IS_PED_IN_ANY_VEHICLE", &[me[0], me[1], 0, 0, 0]) {
                        let _ = write!(line, " in_vehicle={}", i[0] as u8);
                    }
                    if let Ok(Some(v)) = vehicle_ref(base) {
                        if let Some(e) = one("GET_VEHICLE_ENGINE_HEALTH", &[v[0], v[1]]) {
                            let _ = write!(line, " engine={:.0}", f32::from_bits(e[0] as u32));
                        }
                        if let Some(m) = one("GET_ENTITY_MODEL", &[v[0], v[1]]) {
                            let _ = write!(line, " model={:#018x}", m[0]);
                        }
                    }
                }
            }
        }
    }
    println!("{line}");
}

// ---------------------------------------------------------------------------
// FAVELA 2026-12-13: the extreme tab. Becoming someone else (the title's
// script commands: the model asked for, then the player's model changed),
// the player's size (its own axes scaled, again at every turn), a vehicle
// swapped for another.

/// The player's model before it first became someone else; 0: it has not.
static ORIGINAL_MODEL: AtomicU64 = AtomicU64::new(0);
/// The size the player is held at, as the bits of an `f32` (1.0: none).
static SIZE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000);
/// The size was other than 1.0 at the last turn (so it is put back once).
static SIZED: AtomicBool = AtomicBool::new(false);
/// How long a model to become is waited for, and how often it is looked at.
const BECOME_WAIT_MS: u64 = 10_000;
const BECOME_STEP_MS: u64 = 200;
/// Where an entity's axes are (right, forward, up), four floats each; its
/// place follows ([`ENTITY_POSITION`]).
const AXES: usize = 0x40;
/// The upward push of `vehicle_jump`, and the push along the way it faces.
const JUMP_UP: f32 = 12.0;
const JUMP_AHEAD: f32 = 18.0;
/// How far beside the player's vehicle the one swapped for it is made.
const SWAP_BESIDE: f32 = 4.5;

/// A model to become that still loads.
#[derive(Debug, Clone, Copy)]
struct Become {
    model: u64,
    wait: Wait,
}

static BECOMING: Mutex<Option<Become>> = Mutex::new(None);
/// [`BECOMING`] has one: what the call-ins wake for, without the lock.
static BECOME_WAITS: AtomicBool = AtomicBool::new(false);

/// Whether the player is held at a size other than its own.
fn sized() -> bool {
    SIZE.load(Ordering::Relaxed) != 0x3F80_0000 || SIZED.load(Ordering::Relaxed)
}

/// Whether a model is waited for to become.
fn becoming() -> bool {
    BECOME_WAITS.load(Ordering::Relaxed)
}

/// The player becomes the person (or animal) of model `model`: the model is
/// asked for, and the player's model changed once it is loaded
/// ([`become_step`]). The player's own model is kept the first time.
///
/// # Safety
/// As [`apply`]; `ped` is the live player.
unsafe fn start_become(base: usize, ped: usize, model: u64) -> Result<(), &'static str> {
    if peek::<8>(base + PLAYER_VEHICLE) != Some(0) {
        return Err("leave the vehicle first");
    }
    if crate::mods_script::ready() {
        return post_become(model);
    }
    if becoming() {
        return Err("a model is loading already");
    }
    // SAFETY: as the caller says; each command takes these cells.
    unsafe {
        let me = player_ref(base, ped)?;
        if ORIGINAL_MODEL.load(Ordering::Relaxed) == 0 {
            let own = invoke(base, "GET_ENTITY_MODEL", &[me[0], me[1]])?[0];
            if own == 0 {
                return Err("the player's own model is not readable");
            }
            ORIGINAL_MODEL.store(own, Ordering::Relaxed);
            println!("mods           become: the player's own model is {own:#018x}");
        }
        if invoke(base, "IS_MODEL_VALID", &[model])?[0] as u8 == 0 {
            return Err("this copy of the title has no such model");
        }
        invoke(base, "REQUEST_MODEL", &[model, 0])?;
    }
    *BECOMING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Become { model, wait: Wait::new(now_ms(), BECOME_STEP_MS, BECOME_WAIT_MS) });
    BECOME_WAITS.store(true, Ordering::Relaxed);
    println!("mods           become: {model:#018x} asked for (waited for up to {} s)", BECOME_WAIT_MS / 1000);
    Ok(())
}

/// A model to become, tried: the player's model changed once it is loaded,
/// given up after [`BECOME_WAIT_MS`]. Either way the request is let go.
///
/// # Safety
/// As [`pending_steps`].
unsafe fn become_step(base: usize, ped: Option<usize>, now: u64) {
    if !becoming() {
        return;
    }
    let Some(mut b) = *BECOMING.lock().unwrap_or_else(|e| e.into_inner()) else { return };
    let turn = b.wait.turn(now);
    if turn == Turn::NotYet {
        *BECOMING.lock().unwrap_or_else(|e| e.into_inner()) = Some(b);
        return;
    }
    // SAFETY: as the caller says.
    let left = unsafe {
        (|| -> Result<bool, &'static str> {
            let loaded = invoke(base, "HAS_MODEL_LOADED", &[b.model])?[0] as u8 != 0;
            if !loaded {
                if turn == Turn::Late {
                    invoke(base, "SET_MODEL_AS_NO_LONGER_NEEDED", &[b.model])?;
                    return Err("the model did not load");
                }
                return Ok(true);
            }
            if ped.is_none() {
                return Ok(turn != Turn::Late);
            }
            let player = invoke(base, "GET_PLAYER_INDEX", &[])?[0];
            invoke(base, "SET_PLAYER_MODEL", &[player, b.model, 0])?;
            invoke(base, "SET_MODEL_AS_NO_LONGER_NEEDED", &[b.model])?;
            TRANSFORMED.store(b.model != ORIGINAL_MODEL.load(Ordering::Relaxed), Ordering::Relaxed);
            mods::report("become", true, "the player is someone else now (do not save)");
            println!(
                "mods           become: the player is {:#018x} now{}",
                b.model,
                if b.model == ORIGINAL_MODEL.load(Ordering::Relaxed) {
                    " (its own again)"
                } else {
                    "; do not save until it is itself again (Mods extremos: back to yourself)"
                }
            );
            Ok(false)
        })()
    };
    let keep = match left {
        Ok(wait) => wait,
        Err(why) => {
            println!("mods           become: given up ({why})");
            mods::report("become", false, why);
            false
        }
    };
    *BECOMING.lock().unwrap_or_else(|e| e.into_inner()) = keep.then_some(b);
    BECOME_WAITS.store(keep, Ordering::Relaxed);
}

/// The title's queue of player model changes that `SET_PLAYER_MODEL` adds
/// to (16 entries at title+0x6D31698; build 1.0.2.1, read in the dump):
/// how many wait, and the last one written.
fn model_changes(base: usize) -> Option<(u32, u32)> {
    Some((peek::<4>(base + 0x06D3_1820)? as u32, peek::<4>(base + 0x06D3_1818)? as u32))
}

/// Whether the player is someone else now (its model is not its own).
pub fn transformed() -> bool {
    ORIGINAL_MODEL.load(Ordering::Relaxed) != 0 && TRANSFORMED.load(Ordering::Relaxed)
}

/// The player became another model and has not come back yet.
static TRANSFORMED: AtomicBool = AtomicBool::new(false);

/// The axes of the entity at `entity`, if they are a frame: three of one
/// length (that length within what a size can be), at right angles.
fn axes_of(read: mods::Read, entity: usize) -> Option<[[f32; 3]; 3]> {
    let mut b = [0u8; 48];
    if !read(entity + AXES, &mut b) {
        return None;
    }
    let row = |r: usize| -> [f32; 3] { std::array::from_fn(|k| f32::from_le_bytes(le(&b, r * 16 + k * 4))) };
    let rows = [row(0), row(1), row(2)];
    let len = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let dot = |a: [f32; 3], c: [f32; 3]| a[0] * c[0] + a[1] * c[1] + a[2] * c[2];
    let l = len(rows[0]);
    let frame = l.is_finite()
        && (0.02..=10.0).contains(&l)
        && rows.iter().all(|r| (len(*r) - l).abs() <= 0.03 * l)
        && dot(rows[0], rows[1]).abs() <= 0.03 * l * l
        && dot(rows[0], rows[2]).abs() <= 0.03 * l * l
        && dot(rows[1], rows[2]).abs() <= 0.03 * l * l;
    frame.then_some(rows)
}

/// The entity at `entity` at size `size`: its axes made that long, the way
/// it faces kept. False where its axes are no frame (nothing is written).
///
/// # Safety
/// `entity` is a live entity of the title's.
unsafe fn set_size(entity: usize, size: f32) -> bool {
    let Some(rows) = axes_of(&mods::here, entity) else { return false };
    for (r, v) in rows.iter().enumerate() {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let to = [v[0] / l * size, v[1] / l * size, v[2] / l * size];
        for (k, c) in to.iter().enumerate() {
            // SAFETY: as the caller says; these floats were readable just now.
            unsafe { ((entity + AXES + r * 16 + k * 4) as *mut f32).write_volatile(*c) };
        }
    }
    true
}

/// The player held at its size, at every turn (the title sets its axes
/// again as it moves); once more at its own size when that is chosen again.
///
/// # Safety
/// As [`apply`]; `ped` is the live player, if there is one.
unsafe fn keep_size(ped: Option<usize>) {
    if size_way() == SIZE_BY_BONE {
        SIZED.store(false, Ordering::Relaxed);
        return;
    }
    let size = f32::from_bits(SIZE.load(Ordering::Relaxed));
    let Some(ped) = ped else { return };
    // SAFETY: as the caller says.
    let done = unsafe { set_size(ped, size) };
    SIZED.store(done && size != 1.0, Ordering::Relaxed);
    if !done && size != 1.0 {
        // (Said once: the axes are not a frame where they are looked for.)
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            println!("mods           player_size: the character's axes are not where they are looked for; nothing written");
        }
    }
}

/// How long a person to be made is waited for: for a script that may own
/// it, and for the title to make it; how often a refusal is asked again.
const PERSON_OWNER_MS: u64 = 10_000;
const PERSON_MAKE_MS: u64 = 15_000;
const PERSON_TRIES: u32 = 20;
/// How far ahead of the player a person is made.
const PERSON_AHEAD: f32 = 4.0;
/// How often a job that waits for a model looks again.
const LOOK_AGAIN_MS: u64 = 100;

/// Becoming the person (or animal) of model `model` on the script executor
/// ([`crate::mods_script`]): the model asked for, then the player's model
/// changed once it is loaded, all with a script's context on the thread.
fn post_become(model: u64) -> Result<(), &'static str> {
    if crate::mods_script::waits("become") {
        return Err("a model is loading already");
    }
    let mut asked: Option<u64> = None;
    let (mut looked, mut first) = (0u64, None::<u64>);
    crate::mods_script::post(
        "become",
        Box::new(move |t| {
            let first = *first.get_or_insert(t.now);
            if asked.is_some() && t.now.saturating_sub(looked) < LOOK_AGAIN_MS {
                return false;
            }
            looked = t.now;
            // SAFETY: a job of the script executor, on its thread.
            unsafe { become_job(t, model, first, &mut asked) }
        }),
    )?;
    println!(
        "mods           become: {model:#018x} handed to the script executor (dropped if no script runs it in {} s)",
        crate::mods_script::UNRUN_MS / 1000
    );
    Ok(())
}

/// Whether [`post_become`]'s job gives up waiting, at `now`: for the model,
/// [`BECOME_WAIT_MS`] after it was asked for; for a player (none during a
/// loading), as long after the job first ran when it was not asked yet.
fn become_late(first: u64, asked: Option<u64>, now: u64) -> bool {
    now.saturating_sub(asked.unwrap_or(first)) > BECOME_WAIT_MS
}

/// One turn of [`post_become`]'s job (first run at `first`): true once it
/// is over, each end said in the log and to the mod.
///
/// # Safety
/// A job of the script executor, on its thread.
unsafe fn become_job(t: &crate::mods_script::Tick, model: u64, first: u64, asked: &mut Option<u64>) -> bool {
    let base = t.base;
    let Some(ped) = (unsafe { player(base) }) else {
        // (No player now: a loading; waited for as long as the model is.)
        if !become_late(first, *asked, t.now) {
            return false;
        }
        if asked.is_some() {
            // SAFETY: as the caller says.
            let _ = unsafe { invoke(base, "SET_MODEL_AS_NO_LONGER_NEEDED", &[model]) };
        }
        println!("mods           become: given up (no player came back in {} s)", BECOME_WAIT_MS / 1000);
        mods::report("become", false, "no player came back in time");
        return true;
    };
    // SAFETY: as the caller says; each command takes these cells.
    let turn = unsafe {
        (|| -> Result<bool, &'static str> {
            let Some(when) = *asked else {
                let me = player_ref(base, ped)?;
                if ORIGINAL_MODEL.load(Ordering::Relaxed) == 0 {
                    let own = invoke(base, "GET_ENTITY_MODEL", &[me[0], me[1]])?[0];
                    if own == 0 {
                        return Err("the player's own model is not readable");
                    }
                    ORIGINAL_MODEL.store(own, Ordering::Relaxed);
                    println!("mods           become: the player's own model is {own:#018x}");
                }
                if invoke(base, "IS_MODEL_VALID", &[model])?[0] as u8 == 0 {
                    return Err("this copy of the title has no such model");
                }
                invoke(base, "REQUEST_MODEL", &[model, 0])?;
                *asked = Some(t.now);
                println!(
                    "mods           become: {model:#018x} asked for on script thread {:#x} (owner {})",
                    t.thread,
                    crate::mods_script::owner(base)
                );
                return Ok(false);
            };
            if invoke(base, "HAS_MODEL_LOADED", &[model])?[0] as u8 == 0 {
                if become_late(first, Some(when), t.now) {
                    invoke(base, "SET_MODEL_AS_NO_LONGER_NEEDED", &[model])?;
                    return Err("the model did not load in time");
                }
                return Ok(false);
            }
            let player_index = invoke(base, "GET_PLAYER_INDEX", &[])?[0];
            let before = model_changes(base);
            invoke(base, "SET_PLAYER_MODEL", &[player_index, model, 0])?;
            println!(
                "mods           become: SET_PLAYER_MODEL({player_index:#x}, {model:#018x}, 0) on script thread {:#x}; the title's model changes waiting (count/head) {before:?} -> {:?}",
                t.thread,
                model_changes(base)
            );
            invoke(base, "SET_MODEL_AS_NO_LONGER_NEEDED", &[model])?;
            // (Read back: the player's character as the title has it now.)
            let now_ref = invoke(base, "PLAYER_PED_ID", &[])?;
            let reads = invoke(base, "GET_ENTITY_MODEL", &[now_ref[0], now_ref[1]])?[0];
            if reads != model {
                println!("mods           become: the title still reads the player's model as {reads:#018x} after it was set to {model:#018x}");
                return Err("the title did not change the player's model");
            }
            let own = model == ORIGINAL_MODEL.load(Ordering::Relaxed);
            TRANSFORMED.store(!own, Ordering::Relaxed);
            mods::report("become", true, if own { "back to yourself" } else { "the player is someone else now (do not save)" });
            println!(
                "mods           become: the player is {model:#018x} now (read back from the title), after {} ms{}",
                t.now.saturating_sub(when),
                if own { " (its own again)" } else { "; do not save until it is itself again (Mods extremos: back to yourself)" }
            );
            Ok(true)
        })()
    };
    match turn {
        Ok(over) => over,
        Err(why) => {
            println!("mods           become: given up ({why})");
            mods::report("become", false, why);
            true
        }
    }
}

/// How the player's size is made: both ways, its axes only, or the
/// title's own scale of its root bone only (`LARP_MODS_TAMANHO` =
/// `ambos` / `eixos` / `osso`; the test run's `tamanho:` step).
const SIZE_BY_BOTH: u8 = 0;
const SIZE_BY_AXES: u8 = 1;
const SIZE_BY_BONE: u8 = 2;
static SIZE_WAY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(u8::MAX);
/// The root bone was scaled to other than 1.0 (put back on "all off").
static BONE_SIZED: AtomicBool = AtomicBool::new(false);

fn size_way_of(text: &str) -> Option<u8> {
    match text.trim() {
        "ambos" | "both" => Some(SIZE_BY_BOTH),
        "eixos" | "axes" => Some(SIZE_BY_AXES),
        "osso" | "bone" => Some(SIZE_BY_BONE),
        _ => None,
    }
}

fn size_way() -> u8 {
    match SIZE_WAY.load(Ordering::Relaxed) {
        u8::MAX => {
            let way = std::env::var("LARP_MODS_TAMANHO").ok().and_then(|v| size_way_of(&v)).unwrap_or(SIZE_BY_BOTH);
            SIZE_WAY.store(way, Ordering::Relaxed);
            way
        }
        way => way,
    }
}

fn size_way_name() -> &'static str {
    match size_way() {
        SIZE_BY_AXES => "its axes",
        SIZE_BY_BONE => "the scale of its root bone",
        _ => "its axes and the scale of its root bone",
    }
}

/// The way the player's size is made from now on (`ambos`, `eixos`,
/// `osso`); false for another word.
pub fn set_size_way(text: &str) -> bool {
    let Some(way) = size_way_of(text) else { return false };
    SIZE_WAY.store(way, Ordering::Relaxed);
    println!("mods           player_size: made by {} from now on", size_way_name());
    true
}

/// The player's root bone scaled to `size` by the title's own command
/// (`_SET_PED_RAGDOLL_BONE_SCALE`, on the script executor), where that way
/// is chosen and the command found.
fn post_bone_size(size: f32) {
    if size_way() == SIZE_BY_AXES && size != 1.0 {
        return;
    }
    if !crate::mods_script::ready() || crate::natives::handler("_SET_PED_RAGDOLL_BONE_SCALE").is_none() {
        if size_way() == SIZE_BY_BONE {
            mods::report("player_size", false, "the bone scale is not there (script executor or command)");
        }
        return;
    }
    let _ = crate::mods_script::post(
        "player_size_bone",
        Box::new(move |t| {
            // SAFETY: a job of the script executor, on its thread; the command
            // takes the person (two cells), the bone, a vector (two cells).
            unsafe {
                let Some(ped) = player(t.base) else { return false };
                let done = player_ref(t.base, ped).and_then(|me| {
                    let v = vector_cells([size; 3]);
                    invoke(t.base, "_SET_PED_RAGDOLL_BONE_SCALE", &[me[0], me[1], 0, v[0], v[1]])
                });
                match done {
                    Ok(_) => {
                        BONE_SIZED.store(size != 1.0, Ordering::Relaxed);
                        println!("mods           player_size: the root bone's scale is {:.0}% now (script thread {:#x})", size * 100.0, t.thread);
                    }
                    Err(why) => println!("mods           player_size: the root bone was not scaled ({why})"),
                }
            }
            true
        }),
    );
}

/// The player's size held on the script executor too, at every run of its
/// jobs, until it is its own again (the queue's turn holds it as well).
fn post_size() {
    if !crate::mods_script::ready() || crate::mods_script::waits("player_size") {
        return;
    }
    let mut said = false;
    let _ = crate::mods_script::post(
        "player_size",
        Box::new(move |t| {
            // SAFETY: a job of the script executor, on its thread; the player
            // read now.
            unsafe { keep_size(player(t.base)) };
            if !said && SIZED.load(Ordering::Relaxed) {
                said = true;
                println!("mods           player_size: held on script thread {:#x} too", t.thread);
            }
            !sized()
        }),
    );
}

/// A person (or animal) of model `model` made ahead of the player, on the
/// script executor: the title's own making, as its scripts do it.
///
/// # Safety
/// As [`apply`]; `ped` is the live player.
unsafe fn start_spawn_ped(_base: usize, ped: usize, model: u64) -> Result<(), &'static str> {
    if !crate::mods_script::ready() {
        return Err("the script executor is not there (LARP_MODS_SCRIPT=0, or another build)");
    }
    if crate::mods_script::waits("spawn_ped") {
        return Err("a person is being made already");
    }
    let here = world_position(&mods::here, ped).ok_or("the player's place is not readable")?;
    let [fx, fy, _] = facing(ped).ok_or("the way the player faces is not readable")?;
    let (fx, fy) = unit(fx, fy);
    let place = [here[0] + fx * PERSON_AHEAD, here[1] + fy * PERSON_AHEAD, here[2]];
    // (Facing the player.)
    let heading = heading_of(-fx, -fy);
    let mut making: Option<crate::mods_script::Making> = None;
    let (mut began, mut tries, mut asked) = (0u64, 0u32, false);
    crate::mods_script::post(
        "spawn_ped",
        Box::new(move |t| {
            if began == 0 {
                began = t.now;
            }
            // SAFETY: a job of the script executor, on its thread.
            unsafe { spawn_ped_job(t, model, place, heading, &mut making, &mut began, &mut tries, &mut asked) }
        }),
    )?;
    println!(
        "mods           spawn_ped: {model:#018x} at {:.1} {:.1} {:.1} handed to the script executor",
        place[0], place[1], place[2]
    );
    Ok(())
}

/// One turn of [`start_spawn_ped`]'s job: true once it is over.
///
/// # Safety
/// A job of the script executor, on its thread.
#[allow(clippy::too_many_arguments)]
unsafe fn spawn_ped_job(
    t: &crate::mods_script::Tick,
    model: u64,
    place: [f32; 3],
    heading: f32,
    making: &mut Option<crate::mods_script::Making>,
    began: &mut u64,
    tries: &mut u32,
    asked: &mut bool,
) -> bool {
    use crate::mods_script as script;
    let fail = |why: &'static str| {
        println!("mods           spawn_ped: not made ({why})");
        mods::report("spawn_ped", false, why);
        true
    };
    let waited = t.now.saturating_sub(*began);
    if !*asked {
        *asked = true;
        // SAFETY: as the caller says; the commands take these cells.
        unsafe {
            if invoke(t.base, "IS_MODEL_VALID", &[model]).map(|r| r[0] as u8) == Ok(0) {
                return fail("this copy of the title has no such model");
            }
            let _ = invoke(t.base, "REQUEST_MODEL", &[model, 0]);
        }
    }
    let Some(m) = making.as_ref() else {
        // SAFETY: as the caller says.
        return match unsafe { script::start_person(t, model, place, heading) } {
            Ok(Some(m)) => {
                *making = Some(m);
                *began = t.now;
                false
            }
            Ok(None) if waited < PERSON_OWNER_MS => false,
            Ok(None) => fail("no script that may own a person came by in time"),
            Err(why) => fail(why),
        };
    };
    match m.made() {
        None if waited < PERSON_MAKE_MS => false,
        None => {
            // (A task still under way is never let go: it stays held.)
            if let Some(m) = making.take() {
                m.keep();
            }
            fail("the title did not make it in time")
        }
        Some(Some(r)) => {
            if let Some(m) = making.take() {
                // SAFETY: as the caller says; the task is over.
                unsafe { m.let_go(t) };
            }
            // SAFETY: as the caller says; the reference was made just now.
            let shown = unsafe { invoke(t.base, "SET_ENTITY_VISIBLE", &[r[0], r[1], 1]) }.is_ok();
            // SAFETY: as above.
            let _ = unsafe { invoke(t.base, "SET_MODEL_AS_NO_LONGER_NEEDED", &[model]) };
            // B46: kept for "take away what I made" (M-M5), then handed to the
            // title as one of its own: it goes on its own, and "clear the area"
            // may take it. (The command takes the reference by its address.)
            note_made(&mut made_peds(), [r[0], r[1]]);
            let mut handle = [r[0], r[1]];
            // SAFETY: as above; the reference lives over the call.
            let released = unsafe { invoke(t.base, "SET_PED_AS_NO_LONGER_NEEDED", &[handle.as_mut_ptr() as u64]) }.is_ok();
            println!(
                "mods           spawn_ped: {model:#018x} made at {:.1} {:.1} {:.1} after {waited} ms, try {} (reference {:#x}:{:#x}, shown: {shown}, let go: {released})",
                place[0],
                place[1],
                place[2],
                *tries + 1,
                r[0],
                r[1]
            );
            mods::report("spawn_ped", true, "made in front of you");
            true
        }
        Some(None) => {
            if let Some(m) = making.take() {
                // SAFETY: as above.
                unsafe { m.let_go(t) };
            }
            *tries += 1;
            if *tries >= PERSON_TRIES {
                return fail("the title refused it each time");
            }
            *began = t.now;
            false
        }
    }
}

/// A vehicle the player left for one swapped for it, taken away unless a
/// script owns it (a mission's) or it is no longer that vehicle.
///
/// # Safety
/// As [`pending_steps`].
unsafe fn take_replaced(base: usize, old: Option<(usize, u32)>) {
    let Some((vehicle, id)) = old else { return };
    if peek::<4>(vehicle + ENTITY_ID) != Some(u64::from(id)) || peek::<8>(base + PLAYER_VEHICLE) == Some(vehicle as u64) {
        return;
    }
    // SAFETY: as the caller says; the vehicle is the one the player left (its
    // id), and each function is in `SWAP_SITES`, compared before the swap.
    unsafe {
        let owned = at::<extern "system" fn(usize) -> usize>(base, &sites::ENTITY_SCRIPT_OWNER)(vehicle) != 0;
        let ambient = peek::<4>(vehicle + ENTITY_POPULATION).is_some_and(|p| is_ambient(p as u32));
        // (B18: someone in it who is not the street's: a story's passenger.)
        let occupied = at::<extern "system" fn(u32) -> u8>(base, &sites::VEHICLE_NONRANDOM_OCCUPANT)(id) != 0;
        if !may_take_replaced(ambient, owned, occupied) {
            println!(
                "mods           swap_vehicle: the old vehicle is left where it is (the street's: {ambient}, a script's: {owned}, someone of a story in it: {occupied})"
            );
            return;
        }
        at::<extern "system" fn(usize, u32)>(base, &sites::VEHICLE_DELETE)(vehicle, 0);
    }
    println!("mods           swap_vehicle: the old vehicle is taken away");
}

/// The place beside vehicle `vehicle` (on its right) and the way it faces.
fn beside(vehicle: usize) -> Option<([f32; 3], (f32, f32))> {
    let here = world_position(&mods::here, vehicle)?;
    let (fx, fy) = unit(float(vehicle + FORWARD)?, float(vehicle + FORWARD + 4)?);
    // (Its right, flat: the way it faces turned a quarter.)
    let (rx, ry) = (fy, -fx);
    Some(([here[0] + rx * SWAP_BESIDE, here[1] + ry * SWAP_BESIDE, here[2]], (fx, fy)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Becoming someone gives up in time whatever it waits for: a model
    /// that never loads (from when it was asked for), or a player during a
    /// loading before it was asked for (from the job's first run).
    #[test]
    fn becoming_someone_gives_up_in_time() {
        let (first, asked) = (1_000, 2_000);
        assert!(!become_late(first, None, first + BECOME_WAIT_MS));
        assert!(become_late(first, None, first + BECOME_WAIT_MS + 1));
        assert!(!become_late(first, Some(asked), first + BECOME_WAIT_MS + 1), "the model's time runs from its asking");
        assert!(become_late(first, Some(asked), asked + BECOME_WAIT_MS + 1));
        // (And a job no script thread ran is dropped by the executor itself.)
        assert_eq!(crate::mods_script::UNRUN_MS, BECOME_WAIT_MS);
    }

    #[test]
    fn the_next_time_of_day_goes_round() {
        assert_eq!(next_hour(0), 8);
        assert_eq!(next_hour(7), 8);
        assert_eq!(next_hour(8), 12);
        assert_eq!(next_hour(12), 19);
        assert_eq!(next_hour(18), 19);
        assert_eq!(next_hour(19), 0);
        assert_eq!(next_hour(23), 0);
    }

    /// A thread's block as memory: `(address, bytes)`.
    fn memory(parts: &[(usize, Vec<u8>)]) -> impl Fn(usize, &mut [u8]) -> bool + '_ {
        move |at, into| {
            parts.iter().any(|(start, bytes)| {
                let ok = at >= *start && at + into.len() <= start + bytes.len();
                if ok {
                    into.copy_from_slice(&bytes[at - start..][..into.len()]);
                }
                ok
            })
        }
    }

    #[test]
    fn only_a_thread_with_the_phases_queue_hands_work() {
        const BLOCK: usize = 0x10_0000;
        const QUEUES: usize = 0x20_0000;
        let block = |ready: u8, queues: usize| {
            let mut bytes = vec![0u8; TLS_QUEUES + 8];
            bytes[TLS_READY] = ready;
            bytes[TLS_QUEUES..].copy_from_slice(&(queues as u64).to_le_bytes());
            bytes
        };
        let table = |own: u64, at9: u64| {
            let mut bytes = vec![0u8; 32 * 8];
            bytes[PHASE as usize * 8..][..8].copy_from_slice(&own.to_le_bytes());
            bytes[9 * 8..][..8].copy_from_slice(&at9.to_le_bytes());
            bytes
        };
        let has = |b: Vec<u8>, t: Vec<u8>, fallback: Option<i32>| {
            let parts = [(BLOCK, b), (QUEUES, t)];
            block_has_queues(BLOCK, fallback, &memory(&parts))
        };
        // Its own queue; or the one the phase falls back to.
        assert!(has(block(1, QUEUES), table(0x5000, 0), None));
        assert!(has(block(1, QUEUES), table(0, 0x6000), Some(9)));
        // No queue of the phase, a fallback out of the table, a block not set up, no table, no block.
        assert!(!has(block(1, QUEUES), table(0, 0x6000), None));
        assert!(!has(block(1, QUEUES), table(0, 0x6000), Some(40)));
        assert!(!has(block(0, QUEUES), table(0x5000, 0), None));
        assert!(!has(block(1, 0), table(0x5000, 0), None));
        assert!(!block_has_queues(0, None, &|_, _| true));
        assert!(!block_has_queues(BLOCK, None, &|_, _| false));
    }

    #[test]
    fn the_queue_is_its_own_site_and_no_mods() {
        for s in [&QUEUE, &COPY_U32, &NOTHING] {
            assert!(s.rva != 0 && s.hash != 0, "{}", s.name);
            assert!(MODS.iter().flat_map(|m| m.needs).all(|n| n.rva != s.rva), "{}", s.name);
        }
        assert!((5..=19).contains(&QUEUE_DISPLACED));
        // Every mod of the catalogue is one `apply` knows: none is refused for its name.
        // (No call is made: the title is not here.)
        const KNOWN: [&str; 80] = [
            "heal",
            "invincible",
            "infinite_ammo",
            "infinite_stamina",
            "fast_run",
            "clear_wanted",
            "never_wanted",
            "next_time",
            "slow_motion",
            "repair_vehicle",
            "next_weather",
            "natural_weather",
            "no_traffic",
            "clear_area",
            "spawn_vehicle",
            "give_weapons",
            "teleport_waypoint",
            "skip_cutscene",
            "infinite_health",
            "wanted_up",
            "wanted_down",
            "vehicle_god",
            "vehicle_boost",
            "flip_vehicle",
            "wanted_level",
            "weather_pick",
            "hour_pick",
            "freeze_time",
            "game_speed",
            "bullet_proof",
            "explosion_proof",
            "fire_proof",
            "fall_proof",
            "save_place",
            "go_place",
            "no_ragdoll",
            "invisible",
            "police_ignore",
            "everyone_ignore",
            "seatbelt",
            "vehicle_fix_full",
            "tyres_proof",
            "vehicle_power",
            "engine",
            "enter_last_vehicle",
            "vehicle_class",
            "spawn_model",
            "ped_class",
            "become",
            "become_original",
            "spawn_ped",
            "player_size",
            "swap_class",
            "swap_vehicle",
            "add_vehicle",
            "vehicle_jump",
            "vehicle_no_gravity",
            "ghost",
            "window_key",
            "window_side",
            "window_pad",
            "window_hold",
            "window_scale",
            "window_opacity",
            "window_place",
            "wanted_cap",
            "police_radio_off",
            "no_random_cops",
            "health_recharge",
            "no_cam_shake",
            "delete_spawned",
            "enter_nearest",
            "advance_hours",
            "traffic_density",
            "ped_density",
            "no_trains",
            "rain_level",
            "wind",
            "lightning_now",
            "enemy_damage",
        ];
        // In the menu's order.
        assert!(MODS.iter().map(|m| m.key).eq(KNOWN));
        // Only the cutscene's is carried out with no player.
        assert_eq!(KNOWN.iter().filter(|key| !needs_player(key)).collect::<Vec<_>>(), [&"skip_cutscene"]);
        // The world's switches are set off with no player too (a loading screen does not keep them on).
        assert_eq!(
            KNOWN.iter().filter(|key| off_without_player(key)).collect::<Vec<_>>(),
            [&"never_wanted", &"slow_motion", &"no_traffic"]
        );
        for key in KNOWN.iter().filter(|key| off_without_player(key)) {
            assert!(MODS.iter().any(|m| m.key == *key && m.kind == mods::Kind::Switch), "{key}");
        }
        // An "off" that waits for a player, or for the time scale, is not counted as a try; others are.
        assert!(only_waits(NO_PLAYER) && only_waits(TIME_TAKEN));
        assert!(!only_waits("the character has no inventory") && !only_waits(""));
        assert!(OFF_TRIES > 1);
        // What a switch does is undone by switching it off: the deeds are no switches.
        for m in MODS.iter().filter(|m| m.kind == mods::Kind::Switch) {
            assert!(!["next_weather", "clear_area", "spawn_vehicle", "give_weapons", "teleport_waypoint", "skip_cutscene"].contains(&m.key));
        }
    }

    #[test]
    fn the_new_deeds_numbers_stay_in_their_bounds() {
        // Stars: one more up to the most, one less down to none.
        assert_eq!(MOST_STARS, 6);
        assert_eq!((stars_up(0), stars_up(4), stars_up(5), stars_up(6), stars_up(9)), (1, 5, 6, 6, 6));
        assert_eq!((stars_down(0), stars_down(1), stars_down(5)), (None, Some(0), Some(4)));
        // The way a vehicle faces, made one long; what is no way, none.
        let way = unit3([0.0, 0.8, 0.0]).unwrap();
        assert!((way[1] - 1.0).abs() < 1e-6 && way[0] == 0.0);
        assert_eq!(unit3([0.0; 3]), None);
        assert_eq!(unit3([f32::NAN, 1.0, 0.0]), None);
        assert_eq!(unit3([10.0, 0.0, 0.0]), None);
        // The heading: north 0, west (-x) a quarter turn one way, east the other.
        assert_eq!(heading_of(0.0, 1.0), 0.0);
        assert!((heading_of(-1.0, 0.0) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!((heading_of(1.0, 0.0) + std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(heading_of(f32::NAN, 1.0), 0.0);
        // The boost and the proof bits are what the sources say.
        assert!(BOOST > 0.0 && BOOST < 100.0);
        assert_eq!(DAMAGE_PROOF_ALL, 0b111);
        // Off, a vehicle gets the proof bits it had of its own back, the rest of its byte as it is.
        assert_eq!(proof_restored(0b1010_0111, 0b001), 0b1010_0001);
        assert_eq!(proof_restored(0b0000_0111, 0), 0);
        assert_eq!(proof_restored(0b0000_0111, 0b111), 0b111);
        // A vehicle is kept once, with the bits it had first.
        let mut list = Vec::new();
        note_proofed(&mut list, Proofed { vehicle: 0x1000, id: 7, own: 0b010 });
        note_proofed(&mut list, Proofed { vehicle: 0x1000, id: 7, own: 0b111 });
        note_proofed(&mut list, Proofed { vehicle: 0x1000, id: 8, own: 0 });
        assert_eq!(list, [Proofed { vehicle: 0x1000, id: 7, own: 0b010 }, Proofed { vehicle: 0x1000, id: 8, own: 0 }]);
        // The vehicles' own mover is checked when a teleport in a vehicle is asked for, not in a
        // mod's needs: on foot the teleport does without it.
        assert!(MODS.iter().all(|m| m.needs.iter().all(|s| s.rva != sites::VEHICLE_SET_POSITION.rva)));
        assert!(sites::VEHICLE_SET_POSITION.hash != 0 && sites::ENTITY_SET_POSITION.rva != sites::VEHICLE_SET_POSITION.rva);
    }

    #[test]
    fn the_next_of_a_list_goes_round_past_what_does_not_fit() {
        let list = [10u32, 20, 30, 40];
        // From the first with nothing before; then on, and round.
        assert_eq!(next_of(&list, None, |_| true), Some(0));
        assert_eq!(next_of(&list, Some(0), |_| true), Some(1));
        assert_eq!(next_of(&list, Some(3), |_| true), Some(0));
        // What does not fit is passed over; the one before is the last tried.
        assert_eq!(next_of(&list, Some(0), |v| v != 20 && v != 30), Some(3));
        assert_eq!(next_of(&list, Some(1), |v| v == 20), Some(1));
        assert_eq!(next_of(&list, Some(1), |_| false), None);
        // Each is asked once at most.
        let mut asked = 0;
        assert_eq!(
            next_of(&list, Some(2), |_| {
                asked += 1;
                false
            }),
            None
        );
        assert_eq!(asked, list.len());
        assert_eq!(next_of(&[] as &[u32], None, |_| true), None);
        assert_eq!(next_of(&list, Some(usize::MAX), |_| true), Some(0));
        // The lists the mods go through: no kind or model twice, none that is no hash.
        for (n, w) in WEATHERS.iter().enumerate() {
            assert!(*w != 0 && !WEATHERS[..n].contains(w));
        }
        for (n, v) in VEHICLES.iter().enumerate() {
            assert!(*v != 0 && !VEHICLES[..n].contains(v));
        }
    }

    #[test]
    fn a_deed_not_done_is_tried_again_until_its_time_is_over() {
        // Tried every 250 ms from 1000 on, for 8 s.
        let mut wait = Wait::new(1000, 250, 8000);
        assert_eq!(wait.turn(1000), Turn::NotYet);
        assert_eq!(wait.turn(1249), Turn::NotYet);
        assert_eq!(wait.turn(1250), Turn::Try);
        assert_eq!(wait.turn(1251), Turn::NotYet);
        // A call that comes late is one try, and the next is counted from it.
        assert_eq!(wait.turn(3000), Turn::Try);
        assert_eq!(wait.next, 3250);
        assert_eq!(wait.turn(3249), Turn::NotYet);
        assert_eq!(wait.turn(8999), Turn::Try);
        // Its time over: given up, and it stays so.
        assert_eq!(wait.turn(9000), Turn::Late);
        assert_eq!(wait.turn(9001), Turn::Late);
        // A clock that went back gives up nothing.
        assert_eq!(Wait::new(1000, 100, 5000).turn(0), Turn::NotYet);

        // The call-ins wake for the first of the deeds not done yet, and for none with none.
        let mut p = Pending { spawn: None, teleport: None, weather: None, off: Vec::new(), enter: None, proofed: Vec::new(), scale: None };
        assert_eq!(p.next(), 0);
        p.teleport = Some(Teleport {
            ped: 0x10_0000,
            ped_id: 7,
            mover: 0x10_0000,
            mover_id: 7,
            by: sites::ENTITY_SET_POSITION,
            x: 1.0,
            y: 2.0,
            high: 60.0,
            kept: None,
            back: [0.0; 3],
            was_frozen: false,
            wait: Wait::new(2000, 100, 5000),
        });
        assert_eq!(p.next(), 2100);
        p.spawn = Some(Spawn {
            request: Box::new(Block([0; 16])),
            model: VEHICLES[0],
            id: 3,
            ped: 0x10_0000,
            ped_id: 7,
            wait: Wait::new(1900, 250, 8000),
        });
        assert_eq!(p.next(), 2100);
        p.weather = Some(1950);
        assert_eq!(p.next(), 1950);
        p.weather = Some(0);
        assert_eq!(p.next(), 1);
        p.weather = None;
        p.teleport = None;
        assert_eq!(p.next(), 2150);
        // A switch's "off" that waits wakes them too.
        p.off.push(Off { i: 0, next: 2120, tries: 0 });
        p.off.push(Off { i: 1, next: 2500, tries: 3 });
        assert_eq!(p.next(), 2120);
        p.spawn = None;
        p.off.remove(0);
        assert_eq!(p.next(), 2500);
        // With no order: switches due again, or a deed due its next try.
        assert!(!due(5000, false, 0, 0));
        assert!(due(5000, true, 5000, 0));
        assert!(!due(4999, true, 5000, 0));
        assert!(due(2150, false, 0, 2150));
        assert!(!due(2149, false, 0, 2150));
        assert!(due(2150, true, 9000, 2150));
    }

    #[test]
    fn a_script_command_gets_its_arguments_in_slots() {
        // The context is what the title's handlers take: two pointers and two counts, 0x18 bytes.
        assert_eq!(std::mem::size_of::<Ctx>(), 0x18);
        assert_eq!(std::mem::align_of::<Slots<32>>(), 16);
        assert_eq!(std::mem::align_of::<Float4>(), 16);
        assert_eq!(std::mem::align_of::<Block<16>>(), 16);
        assert_eq!(std::mem::align_of::<SceneRef>(), 16);
        assert_eq!((std::mem::size_of::<Desc>(), std::mem::align_of::<Desc>()), (DESC_LEN, 32));
        // "No traffic" is a float of nothing in a slot's low bytes.
        assert_eq!(u64::from(0.0f32.to_bits()), 0);
        assert_eq!(u64::from(1.0f32.to_bits()), 0x3F80_0000);
    }

    #[test]
    fn a_pool_gives_its_taken_slots_and_an_entity_its_place() {
        const POOL: usize = 0x10_0000;
        const STORAGE: usize = 0x20_0000;
        const FLAGS: usize = 0x30_0000;
        let pool = |storage: usize, stride: u32, capacity: u32, flags: usize, mask: u32| {
            let mut bytes = vec![0u8; 0x38];
            bytes[POOL_STORAGE..][..8].copy_from_slice(&(storage as u64).to_le_bytes());
            bytes[POOL_STRIDE..][..4].copy_from_slice(&stride.to_le_bytes());
            bytes[POOL_CAPACITY..][..4].copy_from_slice(&capacity.to_le_bytes());
            bytes[POOL_FLAGS..][..8].copy_from_slice(&(flags as u64).to_le_bytes());
            bytes[POOL_LIVE_MASK..][..4].copy_from_slice(&mask.to_le_bytes());
            bytes
        };
        // Four slots of 0x100: the second free (the mask's bit not set in its flags), the others taken.
        let flags: Vec<u8> = [0x80u32, 0x7F, 0xFF, 0x81].iter().flat_map(|f| f.to_le_bytes()).collect();
        let live = |p: Vec<u8>, f: Vec<u8>| {
            let parts = [(POOL, p), (FLAGS, f)];
            live_slots(&memory(&parts), POOL)
        };
        assert_eq!(live(pool(STORAGE, 0x100, 4, FLAGS, 0x80), flags.clone()), [STORAGE, STORAGE + 0x200, STORAGE + 0x300]);
        // Flags not all readable, no mask, too many slots, no storage, no pool: nothing, so nothing is deleted.
        assert!(live(pool(STORAGE, 0x100, 5, FLAGS, 0x80), flags.clone()).is_empty());
        assert!(live(pool(STORAGE, 0x100, 4, FLAGS, 0), flags.clone()).is_empty());
        assert!(live(pool(STORAGE, 0x100, (MOST_SLOTS + 1) as u32, FLAGS, 0x80), flags.clone()).is_empty());
        assert!(live(pool(0, 0x100, 4, FLAGS, 0x80), flags.clone()).is_empty());
        assert!(live(pool(STORAGE, 0, 4, FLAGS, 0x80), flags.clone()).is_empty());
        assert!(live_slots(&|_, _| true, 0).is_empty());
        assert!(live_slots(&|_, _| false, POOL).is_empty());

        // An entity's place: within its cell, and the cell.
        let entity = |x: f32, y: f32, z: f32, cx: i16, cy: i16| {
            let mut bytes = vec![0u8; ENTITY_POSITION + 16];
            bytes[ENTITY_POSITION..][..4].copy_from_slice(&x.to_le_bytes());
            bytes[ENTITY_POSITION + 4..][..4].copy_from_slice(&y.to_le_bytes());
            bytes[ENTITY_POSITION + 8..][..4].copy_from_slice(&z.to_le_bytes());
            bytes[ENTITY_POSITION + 12..][..2].copy_from_slice(&cx.to_le_bytes());
            bytes[ENTITY_POSITION + 14..][..2].copy_from_slice(&cy.to_le_bytes());
            [(STORAGE, bytes)]
        };
        assert_eq!(world_position(&memory(&entity(1.5, 2.0, 30.0, 2, -3)), STORAGE), Some([65.5, -94.0, 30.0]));
        assert_eq!(world_position(&memory(&entity(f32::NAN, 2.0, 30.0, 0, 0)), STORAGE), None);
        assert_eq!(world_position(&|_, _| false, STORAGE), None);
        // The street's own: population 1 to 5 in bits 18 to 21, whatever the other bits.
        assert!(is_ambient(1 << 18) && is_ambient(5 << 18 | 1) && is_ambient(3 << 18 | 0xFFC0_0000));
        assert!(!is_ambient(0) && !is_ambient(6 << 18) && !is_ambient(0xF << 18) && !is_ambient(0x3_FFFF));
    }

    #[test]
    fn a_vehicle_is_described_in_front_of_the_player_and_on_the_ground() {
        // Ahead is the way the person faces, at length one; straight ahead where it faces nowhere.
        assert_eq!(unit(3.0, 4.0), (0.6, 0.8));
        assert_eq!(unit(0.0, 0.0), (0.0, 1.0));
        assert_eq!(unit(f32::NAN, 1.0), (0.0, 1.0));
        // On the ground near the player's height; else at the player's. A box's bottom that is none is a usual one.
        assert_eq!(rest_height(10.0, 11.0, Some(-0.5)), 10.0 + 0.5 + 0.12);
        assert_eq!(rest_height(-200.0, 11.0, Some(-0.5)), 11.0 + 0.5 + 0.25);
        assert_eq!(rest_height(f32::NAN, 11.0, None), 11.0 + 0.75 + 0.25);
        assert_eq!(rest_height(10.0, 11.0, Some(40.0)), 10.0 + 0.75 + 0.12);
        assert_eq!(rest_height(10.0, 11.0, Some(f32::NAN)), 10.0 + 0.75 + 0.12);

        let mut desc = [0xEEu8; DESC_LEN];
        describe_vehicle(&mut desc, 0x1234, (0.6, 0.8), [100.0, 200.0, 30.0]);
        let f = |offset: usize| f32::from_le_bytes(le(&desc, offset));
        assert_eq!(u16::from_le_bytes(le(&desc, 0x730)), 0x10);
        assert_eq!(u32::from_le_bytes(le(&desc, 0x630)), 0x1234);
        assert_eq!(u64::from_le_bytes(le(&desc, 0x634)), 0x0000_0007_0000_0005);
        // Right, forward, up, place.
        assert_eq!([f(0x650), f(0x654), f(0x658), f(0x65C)], [0.8, -0.6, 0.0, 0.0]);
        assert_eq!([f(0x660), f(0x664), f(0x668), f(0x66C)], [0.6, 0.8, 0.0, 0.0]);
        assert_eq!([f(0x670), f(0x674), f(0x678), f(0x67C)], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!([f(0x680), f(0x684), f(0x688), f(0x68C)], [100.0, 200.0, 30.0, 0.0]);
        assert_eq!([desc[0x691], desc[0x695], desc[0x696], desc[0x6C6], desc[0x6E0]], [1, 1, 1, 1, 6]);
        // What the title's constructor left elsewhere stays.
        assert_eq!([desc[0], desc[0x62F], desc[0x63C], desc[0x690], desc[0x692], desc[0x732], desc[DESC_LEN - 1]], [0xEE; 7]);
    }

    #[test]
    fn a_weapon_is_asked_for_as_one_picked_up_and_nothing_more() {
        let request = weapon_request(0x6370_1876, ROUNDS);
        assert_eq!(request.0.len(), 0x90);
        assert_eq!(u32::from_le_bytes(le(&request.0, 0x64)), 0x6370_1876);
        assert_eq!(u32::from_le_bytes(le(&request.0, 0x70)), 0xBC93_F7C8);
        assert_eq!(i32::from_le_bytes(le(&request.0, 0x74)), 250);
        assert_eq!(u32::from_le_bytes(le(&request.0, 0x78)), 0xA121_2100);
        // Nothing else is set: not the draw (0x28, 0x2C), not "in place of the one carried" (0x7C), not 0x81.
        let set = 0x64..0x68;
        let set2 = 0x70..0x7C;
        assert!(request.0.iter().enumerate().all(|(n, b)| *b == 0 || set.contains(&n) || set2.contains(&n)));
        // What is held in the hand gets no rounds.
        assert_eq!(i32::from_le_bytes(le(&weapon_request(0x29E4_8687, 0).0, 0x74)), 0);
        // The hidden three and the empty hands are in no list of ours; no weapon twice.
        for (n, w) in WEAPONS.iter().enumerate() {
            assert!(*w != 0 && !NEVER_GIVEN.contains(w) && !WEAPONS[..n].contains(w), "{w:#x}");
        }
        assert_eq!(NEVER_GIVEN, [0x86C4_F67D, 0x0621_0773, 0x3858_6BE1, 0x5595_784F]);
    }

    #[test]
    fn a_weapons_rounds_are_found_through_its_entrys_information() {
        const ENTRY: usize = 0x10_0000;
        const INFO: usize = 0x20_0000;
        const LIST: usize = 0x30_0000;
        const KIND: usize = 0x40_0000;
        const META: usize = 0x50_0000;
        // entry -> information (+0x28); information: list (+0x110), count (+0x118);
        // list[0] -> kind; kind -> record (+0x28); record: item's hash (+0x20).
        let parts = |count: u16, hash: u32, info_at: u64| {
            let mut entry = vec![0u8; 0x30];
            entry[ENTRY_INFO..][..8].copy_from_slice(&info_at.to_le_bytes());
            // (What the code before read, the data at +0x10, is not taken.)
            entry[0x10..][..8].copy_from_slice(&0x60_0000u64.to_le_bytes());
            let mut info = vec![0u8; 0x120];
            info[INFO_AMMO_LIST..][..8].copy_from_slice(&(LIST as u64).to_le_bytes());
            info[INFO_AMMO_COUNT..][..2].copy_from_slice(&count.to_le_bytes());
            let list = (KIND as u64).to_le_bytes().to_vec();
            let mut kind = vec![0u8; 0x30];
            kind[AMMO_META..][..8].copy_from_slice(&(META as u64).to_le_bytes());
            let mut meta = vec![0u8; 0x24];
            meta[META_HASH..][..4].copy_from_slice(&hash.to_le_bytes());
            vec![(ENTRY, entry), (INFO, info), (LIST, list), (KIND, kind), (META, meta)]
        };
        let ammo = |p: Vec<(usize, Vec<u8>)>| ammo_item(&memory(&p), ENTRY);
        assert_eq!(ammo(parts(1, 0xABCD_1234, INFO as u64)), Some(0xABCD_1234));
        assert_eq!(ammo(parts(3, 0x1111_2222, INFO as u64)), Some(0x1111_2222));
        // None taken (a bat, a knife); no item's hash; no information; memory not there.
        assert_eq!(ammo(parts(0, 0xABCD_1234, INFO as u64)), None);
        assert_eq!(ammo(parts(1, 0, INFO as u64)), None);
        assert_eq!(ammo(parts(1, 0xABCD_1234, 0)), None);
        assert_eq!(ammo(parts(1, 0xABCD_1234, 8)), None);
        assert_eq!(ammo_item(&|_, _| false, ENTRY), None);
        let mut no_list = parts(1, 0xABCD_1234, INFO as u64);
        no_list.retain(|(at, _)| *at != LIST);
        assert_eq!(ammo(no_list), None);
    }

    #[test]
    fn a_vehicle_is_not_asked_for_twice_at_once_and_a_frozen_entity_keeps_its_other_bits() {
        // Never asked: any time; asked: not within the gap, then again.
        assert!(!spawn_too_soon(0, 0) && !spawn_too_soon(5, 0));
        assert!(spawn_too_soon(100, 100) && spawn_too_soon(100 + SPAWN_GAP_MS - 1, 100));
        assert!(!spawn_too_soon(100 + SPAWN_GAP_MS, 100));
        // Bit 0 only: held still, let move; the rest of the byte as it was.
        assert_eq!(frozen_byte(0x00, true), 0x01);
        assert_eq!(frozen_byte(0xFE, true), 0xFF);
        assert_eq!(frozen_byte(0x81, false), 0x80);
        assert_eq!(frozen_byte(0x7F, false), 0x7E);
        assert_eq!(frozen_byte(0x41, true), 0x41);
        assert_eq!(frozen_byte(0x40, false), 0x40);
    }

    #[test]
    fn the_waypoint_is_read_only_where_one_is_set() {
        const MGR: usize = 0x10_0000;
        let manager = |blip: u64, set: u8, x: f32, y: f32| {
            let mut bytes = vec![0u8; WAYPOINT_LEN];
            bytes[WAYPOINT_BLIP..][..8].copy_from_slice(&blip.to_le_bytes());
            bytes[WAYPOINT_SET] = set;
            bytes[WAYPOINT_X..][..4].copy_from_slice(&x.to_le_bytes());
            bytes[WAYPOINT_Y..][..4].copy_from_slice(&y.to_le_bytes());
            [(MGR, bytes)]
        };
        let read = |parts: [(usize, Vec<u8>); 1]| waypoint(&memory(&parts), MGR);
        // Its blip, or its flag: one is enough.
        assert_eq!(read(manager(0x5000, 0, -812.5, 2040.25)), Some((-812.5, 2040.25)));
        assert_eq!(read(manager(0, 1, 3.0, 4.0)), Some((3.0, 4.0)));
        // None set; a place that is no place; memory that is not there.
        assert_eq!(read(manager(0, 0, 3.0, 4.0)), None);
        assert_eq!(read(manager(0x5000, 1, f32::NAN, 4.0)), None);
        assert_eq!(read(manager(0x5000, 1, 3.0, f32::INFINITY)), None);
        assert_eq!(read(manager(0x5000, 1, 3.0e7, 4.0)), None);
        assert_eq!(waypoint(&|_, _| false, MGR), None);
        // Held over what the height map says; high up where it says nothing.
        assert_eq!(hold_height(35.0), 45.0);
        assert_eq!(hold_height(-3.0), 7.0);
        assert_eq!(hold_height(0.0), HOLD_BLIND);
        assert_eq!(hold_height(f32::NAN), HOLD_BLIND);
        assert_eq!(hold_height(f32::INFINITY), HOLD_BLIND);
    }

    #[test]
    fn only_a_cutscene_that_plays_and_was_not_skipped_is_asked_about() {
        // A cutscene or a scene that can be skipped, starting, leading in or playing, not skipped yet.
        assert!(is_cutscene(0x40, 8, 0) && is_cutscene(0x04, 6, 0x20) && is_cutscene(0x44, 7, 0));
        // Not a cutscene; not playing; skipped already.
        assert!(!is_cutscene(0x00, 8, 0) && !is_cutscene(0xBB, 8, 0));
        assert!(!is_cutscene(0x40, 5, 0) && !is_cutscene(0x40, 9, 0) && !is_cutscene(0x40, 0, 0));
        assert!(!is_cutscene(0x40, 8, 0x40) && !is_cutscene(0x44, 8, 0x60));

        const MGR: usize = 0x10_0000;
        const GROUPS: usize = 0x20_0000;
        const SCENES: usize = 0x30_0000;
        const DEFS: usize = 0x40_0000;
        // Scene `n` at SCENES + n * 0x1000, its definition at DEFS + n * 0x1000.
        let scene = |n: usize, state: u32, flags: u8, def_flags: u8| {
            let mut s = vec![0u8; 0x500];
            s[SCENE_DEF..][..8].copy_from_slice(&((DEFS + n * 0x1000) as u64).to_le_bytes());
            s[SCENE_STATE..][..4].copy_from_slice(&state.to_le_bytes());
            s[SCENE_FLAGS] = flags;
            let mut d = vec![0u8; 0x200];
            d[DEF_FLAGS] = def_flags;
            [(SCENES + n * 0x1000, s), (DEFS + n * 0x1000, d)]
        };
        // Two groups: every slot empty but those given as (group, slot, id, scene).
        let map = |groups: u32, slots: &[(usize, usize, u32, usize)]| {
            let mut m = vec![0u8; 0x18];
            m[SCENE_GROUP_COUNT..][..4].copy_from_slice(&groups.to_le_bytes());
            m[SCENE_GROUPS..][..8].copy_from_slice(&(GROUPS as u64).to_le_bytes());
            let mut g = vec![0u8; 2 * GROUP_LEN];
            for group in 0..2 {
                g[group * GROUP_LEN..][..GROUP_SLOTS].fill(0x80);
            }
            for &(group, slot, id, scene) in slots {
                let entry = group * GROUP_LEN + GROUP_SLOTS + slot * 16;
                g[group * GROUP_LEN + slot] = 0x11;
                g[entry..][..4].copy_from_slice(&id.to_le_bytes());
                g[entry + 8..][..8].copy_from_slice(&(scene as u64).to_le_bytes());
            }
            [(MGR, m), (GROUPS, g)]
        };
        let ids = |parts: Vec<(usize, Vec<u8>)>| {
            let mut ids = Vec::with_capacity(MOST_SCENES);
            cutscene_ids(&memory(&parts), MGR, &mut ids);
            ids
        };
        let mut parts: Vec<(usize, Vec<u8>)> = Vec::new();
        parts.extend(scene(0, 8, 0x20, 0x44)); // a cutscene, playing
        parts.extend(scene(1, 8, 0, 0x00)); // a scene of the street's
        parts.extend(scene(2, 8, 0x40, 0x44)); // skipped already
        parts.extend(scene(3, 3, 0, 0x44)); // not playing
        parts.extend(scene(4, 6, 0, 0x04)); // can be skipped, starting
        let slots = [
            (0, 0, 100, SCENES),
            (0, 5, 101, SCENES + 0x1000),
            (0, 15, 102, SCENES + 0x2000),
            (1, 1, 103, SCENES + 0x3000),
            (1, 15, 104, SCENES + 0x4000),
            (1, 2, 105, 0x50_0000), // a scene that is not readable
            (1, 3, 106, 8),         // a scene that is no pointer
        ];
        let with = |groups: u32, slots: &[(usize, usize, u32, usize)]| {
            let mut all = parts.clone();
            all.extend(map(groups, slots));
            ids(all)
        };
        assert_eq!(with(2, &slots), [100, 104]);
        // Only the groups the map says it has; a map that says too many is none.
        assert_eq!(with(1, &slots), [100]);
        assert!(with(0, &slots).is_empty());
        assert!(with(MOST_GROUPS as u32 + 1, &slots).is_empty());
        // The same scene twice is asked about once.
        assert_eq!(with(2, &[(0, 0, 100, SCENES), (1, 0, 100, SCENES)]), [100]);
        // No more than there is room for; and memory that is not there is no scene.
        let many: Vec<_> = (0..2).flat_map(|g| (0..GROUP_SLOTS).map(move |s| (g, s, (g * 16 + s) as u32, SCENES))).collect();
        assert_eq!(with(2, &many[..]).len(), MOST_SCENES);
        let mut none = Vec::new();
        cutscene_ids(&|_, _| false, MGR, &mut none);
        assert!(none.is_empty());
    }

    /// P5 (B44): "next hour" and the hour chosen move the clock "freeze
    /// time" holds; nothing is held while it is off. (M-M8: hours added too.)
    #[test]
    fn proxima_hora_atualiza_frozen_at() {
        assert_eq!(frozen_after_set(NOT_FROZEN, 12), NOT_FROZEN);
        assert_eq!(frozen_after_set(7 * 60 + 30, next_hour(7)), 8 * 60);
        assert_eq!(frozen_after_set(23 * 60, next_hour(23)), 0);
        assert_eq!(frozen_after_add(NOT_FROZEN, 3), NOT_FROZEN);
        assert_eq!(frozen_after_add(22 * 60 + 15, 3), 60 + 15, "past midnight, round");
        assert_eq!(frozen_after_add(60, 12), 13 * 60);
    }

    /// P5 (B48): turning one of ghost and invisible off keeps the player
    /// unseen while the other is on; police and everyone likewise.
    #[test]
    fn fantasma_off_mantem_invisivel() {
        let with = |keys: &'static [&'static str]| presence(&move |k| keys.contains(&k));
        assert_eq!(with(&[]), Presence { visible: true, police_ignore: false, everyone_ignore: false });
        assert!(!with(&["invisible"]).visible, "ghost off, invisible on: still unseen");
        assert!(!with(&["ghost"]).visible, "invisible off, ghost on: still unseen");
        assert_eq!(with(&["ghost"]), Presence { visible: false, police_ignore: true, everyone_ignore: true });
        assert!(with(&["police_ignore"]).police_ignore && !with(&["police_ignore"]).everyone_ignore);
        assert!(with(&["everyone_ignore", "invisible"]).everyone_ignore);
    }

    /// P5 (B43): a place kept lands on the floor it was on, never on the
    /// roof; with no floor near in time, at the height kept.
    #[test]
    fn ir_ao_lugar_usa_z() {
        // Upstairs at 40 m: the probe from 42 m finds that floor.
        assert_eq!(landing(Some(40.0), Some(39.9), false), Landing::At(39.9 + ABOVE_GROUND));
        // The roof (or the street) is no floor of this place: waited for, then the height kept.
        assert_eq!(landing(Some(40.0), Some(55.0), false), Landing::Wait);
        assert_eq!(landing(Some(40.0), Some(10.0), false), Landing::Wait);
        assert_eq!(landing(Some(40.0), None, true), Landing::At(40.0));
        assert_eq!(landing(Some(40.0), Some(55.0), true), Landing::At(40.0));
        // The waypoint (no height kept): the ground found, as before.
        assert_eq!(landing(None, Some(12.0), false), Landing::At(12.0 + ABOVE_GROUND));
        assert_eq!(landing(None, None, true), Landing::Wait, "put back where it was by the caller");
        // Kept across runs (M-M7): written and read back, one not kept stays none.
        let places = [Some([1.5, -2.25, 40.0]), None, Some([1000.0, 2000.0, 3.0]), None, None];
        let text = places_text(&places);
        assert_eq!(text, "1.50,-2.25,40.00;-;1000.00,2000.00,3.00;-;-");
        assert_eq!(parse_places(&text), places.to_vec());
        assert_eq!(parse_places("nan,1,2;1,2"), vec![None, None]);
    }

    /// P5 (B11): the vehicles the tyres and the gravity were changed on get
    /// them back, the ones left behind too; one gone is passed over.
    #[test]
    fn pneus_e_gravidade_desfeitos_no_off() {
        let mut list = Vec::new();
        let a = Touched { vehicle: 0x1000, id: 7, r: [1, 2] };
        let b = Touched { vehicle: 0x2000, id: 9, r: [3, 4] };
        note_touched(&mut list, a);
        note_touched(&mut list, a);
        note_touched(&mut list, b);
        assert_eq!(list.len(), 2, "each vehicle once");
        assert_eq!(alive_refs(&list, |_| true), [[1, 2], [3, 4]], "the one in use and the one left behind");
        assert_eq!(alive_refs(&list, |t| t.id != 9), [[1, 2]], "a vehicle gone is passed over");
        assert!(!touched_still_there(&Touched { vehicle: 0, id: 1, r: [0, 0] }));
    }

    /// P5 (B18): the old vehicle of a swap is taken away only when it is
    /// the street's, no script's, and nobody of a story is in it.
    #[test]
    fn troca_nao_apaga_carro_com_ocupante() {
        assert!(may_take_replaced(true, false, false));
        assert!(!may_take_replaced(true, false, true), "a passenger of a story in it");
        assert!(!may_take_replaced(true, true, false), "a script's");
        assert!(!may_take_replaced(false, false, false), "not the street's (the player's own car)");
        assert!(mods::MODS.iter().find(|m| m.key == "swap_vehicle").unwrap().needs.contains(&sites::VEHICLE_NONRANDOM_OCCUPANT));
    }

    /// P5 (B47, M-M2): the cap the title had is set back, never 6 over a
    /// mission's; ours read back is not taken for the title's.
    #[test]
    fn teto_de_estrelas_devolve_o_anterior() {
        let mut keep = CapKeep::default();
        assert_eq!(keep.give_back(), MOST_WANTED, "nothing read: the most");
        keep.read(3);
        keep.wrote(0);
        keep.read(0);
        assert_eq!(keep.give_back(), 3, "the mission's cap");
        let mut keep = CapKeep::default();
        keep.wrote(2);
        keep.read(2);
        assert_eq!(keep.give_back(), MOST_WANTED, "our own 2 read back is not the title's");
        keep.read(4);
        keep.read(9);
        assert_eq!(keep.give_back(), 4, "a number past the most is no cap");
    }

    /// P5 (M-M5, M-M6): what was made is kept a while, each once; a seat
    /// is the driver's first.
    #[test]
    fn what_was_made_and_the_nearest_seat() {
        let mut made = Vec::new();
        for n in 0..(MOST_MADE + 5) {
            note_made(&mut made, n);
        }
        note_made(&mut made, MOST_MADE + 4);
        assert_eq!(made.len(), MOST_MADE);
        assert_eq!(made[0], 5, "the oldest forgotten");
        assert_eq!(first_free_seat(3, |_| true), Some(DRIVER_SEAT));
        assert_eq!(first_free_seat(3, |s| s == 1), Some(1));
        assert_eq!(first_free_seat(3, |_| false), None);
        assert_eq!(first_free_seat(0, |s| s != DRIVER_SEAT), None);
    }
}
