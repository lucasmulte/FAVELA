//! FAVELA (22/12/2026, several switches 23/12): switches alternated inside
//! one opening, for our own measuring only (`LARP_BENCH_ALTERNA`, off by
//! default).
//!
//! Two openings of the title differ by more than most of our gains (the
//! traffic, the other programs, the card's heat). Here both sides are
//! measured in the same scene of the same opening: the scene is cut in blocks
//! ([`Pace`], 2.5 s unless asked otherwise), each one side, in groups of four
//! that go A B B A or B A A B as a seeded draw says ([`side_of`]). Inside a
//! group each side has one block in each half, so a steady drift weighs the
//! same on both, as does anything of ours that comes every 5 s.
//!
//! What a scene alternates is a [`Plan`]: one switch, or a few turned
//! together (`LARP_A+LARP_B`). Each scene of a route may have a plan of its
//! own ([`parse_scenes`]), so one opening judges several.
//!
//! The runner arms it (`larp_hle::bench`, a route only), the recorder of
//! frames ([`crate::bench`]) turns the switches at a present and writes in each
//! frame which block, side and value it ran under, whether it is one of the
//! first of its block ([`Pace`]: not to be counted), and how many of the
//! plan's switches were asked for in the block with the value said
//! ([`Mark::seen`]: the proof the side was really the one said). Outside a
//! scene a switch is what the environment says, as without this.
//!
//! Only switches in [`SWITCHES`] are taken: those each use of which decides
//! for itself, and leaves nothing behind the other side could not meet. A
//! switch whose work needs a thread of ours, or something made with a
//! pipeline or a view, has it made from the start where it is [`listed`],
//! whatever its value, and only its use is turned.
//!
//! Our own code (GPL-3.0-or-later, as the rest of the engine).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

