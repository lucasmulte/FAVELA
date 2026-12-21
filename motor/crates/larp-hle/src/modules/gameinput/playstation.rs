//! PlayStation pads read straight from HID: the PS4's DualShock 4 (both
//! revisions and Sony's wireless adapter) and the PS5's DualSense and
//! DualSense Edge. They are not XInput devices, so without a remapper (Steam
//! Input, DS4Windows) XInput never lists them. Reports can be USB or
//! Bluetooth. A scan thread looks for new pads every [`SCAN`]; each pad has a
//! reader thread that keeps its latest state until the pad goes away, and
//! sends the pad the motor speeds the title last asked for. By default XInput
//! has priority over HID, since a remapper can present the same pad twice.
//!
//! `LARP_DS_TRIGGERS=1` also forwards the title's adaptive-trigger effects
//! to a DualSense (off by default; FAVELA: or the F10 menu's switch,
//! [`live`], when the variable is not set).
//!
//! The DualShock 4 reading and the rumble reports (both pads, with the CRC
//! that Bluetooth output reports carry) are ported from
//! FrancescoGelosoEterea/VIscosity, commit d8db7a0 (`gameinput/hid.rs`, by
//! marquezini), GPL-3.0 like this crate. Its report layouts are the ones
//! Linux's `hid-playstation` and `hid-sony` drivers read and write. This
//! reader opens Sony's pads only; other HID pads are [`super::generic`]'s.

use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

mod ps5_trigger;

const SONY: u16 = 0x054C;
/// The DualShock 4 wireless adapter: a USB device that sends the USB
/// reports of the pad paired with it, and reports while no pad is.
const DONGLE: u16 = 0x0BA0;

/// The pads we read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sony {
    DualShock4,
    DualSense,
}

impl Sony {
    /// The pad with this vendor and product id, `None` for anything else.
    pub(super) fn of(vendor: u16, product: u16) -> Option<Sony> {
        match (vendor, product) {
            // Both revisions, and the wireless adapter.
            (SONY, 0x05C4 | 0x09CC | DONGLE) => Some(Sony::DualShock4),
            // DualSense and DualSense Edge.
            (SONY, 0x0CE6 | 0x0DF2) => Some(Sony::DualSense),
            _ => None,
        }
    }

    /// The calibration feature report: asking for it switches a pad on
    /// Bluetooth from its short reports to the full ones.
    #[cfg(windows)]
    fn full_reports_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x02,
            Sony::DualSense => 0x05,
        }
    }

    /// The feature report with the pad's Bluetooth address at 1..7: the
    /// DualSense's on both transports, the DualShock 4's over USB only.
    #[cfg(windows)]
    fn pairing_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x12,
            Sony::DualSense => 0x09,
        }
    }

    #[cfg(windows)]
    fn name(self) -> &'static str {
        match self {
            Sony::DualShock4 => "DualShock 4",
            Sony::DualSense => "DualSense",
        }
    }
}

/// One DualSense adaptive-trigger effect: the eleven bytes Sony's output
/// report carries (mode, then ten parameters).
pub(super) type Trigger = [u8; 11];

/// The latest effect on each trigger. Zero mode means no active effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Triggers {
    pub left: Trigger,
    pub right: Trigger,
}

/// Real adaptive-trigger & lightbar presets as the title's PlayStation version sets them
/// (its control settings), for the 1.0.2.1 build.
pub(super) mod title_presets {
    use super::{Trigger, encode_multi_position};

    /// 10-zone `Strength` curves (`0` = disabled, `1..=8` = resistance level).
    pub const RIFLE_SHOTGUN_SNIPER: [u8; 10] = [1, 1, 1, 1, 1, 1, 1, 2, 2, 1];
    pub const VEH_BRAKE_HEAVY: [u8; 10] = [0, 0, 0, 2, 3, 5, 5, 3, 2, 2];

    /// Lightbar RGB colors from `<Category>lightEffects</Category>`.
    pub const LIGHTBAR_MAGENTA: [u8; 3] = [0xF3, 0x30, 0xD9];
    pub const LIGHTBAR_RED: [u8; 3] = [0xFF, 0x00, 0x00];
    pub const LIGHTBAR_AMBER: [u8; 3] = [0x94, 0x4F, 0x00];
    pub const LIGHTBAR_WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];

    pub fn resistance(strengths: [u8; 10]) -> Trigger {
        encode_multi_position(0x21, strengths, 0)
    }
}

/// `LARP_DS_TRIGGERS=1`: forward the title's DualSense effects & trigger rumble.
/// `LARP_DS_TRIGGERS=2`: fixed strong feedback test on both triggers.
/// `LARP_DS_TRIGGERS=3`: the title's PlayStation preset demo (left = brake curve, right = rifle break).
/// FAVELA (M-C2): the player's choice first ([`live::set_triggers`]), then
/// the variable, else off.
pub(super) fn enabled() -> bool {
    static ENABLED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        matches!(std::env::var("LARP_DS_TRIGGERS").as_deref().map(str::trim), Ok("1" | "2" | "3"))
    });
    live::triggers().unwrap_or_else(|| *ENABLED)
}

fn trigger_mode_override() -> Option<&'static str> {
    static MODE: std::sync::LazyLock<Option<&'static str>> = std::sync::LazyLock::new(|| {
        match std::env::var("LARP_DS_TRIGGERS").as_deref() {
            Ok("2") => Some("2"),
            Ok("3") => Some("3"),
            _ => None,
        }
    });
    *MODE
}

/// Optional DualSense lightbar override via `LARP_DS_LIGHTBAR`
/// (`#RRGGBB`, `RRGGBB`, `red`, `amber`, `magenta`, `white`).
pub(super) fn configured_lightbar() -> Option<[u8; 3]> {
    static LIGHTBAR: std::sync::LazyLock<Option<[u8; 3]>> = std::sync::LazyLock::new(|| {
        let raw = std::env::var("LARP_DS_LIGHTBAR").ok()?;
        parse_lightbar_color(&raw)
    });
    *LIGHTBAR
}

/// The light bar while nobody is after the player, with the police flash on
/// and no `LARP_DS_LIGHTBAR`.
const CALM: [u8; 3] = [0x30, 0x00, 0x60];
const POLICE_RED: [u8; 3] = [0xFF, 0x00, 0x00];
const POLICE_BLUE: [u8; 3] = [0x00, 0x00, 0xFF];

/// `LARP_DS_POLICE=0`: the light bar does not flash with the police.
/// FAVELA (M-C2): the player's choice first, then the variable, else on.
fn police_flash() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| !std::env::var("LARP_DS_POLICE").is_ok_and(|v| matches!(v.trim(), "0" | "off")));
    live::police().unwrap_or_else(|| *ON)
}

/// The police flash `ms` after its start at wanted level `level`: red and blue
/// in turn, faster with more stars; `None` at level 0.
fn police_light(level: u32, ms: u128) -> Option<[u8; 3]> {
    let each = match level {
        0 => return None,
        1 | 2 => 450,
        3 | 4 => 280,
        _ => 160,
    };
    Some(if ms / each % 2 == 0 { POLICE_RED } else { POLICE_BLUE })
}

/// The colour the light bar should have now, `None` to leave it as it is.
/// FAVELA: once the game is ending ([`stop_rumble`]), the colour it is
/// given back ([`exit_light`], B19); else the player's light (M-C2, and the
/// owner's order of 19/12): its mode, colour and brightness, the variable
/// `LARP_DS_LIGHTBAR` where none was chosen.
pub(super) fn lightbar_now() -> Option<[u8; 3]> {
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    if EXITING.load(std::sync::atomic::Ordering::Acquire) {
        return Some(exit_light());
    }
    let light = live::light();
    let shown = light.fixed(configured_lightbar()).or_else(|| {
        let flash = police_flash();
        let police = if flash { police_light(crate::wanted::level(), START.elapsed().as_millis()) } else { None };
        pick_lightbar(None, flash, police, title_lightbar())
    });
    // (A light the player touched is always sent: "the game's" with nothing
    // from the game must take a fixed colour off, and the brightness apply.)
    let shown = shown.or_else(|| live::light_touched().then_some(LIGHTBAR_DEFAULT));
    shown.map(|colour| at_brightness(colour, light.brightness))
}

/// FAVELA (19/12): `colour` at `pct` percent.
fn at_brightness(colour: [u8; 3], pct: u8) -> [u8; 3] {
    colour.map(|c| (u32::from(c) * u32::from(pct.min(100)) / 100) as u8)
}

/// FAVELA (19/12): the colour of `ds_lightbar = fixed` when none was chosen.
const LIGHT_FIXED_DEFAULT: [u8; 3] = [0x00, 0x40, 0xFF];

/// FAVELA (B19): the game is ending: the light bar gets [`exit_light`].
static EXITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// FAVELA (B19): the colour a pad's light bar is given back as the game
/// ends, so it does not stay on the police's or the game's last colour:
/// the player's own fixed colour, else the PS5 build's default blue.
pub(super) fn exit_light() -> [u8; 3] {
    exit_light_of(configured_lightbar(), live::light())
}

fn exit_light_of(configured: Option<[u8; 3]>, light: live::Light) -> [u8; 3] {
    if light.mode == Some(live::LightMode::Off) {
        return LIGHTBAR_DEFAULT;
    }
    light.fixed(configured).map_or(LIGHTBAR_DEFAULT, |colour| at_brightness(colour, light.brightness))
}

/// The light bar's colour by priority: the user's fixed `LARP_DS_LIGHTBAR`,
/// then the police flash (`police`, with `LARP_DS_POLICE` on), then the
/// colour the title itself sent (target 4, as larpcity-larp 076ed5d keeps
/// it), then [`CALM`] while the police flash is on. With the flash off and
/// nothing else, `None`: the pad keeps its own light.
fn pick_lightbar(
    configured: Option<[u8; 3]>,
    police_on: bool,
    police: Option<[u8; 3]>,
    title: Option<[u8; 3]>,
) -> Option<[u8; 3]> {
    configured
        .or(police)
        .or(title)
        .or(police_on.then_some(CALM))
}

/// The report that takes the light bar over from the pad's own connection
/// light (`hid-playstation` sends it once, apart from any colour: with every
/// colour it would fade the light out each time).
fn lightbar_setup_report(bluetooth: bool, length: usize) -> Vec<u8> {
    let common = if bluetooth { 3 } else { 1 };
    let mut r = vec![0u8; if bluetooth { 78 } else { length.max(48) }];
    if bluetooth {
        r[0] = 0x31;
        r[2] = 0x10;
    } else {
        r[0] = 0x02;
    }
    r[common + 38] = 0x02; // the setup byte counts
    r[common + 41] = 0x02; // the pad's own light out
    if bluetooth {
        let crc = crc32(&[&[0xA2], &r[..74]]);
        r[74..].copy_from_slice(&crc.to_le_bytes());
        r.resize(length.max(78), 0);
    }
    r
}

pub(crate) fn parse_lightbar_color(raw: &str) -> Option<[u8; 3]> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("red") {
        return Some(title_presets::LIGHTBAR_RED);
    }
    if s.eq_ignore_ascii_case("amber") || s.eq_ignore_ascii_case("orange") {
        return Some(title_presets::LIGHTBAR_AMBER);
    }
    if s.eq_ignore_ascii_case("magenta") || s.eq_ignore_ascii_case("pink") {
        return Some(title_presets::LIGHTBAR_MAGENTA);
    }
    if s.eq_ignore_ascii_case("white") {
        return Some(title_presets::LIGHTBAR_WHITE);
    }
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

/// A strong vibration on both triggers: full force on every zone. It stays
/// until the process ends, so a pad that takes it is easy to tell from one
/// that does not.
fn test_effect() -> Triggers {
    Triggers {
        left: zone_effect(0x21, 7, 0),
        right: zone_effect(0x21, 7, 0),
    }
}

/// Sends real the title's own PlayStation presets (left = heavy brake curve, right = rifle break).
fn title_demo_effect() -> Triggers {
    Triggers {
        left: title_presets::resistance(title_presets::VEH_BRAKE_HEAVY),
        right: title_presets::resistance(title_presets::RIFLE_SHOTGUN_SNIPER),
    }
}

/// Cleanly disables an adaptive trigger motor (DualSense mode `0x05`).
pub(super) const fn effect_off() -> Trigger {
    [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}

/// Encodes a 10-zone `Strength` array (`0` = zone inactive, `1..=8` = force)
/// into DualSense's 11-byte multi-position payload (`0x21` Feedback,
/// `0x25` Weapon, or `0x26` Vibration with `frequency_hz` at byte 9).
pub(super) fn encode_multi_position(mode: u8, strengths: [u8; 10], frequency_hz: u8) -> Trigger {
    let mut effect = [0u8; 11];
    let mut mask = 0u16;
    let mut packed = 0u32;
    for (zone, &strength) in strengths.iter().enumerate() {
        if strength == 0 {
            continue;
        }
        mask |= 1u16 << zone;
        let force = u32::from(strength.min(8) - 1);
        packed |= force << (3 * zone);
    }
    if mask == 0 {
        return effect_off();
    }
    effect[0] = mode;
    effect[1] = (mask & 0xFF) as u8;
    effect[2] = ((mask >> 8) & 0x03) as u8;
    effect[3..7].copy_from_slice(&packed.to_le_bytes());
    effect[9] = frequency_hz;
    effect
}

/// Sony's uniform zone-bitmask form across all 10 zones (`force` in `0..=7`).
fn zone_effect(mode: u8, force: u8, frequency: u8) -> Trigger {
    let mut effect = [0u8; 11];
    effect[0] = mode;
    effect[1] = 0xFF; // zones 0..7
    effect[2] = 0x03; // zones 8..9
    let force = u32::from(force.min(7));
    let mut bits = 0u32;
    for zone in 0..10 {
        bits |= force << (3 * zone);
    }
    effect[3..7].copy_from_slice(&bits.to_le_bytes());
    effect[9] = frequency;
    effect
}

static HOOKED: std::sync::Mutex<Triggers> = std::sync::Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});
static LEVELS: std::sync::Mutex<Triggers> = std::sync::Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});

