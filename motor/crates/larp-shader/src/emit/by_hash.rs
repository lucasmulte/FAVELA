//! Rules for single programs, keyed by hash: what the general forms cannot give a program, and
//! what in its console code justifies the exception. The title is never updated, so a program's
//! code never changes and a rule here is for good. A rule belongs here when only that program
//! needs it; what many programs need is a rule of the translation itself.
//!
//! Three kinds of rule, each with the key available where it is consulted:
//!
//! - Replaced code ([`CODE`]): a stretch of the program's GFX10 code is swapped for other
//!   GFX10 code before the program is decoded (a program may have several such stretches),
//!   on a host of 32-lane waves or on every host as the rule says ([`replace_code`],
//!   consulted from [`crate::native::NativeProgram::patched_code`], which every translation
//!   path builds its IR from). What follows – IR, structurisation, lowering – then treats the
//!   program like any other. The key is the length and FNV-1a of the code, the only bytes
//!   that path holds.
//! - Lowering rules ([`Rules`], [`TABLE`]): what the lowering does differently for the
//!   program ([`rules`], entered in `emit` for every form tried). The key is the first 8
//!   bytes of the BLAKE3 hash of the container's `DXIL` part (the console code and its stage
//!   data): the 16 hex digits whose first 8 the `translate` tool prints as `~code` beside a
//!   container's `#hash`.
//!
//! - Rules by the program's own hash ([`Rule`], [`WHOLE`], [`IDLE_LDS_READS`], and the
//!   lowering lists [`ALIKE`], [`HALF_WAVE_LDS`], [`BATCHED_LANE_READS`], [`COUNTED_VIEWS`],
//!   [`CHOSEN_SAMPLERS`], [`OWN_BARRIERS`], [`ORDERED_VIEWS`], [`EXCHANGED_ADDS`],
//!   [`STRIPPED_GONE`]): a
//!   form chosen for the program in `emit`, or a lowering detail ([`rule`], [`idle_lds_reads`],
//!   [`lowering`], [`stripped_gone`]: the lists' analyses are general, the lists say for which
//!   programs they are on). The key is the hash a program is known by ([`hash`]): the first 16 hex digits of the BLAKE3 of
//!   its container, which the saved shaders, the logs and the crash reports name it with.
//!
//! Containers that differ only around the code share either of the first two keys, so such a
//! rule holds for each of them; a rule of the third kind is for the one container.

use crate::dxbc::{Container, FourCC};
use crate::ir::Reg;

/// A stretch of one program's code replaced by other code.
pub(crate) struct Code {
    /// The key: the length in bytes and the FNV-1a (64-bit) of the program's GFX10 code as
    /// stored, which is what is replaced. (Containers that differ only around the code share a
    /// rule.)
    pub len: usize,
    pub fnv: u64,
    /// The bytes replaced, `from..to`: `words`, then `s_nop` up to `to`.
    pub from: usize,
    pub to: usize,
    pub words: &'static [u32],
    /// Whether the rule holds on every host, or only on one of 32-lane waves (code that has
    /// no form there; a host with the console's waves runs the title's code as it is).
    pub every_host: bool,
}

/// The table.
pub(crate) const CODE: &[Code] = include!("by_hash/code.rs");

/// The replacement of CS_DefragHeap_ComputeRelocations' scan (0xcc..0x5dc), for the two builds
/// of the program in [`CODE`]: see the comment of the first.
const DEFRAG_SCAN: &[u32] = include!("by_hash/defrag_scan.rs");

/// `LARP_FOG_TILE_BOUNDS` (on unless `=0`).
const FOG_TILE_BOUNDS: &[Code] = include!("by_hash/fog_tile_bounds.rs");
const FOG_TILE_GUARD: &[u32] = include!("by_hash/fog_tile_guard.rs");

pub(super) fn fog_tile_bounds() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_FOG_TILE_BOUNDS").is_none_or(|v| v != "0"))
}

/// `LARP_WATER_RESOLVE` (on unless `=0`): the water reflections' temporal resolve at full
/// resolution (skuza-oss/vodka #533, Nerr/larp-nerr f73e22b). Data in `by_hash/water_resolve.rs`.
const WATER_RESOLVE: &[Code] = include!("by_hash/water_resolve.rs");

pub(super) fn water_resolve() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_WATER_RESOLVE").is_none_or(|v| v != "0"))
}

/// Programs whose `v_mad_f32`/`v_mac_f32` also stay unfused with `LARP_FMA_SPLIT`.
const TILED_SHADOWS: &[u64] = &[
    0xab5455fc6abb804f, 0x31d703207b51549a, 0x1d44a723bdebbf27, 0x65de113e23fa4fdd,
    0x466ec41d3f9d24c0, 0x56f3bf2d9388e5a7, 0x240cb516c1af0bc3, 0xb4b0427232707598,
    0xabd7a22106898c66, 0xd7db57731ada919b, 0x804b342cb4b9d1e9,
];

pub(super) fn tiled_shadow() -> bool {
    TILED_SHADOWS.contains(&current_hash())
}

const S_NOP: u32 = 0xBF80_0000;

/// The rules of [`CODE`] for a program's GFX10 code as stored, on this host, in the table's
/// order: a program may have several, each a stretch of its own.
fn code_rules(code: &[u8]) -> impl Iterator<Item = &'static Code> {
    let (len, fnv) = (code.len(), code_key(code));
    CODE.iter()
        .chain(FOG_TILE_BOUNDS.iter().filter(|_| fog_tile_bounds()))
        .chain(WATER_RESOLVE.iter().filter(|_| water_resolve()))
        .filter(|r| r.every_host || super::host_uses_wave32())
        .filter(move |r| r.len == len && r.fnv == fnv)
}

/// `code` (a program's GFX10 code as stored) with what [`CODE`] replaces in that program on
/// this host.
pub(crate) fn replace_code(code: &mut [u8]) {
    let rules: Vec<&Code> = code_rules(code).collect();
    for rule in rules {
        let words = rule.words.iter().copied().chain(std::iter::repeat(S_NOP));
        for (at, word) in (rule.from..rule.to).step_by(4).zip(words) {
            code[at..at + 4].copy_from_slice(&word.to_le_bytes());
        }
    }
}

