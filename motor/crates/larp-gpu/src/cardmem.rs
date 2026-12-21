//! The card's memory as one budget for the whole layer: what the system
//! allows, what the layer aims to stay under, and what each pool may be
//! asked to give up for it.
//!
//! The system accounts a budget of the card's own memory to the process and
//! does not refuse what goes past it: it moves the excess to the PC's
//! memory, the card then reads it from there, and frames take seconds until
//! the device is removed (two release runs on a card with a budget of
//! 7.1 GB, as a Series S: 11.8 and 13.6 GB in use at the removal). Nothing
//! of the title's sizes itself by the host's card (its budgets are constants
//! by console), so the bound is the layer's to keep. `crate::hostmem` is
//! the account of what each pool holds; this module is what is done with it.
//!
//! **The figures.** The system's budget and use ([`figures`]) are asked once
//! a frame and held: every reader in a frame goes by the same figures, and
//! a copy made on a title thread costs no call into the system. The launch
//! may name a lower budget (`larp run --card-budget`, [`ask`]): for a
//! card other programs share, and for a run on a large card that is to
//! behave as a small one.
//!
//! **The target** is the budget less a margin ([`Figures::target`]): the
//! system's budget moves by hundreds of MB while a title runs, and what no
//! pool names (the runtime's and the driver's own) grows with it. The layer
//! aims to keep the use at or under the target.
//!
//! **The classes.** A pool is of one class ([`Class`]), which says what is
//! done with it when the use nears the target, in this order:
//! - a cache is dropped (the kept mip textures, `crate::mips` `Store::trim`;
//!   free space of the layer's heaps);
//! - what can be placed in the PC's memory instead is placed there
//!   ([`may_place`], asked when a copy is made);
//! - the title's own demand is left to the title, which bounds it by its
//!   stream budget: that budget stepped down while the world ran had the
//!   title retry refused loads tens of thousands of times a frame and shed
//!   slowly, so nothing here moves it; the player can ask for coarser
//!   streamed textures (the texture detail, [`ask_texture_drop`]), which the
//!   title then streams by its own level choice;
//! - the rest is required and is never refused.
//!
//! What was given up is counted in every build and said with the account's
//! line ([`line`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::hostmem::Pool;

/// What may be done with a pool's memory when the use nears the target
/// (module comment), in the order it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// Held to save work, made again from what the title or the layer still
    /// has: dropped first.
    Cache = 0,
    /// On the card for speed, with a variant in the PC's memory.
    Placeable,
    /// What the title streams, bounded by its own stream budget.
    TitleDemand,
    /// What the title's frame cannot do without.
    Required,
}

/// Every class, in [`Class`]'s order, with its name in the line.
pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "the title's streaming"),
    (Class::Required, "required"),
];

/// The class of `pool`'s memory on the card. The streamed textures are two
/// classes in one pool: the kept ones are a cache, counted apart by the
/// caller (`crate::mips::kept_bytes`).
pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::RayReconstruction
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

/// The budget the launch asked for, in bytes; 0: the system's.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The launch names a budget of the card's memory (`larp run
/// --card-budget`), in bytes: it takes the place of the system's where it
/// is lower. Call before the title runs.
pub fn ask(budget: Option<u64>) {
    ASKED.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!("card memory: budget {} MB (--card-budget); the lower of it and the system's holds", b >> 20);
    }
}

/// The card's memory as the layer goes by it, in bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    /// The budget: the system's, or the launch's where that is lower.
    pub(crate) budget: u64,
    /// The system's own budget.
    pub(crate) system: u64,
    /// The card's own memory in use, by the system's count.
    pub(crate) used: u64,
}

impl Figures {
    /// What the layer aims to stay under: the budget less a sixteenth of
    /// it, at least [`MARGIN_LEAST`].
    pub(crate) fn target(&self) -> u64 {
        self.budget.saturating_sub((self.budget / 16).max(MARGIN_LEAST))
    }

    /// The free space the streamed textures' heaps are held at while the
    /// use is near the target (`crate::mips` `Store::trim`): what the
    /// textures of the next frames take with no heap made. A sixteenth of
    /// the budget, between [`RESERVE_LEAST`] and [`RESERVE_MOST`].
    pub(crate) fn reserve(&self) -> u64 {
        (self.budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST)
    }

