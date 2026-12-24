//! `LARP_SPLIT_BY_SIZE` (FAVELA 23/12/2026, off unless set): a dispatch of one of the programs that
//! always go in four parts ([`super::OVER`]) goes in the parts its picture's size asks for.
//!
//! In parts, a dispatch costs a pass of ours that copies its record, a global barrier after it and
//! four indirect executions, most of them empty. The parts are there for 3840x2160, where the
//! record can pass the host's 65,535 groups; at the internal size of a 4K picture with DLSS Balanced
//! (2224x1248) seven of the eleven programs never do.
//!
//! What bounds the groups of nine of them was read in the programs: each takes its tiles from a
//! list that names a tile of the picture at most once.
//!
//! - The projected decals' four (1f1fbd86, b9688048, c4183d3c, e4a9f58e): one group for each entry
//!   of a list of 8x8 tiles, one kind filling it from the front and the other from the back.
//! - Two temporal resolves and the transmission (34992f2b, 71883e40, cad2edef): entry `group >> 2`
//!   of a list of 16x16 tiles, so four groups an entry.
//! - The final gathers (2dc364df, 940c2635): entry `group >> 3` of a list of 16x16 tiles (`>> 2`
//!   where they draw half the pixels), each in a half of the list of its own: eight at most.
//!
//! The passes that write those lists and the records themselves were read as well, and they bound
//! them the same way: they run one group for each 8x8 tile of the picture (the decals') or for each
//! 16x16 one, and one thread of a group adds its one, four or eight. In saved frames they, their
//! dispatches and the textures named below are the same at global illumination high and at ultra,
//! where the light is traced at the size of the picture.
//!
//! The size is read at each dispatch, from a texture as large as the picture that the dispatch
//! itself names, and nothing is kept from one to the next: when the render size changes in the
//! middle of a scene, the first dispatch bound to the new textures already goes in its own parts.
//! Where that size is not known, four parts, as without the switch. The other two (0ea6fac3,
//! 559d9f01) take the tiles of the shadow maps that changed, which no picture's size bounds: four.
//!
//! The card checks records against the parts they go in ([`super::record_check`]): all of them with
//! `check`, which still runs four parts, and one in [`EVERY`] with `1`. One that asks for more puts
//! every program back in four parts until the game is closed.
//!
//! What a dispatch that goes as the title made it loses is the copy's care for a record nothing
//! wrote yet: the copy holds x, y and z to 65,535 and empties a dispatch of too many groups, where
//! the host now runs what is there, as it does for every program that is not one of
//! [`super::OVER`]. The check does not stand in for it: its word is read after the list ran.
//!
//! That the parts can follow the size, and the tiles these programs take, are also in
//! larp-more-better v0.8.1 (GPL-3.0, `split_parts_for`), which takes the size from the last frame's
//! state; the code here is ours, and the tiles were read again in the programs.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use super::{PART, SPLIT};

/// How `LARP_SPLIT_BY_SIZE` is set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BySize {
    /// Always in four parts.
    Off,
    /// Always in four parts, and the card checks every record against the parts its size would give.
    Check,
    /// In the parts the size gives.
    On,
}

/// What a value of `LARP_SPLIT_BY_SIZE` asks for; None for a word that is none of its own.
fn from_word(value: Option<&str>) -> Option<BySize> {
    match value.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" | "false" | "no" => Some(BySize::Off),
        "1" | "on" | "true" | "yes" => Some(BySize::On),
        "check" | "confere" => Some(BySize::Check),
        _ => None,
    }
}

/// Whether a record asked for more groups than the parts of its size hold ([`checked`]).
static TRIPPED: AtomicBool = AtomicBool::new(false);

/// `asked`, or four parts and every record checked once one was found over its parts.
fn held(asked: BySize, tripped: bool) -> BySize {
    if tripped && asked == BySize::On { BySize::Check } else { asked }
}

