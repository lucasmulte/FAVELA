//! Instructions of the console's processor that the host's may lack, done in
//! software.
//!
//! The title was compiled for the console's processor (Zen 2) and uses some
//! of its instructions that other processors do not have: `clzero`, `rdpru`,
//! `monitorx` and `mwaitx`, SSE4a's `extrq` and `insertq`, and `rdpid` and
//! `clwb`, which older processors lack. On a host without one, the
//! instruction raises an illegal-instruction exception; [`emulate`], called
//! by the crate's vectored handler on the faulting thread, does its work on
//! the thread's context and steps over it. Everything else is left to the
//! caller (`ud2`, the title's own trap, among it).
//!
//! The handler runs very often: the title zeroes memory with a `clzero` loop
//! all through a frame, one exception per 64-byte line. So that loop is
//! recognised and done whole in one exception, and Windows is asked as little
//! as possible. Whether memory may be written is asked once per region and
//! remembered per thread ([`Regions`]): a `VirtualQuery` walks the pages of
//! the region it answers for and takes milliseconds in the title's large
//! heaps. Whether the page after the faulting instruction's may be read, once
//! per instruction address ([`Answers`]). Nothing on the path of every
//! exception allocates or blocks.
//!
//! With `LARP_PATCH_CLZERO=1` on a host without `clzero`, the loops are not
//! left to fault at all: before any title code runs, [`patch_clzero_loops`]
//! turns each one into a call to a native thunk of ours, which zeroes the
//! lines inside a region the thread remembers and hands anything else back
//! to the original loop, and so to [`emulate`] (larpcity/larp #4648, as in
//! skuza-oss/vodka bcda79bd; GPL-3.0-or-later).
//!
//! The decoding, the bit-field arithmetic and the loop's arithmetic touch no
//! Windows interface; the rest is compiled for Windows only.

use iced_x86::{Code, Decoder, DecoderError, DecoderOptions, OpKind, Register};
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
#[cfg(windows)]
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, FlushInstructionCache, M128A};
#[cfg(windows)]
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
    PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOCACHE, PAGE_READONLY, PAGE_READWRITE,
    PAGE_WRITECOMBINE, PAGE_WRITECOPY, VirtualProtect, VirtualQuery,
};
#[cfg(windows)]
use windows_sys::Win32::System::Performance::QueryPerformanceCounter;
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessorNumber};

/// The host's page size: the faulting instruction's page is readable, the
/// next one need not be.
const PAGE: u64 = 0x1000;
/// The line `clzero` zeroes.
const LINE: u64 = 64;
/// The bytes decoded at `Rip`: the zeroing loop's four instructions at their
/// longest (15 bytes each).
const WINDOW: usize = 64;
/// The most bytes one exception zeroes in a loop; the loop resumes with the
/// next exception.
const ZERO_BUDGET: u64 = 1 << 30;
/// The answers a remembered region gives before it is forgotten, so that a
/// region freed or protected meanwhile does not stay writable for long.
const REGION_USES: u64 = 4096;
/// The answers a remembered next page gives before it is forgotten, so that
/// a page freed or protected meanwhile does not stay readable for long: the
/// same allowance as a region's (larpcity/larp 3b2ba02, #4362).
const ANSWER_USES: u32 = 4096;
/// The lengths a `clwb` with a memory operand can have.
const CLWB_LEN: std::ops::RangeInclusive<u64> = 4..=15;
/// The bytes left in the faulting instruction's page from which the caller
/// tells a `clwb` (it reads no further than the page).
const CALLER_READS: u64 = 15;
/// The emulated count from which every power of two is reported.
const REPORT_FROM: u64 = 1 << 16;

/// The arithmetic flags in RFLAGS.
const CF: u32 = 1 << 0;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const ARITHMETIC: u32 = CF | PF | AF | ZF | SF | OF;

/// The instructions handled, by what they do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    /// `clzero`; with an address-size prefix the address is EAX.
    Clzero {
        addr32: bool,
    },
    /// The title's zeroing loop at `Rip`: `clzero` (64-bit address), `add rax,
    /// 40h`, `cmp rax, limit`, `jb` back to the `clzero`. `limit` is a general
    /// register's number.
    ZeroLoop {
        limit: usize,
    },
    Rdpru,
    /// `rdpid`, into the general register of this number.
    Rdpid {
        reg: usize,
    },
    Monitorx,
    Mwaitx,
    /// `clwb`. `plain`: encoded as the caller's own handling knows it (`66`,
    /// a REX prefix or none, `0F AE`).
    Clwb {
        plain: bool,
    },
    /// SSE4a `extrq` on XMM register `dst`.
    Extrq {
        dst: usize,
        field: Field,
    },
    /// SSE4a `insertq` of XMM register `src`'s low bits into `dst`.
    Insertq {
        dst: usize,
        src: usize,
        field: Field,
    },
    /// A short jump where an instruction faulted: another thread put it over
    /// a `clwb` ([`jump_over`]) after this one faulted on it, so the thread
    /// resumes at the same address. Only the jump that function writes
    /// counts: two bytes, to the end of an instruction a `clwb` can be.
    Replaced,
}

/// Where an `extrq` or `insertq` takes its field's length and index from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    /// The two immediates, length first.
    Immediate { len: u8, index: u8 },
    /// The source register: its low quadword for `extrq`, its high one for
    /// `insertq` (see [`field_of`]).
    Register(usize),
}

impl Op {
    /// The name in the log, and the bit that says it was logged once.
    fn kind(self) -> (&'static str, u32) {
        match self {
            Op::Clzero { .. } => ("clzero", 1 << 0),
            Op::ZeroLoop { .. } => ("clzero loop", 1 << 1),
            Op::Rdpru => ("rdpru", 1 << 2),
            Op::Rdpid { .. } => ("rdpid", 1 << 3),
            Op::Monitorx => ("monitorx", 1 << 4),
            Op::Mwaitx => ("mwaitx", 1 << 5),
            Op::Clwb { .. } => ("clwb", 1 << 6),
            Op::Extrq { .. } => ("extrq", 1 << 7),
            Op::Insertq { .. } => ("insertq", 1 << 8),
            Op::Replaced => ("replaced clwb", 1 << 9),
        }
    }
}

/// What the bytes at an address are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Decoded {
    /// None: nothing of this module's.
    op: Option<Op>,
    /// The address after the instruction, or after the loop's `jb`.
    next: u64,
    /// The bytes ended before the answer was certain: the instruction at
    /// the address, or the loop that may follow a `clzero`, runs past them.
    short: bool,
}

/// What the bytes at `ip` are, decoded in 64-bit mode.
fn classify(bytes: &[u8], ip: u64) -> Decoded {
    let mut decoder = Decoder::with_ip(64, bytes, ip, DecoderOptions::NONE);
    let ins = decoder.decode();
    let short = decoder.last_error() == DecoderError::NoMoreBytes;
    let next = ins.next_ip();
    let xmm = |i: u32| xmm_number(ins.op_register(i));
    let op = match ins.code() {
        Code::Clzeroq => match zero_loop(&mut decoder, ip) {
            Tail::Loop { limit, end } => {
                return Decoded {
                    op: Some(Op::ZeroLoop { limit }),
                    next: end,
                    short: false,
                };
            }
            Tail::Not => Some(Op::Clzero { addr32: false }),
            Tail::Short => {
                return Decoded {
                    op: Some(Op::Clzero { addr32: false }),
                    next,
                    short: true,
                };
            }
        },
        Code::Clzerod => Some(Op::Clzero { addr32: true }),
        Code::Rdpru => Some(Op::Rdpru),
        Code::Rdpid_r64 => gpr_number(ins.op0_register()).map(|reg| Op::Rdpid { reg }),
        Code::Monitorxq | Code::Monitorxd => Some(Op::Monitorx),
        Code::Mwaitx => Some(Op::Mwaitx),
        Code::Clwb_m8 if ins.op0_kind() == OpKind::Memory => Some(Op::Clwb {
            plain: matches!(
                bytes,
                [0x66, 0x0f, 0xae, ..] | [0x66, 0x40..=0x4f, 0x0f, 0xae, ..]
            ),
        }),
        Code::Extrq_xmm_imm8_imm8 => xmm(0).map(|dst| Op::Extrq {
            dst,
            field: Field::Immediate {
                len: ins.immediate8(),
                index: ins.immediate8_2nd(),
            },
        }),
        Code::Extrq_xmm_xmm => match (xmm(0), xmm(1)) {
            (Some(dst), Some(src)) => Some(Op::Extrq {
                dst,
                field: Field::Register(src),
            }),
            _ => None,
        },
        Code::Insertq_xmm_xmm_imm8_imm8 => match (xmm(0), xmm(1)) {
            (Some(dst), Some(src)) => Some(Op::Insertq {
                dst,
                src,
                field: Field::Immediate {
                    len: ins.immediate8(),
                    index: ins.immediate8_2nd(),
                },
            }),
            _ => None,
        },
        Code::Insertq_xmm_xmm => match (xmm(0), xmm(1)) {
            (Some(dst), Some(src)) => Some(Op::Insertq {
                dst,
                src,
                field: Field::Register(src),
            }),
            _ => None,
        },
        Code::Jmp_rel8_64
            if ins.len() == 2 && CLWB_LEN.contains(&ins.near_branch_target().wrapping_sub(ip)) =>
        {
            Some(Op::Replaced)
        }
        _ => None,
    };
    Decoded { op, next, short }
}

/// What follows a `clzero`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tail {
    /// The zeroing loop, with its limit register's number and the address
    /// after its `jb`.
    Loop {
        limit: usize,
        end: u64,
    },
    Not,
    /// The bytes end before the loop could be told from other code.
    Short,
}

/// Whether the instructions after the `clzero` at `at` (the decoder is past
/// it) are the rest of the zeroing loop.
fn zero_loop(decoder: &mut Decoder<'_>, at: u64) -> Tail {
    // Each step decodes one instruction and checks it; the bytes running out
    // at any step leave the answer open.
    let mut next = || {
        let ins = decoder.decode();
        (decoder.last_error() != DecoderError::NoMoreBytes).then_some(ins)
    };
    let Some(add) = next() else {
        return Tail::Short;
    };
    let adds = matches!(
        add.code(),
        Code::Add_rm64_imm8 | Code::Add_rm64_imm32 | Code::Add_RAX_imm32
    ) && add.op0_kind() == OpKind::Register
        && add.op0_register() == Register::RAX
        && add.try_immediate(1).is_ok_and(|v| v == LINE);
    if !adds {
        return Tail::Not;
    }
    let Some(cmp) = next() else {
        return Tail::Short;
    };
    let limit = match cmp.code() {
        Code::Cmp_rm64_r64 | Code::Cmp_r64_rm64
            if cmp.op0_kind() == OpKind::Register
                && cmp.op1_kind() == OpKind::Register
                && cmp.op0_register() == Register::RAX
                && cmp.op1_register() != Register::RAX =>
        {
            gpr_number(cmp.op1_register())
        }
        _ => None,
    };
    let Some(limit) = limit else { return Tail::Not };
    let Some(jb) = next() else { return Tail::Short };
    if matches!(jb.code(), Code::Jb_rel8_64 | Code::Jb_rel32_64) && jb.near_branch_target() == at {
        Tail::Loop {
            limit,
            end: jb.next_ip(),
        }
    } else {
        Tail::Not
    }
}

/// A 64-bit general register's number in the encoding (RAX 0 to R15 15).
fn gpr_number(reg: Register) -> Option<usize> {
    reg.is_gpr64().then(|| reg.number())
}

/// An XMM register's number, for the 16 a context holds.
fn xmm_number(reg: Register) -> Option<usize> {
    (reg.is_xmm() && reg.number() < 16).then(|| reg.number())
}

/// The mask of a field of this length (six bits; 0 means 64).
fn field_mask(len: u8) -> u64 {
    match len & 63 {
        0 => u64::MAX,
        n => (1 << n) - 1,
    }
}

/// `extrq`: the field of `value` at `index`, moved down to bit 0 and
/// zero-extended. A field that runs past bit 63 gives the bits up to 63.
fn extrq(value: u64, len: u8, index: u8) -> u64 {
    (value >> (index & 63)) & field_mask(len)
}

