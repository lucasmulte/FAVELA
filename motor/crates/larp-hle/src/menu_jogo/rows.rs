//! `LARP_MENU_JOGO_ROWS` (off unless given): rows of ours in the title's own
//! options menu, on its Display page under a heading of ours. `1`: the one
//! row of the FPS counter (step 4 of the plan in
//! `analise-cgbj\estado-sessoes\menu-jogo-0912.md`); `all`: every row of
//! [`ROWS`] (step 5). Their texts are `super::text`'s, which this switch
//! turns on too. With `LARP_MENU_JOGO_TAB=1` (`super::tab`) they go to our
//! tab in the stead of Display. The same call (below) also puts in the
//! choosers after the first (`super::lists`, which made them with the host's
//! row), even with this switch off, or gives them back to the title's pool.
//!
//! `LARP_MENU_JOGO_1P` (on unless `0`; 12/12/2026): the row "Primeira pessoa"
//! (the option `first_person`, `crate::firstperson`, off by default) under the
//! heading of ours, above "Sair do jogo", shown the same way as the exit's row
//! (also with `LARP_MENU_JOGO_ROWS` not given). The row is the option: on
//! means the title's first-person view is in use (its own prompt switches the
//! view for the session only and leaves the row as it is).
//!
//! `LARP_MENU_JOGO_SAIR` (on unless `0`; 10/12/2026): a row "Sair do jogo"
//! last under the heading of ours, with either mode above and also alone
//! when `LARP_MENU_JOGO_ROWS` is not given (it then turns the texts and this
//! hook on by itself). Turned on, off and on again within 5 s (below), it
//! ends the title the safe way,
//! `modules::lifecycle::end_title` (suspended as the console does, a save
//! being written waited for, code 0), the same as the window's close and
//! the title's own exit item (`crate::exit_item`). Why a row of ours: on the
//! player's run of 10/12 the title's own exit item, its value made ours, was
//! still not in the pause menu's list (map, game, store, help, photo
//! studio, settings), while the rows of ours on the Display page showed and
//! changed the FPS counter (the log of that run). So this does not hang on
//! where the title puts its item: it is where the rows already are,
//! Configurações > Tela, heading "Motor FAVELA" (or our tab "Gráficos" with
//! `LARP_MENU_JOGO_TAB=1`, `super::tab`), below the choosers and the other
//! rows of ours.
//!
//! The title's own exit item asks again: it has a confirmation box, whose
//! "yes" sends the event `exit_item` waits for (`EXIT_GAME`). A toggle row
//! has no box, and one stray press (left/right or A on the last row, the
//! list wrapping round to it, a click) must not end the run and lose what
//! was not saved. So the row asks in two steps, in [`exit_step`]: turned on
//! once it is only armed (the log says so); turned off and on again within
//! [`EXIT_WINDOW_MS`] of the first, it ends the title. Off after the window,
//! two Ons in a row (the page made again shows it off), or the window gone
//! by: disarmed, nothing done. Its text says how, and to save first. NOT
//! KNOWN: whether the page's "restore defaults" calls the rows' change
//! callback; if it does, it can at most arm (one change), never end.
//!
//! How the title makes a page (build 1.0.2.1; facts from the notes of
//! XLauncher V3, GPL-3.0, and from the bytes the probe wrote to the log of
//! the player's run of 09/12/2026, read instruction by instruction; no code
//! of the notes' source): the list builder (+0x239d470) empties the list's
//! sections, keeps the page's key at list+0x22c, lets the settings' members
//! make their rows, and then counts the sections' rows with
//! `count(list, &n)` (+0x239e0a0, called at +0x239d631). That call is made
//! to pass through us first: for the Display page we ask the title for a
//! section of our key (+0x239e120: found or made; a section is
//! `{cap u32, len u32, rows*}` with its key at +0x10) and put rows in it.
//!
//! A row is the title's On/Off row. Its base constructor (+0x239ef50) takes
//! `(row, &template, label key, description key, u32, u8, u8, u8, u8, u32)`
//! and leaves the base class's tables of functions in it; the toggle's own
//! two tables (+0x61c5f50 at +0, +0x61c5fa0 at +0x48), the kind of its value
//! at +0x50 and the value's byte at +0x54 are put in as the title's own
//! toggle has them. The tables are copies, with these entries ours:
//! - the change callback (+0x48's slot 1): the title calls it with the
//!   address of what changed; when that is the row's value we act on it;
//! - the state (first table's slot 8): the title's own asks its settings
//!   whether the row is to show; ours says yes, and locked or not;
//! - the destructors (slot 0 of each of the four tables). The title's free
//!   a row into its own pool of rows (read in the log: +0x239efd0 and
//!   +0x239f0a0 do), which a row of ours is not from, so ours free nothing:
//!   **a row of ours is never freed**. That is some 160 bytes for each row
//!   each time the page is made; it is the safe side of what is not known
//!   (whether every one of those slots is a destructor: two of the four
//!   were read, the others are in the probe's second list).
//!
//! Everything is compared before anything is written (the instructions at
//! the seven places, every entry of the tables); if one differs nothing is
//! changed and the log says which. NOT KNOWN until the player sees it: that
//! a section of an invented key shows on the Display page, where it lands,
//! and what a locked row looks like. One step for each build.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use larp_loader::callhook::{self, Regs};

/// A place of the title's code and the bytes it is to have.
struct Site {
    rva: usize,
    bytes: &'static [u8],
    what: &'static str,
}

/// `lea rdx, [rsp+34h]; mov rcx, rsi; mov [rdx], ebp; call count`.
const COUNT_SETUP: Site = Site {
    rva: 0x239_d627,
    bytes: &[0x48, 0x8D, 0x54, 0x24, 0x34, 0x48, 0x89, 0xF1, 0x89, 0x2A, 0xE8, 0x6A, 0x0A, 0x00, 0x00],
    what: "the list builder's count of its sections",
};
const COUNT_CALL: usize = 0x239_d631;
const COUNT: usize = 0x239_e0a0;
/// `mov eax, [rbx]; mov [rsi+22Ch], eax`: the page's key kept in the list.
const KEY_STORE: Site = Site { rva: 0x239_d546, bytes: &[0x8B, 0x03, 0x89, 0x86, 0x2C, 0x02, 0x00, 0x00], what: "the list builder's keeping of the page's key" };
const LIST_KEY: usize = 0x22c;
/// The section getter's start: `(list, &[key, order]) -> section`.
const GET_SECTION: Site = Site {
    rva: 0x239_e120,
    bytes: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x85, 0xD2, 0x74, 0x0B, 0x48, 0x89, 0xD0, 0x8B, 0x12, 0x44, 0x8B, 0x40, 0x04],
    what: "the section getter",
};
/// The growth of a section's rows: `(section, new cap)`.
const GROW: Site = Site {
    rva: 0x22b_e480,
    bytes: &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x4C, 0x8D, 0x74, 0x24, 0x20, 0x89, 0xD3, 0x89, 0xD6, 0x48, 0x89, 0xCF],
    what: "the growth of a section",
};
/// The rows' base constructor, whole up to its return: where each argument
/// goes is in these bytes.
const CTOR: Site = Site {
    rva: 0x239_ef50,
    bytes: &[
        0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x89, 0xC8, 0x31, 0xED, 0xC5, 0xF8, 0x57, 0xC0, 0x4C, 0x8D, 0x35, 0x0A, 0x73, 0xE2, 0x03, 0x8A, 0x4C, 0x24,
        0x70, 0x44, 0x8A, 0x54, 0x24, 0x68, 0x44, 0x8A, 0x5C, 0x24, 0x60, 0x8A, 0x5C, 0x24, 0x58, 0x8B, 0x74, 0x24, 0x78, 0x8B, 0x7C, 0x24, 0x50, 0x89, 0x68,
        0x37, 0xC5, 0xFC, 0x11, 0x40, 0x18, 0x4C, 0x89, 0x30,
    ],
    what: "the rows' base constructor",
};
/// The toggle's change callback: `add rcx, 0Ch; cmp rcx, r9; je; ret; mov
/// cl, [rcx]`: the value is the byte at +0xc of the second table's place,
/// and the fourth argument is the address of what changed.
const CHANGED: Site = Site { rva: 0x239_f860, bytes: &[0x48, 0x83, 0xC1, 0x0C, 0x4C, 0x39, 0xC9, 0x74, 0x01, 0xC3, 0x8A, 0x09], what: "the toggle's change callback" };
/// In the toggle's state function: `mov [rsi+38h], cl` (the state's byte).
const STATE_STORE: Site = Site { rva: 0x239_f8d7, bytes: &[0x88, 0x4E, 0x38, 0x89, 0xD8], what: "the toggle's state" };
const SITES: [&Site; 7] = [&COUNT_SETUP, &KEY_STORE, &GET_SECTION, &GROW, &CTOR, &CHANGED, &STATE_STORE];

