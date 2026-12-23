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

    // The weather (XTrainerVI `xtvi-layout/src/game.rs`, ReVIctory
    // `title_cheats.rs`; both GPL-3.0-or-later: the places and what each is for).
    pub const WEATHER_INDEX: Site = site("Weather_Index", 0x01CD_5210, 0x232b_cc33_f19c_c154);
    pub const WEATHER_RESET_FORCED: Site = site("Weather_ResetForced", 0x0237_0E20, 0x35f3_24f5_e709_0c50);
    pub const WEATHER_SET_NOW_PERSIST: Site = site("Weather_SetNowPersist", 0x0237_1E60, 0x042f_02de_d94e_6c94);
    pub const WEATHER_CLEAR_PERSIST: Site = site("Weather_ClearPersist", 0x0237_0E70, 0x6ca2_4764_251b_da30);

    // Script commands (XTrainerVI, GPL-3.0-or-later). The first 16 bytes of a
    // command's handler are a prologue many commands share (three of these
    // hash alike): what tells a command from another is the place in it where
    // it loads its own 64-bit name, the `_ID` site. A mod needs both.
    pub const CMD_SET_TRAFFIC: Site = site("SET_RANDOM_VEHICLE_DENSITY", 0x04A8_E170, 0x53d1_4073_d4fb_b7e7);
    pub const CMD_SET_TRAFFIC_ID: Site = site("SET_RANDOM_VEHICLE_DENSITY_ID", 0x04A8_E1AB, 0x3892_7d8f_9136_a15f);
    pub const CMD_SET_PARKED: Site = site("SET_PARKED_VEHICLE_DENSITY", 0x04A9_0870, 0x53d1_4073_d4fb_b7e7);
    pub const CMD_SET_PARKED_ID: Site = site("SET_PARKED_VEHICLE_DENSITY_ID", 0x04A9_08AB, 0x317c_1c29_781a_f249);
    pub const CMD_RESET_TRAFFIC: Site = site("RESET_RANDOM_VEHICLE_DENSITY", 0x04A7_F920, 0x45c0_6926_6507_0fb8);
    pub const CMD_RESET_TRAFFIC_ID: Site = site("RESET_RANDOM_VEHICLE_DENSITY_ID", 0x04A7_F94F, 0xe222_312b_0431_d58a);
    pub const CMD_RESET_PARKED: Site = site("RESET_PARKED_VEHICLE_DENSITY", 0x04A7_FB90, 0x43d6_8b26_6366_728e);
    pub const CMD_RESET_PARKED_ID: Site = site("RESET_PARKED_VEHICLE_DENSITY_ID", 0x04A7_FBBF, 0x5a47_4441_f38c_35d6);

    // Clearing the area (XTrainerVI, GPL-3.0-or-later). The last two are not
    // called: each reads the global of a pool (of persons, of vehicles), and
    // so says that global is where build 1.0.2.1 has it.
    pub const VEHICLE_DELETE: Site = site("Vehicle_DeleteDeferred", 0x009E_A7E0, 0xac3b_5153_162e_7648);
    pub const PED_DELETE: Site = site("Ped_DeleteDeferred", 0x0124_D700, 0x8998_127c_7b7a_a483);
    pub const PED_CAN_BE_DELETED: Site = site("Ped_CanBeDeletedFlags", 0x004C_8910, 0xa377_9c6c_7dc0_2efe);
    pub const ENTITY_SCRIPT_OWNER: Site = site("Entity_GetScriptOwner", 0x00B8_2E60, 0x428b_3ff8_cd47_97a8);
    pub const VEHICLE_NONRANDOM_OCCUPANT: Site = site("Vehicle_HasNonRandomOccupant", 0x002F_AE00, 0x223c_ed7c_3910_fef4);
    pub const PED_FROM_ID: Site = site("PedFromEntityId", 0x0082_65C0, 0x16b8_ab2f_779e_bc69);
    pub const VEHICLE_FROM_ID: Site = site("VehicleFromEntityId", 0x00BC_0170, 0x18bd_ef8d_87a7_4f51);

    // A vehicle from the title's own factory (ReVIctory `title_cheats.rs`,
    // `spawn_vehicle_by_hash`; XTrainerVI for the model's request; both
    // GPL-3.0-or-later).
    pub const MODEL_LOOKUP: Site = site("GetArchetypeFromHashKey", 0x000B_F810, 0xca2f_8cf8_0316_df3f);
    pub const MODEL_REQUEST_BLOCKING: Site = site("ModelRequest_Blocking", 0x03B2_5440, 0x018a_a682_1dce_d86e);
    pub const MODEL_REQUEST_LOADED: Site = site("ModelRequest_Loaded", 0x051E_7FF0, 0xeb58_01c6_687b_7170);
    pub const MODEL_REQUEST_RELEASE: Site = site("ModelRequest_Release", 0x052D_56F0, 0x4c56_9e0a_fd77_3627);
    pub const VEH_PARAMS_CTOR: Site = site("VehicleParams_Ctor", 0x0528_5AB0, 0x8f94_f362_1f12_8d96);
    pub const VEH_FACTORY_QUEUE: Site = site("VehicleFactory_Queue", 0x0079_20B0, 0xf525_8471_bbc9_c6a7);
    pub const VEH_PARAMS_SUB_DTOR: Site = site("VehicleParams_SubDtor", 0x0528_58D0, 0x65f2_cfa5_db06_1e5f);
    pub const VEH_PARAMS_RELEASE: Site = site("VehicleParams_Release", 0x0522_4170, 0x09bd_d9c6_4ace_e367);
    pub const GROUND_Z_XY: Site = site("GroundZ_XY", 0x00FD_BA70, 0x927b_4f4c_a7e8_375d);
    pub const PLAYER_WORLD_POS: Site = site("Player_WorldPos", 0x04F9_3C60, 0xa820_4b8b_b8c4_bfa3);

    // Weapons (XTrainerVI `add_weapon_item`, ReVIctory `give_weapon`; both
    // GPL-3.0-or-later). `Inv_AddWeapon` begins as `SetWanted` does (the
    // same hash): the hash says the build, not which function.
    pub const INV_ADD_WEAPON: Site = site("Inv_AddWeapon", 0x02EE_4C60, 0x1127_5499_30d7_0a75);
    pub const WEAPON_INFO_FIND: Site = site("WeaponInfo_Find", 0x0008_1790, 0x25e7_541a_a93d_da97);
    pub const INV_CAN_ADD_WEAPON: Site = site("Inv_CanAddWeapon", 0x02EC_72C0, 0x0eed_3eed_2146_cfc1);
    pub const ITEMDEF_FIND: Site = site("ItemDef_Find", 0x00B1_ED80, 0x0d72_d711_b5e1_ac31);

    // To the map's waypoint (XTrainerVI `teleport_to_waypoint`, ReVIctory;
    // both GPL-3.0-or-later). `Waypoint_GetMgr` is not called: it reads the
    // waypoints' global, and so says where that is.
    pub const WAYPOINT_MGR_READ: Site = site("Waypoint_GetMgr", 0x00D8_A760, 0xd8ed_d532_9653_69b3);
    pub const HEIGHTMAP_HEIGHT: Site = site("HeightMap_GetHeight", 0x04E7_8810, 0xab54_1d7d_acbd_95c8);
    pub const GROUND_Z_PROBE: Site = site("GetGroundZAndNormal", 0x019A_FE80, 0x8d60_9e71_6635_e8a0);
    pub const COLLISION_REQUEST_AT: Site = site("RequestCollisionAt", 0x0446_BD00, 0xd8ab_066a_037e_0ce2);
    pub const ENTITY_SET_POSITION: Site = site("Entity_SetPosition", 0x052A_E150, 0xfbcc_3e99_239a_ff6f);

    // Skipping a cutscene (XTrainerVI `skip_cutscenes`, GPL-3.0-or-later).
    // The two `_Read` are not called (they are the middle of a function):
    // they read the scenes' global and its lock's, and so say where those are.
    pub const ANIM_SCENE_CAN_SKIP: Site = site("AnimScene_CanSkipById", 0x0316_0340, 0x3a01_b59f_7e28_5260);
    pub const ANIM_SCENE_SKIP: Site = site("AnimScene_TriggerSkipById", 0x0316_02A0, 0x0874_5dfd_5737_1b3e);
    pub const READ_LOCK_ENTER: Site = site("ReadLock_Enter", 0x0034_7FD0, 0xdd38_f6b2_87d8_e7b2);
    pub const READ_LOCK_LEAVE: Site = site("ReadLock_Leave", 0x002C_59F0, 0xffec_bc99_1aeb_6df8);
    pub const ANIM_SCENE_MGR_READ: Site = site("AnimSceneMgr_Read", 0x0315_6012, 0x3468_1096_d60d_470d);
    pub const ANIM_SCENE_MGR_LOCK_READ: Site = site("AnimSceneMgrLock_Read", 0x0315_6001, 0x6a12_56b7_3504_62c0);

    // Vehicles (XTrainerVI `xtvi-layout/src/game.rs` and ReVIctory
    // `title_cheats.rs`, GPL-3.0-or-later: each place is in both, and their
    // first bytes in XTrainerVI are the user's copy's). Read on 2026-12-10.
    /// The vehicles' own `SetPosition` (with who is in it): teleport in a vehicle.
    pub const VEHICLE_SET_POSITION: Site = site("CVehicle_SetPosition", 0x01A5_7430, 0x682e_68f7_1747_c14e);
    /// A health component, made where the entity has none (vehicles get one
    /// at their first damage); and the one it has, looked up only.
    pub const HEALTH_COMPONENT_CREATE: Site = site("GetOrCreateHealthComponent", 0x01A6_1C00, 0x15b0_2447_f237_53dc);
    pub const HEALTH_COMPONENT: Site = site("HealthComponent", 0x0504_9640, 0x437b_1c60_995c_3285);
    pub const PHYSICS_COMPONENT: Site = site("PhysicsComponent", 0x050B_B780, 0xa7ab_732b_5eba_130d);
    pub const PHYSICS_SET_VELOCITY: Site = site("PhysComp_SetVelocity", 0x001E_3B80, 0x8d49_0231_2059_2332);
    pub const CVEHICLE_SET_HEADING: Site = site("CVehicle_SetHeading", 0x05CA_E750, 0xa1d8_da38_1356_c46d);
    pub const VEHICLE_PLACE_ON_GROUND: Site = site("Vehicle_PlaceOnGroundProperly", 0x01CC_8570, 0x901c_9d82_19cd_ab7d);
}

/// What a mod is: held on until switched off, done once when asked, or
/// done once with a value chosen first (left and right choose, A does it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Switch,
    Once,
    Pick,
}

/// The groups the tab shows the mods in, under the favourites ([`rows`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Player,
    Police,
    Vehicle,
    Spawn,
    Weapons,
    World,
    /// P5 (F10 input plan, M-M4/M-M10/M-M11): the weather, the camera and
    /// the enemies' damage, each its own group (pictures in the kit).
    Weather,
    Time,
    Camera,
    Difficulty,
    Places,
    /// The "extreme" tab's (FAVELA 2026-12-13): becoming someone else,
    /// the player's size, vehicles swapped, the rest.
    Character,
    Size,
    Cars,
    Fun,
    /// The small window of mods: its key, its side, the pad's buttons.
    Window,
}

/// The groups in the tabs' order: the mods' tab's, then the extreme tab's.
pub const GROUPS: [Group; 16] = [
    Group::Player,
    Group::Police,
    Group::Vehicle,
    Group::Spawn,
    Group::Weapons,
    Group::World,
    Group::Weather,
    Group::Time,
    Group::Camera,
    Group::Difficulty,
    Group::Places,
    Group::Character,
    Group::Size,
    Group::Cars,
    Group::Fun,
    Group::Window,
];