/// `insertq`: `dst` with its field at `index` replaced by the low bits of
/// `src`. The bits of a field that would run past bit 63 are dropped.
fn insertq(dst: u64, src: u64, len: u8, index: u8) -> u64 {
    let mask = field_mask(len);
    let at = index & 63;
    (dst & !(mask << at)) | ((src & mask) << at)
}

/// A field's length and index as a register holds them: bits 5:0 and 13:8
/// of the quadword (`extrq`'s source's low one, `insertq`'s source's high
/// one).
fn field_of(control: u64) -> (u8, u8) {
    ((control & 63) as u8, ((control >> 8) & 63) as u8)
}

/// The arithmetic flags of `cmp a, b` (of `a - b`).
fn cmp_flags(a: u64, b: u64) -> u32 {
    let r = a.wrapping_sub(b);
    let mut flags = 0;
    if a < b {
        flags |= CF;
    }
    if (r as u8).count_ones().is_multiple_of(2) {
        flags |= PF;
    }
    if (a ^ b ^ r) & 0x10 != 0 {
        flags |= AF;
    }
    if r == 0 {
        flags |= ZF;
    }
    if r >> 63 != 0 {
        flags |= SF;
    }
    if ((a ^ b) & (a ^ r)) >> 63 != 0 {
        flags |= OF;
    }
    flags
}

/// A stretch of the zeroing loop's iterations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Run {
    /// Iterations run, 1 or more.
    iterations: u64,
    /// RAX after them.
    rax: u64,
    /// The arithmetic flags of the last one's `cmp`.
    flags: u32,
    /// That `cmp` found RAX below the limit: the loop goes on.
    more: bool,
}

/// The loop's next iterations from `rax`, `max` (1 or more) at most, as the
/// processor runs them: iteration k zeroes the line of `rax + 64k`, then
/// compares `rax + 64(k + 1)` with `limit`, going on while it is below. The
/// lines zeroed are the `iterations` lines from `rax`'s.
fn zero_loop_run(rax: u64, limit: u64, max: u64) -> Run {
    let start = u128::from(rax);
    let line = u128::from(LINE);
    // The iteration whose `cmp` first finds RAX not below, counted without
    // wrapping. RAX cannot wrap before it (a wrap passes every limit), only
    // at it: then the wrapped value is compared, as the processor does, and
    // the loop may go on from there.
    let until_end = (u128::from(limit).saturating_sub(start))
        .div_ceil(line)
        .max(1);
    let iterations = until_end.min(u128::from(max.max(1)));
    let after = (start + line * iterations) as u64;
    Run {
        iterations: iterations as u64,
        rax: after,
        flags: cmp_flags(after, limit),
        more: after < limit,
    }
}

/// A writable region Windows named: start, end, answers left (0: the slot
/// is empty). Laid out for the patched loops' thunks, which read the
/// thread's slots and spend their answers too ([`build_zero_thunk`]).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Slot {
    start: u64,
    end: u64,
    uses: u64,
}

/// The bytes of a [`Slot`], as the thunks step through them.
const SLOT_BYTES: u8 = 24;
/// The slots of [`Regions`].
const REGION_SLOTS: usize = 4;

/// Writable regions Windows named, remembered by a thread.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Regions {
    slots: [Slot; REGION_SLOTS],
    /// The slot the next region takes.
    next: usize,
    /// Where a thunk keeps two of its scratch registers while it runs, so
    /// that it never moves the stack ([`build_zero_thunk`]); nothing else
    /// reads them.
    save: [u64; 2],
}

/// Where [`Regions::save`] is, for the thunks' `disp8`.
const REGIONS_SAVE: u8 = {
    let at = std::mem::offset_of!(Regions, save);
    assert!(at + 8 < 0x80);
    at as u8
};

impl Regions {
    const EMPTY: Regions = Regions {
        slots: [Slot {
            start: 0,
            end: 0,
            uses: 0,
        }; REGION_SLOTS],
        next: 0,
        save: [0; 2],
    };

    /// The end of a remembered region that holds `at`; each answer is one of
    /// the region's [`REGION_USES`].
    fn find(&mut self, at: u64) -> Option<u64> {
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.uses > 0 && s.start <= at && at < s.end)?;
        slot.uses -= 1;
        Some(slot.end)
    }

    fn remember(&mut self, start: u64, end: u64) {
        let i = self
            .slots
            .iter()
            .position(|s| s.uses == 0)
            .unwrap_or(self.next % self.slots.len());
        if let Some(slot) = self.slots.get_mut(i) {
            *slot = Slot {
                start,
                end,
                uses: REGION_USES,
            };
        }
        self.next = (i + 1) % self.slots.len();
    }
}

/// Answers Windows gave a thread about the page after an instruction's: the
/// instruction's address, whether that page is readable, and the answers left
/// (0: the slot is empty).
#[derive(Debug, Clone, Copy)]
struct Answers {
    slots: [(u64, bool, u32); 4],
    next: usize,
}

impl Answers {
    const EMPTY: Answers = Answers {
        slots: [(0, false, 0); 4],
        next: 0,
    };

    /// A remembered answer for `at`; each answer is one of its
    /// [`ANSWER_USES`], after which the slot is forgotten and the caller
    /// asks Windows again rather than trusting an aged positive.
    fn get(&mut self, at: u64) -> Option<bool> {
        let slot = self
            .slots
            .iter_mut()
            .find(|(a, _, uses)| *uses > 0 && *a == at)?;
        slot.2 -= 1;
        Some(slot.1)
    }

    fn put(&mut self, at: u64, readable: bool) {
        let i = self.next % self.slots.len();
        if let Some(slot) = self.slots.get_mut(i) {
            *slot = (at, readable, ANSWER_USES);
        }
        self.next = (i + 1) % self.slots.len();
    }
}

#[cfg(windows)]
thread_local! {
    static REGIONS: std::cell::Cell<Regions> = const { std::cell::Cell::new(Regions::EMPTY) };
    static ANSWERS: std::cell::Cell<Answers> = const { std::cell::Cell::new(Answers::EMPTY) };
}

/// Exceptions handled (diagnostics).
#[cfg(windows)]
static EMULATED: AtomicU64 = AtomicU64::new(0);
/// Questions to Windows about memory (diagnostics).
#[cfg(windows)]
static QUERIES: AtomicU64 = AtomicU64::new(0);
/// Bytes the zeroing loops zeroed (diagnostics).
#[cfg(windows)]
static ZEROED: AtomicU64 = AtomicU64::new(0);
/// The kinds of [`Op`] logged once, by [`Op::kind`]'s bits.
#[cfg(windows)]
static LOGGED: AtomicU32 = AtomicU32::new(0);
/// A thread is replacing a `clwb` (see [`jump_over`]).
#[cfg(windows)]
static REPLACING: AtomicBool = AtomicBool::new(false);

/// Does the work of the instruction at `ctx.Rip` if it is one the console's
/// processor has and this one may lack. Returns -1
/// (`EXCEPTION_CONTINUE_EXECUTION`) when it did, `ctx` then holding the
/// state the instruction would have left; 0 when it did not, `ctx`
/// unchanged.
///
/// # Safety
/// `ctx` is the faulting thread's context, from the exception being dispatched.
#[cfg(windows)]
pub(crate) unsafe fn emulate(ctx: &mut CONTEXT) -> i32 {
    let rip = ctx.Rip;
    let mut bytes = [0u8; WINDOW];
    let room = (PAGE - (rip & (PAGE - 1))).min(WINDOW as u64) as usize;
    // SAFETY: `room` bytes from `Rip` stay inside its page, which the
    // processor fetched the instruction from.
    unsafe { std::ptr::copy_nonoverlapping(rip as *const u8, bytes.as_mut_ptr(), room) };
    let mut decoded = classify(bytes.get(..room).unwrap_or(&[]), rip);
    if decoded.short && room < WINDOW && next_page_readable(rip) {
        // SAFETY: the rest of the window lies in the page after `Rip`'s,
        // which Windows said is readable.
        unsafe { std::ptr::copy_nonoverlapping(rip as *const u8, bytes.as_mut_ptr(), WINDOW) };
        decoded = classify(&bytes, rip);
    }
    let Some(op) = decoded.op else { return 0 };
    // SAFETY: forwarded from the caller.
    if !unsafe { apply(ctx, op, decoded.next) } {
        return 0;
    }
    let (name, bit) = op.kind();
    if LOGGED.fetch_or(bit, Relaxed) & bit == 0 {
        tracing::debug!(
            at = format_args!("{rip:#x}"),
            "console instruction: emulating {name}"
        );
    }
    let count = EMULATED.fetch_add(1, Relaxed) + 1;
    if count >= REPORT_FROM && count.is_power_of_two() {
        tracing::debug!(
            emulated = count,
            memory_queries = QUERIES.load(Relaxed),
            zeroed_mib = ZEROED.load(Relaxed) >> 20,
            "console instructions"
        );
    }
    -1
}

/// Does `op`'s work on `ctx`, `next` the address after it. False when it
/// cannot be done (memory that may not be written), `ctx` then unchanged.
///
/// # Safety
/// As [`emulate`].
#[cfg(windows)]
unsafe fn apply(ctx: &mut CONTEXT, op: Op, next: u64) -> bool {
    match op {
        Op::Clzero { addr32 } => {
            let address = if addr32 {
                ctx.Rax & 0xffff_ffff
            } else {
                ctx.Rax
            };
            let line = address & !(LINE - 1);
            if writable_end(line).is_none() {
                return false;
            }
            // SAFETY: the line lies in a region Windows said is writable
            // (lines are aligned, regions are whole pages).
            unsafe { std::ptr::write_bytes(line as *mut u8, 0, LINE as usize) };
        }
        Op::ZeroLoop { limit } => {
            let Some(limit) = gpr(ctx, limit).map(|r| *r) else {
                return false;
            };
            // SAFETY: forwarded from the caller.
            return unsafe { zero(ctx, limit, next) };
        }
        Op::Rdpru => {
            // MPERF and APERF; any other register reads as zero.
            let value = if ctx.Rcx as u32 <= 1 {
                let mut count = 0i64;
                // SAFETY: writes the counter to a local.
                unsafe { QueryPerformanceCounter(&mut count) };
                count as u64
            } else {
                0
            };
            ctx.Rax = value & 0xffff_ffff;
            ctx.Rdx = value >> 32;
        }
        Op::Rdpid { reg } => {
            // SAFETY: no arguments; reads the thread's processor number.
            let processor = unsafe { GetCurrentProcessorNumber() };
            let Some(r) = gpr(ctx, reg) else { return false };
            *r = u64::from(processor);
        }
        Op::Monitorx => {}
        Op::Mwaitx => std::hint::spin_loop(),
        Op::Clwb { plain } => {
            let len = next.saturating_sub(ctx.Rip) as usize;
            // SAFETY: the instruction's bytes, which the processor fetched.
            let replaced = unsafe { jump_over(ctx.Rip, len) };
            // One that stays faults at every execution, and the title
            // writes whole buffers back with a loop of them: the caller
            // does such a loop in one exception, so it is left to the
            // caller wherever the caller knows it: in its plain encoding,
            // with enough of the page left for the caller to read.
            if !replaced && plain && PAGE - (ctx.Rip & (PAGE - 1)) >= CALLER_READS {
                return false;
            }
        }
        Op::Extrq { dst, field } => {
            // SAFETY: an exception's context carries the XMM registers.
            let xmm = unsafe { &mut ctx.Anonymous.FltSave.XmmRegisters };
            let (len, index) = match field {
                Field::Immediate { len, index } => (len, index),
                Field::Register(src) => match xmm.get(src) {
                    Some(s) => field_of(s.Low),
                    None => return false,
                },
            };
            let Some(d) = xmm.get_mut(dst) else {
                return false;
            };
            *d = M128A {
                Low: extrq(d.Low, len, index),
                High: 0,
            };
        }
        Op::Insertq { dst, src, field } => {
            // SAFETY: as above.
            let xmm = unsafe { &mut ctx.Anonymous.FltSave.XmmRegisters };
            let Some(&s) = xmm.get(src) else { return false };
            let (len, index) = match field {
                Field::Immediate { len, index } => (len, index),
                Field::Register(_) => field_of(s.High as u64),
            };
            let Some(d) = xmm.get_mut(dst) else {
                return false;
            };
            *d = M128A {
                Low: insertq(d.Low, s.Low, len, index),
                High: 0,
            };
        }
        Op::Replaced => return true,
    }
    ctx.Rip = next;
    true
}

