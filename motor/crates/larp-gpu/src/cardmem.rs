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

/// What `larp run --card-budget` may say: MB, or (FAVELA, 22/12) a percentage
/// of the card's own memory, which holds on any card. (That a percentage may
/// be asked is larp-more-better's idea, GPL-3.0-or-later; the code is ours.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardBudget {
    Mb(u64),
    Percent(u64),
}

impl std::str::FromStr for CardBudget {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let bad = || format!("{text:?} is neither a number of MB nor a percentage from 10% to 100%");
        match text.strip_suffix('%') {
            Some(p) => p.trim().parse::<u64>().ok().filter(|p| (10..=100).contains(p)).map(Self::Percent).ok_or_else(bad),
            None => text.parse::<u64>().ok().filter(|mb| *mb <= u64::MAX >> 20).map(Self::Mb).ok_or_else(bad),
        }
    }
}

impl std::fmt::Display for CardBudget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mb(mb) => write!(f, "{mb}"),
            Self::Percent(p) => write!(f, "{p}%"),
        }
    }
}

/// The percentage the launch asked for; 0: none, or taken into [`ASKED`].
static ASKED_PERCENT: AtomicU64 = AtomicU64::new(0);

/// The launch names a budget of the card's memory (`larp run
/// --card-budget`): it takes the place of the system's where it is lower.
/// Call before the title runs.
pub fn ask(budget: Option<CardBudget>) {
    let (bytes, percent) = match budget {
        None => (0, 0),
        Some(CardBudget::Mb(mb)) => (mb << 20, 0),
        Some(CardBudget::Percent(p)) => (0, p),
    };
    ASKED.store(bytes, Relaxed);
    ASKED_PERCENT.store(percent, Relaxed);
    match budget {
        None => {}
        Some(CardBudget::Mb(mb)) => {
            tracing::info!("card memory: budget {mb} MB (--card-budget); the lower of it and the system's holds");
        }
        Some(CardBudget::Percent(p)) => {
            tracing::info!("card memory: budget {p}% of the card's own memory (--card-budget); the lower of it and the system's holds");
        }
    }
}

/// The budget asked for in bytes, 0 for none: a percentage becomes bytes once the card can be asked.
fn asked_bytes() -> u64 {
    let percent = ASKED_PERCENT.load(Relaxed);
    if percent != 0
        && let Some(memory) = crate::host::host().map(|h| h.adapter_memory()).filter(|&m| m != 0)
    {
        ASKED.store(memory / 100 * percent, Relaxed);
        ASKED_PERCENT.store(0, Relaxed);
        tracing::info!("card memory: --card-budget {percent}% is {} MB on this card", (memory / 100 * percent) >> 20);
    }
    ASKED.load(Relaxed)
}

/// FAVELA (22/12): a test's switch, `LARP_CARD_MB_AS=<MiB>`: the layer goes by a card of this much
/// memory of its own, where the real one has more. Every rule by the card's size follows it
/// ([`own_memory`]), and the budget is held to nine tenths of it (a card of 7,899 MB had a budget
/// of 7,131). What it does not pose: the system still has the real card's room, so nothing is
/// moved to the PC's memory. The idea is larp-more-better's (`crates/larp-gpu/src/cardmem.rs`,
/// `effective_dedicated_vram`), GPL-3.0-or-later; the code is ours.
fn posed() -> Option<u64> {
    static POSED: std::sync::LazyLock<Option<u64>> = std::sync::LazyLock::new(|| {
        let value = std::env::var("LARP_CARD_MB_AS").ok().filter(|v| !v.trim().is_empty())?;
        let bytes = parse_posed(&value);
        match bytes {
            Some(b) => tracing::warn!(
                target: "larp_gpu::host",
                "card memory: SIMULATED, a card of {} MB of its own memory (LARP_CARD_MB_AS): a test, not a card's result",
                b >> 20
            ),
            None => tracing::warn!(
                target: "larp_gpu::host",
                value = %value,
                "card memory: LARP_CARD_MB_AS is no whole number of MiB from 1024 up: the real card's memory"
            ),
        }
        bytes
    });
    *POSED
}

fn parse_posed(value: &str) -> Option<u64> {
    value.trim().parse::<u64>().ok().filter(|mb| (1024..=1 << 20).contains(mb)).map(|mb| mb << 20)
}

/// The budget of a posed card ([`posed`]), or the `system`'s where that is lower.
fn posed_budget(system: u64, posed: Option<u64>) -> u64 {
    posed.map_or(system, |p| system.min(p / 10 * 9))
}