fn lock_triggers(slot: &'static std::sync::Mutex<Triggers>) -> Triggers {
    *slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The effects to send: on each trigger the title's own effect (from the
/// hook) while it keeps one there, otherwise the trigger level GameInput's
/// `SetRumble` carries.
/// FAVELA (M-C2): none while the triggers are off (the F10 menu's switch
/// turned off after the hook went in).
pub(super) fn triggers() -> Triggers {
    match trigger_mode_override() {
        Some("2") => return test_effect(),
        Some("3") => return title_demo_effect(),
        _ => {}
    }
    if !enabled() {
        return Triggers::default();
    }
    per_trigger(lock_triggers(&HOOKED), lock_triggers(&LEVELS))
}

/// Each trigger's effect: the title's own when it has one on that trigger,
/// else the level `SetRumble` carries for it. The title keeps an effect
/// until it changes or releases it, so an effect on one trigger must not
/// hide the other trigger's level. From larpcity-larp (GPL-3.0).
fn per_trigger(built: Triggers, levels: Triggers) -> Triggers {
    let pick = |own: Trigger, level: Trigger| if own[0] != 0 { own } else { level };
    Triggers {
        left: pick(built.left, levels.left),
        right: pick(built.right, levels.right),
    }
}

/// Resolves the hardware report triggers from the previous sent state and the
/// newly desired state: if a previously active trigger (`mode != 0 && mode != 0x05`)
/// drops to zero, emit `effect_off()` (`0x05`) so the hardware releases it.
pub(super) fn resolve_trigger_transition(sent: Triggers, wanted: Triggers) -> Triggers {
    let transition = |prev: Trigger, next: Trigger| -> Trigger {
        if next[0] != 0 {
            next
        } else if prev[0] != 0 && prev[0] != 0x05 {
            effect_off()
        } else {
            [0u8; 11]
        }
    };
    Triggers {
        left: transition(sent.left, wanted.left),
        right: transition(sent.right, wanted.right),
    }
}

/// How many times the light bar's setup report is tried before the light
/// bar is left to the pad (until it has a colour again after none).
const LIGHTBAR_SETUP_TRIES: u32 = 3;
const OUTPUT_RETRY_FIRST: std::time::Duration = std::time::Duration::from_millis(80);
const OUTPUT_RETRY_MOST: std::time::Duration = std::time::Duration::from_secs(2);

/// The reader's output retries: a failed write is tried again after 80 ms,
/// then twice as long each time up to 2 s (the reads wait behind each
/// write), and a light bar setup the pad keeps refusing is given up. Pure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OutputRetry {
    pub(super) delay: std::time::Duration,
    pub(super) setup_failures: u32,
    had_lightbar: bool,
}

impl Default for OutputRetry {
    fn default() -> Self {
        Self { delay: OUTPUT_RETRY_FIRST, setup_failures: 0, had_lightbar: false }
    }
}

impl OutputRetry {
    /// The light bar wanted now (`Some` or not): a new colour after none
    /// gets fresh setup tries.
    pub(super) fn lightbar(&mut self, wanted: bool) {
        if wanted && !self.had_lightbar {
            self.setup_failures = 0;
        }
        self.had_lightbar = wanted;
    }

    /// Whether the setup report is still to be tried.
    pub(super) fn try_setup(&self) -> bool {
        self.setup_failures < LIGHTBAR_SETUP_TRIES
    }

    /// A setup report did not go out; true when it is given up just now.
    pub(super) fn setup_failed(&mut self) -> bool {
        self.setup_failures += 1;
        self.setup_failures == LIGHTBAR_SETUP_TRIES
    }

    /// The light bar still owed to the pad (one whose setup was given up is not).
    pub(super) fn lightbar_pending(&self, lightbar: Option<[u8; 3]>, ready: bool) -> Option<[u8; 3]> {
        lightbar.filter(|_| ready || self.try_setup())
    }

    /// The write went out (and the light bar, if one is owed): no retry.
    pub(super) fn sent(&mut self) {
        self.delay = OUTPUT_RETRY_FIRST;
    }

    /// The write failed: how long until the next try.
    pub(super) fn failed(&mut self) -> std::time::Duration {
        let wait = self.delay;
        self.delay = (self.delay * 2).min(OUTPUT_RETRY_MOST);
        wait
    }
}

/// The title's trigger levels from `SetRumble` (`params[2]`, `params[3]`).
pub(super) fn set_levels(left: f32, right: f32) {
    let mut levels = LEVELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *levels = Triggers {
        left: vibration(left),
        right: vibration(right),
    };
}

/// Maps a scalar trigger rumble level (`0.0..=1.0`) to DualSense adaptive-trigger
/// vibration (`0x26`) with dynamic frequency (`28..=80` Hz), or `0x21` rigid wall
/// when `DARNER_DS_TRIGGER_RUMBLE=wall`.
fn vibration(level: f32) -> Trigger {
    if level <= 0.0 {
        return [0u8; 11];
    }
    let clamped = level.clamp(0.0, 1.0);
    // FAVELA (M-C2): the force at the F10 menu's trigger strength (the
    // frequency stays the level's).
    let force = (clamped * f32::from(live::trigger_strength()) / 100.0 * 7.0).round() as u8;
    if std::env::var("DARNER_DS_TRIGGER_RUMBLE").as_deref() == Ok("wall") {
        zone_effect(0x21, force, 0)
    } else {
        let freq = (28.0 + clamped * 52.0).round() as u8;
        zone_effect(0x26, force, freq)
    }
}

/// Contract C9 (F10 input plan, 16/12; M-C2): the DualSense's options set
/// live by the F10 menu and by the settings file. What the player chose wins
/// over the variables (`LARP_DS_TRIGGERS`, `LARP_DS_LIGHTBAR`,
/// `LARP_DS_POLICE`), which say what its default is.
pub mod live {
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

    /// A switch the player may have left alone: 0 none, 1 off, 2 on.
    fn switch(of: &AtomicU8) -> Option<bool> {
        match of.load(Ordering::Relaxed) {
            0 => None,
            n => Some(n == 2),
        }
    }

    fn set_switch(of: &AtomicU8, to: Option<bool>) {
        of.store(to.map_or(0, |on| 1 + u8::from(on)), Ordering::Relaxed);
    }

    /// The adaptive triggers as the player set them.
    pub(in super::super) fn triggers() -> Option<bool> {
        switch(&TRIGGERS)
    }

    /// The triggers' strength, 25 to 100 %.
    pub(in super::super) fn trigger_strength() -> u8 {
        TRIGGER_STRENGTH.load(Ordering::Relaxed).clamp(25, 100) as u8
    }

    /// How the light bar is lit.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum LightMode {
        /// The colour the title asks for, and the police's flash.
        Game,
        /// One colour of the player's.
        Fixed,
        Off,
    }

    /// The light bar as the player set it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Light {
        pub mode: Option<LightMode>,
        pub colour: Option<[u8; 3]>,
        /// In percent, whatever the mode.
        pub brightness: u8,
    }

    impl Light {
        /// The one colour it shows (black: off), `None` for the game's;
        /// `configured`: `LARP_DS_LIGHTBAR`'s.
        pub(in super::super) fn fixed(&self, configured: Option<[u8; 3]>) -> Option<[u8; 3]> {
            match self.mode {
                Some(LightMode::Off) => Some([0; 3]),
                Some(LightMode::Fixed) => Some(self.colour.or(configured).unwrap_or(super::LIGHT_FIXED_DEFAULT)),
                Some(LightMode::Game) => None,
                None => configured.map(|c| self.colour.unwrap_or(c)),
            }
        }
    }

    pub fn light() -> Light {
        Light {
            mode: match LIGHT_MODE.load(Ordering::Relaxed) {
                1 => Some(LightMode::Game),
                2 => Some(LightMode::Fixed),
                3 => Some(LightMode::Off),
                _ => None,
            },
            colour: match LIGHT_COLOUR.load(Ordering::Relaxed) {
                0 => None,
                packed => Some([(packed >> 16) as u8, (packed >> 8) as u8, packed as u8]),
            },
            brightness: LIGHT_BRIGHTNESS.load(Ordering::Relaxed),
        }
    }

    /// The player changed the light at least once in this run.
    pub(in super::super) fn light_touched() -> bool {
        LIGHT_TOUCHED.load(Ordering::Relaxed)
    }

    /// The police flash as the player set it.
    pub(in super::super) fn police() -> Option<bool> {
        switch(&POLICE)
    }

    /// The motors' strength, 0 to 100 %.
    pub fn rumble_pct() -> u8 {
        RUMBLE_PCT.load(Ordering::Relaxed).min(100) as u8
    }

    /// Motor speeds at the menu's strength (100 %: as asked).
    pub(in super::super) fn scale_rumble((low, high): (u16, u16)) -> (u16, u16) {
        scale_rumble_at((low, high), rumble_pct())
    }

    pub(in super::super) fn scale_rumble_at((low, high): (u16, u16), pct: u8) -> (u16, u16) {
        let pct = u32::from(pct.min(100));
        let s = |v: u16| (u32::from(v) * pct / 100) as u16;
        (s(low), s(high))
    }

    static TRIGGERS: AtomicU8 = AtomicU8::new(0);
    static TRIGGER_STRENGTH: AtomicU32 = AtomicU32::new(100);
    static LIGHT_MODE: AtomicU8 = AtomicU8::new(0);
    /// 0 none chosen, else `0x100_0000 | rgb`.
    static LIGHT_COLOUR: AtomicU32 = AtomicU32::new(0);
    static LIGHT_BRIGHTNESS: AtomicU8 = AtomicU8::new(100);
    static LIGHT_TOUCHED: AtomicBool = AtomicBool::new(false);
    static POLICE: AtomicU8 = AtomicU8::new(0);
    static RUMBLE_PCT: AtomicU32 = AtomicU32::new(100);

    /// The adaptive triggers on or off. On, the title's effects are taken
    /// from then on (the hook goes in now if it was not in yet).
    pub fn set_triggers(on: Option<bool>) {
        set_switch(&TRIGGERS, on);
        #[cfg(windows)]
        if on == Some(true) {
            super::install_hook();
        }
    }

    /// The triggers' strength, in percent (25 to 100).
    pub fn set_trigger_strength(pct: u8) {
        TRIGGER_STRENGTH.store(u32::from(pct), Ordering::Relaxed);
    }

    pub fn set_light_mode(mode: Option<LightMode>) {
        LIGHT_MODE.store(mode.map_or(0, |m| m as u8 + 1), Ordering::Relaxed);
        if mode.is_some() {
            LIGHT_TOUCHED.store(true, Ordering::Relaxed);
        }
    }

    pub fn set_light_colour(colour: Option<[u8; 3]>) {
        let packed = colour.map_or(0, |[r, g, b]| 0x100_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b));
        LIGHT_COLOUR.store(packed, Ordering::Relaxed);
    }

    /// In percent, whatever the mode.
    pub fn set_light_brightness(pct: u8) {
        let pct = pct.min(100);
        if LIGHT_BRIGHTNESS.swap(pct, Ordering::Relaxed) != pct {
            LIGHT_TOUCHED.store(true, Ordering::Relaxed);
        }
    }

    /// The light bar flashes with the police after the player.
    pub fn set_police(on: Option<bool>) {
        set_switch(&POLICE, on);
    }

    /// The motors' strength, in percent (0 to 100).
    pub fn set_rumble_pct(pct: u8) {
        RUMBLE_PCT.store(u32::from(pct), Ordering::Relaxed);
    }
}

/// The light bar colour the title's own effects asked for last (target 4 of
/// its effect objects: type 1 sets the colour from the bytes at +0x10, type 2
/// puts the default back), as the PS5 build shows it. `None` until the title
/// sends one. From larpcity-larp (commit 076ed5d, MertBak), after
/// lobomfz/VIctory-xmem#273 (`pad_effects.rs`); GPL-3.0-or-later.
static TITLE_LIGHTBAR: std::sync::Mutex<Option<[u8; 3]>> = std::sync::Mutex::new(None);

/// The colour the PS5 build puts back with a type 2 effect on the light bar.
const LIGHTBAR_DEFAULT: [u8; 3] = [0, 0, 0x40];

fn title_lightbar() -> Option<[u8; 3]> {
    *TITLE_LIGHTBAR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Applies one of the title's effect objects (type `ty`, target `target`
/// from +8, `values` from +0x10) on top of the effects already kept: the
/// title sends an effect when it changes, not every frame, so a trigger
/// keeps its effect until the title sends another or releases it (type 2).
/// Targets: 0 and 1 the rumble motors (they reach the pad as rumble already),
/// 2 L2, 3 R2, 4 the light bar (lobomfz/VIctory-xmem#273, via larpcity-larp
/// 076ed5d).
fn apply_effect(
    found: &mut Triggers,
    lightbar: &mut Option<[u8; 3]>,
    ty: i32,
    target: u32,
    values: &[u8; 16],
) {
    if target == 4 {
        match ty {
            1 => *lightbar = Some([values[0], values[1], values[2]]),
            2 => *lightbar = Some(LIGHTBAR_DEFAULT),
            _ => {}
        }
        return;
    }
    let slot = match target {
        2 => &mut found.left,
        3 => &mut found.right,
        _ => return,
    };
    let Some(effect) = ps5_trigger::decode(ty, values) else {
        return;
    };
    // FAVELA (M-C2): at the F10 menu's strength.
    let effect = ps5_trigger::scaled(effect, live::trigger_strength());
    // A release is no effect: the pad loop sends the pad its release.
    let bytes = ps5_trigger::encode(effect);
    *slot = if bytes[0] == 0x05 { [0; 11] } else { bytes };
}

/// Where the title's `pad` class apply lives in the 1.0.2.1 image, and the
/// vtable slot that holds it (also the base vtable's slot 22).
#[cfg(windows)]
const APPLY_RVA: usize = 0xc16250;
#[cfg(windows)]
const APPLY_SLOT_RVA: usize = 0x65f1cf0;
/// Upper bound on the mapped image, for validating pointers the title passes.
#[cfg(windows)]
const IMAGE_MAX: usize = 0xb06c200;

/// Points the title's pad apply at [`apply_hook`], which forwards the effects
/// it builds and then runs the original. Only with `LARP_DS_TRIGGERS=1`,
/// and only when the slot still holds the expected function.
#[cfg(windows)]
pub(super) fn install_hook() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    // FAVELA (M-C2): not in while the triggers are off; the menu's switch
    // turned on later puts it in then.
    if !enabled() || INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(base) = crate::runtime::main_image() else {
        return;
    };
    let slot = (base + APPLY_SLOT_RVA) as *mut usize;
    let original = base + APPLY_RVA;
    // SAFETY: the slot is in the mapped image's read-only data.
    if unsafe { std::ptr::read_volatile(slot) } != original {
        tracing::debug!("adaptive triggers: the pad apply slot is not this build's");
        return;
    }
    let mut old = 0;
    // SAFETY: the slot is inside the mapped image.
    if unsafe {
        VirtualProtect(
            slot.cast(),
            std::mem::size_of::<usize>(),
            PAGE_READWRITE,
            &mut old,
        )
    } == 0
    {
        tracing::warn!("adaptive triggers: could not make the pad apply slot writable");
        return;
    }
    // SAFETY: writable now, and the original is called before it is replaced.
    unsafe { std::ptr::write_volatile(slot, apply_hook as *const () as usize) };
    // SAFETY: restore the page's protection.
    unsafe {
        VirtualProtect(
            slot.cast(),
            std::mem::size_of::<usize>(),
            old,
            &mut old,
        )
    };
    ORIGINAL.store(original, std::sync::atomic::Ordering::Release);
    tracing::info!("adaptive triggers: forwarding the title's DualSense effects");
}

