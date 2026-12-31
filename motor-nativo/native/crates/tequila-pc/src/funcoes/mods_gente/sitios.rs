//! The places of build 1.0.2.1 the people's and the vehicles' mods use, and how the title's memory is read.
//!
//! From the FAVELA engine's `larp-hle` (`mods.rs`, `mods_engine.rs`, GPL-3.0-or-later): each function is known by its first [`SITE_LEN`] bytes
//! and is not called where they differ. The vehicle factory's places and layouts are ReVIctory's and XTrainerVI's (GPL-3.0-or-later); the script
//! functions' addresses and hashes are of ScriptHook VI's NativeDB (CC BY 4.0).

use std::sync::atomic::{AtomicU8, Ordering};

use crate::scripthook::{self, Native};

const SITE_LEN: usize = 16;

/// A function of the title: its place and the FNV-1a (64 bits) of its first [`SITE_LEN`] bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Site {
    pub(super) name: &'static str,
    pub(super) rva: usize,
    pub(super) hash: u64,
}

const fn site(name: &'static str, rva: usize, hash: u64) -> Site {
    Site { name, rva, hash }
}

pub(super) const VEHICLE_DELETE: Site = site("Vehicle_DeleteDeferred", 0x009E_A7E0, 0xac3b_5153_162e_7648);
pub(super) const ENTITY_SCRIPT_OWNER: Site = site("Entity_GetScriptOwner", 0x00B8_2E60, 0x428b_3ff8_cd47_97a8);
pub(super) const VEHICLE_NONRANDOM_OCCUPANT: Site = site("Vehicle_HasNonRandomOccupant", 0x002F_AE00, 0x223c_ed7c_3910_fef4);
pub(super) const MODEL_LOOKUP: Site = site("Model_Lookup", 0x000B_F810, 0xca2f_8cf8_0316_df3f);
pub(super) const MODEL_REQUEST: Site = site("Model_RequestBlocking", 0x03B2_5440, 0x018a_a682_1dce_d86e);
pub(super) const MODEL_LOADED: Site = site("ModelRequest_Loaded", 0x051E_7FF0, 0xeb58_01c6_687b_7170);
pub(super) const MODEL_RELEASE: Site = site("ModelRequest_Release", 0x052D_56F0, 0x4c56_9e0a_fd77_3627);
pub(super) const VEH_PARAMS_CTOR: Site = site("VehicleParams_Ctor", 0x0528_5AB0, 0x8f94_f362_1f12_8d96);
pub(super) const VEH_FACTORY_QUEUE: Site = site("VehicleFactory_Queue", 0x0079_20B0, 0xf525_8471_bbc9_c6a7);
pub(super) const VEH_PARAMS_SUB_DTOR: Site = site("VehicleParams_SubDtor", 0x0528_58D0, 0x65f2_cfa5_db06_1e5f);
pub(super) const VEH_PARAMS_RELEASE: Site = site("VehicleParams_Release", 0x0522_4170, 0x09bd_d9c6_4ace_e367);
pub(super) const GROUND_Z: Site = site("World_GroundZ", 0x00FD_BA70, 0x927b_4f4c_a7e8_375d);
pub(super) const COPY_U32: Site = site("Closure_CopyU32", 0x013B_41F0, 0x8eb4_9ff4_e214_6cd7);
pub(super) const NOTHING: Site = site("Closure_Nothing", 0x0000_4380, 0x8eec_b4fe_296a_b9aa);
pub(super) const PED_COMPONENT_51: Site = site("Ped_Component51", 0x04DA_6540, 0x8781_8dd3_7d68_036b);
pub(super) const PHYSICS_COMPONENT: Site = site("Entity_Physics", 0x050B_B780, 0xa7ab_732b_5eba_130d);
pub(super) const PHYSICS_SET_VELOCITY: Site = site("Physics_SetVelocity", 0x001E_3B80, 0x8d49_0231_2059_2332);
/// `(person, level, 1, 1, 1)`.
pub(super) const SET_WANTED: Site = site("Ped_SetWantedLevel", 0x0236_7480, 0x1127_5499_30d7_0a75);