impl Group {
    /// Its name's key in the locales.
    pub fn key(self) -> &'static str {
        match self {
            Group::Player => "mods.group.player",
            Group::Police => "mods.group.police",
            Group::Vehicle => "mods.group.vehicle",
            Group::Spawn => "mods.group.spawn",
            Group::Weapons => "mods.group.weapons",
            Group::World => "mods.group.world",
            Group::Weather => "mods.group.weather",
            Group::Time => "mods.group.time",
            Group::Camera => "mods.group.camera",
            Group::Difficulty => "mods.group.difficulty",
            Group::Places => "mods.group.places",
            Group::Character => "mods.group.character",
            Group::Size => "mods.group.size",
            Group::Cars => "mods.group.cars",
            Group::Fun => "mods.group.fun",
            Group::Window => "mods.group.window",
        }
    }

    /// Whether the group is the extreme tab's (else the mods' tab's).
    pub fn extreme(self) -> bool {
        matches!(self, Group::Character | Group::Size | Group::Cars | Group::Fun | Group::Window)
    }
}

/// What a [`Kind::Pick`] mod chooses from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choices {
    None,
    /// Texts of the locales, by key.
    Texts(&'static [&'static str]),
    /// Texts shown as they are (numbers and signs).
    Plain(&'static [&'static str]),
    /// The numbers from the first to the second.
    Numbers(i32, i32),
    /// The classes of vehicles ([`crate::mods_vehicles::CLASSES`]).
    VehicleClasses,
    /// The vehicles of the class chosen on the mod named.
    VehicleModels(&'static str),
    /// The classes of persons and animals ([`crate::mods_peds::CLASSES`]).
    PedClasses,
    /// The persons and animals of the class chosen on the mod named.
    PedModels(&'static str),
}

impl Choices {
    /// Whether the mod only chooses (a class: A takes the next one).
    pub fn only_chooses(self) -> bool {
        matches!(self, Choices::VehicleClasses | Choices::PedClasses)
    }
}

/// A mod: its key in the locales (`mods.<key>.label`, `mods.<key>.about`),
/// its group, what it is, the functions it needs (by their place,
/// [`Site`]), the title's script commands it needs (by their name,
/// [`crate::natives`]: found by their own hash), and what it chooses from.
#[derive(Debug, Clone, Copy)]
pub struct Mod {
    pub key: &'static str,
    pub group: Group,
    pub kind: Kind,
    pub needs: &'static [Site],
    pub natives: &'static [&'static str],
    pub choices: Choices,
}

use sites::*;

/// A mod with neither script commands nor choices.
const fn plain(key: &'static str, group: Group, kind: Kind, needs: &'static [Site]) -> Mod {
    Mod { key, group, kind, needs, natives: &[], choices: Choices::None }
}