/// The toggle's tables of functions and what each entry is to point at.
const VT0: usize = 0x61c_5f50;
const VT0_SLOTS: [usize; 10] = [0x239_f170, 0x239_f880, 0x238_1f50, 0x239_ee10, 0x239_ee40, 0x18_ab70, 0x224_d620, 0x4380, 0x239_f8b0, 0x239_f8f0];
const VT9: usize = 0x61c_5fa0;
const VT9_SLOTS: [usize; 14] =
    [0x239_f2b0, 0x239_f860, 0x239_f170, 0x239_ef20, 0x239_f9b0, 0x239_ee10, 0x239_ee40, 0x18_ab70, 0x224_d620, 0x4380, 0x239_ee60, 0x239_eec0, 0x224_9450, 0x238_1f30];
/// The two tables the base constructor leaves at +8 and +0x10, and their
/// first entries (destructors that free into the title's pool).
const VT1: usize = 0x61c_5df0;
const VT1_FIRST: usize = 0x239_f0a0;
const VT2: usize = 0x61c_5e20;
const VT2_FIRST: usize = 0x239_efd0;
/// How many entries of those two are copied at most (they end where a word
/// is no address of the image).
const SIDE_SLOTS: usize = 48;

/// The Display page's key (the title's hash of `Display`).
#[cfg(test)]
const DISPLAY: u32 = 0x8cb1_18f1;
/// The On/Off row's template (`settings_list_item_toggle`) and the kind of
/// its value, as the title's own toggle has them.
const TEMPLATE: u32 = 0x21fd_55a2;
const VALUE_KIND: u32 = 0x471b_54f1;

/// Places in a row.
const ROW_VT1: usize = 0x08;
const ROW_VT2: usize = 0x10;
const ROW_STATE: usize = 0x38;
const ROW_VT9: usize = 0x48;
const ROW_KIND: usize = 0x50;
const ROW_VALUE: usize = 0x54;
/// The title's part of a row of ours (its own toggle is smaller; the rest
/// stays zero).
const ROW_BYTES: usize = 0x80;
const MAGIC: u64 = 0x4641_5645_4c41_726f; // "FAVELAro"

/// A row of ours: the title's bytes, then what is ours.
#[repr(C, align(16))]
struct Widget {
    game: [u8; ROW_BYTES],
    magic: u64,
    /// Which of [`ROWS`].
    row: u32,
    /// The state's byte the title is told: 0 free, 1 locked.
    state: u8,
}

/// What turning a row on (or off) does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Does {
    /// Sets the option of this key to the row's side.
    Set(&'static str),
    /// Starts the game again, if a change waits for a start (code 75).
    Restart,
    /// Ends the title the safe way (`lifecycle::end_title`, code 0). Never
    /// the restart's way, which does not wait for a save.
    Exit,
}

/// An On/Off row and what its two sides are in the settings' words.
struct RowDef {
    does: Does,
    on: &'static str,
    off: &'static str,
    /// The name its texts go by (`favela_<name>_label`, `_about`).
    name: &'static str,
}

impl RowDef {
    /// The option's key, for a row of an option.
    const fn key(&self) -> Option<&'static str> {
        match self.does {
            Does::Set(key) => Some(key),
            Does::Restart | Does::Exit => None,
        }
    }
}

/// The name the console's texts go by (`favela_console_menu_label`,
/// `_about`): its own, not the settings' (which say nothing of the graphics
/// preset that follows the console, nor of the restart). The console's
/// chooser (`super::lists`) has the same.
pub(super) const CONSOLE_NAME: &str = "console_menu";

/// The rows, in the order shown (but for the console's and the restart's,
/// [`leads`]). The first alone is step 4; the exit is last, and with the
/// first-person view's right above it the rows shown with
/// `LARP_MENU_JOGO_ROWS` not given.
const ROWS: &[RowDef] = &[
    // (On is the small counter: the whole panel is F9's alone, for the session.)
    RowDef { does: Does::Set("fps_counter"), on: "small", off: "off", name: "fps_counter" },
    RowDef { does: Does::Set("upscaler"), on: "dlss", off: "off", name: "upscaler" },
    RowDef { does: Does::Set("reflex"), on: "on", off: "off", name: "reflex" },
    RowDef { does: Does::Set("ambient_light"), on: "default", off: "off", name: "ambient_light" },
    RowDef { does: Does::Set("console"), on: "series-s", off: "series-x", name: CONSOLE_NAME },
    RowDef { does: Does::Restart, on: "", off: "", name: "restart" },
    // (FAVELA, 12/12: the title's own first-person view, off by default.)
    RowDef { does: Does::Set(larp_game::settings::FIRST_PERSON_KEY), on: "on", off: "off", name: "first_person" },
    RowDef { does: Does::Exit, on: "", off: "", name: "exit" },
];
/// Which of [`ROWS`] is the exit's.
const EXIT_ROW: usize = ROWS.len() - 1;
/// Which of [`ROWS`] is the first-person view's.
const FIRST_PERSON_ROW: usize = ROWS.len() - 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    /// The FPS counter's row alone.
    One,
    /// Every row.
    All,
}

fn mode_of(text: Option<&str>) -> Option<Mode> {
    match text.map(str::trim) {
        Some("1") => Some(Mode::One),
        Some(t) if t.eq_ignore_ascii_case("all") => Some(Mode::All),
        _ => None,
    }
}

pub(super) fn mode() -> Option<Mode> {
    static MODE: OnceLock<Option<Mode>> = OnceLock::new();
    *MODE.get_or_init(|| mode_of(std::env::var("LARP_MENU_JOGO_ROWS").ok().as_deref()))
}

