//! "Sair do jogo" under "Configurações" in the list of the title's pause
//! menu (Mapa, Jogo, Loja, Ajuda, Estúdio de fotos, Configurações), Motor
//! FAVELA, 10/12/2026, branch favela/sair-lista.
//!
//! How that list is made is NOT proven. The bytes read so far (probes of
//! 09/12 and 10/12) prove only this:
//! * the tab bar of Configurações is made by code: its builder (+0x23a5590)
//!   calls one function, `tab_register` (+0x23a5790), once for each tab, in
//!   the order shown: `(owner, &key, category, label's text key, group)`;
//! * the pause menu's opening (+0x2356c1f..) only sets bytes of the data
//!   store `pause_menu` (flags; no count, no array, no item key): the exit
//!   item's flag there (`crate::exit_item`) adds no line to the list.
//!
//! So the list is either a second tab bar made by code through the same
//! `tab_register`, or a table of data, or the movie's own (Scaleform). This
//! module is staged so that ONE run with the player tells which, without
//! risk, and acts only where the bytes say it may (`LARP_PAUSE_SAIR`):
//! * unset or `probe` (the default): nothing of the title's is changed.
//!   Every call of `tab_register` is seen at its entry (its first fourteen
//!   bytes compared before; a hook that only reads) and logged, bounded, with
//!   its caller and the bytes the caller goes on with; the title's texts of
//!   the list are watched for (Mapa, ..., Configurações, in Portuguese and
//!   English) and the keys of "Configurações" learned (all of them, from any
//!   screen, each logged); when a call from a caller other than the Settings
//!   bar registers an entry labelled by such a key, the log says "WouldAdd":
//!   a candidate for the list's builder, and where ours would go;
//! * `lista`: acts ONLY at a caller the analysis named after reading that
//!   run's log: `LARP_PAUSE_SAIR_RET=<hex RVA>`, the return of the list
//!   builder's call that registers Configurações. Without it, or at any
//!   other caller, `lista` is `probe` (the 10/12 review: `tab_register`'s
//!   body and the builder were not read, so what a seventh registration does
//!   to their container, and what the builder does with `rax` after the
//!   call, were unknown). Where it acts, and the instruction at the return
//!   provably leaves `rax` alone ([`leaves_rax`]: our call happens between
//!   the title's call and that instruction), `tab_register` is called once
//!   more by us with the same owner, category and group, our key
//!   ([`TAB_KEY`], from a writable copy on our stack, as the title passes
//!   its own) and our label ([`LABEL_KEY`], "Sair do jogo" by
//!   `menu_jogo::text`): the entry comes right after Configurações. The
//!   category is Configurações's; what choosing an entry of that category
//!   does is NOT proven (the body was not read): setting
//!   `LARP_PAUSE_SAIR_RET` is the analysis saying it read it.
//!   Choosing it is taken from the script events (`crate::exit_item`'s
//!   hook) ONLY when `LARP_PAUSE_SAIR_EVENTO=<hex>` names the event a
//!   selection sends (read in the probe run's log) and the event carries
//!   both it and our key or label, while the pause menu's own HUD component
//!   shows; any other event with our key (focus, the list being made, a
//!   page loading) is only logged. The first choice shows our notice
//!   (choose again within [`CONFIRM_WINDOW_MS`]), the second, at least
//!   [`CONFIRM_GAP_MS`] later, ends the title the safe way
//!   (`lifecycle::end_title`: a save being written finishes first);
//! * `loja`: no change of the title's at all. The store is offline
//!   (`modules::xstore`); when the title asks the store for a product or a
//!   purchase page while the pause menu's own HUD component shows (not the
//!   in-game shop's, not a pause of another kind), that is a choice; one
//!   counts per opening of the pause menu (a retry, or a second page asked
//!   for by the same choice, is not a second), and the second must come at
//!   a later opening (the player left Loja, closed and opened the pause menu
//!   again) within [`STORE_WINDOW_MS`]. The label stays "Loja" (the texts of
//!   the title's are never replaced);
//! * `0`: off.
//!
//! `LARP_PAUSE_SAIR_APOS=<hex>`: the text key of Configurações in the list,
//! if a run before logged it, so that `lista` adds at the first opening
//! (the key is otherwise learned when the title first asks for the text,
//! which may come after the list is made: then from the second opening).
//!
//! `LARP_EXIT_ITEM_PROBE=1` also writes, once: the title's code that the
//! analysis of 10/12 asked for ([`DUMPS`]), read by [`probe_before_hooks`]
//! before the hooks of `run.rs` that follow it (exit_item's, mousehook's,
//! menu_jogo's and the engine's) and compared again at [`install`] (the
//! bytes our hooks changed in between are named), a search of the whole
//! image (each call and jump to `tab_register`, each use of `pause_menu`'s
//! hash, the hashes of the list's names), the 512 bytes around
//! `pause_menu`'s fields at the first opening, and the movies the UI asks
//! for after each of the first openings.
//!
//! `LARP_PAUSE_SAIR_ARVORE=1` (12/12): the list is NOT made through
//! `tab_register` (the run of 10/12 saw only the Settings bar's eight calls)
//! and its names' keys are nowhere in the executable: it is the title's
//! data. This reads, at two openings, where the list keeps its entries
//! (see "the list's widgets (probe 5)" below), for a copy of an entry under
//! Configurações to be made there next.
//!
//! Not known from here (the title was not run to write this): whether the
//! list goes through `tab_register` at all; whether a seventh entry shows
//! (the movie may have room for six); what choosing an entry sends (whether a
//! script event carries its key); whether "Loja" asks the store.
//!
//! Addresses and bytes are facts about the title's executable 1.0.2.1, read
//! in our probes; no code of the title is here.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use larp_loader::callhook::{self, Regs};

/// What `LARP_PAUSE_SAIR` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Nothing at all.
    Off,
    /// Only seen and logged (the default).
    Probe,
    /// Our entry after Configurações, where the list is made by `tab_register`.
    List,
    /// "Loja" chosen twice ends the title.
    Store,
}

impl Mode {
    fn of(value: Option<&str>) -> Mode {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("0" | "off") => Mode::Off,
            Some("lista" | "list" | "1") => Mode::List,
            Some("loja" | "store") => Mode::Store,
            _ => Mode::Probe,
        }
    }
}

/// The mode of this run.
pub(crate) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| Mode::of(std::env::var("LARP_PAUSE_SAIR").ok().as_deref()))
}

/// Whether `menu_jogo::text` is to wrap the title's texts for us.
pub(crate) fn wants_texts() -> bool {
    mode() != Mode::Off
}

/// `LARP_EXIT_ITEM_PROBE=1`: the dumps and the search, once.
fn probe_asked() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| std::env::var("LARP_EXIT_ITEM_PROBE").is_ok_and(|v| v.trim() == "1"))
}

/// A key given as hex (`0x` or not), not 0.
fn hex_key(text: &str) -> Option<u32> {
    let text = text.trim();
    let digits = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).unwrap_or(text);
    u32::from_str_radix(digits, 16).ok().filter(|k| *k != 0)
}

/// An RVA given as hex (`+` and `0x` or not), not 0.
fn hex_rva(text: &str) -> Option<usize> {
    let text = text.trim();
    let text = text.strip_prefix('+').unwrap_or(text);
    let digits = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).unwrap_or(text);
    usize::from_str_radix(digits, 16).ok().filter(|r| *r != 0)
}

/// `LARP_PAUSE_SAIR_RET`: the return (RVA) of the list builder's call of
/// `tab_register` that registers Configurações, named by the analysis of a
/// probe run's log. `lista` adds there only.
fn builder_ret() -> Option<usize> {
    static RET: OnceLock<Option<usize>> = OnceLock::new();
    *RET.get_or_init(|| std::env::var("LARP_PAUSE_SAIR_RET").ok().as_deref().and_then(hex_rva))
}

/// `LARP_PAUSE_SAIR_EVENTO`: the word a selection's script event carries
/// (read in a probe run's log). Without it no event is taken for a choice.
fn select_event() -> Option<u32> {
    static EVENT: OnceLock<Option<u32>> = OnceLock::new();
    *EVENT.get_or_init(|| {
        std::env::var("LARP_PAUSE_SAIR_EVENTO").ok().as_deref().and_then(hex_key).filter(|e| *e != TAB_KEY && *e != LABEL_KEY)
    })
}

/// The key of Configurações given by `LARP_PAUSE_SAIR_APOS`, learned (once).
fn learn_given() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| {
        if let Some(key) = std::env::var("LARP_PAUSE_SAIR_APOS").ok().as_deref().and_then(hex_key) {
            learn_into(&LEARNED, key);
            tracing::info!(key = format_args!("{key:#010x}"), "pause exit: the text key of Configurações given (LARP_PAUSE_SAIR_APOS)");
        }
    });
}

// ---------------------------------------------------------------- the image

/// The mapped image and its size, once [`install`] ran.
static BASE: AtomicUsize = AtomicUsize::new(0);
static SIZE: AtomicUsize = AtomicUsize::new(0);

/// `addr` as an RVA of the image, if it lies in it.
fn rva_of(addr: u64) -> Option<usize> {
    let (base, size) = (BASE.load(Ordering::Relaxed), SIZE.load(Ordering::Relaxed));
    let addr = usize::try_from(addr).ok()?;
    (base != 0 && addr >= base && addr - base < size).then(|| addr - base)
}

/// A pointer the title could hold: in user space and aligned for a word.
fn pointer_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// Whether pages of this protection can be read.
fn readable_protect(protect: u32) -> bool {
    const READS: u32 = 0x02 | 0x04 | 0x08 | 0x20 | 0x40 | 0x80;
    const GUARD: u32 = 0x100;
    protect & READS != 0 && protect & GUARD == 0
}

/// The readable parts of `from..from + len`: committed pages that can be
/// read, as (address, length), in order.
fn readable_parts(from: usize, len: usize) -> Vec<(usize, usize)> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQuery};
    let end = from.saturating_add(len);
    let mut parts = Vec::new();
    let mut here = from;
    while here < end {
        // SAFETY: plain data filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        if unsafe { VirtualQuery(here as *const _, &mut info, std::mem::size_of_val(&info)) } == 0 {
            break;
        }
        let region_end = (info.BaseAddress as usize).saturating_add(info.RegionSize).min(end);
        if region_end <= here {
            break;
        }
        if info.State == MEM_COMMIT && readable_protect(info.Protect) {
            match parts.last_mut() {
                Some((at, n)) if *at + *n == here => *n += region_end - here,
                _ => parts.push((here, region_end - here)),
            }
        }
        here = region_end;
    }
    parts
}

/// Whether all of `at..at + len` can be read.
fn readable(at: usize, len: usize) -> bool {
    len == 0 || readable_parts(at, len) == [(at, len)]
}

/// `len` bytes at `at`, if they can all be read.
fn copy_of(at: usize, len: usize) -> Option<Vec<u8>> {
    // SAFETY: committed readable pages, just asked.
    readable(at, len).then(|| unsafe { std::slice::from_raw_parts(at as *const u8, len) }.to_vec())
}

/// The mapped image's size, from its headers.
///
/// # Safety
/// `base` is a mapped image.
unsafe fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers: `e_lfanew` at 0x3c, and the
    // 64-bit optional header's `SizeOfImage` at NT headers + 0x50.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

/// A section of the image, by its header.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Section {
    name: String,
    rva: usize,
    size: usize,
}

/// The sections named by the image's headers (`headers`: its first bytes).
fn sections(headers: &[u8]) -> Vec<Section> {
    let u16_at = |at: usize| headers.get(at..at + 2).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    let u32_at = |at: usize| headers.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let Some(nt) = u32_at(0x3c) else { return Vec::new() };
    if headers.get(nt..nt + 4) != Some(&b"PE\0\0"[..]) {
        return Vec::new();
    }
    let (Some(count), Some(optional)) = (u16_at(nt + 6), u16_at(nt + 0x14)) else { return Vec::new() };
    let table = nt + 0x18 + optional;
    (0..count)
        .map_while(|i| {
            let at = table + 40 * i;
            let raw = headers.get(at..at + 40)?;
            let name = raw[..8].iter().take_while(|b| **b != 0).map(|b| char::from(*b)).collect();
            Some(Section { name, rva: u32_at(at + 12)?, size: u32_at(at + 8)? })
        })
        .collect()
}

/// `bytes` as the log has them: sixteen to a line after the RVA of its first.
fn hex(rva: usize, bytes: &[u8]) -> String {
    crate::exit_item::hex(rva, bytes)
}

// ------------------------------------------------------- the title's places

/// The function the tab bars register each entry with, and its first
/// fourteen bytes (as the probes of 09/12 and 10/12 found them):
/// `push r15; push r14; push r12; push rsi; push rdi; push rbp; push rbx;
/// sub rsp, 40h`. The hook moves the first three pushes (six bytes, whole
/// instructions that name no address).
const TAB_REGISTER: usize = 0x23a_5790;
const TAB_REGISTER_BYTES: [u8; 14] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x40];
const TAB_REGISTER_MOVED: usize = 6;