macro_rules! switches {
    ($($(#[$doc:meta])* $name:ident = $text:literal,)*) => {
        /// A switch that may be alternated. Its reader asks [`held`] first, and
        /// the environment where that answers none.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(usize)]
        pub enum Switch {
            $($(#[$doc])* $name,)*
        }

        /// The switches that may be alternated, each at its [`Switch`]'s place.
        pub const SWITCHES: &[(Switch, &str)] = &[$((Switch::$name, $text),)*];
    };
}

switches! {
    /// `crate::safecopy::build_read`: decided at each read.
    BuildReadsDirect = "LARP_BUILD_READS_DIRECT",
    /// `crate::regions`: decided at each question about a pointer.
    TakenGap = "LARP_TAKEN_GAP",
    /// `crate::draw`: decided at each use of a copy.
    BorrowCopies = "LARP_BORROW_COPIES",
    /// `crate::pieces`: the stripes are written on both sides, and read on one.
    PiecesStripes = "LARP_PIECES_STRIPES",
    /// `crate::descriptor`: a shape is kept under both hashes, and asked by one.
    ShapeHashWide = "LARP_SHAPE_HASH_WIDE",
    /// `crate::draw::listfill`: the views say so on both sides, and one asks.
    ListSteady = "LARP_LIST_STEADY",
    /// `crate::draw::listfill`: the short plans are made on both sides, and one reads them.
    ListOneRead = "LARP_LIST_ONE_READ",
    /// `crate::heapfeed`: decided at each copy queued.
    FeedNoZero = "LARP_FEED_NO_ZERO",
    /// `crate::heapfeed`: decided at each write; a round begun is ended on either side.
    FeedAhead = "LARP_FEED_AHEAD",
    /// `crate::host::scatter`: decided at each send; what waits for a scatter does so on either side.
    FeedScatter = "LARP_FEED_SCATTER",
    /// `crate::host`: decided at each submission.
    FeedEarly = "LARP_FEED_EARLY",
    /// `crate::host`: decided at each submission.
    CopySendEarly = "LARP_COPY_SEND_EARLY",
    /// `crate::feedaside`: its thread is there on both sides, and given work on one.
    FeedCopyAside = "LARP_FEED_COPY_ASIDE",
    /// `crate::uploadaside`: as above.
    UploadCopyAside = "LARP_UPLOAD_COPY_ASIDE",
    /// `crate::rt`: its threads are there on both sides, and given each build call on one.
    RtAhead = "LARP_RT_AHEAD",
    /// `crate::list::thin`: decided as each recording task begins.
    ThinTasks = "LARP_THIN_TASKS",
    /// `crate::recordcores`: a recording thread goes there or back as it begins a task.
    RecordCores = "LARP_RECORD_CORES",
    /// The title's code calls our routine on both sides, which prefetches on one
    /// (`apps/larp`, `list_prefetch.rs`).
    RtListPrefetch = "LARP_RT_LIST_PREFETCH",
    /// `crate::parallelpair`: the room is made on both sides (the title's contexts for it are there, idle on one); a frame's async work
    /// is decided as it is built, its tick's wait as it begins.
    ParallelCompute = "LARP_PARALLEL_COMPUTE",
    /// `crate::pipeline::twin`: which of two pipelines a bind sets.
    ShaderTwin = "LARP_SHADER_TWIN",
    /// As above, with another folder.
    ShaderTwin2 = "LARP_SHADER_TWIN_2",
    /// As above.
    ShaderTwin3 = "LARP_SHADER_TWIN_3",
    /// As above.
    ShaderTwin4 = "LARP_SHADER_TWIN_4",
}

/// The switches that say which of two pipelines a bind sets: one a plan.
pub(crate) const TWINS: [Switch; 4] = [Switch::ShaderTwin, Switch::ShaderTwin2, Switch::ShaderTwin3, Switch::ShaderTwin4];

/// Switches there is room for: a bit each of a [`Set`].
const MOST: usize = 32;
const _: () = assert!(SWITCHES.len() <= MOST);

/// Several switches, a bit each by their places in [`SWITCHES`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Set(u32);

impl Set {
    pub fn of(switch: Switch) -> Set {
        Set(1 << switch as usize)
    }

    fn with(self, switch: Switch) -> Set {
        Set(self.0 | Set::of(switch).0)
    }

    pub fn has(self, switch: Switch) -> bool {
        self.0 & Set::of(switch).0 != 0
    }

    pub fn len(self) -> u32 {
        self.0.count_ones()
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Switch> {
        SWITCHES.iter().map(|&(s, _)| s).filter(move |&s| self.has(s))
    }

    /// The names, as they are asked for (`LARP_A+LARP_B`), in the order of
    /// [`SWITCHES`].
    pub fn text(self) -> String {
        self.iter().map(name).collect::<Vec<_>>().join("+")
    }
}

/// The switch's name in the environment.
pub fn name(switch: Switch) -> &'static str {
    SWITCHES[switch as usize].1
}

/// How long a side holds, and how much of a block's beginning is not to be
/// counted: frames already on their way when the switch turned, and the card's
/// clock still finding its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    pub block_us: u64,
    pub settle_us: u64,
}

impl Pace {
    pub const USUAL: Pace = Pace { block_us: 2_500_000, settle_us: 500_000 };

    /// `<block>/<not counted>` in ms (`LARP_BENCH_ALTERNA_BLOCO`). Short blocks
    /// find a small difference sooner (what drifts in a scene drifts less
    /// within a group), but a block is some ten frames past those on their way
    /// at least.
    pub fn parse(text: &str) -> Result<Pace, String> {
        let wrong = || format!("{text:?} nao e <bloco>/<descarte> em ms (bloco de 500 a 10000, descarte de 100 ate metade dele)");
        let (block, settle) = text.split_once('/').ok_or_else(wrong)?;
        let ms = |t: &str| t.trim().parse::<u64>().map_err(|_| wrong());
        let (block, settle) = (ms(block)?, ms(settle)?);
        if !(500..=10_000).contains(&block) || settle < 100 || settle > block / 2 {
            return Err(wrong());
        }
        Ok(Pace { block_us: block * 1000, settle_us: settle * 1000 })
    }
}

/// Blocks in a group.
pub const GROUP: u32 = 4;

/// What a scene alternates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Turned together.
    pub switches: Set,
    /// The switches' value on side A and on side B. The same twice: the A/A
    /// proof, which must find no difference.
    pub values: [bool; 2],
}

impl Plan {
    /// `<switches>:<a>/<b>`, as [`parse`] reads it.
    pub fn text(&self) -> String {
        let [a, b] = self.values.map(u8::from);
        format!("{}:{a}/{b}", self.switches.text())
    }

    /// Whether it turns which of two pipelines a bind sets (`LARP_SHADER_TWIN`):
    /// their twins are to be made before its scene is measured.
    pub fn twins(&self) -> bool {
        TWINS.iter().any(|&twin| self.switches.has(twin))
    }
}

/// What a frame ran under.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    /// The block, from 1 (0: nothing alternated).
    pub block: u32,
    /// 0: side A, 1: side B.
    pub side: u8,
    pub value: bool,
    /// Begun in the block's first moments ([`Pace`]): not to be counted.
    pub settling: bool,
    /// Structures' and vertex memory reads made straight from the title's
    /// memory since the frame before (`LARP_BUILD_READS_DIRECT`'s own work).
    pub reads: u32,
    /// Of the plan's switches, those asked for in this block so far, each
    /// given this block's value.
    pub seen: u8,
    /// `LARP_SHADER_TWIN`: binds since the frame before of a pipeline that has
    /// a twin, given its own code and given the twin's, and those that were to
    /// be given a twin not made yet (its own code then).
    pub twins: [u32; 3],
}

/// `<switch>[+<switch>...]` (A off, B on), or the same and `:<a>/<b>` with
/// `0/1`, `0/0` or `1/1`.
pub fn parse(text: &str) -> Result<Plan, String> {
    let (names, values) = text.trim().split_once(':').unwrap_or((text.trim(), "0/1"));
    let mut switches = Set::default();
    for asked in names.split('+').map(str::trim) {
        let Some(&(switch, _)) = SWITCHES.iter().find(|(_, name)| *name == asked) else {
            let all: Vec<&str> = SWITCHES.iter().map(|(_, name)| *name).collect();
            return Err(format!("{asked:?} nao pode ser alternada ao vivo (so {})", all.join(", ")));
        };
        if switches.has(switch) {
            return Err(format!("{asked:?} esta duas vezes no mesmo grupo"));
        }
        switches = switches.with(switch);
    }
    if switches.iter().filter(|s| TWINS.contains(s)).count() > 1 {
        return Err("um bind so pode ter um gemeo: uma LARP_SHADER_TWIN por grupo".to_owned());
    }
    let values = match values.trim() {
        "0/1" => [false, true],
        "0/0" => [false, false],
        "1/1" => [true, true],
        other => return Err(format!("{other:?} nao e um par de valores (0/1; 0/0 ou 1/1 na prova A/A)")),
    };
    Ok(Plan { switches, values })
}

/// The scene id that stands for every scene without a plan of its own.
pub const ANY_SCENE: &str = "*";

/// What `LARP_BENCH_ALTERNA` asks for: one plan ([`parse`]) for every scene,
/// or `<scene id>=<plan>` for each, with commas between. An id given again
/// has its plans in turn, one a visit ([`plan_of`]); [`ANY_SCENE`] is every
/// scene not named.
pub fn parse_scenes(text: &str) -> Result<Vec<(String, Plan)>, String> {
    if !text.contains('=') {
        return Ok(vec![(ANY_SCENE.to_owned(), parse(text)?)]);
    }
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (scene, plan) = part.split_once('=').ok_or_else(|| format!("{part:?} nao diz a cena (cena=chaves)"))?;
            let scene = scene.trim();
            if scene.is_empty() {
                return Err(format!("{part:?} nao diz a cena (cena=chaves)"));
            }
            Ok((scene.to_owned(), parse(plan)?))
        })
        .collect()
}

