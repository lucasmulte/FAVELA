//! The title's script commands ("natives") the mods call, and where each
//! one's handler is in the image as it is in memory.
//!
//! A handler is found by what it carries, not by a fixed place: every one
//! begins by testing its count of arguments (`cmp dword [rcx+10h], 0`), and
//! on its error path writes its own 64-bit hash with `mov rcx, imm64`
//! (`48 B9 <hash>`). So the image's code is searched once for those bytes,
//! and the function each lies in is read from the image's own table of
//! functions (`.pdata`). A hash found in no function, or in more than one,
//! or a function that does not begin as a handler does, is no handler: the
//! mods that need it are off. This holds across builds where fixed places
//! do not.
//!
//! Names, hashes and sizes (in 8-byte cells: an entity reference and a
//! vector take two) are from the GTA VI NativeDB of ScriptHook VI
//! (<https://github.com/modpapi/scripthook-vi>, `nativedb/db/1794606036`),
//! licensed under CC BY 4.0; only the entries below are taken, unchanged.
//! The search is FAVELA's own (2026-12-13); checked against the user's copy
//! of build 1.0.2.1 offline, it finds 6,816 of the database's 6,829
//! handlers, each at the place the database gives, and no other.

use std::collections::HashMap;
use std::sync::OnceLock;

/// A script command: its name, its hash, and how many cells it takes and gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Native {
    pub name: &'static str,
    pub hash: u64,
    pub args: u32,
    pub results: u32,
}

