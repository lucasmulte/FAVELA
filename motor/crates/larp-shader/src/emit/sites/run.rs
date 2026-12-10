//! A small machine that runs a walk's console code on a made-up structure, for
//! [`super::find`]: 32 lanes of registers, the walk's LDS stack, the structure's memory, and
//! node tests whose results the scene names.
//!
//! Each register dword carries whether it depends on a value of the title the machine does
//! not know ([`TITLE`]): such a value may pass through the walk (what a candidate body keeps
//! between its runs), but an address, a branch or EXEC made from one stops the run. An
//! instruction not modelled here stops it too.

use std::collections::HashMap;

use crate::gfx10::{Fields, NULL, Operand, Sdwa, Valu};
use crate::ir::{EXEC, Exit, Inst, Program, VCC};

/// Lanes of a wave (a wave64 program's runs keep its lanes from 32 on out of EXEC:
/// [`Machine::wave64`]).
pub(super) const LANES: usize = 32;

/// A dword with its mark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Word {
    pub v: u32,
    pub mark: u8,
}

/// The mark of a dword that depends on a value of the title the machine does not know.
pub(super) const TITLE: u8 = 1;

pub(super) fn word(v: u32) -> Word {
    Word { v, mark: 0 }
}

/// The structure a run walks: its dwords by address, and what a node test gives for a node
/// by the node's address (an eighth of the structure's address plus the node pointer).
#[derive(Debug, Clone, Default)]
pub(super) struct Scene {
    pub memory: HashMap<u64, u32>,
    pub nodes: HashMap<u64, [u32; 4]>,
}

/// Why a run stopped short of the block it was to end at, and the instruction it stopped at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stop {
    pub why: String,
    pub at: (usize, usize),
}

#[derive(Debug, Clone)]
pub(super) struct Machine {
    pub s: Vec<Word>,
    pub scc: Word,
    pub v: Vec<[Word; LANES]>,
    lds: HashMap<u32, Word>,
    /// A wave64 program's machine: still [`LANES`] lanes, the others (32 to 63) never in EXEC.
    /// EXEC is the pair from `s[EXEC]` on, its high dword held at a known 0 ([`Machine::of`]);
    /// a run that would set a lane there stops. Lane masks are pairs, a compare's high dword 0.
    pub wave64: bool,
}

fn float(v: u32) -> f32 {
    f32::from_bits(v)
}

impl Machine {
    /// A wave32 program's machine.
    #[allow(dead_code)]
    pub(super) fn new() -> Self {
        Self::of(false)
    }

    /// The machine of a wave32 or a wave64 program.
    pub(super) fn of(wave64: bool) -> Self {
        let unknown = Word { v: 0x5A5A_5A5A, mark: TITLE };
        let mut m = Machine { s: vec![unknown; 256], scc: unknown, v: vec![[unknown; LANES]; 256], lds: HashMap::new(), wave64 };
        if wave64 {
            m.s[usize::from(EXEC) + 1] = word(0);
        }
        m
    }

    pub(super) fn exec(&self) -> u32 {
        self.s[usize::from(EXEC)].v
    }

    /// The lane mask from `s[r]` on as a test for no lane reads it: its dword, or both dwords
    /// of a wave64 program's pair OR'd together, with their marks.
    fn any(&self, r: u8) -> Word {
        let lo = self.s[usize::from(r)];
        if !self.wave64 {
            return lo;
        }
        let hi = self.s[usize::from(r) + 1];
        Word { v: lo.v | hi.v, mark: lo.mark | hi.mark }
    }

    fn special(&self, code: u8) -> Word {
        let empty = |w: Word| Word { v: u32::from(w.v == 0), mark: w.mark };
        match code {
            128..=192 => word(u32::from(code - 128)),
            193..=208 => word((192 - i32::from(code)) as u32),
            240 => word(0.5f32.to_bits()),
            241 => word((-0.5f32).to_bits()),
            242 => word(1f32.to_bits()),
            243 => word((-1f32).to_bits()),
            244 => word(2f32.to_bits()),
            245 => word((-2f32).to_bits()),
            246 => word(4f32.to_bits()),
            247 => word((-4f32).to_bits()),
            248 => word(0x3E22_F983),
            251 => empty(self.any(VCC)),
            252 => empty(self.any(EXEC)),
            253 => self.scc,
            _ => Word { v: 0, mark: TITLE },
        }
    }

    /// Dword `k` of a source operand, in `lane`.
    pub(super) fn read(&self, op: &Operand, lane: usize, k: u8) -> Word {
        match *op {
            Operand::Scalar { code: NULL, .. } => word(0),
            Operand::Scalar { code, .. } => self.s[usize::from(code) + usize::from(k) & 255],
            Operand::Vector { reg, .. } => self.v[usize::from(reg) + usize::from(k) & 255][lane],
            // (a 64-bit use of an inline integer is sign-extended)
            Operand::Const(193..=208) if k > 0 => word(u32::MAX),
            Operand::Const(_) | Operand::Literal(_) if k > 0 => word(0),
            Operand::Const(c) => self.special(c),
            Operand::Literal(x) => word(x),
            Operand::Attr { .. } => Word { v: 0, mark: TITLE },
        }
    }

    fn wide(&self, op: &Operand, lane: usize) -> (u64, u8) {
        let (a, b) = (self.read(op, lane, 0), self.read(op, lane, 1));
        (u64::from(a.v) | u64::from(b.v) << 32, a.mark | b.mark)
    }