/// The plan of the scene `id` at its visit number `visit` (from 0): the
/// `visit`th given for it, the last where it has fewer; else the one for
/// every scene; none: the scene alternates nothing.
pub fn plan_of(scenes: &[(String, Plan)], id: &str, visit: usize) -> Option<Plan> {
    let own: Vec<Plan> = scenes.iter().filter(|(scene, _)| scene == id).map(|&(_, plan)| plan).collect();
    if let Some(last) = own.last() {
        return Some(*own.get(visit).unwrap_or(last));
    }
    scenes.iter().find(|(scene, _)| scene == ANY_SCENE).map(|&(_, plan)| plan)
}

/// Every switch some scene of `scenes` turns.
pub fn all_of(scenes: &[(String, Plan)]) -> Set {
    Set(scenes.iter().fold(0, |all, (_, plan)| all | plan.switches.0))
}

/// Why this opening cannot alternate `switches`, if it cannot: what it was
/// given would be off on both sides because of one of them, and the side said
/// to be without that one would not be what it is taken for.
pub fn cannot(switches: Set) -> Option<String> {
    cannot_with(switches, larp_core::switch::on("LARP_FEED_AHEAD_RECORD"))
}

/// [`cannot`], `recorded`: `LARP_FEED_AHEAD_RECORD` is asked for. It gives way
/// to `LARP_FEED_SCATTER` from the start of the run (`crate::heapfeed`), where
/// that is only alternated too: both do away with the same recording.
fn cannot_with(switches: Set, recorded: bool) -> Option<String> {
    (recorded && switches.has(Switch::FeedScatter)).then(|| {
        "LARP_FEED_SCATTER nao pode ser alternada com LARP_FEED_AHEAD_RECORD pedida: a gravacao adiantada ficaria \
         desligada nos dois lados e o ganho dela iria para o passe; compare as duas em aberturas separadas"
            .to_owned()
    })
}

