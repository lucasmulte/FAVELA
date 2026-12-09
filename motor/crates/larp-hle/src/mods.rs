//! The mods of the story mode (FAVELA's F10 menu, its first tab): what the
//! player may switch on, what each needs of the title, and whether this copy
//! of the title is the one those needs were read in. Nothing here calls the
//! title or writes to it: the menu gives orders ([`take_orders`]), and what
//! carries them out ([`crate::mods_engine`]) runs on a thread of the title's,
//! once it says it is there ([`set_wired`]). Until then every mod says it
//! waits, and switches nothing.
//!
//! Each mod names the functions of the title it would call, by their place in
//! the image. A place is trusted only where the 16 bytes at it hash to what
//! they hashed to in build 1.0.2.1 ([`Site`]): another build has other bytes
//! there, and then the mods that need that place are off and say so. The
//! bytes themselves are not kept here, only their hashes, taken in the user's
//! own copy of the title.
//!
//! Where the functions lie in build 1.0.2.1 comes from XTrainerVI
//! (`crates/xtvi-layout/src/game.rs`), a modified Z-ROX (by Zettrox), both
//! GPL-3.0-or-later, and from ReVIctory (`crates/victory-hle/src/title_cheats.rs`,
//! GPL-3.0-or-later). No code of theirs is here: the places, and what each
//! function is for. Story mode only: nothing here is for a session with
//! other players.
//!
//! `LARP_MODS=0`: none of it. The tab then says so and takes no order.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// How many bytes of a function are hashed.
pub const SITE_LEN: usize = 16;

/// A function of the title a mod needs: its offset in the image, and the
/// FNV-1a (64 bits) of its first [`SITE_LEN`] bytes in build 1.0.2.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Site {
    pub name: &'static str,
    pub rva: usize,
    pub hash: u64,
}

const fn site(name: &'static str, rva: usize, hash: u64) -> Site {
    Site { name, rva, hash }
}

/// Build 1.0.2.1 (image timestamp 0x6AF783D4), the user's copy.
pub mod sites {
    use super::{Site, site};
    pub const PED_REVIVE_DOWNED: Site = site("PedDowned_RestoreHealth", 0x02B8_2940, 0x72bf_553f_59ce_f306);
    pub const PED_SET_DOWNED: Site = site("Ped_SetDowned", 0x01FC_7960, 0xea6a_6def_5f5d_49f5);
    pub const PED_SET_HEALTH: Site = site("Ped_SetHealth", 0x0191_D9B0, 0x0ee9_ee19_dead_04eb);
    pub const PED_GET_MAX_HEALTH: Site = site("Ped_GetMaxHealth", 0x0088_B860, 0xac3b_9153_162e_e308);
    pub const PED_DEATH_STATE: Site = site("Ped_DeathState", 0x04E2_3950, 0x56fa_f5c9_7f74_77d8);
    pub const PED_SET_DAMAGE_MULTIPLIER: Site = site("Ped_SetDamageMultiplier", 0x04BE_3640, 0x8d01_2865_92e3_a83a);
    pub const PED_COMPONENT_32: Site = site("PedComponent32", 0x04ED_A820, 0x8781_8dd3_7d68_036b);
    pub const INV_SET_INFINITE_CLIP: Site = site("Inv_SetInfiniteClip", 0x02EE_5150, 0xcb12_0ebc_4e3d_a8b9);
    pub const INV_SET_INFINITE_AMMO: Site = site("Inv_SetInfiniteAmmo", 0x01DB_4130, 0x51de_92e5_2bda_cfd3);
    pub const PED_COMPONENT_15: Site = site("PedComponent15", 0x052D_A260, 0xb4f2_e1b1_f08e_bb88);
    pub const INVENTORY_GET: Site = site("Inventory_Get", 0x050A_B0D0, 0x1904_0791_cb89_4772);
    pub const PED_SET_CONFIG_FLAG: Site = site("Ped_SetConfigFlag", 0x0126_7370, 0x309c_c0a8_5a05_ce34);
    pub const PED_COMPONENT_51: Site = site("PedComponent51", 0x04DA_6540, 0x8781_8dd3_7d68_036b);
    pub const WANTED_SET_MAX_LEVEL: Site = site("Wanted_SetMaxLevel", 0x0582_F080, 0x30af_b215_8b94_93fe);
    pub const WANTED_COMPONENT: Site = site("WantedComponent", 0x00D0_1E10, 0x4ec2_64d3_ee45_a7b4);
    pub const SET_WANTED: Site = site("SetWanted", 0x0236_7480, 0x1127_5499_30d7_0a75);
    pub const CLOCK_SET_TIME: Site = site("Clock_SetTime", 0x01AB_9B20, 0x1ceb_ac7e_14c1_0375);
    pub const TIME_SCALE_SET: Site = site("TimeScale_Set", 0x03E9_57B0, 0xf5d2_50ee_6e09_a3f0);
    pub const VEHICLE_REQUEST_FIX: Site = site("Vehicle_RequestFix", 0x01D1_B1C0, 0xac3b_7153_162e_aca8);
}