/// The FNV-1a (64-bit) of a program's code as stored: with the code's length, the key of a
/// [`Code`] rule.
pub fn code_key(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// What is overridden for one program. The default overrides nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Rules {
    /// `ds_swizzle_b32` gives 0 for a source lane outside EXEC, as the ISA has it (the
    /// instruction reads `thread_valid[j] ? data[j] : 0`), where every lane of the wave walks
    /// the code and EXEC is each lane's guard. Without the rule a swizzle reads whatever the
    /// source lane's register holds.
    pub swizzle_exec: bool,
    /// Registers whose values coming into a join over one of its edges the console never
    /// reads ([`Unread`]): the lowering takes those edges for dead (`Lower::live_edges`), so a
    /// value without a host form there stops nothing. The entry's comment says why no lane
    /// that comes that way reads them.
    pub unread: &'static [Unread],
}

/// Registers no lane carries to a read over one edge into a join: the join's and the
/// predecessor's block, each by the offset of its first instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unread {
    pub join: usize,
    pub from: usize,
    pub regs: &'static [Reg],
}

/// (code hash, the saved container and the program's name, what is overridden).
const TABLE: &[(u64, &str, Rules)] = include!("by_hash/rules.rs");

/// The key of the program in `c`: see the module notes. None without a `DXIL` part.
fn key(c: &Container) -> Option<u64> {
    let code = c.part(FourCC::DXIL)?.data;
    let hash = blake3::hash(code);
    let mut first = [0u8; 8];
    first.copy_from_slice(&hash.as_bytes()[..8]);
    Some(u64::from_be_bytes(first))
}

/// The rules of the program in `c`.
pub(super) fn rules(c: &Container) -> Rules {
    let Some(key) = key(c) else {
        return Rules::default();
    };
    let Some(row) = TABLE.iter().find(|row| row.0 == key) else {
        return Rules::default();
    };
    row.2
}

thread_local! {
    /// The rules of the program being emitted on this thread ([`enter`]).
    static CURRENT: std::cell::Cell<Rules> =
        const { std::cell::Cell::new(Rules { swizzle_exec: false, unread: &[] }) };
}

/// Restores the rules that held before [`enter`] when dropped.
pub(super) struct Entered(Rules);

impl Drop for Entered {
    fn drop(&mut self) {
        CURRENT.set(self.0);
    }
}

/// Makes `rules` the current ones on this thread until the result is dropped: the lowering
/// reads them ([`current`]) for every form of the program it tries.
pub(super) fn enter(rules: Rules) -> Entered {
    Entered(CURRENT.replace(rules))
}

/// The rules of the program being emitted on this thread; none outside [`enter`].
pub(super) fn current() -> Rules {
    CURRENT.get()
}

thread_local! {
    /// The hash of the program being emitted on this thread ([`enter_hash`]).
    static HASH: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Restores the hash that held before [`enter_hash`] when dropped.
pub(super) struct EnteredHash(u64);

impl Drop for EnteredHash {
    fn drop(&mut self) {
        HASH.set(self.0);
    }
}

/// Makes `hash` ([`hash`]) the current program's on this thread until the result is dropped.
pub(super) fn enter_hash(hash: u64) -> EnteredHash {
    EnteredHash(HASH.replace(hash))
}

/// The hash of the program being emitted on this thread; 0 outside [`enter_hash`].
pub(super) fn current_hash() -> u64 {
    HASH.get()
}

/// What is done differently for a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    /// A console wave64 compute program whose thread group is one console wave, on a host of
    /// 32-lane waves: the program as it is, with the per-lane branches around its cross-lane
    /// code taken by the whole console wave (`widen` in the parent module) and the two host
    /// waves exchanging through group memory – before the forms that leave skips out and
    /// before any approximate form. For a program whose wave is its unit of work (a tile, a probe):
    /// each half-wave on its own would compute half-tile results.
    WaveWide,
    /// A console wave64 compute program on a host of 32-lane waves: before any other form
    /// for such a host, the program as the console runs it with every thread carrying two
    /// console lanes (`lane_pairs` in the parent module). A host wave then is a whole console
    /// wave and gives the wave-wide values itself: no group barrier, no group memory but the
    /// dword the host waves count themselves with. The entry's comment names the wave-wide
    /// values and why each half-wave's own would be wrong.
    LanePairs,
    /// A console wave64 compute program whose thread group is one console wave, on a host of
    /// 32-lane waves: before any approximate form, the program as the console runs it. The
    /// per-lane branches around its wave-wide values are taken by the whole console wave
    /// (`widen` in the parent module, on the program with every skip left in), and the two
    /// host waves exchange those values through group memory. The entry's comment names the
    /// wave-wide values and why each half-wave's own would be wrong.
    ///
    /// Unlike [`Rule::WaveWide`] it is tried after the exact forms, with the resources
    /// (waterfall proofs) tracked on the per-lane form of the program and with the lowering's
    /// rules for console branches (`lower::with_console_branches`: lane loops kept whole in
    /// their regions, values made of scalars read without an exchange).
    ConsoleBranches,
    /// FAVELA (`LARP_DECAL_CB`, [`decal_cb`]): the form of [`Rule::ConsoleBranches`], tried
    /// before the forms that leave early-outs or skips out instead of after them. Those forms
    /// translate the programs of [`DECAL_CB`] too, but with two group barriers at every
    /// exchange inside the per-tile loop and around each descriptor waterfall; the console's
    /// own branches keep the exchanges where the whole console wave already is. Where this
    /// form is refused the program goes on as without the rule.
    ConsoleBranchesFirst,
    /// A console wave64 compute program whose thread group is one console wave, on a host of
    /// 32-lane waves: the program as it is, with the per-lane branches around its cross-lane
    /// code taken by the whole console wave (`widen` in the parent module) and the two host
    /// waves exchanging through group memory – before the forms that leave skips out and
    /// before any approximate form – and its first-lane reads of values made of scalars alone
    /// given as what each thread's scalars make (`lower::with_made`, `made`), with no
    /// exchange. For a program whose wave is its unit of work: each half-wave on its own would
    /// compute half-wave results.
    ///
    /// Not `emit`'s own wave-wide form, which starts from the program with its skips left
    /// out: there a wave with no lane in EXEC walks into loops the console never enters with
    /// EXEC empty, and a loop left by a VCC test (`s_cbranch_vccz` back while no lane's compare
    /// holds) never ends, since no lane's compare can hold. It runs to the iteration limit
    /// with every group barrier inside it, which is what stood on the card in four runs
    /// (`ptfx_CS_lightAtlas_Sprite`, 0x3898..0x612c, entered with the skip at 0x377c gone).
    WaveWideMade,
    /// A console wave64 compute program on a host of 32-lane waves whose only wave-wide values
    /// are the allocation idiom's (`lower::wave_local` proves it, or the rule does nothing):
    /// before any other form, each host wave as a wave of its own (`lower::with_local_waves`).
    /// Each host wave counts its own lanes and reserves its own slots with its own atomic add:
    /// no group barrier and no group memory but the dword the host waves count themselves with.
    /// For a program whose first form translates, with the two host waves exchanging lane masks
    /// and the reservation's base through group memory, and loses one host wave's slots on a
    /// host: the entry's comment says what was seen.
    LocalWaves,
}