    fn set_s(&mut self, op: &Operand, k: u8, w: Word) {
        if let Operand::Scalar { code, .. } = *op
            && code != NULL
        {
            self.s[usize::from(code) + usize::from(k) & 255] = w;
        }
    }

    /// Source `k` of a vector instruction in `lane`, with its SDWA select.
    fn int(&self, f: &Valu, k: usize, lane: usize) -> Word {
        let w = self.read(&f.src[k], lane, 0);
        match f.sdwa {
            Some(s) if k < 2 => Word { v: select(s, k, w.v), mark: w.mark },
            _ => w,
        }
    }

    /// The same as a float, with its modifiers.
    fn float(&self, f: &Valu, k: usize, lane: usize) -> (f32, u8) {
        let w = self.int(f, k, lane);
        let mut x = float(w.v);
        if f.abs >> k & 1 != 0 {
            x = x.abs();
        }
        if f.neg >> k & 1 != 0 {
            x = -x;
        }
        (x, w.mark)
    }

    /// A lane mask's bit in `lane`.
    fn bit(&self, op: &Operand, lane: usize) -> Word {
        let w = self.read(op, 0, 0);
        Word { v: w.v >> lane & 1, mark: w.mark }
    }

    /// Runs from (`b`, `i`) until control enters block `until` (`None`), or the instruction
    /// `stop` is next (`Some`); `seen` is called before each instruction.
    pub(super) fn run(
        &mut self,
        p: &Program,
        scene: &Scene,
        from: (usize, usize),
        until: usize,
        stop: Option<(usize, usize)>,
        steps: &mut usize,
        seen: &mut dyn FnMut(&Machine, (usize, usize)),
    ) -> Result<Option<(usize, usize)>, Stop> {
        let (mut b, mut i) = from;
        loop {
            let block = &p.blocks[b];
            while i < block.insts.len() {
                if stop == Some((b, i)) {
                    return Ok(stop);
                }
                if *steps == 0 {
                    return Err(Stop { why: "it does not end".into(), at: (b, i) });
                }
                *steps -= 1;
                seen(self, (b, i));
                self.step(&block.insts[i], scene).map_err(|why| Stop { why, at: (b, i) })?;
                #[cfg(test)]
                if super::tests::traced() {
                    let x = &block.insts[i];
                    let w: Vec<String> = x
                        .writes
                        .iter()
                        .map(|w| match w.0 {
                            crate::ir::Reg::V(v) => format!("v{v}={:x}/{}", self.v[usize::from(v)][3].v, self.v[usize::from(v)][3].mark),
                            crate::ir::Reg::S(s) => format!("s{s}={:x}/{}", self.s[usize::from(s)].v, self.s[usize::from(s)].mark),
                            crate::ir::Reg::Scc => format!("scc={}", self.scc.v),
                        })
                        .collect();
                    println!("  {:x} {:x} {} {}", x.machine.offset, self.exec(), x.name(), w.join(" "));
                }
                i += 1;
            }
            let at = (b, i.saturating_sub(1));
            let next = match block.exit {
                Exit::Jump(t) => t,
                Exit::Branch { taken, not_taken } => {
                    let last = block.insts.last().map_or("", |x| x.name());
                    let (w, want) = match last {
                        "s_cbranch_scc0" => (self.scc, false),
                        "s_cbranch_scc1" => (self.scc, true),
                        "s_cbranch_vccz" => (self.any(VCC), false),
                        "s_cbranch_vccnz" => (self.any(VCC), true),
                        "s_cbranch_execz" => (self.any(EXEC), false),
                        "s_cbranch_execnz" => (self.any(EXEC), true),
                        _ => return Err(Stop { why: format!("a branch {last}"), at }),
                    };
                    if w.mark & TITLE != 0 {
                        return Err(Stop { why: "a branch on a value of the title".into(), at });
                    }
                    if (w.v != 0) == want { taken } else { not_taken }
                }
                _ => return Err(Stop { why: "the program ends".into(), at }),
            };
            if next == until {
                return Ok(None);
            }
            (b, i) = (next, 0);
        }
    }

