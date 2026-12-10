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

/// What a mod is: held on until switched off, or done once when asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Switch,
    Once,
}

/// The groups the tab shows the mods in, under the favourites ([`rows`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Player,
    Police,
    Vehicle,
    Weapons,
    World,
    Time,
}

/// The groups in the tab's order.
pub const GROUPS: [Group; 6] = [Group::Player, Group::Police, Group::Vehicle, Group::Weapons, Group::World, Group::Time];

impl Group {
    /// Its name's key in the locales.
    pub fn key(self) -> &'static str {
        match self {
            Group::Player => "mods.group.player",
            Group::Police => "mods.group.police",
            Group::Vehicle => "mods.group.vehicle",
            Group::Weapons => "mods.group.weapons",
            Group::World => "mods.group.world",
            Group::Time => "mods.group.time",
        }
    }
}

/// A mod: its key in the locales (`mods.<key>.label`, `mods.<key>.about`),
/// its group, what it is, and the functions it needs.
#[derive(Debug, Clone, Copy)]
pub struct Mod {
    pub key: &'static str,
    pub group: Group,
    pub kind: Kind,
    pub needs: &'static [Site],
}

use sites::*;

/// The mods: what the orders name by their place here ([`Order`]). The menu
/// shows them by [`rows`].
pub const MODS: &[Mod] = &[
    Mod {
        key: "heal",
        group: Group::Player,
        kind: Kind::Once,
        needs: &[PED_REVIVE_DOWNED, PED_SET_DOWNED, PED_SET_HEALTH, PED_GET_MAX_HEALTH, PED_DEATH_STATE],
    },
    Mod { key: "invincible", group: Group::Player, kind: Kind::Switch, needs: &[PED_SET_DAMAGE_MULTIPLIER, PED_COMPONENT_32] },
    Mod {
        key: "infinite_ammo",
        group: Group::Weapons,
        kind: Kind::Switch,
        needs: &[INV_SET_INFINITE_CLIP, INV_SET_INFINITE_AMMO, PED_COMPONENT_15, INVENTORY_GET],
    },
    Mod { key: "infinite_stamina", group: Group::Player, kind: Kind::Switch, needs: &[PED_SET_CONFIG_FLAG] },
    Mod { key: "fast_run", group: Group::Player, kind: Kind::Switch, needs: &[PED_COMPONENT_51] },
    Mod { key: "clear_wanted", group: Group::Police, kind: Kind::Once, needs: &[SET_WANTED, WANTED_COMPONENT] },
    Mod { key: "never_wanted", group: Group::Police, kind: Kind::Switch, needs: &[SET_WANTED, WANTED_COMPONENT, WANTED_SET_MAX_LEVEL] },
    Mod { key: "next_time", group: Group::Time, kind: Kind::Once, needs: &[CLOCK_SET_TIME] },
    Mod { key: "slow_motion", group: Group::Time, kind: Kind::Switch, needs: &[TIME_SCALE_SET] },
    Mod { key: "repair_vehicle", group: Group::Vehicle, kind: Kind::Once, needs: &[VEHICLE_REQUEST_FIX] },
    // (the last is what lets the weather go again at "all off")
    Mod {
        key: "next_weather",
        group: Group::World,
        kind: Kind::Once,
        needs: &[WEATHER_INDEX, WEATHER_RESET_FORCED, WEATHER_SET_NOW_PERSIST, WEATHER_CLEAR_PERSIST],
    },
    Mod { key: "natural_weather", group: Group::World, kind: Kind::Once, needs: &[WEATHER_CLEAR_PERSIST] },
    Mod {
        key: "no_traffic",
        group: Group::World,
        kind: Kind::Switch,
        needs: &[
            CMD_SET_TRAFFIC,
            CMD_SET_TRAFFIC_ID,
            CMD_SET_PARKED,
            CMD_SET_PARKED_ID,
            CMD_RESET_TRAFFIC,
            CMD_RESET_TRAFFIC_ID,
            CMD_RESET_PARKED,
            CMD_RESET_PARKED_ID,
        ],
    },
    Mod {
        key: "clear_area",
        group: Group::World,
        kind: Kind::Once,
        needs: &[
            VEHICLE_DELETE,
            PED_DELETE,
            PED_CAN_BE_DELETED,
            ENTITY_SCRIPT_OWNER,
            VEHICLE_NONRANDOM_OCCUPANT,
            PED_FROM_ID,
            VEHICLE_FROM_ID,
        ],
    },
    // (`VehicleFromEntityId` for the vehicles' pool, which is asked for room)
    Mod {
        key: "spawn_vehicle",
        group: Group::Vehicle,
        kind: Kind::Once,
        needs: &[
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
        ],
    },
    Mod {
        key: "give_weapons",
        group: Group::Weapons,
        kind: Kind::Once,
        needs: &[INVENTORY_GET, ITEMDEF_FIND, WEAPON_INFO_FIND, INV_CAN_ADD_WEAPON, INV_ADD_WEAPON],
    },
    Mod {
        key: "teleport_waypoint",
        group: Group::Player,
        kind: Kind::Once,
        needs: &[WAYPOINT_MGR_READ, HEIGHTMAP_HEIGHT, GROUND_Z_PROBE, COLLISION_REQUEST_AT, ENTITY_SET_POSITION],
    },
    Mod {
        key: "skip_cutscene",
        group: Group::World,
        kind: Kind::Once,
        needs: &[
            ANIM_SCENE_CAN_SKIP,
            ANIM_SCENE_SKIP,
            READ_LOCK_ENTER,
            READ_LOCK_LEAVE,
            ANIM_SCENE_MGR_READ,
            ANIM_SCENE_MGR_LOCK_READ,
        ],
    },
    // Added on 2026-12-10 (FAVELA): what the favourites ask for, and the car.
    Mod {
        key: "infinite_health",
        group: Group::Player,
        kind: Kind::Switch,
        needs: &[PED_SET_HEALTH, PED_GET_MAX_HEALTH, PED_DEATH_STATE],
    },
    Mod { key: "wanted_up", group: Group::Police, kind: Kind::Once, needs: &[SET_WANTED, WANTED_COMPONENT] },
    Mod { key: "wanted_down", group: Group::Police, kind: Kind::Once, needs: &[SET_WANTED, WANTED_COMPONENT] },
    Mod { key: "vehicle_god", group: Group::Vehicle, kind: Kind::Switch, needs: &[HEALTH_COMPONENT_CREATE, HEALTH_COMPONENT] },
    Mod { key: "vehicle_boost", group: Group::Vehicle, kind: Kind::Once, needs: &[PHYSICS_COMPONENT, PHYSICS_SET_VELOCITY] },
    Mod { key: "flip_vehicle", group: Group::Vehicle, kind: Kind::Once, needs: &[CVEHICLE_SET_HEADING, VEHICLE_PLACE_ON_GROUND] },
];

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
/// shown once; an empty group is not shown.
pub fn rows(favorites: &[usize]) -> Vec<Row> {
    let mut rows = Vec::new();
    let pinned: Vec<usize> = favorites.iter().copied().filter(|&i| i < MODS.len()).collect();
    if !pinned.is_empty() {
        rows.push(Row::Header("mods.group.favorites"));
        rows.extend(pinned.iter().map(|&i| Row::Mod(i)));
    }
    for group in GROUPS {
        let rest: Vec<usize> = (0..MODS.len()).filter(|i| MODS[*i].group == group && !pinned.contains(i)).collect();
        if !rest.is_empty() {
            rows.push(Row::Header(group.key()));
            rows.extend(rest.into_iter().map(Row::Mod));
        }
    }
    rows
}