impl Rule {
    /// Whether the rule asks for the console's own branches ([`Rule::ConsoleBranches`], at
    /// either place among the forms).
    pub(super) fn console_branches(self) -> bool {
        matches!(self, Rule::ConsoleBranches | Rule::ConsoleBranchesFirst)
    }
}

const WHOLE: &[(u64, Rule)] = include!("by_hash/whole.rs");

/// The DefragHeap programs: [`Rule::LanePairs`] too, from a list of their own.
const DEFRAG_PAIRS: &[u64] = include!("by_hash/defrag.rs");

/// Programs whose LDS reads stay inside the group's memory in the lanes outside EXEC
/// (`lower::with_idle_lds_reads`). Each of them runs on a host of 32-lane waves in a form that
/// leaves skips or early-outs out, so that every lane walks to the group barriers its LDS
/// accesses need; the lanes the console keeps out of a region then stand at its `ds_read`s
/// with whatever their address registers last held (the places of each program with its
/// entries).
// The same holds for every program that reads LDS under a guard; the rule is by hash only so
// that the other programs' translations stay as they are.
const IDLE_LDS_READS: &[u64] = include!("by_hash/idle_lds_reads.rs");

/// Whether the program in `c` is one of [`IDLE_LDS_READS`].
pub(super) fn idle_lds_reads(c: &Container) -> bool {
    idle_lds_reads_of(hash(c))
}

fn idle_lds_reads_of(h: u64) -> bool {
    IDLE_LDS_READS.contains(&h)
}

/// Programs that are one console wave per group and keep wave-uniform data in VGPRs: the
/// lowering asks [`super::alike`] what every lane of the console wave holds alike and which
/// blocks the wave reaches together, instead of the plainer `lower::lane_uniform` and
/// `lower::all_lane_blocks`. A first-lane read of a value alike in every lane is then the
/// lane's own value (no exchange), and a branch on such values is one the wave takes
/// together (the two host waves can meet behind it).
const ALIKE: &[u64] = include!("by_hash/alike.rs");

/// Programs whose LDS is read and written in one lane-branch region that only lanes of one
/// half of the console wave enter (`lower::lds_meetings` with the lane's number): one host wave
/// holds all of them, and the halves meet before and after the region.
const HALF_WAVE_LDS: &[u64] = include!("by_hash/half_wave_lds.rs");

/// Programs whose lane reads (`v_readlane_b32` at a lane of the other host wave, in a block
/// every lane runs) that stand together in one block share their two group barriers, one LDS
/// dword each (`Lower::lane_reads`).
const BATCHED_LANE_READS: &[u64] = include!("by_hash/batched_lane_reads.rs");

/// Programs that load a 4-dword buffer view from their table only to read its record count
/// (dword 2) as a number, and use the view for nothing else (`Lower::descriptor_data`): the
/// count is the host view's size over the stride of the program's used-resource entry, as for
/// a view an instruction uses.
const COUNTED_VIEWS: &[u64] = include!("by_hash/counted_views.rs");

/// Programs whose immediate sampler is one of two constants by the branch the wave took
/// (`Lower::chosen_samplers`): each constant gets a static sampler of its own, the sample is made
/// with each at the same place and coordinates, and each channel is taken from the sample of the
/// edge the wave came into the join by. The host has no sampler handle that control flow picks
/// (neither a phi nor a select of handles), so the program does not translate otherwise. What
/// the console code does, and the places of each program: with the entries.
const CHOSEN_SAMPLERS: &[u64] = include!("by_hash/chosen_samplers.rs");

/// Programs of several console waves per group, on a host of 32-lane waves, whose LDS needs no
/// barrier beyond the console's own when each host wave runs as a wave of its own (local waves,
/// `lower::with_local_waves`): between two of the console's `s_barrier`s, every LDS dword that
/// one lane writes and another lane reads is touched only by atomics, or by one lane alone. The
/// two host waves of a console wave then keep every order the program relies on without the
/// group barriers a console wave split in two otherwise gets before its LDS accesses
/// (`lower::lds_meetings`), and the wave-wide values are the allocation idiom's, whose
/// reservation may be an atomic add on a counter in LDS (`lower::wave_local`), shared by the
/// whole group as a buffer counter is by every group. These programs' local waves reserve no
/// exchange dwords. (The host waves' own count, `wave_base`, keeps its barrier in the prologue.)
///
/// The number is the LDS the program's own arrays take, in dwords (the console allocates in
/// 512-byte steps): the dword the host waves count themselves with (`wave_base`) goes after it,
/// inside the 32 KiB a host group may have. Every form of the program gets its LDS cut to that
/// number, so the program must not reach past it: say in the entry what bounds its addresses.
const OWN_BARRIERS: &[(u64, u32)] = include!("by_hash/own_barriers.rs");

/// Pixel programs whose unordered views are all rasterizer ordered on the console (its
/// primitive-ordered section, which waits for the earlier overlapping waves before it reads
/// and writes them): every UAV handle of the program is declared rasterizer ordered
/// (`Shader::heap_handle`). What in the console code shows which views the section orders:
/// with the entries.
const ORDERED_VIEWS: &[u64] = include!("by_hash/ordered_views.rs");

