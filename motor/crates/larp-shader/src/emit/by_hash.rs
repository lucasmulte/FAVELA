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

//~ ray tracing
/// `LARP_LIGHT_ATLAS_GROUPS=1` (FAVELA, off unless set): the particle light atlas asks for rows of
/// 32,768 groups at most, not 65,536. Data in `by_hash/light_atlas_groups.rs`, which says why.
const LIGHT_ATLAS_GROUPS: &[Code] = include!("by_hash/light_atlas_groups.rs");

pub(super) fn light_atlas_groups() -> bool {
    #[cfg(test)]
    if let Some(set) = TEST_LIGHT_ATLAS_GROUPS.get() {
        return set;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| light_atlas_groups_from(std::env::var("LARP_LIGHT_ATLAS_GROUPS").ok().as_deref()))
}

fn light_atlas_groups_from(v: Option<&str>) -> bool {
    v.map(str::trim) == Some("1")
}

#[cfg(test)]
thread_local! {
    static TEST_LIGHT_ATLAS_GROUPS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// FAVELA: one field of one instruction of a [`WideCache`] program, by the instruction's offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CacheEdit {
    /// The fill's column, `index & 7`, to `& 15`.
    FillColumn(usize),
    /// The fill's row, `index >> 3`, to `>> 4`.
    FillRow(usize),
    /// The shift by 3 that makes an entry of a column, to 4.
    Entry(usize),
    /// An access to a position, at byte 4 of group memory, to [`WIDE_POSITIONS`].
    Position(usize),
    /// The fill's last pass: every thread after the first (`index + 64` does not wrap), to the
    /// pass whose index is 128 or more.
    LastPass(usize),
}

/// FAVELA: a program whose cache of texels in group memory is made wider
/// (`by_hash/gi_ultra_cache.rs` says why and how).
pub(crate) struct WideCache {
    /// As [`Code`]'s key.
    pub len: usize,
    pub fnv: u64,
    /// The group memory the program's header asks for, and what the wider cache takes: bytes.
    pub console_lds: u32,
    pub lds: u32,
    pub edits: &'static [CacheEdit],
}

const GI_ULTRA_CACHE: &[WideCache] = include!("by_hash/gi_ultra_cache.rs");

/// Where the positions lie in the wider cache: behind 256 colours of 12 bytes from byte 260.
const WIDE_POSITIONS: u32 = 260 + 12 * 256;

/// `LARP_GI_ULTRA_CACHE` (on unless `0` or `off`; the owner's word of 20/12, after the pictures): [`GI_ULTRA_CACHE`].
pub(super) fn gi_ultra_cache() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| gi_ultra_cache_said(std::env::var("LARP_GI_ULTRA_CACHE").ok().as_deref()))
}

/// What `LARP_GI_ULTRA_CACHE`'s value says, and `LARP_GI_ULTRA_FILTER`'s: on, but for `0` and `off`.
fn gi_ultra_cache_said(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim(), "0" | "off"))
}

impl CacheEdit {
    /// (the kind's number, the offset): what [`rules_for`] digests.
    fn key(self) -> (u64, usize) {
        match self {
            CacheEdit::FillColumn(at) => (0, at),
            CacheEdit::FillRow(at) => (1, at),
            CacheEdit::Entry(at) => (2, at),
            CacheEdit::Position(at) => (3, at),
            CacheEdit::LastPass(at) => (4, at),
        }
    }

    /// Changes the field in `code`; `None`, with nothing written, where the instruction there
    /// is not the one the edit is for.
    fn apply(self, code: &mut [u8]) -> Option<()> {
        /// An inline integer constant as a source operand.
        const fn int(n: u32) -> u32 {
            128 + n
        }
        let word = |code: &[u8], at: usize| -> Option<u32> {
            Some(u32::from_le_bytes(code.get(at..at + 4)?.try_into().ok()?))
        };
        // a field of `bits` bits at `shift` that must hold `old`
        let swap = |w: u32, shift: u32, bits: u32, old: u32, new: u32| {
            let mask = ((1u32 << bits) - 1) << shift;
            (w & mask == old << shift).then_some(w & !mask | new << shift)
        };
        let (_, at) = self.key();
        let first = word(code, at)?;
        // VOP2 (bit 31 clear): the opcode in bits 25..31, the first source in bits 0..9
        let vop2 = |op: u32| first >> 25 == op;
        const V_LSHRREV_B32: u32 = 0x16;
        const V_LSHLREV_B32: u32 = 0x1A;
        const V_AND_B32: u32 = 0x1B;
        let (place, new) = match self {
            CacheEdit::FillColumn(_) if vop2(V_AND_B32) => (at, swap(first, 0, 9, int(7), int(15))?),
            CacheEdit::FillRow(_) if vop2(V_LSHRREV_B32) => (at, swap(first, 0, 9, int(3), int(4))?),
            CacheEdit::Entry(_) if vop2(V_LSHLREV_B32) => (at, swap(first, 0, 9, int(3), int(4))?),
            // VOP3: the opcode in bits 16..26, the sources in the second dword, 9 bits each
            CacheEdit::Entry(_) if first >> 26 == 0x35 => {
                let shift = match first >> 16 & 0x3FF {
                    0x346 => 9,  // v_lshl_add_u32: (src0 << src1) + src2
                    0x347 => 18, // v_add_lshl_u32: (src0 + src1) << src2
                    _ => return None,
                };
                (at + 4, swap(word(code, at + 4)?, shift, 9, int(3), int(4))?)
            }
            // DS: the opcode in bits 18..26, the byte offset in bits 0..16
            CacheEdit::Position(_)
                if first >> 26 == 0x36 && matches!(first >> 18 & 0xFF, 0x0D | 0x36) =>
            {
                (at, swap(first, 0, 16, 4, WIDE_POSITIONS)?)
            }
            // VOPC with a literal: the opcode in bits 17..25
            CacheEdit::LastPass(_) if first >> 25 == 0x3E && first & 0x1FF == 255 => {
                // v_cmpx_gt_u32 exec, 0xffffffc0, index: to v_cmpx_le_u32 exec, 128, index
                let op = swap(first, 17, 8, 0xD4, 0xD3)?;
                if word(code, at + 4)? != 0u32.wrapping_sub(64) {
                    return None;
                }
                code[at + 4..at + 8].copy_from_slice(&128u32.to_le_bytes());
                (at, op)
            }
            _ => return None,
        };
        code[place..place + 4].copy_from_slice(&new.to_le_bytes());
        Some(())
    }
}

impl WideCache {
    /// `code` with every edit made, or `None` if one does not fit.
    fn widened(&self, code: &[u8]) -> Option<Vec<u8>> {
        let mut out = code.to_vec();
        self.edits.iter().try_for_each(|e| e.apply(&mut out))?;
        Some(out)
    }
}

/// The wider cache of the program whose code as stored is `code`, with `LARP_GI_ULTRA_CACHE`.
fn wide_cache(code: &[u8]) -> Option<&'static WideCache> {
    if !gi_ultra_cache() || !GI_ULTRA_CACHE.iter().any(|w| w.len == code.len()) {
        return None;
    }
    let fnv = code_key(code);
    GI_ULTRA_CACHE.iter().find(|w| w.len == code.len() && w.fnv == fnv)
}

/// FAVELA: one change to a [`ScreenFilter`] program, by the instruction's offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilterEdit {
    /// The two instructions that make v3 the number "the reflection is as wide as the screen",
    /// from s6 (2 then, 1 otherwise): made from s6, which also gives [`SAME`] and [`HALF`].
    Start(usize),
    /// The test that a further pixel's masked bit is 0: that it is [`SAME`].
    Further(usize),
    /// The first pixel's doubling, a shift by 1: by [`HALF`].
    First(usize),
    /// The seven dwords from the taking apart of the listed corner (s0 into s3 and s2) to the end
    /// of what [`FilterEdit::Start`] wrote: the same with the corner shifted by [`SAME`] first.
    /// After `Start`, and only with [`gi_ultra_tiles`].
    Corner(usize),
}

/// FAVELA: a reflection filter that writes four screen pixels a texel
/// (`by_hash/gi_ultra_filter.rs` says why and how).
pub(crate) struct ScreenFilter {
    /// As [`Code`]'s key.
    pub len: usize,
    pub fnv: u64,
    pub edits: &'static [FilterEdit],
}

const GI_ULTRA_FILTER: &[ScreenFilter] = include!("by_hash/gi_ultra_filter.rs");

/// The scalar registers that hold 1 and 0 where the reflection is as wide as the screen, and 0
/// and 1 where it is half as wide.
const SAME: u32 = 96;
const HALF: u32 = 97;

/// `LARP_GI_ULTRA_FILTER` (on unless `0` or `off`, since the pictures of 20/12): [`GI_ULTRA_FILTER`].
pub(super) fn gi_ultra_filter() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| gi_ultra_cache_said(std::env::var("LARP_GI_ULTRA_FILTER").ok().as_deref()))
}

/// The half of `LARP_GI_ULTRA_TILES` a run has on: the corner the spatial filters take of a tile
/// (here), the record they are dispatched from (`larp_gpu`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UltraTiles {
    pub corner: bool,
    pub record: bool,
}