    /// One instruction.
    pub(super) fn step(&mut self, inst: &Inst, scene: &Scene) -> Result<(), String> {
        let name = inst.name();
        let at = |what: &str| format!("{what} at {:#x} ({name})", inst.machine.offset);
        let ended = |m: &Self| {
            let high = if m.wave64 { m.s[usize::from(EXEC) + 1] } else { word(0) };
            if (m.s[usize::from(EXEC)].mark | high.mark) & TITLE != 0 {
                Err(at("EXEC from a value of the title"))
            } else if high != word(0) {
                Err(at("EXEC with lanes past the 32 the machine runs"))
            } else {
                Ok(())
            }
        };
        match &inst.fields {
            Fields::Sopp { .. } => {
                let known = name.starts_with("s_cbranch") || matches!(name, "s_branch" | "s_nop" | "s_waitcnt");
                if known { Ok(()) } else { Err(at("an instruction not modelled")) }
            }
            Fields::Sop { dst, src, imm } => {
                self.scalar(name, dst.as_ref(), src, *imm).ok_or_else(|| at("an instruction not modelled"))?;
                ended(self)
            }
            Fields::Valu(f) => {
                self.vector(name, f).ok_or_else(|| at("an instruction not modelled"))?;
                ended(self)
            }
            Fields::Smem { data: Some(data), base, offset, soffset, .. } if name.starts_with("s_load_dword") => {
                let (a, m) = self.wide(base, 0);
                let o = self.read(soffset, 0, 0);
                if (m | o.mark) & TITLE != 0 {
                    return Err(at("an address from a value of the title"));
                }
                let a = (a & 0xFFFF_FFFF_FFFC).wrapping_add(u64::from(o.v)).wrapping_add_signed(i64::from(*offset));
                for k in 0..dwords(data) {
                    let v = scene.memory.get(&(a + 4 * u64::from(k))).ok_or_else(|| at("memory the structure does not have"))?;
                    self.set_s(data, k, word(*v));
                }
                Ok(())
            }
            Fields::Flat { dst: Some(dst), .. } if name.starts_with("global_load_dword") => {
                for lane in lanes(self.exec()) {
                    let a = self.address(inst, lane).ok_or_else(|| at("an address from a value of the title"))?;
                    let n = dwords(dst).min(4);
                    let mut got = [0; 4];
                    for k in 0..n {
                        got[usize::from(k)] = *scene
                            .memory
                            .get(&(a + 4 * u64::from(k)))
                            .ok_or_else(|| at("memory the structure does not have"))?;
                    }
                    if let Operand::Vector { reg, .. } = *dst {
                        for k in 0..n {
                            self.v[usize::from(reg + k)][lane] = word(got[usize::from(k)]);
                        }
                    }
                }
                Ok(())
            }
            Fields::Image { data: Operand::Vector { reg, .. }, addr, rsrc, dmask: 0xF, .. }
                if name.starts_with("image_bvh") =>
            {
                let regs: Vec<u8> = addr
                    .iter()
                    .flat_map(|o| match *o {
                        Operand::Vector { reg, dwords } => (reg..reg + dwords).collect(),
                        _ => Vec::new(),
                    })
                    .collect();
                let [lo, hi, ..] = regs[..] else { return Err(at("a node test without a node")) };
                let base = self.wide(rsrc, 0);
                for lane in lanes(self.exec()) {
                    let node = self.v[usize::from(lo)][lane];
                    let (a, m) = if name == "image_bvh64_intersect_ray" {
                        let hi = self.v[usize::from(hi)][lane];
                        (u64::from(node.v) | u64::from(hi.v) << 32, node.mark | hi.mark)
                    } else {
                        ((base.0 & 0xFF_FFFF_FFFF) * 32 + u64::from(node.v), node.mark | base.1)
                    };
                    if m & TITLE != 0 {
                        return Err(at("a node from a value of the title"));
                    }
                    let r = *scene.nodes.get(&a).ok_or_else(|| at("a node the structure does not have"))?;
                    for (k, v) in r.into_iter().enumerate() {
                        self.v[usize::from(*reg) + k][lane] = word(v);
                    }
                }
                Ok(())
            }
            Fields::Ds { dst, addr: Some(addr), data, offset0, offset1, gds: false } => self
                .lds(name, dst.as_ref(), addr, data, *offset0, *offset1)
                .ok_or_else(|| at("an LDS access not modelled")),
            _ => Err(at("an instruction not modelled")),
        }
    }

    /// The address a `global_load` reads in `lane`; `None`: from a value of the title.
    pub(super) fn address(&self, inst: &Inst, lane: usize) -> Option<u64> {
        let Fields::Flat { addr: Some(addr), saddr, offset, .. } = &inst.fields else { return None };
        let (a, m) = match saddr {
            Some(s) if !matches!(s, Operand::Scalar { code: NULL, .. }) => {
                let ((s, sm), v) = (self.wide(s, 0), self.read(addr, lane, 0));
                (s.wrapping_add(u64::from(v.v)), sm | v.mark)
            }
            _ => self.wide(addr, lane),
        };
        (m & TITLE == 0).then(|| a.wrapping_add_signed(i64::from(*offset)))
    }

    fn lds(&mut self, name: &str, dst: Option<&Operand>, addr: &Operand, data: &[Operand], o0: u8, o1: u8) -> Option<()> {
        let one = u32::from(o0) | u32::from(o1) << 8;
        let two = [u32::from(o0) * 4, u32::from(o1) * 4];
        // (what the walk did not write: the empty mark, as the code before it leaves the
        // stack's bottom)
        let load = |m: &Self, a: u32| m.lds.get(&a).copied().unwrap_or(word(u32::MAX));
        for lane in lanes(self.exec()) {
            let a = self.read(addr, lane, 0);
            if a.mark & TITLE != 0 {
                return None;
            }
            let a = a.v;
            let mut got = [None; 2];
            match name {
                "ds_write_b32" => {
                    let w = self.read(data.first()?, lane, 0);
                    self.lds.insert(a.wrapping_add(one), w);
                }
                "ds_write2_b32" => {
                    let (x, y) = (self.read(data.first()?, lane, 0), self.read(data.get(1)?, lane, 0));
                    self.lds.insert(a.wrapping_add(two[0]), x);
                    self.lds.insert(a.wrapping_add(two[1]), y);
                }
                "ds_read_b32" => got[0] = Some(load(self, a.wrapping_add(one))),
                "ds_read2_b32" => got = two.map(|o| Some(load(self, a.wrapping_add(o)))),
                "ds_wrxchg_rtn_b32" => {
                    let w = self.read(data.first()?, lane, 0);
                    got[0] = Some(load(self, a.wrapping_add(one)));
                    self.lds.insert(a.wrapping_add(one), w);
                }
                _ => return None,
            }
            for (k, w) in got.into_iter().enumerate() {
                if let (Some(w), Some(Operand::Vector { reg, .. })) = (w, dst) {
                    self.v[usize::from(*reg) + k][lane] = w;
                }
            }
        }
        Some(())
    }

