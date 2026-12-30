//! Names the faulting code when title code crashes.
//!
//! A vectored handler sees every exception first, so it only prints the
//! kinds that end a process (access violations and the like, and
//! breakpoints: titles assert with `int3`, fatal without a debugger) as
//! first-chance, since a handler may still take them (ntdll's loader does
//! with its own probes). What nobody handles, of any kind (an uncaught C++
//! exception too), is reported from the unhandled-exception filter
//! (`report_unhandled`, which the runtime calls ahead of the title's own)
//! and appended to the crash log, with the title's last debug output, which
//! often states the reason. Panics of ours go to the crash log too.

use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{
    EXCEPTION_ACCESS_VIOLATION, EXCEPTION_BREAKPOINT, EXCEPTION_ILLEGAL_INSTRUCTION,
    EXCEPTION_INT_DIVIDE_BY_ZERO, EXCEPTION_PRIV_INSTRUCTION, EXCEPTION_STACK_OVERFLOW, HMODULE,
};

use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, CONTEXT, EXCEPTION_POINTERS, M128A, RtlLookupFunctionEntry,
    RtlVirtualUnwind, SetUnhandledExceptionFilter, UNW_FLAG_NHANDLER,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadStackLimits;

const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
/// Frames listed per report.
pub(crate) const MAX_FRAMES: usize = 40;

/// The file crash reports are appended to, besides being printed.
static LOG: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// The arena describer the crash dump's arena lines read through: what the
/// pager's allocator knows of an address, in one line. Registered by the
/// front end at startup ([`describe_arena_with`]), it is a plain function
/// pointer so this crate does not depend on the GPU layer's. Used only
/// when the dump is on ([`arena_dump_on`]).
static ARENA_DESCRIBE: std::sync::OnceLock<fn(usize) -> Option<String>> = std::sync::OnceLock::new();

/// Points the crash dump's arena lines at `describe` (see
/// [`ARENA_DESCRIBE`]). The front end calls this before the title runs.
pub fn describe_arena_with(describe: fn(usize) -> Option<String>) {
    let _ = ARENA_DESCRIBE.set(describe);
}

/// Whether an access violation also dumps what the faulting read reached
/// for and the arena's map around it: `LARP_CRASH_ARENA_DUMP`, set to
/// anything but empty or `0`, read once. A bench switch of the night of
/// 25/12's hunt for the translated image's negative-index read, off by
/// default; with it unset, the report is the one it has always been.
fn arena_dump_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| match std::env::var("LARP_CRASH_ARENA_DUMP") {
        Ok(set) => !set.is_empty() && set != "0",
        Err(_) => false,
    })
}

/// Whether an access violation on a null page also dumps the title's
/// 48-byte record allocator's free list and the lock it takes:
/// `LARP_CRASH_POOL_DUMP`, set to anything but empty or `0`, read once. A
/// bench switch for the crash of 25/12 (that allocator writing through
/// RDI = 0 after it found its one free list empty twice), off by default;
/// with it unset, the report is the one it has always been.
fn pool_dump_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| match std::env::var("LARP_CRASH_POOL_DUMP") {
        Ok(set) => !set.is_empty() && set != "0",
        Err(_) => false,
    })
}

/// Where the title's record allocator (title 0x4f3fad0, called by the
/// handle resolver at 0x4f3f640) keeps its pool, as RVAs in the title's
/// image. There is one pool, whose struct the global at
/// [`POOL_GLOBAL_RVA`] points to. What lies beside that global, at
/// [`POOL_LOCK_RVA`], is the lock the allocator takes before it looks at
/// the same list a second time; until 30/12 it was read here as a second
/// pool, which the title does not have.
const POOL_GLOBAL_RVA: usize = 0x8f23_7c8;
const POOL_LOCK_RVA: usize = 0x8f23_7d0;

/// What a crash at `rva` of the title's image is known to be, for the
/// player: build 1.0.2.1 only ([`KNOWN_IMAGE`]). What was read in the
/// title's code is said as such, and what is not known is said to be so.
fn known_place(rva: usize) -> Option<&'static str> {
    Some(match rva {
        0x4f3_fc13 => {
            "o jogo ficou sem lugar para os registros de textura do que desenha (cena muito cheia) e escreveu no \
             endereço 0x10. A proteção LARP_RECORD_GUARD, ligada por padrão, evita esta parada: confira no registro \
             se ela foi instalada"
        }
        0x4da_6315 => {
            "o jogo carregou um arquivo e um endereço dentro dele não cai em nenhuma das partes do próprio arquivo; ele \
             para de propósito aqui. Primeiro teste sem mods e verifique os arquivos do jogo. Não quer dizer que o \
             arquivo esteja estragado: já aconteceu com o arquivo certo, e a causa desse caso não é conhecida"
        }
        0x4f_fe63 => {
            "o jogo procurou um nome numa tabela cujo endereço não vale mais (memória já devolvida ou escrita por cima). A \
             causa não é conhecida. Teste sem mods e sem overclock; se voltar a acontecer, passe um teste de memória no PC"
        }
        0x4e5_984b => {
            "um efeito de som do jogo já tinha sido desfeito quando o misturador o usou. A proteção \
             LARP_MIXER_EFFECT_GUARD, ligada por padrão, evita esta parada: confira no registro se ela foi instalada"
        }
        _ => return None,
    })
}

/// The title image whose places [`known_place`] names, by its file's name.
const KNOWN_IMAGE: &str = "larp-image-b99f876b74d4a77f";

/// The allocator's pool struct, read at the fault: the flags array's
/// pointer at +0x00, the records' base at +0x10, the packed head word at
/// +0x18, the record stride at +0x20 and the number of records at +0x24.
#[derive(Clone, Copy)]
struct Pool {
    flags: u64,
    base: u64,
    head: u64,
    stride: u32,
    count: u32,
}

/// The list index a pool's packed head word names: its low 17 bits. All
/// ones is NIL, the list empty; the next 17 bits are a version bumped at
/// every pop, against ABA.
fn pool_head_index(head: u64) -> u64 {
    head & 0x1_ffff
}

/// Whether a pool's packed head word names no record: the list empty.
fn pool_head_is_nil(head: u64) -> bool {
    pool_head_index(head) == 0x1_ffff
}

/// Also appends every unhandled-exception report and panic to `file`, so a
/// crash can be read after the console is gone.
pub fn log_crashes_to(file: std::path::PathBuf) {
    if LOG.set(file).is_ok() {
        let print = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            print(info);
            append_to_log(&format!(
                "larp: panic on thread {:?}: {info}\n{}",
                std::thread::current().name().unwrap_or("?"),
                title_output()
            ));
        }));
    }
}

/// Appends a failure that is not an exception (the host GPU's) to the crash
/// log, with the title's last debug output, and prints it.
pub fn log_crash(text: &str) {
    let text = format!("{text}
{}", title_output());
    eprint!("{text}");
    append_to_log(&text);
}

/// Appends one line of ours to the crash log (`crate::erro`), when it is set.
pub(crate) fn append_line(text: &str) {
    append_to_log(text);
}

fn append_to_log(text: &str) {
    use std::io::Write;
    let Some(file) = LOG.get() else { return };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let opened = std::fs::OpenOptions::new().create(true).append(true).open(file);
    if let Ok(mut f) = opened {
        let _ = write!(f, "unix time {now}, process {}\n{text}\n", std::process::id());
    }
}

/// The title's last lines of debug output, kept for crash reports.
static SAID: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());
const SAID_LINES: usize = 8;