    /// The line under which copies of title memory are placed in the
    /// card's memory ([`may_place`]): [`place_pct`] of the budget (four
    /// fifths unless `LARP_PLACE_LINE_PCT` says otherwise).
    pub(crate) fn place_line(&self) -> u64 {
        place_line(self.budget, place_pct())
    }

    /// The line the kept mip textures, a cache, are held under
    /// (`crate::mips` `Store::trim`): with the cache first ([`cache_first`],
    /// the default) the lower of the target and [`Self::place_line`], so
    /// that the cache is given up before a copy of title memory is refused
    /// the card (the order of the module comment); without, the target.
    pub(crate) fn cache_line(&self) -> u64 {
        cache_line(self.target(), self.place_line(), cache_first())
    }
}

/// [`Figures::place_line`] of a budget of `budget` bytes at `pct` percent.
pub(crate) const fn place_line(budget: u64, pct: u64) -> u64 {
    budget / 100 * pct
}

/// [`Figures::cache_line`] of a target and a place line.
pub(crate) const fn cache_line(target: u64, place_line: u64, cache_first: bool) -> u64 {
    if cache_first && place_line < target { place_line } else { target }
}

/// FAVELA (vram-cidade): `LARP_CACHE_FIRST=0` (or `off`, `false`, `no`)
/// holds the kept mip textures under the target, as before; anything else,
/// or nothing, under the place line too ([`Figures::cache_line`]). The
/// kept textures are a cache: dropping one changes no level the title
/// shows, only whether its next use reads it again. Before, a drive on a
/// 24 GB card (10/12) had copies refused the card from 18.2 GB of use on
/// while the cache was held up to 21.3 GB, so the cache stayed and the
/// copies went to the PC's memory, read by the card over the bus.
pub(crate) fn cache_first() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = switch_on(std::env::var("LARP_CACHE_FIRST").ok().as_deref());
        tracing::info!(on, "card memory: kept mip textures given up before copies are refused the card (LARP_CACHE_FIRST)");
        on
    });
    *ON
}

/// A switch that is on unless it says `0`, `off`, `false` or `no`.
pub(crate) fn switch_on(value: Option<&str>) -> bool {
    value.map(str::trim).is_none_or(|v| {
        !(v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("no"))
    })
}

/// The percent of the budget under which copies are placed on the card
/// ([`Figures::place_line`]): `LARP_PLACE_LINE_PCT=<50..=95>`, 80 when not
/// set or out of that range. Where a copy lies changes no byte of it, only
/// whether the card reads it over the bus.
fn place_pct() -> u64 {
    static PCT: std::sync::LazyLock<u64> = std::sync::LazyLock::new(|| {
        let pct = parse_place_pct(std::env::var("LARP_PLACE_LINE_PCT").ok().as_deref());
        if pct != PLACE_PCT_DEFAULT {
            tracing::info!(pct, "card memory: copies of title memory placed on the card under this percent of the budget (LARP_PLACE_LINE_PCT)");
        }
        pct
    });
    *PCT
}

/// The default of [`place_pct`]: four fifths.
const PLACE_PCT_DEFAULT: u64 = 80;

fn parse_place_pct(value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|p| (50..=95).contains(p))
        .unwrap_or(PLACE_PCT_DEFAULT)
}

/// The least margin between the budget and the target.
const MARGIN_LEAST: u64 = 256 << 20;
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);

/// The last look at the system: the frame and the time of it, what it
/// gave, and the bytes of the streamed textures' heaps then.
struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
    heaps: u64,
}

static LOOK: Mutex<Look> = Mutex::new(Look { frame: 0, at: None, figures: None, heaps: 0 });

/// The figures of this frame and the streamed textures' heaps' bytes at the
/// look that gave them; the system is asked at the first call of a frame
/// (and after [`HELD`] where none begins). `None`: the system reports none.
fn look() -> (Option<Figures>, u64) {
    let frame = crate::frame::current();
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return (l.figures, l.heaps);
    }
    let asked = ASKED.load(Relaxed);
    l.figures = crate::host::host().and_then(|h| h.video_memory()).map(|[system, used, ..]| Figures {
        budget: if asked == 0 { system } else { system.min(asked) },
        system,
        used,
    });
    l.heaps = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps);
    PLACED_SINCE.store(0, Relaxed);
    (l.frame, l.at) = (frame, Some(Instant::now()));
    add(LOOKS, 1);
    if l.figures.is_some_and(|f| f.used > f.target()) {
        add(LOOKS_OVER, 1);
    }
    (l.figures, l.heaps)
}

