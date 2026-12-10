//! "Sair do jogo" in the title's own pause menu (Motor FAVELA, 09/12/2026).
//!
//! The title has an "exit game" item in its pause menu, with its own
//! confirmation box, in the title's language. The console build hides it in
//! story mode. This shows it, and ends the title the safe way when the
//! player confirms: `modules::lifecycle::end_title` (the title is suspended
//! as the console does, a save being written is waited for, and the process
//! ends with code 0). The window's close button and Alt+F4 take the same way.
//!
//! Three places of the executable, build 1.0.2.1. All three are compared
//! byte for byte before anything is changed; if any differs, nothing is
//! changed and a warning says so.
//! * `MODE_CHECK`: where the pause menu compares the game mode with story
//!   mode. Only compared: it says the place below is the one we think.
//! * `SHOWN`: where the result of that comparison is handed on as
//!   "the item is shown", in a call. The call goes through us (see below).
//! * `EVENT`: the entry of the function that hands a script event on. A
//!   hook looks at each event before the function runs: the one named
//!   `EXIT_GAME` is what the confirmation's "yes" sends.
//!
//! The title itself only loads the session again on that event (a console
//! title cannot end itself), so the ending is ours. The event is left as it
//! is: the title begins that reload while it is being suspended, as it does
//! on the console when the system ends it. The hook acts only if the value
//! passed at `SHOWN` is made ours: with the pause menu left as it is, so is
//! the event. Once it is, that event ends the title whoever sends it and in
//! whatever game mode (where the title shows the item by itself as well).
//!
//! Not known from here, to be seen in the first run with the player (the
//! title was not run to write this, and the instructions between the two
//! places of the pause menu are not compared):
//! * that 1 means "shown" to what is called next, and not "hidden";
//! * at which of the four words looked at the event's name lies (the log
//!   says which one matched, the first time): the others are its channel
//!   and what it carries, and one of them equal to the name would end the
//!   title as well;
//! * what the title does of the reload it begins while it is suspended, a
//!   pair the console never runs in story mode.
//!
//! `LARP_EXIT_ITEM=0` turns the item and its hook off. (The safe end itself,
//! of the window's close as well, is `lifecycle`'s and stays.)
//!
//! First run with the player (09/12): the three places matched and the bytes
//! were written, and the item did NOT show in the pause menu's list (map,
//! game, store, help, photo studio, settings). So what is passed at `SHOWN`
//! is no longer written blind: the call there is redirected, the title's
//! own value is seen each time the place runs, and `LARP_EXIT_ITEM` says
//! what is made of it:
//! * `1` (or unset): made 1, as before;
//! * `show0`: made 0 (if 1 means "hidden");
//! * `flip`: the title's value the other way round;
//! * `watch`: left as it is, only logged (the exit event then does nothing);
//! * `0`: off, nothing touched.
//!
//! The log says, the first times the place runs and (a bounded number of
//! times) when the title's value changes: the title's value and ours, and
//! the object it is called on (and its class, by its table of functions).
//! If the place never runs while the pause menu opens, the item is not
//! decided there (it may be a row of another page, the settings' or the
//! game's, or behind another condition): a line after some script events
//! says how often it ran. `LARP_EXIT_ITEM_PROBE=1` also writes to
//! the log, once, the title's code around the two places and at the
//! function called (some 480 bytes, to be read apart): what turns the game
//! mode into the value passed, and what the function does of it.
//!
//! Second run with the player (10/12, FAVELA-22, `mode=One`): the place ran
//! at each opening of the pause menu (five times), the title passed 0 in
//! its low byte (story mode; the rest of `edx` is what was left of a stack
//! address, 0x803feb00 and the like) and 1 was made of it, as on 09/12; the
//! list (map, game, store, help, photo studio, settings) still had no exit
//! item. What the probe's bytes say, read by hand:
//! * the value is `setne` of the mode against story mode: 1 is the title's
//!   own "not story", the mode where it shows the item by itself. So 1 is
//!   the right side, and `show0`/`flip` would hide it;
//! * the function called is `add rcx, 0Ch; mov r8d, 01C46AD2h; jmp
//!   +0x23ad240`: one of a family of setters (+0x23ad320.. +0x23ad390, one
//!   field each) of one byte of the title's data store `pause_menu`
//!   (0x01C46AD2 is its hash). The value is stored and published, not
//!   counted: what the page does of it is in the page's own description;
//! * the "object" is that store's fields, no object of a class: the
//!   "class" the log gave was its first eight bytes less the image's base.
//!   Its bytes were the same on 09/12 and 10/12, run for run.
//!
//! So on both days the title was given the same; on 09/12 the player left
//! by the item after a save in the "Jogo" page (the log's saves, then the
//! exit event, 7 s later), and on 10/12 he looked for it in the list
//! itself and did not open "Jogo". The item is most likely in that page,
//! not in the list: no field of `pause_menu` adds a line to the list.
//! Not proven: the common setter's body was not in the probe.
//!
//! What follows, from 10/12: a row of ours, "Sair do jogo", in
//! Configurações > Tela > Motor FAVELA, which does not hang on any of this
//! (`menu_jogo::rows`, on unless `LARP_MENU_JOGO_SAIR=0`; the same
//! `end_title`, in two steps since a toggle has no box like this item's:
//! on, off and on again within 5 s). This place stays as it was (`1` unless asked otherwise),
//! and the log now says in one run what was open:
//! * the sixteen bytes of `pause_menu`'s fields at each run logged, and the
//!   title's low byte (the byte at +0xc is what the run before stored);
//! * the probe (`LARP_EXIT_ITEM_PROBE=1`) also writes the common setter,
//!   the setters around ours and the code after the call;
//! * after each opening of the pause menu, for a while, each script event
//!   not seen before in that opening (its four words), so the events of
//!   the "Jogo" page and of its exit item are named; the exit event is
//!   logged even in `watch`;
//! * `flip` looks at the low byte alone (it looked at 32 bits, and the
//!   stack's leftovers made it 0 always).
//!
//! From 10/12 (branch favela/sair-lista): an entry "Sair do jogo" of ours
//! under "Configurações" in the pause menu's list is `crate::pause_sair`
//! (`LARP_PAUSE_SAIR`); this module hands it each opening (the call above)
//! and, once the entry is in the list, each script event.
//!
//! The addresses, bytes and the event's name are facts about the title,
//! taken from the notes of XLauncher V3 (GPL-3.0) on the same build; no code
//! of it is here.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The value passed at `SHOWN` is made ours by [`install`]: the hook ends
/// the title on its event.
static SHOWN_BY_US: AtomicBool = AtomicBool::new(false);
/// How often the title ran the call at `SHOWN`.
static SHOWN_CALLS: AtomicU64 = AtomicU64::new(0);
/// The title's value at the last of them, and one more (so 0 is "none yet").
static SHOWN_LAST: AtomicU64 = AtomicU64::new(0);