/// Keeps a line of the title's debug output for the next crash report.
pub fn note_title_output(line: &str) {
    if line.is_empty() {
        return;
    }
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.len() == SAID_LINES {
        said.pop_front();
    }
    said.push_back(line.to_owned());
}

/// The kept lines, one per report line; nothing if another thread holds
/// them (it may be the one that faulted).
fn title_output() -> String {
    let Ok(said) = SAID.try_lock() else {
        return String::new();
    };
    said.iter().map(|l| format!("  title said: {l}\n")).collect()
}

/// Installs the handlers; call once before running title code.
pub fn report_crashes() {
    unsafe extern "system" fn filter(info: *const EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched.
        unsafe { report_unhandled(info) };
        EXCEPTION_CONTINUE_SEARCH
    }
    // SAFETY: registers handlers that only read the exception they are
    // given; the title's own filter, once it sets one, takes the place of
    // ours and calls `report_unhandled` first.
    unsafe {
        AddVectoredExceptionHandler(0, Some(handler));
        SetUnhandledExceptionFilter(Some(filter));
    }
    #[cfg(feature = "diagnostics")]
    crate::tls_watch::install();
}

/// What the vectored handler reports as it happens.
const FATAL: [i32; 6] = [
    EXCEPTION_ACCESS_VIOLATION,
    EXCEPTION_ILLEGAL_INSTRUCTION,
    EXCEPTION_PRIV_INSTRUCTION,
    EXCEPTION_INT_DIVIDE_BY_ZERO,
    EXCEPTION_STACK_OVERFLOW,
    EXCEPTION_BREAKPOINT,
];

/// Console CPUs are Zen 2: titles use AMD-only instructions Intel CPUs
/// lack. Does their job instead: `clzero` (`0f 01 fc`) zeroes the 64-byte
/// line at `rax`; `monitorx`/`mwaitx` (`0f 01 fa`/`fb`) are wait hints, so
/// a spin loop around them works with mwaitx as a yield.
unsafe fn emulate_amd_only(info: *mut EXCEPTION_POINTERS) -> bool {
    // SAFETY: the system passes valid exception pointers; the faulting
    // instruction's bytes are readable, as the CPU just fetched them.
    unsafe {
        let record = &*(*info).ExceptionRecord;
        let context = &mut *(*info).ContextRecord;
        if record.ExceptionCode != EXCEPTION_ILLEGAL_INSTRUCTION {
            return false;
        }
        let code = context.Rip as *const u8;
        match code.cast::<[u8; 3]>().read_unaligned() {
            [0x0f, 0x01, 0xfc] => {
                // Here only when `console_insn::emulate` refused the line
                // (it takes every `clzero`): see `store_may_land`.
                let line = context.Rax & !63;
                if !store_may_land(line as usize) {
                    return false;
                }
                (line as *mut u8).write_bytes(0, 64);
            }
            [0x0f, 0x01, 0xfa] => {}
            [0x0f, 0x01, 0xfb] => std::thread::yield_now(),
            _ => {
                // Only bytes inside the faulting instruction's page are read: the next page may
                // not be mapped.
                let room = 0x1000 - (context.Rip as usize & 0xfff);
                let mut bytes = [0u8; 32];
                let n = room.min(bytes.len());
                std::ptr::copy_nonoverlapping(code, bytes.as_mut_ptr(), n);
                if let Some(pass) = clwb_loop(&bytes[..n]) {
                    // A whole write-back loop in one exception (see `clwb_loop`).
                    let limit = *gpr(context, pass.limit);
                    let base = gpr(context, pass.base);
                    *base = if *base <= limit {
                        base.wrapping_add(((limit - *base) / 64 + 1) * 64)
                    } else {
                        base.wrapping_add(64)
                    };
                    let flags = cmp_flags(*base, limit);
                    context.EFlags = context.EFlags & !CMP_FLAGS | flags;
                    context.Rip += pass.len as u64;
                    return true;
                }
                if n >= 15
                    && let Some(len) = clwb_len(bytes[..15].try_into().unwrap_or([0; 15]))
                {
                    // A write-back hint: the PC's memory is coherent, so it has nothing to do.
                    context.Rip += len as u64;
                    return true;
                }
                let Some(len) = sse4a(code, &mut context.Anonymous.FltSave.XmmRegisters) else {
                    return false;
                };
                context.Rip += len as u64;
                return true;
            }
        }
        context.Rip += 3;
    }
    true
}

/// Whether a `clzero` line `console_insn::emulate` refused (memory Windows
/// does not call writable) is still stored to here. Not where the store
/// cannot land, or would land wrongly: no region at all (the access
/// violation would come from inside this handler instead of the #UD at the
/// title's `clzero`), or a guard page (the store would spend the guard the
/// title or the system put there, and a second try would write a page that
/// was refused). Elsewhere (reserved, read-only, write-copy) the store stays,
/// as before: its access violation is one other handlers answer, the GPU
/// layer's for title memory it guards read-only (`larp-gpu` watch) or
/// commits on demand (`larp-gpu` wcdemand), and the line is then zeroed.
fn store_may_land(at: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_FREE, MEMORY_BASIC_INFORMATION, PAGE_GUARD, VirtualQuery,
    };
    // SAFETY: a zeroed MEMORY_BASIC_INFORMATION is valid.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: reads the address space's bookkeeping, not `at` itself.
    let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
    n != 0 && info.State != MEM_FREE && info.Protect & PAGE_GUARD == 0
}

/// `clwb m8` (`66 [rex] 0f ae /6`, a memory operand), which Intel CPUs before
/// Ice Lake lack: its length, or `None` for any other instruction.
fn clwb_len(code: [u8; 15]) -> Option<usize> {
    let at = if code[1] & 0xf0 == 0x40 { 2 } else { 1 };
    if code[0] != 0x66 || code[at] != 0x0f || code[at + 1] != 0xae {
        return None;
    }
    let modrm = code[at + 2];
    let (mode, rm) = (modrm >> 6, modrm & 7);
    if mode == 3 || (modrm >> 3) & 7 != 6 {
        return None;
    }
    let mut len = at + 3;
    let mut base = rm;
    if rm == 4 {
        base = code[len] & 7;
        len += 1;
    }
    len += match mode {
        0 if rm == 5 || (rm == 4 && base == 5) => 4,
        1 => 1,
        2 => 4,
        _ => 0,
    };
    Some(len)
}

/// A `clwb` write-back loop as the title's compilers build it, one cache line a
/// pass (`base` and `limit` any registers):
///
/// ```text
/// top: clwb [base]
///      add  base, 0x40
///      cmp  base, limit
///      jbe  top
/// ```
///
/// An exception costs about a microsecond and the title writes back whole
/// buffers this way while it loads, so the loop is done in one: `clwb` has
/// nothing to do on the PC, `base` ends past `limit` as the last pass leaves it.
struct ClwbLoop {
    base: u8,
    limit: u8,
    /// Bytes from `clwb` to the instruction after `jbe`.
    len: usize,
}