/// The card's memory as the layer goes by it this frame; `None`: the
/// system reports no figures.
pub(crate) fn figures() -> Option<Figures> {
    look().0
}

/// The texture detail the player asked for (`larp_game` `settings.rs`
/// `Target::TextureDetail`): how many levels below the title's choice every
/// streamed texture is asked for, 0 to 2. The title's own band choice is
/// replaced whole by one that takes this many bands off its answer
/// (`apps/larp` `hooks.rs` `stream_band`); the title then drops the
/// levels through its own jobs and sets its own views. Textures loaded
/// whole with their resource have no bands and keep every level.
static TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);

/// Whether the title's band choice is the layer's (`stream_band` placed).
static TEXTURE_DROP_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The player's texture detail: `levels` below the title's choice.
pub fn ask_texture_drop(levels: u32) {
    let levels = levels.min(MOST_TEXTURE_DROP);
    if TEXTURE_DROP.swap(u64::from(levels), Relaxed) != u64::from(levels) {
        tracing::info!("card memory: streamed textures {levels} levels below the title's choice");
    }
}

/// The most levels [`ask_texture_drop`] takes: the bands are four, and the
/// coarsest stays.
const MOST_TEXTURE_DROP: u32 = 2;

/// The levels below the title's choice; read at every band the title
/// chooses.
pub fn texture_drop() -> u32 {
    TEXTURE_DROP.load(Relaxed) as u32
}

/// The title's band choice is the layer's: [`ask_texture_drop`] reaches it.
pub fn texture_drop_placed() {
    TEXTURE_DROP_PLACED.store(true, Relaxed);
}

/// The texture detail's line for the menu: empty when it takes effect.
pub fn texture_drop_status() -> String {
    if TEXTURE_DROP_PLACED.load(Relaxed) {
        String::new()
    } else {
        larp_core::i18n::text("status.texture_drop_inactive").to_owned()
    }
}

/// FAVELA (19/12): the settings' `vram_trim` (`LARP_VRAM_TRIM`): with the
/// card's use past the system's budget, all the layer keeps only to save
/// work (the kept mip textures) is given up at once, not only what the use is
/// past the cache's line (`crate::mips` `Store::trim`). Off by default. No
/// level the title shows changes: a kept texture is one no handle uses.
static TRIM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// When the last one was (milliseconds of the process), how many there were
/// and what they gave up.
static TRIM_LAST_MS: AtomicU64 = AtomicU64::new(0);
static TRIMS: AtomicU64 = AtomicU64::new(0);
static TRIM_BYTES: AtomicU64 = AtomicU64::new(0);
/// The least time between two: what is dropped goes back to the system only
/// once no list reads it and its heap is empty.
const TRIM_EVERY_MS: u64 = 10_000;

/// The settings' `vram_trim`.
pub fn ask_trim(on: bool) {
    if TRIM.swap(on, Relaxed) != on {
        tracing::info!(target: "larp_gpu::host", on, "card memory: the layer's caches given up when the use passes the system's budget (vram_trim, LARP_VRAM_TRIM)");
    }
}

/// Whether the caches are to be given up now, with the figures `f`.
pub(crate) fn trim_due(f: &Figures) -> bool {
    if !TRIM.load(Relaxed) {
        return false;
    }
    static BEGAN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    // (From one on: 0 is "never".)
    let now = BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1;
    let due = trim_now(f.used, f.budget, now, TRIM_LAST_MS.load(Relaxed));
    if due {
        TRIM_LAST_MS.store(now, Relaxed);
    }
    due
}

/// [`trim_due`]'s rule: past the budget, and [`TRIM_EVERY_MS`] since the `last` (0: none).
fn trim_now(used: u64, budget: u64, now: u64, last: u64) -> bool {
    budget > 0 && used > budget && (last == 0 || now >= last + TRIM_EVERY_MS)
}

/// A trim gave up `bytes`.
pub(crate) fn trimmed_now(bytes: u64, f: &Figures) {
    let nth = TRIMS.fetch_add(1, Relaxed) + 1;
    TRIM_BYTES.fetch_add(bytes, Relaxed);
    if nth <= 20 || nth.is_multiple_of(50) {
        tracing::info!(
            target: "larp_gpu::host",
            nth,
            dropped_mb = bytes >> 20,
            used_mb = f.used >> 20,
            budget_mb = f.budget >> 20,
            "card memory: the use passed the system's budget, every kept mip texture no handle uses was given up (vram_trim)"
        );
    }
}