impl UltraTiles {
    /// Of the variable's text, both unless it says otherwise; nothing without
    /// `LARP_GI_ULTRA_FILTER` (`filter`), whose registers the corner's edit reads.
    fn of(asked: Option<&str>, filter: bool) -> UltraTiles {
        let (corner, record) = match asked.map(str::trim) {
            _ if !filter => (false, false),
            None | Some("" | "1" | "on") => (true, true),
            Some("corner") => (true, false),
            Some("record") => (false, true),
            _ => (false, false),
        };
        UltraTiles { corner, record }
    }
}

/// The variable's text, where it asks for something (not unset, empty, `0` or `off`) and nothing of
/// it is on: an unknown word, or `LARP_GI_ULTRA_FILTER` off.
fn tiles_refused(asked: Option<&str>, filter: bool) -> Option<&str> {
    let asked = asked.map(str::trim).filter(|t| !matches!(*t, "" | "0" | "off"))?;
    (UltraTiles::of(Some(asked), filter) == UltraTiles { corner: false, record: false }).then_some(asked)
}

pub(super) fn gi_ultra_tiles_refused() -> Option<String> {
    let asked = std::env::var("LARP_GI_ULTRA_TILES").ok();
    tiles_refused(asked.as_deref(), gi_ultra_filter()).map(str::to_owned)
}

/// `LARP_GI_ULTRA_TILES` (on unless `0` or `off`, since the pictures of 20/12).
pub(super) fn gi_ultra_tiles() -> UltraTiles {
    static ON: std::sync::OnceLock<UltraTiles> = std::sync::OnceLock::new();
    *ON.get_or_init(|| UltraTiles::of(std::env::var("LARP_GI_ULTRA_TILES").ok().as_deref(), gi_ultra_filter()))
}

impl FilterEdit {
    /// (the kind's number, the offset): what [`rules_for`] digests.
    fn key(self) -> (u64, usize) {
        match self {
            FilterEdit::Start(at) => (0, at),
            FilterEdit::Further(at) => (1, at),
            FilterEdit::First(at) => (2, at),
            FilterEdit::Corner(at) => (3, at),
        }
    }

    /// Makes the change in `code`; `None`, with nothing written, where the instruction there
    /// is not the one the edit is for.
    fn apply(self, code: &mut [u8]) -> Option<()> {
        // an inline integer constant as a source operand
        let int = |n: u32| 128 + n;
        let (_, at) = self.key();
        let word = |i: usize| -> Option<u32> {
            Some(u32::from_le_bytes(code.get(at + 4 * i..at + 4 * i + 4)?.try_into().ok()?))
        };
        let (place, new): (usize, Vec<u32>) = match self {
            FilterEdit::Start(_) => {
                // v_cmp_nlt_f32 s[0:1], (a width), (a width); v_cndmask_b32 v3, 0, 1, s[0:1]
                let compares = word(0)? == 0xD40E << 16;
                let chooses = word(2)? == 0xD501 << 16 | 3 && word(3)? == int(0) | int(1) << 9;
                if !compares || !chooses {
                    return None;
                }
                let sop2 = |op: u32, to: u32, a: u32, b: u32| 0b10 << 30 | op << 23 | to << 16 | b << 8 | a;
                let start = vec![
                    sop2(0x20, SAME, 6, int(1)),    // s_lshr_b32 same, s6, 1
                    sop2(0x03, HALF, int(1), SAME), // s_sub_i32 half, 1, same
                    0x3F << 25 | 3 << 17 | 1 << 9 | SAME, // v_mov_b32 v3, same
                    S_NOP,
                ];
                (at, start)
            }
            FilterEdit::Further(_) => {
                // VOP3 v_cmp_eq_u32 s[0:1], 0, (a register)
                let operands = word(1)?;
                if word(0)? != 0xD4C2 << 16 || operands & 0x1FF != int(0) || operands >> 17 != 1 {
                    return None;
                }
                (at + 4, vec![operands & !0x1FF | SAME])
            }
            FilterEdit::First(_) => {
                // VOP2 v_lshlrev_b32
                let shift = word(0)?;
                if shift >> 25 != 0x1A || shift & 0x1FF != int(1) {
                    return None;
                }
                (at, vec![shift & !0x1FF | HALF])
            }
            FilterEdit::Corner(_) => {
                // s_and_b32 s3, s0, 0xffff; s_lshr_b32 s2, s0, 16; then `Start`'s four
                let old: Vec<u32> = (0..7).map(word).collect::<Option<_>>()?;
                if old[..3] != [0x8703_FF00, 0xFFFF, 0x9002_9000] || old[3] != 0x9060_8106 || old[6] != S_NOP {
                    return None;
                }
                // s_lshl_b32 s0, s0, same: both halves at once, each under 1 << 15
                let shift = 0b10 << 30 | 0x1E << 23 | SAME << 8;
                (at, vec![old[3], old[4], shift, old[0], old[1], old[2], old[5]])
            }
        };
        for (i, w) in new.iter().enumerate() {
            code[place + 4 * i..place + 4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        Some(())
    }
}

impl ScreenFilter {
    /// `code` with every edit made ([`FilterEdit::Corner`] where `corner`), or `None` if one
    /// does not fit.
    fn at_both_sizes(&self, code: &[u8], corner: bool) -> Option<Vec<u8>> {
        let mut out = code.to_vec();
        let edits = self.edits.iter().filter(|e| corner || !matches!(e, FilterEdit::Corner(_)));
        edits.copied().try_for_each(|e| e.apply(&mut out))?;
        Some(out)
    }
}

/// What the cache key takes of `filter` for the program whose code as stored is `code`: whether
/// the edits fit, and the code they make.
fn feed_filter(f: &mut Feed, filter: &ScreenFilter, code: &[u8], corner: bool) {
    let new = filter.at_both_sizes(code, corner);
    f.bool(new.is_some());
    f.u64(new.map_or(0, |new| code_key(&new)));
}

/// The entry of the program whose code as stored is `code`, with `LARP_GI_ULTRA_FILTER`.
fn screen_filter(code: &[u8]) -> Option<&'static ScreenFilter> {
    if !gi_ultra_filter() || !GI_ULTRA_FILTER.iter().any(|f| f.len == code.len()) {
        return None;
    }
    let fnv = code_key(code);
    GI_ULTRA_FILTER.iter().find(|f| f.len == code.len() && f.fnv == fnv)
}

/// The group memory of a compute program whose code as stored is `code`: what its header asks
/// for, or what its [`WideCache`] takes.
pub(super) fn lds_bytes(code: &[u8], cs: &crate::native::ComputeIo) -> u32 {
    match wide_cache(code) {
        Some(w) if cs.lds_bytes() == w.console_lds && w.widened(code).is_some() => w.lds,
        _ => cs.lds_bytes(),
    }
}
//~ end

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
//~ ray tracing
        .chain(LIGHT_ATLAS_GROUPS.iter().filter(|_| light_atlas_groups()))
//~ end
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
//~ ray tracing
    if let Some(wide) = wide_cache(code) {
        // (one that does not fit leaves the program, and its group memory, as they are)
        if let Some(new) = wide.widened(code) {
            code.copy_from_slice(&new);
        }
    }
    if let Some(new) = screen_filter(code).and_then(|f| f.at_both_sizes(code, gi_ultra_tiles().corner)) {
        code.copy_from_slice(&new);
    }
//~ end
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

/// Programs whose scalar buffer reads (`s_buffer_load_dword*`) of a table's SRV at an offset
/// the code computes must stop at the title's view (`Lower::smem`): each such entry is taken
/// as a slot alone (`HostShader::slot_views`), so the host binds a raw view with the title's
/// bounds and D3D12 gives zero past it, as the console's range check does. Elsewhere the
/// entry may be served from the whole-heap view (`BYTES_IN_HEAP`), which keeps the view's
/// start but not its end. What the program reads past its view: with the entries.
const BOUNDED_SCALAR_READS: &[u64] = include!("by_hash/bounded_scalar_reads.rs");

/// Programs whose samples of the console's 2D array dimension read a cube array: the code works
/// out a face (`v_cubeid`) and adds 8 times the slice, and the title binds a cube array view
/// (`lower::array_kind`). As a 2D array the coordinates name another texel, or none. What each
/// reads: with the entries.
const CUBE_ARRAYS: &[(u64, usize)] = include!("by_hash/cube_arrays.rs");

/// Whether a switch that is off unless asked for says yes.
fn switched_on(value: Option<&str>) -> bool {
    matches!(value.map(str::trim).unwrap_or("").to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
}

/// FAVELA (`LARP_CUBE_ARRAYS`, off by default, 22/12): whether [`CUBE_ARRAYS`] applies.
pub fn cube_arrays() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switched_on(std::env::var("LARP_CUBE_ARRAYS").ok().as_deref()))
}