fn clwb_loop(code: &[u8]) -> Option<ClwbLoop> {
    // clwb [base]: 66 [40|41] 0f ae, ModRM mod 00, reg 6, no SIB or displacement.
    let (rex, at) = match code.get(1)? {
        0x40 | 0x41 => (code[1], 2),
        _ => (0, 1),
    };
    if *code.first()? != 0x66 || code.get(at..at + 2)? != [0x0f, 0xae] {
        return None;
    }
    let modrm = *code.get(at + 2)?;
    let rm = modrm & 7;
    if modrm >> 6 != 0 || (modrm >> 3) & 7 != 6 || rm == 4 || rm == 5 {
        return None;
    }
    let base = rm | (rex & 1) << 3;
    // add base, 0x40: REX.W(+B) 83 /0 ib.
    let add = at + 3;
    if *code.get(add..add + 4)? != [0x48 | base >> 3, 0x83, 0xc0 | (base & 7), 0x40] {
        return None;
    }
    // cmp base, limit: REX.W 39 /r with base in r/m.
    let cmp = add + 4;
    let &[cmp_rex @ 0x48..=0x4f, 0x39, cmp_modrm] = code.get(cmp..cmp + 3)? else {
        return None;
    };
    if cmp_modrm >> 6 != 3 || (cmp_modrm & 7 | (cmp_rex & 1) << 3) != base {
        return None;
    }
    let limit = (cmp_modrm >> 3) & 7 | (cmp_rex & 4) << 1;
    // jbe top.
    let jump = cmp + 3;
    let len = jump + 2;
    if *code.get(jump)? != 0x76 || i64::from(*code.get(jump + 1)? as i8) != -(len as i64) {
        return None;
    }
    (limit != base).then_some(ClwbLoop { base, limit, len })
}

/// The general register numbered `n` as instructions encode it.
fn gpr(context: &mut CONTEXT, n: u8) -> &mut u64 {
    match n & 15 {
        0 => &mut context.Rax,
        1 => &mut context.Rcx,
        2 => &mut context.Rdx,
        3 => &mut context.Rbx,
        4 => &mut context.Rsp,
        5 => &mut context.Rbp,
        6 => &mut context.Rsi,
        7 => &mut context.Rdi,
        8 => &mut context.R8,
        9 => &mut context.R9,
        10 => &mut context.R10,
        11 => &mut context.R11,
        12 => &mut context.R12,
        13 => &mut context.R13,
        14 => &mut context.R14,
        _ => &mut context.R15,
    }
}

/// The status flags `cmp a, b` leaves (CF, PF, AF, ZF, SF, OF) as `EFLAGS` bits.
fn cmp_flags(a: u64, b: u64) -> u32 {
    let r = a.wrapping_sub(b);
    u32::from(a < b)
        | u32::from((r as u8).count_ones().is_multiple_of(2)) << 2
        | (((a ^ b ^ r) >> 4) as u32 & 1) << 4
        | u32::from(r == 0) << 6
        | ((r >> 63) as u32) << 7
        | ((((a ^ b) & (a ^ r)) >> 63) as u32) << 11
}
const CMP_FLAGS: u32 = 0x8d5;

/// SSE4a's `extrq`/`insertq` (register forms, the only ones there are) on
/// the saved XMM registers; returns the instruction's length.
unsafe fn sse4a(code: *const u8, xmm: &mut [M128A; 16]) -> Option<usize> {
    // SAFETY: the caller's code bytes are readable up to the instruction's end.
    let b = |i: usize| unsafe { code.add(i).read() };
    let prefix = b(0);
    let (rex, at) = if b(1) & 0xf0 == 0x40 {
        (b(1), 2)
    } else {
        (0, 1)
    };
    if !matches!(prefix, 0x66 | 0xf2) || b(at) != 0x0f || !matches!(b(at + 1), 0x78 | 0x79) {
        return None;
    }
    let modrm = b(at + 2);
    if modrm >> 6 != 3 {
        return None;
    }
    let dst = usize::from((modrm >> 3) & 7 | (rex & 4) << 1);
    let src = usize::from(modrm & 7 | (rex & 1) << 3);
    let immediate = b(at + 1) == 0x78;
    let (fields, len) = if immediate {
        ((b(at + 3), b(at + 4)), at + 5)
    } else {
        // extrq reads its fields from src's low half, insertq from its high.
        let f = if prefix == 0x66 { xmm[src].Low } else { xmm[src].High as u64 };
        ((f as u8, (f >> 8) as u8), at + 3)
    };
    let (n, at_bit) = (u32::from(fields.0 & 63), u32::from(fields.1 & 63));
    let bits = if n == 0 { 64 } else { n };
    let mask = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
    if prefix == 0x66 {
        // extrq: register form takes its fields from src, works on dst.
        if immediate && (modrm >> 3) & 7 != 0 {
            return None;
        }
        let target = if immediate { src } else { dst };
        xmm[target].Low = (xmm[target].Low >> at_bit) & mask;
    } else {
        let value = (xmm[src].Low & mask) << at_bit;
        xmm[dst].Low = xmm[dst].Low & !(mask << at_bit) | value;
    }
    Some(len)
}

pub(crate) unsafe extern "system" fn handler(info: *mut EXCEPTION_POINTERS) -> i32 {
    // an instruction of the console's CPU this one lacks: emulated, the title goes on
    // SAFETY: the system passes valid exception pointers.
    if unsafe { (*(*info).ExceptionRecord).ExceptionCode } == EXCEPTION_ILLEGAL_INSTRUCTION {
        // SAFETY: the faulting thread's context, for the exception being dispatched.
        let r = unsafe { crate::console_insn::emulate(&mut *(*info).ContextRecord) };
        if r != 0 {
            return r;
        }
    }
    // SAFETY: the system passes valid exception pointers.
    if unsafe { emulate_amd_only(info) } {
        return -1; // EXCEPTION_CONTINUE_EXECUTION
    }
    // A frame batch take that found the context pool empty: it waits for a
    // context and takes it again (`frame_batch_take`), instead of the int3.
    // SAFETY: the system passes valid exception pointers; the context is the
    // faulting thread's, for this exception.
    if unsafe { (*(*info).ExceptionRecord).ExceptionCode } == EXCEPTION_BREAKPOINT
        && unsafe {
            crate::frame_batch_take::recover(&*(*info).ExceptionRecord, &mut *(*info).ContextRecord)
                || crate::frame_pools::recover(&*(*info).ExceptionRecord, &mut *(*info).ContextRecord)
        }
    {
        return -1; // EXCEPTION_CONTINUE_EXECUTION
    }
    // Two reads of a null the title itself has an answer for (`kind_lookup_guard`, `script_list_guard`).
    // SAFETY: as above.
    if unsafe { (*(*info).ExceptionRecord).ExceptionCode } == EXCEPTION_ACCESS_VIOLATION
        && unsafe {
            crate::kind_lookup_guard::recover(&*(*info).ExceptionRecord, &mut *(*info).ContextRecord)
                || crate::script_list_guard::recover(&*(*info).ExceptionRecord, &mut *(*info).ContextRecord)
        }
    {
        return -1; // EXCEPTION_CONTINUE_EXECUTION
    }
    // SAFETY: as above.
    if FATAL.contains(&unsafe { (*(*info).ExceptionRecord).ExceptionCode }) {
        // SAFETY: as above.
        unsafe { report("first-chance exception", info, false) };
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// For an unhandled-exception filter: reports the exception that is about
/// to end the process, and appends it to the crash log.
///
/// # Safety
/// `info` comes from the system, for an exception being dispatched.
pub unsafe fn report_unhandled(info: *const EXCEPTION_POINTERS) {
    // SAFETY: forwarded from the caller.
    unsafe { report("unhandled exception", info, true) };
}

/// The bytes at `at` as hex, as many as the longest x86 instruction (15),
/// but none past the end of `at`'s page: the next page may not be mapped.
/// For an instruction the CPU refused, they name it (`0f 01 fd` is
/// `rdpru`), which the address alone does not.
///
/// # Safety
/// `at`'s page is readable.
unsafe fn instruction_bytes(at: usize) -> String {
    let n = (0x1000 - (at & 0xfff)).min(15);
    // SAFETY: `n` bytes from `at` stay inside its page, which the caller
    // says is readable.
    let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, n) };
    let hex: Vec<_> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    hex.join(" ")
}