/// The Settings bar's builder: its first bytes (`push rsi; push rdi; sub
/// rsp, 58h; mov rsi, rcx`), its first call of `tab_register` (Controls)
/// and its last (Account) with what follows it to the `ret`. The calls
/// returning inside it are the Settings bar's, not the list's.
const SETTINGS_BAR: usize = 0x23a_5590;
const SETTINGS_BAR_HEAD: [u8; 9] = [0x56, 0x57, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCE];
const SETTINGS_BAR_FIRST_CALL: usize = 0x23a_55f7;
const SETTINGS_BAR_FIRST_CALL_BYTES: [u8; 5] = [0xE8, 0x94, 0x01, 0x00, 0x00];
const SETTINGS_BAR_LAST_CALL: usize = 0x23a_56fe;
const SETTINGS_BAR_TAIL: [u8; 13] = [0xE8, 0x8D, 0x00, 0x00, 0x00, 0x90, 0x48, 0x83, 0xC4, 0x58, 0x5F, 0x5E, 0xC3];

/// A place of the title's and the bytes build 1.0.2.1 has there.
struct Site {
    rva: usize,
    bytes: &'static [u8],
    what: &'static str,
}

static SITES: [Site; 4] = [
    Site { rva: TAB_REGISTER, bytes: &TAB_REGISTER_BYTES, what: "tab_register's first instructions" },
    Site { rva: SETTINGS_BAR, bytes: &SETTINGS_BAR_HEAD, what: "the Settings bar builder's first instructions" },
    Site { rva: SETTINGS_BAR_FIRST_CALL, bytes: &SETTINGS_BAR_FIRST_CALL_BYTES, what: "the Settings bar's first call of tab_register" },
    Site { rva: SETTINGS_BAR_LAST_CALL, bytes: &SETTINGS_BAR_TAIL, what: "the Settings bar's last call of tab_register and its end" },
];

/// The first place whose bytes are not build 1.0.2.1's, by `read` (an RVA
/// and how many bytes; `None` if not in the image).
fn differing(read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Option<(&'static Site, Option<Vec<u8>>)> {
    SITES.iter().find_map(|site| {
        let found = read(site.rva, site.bytes.len());
        (found.as_deref() != Some(site.bytes)).then_some((site, found))
    })
}

/// Whether a call of `tab_register` returning to `ret` (an RVA) is the
/// Settings bar's.
fn from_settings_bar(ret: usize) -> bool {
    (SETTINGS_BAR..=SETTINGS_BAR_LAST_CALL + 5).contains(&ret)
}

/// Where a `call`/`jmp rel32` at `rva` (its five bytes) goes.
fn branch_target(rva: usize, bytes: &[u8]) -> Option<usize> {
    let rel = i32::from_le_bytes(bytes.get(1..5)?.try_into().ok()?);
    Some((rva + 5).wrapping_add_signed(rel as isize))
}

/// Whether a memory operand (`modrm`'s mod not 3, then its SIB if any) is
/// addressed without `rax`: by `rip`, or by a base and index none of which
/// is `rax`. `rex`: the REX byte (0 if none).
fn memory_leaves_rax(rex: u8, modrm: u8, sib: Option<u8>) -> bool {
    let (mode, rm) = (modrm >> 6, modrm & 7);
    let (x, b) = (rex & 2 != 0, rex & 1 != 0);
    match (mode, rm) {
        (3, _) => false,
        (0, 5) => true,
        (_, 4) => {
            let Some(sib) = sib else { return false };
            let (index, base) = ((sib >> 3) & 7, sib & 7);
            let no_index = index == 4 && !x;
            let index_rax = index == 0 && !x;
            let no_base = base == 5 && mode == 0;
            let base_rax = base == 0 && !b;
            (no_index || !index_rax) && (no_base || !base_rax)
        }
        _ => !(rm == 0 && !b),
    }
}

/// Whether the first instruction of `bytes` (where a call of
/// `tab_register` returns) neither reads `rax` (or part of it) nor
/// addresses memory through it: then a call of ours between the return and
/// it cannot change what the title does with the pointer `tab_register`
/// gave. Only the forms the tab bars' builders use are known; anything
/// else is "no":
/// * `call rel32` (rax is the callee's);
/// * `nop; add rsp, imm8` (the builder's end: it returns nothing of it to
///   its caller in the bars read so far; the analysis checks the list's);
/// * `lea r, [m]`, `mov r, r/m`, `mov r/m, r` (the source not rax),
///   `mov r/m, imm32`, `mov r, imm32`: with memory not through rax.
pub(crate) fn leaves_rax(bytes: &[u8]) -> bool {
    let (rex, rest) = match bytes.first() {
        Some(&r) if (0x40..=0x4F).contains(&r) => (r, &bytes[1..]),
        _ => (0, bytes),
    };
    let r = rex & 4 != 0;
    let b = rex & 1 != 0;
    let Some(&op) = rest.first() else { return false };
    let modrm = rest.get(1).copied();
    let sib = rest.get(2).copied();
    match op {
        0xE8 if rex == 0 => rest.len() >= 5,
        0x90 if rex == 0 => rest.get(1..4) == Some(&[0x48, 0x83, 0xC4][..]),
        0xB8..=0xBF => true,
        0x8D => modrm.is_some_and(|m| m >> 6 != 3 && memory_leaves_rax(rex, m, sib)),
        0x89 => modrm.is_some_and(|m| {
            let source_rax = (m >> 3) & 7 == 0 && !r;
            !source_rax && (m >> 6 == 3 || memory_leaves_rax(rex, m, sib))
        }),
        0x8B => modrm.is_some_and(|m| if m >> 6 == 3 { !(m & 7 == 0 && !b) } else { memory_leaves_rax(rex, m, sib) }),
        0xC7 => modrm.is_some_and(|m| (m >> 3) & 7 == 0 && (m >> 6 == 3 || memory_leaves_rax(rex, m, sib))),
        _ => false,
    }
}

// ----------------------------------------------------------------- our keys

/// The name of our label's text (`menu_jogo::text` has it) and its key.
pub(crate) const LABEL_NAME: &str = "favela_pause_exit_label";
const LABEL_KEY: u32 = 0x751c_50f2;
/// Our entry's own key (a name of ours: none of the title's begins with
/// `favela_`).
const TAB_KEY_NAME: &str = "favela_pause_exit_tab";
const TAB_KEY: u32 = 0xdccb_8b1b;
// (The key is passed by address. The title's builders pass a cell on their
// own stack, `lea rdx, [rsp+..]; mov dword [rdx], key`, which dies when
// they return: `tab_register` keeps the value, not the address. Ours is a
// writable copy on our stack too, never a constant in read-only pages.)

// ------------------------------------------------- the list's texts (probe 1)

/// The list's names, as `which` and the texts the title may give them.
const WHICH: [&str; 6] = ["Mapa", "Jogo", "Loja", "Ajuda", "Estúdio de fotos", "Configurações"];
/// Of [`WHICH`], Configurações: the entry ours comes after.
const SETTINGS: usize = 5;
#[rustfmt::skip]
const LABELS: &[(usize, &str)] = &[
    (0, "Mapa"), (0, "MAPA"), (0, "Map"), (0, "MAP"),
    (1, "Jogo"), (1, "JOGO"), (1, "Game"), (1, "GAME"),
    (2, "Loja"), (2, "LOJA"), (2, "Store"), (2, "STORE"),
    (3, "Ajuda"), (3, "AJUDA"), (3, "Help"), (3, "HELP"),
    (4, "Estúdio de fotos"), (4, "Estúdio de Fotos"), (4, "ESTÚDIO DE FOTOS"), (4, "Photo Studio"), (4, "PHOTO STUDIO"), (4, "Photo Mode"), (4, "PHOTO MODE"),
    (5, "Configurações"), (5, "CONFIGURAÇÕES"), (5, "Settings"), (5, "SETTINGS"),
];

/// Whether the text at `found` (ending in a zero) is `text` exactly.
///
/// # Safety
/// `found` is a text ending in a zero.
unsafe fn is_text(found: *const u8, text: &[u8]) -> bool {
    for (i, byte) in text.iter().enumerate() {
        // SAFETY: up to the found text's zero at most: `text` has none, so
        // the first byte that differs (the zero, if it is shorter) ends this.
        if unsafe { *found.add(i) } != *byte {
            return false;
        }
    }
    // SAFETY: `text.len()` bytes of it are `text`'s, none a zero: the next is in it.
    unsafe { *found.add(text.len()) == 0 }
}

/// Which of the list's texts `found` is, if any.
///
/// # Safety
/// `found` is a text ending in a zero.
unsafe fn label_of(found: *const u8) -> Option<(usize, &'static str)> {
    // SAFETY: the caller's; its first byte at least.
    let first = unsafe { *found };
    // SAFETY: as above.
    LABELS.iter().copied().find(|(_, text)| text.as_bytes()[0] == first && unsafe { is_text(found, text.as_bytes()) })
}

/// The text keys of Configurações learned (0: none), and the one given.
/// Any screen's "Configurações"/"Settings" is learned (each logged); room
/// for many, so that other screens asking first cannot keep the list's key
/// out. That a key of another screen is among them places nothing there:
/// `lista` adds only at the builder named by `LARP_PAUSE_SAIR_RET`.
const MOST_LEARNED: usize = 32;
static LEARNED: [AtomicU32; MOST_LEARNED] = [const { AtomicU32::new(0) }; MOST_LEARNED];

/// Keeps `key` among `keys` if it is new and there is room: whether it was new.
fn learn_into(keys: &[AtomicU32], key: u32) -> bool {
    if key == 0 || keys.iter().any(|k| k.load(Ordering::Relaxed) == key) {
        return false;
    }
    keys.iter().any(|k| k.compare_exchange(0, key, Ordering::Relaxed, Ordering::Relaxed).is_ok())
}

/// Whether `key` is among `keys`.
fn known_in(keys: &[AtomicU32], key: u32) -> bool {
    key != 0 && keys.iter().any(|k| k.load(Ordering::Relaxed) == key)
}

fn learned_keys() -> Vec<u32> {
    LEARNED.iter().map(|k| k.load(Ordering::Relaxed)).filter(|k| *k != 0).collect()
}

/// Whether the title's text lookup is watched for the list's texts.
static TEXTS_WATCHED: AtomicBool = AtomicBool::new(false);

pub(crate) fn texts_watched() -> bool {
    TEXTS_WATCHED.load(Ordering::Relaxed)
}

/// The title gave `found` for `key` (`menu_jogo::text`'s wrapper): one of
/// the list's texts is logged (four times each name) and the key of
/// Configurações learned. Lock free; most texts end at their first byte.
///
/// # Safety
/// `found` is the title's text, ending in a zero.
pub(crate) unsafe fn text_seen(table: usize, key: u32, empty_if_missing: u8, found: *const u8) {
    // SAFETY: the caller's.
    let Some((which, text)) = (unsafe { label_of(found) }) else { return };
    tree_seen(which, table, key);
    let new = which == SETTINGS && learn_into(&LEARNED, key);
    if which == SETTINGS && !new && !known_in(&LEARNED, key) {
        static FULL: AtomicBool = AtomicBool::new(false);
        if !FULL.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                key = format_args!("{key:#010x}"),
                most = MOST_LEARNED,
                "pause exit: a key of Configurações not kept, no room (this one is logged once; give the list's by LARP_PAUSE_SAIR_APOS)"
            );
        }
    }
    static SAID: [AtomicU32; 6] = [const { AtomicU32::new(0) }; 6];
    if new || SAID[which].fetch_add(1, Ordering::Relaxed) < 4 {
        tracing::info!(
            which = WHICH[which],
            text,
            key = format_args!("{key:#010x}"),
            table = format_args!("{table:#x}"),
            empty_if_missing,
            learned = new,
            "pause exit: the title asked for a text of its pause list (key: the text's key; learned: the key of Configurações, the entry ours goes after)"
        );
    }
}

// ------------------------------------------- tab_register (probe 2 and lista)

/// The title's `tab_register(owner, &key, category, label, group)`.
type TabRegister = unsafe extern "system" fn(u64, *mut u32, u32, u32, u32) -> u64;

/// A call of `tab_register` as its entry sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TabCall {
    owner: u64,
    key: Option<u32>,
    category: u32,
    label: u32,
    group: u32,
    ret: u64,
}

/// What is done of a call: by its caller (`from_settings_bar`), its label
/// (whether it is Configurações') and the mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    Nothing,
    /// Logged: ours would come after it (`LARP_PAUSE_SAIR=lista`).
    WouldAdd,
    /// Ours is registered after it returns.
    Add,
}

/// What is known of a call of `tab_register` when it enters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Seen {
    /// It returns inside the Settings bar's builder.
    settings_bar: bool,
    /// Its label is a key of Configurações.
    after_settings: bool,
    /// It returns where `LARP_PAUSE_SAIR_RET` says the list's builder does.
    builder: bool,
    /// The instruction it returns to leaves `rax` alone ([`leaves_rax`]).
    rax_free: bool,
    /// The stub for the return is there.
    stub: bool,
}

fn then(mode: Mode, seen: Seen) -> Then {
    if mode == Mode::Off || seen.settings_bar || !seen.after_settings {
        return Then::Nothing;
    }
    if mode == Mode::List && seen.builder && seen.rax_free && seen.stub {
        Then::Add
    } else {
        Then::WouldAdd
    }
}

/// Calls logged: the Settings bar's, and the others'.
const LOGGED_SETTINGS_BAR: u64 = 16;
const LOGGED_OTHERS: u64 = 64;

static ADDED: AtomicU64 = AtomicU64::new(0);
/// The stub `tab_register` returns to when ours is to follow (0: none).
static AFTER: AtomicUsize = AtomicUsize::new(0);

/// What our entry is registered with, and where the call was to return.
#[derive(Debug, Clone, Copy)]
struct Pending {
    ret: u64,
    owner: u64,
    category: u32,
    group: u32,
}