/// The water reflections' temporal resolve (`sr_denoising` `CS_TemporalResolve2_Water`), and the
/// byte offsets of the ten loads of its two five-tap searches for a colour to fall back on.
/// Every other tap of the program checks the ray's ID first; these do not, and a ray that hit
/// nothing leaves its texel of colour unwritten, in memory another pass used before.
const WATER_FALLBACK: u64 = 0x9a33_a94e_2820_9a2f;
const WATER_FALLBACK_LOADS: &[usize] =
    &[0x12244, 0x12294, 0x122d0, 0x12314, 0x1236c, 0x1246c, 0x124bc, 0x124f8, 0x1253c, 0x12594];
/// The rays' colour and their IDs, by root table slot and dword in the table.
pub(super) const WATER_COLOUR: (u8, u32) = (1, 104);
pub(super) const WATER_RAY_ID: (u8, u32) = (1, 48);
/// The bit of an ID that says there is no colour (what the program's other taps test).
pub(super) const WATER_REJECT_BIT: u32 = 1 << 29;

/// FAVELA (`LARP_WATER_FALLBACK`, off by default, 22/12): whether the loads of
/// [`WATER_FALLBACK_LOADS`] check the ray's ID. From skuza-oss/vodka v0.7.1 0585b40 (GPL-3.0),
/// after TibixDev's iceboerg00/larp-amd #720.
pub fn water_fallback() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switched_on(std::env::var("LARP_WATER_FALLBACK").ok().as_deref()))
}

/// Whether the texel load at `offset` of the program being emitted is one that checks the ID.
pub(super) fn water_fallback_load(offset: usize) -> bool {
    current_lowering().water_fallback.contains(&offset)
}

/// The road's material, whose normals are read each in a branch of its own
/// (`bitcode::opt`, `Module::road_normal_gradients`).
pub(super) const ROAD_MATERIAL: u64 = 0xd4f7_cbbb_f181_e452;

/// FAVELA (`LARP_ROAD_GRADIENTS`, off by default, 22/12): whether the normals of
/// [`ROAD_MATERIAL`] take gradients made above their branches.
pub fn road_gradients() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switched_on(std::env::var("LARP_ROAD_GRADIENTS").ok().as_deref()))
}

/// FAVELA (`LARP_MAKEUP`, off by default, 22/12): the two halves of the fix of a face that
/// turns dark and glossy with the mirror's makeup (larpcity/larp #3260 and #3261 by iPixzl, by
/// way of skuza-oss/vodka cde79c7, GPL-3.0): the decoration blur's bounded reads
/// ([`BOUNDED_SCALAR_READS`]), and the colour exports numbered over the enabled targets
/// (`lower::color_outputs`).
pub fn makeup() -> (bool, bool) {
    static ON: std::sync::OnceLock<(bool, bool)> = std::sync::OnceLock::new();
    *ON.get_or_init(|| makeup_said(std::env::var("LARP_MAKEUP").ok().as_deref()))
}

/// [`makeup`]'s value: (the bounded reads, the exports).
fn makeup_said(value: Option<&str>) -> (bool, bool) {
    match value.map(str::trim).unwrap_or("").to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => (true, true),
        "blur" => (true, false),
        "exports" => (false, true),
        _ => (false, false),
    }
}

/// Whether the enabled targets of a pixel program (`CB_SHADER_MASK`, four channel bits each)
/// leave one out below another: only there can an export's number mean two targets.
fn mask_has_gap(mask: u32) -> bool {
    let on = (0..8).fold(0u32, |m, n| m | u32::from(mask >> (4 * n) & 0xF != 0) << n);
    on & (on + 1) != 0
}

/// Whether `p`'s colour exports are looked at (`lower::color_outputs`) with [`makeup`].
fn exports_routed(p: &crate::native::NativeProgram) -> bool {
    matches!(p.io, crate::native::StageIo::Ps { cb_shader_mask, .. } if mask_has_gap(cb_shader_mask))
}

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
    /// [`BOUNDED_SCALAR_READS`], with [`makeup`].
    pub bounded_scalar_reads: bool,
    /// [`CUBE_ARRAYS`], with [`cube_arrays`]: the byte offset of the sample.
    pub cube_array_sample: Option<usize>,
    /// [`WATER_FALLBACK_LOADS`], with [`water_fallback`].
    pub water_fallback: &'static [usize],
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
        bounded_scalar_reads: makeup().0 && BOUNDED_SCALAR_READS.contains(&h),
        water_fallback: if h == WATER_FALLBACK && water_fallback() { WATER_FALLBACK_LOADS } else { &[] },
        cube_array_sample: CUBE_ARRAYS.iter().find(|e| e.0 == h && cube_arrays()).map(|e| e.1),
        // The shadow and raster classifiers access packed tile flags through R32_UINT.
//~ ray tracing
        uint_buffer: tile_flags_uint(h).then_some((4, 480)),
//~ was
//        uint_buffer: matches!(h, 0x9991e29feaa26e3e | 0x67353810417f6c19 | 0x4e9b58cc637d9272)
//            .then_some((4, 480)),
//~ end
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
            bounded_scalar_reads: false,
            cube_array_sample: None,
            water_fallback: &[],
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
//~ ray tracing
    let set = shadow_switches();
    if set.wavewide && SHADOW_PAIRS.contains(&h) {
        return Some(Rule::WaveWide);
    }
    rule_with(h, set.pairs, decal_cb())
//~ was
//    rule_with(h, shadow_pairs(), decal_cb())
//~ end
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
//~ ray tracing
pub(super) const SHADOW_PAIRS: [u64; 6] = [
//~ was
//const SHADOW_PAIRS: [u64; 6] = [
//~ end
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

//~ ray tracing
/// FAVELA: the switches of the sun shadow programs, as they hold for the translation being made
/// on this thread: the process's environment, or what a test sets ([`with_shadow_switches`]).
/// Each is in the key of the programs it changes ([`rules_for`]) and of no other, so none of
/// them is among [`crate::SWITCHES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShadowSwitches {
    /// [`shadow_pairs`].
    pub pairs: bool,
    /// [`shadow_wavewide`].
    pub wavewide: bool,
    /// [`shadow_loops_open`].
    pub loops_open: bool,
    /// [`classifier_uint`].
    pub classifier_uint: u8,
}

fn shadow_switches() -> ShadowSwitches {
    #[cfg(test)]
    if let Some(set) = TEST_SHADOW_SWITCHES.get() {
        return set;
    }
    ShadowSwitches {
        pairs: shadow_pairs(),
        wavewide: shadow_wavewide(),
        loops_open: shadow_loops_open(),
        classifier_uint: classifier_uint(),
    }
}

#[cfg(test)]
thread_local! {
    static TEST_SHADOW_SWITCHES: std::cell::Cell<Option<ShadowSwitches>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with these switches on this thread, whatever the environment says.
#[cfg(test)]
pub(crate) fn with_shadow_switches<R>(set: ShadowSwitches, f: impl FnOnce() -> R) -> R {
    crate::with_translation_setting(&TEST_SHADOW_SWITCHES, Some(set), f)
}

/// Runs `f` as if the program with hash `h` were being emitted on this thread.
#[cfg(test)]
pub(crate) fn as_program<R>(h: u64, f: impl FnOnce() -> R) -> R {
    let _hash = enter_hash(h);
    f()
}

/// `LARP_SHADOW_WAVEWIDE=1` (FAVELA, off unless set): the programs of [`SHADOW_PAIRS`] take the
/// wave-wide form ([`Rule::WaveWide`]): the program as the console runs it, the two host waves
/// exchanging through group memory. Asked before `LARP_SHADOW_PAIRS`. So far the form refuses
/// all six, which then come out as with the switch off, to the byte (checked 19/12). Switching
/// retranslates those six and no other program.
pub fn shadow_wavewide() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SHADOW_WAVEWIDE").ok().as_deref().map(str::trim) == Some("1"))
}

/// `LARP_SHADOW_LOOPS_OPEN=1` (FAVELA, off unless set): for the programs of [`SHADOW_PAIRS`],
/// `ir::without_skips` also leaves out a skip it keeps only out of caution: the region behind it
/// reads a lane and may go round a loop, with no proof that a wave with no lane left would stay
/// there. A skip whose loop is proved endless for such a wave is still kept. All six are in
/// [`STRIPPED_GONE`], whose marks have such a wave leave each loop at its next test. The exact
/// forms without skips can then take these programs, which otherwise run as approximate local
/// waves on a host of 32-lane waves. `LARP_SHADOW_WAVEWIDE` and `LARP_SHADOW_PAIRS` are asked
/// first. Switching retranslates those six and no other program.
pub fn shadow_loops_open() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SHADOW_LOOPS_OPEN").ok().as_deref().map(str::trim) == Some("1"))
}

/// Of [`rules_for`]: the meaning of `LARP_SHADOW_LOOPS_OPEN` in `ir.rs`, whose marked parts are
/// in no key. Raise it when that changes.
const LOOPS_OPEN_VERSION: u64 = 1;

fn loops_open_of(h: u64) -> bool {
    shadow_switches().loops_open && SHADOW_PAIRS.contains(&h)
}

/// Whether the program being emitted on this thread has `LARP_SHADOW_LOOPS_OPEN`.
pub(crate) fn loops_open() -> bool {
    loops_open_of(current_hash())
}