/// What a mod is: held on until switched off, or done once when asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Switch,
    Once,
}

/// A mod: its key in the locales (`mods.<key>.label`, `mods.<key>.about`),
/// what it is, and the functions it needs.
#[derive(Debug, Clone, Copy)]
pub struct Mod {
    pub key: &'static str,
    pub kind: Kind,
    pub needs: &'static [Site],
}

use sites::*;

/// The mods, in the menu's order.
pub const MODS: &[Mod] = &[
    Mod {
        key: "heal",
        kind: Kind::Once,
        needs: &[PED_REVIVE_DOWNED, PED_SET_DOWNED, PED_SET_HEALTH, PED_GET_MAX_HEALTH, PED_DEATH_STATE],
    },
    Mod { key: "invincible", kind: Kind::Switch, needs: &[PED_SET_DAMAGE_MULTIPLIER, PED_COMPONENT_32] },
    Mod {
        key: "infinite_ammo",
        kind: Kind::Switch,
        needs: &[INV_SET_INFINITE_CLIP, INV_SET_INFINITE_AMMO, PED_COMPONENT_15, INVENTORY_GET],
    },
    Mod { key: "infinite_stamina", kind: Kind::Switch, needs: &[PED_SET_CONFIG_FLAG] },
    Mod { key: "fast_run", kind: Kind::Switch, needs: &[PED_COMPONENT_51] },
    Mod { key: "clear_wanted", kind: Kind::Once, needs: &[SET_WANTED, WANTED_COMPONENT] },
    Mod { key: "never_wanted", kind: Kind::Switch, needs: &[SET_WANTED, WANTED_COMPONENT, WANTED_SET_MAX_LEVEL] },
    Mod { key: "next_time", kind: Kind::Once, needs: &[CLOCK_SET_TIME] },
    Mod { key: "slow_motion", kind: Kind::Switch, needs: &[TIME_SCALE_SET] },
    Mod { key: "repair_vehicle", kind: Kind::Once, needs: &[VEHICLE_REQUEST_FIX] },
];

/// Whether a mod can be used, and why not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// `LARP_MODS=0`.
    Off,
    /// No title's image yet.
    NoTitle,
    /// A function it needs is not where build 1.0.2.1 has it.
    OtherBuild,
    /// Its functions are there, and nothing carries orders out yet.
    Waiting,
    Ready,
}

/// An order of the menu's, for what runs on the title's thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Mod `0` (an index of [`MODS`]) on or off.
    Set(usize, bool),
    /// Mod `0` once.
    Do(usize),
}

/// Reads title memory; false when it is not readable.
pub type Read<'a> = &'a dyn Fn(usize, &mut [u8]) -> bool;

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Whether `site` is in the image at `base` as build 1.0.2.1 has it.
pub fn site_is_there(read: Read, base: usize, site: &Site) -> bool {
    let mut code = [0u8; SITE_LEN];
    read(base + site.rva, &mut code) && fnv(&code) == site.hash
}

/// For each of [`MODS`]: whether every function it needs is in the image at
/// `base`.
pub fn checked(read: Read, base: usize) -> Vec<bool> {
    MODS.iter().map(|m| m.needs.iter().all(|s| site_is_there(read, base, s))).collect()
}

#[derive(Default)]
struct Mods {
    /// Per mod, once the title's image was looked at: whether its functions are there.
    there: Option<Vec<bool>>,
    /// The switches that are on.
    on: Vec<bool>,
    orders: Vec<Order>,
}