/// What making a vehicle calls.
pub(super) const DA_FABRICA: [&Site; 12] = [
    &MODEL_LOOKUP,
    &MODEL_REQUEST,
    &MODEL_LOADED,
    &MODEL_RELEASE,
    &VEH_PARAMS_CTOR,
    &VEH_FACTORY_QUEUE,
    &VEH_PARAMS_SUB_DTOR,
    &VEH_PARAMS_RELEASE,
    &GROUND_Z,
    &COPY_U32,
    &NOTHING,
    &ENTITY_SCRIPT_OWNER,
];
/// What taking a vehicle away calls.
pub(super) const DE_TIRAR: [&Site; 3] = [&VEHICLE_DELETE, &VEHICLE_NONRANDOM_OCCUPANT, &ENTITY_SCRIPT_OWNER];

/// The local player's person and the vehicle it is in.
const PLAYER: usize = 0x0AB5_6E38;
const PLAYER_VEHICLE: usize = 0x0AB7_60C8;
/// The pool of vehicles: how many it has room for and how many it has.
const VEHICLE_POOL: usize = 0x0ABB_E8C8;
const POOL_CAPACITY: usize = 0x0C;
const POOL_USED: usize = 0x10;
const SPARE_VEHICLES: u64 = 4;

/// An entity: what it is, its axes (right, forward, up; four floats each), its place and its cell, who it belongs to, its number.
const ENTITY_KIND: usize = 0x30;
const KIND_IS_VEHICLE: u64 = 2;
pub(super) const AXES: usize = 0x40;
pub(super) const FORWARD: usize = 0x50;
const ENTITY_POSITION: usize = 0x70;
const POSITION_CELL: f32 = 32.0;
pub(super) const ENTITY_ID: usize = 0x9C;
pub(super) const ENTITY_FLAGS: usize = 0xE8;

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// `into.len()` bytes at `at` of this process; false (a bad address only fails) where they are not readable.
pub(super) fn here(at: usize, into: &mut [u8]) -> bool {
    if at < 0x1_0000 {
        return false;
    }
    let mut got = 0usize;
    // SAFETY: a read of our own process into a buffer of that length.
    let ok = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            at as *const _,
            into.as_mut_ptr().cast(),
            into.len(),
            &mut got,
        )
    };
    ok != 0 && got == into.len()
}

/// Whether `site` is in the image at `base` as build 1.0.2.1 has it.
pub(super) fn there(base: usize, site: &Site) -> bool {
    let mut code = [0u8; SITE_LEN];
    here(base + site.rva, &mut code) && fnv(&code) == site.hash
}

/// [`there`] for each of `sites`; the first that is not is said on the log.
pub(super) fn all_there(base: usize, sites: &[&Site]) -> bool {
    base != 0
        && sites.iter().all(|s| {
            let ok = there(base, s);
            if !ok {
                tracing::warn!("mods: {} is not where build 1.0.2.1 has it: what needs it is not done", s.name);
            }
            ok
        })
}

/// The function at `site`, as an `F`.
///
/// # Safety
/// `F` is a function pointer type of what `site` is, and [`there`] said it is there.
pub(super) unsafe fn at<F: Copy>(base: usize, site: &Site) -> F {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    // SAFETY: a function pointer type of the size of an address, by the caller.
    unsafe { std::mem::transmute_copy(&(base + site.rva)) }
}

pub(super) fn peek<const N: usize>(at: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    here(at, &mut b[..N]).then(|| u64::from_le_bytes(b))
}

pub(super) fn plausible(p: usize) -> bool {
    (0x1_0000..0x7FFF_FFFF_0000).contains(&p)
}

fn pointer(address: usize) -> Option<usize> {
    peek::<8>(address).map(|p| p as usize).filter(|&p| plausible(p))
}

pub(super) fn float(address: usize) -> Option<f32> {
    peek::<4>(address).map(|bits| f32::from_bits(bits as u32))
}

/// An entity and the number it has: the same address with another number is another entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Coisa {
    pub(super) onde: usize,
    pub(super) id: u32,
}

impl Coisa {
    pub(super) fn de(onde: usize) -> Option<Self> {
        Some(Self { onde, id: peek::<4>(onde + ENTITY_ID)? as u32 })
    }

    pub(super) fn ainda(&self) -> bool {
        peek::<4>(self.onde + ENTITY_ID) == Some(u64::from(self.id))
    }

    pub(super) fn ainda_veiculo(&self) -> bool {
        self.ainda() && peek::<1>(self.onde + ENTITY_KIND) == Some(KIND_IS_VEHICLE)
    }
}

/// The local player's person, if there is one.
pub(super) fn jogador(base: usize) -> Option<Coisa> {
    pointer(base + PLAYER).and_then(Coisa::de)
}

