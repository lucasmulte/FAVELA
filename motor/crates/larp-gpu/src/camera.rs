//! FAVELA (19/12/2026): the camera's screen effects the player may leave
//! out, each kept as the title has it unless asked otherwise: the vignette
//! (`vignette`), the dark screen edges (`dark_edges`), the heat haze
//! (`heat_haze`) and the depth of field (`depth_of_field`). (The vignette of
//! aiming and speed is the title's own code's, `larp_hle::mechanics`.)
//!
//! A program of the title's that makes one of them is taken in with that
//! part left out, before anything here sees it: the few instruction words
//! that switch the effect are changed in its console code, and the container
//! is written again around it ([`rewrite`]). To the rest of the layer it is
//! another program, with a content hash, a translation and pipelines of its
//! own. So the translator and its cache's key are untouched, every other
//! program keeps its translation whatever the options, and with every effect
//! kept nothing is looked at ([`without`] returns at its first line).
//!
//! The programs are known by their shape, not by a hash: each change is made
//! only where the code has exactly what is looked for, and a program with a
//! code rule of its own (`larp_shader::emit`'s rules by hash, keyed by the code
//! as stored) is left whole. Where the effects are in the title's programs
//! (the vignette's weight at constant 544, the haze's strength at 0x118, the
//! gradients' constants at 0x290 and 0x2D0, the circle of confusion's clamp
//! to 23 pixels) is known from Darner's `postfx.rs` (TrustNo1, GPL-3.0, after
//! VIda and ZiZc3's VI-Patch) as released in skuza-oss/vodka; the code here
//! is ours.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use larp_shader::gfx10::{self, Instruction};
use larp_shader::native::{HwStage, NativeProgram, StageIo};

/// An effect the player may leave out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Effect {
    Vignette = 1,
    DarkEdges = 2,
    HeatHaze = 4,
    DepthOfField = 8,
}

/// The effects left out, as bits of [`Effect`].
static OUT: AtomicU8 = AtomicU8::new(0);
/// [`OUT`] as it was at the title's first program: fixed for the run.
static TAKEN: OnceLock<u8> = OnceLock::new();
/// The programs changed so far.
static CHANGED: AtomicU32 = AtomicU32::new(0);

/// The settings keep `effect` or leave it out. Call before the title makes
/// its first pipeline; later it waits for the next start.
pub fn ask(effect: Effect, kept: bool) {
    if kept {
        OUT.fetch_and(!(effect as u8), Ordering::Relaxed);
    } else {
        OUT.fetch_or(effect as u8, Ordering::Relaxed);
    }
}

fn taken() -> u8 {
    *TAKEN.get_or_init(|| {
        let out = OUT.load(Ordering::Relaxed);
        if out != 0 {
            let has = |e: Effect| out & e as u8 == 0;
            tracing::info!(
                target: "larp_gpu::host",
                vignette = has(Effect::Vignette),
                dark_edges = has(Effect::DarkEdges),
                heat_haze = has(Effect::HeatHaze),
                depth_of_field = has(Effect::DepthOfField),
                "camera: screen effects left out of the title's programs (vignette, dark_edges, heat_haze, depth_of_field)"
            );
        }
        out
    })
}

/// The container `bytes` of a program without the effects asked out, if it
/// makes one of them; none for any other, and at once with none asked out.
pub(crate) fn without(bytes: &[u8]) -> Option<Vec<u8>> {
    let out = taken();
    if out == 0 {
        return None;
    }
    let (new, words) = change(bytes, out)?;
    let nth = CHANGED.fetch_add(1, Ordering::Relaxed) + 1;
    tracing::info!(
        target: "larp_gpu::host",
        nth,
        program = crate::pipeline::entry_name(bytes).unwrap_or("?"),
        words,
        "camera: a program taken in without its screen effects"
    );
    Some(new)
}