    fn scalar(&mut self, name: &str, dst: Option<&Operand>, src: &[Operand], imm: Option<u16>) -> Option<()> {
        let a = src.first().map_or(Word::default(), |o| self.read(o, 0, 0));
        let b = src.get(1).map_or(Word::default(), |o| self.read(o, 0, 0));
        let k = imm.map_or(0, |i| i32::from(i as i16) as u32);
        let ku = imm.map_or(0, u32::from);
        let m = a.mark | b.mark;
        let old = dst.map_or(Word::default(), |d| self.read(d, 0, 0));
        let exec = self.s[usize::from(EXEC)];
        let (x, y) = (a.v as i32, b.v as i32);
        // 32-bit results: the value, SCC where it is written, the mark.
        let nz = |v: u32| Some((v, Some(v != 0), m));
        let r: Option<(u32, Option<bool>, u8)> = match name {
            "s_mov_b32" => Some((a.v, None, m)),
            "s_movk_i32" => Some((k, None, 0)),
            "s_brev_b32" => Some((a.v.reverse_bits(), None, m)),
            "s_bcnt1_i32_b32" => Some((a.v.count_ones(), Some(a.v != 0), m)),
            "s_ff1_i32_b32" => Some((if a.v == 0 { u32::MAX } else { a.v.trailing_zeros() }, None, m)),
            "s_cselect_b32" => {
                let w = if self.scc.v != 0 { a } else { b };
                Some((w.v, None, w.mark | self.scc.mark))
            }
            "s_add_u32" => {
                let (v, c) = a.v.overflowing_add(b.v);
                Some((v, Some(c), m))
            }
            "s_addc_u32" => {
                let v = u64::from(a.v) + u64::from(b.v) + u64::from(self.scc.v);
                Some((v as u32, Some(v >> 32 != 0), m | self.scc.mark))
            }
            "s_sub_u32" => Some((a.v.wrapping_sub(b.v), Some(a.v < b.v), m)),
            "s_add_i32" => Some((x.wrapping_add(y) as u32, Some(x.checked_add(y).is_none()), m)),
            "s_sub_i32" => Some((x.wrapping_sub(y) as u32, Some(x.checked_sub(y).is_none()), m)),
            "s_addk_i32" => {
                Some((old.v.wrapping_add(k), Some((old.v as i32).checked_add(k as i32).is_none()), old.mark))
            }
            "s_mulk_i32" => Some((old.v.wrapping_mul(k), None, old.mark)),
            "s_mul_i32" => Some((a.v.wrapping_mul(b.v), None, m)),
            "s_mul_hi_u32" => Some(((u64::from(a.v) * u64::from(b.v) >> 32) as u32, None, m)),
            "s_min_i32" => Some((x.min(y) as u32, Some(x < y), m)),
            "s_max_i32" => Some((x.max(y) as u32, Some(x > y), m)),
            "s_min_u32" => Some((a.v.min(b.v), Some(a.v < b.v), m)),
            "s_max_u32" => Some((a.v.max(b.v), Some(a.v > b.v), m)),
            "s_lshl1_add_u32" | "s_lshl2_add_u32" | "s_lshl3_add_u32" | "s_lshl4_add_u32" => {
                let v = (u64::from(a.v) << (name.as_bytes()[6] - b'0')) + u64::from(b.v);
                Some((v as u32, Some(v >> 32 != 0), m))
            }
            "s_not_b32" => nz(!a.v),
            "s_bfe_u32" => nz(bfe_u(a.v, b.v & 31, b.v >> 16 & 127)),
            "s_bfe_i32" => nz(bfe_i(a.v, b.v & 31, b.v >> 16 & 127)),
            "s_and_b32" => nz(a.v & b.v),
            "s_or_b32" => nz(a.v | b.v),
            "s_xor_b32" => nz(a.v ^ b.v),
            "s_andn2_b32" => nz(a.v & !b.v),
            "s_orn2_b32" => nz(a.v | !b.v),
            "s_nand_b32" => nz(!(a.v & b.v)),
            "s_nor_b32" => nz(!(a.v | b.v)),
            "s_xnor_b32" => nz(!(a.v ^ b.v)),
            "s_lshl_b32" => nz(a.v << (b.v & 31)),
            "s_lshr_b32" => nz(a.v >> (b.v & 31)),
            "s_ashr_i32" => nz((x >> (b.v & 31)) as u32),
            _ => None,
        };
        if let Some((v, scc, mark)) = r {
            self.set_s(dst?, 0, Word { v, mark });
            if let Some(c) = scc {
                self.scc = Word { v: u32::from(c), mark };
            }
            return Some(());
        }
        // Saves of EXEC, and the forms that write the result there too.
        if let Some(op) = name.strip_suffix("_saveexec_b32").or_else(|| name.strip_suffix("_wrexec_b32")) {
            let v = match op {
                "s_and" => a.v & exec.v,
                "s_or" => a.v | exec.v,
                "s_xor" => a.v ^ exec.v,
                "s_andn2" => a.v & !exec.v,
                "s_andn1" => !a.v & exec.v,
                "s_orn2" => a.v | !exec.v,
                "s_orn1" => !a.v | exec.v,
                _ => return None,
            };
            let w = Word { v, mark: a.mark | exec.mark };
            self.set_s(dst?, 0, if name.ends_with("_wrexec_b32") { w } else { exec });
            self.s[usize::from(EXEC)] = w;
            self.scc = Word { v: u32::from(v != 0), mark: w.mark };
            return Some(());
        }
        // The same of a wave64 program's EXEC pair: each dword from its own (the source read
        // before anything is written, as it may be the destination).
        if self.wave64
            && let Some(op) = name.strip_suffix("_saveexec_b64").or_else(|| name.strip_suffix("_wrexec_b64"))
        {
            let f: fn(u32, u32) -> u32 = match op {
                "s_and" => |a, e| a & e,
                "s_or" => |a, e| a | e,
                "s_xor" => |a, e| a ^ e,
                "s_andn2" => |a, e| a & !e,
                "s_andn1" => |a, e| !a & e,
                "s_orn2" => |a, e| a | !e,
                "s_orn1" => |a, e| !a | e,
                _ => return None,
            };
            let (s, d) = (src.first()?, dst?);
            let old = [self.s[usize::from(EXEC)], self.s[usize::from(EXEC) + 1]];
            let new = [0, 1].map(|k| {
                let a = self.read(s, 0, k);
                Word { v: f(a.v, old[usize::from(k)].v), mark: a.mark | old[usize::from(k)].mark }
            });
            let kept = if name.ends_with("_wrexec_b64") { new } else { old };
            self.set_s(d, 0, kept[0]);
            self.set_s(d, 1, kept[1]);
            self.s[usize::from(EXEC)] = new[0];
            self.s[usize::from(EXEC) + 1] = new[1];
            self.scc = Word { v: u32::from(new[0].v | new[1].v != 0), mark: new[0].mark | new[1].mark };
            return Some(());
        }
        // Compares.
        let cmp = |op: &str, a: u32, b: u32| -> Option<bool> {
            let (x, y) = (a as i32, b as i32);
            Some(match op {
                "eq_i32" | "eq_u32" => a == b,
                "lg_i32" | "lg_u32" => a != b,
                "gt_i32" => x > y,
                "ge_i32" => x >= y,
                "lt_i32" => x < y,
                "le_i32" => x <= y,
                "gt_u32" => a > b,
                "ge_u32" => a >= b,
                "lt_u32" => a < b,
                "le_u32" => a <= b,
                _ => return None,
            })
        };
        if let Some(op) = name.strip_prefix("s_cmp_") {
            if matches!(op, "eq_u64" | "lg_u64") {
                let ((x, mx), (y, my)) = (self.wide(src.first()?, 0), self.wide(src.get(1)?, 0));
                self.scc = Word { v: u32::from((x == y) == (op == "eq_u64")), mark: mx | my };
            } else {
                self.scc = Word { v: u32::from(cmp(op, a.v, b.v)?), mark: m };
            }
            return Some(());
        }
        if let Some(op) = name.strip_prefix("s_cmpk_") {
            // (its one register is a source)
            let x = if src.is_empty() { old } else { a };
            let c = cmp(op, x.v, if op.ends_with("_u32") { ku } else { k })?;
            self.scc = Word { v: u32::from(c), mark: x.mark };
            return Some(());
        }
        if name == "s_bitcmp1_b32" || name == "s_bitcmp0_b32" {
            let bit = a.v >> (b.v & 31) & 1 != 0;
            self.scc = Word { v: u32::from(bit == (name == "s_bitcmp1_b32")), mark: m };
            return Some(());
        }
        // 64-bit forms.
        if self.wave64 {
            // (a wave64 program's lane masks: each dword of a bitwise result with the marks of
            // its own dwords, so that an unknown high dword leaves the low one known; and a
            // known 0 makes the dword of an AND, or of an ANDN2 as its first operand, a known 0
            // whatever the other holds: `s_and_b64 exec, exec, s[a:a+1]` keeps EXEC's high
            // dword 0 with `s[a+1]` unknown)
            let f: Option<fn(u32, u32) -> u32> = match name {
                "s_mov_b64" => Some(|a, _| a),
                "s_not_b64" => Some(|a, _| !a),
                "s_and_b64" => Some(|a, b| a & b),
                "s_or_b64" => Some(|a, b| a | b),
                "s_xor_b64" => Some(|a, b| a ^ b),
                "s_andn2_b64" => Some(|a, b| a & !b),
                "s_orn2_b64" => Some(|a, b| a | !b),
                "s_nand_b64" => Some(|a, b| !(a & b)),
                "s_nor_b64" => Some(|a, b| !(a | b)),
                "s_xnor_b64" => Some(|a, b| !(a ^ b)),
                _ => None,
            };
            if let Some(f) = f {
                let one = matches!(name, "s_mov_b64" | "s_not_b64");
                let (a, b) = (src.first()?, if one { None } else { Some(src.get(1)?) });
                let r = [0, 1].map(|k| {
                    let (x, y) = (self.read(a, 0, k), b.map_or(Word::default(), |b| self.read(b, 0, k)));
                    let zero = match name {
                        "s_and_b64" => x == word(0) || y == word(0),
                        "s_andn2_b64" => x == word(0),
                        _ => false,
                    };
                    if zero {
                        return word(0);
                    }
                    Word { v: f(x.v, y.v), mark: x.mark | y.mark }
                });
                self.set_s(dst?, 0, r[0]);
                self.set_s(dst?, 1, r[1]);
                if name != "s_mov_b64" {
                    self.scc = Word { v: u32::from(r[0].v | r[1].v != 0), mark: r[0].mark | r[1].mark };
                }
                return Some(());
            }
            // (a count of a mask's lanes, or its first lane)
            if matches!(name, "s_bcnt1_i32_b64" | "s_ff1_i32_b64") {
                let (x, mx) = self.wide(src.first()?, 0);
                if name == "s_bcnt1_i32_b64" {
                    self.set_s(dst?, 0, Word { v: x.count_ones(), mark: mx });
                    self.scc = Word { v: u32::from(x != 0), mark: mx };
                } else {
                    self.set_s(dst?, 0, Word { v: if x == 0 { u32::MAX } else { x.trailing_zeros() }, mark: mx });
                }
                return Some(());
            }
        }
        let (x, mx) = self.wide(src.first()?, 0);
        let (v, scc, mark) = match name {
            "s_mov_b64" => (x, false, mx),
            "s_lshl_b64" => (x << (b.v & 63), true, mx | b.mark),
            "s_lshr_b64" => (x >> (b.v & 63), true, mx | b.mark),
            "s_and_b64" | "s_or_b64" | "s_andn2_b64" => {
                let (y, my) = self.wide(src.get(1)?, 0);
                let v = match name {
                    "s_and_b64" => x & y,
                    "s_or_b64" => x | y,
                    _ => x & !y,
                };
                (v, true, mx | my)
            }
            "s_cselect_b64" => {
                let (y, my) = self.wide(src.get(1)?, 0);
                let (v, m) = if self.scc.v != 0 { (x, mx) } else { (y, my) };
                (v, false, m | self.scc.mark)
            }
            _ => return None,
        };
        self.set_s(dst?, 0, Word { v: v as u32, mark });
        self.set_s(dst?, 1, Word { v: (v >> 32) as u32, mark });
        if scc {
            self.scc = Word { v: u32::from(v != 0), mark };
        }
        Some(())
    }