thread_local! {
    /// While we call `tab_register` ourselves (its hook leaves it alone).
    static OURS: Cell<bool> = const { Cell::new(false) };
    /// The returns taken, newest last.
    static PENDING: RefCell<Vec<Pending>> = const { RefCell::new(Vec::new()) };
}

/// Whether our entry is in a list: each script event is then looked at.
pub(crate) fn listening() -> bool {
    ADDED.load(Ordering::Relaxed) > 0
}

/// At the entry of `tab_register`.
unsafe extern "C" fn tab_entered(regs: *mut Regs) {
    if OURS.with(Cell::get) {
        return;
    }
    // SAFETY: `callhook`'s saved registers (and, above them, the return
    // address and the caller's stack: the fifth argument at +0x28 from it).
    let regs = unsafe { &mut *regs };
    let fifth = (&raw const regs.ret) as usize + 5 * 8;
    // SAFETY: the caller's stack, where the fifth argument lies.
    let group = unsafe { (fifth as *const u64).read() } as u32;
    let key = (pointer_ok(regs.rdx) && readable(regs.rdx as usize, 4)).then(|| {
        // SAFETY: readable, just asked.
        unsafe { (regs.rdx as *const u32).read_unaligned() }
    });
    let call = TabCall { owner: regs.rcx, key, category: regs.r8 as u32, label: regs.r9 as u32, group, ret: regs.ret };
    let ret = rva_of(call.ret);
    let settings_bar = ret.is_some_and(from_settings_bar);
    let after_settings = known_in(&LEARNED, call.label);
    // (What the caller goes on with, read only for an entry of
    // Configurações outside the Settings bar: a candidate.)
    let ret_bytes = (after_settings && !settings_bar && ret.is_some()).then(|| copy_of(call.ret as usize, 16)).flatten();
    let seen = Seen {
        settings_bar,
        after_settings,
        builder: ret.is_some() && ret == builder_ret(),
        rax_free: ret_bytes.as_deref().is_some_and(leaves_rax),
        stub: AFTER.load(Ordering::Relaxed) != 0,
    };
    let then = then(mode(), seen);
    log_call(&call, ret, seen, ret_bytes.as_deref(), then);
    if then == Then::Add {
        PENDING.with(|p| p.borrow_mut().push(Pending { ret: call.ret, owner: call.owner, category: call.category, group: call.group }));
        regs.ret = AFTER.load(Ordering::Relaxed) as u64;
    }
}

/// Writes a call to the log, bounded; and each new caller outside the
/// Settings bar once.
fn log_call(call: &TabCall, ret: Option<usize>, seen: Seen, ret_bytes: Option<&[u8]>, then: Then) {
    let settings_bar = seen.settings_bar;
    static SETTINGS_BAR_CALLS: AtomicU64 = AtomicU64::new(0);
    static OTHER_CALLS: AtomicU64 = AtomicU64::new(0);
    static CALLERS: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let (count, most) = if settings_bar { (&SETTINGS_BAR_CALLS, LOGGED_SETTINGS_BAR) } else { (&OTHER_CALLS, LOGGED_OTHERS) };
    let n = count.fetch_add(1, Ordering::Relaxed) + 1;
    let new_caller = !settings_bar
        && CALLERS.try_lock().is_ok_and(|mut callers| {
            let new = callers.len() < 32 && !callers.contains(&call.ret);
            if new {
                callers.push(call.ret);
            }
            new
        });
    // (An entry of Configurações outside the Settings bar is logged each of
    // its first 64 times, then each 64th: the builder runs at each opening.)
    static CANDIDATES: AtomicU64 = AtomicU64::new(0);
    if then != Then::Nothing {
        let c = CANDIDATES.fetch_add(1, Ordering::Relaxed) + 1;
        if c > 64 && c % 64 != 0 && !new_caller {
            return;
        }
    } else if n > most && !new_caller {
        return;
    }
    let vtable = (pointer_ok(call.owner) && readable(call.owner as usize, 8)).then(|| {
        // SAFETY: readable, just asked.
        unsafe { (call.owner as *const u64).read_unaligned() }
    });
    let ret_text = ret.map_or_else(|| format!("{:#x} (outside the image)", call.ret), |r| format!("+{r:#x}"));
    let vtable_text = vtable.and_then(rva_of).map_or_else(|| format!("{vtable:x?}"), |r| format!("+{r:#x}"));
    tracing::info!(
        n,
        settings_bar,
        new_caller,
        ret = %ret_text,
        owner = format_args!("{:#x}", call.owner),
        owner_vtable = %vtable_text,
        key = format_args!("{:x?}", call.key),
        category = format_args!("{:#010x}", call.category),
        label = format_args!("{:#010x}", call.label),
        group = format_args!("{:#010x}", call.group),
        builder = seen.builder,
        rax_free = seen.rax_free,
        ret_bytes = %ret_bytes.map_or_else(String::new, |b| format!("{b:02x?}")),
        then = ?then,
        "pause exit: tab_register(owner, &key, category, label, group) called (settings_bar: Configurações' own tabs; then: WouldAdd/Add, the entry after which \"Sair do jogo\" goes; builder: ret is LARP_PAUSE_SAIR_RET; rax_free: the instruction at ret leaves rax alone; ret_bytes: what the caller goes on with)"
    );
}

/// When a call that ours is to follow returns: ours is registered.
unsafe extern "C" fn tab_returned(_rax: u64, slot: *mut u64) {
    let Some(pending) = PENDING.with(|p| p.borrow_mut().pop()) else {
        // (Never: a return is taken only with its pending kept. Without it
        // the title cannot go on.)
        tracing::error!("pause exit: a return of tab_register with none kept: the process ends");
        std::process::abort();
    };
    // SAFETY: the stub's slot for the real return address.
    unsafe { *slot = pending.ret };
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the title's function, checked at install, with the arguments
    // its own call had but our key and label; our key is a writable cell on
    // this frame, alive through the call (as the title's builders pass
    // theirs). Its hook leaves this call alone (`OURS`). Reached only at the
    // builder the analysis named, whose next instruction leaves `rax` alone.
    let register: TabRegister = unsafe { std::mem::transmute::<usize, TabRegister>(base + TAB_REGISTER) };
    let mut key_cell: u32 = TAB_KEY;
    OURS.with(|o| o.set(true));
    // SAFETY: as above.
    let back = unsafe { register(pending.owner, &raw mut key_cell, pending.category, LABEL_KEY, pending.group) };
    OURS.with(|o| o.set(false));
    // (No total bound: one of ours per registration of Configurações by the
    // named builder, that is per list made; the count is for the log.)
    let n = ADDED.fetch_add(1, Ordering::Relaxed) + 1;
    if n <= 8 || n % 64 == 0 {
        tracing::info!(
            n,
            owner = format_args!("{:#x}", pending.owner),
            ret = format_args!("{:x?}", rva_of(pending.ret)),
            key = format_args!("{TAB_KEY:#010x} ({TAB_KEY_NAME})"),
            label = format_args!("{LABEL_KEY:#010x} ({LABEL_NAME})"),
            category = format_args!("{:#010x}", pending.category),
            group = format_args!("{:#010x}", pending.group),
            back = format_args!("{back:#x}"),
            "pause exit: \"Sair do jogo\" registered after Configurações in the pause list (LARP_PAUSE_SAIR=lista); choosing it is looked for in the script events"
        );
    }
}

// --------------------------------------------------------- the confirmation

/// How long after the first choice in the list the second ends the title,
/// and how long before it a second does not count (one choice may send more
/// than one event).
pub(crate) const CONFIRM_WINDOW_MS: u64 = 5_000;
pub(crate) const CONFIRM_GAP_MS: u64 = 1_000;
/// For `loja` the second choice comes at a later opening of the pause menu
/// (leave Loja, close it, open it, choose Loja): more time.
pub(crate) const STORE_WINDOW_MS: u64 = 15_000;

/// Where the choice came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Via {
    List,
    Store,
}

/// How long a first choice by `via` waits for the second.
fn window(via: Via) -> u64 {
    match via {
        Via::List => CONFIRM_WINDOW_MS,
        Via::Store => STORE_WINDOW_MS,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    /// The first: our notice asks for a second.
    Armed,
    /// Too soon after the first: the same choice, nothing.
    TooSoon,
    /// `loja`: at the same opening of the pause menu as the first (a retry,
    /// or a second page for the same choice): nothing.
    SameOpening,
    /// The second within the window: the title ends.
    Confirmed,
}

/// A first choice: when, how, and at which opening of the pause menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Armed {
    at: u64,
    via: Via,
    opening: u64,
}

/// The next state and what a choice by `via` at `now` (ms), at the pause
/// menu's `opening`, is after `armed`.
fn press(armed: Option<Armed>, via: Via, now: u64, opening: u64) -> (Option<Armed>, Press) {
    let fresh = (Some(Armed { at: now, via, opening }), Press::Armed);
    let Some(first) = armed else { return fresh };
    if first.via != via || now < first.at || now - first.at > window(via) {
        return fresh;
    }
    match via {
        Via::List if now - first.at < CONFIRM_GAP_MS => (armed, Press::TooSoon),
        Via::List => (None, Press::Confirmed),
        // (One choice per opening; the second at a later one. An opening
        // unknown, 0, never confirms.)
        Via::Store if opening == 0 || opening <= first.opening => (armed, Press::SameOpening),
        Via::Store => (None, Press::Confirmed),
    }
}