/// `LARP_CLASSIFIER_UINT` (FAVELA): how many of the programs that share the sun shadows' tile
/// flags (an R32_UINT view at dword 480 of their first table) access them as integers rather
/// than as floats of the same bits: `0` none, `3` the three this translator always did
/// ([`TILE_FLAGS`]' first three; also for unset or any other value), `12` all of [`TILE_FLAGS`]. Switching
/// retranslates only the programs whose access changes.
pub fn classifier_uint() -> u8 {
    static N: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *N.get_or_init(|| classifier_uint_from(std::env::var("LARP_CLASSIFIER_UINT").ok().as_deref()))
}

fn classifier_uint_from(v: Option<&str>) -> u8 {
    match v.map(str::trim) {
        Some("0") => 0,
        Some("12") => 12,
        _ => 3,
    }
}

/// The programs `LARP_CLASSIFIER_UINT` names, the three of the default first: the shadow tile
/// classifiers and the tiled distant traces. (The set is clancy-larp's, GPL-3.0-or-later; that
/// each accesses a typed UAV at that place was checked on the title's programs. They are not
/// every program that does: the 18 tiled shadow programs and the near tiled traces do too.)
pub(super) const TILE_FLAGS: [u64; 12] = [
    0x9991e29feaa26e3e, // CS_ShadowTileClassify
    0x67353810417f6c19, // CS_CalcRTClassificationListCounts
    0x4e9b58cc637d9272, // CS_WriteRTClassificationResults
    0xeae3498e6553afa8, // CS_CalcRasterClassificationListCounts
    0xb8f3f7979d6bbc50, // CS_WriteRasterClassificationResults
    0x1580e5a72e54fcdf, // CS_ShadowTileSimpleClear
    0x0c028454b58543f0, // CS_ShadowUnifiedClearRaster
    0x7b2c3c1db2298f44, // CS_ShadowTileBalanceRTCost
    0xa1b20bc47e3c9597, // CS_RTDistantShadowTrace32_Tiled
    0x17829ac71aab4e8d, // CS_RTDistantShadowTraceTemporalUpsample4X32_Tiled
    0xe8c962358d862e3f, // CS_RTDistantShadowTraceLeakPlug32_Tiled
    0xafeea48bbb9913ad, // CS_RTDistantShadowTraceLeakPlugTemporalUpsample4X32_Tiled
];

/// `LARP_COMPARE_REDUCTION=1` (FAVELA, off unless set): an immediate sampler with a minimum or
/// maximum reduction that an instruction compares with becomes a comparison sampler
/// ([`super::StaticSampler::immediate`]) instead of a maximum one. The DXIL is the same either
/// way; the static sampler kept beside it is not. In the key of the programs it changes
/// ([`rules_for`], tag 15, [`compares_reduced`]) and of no other, so it is not among
/// [`crate::SWITCHES`]. None of the title's programs looked at has such a sampler (20/12).
pub fn compare_reduction() -> bool {
    #[cfg(test)]
    if let Some(set) = TEST_COMPARE_REDUCTION.get() {
        return set;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| compare_reduction_from(std::env::var("LARP_COMPARE_REDUCTION").ok().as_deref()))
}

fn compare_reduction_from(v: Option<&str>) -> bool {
    v.map(str::trim) == Some("1")
}