/// A mod of script commands only.
const fn by_natives(key: &'static str, group: Group, kind: Kind, natives: &'static [&'static str]) -> Mod {
    Mod { key, group, kind, needs: &[], natives, choices: Choices::None }
}

/// Jenkins' one-at-a-time hash of `name` in lower case: how the title
/// hashes a weather's name.
pub const fn joaat(name: &str) -> u32 {
    let b = name.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < b.len() {
        h = h.wrapping_add(b[i].to_ascii_lowercase() as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// The weathers by name, in the order the menu offers them: each name's
/// hash is what the title looks a weather up by (FAVELA, 2026-12-13: the
/// names are the scripts' own, as ScriptHook VI's table of script hashes
/// lists them; each matched the hash a weather has in build 1.0.2.1).
pub const WEATHERS: [(&str, u32); 15] = [
    ("sunny", joaat("sunny")),
    ("clear", joaat("clear")),
    ("clouds", joaat("clouds")),
    ("overcast", joaat("overcast")),
    ("overcastdark", joaat("overcastdark")),
    ("misty", joaat("misty")),
    ("fog", joaat("fog")),
    ("drizzle", joaat("drizzle")),
    ("shower", joaat("shower")),
    ("rain", joaat("rain")),
    ("thunder", joaat("thunder")),
    ("thunderstorm", joaat("thunderstorm")),
    ("hail", joaat("hail")),
    ("sandstorm", joaat("sandstorm")),
    ("hurricane", joaat("hurricane")),
];

/// The wet kinds of the title's own weather cycle, by the name the benchmark's
/// routes write after `estacao:` (`"clima": "estacao:shower"`). [`WEATHERS`]
/// are the base weathers, which rain by themselves; these are the season's,
/// what the free roam brings (`LARP_RAIN_FIX`, `apps/larp/src/rain.rs`).
pub const SEASON_WEATHERS: [(&str, u32); 9] = [
    ("estacao:rain", joaat("rain")),
    ("estacao:heavyrain", joaat("heavyrain")),
    ("estacao:shower", joaat("shower")),
    ("estacao:heavyshower", joaat("heavyshower")),
    ("estacao:drizzle", joaat("drizzle")),
    ("estacao:thunderstorm", joaat("thunderstorm")),
    ("estacao:tropicalstorm", joaat("tropicalstorm")),
    ("estacao:thunder", joaat("thunder")),
    ("estacao:thunderlightning", joaat("thunderlightning")),
];

/// The place of weather `name` as a route writes it: in [`WEATHERS`], or past
/// them in [`SEASON_WEATHERS`].
pub fn weather_place(name: &str) -> Option<usize> {
    WEATHERS.iter().chain(&SEASON_WEATHERS).position(|(n, _)| n.eq_ignore_ascii_case(name))
}

/// The name of the weather at `place` of [`weather_place`].
pub fn weather_name(place: usize) -> &'static str {
    WEATHERS.iter().chain(&SEASON_WEATHERS).nth(place).map_or("?", |w| w.0)
}

/// The weathers' names in the locales.
const WEATHER_TEXTS: &[&str] = &[
    "mods.weather.sunny",
    "mods.weather.clear",
    "mods.weather.clouds",
    "mods.weather.overcast",
    "mods.weather.overcastdark",
    "mods.weather.misty",
    "mods.weather.fog",
    "mods.weather.drizzle",
    "mods.weather.shower",
    "mods.weather.rain",
    "mods.weather.thunder",
    "mods.weather.thunderstorm",
    "mods.weather.hail",
    "mods.weather.sandstorm",
    "mods.weather.hurricane",
];

/// The game's speeds `game_speed` offers.
pub const SPEEDS: [f32; 4] = [1.0, 0.75, 0.5, 0.25];
/// How much more top speed `vehicle_power` offers, in percent.
pub const POWERS: [f32; 5] = [0.0, 25.0, 50.0, 100.0, 200.0];
/// The kinds of damage each protection takes away (the second argument of
/// `Ped_SetDamageMultiplier`).
pub const PROOF_KINDS: [(&str, i32); 4] = [("bullet_proof", 4), ("explosion_proof", 7), ("fire_proof", 8), ("fall_proof", 10)];
/// How many places `save_place` and `go_place` keep.
pub const PLACES: i32 = 5;

const WEATHER_SITES: &[Site] = &[WEATHER_INDEX, WEATHER_RESET_FORCED, WEATHER_SET_NOW_PERSIST, WEATHER_CLEAR_PERSIST];
const SPAWN_SITES: &[Site] = &[
    MODEL_LOOKUP,
    MODEL_REQUEST_BLOCKING,
    MODEL_REQUEST_LOADED,
    MODEL_REQUEST_RELEASE,
    VEH_PARAMS_CTOR,
    VEH_FACTORY_QUEUE,
    VEH_PARAMS_SUB_DTOR,
    VEH_PARAMS_RELEASE,
    GROUND_Z_XY,
    PLAYER_WORLD_POS,
    VEHICLE_FROM_ID,
];
const TELEPORT_SITES: &[Site] = &[HEIGHTMAP_HEIGHT, GROUND_Z_PROBE, COLLISION_REQUEST_AT, ENTITY_SET_POSITION];
/// A vehicle made beside the player's, and the player's taken away.
const SWAP_SITES: &[Site] = &[
    MODEL_LOOKUP,
    MODEL_REQUEST_BLOCKING,
    MODEL_REQUEST_LOADED,
    MODEL_REQUEST_RELEASE,
    VEH_PARAMS_CTOR,
    VEH_FACTORY_QUEUE,
    VEH_PARAMS_SUB_DTOR,
    VEH_PARAMS_RELEASE,
    GROUND_Z_XY,
    PLAYER_WORLD_POS,
    VEHICLE_FROM_ID,
    VEHICLE_DELETE,
    ENTITY_SCRIPT_OWNER,
    // (B18: the old vehicle is taken away only with nobody in it but the
    // street's, as "clear the area" asks.)
    VEHICLE_NONRANDOM_OCCUPANT,
];

/// The mods: what the orders name by their place here ([`Order`]). The menu
/// shows them by [`rows`].
pub const MODS: &[Mod] = &[
    plain("heal", Group::Player, Kind::Once, &[PED_REVIVE_DOWNED, PED_SET_DOWNED, PED_SET_HEALTH, PED_GET_MAX_HEALTH, PED_DEATH_STATE]),
    plain("invincible", Group::Player, Kind::Switch, &[PED_SET_DAMAGE_MULTIPLIER, PED_COMPONENT_32]),
    plain("infinite_ammo", Group::Weapons, Kind::Switch, &[INV_SET_INFINITE_CLIP, INV_SET_INFINITE_AMMO, PED_COMPONENT_15, INVENTORY_GET]),
    plain("infinite_stamina", Group::Player, Kind::Switch, &[PED_SET_CONFIG_FLAG]),
    plain("fast_run", Group::Player, Kind::Switch, &[PED_COMPONENT_51]),
    plain("clear_wanted", Group::Police, Kind::Once, &[SET_WANTED, WANTED_COMPONENT]),
    plain("never_wanted", Group::Police, Kind::Switch, &[SET_WANTED, WANTED_COMPONENT, WANTED_SET_MAX_LEVEL]),
    plain("next_time", Group::Time, Kind::Once, &[CLOCK_SET_TIME]),
    plain("slow_motion", Group::Time, Kind::Switch, &[TIME_SCALE_SET]),
    plain("repair_vehicle", Group::Vehicle, Kind::Once, &[VEHICLE_REQUEST_FIX]),
    // (the last is what lets the weather go again at "all off")
    plain("next_weather", Group::Weather, Kind::Once, WEATHER_SITES),
    plain("natural_weather", Group::Weather, Kind::Once, &[WEATHER_CLEAR_PERSIST]),
    plain(
        "no_traffic",
        Group::World,
        Kind::Switch,
        &[
            CMD_SET_TRAFFIC,
            CMD_SET_TRAFFIC_ID,
            CMD_SET_PARKED,
            CMD_SET_PARKED_ID,
            CMD_RESET_TRAFFIC,
            CMD_RESET_TRAFFIC_ID,
            CMD_RESET_PARKED,
            CMD_RESET_PARKED_ID,
        ],
    ),
    plain(
        "clear_area",
        Group::World,
        Kind::Once,
        &[VEHICLE_DELETE, PED_DELETE, PED_CAN_BE_DELETED, ENTITY_SCRIPT_OWNER, VEHICLE_NONRANDOM_OCCUPANT, PED_FROM_ID, VEHICLE_FROM_ID],
    ),
    // (`VehicleFromEntityId` for the vehicles' pool, which is asked for room)
    plain("spawn_vehicle", Group::Spawn, Kind::Once, SPAWN_SITES),
    plain("give_weapons", Group::Weapons, Kind::Once, &[INVENTORY_GET, ITEMDEF_FIND, WEAPON_INFO_FIND, INV_CAN_ADD_WEAPON, INV_ADD_WEAPON]),
    plain(
        "teleport_waypoint",
        Group::Places,
        Kind::Once,
        &[WAYPOINT_MGR_READ, HEIGHTMAP_HEIGHT, GROUND_Z_PROBE, COLLISION_REQUEST_AT, ENTITY_SET_POSITION],
    ),
    plain(
        "skip_cutscene",
        Group::World,
        Kind::Once,
        &[ANIM_SCENE_CAN_SKIP, ANIM_SCENE_SKIP, READ_LOCK_ENTER, READ_LOCK_LEAVE, ANIM_SCENE_MGR_READ, ANIM_SCENE_MGR_LOCK_READ],
    ),
    // Added on 2026-12-10 (FAVELA): what the favourites ask for, and the car.
    plain("infinite_health", Group::Player, Kind::Switch, &[PED_SET_HEALTH, PED_GET_MAX_HEALTH, PED_DEATH_STATE]),
    plain("wanted_up", Group::Police, Kind::Once, &[SET_WANTED, WANTED_COMPONENT]),
    plain("wanted_down", Group::Police, Kind::Once, &[SET_WANTED, WANTED_COMPONENT]),
    plain("vehicle_god", Group::Vehicle, Kind::Switch, &[HEALTH_COMPONENT_CREATE, HEALTH_COMPONENT]),
    plain("vehicle_boost", Group::Vehicle, Kind::Once, &[PHYSICS_COMPONENT, PHYSICS_SET_VELOCITY]),
    plain("flip_vehicle", Group::Vehicle, Kind::Once, &[CVEHICLE_SET_HEADING, VEHICLE_PLACE_ON_GROUND]),
    // Added on 2026-12-13 (FAVELA, M1): values chosen in the menu, over the functions above.
    Mod {
        key: "wanted_level",
        group: Group::Police,
        kind: Kind::Pick,
        needs: &[SET_WANTED, WANTED_COMPONENT],
        natives: &[],
        choices: Choices::Numbers(0, 6),
    },
    Mod { key: "weather_pick", group: Group::Weather, kind: Kind::Pick, needs: WEATHER_SITES, natives: &[], choices: Choices::Texts(WEATHER_TEXTS) },
    Mod { key: "hour_pick", group: Group::Time, kind: Kind::Pick, needs: &[CLOCK_SET_TIME], natives: &[], choices: Choices::Numbers(0, 23) },
    plain("freeze_time", Group::Time, Kind::Switch, &[CLOCK_SET_TIME]),
    Mod {
        key: "game_speed",
        group: Group::Time,
        kind: Kind::Pick,
        needs: &[TIME_SCALE_SET],
        natives: &[],
        choices: Choices::Plain(&["1×", "0,75×", "0,5×", "0,25×"]),
    },
    plain("bullet_proof", Group::Player, Kind::Switch, &[PED_SET_DAMAGE_MULTIPLIER]),
    plain("explosion_proof", Group::Player, Kind::Switch, &[PED_SET_DAMAGE_MULTIPLIER]),
    plain("fire_proof", Group::Player, Kind::Switch, &[PED_SET_DAMAGE_MULTIPLIER]),
    plain("fall_proof", Group::Player, Kind::Switch, &[PED_SET_DAMAGE_MULTIPLIER]),
    Mod {
        key: "save_place",
        group: Group::Places,
        kind: Kind::Pick,
        needs: &[ENTITY_SET_POSITION],
        natives: &[],
        choices: Choices::Numbers(1, PLACES),
    },
    Mod { key: "go_place", group: Group::Places, kind: Kind::Pick, needs: TELEPORT_SITES, natives: &[], choices: Choices::Numbers(1, PLACES) },
    // (M2: the title's script commands, found by their own hash)
    by_natives("no_ragdoll", Group::Player, Kind::Switch, &["PLAYER_PED_ID", "SET_PED_CAN_RAGDOLL"]),
    by_natives("invisible", Group::Player, Kind::Switch, &["PLAYER_PED_ID", "SET_ENTITY_VISIBLE"]),
    by_natives("police_ignore", Group::Police, Kind::Switch, &["PLAYER_PED_ID", "SET_POLICE_IGNORE_PLAYER"]),
    by_natives("everyone_ignore", Group::Police, Kind::Switch, &["PLAYER_PED_ID", "SET_EVERYONE_IGNORE_PLAYER"]),
    by_natives("seatbelt", Group::Vehicle, Kind::Switch, &["PLAYER_PED_ID", "SET_PED_CAN_BE_KNOCKED_OFF_VEHICLE"]),
    by_natives("vehicle_fix_full", Group::Vehicle, Kind::Once, &["GET_PLAYERS_LAST_VEHICLE", "SET_VEHICLE_FIXED", "SET_VEHICLE_DIRT_LEVEL"]),
    by_natives("tyres_proof", Group::Vehicle, Kind::Switch, &["GET_PLAYERS_LAST_VEHICLE", "SET_VEHICLE_TYRES_CAN_BURST"]),
    Mod {
        key: "vehicle_power",
        group: Group::Vehicle,
        kind: Kind::Pick,
        needs: &[],
        natives: &["GET_PLAYERS_LAST_VEHICLE", "MODIFY_VEHICLE_TOP_SPEED"],
        choices: Choices::Plain(&["0%", "+25%", "+50%", "+100%", "+200%"]),
    },
    Mod {
        key: "engine",
        group: Group::Vehicle,
        kind: Kind::Pick,
        needs: &[],
        natives: &["GET_PLAYERS_LAST_VEHICLE", "SET_VEHICLE_ENGINE_ON"],
        choices: Choices::Texts(&["menu.choice.on", "menu.choice.off"]),
    },
    by_natives("enter_last_vehicle", Group::Vehicle, Kind::Once, &["PLAYER_PED_ID", "GET_PLAYERS_LAST_VEHICLE", "SET_PED_INTO_VEHICLE"]),
    // (M3: any vehicle of the title's, by class; the player is put in it where the script commands for that are found)
    Mod { key: "vehicle_class", group: Group::Spawn, kind: Kind::Pick, needs: &[MODEL_LOOKUP], natives: &[], choices: Choices::VehicleClasses },
    Mod {
        key: "spawn_model",
        group: Group::Spawn,
        kind: Kind::Pick,
        needs: SPAWN_SITES,
        natives: &[],
        choices: Choices::VehicleModels("vehicle_class"),
    },
    // The extreme tab (FAVELA 2026-12-13): may hang the title or spoil a
    // mission; becoming someone else is not to be saved.
    Mod { key: "ped_class", group: Group::Character, kind: Kind::Pick, needs: &[], natives: BECOME, choices: Choices::PedClasses },
    Mod { key: "become", group: Group::Character, kind: Kind::Pick, needs: &[], natives: BECOME, choices: Choices::PedModels("ped_class") },
    by_natives("become_original", Group::Character, Kind::Once, BECOME),
    // (Made by the title's own making on the script executor, `crate::mods_script`.)
    Mod {
        key: "spawn_ped",
        group: Group::Character,
        kind: Kind::Pick,
        needs: &[],
        natives: &["IS_MODEL_VALID", "REQUEST_MODEL", "SET_ENTITY_VISIBLE", "SET_MODEL_AS_NO_LONGER_NEEDED"],
        choices: Choices::PedModels("ped_class"),
    },
    Mod {
        key: "player_size",
        group: Group::Size,
        kind: Kind::Pick,
        needs: &[],
        natives: &[],
        choices: Choices::Plain(&["100%", "75%", "50%", "25%", "10%", "150%", "200%"]),
    },
    Mod { key: "swap_class", group: Group::Cars, kind: Kind::Pick, needs: &[MODEL_LOOKUP], natives: &[], choices: Choices::VehicleClasses },
    Mod {
        key: "swap_vehicle",
        group: Group::Cars,
        kind: Kind::Pick,
        needs: SWAP_SITES,
        natives: SPAWN_INTO,
        choices: Choices::VehicleModels("swap_class"),
    },
    Mod {
        key: "add_vehicle",
        group: Group::Cars,
        kind: Kind::Pick,
        needs: SPAWN_SITES,
        natives: &[],
        choices: Choices::VehicleModels("swap_class"),
    },
    plain("vehicle_jump", Group::Fun, Kind::Once, &[PHYSICS_COMPONENT, PHYSICS_SET_VELOCITY]),
    by_natives("vehicle_no_gravity", Group::Fun, Kind::Switch, &["GET_PLAYERS_LAST_VEHICLE", "SET_VEHICLE_GRAVITY"]),
    by_natives(
        "ghost",
        Group::Fun,
        Kind::Switch,
        &["PLAYER_PED_ID", "SET_ENTITY_VISIBLE", "SET_EVERYONE_IGNORE_PLAYER", "SET_POLICE_IGNORE_PLAYER"],
    ),
    // (The small window's own settings: the menu writes them, nothing is asked of the title.)
    Mod { key: "window_key", group: Group::Window, kind: Kind::Pick, needs: &[], natives: &[], choices: Choices::Plain(&WINDOW_KEYS) },
    Mod {
        key: "window_side",
        group: Group::Window,
        kind: Kind::Pick,
        needs: &[],
        natives: &[],
        choices: Choices::Texts(&["mods.side.right", "mods.side.left"]),
    },
    Mod { key: "window_pad", group: Group::Window, kind: Kind::Pick, needs: &[], natives: &[], choices: Choices::Texts(&WINDOW_PADS) },
    Mod { key: "window_hold", group: Group::Window, kind: Kind::Pick, needs: &[], natives: &[], choices: Choices::Plain(&WINDOW_HOLDS) },
    // P5 (F10 input plan, 16/12; M-J3, idea from Kelvaroq (GPL-3)
    // `overlay/panel/scale.rs`, reimplemented): the window's size, how much
    // of the game shows through it, and where on its side it stands.
    Mod { key: "window_scale", group: Group::Window, kind: Kind::Pick, needs: &[], natives: &[], choices: Choices::Plain(&WINDOW_SCALES) },
    Mod {
        key: "window_opacity",
        group: Group::Window,
        kind: Kind::Pick,
        needs: &[],
        natives: &[],
        choices: Choices::Plain(&WINDOW_OPACITIES),
    },
    Mod { key: "window_place", group: Group::Window, kind: Kind::Pick, needs: &[], natives: &[], choices: Choices::Texts(&WINDOW_PLACES) },
    // P5 (M-M2 to M-M11): the title's script commands, found by their own
    // hash ([`crate::natives`]); a command this build has not leaves its
    // mod unavailable, as every other.
    Mod {
        key: "wanted_cap",
        group: Group::Police,
        kind: Kind::Pick,
        needs: &[],
        natives: &["SET_MAX_WANTED_LEVEL"],
        choices: Choices::Plain(&["—", "0", "1", "2", "3", "4", "5", "6"]),
    },
    by_natives("police_radio_off", Group::Police, Kind::Switch, &["CANCEL_ALL_POLICE_REPORTS"]),
    by_natives("no_random_cops", Group::Police, Kind::Switch, &["SET_CREATE_RANDOM_COPS"]),
    Mod {
        key: "health_recharge",
        group: Group::Player,
        kind: Kind::Pick,
        needs: &[],
        natives: &["GET_PLAYER_INDEX", "SET_PLAYER_HEALTH_RECHARGE_MULTIPLIER"],
        choices: Choices::Plain(&["1×", "2×", "5×", "10×"]),
    },
    by_natives("no_cam_shake", Group::Camera, Kind::Switch, &["STOP_GAMEPLAY_CAM_SHAKING", "SET_GAMEPLAY_CAM_SHAKE_AMPLITUDE"]),
    by_natives("delete_spawned", Group::Spawn, Kind::Once, &["DOES_ENTITY_EXIST", "DELETE_PED"]),
    by_natives(
        "enter_nearest",
        Group::Vehicle,
        Kind::Once,
        &["PLAYER_PED_ID", "GET_CLOSEST_VEHICLE", "IS_VEHICLE_SEAT_FREE", "GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS", "SET_PED_INTO_VEHICLE"],
    ),
    Mod {
        key: "advance_hours",
        group: Group::Time,
        kind: Kind::Pick,
        needs: &[],
        natives: &["ADD_TO_CLOCK_TIME"],
        choices: Choices::Plain(&["+1 h", "+2 h", "+3 h", "+6 h", "+12 h"]),
    },
    Mod {
        key: "traffic_density",
        group: Group::World,
        kind: Kind::Pick,
        needs: &[CMD_SET_TRAFFIC, CMD_SET_TRAFFIC_ID, CMD_SET_PARKED, CMD_SET_PARKED_ID],
        natives: &[],
        choices: Choices::Plain(&DENSITY_TEXTS),
    },
    Mod {
        key: "ped_density",
        group: Group::World,
        kind: Kind::Pick,
        needs: &[],
        natives: &["SET_PED_DENSITY_MULTIPLIER_THIS_FRAME", "SET_SCENARIO_PED_DENSITY_MULTIPLIER_THIS_FRAME"],
        choices: Choices::Plain(&DENSITY_TEXTS),
    },
    by_natives("no_trains", Group::World, Kind::Switch, &["SET_RANDOM_TRAINS"]),
    Mod {
        key: "rain_level",
        group: Group::Weather,
        kind: Kind::Pick,
        needs: &[],
        natives: &["SET_RAIN", "CLEAR_OVERRIDE_WEATHER"],
        choices: Choices::Plain(&["—", "0%", "25%", "50%", "75%", "100%"]),
    },
    Mod {
        key: "wind",
        group: Group::Weather,
        kind: Kind::Pick,
        needs: &[],
        natives: &["SET_WIND_SPEED", "CLEAR_OVERRIDE_WEATHER"],
        choices: Choices::Plain(&["—", "0", "25%", "50%", "100%"]),
    },
    by_natives("lightning_now", Group::Weather, Kind::Once, &["FORCE_LIGHTNING_FLASH"]),
    Mod {
        key: "enemy_damage",
        group: Group::Difficulty,
        kind: Kind::Pick,
        needs: &[],
        natives: &["SET_AI_MELEE_WEAPON_DAMAGE_MODIFIER", "RESET_AI_MELEE_WEAPON_DAMAGE_MODIFIER"],
        choices: Choices::Plain(&["100%", "25%", "50%", "75%", "150%", "200%"]),
    },
];

/// P5 (M-J3): the window's sizes, in [`WINDOW_SCALES`]' order (the first
/// is the default), how much of it is opaque, and where on its side it is.
pub const WINDOW_SCALES: [&str; 4] = ["100%", "85%", "125%", "150%"];
pub const WINDOW_SCALE_OF: [f32; 4] = [1.0, 0.85, 1.25, 1.5];
pub const WINDOW_SCALE_FILE: [&str; 4] = ["100", "85", "125", "150"];
pub const WINDOW_OPACITIES: [&str; 3] = ["100%", "85%", "70%"];
pub const WINDOW_OPACITY_OF: [f32; 3] = [1.0, 0.85, 0.7];
pub const WINDOW_OPACITY_FILE: [&str; 3] = ["100", "85", "70"];
pub const WINDOW_PLACES: [&str; 3] = ["mods.place.side", "mods.place.top", "mods.place.middle"];
pub const WINDOW_PLACE_FILE: [&str; 3] = ["side", "top", "middle"];

/// P5 (M-M9): the densities `traffic_density` and `ped_density` offer.
pub const DENSITY_TEXTS: [&str; 5] = ["100%", "75%", "50%", "25%", "0%"];
pub const DENSITIES: [f32; 5] = [1.0, 0.75, 0.5, 0.25, 0.0];
/// P5 (M-M3): the multipliers `health_recharge` offers.
pub const RECHARGES: [f32; 4] = [1.0, 2.0, 5.0, 10.0];
/// P5 (M-M8): the hours `advance_hours` adds.
pub const ADVANCE_HOURS: [i32; 5] = [1, 2, 3, 6, 12];
/// P5 (M-M10): the rain `rain_level` sets (its first: the title's own again).
pub const RAIN_LEVELS: [f32; 6] = [-1.0, 0.0, 0.25, 0.5, 0.75, 1.0];
/// P5 (M-M10): the wind `wind` sets, in m/s (its first: the title's own again).
pub const WIND_SPEEDS: [f32; 5] = [-1.0, 0.0, 3.0, 6.0, 12.0];
/// P5 (M-M11): the enemies' damage `enemy_damage` sets (its first: as the title has it).
pub const ENEMY_DAMAGE: [f32; 6] = [1.0, 0.25, 0.5, 0.75, 1.5, 2.0];

/// The texts' keys without words in the locales yet: none (the words of the
/// F10 input plan are in since 19/12).
#[cfg(test)]
pub const TEXTS_PENDING: &[&str] = &[];

/// Whether `key` has words in the locales, or comes with P6 ([`TEXTS_PENDING`]).
#[cfg(test)]
pub(crate) fn has_text_or_pending(key: &str) -> bool {
    larp_core::i18n::lookup(key).is_some() || TEXTS_PENDING.contains(&key)
}

/// The keys the small window can open with (none at first): F1 to F12 but
/// F10 (the menu's), Insert, Home, End, Page Up, Page Down and the number
/// pad's. ⚠: the key does something else too ([`window_key_warning`]).
///
/// P5 (B10): F9 is not offered any more: the counter's key is taken before
/// the window sees it, so it never opened it. A file that names it reads
/// as none ([`retired_window_key`] says why). In a diagnostics build F7
/// captures a frame: it is marked there.
pub const WINDOW_KEYS: [&str; 30] = [
    "—", "F1", "F2", "F3", "F4", "F5", "F6 ⚠", F7_NAME, "F8 ⚠", "F11", "F12 ⚠", "Insert", "Home", "End", "Page Up",
    "Page Down", "Num 0", "Num 1", "Num 2", "Num 3", "Num 4", "Num 5", "Num 6", "Num 7", "Num 8", "Num 9", "Num /", "Num *",
    "Num -", "Num +",
];
/// Their virtual keys, in [`WINDOW_KEYS`]' order (0: none).
pub const WINDOW_VKS: [u8; 30] = [
    0, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x7A, 0x7B, 0x2D, 0x24, 0x23, 0x21, 0x22, 0x60, 0x61, 0x62, 0x63,
    0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6F, 0x6A, 0x6D, 0x6B,
];
/// As the settings file writes them, in the same order.
pub const WINDOW_KEY_FILE: [&str; 30] = [
    "off", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F11", "F12", "Insert", "Home", "End", "PageUp", "PageDown",
    "Num0", "Num1", "Num2", "Num3", "Num4", "Num5", "Num6", "Num7", "Num8", "Num9", "NumDivide", "NumMultiply", "NumMinus",
    "NumPlus",
];
/// The pad's buttons that open it (none at first): a shoulder held, then
/// down; or View/Select, or Menu/Start, held alone ([`WINDOW_HOLDS`]);
/// or (P5, C12) the PS or Guide button held alone.
pub const WINDOW_PADS: [&str; 6] =
    ["mods.pad.off", "mods.pad.rb_down", "mods.pad.lb_down", "mods.pad.hold_view", "mods.pad.hold_menu", "mods.pad.hold_ps"];
pub const WINDOW_PAD_FILE: [&str; 6] = ["off", "rb+down", "lb+down", "hold-view", "hold-menu", "hold-ps"];
/// How long View or Menu is held alone to open it.
pub const WINDOW_HOLDS: [&str; 3] = ["0,5 s", "1 s", "1,5 s"];
pub const WINDOW_HOLD_MS: [u32; 3] = [500, 1000, 1500];
pub const WINDOW_HOLD_FILE: [&str; 3] = ["500", "1000", "1500"];
/// Where the window's pad setting holds a button alone: View, Menu.
pub const PAD_HOLD_VIEW: usize = 3;
pub const PAD_HOLD_MENU: usize = 4;
pub const PAD_HOLD_GUIDE: usize = 5;

/// F7's name among [`WINDOW_KEYS`]: marked in a diagnostics build, where it
/// captures the next frame.
const F7_NAME: &str = if cfg!(feature = "diagnostics") { "F7 ⚠" } else { "F7" };

/// P5 (B10): whether `text`, a small window's key as a settings file has
/// it, is one no longer offered (F9, the counter's): it reads as none, and
/// the menu says why ([`RETIRED_KEY_NOTE`]).
pub fn retired_window_key(text: &str) -> bool {
    text.trim().eq_ignore_ascii_case("f9")
}

/// What the menu says of a retired key read from the file.
pub const RETIRED_KEY_NOTE: &str = "mods.window.warn.f9_retired";

/// What else key `vk` does, as a text of the locales (none: nothing we know
/// of): F6 lets the mouse go (keyboard and mouse), F8 is sixm's, F9 the
/// counter's, F12 the photos'.
pub fn window_key_warning(vk: u8) -> Option<&'static str> {
    match vk {
        0x75 => Some("mods.window.warn.f6"),
        0x77 => Some("mods.window.warn.f8"),
        0x76 if cfg!(feature = "diagnostics") => Some("mods.window.warn.f7"),
        0x7B => Some("mods.window.warn.f12"),
        _ => None,
    }
}

/// The mods only the menu sets (the small window's own): no order, nothing of the title's.
pub const MENU_ONLY: &[&str] = &["window_key", "window_side", "window_pad", "window_hold", "window_scale", "window_opacity", "window_place"];

/// FAVELA 0.6.15: the mods the menus show as unavailable, and do not let the
/// player press: becoming someone else posts SET_PLAYER_MODEL to the title's
/// model queue, and nothing in this build of the title takes it from there
/// (tested in the game, 14/12: a person or an animal spawned, the player did
/// not change). The code stays, and the test run ([`crate::mods_prova`])
/// still presses them; the F10 menu and the small window do not.
///
/// P5 (M-M11): the enemies' damage too, until the test run proves what its
/// command takes (the database is not sure of its arguments).
pub const NOT_YET: &[&str] = &["become", "become_original", "enemy_damage"];

/// Whether mod `i` is one of [`NOT_YET`].
pub fn not_yet(i: usize) -> bool {
    MODS.get(i).is_some_and(|m| NOT_YET.contains(&m.key))
}

/// What the last mod carried out did, for the small window's last line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    /// One more at each.
    pub number: u64,
    pub key: &'static str,
    pub ok: bool,
    /// Why not, or what was done ("done", "on", "off"...).
    pub said: String,
}

static TOLD: Mutex<Option<Told>> = Mutex::new(None);

/// What mod `key` did, kept for the small window (by what carries it out).
pub fn report(key: &'static str, ok: bool, said: &str) {
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let number = told.as_ref().map_or(1, |t| t.number + 1);
    *told = Some(Told { number, key, ok, said: said.to_owned() });
}

/// What the last mod did, if any did.
pub fn last_told() -> Option<Told> {
    TOLD.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The script commands becoming someone else takes ([`crate::natives`]).
pub const BECOME: &[&str] = &[
    "PLAYER_PED_ID",
    "GET_ENTITY_MODEL",
    "GET_PLAYER_INDEX",
    "IS_MODEL_VALID",
    "REQUEST_MODEL",
    "HAS_MODEL_LOADED",
    "SET_MODEL_AS_NO_LONGER_NEEDED",
    "SET_PLAYER_MODEL",
];

/// The mods that need neither a function by place nor a script command:
/// they write the player's own data (its size).
pub const MEMORY_ONLY: &[&str] =
    &["player_size", "window_key", "window_side", "window_pad", "window_hold", "window_scale", "window_opacity", "window_place"];

/// The player's sizes `player_size` offers, as a scale.
pub const SIZES: [f32; 7] = [1.0, 0.75, 0.5, 0.25, 0.1, 1.5, 2.0];

/// The script commands a mod uses where they are found, without needing
/// them: `spawn_model` puts the player in the vehicle it made.
pub const SPAWN_INTO: &[&str] = &["PLAYER_PED_ID", "GET_CLOSEST_VEHICLE", "SET_PED_INTO_VEHICLE"];

/// How many values mod `i` chooses from, with `picked` the values chosen on
/// each mod (a class decides which vehicles, or which persons).
pub fn choice_count(i: usize, picked: &[usize]) -> usize {
    match MODS.get(i).map(|m| m.choices) {
        Some(Choices::Texts(t) | Choices::Plain(t)) => t.len(),
        Some(Choices::Numbers(from, to)) => (to - from + 1).max(0) as usize,
        Some(Choices::VehicleClasses) => crate::mods_vehicles::CLASSES.len(),
        Some(Choices::VehicleModels(by)) => crate::mods_lista::vehicles_of(vehicle_class(by, picked)).count(),
        Some(Choices::PedClasses) => crate::mods_peds::CLASSES.len(),
        Some(Choices::PedModels(by)) => crate::mods_lista::peds_of(ped_class(by, picked)).count(),
        _ => 0,
    }
}

/// The class of vehicles chosen on mod `by`.
fn vehicle_class(by: &str, picked: &[usize]) -> crate::mods_vehicles::Class {
    let at = index_of(by).and_then(|c| picked.get(c).copied()).unwrap_or(0);
    crate::mods_vehicles::CLASSES[at % crate::mods_vehicles::CLASSES.len()]
}

/// The class of persons chosen on mod `by`.
fn ped_class(by: &str, picked: &[usize]) -> crate::mods_peds::Class {
    let at = index_of(by).and_then(|c| picked.get(c).copied()).unwrap_or(0);
    crate::mods_peds::CLASSES[at % crate::mods_peds::CLASSES.len()]
}

/// Value `c` of mod `i` as the menu shows it.
pub fn choice_text(i: usize, c: usize, picked: &[usize]) -> String {
    use larp_core::i18n::text;
    let Some(m) = MODS.get(i) else { return String::new() };
    match m.choices {
        Choices::Texts(t) => t.get(c).map(|k| text(k).to_owned()).unwrap_or_default(),
        Choices::Plain(t) => t.get(c).map(|s| (*s).to_owned()).unwrap_or_default(),
        Choices::Numbers(from, _) => {
            let n = from + c as i32;
            match m.key {
                "hour_pick" => format!("{n:02}:00"),
                "wanted_level" if n == 0 => "0".to_owned(),
                "wanted_level" => "★".repeat(n as usize),
                _ => n.to_string(),
            }
        }
        Choices::VehicleClasses => {
            crate::mods_vehicles::CLASSES.get(c).map(|k| text(k.key()).to_owned()).unwrap_or_default()
        }
        Choices::VehicleModels(by) => {
            crate::mods_lista::vehicles_of(vehicle_class(by, picked)).nth(c).map(|v| v.name.to_owned()).unwrap_or_default()
        }
        Choices::PedClasses => crate::mods_peds::CLASSES.get(c).map(|k| text(k.key()).to_owned()).unwrap_or_default(),
        Choices::PedModels(by) => {
            crate::mods_lista::peds_of(ped_class(by, picked)).nth(c).map(|p| p.name.to_owned()).unwrap_or_default()
        }
        Choices::None => String::new(),
    }
}

/// Value `c` of mod `i` as its order carries it: a model's key for the
/// vehicles and the persons, a number for [`Choices::Numbers`], else its place.
pub fn choice_value(i: usize, c: usize, picked: &[usize]) -> u64 {
    match MODS.get(i).map(|m| m.choices) {
        Some(Choices::Numbers(from, _)) => (from + c as i32) as u64,
        Some(Choices::VehicleModels(by)) => crate::mods_lista::vehicles_of(vehicle_class(by, picked)).nth(c).map_or(0, |v| v.key),
        Some(Choices::PedModels(by)) => crate::mods_lista::peds_of(ped_class(by, picked)).nth(c).map_or(0, |p| p.key),
        _ => c as u64,
    }
}

/// The value chosen on mod `i`, on one there is: an index kept past the
/// list's end (a settings file of another list, a class changed elsewhere)
/// is its last. What the line shows and what A does both take this.
pub fn choice_at(i: usize, picked: &[usize]) -> usize {
    let at = picked.get(i).copied().unwrap_or(0);
    at.min(choice_count(i, picked).saturating_sub(1))
}

/// After a class was chosen on mod `i`: the models it lists start from the first.
fn class_changed(picked: &mut [usize], i: usize) {
    let key = MODS[i].key;
    for (j, m) in MODS.iter().enumerate() {
        if matches!(m.choices, Choices::VehicleModels(by) | Choices::PedModels(by) if by == key) {
            picked[j] = 0;
        }
    }
}

/// The mods kept on top of the tab until the player chooses others (the
/// settings file's `mods_favorites`): the most asked for, the police, god
/// mode, health, the car.
pub const DEFAULT_FAVORITES: &[&str] =
    &["invincible", "infinite_health", "heal", "never_wanted", "clear_wanted", "repair_vehicle", "infinite_ammo", "teleport_waypoint", "spawn_vehicle"];

/// The place in [`MODS`] of the mod `key`.
pub fn index_of(key: &str) -> Option<usize> {
    MODS.iter().position(|m| m.key == key)
}

pub fn default_favorites() -> Vec<usize> {
    DEFAULT_FAVORITES.iter().filter_map(|k| index_of(k)).collect()
}

/// The favourites as the settings file has them: `default`, `off` (none),
/// or mods' keys joined with `,`, in their order. A key no mod has is left
/// out, and a mod named twice is there once.
pub fn parse_favorites(text: &str) -> Vec<usize> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("default") {
        return default_favorites();
    }
    let mut favorites = Vec::new();
    for key in text.split(',').map(str::trim).filter(|k| !k.is_empty()) {
        if let Some(i) = index_of(key)
            && !favorites.contains(&i)
        {
            favorites.push(i);
        }
    }
    favorites
}

/// The favourites as the settings file writes them: `default` while they
/// are the default ones, `off` with none.
pub fn favorites_text(favorites: &[usize]) -> String {
    if favorites == default_favorites().as_slice() {
        return "default".to_owned();
    }
    if favorites.is_empty() {
        return "off".to_owned();
    }
    favorites.iter().filter_map(|&i| MODS.get(i)).map(|m| m.key).collect::<Vec<_>>().join(", ")
}

/// Mod `i` pinned to the favourites (last of them), or taken out: whether
/// it is pinned now.
pub fn toggle_favorite(favorites: &mut Vec<usize>, i: usize) -> bool {
    if let Some(at) = favorites.iter().position(|&f| f == i) {
        favorites.remove(at);
        false
    } else {
        favorites.push(i);
        true
    }
}

/// A row of the mods' tab: a group's name (its locales' key), or a mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Header(&'static str),
    Mod(usize),
}