/// Compute programs whose LDS atomic adds (`ds_add_u32`, `ds_add_rtn_u32`) are emitted as a
/// compare-exchange loop on the dword (`lower::Lower::lds_exchanged_add`) instead of an
/// `atomicrmw add`: the same value stored, the same old value returned, for a host driver that
/// refuses the pipeline of the program with the atomic add. What the program adds and what
/// the driver refuses: with the entries.
const EXCHANGED_ADDS: &[u64] = include!("by_hash/exchanged_adds.rs");

/// Programs whose point samples through an immediate sampler that rounds (truncation bit clear)
/// move their coordinates up by half the console's grid step, so the host reads the texel the
/// console rounds to at an edge (`lower`, `point_rounds`). Each entry's comment says which
/// samples read at texel edges and what reading the texel before them breaks.
/// From skuza-oss/vodka PR #1246, a port of larpcity/larp ca44ba5e, 58dfff38, 1972ba2e and
/// ec74bad9 (GPL-3.0-or-later).
const ROUNDED_POINT_SAMPLES: &[u64] = include!("by_hash/rounded_point_samples.rs");

/// The lowering details switched on for one program. The default switches nothing on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Lowering {
    /// [`ALIKE`].
    pub alike: bool,
    /// [`HALF_WAVE_LDS`].
    pub halves: bool,
    /// [`BATCHED_LANE_READS`].
    pub batch: bool,
    /// [`COUNTED_VIEWS`].
    pub counted: bool,
    /// [`CHOSEN_SAMPLERS`].
    pub chosen_samplers: bool,
    /// [`OWN_BARRIERS`]: the dwords of LDS the program's own arrays take.
    pub own_barriers: Option<u32>,
    /// [`ORDERED_VIEWS`].
    pub ordered_views: bool,
    /// [`EXCHANGED_ADDS`].
    pub exchanged_adds: bool,
    /// [`ROUNDED_POINT_SAMPLES`].
    pub rounded_points: bool,
    /// Table view containing a scalar unsigned UAV: user-data index and table dword.
    pub uint_buffer: Option<(u8, u32)>,
}

/// The lowering details of the program in `c`.
pub(super) fn lowering(c: &Container) -> Lowering {
    lowering_of(hash(c))
}

fn lowering_of(h: u64) -> Lowering {
    Lowering {
        alike: ALIKE.contains(&h),
        halves: HALF_WAVE_LDS.contains(&h),
        batch: BATCHED_LANE_READS.contains(&h),
        counted: COUNTED_VIEWS.contains(&h),
        chosen_samplers: CHOSEN_SAMPLERS.contains(&h),
        own_barriers: OWN_BARRIERS.iter().find(|e| e.0 == h).map(|e| e.1),
        ordered_views: ORDERED_VIEWS.contains(&h),
        exchanged_adds: EXCHANGED_ADDS.contains(&h),
        rounded_points: ROUNDED_POINT_SAMPLES.contains(&h),
        // The shadow and raster classifiers access packed tile flags through R32_UINT.
        uint_buffer: matches!(h, 0x9991e29feaa26e3e | 0x67353810417f6c19 | 0x4e9b58cc637d9272)
            .then_some((4, 480)),
    }
}

thread_local! {
    /// The lowering details of the program being emitted on this thread ([`enter_lowering`]).
    static LOWERING: std::cell::Cell<Lowering> =
        const { std::cell::Cell::new(Lowering {
            alike: false,
            halves: false,
            batch: false,
            counted: false,
            chosen_samplers: false,
            own_barriers: None,
            ordered_views: false,
            exchanged_adds: false,
            rounded_points: false,
            uint_buffer: None,
        }) };
}

/// Restores the details that held before [`enter_lowering`] when dropped.
pub(super) struct EnteredLowering(Lowering);

impl Drop for EnteredLowering {
    fn drop(&mut self) {
        LOWERING.set(self.0);
    }
}

/// Makes `l` the current details on this thread until the result is dropped: the lowering
/// reads them ([`current_lowering`]) for every form of the program it tries.
pub(super) fn enter_lowering(l: Lowering) -> EnteredLowering {
    EnteredLowering(LOWERING.replace(l))
}

/// The lowering details of the program being emitted on this thread; none outside
/// [`enter_lowering`].
pub(super) fn current_lowering() -> Lowering {
    LOWERING.get()
}

/// Programs whose stripped forms (`ir::without_early_outs`, `ir::without_skips`, alone or under
/// the wave-wide branches) keep each `s_cbranch_execz` they leave out as a mark, and keep a wave
/// that has no lane left there from what the console does not run behind it (`ir::gone_on`,
/// `lower::Lower::gone`): at an early-out it ends; behind a skip it loads and stores nothing and
/// leaves every loop at its next test. What in the console code asks for it: with the entries.
///
/// Keyed by hash so that no other program reaches the code: CS_ClusterLightsWorldSpace
/// (d3e5b737ea7cc150), whose APPROXIMATE local-waves form also leaves early-outs out, chose
/// another form with it and stays as it was.
pub(super) const STRIPPED_GONE: &[u64] = include!("by_hash/stripped_gone.rs");

//~ ray tracing
/// FAVELA: the programs of [`STRIPPED_GONE`] that also leave out the skips around loops, where
/// every other form leaves them at 64 lanes (`ir::without_skips_of_loops`).
pub(super) const LOOP_SKIPS: &[u64] = include!("by_hash/loop_skips.rs");

/// Whether the program in `c` is one of [`LOOP_SKIPS`].
pub(super) fn loop_skips(c: &Container) -> bool {
    LOOP_SKIPS.contains(&hash(c))
}

/// FAVELA: image stores whose colour is limited: the program's hash, the store's offset in its
/// code, and the brightest the colour may be, in the units of the store (the light times the
/// view's exposure). A brighter one is scaled down to it, its hue kept
/// (`lower::Lower::limited_colour`).
///
/// They are the programs that give a ray that meets nothing the light of the sky. Where no ray
/// meets anything, the glass and the smoke of a closed room get the daylight sky, hundreds of
/// times as bright as the room the exposure is made for.
const LIMITED_STORES: &[(u64, usize, f32)] = include!("by_hash/limited_stores.rs");

/// The limit of the image store at `offset` in the program being emitted on this thread.
pub(super) fn limited_store(offset: usize) -> Option<f32> {
    let h = current_hash();
    LIMITED_STORES.iter().find(|e| e.0 == h && e.1 == offset).map(|e| e.2)
}