/// The vehicle the player is in; none on foot.
pub(super) fn carro(base: usize) -> Option<Coisa> {
    pointer(base + PLAYER_VEHICLE).and_then(Coisa::de).filter(Coisa::ainda_veiculo)
}

/// Whether the player is on foot, by the title's own word (not readable: no).
pub(super) fn a_pe(base: usize) -> bool {
    peek::<8>(base + PLAYER_VEHICLE) == Some(0)
}

/// Whether the pool of vehicles has room for one more, with some to spare.
pub(super) fn cabe_veiculo(base: usize) -> bool {
    pointer(base + VEHICLE_POOL)
        .and_then(|pool| peek::<4>(pool + POOL_CAPACITY).zip(peek::<4>(pool + POOL_USED)))
        .is_some_and(|(capacity, used)| capacity > used + SPARE_VEHICLES)
}

/// Where in the world the entity at `entity` is.
pub(super) fn lugar(entity: usize) -> Option<[f32; 3]> {
    let mut b = [0u8; 16];
    if !here(entity + ENTITY_POSITION, &mut b) {
        return None;
    }
    let within = |o: usize| f32::from_le_bytes(std::array::from_fn(|k| b[o + k]));
    let cell = |o: usize| f32::from(i16::from_le_bytes([b[o], b[o + 1]]));
    let place = [within(0) + POSITION_CELL * cell(12), within(4) + POSITION_CELL * cell(14), within(8)];
    place.iter().all(|c| c.is_finite()).then_some(place)
}

/// `(x, y)` at length one; straight ahead where it has no length to speak of.
pub(super) fn unit(x: f32, y: f32) -> (f32, f32) {
    let length = (x * x + y * y).sqrt();
    if length.is_finite() && length > 0.01 { (x / length, y / length) } else { (0.0, 1.0) }
}

/// The way the entity faces, flat.
pub(super) fn frente(entity: usize) -> Option<(f32, f32)> {
    Some(unit(float(entity + FORWARD)?, float(entity + FORWARD + 4)?))
}

/// The heading (radians) of a way facing (`fx`, `fy`), as the title takes it.
pub(super) fn heading_of(fx: f32, fy: f32) -> f32 {
    let heading = (-fx).atan2(fy);
    if heading.is_finite() { heading } else { 0.0 }
}

/// A vector as the script functions take it: x and y in one cell, z in the next.
pub(super) fn vector_cells([x, y, z]: [f32; 3]) -> [u64; 2] {
    [u64::from(x.to_bits()) | u64::from(y.to_bits()) << 32, u64::from(z.to_bits())]
}

pub(super) fn f(v: f32) -> u64 {
    u64::from(v.to_bits())
}

// ---------------------------------------------------------------- the title's script functions

const fn n(name: &'static str, rva: usize, hash: u64) -> (&'static str, Native) {
    (name, Native { rva, hash })
}