/// MSVC's code for a C++ `throw`, and its magic first parameter.
const CPP_EXCEPTION: i32 = 0xE06D_7363_u32 as i32;
const CPP_MAGIC: usize = 0x1993_0520;

/// What a C++ throw threw: the decorated name of its type, then its value
/// where that names the cause (an integer, e.g. an HRESULT; a standard
/// exception's message).
///
/// # Safety
/// `p` are the parameters of a live MSVC throw (`p[0]` the magic).
unsafe fn thrown(p: &[usize]) -> String {
    // SAFETY: the throw's ThrowInfo, its RVAs relative to `p[3]`: catchable
    // type array at +12 (count, then type RVAs), each type's descriptor at
    // +4, whose decorated name starts at +16; the object is at `p[1]`.
    unsafe {
        let rva = |at: usize| (at as *const u32).read_unaligned() as usize;
        let types = p[3] + rva(p[2] + 12);
        let name = |i: usize| {
            let descriptor = p[3] + rva(p[3] + rva(types + 4 + 4 * i) + 4);
            std::ffi::CStr::from_ptr((descriptor + 16) as *const std::ffi::c_char)
                .to_string_lossy()
        };
        let first = name(0);
        let value = match &*first {
            // int, unsigned, long (HRESULT), unsigned long
            ".H" | ".I" | ".J" | ".K" if p[1] != 0 => {
                format!(" = {:#010x}", (p[1] as *const u32).read_unaligned())
            }
            // std::exception keeps its message after the table pointer.
            _ if (0..rva(types)).any(|i| name(i) == ".?AVexception@std@@") => {
                let message = (p[1] as *const *const std::ffi::c_char).add(1).read();
                if message.is_null() {
                    String::new()
                } else {
                    format!(": {}", std::ffi::CStr::from_ptr(message).to_string_lossy())
                }
            }
            _ => String::new(),
        };
        format!("{first}{value}")
    }
}