/// FAVELA (22/12): an integrated GPU says 128 MB (or what the firmware sets aside) are its own,
/// and reads the PC's memory at the same speed: going by its own alone had the title's streaming
/// held to 42 MB. `LARP_UMA_BUDGET=0` goes by its own alone again. The rule is ours; that such a
/// GPU needs one of its own is also in larp-more-better (`is_uma`), GPL-3.0-or-later.
fn shared_counts() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        crate::vendor_profile::asked(std::env::var("LARP_UMA_BUDGET").ok().as_deref()) != Some(false)
    });
    *ON
}

/// The memory the layer's rules by the card's size go by, for a card that says `dedicated` bytes
/// are its own and `shared` more may be borrowed from the PC: its own; on an integrated GPU both
/// ([`shared_counts`]); a posed card's ([`posed`]) where that is less. 0: unknown.
pub(crate) fn own_memory(device: &windows::Win32::Graphics::Direct3D12::ID3D12Device, dedicated: u64, shared: u64) -> u64 {
    let integrated = shared_counts() && crate::cardcaps::is_shared_memory(device);
    memory_of(dedicated, shared, integrated, posed())
}

/// [`own_memory`]'s rule.
pub(crate) fn memory_of(dedicated: u64, shared: u64, integrated: bool, posed: Option<u64>) -> u64 {
    let real = if integrated { dedicated.saturating_add(shared) } else { dedicated };
    match posed {
        Some(p) if real != 0 => real.min(p),
        _ => real,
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
    /// it, at least [`MARGIN_LEAST`]; while a generator makes frames, with
    /// `LARP_FG_VRAM_RESERVE`, less what [`margin`] says.
    pub(crate) fn target(&self) -> u64 {
        self.budget.saturating_sub(margin(self.budget, generated_now()))
    }

    /// [`Figures::target`] without the generator's part: what the kept mip
    /// textures go by, which a generator's bursts must not empty (VODKA
    /// efeaa2a, #4993).
    pub(crate) fn cache_target(&self) -> u64 {
        self.budget.saturating_sub(margin(self.budget, 0))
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
        cache_line(self.cache_target(), self.place_line(), cache_first())
    }
}

/// The margin between a budget of `budget` bytes and the target with
/// `generated` pictures made to each of the title's: a sixteenth, at least
/// [`MARGIN_LEAST`], and never less than what VODKA keeps while a generator
/// runs (a 32nd, at least 160 MB, and [`fg_headroom`]). The larger of the
/// two, so a card whose sixteenth already covers it (a budget of 12 GB and
/// up at 2x, 20 GB and up at 6x) has exactly the margin it had.
fn margin(budget: u64, generated: u32) -> u64 {
    let ours = (budget / 16).max(MARGIN_LEAST);
    if generated == 0 {
        return ours;
    }
    ours.max((budget / 32).max(FG_BASE_LEAST) + fg_headroom(generated))
}

/// What a frame generator takes in bursts beside what it holds: 384 MB, and
/// 64 MB for each picture past the first. Ported from skuza-oss/vodka 0.9.0
/// (2d9c4a5, 635b010, efeaa2a, from @lixonik's #3351; GPL-3.0-or-later).
fn fg_headroom(generated: u32) -> u64 {
    if generated == 0 { 0 } else { (384 + 64 * u64::from(generated - 1)) << 20 }
}

/// `LARP_FG_VRAM_RESERVE` (on unless `0` since 22/12, read once): a card
/// whose own margin is larger is not changed ([`margin`]); UNTESTED on the
/// smaller ones.
fn fg_reserve() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = larp_core::switch::asked_by_pc("LARP_FG_VRAM_RESERVE") != Some(false);
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "card memory: LARP_FG_VRAM_RESERVE: while frames are generated the target leaves the generator's bursts \
                 free, on a card whose own margin is smaller than that (not measured on such a card)"
            );
        }
        on
    });
    *ON
}