/// How many trims there were in this run and what they gave up; none before the first.
pub(crate) fn trimmed() -> Option<(u64, u64)> {
    let times = TRIMS.load(Relaxed);
    (times > 0).then(|| (times, TRIM_BYTES.load(Relaxed)))
}

/// Whether the streamed textures' heaps may grow by `bytes`: the use, with
/// what those heaps grew by since the frame's look, stays at or under the
/// target. With no figures, they may.
pub(crate) fn may_grow(bytes: u64) -> bool {
    let (Some(f), at_look) = look() else { return true };
    let grown = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps.saturating_sub(at_look));
    f.used + grown + bytes <= f.target()
}

/// Whether a copy of title memory of `bytes` may be made in the card's
/// memory instead of the PC's (`crate::shadow`): with it the use stays
/// under the place line ([`Figures::place_line`], four fifths of the
/// budget by default). Copies are made as the world loads, before its
/// textures and targets are on the card: the fifth is theirs.
/// With no figures, it may. What was allowed since the frame's look is
/// counted with the use: a load makes many copies between two looks.
/// A refusal is counted, with its bytes, for the budget's line.
pub(crate) fn may_place(bytes: u64) -> bool {
    let Some(f) = figures() else { return true };
    let may = f.used + PLACED_SINCE.load(Relaxed) + bytes <= f.place_line();
    if may {
        PLACED_SINCE.fetch_add(bytes, Relaxed);
    } else {
        add(PLACE_REFUSED, 1);
        add(PLACE_REFUSED_BYTES, bytes);
    }
    may
}

/// Whether the host copies of the title's alias pool share memory as the
/// title's resources share pages (`crate::poolheap`): on a card whose
/// budget is under [`SHARE_UNDER`]. Sharing saves memory and nothing else,
/// so a card with room keeps a host copy of its own for each resource.
/// `LARP_ALIAS_SHARE=1` or `0` says it for the run, whatever the card.
pub(crate) fn share_pool() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match std::env::var("LARP_ALIAS_SHARE").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    // By the first figures there are, and then for the run: the budget
    // moves while the title runs, and a pool laid out is not taken apart.
    static BY_BUDGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ASKED.unwrap_or_else(|| match BY_BUDGET.get() {
        Some(&share) => share,
        None => figures().is_some_and(|f| *BY_BUDGET.get_or_init(|| f.budget < SHARE_UNDER)),
    })
}

/// The budget under which the alias pool's host copies share memory
/// ([`share_pool`]): as a Series S, with a host copy each, the layer held
/// 9.4 to 9.7 GB on the card. (The system's budget is under the card's
/// size: a card of 10 GB has about 9.)
const SHARE_UNDER: u64 = 10 << 30;

/// The bytes [`may_place`] allowed since the last look at the system.
static PLACED_SINCE: AtomicU64 = AtomicU64::new(0);

// What was given up and what went past the target, since the last line.
const LOOKS: usize = 0;
const LOOKS_OVER: usize = 1;
/// Kept textures dropped for the target, and their bytes.
pub(crate) const KEPT_DROPPED: usize = 2;
pub(crate) const KEPT_DROPPED_BYTES: usize = 3;
/// Textures placed in a heap made past the target (no room in the heaps
/// there were), and textures larger than a heap, given one of their own.
pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;
/// Streamed textures placed; those of them placed on 4 KiB, and the bytes
/// that took less than the default alignment would have
/// (`crate::texheap`).
pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
/// Copies of title memory [`may_place`] left in the PC's memory, and their
/// bytes.
const PLACE_REFUSED: usize = 9;
const PLACE_REFUSED_BYTES: usize = 10;
const COUNTS: usize = 11;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Counts `n` of `what` (one of the constants above).
pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

