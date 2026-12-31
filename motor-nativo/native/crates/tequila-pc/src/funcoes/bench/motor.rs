//! What the benchmark and the previews ask of this engine and of the title, in one place.
//!
//! The addresses and the order of the calls are the FAVELA engine's that translates the title
//! (`larp-hle`, `mods_engine.rs`, `mods.rs`, `mousehook.rs`, GPL-3.0-or-later), which has them from
//! XTrainerVI (the weather, the teleport's own functions) and VODKA (the season's weather types),
//! both GPL-3.0-or-later. All are of build 1.0.2.1, whose image the PC program runs at the same
//! offsets; each function called is compared by its first bytes at the start ([`check`]) and left
//! alone if it is another's. Reads go through the system: a bad address gives nothing.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use larp_core::i18n;

use super::painel::said;

/// The most frames a second the title's own option offers: that is no limit.
pub(crate) const FRAME_RATE_MOST: u32 = 240;

// ---- The title's memory --------------------------------------------------------------------------

const LOCAL_PLAYER: usize = 0x0AB5_6E38;
const PLAYER_VEHICLE: usize = 0x0AB7_60C8;
const CLOCK_HOUR: usize = 0x0AB5_CDC0 + 0x10;
const PED_POOL: usize = 0x0ABB_6918;
const VEHICLE_POOL: usize = 0x0ABB_E8C8;
const POOL_USED: usize = 0x10;
const ENTITY_POSITION: usize = 0x70;
const ENTITY_FROZEN: usize = 0xE8;
const VTABLE_SET_POSITION: usize = 0x178;

const WEATHER_COUNT: usize = 0x0AB4_5E80;
const WEATHER_FORCED: usize = 0x0AB4_61CC;
/// The title's weather types: where their table is, a record's bytes, where in it the preset's and
/// the kind's name's addresses are, the preset's rain, and the first type of the season's cycle.
const WEATHER_TYPES: usize = 0x0AB4_5EB8;
const WEATHER_TYPE_BYTES: usize = 0x38;
const WEATHER_TYPE_PRESET: usize = 0x28;
const WEATHER_TYPE_KIND: usize = 0x30;
const WEATHER_PRESET_RAIN: usize = 0x18;
const WEATHER_FIRST_SEASON: usize = 17;

/// Farther than this no place of the title's is.
const FAR: f32 = 100_000.0;

/// A function of the title's: its place and its first sixteen bytes' FNV-1a.
struct Site {
    name: &'static str,
    rva: usize,
    hash: u64,
}

const SITES: [Site; 8] = [
    Site { name: "HeightMap_GetHeight", rva: 0x04E7_8810, hash: 0xab54_1d7d_acbd_95c8 },
    Site { name: "GroundZ_Probe", rva: 0x019A_FE80, hash: 0x8d60_9e71_6635_e8a0 },
    Site { name: "Collision_RequestAt", rva: 0x0446_BD00, hash: 0xd8ab_066a_037e_0ce2 },
    Site { name: "Entity_SetPosition", rva: 0x052A_E150, hash: 0xfbcc_3e99_239a_ff6f },
    Site { name: "Weather_Index", rva: 0x01CD_5210, hash: 0x232b_cc33_f19c_c154 },
    Site { name: "Weather_ResetForced", rva: 0x0237_0E20, hash: 0x35f3_24f5_e709_0c50 },
    Site { name: "Weather_SetNowPersist", rva: 0x0237_1E60, hash: 0x042f_02de_d94e_6c94 },
    Site { name: "Weather_ClearPersist", rva: 0x0237_0E70, hash: 0x6ca2_4764_251b_da30 },
];
const HEIGHT: usize = 0;
const GROUND: usize = 1;
const COLLISION: usize = 2;
const SET_POSITION: usize = 3;
const WEATHER_INDEX: usize = 4;
const WEATHER_RESET: usize = 5;
const WEATHER_SET: usize = 6;
const WEATHER_CLEAR: usize = 7;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// Which of [`SITES`] are the title's own, a bit each.
static THERE: AtomicU32 = AtomicU32::new(0);

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