#[cfg(windows)]
static ORIGINAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(windows)]
unsafe extern "system" fn apply_hook(
    pad: *mut std::ffi::c_void,
    list: *const std::ffi::c_void,
) -> u8 {
    use std::sync::atomic::Ordering;
    let original = ORIGINAL.load(Ordering::Acquire);
    if original == 0 {
        return 0;
    }
    // SAFETY: the slot held this function until [`install_hook`] replaced it.
    let original: unsafe extern "system" fn(*mut std::ffi::c_void, *const std::ffi::c_void) -> u8 =
        unsafe { std::mem::transmute(original) };
    // SAFETY: forwarded from the title's call.
    let result = unsafe { original(pad, list) };
    if let Some(base) = crate::runtime::main_image() {
        // SAFETY: the list is the title's, and `capture` checks every pointer.
        unsafe { capture(base, list) };
    }
    result
}

/// Logs each effect kind and target the first time the title sends it
/// (from larpcity-larp 076ed5d).
#[cfg(windows)]
fn note_target(ty: i32, target: u32) {
    static SEEN: std::sync::Mutex<Vec<(i32, u32)>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if seen.len() < 64 && !seen.contains(&(ty, target)) {
        seen.push((ty, target));
        tracing::info!(
            kind = ty,
            target,
            "adaptive triggers: first effect of this kind for this target (0/1 motors, 2 L2, 3 R2, 4 light bar)"
        );
    }
}

/// Reads the effect objects the title built and keeps, per trigger, the
/// last one it sent (see [`apply_effect`]). The list is `{ pointer, count }`
/// at `list`; an empty list changes nothing.
#[cfg(windows)]
unsafe fn capture(base: usize, list: *const std::ffi::c_void) {
    if list.is_null() {
        return;
    }
    // SAFETY: the title passes this layout.
    let objects =
        unsafe { std::ptr::read_unaligned(list.cast::<*const *const std::ffi::c_void>()) };
    let count = unsafe { std::ptr::read_unaligned((list as *const u8).add(8).cast::<u32>()) };
    if objects.is_null() || count == 0 || count > 64 {
        return;
    }
    let in_image = |address: usize, size: usize| {
        address >= base && address.saturating_add(size) <= base.saturating_add(IMAGE_MAX)
    };
    let mut found = lock_triggers(&HOOKED);
    let mut lightbar = title_lightbar();
    for index in 0..count as usize {
        // SAFETY: checked pointer array.
        let object = unsafe { std::ptr::read_unaligned(objects.add(index)) };
        // The objects are heap allocations; only their vtable and getter
        // have to be in the title image.
        if object.is_null() {
            continue;
        }
        // SAFETY: the object starts with its vtable.
        let vtable = unsafe { std::ptr::read_unaligned(object.cast::<usize>()) };
        if !in_image(vtable, 16) {
            continue;
        }
        // SAFETY: the type getter is the object's second vtable method.
        let getter = unsafe { std::ptr::read_unaligned((vtable as *const usize).add(1)) };
        if !in_image(getter, 1) {
            continue;
        }
        let getter: unsafe extern "system" fn(*const std::ffi::c_void) -> i32 =
            unsafe { std::mem::transmute(getter) };
        // SAFETY: a method of this object's vtable.
        let ty = unsafe { getter(object) };
        // SAFETY: the object has its target at +8 and its values (bytes)
        // from +0x10.
        let target = unsafe { std::ptr::read_unaligned((object as *const u8).add(8).cast::<u32>()) };
        let values =
            unsafe { std::ptr::read_unaligned((object as *const u8).add(0x10).cast::<[u8; 16]>()) };
        note_target(ty, target);
        apply_effect(&mut found, &mut lightbar, ty, target, &values);
    }
    *HOOKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = found;
    *TITLE_LIGHTBAR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = lightbar;
}

/// The D-pad hat (low nibble of the first button byte): 0 up, clockwise in
/// eighths, 8 and above centred.
fn hat(value: u8) -> u32 {
    match value & 0xF {
        0 => UP,
        1 => UP | RIGHT,
        2 => RIGHT,
        3 => RIGHT | DOWN,
        4 => DOWN,
        5 => DOWN | LEFT,
        6 => LEFT,
        7 => LEFT | UP,
        _ => 0,
    }
}

/// Face buttons in the first button byte, the rest in the second and third
/// (the mute button has no console pad button; FAVELA: the PS button is
/// [`super::chord::GUIDE`], never the title's). Both pads lay the three
/// bytes out alike; the DualShock 4's Share is the DualSense's Create.
const BUTTONS: [(usize, u8, u32); 12] = [
    (0, 0x10, X), // square
    (0, 0x20, A), // cross
    (0, 0x40, B), // circle
    (0, 0x80, Y), // triangle
    (1, 0x01, LEFT_SHOULDER),
    (1, 0x02, RIGHT_SHOULDER),
    (1, 0x10, VIEW), // create
    (1, 0x20, MENU), // options
    (1, 0x40, LEFT_STICK),
    (1, 0x80, RIGHT_STICK),
    (2, 0x02, VIEW), // touchpad click
    (2, 0x01, super::chord::GUIDE), // PS
];

/// The pad in one input report, `None` for a report of another kind.
/// `bluetooth`: the pad is connected over Bluetooth, where the DualSense's
/// full report is 0x31 (one byte further in) and 0x01 is the short report
/// the pad sends before it was asked for the full one. The DualShock 4's
/// 0x01 is the same report over USB and Bluetooth (buttons before the
/// triggers, as in the DualSense's short one), and its full Bluetooth report
/// 0x11 is that two bytes further in; 0x11 is never a USB report, so it
/// needs no transport.
pub(super) fn parse(pad: Sony, report: &[u8], bluetooth: bool) -> Option<PadState> {
    // Offsets of the sticks (LX LY RX RY), the triggers (L2 R2) and the
    // three button bytes.
    let (sticks, triggers, buttons) = match (pad, report.first()?, bluetooth) {
        (Sony::DualSense, 0x01, false) => (1, 5, 8),
        (Sony::DualSense, 0x31, true) => (2, 6, 9),
        (Sony::DualSense, 0x01, true) => (1, 8, 5),
        (Sony::DualShock4, 0x01, _) => (1, 8, 5),
        (Sony::DualShock4, 0x11, _) => (3, 10, 7),
        _ => return None,
    };
    if report.len() < sticks + 4 || report.len() < triggers + 2 || report.len() < buttons + 3 {
        return None;
    }
    let bytes = &report[buttons..buttons + 3];
    // 0 to 255 with 128 centred (FAVELA, 20/12: exactly 0, where it read as 0.004); down is
    // positive on the pad, up here.
    let axis = |v: u8| {
        let off = f32::from(v) - 128.0;
        if off > 0.0 { off / 127.0 } else { off / 128.0 }
    };
    Some(PadState {
        buttons: BUTTONS
            .iter()
            .filter(|&&(byte, mask, _)| bytes[byte] & mask != 0)
            .fold(hat(bytes[0]), |all, &(_, _, bit)| all | bit),
        left_trigger: f32::from(report[triggers]) / 255.0,
        right_trigger: f32::from(report[triggers + 1]) / 255.0,
        left_x: axis(report[sticks]),
        left_y: 0.0 - axis(report[sticks + 1]),
        right_x: axis(report[sticks + 2]),
        right_y: 0.0 - axis(report[sticks + 3]),
    })
}

/// The Bluetooth address in a pairing feature report (0x09, the address at
/// 1..7 on both transports), `None` when it is too short or all zeros.
fn mac(pairing: &[u8]) -> Option<[u8; 6]> {
    let mac: [u8; 6] = pairing.get(1..7)?.try_into().ok()?;
    (mac != [0; 6]).then_some(mac)
}

/// The Bluetooth address in the serial number Windows gives a Bluetooth HID
/// device (twelve hex digits, the first byte first as the address is
/// written; separators allowed), in the pairing report's order (last byte
/// first), `None` for anything else. A DualShock 4 on Bluetooth has no
/// pairing report to ask, and without the address its USB twin is not
/// recognised: only that is lost when this reads nothing.
fn serial_mac(serial: &str) -> Option<[u8; 6]> {
    let digits: Vec<u8> = serial
        .bytes()
        .filter(|c| !matches!(c, b':' | b'-'))
        .map(|c| char::from(c).to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    if digits.len() != 12 {
        return None;
    }
    let mut mac = [0u8; 6];
    // Last byte first.
    for (byte, pair) in mac.iter_mut().rev().zip(digits.chunks(2)) {
        *byte = pair[0] << 4 | pair[1];
    }
    (mac != [0; 6]).then_some(mac)
}

/// The DualShock 4 adapter's report while no pad is paired with it: bit 2
/// of byte 31 of its 64-byte USB report, which a pad (wired or through the
/// adapter) leaves clear (as Linux's `hid-sony` reads it).
fn dongle_empty(report: &[u8]) -> bool {
    report.len() >= 64 && report[0] == 0x01 && report[31] & 0x04 != 0
}

/// CRC-32 (IEEE) as Sony's Bluetooth output reports carry it.
fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for byte in parts.iter().flat_map(|p| p.iter()) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// The output report that sets the motors (`low` the left, heavy one;
/// `high` the right, light one) and, on a DualSense, the adaptive-trigger
/// effects in `triggers`. Over Bluetooth the report is 78 bytes ending in
/// its CRC (seeded with 0xA2, the HID output header). Windows takes a write
/// as long as the device's longest output report (`length`, 547 bytes for
/// these pads over Bluetooth), so the report is padded with zeros to that
/// after the CRC, which stays at 74.
#[cfg(test)]
pub(super) fn rumble_report(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
) -> Vec<u8> {
    rumble_report_with_lightbar(pad, bluetooth, length, low, high, triggers, None)
}

#[cfg(test)]
pub(super) fn rumble_report_with_lightbar(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
) -> Vec<u8> {
    output_report(pad, bluetooth, length, low, high, triggers, lightbar, false, None)
}

/// Where a DualSense plays its audio, set in its output report (once: a
/// report without the flags leaves it as it is). For the speaker over
/// Bluetooth (`gameinput::haptics::bt`, `LARP_DS_BT_SPEAKER`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SpeakerRoute {
    /// The built-in speaker at `volume` (0x3D..=0x64), with or without the
    /// 0x08 bit of the audio control byte (`LARP_DS_BT_NC`).
    Speaker { volume: u8, noise_cancel: bool },
    /// Back to the headset jack, the pad's own default.
    Headphones,
}

/// The route's bytes in the part of the report both transports share, as
/// Linux's `hid-playstation` names them: valid_flag0 0x20 (speaker volume)
/// and 0x80 (audio control), valid_flag1 0x80 (audio control 2), the
/// speaker volume at +5, the audio control at +7 (output path in bits 4..5:
/// 3 the speaker) and audio control 2 at +37 (the speaker's preamp gain,
/// 3). The way back to the jack: audio control 0 alone. FAVELA: also SDL's
/// `DS5EffectsState_t`, which is that shared part (`common` 0), for a
/// DualSense SDL owns (`super::sdl`).
pub(super) fn apply_route(r: &mut [u8], common: usize, route: SpeakerRoute) {
    match route {
        SpeakerRoute::Speaker { volume, noise_cancel } => {
            r[common] |= 0x20 | 0x80;
            r[common + 1] |= 0x80;
            r[common + 5] = volume;
            r[common + 7] = 0x30 | if noise_cancel { 0x08 } else { 0 };
            r[common + 37] = 3;
        }
        SpeakerRoute::Headphones => {
            r[common] |= 0x80;
            r[common + 7] = 0;
        }
    }
}

/// The motor speeds a reader sends: on each motor the larger of the title's
/// rumble and the haptics' (`LARP_DS_BT_HAPTICS=rumble`).
pub(super) fn merge_rumble(title: (u16, u16), haptics: (u16, u16)) -> (u16, u16) {
    (title.0.max(haptics.0), title.1.max(haptics.1))
}

/// A pad's audio route once the game is ending: one on the speaker goes back
/// to the jack (sent with the report that stops the motors); else as it was.
pub(super) fn route_at_exit(route: Option<SpeakerRoute>) -> Option<SpeakerRoute> {
    match route {
        Some(SpeakerRoute::Speaker { .. }) => Some(SpeakerRoute::Headphones),
        other => other,
    }
}

/// The output report: motors, trigger effects, light bar; with `audio_haptics` (the actuators
/// play `LARP_DS_HAPTICS` by USB audio) a DualSense's rumble emulation bits
/// (valid_flag0 0x01|0x02) are set only while a motor runs: SDL's
/// hidapi_ps5 does so, the pad leaves its audio haptics while they are set.
/// `route`: a DualSense's audio route to set with it (see [`SpeakerRoute`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn output_report(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
    audio_haptics: bool,
    route: Option<SpeakerRoute>,
) -> Vec<u8> {
    output_report_with(pad, bluetooth, length, low, high, triggers, lightbar, audio_haptics, route, false)
}

/// FAVELA (B30): the DualSense's firmware feature report (0x20) and where
/// its update version lies in it (little endian).
pub(super) const FIRMWARE_FEATURE: u8 = 0x20;
const FIRMWARE_VERSION_AT: usize = 44;
/// The firmware from which the DualSense has the improved rumble
/// emulation (SDL's `hidapi_ps5`: 2.24).
const IMPROVED_RUMBLE_FIRMWARE: u16 = 0x0224;