//~ end
/// Whether the program in `c` is one of [`STRIPPED_GONE`].
pub(super) fn stripped_gone(c: &Container) -> bool {
    stripped_gone_of(hash(c))
}

fn stripped_gone_of(h: u64) -> bool {
    STRIPPED_GONE.contains(&h)
}

/// The hash `c` is known by, as a number (its 16 hex digits).
pub(super) fn hash(c: &Container) -> u64 {
    let h = blake3::hash(c.raw);
    u64::from_be_bytes(h.as_bytes()[..8].try_into().expect("8 bytes"))
}

/// The rule for the program in `c`, if it has one.
pub(super) fn rule(c: &Container) -> Option<Rule> {
    rule_of(hash(c))
}

fn rule_of(h: u64) -> Option<Rule> {
    rule_with(h, shadow_pairs(), decal_cb())
}

/// [`rule_of`], with the six tiled shadow programs of #432 in lane pairs again or not, and the
/// two scalarized decal programs of [`DECAL_CB`] in the console's branches first or not.
fn rule_with(h: u64, shadow_pairs: bool, decal_cb: bool) -> Option<Rule> {
    if decal_cb && DECAL_CB.contains(&h) {
        return Some(Rule::ConsoleBranchesFirst);
    }
    if shadow_pairs && SHADOW_PAIRS.contains(&h) {
        return Some(Rule::LanePairs);
    }
    WHOLE
        .iter()
        .find(|e| e.0 == h)
        .map(|e| e.1)
        .or_else(|| DEFRAG_PAIRS.contains(&h).then_some(Rule::LanePairs))
}

/// The six tiled shadow programs [`WHOLE`] has no entry for since larpcity/larp's #432 (they
/// then run as approximate local waves on a host of 32-lane waves, as in the fork):
/// CascadesAlphaCBPPPC, CascadesCBPPPC, CascadesPPPC, MiscAlphaPPPC, CascadesAlphaCB, CascadesCB.
const SHADOW_PAIRS: [u64; 6] = [
    0xf133e35efed2a48a,
    0x20b78ee12ecdb57d,
    0xce79e9eba7ae0348,
    0xfa0bd10a35bfef3c,
    0x922e1d0ee1e19a85,
    0xbe6ce5d849d51127,
];

/// `LARP_SHADOW_PAIRS=1` (FAVELA, off unless set): the programs of [`SHADOW_PAIRS`] take lane
/// pairs ([`Rule::LanePairs`]) as they did here before #432 was ported, for comparing the two
/// by picture on a card: the fork left pairs for them because of dark tile-sized blocks, and
/// what it runs them as instead is approximate. Each of the six has the rule in its cache key
/// ([`rules_for`]): switching retranslates those six and no other program.
pub fn shadow_pairs() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SHADOW_PAIRS").ok().as_deref().map(str::trim) == Some("1"))
}

/// FAVELA: the two scalarized projected-decal programs (64 lanes to a group, one console wave)
/// that `LARP_DECAL_CB` gives [`Rule::ConsoleBranchesFirst`]: the per-tile resolve and the
/// per-tile list reduction. A choice of form by hash; nothing of the programs is copied here.
const DECAL_CB: [u64; 2] = [0xe4a9f58e3acfcf7b, 0x1f1fbd86759b3da2];

/// `LARP_DECAL_CB` (FAVELA, on unless `=0` since 14/12): the programs of [`DECAL_CB`] take the
/// console's branches before the forms without early-outs or skips
/// ([`Rule::ConsoleBranchesFirst`]). Measured in game 13-14/12 at 4K with ray tracing, DLSS
/// Quality and frame generation 2x: 41.6 ms a frame without it, 39.0 and 39.1 ms with it, the
/// picture the same within run-to-run noise. Each of the two has the rule in its cache key
/// ([`rules_for`], tag 3): switching retranslates those two and no other program, so it is not
/// among [`crate::SWITCHES`].
pub fn decal_cb() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| decal_cb_from(std::env::var("LARP_DECAL_CB").ok().as_deref()))
}

/// [`decal_cb`] for a value of `LARP_DECAL_CB`: on unless it is `0`.
fn decal_cb_from(v: Option<&str>) -> bool {
    v.map(str::trim) != Some("0")
}

/// [`rules_for`] of a program no table names.
pub const NO_RULES: [u8; 32] = [0; 32];

/// The code of a [`WHOLE`] rule in [`rules_for`] (tag 3): fixed values, so that the keys of the
/// programs with the older rules stay as they were.
fn rule_code(rule: Rule) -> u64 {
    match rule {
        Rule::WaveWide => 0,
        Rule::LanePairs => 1,
        Rule::ConsoleBranches => 2,
        Rule::WaveWideMade => 3,
        Rule::LocalWaves => 4,
        Rule::ConsoleBranchesFirst => 5,
    }
}

/// The rules by hash that apply to the program in `container`, as one digest of their values
/// (not of their source text, so that a comment or the order of a table's entries changes
/// nothing): what each lookup above gives for it, the same lookups [`super::translate`]
/// consults, and the [`super::sites`] entry ([`super::sites::feed`]), each in a canonical
/// encoding behind a tag of its own; [`NO_RULES`] when none applies. The shader cache keys
/// each translation on it (`larp-gpu` `shader_cache`), and the tables' data files
/// (`by_hash/`, `sites/`) are not among the translator's sources ([`crate::sources`]): an
/// entry edited, added or removed changes the key of the programs it applies to and of no
/// other. What an entry's fields mean is this file's and the lowering's code, which are.
///
/// And, for a program that reaches a part only some programs do, the digest of that part's
/// source ([`crate::scoped_sources`], which are not among [`crate::sources`] either):
/// `alike.rs` for a program of [`ALIKE`] (tag 12), `own_bits.rs` for a wave64 compute program
/// of more than 32 threads on a host of 32-lane waves, or of 64-lane ones that may fall back
/// to the forms for 32 (tag 13, `reaches_own_bits`); the ray queries' sources are in
/// [`super::sites::feed`].
pub fn rules_for(container: &[u8]) -> [u8; 32] {
    let Ok(c) = Container::parse(container) else {
        return NO_RULES;
    };
    let h = hash(&c);
    let program = super::translated_program(&c).ok();
    let r = rules(&c);
    rules_digest(
        h,
        program.as_ref(),
        r,
        // FAVELA: a host of 64-lane waves too. A program that does not translate for it is
        // translated again as for 32 (`translate`, `lower::with_forced_wave32`), and there the
        // lowering reaches `own_bits::find`; this is asked outside that translation, where the
        // host still says 64.
        super::host_uses_wave32() || super::lower::host_runs_wave64(),
        scoped_alike_digest(),
        scoped_own_bits_digest(),
        None,
    )
}