/// # Safety
/// See [`report_unhandled`].
unsafe fn report(what: &str, info: *const EXCEPTION_POINTERS, to_file: bool) {
    // SAFETY: the system passes valid exception pointers.
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &*(*info).ContextRecord) };
    let code = record.ExceptionCode;
    let at = record.ExceptionAddress as usize;
    let p = record.ExceptionInformation;
    let detail = if code == EXCEPTION_ACCESS_VIOLATION {
        let kind = match p[0] {
            0 => "read",
            1 => "write",
            _ => "execute",
        };
        format!(" ({kind} {:#x}: {})", p[1], memory_at(p[1]))
    } else if code == CPP_EXCEPTION && record.NumberParameters >= 4 && p[0] == CPP_MAGIC {
        // SAFETY: a live MSVC throw.
        format!(" (C++ {} thrown)", unsafe { thrown(&p) })
    } else if code == EXCEPTION_ILLEGAL_INSTRUCTION || code == EXCEPTION_PRIV_INSTRUCTION {
        // SAFETY: the CPU refused the instruction at `at`, so it fetched it.
        format!(" (code {})", unsafe { instruction_bytes(at) })
    } else {
        String::new()
    };
    // Printed line by line (a fault while unwinding must not lose the
    // lines before it), and kept for the file.
    let mut text = String::new();
    let mut line = |l: String| {
        eprintln!("{l}");
        text.push_str(&l);
        text.push('\n');
    };
    line(format!(
        "larp: {what} {:#010x} at {}{detail}",
        code as u32,
        locate(at)
    ));
    // FAVELA: the game's watchdog ends the process with a write to address 0.
    // Only a write to address 0 is looked at: for an execute fault `at` itself may be unmapped
    // (a call through a null pointer), and reading it here would fault inside the handler.
    let watchdog = code == EXCEPTION_ACCESS_VIOLATION && p[0] == 1 && p[1] == 0 && {
        let registers = [
            context.Rax, context.Rbx, context.Rcx, context.Rdx, context.Rsi, context.Rdi, context.Rbp, context.R8,
            context.R9, context.R10, context.R11, context.R12, context.R13, context.R14, context.R15,
        ];
        // SAFETY: a write fault: the CPU fetched the instruction at `at`, so its page is readable.
        let bytes = unsafe { page_bytes(at) };
        watchdog_kill(p[0], p[1], &registers, bytes)
    };
    if watchdog {
        let why = format!(
            "o watchdog do jogo encerrou o processo em {} (escreveu {WATCHDOG_MARK:#x} no endereço 0): o jogo ficou 30 s sem avançar, ou um trabalho da placa passou de 300 s",
            locate(at)
        );
        line(format!("  watchdog do jogo: {why}"));
        crate::erro::write(crate::erro::Code::Watchdog, &why);
    }
    if let Some((image, name)) = title_image(at)
        && name.starts_with(KNOWN_IMAGE)
        && let Some(what) = known_place(at - image)
    {
        line(format!("  parada conhecida em +{:#x}: {what}", at - image));
    }
    line(format!(
        "  rax {:#x} rbx {:#x} rcx {:#x} rdx {:#x} rsi {:#x} rdi {:#x} rsp {:#x} rbp {:#x}",
        context.Rax,
        context.Rbx,
        context.Rcx,
        context.Rdx,
        context.Rsi,
        context.Rdi,
        context.Rsp,
        context.Rbp
    ));
    line(format!(
        "  r8 {:#x} r9 {:#x} r10 {:#x} r11 {:#x} r12 {:#x} r13 {:#x} r14 {:#x} r15 {:#x}",
        context.R8,
        context.R9,
        context.R10,
        context.R11,
        context.R12,
        context.R13,
        context.R14,
        context.R15
    ));
    for (i, pc) in unwind(*context).into_iter().enumerate() {
        line(format!("  #{i:<2} {}", locate(pc as usize)));
    }
    // A breakpoint is a title assertion. One of them fires on a pointer
    // read from the thread's static block (the texture-request job's lists
    // at +0x188 to +0x1C8): the words
    // there say how wide the write that spoiled it was.
    if code as u32 == 0x8000_0003 {
        if let Some(index) = crate::tls::title_tls_index() {
            let array: usize;
            // SAFETY: the thread's TLS array pointer, a plain load.
            unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
            // SAFETY: the array has the title's slot; its block, if the
            // thread has one, is larger than the words read.
            let block = if array == 0 { 0 } else { unsafe { ((array + index as usize * 8) as *const usize).read() } };
            if block != 0 {
                // SAFETY: as above.
                let words: Vec<String> =
                    (0x180..0x1D0).step_by(8).map(|at| format!("{:#x}", unsafe { ((block + at) as *const u64).read() })).collect();
                line(format!("  the title's thread-local block at {block:#x}, +0x180 to +0x1c8: {}", words.join(" ")));
                #[cfg(feature = "diagnostics")]
                line(crate::tls_watch::at_assertion(block));
            }
        }
    }
    // An access violation nobody handled: the faulting instruction (which
    // register it read through, without the reporter's disassembler) and
    // the memory the registers point at. A field of ours that was written
    // over is told from a wild pointer by the words beside it, which also
    // show how wide the write was. After the frames: a fault here loses
    // none of them. (larpcity/larp a050745, #3345, GPL-3.0-or-later.)
    if to_file && code == EXCEPTION_ACCESS_VIOLATION {
        if readable(at, 1) {
            // SAFETY: the instruction's page is readable, checked above.
            line(format!("  code {}", unsafe { instruction_bytes(at) }));
        }
        let registers = [
            ("rax", context.Rax),
            ("rbx", context.Rbx),
            ("rcx", context.Rcx),
            ("rdx", context.Rdx),
            ("rsi", context.Rsi),
            ("rdi", context.Rdi),
            ("r8", context.R8),
            ("r9", context.R9),
            ("r10", context.R10),
            ("r11", context.R11),
            ("r12", context.R12),
            ("r13", context.R13),
            ("r14", context.R14),
            ("r15", context.R15),
        ];
        let mut shown: Vec<usize> = Vec::new();
        for (name, value) in registers {
            let value = value as usize;
            // (Registers that hold the same pointer, or one a few fields
            // on, are shown once.)
            if shown.iter().any(|s| value.abs_diff(*s) < WORDS_BEFORE * 8) {
                continue;
            }
            if let Some(words) = words_near(value) {
                shown.push(value);
                line(format!("  {name} -> {words}"));
            }
        }
    }
    // FAVELA (noite de 25/12, bloco 3): with `LARP_CRASH_ARENA_DUMP` set, an
    // access violation also names what the faulting read reached for. The
    // pattern of the two crashes of 23-24/12 (`+0x4da5bee` in the
    // translated image): records of 64 bytes read at `[rcx+0x30] +
    // index*64`, the index (r10) a difference of two counts that went
    // negative, its pair (rsi) a fixed 596 items behind it both times.
    // The dump prints the base, the index and the pair, and what the
    // pager's arena holds at the base and at the fault, so one crash names
    // the block and the counts. With the key unset none of this runs.
    if code == EXCEPTION_ACCESS_VIOLATION && arena_dump_on() {
        line(format!(
            "  arena dump: fault {:#x} ({}), instruction at {}",
            p[1],
            match p[0] {
                0 => "read",
                1 => "write",
                _ => "execute",
            },
            locate(at)
        ));
        line(format!(
            "  arena dump: r10 {:#x} = {} (the index), rsi {:#x} = {} (its pair), r10 - rsi = {}",
            context.R10,
            context.R10 as i64,
            context.Rsi,
            context.Rsi as i64,
            context.R10 as i64 - context.Rsi as i64
        ));
        let rcx = context.Rcx as usize;
        if readable(rcx.wrapping_add(0x30), 8) {
            // SAFETY: the eight bytes at `rcx + 0x30` are committed and
            // readable, checked above; this is the load the faulting code
            // itself made, of the records' base.
            let base = unsafe { ((rcx + 0x30) as *const usize).read_unaligned() };
            line(format!(
                "  arena dump: [rcx+0x30] = {base:#x} (the records' base); (fault - base) / 64 = {}",
                (p[1] as i128 - base as i128) / 64
            ));
            match ARENA_DESCRIBE.get() {
                Some(describe) => {
                    if let Some(what) = describe(base) {
                        line(format!("  arena dump: at the base: {what}"));
                    }
                    if let Some(what) = describe(p[1]) {
                        line(format!("  arena dump: at the fault: {what}"));
                    }
                }
                None => line("  arena dump: no describer registered".to_string()),
            }
        } else {
            line(format!("  arena dump: [rcx+0x30] not readable (rcx {:#x})", context.Rcx));
        }
    }

    // FAVELA (noite de 25/12, camada 1 da queda nova): with
    // `LARP_CRASH_POOL_DUMP` set, an access violation on a null page whose
    // instruction sits in the title's image also dumps the title's own
    // 48-byte record allocator's free list. The crash of 25/12 (a write at
    // 0x10 in the installed 0.6.30) was that allocator's unguarded tail
    // running with RDI = 0: it takes from its one list, finds it empty
    // (NIL), takes the lock beside it, looks once more and goes on all the
    // same. (A record given back in the meantime may show a live index
    // here.) With the key unset none of this runs.
    if code == EXCEPTION_ACCESS_VIOLATION && p[1] < 0x1000 && pool_dump_on() {
        line(format!(
            "  pool dump: fault {:#x} ({}), instruction at {}",
            p[1],
            match p[0] {
                0 => "read",
                1 => "write",
                _ => "execute",
            },
            locate(at)
        ));
        line(format!(
            "  pool dump: rdi {:#x} (the record the tail writes), rsi {:#x} (the caller's out-param), rcx {:#x} (the stride at the fault), rbx {:#x}, r14 {:#x}",
            context.Rdi, context.Rsi, context.Rcx, context.Rbx, context.R14
        ));
        match title_image_base(at) {
            Some(image) => {
                match read_qword(image + POOL_GLOBAL_RVA) {
                    Some(ptr) => line(pool_line(
                        &format!("at {ptr:#x}, from the global at image+{POOL_GLOBAL_RVA:#x}"),
                        read_pool(ptr as usize),
                    )),
                    None => line(format!(
                        "  pool dump: the global at image+{POOL_GLOBAL_RVA:#x} is not readable"
                    )),
                }
                line(match read_qword(image + POOL_LOCK_RVA) {
                    Some(word) => format!("  pool dump: its lock at image+{POOL_LOCK_RVA:#x}: first word {word:#x}"),
                    None => format!("  pool dump: its lock at image+{POOL_LOCK_RVA:#x} is not readable"),
                });
            }
            None => line(format!(
                "  pool dump: the faulting instruction is not in the title's image (at {})",
                locate(at)
            )),
        }
    }
    // The watchdog's kill goes to the file at first sight too: the title's own filter may end
    // the process without ours being called.
    static WATCHDOG_LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let first_watchdog = watchdog && !WATCHDOG_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed);
    if to_file || first_watchdog {
        let said = title_output();
        eprint!("{said}");
        text.push_str(&said);
        append_to_log(&text);
    }
}

/// The base of the title's image (the translated `larp-image-*.dll`)
/// when `address` lies inside it, by the module the address belongs to:
/// the pool dump reads the allocator's pool through the image's RVAs,
/// which only that image carries.
fn title_image_base(address: usize) -> Option<usize> {
    title_image(address).map(|(base, _)| base)
}

/// [`title_image_base`] with the image's file name, in lower case.
fn title_image(address: usize) -> Option<(usize, String)> {
    let mut module: HMODULE = null_mut();
    // SAFETY: looks up the module containing `address`; no reference taken.
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        )
    };
    if found == 0 {
        return None;
    }
    let mut path = [0u16; 260];
    // SAFETY: `module` is a loaded module; the buffer length is passed.
    let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) };
    let path = String::from_utf16_lossy(&path[..len as usize]);
    let name = path.rsplit('\\').next().unwrap_or(&path).to_ascii_lowercase();
    name.starts_with("larp-image").then_some((module as usize, name))
}