/// Whether `bytes` has any of `names`.
fn named(bytes: &[u8], names: &[&str]) -> bool {
    names.iter().any(|n| bytes.windows(n.len()).any(|w| w == n.as_bytes()))
}

/// The largest container looked at: the programs here are 2 to 9 KB.
const MOST: usize = 32 << 10;

/// `bytes` with the effects `out` left out, and how many words of code that
/// changed.
fn change(bytes: &[u8], out: u8) -> Option<(Vec<u8>, usize)> {
    if bytes.len() > MOST {
        return None;
    }
    let asked = |e: Effect, names: &[&str]| out & e as u8 != 0 && named(bytes, names);
    let vignette = asked(Effect::Vignette, &["PS_Composite", "PS_LateComposite"]);
    let edges = asked(Effect::DarkEdges, &["PS_Composite", "ComputeLuminanceBilateralGrid"]);
    let haze = asked(Effect::HeatHaze, &["HeatHaze"]);
    let dof = asked(Effect::DepthOfField, &["CoC", "DOFAware", "DOF2", "PS_Composite", "TileDownsample", "Downsample8x8"]);
    if !(vignette || edges || haze || dof) {
        return None;
    }
    rewrite(bytes, |native| {
        if ruled(native) {
            return Vec::new();
        }
        let Ok(code) = gfx10::decode(&native.code) else { return Vec::new() };
        let mut words = Vec::new();
        if vignette && native.stage == HwStage::Ps {
            words.extend(skip_vignette(&code));
        }
        if edges {
            words.extend(flat_edges(&code, native.stage));
        }
        if haze {
            words.extend(match native.stage {
                HwStage::Ps => skip_haze_pixels(&code),
                HwStage::Cs => skip_haze_scattering(&code),
                _ => None,
            });
        }
        if dof && matches!(native.stage, HwStage::Ps | HwStage::Cs) {
            words.extend(no_blur(&code));
        }
        words
    })
}

/// Whether a code rule by hash applies to `native`: its code as it is
/// translated then differs from the code as stored outside the pixel
/// programs' export patches.
fn ruled(native: &NativeProgram) -> bool {
    let mut as_run = native.patched_code();
    if let StageIo::Ps { patches, .. } = &native.io {
        for p in patches {
            let (at, n) = (p.offset as usize * 4, p.code.len() * 4);
            let Some(stored) = native.code.get(at..at + n) else { return true };
            as_run[at..at + n].copy_from_slice(stored);
        }
    }
    as_run != native.code
}

/// A changed word: its byte offset in the code, and the word.
type Word = (usize, u32);

const NOP: u32 = 0xBF80_0000;
/// `s_branch` (the displacement in the low half).
const BRANCH: u32 = 0xBF82_0000;
const CBRANCH_SCC1: u32 = 0xBF85;
const CBRANCH_VCCNZ: u32 = 0xBF87;
const CBRANCH_EXECZ: u32 = 0xBF88;

fn word(i: &Instruction, n: usize) -> u32 {
    i.words.get(n).copied().unwrap_or(0)
}

/// The first register `i` loads into, if it is an `s_buffer_load` of `dwords`
/// at the plain byte offset `at`.
fn loads(i: &Instruction, dwords: u32, at: u32) -> Option<u32> {
    let (w0, w1) = (word(i, 0), word(i, 1));
    // s_buffer_load_dword is 8, x2 9, x4 10, x8 11, x16 12; no register added (soffset null).
    let op = 8 + dwords.trailing_zeros();
    (i.words.len() == 2 && w0 >> 26 == 0x3D && (w0 >> 18) & 0xFF == op && w1 & 0x1F_FFFF == at && w1 >> 25 == 0x7D).then_some((w0 >> 6) & 0x7F)
}

/// A forward conditional branch of `i` of the kind `kind`: its displacement.
fn forward(i: &Instruction, kind: u32) -> Option<u32> {
    let w = word(i, 0);
    let by = w & 0xFFFF;
    (i.words.len() == 1 && w >> 16 == kind && by > 0 && by < 0x8000).then_some(by)
}