/// The tab's rows: the favourites first, in their order, under their name;
/// then every other mod under its group's, in [`GROUPS`]' order. A mod is
/// shown once; an empty group is not shown; a group named in `folded`
/// shows its name only (the menu opens and folds a group by its name).
pub fn rows(favorites: &[usize], folded: &[&str]) -> Vec<Row> {
    tab_rows(favorites, folded, false)
}

/// The rows of the mods' tab (`extreme` false: the favourites, then the
/// groups of [`Group::extreme`] false) or of the extreme tab (its groups
/// only, no favourites).
pub fn tab_rows(favorites: &[usize], folded: &[&str], extreme: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let pinned: Vec<usize> = favorites.iter().copied().filter(|&i| i < MODS.len()).collect();
    let mut add = |key: &'static str, mods: Vec<usize>| {
        if !mods.is_empty() {
            rows.push(Row::Header(key));
            if !folded.contains(&key) {
                rows.extend(mods.into_iter().map(Row::Mod));
            }
        }
    };
    if !extreme {
        add("mods.group.favorites", pinned.clone());
    }
    for group in GROUPS.into_iter().filter(|g| g.extreme() == extreme) {
        add(group.key(), (0..MODS.len()).filter(|i| MODS[*i].group == group && !pinned.contains(i)).collect());
    }
    rows
}