/// One word of this process's memory at `address`, when it is committed
/// and readable (checked, not read, first: [`readable`]).
fn read_qword(address: usize) -> Option<u64> {
    if !readable(address, 8) {
        return None;
    }
    // SAFETY: the eight bytes at `address` are committed and readable,
    // checked above.
    Some(unsafe { (address as *const u64).read_unaligned() })
}

/// A pool struct's words at `at` (the fields of [`Pool`]), when the
/// whole struct is readable.
fn read_pool(at: usize) -> Option<Pool> {
    if !readable(at, 0x28) {
        return None;
    }
    let sizes = read_qword(at + 0x20)?;
    Some(Pool {
        flags: read_qword(at)?,
        base: read_qword(at + 0x10)?,
        head: read_qword(at + 0x18)?,
        stride: sizes as u32,
        count: (sizes >> 32) as u32,
    })
}

/// The pool of the pool dump, as a line: where the struct was read from,
/// and its flags, base, head, stride and count, with the head's index
/// spelled out and NIL marked: a NIL head is the crash's proof, so it is
/// never left to be read off the raw word.
fn pool_line(read_from: &str, pool: Option<Pool>) -> String {
    match pool {
        Some(pool) => {
            let index = pool_head_index(pool.head);
            let state = if pool_head_is_nil(pool.head) {
                "NIL (list empty)".to_string()
            } else {
                format!("record {index}")
            };
            format!(
                "  pool dump: the pool ({read_from}): flags {:#x}, base {:#x}, head {:#x} (index {:#x}: {state}), {} records of {} bytes",
                pool.flags, pool.base, pool.head, index, pool.count, pool.stride
            )
        }
        None => format!("  pool dump: the pool ({read_from}): not readable"),
    }
}

#[cfg(test)]
mod pool_tests {
    use super::{known_place, pool_head_index, pool_head_is_nil, pool_line, read_pool, Pool};

    #[test]
    fn known_places_are_exact() {
        for rva in [0x4f3fc13, 0x4da6315, 0x4ffe63, 0x4e5984b] {
            let what = known_place(rva).unwrap();
            // One line, without the source's own line breaks.
            assert!(!what.contains('\n') && !what.contains("  "), "{what}");
            assert!(known_place(rva + 1).is_none() && known_place(rva - 1).is_none());
        }
        // Another stop of the title's, near the second in the code only.
        assert!(known_place(0x4da5bee).is_none());
    }

    #[test]
    fn the_struct_holds_its_stride_and_count_in_one_word() {
        let words = [0x1000_u64, 0, 0x2000, 0x1_ffff, 20_000 << 32 | 48];
        let pool = read_pool(words.as_ptr() as usize).unwrap();
        assert_eq!((pool.flags, pool.base, pool.head, pool.stride, pool.count), (0x1000, 0x2000, 0x1_ffff, 48, 20_000));
    }

    #[test]
    fn a_nil_head_is_all_ones_in_the_low_17_bits() {
        // The crash's condition, in the allocator's own terms: the head's
        // index all ones, whatever the version and tag above it say.
        assert!(pool_head_is_nil(0x1_ffff));
        assert!(pool_head_is_nil(0x1_ffff | (0x2a << 17) | (0x3fff << 34)));
        assert_eq!(pool_head_index(0x1_ffff | (0x2a << 17)), 0x1_ffff);
        // A live list: index 0 is a record like any other, not NIL.
        assert!(!pool_head_is_nil(0));
        assert!(!pool_head_is_nil(0x1_fffe));
        assert_eq!(pool_head_index(0x1_fffe | (1 << 17)), 0x1_fffe);
    }

    #[test]
    fn the_pool_line_marks_nil_and_names_a_live_index() {
        let empty = Pool { flags: 0x1000, base: 0x2000, head: 0x1_ffff, stride: 0x30, count: 20_000 };
        let line = pool_line("test", Some(empty));
        assert!(line.contains("pool dump: the pool (test)"), "{line}");
        assert!(line.contains("NIL (list empty)"), "{line}");
        assert!(line.contains("20000 records of 48 bytes"), "{line}");
        let live = Pool { head: 7, ..empty };
        let line = pool_line("test", Some(live));
        assert!(line.contains("record 7"), "{line}");
        assert!(!line.contains("NIL"), "{line}");
        assert!(pool_line("test", None).contains("not readable"));
    }
}

/// FAVELA: what the game's watchdog writes to address 0 to end the process
/// (`crate::hooks`, `HEARTBEAT`).
const WATCHDOG_MARK: u32 = 0x4d8b_d421;

/// Whether an access violation (`kind` and `address` its first two
/// parameters) is the game's watchdog's kill: a write to address 0 of
/// [`WATCHDOG_MARK`], which is in the instruction (`code`, its bytes) as an
/// immediate or in one of the `registers`.
fn watchdog_kill(kind: usize, address: usize, registers: &[u64], code: &[u8]) -> bool {
    kind == 1
        && address == 0
        && (registers.iter().any(|&r| r as u32 == WATCHDOG_MARK)
            || code.windows(4).any(|w| w == WATCHDOG_MARK.to_le_bytes()))
}

/// The bytes from `at` to the longest x86 instruction (15), none past the
/// end of `at`'s page.
///
/// # Safety
/// `at`'s page is readable.
unsafe fn page_bytes<'a>(at: usize) -> &'a [u8] {
    let n = (0x1000 - (at & 0xfff)).min(15);
    // SAFETY: `n` bytes from `at` stay inside its page, which the caller says is readable.
    unsafe { std::slice::from_raw_parts(at as *const u8, n) }
}

/// Words listed below and in all around a register's value ([`words_near`]).
const WORDS_BEFORE: usize = 4;
const WORDS_NEAR: usize = 16;

/// Whether `len` bytes at `address` are committed memory that reads do not
/// fault on (no guard page, some access), by the address space's
/// bookkeeping: nothing at `address` is read.
fn readable(address: usize, len: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery,
    };
    let Some(end) = address.checked_add(len) else {
        return false;
    };
    let mut at = address;
    while at < end {
        // SAFETY: a zeroed MEMORY_BASIC_INFORMATION is valid.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: reads the address space's bookkeeping, not `at` itself.
        let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
        if n == 0
            || info.State != MEM_COMMIT
            || info.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0
            || info.Protect & 0xff == 0
        {
            return false;
        }
        let next = (info.BaseAddress as usize).saturating_add(info.RegionSize);
        if next <= at {
            return false;
        }
        at = next;
    }
    true
}

/// The [`WORDS_NEAR`] 8-byte words around `address`, from [`WORDS_BEFORE`]
/// words below it (the address taken down to a word), as hex after the
/// address of the first: for a register of a crash report. None for a value
/// that is no pointer to data (a small number, memory that is not there or
/// not readable, an image's pages: code and constants say nothing here).
fn words_near(address: usize) -> Option<String> {
    let start = (address & !7).checked_sub(WORDS_BEFORE * 8)?;
    if start < 0x1_0000 || !readable(start, WORDS_NEAR * 8) || module_of(address).is_some() {
        return None;
    }
    let mut words = Vec::with_capacity(WORDS_NEAR);
    for i in 0..WORDS_NEAR {
        // SAFETY: the words are readable memory, checked above.
        let word = unsafe { ((start + i * 8) as *const u64).read_volatile() };
        words.push(format!("{word:x}"));
    }
    Some(format!("{start:#x}: {}", words.join(" ")))
}

#[cfg(test)]
mod words_tests {
    use super::{readable, words_near};