/// The switches a route of this opening may alternate: read once from
/// `LARP_BENCH_ALTERNA`, none without a route, in the player's benchmark, or
/// where the text cannot be read (the runner says why and ends).
fn listed_now() -> Set {
    static LISTED: OnceLock<Set> = OnceLock::new();
    *LISTED.get_or_init(|| {
        let set = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        if set("LARP_BENCH_ROUTE").is_none() || crate::bench::product() {
            return Set::default();
        }
        set("LARP_BENCH_ALTERNA").and_then(|text| parse_scenes(&text).ok()).map_or(Set::default(), |scenes| all_of(&scenes))
    })
}

/// Whether a scene of this opening may turn `switch`: what its on side needs
/// (a thread of ours, a table made with a pipeline) is then made from the
/// start.
pub fn listed(switch: Switch) -> bool {
    listed_now().has(switch)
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
pub fn order(pace: Pace, seed: u64, scene: u32, seconds: f64) -> String {
    let blocks = (seconds * 1e6 / pace.block_us as f64).floor() as u32;
    let mut s = String::new();
    for b in 0..blocks {
        if b > 0 && b % GROUP == 0 {
            s.push(' ');
        }
        s.push(if side_of(seed, scene, b) == 0 { 'A' } else { 'B' });
    }
    s
}

/// A word a switch, on lines of memory of their own: read at every use, and
/// written once a block.
#[repr(align(64))]
struct Words([AtomicU32; MOST]);

/// What each switch is held at: 0 not held (the environment's), else the
/// block it is held in (from 1) over its value in the low bit ([`word_of`]).
static HELD: Words = Words([const { AtomicU32::new(0) }; MOST]);
/// What each switch's reader was last given while it was held.
static ASKED: Words = Words([const { AtomicU32::new(0) }; MOST]);

fn word_of(block: u32, value: bool) -> u32 {
    (block + 1) << 1 | u32::from(value)
}

static ARMED: AtomicBool = AtomicBool::new(false);
/// The plan armed: its switches ([`Set`]'s bits) and its two values.
static SWITCHES_ARMED: AtomicU32 = AtomicU32::new(0);
static VALUES: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
static SEED: AtomicU64 = AtomicU64::new(0);
/// The [`Pace`] armed.
static BLOCK_US: AtomicU64 = AtomicU64::new(Pace::USUAL.block_us);
static SETTLE_US: AtomicU64 = AtomicU64::new(Pace::USUAL.settle_us);
static SCENE: AtomicU32 = AtomicU32::new(0);
static BEGIN_US: AtomicU64 = AtomicU64::new(0);
/// The block in force, from 1 (0: nothing is alternated now), and when it
/// began.
static BLOCK: AtomicU32 = AtomicU32::new(0);
static TURNED_US: AtomicU64 = AtomicU64::new(0);
static LAST_READS: AtomicU64 = AtomicU64::new(0);

/// Whether `switch` is held on or off now; `None`: as the environment says.
/// One relaxed load where nothing is alternated.
#[inline]
pub fn held(switch: Switch) -> Option<bool> {
    let word = HELD.0[switch as usize].load(Relaxed);
    if word == 0 {
        return None;
    }
    let asked = &ASKED.0[switch as usize];
    // (Written once a block: the line stays shared between the threads that ask.)
    if asked.load(Relaxed) != word {
        asked.store(word, Relaxed);
    }
    Some(word & 1 != 0)
}

/// What [`wanted`] was told of the environment, by switch, for [`now`].
static SAID: [OnceLock<bool>; SWITCHES.len()] = [const { OnceLock::new() }; SWITCHES.len()];

/// `switch` now, for a reader whose thread or table is there on both sides:
/// held, else as that reader told [`wanted`], which it asks first.
#[inline]
pub(crate) fn now(switch: Switch) -> bool {
    held(switch).unwrap_or_else(|| SAID[switch as usize].get().is_some_and(|&said| said))
}

/// Words that code which cannot ask [`held`] reads by itself, by switch, each
/// with what it says where nothing is alternated ([`follow`]).
static FOLLOWERS: [OnceLock<(&'static AtomicU32, bool)>; SWITCHES.len()] = [const { OnceLock::new() }; SWITCHES.len()];

/// From now on `word` says whether `switch` is on (1) or off (0): `said`, and
/// inside a scene that turns it what the block says. For a routine of ours in
/// the title's own code, where nothing can be called. A switch with a word is
/// taken for asked for in each block ([`Mark::seen`]): whoever gives the word
/// has put its reader in place.
pub fn follow(switch: Switch, word: &'static AtomicU32, said: bool) {
    word.store(u32::from(said), Relaxed);
    let _ = FOLLOWERS[switch as usize].set((word, said));
}

/// Whether what `switch`'s on side needs is to be made: the environment turns
/// it on (`said`: by the reader's own reading, which knows what holds without
/// a word), or a route of this opening may ([`listed`]).
pub(crate) fn wanted(switch: Switch, said: bool) -> bool {
    let _ = SAID[switch as usize].set(said);
    said || listed(switch)
}

/// The block in force now, from 1; 0 where nothing is alternated. For what is
/// made under one side and measured later (`crate::bench::Work`).
#[inline]
pub(crate) fn block_now() -> u32 {
    BLOCK.load(Relaxed)
}

/// The scenes begun from now on alternate `plan` (`None`: nothing) in blocks
/// of `pace`, their order drawn from `seed` (the runner, before each scene).
pub fn arm(pace: Pace, seed: u64, plan: Option<Plan>) {
    ARMED.store(false, Relaxed);
    let Some(plan) = plan else { return };
    SEED.store(seed, Relaxed);
    BLOCK_US.store(pace.block_us, Relaxed);
    SETTLE_US.store(pace.settle_us, Relaxed);
    SWITCHES_ARMED.store(plan.switches.0, Relaxed);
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
    let _ = crate::pipeline::twin::binds_taken();
    turn(0, t_us);
}

/// The scene ended: every switch is the environment's again.
pub(crate) fn end() {
    for word in &HELD.0 {
        word.store(0, Relaxed);
    }
    for (word, said) in FOLLOWERS.iter().filter_map(OnceLock::get) {
        word.store(u32::from(*said), Relaxed);
    }
    BLOCK.store(0, Relaxed);
}

/// Block `block` (from 0) begins.
fn turn(block: u32, t_us: u64) {
    BLOCK.store(block + 1, Relaxed);
    TURNED_US.store(t_us, Relaxed);
    let value = VALUES[usize::from(side_of(SEED.load(Relaxed), SCENE.load(Relaxed), block))].load(Relaxed);
    for switch in Set(SWITCHES_ARMED.load(Relaxed)).iter() {
        HELD.0[switch as usize].store(word_of(block, value), Relaxed);
        if let Some((word, _)) = FOLLOWERS[switch as usize].get() {
            word.store(u32::from(value), Relaxed);
            let _ = held(switch);
        }
    }
}

/// A frame of the scene was presented at `t_us`, `interval_us` after the one
/// before: what it ran under; the switches turn here if their block is over, so
/// a frame's whole interval is under one side.
pub(crate) fn frame(t_us: u64, interval_us: u32) -> Mark {
    let Some(block) = BLOCK.load(Relaxed).checked_sub(1) else {
        return Mark::default();
    };
    let side = side_of(SEED.load(Relaxed), SCENE.load(Relaxed), block);
    let value = VALUES[usize::from(side)].load(Relaxed);
    let reads = crate::safecopy::build_reads();
    let given = word_of(block, value);
    let seen = Set(SWITCHES_ARMED.load(Relaxed)).iter().filter(|&s| ASKED.0[s as usize].load(Relaxed) == given).count();
    let mark = Mark {
        block: block + 1,
        side,
        value,
        settling: t_us.saturating_sub(u64::from(interval_us)) < TURNED_US.load(Relaxed) + SETTLE_US.load(Relaxed),
        reads: reads.saturating_sub(LAST_READS.swap(reads, Relaxed)).min(u64::from(u32::MAX)) as u32,
        seen: seen as u8,
        twins: crate::pipeline::twin::binds_taken(),
    };
    let now = (t_us.saturating_sub(BEGIN_US.load(Relaxed)) / BLOCK_US.load(Relaxed).max(1)).min(u64::from(u32::MAX >> 2)) as u32;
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

    const READS: Switch = Switch::BuildReadsDirect;
    const PACE: Pace = Pace::USUAL;
    const BLOCK_US: u64 = PACE.block_us;
    const SETTLE_US: u64 = PACE.settle_us;

    fn reads(values: [bool; 2]) -> Plan {
        Plan { switches: Set::of(READS), values }
    }

    #[test]
    fn every_switch_is_at_its_place_and_named_once() {
        for (at, &(switch, text)) in SWITCHES.iter().enumerate() {
            assert_eq!(switch as usize, at);
            assert_eq!(name(switch), text);
            assert!(text.starts_with("LARP_") && !text.contains(['+', ':', '=', ',', ';', ' ']), "{text}");
            assert_eq!(SWITCHES.iter().filter(|(_, other)| *other == text).count(), 1, "{text}");
        }
    }

    #[test]
    fn only_listed_switches_and_a_known_pair_are_taken() {
        assert_eq!(parse(" LARP_BUILD_READS_DIRECT "), Ok(reads([false, true])));
        assert_eq!(parse("LARP_BUILD_READS_DIRECT:0/0").unwrap().values, [false, false]);
        assert_eq!(parse("LARP_BUILD_READS_DIRECT:1/1").unwrap().values, [true, true]);
        for wrong in [
            "",
            "1",
            "LARP_D16",
            "LARP_BUILD_READS_DIRECT:1/0",
            "LARP_BUILD_READS_DIRECT:",
            "larp_build_reads_direct",
            "LARP_BUILD_READS_DIRECT+",
            "LARP_BUILD_READS_DIRECT+LARP_BUILD_READS_DIRECT",
        ] {
            assert!(parse(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_pace_is_read_in_ms_and_within_bounds() {
        assert_eq!(Pace::parse("2500/500"), Ok(Pace::USUAL));
        assert_eq!(Pace::parse(" 750 / 250 "), Ok(Pace { block_us: 750_000, settle_us: 250_000 }));
        for wrong in ["", "750", "750/", "/250", "499/100", "10001/500", "1000/99", "1000/501", "1000/-1", "1.5/0.5", "1000/200/3"] {
            assert!(Pace::parse(wrong).is_err(), "{wrong:?}");
        }
    }

    /// Switches given together are one plan, said back in one order; of the
    /// twins one at most.
    #[test]
    fn a_group_is_turned_together() {
        let some: Vec<(Switch, &str)> = SWITCHES.iter().copied().filter(|(s, _)| !TWINS[1..].contains(s)).collect();
        let all: Vec<&str> = some.iter().rev().map(|(_, name)| *name).collect();
        let plan = parse(&format!("{} : 0/1", all.join(" + "))).unwrap();
        assert_eq!(plan.switches.len() as usize, some.len());
        assert!(some.iter().all(|&(s, _)| plan.switches.has(s)));
        assert_eq!(parse(&plan.text()), Ok(plan));
        assert_eq!(plan.switches.iter().count(), some.len());
        assert!(!plan.switches.is_empty() && Set::default().is_empty());
        assert_eq!(reads([false, false]).text(), "LARP_BUILD_READS_DIRECT:0/0");
        assert!(parse("LARP_SHADER_TWIN_2:0/0").unwrap().twins());
        assert!(parse("LARP_SHADER_TWIN_2+LARP_BORROW_COPIES").unwrap().twins());
        assert!(!parse("LARP_BORROW_COPIES").unwrap().twins());
        assert!(parse("LARP_SHADER_TWIN+LARP_SHADER_TWIN_2").is_err());
    }

    /// Each scene has its own plan, a scene visited again the next one given
    /// for it, and any other the one for every scene, if there is one.
    #[test]
    fn each_scene_has_its_plan() {
        let (on, same) = (reads([false, true]), reads([false, false]));
        let one = parse_scenes("LARP_BUILD_READS_DIRECT").unwrap();
        assert_eq!(plan_of(&one, "whatever", 3), Some(on));
        let text = "varanda = LARP_BUILD_READS_DIRECT , varanda=LARP_BUILD_READS_DIRECT:0/0, deque=LARP_BUILD_READS_DIRECT:1/1,";
        let some = parse_scenes(text).unwrap();
        assert_eq!([0, 1, 2].map(|visit| plan_of(&some, "varanda", visit)), [Some(on), Some(same), Some(same)]);
        assert_eq!(plan_of(&some, "deque", 0), Some(reads([true, true])));
        assert_eq!(plan_of(&some, "posto", 0), None);
        let rest = parse_scenes("deque=LARP_BUILD_READS_DIRECT:0/0,*=LARP_BUILD_READS_DIRECT").unwrap();
        assert_eq!((plan_of(&rest, "posto", 0), plan_of(&rest, "deque", 9)), (Some(on), Some(same)));
        assert_eq!(all_of(&some), Set::of(READS));
        assert_eq!(all_of(&[]), Set::default());
        for wrong in ["varanda=", "=LARP_BUILD_READS_DIRECT", "varanda=LARP_BUILD_READS_DIRECT,LARP_BUILD_READS_DIRECT", ""] {
            assert!(parse_scenes(wrong).is_err(), "{wrong:?}");
        }
    }

    /// The recording ahead gives way to the scatter for a whole run: a side
    /// said to have the one and not the other would have neither.
    #[test]
    fn the_scatter_is_not_alternated_against_the_recording_ahead() {
        let of = |text| all_of(&parse_scenes(text).unwrap());
        for text in ["LARP_FEED_SCATTER", "deque=LARP_FEED_NO_ZERO,varanda=LARP_FEED_AHEAD+LARP_FEED_SCATTER:0/0"] {
            assert!(cannot_with(of(text), true).is_some_and(|why| why.contains("LARP_FEED_AHEAD_RECORD")), "{text}");
            assert_eq!(cannot_with(of(text), false), None, "{text}");
        }
        assert_eq!(cannot_with(of("LARP_FEED_AHEAD"), true), None);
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
        assert_eq!(order(PACE, 5, 1, 120.0), order(PACE, 5, 1, 120.0));
        assert_ne!(order(PACE, 5, 1, 120.0), order(PACE, 6, 1, 120.0));
        assert_ne!(order(PACE, 5, 1, 120.0), order(PACE, 5, 2, 120.0));
        assert_eq!(order(PACE, 5, 1, 120.0).split(' ').count(), 12);
        assert_eq!(order(PACE, 5, 1, 12.4).replace(' ', "").len(), 4);
        // (Shorter blocks: the same draw, a group in less time.)
        let short = Pace::parse("1000/300").unwrap();
        assert_eq!(order(short, 5, 1, 48.0), order(PACE, 5, 1, 120.0));
        // (The reader of our measures draws the same order from the seed written down.)
        assert_eq!(order(PACE, 42, 1, 120.0), "BAAB BAAB BAAB BAAB BAAB ABBA BAAB ABBA ABBA BAAB BAAB BAAB");
        assert_eq!(order(PACE, 42, 2, 40.0), "ABBA BAAB BAAB ABBA");
    }

    #[test]
    fn a_frame_says_the_side_its_whole_interval_ran_under() {
        let _one = ONE_SCENE.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(frame(1, 1), Mark::default());
        assert_eq!((held(READS), block_now()), (None, 0));
        arm(PACE, 11, Some(reads([false, true])));
        let t0 = 1_000_000u64;
        begin(3, t0);
        let side = |b| side_of(11, 3, b);
        assert_eq!((held(READS), block_now()), (Some(side(0) == 1), 1));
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
        assert_eq!((held(READS), block_now()), (None, 0));
        // Shorter blocks turn sooner, and settle sooner.
        arm(Pace::parse("600/200").unwrap(), 11, Some(reads([false, true])));
        begin(3, t0);
        let short: Vec<Mark> = (1..=48).map(|n| frame(t0 + n * 25_000, 25_000)).collect();
        assert_eq!(short.iter().filter(|m| m.block == 1).count(), 24);
        assert_eq!(short.iter().filter(|m| m.block == 2 && m.settling).count(), 8);
        end();
        arm(PACE, 11, None);
        begin(3, t0);
        assert_eq!((held(READS), block_now()), (None, 0));
    }

    /// The proof a side was really taken: a switch nobody asked for in a block
    /// is not said seen in it, and one asked for before the block turned is
    /// not either.
    #[test]
    fn a_switch_is_seen_in_the_block_it_was_asked_in() {
        let _one = ONE_SCENE.lock().unwrap_or_else(|e| e.into_inner());
        arm(PACE, 11, Some(reads([false, true])));
        // (No other reader of it runs in these tests but `safecopy`'s, whose own tests hold nothing.)
        ASKED.0[READS as usize].store(0, Relaxed);
        begin(3, 1);
        let given = |block| word_of(block, side_of(11, 3, block) == 1);
        assert_eq!(HELD.0[READS as usize].load(Relaxed), given(0));
        let value = held(READS);
        assert_eq!(ASKED.0[READS as usize].load(Relaxed), given(0));
        assert_eq!(value, Some(side_of(11, 3, 0) == 1));
        assert_eq!(frame(25_000, 25_000).seen, 1);
        // The block turns at this present: what was asked before it is of the block before.
        assert_eq!(frame(BLOCK_US + 25_000, 25_000).seen, 1);
        assert_eq!(HELD.0[READS as usize].load(Relaxed), given(1));
        assert_ne!(given(0), given(1));
        end();
        arm(PACE, 11, None);
    }

    /// Code that cannot ask reads a word that says what the block does, and
    /// outside a scene what it was given with.
    #[test]
    fn a_word_follows_its_switch() {
        static WORD: AtomicU32 = AtomicU32::new(9);
        let _one = ONE_SCENE.lock().unwrap_or_else(|e| e.into_inner());
        let switch = Switch::RtListPrefetch;
        follow(switch, &WORD, true);
        assert_eq!(WORD.load(Relaxed), 1);
        arm(PACE, 11, Some(Plan { switches: Set::of(switch), values: [false, true] }));
        begin(3, 1);
        assert_eq!(WORD.load(Relaxed), u32::from(side_of(11, 3, 0)));
        // (Taken for asked for: its reader is in the title's code.)
        assert_eq!(frame(BLOCK_US + 25_000, 25_000).seen, 1);
        assert_ne!(side_of(11, 3, 0), side_of(11, 3, 1));
        assert_eq!(WORD.load(Relaxed), u32::from(side_of(11, 3, 1)));
        end();
        assert_eq!(WORD.load(Relaxed), 1);
        arm(PACE, 11, None);
    }

    /// A word names its block and its value, and is never the one that says
    /// not held.
    #[test]
    fn a_word_is_of_one_block_and_value() {
        let mut words = std::collections::HashSet::new();
        for block in 0..100 {
            for value in [false, true] {
                let word = word_of(block, value);
                assert!(word != 0 && words.insert(word));
                assert_eq!(word & 1 != 0, value);
            }
        }
    }
}