// Porte de larpcity/larp 6a792ee e 29ca0f9 (GPL-3.0-or-later), adaptado em 2026-12-09 para
// FAVELA: digests por escopo de `alike.rs` (tag 12) e `own_bits.rs` (tag 13); o escopo das
// consultas de raio ja e o de `sites::feed`.
fn scoped_digest(cell: &'static std::sync::OnceLock<[u8; 32]>, text: &'static str) -> &'static [u8; 32] {
//~ ray tracing
    // (the file without its marked parts, as the translator's own sources are taken,
    // [`crate::without_marked`]: those only a program with queries reaches, whose key has the
    // whole file, `sites::feed`)
    cell.get_or_init(|| *blake3::hash(crate::without_marked(text).as_bytes()).as_bytes())
//~ was
//    cell.get_or_init(|| *blake3::hash(text.as_bytes()).as_bytes())
//~ end
}

fn scoped_alike_digest() -> &'static [u8; 32] {
    static DIGEST: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    scoped_digest(&DIGEST, crate::SCOPED_ALIKE)
}

fn scoped_own_bits_digest() -> &'static [u8; 32] {
    static DIGEST: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    scoped_digest(&DIGEST, crate::SCOPED_OWN_BITS)
}

/// Whether the lowering of `program` may reach `own_bits::find`: only a console wave64
/// compute program of more than 32 threads split into host waves of 32 does
/// (`lower`'s `exchange` with a group over 32). Wider than what reaches it, never narrower.
fn reaches_own_bits(program: &crate::native::NativeProgram, host_wave32: bool) -> bool {
    host_wave32
        && program.wave64
        && matches!(
            program.io,
            crate::native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() > 32
        )
}

/// [`rules_for`] of the program with hash `h`, `program` when its container gave one and its
/// rules by code `r`, on a host of 32-lane waves or not, with these digests of the scoped
/// sources. `tags`: the tags fed, for tests.
fn rules_digest(
    h: u64,
    program: Option<&crate::native::NativeProgram>,
    r: Rules,
    host_wave32: bool,
    scoped_alike: &[u8; 32],
    scoped_own_bits: &[u8; 32],
    mut tags: Option<&mut Vec<u64>>,
) -> [u8; 32] {
    let mut f = Feed(blake3::Hasher::new());
    let mut any = false;
    macro_rules! push_tag {
        ($tag:expr) => {{
            f.u64($tag);
            if let Some(log) = tags.as_deref_mut() {
                log.push($tag);
            }
        }};
    }
    // [`CODE`], by the code of the program `translate` builds from
    // (`NativeProgram::patched_code`), on this host
    for rule in program.into_iter().flat_map(|p| code_rules(&p.code)) {
        let Code { len, fnv, from, to, words, every_host } = rule;
        push_tag!(1);
        f.usize(*len);
        f.u64(*fnv);
        f.usize(*from);
        f.usize(*to);
        f.list(words, |f, &w| f.u32(w));
        f.bool(*every_host);
        any = true;
    }
    // [`TABLE`], by the code's key
    if r != Rules::default() {
        let Rules { swizzle_exec, unread } = r;
        push_tag!(2);
        f.bool(swizzle_exec);
        f.list(unread, |f, u| {
            let Unread { join, from, regs } = u;
            f.usize(*join);
            f.usize(*from);
            f.list(regs, |f, &r| f.reg(r));
        });
        any = true;
    }
    // [`WHOLE`]
    if let Some(rule) = rule_of(h) {
        push_tag!(3);
        f.u64(rule_code(rule));
        any = true;
    }
    // the lowering lists
    let l = lowering_of(h);
    if l != Lowering::default() {
        let Lowering {
            alike, halves, batch, counted, chosen_samplers, own_barriers, ordered_views, exchanged_adds,
            rounded_points, uint_buffer,
        } = l;
        push_tag!(4);
        for on in [alike, halves, batch, counted, chosen_samplers] {
            f.bool(on);
        }
        match own_barriers {
            None => f.u64(0),
            Some(dwords) => {
                f.u64(1);
                f.u32(dwords);
            }
        }
        f.bool(ordered_views);
        f.bool(exchanged_adds);
        if let Some((user_data, dword)) = uint_buffer {
            f.u64(8);
            f.u64(u64::from(user_data));
            f.u32(dword);
        }
        // Only when on, so that the digest of every program the list does not name stays
        // as it was (vodka #1246 calls it tag 10).
        if rounded_points {
            f.u64(10);
        }
        any = true;
    }
    if idle_lds_reads_of(h) {
        push_tag!(5);
        any = true;
    }
    if stripped_gone_of(h) {
        push_tag!(6);
        any = true;
    }
    // (tag 7)
//~ ray tracing
    any |= super::sites::feed(program.map_or(&[][..], |p| &p.code[..]), &mut f);
//~ was
//    any |= super::sites::feed(h, &mut f);
//~ end
//~ ray tracing
    for (_, offset, limit) in LIMITED_STORES.iter().filter(|e| e.0 == h) {
        f.u64(8);
        f.usize(*offset);
        f.u32(limit.to_bits());
        any = true;
    }
    if LOOP_SKIPS.contains(&h) {
        f.u64(9);
        any = true;
    }
//~ end
    // (tags 12 and 13: the sources of the parts only these programs reach)
    if l.alike {
        push_tag!(12);
        f.bytes(scoped_alike);
        any = true;
    }
    if program.is_some_and(|p| reaches_own_bits(p, host_wave32)) {
        push_tag!(13);
        f.bytes(scoped_own_bits);
        any = true;
    }
    if any { *f.0.finalize().as_bytes() } else { NO_RULES }
}

/// The encoding [`rules_for`] digests: every number as 8 bytes little-endian, a list with its
/// length first, a choice by a number of its own.
pub(super) struct Feed(blake3::Hasher);