/// The commands the mods call (ScriptHook VI's NativeDB, CC BY 4.0).
pub const NATIVES: &[Native] = &[
    Native { name: "PLAYER_PED_ID", hash: 0x6471_F11F_F69D_8A77, args: 0, results: 2 },
    Native { name: "GET_ENTITY_COORDS", hash: 0x6C66_0BB2_5792_A0F9, args: 3, results: 2 },
    Native { name: "GET_ENTITY_HEALTH", hash: 0x158C_3F08_7DC9_7878, args: 2, results: 1 },
    Native { name: "GET_ENTITY_MAX_HEALTH", hash: 0x92E8_F3C3_EA28_A89F, args: 3, results: 1 },
    Native { name: "GET_CLOCK_HOURS", hash: 0x3D4E_6E66_37D3_0DF7, args: 0, results: 1 },
    Native { name: "GET_CLOCK_MINUTES", hash: 0x47DC_2440_B1E9_DDCE, args: 0, results: 1 },
    Native { name: "GET_GAME_TIMER", hash: 0x582C_0998_B098_1713, args: 0, results: 1 },
    Native { name: "GET_PLAYER_WANTED_LEVEL", hash: 0xF674_0262_543A_CD06, args: 2, results: 1 },
    Native { name: "GET_PLAYERS_LAST_VEHICLE", hash: 0xF4F4_E615_D069_188D, args: 0, results: 2 },
    Native { name: "IS_PED_IN_ANY_VEHICLE", hash: 0xE2DA_35F4_6685_4298, args: 5, results: 1 },
    Native { name: "GET_ENTITY_SPEED", hash: 0x5ACC_207E_0494_5AEF, args: 2, results: 1 },
    Native { name: "GET_CLOSEST_VEHICLE", hash: 0xC9BA_E7E4_AD0B_A2FC, args: 5, results: 2 },
    Native { name: "GET_ENTITY_MODEL", hash: 0x6DEF_2C9A_2589_560C, args: 2, results: 1 },
    Native { name: "DOES_ENTITY_EXIST", hash: 0xD1F0_E988_2BD4_2914, args: 2, results: 1 },
    Native { name: "SET_PED_INTO_VEHICLE", hash: 0x61E3_F9C2_08A4_F29D, args: 5, results: 0 },
    Native { name: "SET_PED_CAN_RAGDOLL", hash: 0xA95A_B1D5_4ED7_C88F, args: 3, results: 0 },
    Native { name: "SET_POLICE_IGNORE_PLAYER", hash: 0x3CDC_5451_252F_7504, args: 3, results: 0 },
    Native { name: "SET_EVERYONE_IGNORE_PLAYER", hash: 0x76DA_47AD_CB9C_F589, args: 3, results: 0 },
    Native { name: "MODIFY_VEHICLE_TOP_SPEED", hash: 0x8B35_3295_CA52_6C73, args: 3, results: 0 },
    Native { name: "SET_VEHICLE_ENGINE_ON", hash: 0x3465_D187_49B3_05EB, args: 5, results: 0 },
    Native { name: "SET_VEHICLE_FIXED", hash: 0x562E_51A9_867E_ED7D, args: 2, results: 0 },
    Native { name: "SET_VEHICLE_DIRT_LEVEL", hash: 0x116E_A2F5_8A73_CB9F, args: 3, results: 0 },
    Native { name: "SET_VEHICLE_TYRES_CAN_BURST", hash: 0xCAEF_901A_142F_5B16, args: 3, results: 0 },
    Native { name: "SET_VEHICLE_DOORS_LOCKED", hash: 0xF8A2_AA26_6908_7595, args: 3, results: 0 },
    Native { name: "SET_VEHICLE_HAS_BEEN_OWNED_BY_PLAYER", hash: 0x12C6_863A_44A5_C057, args: 3, results: 0 },
    Native { name: "SET_PED_CAN_BE_KNOCKED_OFF_VEHICLE", hash: 0xE4B8_83B7_859A_CA96, args: 3, results: 0 },
    Native { name: "GET_VEHICLE_ENGINE_HEALTH", hash: 0xBC4D_DF7E_6F24_0053, args: 2, results: 1 },
    Native { name: "SET_ENTITY_VISIBLE", hash: 0x37B2_7ED0_E86B_4B03, args: 3, results: 0 },
    Native { name: "SET_TIME_SCALE", hash: 0xAF7A_B7A9_697D_509F, args: 1, results: 0 },
    Native { name: "GET_PLAYER_INDEX", hash: 0x26A8_372B_B81C_7A4F, args: 0, results: 1 },
    Native { name: "REQUEST_MODEL", hash: 0x9DB9_03CF_05D7_01C5, args: 2, results: 0 },
    Native { name: "HAS_MODEL_LOADED", hash: 0x622A_2E49_ED7C_4747, args: 1, results: 1 },
    Native { name: "IS_MODEL_VALID", hash: 0xF848_F103_C6D3_7271, args: 1, results: 1 },
    Native { name: "IS_MODEL_A_PED", hash: 0x292E_8225_3C0F_6216, args: 1, results: 1 },
    Native { name: "SET_MODEL_AS_NO_LONGER_NEEDED", hash: 0xD742_B065_B526_9106, args: 1, results: 0 },
    Native { name: "SET_PLAYER_MODEL", hash: 0x895C_EAF9_12BF_C7FF, args: 3, results: 0 },
    Native { name: "SET_VEHICLE_GRAVITY", hash: 0x588A_DBCC_60B3_3179, args: 3, results: 0 },
    // (A guide name: a scale per bone of the person, kept in one of its
    // components; bone 0 is its root. Vector3: two cells.)
    Native { name: "_SET_PED_RAGDOLL_BONE_SCALE", hash: 0x703C_39E5_3E85_6B33, args: 5, results: 0 },
    // P5 (F10 input plan, 16/12; B46, M-M2 to M-M11): from the same database,
    // the cells of each as its `vi.cells` and `vi.retc` give them.
    Native { name: "SET_PED_AS_NO_LONGER_NEEDED", hash: 0xC9AB_631C_DA6A_22BD, args: 1, results: 0 },
    Native { name: "DELETE_PED", hash: 0x066C_9A3A_33F1_0EBF, args: 1, results: 0 },
    Native { name: "SET_MAX_WANTED_LEVEL", hash: 0x11DC_91E6_D75B_42D3, args: 1, results: 0 },
    Native { name: "GET_MAX_WANTED_LEVEL", hash: 0x1D48_67B5_2FB3_052E, args: 0, results: 1 },
    Native { name: "CANCEL_ALL_POLICE_REPORTS", hash: 0x898F_4E90_4B06_F050, args: 0, results: 0 },
    Native { name: "SET_CREATE_RANDOM_COPS", hash: 0xFDB2_AC92_EFD1_974D, args: 1, results: 0 },
    Native { name: "SET_PLAYER_HEALTH_RECHARGE_MULTIPLIER", hash: 0x1430_8F21_7766_3DBB, args: 2, results: 0 },
    Native { name: "STOP_GAMEPLAY_CAM_SHAKING", hash: 0x6F04_9A06_1F21_BC2D, args: 1, results: 0 },
    Native { name: "SET_GAMEPLAY_CAM_SHAKE_AMPLITUDE", hash: 0x3B5B_B7C7_A8F1_CA0A, args: 1, results: 0 },
    Native { name: "IS_VEHICLE_SEAT_FREE", hash: 0x355B_131B_1FAD_3E4E, args: 3, results: 1 },
    Native { name: "GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS", hash: 0xEA19_D1F9_563A_A0E3, args: 2, results: 1 },
    Native { name: "PAUSE_CLOCK", hash: 0x6D40_C881_B2E5_A6F3, args: 2, results: 0 },
    Native { name: "ADD_TO_CLOCK_TIME", hash: 0x88FE_2CC9_5483_DAE3, args: 3, results: 0 },
    Native { name: "SET_PED_DENSITY_MULTIPLIER_THIS_FRAME", hash: 0x20E1_0293_D13A_DD21, args: 1, results: 0 },
    Native { name: "SET_SCENARIO_PED_DENSITY_MULTIPLIER_THIS_FRAME", hash: 0x5E3F_C767_85AA_9EBC, args: 1, results: 0 },
    Native { name: "SET_RANDOM_TRAINS", hash: 0x817D_5675_EEA9_3911, args: 1, results: 0 },
    Native { name: "SET_RAIN", hash: 0xD97C_F029_E6C2_03FA, args: 1, results: 0 },
    Native { name: "SET_WIND_SPEED", hash: 0x23FB_5660_2FF3_D27D, args: 1, results: 0 },
    Native { name: "FORCE_LIGHTNING_FLASH", hash: 0xAEF0_5F7F_C962_4A4D, args: 0, results: 0 },
    Native { name: "CLEAR_OVERRIDE_WEATHER", hash: 0x9001_C33C_7F5C_670E, args: 0, results: 0 },
    Native { name: "SET_AI_MELEE_WEAPON_DAMAGE_MODIFIER", hash: 0x22BE_8DAB_99B9_F212, args: 1, results: 0 },
    Native { name: "RESET_AI_MELEE_WEAPON_DAMAGE_MODIFIER", hash: 0x2E29_C3C0_B91A_9583, args: 0, results: 0 },
];