    fn vector(&mut self, name: &str, f: &Valu) -> Option<()> {
        if f.dpp.is_some() || f.opsel != 0 {
            return None;
        }
        let exec = self.exec();
        match name {
            "v_nop" => return Some(()),
            "v_readfirstlane_b32" => {
                let lane = if exec == 0 { 0 } else { exec.trailing_zeros() as usize };
                let w = self.read(&f.src[0], lane, 0);
                self.set_s(f.dst.as_ref()?, 0, w);
                return Some(());
            }
            "v_readlane_b32" | "v_writelane_b32" => {
                let l = self.read(&f.src[1], 0, 0);
                if l.mark & TITLE != 0 {
                    return None;
                }
                // (a wave64 program's lanes from 32 on are not the machine's)
                let lane = match self.wave64 {
                    false => l.v as usize & 31,
                    true if l.v & 63 < 32 => (l.v & 31) as usize,
                    true => return None,
                };
                match *f.dst.as_ref()? {
                    Operand::Vector { reg, .. } if name == "v_writelane_b32" => {
                        self.v[usize::from(reg)][lane] = self.read(&f.src[0], 0, 0);
                    }
                    ref d => {
                        let w = self.read(&f.src[0], lane, 0);
                        self.set_s(d, 0, w);
                    }
                }
                return Some(());
            }
            _ => {}
        }
        // Compares: a lane mask.
        if let Some(op) = name.strip_prefix("v_cmp") {
            let (op, x) = match op.strip_prefix("x_") {
                Some(op) => (op, true),
                None => (op.strip_prefix('_')?, false),
            };
            let mut w = Word::default();
            for lane in lanes(exec) {
                let (c, m) = self.compare(op, f, lane)?;
                w.v |= u32::from(c) << lane;
                w.mark |= m;
            }
            // (a mask pair's high dword: lanes 32 to 63, never in EXEC, are 0 in it)
            let pair = f.dst.as_ref().is_some_and(|d| dwords(d) == 2);
            if x {
                self.s[usize::from(EXEC)] = w;
                if pair {
                    self.s[usize::from(EXEC) + 1] = word(0);
                }
            } else {
                self.set_s(f.dst.as_ref()?, 0, w);
                if pair {
                    self.set_s(f.dst.as_ref()?, 1, word(0));
                }
            }
            return Some(());
        }
        let Some(Operand::Vector { reg, dwords }) = f.dst else { return None };
        let reg = usize::from(reg);
        let mut carry = Word::default();
        for lane in lanes(exec) {
            let (w, c) = self.lane(name, f, lane, reg)?;
            if let Some(c) = c {
                carry.v |= c.v << lane;
                carry.mark |= c.mark;
            }
            self.v[reg][lane] = placed(f.sdwa, w[0], self.v[reg][lane]);
            if dwords > 1 {
                self.v[reg + 1][lane] = w[1];
            }
        }
        if let Some(c) = &f.carry {
            self.set_s(c, 0, carry);
            if matches!(c, Operand::Scalar { dwords: 2, .. }) {
                self.set_s(c, 1, word(0));
            }
        }
        Some(())
    }