/// The row of a mod after `at` (`down`) or before it, round, past the
/// groups' names; `at` where no row is a mod.
pub fn next_mod_row(rows: &[Row], at: usize, down: bool) -> usize {
    let n = rows.len();
    (1..=n)
        .map(|k| if down { (at + k) % n } else { (at % n.max(1) + 2 * n - k) % n })
        .find(|&r| matches!(rows[r], Row::Mod(_)))
        .unwrap_or(at)
}

/// The cursor `at` on a mod's row: itself, or the next mod's below it.
pub fn mod_row(rows: &[Row], at: usize) -> usize {
    let at = at.min(rows.len().saturating_sub(1));
    match rows.get(at) {
        Some(Row::Mod(_)) | None => at,
        Some(Row::Header(_)) => next_mod_row(rows, at, true),
    }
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
    /// What a deed left held or under way is let go (a weather held, a
    /// vehicle still loading, a teleport waiting for its ground): the menu's
    /// "all off".
    LetGo,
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

/// The mods as they stand, by their place in [`MODS`].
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

/// (`wired`: something takes the orders; with nothing to take it, the order
/// to let go is not given, as no deed was done either.)
fn all_off_in(m: &mut Mods, wired: bool) -> usize {
    let mut n = 0;
    for i in 0..m.on.len() {
        if std::mem::take(&mut m.on[i]) {
            m.orders.push(Order::Set(i, false));
            n += 1;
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
        assert_eq!(press_in(&mut m, switch, true, true), Ok(Order::Set(switch, true)));
        undo_in(&mut m, &[Order::Set(switch, true), Order::Do(once), Order::Set(MODS.len(), true)]);
        assert!(!m.on[switch]);
    }

    #[test]
    fn the_tab_shows_the_favourites_first_then_every_other_mod_once_by_group() {
        let favorites = default_favorites();
        assert_eq!(favorites.len(), DEFAULT_FAVORITES.len(), "a default favourite is no mod");
        let rows = rows(&favorites);
        assert_eq!(rows[0], Row::Header("mods.group.favorites"));
        let mods: Vec<usize> = rows.iter().filter_map(|r| if let Row::Mod(i) = r { Some(*i) } else { None }).collect();
        // The favourites on top, in their order; then each other mod once.
        assert_eq!(&mods[..favorites.len()], favorites.as_slice());
        let mut sorted = mods.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..MODS.len()).collect::<Vec<_>>());
        // A group's name stands over its mods only, and none is empty.
        for (at, row) in rows.iter().enumerate() {
            if let Row::Header(key) = row {
                assert!(matches!(rows.get(at + 1), Some(Row::Mod(_))), "{key} is empty");
                assert!(larp_core::i18n::lookup(key).is_some(), "{key} has no text");
            }
        }
        for g in GROUPS {
            assert!(larp_core::i18n::lookup(g.key()).is_some(), "{} has no text", g.key());
        }
        // No favourites: no such name either.
        assert!(!rows_have_header(&super::rows(&[]), "mods.group.favorites"));
        assert_eq!(super::rows(&[]).iter().filter(|r| matches!(r, Row::Mod(_))).count(), MODS.len());
    }

    fn rows_have_header(rows: &[Row], key: &'static str) -> bool {
        rows.iter().any(|r| *r == Row::Header(key))
    }

    #[test]
    fn the_cursor_stops_on_mods_only_and_goes_round() {
        let rows = rows(&default_favorites());
        let first = mod_row(&rows, 0);
        assert_eq!(first, 1);
        let mut at = first;
        let mut seen = 0;
        for _ in 0..rows.len() * 2 {
            at = next_mod_row(&rows, at, true);
            assert!(matches!(rows[at], Row::Mod(_)));
            seen += 1;
        }
        assert!(seen > 0);
        // Up from the first mod: the last row, round.
        assert_eq!(next_mod_row(&rows, first, false), rows.len() - 1);
        // Down from the last favourite: past the next group's name.
        let last_favourite = DEFAULT_FAVORITES.len();
        assert_eq!(next_mod_row(&rows, last_favourite, true), last_favourite + 2);
        // Past the end, or on a name: the next mod.
        assert!(matches!(rows[mod_row(&rows, 999)], Row::Mod(_)));
        assert_eq!(next_mod_row(&[], 0, true), 0);
        assert_eq!(mod_row(&[], 3), 0);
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
}