    // larpcity/larp a050745 (#3345), GPL-3.0-or-later.
    #[test]
    fn words_near_lists_the_words_around_a_pointer_and_nothing_for_a_number() {
        let words: Vec<u64> = (0..32).map(|i| 0xA000 + i).collect();
        let at = words.as_ptr() as usize + 8 * 8;
        // From four words below, sixteen words; an address inside a word
        // is taken down to it.
        let want: Vec<String> = words[4..20].iter().map(|w| format!("{w:x}")).collect();
        let want = format!("{:#x}: {}", at - 32, want.join(" "));
        assert_eq!(words_near(at).as_deref(), Some(want.as_str()));
        assert_eq!(words_near(at + 3).as_deref(), Some(want.as_str()));
        // A vector's pointer and length written over: the zero and the
        // all-ones stand beside their neighbours.
        let spoiled = [7u64, 0x40, 0, u64::MAX, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let listed = words_near(spoiled.as_ptr() as usize + 4 * 8).unwrap();
        assert!(listed.contains(": 7 40 0 ffffffffffffffff 9 0 "), "{listed}");
        // Not pointers to data: small numbers, an address with nothing
        // mapped, the top of the address space, code.
        for number in [0usize, 4, 0x5f, 0x17ed, usize::MAX - 3, usize::MAX] {
            assert_eq!(words_near(number), None, "{number:#x}");
        }
        assert_eq!(words_near(words_near as fn(usize) -> Option<String> as usize), None);
    }

    #[test]
    fn readable_is_false_for_memory_that_is_not_there() {
        let word = 5u64;
        assert!(readable(std::ptr::from_ref(&word) as usize, 8));
        assert!(!readable(0, 1));
        assert!(!readable(usize::MAX - 7, 16));
        // SAFETY: reserves (does not commit) a page, released below.
        let reserved = unsafe {
            windows_sys::Win32::System::Memory::VirtualAlloc(
                std::ptr::null(),
                0x1000,
                windows_sys::Win32::System::Memory::MEM_RESERVE,
                windows_sys::Win32::System::Memory::PAGE_READWRITE,
            )
        } as usize;
        assert_ne!(reserved, 0);
        assert!(!readable(reserved, 8));
        assert_eq!(words_near(reserved + 0x100), None);
        // SAFETY: the reservation made above.
        unsafe {
            windows_sys::Win32::System::Memory::VirtualFree(
                reserved as *mut _,
                0,
                windows_sys::Win32::System::Memory::MEM_RELEASE,
            )
        };
    }
}

#[cfg(test)]
mod refused_clzero_tests {
    use super::store_may_land;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_GUARD, PAGE_READONLY, PAGE_READWRITE,
        VirtualAlloc, VirtualFree,
    };

    #[test]
    fn a_refused_clzero_is_stored_only_where_another_handler_can_answer() {
        let alloc = |kind, protect| {
            // SAFETY: a fresh allocation, released below.
            let at = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, kind, protect) } as usize;
            assert_ne!(at, 0);
            at
        };
        // SAFETY: the allocations made here.
        let free = |at: usize| unsafe { VirtualFree(at as *mut _, 0, MEM_RELEASE) };
        let written = alloc(MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        let read_only = alloc(MEM_COMMIT | MEM_RESERVE, PAGE_READONLY);
        let reserved = alloc(MEM_RESERVE, PAGE_READWRITE);
        let guard = alloc(MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE | PAGE_GUARD);
        let released = alloc(MEM_RESERVE, PAGE_READWRITE);
        free(released);
        // The GPU layer's guards and on-demand commits answer these.
        assert!(store_may_land(written));
        assert!(store_may_land(read_only + 0x40));
        assert!(store_may_land(reserved));
        // Nothing answers these, or the store would spend the guard.
        assert!(!store_may_land(guard));
        assert!(!store_may_land(released));
        for at in [written, read_only, reserved, guard] {
            free(at);
        }
    }
}

#[cfg(test)]
mod watchdog_tests {
    use super::watchdog_kill;

    #[test]
    fn the_watchdogs_write_to_address_zero_is_told_apart() {
        // mov dword ptr [0], 0x4d8bd421 (an immediate)
        let immediate = [0xc7, 0x04, 0x25, 0, 0, 0, 0, 0x21, 0xd4, 0x8b, 0x4d];
        assert!(watchdog_kill(1, 0, &[0; 15], &immediate));
        // mov dword ptr [rcx], eax with eax = 0x4d8bd421 and rcx = 0
        let mut registers = [0u64; 15];
        registers[0] = 0xffff_ffff_4d8b_d421;
        assert!(watchdog_kill(1, 0, &registers, &[0x89, 0x01]));
        // A read of address 0, a write elsewhere, or another value: an ordinary fault.
        assert!(!watchdog_kill(0, 0, &[0; 15], &immediate));
        assert!(!watchdog_kill(1, 8, &[0; 15], &immediate));
        assert!(!watchdog_kill(1, 0, &[0; 15], &[0x89, 0x01]));
    }
}

/// Return addresses of the faulting thread's frames, from the faulting
/// instruction up, by the unwind data of each image (the Windows loader
/// registered it for title images too). Code without unwind data (our
/// thunks, leaf functions) is taken to have its return address at `rsp`.
pub(crate) fn unwind(context: CONTEXT) -> Vec<u64> {
    let (mut low, mut high) = (0, 0);
    // SAFETY: writes the current thread's stack bounds.
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    let mut frames = Vec::with_capacity(MAX_FRAMES);
    unwind_into(context, low, high, &mut frames);
    frames
}

/// A `CONTEXT` at the 16-byte alignment the unwind and capture functions need.
#[repr(C, align(16))]
pub(crate) struct Aligned16(pub(crate) CONTEXT);

/// [`unwind`] for any thread of the process, its stack being `low..high`;
/// pushes no more than `MAX_FRAMES`, so it does not allocate when `frames`
/// has that capacity (another thread may be suspended holding the heap).
pub(crate) fn unwind_into(context: CONTEXT, low: usize, high: usize, frames: &mut Vec<u64>) {
    // `RtlVirtualUnwind` writes the context with 16-byte aligned stores, and
    // windows-sys declares `CONTEXT` without that alignment: a by-value copy on
    // the stack can land 8 bytes off and fault (seen in a debug build).
    let mut aligned = Aligned16(context);
    let context = &mut aligned.0;
    frames.push(context.Rip);
    while frames.len() < MAX_FRAMES {
        // Stop where reading the stack would fault inside this handler.
        let rsp = context.Rsp as usize;
        if rsp < low || rsp + 8 > high {
            break;
        }
        let mut image = 0;
        // SAFETY: looks up the function table entry covering `Rip`, if any.
        let entry = unsafe { RtlLookupFunctionEntry(context.Rip, &mut image, null_mut()) };
        if entry.is_null() {
            // SAFETY: `rsp` is inside this thread's stack.
            context.Rip = unsafe { (rsp as *const u64).read() };
            context.Rsp += 8;
        } else {
            // A function that keeps a frame register is unwound through it:
            // RtlVirtualUnwind reads the stack at that register. Walking a
            // thread that was stopped anywhere (`stacks::dump_stacks`), the
            // register can hold anything, and the read faulted inside ntdll.
            // Stop where it does not point into this thread's stack.
            // SAFETY: `entry` is the table entry the lookup gave for `image`;
            // its unwind information lies in that image, the frame register
            // in the low four bits of its fourth byte.
            let frame_register = unsafe {
                let info = image as usize + (*entry).Anonymous.UnwindInfoAddress as usize;
                (info as *const u8).add(3).read() & 0x0F
            };
            if frame_register != 0 {
                let value = register(context, frame_register) as usize;
                if value < low || value >= high {
                    break;
                }
            }
            let (mut data, mut frame) = (null_mut(), 0);
            // SAFETY: `entry` belongs to `image`; the context is our copy.
            unsafe {
                RtlVirtualUnwind(
                    UNW_FLAG_NHANDLER,
                    image,
                    context.Rip,
                    entry,
                    context,
                    &mut data,
                    &mut frame,
                    null_mut(),
                )
            };
        }
        if context.Rip == 0 {
            break;
        }
        frames.push(context.Rip);
    }
}