/// `LARP_MENU_JOGO_SAIR`: the exit's row is shown unless it is `0`.
fn exit_of(text: Option<&str>) -> bool {
    text.map(str::trim) != Some("0")
}

fn exit_row() -> bool {
    static EXIT: OnceLock<bool> = OnceLock::new();
    *EXIT.get_or_init(|| exit_of(std::env::var("LARP_MENU_JOGO_SAIR").ok().as_deref()))
}

/// `LARP_MENU_JOGO_1P`: the first-person view's row is shown unless it is `0`.
fn first_person_row() -> bool {
    static FIRST_PERSON: OnceLock<bool> = OnceLock::new();
    *FIRST_PERSON.get_or_init(|| exit_of(std::env::var("LARP_MENU_JOGO_1P").ok().as_deref()))
}

/// The rows of [`ROWS`] shown (by their place in it), in order: those of
/// `mode`, the first-person view's if `first_person` (whatever the mode, and
/// in no mode if not), the exit's always last if `exit`; none twice.
fn shown_of(mode: Option<Mode>, first_person: bool, exit: bool) -> Vec<usize> {
    let mut rows: Vec<usize> = match mode {
        None => Vec::new(),
        Some(Mode::One) => vec![0],
        Some(Mode::All) => (0..EXIT_ROW).collect(),
    };
    rows.retain(|r| first_person || *r != FIRST_PERSON_ROW);
    if first_person && !rows.contains(&FIRST_PERSON_ROW) {
        rows.push(FIRST_PERSON_ROW);
    }
    if exit {
        rows.push(EXIT_ROW);
    }
    rows
}

/// The rows of this run.
fn shown() -> &'static [usize] {
    static SHOWN: OnceLock<Vec<usize>> = OnceLock::new();
    SHOWN.get_or_init(|| shown_of(mode(), first_person_row(), exit_row()))
}

/// Whether any row of ours is to be put (the texts wait for this too).
pub(super) fn active() -> bool {
    !shown().is_empty()
}

/// Whether the list builder's count passes through us (the choosers after
/// the first are put in there).
pub(super) fn hooked() -> bool {
    BASE.load(Ordering::Acquire) != 0
}

/// Whether On/Off rows of ours are put on our page (the exit's alone
/// counts: a tab with it is not empty, and it is not to be lost on a page
/// that is not shown).
pub(super) fn puts_rows() -> bool {
    hooked() && active()
}

/// The title's image (0 until the hook is in).
static BASE: AtomicUsize = AtomicUsize::new(0);
/// Our copies of the toggle's tables.
static OUR_VT0: [AtomicUsize; 10] = [const { AtomicUsize::new(0) }; 10];
static OUR_VT9: [AtomicUsize; 14] = [const { AtomicUsize::new(0) }; 14];
static OUR_VT1: [AtomicUsize; SIDE_SLOTS] = [const { AtomicUsize::new(0) }; SIDE_SLOTS];
static OUR_VT2: [AtomicUsize; SIDE_SLOTS] = [const { AtomicUsize::new(0) }; SIDE_SLOTS];
/// The keys of the heading and of each row's label and description.
static KEYS: OnceLock<(u32, Vec<(u32, u32)>)> = OnceLock::new();
/// For the log: pages made with rows of ours, and rows made in all.
static BUILDS: AtomicU32 = AtomicU32::new(0);
static MADE: AtomicU32 = AtomicU32::new(0);

/// Which place differs from build 1.0.2.1, by `read` (an RVA and how many
/// bytes; `None` if not in the image) for an image at `base`.
fn differing(base: usize, read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Option<String> {
    for site in SITES {
        if read(site.rva, site.bytes.len()).as_deref() != Some(site.bytes) {
            return Some(site.what.to_owned());
        }
    }
    let word = |rva: usize| read(rva, 8).map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")) as usize);
    for (table, slots) in [(VT0, &VT0_SLOTS[..]), (VT9, &VT9_SLOTS[..]), (VT1, &[VT1_FIRST][..]), (VT2, &[VT2_FIRST][..])] {
        for (i, slot) in slots.iter().enumerate() {
            if word(table + 8 * i) != Some(base.wrapping_add(*slot)) {
                return Some(format!("entry {i} of the toggle's table of functions at +{table:#x}"));
            }
        }
    }
    None
}

/// The entries of a table of functions at `rva`: as many as are addresses
/// of the image, [`SIDE_SLOTS`] at most.
fn side_table(base: usize, size: usize, rva: usize, read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Vec<usize> {
    (0..SIDE_SLOTS)
        .map_while(|i| {
            let word = u64::from_le_bytes(read(rva + 8 * i, 8)?.try_into().ok()?) as usize;
            (word >= base && word < base + size).then_some(word)
        })
        .collect()
}

/// Whether a row goes at the top of our section, in its order: the
/// console's (when no chooser of the console's stands for it) and the
/// restart's, which the console's change waits for (10/12/2026). Never the
/// exit's, which is put after them, last of all.
fn leads(def: &RowDef) -> bool {
    def.does == Does::Restart || def.name == CONSOLE_NAME
}

/// Where in our section the leading rows ([`leads`]) go, when its first
/// `choosers` rows are the choosers' (`console`, `profile`: the places of
/// the console's and the preset's among them, if asked for): right below
/// the console's chooser (the restart alone, then); else right above the
/// preset's (the console's On/Off row, then the restart); else at the top.
fn lead_place(choosers: usize, console: Option<usize>, profile: Option<usize>) -> usize {
    match (console.filter(|c| *c < choosers), profile.filter(|p| *p < choosers)) {
        (Some(c), _) => c + 1,
        (None, Some(p)) => p,
        (None, None) => 0,
    }
}

/// Moves the last `n` rows of a section (`{cap u32, len u32, rows*}`) to
/// place `at` (or as near the end as they can go); the rows from there move
/// down, every one in its order.
///
/// # Safety
/// `section` is a section's header.
unsafe fn move_last_to(section: *mut u8, at: usize, n: usize) {
    // SAFETY: the caller's header.
    let (len, rows) = unsafe { (section.add(4).cast::<u32>().read_unaligned() as usize, section.add(8).cast::<*mut *mut u8>().read_unaligned()) };
    if rows.is_null() || n == 0 || n > len {
        return;
    }
    let at = at.min(len - n);
    // SAFETY: the section's `len` rows.
    let rows = unsafe { std::slice::from_raw_parts_mut(rows, len) };
    rows[at..].rotate_right(n);
}

/// Whether a row shows On, from the option's choice as it stands.
fn is_on(def: &RowDef, chosen: Option<&str>) -> bool {
    def.key().is_some() && chosen.is_some_and(|c| !c.eq_ignore_ascii_case(def.off))
}

/// Appends `widget` to a section's rows (`{cap u32, len u32, rows*}`),
/// grown by `grow(section, new cap)` when full. Whether it was.
///
/// # Safety
/// `section` is a section's header, and `grow` makes room as the title's
/// own does.
pub(super) unsafe fn push(section: *mut u8, widget: *mut u8, grow: &dyn Fn(*mut u8, u32)) -> bool {
    // SAFETY: the caller's header.
    unsafe {
        let cap = section.cast::<u32>().read_unaligned();
        let len = section.add(4).cast::<u32>().read_unaligned();
        if len >= cap {
            grow(section, len.saturating_add((len / 2).max(1)));
        }
        let (cap, len) = (section.cast::<u32>().read_unaligned(), section.add(4).cast::<u32>().read_unaligned());
        let rows = section.add(8).cast::<*mut *mut u8>().read_unaligned();
        if len >= cap || rows.is_null() {
            return false;
        }
        rows.add(len as usize).write_unaligned(widget);
        section.add(4).cast::<u32>().write_unaligned(len + 1);
        true
    }
}

/// The row of ours a pointer of the title's leads to, if it is one:
/// `at` is `back` bytes into it.
///
/// # Safety
/// `at` is null or `back` bytes into a row the title got from the list.
unsafe fn ours(at: *mut u8, back: usize) -> Option<*mut Widget> {
    if at.is_null() {
        return None;
    }
    // SAFETY: a row in a section of ours is one of ours, with our word
    // after the title's bytes; the word is looked at before anything else.
    let widget = unsafe { at.sub(back) }.cast::<Widget>();
    (unsafe { (*widget).magic } == MAGIC).then_some(widget)
}

/// The destructors of a row of ours, one for each of its four tables: the
/// row is left as it is (see the module) and its start given back, as a
/// destructor's is.
extern "system" fn dropped0(this: *mut u8, _delete: u32) -> *mut u8 {
    this
}
extern "system" fn dropped1(this: *mut u8, _delete: u32) -> *mut u8 {
    this.wrapping_sub(ROW_VT1)
}
extern "system" fn dropped2(this: *mut u8, _delete: u32) -> *mut u8 {
    this.wrapping_sub(ROW_VT2)
}
extern "system" fn dropped9(this: *mut u8, _delete: u32) -> *mut u8 {
    this.wrapping_sub(ROW_VT9)
}

/// The row's state for the title: its byte at +0x38 (0 free, 1 locked),
/// and that it shows.
extern "system" fn state(this: *mut u8) -> u32 {
    // SAFETY: the title calls this on a row whose table is ours.
    if let Some(widget) = unsafe { ours(this, 0) } {
        // SAFETY: a row of ours.
        unsafe { this.add(ROW_STATE).write((*widget).state) };
    }
    1
}

/// How long after the exit's row is first turned on the second On may
/// come (it must be turned off in between): 5 s.
pub(super) const EXIT_WINDOW_MS: u64 = 5_000;

/// Where the exit's row stands between its changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Arm {
    /// Not armed.
    Idle,
    /// Turned on at this time (ms of [`exit_clock`]), not off since.
    On(u64),
    /// Turned on at this time, then off within the window: the next On
    /// within it ends the title.
    Off(u64),
}

/// What one change of the exit's row comes to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExitStep {
    /// First On: armed, nothing more.
    Armed,
    /// Off within the window after the first On: one On more ends it.
    Waiting,
    /// On, Off, On within the window: the title is to end.
    Exit,
    /// Armed no more (Off after the window, or off twice).
    Disarmed,
    /// Off while not armed.
    Nothing,
}