const NATIVES: &[(&str, Native)] = &[
    n("PLAYER_PED_ID", 0x450_4480, 0x6471_F11F_F69D_8A77),
    n("GET_PLAYER_INDEX", 0x450_1320, 0x26A8_372B_B81C_7A4F),
    n("IS_MODEL_VALID", 0x445_F9B0, 0xF848_F103_C6D3_7271),
    n("REQUEST_MODEL", 0x446_1060, 0x9DB9_03CF_05D7_01C5),
    n("HAS_MODEL_LOADED", 0x446_95E0, 0x622A_2E49_ED7C_4747),
    n("SET_MODEL_AS_NO_LONGER_NEEDED", 0x446_0770, 0xD742_B065_B526_9106),
    n("SET_ENTITY_VISIBLE", 0x3C1_4F80, 0x37B2_7ED0_E86B_4B03),
    n("SET_ENTITY_COLLISION", 0x3C1_34D0, 0xF6BA_C473_0990_7DF6),
    n("SET_ENTITY_INVINCIBLE", 0x3C1_4370, 0x3BD9_0347_5A3C_78C9),
    n("SET_ENTITY_COORDS", 0x3C1_3760, 0xF9F5_FD94_F97B_C258),
    n("SET_ENTITY_AS_MISSION_ENTITY", 0x3C1_2F00, 0xF7D1_A791_23E6_3D77),
    n("FREEZE_ENTITY_POSITION", 0x3C0_8A00, 0x294E_68AB_8261_0485),
    n("DOES_ENTITY_EXIST", 0x3C0_7510, 0xD1F0_E988_2BD4_2914),
    n("SET_PED_AS_NO_LONGER_NEEDED", 0x3C1_2F70, 0xC9AB_631C_DA6A_22BD),
    n("DELETE_PED", 0x4BC_9280, 0x066C_9A3A_33F1_0EBF),
    n("IS_PED_DEAD_OR_DYING", 0x4BD_0030, 0x7736_AFC7_CCE8_2124),
    n("_SET_PED_RAGDOLL_BONE_SCALE", 0x4BD_A4E0, 0x703C_39E5_3E85_6B33),
    n("CHANGE_PLAYER_TO_PED", 0x44F_CEA0, 0x0AB7_68C9_0340_657C),
    n("IS_PLAYER_SWITCH_IN_PROGRESS", 0x445_FE00, 0xAD68_86E2_12DF_34E0),
    n("CHARACTER_IS_SWITCHING", 0x3E8_6CF0, 0xDDDB_538E_4C47_4272),
    n("IS_SCREEN_FADED_OUT", 0x3CD_4910, 0x20D0_07B8_0AB8_D37F),
    n("QUERY_PERSCHAR_INDEX_FROM_HASH", 0x4BD_3B00, 0xCFF4_391A_EED2_20A9),
    n("GET_PERSCHAR_PED_INDEX", 0x4BC_E040, 0x9351_E011_CE38_F58E),
    n("GET_PLAYERS_LAST_VEHICLE", 0x450_1530, 0xF4F4_E615_D069_188D),
    n("SET_PED_INTO_VEHICLE", 0x4BF_8EA0, 0x61E3_F9C2_08A4_F29D),
    n("SET_VEHICLE_GRAVITY", 0x4A9_34E0, 0x588A_DBCC_60B3_3179),
    n("MODIFY_VEHICLE_TOP_SPEED", 0x4A8_BE20, 0x8B35_3295_CA52_6C73),
    n("SET_MAX_WANTED_LEVEL", 0x3E9_0B70, 0x11DC_91E6_D75B_42D3),
    n("GET_MAX_WANTED_LEVEL", 0x3E8_6760, 0x1D48_67B5_2FB3_052E),
    n("GET_PLAYER_WANTED_LEVEL", 0x3E8_85A0, 0xF674_0262_543A_CD06),
    n("SET_WANTED_LEVEL_FOR_PED", 0x3E9_1DB0, 0x88C9_7E5E_37D8_2C5F),
    n("_SET_AI_PLAYER_DEFENSE_MODIFIER_AGAINST_AI", 0x450_5F10, 0x6C50_D96D_6EBF_8E00),
];

/// What became of each of [`NATIVES`]: 0 not looked at yet, 1 where 1.0.2.1 has it, 2 not.
static ACHADAS: [AtomicU8; NATIVES.len()] = [const { AtomicU8::new(0) }; NATIVES.len()];

fn achada(name: &str) -> Option<Native> {
    let i = NATIVES.iter().position(|(n, _)| *n == name)?;
    let native = NATIVES[i].1;
    if ACHADAS[i].load(Ordering::Relaxed) == 0 {
        let ok = scripthook::check(&[native]);
        ACHADAS[i].store(if ok { 1 } else { 2 }, Ordering::Relaxed);
        if !ok {
            tracing::warn!("mods: script function {name} is not where build 1.0.2.1 has it: what needs it is not done");
        }
    }
    (ACHADAS[i].load(Ordering::Relaxed) == 1).then_some(native)
}

/// Whether every one of `names` can be called.
pub(super) fn tem(names: &[&str]) -> bool {
    names.iter().all(|n| achada(n).is_some())
}

/// Script function `name` with `args` (in cells): what it gives back.
///
/// # Safety
/// On the title's script thread (a turn after its update, or a job of the executor); `args` are what the function takes.
pub(super) unsafe fn chama(name: &str, args: &[u64]) -> Result<[u64; 4], &'static str> {
    let native = achada(name).ok_or("mods.result.not_matched")?;
    // SAFETY: as the caller says; found by its own hash.
    Ok(unsafe { scripthook::call(native, args) })
}

/// [`chama`] on the entity `e`, whose two cells come first.
///
/// # Safety
/// As [`chama`].
pub(super) unsafe fn chama_em(name: &str, e: [u64; 2], rest: &[u64]) -> Result<[u64; 4], &'static str> {
    let mut args = Vec::with_capacity(2 + rest.len());
    args.extend(e);
    args.extend(rest);
    // SAFETY: as the caller says.
    unsafe { chama(name, &args) }
}

