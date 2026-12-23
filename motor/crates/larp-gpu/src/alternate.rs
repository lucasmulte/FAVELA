//! FAVELA (22/12/2026): one switch alternated inside one opening, for our
//! own measuring only (`LARP_BENCH_ALTERNA`, off by default).
//!
//! Two openings of the title differ by more than most of our gains (the
//! traffic, the other programs, the card's heat). Here both sides are
//! measured in the same scene of the same opening: the scene is cut in blocks
//! of [`BLOCK_US`], each one side, in groups of four that go A B B A or
//! B A A B as a seeded draw says ([`side_of`]). Inside a group each side has
//! one block in each half, so a steady drift and anything
//! of ours that comes every 5 s weigh the same on both.
//!
//! The runner arms it (`larp_hle::bench`, a route only), the recorder of
//! frames ([`crate::bench`]) turns the switch at a present and writes in each
//! frame which block, side and value it ran under, whether it is one of the
//! first of its block ([`SETTLE_US`]: not to be counted), and how many reads
//! the switch's own path made since the frame before (the proof the side was
//! really the one said). Outside a scene the switch is what the environment
//! says, as without this.
//!
//! Only switches in [`SWITCHES`] are taken: those each use of which decides
//! for itself and leaves nothing behind (no shader, pipeline, resource or
//! kept state that the other side would then meet).
//!
//! Our own code (GPL-3.0-or-later, as the rest of the engine).

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};

/// The switches that may be alternated.
pub const SWITCHES: [&str; 1] = ["LARP_BUILD_READS_DIRECT"];

/// How long a side holds.
pub const BLOCK_US: u64 = 2_500_000;

/// How much of a block's beginning is not to be counted: frames already on
/// their way when the switch turned.
pub const SETTLE_US: u64 = 500_000;

/// Blocks in a group.
pub const GROUP: u32 = 4;

/// What is alternated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub switch: &'static str,
    /// The switch's value on side A and on side B. The same twice: the A/A
    /// proof, which must find no difference.
    pub values: [bool; 2],
    pub seed: u64,
}

/// What a frame ran under.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    /// The block, from 1 (0: nothing alternated).
    pub block: u32,
    /// 0: side A, 1: side B.
    pub side: u8,
    pub value: bool,
    /// Begun in the block's first [`SETTLE_US`]: not to be counted.
    pub settling: bool,
    /// Reads the switch's path made since the frame before.
    pub reads: u32,
}

/// `<switch>` (A off, B on), or `<switch>:<a>/<b>` with `0/1`, `0/0` or `1/1`.
pub fn parse(text: &str, seed: u64) -> Result<Plan, String> {
    let (name, values) = text.trim().split_once(':').unwrap_or((text.trim(), "0/1"));
    let Some(switch) = SWITCHES.iter().find(|s| **s == name.trim()) else {
        return Err(format!("{:?} nao pode ser alternada ao vivo (so {})", name.trim(), SWITCHES.join(", ")));
    };
    let values = match values.trim() {
        "0/1" => [false, true],
        "0/0" => [false, false],
        "1/1" => [true, true],
        other => return Err(format!("{other:?} nao e um par de valores (0/1; 0/0 ou 1/1 na prova A/A)")),
    };
    Ok(Plan { switch, values, seed })
}

/// The side of `block` (from 0) in scene `scene`: A B B A, or B A A B if the
/// group's draw says so.
pub fn side_of(seed: u64, scene: u32, block: u32) -> u8 {
    let group = u64::from(block / GROUP);
    let coin = (mix(mix(seed ^ (u64::from(scene) << 32)) ^ group) >> 63) as u8;
    u8::from(matches!(block % GROUP, 1 | 2)) ^ coin
}