static MODS_STATE: Mutex<Option<Mods>> = Mutex::new(None);
/// Whether something carries the orders out ([`set_wired`]).
static WIRED: AtomicBool = AtomicBool::new(false);
/// Whether orders wait, and whether any switch is on: what the title's
/// threads ask at every call of theirs that could carry them out, without
/// the lock.
static ORDERS_WAIT: AtomicBool = AtomicBool::new(false);
static ANY_ON: AtomicBool = AtomicBool::new(false);

/// Whether orders wait to be taken ([`take_orders`]).
pub fn orders_wait() -> bool {
    ORDERS_WAIT.load(Ordering::Relaxed)
}

/// Whether any switch is on ([`switched_on`]).
pub fn any_on() -> bool {
    ANY_ON.load(Ordering::Relaxed)
}

fn tell(m: &Mods) {
    ORDERS_WAIT.store(!m.orders.is_empty(), Ordering::Relaxed);
    ANY_ON.store(m.on.iter().any(|on| *on), Ordering::Relaxed);
}

/// Whether `site` is in the title's image at `base`, as it is in memory now.
pub fn there(base: usize, site: &Site) -> bool {
    site_is_there(&here, base, site)
}

fn mods() -> MutexGuard<'static, Option<Mods>> {
    MODS_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// `LARP_MODS=0` (or `off`, `false`, `no`): no mods at all.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| enabled_of(std::env::var("LARP_MODS").ok().as_deref()))
}

fn enabled_of(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some("0" | "off" | "false" | "no"))
}

/// What carries the orders out is there (or gone): called from the title's
/// thread once its hook is in.
pub fn set_wired(wired: bool) {
    WIRED.store(wired, Ordering::Release);
}

/// The orders given since the last call, oldest first: for the title's thread.
pub fn take_orders() -> Vec<Order> {
    let mut guard = mods();
    let Some(m) = guard.as_mut() else { return Vec::new() };
    let orders = std::mem::take(&mut m.orders);
    tell(m);
    orders
}

/// Orders that could not be carried out: a switch among them is as it was
/// before its order.
pub fn undo(orders: &[Order]) {
    let mut guard = mods();
    let Some(m) = guard.as_mut() else { return };
    undo_in(m, orders);
    tell(m);
}

fn undo_in(m: &mut Mods, orders: &[Order]) {
    for order in orders {
        if let Order::Set(i, on) = *order
            && let Some(switch) = m.on.get_mut(i)
        {
            *switch = !on;
        }
    }
}

/// The switches that are on, by index of [`MODS`]: what the title's thread
/// keeps applied.
pub fn switched_on() -> Vec<usize> {
    mods().as_ref().map(|m| m.on.iter().enumerate().filter(|(_, on)| **on).map(|(i, _)| i).collect()).unwrap_or_default()
}

/// Our own memory, read without faulting.
#[cfg(windows)]
pub(crate) fn here(at: usize, into: &mut [u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut got = 0;
    // SAFETY: our own process; the call answers an unreadable address with
    // false, and `into` has room for what is asked.
    let ok = unsafe {
        ReadProcessMemory(GetCurrentProcess(), at as *const _, into.as_mut_ptr().cast(), into.len(), &mut got)
    };
    ok != 0 && got == into.len()
}

#[cfg(not(windows))]
pub(crate) fn here(_: usize, _: &mut [u8]) -> bool {
    false
}

/// The state with the title's image looked at, if there is one by now.
fn looked(guard: &mut Option<Mods>) -> &mut Mods {
    let m = guard.get_or_insert_with(|| Mods { there: None, on: vec![false; MODS.len()], orders: Vec::new() });
    if m.there.is_none()
        && let Some(base) = crate::runtime::main_image()
    {
        let there = checked(&here, base);
        let missing: Vec<&str> = MODS.iter().zip(&there).filter(|(_, ok)| !**ok).map(|(m, _)| m.key).collect();
        if missing.is_empty() {
            println!("mods           every function the mods need is where build 1.0.2.1 has it");
        } else {
            println!("mods           not this build's (their functions are not where build 1.0.2.1 has them): {}", missing.join(", "));
        }
        m.there = Some(there);
    }
    m
}

fn state_of(m: &Mods, i: usize, on: bool, wired: bool) -> State {
    if !on {
        return State::Off;
    }
    match &m.there {
        None => State::NoTitle,
        Some(there) if !there[i] => State::OtherBuild,
        Some(_) if !wired => State::Waiting,
        Some(_) => State::Ready,
    }
}

/// A mod as the menu shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub key: &'static str,
    pub kind: Kind,
    pub on: bool,
    pub state: State,
}