#[cfg(test)]
thread_local! {
    static TEST_COMPARE_REDUCTION: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with `LARP_COMPARE_REDUCTION` on or off on this thread.
#[cfg(test)]
pub(crate) fn with_compare_reduction<R>(on: bool, f: impl FnOnce() -> R) -> R {
    crate::with_translation_setting(&TEST_COMPARE_REDUCTION, Some(on), f)
}

/// Of [`rules_for`]: the meaning of `LARP_COMPARE_REDUCTION`, whose code is in marked parts, in
/// no key. Raise it when that changes.
const COMPARE_REDUCTION_VERSION: u64 = 1;

/// The descriptors `program` samples and compares with: `None` where it does not compare, an
/// error where they do not trace.
fn compared_samplers(
    program: &crate::native::NativeProgram,
) -> Option<Result<Vec<crate::resource::Source>, crate::ShaderError>> {
    // `_c` or `_c_...`, not `_cl` (a level clamp) nor `_cd` (coarse derivatives)
    let compares = |name: &str| {
        ["image_sample_c", "image_gather4_c"]
            .iter()
            .any(|p| name.strip_prefix(*p).is_some_and(|rest| rest.is_empty() || rest.starts_with('_')))
    };
    let p = crate::spill::build(program).ok()?;
    if !p.blocks.iter().flat_map(|b| &b.insts).any(|i| compares(i.name())) {
        return None;
    }
    let lanes = crate::structure::structure(&p).ok();
    let tracked = crate::resource::track(&p, &program.layout, program.stage, lanes.as_ref());
    Some(tracked.map(|r| {
        r.descriptors
            .into_iter()
            .filter(|d| d.role == crate::resource::Role::Sampler)
            .filter(|d| compares(p.blocks[d.site.0].insts[d.site.1].name()))
            .map(|d| d.source)
            .collect()
    }))
}

/// Whether [`compare_reduction`] changes the translation of `program`: it compares with an
/// immediate sampler whose reduction is not the plain one. A program that compares and whose
/// descriptors do not trace counts as one, so that no translation is served under another's key.
fn compares_reduced(program: &crate::native::NativeProgram) -> bool {
    match compared_samplers(program) {
        None => false,
        Some(Err(_)) => true,
        Some(Ok(sources)) => sources.iter().flat_map(|s| s.leaves()).any(|leaf| {
            matches!(leaf, crate::resource::Source::Constant(w)
                if w.first_chunk().is_some_and(|w| super::sampler::comparison_replaces(*w)))
        }),
    }
}

fn tile_flags_uint(h: u64) -> bool {
    TILE_FLAGS[..usize::from(shadow_switches().classifier_uint)].contains(&h)
}

//~ end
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
//~ ray tracing
    // [`GI_ULTRA_CACHE`], by the same code (tag 14), only when it is on
    if let Some(wide) = program.and_then(|p| wide_cache(&p.code)) {
        push_tag!(14);
        f.u32(wide.console_lds);
        f.u32(wide.lds);
        f.u32(WIDE_POSITIONS);
        f.list(wide.edits, |f, e| {
            let (kind, at) = e.key();
            f.u64(kind);
            f.usize(at);
        });
        any = true;
    }
    // [`GI_ULTRA_FILTER`], by the same code (tag 15), only when it is on: by what the edits make
    // of the program, since the instructions `FilterEdit::apply` writes are in no other key (this
    // part of the file is not in [`crate::sources`]' digest)
    if let Some((p, filter)) = program.and_then(|p| Some((p, screen_filter(&p.code)?))) {
        push_tag!(15);
        feed_filter(&mut f, filter, &p.code, gi_ultra_tiles().corner);
        any = true;
    }
//~ end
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
            rounded_points, bounded_scalar_reads, cube_array_sample, water_fallback, uint_buffer,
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
        if bounded_scalar_reads {
            f.u64(23);
        }
        if let Some(offset) = cube_array_sample {
            f.u64(25);
            f.usize(offset);
        }
        if !water_fallback.is_empty() {
            f.u64(27);
            for &offset in water_fallback {
                f.usize(offset);
            }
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
    if loops_open_of(h) {
        push_tag!(14);
        f.u64(LOOPS_OPEN_VERSION);
        any = true;
    }
    if compare_reduction() && program.is_some_and(compares_reduced) {
        push_tag!(15);
        f.u64(COMPARE_REDUCTION_VERSION);
        any = true;
    }
//~ end
    // FAVELA s27-shader: `LARP_LDS_JOIN` and `LARP_PAIRS_OVER_SPLIT`, only where they are on
    if super::lds_join_for(h) {
        push_tag!(20);
        any = true;
    }
    if super::pairs_over_split_for(h) {
        push_tag!(21);
        any = true;
    }
    // FAVELA: `LARP_ROAD_GRADIENTS`, only where it is on
    if h == ROAD_MATERIAL && road_gradients() {
        push_tag!(26);
        any = true;
    }
    // FAVELA: `LARP_MAKEUP`'s exports, only where it is on
    if makeup().1 && program.is_some_and(exports_routed) {
        push_tag!(24);
        any = true;
    }
    // FAVELA: `LARP_QUAD_EXACT`, only where it is on
    if program.is_some_and(|p| p.stage == crate::native::HwStage::Cs) && super::quad_exact_for(h) {
        push_tag!(22);
        any = true;
    }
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
    fn the_wider_reflection_cache_is_on_unless_told_off() {
        assert!([None, Some("1"), Some("on"), Some("")].into_iter().all(gi_ultra_cache_said));
        assert!(![Some("0"), Some("off"), Some(" 0 ")].into_iter().any(gi_ultra_cache_said));
    }

    #[test]
    fn tables_name_each_program_once() {
        let tables: [(&str, Vec<u64>); 16] = [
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
            ("BOUNDED_SCALAR_READS", BOUNDED_SCALAR_READS.to_vec()),
            ("CUBE_ARRAYS", CUBE_ARRAYS.iter().map(|e| e.0).collect()),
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

    /// `LARP_CUBE_ARRAYS`: the six far lamps reach the lowering with it and only with it.
    #[test]
    fn the_far_lamps_are_as_before_unless_asked_for() {
        assert!([None, Some(""), Some("0"), Some("off"), Some("x")].into_iter().all(|v| !switched_on(v)));
        assert!([Some("1"), Some(" On "), Some("yes"), Some("true")].into_iter().all(switched_on));
        assert_eq!(CUBE_ARRAYS.len(), 6);
        // two searches of five taps, laid out alike; nothing without the switch
        for (a, b) in WATER_FALLBACK_LOADS[..5].iter().zip(&WATER_FALLBACK_LOADS[5..]) {
            assert_eq!(b - a, 0x228);
        }
        assert_eq!(lowering_of(WATER_FALLBACK).water_fallback.len(), if water_fallback() { 10 } else { 0 });
        assert!(lowering_of(WATER_FALLBACK ^ 1).water_fallback.is_empty());
        for &(h, offset) in CUBE_ARRAYS {
            assert_eq!(lowering_of(h).cube_array_sample, cube_arrays().then_some(offset), "{h:016x}");
        }
        assert_eq!(lowering_of(0).cube_array_sample, None);
    }

    /// `LARP_MAKEUP`: off unless asked for, the blur's two programs and no other, and a target
    /// left out below another is what makes an export's number ambiguous.
    #[test]
    fn the_makeup_is_as_before_unless_asked_for() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("x")] {
            assert_eq!(makeup_said(off), (false, false), "{off:?}");
        }
        assert_eq!(makeup_said(Some(" 1 ")), (true, true));
        assert_eq!(makeup_said(Some("blur")), (true, false));
        assert_eq!(makeup_said(Some("Exports")), (false, true));
        for h in [0xfd67_a8f1_ed9d_bd52, 0x99c7_7b68_6a2d_332c] {
            assert!(BOUNDED_SCALAR_READS.contains(&h), "{h:016x}");
            if !makeup().0 {
                assert_eq!(lowering_of(h), Lowering::default(), "{h:016x}");
            }
        }
        assert_eq!(BOUNDED_SCALAR_READS.len(), 2);
        assert!(![0, 0xF, 0xFF, 0xFFF, 0x137, 0xFFFF_FFFF].into_iter().any(mask_has_gap));
        assert!([0xF0, 0xF0F, 0x1_0000, 0xF00F].into_iter().all(mask_has_gap));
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
        assert_eq!(aux.len(), 18);
        for s in scoped {
            assert!(!core.contains(s), "scoped source leaked into core sources");
            assert!(!aux.contains(s), "scoped source overlapped aux sources");
        }
        for s in aux {
            assert!(!core.contains(s), "aux source leaked into core sources");
        }
        assert_eq!(rules_for(b"not-a-dxbc"), NO_RULES);
    }
//~ ray tracing
    /// The instruction each edit changes, made from its fields, and what it becomes; an edit
    /// made twice, or of another instruction, is refused.
    #[test]
    fn a_wide_cache_edit_changes_its_field_and_refuses_anything_else() {
        let vop2 = |op: u32, src0: u32| vec![op << 25 | 11 << 17 | 7 << 9 | src0];
        let vop3 = |op: u32, src: [u32; 3]| vec![0x35 << 26 | op << 16 | 6, src[0] | src[1] << 9 | src[2] << 18];
        let ds = |op: u32, offset: u32| vec![0x36 << 26 | op << 18 | offset, 0x2B00_002B];
        let vopc = |op: u32, literal: u32| vec![0x3E << 25 | op << 17 | 7 << 9 | 255, literal];
        let cases = [
            (CacheEdit::FillColumn(0), vop2(0x1B, 135), vop2(0x1B, 143)),
            (CacheEdit::FillRow(0), vop2(0x16, 131), vop2(0x16, 132)),
            (CacheEdit::Entry(0), vop2(0x1A, 131), vop2(0x1A, 132)),
            (CacheEdit::Entry(0), vop3(0x346, [268, 131, 267]), vop3(0x346, [268, 132, 267])),
            (CacheEdit::Entry(0), vop3(0x347, [12, 268, 131]), vop3(0x347, [12, 268, 132])),
            (CacheEdit::Position(0), ds(0x0D, 4), ds(0x0D, 3332)),
            (CacheEdit::Position(0), ds(0x36, 4), ds(0x36, 3332)),
            (CacheEdit::LastPass(0), vopc(0xD4, 0xFFFF_FFC0), vopc(0xD3, 128)),
        ];
        let bytes = |w: &[u32]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        for (i, (edit, old, new)) in cases.iter().enumerate() {
            let mut code = bytes(old);
            assert_eq!(edit.apply(&mut code), Some(()), "{edit:?}");
            assert_eq!(code, bytes(new), "{edit:?}");
            assert_eq!(edit.apply(&mut code), None, "{edit:?} made twice");
            assert_eq!(code, bytes(new), "{edit:?} wrote though refused");
            for (j, (other, old, _)) in cases.iter().enumerate() {
                if i != j && edit.key().0 != other.key().0 {
                    let mut code = bytes(old);
                    assert_eq!(edit.apply(&mut code), None, "{edit:?} took {other:?}'s instruction");
                    assert_eq!(code, bytes(old));
                }
            }
        }
        assert_eq!(CacheEdit::Entry(8).apply(&mut [0; 8]), None, "past the code's end");
    }

    /// The layouts as the programs use them: what a group's pixels read was written by its fill
    /// as that texel's, at half resolution in both, at full only in the wider cache.
    #[test]
    fn the_wide_cache_holds_what_a_group_reads_at_full_resolution() {
        // (dword -> what was written there) of a fill of `passes` passes
        let fill = |column: u32, positions: u32, passes: u32| {
            let mut lds = std::collections::HashMap::new();
            for i in 0..64 * passes {
                let (x, y) = (i % column, i / column);
                let e = x * column + y;
                for c in 0..3 {
                    assert!(lds.insert(260 + 12 * e + 4 * c, ("colour", c, x, y)).is_none());
                }
                assert!(lds.insert(positions + 4 * e, ("position", 0, x, y)).is_none());
            }
            lds
        };
        // whether every read of a group at `scale` (screen over reflection) finds its texel
        let holds = |lds: &std::collections::HashMap<u32, (&str, u32, u32, u32)>, column: u32, positions: u32, scale: u32| {
            (0..8 / scale + 4).all(|x| {
                (0..8 / scale + 4).all(|y| {
                    let e = x * column + y;
                    (0..3).all(|c| lds.get(&(260 + 12 * e + 4 * c)) == Some(&("colour", c, x, y)))
                        && lds.get(&(positions + 4 * e)) == Some(&("position", 0, x, y))
                })
            })
        };
        let (console, wide) = (fill(8, 4, 1), fill(16, WIDE_POSITIONS, 3));
        assert!(holds(&console, 8, 4, 2));
        assert!(!holds(&console, 8, 4, 1), "the defect: the console's cache at full resolution");
        assert!(holds(&wide, 16, WIDE_POSITIONS, 2));
        assert!(holds(&wide, 16, WIDE_POSITIONS, 1));
        let end = wide.keys().max().unwrap() + 4;
        for w in GI_ULTRA_CACHE {
            assert!(end <= w.lds && w.lds.is_multiple_of(512) && w.console_lds == 1536);
        }
    }

    /// The title's two programs (not in the repository: read from `LARP_GI_CACHE_DIR`, passed
    /// without it): every edit fits, only the named instructions change, and no access to the
    /// console's positions is left.
    #[test]
    fn the_wide_cache_fits_the_two_programs() {
        let Some(dir) = std::env::var_os("LARP_GI_CACHE_DIR") else { return };
        let mut met = 0;
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let Ok(bytes) = std::fs::read(entry.path()) else { continue };
            let Ok(c) = Container::parse(&bytes) else { continue };
            let Ok(p) = super::super::translated_program(&c) else { continue };
            let Some(w) = GI_ULTRA_CACHE.iter().find(|w| w.len == p.code.len() && w.fnv == code_key(&p.code)) else {
                continue;
            };
            met += 1;
            let crate::native::StageIo::Cs(cs) = p.io else { panic!("not compute") };
            assert_eq!(cs.lds_bytes(), w.console_lds);
            let new = w.widened(&p.code).expect("an edit does not fit");
            let changed: std::collections::BTreeSet<usize> =
                (0..new.len()).step_by(4).filter(|&at| new[at..at + 4] != p.code[at..at + 4]).collect();
            for &at in &changed {
                assert!(w.edits.iter().any(|e| (e.key().1..e.key().1 + 8).contains(&at)), "{at:#x}");
            }
            for e in w.edits {
                let at = e.key().1;
                assert!(changed.range(at..at + 8).next().is_some(), "{e:?} changed nothing");
            }
            let at_four = |code: &[u8]| {
                let w = |at: usize| u32::from_le_bytes(code[at..at + 4].try_into().unwrap());
                (0..code.len())
                    .step_by(4)
                    .filter(|&at| w(at) >> 26 == 0x36 && matches!(w(at) >> 18 & 0xFF, 0x0D | 0x36) && w(at) & 0xFFFF == 4)
                    .count()
            };
            assert_eq!(at_four(&p.code), w.edits.iter().filter(|e| matches!(e, CacheEdit::Position(_))).count());
            assert_eq!(at_four(&new), 0);
        }
        assert_eq!(met, GI_ULTRA_CACHE.len(), "not every program is in the folder");
    }

    /// What each edit makes of its instruction, and that it takes no other.
    #[test]
    fn a_filter_edit_changes_its_instruction_and_refuses_anything_else() {
        let bytes = |w: &[u32]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let start = [0xD40E << 16, 41 << 9 | 40, 0xD501 << 16 | 3, 129 << 9 | 128];
        let further = [0xD4C2 << 16, 264 << 9 | 128];
        let first = [0x1A << 25 | 2 << 17 | 1 << 9 | 129];
        let cases: [(FilterEdit, &[u32], &[u32]); 3] = [
            // (the first two as `by_hash/water_resolve.rs` spells these operations)
            (FilterEdit::Start(0), &start, &[0x9060_8106, 0x81E1_6081, 0x7E06_0260, S_NOP]),
            (FilterEdit::Further(0), &further, &[0xD4C2 << 16, 264 << 9 | 96]),
            (FilterEdit::First(0), &first, &[0x1A << 25 | 2 << 17 | 1 << 9 | 97]),
        ];
        for (edit, old, new) in cases {
            let mut code = bytes(old);
            assert_eq!(edit.apply(&mut code), Some(()), "{edit:?}");
            assert_eq!(code, bytes(new), "{edit:?}");
            assert_eq!(edit.apply(&mut code), None, "{edit:?} made twice");
            assert_eq!(code, bytes(new), "{edit:?} wrote though refused");
            for (other, old, _) in cases.iter().filter(|c| c.0 != edit) {
                let mut code = bytes(old);
                assert_eq!(edit.apply(&mut code), None, "{edit:?} took {other:?}'s instruction");
                assert_eq!(code, bytes(old));
            }
        }
        assert_eq!(FilterEdit::First(4).apply(&mut [0; 4]), None, "past the code's end");
    }

    /// The corner's edit, over what [`FilterEdit::Start`] writes and nothing else: the corner
    /// shifted by s96 once it is made, then taken apart as before.
    #[test]
    fn the_corner_is_shifted_before_it_is_taken_apart() {
        let bytes = |w: &[u32]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let title = [0x8703_FF00, 0xFFFF, 0x9002_9000, 0xD40E << 16, 0x8838, 0xD501 << 16 | 3, 129 << 9 | 128];
        let mut code = bytes(&title);
        assert_eq!(FilterEdit::Corner(0).apply(&mut code), None, "before Start");
        assert_eq!(code, bytes(&title));
        FilterEdit::Start(12).apply(&mut code).unwrap();
        FilterEdit::Corner(0).apply(&mut code).unwrap();
        let want = [
            0x9060_8106, // s_lshr_b32 s96, s6, 1
            0x81E1_6081, // s_sub_i32 s97, 1, s96
            0x8F00_6000, // s_lshl_b32 s0, s0, s96
            0x8703_FF00, 0xFFFF, // s_and_b32 s3, s0, 0xffff
            0x9002_9000, // s_lshr_b32 s2, s0, 16
            0x7E06_0260, // v_mov_b32 v3, s96
        ];
        assert_eq!(code, bytes(&want));
        assert_eq!(FilterEdit::Corner(0).apply(&mut code), None, "made twice");
    }

    #[test]
    fn the_tiles_switch_has_two_halves_and_needs_the_filter_s() {
        let of = |t: Option<&str>, filter| {
            let UltraTiles { corner, record } = UltraTiles::of(t, filter);
            (corner, record)
        };
        // (on unless told off, as the filter's own switch)
        assert!([None, Some(""), Some("1"), Some("on")].into_iter().all(|t| of(t, true) == (true, true)));
        assert!([Some("0"), Some(" off "), Some("both")].into_iter().all(|t| of(t, true) == (false, false)));
        assert_eq!(of(None, false), (false, false));
        assert_eq!(of(Some(" 1 "), true), (true, true));
        assert_eq!(of(Some("corner"), true), (true, false));
        assert_eq!(of(Some("record"), true), (false, true));
        assert_eq!(of(Some("1"), false), (false, false));
        // said where it asks and does nothing, and only there
        for off in [None, Some(""), Some("0"), Some("off")] {
            assert_eq!([true, false].map(|filter| tiles_refused(off, filter)), [None; 2]);
        }
        assert_eq!(tiles_refused(Some("1"), true), None);
        assert_eq!(tiles_refused(Some("record"), true), None);
        assert_eq!(tiles_refused(Some("1"), false), Some("1"));
        assert_eq!(tiles_refused(Some("both"), true), Some("both"));
    }

    /// Which texels the groups of a dispatch filter (the programs' own arithmetic): with the
    /// record of four groups a tile and the doubled corner every texel of the listed tiles once,
    /// at both sizes; with the title's record and corner a quarter of them, elsewhere.
    #[test]
    fn four_groups_a_tile_at_its_own_corner_cover_the_screen_once() {
        // 4 x 2 tiles of 16 x 16 pixels, listed by the corner in pixels over two
        let list: Vec<(u32, u32)> = (0..2).flat_map(|y| (0..4).map(move |x| (8 * x, 8 * y))).collect();
        let covered = |same: u32, groups_a_tile: u32, doubled: bool| {
            let mut out = std::collections::HashMap::new();
            let width = 1 + same;
            for group in 0..list.len() as u32 * groups_a_tile {
                let (tile, quarter) = (group / (width * width), group % (width * width));
                let (x, y) = list[tile as usize];
                let shift = if doubled { same } else { 0 };
                let (x, y) = ((x << shift) + 8 * (quarter & (width - 1)), (y << shift) + 8 * (quarter >> same));
                for texel in 0..64 {
                    *out.entry((x + texel % 8, y + texel / 8)).or_insert(0u32) += 1;
                }
            }
            out
        };
        for (same, groups, texels) in [(0, 1, (32, 16)), (1, 4, (64, 32))] {
            let out = covered(same, groups, true);
            assert!(out.values().all(|&n| n == 1));
            assert_eq!(out.len() as u32, texels.0 * texels.1);
            assert!(out.keys().all(|&(x, y)| x < texels.0 && y < texels.1));
        }
        // the defect: two of the eight tiles' worth, all in the screen's first quarter
        let out = covered(1, 1, false);
        assert_eq!(out.values().sum::<u32>(), 64 * 32 / 4);
        assert!(out.keys().all(|&(x, y)| x < 32 && y < 16));
    }

    /// The cache key follows the code the edits make: another edit, or one that does not fit,
    /// is another key.
    #[test]
    fn the_key_of_a_filter_is_the_code_its_edits_make() {
        const A: ScreenFilter = ScreenFilter { len: 8, fnv: 0, edits: &[FilterEdit::First(0)] };
        const B: ScreenFilter = ScreenFilter { len: 8, fnv: 0, edits: &[FilterEdit::First(4)] };
        const UNFIT: ScreenFilter = ScreenFilter { len: 8, fnv: 0, edits: &[FilterEdit::Further(0)] };
        let shift: u32 = 0x1A << 25 | 2 << 17 | 1 << 9 | 129;
        let code: Vec<u8> = [shift; 2].iter().flat_map(|w| w.to_le_bytes()).collect();
        let key = |filter: &ScreenFilter| {
            let mut f = Feed(blake3::Hasher::new());
            feed_filter(&mut f, filter, &code, true);
            *f.0.finalize().as_bytes()
        };
        assert_eq!(key(&A), key(&A));
        assert_ne!(key(&A), key(&B));
        assert_ne!(key(&A), key(&UNFIT));
    }

    /// Where a texel's colour goes with the edits: at half resolution every screen pixel is
    /// written once, by the texel that covers it, as on the console; at full resolution by its
    /// own, where the title's code wrote another's.
    #[test]
    fn the_filters_write_each_pixel_from_its_own_texel_at_both_sizes() {
        // (texel, same, edited) -> the pixels written, with every mask bit set to "write"
        let writes = |x: u32, y: u32, same: u32, edited: bool| {
            let (test, shift) = if edited { (same, 1 - same) } else { (0, 1) };
            let mut out = vec![(x << shift, y << shift)];
            if test == 0 {
                out.extend([(x << 1, y << 1 | 1), (x << 1 | 1, y << 1 | 1), (x << 1 | 1, y << 1)]);
            }
            out
        };
        let (w, h) = (16, 8);
        for (same, scale) in [(0, 2), (1, 1)] {
            let mut from = std::collections::HashMap::new();
            for (x, y) in (0..h / scale).flat_map(|y| (0..w / scale).map(move |x| (x, y))) {
                for at in writes(x, y, same, true) {
                    assert!(from.insert(at, (x, y)).is_none(), "{at:?} written twice");
                }
                if same == 0 {
                    assert_eq!(writes(x, y, 0, true), writes(x, y, 0, false));
                }
            }
            assert_eq!(from.len() as u32, w * h);
            assert!(from.iter().all(|(&(px, py), &(x, y))| (px / scale, py / scale) == (x, y)));
        }
        assert!(!writes(3, 2, 1, false).contains(&(3, 2)), "the defect: the title's code at full resolution");
    }

    /// The title's two filters (not in the repository: read from `LARP_GI_CACHE_DIR`, passed
    /// without it): every edit fits, and nothing else in them uses the two registers.
    #[test]
    fn the_filter_edits_fit_the_two_programs() {
        let Some(dir) = std::env::var_os("LARP_GI_CACHE_DIR") else { return };
        let mut met = 0;
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let Ok(bytes) = std::fs::read(entry.path()) else { continue };
            let Ok(c) = Container::parse(&bytes) else { continue };
            let Ok(p) = super::super::translated_program(&c) else { continue };
            let Some(filter) = GI_ULTRA_FILTER.iter().find(|f| f.len == p.code.len()) else { continue };
            assert_eq!(filter.fnv, code_key(&p.code), "{:?}: {:#x}", entry.path(), code_key(&p.code));
            met += 1;
            for (corner, words, why) in [
                (false, 9, "four words at the start, three tests, two shifts"),
                (true, 12, "seven words at the start, three tests, two shifts"),
            ] {
                let new = filter.at_both_sizes(&p.code, corner).expect("an edit does not fit");
                let changed = (0..new.len()).step_by(4).filter(|&at| new[at..at + 4] != p.code[at..at + 4]).count();
                assert_eq!(changed, words, "{why}");
            }
        }
        assert_eq!(met, GI_ULTRA_FILTER.len(), "not every filter is in the folder");
    }

    fn with_light_atlas_groups<R>(on: bool, f: impl FnOnce() -> R) -> R {
        crate::with_translation_setting(&TEST_LIGHT_ATLAS_GROUPS, Some(on), f)
    }

    /// The switch is off unless `1`, and gives its one rule to a program of that code only when on.
    #[test]
    fn the_light_atlas_rule_is_off_unless_asked_for() {
        assert!([Some("1"), Some(" 1 ")].into_iter().all(light_atlas_groups_from));
        assert!(![None, Some(""), Some("0"), Some("on")].into_iter().any(light_atlas_groups_from));
        let [rule] = LIGHT_ATLAS_GROUPS else { panic!("one rule") };
        assert!(rule.to <= rule.len && rule.to - rule.from == 4 * rule.words.len());
        assert!(CODE.iter().all(|r| (r.len, r.fnv) != (rule.len, rule.fnv)));
        // (a program of another code has no rule either way)
        let other = vec![0u8; rule.len];
        for on in [false, true] {
            with_light_atlas_groups(on, || {
                assert_eq!(code_rules(&other).count(), 0);
                let mut code = other.clone();
                replace_code(&mut code);
                assert_eq!(code, other);
            });
        }
    }

    /// The rows the program makes of n groups, by its own arithmetic with the reciprocal exact or
    /// one step off: with the title's literal a side passes 65,535, with the rule's none does, and
    /// every group is still there.
    #[test]
    fn the_light_atlas_rows_stay_under_the_limit_and_lose_no_group() {
        let [rule] = LIGHT_ATLAS_GROUPS else { panic!("one rule") };
        let rows = |n: u32, per_row: f32, ulp: i32| -> (u64, u64) {
            let y = (n as f32 * per_row).ceil();
            let inverse = f32::from_bits((1.0 / y).to_bits().wrapping_add_signed(ulp));
            ((n as f32 * inverse).ceil() as u64, y as u64)
        };
        let title = f32::from_bits(0x3780_0000);
        assert_eq!(title, 1.0 / 65_536.0);
        for n in [65_536, 131_071, 131_072, 196_606, 196_607, 196_608] {
            assert_eq!(rows(n, title, 0).0, 65_536, "{n}");
        }
        assert_eq!(rows(65_535, title, 0), (65_535, 1));
        let ours = f32::from_bits(rule.words[0]);
        for ulp in [-1, 0, 1] {
            for n in 1..=400_000 {
                let (x, y) = rows(n, ours, ulp);
                assert!(x <= 32_769 && y <= 65_535, "{n}: {x} x {y}");
                assert!(x * y >= u64::from(n), "{n}: {x} x {y} leaves groups out");
            }
        }
        // (what most frames ask for keeps its one row)
        for n in 1..=32_768 {
            assert_eq!(rows(n, ours, 0), rows(n, title, 0));
        }
    }

    /// The title's program (not in the repository: read from the file `LARP_LIGHT_ATLAS_PROGRAM`
    /// names, passed without it): the rule changes the one literal, the key only when on, and the
    /// translation.
    #[test]
    fn the_light_atlas_rule_fits_its_program() {
        let Some(file) = std::env::var_os("LARP_LIGHT_ATLAS_PROGRAM") else { return };
        let bytes = std::fs::read(file).unwrap();
        let c = Container::parse(&bytes).unwrap();
        assert_eq!(hash(&c), 0xdc20_f390_c435_4fb4);
        let p = super::super::translated_program(&c).unwrap();
        let [rule] = LIGHT_ATLAS_GROUPS else { panic!("one rule") };
        assert_eq!((p.code.len(), code_key(&p.code)), (rule.len, rule.fnv));
        let word = |code: &[u8], at: usize| u32::from_le_bytes(code[at..at + 4].try_into().unwrap());
        assert_eq!((word(&p.code, 0xdc), word(&p.code, 0xe0)), (0x0E04_02FF, 0x3780_0000));
        let [off, on] = [false, true].map(|set| {
            with_light_atlas_groups(set, || {
                (p.patched_code(), rules_for(&bytes), super::super::translate(&bytes).unwrap().dxil)
            })
        });
        assert_eq!(off.0, p.code);
        let changed: Vec<usize> = (0..p.code.len()).step_by(4).filter(|&at| word(&on.0, at) != word(&p.code, at)).collect();
        assert_eq!(changed, [0xe0]);
        assert_eq!(word(&on.0, 0xe0), 0x3800_0000);
        assert_ne!(off.1, on.1);
        assert_ne!(off.2, on.2);
    }