/// The title's functions compared, before any change of ours or of a mod's is in the image.
pub(crate) fn check(base: usize) {
    let mut there = 0;
    for (i, site) in SITES.iter().enumerate() {
        if peek::<[u8; 16]>(base + site.rva).is_some_and(|head| fnv(&head) == site.hash) {
            there |= 1 << i;
        } else {
            tracing::warn!("bench: {} is not at title+{:#x} as known: it is not called", site.name, site.rva);
        }
    }
    THERE.store(there, Ordering::Release);
    BASE.store(base, Ordering::Release);
}

/// The place of a function of [`SITES`] that was compared.
fn site(which: usize) -> Option<usize> {
    let base = base();
    (base != 0 && THERE.load(Ordering::Acquire) & 1 << which != 0).then(|| base + SITES[which].rva)
}

/// The title's image; 0 until [`check`].
pub(crate) fn base() -> usize {
    BASE.load(Ordering::Acquire)
}

/// Reads `T` of the title's memory; none where there is none.
fn peek<T: Copy>(at: usize) -> Option<T> {
    if at < 0x1_0000 {
        return None;
    }
    let mut v = std::mem::MaybeUninit::<T>::uninit();
    let mut got = 0usize;
    // SAFETY: a read of our own process into room of ours; a bad address only fails.
    let ok = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            at as *const _,
            v.as_mut_ptr().cast(),
            size_of::<T>(),
            &mut got,
        )
    };
    // SAFETY: all of it was written; only plain numbers are asked for here.
    (ok != 0 && got == size_of::<T>()).then(|| unsafe { v.assume_init() })
}

/// The same of the image, at an offset.
fn global<T: Copy>(rva: usize) -> Option<T> {
    let base = base();
    if base == 0 { None } else { peek(base + rva) }
}

fn pointer(at: usize) -> Option<usize> {
    peek::<usize>(at).filter(|p| (0x1_0000..0x7fff_ffff_0000).contains(p))
}

fn ped() -> Option<usize> {
    global::<usize>(LOCAL_PLAYER).filter(|p| (0x1_0000..0x7fff_ffff_0000).contains(p))
}

// ---- The player and the world --------------------------------------------------------------------

pub(crate) fn player_present() -> bool {
    ped().is_some()
}

pub(crate) fn player_position() -> Option<[f32; 3]> {
    place_of(peek::<[u8; 16]>(ped()? + ENTITY_POSITION)?)
}

/// A place as the title packs it: x, y and z, then how many 32 m sectors x and y are off by.
fn place_of(b: [u8; 16]) -> Option<[f32; 3]> {
    let f = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let sector = |i: usize| 32.0 * f32::from(i16::from_le_bytes([b[i], b[i + 1]]));
    Some([f(0) + sector(12), f(4) + sector(14), f(8)]).filter(|p| p.iter().all(|v| v.is_finite() && v.abs() < FAR))
}

/// Whether the player is in a vehicle; none where it is not readable.
pub(crate) fn in_vehicle() -> Option<bool> {
    global::<u64>(PLAYER_VEHICLE).map(|v| v != 0)
}

/// Vehicles and people the title has now.
pub(crate) fn population() -> Option<(u64, u64)> {
    let used = |pool: usize| peek::<u32>(pointer(base().checked_add(pool)?)? + POOL_USED).map(u64::from);
    if base() == 0 {
        return None;
    }
    Some((used(VEHICLE_POOL)?, used(PED_POOL)?))
}

/// The title's clock (hour, minute).
pub(crate) fn clock_now() -> Option<(u32, u32)> {
    let hour = global::<u32>(CLOCK_HOUR).filter(|h| *h < 24)?;
    let minute = global::<u32>(CLOCK_HOUR + 4).filter(|m| *m < 60).unwrap_or(0);
    Some((hour, minute))
}

#[repr(C, align(16))]
struct Float4([f32; 4]);