/// Whether script function `name` answers yes.
///
/// # Safety
/// As [`chama`].
pub(super) unsafe fn sim(name: &str, args: &[u64]) -> bool {
    // SAFETY: as the caller says.
    unsafe { chama(name, args) }.is_ok_and(|r| r[0] as u8 != 0)
}

/// The player's person as the script functions take it.
///
/// # Safety
/// As [`chama`].
pub(super) unsafe fn eu() -> Result<[u64; 2], &'static str> {
    // SAFETY: as the caller says; it takes nothing.
    let r = unsafe { chama("PLAYER_PED_ID", &[]) }?;
    if r[0] == 0 { Err("mods.result.no_player") } else { Ok([r[0], r[1]]) }
}

/// The vehicle the player is in, as the script functions take it.
///
/// # Safety
/// As [`chama`].
pub(super) unsafe fn meu_carro(base: usize) -> Result<(Coisa, [u64; 2]), &'static str> {
    let c = carro(base).ok_or("mods.result.no_vehicle")?;
    // SAFETY: as the caller says; it takes nothing.
    let r = unsafe { chama("GET_PLAYERS_LAST_VEHICLE", &[]) }?;
    if r[0] == 0 { Err("mods.result.no_vehicle") } else { Ok((c, [r[0], r[1]])) }
}

/// The player's number, as the functions of players take it.
///
/// # Safety
/// As [`chama`].
pub(super) unsafe fn numero() -> Result<u64, &'static str> {
    // SAFETY: as the caller says; it takes nothing.
    Ok(unsafe { chama("GET_PLAYER_INDEX", &[]) }?[0] & 0xFFFF_FFFF)
}

/// What became of job `name` of the executor, for the menu.
pub(super) fn report(name: &str, done: bool, why: &str) {
    tracing::info!("mods: {name}: {}: {why}", if done { "done" } else { "not done" });
    if !done {
        super::diz("mods.result.script");
    }
}

#[cfg(test)]
pub(super) fn todos_os_sitios() -> Vec<&'static Site> {
    use super::executor as x;
    let mut todos: Vec<&'static Site> = DA_FABRICA.to_vec();
    todos.extend(DE_TIRAR);
    todos.extend([&PED_COMPONENT_51, &PHYSICS_COMPONENT, &PHYSICS_SET_VELOCITY, &SET_WANTED]);
    todos.extend([&x::SCRIPT_CALL, &x::PROGRAM_LINK, &x::PIN, &x::UNPIN, &x::HEAP_ENTER, &x::HEAP_LEAVE, &x::OWNER]);
    todos
}

#[cfg(test)]
pub(super) fn todas_as_natives() -> impl Iterator<Item = Native> {
    NATIVES.iter().map(|(_, n)| *n)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn a_place_adds_its_cell_and_a_bad_address_only_fails() {
        let mut entity = vec![0u8; 0x100];
        entity[0x70..0x74].copy_from_slice(&1.5f32.to_le_bytes());
        entity[0x74..0x78].copy_from_slice(&2.0f32.to_le_bytes());
        entity[0x78..0x7C].copy_from_slice(&9.0f32.to_le_bytes());
        entity[0x7C..0x7E].copy_from_slice(&(-2i16).to_le_bytes());
        entity[0x7E..0x80].copy_from_slice(&3i16.to_le_bytes());
        assert_eq!(lugar(entity.as_ptr() as usize), Some([1.5 - 64.0, 2.0 + 96.0, 9.0]));
        assert_eq!(lugar(0x1_2345), None);
        assert_eq!(peek::<4>(8), None);
    }

    #[test]
    fn an_entity_with_another_number_is_another() {
        let mut entity = vec![0u8; 0x100];
        entity[0x9C] = 7;
        entity[0x30] = 2;
        let c = Coisa::de(entity.as_ptr() as usize).unwrap();
        assert!(c.ainda_veiculo());
        entity[0x9C] = 8;
        assert!(!c.ainda_veiculo() && !c.ainda());
        assert_eq!(entity[0x9C], 8);
    }

    #[test]
    fn a_native_is_named_once() {
        for (i, (name, native)) in NATIVES.iter().enumerate() {
            assert!(NATIVES[i + 1..].iter().all(|(n, m)| n != name && m.rva != native.rva && m.hash != native.hash), "{name}");
        }
    }
}