    fn compare(&self, op: &str, f: &Valu, lane: usize) -> Option<(bool, u8)> {
        let (cond, ty) = op.rsplit_once('_')?;
        match ty {
            "f32" if cond != "class" => {
                let ((x, mx), (y, my)) = (self.float(f, 0, lane), self.float(f, 1, lane));
                let (cond, not) = match cond {
                    "nle" => ("le", true),
                    "nlt" => ("lt", true),
                    "nge" => ("ge", true),
                    "ngt" => ("gt", true),
                    "neq" => ("eq", true),
                    "nlg" => ("lg", true),
                    c => (c, false),
                };
                let c = match cond {
                    "lt" => x < y,
                    "le" => x <= y,
                    "gt" => x > y,
                    "ge" => x >= y,
                    "eq" => x == y,
                    "lg" => x < y || x > y,
                    "o" => !x.is_nan() && !y.is_nan(),
                    "u" => x.is_nan() || y.is_nan(),
                    _ => return None,
                };
                Some((c != not, mx | my))
            }
            "u32" | "i32" => {
                let (a, b) = (self.int(f, 0, lane), self.int(f, 1, lane));
                let o = if ty == "u32" { a.v.cmp(&b.v) } else { (a.v as i32).cmp(&(b.v as i32)) };
                let c = match cond {
                    "lt" => o.is_lt(),
                    "le" => o.is_le(),
                    "gt" => o.is_gt(),
                    "ge" => o.is_ge(),
                    "eq" => o.is_eq(),
                    "ne" | "lg" => o.is_ne(),
                    _ => return None,
                };
                Some((c, a.mark | b.mark))
            }
            _ => None,
        }
    }