/// The height map's height at (`x`, `y`). On a thread of the title's, as all that follow.
pub(crate) fn ground_map(x: f32, y: f32) -> Option<f32> {
    // SAFETY: the title's function, by its bytes, with what it takes.
    let h = unsafe { std::mem::transmute::<usize, extern "system" fn(f32, f32) -> f32>(site(HEIGHT)?) }(x, y);
    (h.is_finite() && h != 0.0 && h.abs() < FAR).then_some(h)
}

/// The ground loaded under `place`, if any is.
pub(crate) fn ground_under([x, y, z]: [f32; 3]) -> Option<f32> {
    let from = Float4([x, y, z, 0.0]);
    let (mut ground, mut normal) = (0.0f32, Float4([0.0; 4]));
    // SAFETY: as above; each vector lives over the call.
    let probe: extern "system" fn(*const Float4, *mut f32, *mut Float4) -> u8 = unsafe { std::mem::transmute(site(GROUND)?) };
    let found = probe(&from, &mut ground, &mut normal);
    (found != 0 && ground.is_finite() && ground.abs() < FAR).then_some(ground)
}

/// The ground's collision at a place asked for (a request lasts one update).
pub(crate) fn request_collision([x, y, z]: [f32; 3]) {
    let Some(at) = site(COLLISION) else { return };
    let there = Float4([x, y, z, 0.0]);
    // SAFETY: as above.
    let ask: extern "system" fn(*const Float4) = unsafe { std::mem::transmute(at) };
    ask(&there);
}

/// The player held still, or let go; whether that was done.
pub(crate) fn hold_player(still: bool) -> bool {
    let Some(at) = ped().map(|p| p + ENTITY_FROZEN) else { return false };
    let Some(was) = peek::<u8>(at) else { return false };
    let now = if still { was | 1 } else { was & !1 };
    if now != was {
        // SAFETY: a byte of the live player, readable just now, on the title's script thread.
        unsafe { (at as *mut u8).write_volatile(now) };
    }
    true
}

/// The player (on foot) held still and put at `place` with its own function for it, as a teleport
/// puts it. False where it is in a vehicle or is not moved as build 1.0.2.1's is.
pub(crate) fn put_player([x, y, z]: [f32; 3]) -> bool {
    let (Some(ped), Some(set)) = (ped(), site(SET_POSITION)) else { return false };
    if in_vehicle() != Some(false) || pointer(ped).and_then(|table| peek::<usize>(table + VTABLE_SET_POSITION)) != Some(set) {
        return false;
    }
    hold_player(true);
    let place = Float4([x, y, z, 0.0]);
    // SAFETY: the live player, whose own function this is.
    let put: extern "system" fn(usize, *const Float4, u8, u8, u8) = unsafe { std::mem::transmute(set) };
    put(ped, &place, 1, 1, 1);
    true
}

// ---- Whether the title is in play ----------------------------------------------------------------

const UI_FRONTEND_ACTIVE: usize = 0x0984_8C01;
const USER_PAUSE: usize = 0x0ABB_E2E0;
const MENU_PAUSE: usize = 0x0ABB_E2E1;
const SYS_PAUSE: usize = 0x0744_6278;
const EXTRA_PAUSE: usize = 0x0745_3ED0;
const UI_MODAL_MGR: usize = 0x09E2_4DF8;
const UI_HUD_MGR: usize = 0x0999_ABD8;
const HUD_COMPONENT_SHOWN: usize = 0x04DF_8430;
const HUD_MENUS: [(u32, &str); 3] = [(0x01C4_6AD2, "hud_pause_menu"), (0x4CE0_2008, "hud_shop_menu"), (0x2C79_0E9C, "hud_quick_select")];