/// The commands only the benchmark's camera route calls (FAVELA 14/12,
/// `crate::bench`): looked for only when a route runs ([`bench_handlers`]),
/// so a game without `LARP_BENCH_ROUTE` searches for [`NATIVES`] alone, as
/// before. Same source and licence (ScriptHook VI's NativeDB, CC BY 4.0;
/// each entry's cells as its `vi` record gives them for build 1.0.2.1). Two
/// names are not the database's: 0x63C1863CA574FEE6 is listed there as
/// `NEW_LOAD_SCENE_STOP` and is the load scene's real stop by VISE's
/// reading (letilav0/VISE, MIT, `docs/re-deep/cam-hud-streaming-1.0.2.1.md`
/// §3); 0xA1EA197B49682366 has no name there and is VISE's
/// `_SET_SHOW_MINIMAP_OVERRIDE` (the same handler address).
pub const BENCH_NATIVES: &[Native] = &[
    Native { name: "CREATE_CAMERA", hash: 0x15B9_93B9_A832_0786, args: 2, results: 1 },
    Native { name: "SET_CAM_COORD", hash: 0x611B_6219_0611_82BE, args: 4, results: 0 },
    Native { name: "SET_CAM_ROT", hash: 0xF528_78E6_9C20_597E, args: 5, results: 0 },
    Native { name: "SET_CAM_FOV", hash: 0x7726_2BD6_D899_91A6, args: 2, results: 0 },
    Native { name: "SET_CAM_ACTIVE", hash: 0x9EC7_FF37_78D6_A435, args: 2, results: 0 },
    Native { name: "RENDER_SCRIPT_CAMS", hash: 0x1B6B_D1B0_CCD7_EE98, args: 6, results: 0 },
    Native { name: "DESTROY_CAM", hash: 0x2802_AEBA_B198_1F49, args: 2, results: 0 },
    Native { name: "DOES_CAM_EXIST", hash: 0x89B0_28FB_EAC5_2BA8, args: 1, results: 1 },
    Native { name: "IS_CAM_RENDERING", hash: 0x3AC9_2C60_BBEA_0759, args: 1, results: 1 },
    Native { name: "GET_CAM_COORD", hash: 0xD560_FCBB_94ED_0EE3, args: 1, results: 2 },
    Native { name: "GET_CAM_ROT", hash: 0xDAB1_8776_6406_94A8, args: 2, results: 2 },
    Native { name: "GET_FINAL_RENDERED_CAM_COORD", hash: 0x13D4_BE90_ACAD_1FDA, args: 0, results: 2 },
    Native { name: "GET_FINAL_RENDERED_CAM_ROT", hash: 0x7A22_D935_9FD9_7A42, args: 1, results: 2 },
    Native { name: "GET_FINAL_RENDERED_CAM_FOV", hash: 0xE1AF_7095_FB50_8868, args: 0, results: 1 },
    Native { name: "GET_GAMEPLAY_CAM_COORD", hash: 0xF467_A691_A6AC_DFDF, args: 0, results: 2 },
    Native { name: "GET_GAMEPLAY_CAM_ROT", hash: 0xA7D6_A859_FDAD_2D4A, args: 1, results: 2 },
    Native { name: "IS_GAMEPLAY_CAM_RENDERING", hash: 0xB7CB_1BED_799F_158E, args: 0, results: 1 },
    Native { name: "SET_FOCUS_POS_AND_VEL", hash: 0x99BA_BF1D_DA09_1077, args: 4, results: 0 },
    Native { name: "CLEAR_FOCUS", hash: 0x1B6C_1041_7933_5083, args: 0, results: 0 },
    Native { name: "REQUEST_COLLISION_AT_COORD", hash: 0x9D5F_CC36_F5C8_DF0E, args: 2, results: 0 },
    Native { name: "NEW_LOAD_SCENE_START_SPHERE", hash: 0x40D0_E830_AEC0_755A, args: 4, results: 1 },
    Native { name: "LOAD_SCENE_STOP", hash: 0x63C1_863C_A574_FEE6, args: 0, results: 0 },
    Native { name: "IS_LOAD_SCENE_LOADED", hash: 0xA3F8_F868_F6F6_08E4, args: 0, results: 1 },
    Native { name: "IS_PLAYER_SWITCH_IN_PROGRESS", hash: 0xAD68_86E2_12DF_34E0, args: 0, results: 1 },
    Native { name: "SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME", hash: 0x03D8_4ECC_9F9C_8B14, args: 1, results: 0 },
    Native { name: "SET_RANDOM_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME", hash: 0x6F1E_15F3_E06E_2BBB, args: 1, results: 0 },
    Native { name: "SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME", hash: 0xC729_E2B5_0120_5689, args: 1, results: 0 },
    // (A scene's anchor, `crate::bench::anchor`: the heading in radians, as NATIVEDB.md read it
    // in game; the others only read.)
    Native { name: "SET_ENTITY_HEADING", hash: 0xBA3B_9AE4_30D4_63F9, args: 3, results: 0 },
    Native { name: "GET_ENTITY_HEADING", hash: 0x91D0_AAF8_3DCF_226A, args: 2, results: 1 },
    Native { name: "GET_INTERIOR_FROM_ENTITY", hash: 0xA89B_909E_4BE8_9767, args: 2, results: 1 },
    Native { name: "IS_VALID_INTERIOR", hash: 0xA608_6093_FE83_E4CE, args: 1, results: 1 },
    Native { name: "IS_INTERIOR_READY", hash: 0x2BA2_4037_6BEA_9F2D, args: 1, results: 1 },
    Native { name: "GET_ROOM_KEY_FROM_ENTITY", hash: 0x14AD_5039_F891_B91F, args: 2, results: 1 },
    Native { name: "_SET_SHOW_MINIMAP_OVERRIDE", hash: 0xA1EA_197B_4968_2366, args: 1, results: 0 },
];