/// The pictures made to each of the title's now, by whichever generator
/// makes them (the layer's own, XeSS's, Streamline's); 0 with
/// [`fg_reserve`] off.
fn generated_now() -> u32 {
    if !fg_reserve() {
        return 0;
    }
    crate::dlssfg::generated_each()
        .max(crate::xefg::shown_per_frame().saturating_sub(1))
        .max(crate::slfg::shown_per_frame().saturating_sub(1))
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
/// The least part of [`margin`] beside the generator's.
const FG_BASE_LEAST: u64 = 160 << 20;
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

/// Looks taken since the start (apart from [`LOOKS`], which the line sets
/// back to 0): the id of the last one.
static SAMPLE: AtomicU64 = AtomicU64::new(0);

/// `LARP_KEPT_MIPS_RESAMPLE=1` (off by default, read once): the kept mip
/// textures go by every look at the card, not only by a frame's first, and
/// a budget of zero counts as none ([`sampled_figures`]). Ported from
/// skuza-oss/vodka 0.9.0 (7b6aca2, from @justlacia's #4378 and #4381;
/// GPL-3.0-or-later), where it is always so.
fn resample() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = larp_core::switch::on("LARP_KEPT_MIPS_RESAMPLE");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "card memory: LARP_KEPT_MIPS_RESAMPLE=1: the kept mip textures follow the card's budget within a long frame, \
                 and a budget of zero counts as none"
            );
        }
        on
    });
    *ON
}

/// The id of the last look, without its lock: 0 with [`resample`] off, so
/// that nothing but the frame tells two looks apart, as before.
pub(crate) fn sample_id() -> u64 {
    if resample() { SAMPLE.load(Relaxed) } else { 0 }
}

/// The figures with the id of the look that gave them, both under its lock
/// (a look this call takes included).
pub(crate) fn sampled_figures() -> (u64, Option<Figures>) {
    let (figures, _, sample) = look();
    if resample() { (sample, usable(figures)) } else { (0, figures) }
}

/// A budget of zero is one the system does not report.
fn usable(figures: Option<Figures>) -> Option<Figures> {
    figures.filter(|f| f.budget != 0)
}

/// The figures of this frame, the streamed textures' heaps' bytes at the
/// look that gave them and its id; the system is asked at the first call of a frame
/// (and after [`HELD`] where none begins). `None`: the system reports none.
fn look() -> (Option<Figures>, u64, u64) {
    let frame = crate::frame::current();
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return (l.figures, l.heaps, SAMPLE.load(Relaxed));
    }
    let asked = asked_bytes();
    l.figures = crate::host::host().and_then(|h| h.video_memory()).map(|[system, used, ..]| {
        let system = posed_budget(system, posed());
        Figures { budget: if asked == 0 { system } else { system.min(asked) }, system, used }
    });
    l.heaps = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps);
    PLACED_SINCE.store(0, Relaxed);
    (l.frame, l.at) = (frame, Some(Instant::now()));
    let sample = SAMPLE.fetch_add(1, Relaxed) + 1;
    add(LOOKS, 1);
    if l.figures.is_some_and(|f| f.used > f.target()) {
        add(LOOKS_OVER, 1);
    }
    if let Some(f) = l.figures {
        crate::memtrail::note(f.system, f.used);
    }
    (l.figures, l.heaps, sample)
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
    let (Some(f), at_look, _) = look() else { return true };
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
/// title's resources share pages (`crate::poolheap`): `None`, they do not;
/// `Some(over)`, a placement of the pool does whose copies would come to more
/// than `over` bytes with memory of their own each (0: every one).
///
/// They do on a card whose budget is under [`SHARE_UNDER`], and on an
/// integrated GPU under [`SHARE_UNDER_WIDE`] (FAVELA, 22/12: the title's own
/// memory is taken from the same PC; `LARP_UMA_BUDGET=0`: as a card). Sharing
/// saves memory and nothing else, so a card with room keeps a host copy of
/// its own for each resource. `LARP_ALIAS_SHARE=1` or `0` says it for the
/// run, whatever the card.
///
/// `LARP_ALIAS_SHARE=need` (FAVELA, 22/12; the rule of VIctory Bogdy 2.7.0,
/// `crates/bogdy-gpu/src/cardmem.rs` `shares_by_need`, GPL-3.0-only): on a
/// card with a budget from there to [`SHARE_UNDER_WIDE`], a placement whose
/// copies would take over a quarter of the budget shares, and every one after
/// it. Never by itself: sharing can draw an outline along the water's edge
/// (`LARP_ALIAS_OVERLAP_LIMIT`), which a card with room does not have.
pub(crate) fn share_pool() -> Option<u64> {
    static ASKED: std::sync::LazyLock<Sharing> =
        std::sync::LazyLock::new(|| Sharing::parse(std::env::var("LARP_ALIAS_SHARE").ok().as_deref()));
    // By the first figures there are, and then for the run: the budget
    // moves while the title runs, and a pool laid out is not taken apart.
    static BY_BUDGET: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    match *ASKED {
        Sharing::Always => Some(0),
        Sharing::Never => None,
        asked => {
            let by_budget = match BY_BUDGET.get() {
                Some(&by) => by,
                None => {
                    let budget = figures()?.budget;
                    let integrated = shared_counts()
                        && crate::host::host().is_some_and(|h| crate::cardcaps::is_shared_memory(&h.device));
                    *BY_BUDGET.get_or_init(|| share_over(asked, budget, integrated))
                }
            };
            if by_budget.is_some() && SHARES_FROM_NOW.load(Relaxed) { Some(0) } else { by_budget }
        }
    }
}