use larp_loader::callhook::{self, Regs};

/// Where the title's image is mapped by default (for the log's addresses).
const PREFERRED: usize = 0x1_4000_0000;

/// A place in the title's code and the bytes build 1.0.2.1 has there.
struct Site {
    rva: usize,
    bytes: &'static [u8],
    what: &'static str,
}

/// `cmp dword [r14], <story mode>`.
const MODE_CHECK: Site = Site { rva: 0x235_6c9f, bytes: &[0x41, 0x81, 0x3E, 0xFE, 0xEF, 0x5E, 0x5B], what: "the pause menu's game mode check" };
/// `mov edx, r14d; call <shows or hides the item>`.
const SHOWN: Site = Site { rva: 0x235_6cc2, bytes: &[0x44, 0x89, 0xF2, 0xE8, 0xB6, 0x66, 0x05, 0x00], what: "the exit item's shown flag" };
/// Of [`SHOWN`], where its call is, and the function it calls.
const SHOWN_CALL: usize = SHOWN.rva + 3;
const SHOWN_CALLEE: usize = 0x23a_d380;
/// The field of `pause_menu` that function writes (its `add rcx, 0Ch`, read
/// in the probe of 10/12).
const SHOWN_FIELD: usize = 0xc;
/// How many runs of the call are logged whatever the value, and how many
/// more for a value that changed.
const SHOWN_LOGGED: u64 = 32;
const SHOWN_CHANGES: u64 = 64;
/// At these many script events seen, the log says how often the call ran.
const EVENTS_SAID: [u64; 4] = [200, 2_000, 20_000, 200_000];
/// What else `LARP_EXIT_ITEM_PROBE=1` writes (10/12): the setters' common
/// body, the setters around the one called, and the code after the call.
const PROBE_MORE: [(&str, usize, usize); 3] =
    [("the setters' common body", 0x23a_d240, 0x60), ("the setters around the one called", 0x23a_d320, 0x80), ("the code after the call", 0x235_6ce7, 0x80)];