    /// The result of a vector instruction in `lane` (two dwords for a 64-bit one), and its
    /// carry out.
    fn lane(&self, name: &str, f: &Valu, lane: usize, dst: usize) -> Option<([Word; 2], Option<Word>)> {
        let i = |k: usize| if k < f.src.len() { self.int(f, k, lane) } else { Word::default() };
        let one = |v: u32, mark: u8| Some(([Word { v, mark }, Word::default()], None));
        let signed = |mut v: u32, k: usize| {
            if f.abs >> k & 1 != 0 {
                v &= 0x7FFF_FFFF;
            }
            if f.neg >> k & 1 != 0 {
                v ^= 0x8000_0000;
            }
            v
        };
        // A select: the mark of the side taken, and of the condition.
        if name == "v_cndmask_b32" {
            let c = self.bit(f.src.get(2)?, lane);
            let k = usize::from(c.v != 0);
            let w = i(k);
            return one(signed(w.v, k), w.mark | c.mark);
        }
        let (a, b, c) = (i(0), i(1), i(2));
        let m = a.mark | b.mark | c.mark;
        let sext24 = |v: u32| ((v << 8) as i32 >> 8) as u32;
        // Integers.
        let v = match name {
            "v_mov_b32" => Some(signed(a.v, 0)),
            "v_not_b32" => Some(!a.v),
            "v_bfrev_b32" => Some(a.v.reverse_bits()),
            "v_and_b32" => Some(a.v & b.v),
            "v_or_b32" => Some(a.v | b.v),
            "v_xor_b32" => Some(a.v ^ b.v),
            "v_xnor_b32" => Some(!(a.v ^ b.v)),
            "v_or3_b32" => Some(a.v | b.v | c.v),
            "v_and_or_b32" => Some(a.v & b.v | c.v),
            "v_lshl_or_b32" => Some(a.v << (b.v & 31) | c.v),
            "v_lshl_add_u32" => Some((a.v << (b.v & 31)).wrapping_add(c.v)),
            "v_add_lshl_u32" => Some(a.v.wrapping_add(b.v) << (c.v & 31)),
            "v_add3_u32" => Some(a.v.wrapping_add(b.v).wrapping_add(c.v)),
            "v_xad_u32" => Some((a.v ^ b.v).wrapping_add(c.v)),
            "v_lshlrev_b32" => Some(b.v << (a.v & 31)),
            "v_lshrrev_b32" => Some(b.v >> (a.v & 31)),
            "v_ashrrev_i32" => Some(((b.v as i32) >> (a.v & 31)) as u32),
            "v_add_nc_u32" => Some(a.v.wrapping_add(b.v)),
            "v_sub_nc_u32" => Some(a.v.wrapping_sub(b.v)),
            "v_subrev_nc_u32" => Some(b.v.wrapping_sub(a.v)),
            "v_mul_lo_u32" | "v_mul_lo_i32" => Some(a.v.wrapping_mul(b.v)),
            "v_mul_hi_u32" => Some((u64::from(a.v) * u64::from(b.v) >> 32) as u32),
            "v_mul_i32_i24" => Some(sext24(a.v).wrapping_mul(sext24(b.v))),
            "v_mul_u32_u24" => Some((a.v & 0xFF_FFFF).wrapping_mul(b.v & 0xFF_FFFF)),
            "v_mad_u32_u24" => Some((a.v & 0xFF_FFFF).wrapping_mul(b.v & 0xFF_FFFF).wrapping_add(c.v)),
            "v_mad_i32_i24" => Some(sext24(a.v).wrapping_mul(sext24(b.v)).wrapping_add(c.v)),
            "v_bfe_u32" => Some(bfe_u(a.v, b.v & 31, c.v & 31)),
            "v_bfe_i32" => Some(bfe_i(a.v, b.v & 31, c.v & 31)),
            "v_bfi_b32" => Some(a.v & b.v | !a.v & c.v),
            "v_alignbit_b32" => Some(((u64::from(a.v) << 32 | u64::from(b.v)) >> (c.v & 31)) as u32),
            "v_min_u32" => Some(a.v.min(b.v)),
            "v_max_u32" => Some(a.v.max(b.v)),
            "v_min_i32" => Some((a.v as i32).min(b.v as i32) as u32),
            "v_max_i32" => Some((a.v as i32).max(b.v as i32) as u32),
            "v_min3_u32" => Some(a.v.min(b.v).min(c.v)),
            "v_max3_u32" => Some(a.v.max(b.v).max(c.v)),
            "v_med3_u32" => Some(a.v.max(b.v).min(a.v.min(b.v).max(c.v))),
            "v_mbcnt_lo_u32_b32" => Some((a.v & ((1u64 << lane) - 1) as u32).count_ones().wrapping_add(b.v)),
            "v_mbcnt_hi_u32_b32" => Some(b.v),
            _ => None,
        };
        if let Some(v) = v {
            return if f.clamp { None } else { one(v, m) };
        }
        // Adds with a carry, 64-bit shifts.
        let carried = |v: u64, mark: u8| {
            Some(([Word { v: v as u32, mark }, Word::default()], Some(Word { v: u32::from(v >> 32 != 0), mark })))
        };
        match name {
            "v_add_co_u32" => return carried(u64::from(a.v) + u64::from(b.v), a.mark | b.mark),
            "v_add_co_ci_u32" => {
                let c = self.bit(f.src.get(2)?, lane);
                return carried(u64::from(a.v) + u64::from(b.v) + u64::from(c.v), a.mark | b.mark | c.mark);
            }
            "v_lshlrev_b64" | "v_lshrrev_b64" => {
                let (x, mx) = self.wide(&f.src[1], lane);
                let v = if name == "v_lshlrev_b64" { x << (a.v & 63) } else { x >> (a.v & 63) };
                let mark = a.mark | mx;
                return Some(([Word { v: v as u32, mark }, Word { v: (v >> 32) as u32, mark }], None));
            }
            _ => {}
        }
        // Floats.
        let x = |k: usize| if k < f.src.len() { self.float(f, k, lane) } else { (0.0, 0) };
        let (p, q, r) = (x(0).0, x(1).0, x(2).0);
        let legacy = |a: f32, b: f32| if a == 0.0 || b == 0.0 { 0.0 } else { a * b };
        let d = self.v[dst][lane];
        let (v, m) = match name {
            "v_add_f32" => (p + q, m),
            "v_sub_f32" => (p - q, m),
            "v_subrev_f32" => (q - p, m),
            "v_mul_f32" => (p * q, m),
            "v_mul_legacy_f32" => (legacy(p, q), m),
            "v_fma_f32" => (p.mul_add(q, r), m),
            "v_mad_f32" => (p * q + r, m),
            "v_fmac_f32" => (p.mul_add(q, float(d.v)), m | d.mark),
            "v_mac_f32" => (p * q + float(d.v), m | d.mark),
            "v_min_f32" => (p.min(q), m),
            "v_max_f32" => (p.max(q), m),
            "v_rcp_f32" => (1.0 / p, m),
            _ => return None,
        };
        let v = match f.omod {
            0 => v,
            1 => v * 2.0,
            2 => v * 4.0,
            _ => v / 2.0,
        };
        one(if f.clamp { v.clamp(0.0, 1.0) } else { v }.to_bits(), m)
    }
}