/// How many mods are under the group named `key` (the favourites' too).
pub fn group_size(favorites: &[usize], key: &str) -> usize {
    let pinned: Vec<usize> = favorites.iter().copied().filter(|&i| i < MODS.len()).collect();
    if key == "mods.group.favorites" {
        return pinned.len();
    }
    GROUPS
        .iter()
        .find(|g| g.key() == key)
        .map_or(0, |&g| (0..MODS.len()).filter(|i| MODS[*i].group == g && !pinned.contains(i)).count())
}

/// The row after `at` (`down`) or before it, round.
pub fn next_row(rows: &[Row], at: usize, down: bool) -> usize {
    let n = rows.len();
    if n == 0 {
        return 0;
    }
    if down { (at.min(n - 1) + 1) % n } else { (at.min(n - 1) + n - 1) % n }
}

/// The cursor `at` on a row there is.
pub fn row_at(rows: &[Row], at: usize) -> usize {
    at.min(rows.len().saturating_sub(1))
}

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
    /// Mod `0` once with value `1` ([`choice_value`]).
    Pick(usize, u64),
    /// What a deed left held or under way is let go (a weather held, a
    /// vehicle still loading, a teleport waiting for its ground): the menu's
    /// "all off".
    LetGo,
    /// P5 (B06, C7): what the deeds of one tab only left held is let go
    /// (`true`: the extreme tab's, its size and its person; `false`: the
    /// mods' tab's, the rest): the menu's "all off" of that tab.
    LetGoTab(bool),
    /// How the player, the world and the mods stand, said in the log (the
    /// test run's, [`crate::mods_prova`]); with the title's script commands
    /// too, if `0`.
    Observe(bool),
}

/// What [`press`] did: an order given, or only a value chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    Order(Order),
    Chosen,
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
    /// Per mod, once the title's image was looked at: whether its functions
    /// (and its script commands) are there.
    there: Option<Vec<bool>>,
    /// The switches that are on.
    on: Vec<bool>,
    /// Per mod, the value chosen ([`Kind::Pick`]).
    picked: Vec<usize>,
    orders: Vec<Order>,
}