/// The most bytes more the pool's heaps may take by themselves for its members to overlap by no
/// more than they share and to be several (`crate::poolheap`): what is left under the target, a
/// sixteenth of the budget at most.
pub(crate) fn overlap_room() -> u64 {
    figures().map_or(0, |f| f.target().saturating_sub(f.used).min(f.budget / 16))
}

/// A placement of the pool shares by its need ([`share_pool`]): every later one does too.
pub(crate) fn share_from_now() {
    SHARES_FROM_NOW.store(true, Relaxed);
}

static SHARES_FROM_NOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What `LARP_ALIAS_SHARE` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sharing {
    ByCard,
    ByNeed,
    Always,
    Never,
}

impl Sharing {
    fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("1") => Self::Always,
            Some("0") => Self::Never,
            Some(v) if v.eq_ignore_ascii_case("need") => Self::ByNeed,
            _ => Self::ByCard,
        }
    }
}

/// [`share_pool`]'s rule by the card's `budget`.
fn share_over(asked: Sharing, budget: u64, integrated: bool) -> Option<u64> {
    if budget < SHARE_UNDER || (integrated && budget < SHARE_UNDER_WIDE) {
        return Some(0);
    }
    (asked == Sharing::ByNeed && budget < SHARE_UNDER_WIDE).then_some(budget / 4)
}

/// The budget under which the alias pool's host copies share memory
/// ([`share_pool`]): as a Series S, with a host copy each, the layer held
/// 9.4 to 9.7 GB on the card. (The system's budget is under the card's
/// size: a card of 10 GB has about 9.)
const SHARE_UNDER: u64 = 10 << 30;