/// For how long after an opening of the pause menu (the call at [`SHOWN`])
/// the script events are logged, each new set of words once; how many sets
/// at most for each opening, and for how many openings.
const EVENT_WINDOW_MS: u64 = 120_000;
const EVENT_SETS: usize = 64;
const EVENT_OPENINGS: u64 = 8;

/// What is made of the value the title passes at [`SHOWN`]
/// (`LARP_EXIT_ITEM`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Nothing is touched.
    Off,
    /// Seen and logged, not changed.
    Watch,
    /// Made 1.
    One,
    /// Made 0.
    Zero,
    /// 0 made 1, anything else 0.
    Flip,
}

impl Mode {
    fn of(value: Option<&str>) -> Mode {
        match value.map(str::trim) {
            Some("0") => Mode::Off,
            Some("watch") => Mode::Watch,
            Some("show0") => Mode::Zero,
            Some("flip") => Mode::Flip,
            _ => Mode::One,
        }
    }

    /// What the title's `value` (the whole register) is made, if anything.
    fn made(self, value: u64) -> Option<u64> {
        match self {
            Mode::Off | Mode::Watch => None,
            Mode::One => Some(1),
            Mode::Zero => Some(0),
            // (The low byte is the argument: the title makes it with `setne`
            // into a register whose other bytes are a stack address's.)
            Mode::Flip => Some(u64::from(value as u8 == 0)),
        }
    }
}

/// The mode of this run.
fn mode() -> Mode {
    static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| Mode::of(std::env::var("LARP_EXIT_ITEM").ok().as_deref()))
}

/// Whether run number `n` (from 1) of the call is logged: the first ones,
/// and one at which the title's value is not the one before, while fewer
/// than [`SHOWN_CHANGES`] of those were (`changes`, counted here).
fn logged(n: u64, value: u64, last: Option<u64>, changes: &AtomicU64) -> bool {
    n <= SHOWN_LOGGED || (last != Some(value) && changes.fetch_add(1, Ordering::Relaxed) < SHOWN_CHANGES)
}