/// The command named `name` ([`NATIVES`], then [`BENCH_NATIVES`]).
pub fn native(name: &str) -> Option<&'static Native> {
    NATIVES.iter().chain(BENCH_NATIVES).find(|n| n.name == name)
}

/// How a handler begins: `cmp dword [rcx+10h], 0` (its count of arguments).
const HANDLER_START: [u8; 4] = [0x83, 0x79, 0x10, 0x00];
/// How far into a handler that test may be (after its pushes).
const START_WITHIN: usize = 0x20;
/// `mov rcx, imm64`.
const MOV_RCX: [u8; 2] = [0x48, 0xB9];
/// How much of the code is read at a time.
const CHUNK: usize = 1 << 20;

/// Reads memory: false where it is not readable.
pub type Read<'a> = &'a dyn Fn(usize, &mut [u8]) -> bool;

fn number(read: Read, at: usize, n: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    read(at, &mut b[..n]).then(|| u64::from_le_bytes(b))
}

/// What of a PE image the search needs: its code (place and size, from
/// the image's base) and its table of functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    code: (usize, usize),
    pdata: (usize, usize),
}

fn layout(read: Read, base: usize) -> Option<Layout> {
    if number(read, base, 2)? != 0x5A4D {
        return None;
    }
    let pe = base + number(read, base + 0x3C, 4)? as usize;
    if number(read, pe, 4)? != 0x4550 {
        return None;
    }
    let sections = number(read, pe + 6, 2)? as usize;
    let optional = pe + 24;
    let optional_len = number(read, pe + 20, 2)? as usize;
    // PE32+ only, with an exception directory (the fourth).
    if number(read, optional, 2)? != 0x20B || number(read, optional + 108, 4)? < 4 {
        return None;
    }
    let pdata = (number(read, optional + 112 + 3 * 8, 4)? as usize, number(read, optional + 112 + 3 * 8 + 4, 4)? as usize);
    let mut code = None;
    for i in 0..sections.min(96) {
        let s = optional + optional_len + 40 * i;
        let mut name = [0u8; 8];
        if !read(s, &mut name) {
            return None;
        }
        if &name[..5] == b".text" {
            code = Some((number(read, s + 12, 4)? as usize, number(read, s + 8, 4)? as usize));
            break;
        }
    }
    let code = code?;
    (pdata.0 != 0 && pdata.1 >= 12 && code.1 != 0).then_some(Layout { code, pdata })
}