/// The zeroing loop at `ctx.Rip`, `end` the address after its `jb`: runs
/// it to its end, region by region, or until a line that may not be written
/// or [`ZERO_BUDGET`]; then `Rip` stays at the `clzero` and the loop goes on
/// from there (with a fault of the processor's own at a line it may not
/// write). False when not even the first line may be written.
///
/// # Safety
/// As [`emulate`].
#[cfg(windows)]
unsafe fn zero(ctx: &mut CONTEXT, limit: u64, end: u64) -> bool {
    // A patched loop's thunk reaches this thread's regions from here on.
    publish_regions();
    let mut rax = ctx.Rax;
    let mut flags = None;
    let mut zeroed = 0u64;
    let mut done = false;
    while zeroed < ZERO_BUDGET {
        let line = rax & !(LINE - 1);
        let Some(region_end) = writable_end(line) else {
            break;
        };
        let fits = region_end.saturating_sub(line) / LINE;
        let run = zero_loop_run(rax, limit, fits.min((ZERO_BUDGET - zeroed) / LINE));
        let bytes = run.iterations * LINE;
        // SAFETY: `run.iterations` lines from `line`'s, which fit in the
        // writable region that holds it.
        unsafe { std::ptr::write_bytes(line as *mut u8, 0, bytes as usize) };
        zeroed += bytes;
        rax = run.rax;
        flags = Some(run.flags);
        if !run.more {
            done = true;
            break;
        }
    }
    let Some(flags) = flags else { return false };
    ZEROED.fetch_add(zeroed, Relaxed);
    ctx.Rax = rax;
    ctx.EFlags = (ctx.EFlags & !ARITHMETIC) | flags;
    if done {
        ctx.Rip = end;
    }
    true
}

/// The general register of this number in `ctx`.
#[cfg(windows)]
fn gpr(ctx: &mut CONTEXT, number: usize) -> Option<&mut u64> {
    Some(match number {
        0 => &mut ctx.Rax,
        1 => &mut ctx.Rcx,
        2 => &mut ctx.Rdx,
        3 => &mut ctx.Rbx,
        4 => &mut ctx.Rsp,
        5 => &mut ctx.Rbp,
        6 => &mut ctx.Rsi,
        7 => &mut ctx.Rdi,
        8 => &mut ctx.R8,
        9 => &mut ctx.R9,
        10 => &mut ctx.R10,
        11 => &mut ctx.R11,
        12 => &mut ctx.R12,
        13 => &mut ctx.R13,
        14 => &mut ctx.R14,
        15 => &mut ctx.R15,
        _ => return None,
    })
}

/// What Windows says of the region that holds `at`.
#[cfg(windows)]
fn query(at: u64) -> Option<MEMORY_BASIC_INFORMATION> {
    QUERIES.fetch_add(1, Relaxed);
    // SAFETY: the structure is plain data, which VirtualQuery fills.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<MEMORY_BASIC_INFORMATION>();
    // SAFETY: asks about an address, any address, into a local.
    (unsafe { VirtualQuery(at as *const _, &mut info, size) } != 0).then_some(info)
}

/// The end of the writable region that holds `at`, or None if `at` may not
/// be written. Writable: committed, read-write or execute-read-write (a
/// caching modifier aside; a guard page is not). Asks Windows only when the
/// thread remembers no such region.
#[cfg(windows)]
fn writable_end(at: u64) -> Option<u64> {
    let remembered = REGIONS.try_with(|r| {
        let mut regions = r.get();
        let end = regions.find(at);
        r.set(regions);
        end
    });
    if let Ok(Some(end)) = remembered {
        return Some(end);
    }
    let info = query(at)?;
    let protect = info.Protect & !(PAGE_NOCACHE | PAGE_WRITECOMBINE);
    if info.State != MEM_COMMIT || (protect != PAGE_READWRITE && protect != PAGE_EXECUTE_READWRITE)
    {
        return None;
    }
    let start = info.BaseAddress as u64;
    let end = start.saturating_add(info.RegionSize as u64);
    let _ = REGIONS.try_with(|r| {
        let mut regions = r.get();
        regions.remember(start, end);
        r.set(regions);
    });
    Some(end)
}

/// Whether the page after the one holding `rip` is readable, asked once per
/// address and thread.
#[cfg(windows)]
fn next_page_readable(rip: u64) -> bool {
    let remembered = ANSWERS.try_with(|a| {
        let mut answers = a.get();
        let readable = answers.get(rip);
        a.set(answers);
        readable
    });
    if let Ok(Some(readable)) = remembered {
        return readable;
    }
    let page = (rip & !(PAGE - 1)).wrapping_add(PAGE);
    let readable = query(page).is_some_and(|info| {
        let readable = [
            PAGE_READONLY,
            PAGE_READWRITE,
            PAGE_WRITECOPY,
            PAGE_EXECUTE_READ,
            PAGE_EXECUTE_READWRITE,
            PAGE_EXECUTE_WRITECOPY,
        ];
        info.State == MEM_COMMIT
            && info.Protect & PAGE_GUARD == 0
            && readable.contains(&(info.Protect & 0xff))
    });
    let _ = ANSWERS.try_with(|a| {
        let mut answers = a.get();
        answers.put(rip, readable);
        a.set(answers);
    });
    readable
}

/// Puts a short jump to the next instruction over the first two bytes of
/// the `len`-byte instruction at `at`, so that a `clwb` there does not fault
/// again. Another thread may be running the same code, so the two bytes
/// change in one atomic store, which it sees whole or not at all (one that
/// faulted before it finds the jump and resumes: [`Op::Replaced`]); that
/// needs them inside one aligned 8-byte word, as they are at seven addresses
/// of eight. One thread replaces at a time, so that each gives the page back
/// the protection it found. False where any of this cannot be had: the
/// instruction is as it was.
///
/// # Safety
/// `len` bytes at `at` are code of the process.
#[cfg(windows)]
unsafe fn jump_over(at: u64, len: usize) -> bool {
    let word = at & !7;
    let shift = 8 * (at - word);
    // `EB rel8`: the displacement counts from the jump's end.
    let Some(Ok(displacement)) = len.checked_sub(2).map(i8::try_from) else {
        return false;
    };
    if shift > 48 {
        return false;
    }
    if REPLACING.swap(true, std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    let jump = (0xeb | u64::from(displacement as u8) << 8) << shift;
    let mask = 0xffff << shift;
    let mut old = 0;
    // SAFETY: an aligned word of code, made writable while it changes and
    // given its protection back; the store is atomic, so a thread running
    // the code sees the old instruction or the jump.
    let replaced = unsafe {
        let writable = VirtualProtect(word as *const _, 8, PAGE_EXECUTE_READWRITE, &mut old) != 0;
        if writable {
            let cell = AtomicU64::from_ptr(word as *mut u64);
            let _ = cell.fetch_update(Relaxed, Relaxed, |v| Some((v & !mask) | jump));
            VirtualProtect(word as *const _, 8, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), at as *const _, 2);
        }
        writable
    };
    REPLACING.store(false, std::sync::atomic::Ordering::Release);
    replaced
}

// The zeroing loops, patched at load.
//
// Ported from larpcity/larp #4648 (open: "binary-patch clzero zeroing loops
// on Intel CPUs") as carried in skuza-oss/vodka bcda79bd
// (crates/larp-loader/src/console_insn.rs), GPL-3.0-or-later, with credit to
// both: the CPUID test, the loop finder, the `call` over the loop, one thunk
// per limit register storing eight zero quadwords per aligned line, and the
// original loop kept in the thunk for an unaligned start. Ours differs in
// what the thunk may write: theirs stores up to the limit whatever the
// memory, so a loop that runs into a page not committed, read-only or with a
// guard faults inside its store, where `zero` refuses it. Ours stores only
// inside a region this thread's [`Regions`] holds (the bound `zero` uses,
// each call one of its answers) and hands any other line back to the
// original loop, and so to `emulate`, which asks Windows as it does today.
// Ours also keeps the loop's `cmp`/`jb` where they were (a jump to the
// `cmp`, a rotated loop's entry, still runs the loop: see [`patch_site`])
// and its thunks never move the stack (they have no unwind data, so every
// unwinder takes them for leaf functions: see [`build_zero_thunk`]).
// It is also off unless `LARP_PATCH_CLZERO=1`, and its counters are its own.

/// Section characteristic: executable.
const SCN_MEM_EXECUTE: u32 = 0x2000_0000;
/// The bytes of one thunk in the block: the thunk for limit register `r`
/// starts at `r * THUNK_STRIDE`, so none crosses a page.
const THUNK_STRIDE: usize = 512;
/// The thunks' code: 16 strides (two pages), made execute-read.
const THUNK_CODE: usize = 16 * THUNK_STRIDE;
/// With `LARP_CLZERO_STATS=1`, a writable page after the code holds the
/// thunks' counters, each on its own line.
const STATS_PAGE: usize = 4096;
/// Thunk calls.
const STAT_CALLS: usize = 0;
/// Lines the thunks zeroed themselves.
const STAT_LINES: usize = 64;
/// Calls handed to the original loop (unaligned, no region, past one).
const STAT_FALLBACKS: usize = 128;
/// Of those, the ones that started unaligned.
const STAT_UNALIGNED: usize = 192;
/// Where an x64 thread's TEB keeps its first TLS slots, and how many.
const TEB_TLS_SLOTS: u32 = 0x1480;
const TEB_SLOT_COUNT: u32 = 64;
/// `call rel32`.
const CALL_LEN: usize = 5;
/// The general registers by number, for the log.
const GPR_NAMES: [&str; 16] = [
    "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13",
    "r14", "r15",
];

/// A zeroing loop in a section: its offset, its bytes (`clzero` to the end
/// of `jb`) and its limit register's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Site {
    offset: usize,
    len: usize,
    limit: usize,
}

/// The zeroing loops in `code` (mapped at `at`) that a thunk replaces, and
/// those found but refused, with why.
fn find_zero_loops(code: &[u8], at: u64) -> (Vec<Site>, Vec<(usize, &'static str)>) {
    let mut sites = Vec::new();
    let mut refused = Vec::new();
    let mut i = 0;
    while i + 3 <= code.len() {
        if code.get(i..i + 3) != Some(&[0x0F, 0x01, 0xFC][..]) {
            i += 1;
            continue;
        }
        let window = code.get(i..(i + WINDOW).min(code.len())).unwrap_or(&[]);
        let ip = at + i as u64;
        let decoded = classify(window, ip);
        let Some(Op::ZeroLoop { limit }) = decoded.op else {
            i += 1;
            continue;
        };
        let len = decoded.next.wrapping_sub(ip) as usize;
        match site_refusal(code, i, len, limit) {
            None => sites.push(Site {
                offset: i,
                len,
                limit,
            }),
            Some(why) => refused.push((i, why)),
        }
        i += len.max(1);
    }
    (sites, refused)
}

/// Why the loop at `offset` may not be replaced, if it may not. A prefix
/// before the `clzero` (behind a REX byte or not) that the decoder, starting
/// at the `0F`, did not see would change what it zeroes (`64`/`65` a segment,
/// `67` a 32-bit address) or what the `call` put there does (`66`, `F2`,
/// `F3`, `F0`); such a byte may as well end the instruction before, and the
/// loop is then refused for nothing: it stays with `emulate`, as today.
fn site_refusal(code: &[u8], offset: usize, len: usize, limit: usize) -> Option<&'static str> {
    // RAX is the loop's own (the decoder already refuses it); RSP moves
    // under the thunk's pushes.
    if limit == 0 || limit == 4 || limit >= 16 {
        return Some("limit register");
    }
    if len < CALL_LEN || offset + len > code.len() {
        return Some("length");
    }
    let before = |k: usize| offset.checked_sub(k).and_then(|j| code.get(j)).copied();
    let mut back = 1;
    if before(1).is_some_and(|b| (0x40..=0x4F).contains(&b)) {
        back = 2;
    }
    if before(back).is_some_and(|b| matches!(b, 0x64 | 0x65 | 0x66 | 0x67 | 0xF0 | 0xF2 | 0xF3)) {
        return Some("prefix before clzero");
    }
    None
}