/// `bytes` as the log has them: two hex digits each, sixteen to a line,
/// each line after the RVA of its first.
pub(crate) fn hex(rva: usize, bytes: &[u8]) -> String {
    bytes
        .chunks(16)
        .enumerate()
        .map(|(i, line)| format!("\n  +{:#09x}: {}", rva + 16 * i, line.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")))
        .collect()
}
/// Milliseconds since the first time this was asked, and one more (so 0 is
/// "never" where it is kept).
fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    u64::try_from(START.get_or_init(std::time::Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX - 1) + 1
}

/// Whether an event at `now` lies in the window after the opening at
/// `opened` (both from [`now_ms`]; 0: none yet).
fn in_window(now: u64, opened: u64) -> bool {
    opened != 0 && now >= opened && now - opened <= EVENT_WINDOW_MS
}

/// The sets of words seen since an opening: whether `words` is new to
/// `seen` (and kept there), while fewer than [`EVENT_SETS`] were.
fn remember(seen: &mut Vec<[u32; EVENT_WORDS]>, words: [u32; EVENT_WORDS]) -> bool {
    if seen.len() >= EVENT_SETS || seen.contains(&words) {
        return false;
    }
    seen.push(words);
    true
}

/// When the pause menu last opened ([`now_ms`]), and how many times.
static OPENED_AT: AtomicU64 = AtomicU64::new(0);
static OPENINGS: AtomicU64 = AtomicU64::new(0);
/// The sets of words seen since the opening of that number.
static EVENTS_SEEN: std::sync::Mutex<(u64, Vec<[u32; EVENT_WORDS]>)> = std::sync::Mutex::new((0, Vec::new()));

/// `push rsi; push rdi; sub rsp, 0x38; lea rdi, [rsp+0x20]; mov rsi, rcx`.
const EVENT: Site =
    Site { rva: 0x27d_d320, bytes: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x8D, 0x7C, 0x24, 0x20, 0x48, 0x89, 0xCE], what: "the script events' dispatch" };
/// Of [`EVENT`], the whole instructions the hook moves (they name no address).
const EVENT_PROLOGUE: usize = 6;

/// The script event the confirmation's "yes" sends: the title's hash of
/// its name in small letters, `exit_game`.
const EXIT_GAME: u32 = 0xF352_993A;
/// Where the event lies in the dispatch's state: its channel at 0x20 and
/// the event's twelve bytes from 0x24 on. These four words are looked at
/// (the event's name is one of them) and nothing else of the state.
const EVENT_FROM: usize = 0x20;
const EVENT_WORDS: usize = 4;

/// The first of the three places whose bytes are not build 1.0.2.1's, by
/// `read` (an RVA and how many bytes; `None` if they are not in the image).
fn differing(read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Option<(&'static Site, Option<Vec<u8>>)> {
    [&MODE_CHECK, &SHOWN, &EVENT].into_iter().find_map(|site| {
        let found = read(site.rva, site.bytes.len());
        (found.as_deref() != Some(site.bytes)).then_some((site, found))
    })
}

/// Which of an event's words is [`EXIT_GAME`], if any.
fn exit_at(words: &[u32; EVENT_WORDS]) -> Option<usize> {
    words.iter().position(|word| *word == EXIT_GAME)
}

/// Whether `n` bytes at `rva` lie in an image of `size` bytes.
fn inside(rva: usize, n: usize, size: usize) -> bool {
    rva.checked_add(n).is_some_and(|end| end <= size)
}

/// A pointer the title could hold: in user space and aligned for a word.
fn pointer_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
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

/// Before the title's call at [`SHOWN`]: its value is seen, and made ours
/// ([`Mode`]).
unsafe extern "C" fn shown_called(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers, which it gives back to the title
    // (changed, if we change them) before the function called runs.
    let regs = unsafe { &mut *regs };
    let (title, object) = (regs.rdx, regs.rcx);
    let made = mode().made(title);
    if let Some(made) = made {
        regs.rdx = made;
    }
    let n = SHOWN_CALLS.fetch_add(1, Ordering::Relaxed) + 1;
    // (An opening of the pause menu: the events after it are logged.)
    OPENED_AT.store(now_ms(), Ordering::Relaxed);
    OPENINGS.store(n, Ordering::Relaxed);
    // (The pause list's "Sair do jogo": what is around these fields, once,
    // and the movies asked for after an opening, with the probe.)
    crate::pause_sair::opened(object);
    let last = SHOWN_LAST.swap(title.wrapping_add(1), Ordering::Relaxed).checked_sub(1);
    static CHANGES: AtomicU64 = AtomicU64::new(0);
    if !logged(n, title, last, &CHANGES) {
        return;
    }
    // The fields of the title's data store `pause_menu` the call is made on
    // (at +0xc, the byte the run before stored; this run's is stored by the
    // call, after us).
    // SAFETY: the fields the title's setter is about to write one byte of
    // (`add rcx, 0Ch`), read only if it can be a pointer.
    let fields = pointer_ok(object).then(|| unsafe { (object as *const [u8; 16]).read_unaligned() });
    // SAFETY: a plain query.
    let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    tracing::info!(
        run = n,
        thread,
        title = format_args!("{title:#x}"),
        title_low = format_args!("{:#04x}", title as u8),
        made = format_args!("{:#x}", made.unwrap_or(title)),
        object = format_args!("{object:#x}"),
        fields = format_args!("{fields:02x?}"),
        stored_before = format_args!("{:x?}", fields.map(|f| f[SHOWN_FIELD])),
        r8 = format_args!("{:#x}", regs.r8),
        r9 = format_args!("{:#x}", regs.r9),
        "exit item: the pause menu passed its value for the exit item (fields: pause_menu's +0..+0xf before the call; stored_before: its +0xc, what the run before stored)"
    );
}

/// Before the title hands a script event on: the exit event ends the title.
unsafe extern "C" fn event_entered(regs: *mut Regs) {
    // (Whether the pause menu's call ever runs is what the first run with
    // the player left open: said a few times as the events go by.)
    static EVENTS: AtomicU64 = AtomicU64::new(0);
    let seen = EVENTS.fetch_add(1, Ordering::Relaxed) + 1;
    if EVENTS_SAID.contains(&seen) {
        tracing::info!(
            events = seen,
            shown_runs = SHOWN_CALLS.load(Ordering::Relaxed),
            "exit item: script events seen so far, and how often the pause menu's call for its exit item ran"
        );
    }
    // (After an opening of the pause menu, its events are looked at even
    // with the item left hidden by us: they are only read and logged.)
    let opening = OPENINGS.load(Ordering::Relaxed);
    let watching = opening != 0 && opening <= EVENT_OPENINGS && in_window(now_ms(), OPENED_AT.load(Ordering::Relaxed));
    let ours = SHOWN_BY_US.load(Ordering::Relaxed);
    // (The pause list's entry of ours, once in the list, is looked for in
    // each event: `crate::pause_sair`.)
    let listening = crate::pause_sair::listening();
    if !ours && !watching && !listening {
        return;
    }
    // SAFETY: `callhook`'s saved registers; `rcx` is the function's first
    // argument, the dispatch's state.
    let state = unsafe { (*regs).rcx };
    if !pointer_ok(state) {
        return;
    }
    // SAFETY: the state of the dispatch this function is entered for: its
    // channel and its event, sixteen bytes from 0x20 on, which the function
    // goes on to read.
    let words = unsafe { ((state as usize + EVENT_FROM) as *const [u32; EVENT_WORDS]).read_unaligned() };
    if listening {
        crate::pause_sair::event(&words);
    }
    // (Never waits: an event the lock is busy for is not logged.)
    if watching && let Ok(mut seen) = EVENTS_SEEN.try_lock() {
        if seen.0 != opening {
            *seen = (opening, Vec::new());
        }
        if remember(&mut seen.1, words) {
            tracing::info!(
                opening,
                set = seen.1.len(),
                words = format_args!("{words:08x?}"),
                exit = exit_at(&words).is_some(),
                "exit item: a script event after the pause menu opened (each set of its four words once; the exit event is f352993a)"
            );
        }
    }
    let Some(at) = exit_at(&words) else {
        return;
    };
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::info!(
            shown_runs = SHOWN_CALLS.load(Ordering::Relaxed),
            word = format_args!("+{:#x}", EVENT_FROM + 4 * at),
            acted = ours,
            "exit item: the player chose to leave the game in the pause menu (the title's own item; acted=false: watch, nothing done)"
        );
    }
    // (In `watch` the title's own event is left to it.)
    if !ours {
        return;
    }
    // (Returns at once: the suspending, the wait for a save and the end are
    // on threads of their own. Later calls do nothing.)
    crate::modules::lifecycle::end_title("exit game chosen in the pause menu", Box::new(|| {}));
}

/// Shows the title's own exit item in the pause menu and ends the title
/// when it is confirmed, if the image is build 1.0.2.1 at the three places
/// this touches; otherwise changes nothing and warns.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    let mode = mode();
    if mode == Mode::Off {
        tracing::info!("exit item: off (LARP_EXIT_ITEM=0)");
        return;
    }
    // SAFETY: the caller's mapped image.
    let size = unsafe { image_size(base) };
    let read = |rva: usize, n: usize| {
        // SAFETY: inside the mapped image, whose headers gave its size.
        inside(rva, n, size).then(|| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec())
    };
    if let Some((site, found)) = differing(&read) {
        tracing::warn!(
            at = format_args!("{:#x}", PREFERRED + site.rva),
            found = format_args!("{found:02x?}"),
            expected = format_args!("{:02x?}", site.bytes),
            "exit item: {} differs (another build?): the pause menu is left as it is",
            site.what
        );
        return;
    }
    // `LARP_EXIT_ITEM_PROBE=1`: the title's code around the two places of
    // the pause menu and at the function called, to the log, once.
    if std::env::var("LARP_EXIT_ITEM_PROBE").is_ok_and(|v| v.trim() == "1") {
        let first = [("around the pause menu's check and call", MODE_CHECK.rva - 0x80, 0xE0), ("the function called", SHOWN_CALLEE, 0x100)];
        for (what, rva, n) in first.into_iter().chain(PROBE_MORE) {
            match read(rva, n) {
                Some(bytes) => tracing::info!("exit item: probe, {what}:{}", hex(rva, &bytes)),
                None => tracing::warn!("exit item: probe, {what}: not in the image"),
            }
        }
    }
    // The hook first: the item is not shown unless choosing it ends the
    // title; and the hook does nothing until the item is shown.
    // SAFETY: the caller's promise; whole instructions that name no address
    // (two pushes and a `sub rsp`), compared again by `hook_entry`.
    if let Err(e) = unsafe { callhook::hook_entry(base + EVENT.rva, &EVENT.bytes[..EVENT_PROLOGUE], event_entered) } {
        tracing::warn!(error = %e, "exit item: the hook was not placed: the pause menu is left as it is");
        return;
    }
    // SAFETY: the caller's promise; the five bytes of the call, which
    // `redirect_call` takes only if they call that function. The instruction
    // before it (`mov edx, r14d`) stays: our routine sees the title's value.
    match unsafe { callhook::redirect_call(base + SHOWN_CALL, base + SHOWN_CALLEE, shown_called) } {
        Ok(()) => {
            // (Watching alone changes nothing of the title's: neither does the event.)
            SHOWN_BY_US.store(mode != Mode::Watch, Ordering::Relaxed);
            tracing::info!(
                at = format_args!("{:#x}", PREFERRED + SHOWN_CALL),
                ?mode,
                "exit item: the pause menu's call for its exit item goes through us (LARP_EXIT_ITEM: 1 made 1, show0 made 0, flip, watch, 0 off); with a value made ours the exit event ends the title after its saves"
            );
        }
        Err(e) => tracing::warn!(error = %e, "exit item: the call was not redirected (the hook is placed and does nothing)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the false image begins (an RVA): just below the first place.
    const FROM: usize = MODE_CHECK.rva - 0x10;

    /// A false image from [`FROM`] on: zeros, with the two places of the
    /// pause menu as build 1.0.2.1 has them. (The third lies far from them:
    /// [`reader`] gives it apart.)
    fn image() -> Vec<u8> {
        let mut image = vec![0u8; 0x100];
        for site in [&MODE_CHECK, &SHOWN] {
            image[site.rva - FROM..site.rva - FROM + site.bytes.len()].copy_from_slice(site.bytes);
        }
        image
    }

    /// Reads `near` as the image from [`FROM`] on and `event` as the bytes at
    /// [`EVENT`]; nothing else is in the image.
    fn reader<'a>(near: &'a [u8], event: &'a [u8]) -> impl Fn(usize, usize) -> Option<Vec<u8>> + 'a {
        move |rva, n| {
            let (from, bytes) = if rva >= EVENT.rva { (EVENT.rva, event) } else { (FROM, near) };
            let at = rva.checked_sub(from)?;
            bytes.get(at..at.checked_add(n)?).map(<[u8]>::to_vec)
        }
    }

    #[test]
    fn the_three_places_of_the_expected_build_are_taken() {
        let image = image();
        assert!(differing(&reader(&image, EVENT.bytes)).is_none());
    }

    #[test]
    fn one_byte_off_at_any_place_is_refused_and_named() {
        for (site, at) in [(&MODE_CHECK, 0), (&MODE_CHECK, 6), (&SHOWN, 0), (&SHOWN, 7), (&EVENT, 0), (&EVENT, 13)] {
            let (mut image, mut event) = (image(), EVENT.bytes.to_vec());
            if site.rva == EVENT.rva {
                event[at] ^= 0x01;
            } else {
                image[site.rva - FROM + at] ^= 0x01;
            }
            let (named, found) = differing(&reader(&image, &event)).expect("a byte differs");
            assert_eq!(named.rva, site.rva, "{} +{at}", site.what);
            assert_eq!(found.as_deref().map(<[u8]>::len), Some(site.bytes.len()));
        }
    }

    #[test]
    fn an_image_too_short_for_a_place_is_refused() {
        let image = image();
        // (Up to the middle of the last place.)
        let (named, found) = differing(&reader(&image, &EVENT.bytes[..4])).expect("the last place is cut");
        assert_eq!(named.rva, EVENT.rva);
        assert_eq!(found, None);
        let empty: [u8; 0] = [];
        assert_eq!(differing(&reader(&empty, &empty)).map(|(site, _)| site.rva), Some(MODE_CHECK.rva));
        // The bounds `install` reads by.
        assert!(inside(0x10, 0x10, 0x20));
        assert!(!inside(0x10, 0x11, 0x20));
        assert!(!inside(usize::MAX, 2, usize::MAX));
        assert!(!inside(EVENT.rva, EVENT.bytes.len(), EVENT.rva + 4));
    }

    #[test]
    fn another_executable_altogether_is_refused() {
        let (image, event) = (vec![0xCCu8; 0x100], vec![0xCCu8; 0x40]);
        assert_eq!(differing(&reader(&image, &event)).map(|(site, _)| site.rva), Some(MODE_CHECK.rva));
        // One with the pause menu's places alike and another dispatch.
        assert_eq!(differing(&reader(&self::image(), &event)).map(|(site, _)| site.rva), Some(EVENT.rva));
    }

    #[test]
    fn the_call_redirected_is_the_one_compared_and_calls_the_function_named() {
        // `mov edx, r14d` is three bytes (44 89 F2) and stays; the call after
        // it is the one redirected, and it calls the function we name.
        assert_eq!(SHOWN.bytes[..3], [0x44, 0x89, 0xF2]);
        assert_eq!(SHOWN.bytes[3], 0xE8);
        let rel = i32::from_le_bytes([SHOWN.bytes[4], SHOWN.bytes[5], SHOWN.bytes[6], SHOWN.bytes[7]]);
        assert_eq!((SHOWN_CALL + 5).wrapping_add_signed(rel as isize), SHOWN_CALLEE);
        // The hook moves two pushes and a `sub rsp`: whole instructions.
        assert_eq!(EVENT.bytes[..EVENT_PROLOGUE], [0x56, 0x57, 0x48, 0x83, 0xEC, 0x38]);
        // The places do not overlap: the check lies before the flag.
        assert!(MODE_CHECK.rva + MODE_CHECK.bytes.len() <= SHOWN.rva);
    }

    #[test]
    fn only_the_exit_event_ends_the_title() {
        let mut words = [0u32; EVENT_WORDS];
        assert_eq!(exit_at(&words), None);
        words[1] = EXIT_GAME;
        assert_eq!(exit_at(&words), Some(1));
        let others = [0x5B5E_EFFEu32; EVENT_WORDS];
        assert_eq!(exit_at(&others), None, "another name");
        let mut near = [0u32; EVENT_WORDS];
        near[1] = EXIT_GAME ^ 1;
        assert_eq!(exit_at(&near), None);
        // The words looked at are the channel and the event, no more.
        assert_eq!((EVENT_FROM, EVENT_FROM + 4 * EVENT_WORDS), (0x20, 0x30));
    }

    #[test]
    fn the_switch_says_what_is_made_of_the_title_s_value() {
        assert_eq!(Mode::of(None), Mode::One);
        assert_eq!(Mode::of(Some("1")), Mode::One);
        assert_eq!(Mode::of(Some("")), Mode::One);
        assert_eq!(Mode::of(Some("0")), Mode::Off);
        assert_eq!(Mode::of(Some(" 0 ")), Mode::Off);
        assert_eq!(Mode::of(Some("watch")), Mode::Watch);
        assert_eq!(Mode::of(Some("show0")), Mode::Zero);
        assert_eq!(Mode::of(Some("flip")), Mode::Flip);
        for title in [0u64, 1, 0xFFFF_FFFF_0000_0000, 0x1234] {
            assert_eq!(Mode::Off.made(title), None);
            assert_eq!(Mode::Watch.made(title), None);
            assert_eq!(Mode::One.made(title), Some(1));
            assert_eq!(Mode::Zero.made(title), Some(0));
        }
        assert_eq!(Mode::Flip.made(0), Some(1));
        assert_eq!(Mode::Flip.made(1), Some(0));
        assert_eq!(Mode::Flip.made(0x1234), Some(0));
        // (Only the low byte is the argument: the rest is whatever was there.)
        assert_eq!(Mode::Flip.made(0xFFFF_FFFF_0000_0000), Some(1));
        // The title's values of 10/12: a stack address's leftovers over a 0.
        for title in [0x803f_eb00u64, 0x801f_ee00, 0x807f_eb00, 0x805f_ec00] {
            assert_eq!(Mode::Flip.made(title), Some(1), "{title:#x}");
            assert_eq!(Mode::Flip.made(title | 1), Some(0), "{title:#x}");
        }
    }

    #[test]
    fn the_events_after_an_opening_are_logged_each_set_once_and_bounded() {
        // The window: none before the first opening, then a while.
        assert!(!in_window(5_000, 0));
        assert!(in_window(1_000, 1_000));
        assert!(in_window(1_000 + EVENT_WINDOW_MS, 1_000));
        assert!(!in_window(1_001 + EVENT_WINDOW_MS, 1_000));
        assert!(!in_window(999, 1_000), "an opening after the event");
        assert!(now_ms() >= 1, "0 is never");
        // Each set of words once, and so many at most.
        let mut seen = Vec::new();
        assert!(remember(&mut seen, [1, 2, 3, 4]));
        assert!(!remember(&mut seen, [1, 2, 3, 4]));
        assert!(remember(&mut seen, [1, 2, 3, 5]));
        let more = (0..10 * EVENT_SETS as u32).filter(|i| remember(&mut seen, [0, 0, 0, 100 + i])).count();
        assert_eq!(more, EVENT_SETS - 2);
        assert_eq!(seen.len(), EVENT_SETS);
        assert!(!remember(&mut seen, [9, 9, 9, 9]), "full");
        // The exit event among them is told.
        assert_eq!(exit_at(&[0x10, EXIT_GAME, 0, 0]), Some(1));
        assert!(EVENT_OPENINGS >= 1 && EVENT_SETS >= 16);
    }

    #[test]
    fn the_probe_s_more_places_are_the_ones_read_by_hand() {
        // The setters around the one called hold it (16 bytes each).
        let (_, setters, n) = PROBE_MORE[1];
        assert!(setters <= SHOWN_CALLEE && SHOWN_CALLEE + 0x10 <= setters + n);
        // The code after the call: after it, and on past the probe's first
        // place (which ends 0x60 after the check).
        let (_, after, n) = PROBE_MORE[2];
        assert!(after > SHOWN_CALL + 5);
        assert!(after + n > MODE_CHECK.rva + 0x60);
        let (_, common, _) = PROBE_MORE[0];
        assert!(common < SHOWN_CALLEE);
        assert_eq!(SHOWN_FIELD, 0xc);
    }

    #[test]
    fn the_first_runs_are_logged_and_then_only_a_value_that_changes() {
        let changes = AtomicU64::new(0);
        assert!(logged(1, 0, None, &changes));
        assert!(logged(SHOWN_LOGGED, 0, Some(0), &changes));
        assert!(!logged(SHOWN_LOGGED + 1, 0, Some(0), &changes));
        assert_eq!(changes.load(Ordering::Relaxed), 0, "the first runs and the unchanged count no change");
        assert!(logged(SHOWN_LOGGED + 1, 1, Some(0), &changes));
        assert!(logged(1_000_000, 0, Some(1), &changes));
        // A value that keeps changing is logged a bounded number of times.
        let said = (0..10 * SHOWN_CHANGES).filter(|i| logged(SHOWN_LOGGED + 2 + i, i % 2, Some((i + 1) % 2), &changes)).count() as u64;
        assert_eq!(said, SHOWN_CHANGES - 2);
        assert!(EVENTS_SAID.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn code_is_written_to_the_log_sixteen_bytes_to_a_line_after_its_place() {
        let bytes: Vec<u8> = (0u8..18).collect();
        assert_eq!(
            hex(0x235_6c1f, &bytes),
            "\n  +0x2356c1f: 00 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f\n  +0x2356c2f: 10 11"
        );
        assert_eq!(hex(0, &[]), "");
        // The probe's first place begins inside the image, before the check.
        assert_eq!(MODE_CHECK.rva - 0x80 + 0xE0, MODE_CHECK.rva + 0x60);
    }

    #[test]
    fn a_state_that_is_no_pointer_is_not_read() {
        assert!(!pointer_ok(0));
        assert!(!pointer_ok(0x10));
        assert!(!pointer_ok(0x1_4000_0001));
        assert!(!pointer_ok(u64::MAX));
        assert!(pointer_ok(0x1_4000_0000));
    }
}