/// The general register an unwind code numbers `n` (0 rax .. 15 r15).
fn register(context: &CONTEXT, n: u8) -> u64 {
    match n {
        1 => context.Rcx,
        2 => context.Rdx,
        3 => context.Rbx,
        4 => context.Rsp,
        5 => context.Rbp,
        6 => context.Rsi,
        7 => context.Rdi,
        8 => context.R8,
        9 => context.R9,
        10 => context.R10,
        11 => context.R11,
        12 => context.R12,
        13 => context.R13,
        14 => context.R14,
        15 => context.R15,
        _ => context.Rax,
    }
}

/// [`unwind_into`] over a copy of a thread's stack: `copy` holds the bytes
/// from `context.Rsp` up (`len` of them, then zeros), taken while the
/// thread was suspended. Every address the unwind data makes it read is
/// then in the copy, never in a live stack the thread may have grown or
/// left (walking live threads read reserved stack pages and faulted).
/// Registers that point into the copied range are moved into the copy; a
/// frame register that points elsewhere ends the walk.
pub(crate) fn unwind_copy(context: CONTEXT, copy: &[u8], len: usize, frames: &mut Vec<u64>) {
    let mut aligned = Aligned16(context);
    let context = &mut aligned.0;
    frames.push(context.Rip);
    let (real_lo, buf_lo) = (context.Rsp as usize, copy.as_ptr() as usize);
    let (real_hi, buf_hi) = (real_lo + len, buf_lo + len);
    let moved = |x: u64| -> u64 {
        let x = x as usize;
        (if x >= real_lo && x < real_hi { x - real_lo + buf_lo } else { x }) as u64
    };
    let move_all = |c: &mut CONTEXT| {
        for r in [
            &mut c.Rbx, &mut c.Rbp, &mut c.Rsi, &mut c.Rdi, &mut c.R12, &mut c.R13, &mut c.R14,
            &mut c.R15,
        ] {
            *r = moved(*r);
        }
    };
    context.Rsp = buf_lo as u64;
    move_all(context);
    while frames.len() < MAX_FRAMES {
        let rsp = context.Rsp as usize;
        if rsp < buf_lo || rsp + 8 > buf_hi {
            break;
        }
        let mut image = 0;
        // SAFETY: looks up the function table entry covering `Rip`, if any.
        let entry = unsafe { RtlLookupFunctionEntry(context.Rip, &mut image, null_mut()) };
        if entry.is_null() {
            // SAFETY: `rsp` is inside the copy.
            context.Rip = unsafe { (rsp as *const u64).read_unaligned() };
            context.Rsp += 8;
        } else {
            // SAFETY: as in `unwind_into`.
            let frame_register = unsafe {
                let info = image as usize + (*entry).Anonymous.UnwindInfoAddress as usize;
                (info as *const u8).add(3).read() & 0x0F
            };
            if frame_register != 0 {
                let register = match frame_register {
                    1 => &mut context.Rcx,
                    2 => &mut context.Rdx,
                    3 => &mut context.Rbx,
                    5 => &mut context.Rbp,
                    6 => &mut context.Rsi,
                    7 => &mut context.Rdi,
                    8 => &mut context.R8,
                    9 => &mut context.R9,
                    10 => &mut context.R10,
                    11 => &mut context.R11,
                    12 => &mut context.R12,
                    13 => &mut context.R13,
                    14 => &mut context.R14,
                    15 => &mut context.R15,
                    _ => break,
                };
                *register = moved(*register);
                let at = *register as usize;
                if at < buf_lo || at >= buf_hi {
                    break;
                }
            }
            let (mut data, mut frame) = (null_mut(), 0);
            // SAFETY: `entry` belongs to `image`; the context is our copy and
            // its stack registers point into `copy`, whose zeros after `len`
            // take reads past the frames copied.
            unsafe {
                RtlVirtualUnwind(
                    UNW_FLAG_NHANDLER,
                    image,
                    context.Rip,
                    entry,
                    context,
                    &mut data,
                    &mut frame,
                    null_mut(),
                )
            };
            move_all(context);
        }
        if context.Rip == 0 {
            break;
        }
        frames.push(context.Rip);
    }
}

/// `module+rva`, or the bare address.
pub fn locate(address: usize) -> String {
    module_of(address).unwrap_or_else(|| format!("{address:#x}"))
}

fn module_of(address: usize) -> Option<String> {
    let mut module: HMODULE = std::ptr::null_mut();
    // SAFETY: looks up the module containing `address`; no reference taken.
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        )
    };
    if found == 0 {
        return None;
    }
    let mut path = [0u16; 260];
    // SAFETY: `module` is a loaded module; the buffer length is passed.
    let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) };
    let path = String::from_utf16_lossy(&path[..len as usize]);
    let name = path.rsplit('\\').next().unwrap_or(&path);
    Some(format!("{name}+{:#x}", address - module as usize))
}

/// What is at `address`, for an access violation there: nothing, memory
/// reserved but never committed, a guard page, or the protection the access
/// broke (with the module, for an image's pages). Each points at a different
/// cause: a wild pointer, an allocation whose commit failed, a stack
/// overrun, a write to code or constants.
fn memory_at(address: usize) -> String {
    use windows_sys::Win32::System::Memory::{
        MEM_FREE, MEM_IMAGE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE,
        PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD,
        PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
    };
    // SAFETY: a zeroed MEMORY_BASIC_INFORMATION is valid.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: reads the address space's bookkeeping, not `address` itself.
    let n = unsafe { VirtualQuery(address as *const _, &mut info, size_of_val(&info)) };
    if n == 0 {
        // Above the process's address space: Windows reports a
        // non-canonical address as all ones.
        return "outside the address space".into();
    }
    let protect = match info.State {
        MEM_FREE => return "nothing mapped there".into(),
        MEM_RESERVE => return "reserved, never committed".into(),
        _ if info.Protect & PAGE_GUARD != 0 => return "a guard page".into(),
        _ => match info.Protect & 0xff {
            PAGE_NOACCESS => "no access".into(),
            PAGE_READONLY => "read-only".into(),
            PAGE_READWRITE => "read-write".into(),
            PAGE_WRITECOPY => "copy-on-write".into(),
            PAGE_EXECUTE => "execute-only".into(),
            PAGE_EXECUTE_READ => "read-execute".into(),
            PAGE_EXECUTE_READWRITE => "read-write-execute".into(),
            PAGE_EXECUTE_WRITECOPY => "copy-on-write, executable".into(),
            _ => format!("protection {:#x}", info.Protect),
        },
    };
    match module_of(address) {
        Some(module) if info.Type == MEM_IMAGE => format!("{protect}, in {module}"),
        _ => protect,
    }
}