//~ end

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

//~ ray tracing
    /// A compute program of one sample of a 2D texture: `op` its first dword, `word0` the first
    /// word of its immediate sampler (s[24:27]).
    fn samples(op: u32, word0: u32) -> crate::native::NativeProgram {
        let mut code: Vec<u32> = [0x7E00_0280, 0x7E02_0280, 0x7E04_0280].into(); // v_mov_b32 v0..v2, 0
        let words = [0, 0, 0, 0, 0, 0, 0, 0, word0, 0xFFF << 12, 1 << 20 | 1 << 22 | 2 << 26, 0];
        for (s, w) in (16..).zip(words) {
            code.extend([0xBE80_03FF | s << 16, w]); // s_mov_b32 s<n>, literal
        }
        code.extend([op, 0x00C4_0000, 0xBF81_0000]); // v0, [v0,v1,v2], s[16:23], s[24:27]; s_endpgm
        let mut p = cs_program(false, [8, 8, 1]);
        p.vgprs = 4;
        p.code = code.iter().flat_map(|w| w.to_le_bytes()).collect();
        p
    }

    #[test]
    fn compare_reduction_changes_the_keys_of_comparing_reduced_samplers_alone() {
        const SAMPLE_LZ: u32 = 0xF09C_0108;
        const SAMPLE_C_LZ: u32 = 0xF0BC_0108;
        assert_eq!([None, Some("0"), Some("1"), Some(" 1 "), Some("on")].map(compare_reduction_from), [
            false, false, true, true, false
        ]);
        let names = |p: &crate::native::NativeProgram| {
            let p = crate::spill::build(p).expect("decodes");
            p.blocks.iter().flat_map(|b| &b.insts).map(|i| i.name()).collect::<Vec<_>>()
        };
        assert!(names(&samples(SAMPLE_LZ, 0)).contains(&"image_sample_lz"));
        assert!(names(&samples(SAMPLE_C_LZ, 0)).contains(&"image_sample_c_lz"));
        for (op, reduction, affected) in [
            (SAMPLE_C_LZ, 0, false),
            (SAMPLE_C_LZ, 1, true),
            (SAMPLE_C_LZ, 2, true),
            (SAMPLE_C_LZ, 3, false),
            (SAMPLE_LZ, 0, false),
            (SAMPLE_LZ, 1, false),
            (SAMPLE_LZ, 2, false),
        ] {
            let p = samples(op, 3 << 12 | reduction << 29);
            if op == SAMPLE_C_LZ {
                assert!(matches!(compared_samplers(&p), Some(Ok(s)) if s.len() == 1), "traced, not guessed");
            }
            let [off, on] = [false, true].map(|set| {
                let mut tags = Vec::new();
                let d = with_compare_reduction(set, || digest(0xDEAD_BEEF_CAFE_0001, &p, true, &mut tags));
                (d, tags.contains(&15))
            });
            assert_eq!(off, (NO_RULES, false));
            assert_eq!(on.1, affected, "{op:#x} reduction {reduction}");
            assert_eq!(on.0 != off.0, affected, "{op:#x} reduction {reduction}");
        }
    }

    /// The title's programs (not in the repository: read from the folders `LARP_COMPARE_CORPUS`
    /// names, by `;`, passed without it), on a host of 32-lane waves: which compare, with what
    /// samplers, and that the switch changes the key of the affected and the translation of no
    /// other. `LARP_COMPARE_FORMS` (hashes, by commas): the form each ends in, printed.
    #[test]
    fn compare_reduction_in_the_title_s_programs() {
        use std::collections::{BTreeMap, BTreeSet};
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let Some(dirs) = std::env::var_os("LARP_COMPARE_CORPUS") else { return };
        let mut files: BTreeMap<u64, (String, Vec<u8>)> = BTreeMap::new();
        for dir in std::env::split_paths(&dirs) {
            for entry in std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.path().is_file()) {
                let Ok(bytes) = std::fs::read(entry.path()) else { continue };
                let Ok(c) = Container::parse(&bytes) else { continue };
                let name = entry.file_name().to_string_lossy().into_owned();
                files.entry(hash(&c)).or_insert_with(|| (name, bytes));
            }
        }
        let files: Vec<_> = files.into_iter().collect();
        let forms = std::env::var("LARP_COMPARE_FORMS").unwrap_or_default();
        let forms: BTreeSet<u64> = forms.split(',').filter_map(|h| u64::from_str_radix(h.trim(), 16).ok()).collect();
        #[derive(Default)]
        struct Found {
            programs: usize,
            comparing: usize,
            translated: usize,
            kinds: BTreeMap<String, usize>,
            untraced: Vec<String>,
            affected: Vec<String>,
            lines: Vec<String>,
            wrong: Vec<String>,
        }
        let found = Mutex::new(Found::default());
        let next = AtomicUsize::new(0);
        super::super::set_host_max_wave(32);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    while let Some((h, (name, bytes))) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let c = Container::parse(bytes).unwrap();
                        let Ok(p) = super::super::translated_program(&c) else { continue };
                        let [off, on] = [false, true].map(|set| with_compare_reduction(set, || rules_for(bytes)));
                        let compared = compared_samplers(&p);
                        let affected = compares_reduced(&p);
                        // (the emission reads the switch for a sampler that compares, nowhere else)
                        let made = compared.is_some().then(|| {
                            [false, true].map(|set| with_compare_reduction(set, || super::super::translate(bytes)))
                        });
                        let form = forms.contains(h).then(|| {
                            let r = super::super::translate(bytes).map(|_| super::super::last_form());
                            format!("{h:016x} {name}: {r:?}, compares {}", compared.is_some())
                        });
                        let mut f = found.lock().unwrap();
                        f.programs += 1;
                        f.lines.extend(form);
                        if (off != on) != affected {
                            f.wrong.push(format!("{name}: key changed {}, affected {affected}", off != on));
                        }
                        if affected {
                            f.affected.push(name.clone());
                        }
                        match compared {
                            None => {}
                            Some(Err(e)) => f.untraced.push(format!("{name}: {e}")),
                            Some(Ok(sources)) => {
                                f.comparing += 1;
                                let kinds: BTreeSet<String> = sources
                                    .iter()
                                    .flat_map(|s| s.leaves())
                                    .map(|leaf| match leaf {
                                        crate::resource::Source::Constant(w) => {
                                            format!("immediate {w:08x?} reduction {}", w[0] >> 29 & 3)
                                        }
                                        _ => "descriptor".to_owned(),
                                    })
                                    .collect();
                                for k in kinds {
                                    *f.kinds.entry(k).or_default() += 1;
                                }
                            }
                        }
                        match made {
                            Some([Ok(a), Ok(b)]) => {
                                f.translated += 1;
                                if a.dxil != b.dxil || !affected && a != b {
                                    f.wrong.push(format!("{name}: another translation"));
                                }
                            }
                            Some([a, b]) if a.is_ok() != b.is_ok() => f.wrong.push(format!("{name}: one fails")),
                            _ => {}
                        }
                    }
                });
            }
        });
        super::super::set_host_max_wave(0);
        let f = found.into_inner().unwrap();
        eprintln!("{} programs, {} compare, {} of them translated both ways", f.programs, f.comparing, f.translated);
        eprintln!("samplers they compare with (programs): {:#?}", f.kinds);
        eprintln!("untraced {}: {:#?}", f.untraced.len(), f.untraced);
        eprintln!("affected {}: {:#?}", f.affected.len(), f.affected);
        for line in &f.lines {
            eprintln!("form {line}");
        }
        assert!(f.wrong.is_empty(), "{:#?}", f.wrong);
    }

    const SWITCHES_OFF: ShadowSwitches =
        ShadowSwitches { pairs: false, wavewide: false, loops_open: false, classifier_uint: 3 };

    /// The key of every program any table here names, and of one none does, under `set`.
    fn keys_under(set: ShadowSwitches) -> std::collections::BTreeMap<u64, [u8; 32]> {
        let p = cs_program(true, [64, 1, 1]);
        with_shadow_switches(set, || {
            WHOLE
                .iter()
                .map(|e| e.0)
                .chain(STRIPPED_GONE.iter().copied())
                .chain(LOOP_SKIPS.iter().copied())
                .chain(IDLE_LDS_READS.iter().copied())
                .chain(ALIKE.iter().copied())
                .chain(DECAL_CB)
                .chain(SHADOW_PAIRS)
                .chain(TILE_FLAGS)
                .chain([0xDEAD_BEEF_CAFE_0001])
                .map(|h| (h, rules_digest(h, Some(&p), Rules::default(), true, &D_ALIKE, &D_OWN_BITS, None)))
                .collect()
        })
    }

    fn changed(set: ShadowSwitches) -> std::collections::BTreeSet<u64> {
        let (off, on) = (keys_under(SWITCHES_OFF), keys_under(set));
        off.iter().filter(|(h, key)| on[h] != **key).map(|(h, _)| *h).collect()
    }

    #[test]
    fn each_shadow_switch_changes_the_keys_of_its_programs_alone() {
        let six: std::collections::BTreeSet<u64> = SHADOW_PAIRS.into();
        let off = SWITCHES_OFF;
        assert_eq!(changed(off), [].into());
        assert_eq!(changed(ShadowSwitches { pairs: true, ..off }), six);
        assert_eq!(changed(ShadowSwitches { wavewide: true, ..off }), six);
        assert_eq!(changed(ShadowSwitches { loops_open: true, ..off }), six);
        assert_eq!(changed(ShadowSwitches { classifier_uint: 0, ..off }), TILE_FLAGS[..3].iter().copied().collect());
        assert_eq!(changed(ShadowSwitches { classifier_uint: 12, ..off }), TILE_FLAGS[3..].iter().copied().collect());
        // and no two settings share a key of one of the six
        let mut seen = std::collections::HashSet::new();
        for set in [
            off,
            ShadowSwitches { pairs: true, ..off },
            ShadowSwitches { wavewide: true, ..off },
            ShadowSwitches { loops_open: true, ..off },
        ] {
            assert!(seen.insert(keys_under(set)[&SHADOW_PAIRS[0]]), "{set:?}");
        }
    }

    #[test]
    fn the_shadow_switches_choose_forms_for_the_six_alone() {
        let off = SWITCHES_OFF;
        let rule = |set, h| with_shadow_switches(set, || rule_of(h));
        const OTHER: u64 = 0xd7db57731ada919b;
        for h in SHADOW_PAIRS {
            assert_eq!(rule(off, h), None, "{h:016x}");
            assert_eq!(rule(ShadowSwitches { pairs: true, ..off }, h), Some(Rule::LanePairs));
            assert_eq!(rule(ShadowSwitches { pairs: true, wavewide: true, ..off }, h), Some(Rule::WaveWide));
            // (open loops are no rule: the forms without skips are tried as ever)
            let open = ShadowSwitches { loops_open: true, ..off };
            assert_eq!(rule(open, h), None);
            assert!(with_shadow_switches(open, || loops_open_of(h)));
            assert!(!with_shadow_switches(off, || loops_open_of(h)));
            assert!(STRIPPED_GONE.contains(&h), "its marks end the loops: {h:016x}");
        }
        let all = ShadowSwitches { pairs: true, wavewide: true, loops_open: true, classifier_uint: 12 };
        assert_eq!(rule(all, OTHER), rule(off, OTHER));
        assert!(!with_shadow_switches(all, || loops_open_of(OTHER)));
    }

    #[test]
    fn classifier_uint_takes_none_three_or_twelve() {
        for (v, n) in [(None, 3), (Some("0"), 0), (Some(" 3 "), 3), (Some("12"), 12), (Some("1"), 3), (Some(""), 3)] {
            assert_eq!(classifier_uint_from(v), n, "{v:?}");
        }
        for n in [0u8, 3, 12] {
            let set = ShadowSwitches { classifier_uint: n, ..SWITCHES_OFF };
            let uint: Vec<u64> = with_shadow_switches(set, || {
                TILE_FLAGS.into_iter().filter(|&h| lowering_of(h).uint_buffer == Some((4, 480))).collect()
            });
            assert_eq!(uint, TILE_FLAGS[..usize::from(n)]);
        }
    }

//~ end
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
