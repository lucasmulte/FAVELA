//! Dynamic VRAM pressure, tier guard, and frame-time upload pacing.
//!
//! Ported from Prosecco v6.5 (`cardmem::Pressure`, `stream6`, and `vice`, GPL-3.0-or-later):
//! - Distance-band mip thinning (`band_drop`) steps up when dedicated VRAM exceeds the target
//!   margin or the title's streaming pool refuses allocations, thinning distant bands first while
//!   keeping the nearest camera band whole unless the streaming pool itself is starving.
//! - Five usage tiers (`tier`) with cooldown hysteresis scale speculative texture upgrade bandwidth
//!   (`finer_budget`, `list_budget`) and unused kept-mip cache retention (`kept_cap`).
//! - Recent frame-time tracking (`presented`) holds back background texture upgrades and spare
//!   cache growth during slow frames (< 28 FPS) and for 90 frames after pressure subsides.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

use super::{card, limit};

const MIB: u64 = 1 << 20;

/// Physical dedicated VRAM threshold below which constrained-VRAM caps and shorter cold-target
/// windows apply (`< 10 GiB`: 6 GB and 8 GB GPUs).
pub(crate) const TIGHT_DEDICATED: u64 = 10 << 30;

pub(crate) const MOST_PRESSURE: u32 = 4;
const CARD_OVER_MOST: u32 = 2;
const RAISE_FRAMES: u32 = 8;
const LOWER_FRAMES: u32 = 150;
const BOUNCE_FRAMES: u32 = 300;
const MOST_BOUNCES: u32 = 3;
const DEMOTED_LEVEL_THREE: u64 = 256 * MIB;
const DEMOTED_LEVEL_FOUR: u64 = 1024 * MIB;
const DEMOTED_HOLD: u64 = 64 * MIB;
const SUSTAINED_OVERSHOOT_FRAMES: u32 = 120;
const ZERO_FREE_FRAMES: u32 = 30;
/// The memory governor's cache target brings evictions forward by no more than this.
const EARLIEST: u64 = 512 * MIB;
/// Budgets of a roomy card between which its headroom widens ([`roomy_margin`]).
const WIDEN_FROM: u64 = 10 << 30;
const WIDE_FROM: u64 = 11 << 30;

/// 64-byte cache-line padding to isolate read-mostly pressure state from
/// mutable statistics and prevent false sharing (`#45 PGO-4`).
#[repr(align(64))]
struct CachePadded<T>(T);

const FLAG_UNINIT: u8 = 0;
const FLAG_OFF: u8 = 1;
const FLAG_ON: u8 = 2;

// Write-once fast-path cache for `enabled()`, isolated from mutable stats.
static ENABLED_FAST: CachePadded<AtomicU8> = CachePadded(AtomicU8::new(FLAG_UNINIT));

const BAND_MODE_UNINIT: u8 = 0;
const BAND_MODE_DISABLED: u8 = 1;
const BAND_MODE_LOCKFREE: u8 = 2;
const BAND_MODE_STOCK: u8 = 3;

// Write-once combined dispatch mode for `band_drop()`, avoiding repeated
// `OnceLock` checks on the multi-billion-call hot path.
static BAND_MODE: CachePadded<AtomicU8> = CachePadded(AtomicU8::new(BAND_MODE_UNINIT));

#[cold]
#[inline(never)]
fn init_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let on = *ON.get_or_init(|| {
        for name in ["LARP_VRAM_GUARD", "PROSECCO_STREAM6"] {
            if let Ok(v) = std::env::var(name) {
                match v.trim().to_ascii_lowercase().as_str() {
                    "0" | "off" | "false" | "no" => return false,
                    "1" | "on" | "true" | "yes" => return true,
                    _ => {}
                }
            }
        }
        true
    });
    // Release publishes the immutable flag evaluated under `OnceLock`.
    ENABLED_FAST.0.store(if on { FLAG_ON } else { FLAG_OFF }, Ordering::Release);
    on
}

/// Whether the dynamic VRAM pressure & tier guard is active (`LARP_VRAM_GUARD=0` or `PROSECCO_STREAM6=0` disables).
#[inline]
pub(crate) fn enabled() -> bool {
    // Relaxed: self-contained write-once scalar flag with no dependent memory
    // reads; uninitialized readers synchronize via `OnceLock` in `init_enabled`.
    match ENABLED_FAST.0.load(Relaxed) {
        FLAG_ON => true,
        FLAG_OFF => false,
        _ => init_enabled(),
    }
}

/// Whether `TEQUILA_PRESSURE_LOCKFREE_STATS` is enabled (Tier 0, default ON,
/// gated via `larp_core::fps::enabled`, respecting `TEQUILA_FPS_ALL=0`).
fn lockfree_stats_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        larp_core::fps::enabled(
            "TEQUILA_PRESSURE_LOCKFREE_STATS",
            larp_core::fps::Tier::Tier0,
            true,
        )
    })
}

/// FAVELA: textures lose none of their finest levels for want of memory unless the player says so (`LARP_VRAM_GUARD_MIPS=1`; Tequila 1.0 always does
/// it). All else the guard does costs no picture, and stays.
fn mips_give_way() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_VRAM_GUARD_MIPS").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")))
}

#[cold]
#[inline(never)]
fn init_band_mode() -> u8 {
    let mode = if !enabled() || !mips_give_way() {
        BAND_MODE_DISABLED
    } else if lockfree_stats_enabled() {
        BAND_MODE_LOCKFREE
    } else {
        BAND_MODE_STOCK
    };
    // Release publishes the immutable mode byte derived from `OnceLock` flags.
    BAND_MODE.0.store(mode, Ordering::Release);
    mode
}

#[inline]
pub(super) fn is_tight_card(dedicated: u64, room: u64) -> bool {
    if dedicated != 0 {
        dedicated < TIGHT_DEDICATED
    } else {
        room != 0 && room < TIGHT_DEDICATED
    }
}