/// Puts a `call` to the thunk for its limit register over each site in
/// `code` (mapped at `at`), `thunks` the block's address ([`patch_site`]).
/// A site whose bytes no longer decode to the loop that was found, or whose
/// thunk is out of `rel32` reach, is left as it is. Per site: patched, or
/// why not.
fn patch_sites(
    code: &mut [u8],
    at: u64,
    thunks: u64,
    sites: &[Site],
) -> Vec<Result<(), &'static str>> {
    sites
        .iter()
        .map(|&site| patch_site(code, at, thunks, site))
        .collect()
}

/// The site's `clzero` and `add` become a `call` to the thunk and a short
/// jump to the loop's end; its `cmp rax, limit; jb` stay as they were, and
/// any byte left between is `int3`:
///
/// ```text
/// 0: call thunk        ; E8 rel32
/// 5: jmp end           ; EB, flags as the thunk left them
/// 7: int3 ...          ; up to the cmp (an imm32 add leaves 2 or 3)
/// k: cmp rax, limit    ; k = 3 + the add's length: 7, 9 or 10
///    jb 0              ; to the call
/// end:
/// ```
///
/// Entered at the top, the thunk runs the whole loop. Entered at the `cmp`
/// (a rotated loop, `jmp cond; top: ...; cond: cmp; jb top`, enters there)
/// it is the loop as it was: at or past the limit nothing happens, below
/// it the `jb` reaches the `call`, and the thunk goes on from RAX as the
/// loop's do-while would. Calling over the whole loop instead would leave
/// NOP bytes at the `cmp` that decode from there as `add [rax], ...`: one
/// byte of the title's corrupted, the zeroing skipped. Only an entry at the
/// `add` (inside the `rel32`) is not kept, and compilers make none.
fn patch_site(code: &mut [u8], at: u64, thunks: u64, site: Site) -> Result<(), &'static str> {
    let Site { offset, len, limit } = site;
    let ip = at + offset as u64;
    let bytes = code.get(offset..offset + len).ok_or("length")?;
    let decoded = classify(bytes, ip);
    if decoded.short
        || decoded.op != Some(Op::ZeroLoop { limit })
        || decoded.next != ip + len as u64
    {
        return Err("bytes changed");
    }
    // The `cmp`'s offset: after the 3-byte `clzero` and the `add`.
    let add = bytes.get(3..).unwrap_or(&[]);
    let cmp = 3 + Decoder::with_ip(64, add, ip + 3, DecoderOptions::NONE)
        .decode()
        .len();
    let jump = CALL_LEN + 2;
    let skip = len.checked_sub(jump).and_then(|n| i8::try_from(n).ok());
    let (Some(skip), true) = (skip, cmp >= jump && cmp < len) else {
        return Err("length");
    };
    let target = thunks + (limit * THUNK_STRIDE) as u64;
    let rel = i32::try_from(target.wrapping_sub(ip + CALL_LEN as u64) as i64)
        .map_err(|_| "thunk out of reach")?;
    let bytes = code.get_mut(offset..offset + cmp).ok_or("length")?;
    bytes.fill(0xCC);
    bytes[0] = 0xE8;
    bytes[1..CALL_LEN].copy_from_slice(&rel.to_le_bytes());
    bytes[CALL_LEN] = 0xEB;
    bytes[CALL_LEN + 1] = skip as u8;
    Ok(())
}

/// A thunk's code as it is written: bytes, labels, and the `rel32` jumps
/// to them, resolved at the end.
struct Asm {
    code: Vec<u8>,
    /// The thunk's offset in the block, for the counters' `rip`-relative
    /// addresses.
    at: usize,
    labels: [Option<usize>; 16],
    jumps: Vec<(usize, usize)>,
}

const JB: [u8; 2] = [0x0F, 0x82];
const JAE: [u8; 2] = [0x0F, 0x83];
const JE: [u8; 2] = [0x0F, 0x84];
const JNE: [u8; 2] = [0x0F, 0x85];
const JMP: [u8; 1] = [0xE9];
/// `lock inc qword [rip + disp32]`, without the displacement.
const LOCK_INC: [u8; 4] = [0xF0, 0x48, 0xFF, 0x05];

impl Asm {
    fn new(at: usize) -> Asm {
        Asm {
            code: Vec::with_capacity(THUNK_STRIDE),
            at,
            labels: [None; 16],
            jumps: Vec::new(),
        }
    }

    fn put(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }

    fn here(&mut self, label: usize) {
        if let Some(l) = self.labels.get_mut(label) {
            *l = Some(self.code.len());
        }
    }

    fn jump(&mut self, opcode: &[u8], label: usize) {
        self.put(opcode);
        self.jumps.push((self.code.len(), label));
        self.put(&[0; 4]);
    }

    /// An instruction ending in a `rip`-relative displacement to the counter
    /// at `counter` in the stats page.
    fn counter(&mut self, opcode: &[u8], counter: usize) {
        self.put(opcode);
        let next = self.at + self.code.len() + 4;
        let disp = (THUNK_CODE + counter) as i64 - next as i64;
        self.put(&(disp as i32).to_le_bytes());
    }

    fn finish(mut self) -> Vec<u8> {
        for &(at, label) in &self.jumps {
            let target = self.labels.get(label).copied().flatten().unwrap_or(at + 4);
            let rel = (target as i64 - (at + 4) as i64) as i32;
            if let Some(field) = self.code.get_mut(at..at + 4) {
                field.copy_from_slice(&rel.to_le_bytes());
            }
        }
        self.code
    }
}

/// A REX prefix: W, and the high bits of the ModRM reg and r/m registers.
fn rex(reg: usize, rm: usize) -> u8 {
    0x48 | (((reg >> 3) & 1) as u8) << 2 | ((rm >> 3) & 1) as u8
}

fn low(r: usize) -> u8 {
    (r & 7) as u8
}

/// `cmp rax, r`: the flags of `rax - r`, as the loop's own `cmp`.
fn cmp_rax(r: usize) -> [u8; 3] {
    [rex(r, 0), 0x39, 0xC0 | low(r) << 3]
}

/// An instruction on `[base + disp8]` (`base` not RSP, R12: no SIB).
fn on_memory(opcode: u8, reg: usize, base: usize, disp: u8) -> [u8; 4] {
    [
        rex(reg, base),
        opcode,
        0x40 | low(reg) << 3 | low(base),
        disp,
    ]
}

/// The TEB slots of the TLS indexes the thunks use: `regions` holds the
/// thread's [`Regions`] address (published by `zero`), `save` the scratch
/// register the thunk needs to reach them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThunkSlots {
    regions: u32,
    save: u32,
}

/// `mov gs:[1480h + 8 * slot], r` (`store`) or `mov r, gs:[...]`.
fn on_teb_slot(store: bool, r: usize, slot: u32) -> Vec<u8> {
    let opcode = if store { 0x89 } else { 0x8B };
    let mut bytes = vec![0x65, rex(r, 0), opcode, low(r) << 3 | 4, 0x25];
    bytes.extend_from_slice(&(TEB_TLS_SLOTS + 8 * slot).to_le_bytes());
    bytes
}

/// The thunk that replaces the loop whose limit is in general register
/// `limit`, at offset `at` of the block, reading the thread's [`Regions`]
/// through the TEB slots `slots`. Entered by `call` with RAX the loop's
/// first address, it leaves what the loop leaves: RAX past the last line,
/// the flags of the last `cmp rax, limit`, every other register as it was.
///
/// ```text
///         [lock inc calls]
///         test al, 3Fh            ; unaligned: the original loop
///         jnz unaligned
///         mov gs:[1480h + 8 * save], s1
///         mov s1, gs:[1480h + 8 * regions]    ; this thread's Regions
///         test s1, s1
///         jz nothing
///         mov [s1 + SAVE], s2 [; mov [s1 + SAVE + 8], s3]
///         ; per slot i: uses != 0 && start <= rax < end
///         cmp qword [s1 + 24i + 16], 0 / je next_i
///         cmp rax, [s1 + 24i]          / jb next_i
///         cmp rax, [s1 + 24i + 8]      / jae next_i
///         dec qword [s1 + 24i + 16]    ; one of the region's answers
///         mov s2, [s1 + 24i + 8]       / jmp found
///         ...
///         jmp miss
/// found:  and s2, -40h            ; the end, a line boundary
///         [mov s3, rax]
/// loop:   cmp rax, s2             ; past the region: hand the rest back
///         jae handback
///         mov qword [rax + 8k], 0 ; k = 0..7
///         add rax, 40h
///         cmp rax, limit
///         jb loop
///         [lines += (rax - s3) / 64; cmp rax, limit; mov s3, [s1 + SAVE + 8]]
///         mov s2, [s1 + SAVE]
///         mov s1, gs:[1480h + 8 * save]
///         ret
/// handback: [lines += (rax - s3) / 64]
/// miss:   [mov s3, [s1 + SAVE + 8]]
///         mov s2, [s1 + SAVE]
/// nothing: mov s1, gs:[1480h + 8 * save]
///         [lock inc fallbacks]
///         jmp fallback
/// unaligned: [lock inc unaligned; lock inc fallbacks]
/// fallback: clzero; add rax, 40h; cmp rax, limit; jb fallback; ret
/// ```
///
/// The scratch registers are the first of R11, R10, R9, R8 that are not the
/// limit; the bracketed parts are there with `stats` only. The thunk never
/// moves the stack: RSP points at its return address from its first
/// instruction to its `ret`. It has no unwind data, so the unwinders
/// (`RtlVirtualUnwind`'s callers, the crash report's walk, the GPU layer's
/// attribution of guarded writes) take it for a leaf function, and that is
/// what it is wherever it faults, its stores into memory a handler of the
/// GPU layer guards or commits on demand among them; the scratch registers
/// are volatile, which no unwinder restores. So the scratch registers are
/// kept in the thread's own [`Regions::save`] and TEB slot, not pushed. A
/// line handed back is one the thunk did not write; the original loop from
/// there faults into `emulate`, which zeroes it if Windows says it may be
/// written and otherwise refuses it, as before.
fn build_zero_thunk(limit: usize, slots: ThunkSlots, at: usize, stats: bool) -> Vec<u8> {
    const UNALIGNED: usize = 0;
    const MISS: usize = 1;
    const NOTHING: usize = 2;
    const FOUND: usize = 3;
    const LOOP: usize = 4;
    const HANDBACK: usize = 5;
    const FALLBACK: usize = 6;
    const NEXT: usize = 7;
    let scratch: Vec<usize> = [11, 10, 9, 8].into_iter().filter(|&r| r != limit).collect();
    let (s1, s2, s3) = (scratch[0], scratch[1], scratch[2]);
    let cmp_limit = cmp_rax(limit);
    // lines += (rax - s3) / 64; s3 is spent.
    let lines = |a: &mut Asm| {
        a.put(&[rex(0, s3), 0x29, 0xC0 | low(s3)]); // sub s3, rax
        a.put(&[rex(0, s3), 0xF7, 0xD8 | low(s3)]); // neg s3
        a.put(&[rex(0, s3), 0xC1, 0xE8 | low(s3), 6]); // shr s3, 6
        a.counter(&[0xF0, rex(s3, 0), 0x01, 0x05 | low(s3) << 3], STAT_LINES); // lock add
    };
    // s2 (and s3) back from the thread's Regions, s1 still pointing at them.
    let restore = |a: &mut Asm| {
        if stats {
            a.put(&on_memory(0x8B, s3, s1, REGIONS_SAVE + 8));
        }
        a.put(&on_memory(0x8B, s2, s1, REGIONS_SAVE));
    };

    let mut a = Asm::new(at);
    if stats {
        a.counter(&LOCK_INC, STAT_CALLS);
    }
    a.put(&[0xA8, 0x3F]); // test al, 3Fh
    a.jump(&JNE, UNALIGNED);
    a.put(&on_teb_slot(true, s1, slots.save));
    a.put(&on_teb_slot(false, s1, slots.regions));
    a.put(&[rex(s1, s1), 0x85, 0xC0 | low(s1) << 3 | low(s1)]); // test s1, s1
    a.jump(&JE, NOTHING);
    a.put(&on_memory(0x89, s2, s1, REGIONS_SAVE));
    if stats {
        a.put(&on_memory(0x89, s3, s1, REGIONS_SAVE + 8));
    }
    for i in 0..REGION_SLOTS {
        let d = i as u8 * SLOT_BYTES;
        let next = NEXT + i;
        let mut uses = on_memory(0x83, 7, s1, d + 16).to_vec(); // cmp qword [..], 0
        uses.push(0);
        a.put(&uses);
        a.jump(&JE, next);
        a.put(&on_memory(0x3B, 0, s1, d)); // cmp rax, [start]
        a.jump(&JB, next);
        a.put(&on_memory(0x3B, 0, s1, d + 8)); // cmp rax, [end]
        a.jump(&JAE, next);
        a.put(&on_memory(0xFF, 1, s1, d + 16)); // dec qword [uses]
        a.put(&on_memory(0x8B, s2, s1, d + 8)); // mov s2, [end]
        a.jump(&JMP, FOUND);
        a.here(next);
    }
    a.jump(&JMP, MISS);

    a.here(FOUND);
    a.put(&[rex(0, s2), 0x83, 0xE0 | low(s2), 0xC0]); // and s2, -40h
    if stats {
        a.put(&[rex(0, s3), 0x89, 0xC0 | low(s3)]); // mov s3, rax
    }
    a.here(LOOP);
    a.put(&cmp_rax(s2));
    a.jump(&JAE, HANDBACK);
    a.put(&[0x48, 0xC7, 0x00, 0, 0, 0, 0]);
    for disp in [8u8, 16, 24, 32, 40, 48, 56] {
        a.put(&[0x48, 0xC7, 0x40, disp, 0, 0, 0, 0]);
    }
    a.put(&[0x48, 0x83, 0xC0, 0x40]); // add rax, 40h
    a.put(&cmp_limit);
    a.jump(&JB, LOOP);
    if stats {
        lines(&mut a);
        a.put(&cmp_limit); // the loop's flags again
    }
    // Loads only from here: the flags stay the loop's.
    restore(&mut a);
    a.put(&on_teb_slot(false, s1, slots.save));
    a.put(&[0xC3]);

    a.here(HANDBACK);
    if stats {
        lines(&mut a);
    }
    a.here(MISS);
    restore(&mut a);
    a.here(NOTHING);
    a.put(&on_teb_slot(false, s1, slots.save));
    if stats {
        a.counter(&LOCK_INC, STAT_FALLBACKS);
    }
    a.jump(&JMP, FALLBACK);

    a.here(UNALIGNED);
    if stats {
        a.counter(&LOCK_INC, STAT_UNALIGNED);
        a.counter(&LOCK_INC, STAT_FALLBACKS);
    }
    a.here(FALLBACK);
    // The original loop, as `classify` knows it: clzero; add rax, 40h;
    // cmp rax, limit; jb back to the clzero (-12); ret.
    a.put(&[0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40]);
    a.put(&cmp_limit);
    a.put(&[0x72, 0xF4, 0xC3]);
    a.finish()
}