impl Feed {
    pub(super) fn u64(&mut self, v: u64) {
        self.0.update(&v.to_le_bytes());
    }

    pub(super) fn usize(&mut self, v: usize) {
        self.u64(v as u64);
    }

    pub(super) fn u32(&mut self, v: u32) {
        self.u64(u64::from(v));
    }

    pub(super) fn u8(&mut self, v: u8) {
        self.u64(u64::from(v));
    }

    pub(super) fn bool(&mut self, v: bool) {
        self.u64(u64::from(v));
    }

    pub(super) fn reg(&mut self, r: Reg) {
        match r {
            Reg::S(n) => {
                self.u64(0);
                self.u8(n);
            }
            Reg::Scc => self.u64(1),
            Reg::V(n) => {
                self.u64(2);
                self.u8(n);
            }
        }
    }

    pub(super) fn list<T>(&mut self, items: &[T], mut each: impl FnMut(&mut Self, &T)) {
        self.usize(items.len());
        for item in items {
            each(self, item);
        }
    }

    pub(super) fn bytes(&mut self, v: &[u8]) {
        self.usize(v.len());
        self.0.update(v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each program once per table: of a hash [`TABLE`], [`WHOLE`] or [`OWN_BARRIERS`] names
    /// twice only the first entry would be read, and a list that names one twice holds a copy
    /// meant for another program. ([`CODE`] may hold several stretches of one program's code.)
    /// The tables are grouped by program family, not sorted; lookups and [`rules_for`] do not
    /// depend on the order.
    #[test]
    fn tables_name_each_program_once() {
        let tables: [(&str, Vec<u64>); 14] = [
            ("DEFRAG_PAIRS", DEFRAG_PAIRS.to_vec()),
            ("TABLE", TABLE.iter().map(|e| e.0).collect()),
            ("WHOLE", WHOLE.iter().map(|e| e.0).collect()),
            ("OWN_BARRIERS", OWN_BARRIERS.iter().map(|e| e.0).collect()),
            ("IDLE_LDS_READS", IDLE_LDS_READS.to_vec()),
            ("ALIKE", ALIKE.to_vec()),
            ("HALF_WAVE_LDS", HALF_WAVE_LDS.to_vec()),
            ("BATCHED_LANE_READS", BATCHED_LANE_READS.to_vec()),
            ("COUNTED_VIEWS", COUNTED_VIEWS.to_vec()),
            ("CHOSEN_SAMPLERS", CHOSEN_SAMPLERS.to_vec()),
            ("ORDERED_VIEWS", ORDERED_VIEWS.to_vec()),
            ("EXCHANGED_ADDS", EXCHANGED_ADDS.to_vec()),
            ("ROUNDED_POINT_SAMPLES", ROUNDED_POINT_SAMPLES.to_vec()),
            ("STRIPPED_GONE", STRIPPED_GONE.to_vec()),
        ];
        for (name, table) in tables {
            let mut seen = std::collections::HashSet::new();
            let twice: Vec<String> = table
                .iter()
                .filter(|&&h| !seen.insert(h))
                .map(|h| format!("{h:016x}"))
                .collect();
            assert!(twice.is_empty(), "{name} names {twice:?} more than once");
        }
    }

    // Porte de larpcity/larp 6a792ee e 29ca0f9 (GPL-3.0-or-later), adaptado em 2026-12-09
    // para FAVELA: os testes dos escopos de `alike.rs` e `own_bits.rs`.
    #[test]
    fn scoped_and_core_sources_are_disjoint_and_unparsed_rules_stay_empty() {
        let core = crate::sources();
        let scoped = crate::scoped_sources();
        let aux = crate::aux_sources();
        assert!(!core.is_empty());
        assert_eq!(scoped.len(), 5);
        assert_eq!(aux.len(), 14);
        for s in scoped {
            assert!(!core.contains(s), "scoped source leaked into core sources");
            assert!(!aux.contains(s), "scoped source overlapped aux sources");
        }
        for s in aux {
            assert!(!core.contains(s), "aux source leaked into core sources");
        }
        assert_eq!(rules_for(b"not-a-dxbc"), NO_RULES);
    }

    fn cs_program(wave64: bool, threads: [u32; 3]) -> crate::native::NativeProgram {
        crate::native::NativeProgram {
            stage: crate::native::HwStage::Cs,
            wave64,
            vgprs: 0,
            layout: Vec::new(),
            used: Vec::new(),
            io: crate::native::StageIo::Cs(crate::native::ComputeIo { rsrc2: 0, threads }),
            code: Vec::new(),
        }
    }

    const D_ALIKE: [u8; 32] = [0x22; 32];
    const D_OWN_BITS: [u8; 32] = [0x33; 32];

    fn digest(h: u64, p: &crate::native::NativeProgram, host_wave32: bool, tags: &mut Vec<u64>) -> [u8; 32] {
        tags.clear();
        rules_digest(h, Some(p), Rules::default(), host_wave32, &D_ALIKE, &D_OWN_BITS, Some(tags))
    }

    #[test]
    fn tag13_gate_respects_wave64_cs_threads_and_host() {
        const UNLISTED: u64 = 0xDEAD_BEEF_CAFE_0001;
        assert_eq!(rule_of(UNLISTED), None);
        // `LARP_SHADOW_PAIRS`: the six of #432 in lane pairs again, and nothing else changed.
        for h in SHADOW_PAIRS {
            assert_eq!(rule_with(h, false, false), None, "{h:016x}");
            assert_eq!(rule_with(h, true, false), Some(Rule::LanePairs), "{h:016x}");
            assert!(STRIPPED_GONE.contains(&h), "{h:016x}");
        }
        assert_eq!(rule_with(UNLISTED, true, false), None);
        assert_eq!(rule_with(0xd7db57731ada919b, false, false), rule_with(0xd7db57731ada919b, true, false));
        let mut tags = Vec::new();
        for threads in [[64, 1, 1], [8, 8, 1], [128, 1, 1]] {
            let p = cs_program(true, threads);
            let d = digest(UNLISTED, &p, true, &mut tags);
            assert!(tags.contains(&13), "threads {threads:?} on wave32 host must emit tag 13");
            assert_ne!(d, NO_RULES);

            let d_off = digest(UNLISTED, &p, false, &mut tags);
            assert!(!tags.contains(&13), "wave64 host must not emit tag 13");
            assert_eq!(d_off, NO_RULES);
        }

        let small = cs_program(true, [32, 1, 1]);
        let d_small = digest(UNLISTED, &small, true, &mut tags);
        assert!(!tags.contains(&13));
        assert_eq!(d_small, NO_RULES);

        let w32 = cs_program(false, [64, 1, 1]);
        let _ = digest(UNLISTED, &w32, true, &mut tags);
        assert!(!tags.contains(&13));

        for stage in [crate::native::HwStage::Ps, crate::native::HwStage::Vs] {
            let mut gfx = cs_program(true, [64, 1, 1]);
            gfx.stage = stage;
            gfx.io = crate::native::StageIo::None;
            let _ = digest(UNLISTED, &gfx, true, &mut tags);
            assert!(!tags.contains(&13), "{stage:?} must not emit tag 13");
        }
    }

    #[test]
    fn decal_cb_changes_only_its_two_programs() {
        const RESOLVE: u64 = 0xe4a9f58e3acfcf7b;
        const REDUCE: u64 = 0x1f1fbd86759b3da2;
        // Off: as before (the resolve's entry in `whole.rs`, the reduction with none).
        assert_eq!(rule_with(RESOLVE, false, false), Some(Rule::ConsoleBranches));
        assert_eq!(rule_with(REDUCE, false, false), None);
        // On: both in the console's branches first, and both still console branches.
        for h in DECAL_CB {
            assert_eq!(rule_with(h, false, true), Some(Rule::ConsoleBranchesFirst), "{h:016x}");
            assert!(rule_with(h, false, true).is_some_and(Rule::console_branches));
        }
        assert!(rule_with(RESOLVE, false, false).is_some_and(Rule::console_branches));
        // Nothing else moves.
        assert_eq!(rule_with(0xDEAD_BEEF_CAFE_0001, false, true), None);
        assert_eq!(rule_with(0xc4183d3cbee28e8e, false, true), rule_with(0xc4183d3cbee28e8e, false, false));
        for h in SHADOW_PAIRS {
            assert_eq!(rule_with(h, true, true), Some(Rule::LanePairs), "{h:016x}");
        }
        // The rule's code in the key differs from the plain console branches'.
        assert_ne!(rule_code(Rule::ConsoleBranchesFirst), rule_code(Rule::ConsoleBranches));
    }

    #[test]
    fn decal_cb_on_by_default() {
        // On unless `LARP_DECAL_CB=0` (measured 14/12: 41.6 ms without, 39.0/39.1 ms with).
        assert!(decal_cb_from(None));
        assert!(decal_cb_from(Some("1")));
        assert!(decal_cb_from(Some(" 1 ")));
        assert!(!decal_cb_from(Some("0")));
        assert!(!decal_cb_from(Some(" 0\n")));
        if std::env::var_os("LARP_DECAL_CB").is_none() {
            assert!(decal_cb());
            for h in DECAL_CB {
                assert_eq!(rule_of(h), Some(Rule::ConsoleBranchesFirst), "{h:016x}");
            }
        }
    }

    #[test]
    fn tag13_includes_local_waves() {
        // `0x1aa247ed3653b616` has `Rule::LocalWaves`, which may fall back on `own_bits::find`.
        const H: u64 = 0x1aa247ed3653b616;
        assert_eq!(rule_of(H), Some(Rule::LocalWaves));
        let p = cs_program(true, [128, 1, 1]);
        let mut tags = Vec::new();
        let _ = digest(H, &p, true, &mut tags);
        assert!(tags.contains(&3));
        assert!(tags.contains(&13), "LocalWaves fallback must keep tag 13");
    }

    #[test]
    fn tag12_iff_alike() {
        let p = cs_program(true, [32, 1, 1]);
        let mut tags = Vec::new();
        let _ = digest(ALIKE[0], &p, false, &mut tags);
        assert!(tags.contains(&4));
        assert!(tags.contains(&12), "ALIKE entry must emit tag 12: {tags:?}");

        let _ = digest(0xDEAD_BEEF_CAFE_0002, &p, false, &mut tags);
        assert!(!tags.contains(&12));
    }

    #[test]
    fn flipping_each_scoped_digest_changes_only_matching_programs() {
        const UNLISTED: u64 = 0xDEAD_BEEF_CAFE_0010;
        let h_alike = ALIKE[0];
        let p_w32 = cs_program(false, [64, 1, 1]);
        let p_own_off = cs_program(true, [32, 1, 1]);
        let p_own_on = cs_program(true, [64, 1, 1]);
        let flip = |mut d: [u8; 32]| {
            d[0] ^= 1;
            d
        };
        let compute = |h, p: &crate::native::NativeProgram, hw32, al: &[u8; 32], ob: &[u8; 32]| {
            rules_digest(h, Some(p), Rules::default(), hw32, al, ob, None)
        };
        // a program of `ALIKE`, one that reaches `own_bits`, and one that reaches neither
        let all = |al: &[u8; 32], ob: &[u8; 32]| {
            [
                compute(h_alike, &p_own_off, true, al, ob),
                compute(UNLISTED, &p_own_on, true, al, ob),
                compute(UNLISTED, &p_w32, true, al, ob),
            ]
        };
        let baseline = all(&D_ALIKE, &D_OWN_BITS);
        assert_eq!(baseline[2], NO_RULES);

        let after_al = all(&flip(D_ALIKE), &D_OWN_BITS);
        assert_ne!(after_al[0], baseline[0]);
        assert_eq!(after_al[1..], baseline[1..]);

        let after_ob = all(&D_ALIKE, &flip(D_OWN_BITS));
        assert_ne!(after_ob[1], baseline[1]);
        assert_eq!(after_ob[0], baseline[0]);
        assert_eq!(after_ob[2], baseline[2]);

        // on a host of 64-lane waves nothing reaches `own_bits`
        let w64_base = compute(UNLISTED, &p_own_on, false, &D_ALIKE, &D_OWN_BITS);
        let w64_flip = compute(UNLISTED, &p_own_on, false, &D_ALIKE, &flip(D_OWN_BITS));
        assert_eq!(w64_flip, w64_base);
    }
}