/// Every place in `code` (at `code_at` in the image) where `mov rcx, imm64`
/// loads one of `wanted`: the hash, and where (from the image's base).
fn loads(read: Read, base: usize, code: (usize, usize), wanted: &[u64]) -> Vec<(u64, usize)> {
    let mut found = Vec::new();
    let (start, len) = code;
    let mut buf = vec![0u8; CHUNK + 9];
    let mut at = 0;
    while at < len {
        let n = (len - at).min(CHUNK + 9);
        if read(base + start + at, &mut buf[..n]) {
            let b = &buf[..n];
            let mut i = 0;
            while i + 10 <= n {
                match b[i..n - 9].iter().position(|&x| x == MOV_RCX[0]) {
                    None => break,
                    Some(k) => i += k,
                }
                if b[i + 1] == MOV_RCX[1] {
                    let h = u64::from_le_bytes(std::array::from_fn(|k| b[i + 2 + k]));
                    if wanted.contains(&h) {
                        found.push((h, start + at + i));
                    }
                }
                i += 1;
            }
        }
        at += CHUNK;
    }
    found
}

/// The function that place `rva` lies in, by the image's table of functions
/// (a chained entry followed to its first): where it begins.
fn function_of(read: Read, base: usize, pdata: (usize, usize), rva: usize) -> Option<usize> {
    let entry = |i: usize| -> Option<(usize, usize, usize)> {
        let at = base + pdata.0 + 12 * i;
        Some((number(read, at, 4)? as usize, number(read, at + 4, 4)? as usize, number(read, at + 8, 4)? as usize))
    };
    let count = pdata.1 / 12;
    let (mut lo, mut hi) = (0, count);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if entry(mid)?.0 <= rva {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let (mut begin, end, mut unwind) = entry(lo.checked_sub(1)?)?;
    if rva >= end {
        return None;
    }
    // UNW_FLAG_CHAININFO: the entry continues another; its first is the function.
    for _ in 0..8 {
        let flags = number(read, base + unwind, 1)? as u8 >> 3;
        if flags & 4 == 0 {
            break;
        }
        let codes = number(read, base + unwind + 2, 1)? as usize;
        let chained = base + unwind + 4 + 2 * ((codes + 1) & !1);
        begin = number(read, chained, 4)? as usize;
        unwind = number(read, chained + 8, 4)? as usize;
    }
    Some(begin)
}

/// Whether the function at `rva` begins as a handler does.
fn begins_as_handler(read: Read, base: usize, rva: usize) -> bool {
    let mut b = [0u8; START_WITHIN + 4];
    read(base + rva, &mut b) && b.windows(4).any(|w| w == HANDLER_START)
}

/// The handlers of `natives` in the image at `base`, by name, as places from
/// the base: only those found once, in a function that begins as a handler.
pub fn find(read: Read, base: usize, natives: &[Native]) -> HashMap<&'static str, usize> {
    let Some(l) = layout(read, base) else { return HashMap::new() };
    let wanted: Vec<u64> = natives.iter().map(|n| n.hash).collect();
    let mut functions: HashMap<u64, Vec<usize>> = HashMap::new();
    for (hash, at) in loads(read, base, l.code, &wanted) {
        let f = function_of(read, base, l.pdata, at);
        let list = functions.entry(hash).or_default();
        // (None counts as a function of its own: a load in no function is no handler.)
        let f = f.unwrap_or(usize::MAX);
        if !list.contains(&f) {
            list.push(f);
        }
    }
    natives
        .iter()
        .filter_map(|n| match functions.get(&n.hash).map(Vec::as_slice) {
            Some(&[f]) if f != usize::MAX && begins_as_handler(read, base, f) => Some((n.name, f)),
            _ => None,
        })
        .collect()
}