/// FAVELA (B30): the update version in a firmware feature report, `None`
/// when it is too short.
pub(super) fn firmware_version(feature: &[u8]) -> Option<u16> {
    let bytes = feature.get(FIRMWARE_VERSION_AT..FIRMWARE_VERSION_AT + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

/// FAVELA (B30): whether a DualSense takes the improved rumble emulation:
/// the Edge, or firmware 2.24 and later.
pub(super) fn improved_rumble(edge: bool, firmware: Option<u16>) -> bool {
    edge || firmware.is_some_and(|v| v >= IMPROVED_RUMBLE_FIRMWARE)
}

/// [`output_report`]; `improved`: a DualSense with the improved rumble
/// emulation ([`improved_rumble`]) gets it (valid_flag0 0x02 alone in place
/// of 0x03, and valid_flag2's 0x04, as SDL sends it), smoother motors.
#[allow(clippy::too_many_arguments)]
pub(super) fn output_report_with(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
    audio_haptics: bool,
    route: Option<SpeakerRoute>,
    improved: bool,
) -> Vec<u8> {
    let emulate = low >> 8 != 0 || high >> 8 != 0 || !audio_haptics;
    let (low, high) = ((low >> 8) as u8, (high >> 8) as u8);
    let improved = improved && pad == Sony::DualSense;
    let min_usb = if pad == Sony::DualSense && (lightbar.is_some() || improved) {
        48
    } else {
        32
    };
    let mut r = vec![0u8; if bluetooth { 78 } else { length.max(min_usb) }];
    // Where the part both transports share (flags, then the motors) starts.
    let common = match (pad, bluetooth) {
        (Sony::DualSense, false) => {
            r[0] = 0x02;
            1
        }
        (Sony::DualSense, true) => {
            r[0] = 0x31;
            r[1] = 0x00; // sequence 0
            r[2] = 0x10; // the tag Sony's driver sends
            3
        }
        (Sony::DualShock4, false) => {
            r[0] = 0x05;
            1
        }
        (Sony::DualShock4, true) => {
            r[0] = 0x11;
            r[1] = 0xC0; // a HID report, with a CRC
            3
        }
    };
    // DualSense: compatible vibration and haptics select (left off with the
    // motors still while the audio haptics play), plus the triggers that
    // carry an effect. DualShock 4: the motors only (not the light bar).
    r[common] = match pad {
        Sony::DualSense if emulate && improved => 0x02,
        Sony::DualSense if emulate => 0x03,
        Sony::DualSense => 0x00,
        Sony::DualShock4 => 0x01,
    };
    if improved && emulate && r.len() > common + 38 {
        r[common + 38] |= 0x04;
    }
    let motors = match pad {
        Sony::DualSense => common + 2,
        Sony::DualShock4 => common + 3,
    };
    r[motors] = high;
    r[motors + 1] = low;
    if pad == Sony::DualSense {
        if triggers.right[0] != 0 {
            r[common] |= 0x04;
            r[common + 10..common + 21].copy_from_slice(&triggers.right);
        }
        if triggers.left[0] != 0 {
            r[common] |= 0x08;
            r[common + 21..common + 32].copy_from_slice(&triggers.left);
        }
        if let Some([red, green, blue]) = lightbar
            && r.len() > common + 46
        {
            // DS_OUTPUT_VALID_FLAG1_LIGHTBAR_CONTROL_ENABLE (0x04)
            r[common + 1] |= 0x04;
            r[common + 44] = red;
            r[common + 45] = green;
            r[common + 46] = blue;
        }
        if let Some(route) = route
            && r.len() > common + 37
        {
            apply_route(&mut r, common, route);
        }
    }
    if bluetooth {
        let crc = crc32(&[&[0xA2], &r[..74]]);
        r[74..].copy_from_slice(&crc.to_le_bytes());
        r.resize(length.max(78), 0);
    }
    r
}

#[cfg(windows)]
pub(super) use host::{
    adopt, ending, forsake, hid_paths, output_len, pad_alive, pads, reader_writing, route_wanted, rumble,
    set_haptic_rumble, set_speaker_route, stop_rumble,
};

/// FAVELA: whether a HID device path is a DualSense (or DualSense Edge) on
/// Bluetooth: Sony's ids and the Bluetooth HID service in the path, as the
/// pad readers tell it (`{00001124-...}`).
pub(super) fn bluetooth_dualsense(path: &str) -> bool {
    path.to_ascii_lowercase().contains("{00001124-") && in_path(path) == Some(Sony::DualSense)
}

/// FAVELA: which of `candidates` (the HID paths of the DualSense pads on
/// Bluetooth that no stream has yet) is the pad SDL just opened over
/// Bluetooth: the one SDL names (`SDL_GetGamepadPath`, any case), else the
/// only candidate there is; `None` when that cannot be told (none, or
/// several and SDL names none of them).
pub(super) fn pick_bluetooth_path(sdl: Option<&str>, candidates: &[String]) -> Option<usize> {
    if let Some(named) = sdl.filter(|p| bluetooth_dualsense(p))
        && let Some(at) = candidates.iter().position(|c| c.eq_ignore_ascii_case(named))
    {
        return Some(at);
    }
    (candidates.len() == 1).then_some(0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Off,
    Auto,
    Both,
}

/// `LARP_DUALSENSE`, named before the DualShock 4 was read and kept for
/// both: 0 reads no PlayStation pad, 1 reads them beside XInput's pads, and
/// anything else only while XInput lists none.
#[cfg(windows)]
pub(super) fn mode() -> Mode {
    static MODE: std::sync::LazyLock<Mode> =
        std::sync::LazyLock::new(|| match std::env::var("LARP_DUALSENSE").as_deref() {
            Ok("0") => Mode::Off,
            Ok("1") => Mode::Both,
            _ => Mode::Auto,
        });
    *MODE
}

/// Whether a PlayStation pad (DualSense, DualSense Edge or DualShock 4) is
/// connected, read from the HID device paths alone, without opening one:
/// the runner draws PlayStation prompts at the start when it is (unless
/// `LARP_PROMPTS=xbox`).
/// None with `LARP_DUALSENSE=0`, which reads no PlayStation pad.
#[cfg(windows)]
pub(super) fn present() -> bool {
    mode() != Mode::Off && hid_paths().iter().any(|path| in_path(&String::from_utf16_lossy(path)).is_some())
}

/// The PlayStation pad a HID device path names by its vendor and product
/// id: `vid_054c&pid_0ce6` on USB, `vid&0002054c_pid&0ce6` on Bluetooth.
pub(super) fn in_path(path: &str) -> Option<Sony> {
    let path = path.to_ascii_lowercase();
    let hex = |key: &str| -> Option<u16> {
        let at = path.find(key)? + key.len();
        u16::from_str_radix(path.get(at..at + 4)?, 16).ok()
    };
    let vendor = hex("vid_").or_else(|| hex("vid&0002"))?;
    let product = hex("pid_").or_else(|| hex("pid&"))?;
    Sony::of(vendor, product)
}

/// XInput does not identify the corresponding physical HID device. Prefer
/// it in automatic mode. If both sources are requested, retain the slot of
/// every connected HID pad unless that slot has been claimed by XInput.
pub(super) fn slots(
    mode: Mode,
    mut xinput: [Option<PadState>; super::PADS],
    assigned: &mut [Option<u64>; super::PADS],
    hid: impl FnOnce() -> Vec<(u64, PadState)>,
) -> [Option<PadState>; super::PADS] {
    if mode == Mode::Off || mode == Mode::Auto && xinput.iter().any(Option::is_some) {
        assigned.fill(None);
        return xinput;
    }
    let pads = hid();
    for (slot, owner) in xinput.iter_mut().zip(assigned.iter_mut()) {
        if slot.is_none()
            && let Some((_, state)) = pads.iter().find(|(id, _)| Some(*id) == *owner)
        {
            *slot = Some(*state);
        } else {
            *owner = None;
        }
    }
    for (id, state) in pads {
        if assigned.contains(&Some(id)) {
            continue;
        }
        let Some(slot) = xinput.iter().position(Option::is_none) else {
            break;
        };
        xinput[slot] = Some(state);
        assigned[slot] = Some(id);
    }
    xinput
}

#[cfg(windows)]
mod host {
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{LazyLock, Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    };
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData,
        HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid, HidD_GetPreparsedData,
        HidD_GetSerialNumberString, HidP_GetCaps,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
    };
    use windows_sys::Win32::System::Threading::CreateEventW;

    use super::{
        DONGLE, PadState, SONY, Sony, SpeakerRoute, Triggers, dongle_empty, effect_off, lightbar_now,
        OutputRetry, lightbar_setup_report, mac, merge_rumble, output_report, parse, resolve_trigger_transition,
        route_at_exit, serial_mac, triggers, FIRMWARE_FEATURE, firmware_version, improved_rumble, output_report_with,
    };
    use super::super::haptics::{bt_hd_haptics, bt_start, haptics_on};

    /// How often to look for newly connected pads.
    const SCAN: Duration = Duration::from_secs(2);

    /// A pad in full-report mode sends reports all the time (hundreds a
    /// second); this long without one and we ask it whether it is still
    /// there. Over Bluetooth Windows can keep the device after the pad is
    /// switched off or out of range, and a read then waits for ever.
    const QUIET_MS: u32 = 500;

    /// The longest a reader waits for a rumble report to go out before it
    /// gives up on it and reads on.
    const WRITE_MS: u32 = 100;

    struct Pad {
        /// This connection's: a pad that reconnects gets a new one.
        id: u64,
        path: Vec<u16>,
        /// The pad's Bluetooth address, the same over USB and Bluetooth:
        /// one pad seen through both is opened once.
        mac: Option<[u8; 6]>,
        /// `None` until the first report, and while the pad is silent.
        state: Option<PadState>,
        /// The motor speeds (low, high) the title asked for last; the
        /// reader sends them when they change.
        rumble: (u16, u16),
        /// The title's haptics as motor speeds, over Bluetooth with
        /// `LARP_DS_BT_HAPTICS=rumble`; the reader sends the larger of
        /// this and `rumble` on each motor.
        haptic_rumble: (u16, u16),
        /// The audio route the Bluetooth stream wants (`LARP_DS_BT_SPEAKER`);
        /// the reader sends it once when it changes.
        route: Option<SpeakerRoute>,
    }

    /// The open pads, in the order they were found.
    static PADS: Mutex<Vec<Pad>> = Mutex::new(Vec::new());

    /// Connection ids, for the pads the readers open and those SDL owns
    /// ([`adopt`]) alike.
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    /// FAVELA: a DualSense SDL owns (`super::super::sdl`), on Bluetooth: no
    /// reader of ours opens it, so the Bluetooth audio stream
    /// (`haptics::bt`, which `scan` starts for a pad a reader has) would
    /// never run for it. Listed here under a connection id of its own, it
    /// gets one: [`pad_alive`] holds until [`forsake`], and the audio route
    /// the stream asks for ([`set_speaker_route`], [`stop_rumble`]'s way
    /// back to the jack) is read by the SDL thread ([`route_wanted`]) and
    /// sent through SDL. It never reports (its state stays `None`, so
    /// [`pads`] leaves it out) and its path is skipped by `scan`.
    pub(in super::super) fn adopt(path: Vec<u16>) -> u64 {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        lock().push(Pad {
            id,
            path,
            mac: None,
            state: None,
            rumble: (0, 0),
            haptic_rumble: (0, 0),
            route: None,
        });
        id
    }

    /// FAVELA: the DualSense SDL owned under connection `id` went: its
    /// stream stops at its next cycle.
    pub(in super::super) fn forsake(id: u64) {
        lock().retain(|pad| pad.id != id);
    }

    /// FAVELA: the audio route connection `id` should have (for SDL to send).
    pub(in super::super) fn route_wanted(id: u64) -> Option<SpeakerRoute> {
        lock().iter().find(|pad| pad.id == id).and_then(|pad| pad.route)
    }

    /// FAVELA: the longest output report of the HID device at `path`, asked
    /// without reading or writing it (the Bluetooth stream pads its writes
    /// to it when the report's own length is refused).
    pub(in super::super) fn output_len(path: &[u16]) -> Option<usize> {
        let mut name = path.to_vec();
        name.push(0);
        // SAFETY: a terminated path; no access asked, only queries.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let output = Reports::for_device(handle).map(|r| r.output).filter(|&n| n > 0);
        // SAFETY: opened above, nothing else has this handle.
        unsafe { CloseHandle(handle) };
        output
    }

    fn lock() -> std::sync::MutexGuard<'static, Vec<Pad>> {
        PADS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Paths found to be a pad already open over its other transport, with
    /// its address: not opened again on every scan (two feature reports
    /// and a log line each time) while that pad stays open.
    static TWINS: Mutex<Vec<(Vec<u16>, [u8; 6])>> = Mutex::new(Vec::new());

    /// The open pads' latest states with their connection ids, oldest
    /// connection first, without the pads that are silent or yet to report;
    /// the first call starts looking for them.
    pub(in super::super) fn pads() -> Vec<(u64, PadState)> {
        static STARTED: LazyLock<()> = LazyLock::new(|| {
            std::thread::spawn(|| {
                loop {
                    scan();
                    std::thread::sleep(SCAN);
                }
            });
        });
        LazyLock::force(&STARTED);
        lock()
            .iter()
            .filter_map(|pad| Some((pad.id, pad.state?)))
            .collect()
    }

    /// Asks pad `id` (a connection id from [`pads`]) to run its motors at
    /// these speeds; its reader sends them with the next report. A pad that
    /// went away is ignored.
    pub(in super::super) fn rumble(id: u64, low: u16, high: u16) {
        // FAVELA (M-C2): at the F10 menu's strength.
        let speeds = super::live::scale_rumble((low, high));
        if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
            pad.rumble = speeds;
        }
    }

    /// Whether connection `id` is still open.
    pub(in super::super) fn pad_alive(id: u64) -> bool {
        lock().iter().any(|pad| pad.id == id)
    }

    /// The game is ending ([`stop_rumble`] ran): the Bluetooth stream stops,
    /// and nothing may set the motors running or the speaker on again.
    static ENDING: AtomicBool = AtomicBool::new(false);

    pub(in super::super) fn ending() -> bool {
        ENDING.load(Ordering::Acquire)
    }

    /// Output writes of the pad readers in flight. The Bluetooth stream
    /// sends nothing while one is: the reader's 0x31 (motors, light,
    /// triggers) goes out first, and its input is not held up behind audio.
    static WRITING: AtomicUsize = AtomicUsize::new(0);

    pub(in super::super) fn reader_writing() -> bool {
        WRITING.load(Ordering::Acquire) > 0
    }

    /// The title's haptics as motor speeds for pad `id` (Bluetooth,
    /// `LARP_DS_BT_HAPTICS=rumble`); its reader sends them with the title's
    /// own rumble. Once the game is ending only a stop is taken.
    pub(in super::super) fn set_haptic_rumble(id: u64, low: u16, high: u16) {
        if ending() && (low, high) != (0, 0) {
            return;
        }
        if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
            pad.haptic_rumble = (low, high);
        }
    }

    /// The audio route pad `id` should have; its reader sends it once. Once
    /// the game is ending only the way back to the jack is taken.
    pub(in super::super) fn set_speaker_route(id: u64, route: SpeakerRoute) {
        if ending() && route != SpeakerRoute::Headphones {
            return;
        }
        if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
            pad.route = Some(route);
        }
    }

    /// Asks every open pad to stop its motors and release DualSense adaptive
    /// triggers (the game is ending: a pad left rumbling or with latched trigger
    /// resistance would stay active until switched off, #875). Their readers
    /// send it with their next report, within a few milliseconds. Over
    /// Bluetooth the audio stream stops too (it no longer sets the motors),
    /// and a pad whose sound went to its speaker gets the jack back in that
    /// same report.
    pub(in super::super) fn stop_rumble() -> bool {
        ENDING.store(true, Ordering::Release);
        // FAVELA (B19): the light bar goes back to the player's colour or
        // the default blue with the readers' next report.
        super::EXITING.store(true, Ordering::Release);
        *super::HOOKED
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Triggers::default();
        *super::LEVELS
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Triggers::default();
        let mut pads = lock();
        let any = !pads.is_empty();
        for pad in pads.iter_mut() {
            pad.rumble = (0, 0);
            pad.haptic_rumble = (0, 0);
            pad.route = route_at_exit(pad.route);
        }
        any
    }

    /// Windows sizes each report buffer for its top-level HID collection.
    /// The calibration and pairing reports use the same feature buffer; an
    /// output report is written as long as `output`, 0 when the pad
    /// declares none (then it does not rumble).
    struct Reports {
        input: Vec<u8>,
        feature: Vec<u8>,
        output: usize,
    }

    impl Reports {
        fn for_device(handle: HANDLE) -> Option<Self> {
            let mut data = 0;
            // SAFETY: the device is open and the output is writable.
            if !unsafe { HidD_GetPreparsedData(handle, &mut data) } {
                return None;
            }
            let mut caps = HIDP_CAPS::default();
            // SAFETY: `data` was obtained above and is released after its last use.
            let status = unsafe { HidP_GetCaps(data, &mut caps) };
            unsafe { HidD_FreePreparsedData(data) };
            if status != HIDP_STATUS_SUCCESS
                || caps.InputReportByteLength == 0
                || caps.FeatureReportByteLength == 0
            {
                return None;
            }
            Some(Self {
                input: vec![0; usize::from(caps.InputReportByteLength)],
                feature: vec![0; usize::from(caps.FeatureReportByteLength)],
                output: usize::from(caps.OutputReportByteLength),
            })
        }
    }

    /// Feature report `id` into `buffer` (its first byte), `false` when the
    /// pad did not answer. A round trip to the pad, so over Bluetooth it also
    /// tells whether the pad is still there.
    fn feature(handle: HANDLE, id: u8, buffer: &mut [u8]) -> bool {
        buffer.fill(0);
        buffer[0] = id;
        // SAFETY: the buffer is as long as we say.
        unsafe { HidD_GetFeature(handle, buffer.as_mut_ptr().cast(), buffer.len() as u32) }
    }

    /// Asks for the calibration report: it switches a pad on Bluetooth to
    /// full reports (DualSense 0x31, DualShock 4 0x11), again after it
    /// reconnected; over USB it changes nothing. `false` when the pad did
    /// not answer.
    fn full_reports(handle: HANDLE, pad: Sony, buffer: &mut [u8]) -> bool {
        feature(handle, pad.full_reports_feature(), buffer)
    }

    /// The pad's Bluetooth address, `None` when it does not tell: from its
    /// pairing report, or for a DualShock 4 on Bluetooth (no pairing report
    /// there) from the serial number Windows gives the device.
    fn address(handle: HANDLE, pad: Sony, bluetooth: bool, buffer: &mut [u8]) -> Option<[u8; 6]> {
        if pad == Sony::DualShock4 && bluetooth {
            let mut serial = [0u16; 128];
            // SAFETY: the buffer is as long as we say, in bytes.
            let ok = unsafe {
                HidD_GetSerialNumberString(
                    handle,
                    serial.as_mut_ptr().cast(),
                    size_of_val(&serial) as u32,
                )
            };
            let end = serial.iter().position(|&c| c == 0).unwrap_or(serial.len());
            return ok
                .then(|| serial_mac(&String::from_utf16_lossy(&serial[..end])))
                .flatten();
        }
        feature(handle, pad.pairing_feature(), buffer)
            .then(|| mac(buffer))
            .flatten()
    }

    /// Writes one output report, waiting at most [`WRITE_MS`] for it;
    /// `false` when it did not go out (the reader then notices a pad that
    /// went away on its own).
    fn write(handle: HANDLE, event: HANDLE, report: &[u8]) -> bool {
        /// Counts this write in [`WRITING`] until it ends, however it ends.
        struct Writing;
        impl Drop for Writing {
            fn drop(&mut self) {
                WRITING.fetch_sub(1, Ordering::AcqRel);
            }
        }
        WRITING.fetch_add(1, Ordering::AcqRel);
        let _writing = Writing;
        // SAFETY: plain data; only the event is set.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;
        let mut put = 0;
        // SAFETY: the report and `overlapped` outlive the write: every way
        // out below waits for it to end first.
        let started = unsafe {
            WriteFile(
                handle,
                report.as_ptr(),
                report.len() as u32,
                std::ptr::null_mut(),
                &mut overlapped,
            )
        };
        // SAFETY: plain query.
        if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
            return false;
        }
        // SAFETY: the write started above.
        if unsafe { GetOverlappedResultEx(handle, &overlapped, &mut put, WRITE_MS, 0) } != 0 {
            return true;
        }
        // SAFETY: cancel the write and wait for it to end, so nothing reads
        // the report once we return.
        unsafe {
            CancelIoEx(handle, &overlapped);
            GetOverlappedResult(handle, &overlapped, &mut put, 1);
        }
        false
    }

    /// Opens the pads not open yet, each with a reader thread.
    fn scan() {
        let paths = hid_paths();
        {
            let pads = lock();
            // A twin whose pad went away is opened again: over USB, say,
            // after the Bluetooth link dropped with the cable still in.
            TWINS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(path, mac)| {
                    paths.contains(path) && pads.iter().any(|pad| pad.mac == Some(*mac))
                });
        }
        for path in paths {
            // Cheap filter before opening anything: Sony's vendor id is in
            // the path, as `vid_054c` (USB) or `vid&0002054c` (Bluetooth).
            let lower = String::from_utf16_lossy(&path).to_ascii_lowercase();
            if !lower.contains("054c") {
                continue;
            }
            if lock().iter().any(|pad| pad.path == path)
                || TWINS
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .iter()
                    .any(|(twin, _)| *twin == path)
            {
                continue;
            }
            let Some((handle, mut reports, pad, dongle)) = open(&path) else {
                continue;
            };
            // The Bluetooth HID service in the path; reports longer than USB's
            // 64 bytes are Bluetooth's too.
            let bluetooth = lower.contains("{00001124-") || reports.input.len() > 64;
            let link = Link {
                pad,
                dongle,
                bluetooth,
                edge: lower.contains("pid_0df2") || lower.contains("pid&0df2"),
            };
            let name = pad.name();
            // A paired pad that is switched off can still be listed over
            // Bluetooth, and the DualShock 4 adapter without a pad: it does
            // not answer.
            if !full_reports(handle, pad, &mut reports.feature) {
                tracing::debug!(path = %lower, pad = name, "PlayStation pad listed but not answering");
                // SAFETY: just opened, nothing else has it.
                unsafe { CloseHandle(handle) };
                continue;
            }
            let mac = address(handle, pad, bluetooth, &mut reports.feature);
            let id = {
                let mut pads = lock();
                let twin = mac.is_some() && pads.iter().any(|pad| pad.mac == mac);
                (!twin).then(|| {
                    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                    pads.push(Pad {
                        id,
                        path: path.clone(),
                        mac,
                        state: None,
                        rumble: (0, 0),
                        haptic_rumble: (0, 0),
                        route: None,
                    });
                    id
                })
            };
            let Some(id) = id else {
                tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad already open over the other transport");
                if let Some(mac) = mac {
                    TWINS
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((path, mac));
                }
                // SAFETY: just opened, nothing else has it.
                unsafe { CloseHandle(handle) };
                continue;
            };
            tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad connected");
            let raw = handle as usize;
            let output = reports.output;
            if let Err(error) = std::thread::Builder::new()
                .name("PlayStation pad reader".into())
                .spawn(move || read(raw as HANDLE, id, link, reports))
            {
                lock().retain(|pad| pad.id != id);
                // SAFETY: just opened, and no reader has it.
                unsafe { CloseHandle(handle) };
                tracing::warn!(%error, "could not start a PlayStation pad reader");
            } else if bluetooth && pad == Sony::DualSense && output > 0 {
                // The haptics and speaker over Bluetooth, if a
                // `LARP_DS_BT_*` switch asks (nothing otherwise).
                bt_start(path, id, output);
            }
        }
    }

    /// What a reader needs to know about its pad.
    #[derive(Clone, Copy)]
    struct Link {
        pad: Sony,
        /// The DualShock 4 adapter, which reports while no pad is paired.
        dongle: bool,
        bluetooth: bool,
        /// FAVELA (B30): a DualSense Edge.
        edge: bool,
    }

    /// Reads reports until the pad goes away, then forgets it. Between
    /// reports it sends the pad the motor speeds the title asked for, when
    /// they changed: here rather than on the title's thread, which a write
    /// to a pad that went quiet would hold up.
    fn read(handle: HANDLE, id: u64, link: Link, mut reports: Reports) {
        let Link {
            pad: kind,
            dongle,
            bluetooth,
            edge,
        } = link;
        // FAVELA (B30): the improved rumble emulation, on the Edge and from
        // firmware 2.24 (its feature report 0x20).
        let improved = kind == Sony::DualSense && {
            let firmware = if feature(handle, FIRMWARE_FEATURE, &mut reports.feature) {
                firmware_version(&reports.feature)
            } else {
                None
            };
            let improved = improved_rumble(edge, firmware);
            tracing::info!(edge, firmware = ?firmware.map(|v| format!("{v:#06x}")), improved, "DualSense: rumble emulation");
            improved
        };
        // Sets the state, and tells the motor speeds the title (and the
        // haptics, over Bluetooth) want and the audio route wanted.
        let set = |state: Option<PadState>| {
            lock().iter_mut().find(|pad| pad.id == id).map(|pad| {
                pad.state = state;
                (merge_rumble(pad.rumble, pad.haptic_rumble), pad.route)
            })
        };
        // SAFETY: unnamed manual-reset events; no security attributes.
        let (event, wrote) = unsafe {
            (
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
            )
        };
        // The speeds and effects the pad was sent last (a new connection's
        // motors are still) and the ones the title wants.
        let (mut sent, mut wanted) = ((0, 0), (0, 0));
        let mut sent_triggers = Triggers::default();
        let mut sent_lightbar = None;
        // When the last output report did not go out: it is sent again from
        // then on, without hammering a busy pad.
        let mut retry_output_at = None;
        let mut retry = OutputRetry::default();
        // `LARP_DS_HAPTICS`: the actuators play the title's haptics by USB
        // audio, so the rumble emulation bits are set only while a motor runs.
        // The same over Bluetooth with `LARP_DS_BT_HAPTICS=1` (HD haptics).
        let audio_haptics = kind == Sony::DualSense && (haptics_on() || bluetooth && bt_hd_haptics());
        // The audio route the Bluetooth stream wants, and the one sent.
        let (mut route_wanted, mut route_sent) = (None, None);
        // The motors just stopped with the audio haptics on: one more report
        // with the emulation bits off gives the actuators back to the audio.
        let mut restore_audio_haptics = false;
        // Clear any leftover adaptive-trigger resistance from a previous
        // session before the title sets new effects (#1285).
        release_adaptive_triggers(handle, wrote, kind, bluetooth, reports.output, audio_haptics);
        // The light bar is taken over (once it went out) the first time it
        // has a colour to show: at once with the police flash or
        // `LARP_DS_LIGHTBAR`, else when the title sends its own.
        let mut lightbar_ready = false;
        let why = 'pad: loop {
            if event.is_null() {
                break 'pad "no event";
            }
            let wanted_triggers = triggers();
            let lightbar = if kind == Sony::DualSense { lightbar_now() } else { None };
            retry.lightbar(lightbar.is_some());
            let need_lightbar = retry.lightbar_pending(lightbar, lightbar_ready) != sent_lightbar;
            let route_out = route_wanted.filter(|_| route_wanted != route_sent);
            if (wanted != sent
                || wanted_triggers != sent_triggers
                || need_lightbar
                || restore_audio_haptics
                || route_out.is_some())
                && reports.output > 0
                && !wrote.is_null()
                && retry_output_at.is_none_or(|at| Instant::now() >= at)
            {
                if lightbar.is_some() && !lightbar_ready && retry.try_setup() {
                    lightbar_ready = write(handle, wrote, &lightbar_setup_report(bluetooth, reports.output));
                    if lightbar_ready {
                        tracing::info!(bluetooth, "DualSense light bar: taken over (LARP_DS_LIGHTBAR, LARP_DS_POLICE, title)");
                    } else if retry.setup_failed() {
                        tracing::warn!(bluetooth, "DualSense light bar setup rejected; leaving the light bar alone");
                    }
                }
                let lightbar_out = lightbar.filter(|_| lightbar_ready);
                let outgoing_triggers = resolve_trigger_transition(sent_triggers, wanted_triggers);
                // Stopping the motors: this report still has the emulation
                // bits (motors at 0), so the emulated rumble surely stops.
                let stopping = audio_haptics && wanted == (0, 0) && sent != (0, 0);
                let report = output_report_with(
                    kind,
                    bluetooth,
                    reports.output,
                    wanted.0,
                    wanted.1,
                    outgoing_triggers,
                    lightbar_out,
                    audio_haptics && !stopping,
                    route_out,
                    improved,
                );
                let effect_sent = write(handle, wrote, &report);
                if effect_sent {
                    sent = wanted;
                    sent_triggers = wanted_triggers;
                    sent_lightbar = lightbar_out;
                    restore_audio_haptics = stopping;
                    if route_out.is_some() {
                        route_sent = route_out;
                        tracing::info!(route = ?route_out, "DualSense audio route sent (LARP_DS_BT_SPEAKER)");
                    }
                }
                if effect_sent && (lightbar.is_none() || lightbar_ready || !retry.try_setup()) {
                    retry_output_at = None;
                    retry.sent();
                } else {
                    if retry_output_at.is_none() {
                        tracing::warn!(
                            pad = kind.name(),
                            bluetooth,
                            "PlayStation output was not sent; retrying the latest effect"
                        );
                    }
                    // A failed Bluetooth or USB write must not become the
                    // last sent effect. Retry without hammering a busy pad:
                    // 80 ms, then twice as long each time up to 2 s.
                    retry_output_at = Some(Instant::now() + retry.failed());
                }
            }
            // SAFETY: plain data; only the event is set.
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            overlapped.hEvent = event;
            let mut got = 0;
            // SAFETY: the buffer and `overlapped` outlive the read: every way
            // out below waits for it to end first.
            let started = unsafe {
                ReadFile(
                    handle,
                    reports.input.as_mut_ptr(),
                    reports.input.len() as u32,
                    std::ptr::null_mut(),
                    &mut overlapped,
                )
            };
            // SAFETY: plain query.
            if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
                break 'pad "read failed";
            }
            loop {
                // SAFETY: the read started above.
                let done =
                    unsafe { GetOverlappedResultEx(handle, &overlapped, &mut got, QUIET_MS, 0) };
                if done != 0 {
                    if got == 0 {
                        break 'pad "read nothing";
                    }
                    break;
                }
                // SAFETY: plain query.
                if unsafe { GetLastError() } != WAIT_TIMEOUT {
                    break 'pad "read failed";
                }
                // Silent: whatever was held is not held any more, and the
                // pad may be gone without the read failing.
                set(None);
                if !full_reports(handle, kind, &mut reports.feature) {
                    // SAFETY: cancel the read and wait for it to end, so
                    // nothing writes into the input buffer once we return.
                    unsafe {
                        CancelIoEx(handle, &overlapped);
                        GetOverlappedResult(handle, &overlapped, &mut got, 1);
                    }
                    break 'pad "not answering";
                }
            }
            let report = &reports.input[..got as usize];
            // The adapter without a pad: nothing held, and no pad listed.
            let state = if dongle && dongle_empty(report) {
                Some(None)
            } else {
                parse(kind, report, bluetooth).map(Some)
            };
            if let Some(state) = state
                && let Some((asked, route)) = set(state)
            {
                wanted = asked;
                route_wanted = route;
            }
        };
        tracing::info!(
            why,
            pad = kind.name(),
            bluetooth,
            "PlayStation pad disconnected"
        );
        // Release adaptive triggers before closing the HID handle so resistance
        // does not stick until the pad is power-cycled (#1285).
        release_adaptive_triggers(handle, wrote, kind, bluetooth, reports.output, audio_haptics);
        lock().retain(|pad| pad.id != id);
        // SAFETY: ours, and nothing uses them any more.
        unsafe {
            for event in [event, wrote] {
                if !event.is_null() {
                    CloseHandle(event);
                }
            }
            CloseHandle(handle);
        }
    }

    /// Writes DualSense `effect_off` (mode `0x05`) on both triggers. No-op for
    /// DualShock 4 or when output reports / write event are unavailable.
    /// `audio_haptics` as the reader's (`LARP_DS_HAPTICS` on USB,
    /// `LARP_DS_BT_HAPTICS=1` over Bluetooth): with it the report has no
    /// rumble emulation bits, so it does not take the actuators from the audio.
    fn release_adaptive_triggers(
        handle: HANDLE,
        wrote: HANDLE,
        kind: Sony,
        bluetooth: bool,
        output_len: usize,
        audio_haptics: bool,
    ) {
        if kind != Sony::DualSense || output_len == 0 || wrote.is_null() {
            return;
        }
        let off = Triggers {
            left: effect_off(),
            right: effect_off(),
        };
        // With the audio haptics on, no rumble emulation bits: the triggers only.
        let report = output_report(kind, bluetooth, output_len, 0, 0, off, None, audio_haptics, None);
        if !write(handle, wrote, &report) {
            tracing::debug!(
                pad = kind.name(),
                bluetooth,
                "DualSense adaptive-trigger release report did not go out"
            );
        }
    }

    /// The pad at `path` opened for reading and writing, which pad it is and
    /// whether it is the DualShock 4 adapter; `None` when it is something
    /// else or cannot be opened.
    fn open(path: &[u16]) -> Option<(HANDLE, Reports, Sony, bool)> {
        let mut name = path.to_vec();
        name.push(0);
        // SAFETY: a terminated path; no security attributes or template.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut attributes = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        // SAFETY: an open device and room for its attributes.
        let ours = unsafe { HidD_GetAttributes(handle, &mut attributes) }
            .then(|| Sony::of(attributes.VendorID, attributes.ProductID))
            .flatten();
        if let Some(pad) = ours
            && let Some(reports) = Reports::for_device(handle)
        {
            let dongle = attributes.VendorID == SONY && attributes.ProductID == DONGLE;
            return Some((handle, reports, pad, dongle));
        }
        // SAFETY: just opened.
        unsafe { CloseHandle(handle) };
        None
    }

    /// The device paths of the HID devices present, without terminators
    /// (also [`super::super::generic`]'s scan).
    pub(in super::super) fn hid_paths() -> Vec<Vec<u16>> {
        let mut paths = Vec::new();
        // SAFETY: plain queries into buffers we own; the list is destroyed
        // before returning.
        unsafe {
            let mut guid = std::mem::zeroed();
            HidD_GetHidGuid(&mut guid);
            let set = SetupDiGetClassDevsW(
                &guid,
                std::ptr::null(),
                std::ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            );
            if set == INVALID_HANDLE_VALUE as isize {
                return paths;
            }
            for index in 0.. {
                let mut interface = SP_DEVICE_INTERFACE_DATA {
                    cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                    ..std::mem::zeroed()
                };
                if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, index, &mut interface)
                    == 0
                {
                    break;
                }
                let mut size = 0;
                SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &interface,
                    std::ptr::null_mut(),
                    0,
                    &mut size,
                    std::ptr::null_mut(),
                );
                if size == 0 {
                    continue;
                }
                // u64s keep the detail's alignment.
                let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
                let detail = buffer
                    .as_mut_ptr()
                    .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
                (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &interface,
                    detail,
                    size,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ) == 0
                {
                    continue;
                }
                let start = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
                let room = (size as usize
                    - std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath))
                    / 2;
                let wide = std::slice::from_raw_parts(start, room);
                let end = wide.iter().position(|&c| c == 0).unwrap_or(room);
                paths.push(wide[..end].to_vec());
            }
            SetupDiDestroyDeviceInfoList(set);
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_playstation_pad_is_found_by_its_device_path() {
        use super::{Sony, in_path};
        let usb = r"\\?\HID#VID_054C&PID_0CE6&MI_03#8&1a2b3c&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let bluetooth = r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#9&2b3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let edge = r"\\?\HID#VID_054C&PID_0DF2#7&aa&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let ds4 = r"\\?\HID#VID_054C&PID_09CC#7&bb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let xbox = r"\\?\HID#VID_045E&PID_0B13&IG_00#7&cc&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let sony_other = r"\\?\HID#VID_054C&PID_1234#7&dd&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(in_path(usb), Some(Sony::DualSense));
        assert_eq!(in_path(bluetooth), Some(Sony::DualSense));
        assert_eq!(in_path(edge), Some(Sony::DualSense));
        assert_eq!(in_path(ds4), Some(Sony::DualShock4));
        assert_eq!(in_path(xbox), None);
        assert_eq!(in_path(sony_other), None);
        // Sony headphones share the vendor id: not a pad.
        let headphones = r"\\?\hid#{0000111e-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0d58#a&2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(in_path(headphones), None);
        assert_eq!(in_path("no ids here"), None);
    }

    #[test]
    fn an_sdl_dualsense_on_bluetooth_finds_its_hid_path() {
        use super::{bluetooth_dualsense, pick_bluetooth_path};
        let bt = r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#9&1a2b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let bt2 = r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0df2#9&3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let usb = r"\\?\HID#VID_054C&PID_0CE6&MI_03#8&2f&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let ds4_bt = r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&09cc#9&5e&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert!(bluetooth_dualsense(bt) && bluetooth_dualsense(bt2));
        assert!(bluetooth_dualsense(&bt.to_ascii_uppercase()));
        assert!(!bluetooth_dualsense(usb), "a DualSense on USB has its sound card");
        assert!(!bluetooth_dualsense(ds4_bt), "no DualShock 4");
        let both = vec![bt.to_owned(), bt2.to_owned()];
        // SDL names it (any case): that one.
        assert_eq!(pick_bluetooth_path(Some(&bt2.to_ascii_uppercase()), &both), Some(1));
        // SDL names none, or another device: only a sole candidate is sure.
        assert_eq!(pick_bluetooth_path(None, &both), None);
        assert_eq!(pick_bluetooth_path(Some(usb), &both), None);
        assert_eq!(pick_bluetooth_path(None, &both[..1]), Some(0));
        assert_eq!(pick_bluetooth_path(Some("XInput#0"), &both[1..]), Some(0));
        assert_eq!(pick_bluetooth_path(Some(bt), &[]), None);
    }

    use super::*;

    #[test]
    fn automatic_input_prefers_the_remapper_in_any_slot_and_falls_back_to_hid() {
        let physical = PadState {
            buttons: A,
            ..PadState::default()
        };
        let remapped = PadState {
            buttons: Y,
            ..PadState::default()
        };
        let mut assigned = [None; super::super::PADS];
        let none = [None; super::super::PADS];
        let xinput = [None, None, Some(remapped), None];

        assert_eq!(
            slots(Mode::Auto, none, &mut assigned, || vec![(1, physical)])[0],
            Some(physical)
        );
        assert_eq!(
            slots(Mode::Auto, xinput, &mut assigned, || panic!(
                "HID not needed"
            )),
            xinput
        );
        assert_eq!(
            slots(Mode::Off, none, &mut assigned, || panic!("HID disabled")),
            none
        );
        assert_eq!(
            slots(Mode::Auto, none, &mut assigned, || vec![(2, physical)])[0],
            Some(physical)
        );
    }

    #[test]
    fn a_surviving_hid_pad_keeps_its_slot_through_disconnect_and_reconnect() {
        let a = PadState {
            buttons: A,
            ..PadState::default()
        };
        let b = PadState {
            buttons: B,
            ..PadState::default()
        };
        let x = PadState {
            buttons: X,
            ..PadState::default()
        };
        let xinput = [None, Some(x), None, None];
        let mut assigned = [None; super::super::PADS];
        assert_eq!(
            slots(Mode::Both, xinput, &mut assigned, || vec![(7, a), (8, b)]),
            [Some(a), Some(x), Some(b), None]
        );
        assert_eq!(
            slots(Mode::Both, xinput, &mut assigned, || vec![(8, b)]),
            [None, Some(x), Some(b), None]
        );
        assert_eq!(
            slots(Mode::Both, xinput, &mut assigned, || vec![(8, b), (9, a)]),
            [Some(a), Some(x), Some(b), None]
        );
    }

    #[test]
    fn the_pairing_report_holds_the_address() {
        let mut pairing = [0u8; 20];
        pairing[0] = 0x09;
        pairing[1..7].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(mac(&pairing), Some([1, 2, 3, 4, 5, 6]));
        // a pad that answered with nothing cannot be told apart
        assert_eq!(mac(&[0x09; 1]), None);
        assert_eq!(mac(&[0x09, 0, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn a_usb_report_reads_as_a_pad() {
        let mut report = [0u8; 64];
        report[0] = 0x01;
        report[1..5].copy_from_slice(&[0, 255, 128, 128]); // left stick: left, down
        report[5] = 255; // L2
        report[8] = 0x20 | 2; // cross, D-pad right
        report[9] = 0x20 | 0x01; // options, L1
        let pad = parse(Sony::DualSense, &report, false).unwrap();
        assert_eq!(pad.buttons, A | RIGHT | MENU | LEFT_SHOULDER);
        assert_eq!(
            (pad.left_x, pad.left_y, pad.left_trigger),
            (-1.0, -1.0, 1.0)
        );
        assert!(pad.right_x.abs() < 0.01 && pad.right_y.abs() < 0.01);
    }

    #[test]
    fn bluetooth_reports_read_one_byte_further_in() {
        let mut report = [0u8; 78];
        report[0] = 0x31;
        report[2..6].copy_from_slice(&[128, 0, 255, 128]); // left up, right right
        report[7] = 255; // R2
        report[9] = 0x80 | 8; // triangle, D-pad centred
        let pad = parse(Sony::DualSense, &report, true).unwrap();
        assert_eq!(pad.buttons, Y);
        assert_eq!(
            (pad.left_y, pad.right_x, pad.right_trigger),
            (1.0, 1.0, 1.0)
        );
        // the same bytes over USB are not a pad report
        assert_eq!(parse(Sony::DualSense, &report, false), None);
    }

    #[test]
    fn the_short_bluetooth_report_reads_too() {
        let mut report = [0u8; 78];
        report[0] = 0x01;
        report[1..5].copy_from_slice(&[128; 4]);
        report[5] = 0x40 | 4; // circle, D-pad down
        report[7] = 0x02; // touchpad click
        report[8] = 128; // L2 halfway
        let pad = parse(Sony::DualSense, &report, true).unwrap();
        assert_eq!(pad.buttons, B | DOWN | VIEW);
        assert!((pad.left_trigger - 0.5).abs() < 0.01);
    }

    // Ported from VIscosity's hid.rs tests (commit d8db7a0), adapted to
    // this reader.

    /// FAVELA (20/12): 128 is the middle of every stick, exactly; both ends reach 1.
    #[test]
    fn the_middle_of_every_stick_is_zero() {
        for kind in [Sony::DualSense, Sony::DualShock4] {
            let read = |sticks: [u8; 4]| {
                let mut r = dualsense_usb(sticks, [0, 0], [8, 0, 0]);
                if kind == Sony::DualShock4 {
                    r[5] = 8;
                }
                let p = parse(kind, &r, false).unwrap();
                [p.left_x, p.left_y, p.right_x, p.right_y]
            };
            assert_eq!(read([128; 4]).map(f32::to_bits), [0; 4], "{kind:?}");
            for i in 0..4 {
                let mut low = [128; 4];
                low[i] = 0;
                let mut high = [128; 4];
                high[i] = 255;
                let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
                assert_eq!(read(low)[i], -sign, "{kind:?} axis {i}");
                assert_eq!(read(high)[i], sign, "{kind:?} axis {i}");
            }
        }
    }

    /// A DualSense USB report: sticks, triggers, counter, three button
    /// bytes, the rest zero.
    fn dualsense_usb(sticks: [u8; 4], triggers: [u8; 2], buttons: [u8; 3]) -> Vec<u8> {
        let mut r = vec![0u8; 64];
        r[0] = 0x01;
        r[1..5].copy_from_slice(&sticks);
        r[5..7].copy_from_slice(&triggers);
        r[8..11].copy_from_slice(&buttons);
        r
    }

    fn at_rest(v: f32) -> bool {
        v.abs() < 0.01
    }

    #[test]
    fn a_dualsense_on_usb_reads_as_a_console_pad() {
        // Cross, R1, Options, D-pad down-left; left stick fully up and
        // left, right stick at rest, L2 full.
        let r = dualsense_usb([0, 0, 128, 128], [255, 0], [0x20 | 5, 0x02 | 0x20, 0]);
        let pad = parse(Sony::DualSense, &r, false).unwrap();
        assert_eq!(pad.buttons, A | RIGHT_SHOULDER | MENU | DOWN | LEFT);
        assert_eq!((pad.left_x, pad.left_y), (-1.0, 1.0));
        assert!(at_rest(pad.right_x) && at_rest(pad.right_y));
        assert_eq!((pad.left_trigger, pad.right_trigger), (1.0, 0.0));
    }

    #[test]
    fn a_dualsense_on_bluetooth_reads_in_both_report_forms() {
        // The full report: the USB layout one byte later.
        let usb = dualsense_usb([255, 255, 0, 255], [0, 128], [0x80 | 8, 0x40, 0x02]);
        let mut full = vec![0x31, 0x00];
        full.extend(&usb[1..]);
        full.resize(78, 0);
        let pad = parse(Sony::DualSense, &full, true).unwrap();
        assert_eq!(pad, parse(Sony::DualSense, &usb, false).unwrap());
        assert_eq!(pad.buttons, Y | LEFT_STICK | VIEW);
        assert_eq!(
            (pad.left_x, pad.left_y, pad.right_x, pad.right_y),
            (1.0, -1.0, -1.0, -1.0)
        );
        // The short report before the full ones are asked for: buttons
        // before triggers.
        let short = [0x01, 128, 128, 128, 128, 0x10, 0x01, 0, 0, 255];
        let pad = parse(Sony::DualSense, &short, true).unwrap();
        assert_eq!(pad.buttons, X | UP | LEFT_SHOULDER);
        assert_eq!(pad.right_trigger, 1.0);
    }

    #[test]
    fn a_dualshock_4_reads_on_usb_and_bluetooth() {
        let mut usb = vec![0u8; 64];
        usb[0] = 0x01;
        usb[1..5].copy_from_slice(&[128, 128, 255, 0]);
        usb[5] = 0x40 | 2; // circle, D-pad right
        usb[6] = 0x10 | 0x80; // share, R3
        usb[7] = 0x02; // touchpad click
        usb[8] = 0;
        usb[9] = 255;
        let pad = parse(Sony::DualShock4, &usb, false).unwrap();
        assert_eq!(pad.buttons, B | RIGHT | VIEW | RIGHT_STICK);
        assert_eq!(
            (pad.right_x, pad.right_y, pad.right_trigger),
            (1.0, 1.0, 1.0)
        );
        assert!(at_rest(pad.left_x) && at_rest(pad.left_y) && pad.left_trigger == 0.0);
        // The same 0x01 report on Bluetooth, before the full ones: the 10
        // bytes the pad sends then.
        assert_eq!(parse(Sony::DualShock4, &usb[..10], true), Some(pad));
        // The full Bluetooth report: two bytes further in.
        let mut bt = vec![0x11, 0xC0, 0x00];
        bt.extend(&usb[1..]);
        bt.resize(547, 0);
        assert_eq!(parse(Sony::DualShock4, &bt, true), Some(pad));
        // Reports that are not input state, or too short.
        assert_eq!(parse(Sony::DualShock4, &[0x05, 0, 0], false), None);
        assert_eq!(parse(Sony::DualShock4, &usb[..9], false), None);
        assert_eq!(parse(Sony::DualSense, &[], false), None);
        // A DualShock 4 report is not a DualSense's, nor the other way.
        assert_eq!(parse(Sony::DualSense, &bt, true), None);
        assert_eq!(parse(Sony::DualShock4, &[0x31; 78], true), None);
    }

    #[test]
    fn the_adapter_without_a_pad_reads_as_no_pad() {
        let mut report = [0u8; 64];
        report[0] = 0x01;
        assert!(!dongle_empty(&report));
        report[31] = 0x04;
        assert!(dongle_empty(&report));
        // only the 64-byte USB report says so
        assert!(!dongle_empty(&report[..32]));
    }

    #[test]
    fn a_bluetooth_serial_number_holds_the_address_last_byte_first() {
        let pairing = Some([0x56, 0x34, 0x12, 0xEF, 0xCD, 0xAB]);
        assert_eq!(serial_mac("abcdef123456"), pairing);
        assert_eq!(serial_mac("AB:CD:EF:12:34:56"), pairing);
        assert_eq!(serial_mac("ab-cd-ef-12-34-56"), pairing);
        assert_eq!(serial_mac("000000000000"), None);
        assert_eq!(serial_mac("abcdef12345"), None);
        assert_eq!(serial_mac("abcdef1234567"), None);
        assert_eq!(serial_mac("Wireless Controller"), None);
        assert_eq!(serial_mac(""), None);
    }

    #[test]
    fn the_crc_is_ieee_crc_32() {
        assert_eq!(crc32(&[b"1234", b"56789"]), 0xCBF4_3926);
    }

    #[test]
    fn rumble_reports_put_the_motors_where_sony_reads_them() {
        let r = rumble_report(Sony::DualSense, false, 48, 0xFF00, 0x8000, Triggers::default());
        assert_eq!(r.len(), 48);
        assert_eq!(&r[..5], &[0x02, 0x03, 0x00, 0x80, 0xFF]);
        let r = rumble_report(Sony::DualShock4, false, 32, 0x1000, 0x2000, Triggers::default());
        assert_eq!(r.len(), 32);
        assert_eq!(&r[..6], &[0x05, 0x01, 0x00, 0x00, 0x20, 0x10]);
        // Over Bluetooth the CRC ends the 78-byte report however long the
        // write is.
        for pad in [Sony::DualSense, Sony::DualShock4] {
            for length in [78, 547] {
                let r = rumble_report(pad, true, length, 0xFFFF, 0, Triggers::default());
                assert_eq!(r.len(), length);
                let crc = crc32(&[&[0xA2], &r[..74]]);
                assert_eq!(&r[74..78], &crc.to_le_bytes());
                assert!(r[78..].iter().all(|&b| b == 0));
            }
        }
        let r = rumble_report(Sony::DualSense, true, 547, 0xFFFF, 0, Triggers::default());
        assert_eq!(&r[..7], &[0x31, 0x00, 0x10, 0x03, 0x00, 0x00, 0xFF]);
        let r = rumble_report(Sony::DualShock4, true, 547, 0xFFFF, 0, Triggers::default());
        assert_eq!(&r[..8], &[0x11, 0xC0, 0x00, 0x01, 0x00, 0x00, 0x00, 0xFF]);
    }

    #[test]
    fn dualsense_reports_carry_trigger_effects() {
        let triggers = Triggers {
            right: [0x06, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            left: [0x03, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20],
        };
        let r = rumble_report(Sony::DualSense, false, 48, 0, 0, triggers);
        assert_eq!(r[1], 0x03 | 0x04 | 0x08);
        assert_eq!(&r[11..22], &triggers.right);
        assert_eq!(&r[22..33], &triggers.left);

        // Bluetooth moves the shared part three bytes in, so the effects do
        // too.
        let r = rumble_report(Sony::DualSense, true, 547, 0, 0, triggers);
        assert_eq!(r[3], 0x03 | 0x04 | 0x08);
        assert_eq!(&r[13..24], &triggers.right);
        assert_eq!(&r[24..35], &triggers.left);

        // The DualShock 4 has no adaptive triggers; only the motors.
        let r = rumble_report(Sony::DualShock4, false, 32, 0, 0, triggers);
        assert_eq!(r[1], 0x01);
        assert!(r[2..].iter().all(|&b| b == 0));
    }

    #[test]
    fn audio_haptics_keep_the_rumble_emulation_bits_off_while_the_motors_are_still() {
        let triggers = Triggers {
            right: [0x06, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            left: [0x03, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20],
        };
        // Motors still: only the triggers' bits, and the light bar's.
        let r = output_report(Sony::DualSense, false, 48, 0, 0, triggers, Some([1, 2, 3]), true, None);
        assert_eq!(r[1], 0x04 | 0x08);
        assert_eq!(r[2], 0x04, "the light bar still");
        assert_eq!(&r[45..48], &[1, 2, 3]);
        let r = output_report(Sony::DualSense, true, 547, 0, 0, Triggers::default(), None, true, None);
        assert_eq!(r[3], 0x00);
        // A motor below one step of the report's byte is still.
        let r = output_report(Sony::DualSense, false, 48, 0x00FF, 0, Triggers::default(), None, true, None);
        assert_eq!(r[1], 0x00);
        // A motor running: emulated rumble as before.
        let r = output_report(Sony::DualSense, false, 48, 0xFF00, 0, triggers, None, true, None);
        assert_eq!(&r[1..5], &[0x03 | 0x04 | 0x08, 0x00, 0x00, 0xFF]);
        // Without the audio haptics: as always.
        let r = output_report(Sony::DualSense, false, 48, 0, 0, Triggers::default(), None, false, None);
        assert_eq!(r[1], 0x03);
        // The DualShock 4 has no audio haptics.
        let r = output_report(Sony::DualShock4, false, 32, 0, 0, Triggers::default(), None, true, None);
        assert_eq!(r[1], 0x01);
    }

    #[test]
    fn haptics_bt_speaker_route_bytes_in_the_0x31_report() {
        let speaker = SpeakerRoute::Speaker { volume: 0x64, noise_cancel: false };
        let r = output_report(Sony::DualSense, true, 547, 0, 0, Triggers::default(), None, false, Some(speaker));
        assert_eq!(r.len(), 547);
        // valid_flag0: the rumble emulation, speaker volume and audio control.
        assert_eq!(r[3], 0x03 | 0x20 | 0x80);
        assert_eq!(r[4], 0x80, "valid_flag1: audio control 2");
        assert_eq!(r[3 + 5], 0x64, "speaker volume");
        assert_eq!(r[3 + 7], 0x30, "output path 3: the speaker");
        assert_eq!(r[3 + 37], 3, "the speaker's preamp gain");
        assert_eq!(r[74..78], crc32(&[&[0xA2], &r[..74]]).to_le_bytes());
        // The 0x08 bit with LARP_DS_BT_NC.
        let nc = SpeakerRoute::Speaker { volume: 0x50, noise_cancel: true };
        let r = output_report(Sony::DualSense, true, 547, 0, 0, Triggers::default(), None, true, Some(nc));
        assert_eq!((r[3], r[3 + 5], r[3 + 7]), (0x20 | 0x80, 0x50, 0x38));
        // Back to the jack: audio control alone, at 0.
        let r = output_report(Sony::DualSense, true, 547, 0, 0, Triggers::default(), None, true, Some(SpeakerRoute::Headphones));
        assert_eq!((r[3], r[4], r[3 + 5], r[3 + 7], r[3 + 37]), (0x80, 0, 0, 0, 0));
        // No route: nothing of it.
        let r = output_report(Sony::DualSense, true, 547, 0, 0, Triggers::default(), None, true, None);
        assert_eq!((r[3], r[4], r[3 + 5], r[3 + 7], r[3 + 37]), (0, 0, 0, 0, 0));
        // The DualShock 4 has no such route.
        let r = output_report(Sony::DualShock4, true, 547, 0, 0, Triggers::default(), None, false, Some(speaker));
        assert_eq!(r[..8], [0x11, 0xC0, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn haptics_bt_rumble_takes_the_larger_speed_on_each_motor() {
        assert_eq!(merge_rumble((0x1000, 0x9000), (0x8000, 0)), (0x8000, 0x9000));
        assert_eq!(merge_rumble((0, 0), (0, 0)), (0, 0));
    }

    #[test]
    fn haptics_bt_speaker_gives_the_jack_back_at_exit() {
        let speaker = SpeakerRoute::Speaker { volume: 0x64, noise_cancel: false };
        assert_eq!(route_at_exit(Some(speaker)), Some(SpeakerRoute::Headphones));
        // A pad never routed is left alone; the jack stays the jack.
        assert_eq!(route_at_exit(None), None);
        assert_eq!(route_at_exit(Some(SpeakerRoute::Headphones)), Some(SpeakerRoute::Headphones));
        // With the motors stopped in the same report: emulation bits, motors
        // at 0, and the way back to the jack.
        let r = output_report(Sony::DualSense, true, 547, 0, 0, Triggers::default(), None, false, route_at_exit(Some(speaker)));
        assert_eq!((r[3], r[3 + 2], r[3 + 3], r[3 + 7]), (0x03 | 0x80, 0, 0, 0));
    }

    #[test]
    fn haptics_bt_hd_trigger_release_has_no_emulation_bits() {
        // The reader's first and last report (the triggers' release) with
        // the HD haptics over Bluetooth: no 0x01|0x02, so the actuators stay
        // with the audio; without them, as always.
        let off = Triggers { left: effect_off(), right: effect_off() };
        let r = output_report(Sony::DualSense, true, 547, 0, 0, off, None, true, None);
        assert_eq!(r[3] & 0x03, 0);
        assert_eq!(r[3] & 0x0C, 0x0C, "the triggers still");
        let r = output_report(Sony::DualSense, true, 547, 0, 0, off, None, false, None);
        assert_eq!(r[3] & 0x03, 0x03);
    }

    #[test]
    fn failed_output_backs_off_and_a_refused_light_bar_is_given_up() {
        use std::time::Duration;
        let mut retry = OutputRetry::default();
        let waits: Vec<_> = (0..7).map(|_| retry.failed()).collect();
        let ms = |n| Duration::from_millis(n);
        assert_eq!(waits, [ms(80), ms(160), ms(320), ms(640), ms(1280), ms(2000), ms(2000)]);
        retry.sent();
        assert_eq!(retry.failed(), ms(80), "a write that went out starts over");

        let blue = Some([0, 0, 255]);
        let mut retry = OutputRetry::default();
        retry.lightbar(true);
        assert!(retry.try_setup());
        assert_eq!(retry.lightbar_pending(blue, false), blue);
        assert!(!retry.setup_failed());
        assert!(!retry.setup_failed());
        assert!(retry.setup_failed(), "the third refusal gives it up");
        assert!(!retry.try_setup());
        assert_eq!(retry.lightbar_pending(blue, false), None, "no longer owed: no endless writes");
        assert_eq!(retry.lightbar_pending(blue, true), blue);
        retry.lightbar(true);
        assert!(!retry.try_setup(), "the same colour stream: still given up");
        retry.lightbar(false);
        retry.lightbar(true);
        assert!(retry.try_setup(), "a colour again after none: tried afresh");
    }

    /// The 16 value bytes of an effect object, `head` first, zeros after.
    fn values(head: &[u8]) -> [u8; 16] {
        let mut v = [0u8; 16];
        v[..head.len()].copy_from_slice(head);
        v
    }

    #[test]
    fn title_effects_go_to_the_trigger_their_target_names() {
        let weapon = values(&[2, 6, 8]);
        let weapon_bytes = [0x25, 0x44, 0x00, 0x07, 0, 0, 0, 0, 0, 0, 0];
        let mut found = Triggers::default();
        let mut lightbar = None;
        // Target 2 is L2 (the brake), 3 is R2.
        apply_effect(&mut found, &mut lightbar, 4, 2, &weapon);
        assert_eq!(found.left, weapon_bytes);
        assert_eq!(found.right, [0; 11]);
        apply_effect(&mut found, &mut lightbar, 3, 3, &values(&[5, 3]));
        assert_eq!(found.right[0], 0x21);
        assert_eq!(found.left, weapon_bytes);
        // Targets 0 and 1 are the motors (rumble), others unknown: nothing.
        let before = found;
        for target in [0, 1, 5, 99] {
            apply_effect(&mut found, &mut lightbar, 4, target, &weapon);
        }
        assert_eq!(found, before);
        assert_eq!(lightbar, None);
        // A kind that is no trigger's leaves the trigger as it was.
        apply_effect(&mut found, &mut lightbar, 1, 3, &values(&[0xFF, 0, 0]));
        assert_eq!(found, before);
    }

    #[test]
    fn target_4_is_the_title_s_light_bar_colour() {
        let mut found = Triggers::default();
        let mut lightbar = None;
        apply_effect(&mut found, &mut lightbar, 1, 4, &values(&[0xFF, 0x10, 0x20, 0x30]));
        assert_eq!(lightbar, Some([0xFF, 0x10, 0x20]));
        // Not a trigger effect: neither trigger changes.
        assert_eq!(found, Triggers::default());
        // Kind 2 on the light bar puts the PS5 default back.
        apply_effect(&mut found, &mut lightbar, 2, 4, &values(&[]));
        assert_eq!(lightbar, Some(LIGHTBAR_DEFAULT));
        // Other kinds on the light bar change nothing.
        apply_effect(&mut found, &mut lightbar, 4, 4, &values(&[1, 2, 3]));
        assert_eq!(lightbar, Some(LIGHTBAR_DEFAULT));
        assert_eq!(found, Triggers::default());
    }

    #[test]
    fn a_trigger_keeps_its_effect_until_the_title_releases_that_trigger() {
        let mut found = Triggers::default();
        let mut lightbar = None;
        apply_effect(&mut found, &mut lightbar, 4, 2, &values(&[2, 6, 8]));
        apply_effect(&mut found, &mut lightbar, 5, 3, &values(&[4, 8, 30]));
        let both = found;
        assert_eq!((both.left[0], both.right[0]), (0x25, 0x26));
        // A later list with an R2 effect only keeps L2's.
        apply_effect(&mut found, &mut lightbar, 3, 3, &values(&[5, 3]));
        assert_eq!(found.left, both.left);
        assert_eq!(found.right[0], 0x21);
        // Off on R2 clears R2 alone; the pad loop then sends its release.
        apply_effect(&mut found, &mut lightbar, 2, 3, &values(&[]));
        assert_eq!(found.right, [0; 11]);
        assert_eq!(found.left, both.left);
        let released = resolve_trigger_transition(both, found);
        assert_eq!(released.right, effect_off());
        assert_eq!(released.left, both.left);
        // A zero-strength effect is a release too (#875).
        apply_effect(&mut found, &mut lightbar, 4, 2, &values(&[2, 6, 0]));
        assert_eq!(found, Triggers::default());
    }

    #[test]
    fn an_effect_on_one_trigger_does_not_hide_the_other_s_level() {
        let built = Triggers {
            left: [0x25, 0x44, 0, 0x07, 0, 0, 0, 0, 0, 0, 0],
            right: [0; 11],
        };
        let levels = Triggers {
            left: vibration(1.0),
            right: vibration(0.5),
        };
        let picked = per_trigger(built, levels);
        assert_eq!(picked.left, built.left);
        assert_eq!(picked.right, levels.right);
        assert_eq!(per_trigger(Triggers::default(), levels), levels);
    }

    #[test]
    fn the_light_bar_follows_user_then_police_then_title_then_calm() {
        let user = Some([1, 2, 3]);
        let police = Some(POLICE_RED);
        let title = Some([9, 8, 7]);
        // The user's fixed colour wins over everything.
        assert_eq!(pick_lightbar(user, true, police, title), user);
        assert_eq!(pick_lightbar(user, false, None, title), user);
        // Then the police flash, over the title's colour.
        assert_eq!(pick_lightbar(None, true, police, title), police);
        // Then the title's colour.
        assert_eq!(pick_lightbar(None, true, None, title), title);
        assert_eq!(pick_lightbar(None, false, None, title), title);
        // Then CALM, with the police flash on; with it off the pad keeps
        // its own light.
        assert_eq!(pick_lightbar(None, true, None, None), Some(CALM));
        assert_eq!(pick_lightbar(None, false, None, None), None);
    }

    #[test]
    fn trigger_levels_use_the_vibration_form_and_release_cleanly() {
        let eff = vibration(1.0);
        assert_eq!(eff[0], 0x26);
        assert_eq!(&eff[1..3], &[0xFF, 0x03]);
        assert_eq!(&eff[3..7], &[0xFF, 0xFF, 0xFF, 0x3F]);
        assert_eq!(eff[9], 80);
        assert_eq!(vibration(0.0), [0u8; 11]);

        let active = Triggers {
            left: eff,
            right: [0u8; 11],
        };
        let released = resolve_trigger_transition(active, Triggers::default());
        assert_eq!(released.left, effect_off());
        assert_eq!(released.right, [0u8; 11]);
    }

    #[test]
    fn title_presets_encode_multi_position_and_lightbar() {
        let pistol = title_presets::resistance([1, 1, 1, 1, 1, 1, 1, 1, 2, 1]);
        assert_eq!(pistol[0], 0x21);
        assert_eq!(&pistol[1..3], &[0xFF, 0x03]);
        // Zone 8 has strength 2 (encoded 1), others have strength 1 (encoded 0).
        let packed = u32::from_le_bytes(pistol[3..7].try_into().unwrap());
        assert_eq!((packed >> (3 * 8)) & 0x7, 1);
        assert_eq!((packed >> (3 * 7)) & 0x7, 0);

        let brake = title_presets::resistance(title_presets::VEH_BRAKE_HEAVY);
        assert_eq!(brake[0], 0x21);
        // Zones 0..=2 disabled (0), zones 3..=9 enabled -> 0b11_1111_1000 = 0x03F8.
        assert_eq!(&brake[1..3], &[0xF8, 0x03]);

        let usb = rumble_report_with_lightbar(
            Sony::DualSense,
            false,
            48,
            0,
            0,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_MAGENTA),
        );
        assert_eq!(usb[2] & 0x04, 0x04);
        assert_eq!(&usb[45..48], &[0xF3, 0x30, 0xD9]);

        let bt = rumble_report_with_lightbar(
            Sony::DualSense,
            true,
            547,
            0,
            0,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_RED),
        );
        assert_eq!(bt[4] & 0x04, 0x04);
        assert_eq!(&bt[47..50], &[0xFF, 0x00, 0x00]);
    }

    #[test]
    fn the_police_flash_turns_red_and_blue_faster_with_more_stars() {
        assert_eq!(police_light(0, 0), None);
        assert_eq!(police_light(1, 0), Some(POLICE_RED));
        assert_eq!(police_light(1, 449), Some(POLICE_RED));
        assert_eq!(police_light(1, 450), Some(POLICE_BLUE));
        assert_eq!(police_light(5, 160), Some(POLICE_BLUE));
        assert_eq!(police_light(6, 320), Some(POLICE_RED));
    }

    #[test]
    fn the_light_bar_is_set_up_apart_from_its_colours() {
        let usb = lightbar_setup_report(false, 48);
        assert_eq!((usb[0], usb[1 + 38], usb[1 + 41]), (0x02, 0x02, 0x02));
        let bt = lightbar_setup_report(true, 547);
        assert_eq!((bt.len(), bt[0], bt[3 + 38], bt[3 + 41]), (547, 0x31, 0x02, 0x02));
        assert_eq!(bt[74..78], crc32(&[&[0xA2], &bt[..74]]).to_le_bytes());
        let colour =
            rumble_report_with_lightbar(Sony::DualSense, true, 547, 0, 0, Triggers::default(), Some(POLICE_BLUE));
        assert_eq!((colour[3 + 38], colour[3 + 41]), (0, 0));
        assert_eq!(&colour[3 + 44..3 + 47], &POLICE_BLUE);
    }

    #[test]
    fn sony_pads_are_known_by_vendor_and_product() {
        assert_eq!(Sony::of(0x054C, 0x0CE6), Some(Sony::DualSense));
        assert_eq!(Sony::of(0x054C, 0x0DF2), Some(Sony::DualSense));
        assert_eq!(Sony::of(0x054C, 0x05C4), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x09CC), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x0BA0), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x0268), None); // DualShock 3
        assert_eq!(Sony::of(0x045E, 0x0B12), None);
    }

    /// With a pad connected: sends the fixed test effect (feedback on the
    /// right trigger, a weapon stop on the left) for a few seconds. A pad that
    /// takes it is easy to tell from one that does not.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a pad: cargo test -p darner-hle connected_playstation_triggers -- --ignored --nocapture"]
    fn connected_playstation_triggers() {
        use std::time::{Duration, Instant};
        // `test_mode` is read once, and nothing else has asked yet.
        // SAFETY: this test runs by itself; no other thread reads the environment.
        unsafe { std::env::set_var("LARP_DS_TRIGGERS", "2") };
        let found = Instant::now();
        while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("sending the fixed trigger effect for 8 seconds");
        std::thread::sleep(Duration::from_secs(8));
    }

    #[test]
    fn zero_strength_vibration_releases_trigger_off() {
        // #875: mode 0x26 with strength 0 must emit effect_off (0x05), not an
        // all-zones-enabled payload with force=0 (which DualSense latches stiff).
        let zero_vibration = ps5_trigger::encode(ps5_trigger::Trigger::Vibration {
            position: 0,
            amplitude: 0,
            frequency: 40,
        });
        assert_eq!(zero_vibration, effect_off());
        let zero_feedback = ps5_trigger::encode(ps5_trigger::Trigger::Feedback {
            position: 0,
            strength: 0,
        });
        assert_eq!(zero_feedback, effect_off());
        let active = Triggers {
            left: [0; 11],
            right: vibration(0.5),
        };
        let released = resolve_trigger_transition(active, Triggers::default());
        assert_eq!(released.right, effect_off());
    }

    /// With a pad connected: rumbles each PlayStation pad for a second, then
    /// prints every change of state for `DARNER_PAD_SECONDS` (default 20).
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a pad: cargo test -p darner-hle connected_playstation_pads -- --ignored --nocapture"]
    fn connected_playstation_pads() {
        use std::time::{Duration, Instant};
        let found = Instant::now();
        while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let ids: Vec<u64> = pads().iter().map(|&(id, _)| id).collect();
        eprintln!("PlayStation pads: {ids:?}");
        for &id in &ids {
            rumble(id, 0xFFFF, 0x8000);
        }
        std::thread::sleep(Duration::from_secs(1));
        for &id in &ids {
            rumble(id, 0, 0);
        }
        let seconds = std::env::var("DARNER_PAD_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(20);
        let end = Instant::now() + Duration::from_secs(seconds);
        let mut last = Vec::new();
        while Instant::now() < end {
            let now = pads();
            if now != last {
                for (id, pad) in &now {
                    eprintln!(
                        "pad {id}: buttons {:#06x} lt {:.2} rt {:.2} left ({:.2}, {:.2}) right ({:.2}, {:.2})",
                        pad.buttons,
                        pad.left_trigger,
                        pad.right_trigger,
                        pad.left_x,
                        pad.left_y,
                        pad.right_x,
                        pad.right_y
                    );
                }
                last = now;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// B19: as the game ends the light goes back to the player's colour
    /// (the variable's, else the menu's fixed one), else the default blue,
    /// whatever it showed.
    #[test]
    fn fim_devolve_luz_padrao() {
        use live::{Light, LightMode};
        let light = |mode, colour, brightness| Light { mode, colour, brightness };
        assert_eq!(exit_light_of(None, light(Some(LightMode::Game), None, 100)), LIGHTBAR_DEFAULT);
        assert_eq!(exit_light_of(None, light(Some(LightMode::Off), None, 100)), LIGHTBAR_DEFAULT);
        assert_eq!(exit_light_of(None, light(Some(LightMode::Fixed), Some([1, 2, 3]), 100)), [1, 2, 3]);
        assert_eq!(exit_light_of(Some([9, 9, 9]), light(None, None, 100)), [9, 9, 9]);
        assert_eq!(exit_light_of(Some([9, 9, 9]), light(Some(LightMode::Fixed), Some([100, 50, 0]), 50)), [50, 25, 0], "the player's wins");
        assert_eq!(LIGHTBAR_DEFAULT, [0, 0, 0x40], "blue");
        // The HID reader's report carries it with the light bar bit.
        let r = output_report(Sony::DualSense, false, 48, 0, 0, Triggers::default(), Some(LIGHTBAR_DEFAULT), false, None);
        assert_eq!(r[2] & 0x04, 0x04);
        assert_eq!(&r[45..48], &LIGHTBAR_DEFAULT);
    }

    /// 19/12: the light's mode, colour and brightness, over the variable.
    #[test]
    fn luz_modo_cor_e_brilho() {
        use live::{Light, LightMode};
        let light = |mode, colour| Light { mode, colour, brightness: 100 };
        assert_eq!(light(None, None).fixed(None), None, "untouched: the game's");
        assert_eq!(light(None, None).fixed(Some([1; 3])), Some([1; 3]), "the variable's");
        assert_eq!(light(Some(LightMode::Game), None).fixed(Some([1; 3])), None, "the game's over the variable");
        assert_eq!(light(Some(LightMode::Off), Some([5; 3])).fixed(None), Some([0; 3]));
        assert_eq!(light(Some(LightMode::Fixed), Some([5; 3])).fixed(Some([1; 3])), Some([5; 3]));
        assert_eq!(light(Some(LightMode::Fixed), None).fixed(None), Some(LIGHT_FIXED_DEFAULT));
        assert_eq!(at_brightness([200, 100, 3], 50), [100, 50, 1]);
        assert_eq!(at_brightness([200, 100, 3], 0), [0; 3]);
        // Black is a colour, not "none chosen".
        live::set_light_colour(Some([0; 3]));
        assert_eq!(live::light().colour, Some([0; 3]));
        live::set_light_colour(None);
        assert_eq!(live::light().colour, None);
    }

    /// B30: the Edge and firmware 2.24 get the improved rumble emulation:
    /// valid_flag0 0x02 alone and valid_flag2's 0x04 while the motors run.
    #[test]
    fn vibracao_melhorada_edge_e_fw_0224() {
        let mut feature = vec![0u8; 64];
        feature[0] = FIRMWARE_FEATURE;
        feature[44..46].copy_from_slice(&0x0224u16.to_le_bytes());
        assert_eq!(firmware_version(&feature), Some(0x0224));
        assert_eq!(firmware_version(&feature[..45]), None);
        assert!(improved_rumble(false, Some(0x0224)));
        assert!(improved_rumble(false, Some(0x0300)));
        assert!(!improved_rumble(false, Some(0x0223)));
        assert!(!improved_rumble(false, None));
        assert!(improved_rumble(true, None), "the Edge");
        for bluetooth in [false, true] {
            let common = if bluetooth { 3 } else { 1 };
            let r = output_report_with(Sony::DualSense, bluetooth, 48, 0x8000, 0x4000, Triggers::default(), None, false, None, true);
            assert_eq!(r[common], 0x02, "bluetooth {bluetooth}");
            assert_eq!(r[common + 38] & 0x04, 0x04);
            assert_eq!((r[common + 2], r[common + 3]), (0x40, 0x80), "the motors where they were");
            let old = output_report(Sony::DualSense, bluetooth, 48, 0x8000, 0x4000, Triggers::default(), None, false, None);
            assert_eq!(old[common], 0x03);
            assert_eq!(old[common + 38], 0);
        }
        // Still motors with the audio haptics: neither emulation.
        let r = output_report_with(Sony::DualSense, false, 48, 0, 0, Triggers::default(), None, true, None, true);
        assert_eq!((r[1], r[39]), (0, 0));
        // The DualShock 4 is left as it was.
        let ds4 = output_report_with(Sony::DualShock4, false, 32, 0x8000, 0, Triggers::default(), None, false, None, true);
        assert_eq!(ds4, output_report(Sony::DualShock4, false, 32, 0x8000, 0, Triggers::default(), None, false, None));
    }

    /// M-C2, M-C1: the motors at the menu's strength; the PS button reads as
    /// the Guide bit (never the title's: `chord::filter` takes it out).
    #[test]
    fn vibracao_pela_forca_e_botao_ps() {
        assert_eq!(live::scale_rumble_at((0xFFFF, 0x8000), 100), (0xFFFF, 0x8000));
        assert_eq!(live::scale_rumble_at((0xFFFF, 0x8000), 50), (0x7FFF, 0x4000));
        assert_eq!(live::scale_rumble_at((0xFFFF, 0x8000), 0), (0, 0));
        let ps = parse(Sony::DualSense, &dualsense_usb([128; 4], [0, 0], [0x08, 0, 0x01]), false).unwrap();
        assert_eq!(ps.buttons & super::super::chord::GUIDE, super::super::chord::GUIDE);
        let touch = parse(Sony::DualSense, &dualsense_usb([128; 4], [0, 0], [0x08, 0, 0x02]), false).unwrap();
        assert_eq!(touch.buttons, VIEW);
    }
}