/// The TLS slot through which the thunks find each thread's [`Regions`]
/// (`u32::MAX` until loops are patched).
#[cfg(windows)]
static THUNK_SLOT: AtomicU32 = AtomicU32::new(u32::MAX);
/// Loops patched (diagnostics).
#[cfg(windows)]
static PATCHED: AtomicU64 = AtomicU64::new(0);
/// The thunks' counter pages, with `LARP_CLZERO_STATS=1`.
#[cfg(windows)]
static STATS_PAGES: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

#[cfg(windows)]
thread_local! {
    /// This thread's [`REGIONS`] is in its slot of [`THUNK_SLOT`].
    static PUBLISHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Puts the address of this thread's [`REGIONS`] in its slot of
/// [`THUNK_SLOT`], once, so that a thunk reads and spends the regions
/// `zero` remembers. Until then the thread's thunks find no region and hand
/// every loop to `emulate`, which comes here. Leaves the thread's last error
/// as it was. The address holds for the thread's life: the cell has no
/// destructor, and a thread runs no title code once it is gone.
#[cfg(windows)]
fn publish_regions() {
    let slot = THUNK_SLOT.load(Relaxed);
    if slot == u32::MAX {
        return;
    }
    let _ = PUBLISHED.try_with(|published| {
        if published.get() {
            return;
        }
        let Ok(regions) = REGIONS.try_with(|r| r.as_ptr()) else {
            return;
        };
        // SAFETY: the calling thread's own slot of an index this process
        // allocated, one of the TEB's 64: no allocation.
        unsafe {
            let error = windows_sys::Win32::Foundation::GetLastError();
            windows_sys::Win32::System::Threading::TlsSetValue(slot, regions.cast());
            windows_sys::Win32::Foundation::SetLastError(error);
        }
        published.set(true);
    });
}

/// The thunks' two TLS indexes ([`ThunkSlots`]; `regions` goes to
/// [`THUNK_SLOT`]), allocated once: both among the 64 the TEB holds itself,
/// as the thunks reach them at fixed `gs:` offsets.
#[cfg(windows)]
fn thunk_slots() -> Option<ThunkSlots> {
    use windows_sys::Win32::System::Threading::{TLS_OUT_OF_INDEXES, TlsAlloc, TlsFree};
    static SLOTS: std::sync::OnceLock<Option<ThunkSlots>> = std::sync::OnceLock::new();
    // SAFETY: allocates a TLS index of the process.
    let alloc = || match unsafe { TlsAlloc() } {
        TLS_OUT_OF_INDEXES => None,
        index if index >= TEB_SLOT_COUNT => {
            // SAFETY: the index allocated above, unused.
            unsafe { TlsFree(index) };
            None
        }
        index => Some(index),
    };
    *SLOTS.get_or_init(|| {
        let regions = alloc()?;
        let Some(save) = alloc() else {
            // SAFETY: the index allocated above, unused.
            unsafe { TlsFree(regions) };
            return None;
        };
        Some(ThunkSlots { regions, save })
    })
}

/// Whether the processor has `clzero` (CPUID 8000_0008h, EBX bit 0).
#[cfg(windows)]
fn host_has_clzero() -> bool {
    use std::arch::x86_64::__cpuid;
    __cpuid(0x8000_0000).eax >= 0x8000_0008 && __cpuid(0x8000_0008).ebx & 1 != 0
}

/// Whether the environment variable says 1, on, true or yes.
#[cfg(windows)]
fn env_on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "on" | "true" | "yes"
        )
    })
}

/// The thunks' counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ThunkStats {
    calls: u64,
    lines: u64,
    fallbacks: u64,
    unaligned: u64,
}

/// The counters of the stats page at `page`.
///
/// # Safety
/// `page` is a stats page of ours, live.
#[cfg(windows)]
unsafe fn read_stats(page: usize) -> ThunkStats {
    // SAFETY: aligned counters in the page, which the thunks change only
    // with locked instructions.
    let at = |off: usize| unsafe { AtomicU64::from_ptr((page + off) as *mut u64).load(Relaxed) };
    ThunkStats {
        calls: at(STAT_CALLS),
        lines: at(STAT_LINES),
        fallbacks: at(STAT_FALLBACKS),
        unaligned: at(STAT_UNALIGNED),
    }
}

/// The counters of every block's thunks.
#[cfg(windows)]
fn thunk_stats() -> ThunkStats {
    let pages = STATS_PAGES.lock().unwrap_or_else(|e| e.into_inner());
    pages.iter().fold(ThunkStats::default(), |sum, &page| {
        // SAFETY: the pages are leaked with their blocks.
        let s = unsafe { read_stats(page) };
        ThunkStats {
            calls: sum.calls + s.calls,
            lines: sum.lines + s.lines,
            fallbacks: sum.fallbacks + s.fallbacks,
            unaligned: sum.unaligned + s.unaligned,
        }
    })
}

/// With `LARP_CLZERO_STATS=1`, a thread that logs the loops patched, the
/// thunks' counters and the exceptions `emulate` handled, every 5 s (also
/// with the patch off, for the A/B).
#[cfg(windows)]
fn start_stats_reporter() {
    if !env_on("LARP_CLZERO_STATS") {
        return;
    }
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("clzero-stats".into())
            .spawn(|| {
                let mut then = std::time::Instant::now();
                let mut last = (0u64, 0u64, 0u64);
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    let now = std::time::Instant::now();
                    let secs = now.duration_since(then).as_secs_f64().max(1e-3);
                    let s = thunk_stats();
                    let emulated = EMULATED.load(Relaxed);
                    let queries = QUERIES.load(Relaxed);
                    let rate = |now: u64, before: u64| now.saturating_sub(before) as f64 / secs;
                    tracing::info!(
                        patched = PATCHED.load(Relaxed),
                        thunk_calls = s.calls,
                        thunk_calls_per_s = format_args!("{:.0}", rate(s.calls, last.0)),
                        lines_zeroed = s.lines,
                        fallbacks = s.fallbacks,
                        unaligned = s.unaligned,
                        emulated,
                        emulated_per_s = format_args!("{:.0}", rate(emulated, last.1)),
                        memory_queries_per_s = format_args!("{:.0}", rate(queries, last.2)),
                        veh_zeroed_mib = ZEROED.load(Relaxed) >> 20,
                        "clzero stats"
                    );
                    then = now;
                    last = (s.calls, emulated, queries);
                }
            });
    });
}

/// Writes the thunks into `block`, one per limit register (RAX and RSP
/// have none), and makes them execute-read; with `stats`, the page after
/// them stays writable for their counters.
///
/// # Safety
/// `block` is [`THUNK_CODE`] writable bytes of ours, a page boundary, with
/// [`STATS_PAGE`] more after them when `stats`.
#[cfg(windows)]
unsafe fn emit_thunks(block: *mut u8, slots: ThunkSlots, stats: bool) -> anyhow::Result<()> {
    // SAFETY: forwarded from the caller.
    let code = unsafe { std::slice::from_raw_parts_mut(block, THUNK_CODE) };
    code.fill(0xCC);
    for limit in (1..16).filter(|&r| r != 4) {
        let at = limit * THUNK_STRIDE;
        let thunk = build_zero_thunk(limit, slots, at, stats);
        if thunk.len() > THUNK_STRIDE {
            anyhow::bail!("clzero thunk of {} bytes", thunk.len());
        }
        if let Some(to) = code.get_mut(at..at + thunk.len()) {
            to.copy_from_slice(&thunk);
        }
    }
    let mut old = 0;
    // SAFETY: our own block, made execute-read and flushed.
    unsafe {
        if VirtualProtect(block as _, THUNK_CODE, PAGE_EXECUTE_READ, &mut old) == 0 {
            anyhow::bail!(
                "VirtualProtect(clzero thunks) failed: {}",
                std::io::Error::last_os_error()
            );
        }
        FlushInstructionCache(GetCurrentProcess(), block as _, THUNK_CODE);
    }
    Ok(())
}