/// `LARP_SPLIT_BY_SIZE`, read once, as it holds now ([`held`]).
pub(crate) fn mode() -> BySize {
    static ASKED: OnceLock<BySize> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| {
        let value = std::env::var("LARP_SPLIT_BY_SIZE").ok();
        let Some(by) = from_word(value.as_deref()) else {
            tracing::warn!(
                target: "larp_gpu::host",
                "LARP_SPLIT_BY_SIZE: {value:?} is not 0, 1 or check: off, the dispatches go in four parts"
            );
            return BySize::Off;
        };
        match by {
            BySize::Off => {}
            BySize::Check => tracing::info!(
                target: "larp_gpu::host",
                "LARP_SPLIT_BY_SIZE=check: the dispatches of {} programs still go in four parts, and every record is \
                 checked against the parts its render size would give",
                SIZED.len()
            ),
            BySize::On => tracing::info!(
                target: "larp_gpu::host",
                "LARP_SPLIT_BY_SIZE=1: the dispatches of {} programs go in the parts their render size asks for, not \
                 always in four; one record in {EVERY} is checked",
                SIZED.len()
            ),
        }
        by
    });
    held(asked, TRIPPED.load(Relaxed))
}

/// A program of [`super::OVER`] whose groups the size of its picture bounds.
struct Row {
    hash: &'static str,
    /// The most groups it takes for each 16x16 tile of the picture, a tile cut by its edge as a
    /// whole one.
    per_tile: u32,
    /// Where its table 1 names a texture as large as the picture (dwords): one it writes, and
    /// for the decals' reductions one they read.
    texture: u32,
}

impl Row {
    /// The program's tag in a check: its hash's first eight digits.
    fn tag(&self) -> Option<u32> {
        u32::from_str_radix(self.hash.get(..8)?, 16).ok()
    }
}

/// By hash, in order.
const SIZED: &[Row] = &[
    Row { hash: "1f1fbd86759b3da2", per_tile: 4, texture: 8 },   // ProjDecalReduceClassification_Scalarized
    Row { hash: "2dc364df5d3278b8", per_tile: 8, texture: 88 },  // FinalGather_0_1_1_0
    Row { hash: "34992f2b65a789a5", per_tile: 4, texture: 136 }, // TemporalResolve1_Alpha
    Row { hash: "71883e40620a567a", per_tile: 4, texture: 128 }, // TemporalResolve2_Opaque_FrameStatistics
    Row { hash: "940c2635dc1312f4", per_tile: 8, texture: 88 },  // FinalGather_1_1_1_0
    Row { hash: "b96880482a17f632", per_tile: 4, texture: 8 },   // ProjDecalReduceClassification_Vectorized
    Row { hash: "c4183d3cbee28e8e", per_tile: 4, texture: 48 },  // ProjDecalResolve_Vectorized
    Row { hash: "cad2edef5ecea3ba", per_tile: 4, texture: 64 },  // Transmission
    Row { hash: "e4a9f58e3acfcf7b", per_tile: 4, texture: 48 },  // ProjDecalResolve_Scalarized
];

/// The parts that hold `per_tile` groups for each 16x16 tile of a picture of this size. None for a
/// picture of no size, and for one whose groups the four parts do not hold.
fn parts_for(per_tile: u32, (width, height): (u64, u64)) -> Option<u32> {
    let tiles = width.div_ceil(16).checked_mul(height.div_ceil(16))?;
    let parts = tiles.checked_mul(u64::from(per_tile))?.div_ceil(u64::from(PART));
    (1..=u64::from(SPLIT)).contains(&parts).then_some(parts as u32)
}

/// [`parts`] of a program and what the size of its texture is now.
fn sized(hash: &str, extent: impl FnOnce(u32) -> Option<(u64, u64)>) -> Option<Option<u32>> {
    let row = &SIZED[SIZED.binary_search_by(|row| row.hash.cmp(hash)).ok()?];
    Some(extent(row.texture).and_then(|size| parts_for(row.per_tile, size)))
}

/// How a dispatch that takes the number of its first group is executed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Run {
    /// From the title's own record, where it is: no copy and no barrier of ours.
    AsMade,
    /// Unless [`super::bounded`] exempts its program: from the copy of its record in [`SPLIT`]
    /// parts, the first so many of them executed.
    Parts(u32),
}

impl Run {
    /// Its indirect executions.
    pub(crate) fn executions(self) -> u32 {
        match self {
            Run::AsMade => 1,
            Run::Parts(parts) => parts,
        }
    }
}

/// How a dispatch is executed whose size gives `sized` parts ([`parts`]). `by`: [`mode`], asked for
/// only where a size gave parts. `moved`: it runs from a record of more groups than the title's
/// own, which its size does not bound.
pub(crate) fn run(by: impl FnOnce() -> BySize, sized: Option<u32>, moved: bool) -> Run {
    let Some(parts) = sized else { return Run::Parts(SPLIT) };
    if moved || by() != BySize::On {
        return Run::Parts(SPLIT);
    }
    if parts == 1 { Run::AsMade } else { Run::Parts(parts) }
}