fn clock() -> u64 {
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    u64::try_from(EPOCH.get_or_init(std::time::Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

static ARMED: Mutex<Option<Armed>> = Mutex::new(None);

/// The notice's lines for a first choice by `via`.
fn asking(via: Via) -> [&'static str; 3] {
    use larp_core::i18n::text;
    let again = match via {
        Via::List => text("pause_exit.again_list"),
        Via::Store => text("pause_exit.again_store"),
    };
    [text("pause_exit.label"), again, text("pause_exit.save_first")]
}

/// The player chose our way out (`what`: how, for the log).
fn chosen(via: Via, what: &str) {
    let opening = OPENINGS.load(Ordering::Relaxed);
    let step = {
        let mut armed = ARMED.lock().unwrap_or_else(|e| e.into_inner());
        let (next, step) = press(*armed, via, clock(), opening);
        *armed = next;
        step
    };
    match step {
        Press::TooSoon => tracing::info!(?via, what, "pause exit: chosen again too soon after the first (the same choice): nothing"),
        Press::SameOpening => tracing::info!(
            ?via,
            what,
            opening,
            "pause exit: chosen again at the same opening of the pause menu (a retry or the same choice): nothing; the second must come after closing and opening it"
        ),
        Press::Armed => {
            tracing::info!(?via, what, opening, window_ms = window(via), "pause exit: chosen once: our notice asks for a second choice within the window");
            larp_gpu::overlay::notice_at_top(&asking(via), window(via));
        }
        Press::Confirmed => {
            tracing::info!(
                ?via,
                what,
                opening,
                saves_idle = crate::modules::xgamesave::idle(),
                "pause exit: chosen twice within the window: ending the title the safe way (a save being written finishes first)"
            );
            use larp_core::i18n::text;
            larp_gpu::overlay::notice_at_top(&[text("pause_exit.label"), text("pause_exit.leaving")], CONFIRM_WINDOW_MS);
            let why = match via {
                Via::List => "\"Sair do jogo\" chosen twice in the pause list (ours)",
                Via::Store => "\"Loja\" chosen twice in the pause menu (LARP_PAUSE_SAIR=loja)",
            };
            // (Returns at once: the suspending, the wait for a save and the
            // end are on threads of their own. Later calls do nothing.)
            crate::modules::lifecycle::end_title(why, Box::new(|| {}));
        }
    }
}

/// Whether a script event's words are a selection of our entry: they carry
/// our key or label AND the selection's event word the analysis named
/// (`select`), while the pause menu's own HUD component shows (`pause`).
/// Without `select`, never: focus, the list being made and a page loading
/// may send events with our key too.
fn event_is_choice(words: &[u32; 4], select: Option<u32>, pause: Option<bool>) -> bool {
    let ours = |w: &u32| *w == TAB_KEY || *w == LABEL_KEY;
    let Some(select) = select else { return false };
    pause == Some(true) && words.iter().any(ours) && words.iter().any(|w| *w == select && !ours(w))
}

/// A script event (`crate::exit_item`'s hook, its four words) while our
/// entry is in a list: logged if it carries our key or label; taken for a
/// choice only by [`event_is_choice`].
pub(crate) fn event(words: &[u32; 4]) {
    if !words.iter().any(|w| *w == TAB_KEY || *w == LABEL_KEY) {
        return;
    }
    let select = select_event();
    let pause = crate::mousehook::is_pause_menu_shown();
    let choice = event_is_choice(words, select, pause);
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.fetch_add(1, Ordering::Relaxed) < 24 || choice {
        tracing::info!(
            words = format_args!("{words:08x?}"),
            select = format_args!("{select:08x?}"),
            pause_menu_shown = ?pause,
            choice,
            "pause exit: a script event carries our entry's key or label (choice: only with LARP_PAUSE_SAIR_EVENTO's word in it and the pause menu shown; else only logged)"
        );
    }
    if choice {
        chosen(Via::List, "a selection event with our entry's key");
    }
}

// ----------------------------------------------------------- loja (fallback)

/// Whether a store page asked for (`ui`) is the pause menu's "Loja": its own
/// HUD component shows (not the in-game shop's, not a pause of another kind).
fn store_is_choice(mode: Mode, ui: bool, pause: Option<bool>) -> bool {
    mode == Mode::Store && ui && pause == Some(true)
}

/// The title asked the store (offline) for `what` (`ui`: a page the player
/// asked for). Logged once each, with the pause state; in `loja` a page
/// asked for while the pause menu shows is a choice of ours (one per
/// opening: [`press`]).
pub(crate) fn store_called(what: &'static str, ui: bool) {
    let mode = mode();
    if mode == Mode::Off {
        return;
    }
    let cause = crate::mousehook::menu_or_paused_cause();
    let pause = crate::mousehook::is_pause_menu_shown();
    static SAID: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    if SAID.try_lock().is_ok_and(|mut said| {
        let new = !said.contains(&what);
        if new {
            said.push(what);
        }
        new
    }) {
        tracing::info!(
            what,
            ui,
            ?cause,
            pause_menu_shown = ?pause,
            opening = OPENINGS.load(Ordering::Relaxed),
            ?mode,
            "pause exit: the title asked the store (offline) for this, the first time (cause: the pause state; pause_menu_shown: the pause menu's own HUD component, None if unknown)"
        );
    }
    if store_is_choice(mode, ui, pause) {
        chosen(Via::Store, what);
    }
}

// ------------------------------------------- the opening (probes 5 and 6)

static OPENINGS: AtomicU64 = AtomicU64::new(0);

/// The pause menu opened (`crate::exit_item`'s call, on `pause_menu`'s
/// fields at `fields`).
pub(crate) fn opened(fields: u64) {
    let n = OPENINGS.fetch_add(1, Ordering::Relaxed) + 1;
    let mode = mode();
    if mode == Mode::Off {
        return;
    }
    if probe_asked() {
        if n <= 4 {
            larp_game::prompts::hook::watch_movies(24, 2_000);
        }
        if n == 1 {
            owner_dump(fields);
        }
    }
    if tree_level() >= 2 && n <= 2 {
        data_scan(n);
    }
    if n <= 8 {
        tracing::info!(
            opening = n,
            ?mode,
            added = ADDED.load(Ordering::Relaxed),
            learned = format_args!("{:08x?}", learned_keys()),
            "pause exit: the pause menu opened (added: our entries registered so far; learned: the text keys of Configurações known)"
        );
    }
}

/// Of the 8-byte words of `bytes` (at `at`), those that point into the image
/// `base..base + size`: their offset and RVA.
fn image_pointers(bytes: &[u8], base: usize, size: usize) -> Vec<(usize, usize)> {
    bytes
        .chunks_exact(8)
        .enumerate()
        .filter_map(|(i, word)| {
            let value = u64::from_le_bytes(word.try_into().ok()?) as usize;
            (value >= base && value - base < size).then(|| (8 * i, value - base))
        })
        .collect()
}

/// The 512 bytes from 0x80 below `pause_menu`'s fields (its owner, if the
/// fields are at +0x80 of it), with the words that point into the image.
fn owner_dump(fields: u64) {
    let owner = fields.wrapping_sub(0x80);
    if !pointer_ok(owner) {
        tracing::info!(fields = format_args!("{fields:#x}"), "pause exit: probe, pause_menu's owner: no pointer");
        return;
    }
    let Some(bytes) = copy_of(owner as usize, 0x200) else {
        tracing::info!(owner = format_args!("{owner:#x}"), "pause exit: probe, pause_menu's owner: not readable");
        return;
    };
    let (base, size) = (BASE.load(Ordering::Relaxed), SIZE.load(Ordering::Relaxed));
    let pointers: String = image_pointers(&bytes, base, size).iter().map(|(at, rva)| format!("\n  +{at:#05x} -> +{rva:#x}")).collect();
    tracing::info!(
        owner = format_args!("{owner:#x}"),
        "pause exit: probe, 512 bytes from pause_menu's fields less 0x80 (its owner?), the offsets from it:{}\n  words that point into the image:{pointers}",
        hex(0, &bytes)
    );
}

// --------------------------------------------- the dumps and the search (3, 4)

/// The title's code (and tables) the analysis of 10/12 asked for: what it
/// is, the RVA and how many bytes. Read by [`probe_before_hooks`], which
/// `run.rs` calls before the hooks it places after it (exit_item's,
/// mousehook's, menu_jogo's and the engine's); [`install`] reads them again
/// and names the bytes that changed in between (hooks of ours: for
/// instance exit_item's call at +0x2356cc5, in the opening).
const DUMPS: [(&str, usize, usize); 9] = [
    ("the pause menu's opening, whole", 0x235_6a00, 0x500),
    ("the pause_menu setters' common body", 0x23a_d240, 0xe0),
    ("the pause_menu setters and their neighbours", 0x23a_d2c0, 0xe0),
    ("tab_register's body", TAB_REGISTER, 0x200),
    ("what calls the Settings bar's builder", 0x23a_5440, 0x150),
    ("the Account tab's check", 0x220_ee40, 0x40),
    ("what the Settings bar calls before its tabs", 0x38_ab60, 0x100),
    ("the tunables' lookup", 0x45_0900, 0x60),
    ("the tables of functions the destructor at +0x23ad3a0 writes", 0x662_5800, 0x140),
];

/// The dumps as [`probe_before_hooks`] read them (RVA and bytes).
static DUMPED: Mutex<Vec<(usize, Vec<u8>)>> = Mutex::new(Vec::new());

/// The runs of bytes that differ between `before` and `after` (at RVA
/// `rva`): their RVA and length.
fn changed_runs(rva: usize, before: &[u8], after: &[u8]) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, (a, b)) in before.iter().zip(after).enumerate() {
        if a == b {
            continue;
        }
        match runs.last_mut() {
            Some((at, n)) if *at + *n == rva + i => *n += 1,
            _ => runs.push((rva + i, 1)),
        }
    }
    runs
}

/// `mov r8d, 01C46AD2h`: `pause_menu`'s hash handed on (each setter of its
/// fields has one; the `add rcx, imm8` before it is the field).
const PAUSE_MENU_IMM: [u8; 6] = [0x41, 0xB8, 0xD2, 0x6A, 0xC4, 0x01];

/// The names the list's entries might be hashed from (the title's hash).
#[rustfmt::skip]
const LIST_NAMES: [(&str, u32); 13] = [
    ("Map", 0xac3d_4fad), ("map", 0x8646_b488), ("Game", 0x44e1_c886), ("game", 0xb427_dd3b),
    ("Store", 0x8046_ca73), ("store", 0x3ddb_bb72), ("Help", 0xe9f1_0eff), ("help", 0x74ae_cfec),
    ("PhotoStudio", 0x7c58_36f8), ("photo_studio", 0x4244_a53d), ("photostudio", 0x9df5_ec6c),
    ("Settings", 0x6296_35b3), ("settings", 0xa4fe_b6f7),
];

/// What the search found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    /// `call tab_register`.
    Call,
    /// `jmp tab_register` (a tail call).
    Jump,
    /// `mov r8d, <pause_menu>`.
    PauseMenu,
    /// One of the words looked for.
    Word(u32),
}

/// The most hits kept: of calls and of jumps each (the tab bars' builders
/// may be many; logged by RVA only), of `pause_menu`'s hash, of each word.
const MOST_BRANCH_HITS: usize = 512;
const MOST_HITS: usize = 48;
const MOST_WORD_HITS: usize = 16;

fn most(hit: Hit) -> usize {
    match hit {
        Hit::Call | Hit::Jump => MOST_BRANCH_HITS,
        Hit::PauseMenu => MOST_HITS,
        Hit::Word(_) => MOST_WORD_HITS,
    }
}

/// How many of each kind were found, kept or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Totals {
    calls: usize,
    jumps: usize,
    pause_menu: usize,
    words: usize,
}

/// The hits in `bytes` (at RVA `rva`), added to `hits` while there is room
/// for their kind; all counted in `totals`.
fn search(bytes: &[u8], rva: usize, words: &[u32], hits: &mut Vec<(Hit, usize)>, totals: &mut Totals) {
    let keep = |hits: &mut Vec<(Hit, usize)>, hit: Hit, at: usize| {
        if hits.iter().filter(|(h, _)| *h == hit).count() < most(hit) {
            hits.push((hit, at));
        }
    };
    for i in 0..bytes.len() {
        let at = rva + i;
        let byte = bytes[i];
        if (byte == 0xE8 || byte == 0xE9) && i + 5 <= bytes.len() && branch_target(at, &bytes[i..i + 5]) == Some(TAB_REGISTER) {
            let hit = if byte == 0xE8 {
                totals.calls += 1;
                Hit::Call
            } else {
                totals.jumps += 1;
                Hit::Jump
            };
            keep(&mut *hits, hit, at);
        }
        if byte == PAUSE_MENU_IMM[0] && bytes.get(i..i + 6) == Some(&PAUSE_MENU_IMM[..]) {
            totals.pause_menu += 1;
            keep(&mut *hits, Hit::PauseMenu, at);
        }
        if let Some(word) = bytes.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            && words.contains(&word)
        {
            totals.words += 1;
            keep(&mut *hits, Hit::Word(word), at);
        }
    }
}

/// The search of the whole image (its sections' readable parts), to the log.
fn search_image(base: usize) {
    let Some(headers) = copy_of(base, 0x1000) else {
        tracing::warn!("pause exit: probe, the image's headers are not readable: no search");
        return;
    };
    let sections = sections(&headers);
    let mut words: Vec<u32> = LIST_NAMES.iter().map(|(_, w)| *w).collect();
    words.extend(learned_keys());
    let mut hits = Vec::new();
    let mut totals = Totals::default();
    let started = std::time::Instant::now();
    for section in &sections {
        let mut section_hits = Vec::new();
        for (at, len) in readable_parts(base + section.rva, section.size) {
            // SAFETY: committed readable pages of the image, just asked.
            let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, len) };
            search(bytes, at - base, &words, &mut section_hits, &mut totals);
        }
        hits.extend(section_hits.into_iter().map(|(hit, rva)| (hit, rva, section.name.clone())));
    }
    // (Calls and jumps by RVA only, eight to a line: they may be hundreds.)
    let branches = |kind: Hit| -> String {
        let rvas: Vec<String> = hits.iter().filter(|(h, _, _)| *h == kind).map(|(_, rva, _)| format!("+{rva:#x}")).collect();
        rvas.chunks(8).map(|line| format!("\n  {}", line.join(" "))).collect()
    };
    let (calls, jumps) = (branches(Hit::Call), branches(Hit::Jump));
    let name_of = |word: u32| LIST_NAMES.iter().find(|(_, w)| *w == word).map_or("a learned key", |(n, _)| *n);
    let mut lines = String::new();
    for (hit, rva, section) in hits.iter().filter(|(h, _, _)| !matches!(h, Hit::Call | Hit::Jump)) {
        let what = match hit {
            Hit::PauseMenu => "mov r8d, pause_menu".to_owned(),
            Hit::Word(w) => format!("{w:#010x} ({})", name_of(*w)),
            Hit::Call | Hit::Jump => continue,
        };
        let from = rva.saturating_sub(16);
        let around = copy_of(base + from, 32).map(|b| hex(from, &b)).unwrap_or_default();
        lines.push_str(&format!("\n {section} +{rva:#x}: {what}{around}"));
    }
    let listed = format!("{:?}", sections.iter().map(|s| format!("{} +{:#x} {:#x}", s.name, s.rva, s.size)).collect::<Vec<_>>());
    tracing::info!(
        sections = %listed,
        calls_found = totals.calls,
        jumps_found = totals.jumps,
        pause_menu_found = totals.pause_menu,
        words_found = totals.words,
        kept_each = format_args!("calls/jumps {MOST_BRANCH_HITS}, pause_menu {MOST_HITS}, each word {MOST_WORD_HITS}"),
        ms = started.elapsed().as_millis() as u64,
        "pause exit: probe, the image searched (*_found: all found, more than listed if over kept_each; calls and jumps to tab_register: the tab bars' builders; each use of pause_menu's hash; the list's names hashed: in data, a table; in code, a builder)\n calls of tab_register:{calls}\n jumps to tab_register:{jumps}\n the rest:{lines}"
    );
}

/// The dumps and the search ([`DUMPS`], `LARP_EXIT_ITEM_PROBE=1`), before
/// the hooks `run.rs` places after this call: the bytes as the title has
/// them (but for hooks placed before it, none of them in these places so
/// far). Nothing without the probe or with `LARP_PAUSE_SAIR=0`.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn probe_before_hooks(base: usize) {
    if mode() == Mode::Off || !probe_asked() {
        return;
    }
    // SAFETY: the caller's mapped image.
    let size = unsafe { image_size(base) };
    BASE.store(base, Ordering::Relaxed);
    SIZE.store(size, Ordering::Relaxed);
    learn_given();
    let mut dumped = DUMPED.lock().unwrap_or_else(|e| e.into_inner());
    for (what, rva, n) in DUMPS {
        match rva.checked_add(n).is_some_and(|end| end <= size).then(|| copy_of(base + rva, n)).flatten() {
            Some(bytes) => {
                tracing::info!("pause exit: probe, {what} (read before the hooks of exit_item, mousehook, menu_jogo and the engine):{}", hex(rva, &bytes));
                dumped.push((rva, bytes));
            }
            None => tracing::warn!("pause exit: probe, {what}: not readable in the image"),
        }
    }
    drop(dumped);
    search_image(base);
}