/// With `LARP_PATCH_CLZERO=1` (off by default, for the A/B) on a processor
/// without `clzero`, turns each zeroing loop of the image's executable
/// sections into a call to a thunk of ours ([`build_zero_thunk`]), so that
/// the loops stop faulting into [`emulate`]. Each site patched or refused is
/// logged once, by RVA. Returns the loops patched; anything that cannot be
/// had leaves the loops to `emulate`, as before.
///
/// # Safety
/// `base` is the mapped image `info` describes, and no title code has run.
#[cfg(windows)]
pub(crate) unsafe fn patch_clzero_loops(base: usize, info: &larp_pe::ImageInfo) -> usize {
    start_stats_reporter();
    if !env_on("LARP_PATCH_CLZERO") {
        return 0;
    }
    if host_has_clzero() {
        tracing::info!("clzero patch: the processor has clzero, loops left as they are");
        return 0;
    }
    let mut found = Vec::new();
    for section in info
        .sections
        .iter()
        .filter(|s| s.characteristics & SCN_MEM_EXECUTE != 0)
    {
        let start = base + section.rva as usize;
        let len = section.virtual_size as usize;
        // SAFETY: an executable section of the mapped image, readable.
        let code = unsafe { std::slice::from_raw_parts(start as *const u8, len) };
        let (sites, refused) = find_zero_loops(code, start as u64);
        for (offset, why) in refused {
            tracing::info!(
                rva = format_args!("{:#x}", section.rva as usize + offset),
                why,
                "clzero patch: loop refused"
            );
        }
        if !sites.is_empty() {
            found.push((start, len, section.rva as usize, sites));
        }
    }
    if found.is_empty() {
        tracing::info!("clzero patch: no zeroing loop found");
        return 0;
    }
    let Some(slots) = thunk_slots() else {
        tracing::warn!("clzero patch: no two TLS slots among the TEB's 64, loops left as they are");
        return 0;
    };
    let stats = env_on("LARP_CLZERO_STATS");
    let len = THUNK_CODE + if stats { STATS_PAGE } else { 0 };
    let block = match crate::tls::near_block(base, info.size_of_image as usize, len) {
        Ok(block) => block,
        Err(e) => {
            tracing::warn!("clzero patch: {e:#}, loops left as they are");
            return 0;
        }
    };
    // SAFETY: a fresh block of `len` writable bytes, page-aligned.
    if let Err(e) = unsafe { emit_thunks(block, slots, stats) } {
        tracing::warn!("clzero patch: {e:#}, loops left as they are");
        return 0;
    }
    if stats {
        STATS_PAGES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(block as usize + THUNK_CODE);
    }
    THUNK_SLOT.store(slots.regions, Relaxed);
    let mut patched = 0u64;
    for (start, len, rva, sites) in found {
        let mut old = 0;
        // SAFETY: the section is part of the mapped image.
        if unsafe { VirtualProtect(start as _, len, PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
            tracing::warn!(
                rva = format_args!("{rva:#x}"),
                "clzero patch: VirtualProtect failed: {}",
                std::io::Error::last_os_error()
            );
            continue;
        }
        // SAFETY: writable now, and no title code runs yet.
        let code = unsafe { std::slice::from_raw_parts_mut(start as *mut u8, len) };
        let results = patch_sites(code, start as u64, block as u64, &sites);
        // SAFETY: restoring the protection we changed; flushing the code.
        unsafe {
            VirtualProtect(start as _, len, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), start as _, len);
        }
        for (site, result) in sites.iter().zip(results) {
            let at = format!("{:#x}", rva + site.offset);
            let limit = GPR_NAMES.get(site.limit).copied().unwrap_or("?");
            match result {
                Ok(()) => {
                    patched += 1;
                    tracing::info!(rva = %at, limit, len = site.len, "clzero patch: loop patched");
                }
                Err(why) => tracing::info!(rva = %at, limit, why, "clzero patch: loop refused"),
            }
        }
    }
    PATCHED.fetch_add(patched, Relaxed);
    tracing::info!(
        patched,
        stats,
        base = format_args!("{base:#x}"),
        "clzero patch: zeroing loops call native thunks"
    );
    patched as usize
}

#[cfg(test)]
mod answer_tests {
    use super::*;

    // larpcity/larp 3b2ba02 (#4362), GPL-3.0-or-later.
    #[test]
    fn an_answer_is_forgotten_after_its_uses() {
        // Both answers are cached, so both must decay: a stale "unreadable"
        // keeps the emulator off a page that has since become readable.
        for readable in [true, false] {
            let mut answers = Answers::EMPTY;
            answers.put(0x1_000, readable);
            for _ in 0..ANSWER_USES {
                assert_eq!(answers.get(0x1_000), Some(readable));
            }
            // Spent: the caller asks Windows again instead of trusting it,
            // and the fresh answer it stores is the one given from then on.
            assert_eq!(answers.get(0x1_000), None);
            answers.put(0x1_000, !readable);
            assert_eq!(answers.get(0x1_000), Some(!readable));
        }
    }
}

/// The patched loops (larpcity/larp #4648, skuza-oss/vodka bcda79bd;
/// GPL-3.0-or-later), with our bound.
#[cfg(all(test, windows))]
mod clzero_patch_tests {
    use super::*;
    use iced_x86::Mnemonic;
    use windows_sys::Win32::Foundation::{
        EXCEPTION_ACCESS_VIOLATION, EXCEPTION_ILLEGAL_INSTRUCTION,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_POINTERS, RemoveVectoredExceptionHandler,
    };
    use windows_sys::Win32::System::Memory::{MEM_RELEASE, MEM_RESERVE, VirtualAlloc, VirtualFree};

    /// `clzero; add rax, 40h; cmp rax, rdx; jb` back.
    const LOOP_RDX: [u8; 12] = [
        0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, 0x48, 0x39, 0xD0, 0x72, 0xF4,
    ];
    const AT: u64 = 0x7FF6_8000_0000;

    /// `loop` at offset 5 of NOPs, after `before`.
    fn in_code(before: &[u8], loop_bytes: &[u8]) -> Vec<u8> {
        let mut code = vec![0x90; 5];
        code.extend_from_slice(before);
        code.extend_from_slice(loop_bytes);
        code.extend_from_slice(&[0x90; 16]);
        code
    }

    #[test]
    fn the_finder_takes_each_form_of_the_loop() {
        let forms: [(&[u8], usize); 5] = [
            (&LOOP_RDX, 2),
            // cmp rax, r12
            (
                &[
                    0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, 0x4C, 0x39, 0xE0, 0x72, 0xF4,
                ],
                12,
            ),
            // cmp rax, rcx the other way (3B)
            (
                &[
                    0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, 0x48, 0x3B, 0xC1, 0x72, 0xF4,
                ],
                1,
            ),
            // add rax, imm32; cmp rax, r9
            (
                &[
                    0x0F, 0x01, 0xFC, 0x48, 0x05, 0x40, 0, 0, 0, 0x4C, 0x39, 0xC8, 0x72, 0xF2,
                ],
                9,
            ),
            // cmp rax, r15; jb rel32
            (
                &[
                    0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, 0x4C, 0x39, 0xF8, 0x0F, 0x82, 0xF0,
                    0xFF, 0xFF, 0xFF,
                ],
                15,
            ),
        ];
        for (bytes, limit) in forms {
            let (sites, refused) = find_zero_loops(&in_code(&[], bytes), AT);
            let site = Site {
                offset: 5,
                len: bytes.len(),
                limit,
            };
            assert_eq!(sites, vec![site], "{bytes:02x?}");
            assert!(refused.is_empty());
        }
        // A REX byte before the clzero changes nothing the call minds.
        let (sites, _) = find_zero_loops(&in_code(&[0x48], &LOOP_RDX), AT);
        assert_eq!(sites.len(), 1);
        // Two loops, both found.
        let mut two = in_code(&[], &LOOP_RDX);
        two.extend_from_slice(&LOOP_RDX);
        let (sites, _) = find_zero_loops(&two, AT);
        let offsets: Vec<usize> = sites.iter().map(|s| s.offset).collect();
        assert_eq!(offsets, vec![5, 33]);
    }

    #[test]
    fn the_finder_passes_over_what_is_not_the_loop_and_refuses_what_it_cannot_take() {
        let mut not = Vec::new();
        // jb elsewhere; jae; add 20h; cmp rbx, rdx; cut short.
        let mut b = LOOP_RDX;
        b[11] = 0xF3;
        not.push(b.to_vec());
        let mut b = LOOP_RDX;
        b[10] = 0x73;
        not.push(b.to_vec());
        let mut b = LOOP_RDX;
        b[6] = 0x20;
        not.push(b.to_vec());
        let mut b = LOOP_RDX;
        b[9] = 0xD3;
        not.push(b.to_vec());
        for bytes in &not {
            let (sites, refused) = find_zero_loops(&in_code(&[], bytes), AT);
            assert!(sites.is_empty() && refused.is_empty(), "{bytes:02x?}");
        }
        let mut short = vec![0x90; 5];
        short.extend_from_slice(&LOOP_RDX[..11]);
        assert_eq!(find_zero_loops(&short, AT), (vec![], vec![]));

        // A prefix the call cannot keep, behind a REX byte or not.
        for before in [
            &[0x67][..],
            &[0x65][..],
            &[0x64, 0x48][..],
            &[0x66][..],
            &[0xF3][..],
        ] {
            let (sites, refused) = find_zero_loops(&in_code(before, &LOOP_RDX), AT);
            assert!(sites.is_empty(), "{before:02x?}");
            assert_eq!(refused, vec![(5 + before.len(), "prefix before clzero")]);
        }
        // cmp rax, rsp: the stack moves under the thunk.
        let mut rsp = LOOP_RDX;
        rsp[9] = 0xE0;
        let (sites, refused) = find_zero_loops(&in_code(&[], &rsp), AT);
        assert!(sites.is_empty());
        assert_eq!(refused, vec![(5, "limit register")]);
    }

    #[test]
    fn a_site_becomes_a_call_and_a_jump_only_while_its_bytes_are_the_loop() {
        let thunks = AT + 0x10_0000;
        let mut code = in_code(&[], &LOOP_RDX);
        let (sites, _) = find_zero_loops(&code, AT);
        assert_eq!(patch_sites(&mut code, AT, thunks, &sites), vec![Ok(())]);
        assert_eq!(code[5], 0xE8);
        let rel = (thunks + 2 * THUNK_STRIDE as u64) as i64 - (AT + 5 + 5) as i64;
        assert_eq!(code[6..10], i32::try_from(rel).unwrap().to_le_bytes());
        // jmp to the loop's end, then its own cmp and jb, untouched.
        assert_eq!(code[10..12], [0xEB, 5]);
        assert_eq!(code[12..17], LOOP_RDX[7..]);
        assert_eq!(code[..5], [0x90; 5]);
        assert_eq!(code[17..], [0x90; 16]);
        // From the cmp, what the loop had: cmp rax, rdx; jb to the call.
        let mut decoder = Decoder::with_ip(64, &code[12..17], AT + 12, DecoderOptions::NONE);
        let cmp = decoder.decode();
        let jb = decoder.decode();
        assert_eq!(cmp.mnemonic(), Mnemonic::Cmp);
        assert_eq!((jb.mnemonic(), jb.near_branch_target()), (Mnemonic::Jb, AT + 5));

        // add rax, imm32 (6 and 7 bytes): int3 up to the cmp.
        for (add, limit) in [
            (&[0x48, 0x05, 0x40, 0, 0, 0][..], 0x4C),
            (&[0x48, 0x81, 0xC0, 0x40, 0, 0, 0][..], 0x48),
        ] {
            let mut bytes = vec![0x0F, 0x01, 0xFC];
            bytes.extend_from_slice(add);
            let cmp = bytes.len();
            bytes.extend_from_slice(&[limit, 0x39, 0xC8]); // cmp rax, r9 / rcx
            bytes.extend_from_slice(&[0x72, (-(cmp as i8) - 5) as u8]);
            let mut code = in_code(&[], &bytes);
            let (sites, _) = find_zero_loops(&code, AT);
            assert_eq!(sites.len(), 1, "{bytes:02x?}");
            assert_eq!(patch_sites(&mut code, AT, thunks, &sites), vec![Ok(())]);
            let end = (bytes.len() - 7) as u8;
            assert_eq!(code[10..12], [0xEB, end]);
            assert!(code[12..5 + cmp].iter().all(|&b| b == 0xCC));
            assert_eq!(code[5 + cmp..5 + bytes.len()], bytes[cmp..]);
        }

        // Changed since it was found: left alone.
        let mut code = in_code(&[], &LOOP_RDX);
        let (sites, _) = find_zero_loops(&code, AT);
        code[16] = 0xF3;
        let before = code.clone();
        assert_eq!(
            patch_sites(&mut code, AT, thunks, &sites),
            vec![Err("bytes changed")]
        );
        assert_eq!(code, before);

        // Out of reach: left alone.
        let mut code = in_code(&[], &LOOP_RDX);
        let (sites, _) = find_zero_loops(&code, AT);
        let before = code.clone();
        assert_eq!(
            patch_sites(&mut code, AT, AT + (3 << 30), &sites),
            vec![Err("thunk out of reach")]
        );
        assert_eq!(code, before);
    }