/// Dispatches of [`SIZED`] since the last report, by the parts their size gives; first those whose
/// size was not known.
static DISPATCHES: [AtomicU64; SPLIT as usize + 1] = [const { AtomicU64::new(0) }; SPLIT as usize + 1];

/// The parts that hold the record of a dispatch of program `hash` at the size it works at now.
/// `extent`: the size of the texture its table 1 names at an offset (dwords). None with the switch
/// off, for a program that is not one of [`SIZED`] and where the size is not known: the dispatch
/// goes as without the switch.
pub(crate) fn parts(hash: &str, extent: impl FnOnce(u32) -> Option<(u64, u64)>) -> Option<u32> {
    if mode() == BySize::Off {
        return None;
    }
    let parts = sized(hash, extent)?;
    DISPATCHES[parts.unwrap_or(0) as usize].fetch_add(1, Relaxed);
    parts
}

/// With `1`, one record in this many is checked. It shares no factor with the nine programs, or
/// with fewer of them a frame, so each comes to its turn.
const EVERY: u32 = 61;

/// Whether the card checks the record of the dispatch at hand, one [`parts`] gave parts to.
pub(crate) fn check_due() -> bool {
    static TURN: AtomicU32 = AtomicU32::new(0);
    let due = match mode() {
        BySize::Off => false,
        BySize::Check => true,
        BySize::On => TURN.fetch_add(1, Relaxed).is_multiple_of(EVERY),
    };
    if due {
        CHECKS.fetch_add(1, Relaxed);
    }
    due
}

/// Records checked since the last report, and the most groups in x one of them asked for.
static CHECKS: AtomicU64 = AtomicU64::new(0);
static MOST: AtomicU32 = AtomicU32::new(0);
/// Records found over their parts since the start, and a program one of them was of (its tag).
static OVER: AtomicU64 = AtomicU64::new(0);
static OVER_OF: AtomicU32 = AtomicU32::new(0);

/// What the card noted in one run of a list ([`super::record_check`]): the records over their
/// parts, the most groups in x a record asked for, and the tag of a program whose record was over.
/// (A diagnostics build checks other programs' records too; theirs are not counted here.)
pub(super) fn checked([over, most, tag]: [u32; 3]) {
    if mode() == BySize::Off {
        return;
    }
    MOST.fetch_max(most, Relaxed);
    if over == 0 || !SIZED.iter().any(|row| row.tag() == Some(tag)) {
        return;
    }
    OVER.fetch_add(u64::from(over), Relaxed);
    OVER_OF.store(tag, Relaxed);
    if !TRIPPED.swap(true, Relaxed) {
        tracing::warn!(
            target: "larp_gpu::host",
            "LARP_SPLIT_BY_SIZE: a record of {tag:08x} asked for {most} groups in x, more than the parts of its render \
             size hold: every program goes in four parts again"
        );
    }
}

/// The line of the report. `dispatches`: per frame, as [`DISPATCHES`].
fn text(by: BySize, dispatches: [f64; SPLIT as usize + 1], checks: u64, most: u32, over: u64, of: u32) -> String {
    let [unknown, one, two, three, four] = dispatches;
    format!(
        "  dispatches by render size (LARP_SPLIT_BY_SIZE{}), per frame: {one:.1} as the title made them, {two:.1} in two \
         parts, {three:.1} in three, {four:.1} in four, {unknown:.1} of no known size (four); {checks} records checked, \
         the most groups in x {most}; records over their parts since the start: {over} (must be 0){}",
        if by == BySize::Check { "=check: what their size would give, all still run in four parts" } else { "" },
        if over == 0 { String::new() } else { format!(", one of {of:08x}") },
    )
}