static FOUND: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();

/// The handlers of [`NATIVES`] in the title's image at `base`, looked for
/// once (the first call searches the code: a fraction of a second); said
/// in the log.
pub fn handlers(base: usize) -> &'static HashMap<&'static str, usize> {
    FOUND.get_or_init(|| {
        let started = std::time::Instant::now();
        let found = find(&crate::mods::here, base, NATIVES);
        let missing: Vec<&str> = NATIVES.iter().filter(|n| !found.contains_key(n.name)).map(|n| n.name).collect();
        println!(
            "mods           natives: {} of {} handlers found by their own hash ({} ms){}",
            found.len(),
            NATIVES.len(),
            started.elapsed().as_millis(),
            if missing.is_empty() { String::new() } else { format!("; not found: {}", missing.join(", ")) }
        );
        found
    })
}

static BENCH_FOUND: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();

/// The handlers of [`BENCH_NATIVES`], looked for once, by the benchmark's
/// route only (said in the log as [`handlers`] says its own).
pub fn bench_handlers(base: usize) -> &'static HashMap<&'static str, usize> {
    BENCH_FOUND.get_or_init(|| {
        let started = std::time::Instant::now();
        let found = find(&crate::mods::here, base, BENCH_NATIVES);
        let missing: Vec<&str> = BENCH_NATIVES.iter().filter(|n| !found.contains_key(n.name)).map(|n| n.name).collect();
        tracing::info!(
            target: "larp_gpu::host",
            "bench: natives: {} of {} camera route handlers found by their own hash ({} ms){}",
            found.len(),
            BENCH_NATIVES.len(),
            started.elapsed().as_millis(),
            if missing.is_empty() { String::new() } else { format!("; not found: {}", missing.join(", ")) }
        );
        found
    })
}

/// The handler of `name`, if [`handlers`] (or [`bench_handlers`]) has looked
/// and found it.
pub fn handler(name: &str) -> Option<usize> {
    FOUND.get().and_then(|f| f.get(name).copied()).or_else(|| BENCH_FOUND.get().and_then(|f| f.get(name).copied()))
}