    #[test]
    fn each_thunk_decodes_and_ends_in_the_loop_emulate_knows() {
        let slots = ThunkSlots {
            regions: 7,
            save: 9,
        };
        let teb = |slot: u32| u64::from(TEB_TLS_SLOTS + 8 * slot);
        let base = 0x10_0000u64;
        for stats in [false, true] {
            for limit in (1..16).filter(|&r| r != 4) {
                let at = limit * THUNK_STRIDE;
                let code = build_zero_thunk(limit, slots, at, stats);
                assert!(code.len() <= THUNK_STRIDE, "{} bytes", code.len());
                let ip = base + at as u64;
                // Regions read; s1 saved; s1 restored (ret, fallback).
                let (mut regions, mut saves, mut restores) = (0, 0, 0);
                let mut kept_in_regions = (0, 0);
                let s1 = [Register::R11, Register::R10]
                    .into_iter()
                    .find(|&r| gpr_number(r) != Some(limit))
                    .unwrap();
                let mut counters = Vec::new();
                let mut decoder = Decoder::with_ip(64, &code, ip, DecoderOptions::NONE);
                for ins in &mut decoder {
                    assert!(!ins.is_invalid(), "limit {limit} at {:#x}", ins.ip() - ip);
                    // A leaf: the stack is never moved nor used (but by ret).
                    assert!(
                        !matches!(ins.mnemonic(), Mnemonic::Push | Mnemonic::Pop | Mnemonic::Call),
                        "limit {limit}: {:?}",
                        ins.code()
                    );
                    assert!(ins.op_kind(0) != OpKind::Register || ins.op0_register() != Register::RSP);
                    assert_ne!(ins.memory_base(), Register::RSP);
                    if ins.memory_segment() == Register::GS {
                        let disp = ins.memory_displacement64();
                        match (disp == teb(slots.save), ins.op0_kind() == OpKind::Memory) {
                            (false, false) if disp == teb(slots.regions) => regions += 1,
                            (true, true) => saves += 1,
                            (true, false) => restores += 1,
                            _ => panic!("limit {limit}: {:?}", ins.code()),
                        }
                    }
                    if ins.memory_base() == s1
                        && [REGIONS_SAVE, REGIONS_SAVE + 8]
                            .map(u64::from)
                            .contains(&ins.memory_displacement64())
                    {
                        assert_eq!(ins.mnemonic(), Mnemonic::Mov);
                        if ins.op0_kind() == OpKind::Memory {
                            kept_in_regions.0 += 1;
                        } else {
                            kept_in_regions.1 += 1;
                        }
                    }
                    if ins.has_lock_prefix() {
                        counters.push((ins.ip_rel_memory_address() - base) as usize);
                    }
                    // The limit register is only compared with.
                    if ins.mnemonic() != Mnemonic::Cmp {
                        for i in 0..ins.op_count() {
                            if ins.op_kind(i) == OpKind::Register {
                                assert_ne!(gpr_number(ins.op_register(i)), Some(limit));
                            }
                        }
                    }
                }
                assert_eq!((regions, saves, restores), (1, 1, 2));
                // s2 (and s3) kept in the Regions: saved once, restored on
                // both ways out.
                let kept = if stats { 2 } else { 1 };
                assert_eq!(kept_in_regions, (kept, 2 * kept));
                let expected: Vec<usize> = if stats {
                    [
                        STAT_CALLS,
                        STAT_LINES,
                        STAT_LINES,
                        STAT_FALLBACKS,
                        STAT_UNALIGNED,
                        STAT_FALLBACKS,
                    ]
                    .iter()
                    .map(|c| THUNK_CODE + c)
                    .collect()
                } else {
                    Vec::new()
                };
                assert_eq!(counters, expected);
                let tail = code
                    .windows(3)
                    .rposition(|w| w == [0x0F, 0x01, 0xFC])
                    .unwrap();
                let decoded = classify(&code[tail..], ip + tail as u64);
                assert_eq!(decoded.op, Some(Op::ZeroLoop { limit }));
                assert_eq!(decoded.next, ip + code.len() as u64 - 1);
                assert_eq!(code.last(), Some(&0xC3));
            }
        }
    }

    /// The VEH tests share these, one at a time.
    static NATIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static VEH_BLOCK: AtomicU64 = AtomicU64::new(0);
    static VEH_SEEN: AtomicU64 = AtomicU64::new(0);
    static VEH_REFUSED: AtomicU64 = AtomicU64::new(0);
    static VEH_RAX: AtomicU64 = AtomicU64::new(0);
    /// A page the test made read-only under a region the thread remembers
    /// writable, as the GPU layer guards title memory (0: none): the
    /// handler gives it back its writes, after taking the faulting thread's
    /// return address as the crash report's unwinder finds it.
    static VEH_GUARDED: AtomicU64 = AtomicU64::new(0);
    static VEH_UNWOUND: AtomicU64 = AtomicU64::new(0);
    const SENTINEL: u64 = 0x5EED_0123_4567_89AB;

    /// The crate's handler for a thunk's original loop: `emulate` does it,
    /// or refuses it, and then the test goes on at the thunk's `ret` (where
    /// the title would have taken the fault). On a processor with `clzero`
    /// only a refused line faults (an access violation).
    unsafe extern "system" fn test_veh(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes valid exception pointers.
        let (code, ctx) = unsafe {
            (
                (*(*info).ExceptionRecord).ExceptionCode,
                &mut *(*info).ContextRecord,
            )
        };
        let block = VEH_BLOCK.load(Relaxed);
        let ours = (code == EXCEPTION_ILLEGAL_INSTRUCTION || code == EXCEPTION_ACCESS_VIOLATION)
            && (block..block + THUNK_CODE as u64).contains(&ctx.Rip);
        let guarded = VEH_GUARDED.load(Relaxed);
        // SAFETY: an access violation's record holds the address in its
        // second word.
        let address = unsafe { (*(*info).ExceptionRecord).ExceptionInformation[1] } as u64;
        if ours
            && code == EXCEPTION_ACCESS_VIOLATION
            && guarded != 0
            && (guarded..guarded + PAGE).contains(&address)
        {
            let frames = crate::crash::unwind(*ctx);
            VEH_UNWOUND.store(frames.get(1).copied().unwrap_or(0), Relaxed);
            let mut old = 0;
            // SAFETY: the test's own page.
            unsafe { VirtualProtect(guarded as _, PAGE as usize, PAGE_READWRITE, &mut old) };
            VEH_GUARDED.store(0, Relaxed);
            return -1;
        }
        // SAFETY: the address is in our thunk block.
        if !ours || unsafe { (ctx.Rip as *const [u8; 3]).read() } != [0x0F, 0x01, 0xFC] {
            return 0;
        }
        VEH_SEEN.fetch_add(1, Relaxed);
        VEH_RAX.store(ctx.Rax, Relaxed);
        // SAFETY: the faulting thread's context.
        if unsafe { emulate(ctx) } == -1 {
            return -1;
        }
        VEH_REFUSED.fetch_add(1, Relaxed);
        ctx.Rip += 12;
        -1
    }

    /// A thunk block with counters and a page after them for a test's code,
    /// three pages of 0xA5 (the last read-only) and this thread's regions
    /// published, with nothing remembered.
    struct Rig {
        block: *mut u8,
        mem: u64,
        veh: *mut std::ffi::c_void,
        _one: std::sync::MutexGuard<'static, ()>,
    }

    impl Rig {
        fn new() -> Rig {
            let one = NATIVE.lock().unwrap_or_else(|e| e.into_inner());
            let slots = thunk_slots().expect("two TLS slots among the TEB's");
            THUNK_SLOT.store(slots.regions, Relaxed);
            // SAFETY: fresh allocations of ours.
            let (block, mem) = unsafe {
                let block = VirtualAlloc(
                    std::ptr::null(),
                    THUNK_CODE + STATS_PAGE + PAGE as usize,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                ) as *mut u8;
                let mem = VirtualAlloc(
                    std::ptr::null(),
                    3 * PAGE as usize,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                ) as *mut u8;
                assert!(!block.is_null() && !mem.is_null());
                emit_thunks(block, slots, true).unwrap();
                std::ptr::write_bytes(mem, 0xA5, 3 * PAGE as usize);
                let mut old = 0;
                VirtualProtect(
                    mem.add(2 * PAGE as usize) as _,
                    PAGE as usize,
                    PAGE_READONLY,
                    &mut old,
                );
                (block, mem as u64)
            };
            REGIONS.with(|r| r.set(Regions::EMPTY));
            PUBLISHED.with(|p| p.set(false));
            publish_regions();
            VEH_BLOCK.store(block as u64, Relaxed);
            VEH_SEEN.store(0, Relaxed);
            VEH_REFUSED.store(0, Relaxed);
            VEH_RAX.store(0, Relaxed);
            VEH_GUARDED.store(0, Relaxed);
            VEH_UNWOUND.store(0, Relaxed);
            // SAFETY: the handler acts only on our block's `clzero`.
            let veh = unsafe { AddVectoredExceptionHandler(1, Some(test_veh)) };
            assert!(!veh.is_null());
            Rig {
                block,
                mem,
                veh,
                _one: one,
            }
        }

        fn thunk(&self, limit: usize) -> u64 {
            self.block as u64 + (limit * THUNK_STRIDE) as u64
        }

        /// `bytes` in the page after the counters, their zeroing loops
        /// patched as the loader patches the title's; their address.
        fn code(&self, bytes: &[u8]) -> u64 {
            let at = self.block as usize + THUNK_CODE + STATS_PAGE;
            // SAFETY: the rig's own code page, written while no code runs
            // in it, then made execute-read and flushed.
            unsafe {
                let page = std::slice::from_raw_parts_mut(at as *mut u8, PAGE as usize);
                page.fill(0xCC);
                page[..bytes.len()].copy_from_slice(bytes);
                let (sites, refused) = find_zero_loops(page, at as u64);
                assert!(!sites.is_empty() && refused.is_empty());
                let results = patch_sites(page, at as u64, self.block as u64, &sites);
                assert!(results.iter().all(Result::is_ok));
                let mut old = 0;
                VirtualProtect(at as _, PAGE as usize, PAGE_EXECUTE_READ, &mut old);
                FlushInstructionCache(GetCurrentProcess(), at as _, PAGE as usize);
            }
            at as u64
        }

        fn stats(&self) -> ThunkStats {
            // SAFETY: the block's live counter page.
            unsafe { read_stats(self.block as usize + THUNK_CODE) }
        }

        fn bytes(&self) -> &[u8] {
            // SAFETY: the three readable pages.
            unsafe { std::slice::from_raw_parts(self.mem as *const u8, 3 * PAGE as usize) }
        }

        fn refill(&self) {
            // SAFETY: the two writable pages.
            unsafe { std::ptr::write_bytes(self.mem as *mut u8, 0xA5, 2 * PAGE as usize) };
        }

        /// Zero bytes exactly in `[from, to)` of the pages, 0xA5 elsewhere.
        fn zeroed_exactly(&self, from: u64, to: u64) -> bool {
            self.bytes().iter().enumerate().all(|(i, &b)| {
                let i = i as u64;
                b == if (from..to).contains(&i) { 0 } else { 0xA5 }
            })
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            // SAFETY: what `new` installed and allocated.
            unsafe {
                RemoveVectoredExceptionHandler(self.veh);
                VirtualFree(self.block.cast(), 0, MEM_RELEASE);
                VirtualFree(self.mem as *mut _, 0, MEM_RELEASE);
            }
        }
    }

    /// Calls a thunk with RAX and the limit in `$reg`, the registers `$keep`
    /// holding [`SENTINEL`]; gives RAX, the limit register, RFLAGS and the
    /// kept registers after it.
    macro_rules! call_thunk {
        ($thunk:expr, $rax:expr, $reg:tt = $limit:expr; $($keep:tt => $var:ident),*) => {{
            let thunk: u64 = $thunk;
            let mut rax: u64 = $rax;
            let mut limit: u64 = $limit;
            let flags: u64;
            $(let mut $var: u64 = SENTINEL;)*
            // SAFETY: a thunk of ours; its loop's memory is the rig's.
            unsafe {
                std::arch::asm!(
                    "call {thunk}",
                    "pushfq",
                    "pop {flags}",
                    thunk = in(reg) thunk,
                    flags = out(reg) flags,
                    inout("rax") rax,
                    inout($reg) limit,
                    $(inout($keep) $var,)*
                );
            }
            (rax, limit, flags as u32 & ARITHMETIC, [$($var),*])
        }};
    }

    /// The flags the processor gives `cmp a, b`.
    fn native_cmp(a: u64, b: u64) -> u32 {
        let flags: u64;
        // SAFETY: a compare, its flags read through the stack.
        unsafe {
            std::arch::asm!("cmp {a}, {b}", "pushfq", "pop {f}", a = in(reg) a, b = in(reg) b, f = lateout(reg) flags);
        }
        flags as u32 & ARITHMETIC
    }

    fn uses(slot: usize) -> u64 {
        REGIONS.with(|r| r.get().slots[slot].uses)
    }