/// At [`install`]: the dumped places read again, the bytes changed since
/// [`probe_before_hooks`] (by hooks of ours placed in between) named.
fn dumps_compared(read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) {
    let dumped = DUMPED.lock().unwrap_or_else(|e| e.into_inner());
    for (rva, before) in dumped.iter() {
        let Some(after) = read(*rva, before.len()) else { continue };
        let runs = changed_runs(*rva, before, &after);
        if runs.is_empty() {
            continue;
        }
        let what = DUMPS.iter().find(|(_, r, _)| r == rva).map_or("?", |(w, _, _)| *w);
        let listed: String = runs
            .iter()
            .map(|(at, n)| {
                let off = at - rva;
                format!("\n  +{at:#x} ({n} bytes): {:02x?} -> {:02x?}", &before[off..off + n], &after[off..off + n])
            })
            .collect();
        tracing::info!("pause exit: probe, {what}: changed by hooks of ours since it was dumped (the dump has the title's bytes):{listed}");
    }
}

// ------------------------------------------------------------------ install

/// Watches (and, by `LARP_PAUSE_SAIR`, changes) the pause menu's list; see
/// the module. Changes nothing of the title's unless the places it hooks
/// are build 1.0.2.1's.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    let mode = mode();
    if mode == Mode::Off {
        tracing::info!("pause exit: off (LARP_PAUSE_SAIR=0)");
        return;
    }
    // SAFETY: the caller's mapped image.
    let size = unsafe { image_size(base) };
    BASE.store(base, Ordering::Relaxed);
    SIZE.store(size, Ordering::Relaxed);
    let read = |rva: usize, n: usize| rva.checked_add(n).is_some_and(|end| end <= size).then(|| copy_of(base + rva, n)).flatten();
    learn_given();
    TEXTS_WATCHED.store(true, Ordering::Relaxed);
    if probe_asked() {
        if DUMPED.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            // (`probe_before_hooks` was not called: read now, after the
            // hooks of exit_item, mousehook and menu_jogo, and said so.)
            for (what, rva, n) in DUMPS {
                match read(rva, n) {
                    Some(bytes) => tracing::info!(
                        "pause exit: probe, {what} (read AFTER the hooks of exit_item, mousehook and menu_jogo: may hold theirs, e.g. +0x2356cc5):{}",
                        hex(rva, &bytes)
                    ),
                    None => tracing::warn!("pause exit: probe, {what}: not readable in the image"),
                }
            }
            search_image(base);
        } else {
            dumps_compared(&read);
        }
    }
    if let Some((site, found)) = differing(&read) {
        tracing::warn!(
            at = format_args!("+{:#x}", site.rva),
            found = format_args!("{found:02x?}"),
            expected = format_args!("{:02x?}", site.bytes),
            ?mode,
            "pause exit: {} differs (another build?): tab_register is left alone (texts and the store are still watched)",
            site.what
        );
        return;
    }
    if mode == Mode::List && builder_ret().is_none() {
        tracing::warn!(
            "pause exit: LARP_PAUSE_SAIR=lista without LARP_PAUSE_SAIR_RET (the list builder's return, named by the analysis of a probe run): as probe, nothing is added"
        );
    }
    if mode == Mode::List && select_event().is_none() {
        tracing::warn!("pause exit: no LARP_PAUSE_SAIR_EVENTO (a selection's event word): no script event is taken for a choice, they are only logged");
    }
    if mode == Mode::List && let Some(ret) = builder_ret() {
        tracing::info!(ret = format_args!("+{ret:#x}"), "pause exit: lista adds only where tab_register returns here, and only if the instruction there leaves rax alone");
        match callhook::after_stub(tab_returned) {
            Ok(stub) => AFTER.store(stub, Ordering::Relaxed),
            Err(e) => tracing::warn!(error = %e, "pause exit: no stub for the returns: nothing is added (as probe)"),
        }
    }
    // SAFETY: the caller's promise; three pushes (six bytes, whole
    // instructions that name no address) at a function's entry, compared
    // above and again by `hook_entry`.
    match unsafe { callhook::hook_entry(base + TAB_REGISTER, &TAB_REGISTER_BYTES[..TAB_REGISTER_MOVED], tab_entered) } {
        Ok(()) => tracing::info!(
            ?mode,
            adds = AFTER.load(Ordering::Relaxed) != 0,
            exit_events = !std::env::var("LARP_EXIT_ITEM").is_ok_and(|v| v.trim() == "0"),
            "pause exit: tab_register watched (LARP_PAUSE_SAIR: probe only logs, lista adds \"Sair do jogo\" after Configurações only at the builder LARP_PAUSE_SAIR_RET names, loja ends the title on Loja chosen at two openings, 0 off)"
        ),
        Err(e) => {
            AFTER.store(0, Ordering::Relaxed);
            tracing::warn!(error = %e, "pause exit: tab_register not hooked: nothing is added (texts and the store are still watched)");
        }
    }
}

// ------------------------------------------- the list's widgets (probe 5, 12/12)

// What the reading of 12/12/2026 found (the image, build 1.0.2.1): the
// list's six names are texts whose keys (Mapa 0x8860e613 ... Configurações
// 0x2226fb22) are nowhere in the executable, and no list of them goes
// through `tab_register` (the run of 10/12: only the Settings bar's eight
// calls). The list is made from the title's data (its archives, RPF9), each
// name a text object (`UIText`: its key at +0x198, the table it hands the
// lookup at +0x1a0), and `pause_menu`'s fourteen flags (+0x23ad2d0 ..
// +0x23ad390) say which entries and pages show (its +0xc is the exit item
// of the Jogo page, `crate::exit_item`). An entry of ours under
// Configurações is then a copy of an entry the list holds, made where the
// list keeps its entries: that place is what this probe finds, read only.
//
// `LARP_PAUSE_SAIR_ARVORE=1` (off unless given; with `LARP_PAUSE_SAIR` not
// 0): at the first two openings of the pause menu, once the six names were
// asked for, the log gets each name's text object (its address and table
// of functions); the 0x240 bytes of Configurações's; the objects and blocks
// reachable from each name by the pointers in their first 0x200 bytes,
// three steps deep, and those reached from three names or more (the
// list's widget, its array of entries: by the steps from Configurações);
// and the words near the six objects that point at them (the list's array
// of entries, should no pointer lead up). Nothing is written, every read is
// of committed readable pages asked first.

/// `LARP_PAUSE_SAIR_ARVORE=1` (probe 5) or `2` (probes 5 and 6).
fn tree_asked() -> bool {
    tree_level() >= 1
}

/// What `LARP_PAUSE_SAIR_ARVORE` asks for: 0 nothing, 1 probe 5, 2 probes 5
/// and 6.
fn tree_level() -> u8 {
    static LEVEL: OnceLock<u8> = OnceLock::new();
    *LEVEL.get_or_init(|| match std::env::var("LARP_PAUSE_SAIR_ARVORE").ok().as_deref().map(str::trim) {
        Some("1") => 1,
        Some("2") => 2,
        _ => 0,
    })
}

/// A text object hands the lookup its table at this offset, and keeps its
/// key at this one (`UIText::GetLocalizedText`, +0xb85690: `mov edx,
/// [rcx+198h]; ... add rcx, 1a0h`; compared by `menu_jogo::text`).
const TEXT_TABLE: usize = 0x1a0;
const TEXT_KEY: usize = 0x198;
/// The most dumps (openings).
const TREES_MOST: u32 = 2;
/// How deep, how many bytes of each, how many pointers of each and how
/// many places in all from one name the walk goes.
const TREE_DEPTH: u8 = 3;
const TREE_WINDOW: usize = 0x200;
const TREE_CHILDREN: usize = 32;
const TREE_NODES: usize = 1500;
/// How far around the six objects the words that point at them are looked
/// for.
const TREE_AROUND: usize = 0x20_0000;

/// The names' text objects seen at an opening (0: none), and at which.
static ENTRY_AT: [AtomicUsize; 6] = [const { AtomicUsize::new(0) }; 6];
static ENTRY_OPENING: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
static TREES: AtomicU32 = AtomicU32::new(0);
static TREE_LAST: AtomicU64 = AtomicU64::new(0);

/// The text object of the list's name `which` handed the lookup `table`
/// for `key` (from [`text_seen`]): kept, and when Configurações's comes
/// with the five others of the same opening, the dump.
fn tree_seen(which: usize, table: usize, key: u32) {
    if !tree_asked() || which >= 6 {
        return;
    }
    let object = table.wrapping_sub(TEXT_TABLE);
    // (Only a text object whose key is the one asked for: the same name has
    // other askers, a page's title for one.)
    let keyed = pointer_ok(object as u64) && copy_of(object + TEXT_KEY, 4).is_some_and(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")) == key);
    if !keyed {
        return;
    }
    let opening = OPENINGS.load(Ordering::Relaxed);
    ENTRY_AT[which].store(object, Ordering::Relaxed);
    ENTRY_OPENING[which].store(opening, Ordering::Relaxed);
    if which != SETTINGS || opening == 0 || ENTRY_OPENING.iter().any(|o| o.load(Ordering::Relaxed) != opening) {
        return;
    }
    if TREE_LAST.swap(opening, Ordering::Relaxed) == opening || TREES.fetch_add(1, Ordering::Relaxed) >= TREES_MOST {
        return;
    }
    let objects: [usize; 6] = std::array::from_fn(|i| ENTRY_AT[i].load(Ordering::Relaxed));
    tree_dump(opening, &objects);
}

/// The readable regions met, by page: the end of the region and whether it
/// can be read (asked once each).
struct Regions(std::collections::HashMap<usize, (usize, bool)>);

impl Regions {
    fn new() -> Regions {
        Regions(std::collections::HashMap::new())
    }

    /// How many bytes from `at` can be read, up to `len` (0: none).
    fn readable(&mut self, at: usize, len: usize) -> usize {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQuery};
        let mut here = at;
        let end = at.saturating_add(len);
        while here < end {
            let page = here >> 12;
            let (region_end, ok) = match self.0.get(&page) {
                Some(found) => *found,
                None => {
                    // SAFETY: plain data filled in by the query.
                    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
                    // SAFETY: a valid out pointer of the right size.
                    let found = if unsafe { VirtualQuery(here as *const _, &mut info, std::mem::size_of_val(&info)) } == 0 {
                        (here.saturating_add(1), false)
                    } else {
                        ((info.BaseAddress as usize).saturating_add(info.RegionSize), info.State == MEM_COMMIT && readable_protect(info.Protect))
                    };
                    self.0.insert(page, found);
                    found
                }
            };
            if !ok || region_end <= here {
                break;
            }
            here = region_end;
        }
        here.min(end) - at
    }

    /// The word at `at`, if it can be read.
    fn word(&mut self, at: usize) -> Option<u64> {
        // SAFETY: committed readable pages, just asked.
        (self.readable(at, 8) == 8).then(|| unsafe { (at as *const u64).read_unaligned() })
    }
}

/// What the walk knows of a place: from which names it was reached (a bit
/// each), in how many steps, and from where (the place and the offset of
/// the pointer there).
#[derive(Clone, Copy, Default)]
struct Reached {
    from: u8,
    depth: [u8; 6],
    via: [(usize, u16); 6],
}

/// Whether `value` is a place the walk goes to: a pointer outside the image
/// to a readable word that is a pointer into the image (an object's table
/// of functions) or a pointer to a readable word (an array, a link).
fn walkable(regions: &mut Regions, value: u64, base: usize, size: usize) -> bool {
    if !pointer_ok(value) || rva_in(value as usize, base, size).is_some() {
        return false;
    }
    match regions.word(value as usize) {
        Some(first) => rva_in(first as usize, base, size).is_some() || (pointer_ok(first) && regions.readable(first as usize, 8) == 8),
        None => false,
    }
}

fn rva_in(addr: usize, base: usize, size: usize) -> Option<usize> {
    (base != 0 && addr >= base && addr - base < size).then(|| addr - base)
}

/// The walk from the six text objects (see the section's head).
fn walk(objects: &[usize; 6], base: usize, size: usize, regions: &mut Regions) -> std::collections::HashMap<usize, Reached> {
    let mut places: std::collections::HashMap<usize, Reached> = std::collections::HashMap::new();
    for (i, &start) in objects.iter().enumerate() {
        let mut queue = std::collections::VecDeque::from([(start, 0u8)]);
        let mut seen = std::collections::HashSet::from([start]);
        let entry = places.entry(start).or_default();
        entry.from |= 1 << i;
        while let Some((at, depth)) = queue.pop_front() {
            if depth >= TREE_DEPTH || seen.len() >= TREE_NODES {
                continue;
            }
            let n = regions.readable(at, TREE_WINDOW) & !7;
            let mut children = 0;
            for off in (0..n).step_by(8) {
                if children >= TREE_CHILDREN || seen.len() >= TREE_NODES {
                    break;
                }
                // SAFETY: readable, just asked.
                let value = unsafe { ((at + off) as *const u64).read_unaligned() };
                if value as usize == at || !walkable(regions, value, base, size) {
                    continue;
                }
                children += 1;
                let to = value as usize;
                if seen.insert(to) {
                    let place = places.entry(to).or_default();
                    if place.from & (1 << i) == 0 {
                        place.from |= 1 << i;
                        place.depth[i] = depth + 1;
                        place.via[i] = (at, off as u16);
                    }
                    queue.push_back((to, depth + 1));
                }
            }
        }
    }
    places
}