/// The mods as they stand, in the menu's order.
pub fn shown() -> Vec<Shown> {
    let mut guard = mods();
    let m = looked(&mut guard);
    let (on, wired) = (enabled(), WIRED.load(Ordering::Acquire));
    MODS.iter().enumerate().map(|(i, d)| Shown { key: d.key, kind: d.kind, on: m.on[i], state: state_of(m, i, on, wired) }).collect()
}

/// The menu's A on mod `i`: a switch changes side, a deed is asked for. What
/// it could not do and why (the mod's state), or the order given.
pub fn press(i: usize) -> Result<Order, State> {
    let mut guard = mods();
    let m = looked(&mut guard);
    let pressed = press_in(m, i, enabled(), WIRED.load(Ordering::Acquire));
    tell(m);
    pressed
}

fn press_in(m: &mut Mods, i: usize, on: bool, wired: bool) -> Result<Order, State> {
    let Some(def) = MODS.get(i) else { return Err(State::Off) };
    match state_of(m, i, on, wired) {
        State::Ready => {}
        other => return Err(other),
    }
    let order = match def.kind {
        Kind::Switch => {
            m.on[i] = !m.on[i];
            Order::Set(i, m.on[i])
        }
        Kind::Once => Order::Do(i),
    };
    m.orders.push(order);
    println!("mods           {}: {order:?}", def.key);
    Ok(order)
}

/// Every switch off, each with its order: the menu's "all off", and the end
/// of a run.
pub fn all_off() -> usize {
    let mut guard = mods();
    let m = looked(&mut guard);
    let n = all_off_in(m);
    tell(m);
    n
}