/// Computes `(effective_budget, target)` for streaming mip pressure, kept-mip cache trimming, and
/// cold alias-pool target reclamation without altering `limit::of` (so `space.rs` keeps 6–8 GB
/// hot buffer heaps in local ReBAR VRAM).
///
/// On `< 10 GiB` cards, caps the streaming/cache ceiling at 85% of physical dedicated VRAM
/// (~5,032 MiB on 5,920 MiB RTX 4050; ~6,963 MiB on 8 GiB) with a `max(effective / 12, 384 MiB)`
/// headroom margin (~4,613 MiB target on 6 GB), preventing WDDM paging.
///
/// Larger cards keep `room - margin`, with `margin` from [`roomy_margin`].
pub(super) fn target_for(room: u64, dedicated: u64) -> (u64, u64) {
    if room == 0 {
        return (0, 0);
    }
    if is_tight_card(dedicated, room) {
        let effective = if dedicated != 0 {
            room.min(dedicated.saturating_mul(85) / 100)
        } else {
            room
        };
        let margin = (effective / 12).max(384 * MIB);
        (effective, effective.saturating_sub(margin))
    } else {
        (room, room.saturating_sub(roomy_margin(room)))
    }
}

/// Headroom under the budget of a card of 10 GiB or more:
/// - `narrow = max(room / 32, 256 MiB)`, which is all there is up to a budget of [`WIDEN_FROM`] (10 GiB);
/// - `wide = clamp(room / 16, 768 MiB, limit::ROOMY_HEADROOM)` from [`WIDE_FROM`] (11 GiB) on;
/// - in between a straight line from one to the other, so that a budget that moves by a few MiB does not move the target by hundreds.
///
/// `wide` never passes [`super::limit::ROOMY_HEADROOM`], the free memory below which `limit::Pressure` calls such a card tight. So mips are not
/// thinned for card memory, nor anything evicted to reach the target, while the worker still sees no pressure (up to a budget of 32 GiB; beyond it
/// `narrow` is the larger one, as it always was).
fn roomy_margin(room: u64) -> u64 {
    let narrow = (room / 32).max(256 * MIB);
    let wide = (room / 16).clamp(768 * MIB, super::limit::ROOMY_HEADROOM);
    let step = WIDE_FROM - WIDEN_FROM;
    let into = room.saturating_sub(WIDEN_FROM).min(step);
    narrow + (u128::from(wide.saturating_sub(narrow)) * u128::from(into) / u128::from(step)) as u64
}

/// What an eviction for a shortfall takes beyond it, so that the next look does not find the card over its target again.
pub(super) const CUSHION: u64 = 64 * MIB;

/// The use of card memory that evictions aim for: the target of [`target_for`], brought down to the memory governor's `cache_target` by
/// [`EARLIEST`] at the most, and, while the card counts as short, below `room - short_margin`.
pub(super) fn reclaim_goal(room: u64, dedicated: u64, cache_target: u64, short_margin: Option<u64>) -> u64 {
    let (_, target) = target_for(room, dedicated);
    let goal = governed_target(target, cache_target);
    short_margin.map_or(goal, |margin| goal.min(room.saturating_sub(margin)))
}

fn governed_target(target: u64, cache_target: u64) -> u64 {
    if cache_target == u64::MAX { target } else { target.min(cache_target.max(target.saturating_sub(EARLIEST))) }
}

/// How much has to go: nothing at or below `goal`, else what is over it and [`CUSHION`]. What Windows moved off the card (`demoted`) counts as used.
pub(super) fn shortfall(used: u64, demoted: u64, goal: u64) -> u64 {
    let demoted = if demoted >= super::strayed::WORTH_A_WORD { demoted } else { 0 };
    match used.saturating_add(demoted).saturating_sub(goal) {
        0 => 0,
        over => over.saturating_add(CUSHION),
    }
}

/// Distance-band mip drops for `level` (`0..=4`) and `band` (`0` farthest .. `3` nearest).
///
/// Levels `1..=2` thin only distant/mid bands (`0..=2`), keeping the nearest camera band (`3`)
/// at full resolution unless streaming pool refusals or large-card budget overruns reach `3..=4`.
const DROPS: [[u32; 4]; 5] = [
    [0, 0, 0, 0],
    [1, 1, 0, 0],
    [2, 1, 1, 0],
    [3, 2, 1, 1],
    [3, 2, 2, 2],
];