/// Why the title is not in play now (a pause, a menu, no player); none while it is.
pub(crate) fn pause_cause() -> Option<&'static str> {
    if base() == 0 {
        return Some("no_image");
    }
    let on = |rva: usize| global::<u8>(rva).is_some_and(|b| b != 0);
    for (rva, name) in [(UI_FRONTEND_ACTIVE, "frontend"), (USER_PAUSE, "user_pause"), (MENU_PAUSE, "menu_pause"), (SYS_PAUSE, "sys_pause")] {
        if on(rva) {
            return Some(name);
        }
    }
    if ped().is_none() {
        return Some("no_local_player");
    }
    // (The wheel of weapons does not stop the title.)
    if let Some((_, name)) = HUD_MENUS[..2].iter().find(|(hash, _)| hud_shows(*hash)) {
        return Some(name);
    }
    if global::<u32>(EXTRA_PAUSE).is_some_and(|v| v != 0) {
        return Some("extra_pause");
    }
    if pointer(base() + UI_MODAL_MGR).and_then(|m| peek::<u32>(m + 0x14)).is_some_and(|n| n != 0) {
        return Some("modal");
    }
    None
}

/// Whether the title's own component of that name is on the screen.
fn hud_shows(hash: u32) -> bool {
    let shows = || {
        let manager = pointer(base() + UI_HUD_MGR)?;
        let entries = pointer(manager + 0x20)?;
        let count = usize::from(peek::<u16>(manager + 0x28)?);
        if !(1..=4096).contains(&count) {
            return None;
        }
        let (mut from, mut to) = (0, count);
        while from < to {
            let middle = (from + to) / 2;
            let at = entries + middle * 16;
            match peek::<u32>(at)?.cmp(&hash) {
                std::cmp::Ordering::Less => from = middle + 1,
                std::cmp::Ordering::Greater => to = middle,
                std::cmp::Ordering::Equal => {
                    let part = pointer(at + 8)?;
                    let own = peek::<usize>(pointer(part)? + 0x28)? == base() + HUD_COMPONENT_SHOWN;
                    let seen = peek::<u32>(part + 0x34)?;
                    return Some(own && peek::<u8>(part + 0x3A)? == 2 && peek::<u16>(part + 0x38)? == 0 && (seen & 2 != 0 || seen & 1 == 0));
                }
            }
        }
        None
    };
    shows().unwrap_or(false)
}

pub(crate) fn playing() -> bool {
    pause_cause().is_none()
}

// ---- The weather and the clock -------------------------------------------------------------------