/// The steps from name `i`'s object to `to`, as `+offset` hops (the walk's
/// first way there).
fn path(places: &std::collections::HashMap<usize, Reached>, i: usize, to: usize) -> String {
    let mut hops = Vec::new();
    let mut here = to;
    while let Some(place) = places.get(&here) {
        if place.from & (1 << i) == 0 || place.depth[i] == 0 || hops.len() > usize::from(TREE_DEPTH) {
            break;
        }
        let (from, off) = place.via[i];
        hops.push(format!("[+{off:#x}]"));
        here = from;
    }
    hops.reverse();
    hops.concat()
}

/// What a place is, for the log: an object (its table of functions' RVA)
/// or a block.
fn kind_of(regions: &mut Regions, at: usize, base: usize, size: usize) -> String {
    match regions.word(at) {
        Some(first) => match rva_in(first as usize, base, size) {
            Some(rva) => format!("object, table +{rva:#x}"),
            None => format!("block, first word {first:#x}"),
        },
        None => "not readable".to_owned(),
    }
}

/// The words within [`TREE_AROUND`] of the six objects that hold one of
/// their addresses: (where, which name).
fn pointing_at(objects: &[usize; 6], regions: &mut Regions) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = objects.iter().map(|&o| (o.saturating_sub(TREE_AROUND) & !0xfff, o.saturating_add(TREE_AROUND))).collect();
    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (from, to) in spans {
        match merged.last_mut() {
            Some((_, end)) if from <= *end => *end = (*end).max(to),
            _ => merged.push((from, to)),
        }
    }
    let mut hits = Vec::new();
    for (from, to) in merged {
        let mut here = from;
        while here < to && hits.len() < 64 {
            let n = regions.readable(here, to - here) & !7;
            if n == 0 {
                here = (here | 0xfff) + 1;
                continue;
            }
            // SAFETY: readable, just asked.
            let words = unsafe { std::slice::from_raw_parts(here as *const u64, n / 8) };
            for (k, &w) in words.iter().enumerate() {
                if let Some(which) = objects.iter().position(|&o| o as u64 == w) {
                    hits.push((here + 8 * k, which));
                    if hits.len() >= 64 {
                        break;
                    }
                }
            }
            here += n;
        }
    }
    hits
}

/// The dump of one opening (see the section's head).
fn tree_dump(opening: u64, objects: &[usize; 6]) {
    let (base, size) = (BASE.load(Ordering::Relaxed), SIZE.load(Ordering::Relaxed));
    let started = std::time::Instant::now();
    let mut regions = Regions::new();
    // (The words that point at the six first, before anything of ours holds
    // their addresses: the walk's places and sets and the copy below are
    // allocations that may lie near them, and dropped they still hold them,
    // so read later they could fill the 64 hits ahead of the list's own.)
    let hits = pointing_at(objects, &mut regions);
    let names: String = objects
        .iter()
        .enumerate()
        .map(|(i, &o)| format!("\n  {}: {o:#x} ({})", WHICH[i], kind_of(&mut regions, o, base, size)))
        .collect();
    tracing::info!(opening, "pause exit: tree, the list's text objects (UIText: key +0x198, table +0x1a0):{names}");
    if let Some(bytes) = copy_of(objects[SETTINGS], 0x240) {
        let pointers: String = image_pointers(&bytes, base, size).iter().map(|(at, rva)| format!("\n  +{at:#05x} -> +{rva:#x}")).collect();
        tracing::info!(opening, "pause exit: tree, Configurações's text object, 0x240 bytes:{}\n  words that point into the image:{pointers}", hex(0, &bytes));
    }
    let places = walk(objects, base, size, &mut regions);
    let mut common: Vec<(&usize, &Reached)> = places.iter().filter(|(_, r)| r.from.count_ones() >= 3).collect();
    common.sort_by_key(|(at, r)| (std::cmp::Reverse(r.from.count_ones()), (0..6).filter(|i| r.from & (1 << i) != 0).map(|i| u32::from(r.depth[i])).sum::<u32>(), **at));
    let lines: String = common
        .iter()
        .take(12)
        .map(|&(&at, r)| {
            let from: Vec<&str> = (0..6).filter(|i| r.from & (1 << i) != 0).map(|i| WHICH[i]).collect();
            let depths: Vec<u8> = (0..6).map(|i| if r.from & (1 << i) != 0 { r.depth[i] } else { 0 }).collect();
            let way = if r.from & (1 << SETTINGS) != 0 { path(&places, SETTINGS, at) } else { "-".to_owned() };
            format!("\n  {at:#x} ({}): from {from:?}, steps {depths:?}, from Configurações {way}", kind_of(&mut regions, at, base, size))
        })
        .collect();
    tracing::info!(
        opening,
        places = places.len(),
        common = common.len(),
        "pause exit: tree, places reached from three names or more (the list's widget or its array of entries; steps: from each name, 0 not reached; the way from Configurações's object, pointer by pointer):{lines}"
    );
    if tree_level() >= 2 {
        runs_dump(opening, &hits, &mut regions);
    }
    let lines: String = hits.iter().map(|(at, which)| format!("\n  {at:#x} -> {}", WHICH[*which])).collect();
    tracing::info!(
        opening,
        hits = hits.len(),
        ms = started.elapsed().as_millis() as u64,
        "pause exit: tree, words near the objects that point at them (several close together: the list's array of entries):{lines}"
    );
}

// ------------------------------------------- the list's data (probe 6, 13/12)

// The run of 13/12/2026 (probe 5, `integ\medir-menujogo\logs\P1.log`): the
// six names' text objects are pointed at by words 0x58 apart, in the list's
// order (Mapa at 0x1385760e8 ... Configurações at 0x1385762a0): the list's
// entries, made by then (the widgets). An entry of ours made by the title is
// to be asked for where the list is still data: the six text keys (Mapa
// 0x8860e613, Jogo 0xa08abcf1, Loja 0x487e79d9, Ajuda 0x0d50921b, Estúdio
// de fotos 0x343aa933, Configurações 0x2226fb22) close together in the
// title's memory, as the title's data read from its archives keeps them.
//
// `LARP_PAUSE_SAIR_ARVORE=2`: probe 5, and at the first two openings of the
// pause menu (before the list asks for its texts) every committed readable
// page of the process that is not the image and not write-combined or
// uncached is searched for Configurações's key, and each place with four of
// the six keys or more within 0x800 bytes is dumped (0x100 before the first
// to 0x100 after the last), with the words in the dump that point into the
// image; and, at the dump of probe 5, each run of four or more of the words
// that point at the names' objects, the same distance apart and in the
// list's order, is dumped with what is around it, and the words that point
// at its start (the array's owner) are looked for within 64 MB. Read only;
// the search stops after 4 s.

/// The six names' text keys, in the list's order (the run of 13/12/2026).
const LIST_KEYS: [u32; 6] = [0x8860_e613, 0xa08a_bcf1, 0x487e_79d9, 0x0d50_921b, 0x343a_a933, 0x2226_fb22];
/// How near the six keys are to be to one another, and how many of them.
const DATA_NEAR: usize = 0x800;
const DATA_KEYS_LEAST: usize = 4;
/// The most places dumped, the most bytes each, and how long the search may take.
const DATA_MOST: usize = 12;
const DATA_DUMP_MOST: usize = 0xC00;
const DATA_SECONDS: u64 = 4;

/// Of `words` (4-byte, from `at`), the keys of [`LIST_KEYS`] within
/// [`DATA_NEAR`] of index `i`: which of the six, and the least and the most
/// address among them.
fn keys_near(words: &[u32], at: usize, i: usize) -> (u8, usize, usize) {
    let from = i.saturating_sub(DATA_NEAR / 4);
    let to = (i + DATA_NEAR / 4).min(words.len());
    let (mut found, mut least, mut most) = (0u8, usize::MAX, 0usize);
    for (j, w) in words[from..to].iter().enumerate() {
        if let Some(k) = LIST_KEYS.iter().position(|key| key == w) {
            found |= 1 << k;
            let addr = at + 4 * (from + j);
            least = least.min(addr);
            most = most.max(addr);
        }
    }
    (found, least, most)
}

/// Probe 6, the data: see the section's head.
fn data_scan(opening: u64) {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_IMAGE, MEMORY_BASIC_INFORMATION, VirtualQuery};
    let (base, size) = (BASE.load(Ordering::Relaxed), SIZE.load(Ordering::Relaxed));
    let started = std::time::Instant::now();
    let (mut here, mut scanned, mut regions) = (0x1_0000usize, 0u64, 0u32);
    let mut places: Vec<(usize, usize, u8)> = Vec::new();
    let mut stopped = "";
    while here < 0x7FFF_FFFF_0000 {
        if started.elapsed().as_secs() >= DATA_SECONDS {
            stopped = "time";
            break;
        }
        // SAFETY: plain data filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        if unsafe { VirtualQuery(here as *const _, &mut info, std::mem::size_of_val(&info)) } == 0 {
            break;
        }
        let start = info.BaseAddress as usize;
        let end = start.saturating_add(info.RegionSize);
        let plain = info.Protect & (0x200 | 0x400) == 0;
        let ours = base != 0 && start < base + size && end > base;
        if info.State == MEM_COMMIT && info.Type != MEM_IMAGE && readable_protect(info.Protect) && plain && !ours && info.RegionSize <= (1 << 30) {
            regions += 1;
            scanned += info.RegionSize as u64;
            // SAFETY: a committed readable region, just asked, aligned to a page.
            let words = unsafe { std::slice::from_raw_parts(start as *const u32, info.RegionSize / 4) };
            let mut i = 0;
            while i < words.len() {
                if words[i] == LIST_KEYS[5] {
                    let (found, least, most) = keys_near(words, start, i);
                    if found.count_ones() as usize >= DATA_KEYS_LEAST && !places.iter().any(|(l, m, _)| least <= *m && most >= *l) {
                        places.push((least, most, found));
                        if places.len() >= DATA_MOST {
                            break;
                        }
                    }
                }
                i += 1;
            }
            if places.len() >= DATA_MOST {
                stopped = "most places";
                break;
            }
        }
        if end <= here {
            break;
        }
        here = end;
    }
    tracing::info!(
        opening,
        places = places.len(),
        regions,
        scanned_mb = scanned >> 20,
        ms = started.elapsed().as_millis() as u64,
        stopped,
        "pause exit: data, places in the title's memory with four of the list's six text keys or more close together (probe 6, LARP_PAUSE_SAIR_ARVORE=2)"
    );
    for (n, (least, most, found)) in places.iter().enumerate() {
        let from = least.saturating_sub(0x100) & !0xf;
        let len = (most + 0x100 - from).min(DATA_DUMP_MOST);
        let Some(bytes) = copy_of(from, len) else { continue };
        let names: Vec<&str> = (0..6).filter(|k| found & (1 << k) != 0).map(|k| WHICH[k]).collect();
        let keys: String = (0..6)
            .filter_map(|k| {
                bytes.chunks_exact(4).position(|w| u32::from_le_bytes(w.try_into().expect("4 bytes")) == LIST_KEYS[k]).map(|i| format!(" {}@+{:#x}", WHICH[k], 4 * i))
            })
            .collect();
        let pointers: String = image_pointers(&bytes, base, size).iter().take(48).map(|(at, rva)| format!("\n  +{at:#05x} -> +{rva:#x}")).collect();
        tracing::info!(
            opening,
            place = n,
            at = format_args!("{from:#x}"),
            names = ?names,
            "pause exit: data, a place of the list's keys (offsets from at:{keys}):{}\n  words that point into the image:{pointers}",
            hex(0, &bytes)
        );
    }
}