fn dwords(op: &Operand) -> u8 {
    match *op {
        Operand::Scalar { dwords, .. } | Operand::Vector { dwords, .. } => dwords,
        _ => 0,
    }
}

/// The lanes set in `mask`.
pub(super) fn lanes(mask: u32) -> impl Iterator<Item = usize> {
    (0..LANES).filter(move |l| mask >> l & 1 != 0)
}

fn bfe_u(v: u32, offset: u32, width: u32) -> u32 {
    if width >= 32 { v >> offset } else { v >> offset & ((1 << width) - 1) }
}

fn bfe_i(v: u32, offset: u32, width: u32) -> u32 {
    if width == 0 {
        0
    } else if offset + width >= 32 {
        ((v as i32) >> offset) as u32
    } else {
        ((v << (32 - offset - width)) as i32 >> (32 - width)) as u32
    }
}

/// A source's SDWA select.
fn select(s: Sdwa, k: usize, v: u32) -> u32 {
    let (shift, bits) = match s.src_sel[k] {
        n @ 0..=3 => (u32::from(n) * 8, 8),
        n @ 4..=5 => (u32::from(n - 4) * 16, 16),
        _ => return v,
    };
    if s.sext >> k & 1 != 0 { bfe_i(v, shift, bits) } else { bfe_u(v, shift, bits) }
}

/// A result placed by its SDWA destination select.
fn placed(s: Option<Sdwa>, w: Word, old: Word) -> Word {
    let Some(s) = s else { return w };
    let (shift, bits) = match s.dst_sel {
        n @ 0..=3 => (u32::from(n) * 8, 8),
        n @ 4..=5 => (u32::from(n - 4) * 16, 16),
        _ => return w,
    };
    let mask = ((1u32 << bits) - 1) << shift;
    let part = w.v << shift & mask;
    match s.dst_unused {
        0 => Word { v: part, mark: w.mark },
        2 => Word { v: part | old.v & !mask, mark: w.mark | old.mark },
        // (sign-extended: not met)
        _ => Word { v: part, mark: TITLE },
    }
}
