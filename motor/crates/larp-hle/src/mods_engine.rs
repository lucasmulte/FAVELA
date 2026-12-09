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
//! Story mode only. None of the title's cheat table is used (it marks the
//! profile as having cheated): the functions are called themselves.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use crate::mods::{self, MODS, Order, Site};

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

static BASE: AtomicUsize = AtomicUsize::new(0);
static TLS_BLOCK: OnceLock<fn() -> usize> = OnceLock::new();
/// Whether the closure's helpers are where build 1.0.2.1 has them.
static QUEUE_OK: AtomicBool = AtomicBool::new(false);
/// A closure of ours is with the title and has not run yet.
static HANDED: AtomicBool = AtomicBool::new(false);
/// When (in ms since the start) the switches are set again next.
static AGAIN_AT: AtomicU64 = AtomicU64::new(0);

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
    BASE.store(base, Ordering::Release);
    mods::set_wired(true);
    println!(
        "mods           orders are carried out {}",
        if queue { "in the title's task queue 4 (its own cheats' queue)" } else { "at the title's game tick (LARP_MODS_TICK=1)" }
    );
    true
}

/// Whether there is something to do now: an order, or switches due again.
fn wanted() -> bool {
    mods::orders_wait() || (mods::any_on() && now_ms() >= AGAIN_AT.load(Ordering::Relaxed))
}

/// In front of every call of the title's [`QUEUE`] function, on the calling
/// thread. Costs two atomic loads unless there is something to do.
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
    AGAIN_AT.store(now_ms() + AGAIN_MS, Ordering::Relaxed);
    let orders = mods::take_orders();
    // SAFETY: each function was compared with build 1.0.2.1's before its mod
    // could be switched ([`mods::press`] takes none that is not there), and
    // this is a thread of the title's in its own queue or tick.
    unsafe {
        let Some(ped) = player(base) else {
            if !orders.is_empty() {
                println!("mods           no player yet (loading, or a menu): {} order(s) not carried out", orders.len());
                mods::undo(&orders);
            }
            return;
        };
        for order in orders {
            let (i, on, once) = match order {
                Order::Set(i, on) => (i, on, false),
                Order::Do(i) => (i, true, true),
            };
            let key = MODS[i].key;
            match apply(base, ped, key, on, once) {
                Ok(()) => println!("mods           {key}: {}", if once { "done" } else if on { "on" } else { "off" }),
                Err(why) => {
                    println!("mods           {key}: not done ({why})");
                    mods::undo(&[order]);
                }
            }
        }
        for i in mods::switched_on() {
            let _ = apply(base, ped, MODS[i].key, true, false);
        }
    }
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
                for kind in 0..DAMAGE_KINDS {
                    set(ped, kind, if on { 0.0 } else { 1.0 });
                }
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
            "never_wanted" => {
                let most = at::<extern "system" fn(i32)>(base, &WANTED_SET_MAX_LEVEL);
                if on {
                    at::<extern "system" fn(usize, i32, u8, u8, u8)>(base, &SET_WANTED)(ped, 0, 1, 1, 1);
                    most(0);
                } else {
                    most(MOST_WANTED);
                }
            }
            "next_time" => {
                let Some(hour) = peek::<4>(base + CLOCK_HOUR).map(|h| h as u32 as i32).filter(|h| (0..24).contains(h)) else {
                    return Err("the clock is not readable");
                };
                at::<extern "system" fn(i32, i32, i32)>(base, &CLOCK_SET_TIME)(next_hour(hour), 0, 0);
            }
            "slow_motion" => {
                if peek::<1>(base + TIME_WARP_BLOCKED) != Some(0) {
                    return Err("the title has the time scale now");
                }
                at::<extern "system" fn(f32)>(base, &TIME_SCALE_SET)(if on { SLOW } else { 1.0 });
            }
            "repair_vehicle" => {
                let Some(vehicle) = peek::<8>(base + PLAYER_VEHICLE).map(|v| v as usize).filter(|&v| v != 0) else {
                    return Err("the character is in no vehicle");
                };
                at::<Ped>(base, &VEHICLE_REQUEST_FIX)(vehicle);
            }
            _ => return Err("nothing carries this mod out yet"),
        }
    }
    let _ = once;
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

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
        const KNOWN: [&str; 10] = [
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
        ];
        for m in MODS {
            assert!(KNOWN.contains(&m.key), "{} is carried out by nothing", m.key);
        }
        assert_eq!(MODS.len(), KNOWN.len());
    }
}