/// Probe 6, the widgets: the runs among `hits` (the words that point at the
/// names' objects) of four or more, the same distance apart and in the
/// list's order; each dumped with what is around it, and the words within
/// 64 MB that point at its start looked for (see the section's head).
fn runs_dump(opening: u64, hits: &[(usize, usize)], regions: &mut Regions) {
    let (base, size) = (BASE.load(Ordering::Relaxed), SIZE.load(Ordering::Relaxed));
    let mut sorted = hits.to_vec();
    sorted.sort_unstable();
    let mut runs: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut i = 0;
    while i + 1 < sorted.len() {
        let stride = sorted[i + 1].0.wrapping_sub(sorted[i].0);
        let mut j = i + 1;
        while j < sorted.len() && sorted[j].0.wrapping_sub(sorted[j - 1].0) == stride && sorted[j].1 == sorted[j - 1].1 + 1 && (0x10..=0x400).contains(&stride) {
            j += 1;
        }
        if j - i >= 4 {
            runs.push(sorted[i..j].to_vec());
            i = j;
        } else {
            i += 1;
        }
    }
    for run in runs.iter().take(4) {
        let first = run[0].0;
        let last = run[run.len() - 1].0;
        let stride = run[1].0 - first;
        let from = first.saturating_sub(stride + 0x80) & !0xf;
        let len = (last + 2 * stride + 0x80 - from).min(DATA_DUMP_MOST);
        let names: Vec<&str> = run.iter().map(|(_, w)| WHICH[*w]).collect();
        let dump = copy_of(from, len).map(|b| {
            let pointers: String = image_pointers(&b, base, size).iter().take(48).map(|(at, rva)| format!("\n  +{at:#05x} -> +{rva:#x}")).collect();
            format!("{}\n  words that point into the image:{pointers}", hex(0, &b))
        });
        // The words that hold an address from a stride before the first
        // name's word up to it (the array's start, whatever the word's place
        // in an entry), or just past the last entry (its end).
        let starts: Vec<usize> = (0..=stride / 8).map(|k| first - 8 * k).collect();
        let ends: Vec<usize> = (1..=stride / 8).map(|k| last + 8 * k).collect();
        let mut owners: Vec<String> = Vec::new();
        let window_from = first.saturating_sub(64 << 20) & !0xfff;
        let window_to = first.saturating_add(64 << 20);
        let mut here = window_from;
        while here < window_to && owners.len() < 24 {
            let n = regions.readable(here, (window_to - here).min(1 << 20)) & !7;
            if n == 0 {
                here = (here | 0xfff) + 1;
                continue;
            }
            // SAFETY: readable, just asked.
            let words = unsafe { std::slice::from_raw_parts(here as *const u64, n / 8) };
            for (k, &w) in words.iter().enumerate() {
                let w = w as usize;
                let at = here + 8 * k;
                if (at < from || at >= from + len) && (starts.contains(&w) || ends.contains(&w)) {
                    let around = copy_of(at.saturating_sub(0x20), 0x60).map(|b| hex(0, &b)).unwrap_or_default();
                    let what = if starts.contains(&w) { format!("start - {:#x}", first - w) } else { format!("end + {:#x}", w - last) };
                    owners.push(format!("\n  {at:#x} holds {w:#x} ({what}); from 0x20 before it:{around}"));
                    if owners.len() >= 24 {
                        break;
                    }
                }
            }
            here += n;
        }
        tracing::info!(
            opening,
            first = format_args!("{first:#x}"),
            stride = format_args!("{stride:#x}"),
            names = ?names,
            at = format_args!("{from:#x}"),
            "pause exit: tree, a run of the list's entries (probe 6): the bytes from at:{}\n  words within 64 MB that point at its start or just past its end:{}",
            dump.unwrap_or_else(|| " (not readable)".to_owned()),
            owners.concat()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_jogo::joaat;

    #[test]
    fn the_switch_is_probe_unless_asked_otherwise() {
        assert_eq!(Mode::of(None), Mode::Probe);
        assert_eq!(Mode::of(Some("")), Mode::Probe);
        assert_eq!(Mode::of(Some("probe")), Mode::Probe);
        assert_eq!(Mode::of(Some("anything")), Mode::Probe);
        assert_eq!(Mode::of(Some("0")), Mode::Off);
        assert_eq!(Mode::of(Some(" off ")), Mode::Off);
        assert_eq!(Mode::of(Some("lista")), Mode::List);
        assert_eq!(Mode::of(Some("LISTA")), Mode::List);
        assert_eq!(Mode::of(Some("1")), Mode::List);
        assert_eq!(Mode::of(Some("loja")), Mode::Store);
        assert_eq!(hex_key("0x0bbbbcb8"), Some(0x0bbb_bcb8));
        assert_eq!(hex_key(" C399A717 "), Some(0xc399_a717));
        assert_eq!(hex_key("0"), None);
        assert_eq!(hex_key("xyz"), None);
    }

    #[test]
    fn our_keys_are_the_hashes_of_names_of_ours() {
        assert_eq!(joaat(LABEL_NAME), LABEL_KEY);
        assert_eq!(joaat(TAB_KEY_NAME), TAB_KEY);
        assert!(LABEL_NAME.starts_with("favela_") && TAB_KEY_NAME.starts_with("favela_"));
        for (name, hash) in LIST_NAMES {
            assert_eq!(joaat(name), hash, "{name}");
        }
        // Not one of the Settings bar's keys, labels or categories (10/12).
        for theirs in [0x1b24_3adf, 0x8555_6c49, 0xbd09_c566, 0x8cb1_18f1, 0xe1fa_e40b, 0xb2a8_1841, 0xb866_13ff, 0x5926_d505, 0xc399_a717] {
            assert_ne!(theirs, TAB_KEY);
            assert_ne!(theirs, LABEL_KEY);
        }
    }

    #[test]
    fn the_settings_bar_s_calls_go_to_tab_register_and_return_inside_it() {
        assert_eq!(branch_target(SETTINGS_BAR_FIRST_CALL, &SETTINGS_BAR_FIRST_CALL_BYTES), Some(TAB_REGISTER));
        assert_eq!(branch_target(SETTINGS_BAR_LAST_CALL, &SETTINGS_BAR_TAIL), Some(TAB_REGISTER));
        // The eight returns read in the probe of 10/12.
        for ret in [0x23a_55fc, 0x23a_5624, 0x23a_5647, 0x23a_566a, 0x23a_568d, 0x23a_56b0, 0x23a_56d3, 0x23a_5703] {
            assert!(from_settings_bar(ret), "{ret:#x}");
        }
        assert!(!from_settings_bar(SETTINGS_BAR - 1));
        assert!(!from_settings_bar(TAB_REGISTER));
        assert!(!from_settings_bar(0x235_6cc7));
        // The hook moves whole instructions: three two-byte pushes.
        assert_eq!(TAB_REGISTER_BYTES[..TAB_REGISTER_MOVED], [0x41, 0x57, 0x41, 0x56, 0x41, 0x54]);
        // The same bytes the options menu's probe compares.
        let probe = crate::menu_jogo::probe_bytes("tab_register_prologue");
        assert_eq!(probe, Some(&TAB_REGISTER_BYTES[..]));
    }

    #[test]
    fn the_places_of_the_expected_build_are_taken_and_a_byte_off_is_named() {
        let image = |change: Option<(usize, usize)>| {
            move |rva: usize, n: usize| -> Option<Vec<u8>> {
                let site = SITES.iter().position(|s| s.rva == rva)?;
                let mut bytes = SITES[site].bytes.to_vec();
                if let Some((s, at)) = change
                    && s == site
                {
                    bytes[at] ^= 1;
                }
                bytes.get(..n).map(<[u8]>::to_vec)
            }
        };
        assert!(differing(&image(None)).is_none());
        for (site, at) in [(0, 0), (0, 13), (1, 8), (2, 1), (3, 12)] {
            let (named, found) = differing(&image(Some((site, at)))).expect("a byte off");
            assert_eq!(named.rva, SITES[site].rva);
            assert_eq!(found.map(|f| f.len()), Some(SITES[site].bytes.len()));
        }
        assert_eq!(differing(&|_, _| None).map(|(s, _)| s.rva), Some(TAB_REGISTER));
    }

    #[test]
    fn ours_is_added_only_at_the_named_builder_after_configuracoes_with_rax_free_and_in_lista() {
        let all = Seen { settings_bar: false, after_settings: true, builder: true, rax_free: true, stub: true };
        assert_eq!(then(Mode::List, all), Then::Add);
        assert_eq!(then(Mode::List, Seen { builder: false, ..all }), Then::WouldAdd, "not the builder LARP_PAUSE_SAIR_RET names");
        assert_eq!(then(Mode::List, Seen { rax_free: false, ..all }), Then::WouldAdd, "the caller goes on with rax");
        assert_eq!(then(Mode::List, Seen { stub: false, ..all }), Then::WouldAdd, "no stub (no LARP_PAUSE_SAIR_RET)");
        assert_eq!(then(Mode::Probe, all), Then::WouldAdd);
        assert_eq!(then(Mode::Store, all), Then::WouldAdd);
        for mode in [Mode::List, Mode::Probe, Mode::Store, Mode::Off] {
            assert_eq!(then(mode, Seen { settings_bar: true, ..all }), Then::Nothing, "the Settings bar's");
            assert_eq!(then(mode, Seen { after_settings: false, ..all }), Then::Nothing, "another entry");
        }
        assert_eq!(then(Mode::Off, all), Then::Nothing);
        assert_eq!(hex_rva("+0x23a5703"), Some(0x23a_5703));
        assert_eq!(hex_rva("23A5703"), Some(0x23a_5703));
        assert_eq!(hex_rva("0"), None);
        assert_eq!(hex_rva("x"), None);
    }

    #[test]
    fn rax_is_left_alone_by_what_the_settings_bar_goes_on_with_and_used_by_the_rest() {
        // What follows each of the Settings bar's eight calls (probe of 09/12).
        for bytes in [
            &[0x48, 0x8D, 0x54, 0x24, 0x4C][..], // lea rdx, [rsp+4Ch]
            &[0x48, 0x8D, 0x54, 0x24, 0x48],
            &[0xE8, 0x68, 0x97, 0xE6, 0xFF], // call (rax is the callee's)
            &[0x90, 0x48, 0x83, 0xC4, 0x58], // nop; add rsp, 58h
        ] {
            assert!(leaves_rax(bytes), "{bytes:02x?}");
        }
        for bytes in [
            &[0x48, 0x89, 0xF1][..],                    // mov rcx, rsi
            &[0x41, 0xB8, 0x0D, 0x3A, 0x68, 0x23],      // mov r8d, imm32
            &[0xBA, 0xFF, 0xFF, 0xFF, 0xFF],            // mov edx, imm32
            &[0xC7, 0x44, 0x24, 0x20, 0x0D, 0x3A, 0x68, 0x23], // mov dword [rsp+20h], imm32
            &[0xC7, 0x02, 0xDF, 0x3A, 0x24, 0x1B],      // mov dword [rdx], imm32
            &[0x89, 0x7C, 0x24, 0x20],                  // mov [rsp+20h], edi
            &[0x49, 0x8B, 0xC0],                        // mov rax, r8 (writes it)
            &[0x48, 0x8B, 0x0D, 0, 0, 0, 0],            // mov rcx, [rip+..]
            &[0x4C, 0x89, 0xC1],                        // mov rcx, r8
        ] {
            assert!(leaves_rax(bytes), "{bytes:02x?}");
        }
        for bytes in [
            &[0x48, 0x85, 0xC0][..],             // test rax, rax
            &[0x48, 0x89, 0xC1],                 // mov rcx, rax
            &[0x48, 0x8B, 0xC8],                 // mov rcx, rax
            &[0x4C, 0x8B, 0xC0],                 // mov r8, rax
            &[0x48, 0x8B, 0x08],                 // mov rcx, [rax]
            &[0x89, 0x58, 0x08],                 // mov [rax+8], ebx
            &[0x48, 0x89, 0x44, 0x24, 0x30],     // mov [rsp+30h], rax
            &[0xC7, 0x40, 0x10, 1, 0, 0, 0],     // mov dword [rax+10h], 1
            &[0x48, 0x8D, 0x0C, 0x01],           // lea rcx, [rcx+rax]
            &[0xC6, 0x40, 0x10, 0x01],           // mov byte [rax+10h], 1
            &[0x84, 0xC0],                       // test al, al
            &[0x90, 0x48, 0x89, 0xC1],           // nop; mov rcx, rax
            &[0xE8, 0x00],                       // cut short
            &[],
        ] {
            assert!(!leaves_rax(bytes), "{bytes:02x?}");
        }
    }

    #[test]
    fn the_key_of_configuracoes_is_learned_once_and_room_is_bounded() {
        let keys: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
        assert!(!known_in(&keys, 0x1234));
        assert!(learn_into(&keys, 0x1234));
        assert!(!learn_into(&keys, 0x1234), "known");
        assert!(known_in(&keys, 0x1234));
        assert!(!learn_into(&keys, 0), "0 is none");
        assert!(!known_in(&keys, 0));
        assert!(learn_into(&keys, 0x5678));
        assert!(!learn_into(&keys, 0x9abc), "full");
        assert!(!known_in(&keys, 0x9abc));
        // Room for the keys of many screens.
        assert!(MOST_LEARNED >= 16 && LEARNED.len() == MOST_LEARNED);
    }

    #[test]
    fn the_list_s_texts_are_told_exactly() {
        let of = |text: &std::ffi::CStr| {
            // SAFETY: a text ending in a zero.
            unsafe { label_of(text.as_ptr().cast()) }.map(|(which, _)| which)
        };
        assert_eq!(of(c"Configurações"), Some(SETTINGS));
        assert_eq!(of(c"SETTINGS"), Some(SETTINGS));
        assert_eq!(of(c"Mapa"), Some(0));
        assert_eq!(of(c"Estúdio de fotos"), Some(4));
        assert_eq!(of(c"Loja"), Some(2));
        assert_eq!(of(c"Configurações de vídeo"), None, "longer");
        assert_eq!(of(c"Configura"), None, "shorter");
        assert_eq!(of(c"Ma"), None);
        assert_eq!(of(c""), None);
        assert_eq!(of(c"Sair do jogo"), None);
        assert!(LABELS.iter().all(|(which, text)| *which < WHICH.len() && !text.is_empty()));
        assert_eq!(WHICH[SETTINGS], "Configurações");
    }

    #[test]
    fn a_second_choice_within_the_window_ends_and_one_too_soon_is_the_same() {
        let (armed, step) = press(None, Via::List, 10_000, 3);
        assert_eq!((armed, step), (Some(Armed { at: 10_000, via: Via::List, opening: 3 }), Press::Armed));
        assert_eq!(press(armed, Via::List, 10_000 + CONFIRM_GAP_MS - 1, 3), (armed, Press::TooSoon));
        assert_eq!(press(armed, Via::List, 10_000 + CONFIRM_GAP_MS, 3), (None, Press::Confirmed));
        assert_eq!(press(armed, Via::List, 10_000 + CONFIRM_WINDOW_MS, 4), (None, Press::Confirmed));
        let late = 10_001 + CONFIRM_WINDOW_MS;
        assert_eq!(press(armed, Via::List, late, 3), (Some(Armed { at: late, via: Via::List, opening: 3 }), Press::Armed), "too late");
        assert_eq!(press(armed, Via::List, 9_000, 3).1, Press::Armed, "a clock that went back");
        assert_eq!(press(armed, Via::Store, 12_000, 4).1, Press::Armed, "another way: a first");
        assert!(CONFIRM_GAP_MS < CONFIRM_WINDOW_MS && CONFIRM_WINDOW_MS < STORE_WINDOW_MS);
    }

    #[test]
    fn loja_counts_one_choice_per_opening_and_the_second_at_a_later_one() {
        let (armed, step) = press(None, Via::Store, 10_000, 5);
        assert_eq!(step, Press::Armed);
        // A retry, or a product page then a purchase page, for one choice.
        assert_eq!(press(armed, Via::Store, 10_200, 5), (armed, Press::SameOpening));
        assert_eq!(press(armed, Via::Store, 13_000, 5), (armed, Press::SameOpening), "later, but the same opening");
        assert_eq!(press(armed, Via::Store, 11_000, 0), (armed, Press::SameOpening), "opening unknown");
        assert_eq!(press(armed, Via::Store, 14_000, 6), (None, Press::Confirmed));
        assert_eq!(press(armed, Via::Store, 10_000 + STORE_WINDOW_MS + 1, 6).1, Press::Armed, "too late");
        // Only the pause menu's own component counts, and only pages.
        assert!(store_is_choice(Mode::Store, true, Some(true)));
        assert!(!store_is_choice(Mode::Store, true, Some(false)), "the in-game shop, another pause");
        assert!(!store_is_choice(Mode::Store, true, None), "unknown");
        assert!(!store_is_choice(Mode::Store, false, Some(true)), "not a page");
        assert!(!store_is_choice(Mode::List, true, Some(true)));
        assert!(!store_is_choice(Mode::Probe, true, Some(true)));
    }

    #[test]
    fn a_script_event_is_a_choice_only_with_the_named_selection_and_the_pause_menu_shown() {
        const SELECT: u32 = 0x1234_5678;
        let ours = [SELECT, TAB_KEY, 0, 0];
        assert!(event_is_choice(&ours, Some(SELECT), Some(true)));
        assert!(event_is_choice(&[0, LABEL_KEY, SELECT, 9], Some(SELECT), Some(true)));
        assert!(!event_is_choice(&ours, None, Some(true)), "no selection named: never");
        assert!(!event_is_choice(&[0x0bad_cafe, TAB_KEY, 0, 0], Some(SELECT), Some(true)), "focus or another event");
        assert!(!event_is_choice(&[SELECT, 0, 0, 0], Some(SELECT), Some(true)), "not ours");
        assert!(!event_is_choice(&ours, Some(SELECT), Some(false)), "the pause menu not shown");
        assert!(!event_is_choice(&ours, Some(SELECT), None));
        assert!(!event_is_choice(&[TAB_KEY, 0, 0, 0], Some(TAB_KEY), Some(true)), "our key is no selection");
    }

    #[test]
    fn the_notice_says_the_window_as_it_is_in_both_languages() {
        for via in [Via::List, Via::Store] {
            let window = format!("{} s", window(via) / 1000);
            let lines = asking(via);
            assert!(lines.iter().all(|l| !l.is_empty() && !l.starts_with("pause_exit.")), "{lines:?}");
            assert!(lines[1].contains(&window), "{}", lines[1]);
        }
        for (key, pt) in [("pause_exit.again_list", "em até 5 s"), ("pause_exit.again_store", "em até 15 s"), ("pause_exit.label", "Sair do jogo")] {
            let file = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../locales/pt-BR.json")).expect("pt-BR");
            let line = file.lines().find(|l| l.trim_start().starts_with(&format!("\"{key}\""))).expect(key);
            assert!(line.contains(pt), "{line}");
        }
    }

    #[test]
    fn the_search_finds_calls_the_hash_and_words_and_is_bounded() {
        const AT: usize = 0x23a_0000;
        let mut bytes = vec![0u8; 0x100];
        // A call of tab_register at +0x10, a jump at +0x20.
        for (off, op) in [(0x10usize, 0xE8u8), (0x20, 0xE9)] {
            let rel = (TAB_REGISTER as i64 - (AT + off + 5) as i64) as i32;
            bytes[off] = op;
            bytes[off + 1..off + 5].copy_from_slice(&rel.to_le_bytes());
        }
        // A call elsewhere.
        bytes[0x30] = 0xE8;
        bytes[0x40..0x46].copy_from_slice(&PAUSE_MENU_IMM);
        bytes[0x51..0x55].copy_from_slice(&0x6296_35b3u32.to_le_bytes());
        let mut hits = Vec::new();
        let mut totals = Totals::default();
        search(&bytes, AT, &[0x6296_35b3], &mut hits, &mut totals);
        assert_eq!(hits, [(Hit::Call, AT + 0x10), (Hit::Jump, AT + 0x20), (Hit::PauseMenu, AT + 0x40), (Hit::Word(0x6296_35b3), AT + 0x51)]);
        assert_eq!(totals, Totals { calls: 1, jumps: 1, pause_menu: 1, words: 1 });
        // Bounded: a word that is everywhere, counted all the same.
        let mut hits = Vec::new();
        let mut totals = Totals::default();
        search(&[0u8; 0x1000], 0, &[0], &mut hits, &mut totals);
        assert_eq!(hits.len(), MOST_WORD_HITS);
        assert_eq!(totals.words, 0x1000 - 3);
        // Calls and jumps have room each: 600 calls, 3 jumps after them.
        let mut many = vec![0u8; 5 * 603];
        for k in 0..603 {
            let off = 5 * k;
            let rel = (TAB_REGISTER as i64 - (AT + off + 5) as i64) as i32;
            many[off] = if k < 600 { 0xE8 } else { 0xE9 };
            many[off + 1..off + 5].copy_from_slice(&rel.to_le_bytes());
        }
        let mut hits = Vec::new();
        let mut totals = Totals::default();
        search(&many, AT, &[], &mut hits, &mut totals);
        assert_eq!(hits.iter().filter(|(h, _)| *h == Hit::Call).count(), MOST_BRANCH_HITS);
        assert_eq!(hits.iter().filter(|(h, _)| *h == Hit::Jump).count(), 3, "jumps kept past the calls' bound");
        assert_eq!((totals.calls, totals.jumps), (600, 3));
        // Cut at the end: no read past it.
        let mut hits = Vec::new();
        search(&bytes[..0x12], AT, &[], &mut hits, &mut Totals::default());
        assert!(hits.is_empty());
    }

    #[test]
    fn the_sections_are_read_from_the_headers() {
        let mut h = vec![0u8; 0x400];
        h[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        h[0x80..0x84].copy_from_slice(b"PE\0\0");
        h[0x86..0x88].copy_from_slice(&2u16.to_le_bytes());
        h[0x94..0x96].copy_from_slice(&0xF0u16.to_le_bytes());
        let table = 0x80 + 0x18 + 0xF0;
        for (i, (name, rva, size)) in [(b".text\0\0\0", 0x1000u32, 0x500u32), (b".rdata\0\0", 0x2000, 0x80)].into_iter().enumerate() {
            let at = table + 40 * i;
            h[at..at + 8].copy_from_slice(name);
            h[at + 8..at + 12].copy_from_slice(&size.to_le_bytes());
            h[at + 12..at + 16].copy_from_slice(&rva.to_le_bytes());
        }
        assert_eq!(
            sections(&h),
            [Section { name: ".text".into(), rva: 0x1000, size: 0x500 }, Section { name: ".rdata".into(), rva: 0x2000, size: 0x80 }]
        );
        h[0x80] = b'X';
        assert!(sections(&h).is_empty(), "no PE signature");
        assert!(sections(&h[..0x10]).is_empty());
    }

    #[test]
    fn readable_pages_and_pointers_into_the_image() {
        assert!(readable_protect(0x02) && readable_protect(0x04) && readable_protect(0x20) && readable_protect(0x40));
        assert!(!readable_protect(0x01), "no access");
        assert!(!readable_protect(0x10), "execute only");
        assert!(!readable_protect(0x104), "guard");
        assert!(!readable_protect(0));
        let ours = [7u8; 64];
        assert!(readable(ours.as_ptr() as usize, ours.len()));
        assert_eq!(copy_of(ours.as_ptr() as usize, 64).as_deref(), Some(&ours[..]));
        assert!(!readable(0x10, 8), "the first page is never mapped");
        let mut bytes = vec![0u8; 32];
        bytes[8..16].copy_from_slice(&0x1_4000_1234u64.to_le_bytes());
        bytes[24..32].copy_from_slice(&0x2_0000_0000u64.to_le_bytes());
        assert_eq!(image_pointers(&bytes, 0x1_4000_0000, 0x10_0000), [(8, 0x1234)]);
        assert!(!pointer_ok(0) && !pointer_ok(0x1_4000_0001) && pointer_ok(0x1_4000_0000));
    }

    #[test]
    fn the_dumps_lie_where_the_analysis_asked() {
        assert!(DUMPS.iter().any(|(_, rva, n)| *rva == TAB_REGISTER && *n == 0x200));
        assert!(DUMPS.iter().any(|(_, rva, n)| *rva <= 0x235_6c1f && rva + n >= 0x235_6d00), "the opening, whole");
        assert!(DUMPS.iter().all(|(_, _, n)| *n > 0 && *n <= 0x500));
    }

    #[test]
    fn the_bytes_our_hooks_changed_are_named_in_runs() {
        let before = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let after = [1u8, 9, 9, 4, 5, 9, 7, 8];
        assert_eq!(changed_runs(0x100, &before, &after), [(0x101, 2), (0x105, 1)]);
        assert!(changed_runs(0x100, &before, &before).is_empty());
    }

    #[test]
    fn the_tree_finds_the_list_above_its_entries_and_the_words_that_point_at_them() {
        // A fake "image" (its words are tables of functions) and a heap block
        // holding a list object and six entries that point up at it.
        static IMAGE: [u64; 16] = [0; 16];
        let (base, size) = (IMAGE.as_ptr() as usize, std::mem::size_of_val(&IMAGE));
        let table = (base + 8) as u64;
        let mut heap = vec![0u64; 4096].into_boxed_slice();
        let at = |heap: &[u64], i: usize| heap.as_ptr() as usize + 8 * i;
        let list = 64;
        let entries: [usize; 6] = std::array::from_fn(|k| 256 + 64 * k);
        heap[list] = table;
        for (k, &e) in entries.iter().enumerate() {
            heap[list + 1 + k] = at(&heap, e) as u64;
            heap[e] = table;
            heap[e + 1] = at(&heap, list) as u64;
        }
        let objects: [usize; 6] = std::array::from_fn(|k| at(&heap, entries[k]));
        let mut regions = Regions::new();
        assert_eq!(regions.readable(objects[0], 16), 16);
        assert_eq!(regions.readable(0x10, 8), 0);
        assert_eq!(regions.word(objects[0]), Some(table));
        assert!(walkable(&mut regions, objects[0] as u64, base, size));
        assert!(!walkable(&mut regions, table, base, size), "the image is not walked into");
        assert!(!walkable(&mut regions, 0x10, base, size));
        // (Before the walk, as `tree_dump` does: the walk's maps hold the
        // objects' addresses and could take the hits' room.)
        let hits = pointing_at(&objects, &mut regions);
        for k in 0..6 {
            assert!(hits.contains(&(at(&heap, list + 1 + k), k)), "{k}: {hits:x?}");
        }
        let places = walk(&objects, base, size, &mut regions);
        let up = places.get(&at(&heap, list)).expect("the list is reached");
        assert_eq!(up.from, 0b11_1111);
        assert_eq!(up.depth, [1; 6]);
        assert_eq!(path(&places, SETTINGS, at(&heap, list)), "[+0x8]");
        assert!(kind_of(&mut regions, at(&heap, list), base, size).starts_with("object, table +0x8"));
        assert_eq!(rva_in(base + 4, base, size), Some(4));
        assert_eq!(rva_in(base + size, base, size), None);
        assert_eq!(rva_in(base, 0, size), None);
        drop(heap);
    }

    #[test]
    fn the_data_probe_finds_the_keys_close_together() {
        let mut words = vec![0u32; 0x400];
        for (i, k) in LIST_KEYS.iter().enumerate() {
            words[0x100 + 6 * i] = *k;
        }
        let at = 0x10_0000;
        let (found, least, most) = keys_near(&words, at, 0x100 + 30);
        assert_eq!(found, 0b11_1111);
        assert_eq!((least, most), (at + 4 * 0x100, at + 4 * (0x100 + 30)));
        // Far apart: not near.
        let mut far = vec![0u32; 0x2000];
        far[0] = LIST_KEYS[0];
        far[0x1fff] = LIST_KEYS[5];
        assert_eq!(keys_near(&far, at, 0x1fff).0, 0b10_0000);
        assert_eq!(tree_level(), 0, "the tests' environment has no LARP_PAUSE_SAIR_ARVORE");
    }

    #[test]
    fn the_tree_waits_for_its_switch() {
        // (The tests' environment has no LARP_PAUSE_SAIR_ARVORE.)
        assert!(!tree_asked());
        tree_seen(SETTINGS, 0x1000, 0x2226_fb22);
        assert_eq!(TREES.load(Ordering::Relaxed), 0);
        assert!(ENTRY_AT.iter().all(|e| e.load(Ordering::Relaxed) == 0));
    }
}