#[inline]
pub(super) fn adaptive_drop_for(level: u32, band: u32) -> u32 {
    DROPS[level.min(MOST_PRESSURE) as usize][band.min(3) as usize]
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    refused: u64,
    pool_milli: u64,
    card_floor: Option<u32>,
    /// WDDM demoted or DXGI Local/NonLocal budget-overage bytes (`0` when none).
    demoted: u64,
    /// Dedicated usage exceeds the effective streaming ceiling.
    overshoot: bool,
    /// Zero free local VRAM (`used >= room` or allocation refused).
    zero_free: bool,
    /// Card has `< 10 GiB` dedicated VRAM (or budget when dedicated is unknown).
    tight_card: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pressure {
    level: u32,
    refused_level: u32,
    hot: u32,
    calm: u32,
    bounces: u32,
    since_lower: u32,
    overshoot_frames: u32,
    zero_free_frames: u32,
}

impl Default for Pressure {
    fn default() -> Self {
        Self::NEW
    }
}

impl Pressure {
    const NEW: Self = Self {
        level: 0,
        refused_level: 0,
        hot: 0,
        calm: 0,
        bounces: 0,
        since_lower: u32::MAX,
        overshoot_frames: 0,
        zero_free_frames: 0,
    };

    fn step(&mut self, s: Sample) -> Option<u32> {
        self.since_lower = self.since_lower.saturating_add(1);
        if s.overshoot {
            self.overshoot_frames = self.overshoot_frames.saturating_add(1);
        } else {
            self.overshoot_frames = 0;
        }
        if s.zero_free {
            self.zero_free_frames = self.zero_free_frames.saturating_add(1);
        } else {
            self.zero_free_frames = 0;
        }
        let mut floor = if s.refused > 0 { MOST_PRESSURE } else { s.card_floor.unwrap_or(0) };
        let demotion_counts = s.tight_card || s.overshoot || s.card_floor.unwrap_or(0) > 0;
        if (demotion_counts && s.demoted > DEMOTED_LEVEL_FOUR) || self.zero_free_frames >= ZERO_FREE_FRAMES {
            floor = MOST_PRESSURE;
        } else if (demotion_counts && s.demoted > DEMOTED_LEVEL_THREE) || self.overshoot_frames >= SUSTAINED_OVERSHOOT_FRAMES {
            floor = floor.max(3);
        }
        if self.level < floor {
            self.calm = 0;
            self.hot += 1;
            if self.hot >= RAISE_FRAMES {
                self.hot = 0;
                if self.since_lower <= BOUNCE_FRAMES {
                    self.bounces = (self.bounces + 1).min(MOST_BOUNCES);
                }
                self.level += 1;
                if s.refused > 0 {
                    self.refused_level = self.level;
                }
                return Some(self.level);
            }
            return None;
        }
        self.hot = 0;
        let full_holds = (s.demoted >= DEMOTED_HOLD && (s.tight_card || s.card_floor != Some(0)))
            || (s.pool_milli >= 900
                && match s.card_floor {
                    None => true,
                    Some(0) => false,
                    Some(_) => self.level <= self.refused_level.max(CARD_OVER_MOST),
                });
        if full_holds || self.level == floor {
            self.calm = 0;
            return None;
        }
        self.calm += 1;
        if self.level > 0 && self.calm >= LOWER_FRAMES << self.bounces {
            self.calm = 0;
            self.level -= 1;
            self.refused_level = self.refused_level.min(self.level);
            self.since_lower = 0;
            if self.level == 0 {
                self.bounces = self.bounces.saturating_sub(1);
            }
            return Some(self.level);
        }
        None
    }
}

fn usage_tier(used: u64, budget: u64) -> u32 {
    if budget == 0 {
        return 0;
    }
    match u128::from(used) * 100 / u128::from(budget) {
        0..=74 => 0,
        75..=84 => 1,
        85..=91 => 2,
        92..=95 => 3,
        _ => 4,
    }
}

fn step_tier(old: u32, cool: u32, now: u32) -> (u32, u32) {
    if now >= old {
        (now, if now > 0 { 30 } else { 0 })
    } else if cool > 0 {
        (old, cool - 1)
    } else {
        (old - 1, 10)
    }
}

#[inline]
fn over_budget_floor(tight_card: bool) -> u32 {
    // On < 10 GiB cards, start at level 2 and escalate to 3/4 on sustained overshoot, demotion, or zero free VRAM.
    if tight_card { CARD_OVER_MOST } else { MOST_PRESSURE }
}

// Hot read-mostly pressure atomics: each padded to its own 64-byte cache line
// so per-frame updates and mutable counters never false-share with `LEVEL`.
static LEVEL: CachePadded<AtomicU32> = CachePadded(AtomicU32::new(0));
static TIER: CachePadded<AtomicU32> = CachePadded(AtomicU32::new(0));
static LATE_BITS: CachePadded<AtomicU32> = CachePadded(AtomicU32::new(0));

static TIER_COOL: AtomicU32 = AtomicU32::new(0);
static VICE_COOL: AtomicU32 = AtomicU32::new(0);
static STATE: Mutex<(Pressure, u64)> = Mutex::new((Pressure::NEW, 0));

// Stock global counter (used directly when `TEQUILA_PRESSURE_LOCKFREE_STATS=0`,
// and as the teardown fallback if TLS is unavailable). Isolated on its own cache line.
static BAND_CALLS: CachePadded<AtomicU64> = CachePadded(AtomicU64::new(0));

const BAND_SHARD_COUNT: usize = 64;
const BAND_BATCH_FLUSH: u64 = 1024;
const UNASSIGNED_SHARD: usize = usize::MAX;
const _: () = assert!(BAND_SHARD_COUNT.is_power_of_two());

static NEXT_BAND_SHARD: CachePadded<AtomicUsize> = CachePadded(AtomicUsize::new(0));
static BAND_CALLS_SHARDS: [CachePadded<AtomicU64>; BAND_SHARD_COUNT] =
    [const { CachePadded(AtomicU64::new(0)) }; BAND_SHARD_COUNT];

/// Per-thread batched counter flushing into cache-line-padded static shards
/// every `BAND_BATCH_FLUSH` calls and on thread exit (`Drop`), eliminating
/// contended `lock xadd` instructions on the `band_drop()` hot path (`#45 PGO-4`).
struct ThreadBandCounter {
    pending: Cell<u64>,
    shard: Cell<usize>,
    shards: &'static [CachePadded<AtomicU64>; BAND_SHARD_COUNT],
}

impl ThreadBandCounter {
    const fn new(shards: &'static [CachePadded<AtomicU64>; BAND_SHARD_COUNT]) -> Self {
        Self {
            pending: Cell::new(0),
            shard: Cell::new(UNASSIGNED_SHARD),
            shards,
        }
    }

    #[cold]
    #[inline(never)]
    fn flush_batch(&self, count: u64) {
        if count == 0 {
            return;
        }
        let mut idx = self.shard.get();
        if idx == UNASSIGNED_SHARD {
            // Relaxed: non-synchronizing load-balancing shard hint.
            idx = NEXT_BAND_SHARD.0.fetch_add(1, Relaxed) & (BAND_SHARD_COUNT - 1);
            self.shard.set(idx);
        }
        // Relaxed: pure monotonic diagnostic counter with no dependent data.
        self.shards[idx].0.fetch_add(count, Relaxed);
    }

    #[inline]
    fn inc(&self) {
        let next = self.pending.get().wrapping_add(1);
        if next >= BAND_BATCH_FLUSH {
            self.pending.set(0);
            self.flush_batch(next);
        } else {
            self.pending.set(next);
        }
    }
}

impl Drop for ThreadBandCounter {
    fn drop(&mut self) {
        let rem = *self.pending.get_mut();
        if rem != 0 {
            self.flush_batch(rem);
        }
    }
}

thread_local! {
    static LOCAL_BAND_CALLS: ThreadBandCounter = const { ThreadBandCounter::new(&BAND_CALLS_SHARDS) };
}

#[inline]
fn record_band_call_lockfree() {
    if LOCAL_BAND_CALLS.try_with(ThreadBandCounter::inc).is_err() {
        // TLS already torn down during thread exit; fall back safely to the
        // static counter so no call is lost and no panic can occur.
        BAND_CALLS.0.fetch_add(1, Relaxed);
    }
}

#[inline]
fn band_drop_with(level: &CachePadded<AtomicU32>, band: u32, lockfree: bool) -> u32 {
    if lockfree {
        record_band_call_lockfree();
    } else {
        // Stock behavior: direct global Relaxed increment.
        BAND_CALLS.0.fetch_add(1, Relaxed);
    }
    // Relaxed: independent scalar pressure level hint (`0..=4`).
    adaptive_drop_for(level.0.load(Relaxed), band)
}

fn band_calls_total_with_mode(lockfree: bool) -> u64 {
    let mut total = BAND_CALLS.0.load(Relaxed);
    if lockfree {
        let _ = LOCAL_BAND_CALLS.try_with(|c| {
            total = total.saturating_add(c.pending.get());
        });
        for shard in &BAND_CALLS_SHARDS {
            total = total.saturating_add(shard.0.load(Relaxed));
        }
    }
    total
}

fn band_calls_total() -> u64 {
    band_calls_total_with_mode(lockfree_stats_enabled())
}

/// Hot-path lock-free distance-band drop queried by `engine::small::level`.
#[inline]
pub(crate) fn band_drop(band: u32) -> u32 {
    // Relaxed: self-contained write-once mode byte; uninit path synchronizes via `OnceLock`.
    let mode = match BAND_MODE.0.load(Relaxed) {
        BAND_MODE_UNINIT => init_band_mode(),
        m => m,
    };
    match mode {
        BAND_MODE_DISABLED => 0,
        BAND_MODE_LOCKFREE => band_drop_with(&LEVEL, band, true),
        _ => band_drop_with(&LEVEL, band, false),
    }
}

/// Records one presented real frame interval (`us` microseconds).
pub(crate) fn presented(us: u32) {
    if !enabled() {
        return;
    }
    let history = (LATE_BITS.0.load(Relaxed) << 1 | u32::from(us > 35_714)) & 255;
    LATE_BITS.0.store(history, Relaxed);
    let cool = if LEVEL.0.load(Relaxed) > 0 || TIER.0.load(Relaxed) >= 2 {
        90
    } else {
        VICE_COOL.load(Relaxed).saturating_sub(1)
    };
    VICE_COOL.store(cool, Relaxed);
}

#[inline]
pub(crate) fn late() -> bool {
    enabled() && LATE_BITS.0.load(Relaxed).count_ones() >= 5
}

/// Scales the per-frame byte budget for speculative texture upgrades (`FINER_A_FRAME`).
pub(crate) fn finer_budget(bound: u64) -> u64 {
    if !enabled() {
        return bound;
    }
    finer_under(bound, TIER.0.load(Relaxed), LEVEL.0.load(Relaxed), late())
}

/// A `bound` above the usual 48 MiB counts only while nothing presses; else it is scaled as 48 MiB are.
fn finer_under(bound: u64, tier: u32, level: u32, late: bool) -> u64 {
    if tier == 0 && level == 0 && !late {
        return bound.max(4 * MIB);
    }
    let bound = bound.min(48 * MIB);
    let tier_cap = [48, 36, 24, 16, 8][tier.min(4) as usize] * MIB;
    let by_pressure = match (level, late) {
        (0, false) => bound,
        (0, true) | (1, false) => bound * 3 / 4,
        (1 | 2, _) => bound / 2,
        _ => bound / 4,
    };
    bound.min(tier_cap).min(by_pressure).max(4 * MIB)
}

/// Scales the per-command-list byte cap (`AT_ONCE`) on the file texture copy queue.
pub(crate) fn list_budget(bound: u64) -> u64 {
    if !enabled() {
        return bound;
    }
    list_under(bound, TIER.0.load(Relaxed), LEVEL.0.load(Relaxed), late())
}

/// A `bound` above the usual 64 MiB counts only while nothing presses; else it is capped as 64 MiB are.
fn list_under(bound: u64, tier: u32, level: u32, late: bool) -> u64 {
    if tier == 0 && level == 0 && !late {
        return bound;
    }
    bound.min([64, 56, 40, 24, 16][tier.min(4) as usize] * MIB)
}

/// Caps unused kept file textures under VRAM pressure or post-pressure cooldown.
pub(crate) fn kept_cap(most: u64, budget: Option<(u64, u64)>) -> u64 {
    if !enabled() {
        return most;
    }
    let Some((room, used)) = budget.filter(|&(room, _)| room != 0) else {
        return most;
    };
    let dedicated = card::get().map_or(0, |c| c.memory);
    kept_under(most, [used, room], dedicated, TIER.0.load(Relaxed), LEVEL.0.load(Relaxed), VICE_COOL.load(Relaxed) > 0)
}

/// Tier 2 cuts the cache of cards below 10 GiB only. A larger one has some 0.8 to 3.4 GiB to spare there (85 to 91 % of its budget), and `most` leaves a
/// seventh of the budget free already (`files::kept_room`), less once memory is short. A cut to 48 MiB brought it below 85 % again, the cache filled up,
/// and so on: textures the engine wanted back a moment later were read and uploaded anew, gigabytes of them, with nothing short.
fn kept_under(most: u64, [used, room]: [u64; 2], dedicated: u64, t: u32, lvl: u32, cooling: bool) -> u64 {
    let tight = is_tight_card(dedicated, room);
    if !tight && lvl == 0 && t < 3 {
        return most;
    }
    let (_, target) = target_for(room, dedicated);
    if lvl >= 2 || t >= 3 || used >= target {
        return most.min(16 * MIB);
    }
    if lvl == 1 || t == 2 || cooling {
        return most.min(48 * MIB);
    }
    let spare = target.saturating_sub(used).saturating_sub(u64::from(t) * 64 * MIB);
    if tight {
        let base = 64 * MIB;
        let adaptive = if spare >= 256 * MIB {
            base + 128 * MIB
        } else if spare >= 128 * MIB {
            base + 64 * MIB
        } else if spare >= 64 * MIB {
            base + 32 * MIB
        } else {
            base
        };
        most.min(adaptive)
    } else {
        most
    }
}

/// Stepped once per rendered frame (`Renderer::frame`).
pub(crate) fn frame() {
    if !enabled() {
        return;
    }
    let dedicated = card::get().map_or(0, |c| c.memory);
    let memory = {
        let [used, room] = card::seen();
        if room != 0 {
            Some([used, room])
        } else {
            card::memory_used().filter(|&[_, room]| room != 0)
        }
    }
    // (What is asked for in one piece is still free: were it left out here, every request would look like a card without a free byte, and the
    // textures right before the player would go blurry for it. Those nobody shows make that room.)
    .map(|[used, room]| [used, room + limit::asked()]);
    if let Some([used, room]) = memory {
        let (effective, _) = target_for(room, dedicated);
        let (t, c) = step_tier(TIER.0.load(Relaxed), TIER_COOL.load(Relaxed), usage_tier(used, effective));
        TIER.0.store(t, Relaxed);
        TIER_COOL.store(c, Relaxed);
    } else {
        TIER.0.store(0, Relaxed);
        TIER_COOL.store(0, Relaxed);
    }

    let tight_card = memory.is_some_and(|[_, room]| is_tight_card(dedicated, room));
    let (card_floor, overshoot, zero_free) = match memory {
        Some([used, room]) => {
            let (effective, target) = target_for(room, dedicated);
            let floor = if used > effective {
                over_budget_floor(tight_card)
            } else if used > target {
                CARD_OVER_MOST
            } else {
                0
            };
            (Some(floor), used > effective, used >= room || card::refused())
        }
        None => (None, false, card::refused()),
    };
    let demoted = card::governor::demoted()
        .max(super::strayed::known())
        .max(card::memory_overage());

    let [pool_used, pool_budget, refused_total] = crate::system::streamed_pressure_sample().unwrap_or([0; 3]);
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let refused = refused_total.saturating_sub(state.1);
    state.1 = refused_total;
    let pool_milli = if pool_budget == 0 {
        0
    } else {
        (u128::from(pool_used) * 1000 / u128::from(pool_budget)) as u64
    };
    if let Some(next) = state.0.step(Sample { refused, pool_milli, card_floor, demoted, overshoot, zero_free, tight_card }) {
        LEVEL.0.store(next, Relaxed);
        let [used_mb, eff_mb, target_mb] = memory.map_or([0; 3], |[u, r]| {
            let (eff, tgt) = target_for(r, dedicated);
            [u >> 20, eff >> 20, tgt >> 20]
        });
        tracing::info!(
            level = next,
            tier = TIER.0.load(Relaxed),
            used_mb,
            target_mb,
            effective_budget_mb = eff_mb,
            demoted_mb = demoted >> 20,
            pool_mb = pool_used >> 20,
            pool_budget_mb = pool_budget >> 20,
            refused,
            "PC renderer: streaming pressure: far streamed textures thinned to level {next} of {MOST_PRESSURE} (0: as the title chooses)"
        );
    }
}

pub(crate) fn line() -> String {
    let dedicated = card::get().map_or(0, |c| c.memory);
    let [used, room] = card::memory_used().unwrap_or([0, 0]);
    let (effective, target) = target_for(room, dedicated);
    format!(
        "vram guard: level {} of {MOST_PRESSURE}, tier {}, late {}, {} of {} MiB (effective {} MiB, target {} MiB), {} band checks",
        LEVEL.0.load(Relaxed),
        TIER.0.load(Relaxed),
        late(),
        used >> 20,
        room >> 20,
        effective >> 20,
        target >> 20,
        band_calls_total(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRESSED: Sample = Sample { refused: 100, pool_milli: 1000, card_floor: Some(0), demoted: 0, overshoot: false, zero_free: false, tight_card: false };
    const CALM: Sample = Sample { refused: 0, pool_milli: 700, card_floor: Some(0), demoted: 0, overshoot: false, zero_free: false, tight_card: false };
    const OVER_TARGET: Sample = Sample { card_floor: Some(CARD_OVER_MOST), tight_card: true, ..CALM };

    fn run(p: &mut Pressure, s: Sample, frames: u32) -> Vec<u32> {
        (0..frames).filter_map(|_| p.step(s)).collect()
    }

    #[test]
    fn far_bands_thin_first_and_nearest_stays_whole_until_level_three() {
        assert_eq!([0, 1, 2, 3].map(|b| adaptive_drop_for(0, b)), [0, 0, 0, 0]);
        assert_eq!([0, 1, 2, 3].map(|b| adaptive_drop_for(1, b)), [1, 1, 0, 0]);
        assert_eq!([0, 1, 2, 3].map(|b| adaptive_drop_for(2, b)), [2, 1, 1, 0]);
        assert_eq!([0, 1, 2, 3].map(|b| adaptive_drop_for(3, b)), [3, 2, 1, 1]);
        assert_eq!([0, 1, 2, 3].map(|b| adaptive_drop_for(4, b)), [3, 2, 2, 2]);
    }

    #[test]
    fn tight_card_over_target_caps_at_level_two_while_refusals_reach_four() {
        let mut p = Pressure::default();
        assert_eq!(run(&mut p, OVER_TARGET, 10_000), [1, 2]);
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES * 2), [3, 4]);
        assert_eq!(run(&mut p, OVER_TARGET, LOWER_FRAMES * 4), [3, 2]);
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES * 8), [1, 0]);
    }

    #[test]
    fn tight_card_escalates_on_sustained_overshoot_demotion_and_zero_free() {
        // Sustained overshoot above effective budget escalates level 2 -> 3.
        let mut p = Pressure::default();
        let overshoot = Sample { overshoot: true, ..OVER_TARGET };
        assert_eq!(run(&mut p, overshoot, SUSTAINED_OVERSHOOT_FRAMES - 1), [1, 2]);
        assert_eq!(run(&mut p, overshoot, RAISE_FRAMES), [3]);
        // Clearing overshoot drops back to level 2 while still over target.
        assert_eq!(run(&mut p, OVER_TARGET, LOWER_FRAMES * 2), [2]);

        // Demoted > 256 MiB escalates to level 3; > 1 GiB escalates to level 4 on tight cards.
        let mut p = Pressure::default();
        let tight_calm = Sample { tight_card: true, ..CALM };
        let demoted_mid = Sample { demoted: DEMOTED_LEVEL_THREE + 1, ..tight_calm };
        assert_eq!(run(&mut p, demoted_mid, RAISE_FRAMES * 4), [1, 2, 3]);
        // Cannot step down while significant demotion remains (>= DEMOTED_HOLD).
        let held_demoted = Sample { demoted: DEMOTED_HOLD, ..tight_calm };
        assert_eq!(run(&mut p, held_demoted, LOWER_FRAMES * 10), [0u32; 0]);
        // Demoted > 1 GiB escalates to level 4.
        let demoted_high = Sample { demoted: DEMOTED_LEVEL_FOUR + 1, ..tight_calm };
        assert_eq!(run(&mut p, demoted_high, RAISE_FRAMES), [4]);
        assert_eq!(run(&mut p, held_demoted, LOWER_FRAMES * 10), [0u32; 0]);
        // Residual demotion below DEMOTED_HOLD (e.g. after alt-tab) steps cleanly back down to 0.
        let residual_demoted = Sample { demoted: DEMOTED_HOLD - 1, ..tight_calm };
        assert_eq!(run(&mut p, residual_demoted, LOWER_FRAMES * 16), [3, 2, 1, 0]);
        let tiny_demoted = Sample { demoted: 1, ..tight_calm };
        assert_eq!(run(&mut p, tiny_demoted, LOWER_FRAMES * 4), [0u32; 0]);

        // Roomy >= 10 GiB cards with free VRAM ignore residual demotion bytes for both escalation and hold.
        let mut large = Pressure::default();
        let large_demoted = Sample { demoted: DEMOTED_LEVEL_FOUR + 1, tight_card: false, card_floor: Some(0), overshoot: false, ..CALM };
        assert_eq!(run(&mut large, large_demoted, RAISE_FRAMES * 8), [0u32; 0]);
        assert_eq!(run(&mut large, PRESSED, RAISE_FRAMES * 2), [1, 2]);
        assert_eq!(run(&mut large, large_demoted, LOWER_FRAMES * 8), [1, 0]);

        // Zero free VRAM for ZERO_FREE_FRAMES consecutive frames escalates to level 4.
        let mut p = Pressure::default();
        let zero = Sample { zero_free: true, ..OVER_TARGET };
        assert_eq!(run(&mut p, zero, ZERO_FREE_FRAMES - 1), [1, 2]);
        // A single non-zero frame resets the streak.
        assert_eq!(run(&mut p, OVER_TARGET, 1), [0u32; 0]);
        assert_eq!(run(&mut p, zero, ZERO_FREE_FRAMES - 1), [0u32; 0]);
        assert_eq!(run(&mut p, zero, RAISE_FRAMES * 2), [3, 4]);
    }

    #[test]
    fn target_for_caps_tight_cards_at_85_percent_of_dedicated_vram() {
        // 6 GB RTX 4050 (5,920 MiB dedicated, 5,632 MiB SIX_ROOM): streaming ceiling 5,032 MiB, target ~4,613 MiB.
        let (eff6, tgt6) = target_for(5632 * MIB, 5920 * MIB);
        assert_eq!(eff6 / MIB, 5032);
        assert_eq!(tgt6, eff6 - (eff6 / 12).max(384 * MIB));
        // Lower explicit player cap (e.g. 4,000 MiB) still wins.
        let (capped, _) = target_for(4000 * MIB, 5920 * MIB);
        assert_eq!(capped, 4000 * MIB);
        // 12 GB RTX 5070 (12,282 MiB dedicated, 11,147 MiB DXGI budget): keeps full DXGI budget.
        let (eff12, tgt12) = target_for(11_147 * MIB, 12_282 * MIB);
        assert_eq!(eff12, 11_147 * MIB);
        assert_eq!(tgt12, eff12 - roomy_margin(eff12));
    }

    #[test]
    fn roomy_cards_keep_more_free_and_smaller_budgets_as_before() {
        for room in [7_121, 9_318, 10_000, 10_240].map(|mib: u64| mib * MIB) {
            assert_eq!(roomy_margin(room), (room / 32).max(256 * MIB), "{room}");
        }
        assert_eq!(roomy_margin(11_264 * MIB), 768 * MIB);
        assert_eq!(roomy_margin(14_336 * MIB), 896 * MIB);
        assert_eq!(roomy_margin(23_369 * MIB), 1024 * MIB);
        // No jump on the way up, and more budget never lowers the target.
        let mut last = 0;
        for mib in 10_000..12_000 {
            let target = mib * MIB - roomy_margin(mib * MIB);
            assert!(target >= last && (last == 0 || target - last <= MIB), "{mib}");
            last = target;
        }
    }

    #[test]
    fn only_what_is_over_the_goal_has_to_go() {
        let goal = 10_000 * MIB;
        assert_eq!(shortfall(goal - MIB, 0, goal), 0);
        assert_eq!(shortfall(goal, 0, goal), 0);
        assert_eq!(shortfall(goal + 10 * MIB, 0, goal), 10 * MIB + CUSHION);
        assert_eq!(shortfall(goal - 100 * MIB, 300 * MIB, goal), 200 * MIB + CUSHION);
        // Crumbs that Windows moved out do not count.
        assert_eq!(shortfall(goal, super::super::strayed::WORTH_A_WORD - 1, goal), 0);

        let (card, room) = (16_045 * MIB, 14_481 * MIB);
        let (_, target) = target_for(room, card);
        assert_eq!(reclaim_goal(room, card, u64::MAX, None), target);
        assert_eq!(reclaim_goal(room, card, target - 100 * MIB, None), target - 100 * MIB);
        assert_eq!(reclaim_goal(room, card, 1, None), target - EARLIEST);
        assert_eq!(reclaim_goal(room, card, u64::MAX, Some(2_000 * MIB)), room - 2_000 * MIB);
        assert_eq!(reclaim_goal(room, card, u64::MAX, Some(MIB)), target);
    }

    #[test]
    fn usage_tiers_and_gradual_recovery() {
        for (v, expected) in [(74, 0), (75, 1), (84, 1), (85, 2), (91, 2), (92, 3), (95, 3), (96, 4), (120, 4)] {
            assert_eq!(usage_tier(v, 100), expected);
        }
        let mut s = step_tier(0, 0, 4);
        for _ in 0..30 {
            s = step_tier(s.0, s.1, 0);
        }
        assert_eq!(s, (4, 0));
        assert_eq!(step_tier(4, 0, 0), (3, 10));
    }

    /// Dedicated memory and budget, in MiB, of cards players sent logs of.
    const LARGE: [[u64; 2]; 5] = [[11_997, 10_830], [12_113, 11_366], [16_045, 14_336], [16_048, 14_401], [24_142, 23_369]];

    #[test]
    fn a_large_card_keeps_its_cache_until_its_memory_is_nearly_full() {
        let most = 320 * MIB;
        for [dedicated, room] in LARGE.map(|c| c.map(|mib| mib * MIB)) {
            let cap = |percent: u64, level, cooling| {
                let used = (room * percent).div_ceil(100);
                kept_under(most, [used, room], dedicated, usage_tier(used, room), level, cooling)
            };
            for percent in [50, 74, 75, 84, 85, 87, 91] {
                assert_eq!([false, true].map(|cooling| cap(percent, 0, cooling)), [most; 2], "{percent} % of {room}");
                assert_eq!(cap(percent, 1, false), 48 * MIB);
                assert_eq!(cap(percent, 2, false), 16 * MIB);
            }
            for percent in [92, 95, 96, 100, 110] {
                assert_eq!(cap(percent, 0, false), 16 * MIB, "{percent} % of {room}");
            }
        }
    }

    #[test]
    fn a_small_card_gives_its_cache_up_as_before() {
        // RTX 3070, 4060 (8 GB) and RTX 3080 (10 GB, but less than 10 GiB).
        for (dedicated, room, used) in [(8_018, 7_121, 5_800), (10_051, 9_318, 7_000)] {
            let cap = |used: u64, tier, level, cooling| kept_under(384 * MIB, [used * MIB, room * MIB], dedicated * MIB, tier, level, cooling) / MIB;
            assert_eq!([0, 1, 2, 3, 4].map(|tier| cap(used, tier, 0, false)), [192, 192, 48, 16, 16]);
            assert_eq!((cap(used, 0, 0, true), cap(used, 0, 1, false), cap(used, 0, 2, false)), (48, 48, 16));
            assert_eq!(cap(room, 0, 0, false), 16);
        }
    }

    /// A cache that fills by 8 MiB a frame beside `others` MiB: the least it had after a second, and what was thrown out in ten.
    fn play([dedicated, room]: [u64; 2], others: u64) -> (u64, u64) {
        let (mut tier, mut kept, mut least, mut out) = ((0, 0), 0, u64::MAX, 0);
        for frame in 0..600 {
            kept += 8;
            let budget = [(others + kept) * MIB, room * MIB];
            tier = step_tier(tier.0, tier.1, usage_tier(budget[0], target_for(budget[1], dedicated * MIB).0));
            let cap = kept_under(320 * MIB, budget, dedicated * MIB, tier.0, 0, tier.0 >= 2) / MIB;
            out += kept.saturating_sub(cap);
            kept = kept.min(cap);
            if frame >= 60 {
                least = least.min(kept);
            }
        }
        (least, out)
    }

    #[test]
    fn a_cache_that_crosses_85_percent_is_not_flushed_and_filled_in_turns() {
        for [dedicated, room] in LARGE {
            // The cache itself takes the card over the line.
            let others = room * 85 / 100 - 100;
            let (least, out) = play([dedicated, room], others);
            assert_eq!(least, 320, "{room}");
            // No more goes than what is new beyond the limit.
            assert_eq!(out, 600 * 8 - 320);
        }
        assert!(play([8_018, 7_121], 5_700).0 <= 48);
    }

    #[test]
    fn raised_streaming_budgets_count_only_while_nothing_presses() {
        assert_eq!(finer_under(96 * MIB, 0, 0, false), 96 * MIB);
        assert_eq!(list_under(128 * MIB, 0, 0, false), 128 * MIB);
        for tier in 0..=5 {
            for level in 0..=MOST_PRESSURE {
                for late in [false, true] {
                    if (tier, level, late) == (0, 0, false) {
                        assert_eq!((finer_under(48 * MIB, 0, 0, false), list_under(64 * MIB, 0, 0, false)), (48 * MIB, 64 * MIB));
                        continue;
                    }
                    let at = (tier, level, late);
                    assert_eq!(finer_under(256 * MIB, tier, level, late), finer_under(48 * MIB, tier, level, late), "{at:?}");
                    assert_eq!(list_under(256 * MIB, tier, level, late), list_under(64 * MIB, tier, level, late), "{at:?}");
                    assert!(finer_under(16 * MIB, tier, level, late) <= 16 * MIB && list_under(16 * MIB, tier, level, late) <= 16 * MIB, "{at:?}");
                }
            }
        }
    }

    #[test]
    fn toggle_tequila_pressure_lockfree_stats_precedence() {
        use larp_core::fps::{Tier, eval};
        assert!(eval(None, None, None, Tier::Tier0, true));
        assert!(eval(None, Some("0"), None, Tier::Tier0, true));
        assert!(eval(None, None, Some("1"), Tier::Tier0, true));
        assert!(!eval(None, None, Some("0"), Tier::Tier0, true));
        assert!(!eval(None, None, Some("off"), Tier::Tier0, true));
        assert!(!eval(None, None, Some("false"), Tier::Tier0, true));
        assert!(!eval(Some("0"), None, Some("1"), Tier::Tier0, true));
        assert!(!eval(Some("off"), Some("1"), Some("on"), Tier::Tier0, true));
    }

    #[test]
    fn cache_padded_isolates_read_mostly_state_from_stats() {
        assert_eq!(std::mem::align_of::<CachePadded<AtomicU32>>(), 64);
        assert_eq!(std::mem::size_of::<CachePadded<AtomicU32>>(), 64);
        assert_eq!(std::mem::align_of::<CachePadded<AtomicU64>>(), 64);
        assert_eq!(std::mem::size_of::<CachePadded<AtomicU64>>(), 64);

        let addrs: [usize; 7] = [
            std::ptr::addr_of!(LEVEL) as usize,
            std::ptr::addr_of!(TIER) as usize,
            std::ptr::addr_of!(LATE_BITS) as usize,
            std::ptr::addr_of!(BAND_CALLS) as usize,
            std::ptr::addr_of!(ENABLED_FAST) as usize,
            std::ptr::addr_of!(BAND_MODE) as usize,
            std::ptr::addr_of!(BAND_CALLS_SHARDS[0]) as usize,
        ];
        for (i, &a) in addrs.iter().enumerate() {
            assert_eq!(a % 64, 0, "static #{i} not 64-byte aligned");
            for (j, &b) in addrs.iter().enumerate().skip(i + 1) {
                assert_ne!(a / 64, b / 64, "statics #{i} and #{j} share a cache line");
            }
        }
    }

    #[test]
    fn differential_band_drop_lockfree_on_vs_off_across_levels_0_to_4() {
        // Use an isolated atomic level so parallel `engine::small::tests` (which
        // observes global `LEVEL == 0`) can never race with this test.
        let level = CachePadded(AtomicU32::new(0));
        for lvl in 0..=MOST_PRESSURE {
            level.0.store(lvl, Relaxed);
            for band in 0..=5 {
                let on = band_drop_with(&level, band, true);
                let off = band_drop_with(&level, band, false);
                let expected = adaptive_drop_for(lvl, band);
                assert_eq!(on, off, "ON vs OFF mismatch at level={lvl} band={band}");
                assert_eq!(on, expected, "unexpected drop at level={lvl} band={band}");
            }
        }
        // Public entrypoint parity at global `LEVEL == 0`.
        for band in 0..=4 {
            assert_eq!(band_drop(band), 0);
        }
    }

    #[test]
    fn thread_band_counter_flushes_exact_batches_and_drop_remainders() {
        static TEST_SHARDS: [CachePadded<AtomicU64>; BAND_SHARD_COUNT] =
            [const { CachePadded(AtomicU64::new(0)) }; BAND_SHARD_COUNT];

        let counts = [0u64, 37, BAND_BATCH_FLUSH, BAND_BATCH_FLUSH * 3 + 19];
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(counts.len()));
        let mut handles = Vec::with_capacity(counts.len());
        for count in counts {
            let b = std::sync::Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                let counter = ThreadBandCounter::new(&TEST_SHARDS);
                b.wait();
                for _ in 0..count {
                    counter.inc();
                }
                // `counter` drops here, flushing any sub-batch remainder.
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let expected: u64 = counts.iter().sum();
        let actual: u64 = TEST_SHARDS.iter().map(|s| s.0.load(Relaxed)).sum();
        assert_eq!(actual, expected);
    }

    #[test]
    fn concurrent_level_toggle_and_band_drop_with_barrier() {
        use std::sync::{Arc, Barrier};

        const READERS: usize = 3;
        const CALLS_PER_READER: u64 = BAND_BATCH_FLUSH * 2 + 17;

        struct DoneGuard(Arc<AtomicU32>);
        impl Drop for DoneGuard {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::Release);
            }
        }

        // Isolated `LEVEL` atomic keeps global `LEVEL == 0` intact for parallel tests.
        let level = Arc::new(CachePadded(AtomicU32::new(0)));
        let barrier = Arc::new(Barrier::new(READERS + 1));
        let readers_done = Arc::new(AtomicU32::new(0));
        let before_lockfree = band_calls_total_with_mode(true);

        let writer_level = Arc::clone(&level);
        let writer_barrier = Arc::clone(&barrier);
        let writer_done = Arc::clone(&readers_done);
        let writer = std::thread::spawn(move || {
            writer_barrier.wait();
            let mut next = 0u32;
            loop {
                next = (next + 1) % (MOST_PRESSURE + 1);
                writer_level.0.store(next, Relaxed);
                if writer_done.load(Ordering::Acquire) >= READERS as u32 {
                    break;
                }
                std::hint::spin_loop();
            }
        });

        let mut readers = Vec::with_capacity(READERS);
        for tid in 0..READERS {
            let r_level = Arc::clone(&level);
            let r_barrier = Arc::clone(&barrier);
            let r_done = Arc::clone(&readers_done);
            readers.push(std::thread::spawn(move || {
                let _guard = DoneGuard(r_done);
                r_barrier.wait();
                for i in 0..CALLS_PER_READER {
                    let band = ((i as usize + tid) & 3) as u32;
                    let drop = band_drop_with(&r_level, band, true);
                    assert!(
                        DROPS.iter().any(|row| row[band as usize] == drop),
                        "invalid drop {drop} for band {band}"
                    );
                }
                // Exercise public `band_drop` concurrently too (global `LEVEL` stays 0).
                assert_eq!(band_drop((tid & 3) as u32), 0);
            }));
        }

        for r in readers {
            r.join().unwrap();
        }
        writer.join().unwrap();

        let after_lockfree = band_calls_total_with_mode(true);
        assert!(
            after_lockfree >= before_lockfree + CALLS_PER_READER * READERS as u64,
            "expected at least {} lock-free calls accounted after thread exit (before={before_lockfree}, after={after_lockfree})",
            CALLS_PER_READER * READERS as u64,
        );
    }
}