/// The vignette: the composites skip the whole of it where the fourth of the
/// constants at 544 (its weight) is 0: `s_cmp_eq_u32 weight, 0` and a
/// branch over it. The branch is always taken.
fn skip_vignette(code: &[Instruction]) -> Option<Word> {
    code.iter().enumerate().find_map(|(n, i)| {
        let weight = loads(i, 4, 544)? + 3;
        // (s_cmp_eq_u32 weight, 0)
        let next = &code[n + 1..code.len().min(n + 8)];
        let at = next.iter().position(|i| i.words == [0xBF06_0000 | 0x80 << 8 | weight])?;
        let branch = next.get(at + 1)?;
        Some((branch.offset, BRANCH | forward(branch, CBRANCH_SCC1)?))
    })
}

/// The heat haze of the early composites: they skip the bent coordinates
/// where the haze's two strengths (constants at 0x118) are 0, with the plain
/// ones already in place: that branch is always taken.
fn skip_haze_pixels(code: &[Instruction]) -> Option<Word> {
    let n = code.iter().position(|i| loads(i, 2, 0x118).is_some())?;
    let next = &code[n + 1..code.len().min(n + 14)];
    let branch = next.iter().find(|i| word(i, 0) >> 16 == CBRANCH_VCCNZ)?;
    let by = forward(branch, CBRANCH_VCCNZ)?;
    // (Nothing that jumps between the two, and a whole block skipped.)
    let plain = next.iter().take_while(|i| i.offset < branch.offset).all(|i| !(0xBF82..=0xBF89).contains(&(word(i, 0) >> 16)));
    (plain && by >= 32).then_some((branch.offset, BRANCH | by))
}

/// The heat haze of the two programs that lay the air's light over the
/// picture: each lane either takes a haze of 0 (a short side: `v_mov_b32 h, 0`)
/// or works it out (the long side after it). Every lane takes the short one.
fn skip_haze_scattering(code: &[Instruction]) -> Option<Word> {
    code.windows(6).find_map(|w| {
        let [guard, over, zero, _, turn, long] = w else { return None };
        // s_cbranch_execz over the short side; v_mov_b32 h, 0; s_waitcnt; s_andn2_b64 exec, ..;
        // s_cbranch_execz over the long one.
        let shape = word(over, 0) == CBRANCH_EXECZ << 16 | 2
            && zero.words.len() == 1
            && word(zero, 0) & 0xFE01_FFFF == 0x7E00_0280
            && word(&w[3], 0) >> 16 == 0xBF8C
            && turn.name() == Some("s_andn2_b64")
            && (word(turn, 0) >> 16) & 0x7F == 0x7E
            && forward(long, CBRANCH_EXECZ)? >= 0x100;
        if !shape || guard.words.len() != 1 {
            return None;
        }
        match word(guard, 0) {
            // s_and_saveexec_b64 s, vcc: s_mov_b64 s, exec (the lanes as they are).
            g if g & 0xFF80_FFFF == 0xBE80_246A => Some((guard.offset, 0xBE80_047E | g & 0x007F_0000)),
            // v_cmpx_eq_u32 0, v: none turned off.
            g if g & 0xFFFE_01FF == 0x7DA4_0080 => Some((guard.offset, NOP)),
            _ => None,
        }
    })
}