impl Mods {
    fn new(there: Option<Vec<bool>>) -> Self {
        Mods { there, on: vec![false; MODS.len()], picked: vec![0; MODS.len()], orders: Vec::new() }
    }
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

/// Whether something carries the orders out.
pub fn wired() -> bool {
    WIRED.load(Ordering::Acquire)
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

/// Whether switch `key` is on.
pub fn is_on(key: &str) -> bool {
    index_of(key).is_some_and(|i| mods().as_ref().is_some_and(|m| m.on[i]))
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

/// For each of [`MODS`]: whether its functions are where `sites_there` says
/// and each script command it names is among `found`.
fn usable(sites_there: &[bool], found: &dyn Fn(&str) -> bool) -> Vec<bool> {
    MODS.iter().zip(sites_there).map(|(m, ok)| *ok && m.natives.iter().all(|n| found(n))).collect()
}

/// The state with the title's image looked at, if there is one by now.
fn looked(guard: &mut Option<Mods>) -> &mut Mods {
    let m = guard.get_or_insert_with(|| Mods::new(None));
    if m.there.is_none()
        && let Some(base) = crate::runtime::main_image()
    {
        let found = crate::natives::handlers(base);
        let there = usable(&checked(&here, base), &|n| found.contains_key(n));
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
    /// The value chosen, as shown ([`Kind::Pick`]; empty for the others).
    pub value: String,
}

/// The mods as they stand, by their place in [`MODS`].
pub fn shown() -> Vec<Shown> {
    let mut guard = mods();
    let m = looked(&mut guard);
    let (on, wired) = (enabled(), WIRED.load(Ordering::Acquire));
    MODS.iter()
        .enumerate()
        .map(|(i, d)| Shown {
            key: d.key,
            kind: d.kind,
            on: m.on[i],
            state: state_of(m, i, on, wired),
            value: if d.kind == Kind::Pick { choice_text(i, choice_at(i, &m.picked), &m.picked) } else { String::new() },
        })
        .collect()
}

/// The menu's A on mod `i`: a switch changes side, a deed is asked for, a
/// value chosen is done. What it could not do and why (the mod's state),
/// or what it did.
pub fn press(i: usize) -> Result<Pressed, State> {
    let mut guard = mods();
    let m = looked(&mut guard);
    let pressed = press_in(m, i, enabled(), WIRED.load(Ordering::Acquire));
    tell(m);
    pressed
}

fn press_in(m: &mut Mods, i: usize, on: bool, wired: bool) -> Result<Pressed, State> {
    let Some(def) = MODS.get(i) else { return Err(State::Off) };
    // (A class is only chosen, and the small window's settings are the menu's: A takes the next.)
    if def.choices.only_chooses() || MENU_ONLY.contains(&def.key) {
        step_in(m, i, true);
        return Ok(Pressed::Chosen);
    }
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
        Kind::Pick => {
            if choice_count(i, &m.picked) == 0 {
                return Err(State::OtherBuild);
            }
            // (The value the menu shows on the line, whatever the index kept:
            // [`choice_at`] for both.)
            Order::Pick(i, choice_value(i, choice_at(i, &m.picked), &m.picked))
        }
    };
    m.orders.push(order);
    println!("mods           {}: {order:?}", def.key);
    Ok(Pressed::Order(order))
}

/// Switch `i` set to `on` (nothing if it is so already): for the test run,
/// which says what it wants rather than pressing.
pub fn set(i: usize, on: bool) -> Result<Pressed, State> {
    let mut guard = mods();
    let m = looked(&mut guard);
    if MODS.get(i).is_some_and(|d| d.kind == Kind::Switch) && m.on[i] == on {
        return Ok(Pressed::Chosen);
    }
    let pressed = press_in(m, i, enabled(), WIRED.load(Ordering::Acquire));
    tell(m);
    pressed
}

/// The menu's left or right on mod `i` ([`Kind::Pick`]): the value before or
/// after the one chosen, round. Choosing another class of vehicles starts
/// its vehicles from the first.
pub fn step(i: usize, right: bool) {
    let mut guard = mods();
    let m = looked(&mut guard);
    step_in(m, i, right);
}

fn step_in(m: &mut Mods, i: usize, right: bool) {
    let n = choice_count(i, &m.picked);
    if n == 0 || i >= m.picked.len() {
        return;
    }
    let at = m.picked[i].min(n - 1);
    m.picked[i] = if right { (at + 1) % n } else { (at + n - 1) % n };
    if MODS[i].choices.only_chooses() {
        class_changed(&mut m.picked, i);
    }
}

/// The value chosen on mod `i`.
pub fn picked(i: usize) -> usize {
    let mut guard = mods();
    let m = looked(&mut guard);
    m.picked.get(i).copied().unwrap_or(0)
}

/// What a press of mod `i` would ask for now (a model's key, a number): the
/// test run says it next to the line the menu shows.
pub fn chosen_value(i: usize) -> u64 {
    let mut guard = mods();
    let m = looked(&mut guard);
    choice_value(i, choice_at(i, &m.picked), &m.picked)
}

/// Value `c` chosen on mod `i` (the test run's way to choose).
pub fn choose(i: usize, c: usize) {
    let mut guard = mods();
    let m = looked(&mut guard);
    if i < m.picked.len() {
        m.picked[i] = c;
        if MODS[i].choices.only_chooses() {
            class_changed(&mut m.picked, i);
        }
    }
}

/// An order given without the menu (the test run's [`Order::Observe`]):
/// taken only where something carries orders out.
pub fn give(order: Order) -> bool {
    let mut guard = mods();
    let m = looked(&mut guard);
    if !WIRED.load(Ordering::Acquire) {
        return false;
    }
    m.orders.push(order);
    tell(m);
    true
}

/// Every switch off, each with its order, and what the deeds left held let
/// go ([`Order::LetGo`]): the menu's "all off", and the end of a run. How
/// many switches went off.
pub fn all_off() -> usize {
    let mut guard = mods();
    let m = looked(&mut guard);
    let n = all_off_in(m, WIRED.load(Ordering::Acquire));
    tell(m);
    n
}

/// Contract C7 (F10 input plan, 16/12; P5, B06): every switch of one tab
/// (the extreme one or the other) turned off, each with its order, and
/// what that tab's deeds left held let go ([`Order::LetGoTab`]): the places
/// of those that were on, for [`restore_on`] to undo. The other tab's mods
/// stay as they are.
pub fn all_off_in_tab(extreme: bool) -> Vec<usize> {
    let mut guard = mods();
    let m = looked(&mut guard);
    let off = all_off_tab_in(m, extreme, WIRED.load(Ordering::Acquire));
    tell(m);
    off
}

/// Contract C7: the switches at these places turned on again (the undo of
/// [`all_off_in_tab`]), each that is off and can be used, with its order.
pub fn restore_on(places: &[usize]) {
    let mut guard = mods();
    let m = looked(&mut guard);
    restore_on_in(m, places, enabled(), WIRED.load(Ordering::Acquire));
    tell(m);
}

fn restore_on_in(m: &mut Mods, places: &[usize], on: bool, wired: bool) {
    for &i in places {
        if MODS.get(i).is_some_and(|d| d.kind == Kind::Switch) && !m.on[i] && state_of(m, i, on, wired) == State::Ready {
            m.on[i] = true;
            m.orders.push(Order::Set(i, true));
        }
    }
}

/// The values of the mods' tab that hold something of the title's while
/// they are not at their first (B45: the game's speed, the car's power;
/// P5: the cap of stars, the recharge, the densities, the rain, the wind,
/// the enemies' damage): back to their first at "all off". Their deeds
/// are undone by [`Order::LetGo`] and [`Order::LetGoTab`].
pub const HELD_PICKS: &[&str] =
    &["game_speed", "vehicle_power", "wanted_cap", "health_recharge", "traffic_density", "ped_density", "rain_level", "wind", "enemy_damage"];

/// [`all_off_in_tab`] on `m`.
fn all_off_tab_in(m: &mut Mods, extreme: bool, wired: bool) -> Vec<usize> {
    let mut off = Vec::new();
    for (i, d) in MODS.iter().enumerate() {
        if d.group.extreme() == extreme && std::mem::take(&mut m.on[i]) {
            m.orders.push(Order::Set(i, false));
            off.push(i);
        }
        if d.group.extreme() == extreme && HELD_PICKS.contains(&d.key) {
            m.picked[i] = 0;
        }
    }
    let let_go = Order::LetGoTab(extreme);
    if wired && !m.orders.contains(&let_go) && !m.orders.contains(&Order::LetGo) {
        m.orders.push(let_go);
    }
    off
}

/// Contract C7 (M-M1): how risky a mod is to keep on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Risk {
    /// Safe anywhere.
    #[default]
    Safe,
    /// Take care in a mission.
    Mission,
    /// Extreme: do not save the game with it on.
    Extreme,
}

/// P5 (M-M1): the mods of the mods' tab that may spoil a story mission:
/// the police and the stars, the clock and the game's speed, the world's
/// people and traffic, moving the player, what is made or taken away.
/// Every mod of the extreme tab but the window's settings is
/// [`Risk::Extreme`]; every other is safe in a mission too.
pub const RISK_MISSION: &[&str] = &[
    "clear_wanted",
    "never_wanted",
    "wanted_up",
    "wanted_down",
    "wanted_level",
    "wanted_cap",
    "police_ignore",
    "everyone_ignore",
    "no_random_cops",
    "invisible",
    "next_time",
    "hour_pick",
    "freeze_time",
    "advance_hours",
    "slow_motion",
    "game_speed",
    "no_traffic",
    "traffic_density",
    "ped_density",
    "no_trains",
    "clear_area",
    "skip_cutscene",
    "teleport_waypoint",
    "go_place",
    "spawn_vehicle",
    "spawn_model",
    "delete_spawned",
    "enter_nearest",
    "enter_last_vehicle",
    "engine",
    "enemy_damage",
];

/// Contract C7: the risk of the mod at `i` in [`MODS`] (feeds the F10 art's
/// risk seals and the texts that say it).
pub fn risk_of(i: usize) -> Risk {
    let Some(m) = MODS.get(i) else { return Risk::Safe };
    if m.group.extreme() {
        return if m.group == Group::Window { Risk::Safe } else { Risk::Extreme };
    }
    if RISK_MISSION.contains(&m.key) { Risk::Mission } else { Risk::Safe }
}

/// Tests of other modules: the mods' state as a title of build 1.0.2.1 has
/// it (`ready`: with something that takes the orders), or none again.
#[cfg(test)]
pub(crate) fn test_install(ready: Option<bool>) {
    *mods() = ready.map(|_| Mods::new(Some(vec![true; MODS.len()])));
    WIRED.store(ready == Some(true), Ordering::Release);
}

/// Tests: the orders given, taken.
#[cfg(test)]
pub(crate) fn test_orders() -> Vec<Order> {
    mods().as_mut().map(|m| std::mem::take(&mut m.orders)).unwrap_or_default()
}

/// (`wired`: something takes the orders; with nothing to take it, the order
/// to let go is not given, as no deed was done either.)
fn all_off_in(m: &mut Mods, wired: bool) -> usize {
    let mut n = 0;
    for i in 0..m.on.len() {
        if std::mem::take(&mut m.on[i]) {
            m.orders.push(Order::Set(i, false));
            n += 1;
        }
        // (B45: the values that hold something of the title's go back to their first.)
        if HELD_PICKS.contains(&MODS[i].key) {
            m.picked[i] = 0;
        }
    }
    if wired && !m.orders.contains(&Order::LetGo) {
        m.orders.push(Order::LetGo);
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
        // (A mod of script commands only needs no place: it is told by its commands, [`usable`].)
        let (bytes, _) = image();
        let placed = |ok: &[bool]| MODS.iter().zip(ok).filter(|(m, _)| !m.needs.is_empty()).all(|(_, ok)| !ok);
        assert!(placed(&checked(&reader(&bytes), BASE)));
        assert!(placed(&checked(&|_, into: &mut [u8]| {
            into.fill(0);
            true
        }, BASE)));
    }

    #[test]
    fn every_mod_has_its_needs_and_its_texts() {
        let mut keys = std::collections::HashSet::new();
        for m in MODS {
            assert!(keys.insert(m.key), "{} twice", m.key);
            assert!(!m.needs.is_empty() || !m.natives.is_empty() || MEMORY_ONLY.contains(&m.key), "{} needs nothing", m.key);
            for s in m.needs {
                assert!(s.rva != 0 && s.hash != 0, "{} of {}", s.name, m.key);
            }
            for n in m.natives {
                assert!(crate::natives::native(n).is_some(), "{n} of {} is no native of the table", m.key);
            }
            // A script command is told by two places: its handler, and where in it it loads its own name.
            for s in m.needs.iter().filter(|s| (s.name.starts_with("SET_") || s.name.starts_with("RESET_")) && !s.name.ends_with("_ID")) {
                let id = format!("{}_ID", s.name);
                assert!(
                    m.needs.iter().any(|n| n.name == id && n.rva > s.rva && n.rva - s.rva < 0x100),
                    "{} of {} has no {id}",
                    s.name,
                    m.key
                );
            }
            for part in ["label", "about"] {
                let key = format!("mods.{}.{part}", m.key);
                assert!(has_text_or_pending(&key), "{key} has no text");
            }
            // A value is chosen only on a mod that chooses, and each it offers has a text.
            assert_eq!(m.kind == Kind::Pick, m.choices != Choices::None, "{}", m.key);
            if let Choices::Texts(t) = m.choices {
                for k in t {
                    assert!(has_text_or_pending(k), "{k} of {} has no text", m.key);
                }
            }
        }
        for n in SPAWN_INTO {
            assert!(crate::natives::native(n).is_some(), "{n}");
        }
        for c in crate::mods_vehicles::CLASSES {
            assert!(larp_core::i18n::lookup(c.key()).is_some(), "{} has no text", c.key());
            assert!(crate::mods_lista::vehicles_of(c).count() > 0, "{} is empty", c.key());
        }
        for c in crate::mods_peds::CLASSES {
            assert!(larp_core::i18n::lookup(c.key()).is_some(), "{} has no text", c.key());
            assert!(crate::mods_lista::peds_of(c).count() > 0, "{} is empty", c.key());
        }
        // A model's list names a mod that chooses its class.
        for m in MODS {
            if let Choices::VehicleModels(by) | Choices::PedModels(by) = m.choices {
                let class = index_of(by).map(|c| MODS[c].choices);
                assert!(matches!(class, Some(Choices::VehicleClasses | Choices::PedClasses)), "{} lists by {by}", m.key);
                assert_eq!(MODS[index_of(by).unwrap()].group.extreme(), m.group.extreme(), "{} and {by} are on one tab", m.key);
            }
        }
        assert_eq!(SIZES.len(), choice_count(index_of("player_size").unwrap(), &[0; 64]));
        // The same place is the same function everywhere.
        let all: Vec<&Site> = MODS.iter().flat_map(|m| m.needs).collect();
        for a in &all {
            for b in &all {
                assert!(a.rva != b.rva || (a.name == b.name && a.hash == b.hash), "{} and {}", a.name, b.name);
            }
        }
    }

    #[test]
    fn the_weathers_hash_as_the_title_does() {
        // Jenkins' one-at-a-time, in lower case.
        assert_eq!(joaat("sunny"), 0x614A_1F91);
        assert_eq!(joaat("THUNDERSTORM"), 0x7C1C_4A13);
        assert_eq!(joaat("hurricane"), 0x320D_0951);
        let mut seen = std::collections::HashSet::new();
        for (name, hash) in WEATHERS {
            assert_eq!(joaat(name), hash);
            assert!(seen.insert(hash), "{name} twice");
        }
    }

    #[test]
    fn the_seasons_weathers_come_after_the_menus() {
        assert_eq!(weather_place("Rain"), Some(9));
        assert_eq!(weather_place("estacao:rain"), Some(WEATHERS.len()));
        assert_eq!(weather_name(WEATHERS.len()), "estacao:rain");
        assert_eq!(weather_place("estacao:sunny"), None);
        for (name, hash) in SEASON_WEATHERS {
            assert_eq!(joaat(name.strip_prefix("estacao:").unwrap()), hash);
            assert_eq!(weather_name(weather_place(name).unwrap()), name);
        }
    }

    /// 0.6.15: becoming someone is shown as unavailable (nothing in this
    /// build takes SET_PLAYER_MODEL from the title's queue); spawning a
    /// person or an animal, tested in the game, stays.
    #[test]
    fn only_becoming_someone_is_unavailable() {
        for key in NOT_YET {
            assert!(index_of(key).is_some(), "{key} is no mod");
        }
        assert!(not_yet(index_of("become").unwrap()) && not_yet(index_of("become_original").unwrap()));
        for key in ["spawn_ped", "ped_class", "heal"] {
            assert!(!not_yet(index_of(key).unwrap()), "{key}");
        }
        assert!(!not_yet(MODS.len()));
    }

    #[test]
    fn a_person_is_chosen_by_class_and_given_by_its_key() {
        let mut m = Mods::new(Some(vec![true; MODS.len()]));
        let class = index_of("ped_class").unwrap();
        let turn_into = index_of("become").unwrap();
        let birds = crate::mods_peds::CLASSES.iter().position(|c| *c == crate::mods_peds::Class::Bird).unwrap();
        m.picked[turn_into] = 4;
        while m.picked[class] != birds {
            assert_eq!(press_in(&mut m, class, true, true), Ok(Pressed::Chosen));
        }
        assert_eq!(m.picked[turn_into], 0, "another class starts from its first");
        let gull = crate::mods_lista::peds_of(crate::mods_peds::Class::Bird).position(|p| p.name == "crb_gull_herringamerican_m_00").unwrap();
        m.picked[turn_into] = gull;
        assert_eq!(choice_text(turn_into, gull, &m.picked), "crb_gull_herringamerican_m_00");
        assert_eq!(press_in(&mut m, turn_into, true, true), Ok(Pressed::Order(Order::Pick(turn_into, 0xF531_FC25_3EC0_DCAA))));
        // The vehicles' two lists keep each its own class.
        let (spawn_class, swap_class) = (index_of("vehicle_class").unwrap(), index_of("swap_class").unwrap());
        let (spawn, swap) = (index_of("spawn_model").unwrap(), index_of("swap_vehicle").unwrap());
        m.picked[spawn] = 2;
        m.picked[swap] = 3;
        step_in(&mut m, swap_class, true);
        assert_eq!((m.picked[spawn], m.picked[swap], m.picked[spawn_class]), (2, 0, 0));
    }

    /// The user's 0.6.12 report: A (X on a DualSense, Enter) on a list of
    /// models has to do the model the line shows, at the first press, with
    /// no move before it, and one press is one order.
    #[test]
    fn a_press_does_the_model_the_line_shows_at_once_and_once() {
        let mut m = Mods::new(Some(vec![true; MODS.len()]));
        let class = index_of("ped_class").unwrap();
        for key in ["become", "spawn_ped"] {
            let i = index_of(key).unwrap();
            for c in 0..crate::mods_peds::CLASSES.len() {
                m.picked[class] = c;
                let n = choice_count(i, &m.picked);
                assert!(n > 0, "{key}: class {c} lists nothing");
                // The first line, never moved to, then every line on the way down.
                for at in [0, 1, n / 2, n - 1].into_iter().filter(|&at| at < n) {
                    m.picked[i] = at;
                    let p = crate::mods_lista::peds_of(crate::mods_peds::CLASSES[c]).nth(at).unwrap();
                    let line = shown_value(&m, i);
                    assert_eq!(line, p.name, "{key}: class {c}, line {at}");
                    m.orders.clear();
                    assert_eq!(press_in(&mut m, i, true, true), Ok(Pressed::Order(Order::Pick(i, p.key))), "{key}: {line}");
                    assert_eq!(m.orders, vec![Order::Pick(i, p.key)], "one press, one order");
                }
            }
        }
        // Right then left come back to the same line and the same model.
        let i = index_of("become").unwrap();
        m.picked[class] = 0;
        m.picked[i] = 0;
        step_in(&mut m, i, true);
        step_in(&mut m, i, false);
        let first = crate::mods_lista::peds_of(crate::mods_peds::CLASSES[0]).next().unwrap();
        m.orders.clear();
        assert_eq!(press_in(&mut m, i, true, true), Ok(Pressed::Order(Order::Pick(i, first.key))));
    }

    /// An index kept past the end of its list (a settings file, another
    /// class) shows and does the list's last value: never a line that says
    /// one model and an order for none.
    #[test]
    fn an_index_past_the_list_shows_and_does_its_last() {
        let mut m = Mods::new(Some(vec![true; MODS.len()]));
        for key in ["become", "spawn_ped", "spawn_model", "hour_pick"] {
            let i = index_of(key).unwrap();
            let n = choice_count(i, &m.picked);
            m.picked[i] = n + 40;
            assert_eq!(choice_at(i, &m.picked), n - 1);
            assert_eq!(shown_value(&m, i), choice_text(i, n - 1, &m.picked), "{key}");
            let value = choice_value(i, n - 1, &m.picked);
            assert_ne!(value, 0, "{key}");
            m.orders.clear();
            assert_eq!(press_in(&mut m, i, true, true), Ok(Pressed::Order(Order::Pick(i, value))), "{key}");
        }
    }

    /// What [`shown`] puts on the line of mod `i` (its value).
    fn shown_value(m: &Mods, i: usize) -> String {
        choice_text(i, choice_at(i, &m.picked), &m.picked)
    }

    #[test]
    fn a_choice_goes_round_and_says_its_value() {
        let mut m = Mods::new(Some(vec![true; MODS.len()]));
        let wanted = index_of("wanted_level").unwrap();
        assert_eq!(choice_count(wanted, &m.picked), 7);
        step_in(&mut m, wanted, false);
        assert_eq!(m.picked[wanted], 6);
        assert_eq!(choice_text(wanted, 6, &m.picked), "★★★★★★");
        assert_eq!(choice_value(wanted, 6, &m.picked), 6);
        step_in(&mut m, wanted, true);
        assert_eq!(m.picked[wanted], 0);
        let hour = index_of("hour_pick").unwrap();
        assert_eq!(choice_text(hour, 7, &m.picked), "07:00");
        // A press does the value chosen.
        m.picked[hour] = 19;
        assert_eq!(press_in(&mut m, hour, true, true), Ok(Pressed::Order(Order::Pick(hour, 19))));
        // The vehicles: their class decides which, and A on the class takes the next one.
        let class = index_of("vehicle_class").unwrap();
        let model = index_of("spawn_model").unwrap();
        let cars = choice_count(model, &m.picked);
        assert!(cars > 0);
        m.picked[model] = 3;
        assert_eq!(press_in(&mut m, class, true, true), Ok(Pressed::Chosen));
        assert_eq!(m.picked[class], 1);
        assert_eq!(m.picked[model], 0, "another class starts from its first vehicle");
        let first = crate::mods_lista::vehicles_of(crate::mods_vehicles::CLASSES[1]).next().unwrap();
        assert_eq!(choice_text(model, 0, &m.picked), first.name);
        assert_eq!(choice_value(model, 0, &m.picked), first.key);
        assert_eq!(press_in(&mut m, model, true, true), Ok(Pressed::Order(Order::Pick(model, first.key))));
    }

    #[test]
    fn a_mod_needs_every_script_command_it_names() {
        let sites = vec![true; MODS.len()];
        let none = usable(&sites, &|_| false);
        let all = usable(&sites, &|_| true);
        for (i, m) in MODS.iter().enumerate() {
            assert_eq!(none[i], m.natives.is_empty(), "{}", m.key);
            assert!(all[i]);
        }
        // A function not there is not made up for by the commands.
        let mut sites = sites;
        let heal = index_of("heal").unwrap();
        sites[heal] = false;
        assert!(!usable(&sites, &|_| true)[heal]);
    }

    #[test]
    fn a_mod_is_pressed_only_when_ready() {
        let fresh = |there: Option<Vec<bool>>| Mods::new(there);
        let switch = MODS.iter().position(|m| m.kind == Kind::Switch).unwrap();
        let once = MODS.iter().position(|m| m.kind == Kind::Once).unwrap();
        let set = |i, on| Ok(Pressed::Order(Order::Set(i, on)));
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
        assert_eq!(press_in(&mut m, switch, true, true), set(switch, true));
        assert!(m.on[switch]);
        assert_eq!(press_in(&mut m, once, true, true), Ok(Pressed::Order(Order::Do(once))));
        assert!(!m.on[once]);
        assert_eq!(press_in(&mut m, switch, true, true), set(switch, false));
        assert_eq!(m.orders, [Order::Set(switch, true), Order::Do(once), Order::Set(switch, false)]);
        // All off: one order for each switch that was on.
        assert_eq!(press_in(&mut m, switch, true, true), set(switch, true));
        m.orders.clear();
        assert_eq!(all_off_in(&mut m, false), 1);
        assert_eq!(m.orders, [Order::Set(switch, false)]);
        assert!(m.on.iter().all(|on| !on));
        // With something to take the orders, what the deeds left held is let go too: once, however often asked.
        assert_eq!(all_off_in(&mut m, true), 0);
        assert_eq!(all_off_in(&mut m, true), 0);
        assert_eq!(m.orders, [Order::Set(switch, false), Order::LetGo]);
        undo_in(&mut m, &[Order::LetGo]);
        assert!(m.on.iter().all(|on| !on));
        m.orders.clear();
        // A mod that is not there.
        assert_eq!(press_in(&mut m, MODS.len(), true, true), Err(State::Off));
        // An order that could not be carried out: the switch is as before it.
        assert_eq!(press_in(&mut m, switch, true, true), set(switch, true));
        undo_in(&mut m, &[Order::Set(switch, true), Order::Do(once), Order::Set(MODS.len(), true)]);
        assert!(!m.on[switch]);
    }

    #[test]
    fn the_tab_shows_the_favourites_first_then_every_other_mod_once_by_group() {
        let favorites = default_favorites();
        assert_eq!(favorites.len(), DEFAULT_FAVORITES.len(), "a default favourite is no mod");
        let rows = rows(&favorites, &[]);
        assert_eq!(rows[0], Row::Header("mods.group.favorites"));
        let mods: Vec<usize> = rows.iter().filter_map(|r| if let Row::Mod(i) = r { Some(*i) } else { None }).collect();
        // The favourites on top, in their order; then each other mod once.
        assert_eq!(&mods[..favorites.len()], favorites.as_slice());
        // (and the extreme tab's mods on their own tab, each once)
        let extreme: Vec<usize> =
            tab_rows(&favorites, &[], true).iter().filter_map(|r| if let Row::Mod(i) = r { Some(*i) } else { None }).collect();
        assert!(extreme.iter().all(|&i| MODS[i].group.extreme()) && !extreme.is_empty());
        let mut sorted: Vec<usize> = mods.iter().chain(&extreme).copied().collect();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..MODS.len()).collect::<Vec<_>>());
        assert!(!tab_rows(&favorites, &[], true).contains(&Row::Header("mods.group.favorites")));
        // A group's name stands over its mods only, and none is empty.
        for (at, row) in rows.iter().enumerate() {
            if let Row::Header(key) = row {
                assert!(matches!(rows.get(at + 1), Some(Row::Mod(_))), "{key} is empty");
                assert!(has_text_or_pending(key), "{key} has no text");
                assert!(group_size(&favorites, key) > 0, "{key}");
            }
        }
        for g in GROUPS {
            assert!(has_text_or_pending(g.key()), "{} has no text", g.key());
        }
        // No favourites: no such name either.
        assert!(!rows_have_header(&super::rows(&[], &[]), "mods.group.favorites"));
        assert_eq!(
            super::rows(&[], &[]).iter().filter(|r| matches!(r, Row::Mod(_))).count(),
            MODS.iter().filter(|m| !m.group.extreme()).count()
        );
        // A folded group shows its name only; the others stay as they were.
        let folded = super::rows(&favorites, &["mods.group.vehicle"]);
        let at = folded.iter().position(|r| *r == Row::Header("mods.group.vehicle")).unwrap();
        assert!(matches!(folded[at + 1], Row::Header(_)));
        assert_eq!(folded.len(), rows.len() - group_size(&favorites, "mods.group.vehicle"));
        let all: Vec<&str> = std::iter::once("mods.group.favorites").chain(GROUPS.iter().map(|g| g.key())).collect();
        assert!(super::rows(&favorites, &all).iter().all(|r| matches!(r, Row::Header(_))));
    }