/// The report's line, with the frame line; none with the switch off.
pub(crate) fn line(frames: f64) {
    let by = mode();
    if by == BySize::Off {
        return;
    }
    let dispatches = DISPATCHES.each_ref().map(|n| n.swap(0, Relaxed) as f64 / frames);
    let (checks, most) = (CHECKS.swap(0, Relaxed), MOST.swap(0, Relaxed));
    let line = text(by, dispatches, checks, most, OVER.load(Relaxed), OVER_OF.load(Relaxed));
    tracing::info!(target: "larp_gpu::host", "{line}");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The four sizes of the goal: DLSS Balanced and Quality at 4K, 4K itself, and 1080p.
    const BALANCED: (u64, u64) = (2224, 1248);
    const QUALITY: (u64, u64) = (2560, 1440);
    const NATIVE: (u64, u64) = (3840, 2160);

    #[test]
    fn the_programs_are_in_order_and_among_those_in_parts() {
        assert!(SIZED.windows(2).all(|w| w[0].hash < w[1].hash));
        for row in SIZED {
            assert!(super::super::OVER.contains(&row.hash), "{}", row.hash);
            assert!(super::super::bounded_with(row.hash, false).is_none(), "{}", row.hash);
            assert!(row.tag().is_some_and(|t| format!("{t:08x}") == row.hash[..8]), "{}", row.hash);
        }
        // The two whose groups are the shadow maps' tiles that changed, and those of the traced light.
        for hash in ["0ea6fac38d096770", "559d9f0184e15fe3"] {
            assert!(super::super::OVER.contains(&hash));
            assert_eq!(sized(hash, |_| Some(BALANCED)), None);
        }
        assert!(super::super::OVER_AT_ULTRA.iter().all(|h| sized(h, |_| Some(BALANCED)).is_none()));
        assert_eq!(SIZED.len() + 2, super::super::OVER.len());
    }

    #[test]
    fn the_parts_at_the_sizes_the_game_draws_in() {
        // (size, parts of four groups a tile, parts of eight)
        for (size, four, eight) in [
            ((1920, 1080), 1, 1), // 32,640 and 65,280 groups
            (BALANCED, 1, 2),     // 43,368 and 86,736
            (QUALITY, 1, 2),      // 57,600 and 115,200
            ((2960, 1664), 2, 3), // 76,960 and 153,920
            (NATIVE, 2, 4),       // 129,600 and 259,200
        ] {
            assert_eq!(parts_for(4, size), Some(four), "{size:?}");
            assert_eq!(parts_for(8, size), Some(eight), "{size:?}");
        }
        // At the owner's size: seven programs as the title made them, the two gathers in two.
        let given: Vec<_> = SIZED.iter().map(|row| sized(row.hash, |_| Some(BALANCED)).unwrap()).collect();
        assert_eq!(given.iter().filter(|&&n| n == Some(1)).count(), 7);
        assert_eq!(given.iter().filter(|&&n| n == Some(2)).count(), 2);
    }

    #[test]
    fn a_size_not_known_or_too_large_is_left_in_four_parts() {
        for size in [(0, 0), (0, 1248), (2224, 0), (7680, 4320), (u64::MAX, u64::MAX)] {
            assert_eq!(parts_for(8, size), None, "{size:?}");
        }
        for row in SIZED {
            assert_eq!(sized(row.hash, |_| None), Some(None), "{}", row.hash);
        }
    }

    /// The render size changes in the middle of a scene: each dispatch goes by the texture it is
    /// bound to, whatever the ones before it had.
    #[test]
    fn a_size_that_changes_in_the_middle_of_a_scene() {
        let scene = [Some(BALANCED), Some(NATIVE), None, Some(QUALITY), Some(NATIVE), Some(BALANCED)];
        let of = |hash: &str| scene.map(|size| sized(hash, |_| size).expect("a sized program"));
        assert_eq!(of("cad2edef5ecea3ba"), [Some(1), Some(2), None, Some(1), Some(2), Some(1)]);
        assert_eq!(of("2dc364df5d3278b8"), [Some(2), Some(4), None, Some(2), Some(4), Some(2)]);
        // The texture asked for is the program's own, one of its table 1.
        assert_eq!(sized("cad2edef5ecea3ba", |at| (at == 64).then_some(NATIVE)), Some(Some(2)));
        assert_eq!(sized("71883e40620a567a", |at| (at == 64).then_some(NATIVE)), Some(None));
    }

    /// What the dispatch does with the parts its size gives: whether its record is copied first, and
    /// how many of the copy's parts are executed.
    #[test]
    fn a_dispatch_goes_as_made_only_where_its_size_gives_one_part() {
        let sizes = [None, Some(1), Some(2), Some(3), Some(SPLIT)];
        for sized in sizes {
            // Off, with `check`, and with `1` after a record over its parts: the four of today.
            for by in [BySize::Off, BySize::Check, held(BySize::On, true)] {
                assert_eq!(run(|| by, sized, false), Run::Parts(SPLIT), "{by:?}, {sized:?}");
            }
            // From another record than the title's (the water's and the filters' at full
            // resolution): the four of today too.
            assert_eq!(run(|| BySize::On, sized, true), Run::Parts(SPLIT), "{sized:?}");
        }
        let on = sizes.map(|sized| run(|| BySize::On, sized, false));
        assert_eq!(on, [Run::Parts(SPLIT), Run::AsMade, Run::Parts(2), Run::Parts(3), Run::Parts(SPLIT)]);
        assert_eq!(on.map(Run::executions), [SPLIT, 1, 2, 3, SPLIT]);
        // Without a size the switch is not asked for.
        assert_eq!(run(|| unreachable!("no size"), None, false), Run::Parts(SPLIT));
        // At the owner's size: 36 executions a frame are 11, each program run once.
        let executed = |by: BySize| -> u32 {
            SIZED.iter().map(|row| run(|| by, sized(row.hash, |_| Some(BALANCED)).flatten(), false).executions()).sum()
        };
        assert_eq!((executed(BySize::Check), executed(BySize::On)), (36, 11));
    }

    /// The parts a size gives run every group a list of its tiles can ask for, once.
    #[test]
    fn the_parts_of_a_size_run_every_group_once() {
        for size in [(1920u64, 1080u64), BALANCED, QUALITY, (2958, 1664), NATIVE, (3440, 1440), (5120, 1440)] {
            for per_tile in [4u32, 8] {
                let parts = parts_for(per_tile, size).expect("within four parts");
                let most = (size.0.div_ceil(16) * size.1.div_ceil(16)) as u32 * per_tile;
                // One group for each 8x8 tile is never more than four for each 16x16 one.
                assert!(size.0.div_ceil(8) * size.1.div_ceil(8) <= size.0.div_ceil(16) * size.1.div_ceil(16) * 4);
                for asked in [0, 1, PART - 1, PART, PART + 1, most - 1, most].into_iter().filter(|&n| n <= most) {
                    // What the clamp writes for each part.
                    let ran: u32 = (0..parts).map(|part| asked.saturating_sub(part * PART).min(PART)).sum();
                    assert_eq!(ran, asked, "{size:?}, {per_tile} a tile, {parts} parts");
                }
                // And one part less would not.
                assert!(most > (parts - 1) * PART, "{size:?}, {per_tile} a tile");
            }
        }
    }

    #[test]
    fn off_unless_asked_and_four_parts_again_after_a_record_over_them() {
        for off in [None, Some(""), Some(" 0 "), Some("off"), Some("NO"), Some("false")] {
            assert_eq!(from_word(off), Some(BySize::Off), "{off:?}");
        }
        for on in ["1", "on", "True", "yes"] {
            assert_eq!(from_word(Some(on)), Some(BySize::On), "{on}");
        }
        assert_eq!(from_word(Some("check")), Some(BySize::Check));
        assert_eq!(from_word(Some("confere")), Some(BySize::Check));
        assert_eq!(from_word(Some("2")), None);
        assert_eq!(held(BySize::On, false), BySize::On);
        assert_eq!(held(BySize::On, true), BySize::Check);
        assert_eq!(held(BySize::Check, true), BySize::Check);
        assert_eq!(held(BySize::Off, true), BySize::Off);
        // Every program's turn comes: the step shares no factor with the dispatches of a frame.
        for dispatches in 1..=SIZED.len() as u32 {
            assert!((2..=dispatches).all(|d| !(EVERY.is_multiple_of(d) && dispatches.is_multiple_of(d))));
        }
    }

    #[test]
    fn the_line_says_what_ran_and_what_was_over() {
        let quiet = text(BySize::On, [0.0, 7.0, 2.0, 0.0, 0.0], 5, 86_000, 0, 0);
        assert!(quiet.contains("7.0 as the title made them, 2.0 in two parts"), "{quiet}");
        assert!(quiet.contains("0 (must be 0)") && !quiet.contains("one of"), "{quiet}");
        let over = text(BySize::Check, [1.0, 6.0, 2.0, 0.0, 0.0], 45, 70_000, 3, 0xcad2_edef);
        assert!(over.contains("=check: what their size would give"), "{over}");
        assert!(over.contains("3 (must be 0), one of cad2edef"), "{over}");
    }
}