fn all_off_in(m: &mut Mods) -> usize {
    let mut n = 0;
    for i in 0..m.on.len() {
        if std::mem::take(&mut m.on[i]) {
            m.orders.push(Order::Set(i, false));
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: usize = 0x1_0000;

    /// An image in which every site of [`MODS`] has bytes of its own, and
    /// those sites as that image has them.
    fn image() -> (Vec<(usize, [u8; SITE_LEN])>, Vec<Site>) {
        let mut all: Vec<Site> = MODS.iter().flat_map(|m| m.needs.iter().copied()).collect();
        all.sort_by_key(|s| s.rva);
        all.dedup_by_key(|s| s.rva);
        let bytes: Vec<(usize, [u8; SITE_LEN])> =
            all.iter().enumerate().map(|(n, s)| (BASE + s.rva, std::array::from_fn(|k| (n * 31 + k * 7) as u8))).collect();
        let sites = all.iter().zip(&bytes).map(|(s, (_, b))| Site { name: s.name, rva: s.rva, hash: fnv(b) }).collect();
        (bytes, sites)
    }

    fn reader(bytes: &[(usize, [u8; SITE_LEN])]) -> impl Fn(usize, &mut [u8]) -> bool + '_ {
        move |at, into| match bytes.iter().find(|(a, _)| *a == at) {
            Some((_, b)) if into.len() == SITE_LEN => {
                into.copy_from_slice(b);
                true
            }
            _ => false,
        }
    }

    #[test]
    fn a_site_is_there_only_with_its_own_bytes() {
        let (mut bytes, sites) = image();
        for s in &sites {
            assert!(site_is_there(&reader(&bytes), BASE, s), "{}", s.name);
        }
        // One byte of another build: that site is gone, the others stay.
        bytes[0].1[3] ^= 0x40;
        assert!(!site_is_there(&reader(&bytes), BASE, &sites[0]));
        assert!(site_is_there(&reader(&bytes), BASE, &sites[1]));
        // Memory that is not there is no site, at any base.
        assert!(!site_is_there(&reader(&bytes), BASE + 0x1000, &sites[1]));
        assert!(!site_is_there(&|_, _| false, BASE, &sites[1]));
    }

    #[test]
    fn the_real_hashes_are_not_those_of_another_image() {
        // The catalogue's own hashes against bytes that are not the title's: every mod is off.
        let (bytes, _) = image();
        assert!(checked(&reader(&bytes), BASE).iter().all(|ok| !ok));
        assert!(checked(&|_, into: &mut [u8]| {
            into.fill(0);
            true
        }, BASE)
        .iter()
        .all(|ok| !ok));
    }

    #[test]
    fn every_mod_has_its_needs_and_its_texts() {
        let mut keys = std::collections::HashSet::new();
        for m in MODS {
            assert!(keys.insert(m.key), "{} twice", m.key);
            assert!(!m.needs.is_empty(), "{} needs nothing", m.key);
            for s in m.needs {
                assert!(s.rva != 0 && s.hash != 0, "{} of {}", s.name, m.key);
            }
            for part in ["label", "about"] {
                let key = format!("mods.{}.{part}", m.key);
                assert!(larp_core::i18n::lookup(&key).is_some(), "{key} has no text");
            }
        }
        // The same place is the same function everywhere.
        let all: Vec<&Site> = MODS.iter().flat_map(|m| m.needs).collect();
        for a in &all {
            for b in &all {
                assert!(a.rva != b.rva || (a.name == b.name && a.hash == b.hash), "{} and {}", a.name, b.name);
            }
        }
    }

    #[test]
    fn a_mod_is_pressed_only_when_ready() {
        let fresh = |there: Option<Vec<bool>>| Mods { there, on: vec![false; MODS.len()], orders: Vec::new() };
        let switch = MODS.iter().position(|m| m.kind == Kind::Switch).unwrap();
        let once = MODS.iter().position(|m| m.kind == Kind::Once).unwrap();
        // LARP_MODS=0, no title, another build, nothing to carry it out: refused, and nothing changes.
        let mut m = fresh(Some(vec![true; MODS.len()]));
        assert_eq!(press_in(&mut m, switch, false, true), Err(State::Off));
        assert_eq!(press_in(&mut m, switch, true, false), Err(State::Waiting));
        let mut none = fresh(None);
        assert_eq!(press_in(&mut none, switch, true, true), Err(State::NoTitle));
        let mut other = fresh(Some(vec![false; MODS.len()]));
        assert_eq!(press_in(&mut other, once, true, true), Err(State::OtherBuild));
        assert!(m.orders.is_empty() && !m.on[switch] && other.orders.is_empty());
        // Ready: a switch goes on and off, a deed is asked for each time.
        assert_eq!(press_in(&mut m, switch, true, true), Ok(Order::Set(switch, true)));
        assert!(m.on[switch]);
        assert_eq!(press_in(&mut m, once, true, true), Ok(Order::Do(once)));
        assert!(!m.on[once]);
        assert_eq!(press_in(&mut m, switch, true, true), Ok(Order::Set(switch, false)));
        assert_eq!(m.orders, [Order::Set(switch, true), Order::Do(once), Order::Set(switch, false)]);
        // All off: one order for each switch that was on.
        assert_eq!(press_in(&mut m, switch, true, true), Ok(Order::Set(switch, true)));
        m.orders.clear();
        assert_eq!(all_off_in(&mut m), 1);
        assert_eq!(m.orders, [Order::Set(switch, false)]);
        assert!(m.on.iter().all(|on| !on));
        // A mod that is not there.
        assert_eq!(press_in(&mut m, MODS.len(), true, true), Err(State::Off));
        // An order that could not be carried out: the switch is as before it.
        assert_eq!(press_in(&mut m, switch, true, true), Ok(Order::Set(switch, true)));
        undo_in(&mut m, &[Order::Set(switch, true), Order::Do(once), Order::Set(MODS.len(), true)]);
        assert!(!m.on[switch]);
    }

    #[test]
    fn the_switch_of_all_is_off_only_when_said() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("yes")] {
            assert!(enabled_of(on), "{on:?}");
        }
        for off in [Some("0"), Some(" 0 "), Some("off"), Some("false"), Some("no")] {
            assert!(!enabled_of(off), "{off:?}");
        }
    }
}