/// The budget from which no card shares unless told to: a card of 16 GB is
/// under it, one of 20 GB is not.
const SHARE_UNDER_WIDE: u64 = 16 << 30;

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
    use super::{
        CardBudget, Figures, Sharing, TRIM_EVERY_MS, cache_line, fg_headroom, margin, memory_of, parse_place_pct, parse_posed, place_line,
        posed_budget, share_over, switch_on, trim_now, usable,
    };

    const MB: u64 = 1 << 20;

    #[test]
    fn the_card_budget_is_mb_or_a_percentage() {
        assert_eq!("6144".parse(), Ok(CardBudget::Mb(6144)));
        assert_eq!("0".parse(), Ok(CardBudget::Mb(0)));
        assert_eq!(" 75 % ".parse(), Ok(CardBudget::Percent(75)));
        for bad in ["", "%", "5%", "101%", "-1", "6 GB", "7.5%"] {
            assert!(bad.parse::<CardBudget>().is_err(), "{bad:?}");
        }
        assert_eq!(CardBudget::Percent(75).to_string(), "75%");
        assert_eq!(CardBudget::Mb(6144).to_string(), "6144");
    }

    #[test]
    fn a_posed_card_only_makes_the_real_one_smaller() {
        const RTX_5090_LAPTOP: u64 = 24_463 * MB;
        assert_eq!(parse_posed(" 8192 "), Some(8192 * MB));
        for bad in ["", "8 GB", "-1", "0", "512"] {
            assert_eq!(parse_posed(bad), None, "{bad:?}");
        }
        // Not posed: the card as it is, whatever it may borrow.
        assert_eq!(memory_of(RTX_5090_LAPTOP, 48_000 * MB, false, None), RTX_5090_LAPTOP);
        assert_eq!(posed_budget(23_679 * MB, None), 23_679 * MB);
        // Posed as 8 GB.
        assert_eq!(memory_of(RTX_5090_LAPTOP, 0, false, Some(8192 * MB)), 8192 * MB);
        assert_eq!(posed_budget(23_679 * MB, Some(8000 * MB)), 7200 * MB);
        // Never larger than the real card, nor than its budget; an unknown card stays unknown.
        assert_eq!(memory_of(6144 * MB, 0, false, Some(8192 * MB)), 6144 * MB);
        assert_eq!(posed_budget(5000 * MB, Some(8192 * MB)), 5000 * MB);
        assert_eq!(memory_of(0, 0, false, Some(8192 * MB)), 0);
    }

    #[test]
    fn an_integrated_gpu_goes_by_the_pc_s_memory_too() {
        // The project's PC: 128 MB of its own, 47,843 MB it may borrow.
        assert_eq!(memory_of(128 * MB, 47_843 * MB, true, None), 47_971 * MB);
        // LARP_UMA_BUDGET=0, or a dedicated card: its own alone.
        assert_eq!(memory_of(128 * MB, 47_843 * MB, false, None), 128 * MB);
        assert_eq!(memory_of(8192 * MB, 16_000 * MB, false, None), 8192 * MB);
    }

    #[test]
    fn the_alias_pool_shares_by_the_card_and_by_need_only_when_asked() {
        const GB: u64 = 1 << 30;
        assert_eq!(Sharing::parse(None), Sharing::ByCard);
        assert_eq!(Sharing::parse(Some(" Need ")), Sharing::ByNeed);
        assert_eq!(Sharing::parse(Some("1")), Sharing::Always);
        assert_eq!(Sharing::parse(Some("0")), Sharing::Never);
        // An 8 GB card shares, a 12, a 16 and the RTX 5090 Laptop's 24 do not, as before.
        assert_eq!(share_over(Sharing::ByCard, 7 * GB, false), Some(0));
        for budget in [11 * GB, 15 * GB, 23 * GB] {
            assert_eq!(share_over(Sharing::ByCard, budget, false), None, "{budget}");
        }
        // By need: from a quarter of the budget on, on the cards in between; never on the 5090.
        assert_eq!(share_over(Sharing::ByNeed, 12 * GB, false), Some(3 * GB));
        assert_eq!(share_over(Sharing::ByNeed, 7 * GB, false), Some(0));
        assert_eq!(share_over(Sharing::ByNeed, 23 * GB, false), None);
        // An integrated GPU: with less than 16 GB to go by.
        assert_eq!(share_over(Sharing::ByCard, 12 * GB, true), Some(0));
        assert_eq!(share_over(Sharing::ByCard, 47 * GB, true), None);
    }

    #[test]
    fn the_trim_waits_for_the_budget_to_be_passed_and_between_two() {
        assert!(!trim_now(8 * MB, 8 * MB, 5, 0), "at the budget: not past it");
        assert!(trim_now(8 * MB + 1, 8 * MB, 5, 0));
        assert!(!trim_now(9 * MB, 0, 5, 0), "no budget known");
        assert!(!trim_now(9 * MB, 8 * MB, TRIM_EVERY_MS, 5));
        assert!(trim_now(9 * MB, 8 * MB, TRIM_EVERY_MS + 5, 5));
    }

    #[test]
    fn a_generator_widens_the_margin_only_where_the_cards_own_is_smaller() {
        assert_eq!([0, 1, 2, 3, 5].map(|n| fg_headroom(n) / MB), [0, 384, 448, 512, 640]);
        // Cards of 8 and 12 GB as the system reports them.
        assert_eq!(margin(7_100 * MB, 0) / MB, 443);
        assert_eq!(margin(7_100 * MB, 1) / MB, 605);
        assert_eq!(margin(11_200 * MB, 0) / MB, 700);
        assert_eq!(margin(11_200 * MB, 1) / MB, 734);
        // 12 GB of budget at 2x is where the two meet; a 24 GB card keeps its own at every rate.
        assert_eq!(margin(12 << 30, 1), (12 << 30) / 16);
        for n in 0..=5 {
            assert_eq!(margin(22_751 * MB, n), 22_751 * MB / 16);
        }
        // Never a narrower margin than without a generator.
        for budget in (1..=48u64).map(|n| n << 29) {
            for n in 1..=5 {
                assert!(margin(budget, n) >= margin(budget, 0));
            }
        }
    }

    #[test]
    fn a_zero_budget_is_a_missing_one() {
        assert!(usable(None).is_none());
        assert!(usable(Some(Figures { budget: 0, system: 0, used: 4096 * MB })).is_none());
        // A real budget below the margin is a budget still (its target is none).
        let small = usable(Some(Figures { budget: 128 * MB, system: 8192 * MB, used: 64 * MB })).unwrap();
        assert_eq!(small.target(), 0);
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