/// The title's hash of a name.
const fn joaat(name: &str) -> u32 {
    let (bytes, mut h, mut i) = (name.as_bytes(), 0u32, 0);
    while i < bytes.len() {
        h = h.wrapping_add(bytes[i].to_ascii_lowercase() as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// The base weathers, by the names a route writes: each rains by itself or does not.
const WEATHERS: [(&str, u32); 15] = [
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

/// The wet kinds of the title's own weather cycle, what the free roam brings.
const SEASON_WEATHERS: [(&str, u32); 9] = [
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

/// The place of weather `name` as a route writes it.
pub(crate) fn weather_place(name: &str) -> Option<usize> {
    WEATHERS.iter().chain(&SEASON_WEATHERS).position(|(n, _)| n.eq_ignore_ascii_case(name))
}

/// The name of the weather at `place` of [`weather_place`].
pub(crate) fn weather_name(place: usize) -> &'static str {
    WEATHERS.iter().chain(&SEASON_WEATHERS).nth(place).map_or("?", |w| w.0)
}

/// The weather asked for, by its place and 1 (0: none waits).
static WEATHER_ASKED: AtomicUsize = AtomicUsize::new(0);
/// The title's kind that was made of it; -1: none.
static WEATHER_PICKED: AtomicI32 = AtomicI32::new(-1);
static WEATHER_HELD: AtomicBool = AtomicBool::new(false);
/// The type chosen for each of [`SEASON_WEATHERS`], and 1: a scene that comes back gets the same.
static SEASON_TYPES: [AtomicUsize; SEASON_WEATHERS.len()] = [const { AtomicUsize::new(0) }; SEASON_WEATHERS.len()];
/// The clock held, in minutes of the day and 1 (0: the title's own goes on).
static CLOCK: AtomicU32 = AtomicU32::new(0);
/// When the clock was last asked for ([`super::rec::now_us`]).
static CLOCK_ASKED: AtomicU64 = AtomicU64::new(0);
const CLOCK_AGAIN_US: u64 = 1_000_000;

/// The weather the title holds (its kind; -1: its own cycle runs).
pub(crate) fn weather_forced() -> Option<i32> {
    global(WEATHER_FORCED)
}

/// The weather last asked for, as the title's kind.
pub(crate) fn weather_picked() -> Option<i32> {
    Some(WEATHER_PICKED.load(Ordering::Acquire)).filter(|&k| k >= 0)
}

/// The one before does not count as the next scene's.
pub(crate) fn forget_weather() {
    WEATHER_PICKED.store(-1, Ordering::Release);
}

/// The weather at `place` ([`weather_place`]) from the next script tick on, held.
pub(crate) fn ask_weather(place: usize) {
    WEATHER_ASKED.store(place + 1, Ordering::Release);
}

pub(crate) fn hold_clock(hour: u32, minute: u32) {
    CLOCK.store((hour % 24) * 60 + minute % 60 + 1, Ordering::Release);
    CLOCK_ASKED.store(0, Ordering::Release);
}

/// The weather and the clock are the title's again.
pub(crate) fn let_go() {
    CLOCK.store(0, Ordering::Release);
    WEATHER_ASKED.store(usize::MAX, Ordering::Release);
}

/// The hour to ask the title for now, once a second while one is held.
pub(crate) fn clock_due() -> Option<(u32, u32)> {
    let held = CLOCK.load(Ordering::Acquire).checked_sub(1)?;
    let now = super::rec::now_us().max(1);
    let last = CLOCK_ASKED.load(Ordering::Acquire);
    if last != 0 && now.saturating_sub(last) < CLOCK_AGAIN_US {
        return None;
    }
    CLOCK_ASKED.store(now, Ordering::Release);
    Some((held / 60, held % 60))
}

/// On the title's script tick: the weather asked for is made.
pub(crate) fn weather_step() {
    let asked = WEATHER_ASKED.swap(0, Ordering::AcqRel);
    if asked == 0 {
        return;
    }
    if asked == usize::MAX {
        if WEATHER_HELD.swap(false, Ordering::AcqRel)
            && let Some(clear) = site(WEATHER_CLEAR)
        {
            // SAFETY: the title's function, by its bytes; it takes nothing.
            let clear: extern "system" fn() = unsafe { std::mem::transmute(clear) };
            clear();
        }
        return;
    }
    match make_weather(asked - 1) {
        Ok(kind) => {
            WEATHER_HELD.store(true, Ordering::Release);
            WEATHER_PICKED.store(kind as i32, Ordering::Release);
            tracing::info!("bench: weather {} (the title's kind {kind}), held", weather_name(asked - 1));
        }
        Err(why) => tracing::warn!("bench: weather {}: {why}", weather_name(asked - 1)),
    }
}

/// The weather at `place` set now and held: the kind's index, the forced one reset, then set.
fn make_weather(place: usize) -> Result<u32, &'static str> {
    const OTHER: &str = "the title's code for it is another";
    let (Some(index), Some(reset), Some(set)) = (site(WEATHER_INDEX), site(WEATHER_RESET), site(WEATHER_SET)) else { return Err(OTHER) };
    let count = global::<u32>(WEATHER_COUNT).filter(|c| (1..4096).contains(c)).ok_or("the title has no weather table yet")?;
    let kind = match place.checked_sub(WEATHERS.len()) {
        Some(season) => season_type(season, count as usize)? as u32,
        None => {
            // SAFETY: the title's function, by its bytes.
            let kind = unsafe { std::mem::transmute::<usize, extern "system" fn(u32) -> i32>(index) }(WEATHERS[place].1);
            u32::try_from(kind).ok().filter(|k| *k < count).ok_or("the title has no such weather")?
        }
    };
    // SAFETY: as above; one of the title's kinds.
    unsafe {
        std::mem::transmute::<usize, extern "system" fn(u8)>(reset)(1);
        std::mem::transmute::<usize, extern "system" fn(u32, u32)>(set)(kind, 0);
    }
    Ok(kind)
}

/// The season's type of a kind: the first whose data asks for no rain, else the first there is;
/// then always that one.
fn season_type(season: usize, count: usize) -> Result<usize, &'static str> {
    let (hash, kept) = (SEASON_WEATHERS[season].1, &SEASON_TYPES[season]);
    if let Some(chosen) = kept.load(Ordering::Acquire).checked_sub(1).filter(|&k| k < count) {
        return Ok(chosen);
    }
    let table = pointer(base() + WEATHER_TYPES).ok_or("the title has no weather table yet")?;
    let field = |kind: usize, at: usize| pointer(table + kind * WEATHER_TYPE_BYTES + at);
    let dry = |kind: usize| field(kind, WEATHER_TYPE_PRESET).and_then(|p| peek::<f32>(p + WEATHER_PRESET_RAIN)).is_none_or(|r| r <= 0.0);
    let all: Vec<usize> = (WEATHER_FIRST_SEASON..count).filter(|&k| field(k, WEATHER_TYPE_KIND).and_then(peek::<u32>) == Some(hash)).collect();
    let chosen = all.iter().copied().find(|&k| dry(k)).or(all.first().copied()).ok_or("the title's season has no such weather")?;
    kept.store(chosen + 1, Ordering::Release);
    Ok(chosen)
}

// ---- The run's end, the saves, the script tick ---------------------------------------------------

pub(crate) fn title_ending() -> bool {
    crate::system::ending::under_way()
}

pub(crate) fn end_title(why: &str, code: u32) {
    crate::system::ending::end_with(why, code);
}

pub(crate) fn saves_idle() -> bool {
    crate::system::saves_idle()
}

/// The title's idle camera ends at the script tick from now on.
pub(crate) fn keep_idle_camera_away() {
    AWAY.store(true, Ordering::Release);
}
static AWAY: AtomicBool = AtomicBool::new(false);

pub(crate) fn idle_camera_is_kept_away() -> bool {
    AWAY.load(Ordering::Acquire)
}

/// What the script tick saw: its ticks. (The other engine's executor counts calls and returns
/// too, which this one does not see.)
pub(crate) fn counters() -> (u64, u64, u64) {
    (runs(), runs(), 0)
}

pub(crate) fn ready() -> bool {
    crate::scene::ferramenta::ticks()
}

pub(crate) fn runs() -> u64 {
    crate::scene::ferramenta::count()
}

// ---- The picture ---------------------------------------------------------------------------------

/// An option as this run has it, for the result.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchValue {
    pub key: &'static str,
    /// The file's word (`default`: left to the title or to us).
    pub text: String,
    /// What the title's own settings say of one left to them.
    pub title: Option<String>,
}

pub(crate) fn bench_values() -> Vec<BenchValue> {
    let mut all: Vec<_> = crate::settings::do_benchmark().into_iter().map(|(key, text, title)| BenchValue { key, text, title }).collect();
    all.sort_by_key(|v| v.key);
    all
}

pub(crate) fn dlss_model() -> Option<String> {
    crate::render::ferramenta::dlss_model()
}

pub(crate) fn mode_word() -> &'static str {
    crate::system::window::mode_word()
}