/// The exit's row's next state and what to do, for a change to `on` at
/// `now` (ms). A second On counts only after an Off and within
/// [`EXIT_WINDOW_MS`] of the first; anything else arms again or disarms.
fn exit_step(arm: Arm, on: bool, now: u64) -> (Arm, ExitStep) {
    let within = |at: u64| now.saturating_sub(at) <= EXIT_WINDOW_MS;
    match (arm, on) {
        (Arm::Off(at), true) if within(at) => (Arm::Idle, ExitStep::Exit),
        // (The first On, an On after the window, or two Ons in a row: the
        // page made again shows the row off.)
        (_, true) => (Arm::On(now), ExitStep::Armed),
        (Arm::On(at), false) if within(at) => (Arm::Off(at), ExitStep::Waiting),
        (Arm::Idle, false) => (Arm::Idle, ExitStep::Nothing),
        (Arm::On(_) | Arm::Off(_), false) => (Arm::Idle, ExitStep::Disarmed),
    }
}

/// The exit's row's state (changes come on the title's menu thread; the
/// lock is held only to step it).
static EXIT_ARM: Mutex<Arm> = Mutex::new(Arm::Idle);

/// Milliseconds since the first look, on a clock that only goes forward.
fn exit_clock() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    u64::try_from(EPOCH.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// What a change of row `row` to `on` does.
fn act(row: usize, on: bool) {
    let Some(def) = ROWS.get(row) else { return };
    match def.does {
        Does::Exit => {
            let step = {
                let mut arm = EXIT_ARM.lock().unwrap_or_else(|e| e.into_inner());
                let (next, step) = exit_step(*arm, on, exit_clock());
                *arm = next;
                step
            };
            match step {
                ExitStep::Armed => tracing::info!(
                    window_ms = EXIT_WINDOW_MS,
                    "menu rows: \"Sair do jogo\" armed (turned on once): nothing is done unless it is turned off and on again within the window"
                ),
                ExitStep::Waiting => tracing::info!("menu rows: \"Sair do jogo\" turned off while armed: on again within the window leaves the game"),
                ExitStep::Disarmed => tracing::info!("menu rows: \"Sair do jogo\" disarmed (off after the window, or off twice): nothing done"),
                ExitStep::Nothing => {}
                ExitStep::Exit => {
                    tracing::info!(
                        saves_idle = crate::modules::xgamesave::idle(),
                        "menu rows: the player asked to leave the game from the options menu (Motor FAVELA > Sair do jogo, on, off, on): ending the title the safe way"
                    );
                    // (Returns at once: the suspending, the wait for a save
                    // and the end are on threads of their own. Later calls
                    // do nothing.)
                    crate::modules::lifecycle::end_title("exit chosen in the options menu (row of ours)", Box::new(|| {}));
                }
            }
        }
        Does::Restart if on && !crate::settings::restart_pending() => {
            tracing::info!("menu rows: nothing waits for a start of the game: the restart's row does nothing");
        }
        Does::Restart if on => {
            tracing::info!("menu rows: the player asked for the game to be started again");
            crate::settings::restart_now();
        }
        Does::Restart => {}
        Does::Set(key) => {
            let to = if on { def.on } else { def.off };
            match crate::settings::set_text(key, to) {
                Ok(how) => tracing::info!(key, to, how = ?how, "menu rows: changed in the title's menu"),
                Err(why) => tracing::warn!(key, to, why = ?why, "menu rows: the change was refused"),
            }
        }
    }
}

/// The change callback: `value` is the address of what changed; ours when
/// it is the row's value.
extern "system" fn changed(this: *mut u8, _a: usize, _b: usize, value: *const u8) {
    // SAFETY: the title calls this on the second table's place of a row
    // whose table is ours.
    let Some(widget) = (unsafe { ours(this, ROW_VT9) }) else { return };
    let own = widget.cast::<u8>().wrapping_add(ROW_VALUE).cast_const();
    if value != own {
        return;
    }
    // SAFETY: a row of ours and its value's byte.
    let (row, on) = unsafe { ((*widget).row as usize, *own != 0) };
    // (Nothing of ours may unwind into the title.)
    if std::panic::catch_unwind(|| act(row, on)).is_err() {
        tracing::error!(row, "menu rows: a change panicked; nothing more is done with it");
    }
}

/// A row of ours for `row` of [`ROWS`], as the title's own toggle is made.
///
/// # Safety
/// The hook is in (the tables are ours and `base` is the image); on the
/// thread that builds the list.
unsafe fn make(base: usize, row: usize, label: u32, about: u32, on: bool, locked: bool) -> *mut u8 {
    type Ctor = unsafe extern "system" fn(*mut u8, *const u32, u32, u32, u32, u8, u8, u8, u8, u32) -> *mut u8;
    let widget = Box::into_raw(Box::new(Widget { game: [0; ROW_BYTES], magic: MAGIC, row: row as u32, state: u8::from(locked) })).cast::<u8>();
    // SAFETY: a zeroed row larger than the title's toggle; the title's base
    // constructor with the arguments its bytes take (compared at the
    // start); then the tables, the kind and the value where the title's
    // own toggle has them.
    unsafe {
        let ctor: Ctor = std::mem::transmute(base + CTOR.rva);
        ctor(widget, &TEMPLATE, label, about, 0, 0, 0, 0, 0, 0);
        widget.cast::<usize>().write(OUR_VT0.as_ptr() as usize);
        widget.add(ROW_VT1).cast::<usize>().write(OUR_VT1.as_ptr() as usize);
        widget.add(ROW_VT2).cast::<usize>().write(OUR_VT2.as_ptr() as usize);
        widget.add(ROW_VT9).cast::<usize>().write(OUR_VT9.as_ptr() as usize);
        widget.add(ROW_KIND).cast::<u32>().write(VALUE_KIND);
        widget.add(ROW_VALUE).write(u8::from(on));
        widget.add(ROW_STATE).write(u8::from(locked));
    }
    widget
}

/// Before the list builder counts its sections (`rcx`: the list): for our
/// page (Display, or our tab), our section and its rows: the choosers'
/// after the first (`super::lists`), then the On/Off ones.
unsafe extern "C" fn built(regs: *mut Regs) {
    // (The choosers' copies made in this build, if the host's row was: taken
    // whatever the page, so that none is left for another build; those that
    // are not put go back to the title's pool.)
    let copies = super::lists::copies_of_this_build();
    let (base, Some((heading, keys))) = (BASE.load(Ordering::Acquire), KEYS.get()) else {
        // SAFETY: rows of the title's pool that nothing of the title's holds,
        // on the builder's thread.
        unsafe { super::lists::give_back_all(copies) };
        return;
    };
    // SAFETY: `callhook`'s saved registers; `rcx` is the count's first
    // argument, the list, whose page key the builder has just kept.
    let list = unsafe { (*regs).rcx } as *mut u8;
    if base == 0 || list.is_null() || unsafe { list.add(LIST_KEY).cast::<u32>().read_unaligned() } != super::tab::page() {
        // SAFETY: as above.
        unsafe { super::lists::give_back_all(copies) };
        return;
    }
    type GetSection = unsafe extern "system" fn(*mut u8, *const [u32; 2]) -> *mut u8;
    type Grow = unsafe extern "system" fn(*mut u8, u32);
    // SAFETY: the title's own functions, compared at the start, called as
    // the builder calls them, on its thread.
    let (get, grow): (GetSection, Grow) = unsafe { (std::mem::transmute(base + GET_SECTION.rva), std::mem::transmute(base + GROW.rva)) };
    let pair = [*heading, 0u32];
    // SAFETY: as above.
    let section = unsafe { get(list, &pair) };
    // SAFETY: on the builder's thread at the count of the build they were
    // made in; the section is null (they all go back) or the title's, of our
    // key, where the host's row was put (its section record names the same
    // key); the growth is the title's.
    let chosen = unsafe { super::lists::put(copies, section, &|s, cap| grow(s, cap)) };
    if section.is_null() {
        return;
    }
    if !active() {
        return;
    }
    // (The section's rows so far are the choosers', the host's first: no
    // member of the title's names our heading.)
    // SAFETY: the title's section header.
    let choosers = unsafe { section.add(4).cast::<u32>().read_unaligned() } as usize;
    let (console, profile) = super::lists::places();
    let console_chosen = console.is_some_and(|c| c < choosers);
    // Row `row` of [`ROWS`] made and appended; whether it went in.
    let put_row = |row: usize, on: bool, locked: bool| -> bool {
        let (label, about) = keys[row];
        // SAFETY: the hook is in; the section is the title's.
        unsafe {
            let widget = make(base, row, label, about, on, locked);
            if push(section, widget, &|s, cap| grow(s, cap)) {
                true
            } else {
                // (Not in the list: nothing of the title's holds it.)
                drop(Box::from_raw(widget.cast::<Widget>()));
                false
            }
        }
    };
    let (mut put, mut leading) = (0, 0);
    for &row in shown() {
        let def = &ROWS[row];
        // (The console's chooser stands for its On/Off row.)
        if def.name == CONSOLE_NAME && console_chosen {
            continue;
        }
        let (on, locked) = match def.does {
            // (Free only while a change waits for a start.)
            Does::Restart => (false, !crate::settings::restart_pending()),
            // (The exit's is put below, last of all.)
            Does::Exit => continue,
            Does::Set(key) => (is_on(def, crate::settings::chosen(key).as_deref()), crate::settings::row_of(key).is_none_or(|r| r.fixed_by.is_some())),
        };
        if put_row(row, on, locked) {
            put += 1;
            // (The leading rows come last in the list and are moved up.)
            if leads(def) {
                leading += 1;
            }
        }
    }
    // The console's row (or chooser) and the restart's at the top, the
    // restart right below the console, the preset after them.
    let at = lead_place(choosers, console, profile);
    // SAFETY: the title's section header, with our rows in it.
    unsafe { move_last_to(section, at, leading) };
    // "Sair do jogo" last of all, below the choosers and the On/Off rows.
    // (Always free: `end_title` waits for a save being written.)
    let exit_put = shown().contains(&EXIT_ROW) && put_row(EXIT_ROW, false, false);
    put += u32::from(exit_put);
    let (builds, made) = (BUILDS.fetch_add(1, Ordering::Relaxed) + 1, MADE.fetch_add(put, Ordering::Relaxed) + put);
    if builds <= 4 || builds.is_power_of_two() {
        tracing::info!(
            builds,
            put,
            made,
            chosen,
            leading,
            at,
            exit_row = exit_put,
            saves_idle = crate::modules::xgamesave::idle(),
            page = format_args!("{:#010x}", super::tab::page()),
            hidden = super::tab::hidden(),
            "menu rows: our page was made with rows of ours (a row is never freed: see the module; chosen: choosers' copies put before them; exit_row: \"Sair do jogo\" is last among them; hidden: the title's rows left out of the Graphics page so far)"
        );
    }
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

/// Puts rows of ours on the title's Display page (or our tab), if a switch
/// asks for them (the exit's row is on unless `LARP_MENU_JOGO_SAIR=0`) and
/// the image is build 1.0.2.1 at every place used; else changes nothing.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    // (The choosers after the first are put in here too.)
    let mode = mode();
    if !active() && !super::lists::copies_asked() {
        tracing::info!("menu rows: none (LARP_MENU_JOGO_ROWS not given, LARP_MENU_JOGO_1P=0, LARP_MENU_JOGO_SAIR=0, no copies of choosers): the title's menu is left as it is");
        return;
    }
    if !super::text::wrapped() {
        tracing::warn!("menu rows: the texts of ours are not in (see the line above): no row is added, they would show with no words");
        return;
    }
    // SAFETY: the caller's mapped image.
    let size = unsafe { image_size(base) };
    let read = |rva: usize, n: usize| {
        // SAFETY: inside the mapped image, whose headers gave its size.
        rva.checked_add(n).is_some_and(|end| end <= size).then(|| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec())
    };
    if let Some(what) = differing(base, &read) {
        tracing::warn!("menu rows: {what} differs (another build?): the title's menu is left as it is");
        return;
    }
    let (side1, side2) = (side_table(base, size, VT1, &read), side_table(base, size, VT2, &read));
    for (ours, title) in [(&OUR_VT1[..], &side1), (&OUR_VT2[..], &side2)] {
        for (slot, entry) in ours.iter().zip(title) {
            slot.store(*entry, Ordering::Relaxed);
        }
    }
    for (slot, rva) in OUR_VT0.iter().zip(VT0_SLOTS) {
        slot.store(base + rva, Ordering::Relaxed);
    }
    for (slot, rva) in OUR_VT9.iter().zip(VT9_SLOTS) {
        slot.store(base + rva, Ordering::Relaxed);
    }
    OUR_VT0[0].store(dropped0 as *const () as usize, Ordering::Relaxed);
    OUR_VT0[8].store(state as *const () as usize, Ordering::Relaxed);
    OUR_VT1[0].store(dropped1 as *const () as usize, Ordering::Relaxed);
    OUR_VT2[0].store(dropped2 as *const () as usize, Ordering::Relaxed);
    OUR_VT9[0].store(dropped9 as *const () as usize, Ordering::Relaxed);
    OUR_VT9[1].store(changed as *const () as usize, Ordering::Relaxed);
    let key = |name: &str, part: &str| super::joaat(&format!("favela_{name}_{part}"));
    KEYS.get_or_init(|| (super::joaat("favela_section"), ROWS.iter().map(|r| (key(r.name, "label"), key(r.name, "about"))).collect()));
    BASE.store(base, Ordering::Release);
    // SAFETY: the caller's promise; the five bytes are the call compared
    // above (`redirect_call` looks again); `built` only reads the saved
    // registers and calls the title's own functions as the builder does.
    match unsafe { callhook::redirect_call(base + COUNT_CALL, base + COUNT, built) } {
        Ok(()) => tracing::info!(
            mode = ?mode,
            rows = shown().len(),
            exit_row = shown().contains(&EXIT_ROW),
            first_person_row = shown().contains(&FIRST_PERSON_ROW),
            side_tables = format_args!("{}+{}", side1.len(), side2.len()),
            page = format_args!("{:#010x}", super::tab::page()),
            "menu rows: the title's page (Display 0x8cb118f1, or our tab) gets rows of ours under a heading of ours (LARP_MENU_JOGO_ROWS; the choosers' copies, LARP_MENU_JOGO_LISTS; LARP_MENU_JOGO_SAIR, on unless 0: \"Sair do jogo\" last, Configurações > Tela or our tab > Motor FAVELA)"
        ),
        Err(e) => {
            BASE.store(0, Ordering::Release);
            tracing::warn!("menu rows: the list builder's call was not taken: the title's menu is left as it is ({e:#})");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_game::settings::SETTINGS;

    const BASE_AT: usize = 0x7ff6_0000_0000;

    /// An image's reader with every place as build 1.0.2.1 has it, but for
    /// `but` (an RVA whose first byte is another).
    fn image(but: Option<usize>) -> impl Fn(usize, usize) -> Option<Vec<u8>> {
        move |rva, n| {
            let mut bytes = SITES.iter().find(|s| s.rva == rva).map(|s| s.bytes.to_vec()).or_else(|| {
                let entry = |table: usize, slots: &[usize]| {
                    let i = rva.checked_sub(table)? / 8;
                    (rva >= table && (rva - table) % 8 == 0 && i < slots.len()).then(|| ((BASE_AT + slots[i]) as u64).to_le_bytes().to_vec())
                };
                entry(VT0, &VT0_SLOTS).or_else(|| entry(VT9, &VT9_SLOTS)).or_else(|| entry(VT1, &[VT1_FIRST, 0x239_eca0])).or_else(|| entry(VT2, &[VT2_FIRST]))
            })?;
            if but == Some(rva) {
                bytes[0] ^= 1;
            }
            bytes.get(..n).map(<[u8]>::to_vec)
        }
    }

    #[test]
    fn the_expected_build_is_taken_and_any_place_off_is_refused() {
        assert_eq!(differing(BASE_AT, &image(None)), None);
        for site in SITES {
            assert_eq!(differing(BASE_AT, &image(Some(site.rva))).as_deref(), Some(site.what));
        }
        for at in [VT0, VT0 + 8 * 8, VT9 + 8, VT9 + 13 * 8, VT1, VT2] {
            assert!(differing(BASE_AT, &image(Some(at))).is_some_and(|w| w.contains("table of functions")), "{at:#x}");
        }
        // (An image at another address has other entries.)
        assert!(differing(BASE_AT + 0x1000, &image(None)).is_some());
    }

    #[test]
    fn the_places_are_the_ones_the_probe_saw() {
        // The call is the last five bytes of its setup and goes to the count.
        assert_eq!(COUNT_SETUP.rva + 10, COUNT_CALL);
        let rel = i32::from_le_bytes(COUNT_SETUP.bytes[11..15].try_into().unwrap());
        assert_eq!((COUNT_CALL + 5).wrapping_add_signed(rel as isize), COUNT);
        // The key's store names the place we read.
        assert_eq!(u32::from_le_bytes(KEY_STORE.bytes[4..8].try_into().unwrap()) as usize, LIST_KEY);
        // The callback's value is at +0xc of the second table's place, the
        // state's byte at +0x38.
        assert_eq!(ROW_VT9 + usize::from(CHANGED.bytes[3]), ROW_VALUE);
        assert_eq!(usize::from(STATE_STORE.bytes[2]), ROW_STATE);
        // The entries ours take the place of are the ones read.
        assert_eq!((VT0_SLOTS[8], VT9_SLOTS[1]), (0x239_f8b0, CHANGED.rva));
        assert_eq!(DISPLAY, crate::menu_jogo::joaat("Display"));
        assert!(std::mem::size_of::<Widget>() >= ROW_BYTES + 16 && ROW_VALUE < ROW_BYTES);
    }

    #[test]
    fn a_side_table_ends_where_a_word_is_no_address_of_the_image() {
        let read = image(None);
        assert_eq!(side_table(BASE_AT, 0x1000_0000, VT1, &read), vec![BASE_AT + VT1_FIRST, BASE_AT + 0x239_eca0]);
        assert_eq!(side_table(BASE_AT, 0x1000_0000, VT2, &read), vec![BASE_AT + VT2_FIRST]);
        assert_eq!(side_table(BASE_AT, 0x100, VT1, &read), Vec::<usize>::new(), "outside the image's size");
    }

    #[test]
    fn every_row_names_an_option_and_two_of_its_choices() {
        for def in ROWS {
            let Some(key) = def.key() else { continue };
            let setting = SETTINGS.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("{key} is an option"));
            for side in [def.on, def.off] {
                assert!(side == "default" || setting.choices.iter().any(|c| c.text == side), "{key}: {side}");
            }
            assert_ne!(def.on, def.off);
        }
        assert_eq!(ROWS[0].key(), Some("fps_counter"), "step 4 is the FPS counter's row");
        assert_eq!((ROWS[0].on, ROWS[0].off), ("small", "off"), "on: the small counter, never the whole panel");
        assert_eq!(shown_of(Some(Mode::One), false, false), vec![0]);
        assert_eq!(shown_of(Some(Mode::All), true, true).len(), ROWS.len());
    }

    #[test]
    fn the_switch_is_off_unless_it_is_one_of_its_two_words() {
        assert_eq!(mode_of(None), None);
        assert_eq!(mode_of(Some("0")), None);
        assert_eq!(mode_of(Some("")), None);
        assert_eq!(mode_of(Some(" 1 ")), Some(Mode::One));
        assert_eq!(mode_of(Some("ALL")), Some(Mode::All));
    }

    #[test]
    fn the_exit_row_is_there_unless_turned_off_and_always_last_and_once() {
        // `LARP_MENU_JOGO_SAIR`: on unless `0`.
        assert!(exit_of(None));
        assert!(exit_of(Some("1")));
        assert!(exit_of(Some("")));
        assert!(!exit_of(Some("0")));
        assert!(!exit_of(Some(" 0 ")));
        // Alone with no `LARP_MENU_JOGO_ROWS`; last with either mode.
        assert_eq!(shown_of(None, false, true), vec![EXIT_ROW]);
        assert_eq!(shown_of(Some(Mode::One), false, true), vec![0, EXIT_ROW]);
        let all = shown_of(Some(Mode::All), true, true);
        assert_eq!(all.last(), Some(&EXIT_ROW));
        assert_eq!(all.iter().filter(|r| **r == EXIT_ROW).count(), 1);
        assert_eq!(all, (0..ROWS.len()).collect::<Vec<_>>(), "every row, in order");
        // Turned off: nothing of ours with no mode, the rest as before.
        assert!(shown_of(None, false, false).is_empty());
        assert!(!shown_of(Some(Mode::All), true, false).contains(&EXIT_ROW));
        // The exit's row is the one that exits; no other does, and it is
        // no option and never the restart.
        assert_eq!(ROWS[EXIT_ROW].does, Does::Exit);
        assert_eq!(ROWS[EXIT_ROW].name, "exit");
        assert_eq!(ROWS[EXIT_ROW].key(), None);
        assert_eq!(ROWS.iter().filter(|r| r.does == Does::Exit).count(), 1);
        assert_ne!(ROWS[EXIT_ROW].does, Does::Restart);
        assert!(!is_on(&ROWS[EXIT_ROW], Some("on")), "a trigger: never shown on");
    }

    #[test]
    fn the_first_person_row_is_there_unless_turned_off_once_and_right_above_the_exit() {
        let def = &ROWS[FIRST_PERSON_ROW];
        assert_eq!(def.key(), Some(larp_game::settings::FIRST_PERSON_KEY));
        assert_eq!((def.on, def.off, def.name), ("on", "off", "first_person"));
        // The option is off by default: the row shows off with no settings.
        assert!(!is_on(def, None));
        assert!(!is_on(def, Some("off")));
        assert!(is_on(def, Some("on")));
        // Shown by default (`LARP_MENU_JOGO_1P` unset), with no mode, right above the exit.
        assert_eq!(shown_of(None, true, true), vec![FIRST_PERSON_ROW, EXIT_ROW]);
        assert_eq!(shown_of(None, true, false), vec![FIRST_PERSON_ROW]);
        assert_eq!(shown_of(Some(Mode::One), true, true), vec![0, FIRST_PERSON_ROW, EXIT_ROW]);
        let all = shown_of(Some(Mode::All), true, true);
        assert_eq!(all.iter().filter(|r| **r == FIRST_PERSON_ROW).count(), 1);
        // `LARP_MENU_JOGO_1P=0`: in no mode.
        assert!(!shown_of(Some(Mode::All), false, true).contains(&FIRST_PERSON_ROW));
        assert_eq!(shown_of(None, false, true), vec![EXIT_ROW]);
        // No row leads it away from its place.
        assert!(!leads(def));
    }

    #[test]
    fn turning_the_exit_row_off_does_nothing() {
        // (`act` with On is never called in the tests: an On, Off, On of
        // the exit's row would end the process. Off from idle returns
        // before anything; a row out of the table too.)
        act(EXIT_ROW, false);
        act(ROWS.len(), true);
        assert!(!crate::modules::lifecycle::title_ending());
    }

    #[test]
    fn one_on_alone_does_not_exit() {
        let (arm, step) = exit_step(Arm::Idle, true, 1_000);
        assert_eq!((arm, step), (Arm::On(1_000), ExitStep::Armed));
        // Two Ons in a row (the page made again shows it off): armed again
        // from the second, never out.
        assert_eq!(exit_step(arm, true, 2_000), (Arm::On(2_000), ExitStep::Armed));
        // Off from idle: nothing.
        assert_eq!(exit_step(Arm::Idle, false, 1_000), (Arm::Idle, ExitStep::Nothing));
    }

    #[test]
    fn on_off_on_within_the_window_exits() {
        let (arm, _) = exit_step(Arm::Idle, true, 10_000);
        let (arm, step) = exit_step(arm, false, 11_000);
        assert_eq!((arm, step), (Arm::Off(10_000), ExitStep::Waiting));
        assert_eq!(exit_step(arm, true, 12_000), (Arm::Idle, ExitStep::Exit));
        // The window's last millisecond still counts.
        let (arm, _) = exit_step(Arm::Idle, true, 0);
        let (arm, _) = exit_step(arm, false, 100);
        assert_eq!(exit_step(arm, true, EXIT_WINDOW_MS).1, ExitStep::Exit);
    }

    #[test]
    fn outside_the_window_it_does_not_exit() {
        // The second On after the window: armed again, not out.
        let (arm, _) = exit_step(Arm::Idle, true, 0);
        let (arm, _) = exit_step(arm, false, 1_000);
        assert_eq!(exit_step(arm, true, EXIT_WINDOW_MS + 1), (Arm::On(EXIT_WINDOW_MS + 1), ExitStep::Armed));
        // Off after the window: disarmed, and the On after it only arms.
        let (arm, _) = exit_step(Arm::Idle, true, 0);
        let (arm, step) = exit_step(arm, false, EXIT_WINDOW_MS + 1);
        assert_eq!((arm, step), (Arm::Idle, ExitStep::Disarmed));
        assert_eq!(exit_step(arm, true, EXIT_WINDOW_MS + 2).1, ExitStep::Armed);
        // Off twice: disarmed.
        assert_eq!(exit_step(Arm::Off(0), false, 10), (Arm::Idle, ExitStep::Disarmed));
        // After the exit the state is idle: an Off then does nothing.
        let (arm, _) = exit_step(Arm::Idle, true, 0);
        let (arm, _) = exit_step(arm, false, 10);
        let (arm, step) = exit_step(arm, true, 20);
        assert_eq!((arm, step), (Arm::Idle, ExitStep::Exit));
        assert_eq!(exit_step(arm, false, 30).1, ExitStep::Nothing);
    }

    #[test]
    fn a_row_shows_on_unless_its_option_is_at_its_off_side() {
        let (fps, console, restart) = (&ROWS[0], &ROWS[4], &ROWS[5]);
        assert_eq!((console.name, console.key()), (CONSOLE_NAME, Some("console")));
        assert!(!is_on(fps, Some("off")));
        assert!(is_on(fps, Some("small")));
        assert!(is_on(fps, Some("full")), "an old full: on");
        assert!(!is_on(fps, None), "no settings: off");
        assert!(!is_on(console, Some("series-x")));
        assert!(is_on(console, Some("series-s")));
        assert!(!is_on(restart, Some("on")), "the restart is a trigger: never shown on");
    }

    /// A section's header over rows of ours, grown by a function of the
    /// test's.
    #[test]
    fn a_row_is_appended_and_the_section_grown_when_full() {
        #[repr(C)]
        struct Section {
            cap: u32,
            len: u32,
            rows: *mut *mut u8,
        }
        let mut store: Vec<Vec<*mut u8>> = vec![vec![std::ptr::null_mut(); 2]];
        let mut section = Section { cap: 2, len: 0, rows: store[0].as_mut_ptr() };
        let at = (&raw mut section).cast::<u8>();
        let store = std::cell::RefCell::new(&mut store);
        let grown = std::cell::Cell::new(0u32);
        let grow = |s: *mut u8, cap: u32| {
            // SAFETY: the test's header.
            unsafe {
                let s = s.cast::<Section>();
                let mut new = vec![std::ptr::null_mut(); cap as usize];
                std::ptr::copy_nonoverlapping((*s).rows, new.as_mut_ptr(), (*s).len as usize);
                (*s).rows = new.as_mut_ptr();
                (*s).cap = cap;
                store.borrow_mut().push(new);
            }
            grown.set(cap);
        };
        let rows: Vec<*mut u8> = (1..=4usize).map(|i| i as *mut u8).collect();
        for row in &rows {
            // SAFETY: the test's header and growth.
            assert!(unsafe { push(at, *row, &grow) });
        }
        assert_eq!((section.len, section.cap, grown.get()), (4, 4, 4), "2 -> 3 -> 4");
        // SAFETY: four rows were put.
        assert_eq!(unsafe { std::slice::from_raw_parts(section.rows, 4) }, &rows[..]);
        // A growth that makes no room: the row is not put.
        let mut full = Section { cap: 1, len: 1, rows: store.borrow_mut()[0].as_mut_ptr() };
        // SAFETY: the test's header.
        assert!(!unsafe { push((&raw mut full).cast(), rows[0], &|_, _| {}) });
        assert_eq!(full.len, 1);
    }

    #[test]
    fn the_console_and_the_restart_lead_right_above_the_preset_or_right_below_the_console_s_chooser() {
        let leading: Vec<&str> = ROWS.iter().filter(|d| leads(d)).map(|d| d.name).collect();
        assert_eq!(leading, vec![CONSOLE_NAME, "restart"], "the restart right below the console");
        // `all`: console 0, preset 1: the restart between them.
        assert_eq!(lead_place(13, Some(0), Some(1)), 1);
        // No console's chooser: the console's row and the restart right above the preset.
        assert_eq!(lead_place(2, None, Some(1)), 1);
        assert_eq!(lead_place(5, None, Some(4)), 4);
        // The console's chooser asked but not put (the pool ran short): its row, above the preset.
        assert_eq!(lead_place(2, Some(3), Some(1)), 1);
        // Neither: at the top.
        assert_eq!(lead_place(3, None, None), 0);
        assert_eq!(lead_place(0, None, Some(0)), 0, "no chooser put");
        // Moving the last rows up keeps every one, in its order.
        #[repr(C)]
        struct Section {
            cap: u32,
            len: u32,
            rows: *mut usize,
        }
        let order = |at: usize, n: usize| {
            // choosers 1 2 3, rows 4 5, leading 6 7
            let mut store: Vec<usize> = (1..=7).collect();
            let mut section = Section { cap: 7, len: 7, rows: store.as_mut_ptr() };
            // SAFETY: the test's section.
            unsafe { move_last_to((&raw mut section).cast(), at, n) };
            store
        };
        assert_eq!(order(1, 2), vec![1, 6, 7, 2, 3, 4, 5]);
        assert_eq!(order(0, 2), vec![6, 7, 1, 2, 3, 4, 5]);
        assert_eq!(order(9, 2), vec![1, 2, 3, 4, 5, 6, 7], "past the end: where they are");
        assert_eq!(order(1, 0), (1..=7).collect::<Vec<_>>());
        assert_eq!(order(0, 8), (1..=7).collect::<Vec<_>>(), "more than there are: nothing");
    }

    #[test]
    fn only_a_row_of_ours_and_only_its_own_value_is_acted_on() {
        let mut widget = Box::new(Widget { game: [0; ROW_BYTES], magic: MAGIC, row: 0, state: 1 });
        let at = (&raw mut *widget).cast::<u8>();
        // SAFETY: a row of ours, and bytes that are none.
        unsafe {
            assert_eq!(ours(at, 0), Some(at.cast::<Widget>()));
            assert_eq!(ours(at.add(ROW_VT9), ROW_VT9), Some(at.cast::<Widget>()));
            assert_eq!(ours(std::ptr::null_mut(), 0), None);
            let mut other = Box::new(Widget { game: [0; ROW_BYTES], magic: 0, row: 0, state: 0 });
            assert_eq!(ours((&raw mut *other).cast(), 0), None);
            // The state's byte is the row's, and the row shows.
            assert_eq!(state(at), 1);
            assert_eq!(*at.add(ROW_STATE), 1);
            // A change of something else than the value does nothing (it
            // would reach the settings, which are not loaded here, and say
            // so in the log; this one returns before).
            changed(at.add(ROW_VT9), 0, 0, at.add(ROW_STATE));
            changed(std::ptr::null_mut(), 0, 0, at.add(ROW_VALUE));
        }
        // The destructors give the row's start back and free nothing.
        assert_eq!(dropped0(at, 1), at);
        assert_eq!(dropped1(at.wrapping_add(ROW_VT1), 1), at);
        assert_eq!(dropped2(at.wrapping_add(ROW_VT2), 1), at);
        assert_eq!(dropped9(at.wrapping_add(ROW_VT9), 1), at);
        assert_eq!(widget.magic, MAGIC, "still whole");
    }

    #[test]
    fn the_rows_texts_are_in_the_table_of_texts() {
        let names: Vec<String> = ROWS.iter().flat_map(|r| [format!("favela_{}_label", r.name), format!("favela_{}_about", r.name)]).collect();
        // The restart's are given by hand; the options' come from the
        // settings' rows, by the option's key.
        // (The console's are its own, given by hand as well.)
        for def in ROWS {
            assert!(def.key().is_none_or(|k| k == def.name || def.name == CONSOLE_NAME), "{}", def.name);
        }
        assert!(names.contains(&"favela_restart_label".to_owned()));
        assert!(names.contains(&"favela_console_menu_about".to_owned()));
        assert!(names.contains(&"favela_exit_label".to_owned()));
        assert!(names.contains(&"favela_exit_about".to_owned()));
    }
}