/// Whether [`handlers`] has looked yet.
pub fn looked() -> bool {
    FOUND.get().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small PE32+ image: a `.text` with three handlers and a function
    /// that is none, and its table of functions.
    struct Image {
        bytes: Vec<u8>,
    }

    const TEXT: usize = 0x1000;
    const PDATA: usize = 0x3000;
    const UNWIND: usize = 0x3800;

    fn put(b: &mut [u8], at: usize, v: &[u8]) {
        b[at..at + v.len()].copy_from_slice(v);
    }

    fn image(functions: &[(usize, usize, Vec<u8>)], chained: Option<(usize, usize, usize)>) -> Image {
        let mut b = vec![0xCCu8; 0x4000];
        put(&mut b, 0, b"MZ");
        put(&mut b, 0x3C, &0x80u32.to_le_bytes());
        put(&mut b, 0x80, b"PE\0\0");
        put(&mut b, 0x86, &1u16.to_le_bytes());
        put(&mut b, 0x80 + 20, &0xF0u16.to_le_bytes());
        let opt = 0x80 + 24;
        put(&mut b, opt, &0x20Bu16.to_le_bytes());
        put(&mut b, opt + 108, &16u32.to_le_bytes());
        let mut entries: Vec<(usize, usize, usize)> = functions.iter().map(|(at, len, _)| (*at, at + len, UNWIND)).collect();
        if let Some(c) = chained {
            entries.push(c);
        }
        entries.sort();
        put(&mut b, opt + 112 + 24, &(PDATA as u32).to_le_bytes());
        put(&mut b, opt + 112 + 28, &((entries.len() * 12) as u32).to_le_bytes());
        let s = opt + 0xF0;
        put(&mut b, s, b".text\0\0\0");
        put(&mut b, s + 8, &0x1000u32.to_le_bytes());
        put(&mut b, s + 12, &(TEXT as u32).to_le_bytes());
        for (at, _, code) in functions {
            put(&mut b, *at, code);
        }
        for (i, (begin, end, unwind)) in entries.iter().enumerate() {
            put(&mut b, PDATA + 12 * i, &(*begin as u32).to_le_bytes());
            put(&mut b, PDATA + 12 * i + 4, &(*end as u32).to_le_bytes());
            put(&mut b, PDATA + 12 * i + 8, &(*unwind as u32).to_le_bytes());
        }
        // A plain unwind record (version 1, no flags) and a chained one.
        put(&mut b, UNWIND, &[1, 0, 0, 0]);
        put(&mut b, UNWIND + 0x40, &[1 | (4 << 3), 0, 0, 0]);
        Image { bytes: b }
    }

    fn reader(img: &Image) -> impl Fn(usize, &mut [u8]) -> bool + '_ {
        move |at, into| {
            let at = at.wrapping_sub(BASE);
            match img.bytes.get(at..at + into.len()) {
                Some(src) => {
                    into.copy_from_slice(src);
                    true
                }
                None => false,
            }
        }
    }

    const BASE: usize = 0x7000_0000;

    fn handler_code(hash: u64) -> Vec<u8> {
        let mut c = vec![0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x83, 0x79, 0x10, 0x00, 0x78, 0x10];
        c.extend_from_slice(&[0x90; 0x10]);
        c.extend_from_slice(&MOV_RCX);
        c.extend_from_slice(&hash.to_le_bytes());
        c.extend_from_slice(&[0xC3]);
        c
    }

    fn natives() -> [Native; 4] {
        [
            Native { name: "A", hash: 0x1111_2222_3333_4444, args: 0, results: 0 },
            Native { name: "B", hash: 0x5555_6666_7777_8888, args: 0, results: 0 },
            Native { name: "C", hash: 0x9999_AAAA_BBBB_CCCC, args: 0, results: 0 },
            Native { name: "D", hash: 0xDDDD_EEEE_FFFF_0000, args: 0, results: 0 },
        ]
    }

    #[test]
    fn a_handler_is_found_by_its_hash_in_the_function_it_lies_in() {
        let n = natives();
        let mut not_handler = vec![0x90; 0x10];
        not_handler.extend_from_slice(&MOV_RCX);
        not_handler.extend_from_slice(&n[2].hash.to_le_bytes());
        let img = image(
            &[
                (0x1000, 0x40, handler_code(n[0].hash)),
                (0x1100, 0x40, handler_code(n[1].hash)),
                (0x1200, 0x40, not_handler),
                // D twice, in two functions: no handler.
                (0x1300, 0x40, handler_code(n[3].hash)),
                (0x1400, 0x40, handler_code(n[3].hash)),
            ],
            None,
        );
        let found = find(&reader(&img), BASE, &n);
        assert_eq!(found.get("A"), Some(&0x1000));
        assert_eq!(found.get("B"), Some(&0x1100));
        // C lies in a function that does not begin as a handler; D in two.
        assert_eq!(found.get("C"), None);
        assert_eq!(found.get("D"), None);
    }

    #[test]
    fn a_chained_entry_is_followed_to_its_function() {
        let n = natives();
        // The hash in a cold block of its own (0x1800..0x1840), whose entry chains to 0x1000.
        let mut cold = vec![0x90; 4];
        cold.extend_from_slice(&MOV_RCX);
        cold.extend_from_slice(&n[0].hash.to_le_bytes());
        let mut img = image(&[(0x1000, 0x40, handler_code(n[1].hash)), (0x1800, 0x40, cold)], None);
        // Make 0x1800's entry chained: its unwind record says so, and names 0x1000.
        let pd = PDATA + 12; // second entry (sorted: 0x1000, 0x1800)
        put(&mut img.bytes, pd + 8, &((UNWIND + 0x40) as u32).to_le_bytes());
        put(&mut img.bytes, UNWIND + 0x44, &0x1000u32.to_le_bytes());
        put(&mut img.bytes, UNWIND + 0x48, &0x1040u32.to_le_bytes());
        put(&mut img.bytes, UNWIND + 0x4C, &(UNWIND as u32).to_le_bytes());
        let found = find(&reader(&img), BASE, &n);
        assert_eq!(found.get("A"), Some(&0x1000));
    }

    #[test]
    fn what_is_no_pe_image_has_no_handlers() {
        let n = natives();
        let mut img = image(&[(0x1000, 0x40, handler_code(n[0].hash))], None);
        img.bytes[0] = b'X';
        assert!(find(&reader(&img), BASE, &n).is_empty());
        assert!(find(&|_, _| false, BASE, &n).is_empty());
    }

    #[test]
    fn every_native_is_there_once_with_its_cells() {
        let mut names = std::collections::HashSet::new();
        let mut hashes = std::collections::HashSet::new();
        for n in NATIVES.iter().chain(BENCH_NATIVES) {
            assert!(names.insert(n.name), "{} twice", n.name);
            assert!(hashes.insert(n.hash), "{} hash twice", n.name);
            assert!(n.args <= 32 && n.results <= 8, "{}", n.name);
        }
        assert_eq!(native("PLAYER_PED_ID").map(|n| n.results), Some(2));
        // (The camera's trailing flag cells, build 1.0.2.1's: VISE §1.2.)
        assert_eq!(native("SET_CAM_COORD").map(|n| n.args), Some(4));
        assert_eq!(native("SET_CAM_ROT").map(|n| n.args), Some(5));
        assert_eq!(native("GET_FINAL_RENDERED_CAM_COORD").map(|n| n.results), Some(2));
    }

    /// P5: the commands the new mods call, each with the hash and cells of
    /// the local NativeDB (`integ/mods-1213/shvi/natives.json`, build
    /// 1.0.2.1: `argc` as the sum of `vi.cells`, `retc`).
    #[test]
    fn natives_novas_com_celulas_do_nativedb() {
        const DB: [(&str, u64, u32, u32); 22] = [
            ("SET_PED_AS_NO_LONGER_NEEDED", 0xC9AB_631C_DA6A_22BD, 1, 0),
            ("DELETE_PED", 0x066C_9A3A_33F1_0EBF, 1, 0),
            ("SET_MAX_WANTED_LEVEL", 0x11DC_91E6_D75B_42D3, 1, 0),
            ("GET_MAX_WANTED_LEVEL", 0x1D48_67B5_2FB3_052E, 0, 1),
            ("CANCEL_ALL_POLICE_REPORTS", 0x898F_4E90_4B06_F050, 0, 0),
            ("SET_CREATE_RANDOM_COPS", 0xFDB2_AC92_EFD1_974D, 1, 0),
            ("SET_PLAYER_HEALTH_RECHARGE_MULTIPLIER", 0x1430_8F21_7766_3DBB, 2, 0),
            ("STOP_GAMEPLAY_CAM_SHAKING", 0x6F04_9A06_1F21_BC2D, 1, 0),
            ("SET_GAMEPLAY_CAM_SHAKE_AMPLITUDE", 0x3B5B_B7C7_A8F1_CA0A, 1, 0),
            ("IS_VEHICLE_SEAT_FREE", 0x355B_131B_1FAD_3E4E, 3, 1),
            ("GET_VEHICLE_MAX_NUMBER_OF_PASSENGERS", 0xEA19_D1F9_563A_A0E3, 2, 1),
            ("PAUSE_CLOCK", 0x6D40_C881_B2E5_A6F3, 2, 0),
            ("ADD_TO_CLOCK_TIME", 0x88FE_2CC9_5483_DAE3, 3, 0),
            ("SET_PED_DENSITY_MULTIPLIER_THIS_FRAME", 0x20E1_0293_D13A_DD21, 1, 0),
            ("SET_SCENARIO_PED_DENSITY_MULTIPLIER_THIS_FRAME", 0x5E3F_C767_85AA_9EBC, 1, 0),
            ("SET_RANDOM_TRAINS", 0x817D_5675_EEA9_3911, 1, 0),
            ("SET_RAIN", 0xD97C_F029_E6C2_03FA, 1, 0),
            ("SET_WIND_SPEED", 0x23FB_5660_2FF3_D27D, 1, 0),
            ("FORCE_LIGHTNING_FLASH", 0xAEF0_5F7F_C962_4A4D, 0, 0),
            ("CLEAR_OVERRIDE_WEATHER", 0x9001_C33C_7F5C_670E, 0, 0),
            ("SET_AI_MELEE_WEAPON_DAMAGE_MODIFIER", 0x22BE_8DAB_99B9_F212, 1, 0),
            ("RESET_AI_MELEE_WEAPON_DAMAGE_MODIFIER", 0x2E29_C3C0_B91A_9583, 0, 0),
        ];
        for (name, hash, args, results) in DB {
            let n = native(name).unwrap_or_else(|| panic!("{name} is not in the table"));
            assert_eq!((n.hash, n.args, n.results), (hash, args, results), "{name}");
        }
    }
}