/// The budget's part of the account's line (`crate::hostmem` `line`), with
/// `kept` bytes of kept textures and the account `a`; the counts are since
/// the last call.
pub(crate) fn line(a: &crate::hostmem::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded".to_owned();
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::hostmem::Place::Card) {
        by[class(pool) as usize] += bytes;
    }
    // The kept textures are the streamed pool's cache; the heaps' free
    // space is nobody's.
    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::hostmem::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += f.used.saturating_sub(named);
    let classes = CLASSES.iter().map(|&(class, name)| format!("{name} {}", mb(by[class as usize]))).collect::<Vec<_>>().join(", ");
    let heaps = crate::texheap::blocks().map_or(String::new(), |[blocks, pooled, all]| {
        format!(
            "; the streamed textures' heaps: {blocks} of {} MB, {} MB in heaps of one texture",
            mb(crate::texheap::block()),
            mb(all.saturating_sub(pooled))
        )
    });
    format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; the kept textures held under {} MB{}, copies placed on the card under {} MB; \
         since the last line: {} of {} looks over the target, {} kept textures dropped for \
         it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
         placed {} on 4 KiB, {} MB less than at 64 KiB; {} copies of title memory left in the PC's memory for room \
         ({} MB)",
        mb(f.target()),
        mb(f.budget),
        if f.budget < f.system { " (--card-budget)" } else { "" },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        mb(f.cache_line()),
        if cache_first() { "" } else { " (LARP_CACHE_FIRST=0)" },
        mb(f.place_line()),
        c[LOOKS_OVER],
        c[LOOKS],
        c[KEPT_DROPPED],
        mb(c[KEPT_DROPPED_BYTES]),
        c[PAST_TARGET],
        c[OWN_HEAP],
        c[PLACED],
        c[PLACED_SMALL],
        mb(c[PLACED_SMALL_SAVED]),
        c[PLACE_REFUSED],
        mb(c[PLACE_REFUSED_BYTES]),
    )
}

#[cfg(test)]
mod tests {
    use super::{Figures, TRIM_EVERY_MS, cache_line, parse_place_pct, place_line, switch_on, trim_now};

    const MB: u64 = 1 << 20;

    #[test]
    fn the_trim_waits_for_the_budget_to_be_passed_and_between_two() {
        assert!(!trim_now(8 * MB, 8 * MB, 5, 0), "at the budget: not past it");
        assert!(trim_now(8 * MB + 1, 8 * MB, 5, 0));
        assert!(!trim_now(9 * MB, 0, 5, 0), "no budget known");
        assert!(!trim_now(9 * MB, 8 * MB, TRIM_EVERY_MS, 5));
        assert!(trim_now(9 * MB, 8 * MB, TRIM_EVERY_MS + 5, 5));
    }

    #[test]
    fn the_place_line_is_four_fifths_by_default_and_the_percent_is_bounded() {
        assert_eq!(parse_place_pct(None), 80);
        assert_eq!(parse_place_pct(Some("")), 80);
        assert_eq!(parse_place_pct(Some("lots")), 80);
        assert_eq!(parse_place_pct(Some("49")), 80);
        assert_eq!(parse_place_pct(Some("96")), 80);
        assert_eq!(parse_place_pct(Some(" 90 ")), 90);
        assert_eq!(parse_place_pct(Some("50")), 50);
        assert_eq!(parse_place_pct(Some("95")), 95);
        // The 10/12 card: a budget of 22,751 MB, copies refused from 18,200.
        let budget = 22_751 * MB;
        assert_eq!(place_line(budget, 80) / MB, 18_200);
    }

    #[test]
    fn the_cache_goes_before_the_copies_unless_switched_off() {
        // The 10/12 card: target 21,329 MB, place line 18,200 MB.
        let f = Figures { budget: 22_751 * MB, system: 22_751 * MB, used: 0 };
        let (target, place) = (f.target(), place_line(f.budget, 80));
        assert_eq!(target / MB, 21_329);
        assert_eq!(cache_line(target, place, true), place);
        assert_eq!(cache_line(target, place, false), target);
        // A place line at or over the target (a percent of 95 on a small
        // budget) leaves the target as the cache's line.
        assert_eq!(cache_line(1000, 1200, true), 1000);
        assert_eq!(cache_line(1000, 1000, true), 1000);
    }

    #[test]
    fn a_switch_is_on_unless_it_says_off() {
        assert!(switch_on(None));
        assert!(switch_on(Some("")));
        assert!(switch_on(Some("1")));
        assert!(switch_on(Some("yes")));
        for off in ["0", "off", "OFF", "false", "No", " 0 ", "off\r\n"] {
            assert!(!switch_on(Some(off)), "{off:?}");
        }
    }
}