    fn rows_have_header(rows: &[Row], key: &'static str) -> bool {
        rows.iter().any(|r| *r == Row::Header(key))
    }

    #[test]
    fn the_cursor_goes_over_every_row_and_round() {
        let rows = rows(&default_favorites(), &[]);
        let n = rows.len();
        assert_eq!(next_row(&rows, 0, true), 1);
        assert_eq!(next_row(&rows, n - 1, true), 0);
        assert_eq!(next_row(&rows, 0, false), n - 1);
        // Past the end: the last row.
        assert_eq!(row_at(&rows, 999), n - 1);
        assert_eq!(next_row(&[], 0, true), 0);
        assert_eq!(row_at(&[], 3), 0);
    }

    #[test]
    fn the_favourites_are_written_and_read_back() {
        assert_eq!(parse_favorites("default"), default_favorites());
        assert_eq!(favorites_text(&default_favorites()), "default");
        assert_eq!(parse_favorites("off"), Vec::<usize>::new());
        assert_eq!(favorites_text(&[]), "off");
        let heal = index_of("heal").unwrap();
        let ammo = index_of("infinite_ammo").unwrap();
        // Unknown keys are left out, a key twice is there once, the order is kept.
        assert_eq!(parse_favorites(" infinite_ammo, jetpack ,heal,infinite_ammo"), [ammo, heal]);
        assert_eq!(favorites_text(&[ammo, heal]), "infinite_ammo, heal");
        assert_eq!(parse_favorites(&favorites_text(&[ammo, heal])), [ammo, heal]);
        // Pinned last, taken out where it was.
        let mut f = vec![heal];
        assert!(toggle_favorite(&mut f, ammo));
        assert_eq!(f, [heal, ammo]);
        assert!(!toggle_favorite(&mut f, heal));
        assert_eq!(f, [ammo]);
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

    #[test]
    fn the_small_window_s_keys_and_pad_choices_line_up() {
        assert_eq!(WINDOW_KEYS.len(), WINDOW_VKS.len());
        assert_eq!(WINDOW_KEYS.len(), WINDOW_KEY_FILE.len());
        assert_eq!(WINDOW_PADS.len(), WINDOW_PAD_FILE.len());
        assert_eq!(WINDOW_HOLDS.len(), WINDOW_HOLD_MS.len());
        assert_eq!(WINDOW_HOLDS.len(), WINDOW_HOLD_FILE.len());
        assert!(!WINDOW_VKS.contains(&0x79), "F10 is the menu's, never the window's");
        let mut seen = WINDOW_VKS.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), WINDOW_VKS.len(), "each key once");
        // The keys that do something else are marked, and only they.
        for (name, vk) in WINDOW_KEYS.iter().zip(WINDOW_VKS) {
            assert_eq!(name.contains('⚠'), window_key_warning(vk).is_some(), "{name}");
        }
        for vk in [0x75, 0x77, 0x7B] {
            assert!(window_key_warning(vk).is_some());
        }
        // The old file values still read (F3 to F7 kept their names).
        for old in ["F3", "F4", "F5", "F6", "F7"] {
            assert!(WINDOW_KEY_FILE.contains(&old), "{old}");
        }
        assert_eq!(WINDOW_PAD_FILE[PAD_HOLD_VIEW], "hold-view");
        assert_eq!(WINDOW_PAD_FILE[PAD_HOLD_MENU], "hold-menu");
        assert_eq!(WINDOW_PAD_FILE[PAD_HOLD_GUIDE], "hold-ps");
        assert_eq!(WINDOW_SCALES.len(), WINDOW_SCALE_OF.len());
        assert_eq!(WINDOW_SCALES.len(), WINDOW_SCALE_FILE.len());
        assert_eq!(WINDOW_OPACITIES.len(), WINDOW_OPACITY_OF.len());
        assert_eq!(WINDOW_OPACITIES.len(), WINDOW_OPACITY_FILE.len());
        assert_eq!(WINDOW_PLACES.len(), WINDOW_PLACE_FILE.len());
        assert_eq!((WINDOW_SCALE_OF[0], WINDOW_OPACITY_OF[0]), (1.0, 1.0), "the first is as before");
        assert_eq!(choice_count(index_of("window_key").unwrap(), &[0; 64]), WINDOW_KEYS.len());
        assert_eq!(choice_count(index_of("window_hold").unwrap(), &[0; 64]), WINDOW_HOLDS.len());
    }

    /// P5 (B10): F9 is no window key any more (the counter takes it first);
    /// a file that names it reads as none and the menu can say why.
    #[test]
    fn f9_fora_e_migrado_para_off() {
        assert!(!WINDOW_VKS.contains(&0x78), "F9 is the counter's");
        assert!(!WINDOW_KEY_FILE.iter().any(|k| k.eq_ignore_ascii_case("f9")));
        assert!(!WINDOW_KEYS.iter().any(|k| k.starts_with("F9")));
        for text in ["F9", " f9 ", "F9"] {
            assert!(retired_window_key(text), "{text}");
        }
        for text in ["F7", "F11", "off", "F19"] {
            assert!(!retired_window_key(text), "{text}");
        }
        // Read by its name, never by its old place: F11 and on moved up one.
        let f11 = WINDOW_KEY_FILE.iter().position(|k| *k == "F11").unwrap();
        assert_eq!(WINDOW_VKS[f11], 0x7A);
        assert_eq!(WINDOW_KEY_FILE[0], "off", "a retired key reads as the first, none");
        assert!(has_text_or_pending("mods.pad.hold_ps"));
    }

    /// P5 (B06, C7): "all off" of one tab turns off that tab's switches
    /// only, gives back which, and the undo turns them on again.
    #[test]
    fn all_off_in_tab() {
        let mut m = Mods::new(Some(vec![true; MODS.len()]));
        let invincible = index_of("invincible").unwrap();
        let ghost = index_of("ghost").unwrap();
        let speed = index_of("game_speed").unwrap();
        let power = index_of("vehicle_power").unwrap();
        assert_eq!(press_in(&mut m, invincible, true, true), Ok(Pressed::Order(Order::Set(invincible, true))));
        assert_eq!(press_in(&mut m, ghost, true, true), Ok(Pressed::Order(Order::Set(ghost, true))));
        m.picked[speed] = 2;
        m.picked[power] = 3;
        m.orders.clear();
        let off = all_off_tab_in(&mut m, false, true);
        assert_eq!(off, [invincible]);
        assert!(!m.on[invincible] && m.on[ghost], "the extreme tab's ghost stays on");
        assert_eq!(m.orders, [Order::Set(invincible, false), Order::LetGoTab(false)]);
        assert_eq!((m.picked[speed], m.picked[power]), (0, 0), "B45: the speed and the power back to their first");
        // The undo: on again, with its order; one on already or unknown is left.
        m.orders.clear();
        restore_on_in(&mut m, &[invincible, ghost, MODS.len()], true, true);
        assert!(m.on[invincible]);
        assert_eq!(m.orders, [Order::Set(invincible, true)]);
        // The extreme tab: its own only.
        m.orders.clear();
        assert_eq!(all_off_tab_in(&mut m, true, true), [ghost]);
        assert!(m.on[invincible] && !m.on[ghost]);
        assert_eq!(m.orders, [Order::Set(ghost, false), Order::LetGoTab(true)]);
        // Nothing to take the orders: no letting go either.
        m.orders.clear();
        assert!(all_off_tab_in(&mut m, false, false) == [invincible] && m.orders == [Order::Set(invincible, false)]);
    }

    /// P5 (B45): every "all off" puts back the values that hold something.
    #[test]
    fn let_go_volta_escala_e_pick() {
        let mut m = Mods::new(Some(vec![true; MODS.len()]));
        for key in HELD_PICKS {
            let i = index_of(key).unwrap_or_else(|| panic!("{key} is no mod"));
            assert_eq!(MODS[i].kind, Kind::Pick, "{key}");
            m.picked[i] = 1;
        }
        all_off_in(&mut m, true);
        for key in HELD_PICKS {
            assert_eq!(m.picked[index_of(key).unwrap()], 0, "{key}");
        }
        assert_eq!(m.orders, [Order::LetGo]);
        assert_eq!(SPEEDS[0], 1.0);
        assert_eq!(POWERS[0], 0.0);
    }

    /// P5 (M-M1): each risk list names mods there are; the extreme tab is
    /// extreme but its window settings; the plain ones are safe.
    #[test]
    fn every_mod_has_a_risk() {
        for key in RISK_MISSION {
            let i = index_of(key).unwrap_or_else(|| panic!("{key} is no mod"));
            assert!(!MODS[i].group.extreme(), "{key}");
            assert_eq!(risk_of(i), Risk::Mission, "{key}");
        }
        for (i, m) in MODS.iter().enumerate() {
            match m.group {
                Group::Window => assert_eq!(risk_of(i), Risk::Safe, "{}", m.key),
                g if g.extreme() => assert_eq!(risk_of(i), Risk::Extreme, "{}", m.key),
                _ => assert_ne!(risk_of(i), Risk::Extreme, "{}", m.key),
            }
        }
        for key in ["heal", "invincible", "no_cam_shake", "police_radio_off", "health_recharge", "rain_level"] {
            assert_eq!(risk_of(index_of(key).unwrap()), Risk::Safe, "{key}");
        }
        assert_eq!(risk_of(MODS.len()), Risk::Safe);
    }

    /// P5: every new mod names commands of the table, and the texts still
    /// to come are only keys of mods, groups and choices there are.
    #[test]
    fn the_new_mods_and_their_pending_texts_line_up() {
        for key in TEXTS_PENDING {
            let known = MODS.iter().any(|m| *key == format!("mods.{}.label", m.key) || *key == format!("mods.{}.about", m.key))
                || GROUPS.iter().any(|g| g.key() == *key)
                || *key == "mods.group.recent"
                || WINDOW_PLACES.contains(key)
                || WINDOW_PADS.contains(key);
            assert!(known, "{key} is nothing's");
        }
        for (key, n) in [
            ("wanted_cap", 8),
            ("health_recharge", RECHARGES.len()),
            ("advance_hours", ADVANCE_HOURS.len()),
            ("traffic_density", DENSITIES.len()),
            ("ped_density", DENSITIES.len()),
            ("rain_level", RAIN_LEVELS.len()),
            ("wind", WIND_SPEEDS.len()),
            ("enemy_damage", ENEMY_DAMAGE.len()),
            ("window_scale", WINDOW_SCALE_OF.len()),
            ("window_opacity", WINDOW_OPACITY_OF.len()),
            ("window_place", WINDOW_PLACE_FILE.len()),
        ] {
            assert_eq!(choice_count(index_of(key).unwrap(), &[0; 128]), n, "{key}");
        }
        assert!(not_yet(index_of("enemy_damage").unwrap()), "M-M11 waits for the test run");
        // A mod whose command is missing is unavailable, never a panic.
        let none = usable(&vec![true; MODS.len()], &|n| n != "CANCEL_ALL_POLICE_REPORTS");
        assert!(!none[index_of("police_radio_off").unwrap()]);
        assert!(none[index_of("no_cam_shake").unwrap()]);
    }
}