/// The picture in words (output, upscaler and the size drawn), and frame generation if it is on.
pub(crate) fn image_now() -> (Option<String>, Option<String>) {
    words(&super::rec::facts(), crate::render::ferramenta::generated_now())
}

fn words(f: &super::rec::Facts, generated: u8) -> (Option<String>, Option<String>) {
    let (w, h) = f.output;
    if w == 0 || h == 0 {
        return (None, None);
    }
    let name = match f.upscaler {
        "dlss" => "DLSS",
        "fsr" => "FSR",
        "xess" => "XeSS",
        _ => "",
    };
    let image = match f.render {
        Some((rw, rh)) if !name.is_empty() => format!("{w}x{h} \u{b7} {} {rw}x{rh}", upscaler_words(name, rw as f32 / w as f32)),
        _ => format!("{w}x{h} \u{b7} {}", said("Nativo", "Native")),
    };
    let by = match f.generator {
        Some("xess") => "XeSS",
        Some("fsr") => "FSR",
        _ => "DLSS",
    };
    (Some(image), (generated > 0).then(|| format!("{}x  {by}", generated + 1)))
}

/// The upscaler and its mode by how much of the side it draws.
fn upscaler_words(name: &str, scale: f32) -> String {
    const MODES: [(f32, &str, &str); 6] = [
        (0.85, "Alta qualidade", "High quality"),
        (0.77, "Ultra qualidade", "Ultra quality"),
        (2.0 / 3.0, "Qualidade", "Quality"),
        (0.58, "Equilibrado", "Balanced"),
        (0.5, "Desempenho", "Performance"),
        (1.0 / 3.0, "Ultra desempenho", "Ultra performance"),
    ];
    if scale >= 0.999 {
        return if name == "DLSS" { "DLAA".into() } else { format!("{name} Native AA") };
    }
    let pt = i18n::language().starts_with("pt");
    match MODES.iter().find(|(s, ..)| (s - scale).abs() < 0.005) {
        Some((_, own, en)) => format!("{name} {}", if pt { own } else { en }),
        None => format!("{name} {:.0}%", scale * 100.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weathers_have_their_places_and_the_titles_names() {
        assert_eq!(weather_place("SUNNY"), Some(0));
        assert_eq!(weather_place("estacao:rain"), Some(WEATHERS.len()));
        assert_eq!(weather_place("estacao:sunny"), None);
        assert_eq!((weather_name(8), weather_name(99)), ("shower", "?"));
        assert_eq!(WEATHERS[9].1, SEASON_WEATHERS[0].1);
        // (The kind's name as the title hashes it.)
        assert_eq!(joaat("default_scripted_camera"), super::super::camera::CAMERA_TYPE);
    }

    #[test]
    fn a_place_is_unpacked_with_its_sectors() {
        let mut b = [0u8; 16];
        b[0..4].copy_from_slice(&1.5f32.to_le_bytes());
        b[4..8].copy_from_slice(&(-2.0f32).to_le_bytes());
        b[8..12].copy_from_slice(&67.0f32.to_le_bytes());
        b[12..14].copy_from_slice(&10i16.to_le_bytes());
        b[14..16].copy_from_slice(&(-3i16).to_le_bytes());
        assert_eq!(place_of(b), Some([321.5, -98.0, 67.0]));
        b[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(place_of(b), None);
    }

    #[test]
    fn nothing_is_asked_of_a_title_that_is_not_there() {
        assert_eq!((pause_cause(), playing(), player_present()), (Some("no_image"), false, false));
        assert!(!put_player([0.0; 3]) && !hold_player(true) && ground_map(0.0, 0.0).is_none() && population().is_none());
        assert_eq!(make_weather(0), Err("the title's code for it is another"));
        assert_eq!(fnv(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn the_clock_is_asked_for_once_a_second() {
        assert_eq!(clock_due(), None);
        hold_clock(21, 30);
        assert_eq!(clock_due(), Some((21, 30)));
        assert_eq!(clock_due(), None);
        let_go();
        assert_eq!(clock_due(), None);
    }

    #[test]
    fn the_picture_is_said_in_words() {
        let mut f = super::super::rec::Facts { output: (3840, 2160), render: Some((2227, 1253)), upscaler: "dlss", generator: Some("dlss"), ..Default::default() };
        let (image, generation) = words(&f, 1);
        assert!(image.unwrap().ends_with(" 2227x1253") && generation.as_deref() == Some("2x  DLSS"));
        f.render = Some((3840, 2160));
        assert_eq!(words(&f, 0), (Some("3840x2160 \u{b7} DLAA 3840x2160".into()), None));
        assert_eq!(words(&Default::default(), 0), (None, None));
    }
}