    #[test]
    fn the_thunk_zeroes_inside_the_region_and_leaves_the_loops_flags() {
        let rig = Rig::new();
        let mem = rig.mem;
        assert_eq!(writable_end(mem), Some(mem + 2 * PAGE));

        // A limit on a line.
        let limit = mem + 6 * LINE;
        let (rax, lim, flags, kept) = call_thunk!(rig.thunk(2), mem + LINE, "rdx" = limit;
            "r8" => a, "r9" => b, "r10" => c, "r11" => d, "rcx" => e);
        assert_eq!((rax, lim, kept), (limit, limit, [SENTINEL; 5]));
        assert_eq!(flags, cmp_flags(rax, limit));
        assert_eq!(flags, native_cmp(rax, limit));
        assert!(flags & ZF != 0 && flags & CF == 0);
        assert!(rig.zeroed_exactly(LINE, 6 * LINE));

        // A limit inside a line.
        rig.refill();
        let limit = mem + 3 * LINE + 5;
        let (rax, lim, flags, kept) = call_thunk!(rig.thunk(12), mem + LINE, "r12" = limit;
            "r8" => a, "r9" => b, "r10" => c, "r11" => d, "rcx" => e);
        assert_eq!((rax, lim, kept), (mem + 4 * LINE, limit, [SENTINEL; 5]));
        assert_eq!(flags, native_cmp(rax, limit));
        assert!(rig.zeroed_exactly(LINE, 4 * LINE));

        // Below the start: one line, as the loop's do-while; the region's last.
        rig.refill();
        let start = mem + 2 * PAGE - LINE;
        let (rax, _, flags, kept) = call_thunk!(rig.thunk(15), start, "r15" = 0x10;
            "r8" => a, "r9" => b, "r10" => c, "r11" => d, "rcx" => e);
        assert_eq!((rax, kept), (mem + 2 * PAGE, [SENTINEL; 5]));
        assert_eq!(flags, native_cmp(rax, 0x10));
        assert_eq!(flags, cmp_flags(rax, 0x10));
        assert!(rig.zeroed_exactly(2 * PAGE - LINE, 2 * PAGE));

        // The limit in R11: the scratch registers are others.
        rig.refill();
        let limit = mem + 2 * LINE;
        let (rax, lim, flags, kept) = call_thunk!(rig.thunk(11), mem, "r11" = limit;
            "r8" => a, "r9" => b, "r10" => c, "rcx" => e, "rdx" => f);
        assert_eq!((rax, lim, kept), (limit, limit, [SENTINEL; 5]));
        assert_eq!(flags, native_cmp(rax, limit));
        assert!(rig.zeroed_exactly(0, 2 * LINE));

        let lines = 5 + 3 + 1 + 2;
        assert_eq!(
            rig.stats(),
            ThunkStats {
                calls: 4,
                lines,
                fallbacks: 0,
                unaligned: 0
            }
        );
        assert_eq!(VEH_SEEN.load(Relaxed), 0);
        // Each call one of the region's answers.
        assert_eq!(uses(0), REGION_USES - 4);
    }

    #[test]
    fn the_thunk_stops_at_the_writable_bound() {
        let rig = Rig::new();
        let mem = rig.mem;
        assert_eq!(writable_end(mem), Some(mem + 2 * PAGE));
        // The loop runs into the read-only page: the thunk zeroes up to it
        // and hands the rest back, which `emulate` refuses, as before.
        let limit = mem + 3 * PAGE;
        let (rax, ..) = call_thunk!(rig.thunk(2), mem + LINE, "rdx" = limit;
            "r8" => a, "r9" => b, "r10" => c, "r11" => d, "rcx" => e);
        assert_eq!(VEH_SEEN.load(Relaxed), 1);
        assert_eq!(VEH_REFUSED.load(Relaxed), 1);
        assert_eq!(VEH_RAX.load(Relaxed), mem + 2 * PAGE);
        assert_eq!(rax, mem + 2 * PAGE);
        assert!(rig.zeroed_exactly(LINE, 2 * PAGE));
        assert_eq!(
            rig.stats(),
            ThunkStats {
                calls: 1,
                lines: 2 * PAGE / LINE - 1,
                fallbacks: 1,
                unaligned: 0
            }
        );
    }

    #[test]
    fn a_line_past_the_remembered_region_goes_back_to_the_loop() {
        let rig = Rig::new();
        let mem = rig.mem;
        let clzero = host_has_clzero();
        // Remembered narrower than Windows has it: the rest is `emulate`'s,
        // which asks Windows and finishes the loop with its flags.
        REGIONS.with(|r| {
            let mut regions = Regions::EMPTY;
            regions.remember(mem, mem + PAGE);
            r.set(regions);
        });
        let limit = mem + PAGE + 3 * LINE + 9;
        let (rax, _, flags, _) = call_thunk!(rig.thunk(2), mem, "rdx" = limit;
            "r8" => a, "r9" => b, "r10" => c, "r11" => d, "rcx" => e);
        assert_eq!(rax, mem + PAGE + 4 * LINE);
        assert_eq!(flags, native_cmp(rax, limit));
        assert!(rig.zeroed_exactly(0, PAGE + 4 * LINE));
        assert_eq!((rig.stats().lines, rig.stats().fallbacks), (PAGE / LINE, 1));
        if !clzero {
            assert_eq!(VEH_SEEN.load(Relaxed), 1);
            assert_eq!(VEH_REFUSED.load(Relaxed), 0);
            assert_eq!(VEH_RAX.load(Relaxed), mem + PAGE);
        }

        // A region end inside a line: the thunk stops at the line before it.
        rig.refill();
        REGIONS.with(|r| {
            let mut regions = Regions::EMPTY;
            regions.remember(mem, mem + PAGE + 32);
            r.set(regions);
        });
        let limit = mem + PAGE + LINE;
        let (rax, _, flags, _) = call_thunk!(rig.thunk(2), mem, "rdx" = limit;
            "r8" => a, "r9" => b, "r10" => c, "r11" => d, "rcx" => e);
        assert_eq!(rax, limit);
        assert_eq!(flags, native_cmp(rax, limit));
        assert!(rig.zeroed_exactly(0, PAGE + LINE));
        assert_eq!(
            (rig.stats().lines, rig.stats().fallbacks),
            (2 * PAGE / LINE, 2)
        );
        if !clzero {
            assert_eq!(VEH_RAX.load(Relaxed), mem + PAGE);
        }
    }

    #[test]
    fn an_unaligned_start_goes_to_the_original_loop() {
        let rig = Rig::new();
        let mem = rig.mem;
        assert_eq!(writable_end(mem), Some(mem + 2 * PAGE));
        let start = mem + LINE + 7;
        let limit = mem + 4 * LINE + 7;
        let (rax, _, flags, kept) = call_thunk!(rig.thunk(2), start, "rdx" = limit;
            "r8" => a, "r9" => b, "r10" => c, "r11" => d, "rcx" => e);
        assert_eq!((rax, kept), (limit, [SENTINEL; 5]));
        assert_eq!(flags, native_cmp(rax, limit));
        // `clzero` zeroes the line that holds the address.
        assert!(rig.zeroed_exactly(LINE, 4 * LINE));
        assert_eq!(
            rig.stats(),
            ThunkStats {
                calls: 1,
                lines: 0,
                fallbacks: 1,
                unaligned: 1
            }
        );
        if !host_has_clzero() {
            assert_eq!(VEH_SEEN.load(Relaxed), 1);
            assert_eq!(VEH_RAX.load(Relaxed), start);
        }
    }

    #[test]
    fn a_spent_region_is_asked_again() {
        let rig = Rig::new();
        let mem = rig.mem;
        REGIONS.with(|r| {
            let mut regions = Regions::EMPTY;
            regions.remember(mem, mem + 2 * PAGE);
            regions.slots[0].uses = 1;
            r.set(regions);
        });
        let limit = mem + 2 * LINE;
        // The last answer: the thunk's.
        call_thunk!(rig.thunk(2), mem + LINE, "rdx" = limit; "r8" => a);
        assert_eq!((rig.stats().lines, rig.stats().fallbacks), (1, 0));
        assert_eq!(uses(0), 0);
        // Spent: the original loop, and `emulate` asks Windows again.
        rig.refill();
        let (rax, _, flags, _) = call_thunk!(rig.thunk(2), mem + LINE, "rdx" = limit; "r8" => a);
        assert_eq!(rax, limit);
        assert_eq!(flags, native_cmp(rax, limit));
        assert!(rig.zeroed_exactly(LINE, 2 * LINE));
        assert_eq!((rig.stats().lines, rig.stats().fallbacks), (1, 1));
        if !host_has_clzero() {
            assert_eq!(VEH_SEEN.load(Relaxed), 1);
            // The fresh answer, then the thunk's again.
            assert_eq!(uses(0), REGION_USES);
            call_thunk!(rig.thunk(2), mem + LINE, "rdx" = limit; "r8" => a);
            assert_eq!((rig.stats().lines, rig.stats().fallbacks), (2, 1));
            assert_eq!(uses(0), REGION_USES - 1);
        }
    }

    #[test]
    fn a_rotated_loop_entered_at_its_cmp_runs_as_it_did() {
        let rig = Rig::new();
        let mem = rig.mem;
        assert_eq!(writable_end(mem), Some(mem + 2 * PAGE));
        // jmp cond; top: clzero; add rax, 40h; cond: cmp rax, rdx; jb top; ret
        let mut bytes = vec![0xEB, 7];
        bytes.extend_from_slice(&LOOP_RDX);
        bytes.push(0xC3);
        let code = rig.code(&bytes);

        // Below the limit: the jb reaches the call, the thunk goes on from RAX.
        let limit = mem + 5 * LINE;
        let (rax, lim, flags, kept) = call_thunk!(code, mem + LINE, "rdx" = limit;
            "r8" => a, "r9" => b, "r10" => c, "r11" => d, "rcx" => e);
        assert_eq!((rax, lim, kept), (limit, limit, [SENTINEL; 5]));
        assert_eq!(flags, native_cmp(rax, limit));
        assert!(rig.zeroed_exactly(LINE, 5 * LINE));

        // At the limit: nothing written, the cmp's flags.
        rig.refill();
        let (rax, _, flags, _) = call_thunk!(code, limit, "rdx" = limit; "r8" => a);
        assert_eq!(rax, limit);
        assert_eq!(flags, native_cmp(limit, limit));
        assert!(rig.zeroed_exactly(0, 0));

        // From the top: the do-while's line, past the limit.
        rig.refill();
        let (rax, _, flags, _) = call_thunk!(code + 2, limit, "rdx" = limit; "r8" => a);
        assert_eq!(rax, limit + LINE);
        assert_eq!(flags, native_cmp(rax, limit));
        assert!(rig.zeroed_exactly(5 * LINE, 6 * LINE));

        assert_eq!(rig.stats().calls, 2);
        assert_eq!(VEH_SEEN.load(Relaxed), 0);
    }

    #[test]
    fn a_fault_inside_the_thunk_unwinds_to_its_caller() {
        let rig = Rig::new();
        let mem = rig.mem;
        // Remembered writable, then made read-only, as the GPU layer guards
        // title memory: the thunk's store faults, a handler lets it write.
        assert_eq!(writable_end(mem), Some(mem + 2 * PAGE));
        let guarded = mem + PAGE;
        let mut old = 0;
        // SAFETY: the rig's page.
        unsafe { VirtualProtect(guarded as _, PAGE as usize, PAGE_READONLY, &mut old) };
        VEH_GUARDED.store(guarded, Relaxed);
        let limit = mem + PAGE + 2 * LINE;
        let thunk = rig.thunk(2);
        let mut rax = mem + PAGE - LINE;
        let ret: u64;
        // SAFETY: a thunk of ours; its loop's memory is the rig's.
        unsafe {
            std::arch::asm!(
                "lea {ret}, [rip + 2f]",
                "call {thunk}",
                "2:",
                thunk = in(reg) thunk,
                ret = out(reg) ret,
                inout("rax") rax,
                in("rdx") limit,
            );
        }
        assert_eq!(VEH_GUARDED.load(Relaxed), 0, "the store did not fault");
        // The unwinder's leaf rule finds the caller: RSP was at the return
        // address when the store faulted.
        assert_eq!(VEH_UNWOUND.load(Relaxed), ret);
        assert_eq!(rax, limit);
        assert!(rig.zeroed_exactly(PAGE - LINE, PAGE + 2 * LINE));
        assert_eq!(rig.stats().lines, 3);
    }
}