/// The depth of field: the programs that work out how far a pixel is out of
/// focus end with a clamp to 23 pixels, `v_med3_f32 coc, x, low, 23.0`, `low`
/// -23.0 or 0. Each gives 0 instead: everything in focus.
fn no_blur(code: &[Instruction]) -> Vec<Word> {
    const MOST: u32 = 0x41B8_0000; // 23.0
    const LEAST: u32 = 0xC1B8_0000; // -23.0
    const LITERAL: u32 = 0xFF;
    let mut holds_least = [false; 128];
    let mut out = Vec::new();
    for i in code {
        match *i.words.as_slice() {
            // s_mov_b32 s, literal
            [w, v] if w & 0xFF80_FFFF == 0xBE80_03FF => holds_least[((w >> 16) & 0x7F) as usize] = v == LEAST,
            // v_med3_f32 (no modifier), its last operand the literal 23.0
            [w0, w1, MOST] if w0 >> 8 == 0x00D5_5700 && w1 >> 27 == 0 && (w1 >> 18) & 0x1FF == LITERAL => {
                let low = (w1 >> 9) & 0x1FF;
                if low == 0x80 || holds_least.get(low as usize).is_some_and(|&h| h) {
                    // v_mov_b32 coc, 0
                    out.extend([(i.offset, 0x7E00_0280 | (w0 & 0xFF) << 17), (i.offset + 4, NOP), (i.offset + 8, NOP)]);
                }
            }
            _ => {}
        }
    }
    out
}

/// What last wrote a vector register, for [`flat_edges`].
#[derive(Clone, Copy, PartialEq)]
enum Wrote {
    Other,
    /// A step of a lerp on this register (a one-word `v_fmac_f32`).
    Lerp(u32),
    /// A picture's sample.
    Sample,
    /// The colour times the first gradient.
    Once(usize),
}

/// The dark screen edges (the gradient from top to bottom and the one from
/// side to side of the time of day's, `postfx_grad_*`): the scene's colour is
/// multiplied by the one and then by the other, a channel at a time, in six
/// one-word `v_mul_legacy_f32`. In the composites the gradients are lerped on
/// the pixel's height and width from the constants at 0x290 and 0x2D0 (the
/// place bent first in those with a lens's distortion); in the grid the local exposure is looked up in, on the place of a
/// point of it, over a sample of the scene. Both must lose them together: the
/// exposure is looked up by the brightness after the gradient. Each multiply
/// becomes one by 1.0. Not exactly three pairs: nothing.
fn flat_edges(code: &[Instruction], stage: HwStage) -> Vec<Word> {
    let range = match stage {
        HwStage::Ps => {
            // (The two loads come in either order.)
            let at = |offset: u32| code.iter().position(|i| loads(i, 16, offset).is_some());
            let (Some(a), Some(b)) = (at(0x290), at(0x2D0)) else { return Vec::new() };
            let (first, second) = (a.min(b), a.max(b));
            let end = code[second..].iter().position(|i| word(i, 0) >> 16 == CBRANCH_SCC1);
            first..end.map_or(code.len(), |n| second + n)
        }
        HwStage::Cs => 0..code.len(),
        _ => return Vec::new(),
    };
    let composite = stage == HwStage::Ps;
    let mut wrote = [Wrote::Other; 256];
    // (the instruction, its colour or product, the register its gradient is lerped on)
    let mut once: Vec<(Word, u32)> = Vec::new();
    let mut twice: Vec<(Word, u32, usize)> = Vec::new();
    for i in &code[range] {
        let w = word(i, 0);
        let (to, a, b) = ((w >> 17) & 0xFF, w & 0x1FF, (w >> 9) & 0xFF);
        if i.words.len() == 1 && w >> 25 == 0x07 && a >= 0x100 {
            // v_mul_legacy_f32 to, va, vb
            let pair = [(a - 0x100, b), (b, a - 0x100)];
            let by_one = |keep: u32| (i.offset, 0x07 << 25 | to << 17 | keep << 9 | 0xF2);
            let first = pair.iter().find_map(|&(g, c)| match (wrote[g as usize], wrote[c as usize]) {
                (Wrote::Lerp(on), Wrote::Sample) if !composite => Some((c, on)),
                (Wrote::Lerp(on), Wrote::Sample | Wrote::Other) if composite => Some((c, on)),
                _ => None,
            });
            let second = pair.iter().find_map(|&(p, g)| match (wrote[p as usize], wrote[g as usize]) {
                (Wrote::Once(n), Wrote::Lerp(on)) => Some((p, on, n)),
                _ => None,
            });
            wrote[to as usize] = Wrote::Other;
            if let Some((product, on, n)) = second {
                twice.push((by_one(product), on, n));
            } else if let Some((colour, on)) = first {
                wrote[to as usize] = Wrote::Once(once.len());
                once.push((by_one(colour), on));
            }
            continue;
        }
        for (register, what) in writes(i) {
            if let Some(slot) = wrote.get_mut(register as usize) {
                *slot = what;
            }
        }
    }
    // The first multiplies that a second one goes on from: one for each channel, all on one
    // register, and the second ones all on another.
    let mut firsts: Vec<usize> = twice.iter().map(|t| t.2).collect();
    firsts.sort_unstable();
    firsts.dedup();
    if twice.len() != 3 || firsts.len() != 3 {
        return Vec::new();
    }
    let (down, across) = (once[firsts[0]].1, twice[0].1);
    if down == across || firsts.iter().any(|&n| once[n].1 != down) || twice.iter().any(|t| t.1 != across) {
        return Vec::new();
    }
    firsts.into_iter().map(|n| once[n].0).chain(twice.into_iter().map(|t| t.0)).collect()
}