/// SplitMix64's step.
fn mix(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The sides of a scene of `seconds`, a word a group (`ABBA BAAB`).
pub fn order(seed: u64, scene: u32, seconds: f64) -> String {
    let blocks = (seconds * 1e6 / BLOCK_US as f64).floor() as u32;
    let mut s = String::new();
    for b in 0..blocks {
        if b > 0 && b % GROUP == 0 {
            s.push(' ');
        }
        s.push(if side_of(seed, scene, b) == 0 { 'A' } else { 'B' });
    }
    s
}

/// The value [`SWITCHES`]' one switch is held at: 0 not held (the
/// environment's), 1 off, 2 on.
static HELD: AtomicU8 = AtomicU8::new(0);
static ARMED: AtomicBool = AtomicBool::new(false);
static VALUES: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
static SEED: AtomicU64 = AtomicU64::new(0);
static SCENE: AtomicU32 = AtomicU32::new(0);
static BEGIN_US: AtomicU64 = AtomicU64::new(0);
/// The block in force (from 0), and when it began.
static BLOCK: AtomicU32 = AtomicU32::new(0);
static TURNED_US: AtomicU64 = AtomicU64::new(0);
static LAST_READS: AtomicU64 = AtomicU64::new(0);

/// Whether `LARP_BUILD_READS_DIRECT` is held on or off now; `None`: as the
/// environment says.
#[inline]
pub(crate) fn build_reads_direct() -> Option<bool> {
    match HELD.load(Relaxed) {
        0 => None,
        held => Some(held == 2),
    }
}

/// The scenes from now on alternate `plan` (the runner, before the first).
pub fn arm(plan: Plan) {
    SEED.store(plan.seed, Relaxed);
    for (to, v) in VALUES.iter().zip(plan.values) {
        to.store(v, Relaxed);
    }
    ARMED.store(true, Relaxed);
}

/// Scene `scene` begins at `t_us` ([`crate::bench::begin_scene`]).
pub(crate) fn begin(scene: u32, t_us: u64) {
    if !ARMED.load(Relaxed) {
        return;
    }
    SCENE.store(scene, Relaxed);
    BEGIN_US.store(t_us, Relaxed);
    LAST_READS.store(crate::safecopy::build_reads(), Relaxed);
    turn(0, t_us);
}

/// The scene ended: the switch is the environment's again.
pub(crate) fn end() {
    HELD.store(0, Relaxed);
}

fn turn(block: u32, t_us: u64) {
    BLOCK.store(block, Relaxed);
    TURNED_US.store(t_us, Relaxed);
    let value = VALUES[usize::from(side_of(SEED.load(Relaxed), SCENE.load(Relaxed), block))].load(Relaxed);
    HELD.store(1 + u8::from(value), Relaxed);
}

/// A frame of the scene was presented at `t_us`, `interval_us` after the one
/// before: what it ran under; the switch turns here if its block is over, so
/// a frame's whole interval is under one side.
pub(crate) fn frame(t_us: u64, interval_us: u32) -> Mark {
    let held = HELD.load(Relaxed);
    if held == 0 {
        return Mark::default();
    }
    let block = BLOCK.load(Relaxed);
    let reads = crate::safecopy::build_reads();
    let mark = Mark {
        block: block + 1,
        side: side_of(SEED.load(Relaxed), SCENE.load(Relaxed), block),
        value: held == 2,
        settling: t_us.saturating_sub(u64::from(interval_us)) < TURNED_US.load(Relaxed) + SETTLE_US,
        reads: reads.saturating_sub(LAST_READS.swap(reads, Relaxed)).min(u64::from(u32::MAX)) as u32,
    };
    let now = (t_us.saturating_sub(BEGIN_US.load(Relaxed)) / BLOCK_US).min(u64::from(u32::MAX - 1)) as u32;
    if now > block {
        turn(now, t_us);
    }
    mark
}

/// The recorder's statics and these are the process's: a test that begins a scene holds this.
#[cfg(test)]
pub(crate) static ONE_SCENE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_listed_switch_and_a_known_pair_are_taken() {
        let p = parse(" LARP_BUILD_READS_DIRECT ", 7).unwrap();
        assert_eq!(p, Plan { switch: "LARP_BUILD_READS_DIRECT", values: [false, true], seed: 7 });
        assert_eq!(parse("LARP_BUILD_READS_DIRECT:0/0", 7).unwrap().values, [false, false]);
        assert_eq!(parse("LARP_BUILD_READS_DIRECT:1/1", 7).unwrap().values, [true, true]);
        for wrong in ["", "1", "LARP_D16", "LARP_BUILD_READS_DIRECT:1/0", "LARP_BUILD_READS_DIRECT:", "larp_build_reads_direct"] {
            assert!(parse(wrong, 7).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn every_group_is_balanced_and_the_seed_alone_decides_the_order() {
        let mut firsts = [0u32; 2];
        for seed in 0..50u64 {
            for scene in 1..4 {
                for group in 0..12 {
                    let s: Vec<u8> = (0..GROUP).map(|b| side_of(seed, scene, group * GROUP + b)).collect();
                    assert!(s == [0, 1, 1, 0] || s == [1, 0, 0, 1], "{s:?}");
                    firsts[usize::from(s[0])] += 1;
                }
            }
        }
        // (1800 draws: far from one-sided.)
        assert!(firsts.iter().all(|n| (800..=1000).contains(n)), "{firsts:?}");
        assert_eq!(order(5, 1, 120.0), order(5, 1, 120.0));
        assert_ne!(order(5, 1, 120.0), order(6, 1, 120.0));
        assert_ne!(order(5, 1, 120.0), order(5, 2, 120.0));
        assert_eq!(order(5, 1, 120.0).split(' ').count(), 12);
        assert_eq!(order(5, 1, 12.4).replace(' ', "").len(), 4);
        // (The reader of our measures draws the same order from the seed written down.)
        assert_eq!(order(42, 1, 120.0), "BAAB BAAB BAAB BAAB BAAB ABBA BAAB ABBA ABBA BAAB BAAB BAAB");
        assert_eq!(order(42, 2, 40.0), "ABBA BAAB BAAB ABBA");
    }

    #[test]
    fn a_frame_says_the_side_its_whole_interval_ran_under() {
        let _one = ONE_SCENE.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(frame(1, 1), Mark::default());
        assert_eq!(build_reads_direct(), None);
        arm(Plan { switch: SWITCHES[0], values: [false, true], seed: 11 });
        let t0 = 1_000_000u64;
        begin(3, t0);
        let side = |b| side_of(11, 3, b);
        assert_eq!(build_reads_direct(), Some(side(0) == 1));
        let mut t = t0;
        let mut seen = Vec::new();
        while t < t0 + 4 * BLOCK_US {
            t += 25_000;
            seen.push((t, frame(t, 25_000)));
        }
        for (t, m) in &seen {
            assert_eq!(m.side, side(m.block - 1));
            assert_eq!(m.value, m.side == 1);
            // Its interval began under the block it says (a switch turns only at a present).
            let from = t - 25_000 - t0;
            assert_eq!(u64::from(m.block - 1), from / BLOCK_US, "{t}");
            assert_eq!(m.settling, from % BLOCK_US < SETTLE_US, "{t}");
        }
        assert_eq!(seen.iter().filter(|(_, m)| m.settling).count(), 4 * 20);
        // A hitch over a whole block: the next one is the clock's, not the one skipped.
        begin(3, t0);
        assert_eq!(frame(t0 + 2 * BLOCK_US + 10, 25_000).block, 1);
        assert_eq!(frame(t0 + 2 * BLOCK_US + 20_010, 20_000).block, 3);
        end();
        assert_eq!(build_reads_direct(), None);
        ARMED.store(false, Relaxed);
        begin(3, t0);
        assert_eq!(build_reads_direct(), None);
    }
}