/// The vector registers `i` may write, and what that makes of them. A load
/// counts as four registers, so that a doubt is never a match.
fn writes(i: &Instruction) -> Vec<(u32, Wrote)> {
    let (w, w1) = (word(i, 0), word(i, 1));
    let run = |from: u32, n: u32, what: Wrote| (from..from + n).map(|r| (r, what)).collect::<Vec<_>>();
    if w >> 31 == 0 {
        return match w >> 25 {
            0x3E => Vec::new(),                        // a compare: no vector register
            0x3F if (w >> 9) & 0xFF == 2 => Vec::new(), // v_readfirstlane_b32
            0x2B if i.words.len() == 1 => run((w >> 17) & 0xFF, 1, Wrote::Lerp((w >> 9) & 0xFF)),
            _ => run((w >> 17) & 0xFF, 1, Wrote::Other),
        };
    }
    match w >> 26 {
        // VOP3: a compare (below 0x100) writes no vector register; the few of 64 bits write two.
        0x35 => match (w >> 16) & 0x3FF {
            0..0x100 => Vec::new(),
            0x14C | 0x14D | 0x164..=0x168 | 0x174..=0x177 | 0x2FF..=0x301 => run(w & 0xFF, 2, Wrote::Other),
            _ => run(w & 0xFF, 1, Wrote::Other),
        },
        0x33 => run(w & 0xFF, 1, Wrote::Other),
        0x32 => run((w >> 18) & 0xFF, 1, Wrote::Other),
        0x3C => run((w1 >> 8) & 0xFF, ((w >> 8) & 0xF).count_ones().max(1), Wrote::Sample),
        0x38 | 0x3A => run((w1 >> 8) & 0xFF, 4, Wrote::Other),
        0x36 | 0x37 => run(w1 >> 24, 4, Wrote::Other),
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// The container written again.

const PART: &[u8; 4] = b"DXIL";
/// In the DXIL part: the console's table of entries (its kind, offset and
/// size each), the kind of the native code's, and its blob's header.
const TABLE: usize = 0x18;
const NATIVE: u32 = 0x0D;
const BLOB_HEADER: usize = 0x18;

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The container `bytes` with the words `find` gives changed in the code of
/// each native program in it, and how many those are; none when there are
/// none, or the container is not laid out as known. The native blob (a zlib
/// stream) is put at the end of its part, its data stored as it is, and the
/// table points there; every other byte of every part stays.
fn rewrite(bytes: &[u8], find: impl Fn(&NativeProgram) -> Vec<Word>) -> Option<(Vec<u8>, usize)> {
    let count = u32_at(bytes, 0x1C)? as usize;
    let total = u32_at(bytes, 0x18)? as usize;
    let bytes = bytes.get(..total)?;
    let offsets: Vec<usize> = (0..count.min(64)).map(|n| u32_at(bytes, 0x20 + 4 * n).map(|v| v as usize)).collect::<Option<_>>()?;
    let at = *offsets.iter().find(|&&o| bytes.get(o..o + 4) == Some(PART))?;
    let size = u32_at(bytes, at + 4)? as usize;
    let mut part = bytes.get(at + 8..at + 8 + size)?.to_vec();
    if part.get(TABLE..TABLE + 4) != Some(b"XDAT") {
        return None;
    }
    let programs = larp_shader::native_programs(&part).ok()?;
    let changes: Vec<(&NativeProgram, Vec<Word>)> = programs.iter().map(|p| (p, find(p))).filter(|(_, w)| !w.is_empty()).collect();
    if changes.is_empty() {
        return None;
    }
    let mut changed = 0;
    for n in 0..(u32_at(&part, TABLE + 4)? as usize).min(64) {
        let entry = TABLE + 12 + 12 * n;
        if u32_at(&part, entry)? != NATIVE {
            continue;
        }
        let (from, len) = (u32_at(&part, entry + 4)? as usize, u32_at(&part, entry + 8)? as usize);
        let blob = part.get(from..from + len)?;
        let mut data = inflate(blob)?;
        let mut touched = false;
        for (program, words) in &changes {
            // The code as it is in the blob: there once, or the blob is not as known.
            let mut places = data.windows(program.code.len()).enumerate().filter(|(_, w)| *w == program.code).map(|(p, _)| p);
            let Some(place) = places.next() else { continue };
            if places.next().is_some() {
                return None;
            }
            drop(places);
            for &(offset, word) in words {
                data.get_mut(place + offset..place + offset + 4)?.copy_from_slice(&word.to_le_bytes());
            }
            (touched, changed) = (true, changed + words.len());
        }
        if !touched {
            continue;
        }
        let stream = stored(&data);
        let mut new = blob.get(..BLOB_HEADER)?.to_vec();
        new[8..16].copy_from_slice(&(stream.len() as u64).to_le_bytes());
        new.extend(stream);
        part.resize(part.len().next_multiple_of(4), 0);
        let to = part.len() as u32;
        part[entry + 4..entry + 8].copy_from_slice(&to.to_le_bytes());
        part[entry + 8..entry + 12].copy_from_slice(&(new.len() as u32).to_le_bytes());
        part.extend(new);
        part.resize(part.len().next_multiple_of(4), 0);
    }
    if changed == 0 {
        return None;
    }
    let grown = part.len() - size;
    let mut out = bytes[..at + 4].to_vec();
    out.extend((part.len() as u32).to_le_bytes());
    out.extend(&part);
    out.extend(&bytes[at + 8 + size..]);
    let end = out.len() as u32;
    out[0x18..0x1C].copy_from_slice(&end.to_le_bytes());
    for (n, &o) in offsets.iter().enumerate() {
        if o > at {
            out[0x20 + 4 * n..0x24 + 4 * n].copy_from_slice(&((o + grown) as u32).to_le_bytes());
        }
    }
    Some((out, changed))
}

/// The data of a native blob.
fn inflate(blob: &[u8]) -> Option<Vec<u8>> {
    if blob.get(..4) != Some(b"XBCH") {
        return None;
    }
    let packed = usize::try_from(u64::from_le_bytes(blob.get(8..16)?.try_into().ok()?)).ok()?;
    let whole = usize::try_from(u64::from_le_bytes(blob.get(16..24)?.try_into().ok()?)).ok()?;
    let stream = blob.get(BLOB_HEADER..BLOB_HEADER.checked_add(packed)?)?;
    if whole > 16 << 20 {
        return None;
    }
    let mut out = vec![0; whole];
    let mut state = zlib_rs::Inflate::new(true, 15);
    state.decompress(stream, &mut out, zlib_rs::InflateFlush::Finish).ok()?;
    (state.total_out() as usize == whole).then_some(out)
}

/// `data` as a zlib stream of stored blocks.
fn stored(data: &[u8]) -> Vec<u8> {
    const BLOCK: usize = 0xFFFF;
    let mut out = vec![0x78, 0x01];
    let blocks = data.len().div_ceil(BLOCK).max(1);
    for n in 0..blocks {
        let block = &data[n * BLOCK..data.len().min((n + 1) * BLOCK)];
        let len = block.len() as u16;
        out.push(u8::from(n + 1 == blocks));
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in data {
        a = (a + u32::from(v)) % 65_521;
        b = (b + a) % 65_521;
    }
    out.extend((b << 16 | a).to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Code written here by hand, in the shapes looked for.
    const END: u32 = 0xBF81_0000;
    const WAIT: u32 = 0xBF8C_0000;

    fn decoded(words: &[u32]) -> Vec<Instruction> {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        gfx10::decode(&bytes).expect("it decodes")
    }

    /// `s_buffer_load` of `dwords` at `at` into `to`.
    fn load(dwords: u32, to: u32, at: u32) -> [u32; 2] {
        [0xF400_0000 | (8 + dwords.trailing_zeros()) << 18 | to << 6, 0xFA00_0000 | at]
    }

    fn vop2(op: u32, to: u32, a: u32, b: u32) -> u32 {
        op << 25 | to << 17 | b << 9 | (0x100 + a)
    }

    #[test]
    fn the_vignettes_branch_is_always_taken() {
        let mut code = load(4, 8, 544).to_vec();
        code.extend([WAIT, 0xBF06_800B, 0xBF85_0005, NOP, NOP, NOP, NOP, NOP, END]);
        assert_eq!(skip_vignette(&decoded(&code)), Some((16, 0xBF82_0005)));
        // Another constant, or another register compared: nothing.
        let mut other = code.clone();
        other[1] = 0xFA00_0000 | 560;
        assert_eq!(skip_vignette(&decoded(&other)), None);
        let mut other = code;
        other[3] = 0xBF06_800A;
        assert_eq!(skip_vignette(&decoded(&other)), None);
    }

    #[test]
    fn the_circle_of_confusion_is_zero_only_where_the_clamp_is_its_own() {
        let code = [
            0xBE88_03FF, 0xC1B8_0000, // s8 = -23.0
            0xD557_0001, 0x03FC_1102, 0x41B8_0000, // v1 = med3(v2, s8, 23.0)
            0xD557_0007, 0x03FD_0107, 0x41B8_0000, // v7 = med3(v7, 0, 23.0)
            0xD557_0002, 0x03FC_1302, 0x41B8_0000, // v2 = med3(v2, s9, 23.0): s9 is not known
            END,
        ];
        assert_eq!(
            no_blur(&decoded(&code)),
            [(8, 0x7E02_0280), (12, NOP), (16, NOP), (20, 0x7E0E_0280), (24, NOP), (28, NOP)]
        );
    }

    #[test]
    fn the_two_gradients_are_taken_out_together_or_not_at_all() {
        // The grid's: a sample into v0..v2, gradients lerped on v20 (v10..v12) and on v21
        // (v13..v15), each channel times the one and then the other.
        let mut code = vec![0xF080_0708, 0x0061_0000];
        for c in 0..3 {
            code.push(vop2(0x2B, 10 + c, 30, 20));
            code.push(vop2(0x2B, 13 + c, 30, 21));
        }
        for c in 0..3 {
            code.push(vop2(7, c, 10 + c, c));
        }
        for c in 0..3 {
            code.push(vop2(7, c, 13 + c, c));
        }
        code.push(END);
        let words = flat_edges(&decoded(&code), HwStage::Cs);
        assert_eq!(words.len(), 6);
        // Each a multiply of the colour's own register by 1.0.
        for (n, &(at, w)) in words.iter().enumerate() {
            assert_eq!((at, w & 0x1FF, w >> 25), (8 + 24 + 4 * n, 0xF2, 7));
            assert_eq!((w >> 9) & 0xFF, (w >> 17) & 0xFF);
        }
        let mut short = code;
        short.remove(short.len() - 2);
        assert!(flat_edges(&decoded(&short), HwStage::Cs).is_empty(), "five of six: left alone");
    }

    #[test]
    fn a_stream_of_stored_blocks_inflates_to_its_data() {
        for n in [1usize, 1000, 65_535, 65_536, 200_000] {
            let data: Vec<u8> = (0..n).map(|i| (i * 31 % 251) as u8).collect();
            let stream = stored(&data);
            let mut blob = b"XBCH".to_vec();
            blob.extend(3u32.to_le_bytes());
            blob.extend((stream.len() as u64).to_le_bytes());
            blob.extend((n as u64).to_le_bytes());
            blob.extend(stream);
            assert!(inflate(&blob).is_some_and(|d| d == data), "{n}");
        }
    }

    #[test]
    fn with_every_effect_kept_no_program_is_looked_at() {
        assert_eq!(change(b"DXBC PS_Composite", 0), None);
        assert_eq!(change(b"PS_Other", 15), None);
    }

    /// Every program of a run of the player's own (`LARP_CAMERA_SHADERS`: its
    /// `created-shaders.bin`, only read): what each effect changes, that the new
    /// container has the same programs but for those words, and that it
    /// translates.
    #[test]
    #[ignore = "reads the player's own shaders (LARP_CAMERA_SHADERS); CPU only"]
    fn the_titles_programs_lose_each_effect_and_still_translate() {
        let file = std::fs::read(std::env::var_os("LARP_CAMERA_SHADERS").expect("LARP_CAMERA_SHADERS")).unwrap();
        let mut at = file.windows(4).position(|w| w == b"DXBC").expect("a container") - 4;
        let mut found = [0usize; 4];
        while let Some(len) = u32_at(&file, at) {
            let Some(bytes) = file.get(at + 4..at + 4 + len as usize) else { break };
            at += 4 + len as usize;
            for (n, effect) in [Effect::Vignette, Effect::DarkEdges, Effect::HeatHaze, Effect::DepthOfField].into_iter().enumerate() {
                let Some((new, words)) = change(bytes, effect as u8) else { continue };
                found[n] += 1;
                let of = |b: &[u8]| {
                    let c = larp_shader::Container::parse(b).expect("it parses");
                    larp_shader::native_programs(c.part(larp_shader::FourCC::DXIL).unwrap().data).expect("its programs")
                };
                let (before, after) = (of(bytes), of(&new));
                assert_eq!(before.len(), after.len());
                let differ: usize =
                    before.iter().zip(&after).map(|(a, b)| a.code.chunks(4).zip(b.code.chunks(4)).filter(|(x, y)| x != y).count()).sum();
                let host = larp_shader::emit::translate(&new).map(|h| h.dxil.len());
                println!("{effect:?}: {} words {words} differ {differ} translated {host:?}", crate::pipeline::entry_name(bytes).unwrap_or("?"));
                assert!(differ > 0 && differ <= words && host.is_ok());
            }
        }
        println!("vignette {} dark edges {} heat haze {} depth of field {}", found[0], found[1], found[2], found[3]);
        assert!(found.iter().all(|&n| n > 0), "{found:?}");
        // The exposure's grid without its gradient and the composites with it (or the other way) show
        // blocks: every composite that has the vignette but the late one (it has no gradient), and the grid.
        assert_eq!(found[1], found[0], "dark edges: the twelve composites and the grid");
    }
}
