//! FAVELA's splash screen: a small window with the user's picture while the
//! pipelines of earlier runs are made, and the game's window only after it.
//!
//! The title runs behind it as before, its input held until every listed
//! pipeline is made (`crate::pipeline::make`, `progress`). Here only what is
//! seen changes: the title's windows are hidden ([`hide`]) with the window
//! manager's cloak, which leaves them visible to the title, the swap chain and
//! frame generation, and they are shown ([`reveal`]) when the title gets its
//! input and has presented a frame. The screen then grows over the game's
//! window, which is shown under it, and fades.
//!
//! Whatever goes wrong, the game is shown: if the screen's thread ends, if no
//! list is queued in the first part ([`NO_COUNT`]), if no frame comes
//! ([`NO_FRAME`]), and for the user with Esc held for two seconds (a short
//! Esc minimizes the screen and the preparation goes on;
//! `LARP_SPLASH_ESC=mostrar`: at once, as before). Never by the time it
//! takes: a slow PC may take long, and the game is not shown half made.
//!
//! A first run of a cache has two parts (`crate::prep`). The first is the
//! list of earlier runs (none: the title's menu batch, some 60,000
//! pipelines); the second comes after the start is pressed, when the title's
//! render phases create some 23,000 more and wait for them. The screen then
//! comes back over the game's windows before the title creates them
//! ([`second_batch_counting`], from the detour of the phases), counts them
//! ([`second_batch`]), and goes when [`second_batch_done`] says so, at the
//! game's second frame after it. A warm cache has one part only.
//!
//! FAVELA (16/12/2026): the preparation is drawn inside the game's own window
//! wherever it can be: the card ([`card_on`], `LARP_PREP_IN_GAME=0`: the screen
//! alone, as before). The same picture as the screen (`screen::Painter` draws
//! it with the screen's own code, at the size of the swap chain's buffers, on
//! a thread of ours, `larp-card`) is laid over every frame the title presents
//! (`crate::overlay`, `crate::menu::draw::record_card`): no present of ours,
//! no window, no cloak, no focus taken, so frame generation, Reflex and HDR
//! see the title's frames as ever and the game's window never goes away. The
//! title still presents while it is held (the hold keeps its input, and in the
//! second part its wait runs on a thread that does not present: some 60
//! frames a second of a nearly black load screen, in the logs of 13/12).
//!
//! * The second part: [`second_batch_counting`] / [`second_batch`] put the card
//!   up over the game where its window is presenting; the count, the time
//!   left, Esc and the button of the limit on the processor as on the screen
//!   (`larp-card` reads the keys while the game's window is in front: a short
//!   Esc minimizes it, Esc held for two seconds takes the card away and the
//!   title still waits). When the batch is made, the card fades over the
//!   game's second frame after it, as the screen did.
//! * The first part: before the title has a window, the small screen in the
//!   middle as before; once the card was on two frames of the game's (cloaked
//!   under the screen), the screen grows over the game's window, shows it with
//!   the card on it ([`Leave::InGame`]), and fades; the card stays until the
//!   title has its input. Only where it is worth it ([`card_worth_it`]): with
//!   one part (a warm cache) and little to make, the small screen stays to the
//!   end, one passage as before.
//! * No frame of the game's for three seconds (a hitch, the title making
//!   pipelines on its own thread, its swap chain made again): the screen
//!   covers the game for that gap only, and hands the window back to the card
//!   once frames come again ([`card_gap`]; after three gaps in a part, for
//!   good).
//! * Whatever else goes wrong with the card, the screen for the rest of the
//!   part: frames without the card, or no picture of it ([`card_check`]), and
//!   the screen (made right: it covers the game's monitor in its own pixels,
//!   opaque from its first frame, the game hidden only once it is painted)
//!   takes its place.
//! * The game's button flashes when it is ready if it is not in front (or
//!   minimized), as when the screen showed it; never when the first part's
//!   screen hands the window to the card.
//!
//! `LARP_SPLASH=0` leaves it out. `LARP_SPLASH_IMAGE` names the picture, a PNG
//! read when the screen opens; none is part of this repository or program.
//!
//! The screen is light on the PC while it is up (10/12/2026: with it in
//! front the desktop and the mouse felt slow, minimized they did not): it
//! is painted again only when what it shows changes ([`repaint_due`]), and
//! then only the band of the text and the bar ([`band`]); it is a layered
//! window only while it fades in and from the moment it leaves
//! (`LARP_SPLASH_LAYERED=keep`: throughout, as before); the title's keys
//! are not read while it covers the game (`larp-hle`'s `gameinput`); and with `LARP_SPLASH_HEADROOM` the pipeline
//! workers leave the fastest cores to the PC while it is in front. The log
//! says what is in front when that changes, with the pipelines made a
//! second until then, and at the end what painting it cost.
//!
//! To the user it is one window: the screen has the game's icon
//! (`crate::icon`), and the taskbar has one button at any time ([`Buttons`]):
//! the screen's while it covers the game, with the game's name once its
//! window has one, the game's windows' taken away meanwhile; when the game is
//! shown they get theirs back and the screen's goes.
//!
//! Adapted from the screen of our engine before this one (its `preload.rs`, of
//! 02/12/2026), GPL-3.0-or-later as this repository.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

/// How long the screen takes to show, to grow over the game's window, what it
/// stays over it for the game's picture to come, and to fade.
const SHOW: Duration = Duration::from_millis(240);
const GROW: Duration = Duration::from_millis(420);
const STAY: Duration = Duration::from_millis(80);
const FADE: Duration = Duration::from_millis(260);
/// Over the game's window (the second part, and the card) it stays a little
/// longer over the game's first frames. (It does not fade in there: whole
/// from its first frame since 16/12, the desktop never seen through it.)
const STAY_P2: Duration = Duration::from_millis(150);

/// With no count of pipelines for this long in the first part, the game is
/// shown as it is (in the second, no count is normal while the title
/// creates its phases).
const NO_COUNT: Duration = Duration::from_secs(180);
/// The longest wait for a frame once the title has its input.
const NO_FRAME: Duration = Duration::from_secs(8);
/// How long Esc is held to show the game.
const ESC_HOLD: Duration = Duration::from_secs(2);

/// The screen's window; 0 while there is none.
static SCREEN: AtomicIsize = AtomicIsize::new(0);
/// The title's windows hidden now; `None` when none is to be hidden (before
/// the screen opens and once the game is shown).
static HIDDEN: Mutex<Option<Vec<isize>>> = Mutex::new(None);
/// Whether [`HIDDEN`] is a list: for those who ask often.
static COVERING: AtomicBool = AtomicBool::new(false);
/// Pipelines made, of how many, and the seconds left (`u64::MAX`: not known).
static MADE: AtomicU64 = AtomicU64::new(0);
static TOTAL: AtomicU64 = AtomicU64::new(0);
static LEFT_S: AtomicU64 = AtomicU64::new(u64::MAX);
/// When the title got its input in this part; `None` while a part loads.
static READY: Mutex<Option<Instant>> = Mutex::new(None);
/// The window of the first frame presented after it.
static GAME: AtomicIsize = AtomicIsize::new(0);
/// The part being loaded: 1, or 2 for the batch after the start is pressed.
static PART: AtomicU8 = AtomicU8::new(1);
/// Whether this is the first opening of the cache (no list of earlier runs):
/// the load has two parts and the screen says so.
static COLD: AtomicBool = AtomicBool::new(false);
/// Every window of the title seen by [`hide`] or [`presented`], to cover again.
static KNOWN: Mutex<Vec<isize>> = Mutex::new(Vec::new());
/// The window of the last frame presented (to tell a new one).
static LAST_SEEN: AtomicIsize = AtomicIsize::new(0);
/// The samples of the count for the time left, cleared at each part.
static SAMPLES: Mutex<VecDeque<(Instant, u64)>> = Mutex::new(VecDeque::new());
/// The menu's hint starts once, when the title first has its input.
static HINT_ONCE: Once = Once::new();
/// The taskbar's buttons while the screen is up (see [`Buttons`]).
static BUTTONS: Mutex<Buttons> = Mutex::new(Buttons::new());
/// A window of the title's was hidden since the last tick: its button is
/// taken at the next.
static BUTTONS_ASKED: AtomicBool = AtomicBool::new(false);
/// The screen of the second part was opened before the title created it
/// ([`second_batch_counting`]).
static P2_EARLY: AtomicBool = AtomicBool::new(false);
/// The second part's screen is up and the title still creates its phases:
/// the count grows as it does, with no time left yet.
static COUNTING: AtomicBool = AtomicBool::new(false);
/// Frames presented since the title got its input in this part, until the
/// game's is taken ([`takes_game`]).
static FRAMES_SINCE_READY: AtomicU8 = AtomicU8::new(0);
/// Milliseconds from the title's input to the frame the game is shown with;
/// `u64::MAX` before it.
static HANDOFF_MS: AtomicU64 = AtomicU64::new(u64::MAX);
/// Esc is held now (the screen says to keep holding it).
static ESC_HELD: AtomicBool = AtomicBool::new(false);
/// When the part being loaded began, for the time gone by the card says
/// (the screen has its own).
static PART_OPENED: Mutex<Option<Instant>> = Mutex::new(None);

// ---------------------------------------------------------------------------
// The card: the preparation drawn inside the game's window (module doc).

/// Where the card is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Card {
    /// Not drawn.
    Off = 0,
    /// Drawn over every frame, the title held.
    Up = 1,
    /// Fading over the game's frames, the title let go.
    Fading = 2,
}

static CARD: AtomicU8 = AtomicU8::new(Card::Off as u8);

fn card_now() -> Card {
    match CARD.load(Ordering::Acquire) {
        1 => Card::Up,
        2 => Card::Fading,
        _ => Card::Off,
    }
}

/// The card's picture as the present lays it (see [`CardPicture`]); kept
/// from one part to the next, so that the second part's card shows from its
/// first frame.
static CARD_PICTURE: Mutex<Option<Arc<CardPicture>>> = Mutex::new(None);
/// Whether [`CARD_PICTURE`] has a picture (read without its lock).
static CARD_HAS_PICTURE: AtomicBool = AtomicBool::new(false);
/// The picture the present laid last, its own copy (the present and the
/// pacer of frame generation only): laid again when `larp-card` holds
/// [`CARD_PICTURE`] at that moment, so that no frame goes without the card.
static CARD_LAST: Mutex<Option<Arc<CardPicture>>> = Mutex::new(None);
/// The screen covers the game because its frames stopped for a while (not
/// a failure of the card's): the card takes the game's window back from it
/// once frames come again ([`presented`], `Leave::InGame`).
static CARD_GAP_COVER: AtomicBool = AtomicBool::new(false);
/// How many times in this part the screen took the card's place for a gap
/// in the frames.
static CARD_GAPS: AtomicU32 = AtomicU32::new(0);
/// The screen that ends now hands the game's window to the card (not to the
/// game ready): the game is not put in front nor its button flashed for it,
/// that is said when it is ready ([`ready`]).
static HANDED_TO_CARD: AtomicBool = AtomicBool::new(false);
/// When the card went up in this part, and when it began to fade.
static CARD_SINCE: Mutex<Option<Instant>> = Mutex::new(None);
static CARD_FADE_AT: Mutex<Option<Instant>> = Mutex::new(None);
/// Presents with the card drawn since it went up; presents in a row without
/// it while it had a picture.
static CARD_FRAMES: AtomicU32 = AtomicU32::new(0);
static CARD_MISSES: AtomicU32 = AtomicU32::new(0);
/// The card was recorded into the frame being presented
/// (`crate::overlay`); read and cleared at its present ([`presented`]).
static CARD_DRAWN: AtomicBool = AtomicBool::new(false);
/// No card again in this part: the user took it away (Esc held), or it
/// could not be (then the screen came instead).
static CARD_REFUSED: AtomicBool = AtomicBool::new(false);
/// `larp-card` runs.
static CARD_THREAD: AtomicBool = AtomicBool::new(false);
/// When the last frame was presented (nanoseconds from [`epoch`]; 0: never).
static LAST_PRESENT_NS: AtomicU64 = AtomicU64::new(0);
/// The swap chain's buffers as the last present had them: width and height
/// (high and low halves), and their format (a `DXGI_FORMAT`).
static OUTPUT: AtomicU64 = AtomicU64::new(0);
static OUTPUT_FORMAT: AtomicI32 = AtomicI32::new(0);

/// Presents with the card drawn before the screen of the first part hands
/// the game's window over to it.
const CARD_FRAMES_TO_HAND: u32 = 2;
/// The longest the card waits for a frame of the game's, for its first
/// picture, and the most presents in a row without it, before the screen
/// takes its place ([`card_check`]). A gap in the frames (a hitch, the title
/// making pipelines on its own thread, its swap chain made again) is no
/// failure: the screen covers the game only for it, and gives the window
/// back to the card when frames come again, up to [`CARD_MOST_GAPS`] times
/// in a part.
const CARD_NO_PRESENT: Duration = Duration::from_secs(3);
const CARD_NO_PICTURE: Duration = Duration::from_secs(3);
const CARD_MOST_MISSES: u32 = 30;
const CARD_MOST_GAPS: u32 = 3;
/// With one part only (a warm cache), the first part is handed to the card
/// only if this much is left to make (else the small screen until it is
/// ready, one passage as before).
const CARD_WORTH_S: u64 = 8;
/// A frame presented this long ago still counts as the game presenting,
/// for the card to go up ([`card_eligible`]).
const CARD_RECENT: Duration = Duration::from_millis(500);
/// The card's band is painted again at most this often (each paint is an
/// upload of the band to the card, a few megabytes at 4K).
const CARD_PAINT_GAP: Duration = Duration::from_millis(50);

/// The card as `larp-card` drew it for the present: the whole picture (the
/// screen at the size of the swap chain's buffers), drawn again only for a
/// new size, and the band that changes as it loads (`band`), drawn again
/// when what it says changes. RGBA, opaque, rows top to bottom. Each is
/// numbered: the present sends to the card only what it does not have.
#[derive(Debug)]
pub(crate) struct CardPicture {
    pub(crate) size: (u32, u32),
    pub(crate) full_number: u64,
    pub(crate) full: Arc<Vec<u8>>,
    pub(crate) band_number: u64,
    pub(crate) band_at: (u32, u32),
    pub(crate) band_size: (u32, u32),
    pub(crate) band: Vec<u8>,
}

fn epoch() -> Instant {
    static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// `LARP_PREP_IN_GAME`: the preparation drawn inside the game's window
/// (default on); `0`: the screen alone, as before 16/12/2026.
fn in_game() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse_in_game(std::env::var("LARP_PREP_IN_GAME").ok().as_deref()))
}

fn parse_in_game(value: Option<&str>) -> bool {
    value.is_none_or(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "no" | "tela"))
}

/// The swap chain's buffers at this present: `width` by `height` of `format`
/// (the host, at each present: the card is drawn at that size).
pub(crate) fn output(width: u32, height: u32, format: i32) {
    OUTPUT.store((u64::from(width) << 32) | u64::from(height), Ordering::Relaxed);
    OUTPUT_FORMAT.store(format, Ordering::Relaxed);
}

fn output_now() -> (u32, u32) {
    let v = OUTPUT.load(Ordering::Relaxed);
    ((v >> 32) as u32, v as u32)
}

/// How long ago the last frame was presented; `None` before any.
fn since_present() -> Option<Duration> {
    let at = LAST_PRESENT_NS.load(Ordering::Relaxed);
    (at != 0).then(|| epoch().elapsed().saturating_sub(Duration::from_nanos(at)))
}

/// Whether the card is drawn over the game (up or fading).
pub fn card_up() -> bool {
    card_now() != Card::Off
}

/// Whether the game is loading under something of ours: the screen covers
/// it, or the card is up over it (not once it fades: the title has its
/// input then).
pub fn up() -> bool {
    covering() || card_now() == Card::Up
}

/// Whether the title's input is held by the loading: what the game's input
/// asks (`larp-hle`'s `gameinput`). The same as [`up`].
pub fn holds_input() -> bool {
    up()
}

/// Why the card cannot go up now, if it cannot: `switch` is
/// `LARP_PREP_IN_GAME`; `window`, whether there is a swap chain's window;
/// `since_present`, the last frame's age; `format`, whether the card can be
/// drawn into the swap chain's buffers; `amd`, whether AMD's swap chain
/// presents (it takes only opaque copies, `crate::fsrfg`); `refused`,
/// whether it was taken away in this part.
fn card_eligible(switch: bool, window: bool, since_present: Option<Duration>, format: bool, amd: bool, refused: bool) -> Result<(), &'static str> {
    if !switch {
        return Err("LARP_PREP_IN_GAME=0");
    }
    if refused {
        return Err("taken away in this part");
    }
    if !window {
        return Err("no swap chain yet");
    }
    if since_present.is_none_or(|d| d > CARD_RECENT) {
        return Err("the game presents no frame now");
    }
    if !format {
        return Err("the swap chain's format is not one the card is drawn in");
    }
    if amd {
        return Err("AMD's swap chain presents (LARP_FSR_FG_PROXY)");
    }
    Ok(())
}

/// What the card does at a look of `larp-card`'s, up for `up_for`: whether it
/// has a picture, the last frame's age, the presents in a row without it,
/// and whether the game's window is minimized (it presents nothing then,
/// and that is no fault).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardCheck {
    Keep,
    /// The screen takes its place for the rest of the part, for this reason.
    Screen(&'static str),
    /// The game presents no frame: the screen covers it until frames come
    /// again, then the card has the window back.
    Gap,
}

fn card_check(up_for: Duration, picture: bool, since_present: Option<Duration>, misses: u32, minimized: bool) -> CardCheck {
    if !picture && up_for >= CARD_NO_PICTURE {
        return CardCheck::Screen("no picture of the card came");
    }
    if minimized {
        return CardCheck::Keep;
    }
    if up_for >= CARD_NO_PRESENT && since_present.is_none_or(|d| d >= CARD_NO_PRESENT) {
        return CardCheck::Gap;
    }
    if misses >= CARD_MOST_MISSES {
        return CardCheck::Screen("frames were presented without the card");
    }
    CardCheck::Keep
}

/// Whether the first part is worth handing to the card: an opening of
/// `parts` parts, with `left_s` seconds left to make (`u64::MAX`: not known
/// yet). A first opening always; a warm one only when there is still a
/// while to wait, else its small screen stays to the end (one passage).
fn card_worth_it(parts: u8, left_s: u64) -> bool {
    parts >= 2 || (left_s != u64::MAX && left_s >= CARD_WORTH_S)
}

/// The card's alpha `since` it began to fade: whole while it stays over the
/// game's first frames, then eased to nothing; `None` once faded.
fn card_alpha(since: Duration) -> Option<f32> {
    let t = since.saturating_sub(STAY_P2).as_secs_f32() / FADE.as_secs_f32();
    (t < 1.0).then(|| 1.0 - ease(t))
}

/// Puts the card up for `part`, if it can be (it then stays until the title
/// has its input and the game's frame came, [`presented`]). Whether it is up.
fn card_on(part: u8) -> bool {
    if card_up() {
        return true;
    }
    let format = crate::overlay::supports(OUTPUT_FORMAT.load(Ordering::Relaxed));
    let eligible = card_eligible(
        in_game(),
        crate::host::shown_in() != 0,
        since_present(),
        format,
        crate::fsrfg::proxy(),
        CARD_REFUSED.load(Ordering::Acquire),
    );
    if let Err(why) = eligible {
        tracing::info!(part, why, "splash: the preparation is not drawn in the game's window; the screen instead");
        return false;
    }
    *CARD_SINCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    *CARD_FADE_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    CARD_FRAMES.store(0, Ordering::Relaxed);
    CARD_MISSES.store(0, Ordering::Relaxed);
    CARD_DRAWN.store(false, Ordering::Relaxed);
    CARD.store(Card::Up as u8, Ordering::Release);
    let (w, h) = output_now();
    tracing::info!(part, width = w, height = h, format = OUTPUT_FORMAT.load(Ordering::Relaxed), "splash: the preparation is drawn in the game's own window (the card; LARP_PREP_IN_GAME=0: the screen)");
    card_thread();
    true
}

/// Takes the card away at once (no fade), for `why`.
fn card_off(why: &str) {
    if CARD.swap(Card::Off as u8, Ordering::AcqRel) != Card::Off as u8 {
        tracing::info!(why, "splash: the card is taken away");
    }
}

/// The card to lay over the frame being recorded (`crate::overlay`): its
/// picture and its alpha; `None` when there is none to lay.
pub(crate) fn card_frame() -> Option<(Arc<CardPicture>, f32)> {
    let alpha = match card_now() {
        Card::Off => return None,
        Card::Up => 1.0,
        Card::Fading => {
            let since = CARD_FADE_AT.lock().unwrap_or_else(|e| e.into_inner()).map_or(Duration::MAX, |at| at.elapsed());
            match card_alpha(since) {
                Some(a) => a,
                None => {
                    if CARD.compare_exchange(Card::Fading as u8, Card::Off as u8, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                        tracing::info!("splash: the card faded; the game is seen");
                    }
                    return None;
                }
            }
        }
    };
    // Never waited for: the picture of the frame before, if `larp-card` is putting one.
    let picture = match CARD_PICTURE.try_lock() {
        Ok(guard) => {
            let picture = guard.clone();
            drop(guard);
            let picture = picture?;
            // The present's own copy; the one it replaces is let go once unlocked.
            let old = CARD_LAST.lock().unwrap_or_else(|e| e.into_inner()).replace(picture.clone());
            drop(old);
            picture
        }
        Err(_) => CARD_LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()?,
    };
    Some((picture, alpha))
}

/// The card's picture is now `picture` (none: let go). The one it replaces
/// is let go after the lock (it may be megabytes), and the present's copy
/// too when there is none.
fn set_card_picture(picture: Option<Arc<CardPicture>>) {
    let none = picture.is_none();
    let old = std::mem::replace(&mut *CARD_PICTURE.lock().unwrap_or_else(|e| e.into_inner()), picture);
    CARD_HAS_PICTURE.store(!none, Ordering::Release);
    drop(old);
    if none {
        let last = CARD_LAST.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(last);
    }
}

/// The card was recorded into the frame about to be presented.
pub(crate) fn card_recorded() {
    CARD_DRAWN.store(true, Ordering::Relaxed);
}

/// Starts `larp-card` if it does not run.
fn card_thread() {
    if CARD_THREAD.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new().name("larp-card".into()).spawn(|| {
        loop {
            let crashed = std::panic::catch_unwind(card_loop).is_err();
            if crashed {
                card_fallback("the card's thread panicked");
            }
            CARD_THREAD.store(false, Ordering::Release);
            // Up again between its last look and now: it goes on.
            if !card_up() || CARD_THREAD.swap(true, Ordering::AcqRel) {
                break;
            }
        }
    });
    if spawned.is_err() {
        CARD_THREAD.store(false, Ordering::Release);
        card_fallback("no thread for the card");
    }
}

/// The card could not be kept: it goes, and the screen covers the game in
/// its place while the title is still held.
fn card_fallback(why: &'static str) {
    let part = PART.load(Ordering::Acquire);
    CARD_REFUSED.store(true, Ordering::Release);
    CARD_GAP_COVER.store(false, Ordering::Release);
    let was = card_now();
    card_off(why);
    tracing::warn!(part, why, "splash: the card goes; the screen covers the game in its place");
    if was != Card::Up || seen() || covering() || ready_at().is_some() || !on() {
        return;
    }
    let made = cover_game(part);
    tracing::info!(part, shown = made, "splash: the screen in place of the card");
}

/// The game presents no frame while the card is up: the screen covers it
/// for now (the card is not refused), and the card has the window back once
/// frames come again ([`presented`]); after [`CARD_MOST_GAPS`] such gaps in
/// a part, for good ([`card_fallback`]).
fn card_gap() {
    let gaps = CARD_GAPS.fetch_add(1, Ordering::AcqRel) + 1;
    if gaps > CARD_MOST_GAPS {
        card_fallback("the game presents no frame, again and again");
        return;
    }
    let part = PART.load(Ordering::Acquire);
    let was = card_now();
    card_off("the game presents no frame");
    if was != Card::Up || seen() || covering() || ready_at().is_some() || !on() {
        return;
    }
    CARD_GAP_COVER.store(true, Ordering::Release);
    let made = cover_game(part);
    if !made {
        CARD_GAP_COVER.store(false, Ordering::Release);
    }
    tracing::warn!(part, gaps, shown = made, "splash: the game presents no frame: the screen covers it until frames come again, then the card has the window back");
}

/// `larp-card`: the card's picture, its watch, and while no screen is up
/// what the screen's thread does (the journal, the PC kept awake, the
/// battery, the taskbar's progress, the keys).
fn card_loop() {
    taskbar::here();
    let mut painter = screen::Painter::new();
    let mut keys = CardKeys::default();
    let mut awake = false;
    let mut progress: Option<taskbar::Progress> = None;
    let mut power_looked: Option<Instant> = None;
    let mut progress_on: isize = 0;
    loop {
        if !card_up() {
            // A stretch of the card ended: what it held is let go.
            if awake {
                awake = false;
                screen::keep_awake(false);
            }
            if progress_on != 0 {
                taskbar::progress(progress_on, taskbar::Progress::None);
                (progress_on, progress) = (0, None);
            }
            ESC_HELD.store(false, Ordering::Relaxed);
            // Between the two parts of a first opening the thread waits, its
            // picture kept: the second part's card is on the game from its
            // first frames, with what it says, not a picture to be made.
            if card_waits_for_part2() {
                screen::wait_pumping(Duration::from_millis(100));
                continue;
            }
            break;
        }
        // (The taskbar's object lives in this thread's apartment: its messages are served while it waits.)
        screen::wait_pumping(Duration::from_millis(16));
        let state = card_now();
        let now = Instant::now();
        let game = crate::host::shown_in();
        let minimized = game != 0 && screen::iconic(game);
        if state == Card::Up {
            let up_for = CARD_SINCE.lock().unwrap_or_else(|e| e.into_inner()).map_or(Duration::ZERO, |at| at.elapsed());
            let picture = CARD_HAS_PICTURE.load(Ordering::Acquire);
            match card_check(up_for, picture, since_present(), CARD_MISSES.load(Ordering::Relaxed), minimized) {
                CardCheck::Keep => {}
                CardCheck::Screen(why) => {
                    card_fallback(why);
                    continue;
                }
                CardCheck::Gap => {
                    card_gap();
                    continue;
                }
            }
        } else if CARD_FADE_AT.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|at| at.elapsed() > Duration::from_secs(3)) {
            // Fading with no frame to fade over: done all the same.
            card_off("faded with no frame presented");
            continue;
        }
        let opened = PART_OPENED.lock().unwrap_or_else(|e| e.into_inner()).or(*CARD_SINCE.lock().unwrap_or_else(|e| e.into_inner())).unwrap_or(now);
        if let Some(picture) = painter.step(output_now(), opened) {
            set_card_picture(Some(picture));
        }
        // While a screen is up (the first part's, before it hands over), its thread does the rest.
        if seen() {
            continue;
        }
        crate::prep::tick();
        let keep = state == Card::Up && crate::prep::keeps_awake();
        if keep != awake {
            awake = keep;
            screen::keep_awake(keep);
        }
        if power_looked.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(5)) {
            power_looked = Some(now);
            crate::prep::set_notice(crate::prep::Notice::OnBattery, state == Card::Up && screen::on_battery());
        }
        if game != 0 {
            let (made, total) = (MADE.load(Ordering::Relaxed), TOTAL.load(Ordering::Relaxed));
            let p = match taskbar::Progress::of(state != Card::Up || ready_at().is_some(), made, total) {
                taskbar::Progress::Share(share) if crate::prep::notice(crate::prep::Notice::BigShader) => taskbar::Progress::Paused(share),
                other => other,
            };
            if progress != Some(p) || progress_on != game {
                progress = Some(p);
                progress_on = game;
                taskbar::progress(game, p);
            }
        }
        if state == Card::Up && ready_at().is_none() && game != 0 && !minimized {
            keys.look(now, game);
        } else {
            ESC_HELD.store(false, Ordering::Relaxed);
        }
    }
    drop(painter);
    // Nothing more to lay: the picture's memory goes.
    set_card_picture(None);
    taskbar::end();
}

/// Whether the card's thread waits for the second part (between the two
/// parts of a first opening).
fn card_waits_for_part2() -> bool {
    PART.load(Ordering::Acquire) == 1
        && crate::prep::parts() >= 2
        && matches!(crate::prep::stage(), crate::prep::Stage::Part1 | crate::prep::Stage::Handoff | crate::prep::Stage::Between)
}

/// The keys of the card, read while the game's window is in front: Esc as on
/// the screen (a short press minimizes the game's window, held it takes the
/// card away; `LARP_SPLASH_ESC=mostrar`, the first press takes it away; the
/// title still waits), and the arrows, C and a click on its button for the
/// limit on the processor.
#[derive(Debug, Default)]
struct CardKeys {
    esc: Esc,
    /// The arrows, C and the left button, down at the last look.
    down: [bool; 4],
}

impl CardKeys {
    fn look(&mut self, now: Instant, game: isize) {
        const KEYS: [i32; 4] = [0x25, 0x27, 0x43, 0x01];
        let front = screen::front_is(game);
        let pressed: [bool; 4] = std::array::from_fn(|i| front && screen::key_down(KEYS[i]));
        let edges: [bool; 4] = std::array::from_fn(|i| pressed[i] && !self.down[i]);
        self.down = pressed;
        let esc_down = front && screen::key_down(0x1b);
        let does = self.esc.look(now, esc_down, esc_mode());
        ESC_HELD.store(self.esc.held(now), Ordering::Relaxed);
        match does {
            EscDoes::Minimize => {
                tracing::info!("splash: Esc on the card: the game's window is minimized, the shaders go on being prepared");
                screen::minimize(game);
            }
            EscDoes::Reveal => {
                CARD_REFUSED.store(true, Ordering::Release);
                card_off(if esc_mode() == EscMode::Show {
                    "Esc (LARP_SPLASH_ESC=mostrar): the user's choice; the title still waits for its pipelines"
                } else {
                    "Esc held: the user's choice; the title still waits for its pipelines"
                });
            }
            EscDoes::Nothing => {}
        }
        if edges[0] || edges[1] || edges[2] {
            cpu_press(!edges[0]);
        }
        if edges[3]
            && let Some((x, y)) = screen::cursor_in(game, output_now())
        {
            let (w, h) = output_now();
            if on_cpu_button(x, y, w as i32, h as i32) {
                cpu_press(true);
            }
        }
    }
}

/// How soon the game's windows' buttons are taken again after one of them
/// came or was put in front (the taskbar adds a button when a window is
/// shown or activated, a little after), and how often in any case while the
/// screen covers the game.
const BUTTON_AGAIN: Duration = Duration::from_millis(300);
const BUTTON_EVERY: Duration = Duration::from_millis(1500);

/// Which of our windows has the taskbar's button: one at any time. While the
/// screen covers the game it is the screen's: the screen is what is seen, it
/// has the game's icon, and clicking it or choosing it with Alt+Tab brings
/// it; the game's windows, cloaked under it, have theirs taken away (they
/// are shown and activated as the title wants, and the taskbar would give
/// them one; a cloaked window's button brings nothing to see). When the game
/// is shown they get theirs back and the screen's goes. Only what to do is
/// decided here; the screen's thread does it (`screen::buttons`, [`reveal`]).
#[derive(Debug)]
struct Buttons {
    /// The game's windows whose button was taken.
    taken: Vec<isize>,
    /// When they were last taken.
    last: Option<Instant>,
    /// When to take them again, soon after one came or was put in front.
    again: Option<Instant>,
    /// The window in front at the last tick.
    front: isize,
    /// The name on the screen's button (the game's window's).
    name: String,
    /// Given back: the game is shown, nothing more is taken.
    given_back: bool,
}

/// What the screen's thread does at a tick for the taskbar.
#[derive(Debug, Default, PartialEq)]
struct ButtonWork {
    /// The game's windows whose button to take away now.
    take: Vec<isize>,
    /// The game's window was just put in front: the screen goes above it
    /// (not activated), so that it stays what is seen and clicked.
    raise: bool,
}

impl Buttons {
    const fn new() -> Buttons {
        Buttons { taken: Vec::new(), last: None, again: None, front: 0, name: String::new(), given_back: false }
    }

    /// A tick at `now` while the screen covers `hidden` (the game's windows):
    /// `asked` when one was hidden since the last; `front` the window in
    /// front (0: none).
    fn tick(&mut self, now: Instant, hidden: &[isize], asked: bool, front: isize) -> ButtonWork {
        let mut work = ButtonWork::default();
        if self.given_back {
            return work;
        }
        let came_front = front != 0 && front != self.front && hidden.contains(&front);
        self.front = front;
        work.raise = came_front;
        // A window not taken yet (new, or one that was just shown) goes at once too.
        let fresh = asked || came_front || hidden.iter().any(|w| !self.taken.contains(w));
        if fresh {
            self.again = Some(now + BUTTON_AGAIN);
        }
        let again = !fresh && self.again.is_some_and(|at| now >= at);
        if again {
            self.again = None;
        }
        let due = fresh || again || self.last.is_none_or(|at| now.duration_since(at) >= BUTTON_EVERY);
        if due && !hidden.is_empty() {
            self.last = Some(now);
            for &window in hidden {
                if !self.taken.contains(&window) {
                    self.taken.push(window);
                }
            }
            work.take = hidden.to_vec();
        }
        work
    }

    /// The name for the screen's button from `text`, the game's window's
    /// (without the rates `host` adds to it), if it is to take it: not empty,
    /// and not the one it has.
    fn named(&mut self, text: String) -> Option<String> {
        let name = text.split(" | larp ").next().unwrap_or_default().trim_end();
        if name.trim().is_empty() || name == self.name {
            return None;
        }
        self.name = name.to_owned();
        Some(self.name.clone())
    }

    /// The game is shown: the windows whose button to give back (after which
    /// the screen's goes), once; `None` when that was done.
    fn give_back(&mut self) -> Option<Vec<isize>> {
        if self.given_back {
            return None;
        }
        self.given_back = true;
        Some(std::mem::take(&mut self.taken))
    }
}

/// `WS_EX_TOOLWINDOW` and `WS_EX_APPWINDOW`, for [`has_button`].
const TOOL_WINDOW: u32 = 0x0000_0080;
const APP_WINDOW: u32 = 0x0004_0000;

/// Whether the taskbar gives a window a button by itself: shown (a cloaked
/// window still is), and either asking for one (`WS_EX_APPWINDOW`) or with
/// no owner and not a tool window. Only such windows of the game's have
/// their button taken and given back: `ITaskbarList::AddTab` would give any
/// other a button it never had.
fn has_button(visible: bool, owned: bool, ex_style: u32) -> bool {
    visible && ((ex_style & APP_WINDOW) != 0 || (!owned && (ex_style & TOOL_WINDOW) == 0))
}

/// When the title got its input in this part.
fn ready_at() -> Option<Instant> {
    *READY.lock().unwrap_or_else(|e| e.into_inner())
}

fn on() -> bool {
    // FAVELA: none in the launcher's preparation of the shaders (`crate::prep_only`): nothing is shown.
    std::env::var_os("LARP_SPLASH").is_none_or(|v| v != "0") && !crate::prep_only::on()
}

/// Opens the screen, on a thread of its own. From its return the title's
/// windows are hidden, if there is a screen to see instead.
pub fn open() {
    if !on() || SCREEN.load(Ordering::Relaxed) != 0 || ready_at().is_some() || PART.load(Ordering::Relaxed) != 1 {
        return;
    }
    *PART_OPENED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    let made = open_screen(None);
    tracing::info!(shown = made, in_game = in_game(), "splash: the screen while the shaders load (LARP_SPLASH=0: none; the card in the game's window once it presents, LARP_PREP_IN_GAME=0: not)");
}

/// The screen's window on a thread of its own, over the game's window `over`
/// (its monitor, or its frame if it has one: `screen::cover_of`, in the
/// screen's thread's own pixels) or as the small window in the middle;
/// whether it is there.
fn open_screen(over: Option<isize>) -> bool {
    let (tell, told) = std::sync::mpsc::channel();
    // This screen's buttons start afresh (the screen's own is its only one).
    *BUTTONS.lock().unwrap_or_else(|e| e.into_inner()) = Buttons::new();
    BUTTONS_ASKED.store(false, Ordering::Release);
    HANDED_TO_CARD.store(false, Ordering::Release);
    let spawned = std::thread::Builder::new().name("larp-splash".into()).spawn(move || {
        // The taskbar's buttons are put right from this thread only.
        taskbar::here();
        {
            // The game is shown however this thread ends (its windows' buttons given back).
            struct Shown;
            impl Drop for Shown {
                fn drop(&mut self) {
                    SCREEN.store(0, Ordering::Release);
                    CARD_GAP_COVER.store(false, Ordering::Release);
                    crate::pipeline::leave_cores(false, 0);
                    reveal();
                    // FAVELA: the game's window in its display mode, in front (`crate::display_mode`);
                    // handed to the card, not ready: in front only if the screen was, never a flash
                    // (that says the game is ready, `ready`).
                    if HANDED_TO_CARD.swap(false, Ordering::AcqRel) {
                        crate::display_mode::handed_to_card();
                    } else {
                        crate::display_mode::revealed();
                    }
                }
            }
            let _shown = Shown;
            let made = screen::make(over);
            if made {
                *HIDDEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Vec::new());
                COVERING.store(true, Ordering::Release);
            }
            let _ = tell.send(made);
            if made {
                screen::pump();
            }
        }
        taskbar::end();
    });
    spawned.is_ok() && told.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
}

/// Whether the title's windows are hidden behind the screen.
pub fn covering() -> bool {
    COVERING.load(Ordering::Acquire)
}

/// Whether the screen is still seen, the game shown or not.
pub(crate) fn seen() -> bool {
    SCREEN.load(Ordering::Acquire) != 0
}

/// Whether `window` is the screen's (never the title's).
pub(crate) fn is_screen(window: isize) -> bool {
    window != 0 && SCREEN.load(Ordering::Acquire) == window
}

/// Hides the title's new top-level window `window` while the screen covers.
pub fn hide(window: isize) {
    remember(window);
    let mut hidden = HIDDEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(list) = hidden.as_mut()
        && window != 0
        && cloak(window, true)
    {
        list.push(window);
        // Its taskbar button goes at the screen's next tick (`Buttons`).
        BUTTONS_ASKED.store(true, Ordering::Release);
    }
}

/// Keeps `window` in the list of the title's windows, to cover again.
fn remember(window: isize) {
    if window == 0 {
        return;
    }
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if !known.contains(&window) {
        known.push(window);
    }
}

/// Shows the title's windows, and hides none from now on. On the screen's
/// thread (its every caller): the game's windows get their taskbar button
/// back, and the screen's goes, so that there is still one.
pub(crate) fn reveal() {
    let hidden = HIDDEN.lock().unwrap_or_else(|e| e.into_inner()).take();
    COVERING.store(false, Ordering::Release);
    for window in hidden.into_iter().flatten() {
        cloak(window, false);
    }
    let back = BUTTONS.lock().unwrap_or_else(|e| e.into_inner()).give_back();
    if let Some(back) = back {
        // Only those that would have one by themselves now (one gone, hidden
        // since, or its handle another process's would get a stray button).
        let given = back.iter().filter(|&&window| screen::on_taskbar(window) && taskbar::give(window)).count();
        let screen = SCREEN.load(Ordering::Acquire);
        let screens_gone = screen != 0 && taskbar::take(screen);
        if !back.is_empty() || screen != 0 {
            tracing::info!(taken = back.len(), given, screens_gone, "splash: the game's windows have their taskbar button again; the screen's goes");
        }
    }
}

/// The window manager's cloak on one of this process's windows: not drawn,
/// and otherwise as visible as before.
fn cloak(window: isize, on: bool) -> bool {
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(window: isize, attribute: u32, value: *const i32, size: u32) -> i32;
    }
    const DWMWA_CLOAK: u32 = 13;
    let value = i32::from(on);
    // SAFETY: a window handle (one that is gone is refused) and a BOOL of its size.
    let result = unsafe { DwmSetWindowAttribute(window, DWMWA_CLOAK, &value, 4) };
    if result < 0 {
        tracing::warn!(on, result = format_args!("{result:#010x}"), "splash: the game's window was not hidden or shown");
    }
    result >= 0
}

/// `made` of `of` listed pipelines are made (called a few times a second while
/// the title is held). True if the screen shows it.
pub(crate) fn count(made: u64, of: u64) -> bool {
    // (In the launcher's preparation there is no screen, but the count is its status file's.)
    // (With the card up, the card has it: the bar at the top is not drawn with it.)
    if !covering() && !card_up() && !crate::prep_only::on() {
        return false;
    }
    MADE.store(made, Ordering::Relaxed);
    TOTAL.store(of, Ordering::Relaxed);
    let now = Instant::now();
    let mut samples = SAMPLES.lock().unwrap_or_else(|e| e.into_inner());
    samples.push_back((now, made));
    while samples.front().is_some_and(|s| now.duration_since(s.0) > Duration::from_secs(15)) {
        samples.pop_front();
    }
    // The time left is the preparation's (`crate::prep::Eta`: by kind, with
    // what is made at once, shown only going down); the rate of the count is
    // the fall-back only where nothing of it runs.
    let left = if crate::prep::stage() == crate::prep::Stage::Boot {
        samples.front().and_then(|s| eta(now.duration_since(s.0), made.saturating_sub(s.1), of.saturating_sub(made)))
    } else {
        crate::prep::eta_shown()
    };
    LEFT_S.store(left.unwrap_or(u64::MAX), Ordering::Relaxed);
    true
}

/// The title has its input: the game is shown at its next frame (in the
/// second part, at its second: [`takes_game`]).
pub(crate) fn ready() {
    let first = {
        let mut ready = READY.lock().unwrap_or_else(|e| e.into_inner());
        let first = ready.is_none();
        if first {
            FRAMES_SINCE_READY.store(0, Ordering::Relaxed);
            HANDOFF_MS.store(u64::MAX, Ordering::Relaxed);
            *ready = Some(Instant::now());
        }
        first
    };
    if first {
        if PART.load(Ordering::Acquire) == 1 {
            crate::prep::on(crate::prep::Event::HoldReleased);
        }
        // No screen nor card to hand over from: the game is what is seen already.
        if !covering() && !card_up() {
            crate::prep::on(crate::prep::Event::GameFrame);
        }
        // The card goes at the game's next frames: if the game is not what the
        // user looks at (another program in front, or it was minimized with
        // Esc), its button flashes, as it did when the screen showed it.
        if !covering() && card_now() == Card::Up {
            crate::display_mode::ready_notice();
        }
        HINT_ONCE.call_once(|| {
            crate::menu::hint::start();
            // FAVELA: the seconds of play the achievements count, from here on.
            crate::achievements::start();
        });
    }
}

/// Whether the game's window is taken at the `frames`-th frame presented
/// since the title got its input in `part`: the first in the first part;
/// the second in the second, so that a whole frame of the game's is under
/// the screen when it fades (never a black one).
fn takes_game(part: u8, frames: u8) -> bool {
    frames >= if part == 2 { 2 } else { 1 }
}

/// The title presented a frame in `window`.
pub(crate) fn presented(window: usize) {
    if window == 0 {
        return;
    }
    if LAST_SEEN.swap(window as isize, Ordering::Relaxed) != window as isize {
        remember(window as isize);
    }
    LAST_PRESENT_NS.store(u64::try_from(epoch().elapsed().as_nanos()).unwrap_or(u64::MAX).max(1), Ordering::Relaxed);
    // The card: whether it was on this frame (`larp-card` watches it).
    let card = card_now();
    if card != Card::Off {
        if CARD_DRAWN.swap(false, Ordering::AcqRel) {
            CARD_FRAMES.fetch_add(1, Ordering::Relaxed);
            CARD_MISSES.store(0, Ordering::Relaxed);
        } else if CARD_HAS_PICTURE.load(Ordering::Acquire) {
            CARD_MISSES.fetch_add(1, Ordering::Relaxed);
        }
    }
    if covering() && GAME.load(Ordering::Relaxed) == 0
        && let Some(ready) = ready_at()
    {
        let frames = FRAMES_SINCE_READY.load(Ordering::Relaxed).saturating_add(1);
        FRAMES_SINCE_READY.store(frames, Ordering::Relaxed);
        if takes_game(PART.load(Ordering::Acquire), frames) {
            HANDOFF_MS.store(ready.elapsed().as_millis() as u64, Ordering::Relaxed);
            GAME.store(window as isize, Ordering::Release);
            // Under the screen, which hands over to the game itself.
            card_off("the screen hands the game over itself");
            crate::prep::on(crate::prep::Event::GameFrame);
        }
    } else if card == Card::Up
        && !covering()
        && let Some(ready) = ready_at()
    {
        // The card fades over the game's frames, as the screen did.
        let frames = FRAMES_SINCE_READY.load(Ordering::Relaxed).saturating_add(1);
        FRAMES_SINCE_READY.store(frames, Ordering::Relaxed);
        if takes_game(PART.load(Ordering::Acquire), frames) {
            let ms = ready.elapsed().as_millis() as u64;
            HANDOFF_MS.store(ms, Ordering::Relaxed);
            *CARD_FADE_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            CARD.store(Card::Fading as u8, Ordering::Release);
            tracing::info!(
                "splash: card handoff ready_to_game_frame_ms={ms} frames_with_card={} stay_ms={} fade_ms={} part={}",
                CARD_FRAMES.load(Ordering::Relaxed),
                STAY_P2.as_millis(),
                FADE.as_millis(),
                PART.load(Ordering::Relaxed)
            );
            crate::prep::on(crate::prep::Event::GameFrame);
        }
    } else if card == Card::Off
        && covering()
        && ready_at().is_none()
        && in_game()
        && !CARD_REFUSED.load(Ordering::Acquire)
        && on()
        && (CARD_GAP_COVER.load(Ordering::Acquire) || (PART.load(Ordering::Acquire) == 1 && card_worth_it(crate::prep::parts(), LEFT_S.load(Ordering::Relaxed))))
    {
        // The first part (worth it: `card_worth_it`): the game presents under
        // the screen; the card goes up on its frames, and the screen hands its
        // window over to it. The same once frames come again under the screen
        // that covered a gap in them (`card_gap`), in either part.
        let part = PART.load(Ordering::Acquire);
        if !card_on(part) {
            CARD_REFUSED.store(true, Ordering::Release);
            CARD_GAP_COVER.store(false, Ordering::Release);
        }
    }
}

/// How many pipelines the list of earlier runs named; the preparation
/// decides from it, and its journal, whether the load has two parts
/// (`crate::prep::parts_for`: no list, or a first opening cut short).
pub(crate) fn listed(count: u64) {
    crate::prep::on(crate::prep::Event::Listed(count));
    COLD.store(crate::prep::parts() >= 2, Ordering::Relaxed);
}

/// The count of the part the screen has now (0: not known).
pub(crate) fn total_now() -> u64 {
    TOTAL.load(Ordering::Relaxed)
}

/// What of it is made now.
pub(crate) fn made_now() -> u64 {
    MADE.load(Ordering::Relaxed)
}

/// The detour of the title's render phases is called, before the title
/// creates them: on an opening of two parts the screen comes back over the
/// game's windows now, counting (`crate::prep::phases_begin`). Whether it
/// did.
pub(crate) fn second_batch_counting() -> bool {
    if !on() || seen() || covering() || card_up() {
        return false;
    }
    // FAVELA (16/12): the card over the game's own frames, where it can be;
    // nothing is waited for on the title's thread (the screen took up to 2 s).
    if in_game() {
        begin_part2(0);
        if card_on(2) {
            P2_EARLY.store(true, Ordering::Release);
            COUNTING.store(true, Ordering::Relaxed);
            tracing::info!("splash: the second part (pipelines the title's render phases create) is on the card, counting");
            return true;
        }
    }
    let made = open_part2(None);
    P2_EARLY.store(made, Ordering::Release);
    COUNTING.store(made, Ordering::Relaxed);
    made
}

/// The title's render phases queue `queued` more pipelines and wait for them
/// (the second batch of a first opening, after the start is pressed): the
/// screen has that part's count now, coming back over the game's windows
/// if it is not up already. Whether it shows it.
pub(crate) fn second_batch(queued: u64) -> bool {
    // The launcher's preparation (`crate::prep_only`): no screen, but the second part's count.
    if crate::prep_only::on() {
        if !matches!(crate::prep::stage(), crate::prep::Stage::Part2 { .. }) {
            return false;
        }
        MADE.store(0, Ordering::Relaxed);
        TOTAL.store(queued, Ordering::Relaxed);
        crate::prep::on(crate::prep::Event::PhasesCounted(queued));
        return true;
    }
    if !on() {
        return false;
    }
    if P2_EARLY.load(Ordering::Acquire) {
        if !seen() && !card_up() {
            tracing::info!(queued, "splash: the second part's screen was taken away by the user: it is not opened again");
            return false;
        }
        // The count since the detour's call goes on as it is (the progress
        // thread's: what the title's creations made meanwhile stays made);
        // the time left begins now.
        COUNTING.store(false, Ordering::Relaxed);
        LEFT_S.store(u64::MAX, Ordering::Relaxed);
        SAMPLES.lock().unwrap_or_else(|e| e.into_inner()).clear();
        crate::prep::on(crate::prep::Event::PhasesCounted(queued));
        return true;
    }
    if seen() || covering() || card_up() {
        tracing::info!(queued, "splash: the second part comes while the screen is still up: it goes on as it is");
        return false;
    }
    if in_game() {
        begin_part2(queued);
        if card_on(2) {
            crate::prep::on(crate::prep::Event::PhasesCounted(queued));
            tracing::info!(queued, "splash: the second part (pipelines the title's render phases create) is on the card");
            return true;
        }
    }
    let made = open_part2(Some(queued));
    if made {
        crate::prep::on(crate::prep::Event::PhasesCounted(queued));
    }
    made
}

/// The second part begins, with `queued` pipelines to make (0: still being
/// counted): its count, its time and its handover start afresh.
fn begin_part2(queued: u64) {
    PART.store(2, Ordering::Release);
    *READY.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *PART_OPENED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    GAME.store(0, Ordering::Release);
    MADE.store(0, Ordering::Relaxed);
    TOTAL.store(queued, Ordering::Relaxed);
    LEFT_S.store(u64::MAX, Ordering::Relaxed);
    SAMPLES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    // A new part: the card may go up again.
    CARD_REFUSED.store(false, Ordering::Release);
    CARD_GAP_COVER.store(false, Ordering::Release);
    CARD_GAPS.store(0, Ordering::Release);
}

/// The screen of the second part over the game's windows, with `total`
/// pipelines to make (none: the title is still creating them, the screen
/// counts). Whether it is up.
fn open_part2(total: Option<u64>) -> bool {
    let queued = total.unwrap_or(0);
    if !KNOWN.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|&w| screen::exists(w)) {
        tracing::info!(queued, "splash: no window of the game is known: no screen for the second part, the bar at the top has the count");
        // As before the second part began (the card may have begun it).
        if PART.load(Ordering::Acquire) == 2 && !card_up() {
            PART.store(1, Ordering::Release);
            *READY.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
        return false;
    }
    begin_part2(queued);
    let made = cover_game(2);
    if !made {
        PART.store(1, Ordering::Release);
        *READY.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
    tracing::info!(queued, shown = made, counting = total.is_none(), "splash: the second part (pipelines the title's render phases create) is on the screen again");
    made
}

/// The screen over the game's windows in `part` (the second, or the first
/// in place of the card): over the monitor of the window the game presents
/// in (else the last known), opaque from its first frame; the game's
/// windows are hidden only once it is painted, so that the desktop is never
/// seen between. Whether it is up.
fn cover_game(part: u8) -> bool {
    let windows: Vec<isize> = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().filter(|&w| screen::exists(w)).collect();
    let presenting = crate::host::shown_in();
    let Some(over) = (if presenting != 0 && screen::exists(presenting) { Some(presenting) } else { windows.last().copied() }) else {
        tracing::info!(part, "splash: no window of the game is known: no screen over it, the bar at the top has the count");
        return false;
    };
    let made = open_screen(Some(over));
    if made {
        for &window in &windows {
            hide(window);
        }
        if !p2_topmost() {
            screen::below_screen(&windows);
        }
    }
    made
}

/// The second batch is made: the game is shown again at its next frames.
/// Called at the end of every wait for the title's phases (a warm opening's
/// too, which has nothing to show).
pub(crate) fn second_batch_done() {
    COUNTING.store(false, Ordering::Relaxed);
    crate::prep::on(crate::prep::Event::PhasesReleased);
    if PART.load(Ordering::Acquire) == 2 {
        ready();
    } else {
        crate::prep::on(crate::prep::Event::GameFrame);
    }
}

/// `LARP_SPLASH_P2_TOPMOST`: the screen of the second part stays above
/// every window (default on, as before); `0`: only above the game's, which
/// is put under it, so another program can come in front.
fn p2_topmost() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SPLASH_P2_TOPMOST").map_or(true, |v| !matches!(v.trim(), "0" | "off" | "no")))
}

/// What Esc does on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EscMode {
    /// A short press minimizes it, the preparation goes on; held for
    /// [`ESC_HOLD`] the game is shown (its hold and wait go on).
    Minimize,
    /// `LARP_SPLASH_ESC=mostrar`: the game is shown at once, as before.
    Show,
}

fn esc_mode() -> EscMode {
    static MODE: std::sync::OnceLock<EscMode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| parse_esc_mode(std::env::var("LARP_SPLASH_ESC").ok().as_deref()))
}

fn parse_esc_mode(value: Option<&str>) -> EscMode {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("mostrar" | "show" | "reveal" | "old") => EscMode::Show,
        _ => EscMode::Minimize,
    }
}

/// What a press of Esc does at a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EscDoes {
    Nothing,
    Minimize,
    Reveal,
}

/// Esc on the screen, looked at each tick.
#[derive(Debug, Default)]
struct Esc {
    /// Since when it is held.
    since: Option<Instant>,
    /// This press already showed the game.
    acted: bool,
}

impl Esc {
    /// At `now`, with Esc `down` or not: what it does.
    fn look(&mut self, now: Instant, down: bool, mode: EscMode) -> EscDoes {
        if down {
            let since = *self.since.get_or_insert(now);
            if self.acted {
                return EscDoes::Nothing;
            }
            if mode == EscMode::Show || now.saturating_duration_since(since) >= ESC_HOLD {
                self.acted = true;
                return EscDoes::Reveal;
            }
            return EscDoes::Nothing;
        }
        let was = self.since.take();
        let acted = std::mem::take(&mut self.acted);
        if was.is_some() && !acted && mode == EscMode::Minimize { EscDoes::Minimize } else { EscDoes::Nothing }
    }

    /// Whether it is held long enough for the screen to say to keep holding.
    fn held(&self, now: Instant) -> bool {
        !self.acted && self.since.is_some_and(|s| now.saturating_duration_since(s) >= Duration::from_millis(300))
    }
}

/// Why the screen leaves now, from what it knows: the title's input since
/// `ready_for` (none: still loading), the game's frame `game` taken, the
/// count `total` and the time the screen is up `open_for` in `part`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leave {
    Stay,
    /// The game's frame came.
    Game,
    /// The game is shown before its first ready frame, for this reason.
    Early(&'static str),
    /// FAVELA (16/12): the game's window has the card on its frames
    /// (`card_frames` of them): the screen grows over it, shows it, and
    /// fades; the card stays until the title has its input.
    InGame,
}

fn leave_reason(part: u8, ready_for: Option<Duration>, game: bool, total: u64, open_for: Duration, card_frames: u32) -> Leave {
    match ready_for {
        Some(_) if game => Leave::Game,
        Some(r) if r >= NO_FRAME => Leave::Early("no frame came once it had its input"),
        Some(_) => Leave::Stay,
        None if card_frames >= CARD_FRAMES_TO_HAND => Leave::InGame,
        None if part == 1 && total == 0 && open_for >= NO_COUNT => Leave::Early("no shaders were listed"),
        None => Leave::Stay,
    }
}

/// Where the label and the count of one line of the screen go, on a line
/// from `left` to `right`, with the count `count_w` wide at its right and
/// `gap` between them: the label's left and right, and the count's (never
/// over each other, nor past the line, whatever is said and at any size).
fn split_line(count_w: i32, left: i32, right: i32, gap: i32) -> ([i32; 2], [i32; 2]) {
    let right = right.max(left);
    let count_left = (right - count_w.max(0)).max(left);
    let label_right = if count_w <= 0 { right } else { (count_left - gap.max(0)).max(left) };
    ([left, label_right], [count_left, right])
}

/// Which font the label takes: its own (`title_w` wide in it) where it fits
/// its `room`; else the small one, cut with an ellipsis if it still does not.
fn label_small(title_w: i32, room: i32) -> bool {
    title_w > room
}

/// The rectangle (left, top, right, bottom) the screen covers over a game's
/// window, all in the screen's thread's own pixels: its monitor where it
/// has no frame (full screen and borderless), else its frame as the window
/// manager draws it (`framed`: a window with its frame); one of them where
/// the other is not known or is too small to be the game's.
fn cover_rect(framed: bool, bounds: Option<[i32; 4]>, monitor: Option<[i32; 4]>) -> Option<[i32; 4]> {
    let good = |r: &[i32; 4]| r[2] - r[0] >= 320 && r[3] - r[1] >= 240;
    let (bounds, monitor) = (bounds.filter(good), monitor.filter(good));
    if framed { bounds.or(monitor) } else { monitor.or(bounds) }
}

/// Whether the screen takes the user's focus when it opens: when nothing
/// is in front, or one of ours, or the program that started this one (the
/// launcher); else it opens behind and its taskbar button flashes.
fn should_activate(front_none: bool, ours: bool, launcher: bool) -> bool {
    front_none || ours || launcher
}

/// What the system is told a press on the screen is (`WM_NCHITTEST`): in
/// the first part it is dragged by any point; over the game's window in
/// the second it is not dragged.
fn hit_test(part: u8) -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::{HTCAPTION, HTCLIENT};
    if part == 2 { HTCLIENT } else { HTCAPTION }
}

/// The seconds `left` pipelines take at the rate of `made` in `dt`: `None`
/// until there are two seconds to go by and something was made in them.
fn eta(dt: Duration, made: u64, left: u64) -> Option<u64> {
    (dt >= Duration::from_secs(2) && made != 0).then(|| (left as f64 * dt.as_secs_f64() / made as f64).ceil() as u64)
}

/// The time left as the screen says it.
fn says_left(seconds: Option<u64>) -> String {
    use larp_core::i18n::{format, text};
    match seconds {
        None => text("splash.left_unknown").into(),
        Some(0..=4) => text("splash.left_little").into(),
        Some(s @ 5..=59) => format("splash.left_seconds", &[&(s.div_ceil(5) * 5)]),
        Some(s) => format("splash.left_minutes", &[&(s / 60), &format!("{:02}", s % 60 / 10 * 10)]),
    }
}

/// `n` with a dot every three digits, as the user reads numbers.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// The text (an i18n key) for what is being done: `ready` when the title has
/// its input and the game is about to show; `part` 1 or 2 and whether this
/// is a first opening (`cold`: two parts) tell the rest.
fn status_key(ready: bool, part: u8, cold: bool, total: u64) -> &'static str {
    match (ready, total) {
        // The second part before its count: the title is still creating it.
        (false, 0) if part == 2 => "splash.counting",
        (false, 0) => "splash.starting",
        (true, _) => "splash.opening",
        (false, _) => match (cold, part) {
            (true, 1) => "splash.part1",
            (true, _) => "splash.part2",
            (false, _) => "splash.loading",
        },
    }
}

/// `seconds` as the screen says what went by: minutes and seconds.
fn says_elapsed(seconds: u64) -> String {
    larp_core::i18n::format("splash.elapsed", &[&format!("{}:{:02}", seconds / 60, seconds % 60)])
}

/// What the screen shows at a moment: what is being done, the count, the
/// bar, the times and Esc. The screen is painted again only when this
/// changes, or while its bar moves ([`repaint_due`]).
#[derive(Debug, Clone, PartialEq)]
struct View {
    said: &'static str,
    /// Empty when there is no count.
    count: String,
    bar: Bar,
    /// The time left and the time gone by: none once the title has its
    /// input, or before there is a count.
    times: Option<String>,
    /// What Esc does: none once the title has its input.
    skip: Option<&'static str>,
    /// The line above: a notice (a big shader, memory, the battery) or why
    /// this opening loads (`crate::prep::note_line`); none once the title
    /// has its input.
    note: Option<String>,
    /// The button of the limit on the processor (`crate::prep::cpu_limit`,
    /// [`cpu_button`]); none once the title has its input.
    cpu: Option<String>,
}

/// The screen's bar.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Bar {
    /// Made of total (all of it with no total, once the title has its input).
    Share(u64, u64),
    /// Before there is a count: a piece that moves, where it is now.
    Moving(f32),
}

/// What the screen shows now, in the part that began at `opened`.
fn view(opened: Instant) -> View {
    let (made, total) = (MADE.load(Ordering::Relaxed), TOTAL.load(Ordering::Relaxed));
    let ready = ready_at().is_some();
    let part = PART.load(Ordering::Relaxed);
    let counting = !ready && part == 2 && COUNTING.load(Ordering::Relaxed);
    let key = if counting { "splash.counting" } else { status_key(ready, part, COLD.load(Ordering::Relaxed), total) };
    let count = if total == 0 { String::new() } else { format!("{} / {}", thousands(made), thousands(total)) };
    let bar = if ready || total != 0 {
        Bar::Share(made, total)
    } else {
        Bar::Moving((opened.elapsed().as_secs_f32() * 0.7).fract() * 1.3 - 0.3)
    };
    let times = (!ready && total != 0).then(|| {
        let left = LEFT_S.load(Ordering::Relaxed);
        format!("{} · {}", says_left((left != u64::MAX).then_some(left)), says_elapsed(opened.elapsed().as_secs()))
    });
    // (On the card, Esc held, or pressed with `LARP_SPLASH_ESC=mostrar`, takes the card away.)
    let on_card = card_now() == Card::Up && !seen();
    let held = ESC_HELD.load(Ordering::Relaxed);
    let skip = (!ready).then(|| larp_core::i18n::text(if on_card { card_skip_key(esc_mode(), part, held) } else { skip_key(esc_mode(), part, held) }));
    let note = if ready {
        None
    } else {
        crate::prep::note_now(part).map(|(key, n)| match n {
            Some(n) => larp_core::i18n::format(key, &[&thousands(n)]),
            None => larp_core::i18n::text(key).into(),
        })
    };
    let cpu = (!ready).then(|| says_cpu(crate::prep::cpu_limit()));
    View { said: larp_core::i18n::text(key), count, bar, times, skip, note, cpu }
}

/// The button's text at `pct` percent: discreet, with the arrows that change it.
fn says_cpu(pct: u8) -> String {
    format!("‹ {} ›", larp_core::i18n::format("splash.cpu", &[&pct]))
}

/// FAVELA (13/12): where the button of the limit on the processor is on a
/// `width` by `height` screen (left, top, right, bottom): the right of the
/// note's line, 300 to 448 wide and 382 to 402 high in its square of
/// `screen::BASE`, inside the band painted again ([`band`]). A press there
/// (or the right arrow, or C) takes the next of `crate::prep::CPU_LIMITS`;
/// the left arrow, the one before.
fn cpu_button(width: i32, height: i32) -> [i32; 4] {
    let unit = width.min(height) as f32 / screen::BASE;
    let (ox, oy) = ((width as f32 - screen::BASE * unit) * 0.5, (height as f32 - screen::BASE * unit) * 0.5);
    [
        (ox + 300.0 * unit).floor() as i32,
        (oy + 382.0 * unit).floor() as i32,
        (ox + 448.0 * unit).ceil() as i32,
        (oy + 402.0 * unit).ceil() as i32,
    ]
}

/// Whether the point (`x`, `y`) of a `width` by `height` screen is on the button.
fn on_cpu_button(x: i32, y: i32, width: i32, height: i32) -> bool {
    let [l, t, r, b] = cpu_button(width, height);
    x >= l && x < r && y >= t && y < b
}

/// The user changes the limit from the screen: `up`, the next; else the one before.
fn cpu_press(up: bool) {
    let next = crate::prep::cpu_limit_next(crate::prep::cpu_limit(), up);
    tracing::info!(target: "larp_gpu::host", "splash: the user chose a cpu limit of {next}% for the preparation");
    crate::prep::choose_cpu_limit(next);
}

/// What the screen says Esc does (an i18n key): a short press puts it in
/// the background and, held, shows the game (`held`: it is being held);
/// `LARP_SPLASH_ESC=mostrar`: as before.
fn skip_key(mode: EscMode, part: u8, held: bool) -> &'static str {
    match (mode, held) {
        (EscMode::Minimize, true) => "splash.esc_hold_show",
        (EscMode::Minimize, false) => "splash.esc_background",
        (EscMode::Show, _) if part == 2 => "splash.skip_part2",
        (EscMode::Show, _) => "splash.skip",
    }
}

/// What the card says Esc does: a short press puts the game's window in the
/// background; held, the card goes (the game keeps loading behind it).
/// `LARP_SPLASH_ESC=mostrar`: the first press shows the game, as the screen says.
fn card_skip_key(mode: EscMode, part: u8, held: bool) -> &'static str {
    match mode {
        EscMode::Minimize if held => "splash.esc_hold_card",
        EscMode::Minimize => "splash.esc_background",
        EscMode::Show => skip_key(EscMode::Show, part, held),
    }
}

/// The shortest time between two paints of the screen: about 30 a second
/// at most, as before, for the bar that moves.
const PAINT_GAP: Duration = Duration::from_millis(30);

/// Whether the screen is painted again `since` its last paint, which
/// showed `last` (none: not painted yet): when what it shows (`now`)
/// changed, or its bar moves; never sooner than [`PAINT_GAP`]. With a
/// count, that is a few times a second (the count comes four times a
/// second, the time gone by once), not 30.
fn repaint_due(last: Option<&View>, now: &View, since: Duration) -> bool {
    since >= PAINT_GAP && (matches!(now.bar, Bar::Moving(_)) || last.is_none_or(|last| last != now))
}

/// The part of a `width` by `height` screen that changes as it loads (left,
/// top, right, bottom), inside it: the text's line, the bar and the line
/// of the times and Esc, and the note above (`screen::draw`: 382 to 467 high, 32 to 448 wide
/// in its square of `BASE`), with two pixels more round it for the bar's
/// soft edge. Only that is painted again; the rest is the background.
fn band(width: i32, height: i32) -> [i32; 4] {
    const MARGIN: i32 = 2;
    let unit = width.min(height) as f32 / screen::BASE;
    let (ox, oy) = ((width as f32 - screen::BASE * unit) * 0.5, (height as f32 - screen::BASE * unit) * 0.5);
    let r = [
        (ox + 32.0 * unit).floor() as i32 - MARGIN,
        (oy + 380.0 * unit).floor() as i32 - MARGIN,
        (ox + 448.0 * unit).ceil() as i32 + MARGIN,
        (oy + 467.0 * unit).ceil() as i32 + MARGIN,
    ];
    inside(r, width, height)
}

/// `r` cut to a `width` by `height` window.
fn inside([l, t, r, b]: [i32; 4], width: i32, height: i32) -> [i32; 4] {
    let (l, t) = (l.clamp(0, width), t.clamp(0, height));
    [l, t, r.clamp(l, width), b.clamp(t, height)]
}

/// What a paint asked for `paint` (the system's rectangle; empty: none)
/// draws again of a `width` by `height` screen: that and the band
/// ([`band`]) together, so that the text and the bar are always drawn
/// whole over their background, never over themselves.
fn repainted(paint: [i32; 4], width: i32, height: i32) -> [i32; 4] {
    let band = band(width, height);
    let paint = inside(paint, width, height);
    if paint[2] <= paint[0] || paint[3] <= paint[1] {
        return band;
    }
    [paint[0].min(band[0]), paint[1].min(band[1]), paint[2].max(band[2]), paint[3].max(band[3])]
}

/// What the screen cost to paint in one opening, said in the log when it
/// ends (`screen::window_proc`, `WM_DESTROY`).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct PaintCost {
    /// Paints of the screen, of which `whole` were of all of it (the first,
    /// the system's, a new size) and `grown` while it grows over the game.
    paints: u64,
    whole: u64,
    grown: u64,
    /// Time in them, and pixels drawn.
    nanos: u64,
    pixels: u64,
}

impl PaintCost {
    fn note(&mut self, took: Duration, pixels: u64, whole: bool, grown: bool) {
        self.paints += 1;
        self.whole += u64::from(whole);
        self.grown += u64::from(grown);
        self.nanos = self.nanos.saturating_add(u64::try_from(took.as_nanos()).unwrap_or(u64::MAX));
        self.pixels = self.pixels.saturating_add(pixels);
    }

    /// Milliseconds a paint took on average.
    fn average_ms(&self) -> f64 {
        if self.paints == 0 { 0.0 } else { self.nanos as f64 / 1e6 / self.paints as f64 }
    }

    /// Paints a second over `open`.
    fn per_second(&self, open: Duration) -> f64 {
        let s = open.as_secs_f64();
        if s <= 0.0 { 0.0 } else { self.paints as f64 / s }
    }
}

/// `LARP_SPLASH_LAYERED=keep` keeps the screen a layered window throughout,
/// as it was before 10/12/2026; else it is one only while it fades in and
/// from the moment it leaves (grows and fades out) (`screen::tick`).
fn keep_layered() -> bool {
    static KEEP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *KEEP.get_or_init(|| parse_keep_layered(std::env::var("LARP_SPLASH_LAYERED").ok().as_deref()))
}

fn parse_keep_layered(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "keep" | "1" | "on" | "always"))
}

/// Which window is in front, as the log says it (`screen::watch`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Front {
    /// None.
    Nothing,
    /// The screen.
    Screen,
    /// Another window of this process: the game's, hidden under the screen.
    Game,
    /// Another program's.
    Other,
}

/// Where the screen is, for the log: what is in front and whether the
/// screen is minimized. Each change says how fast pipelines were made in
/// the state before, to tell what being in front costs the load.
#[derive(Debug)]
struct Watch {
    state: Option<(Front, bool)>,
    since: Option<Instant>,
    made_then: u64,
    /// Changes said so far (a few dozen at most: [`Watch::MOST`]).
    said: u32,
}

/// One change of [`Watch`], to say.
#[derive(Debug, PartialEq)]
struct Change {
    front: Front,
    minimized: bool,
    /// The state before, how long it lasted and the pipelines made in it.
    before: Option<(Front, bool, Duration, u64)>,
}

impl Watch {
    const MOST: u32 = 40;

    const fn new() -> Watch {
        Watch { state: None, since: None, made_then: 0, said: 0 }
    }

    /// At `now`, with `front` in front, the screen `minimized` or not and
    /// `made` pipelines made: the change to say, if there is one.
    fn look(&mut self, now: Instant, front: Front, minimized: bool, made: u64) -> Option<Change> {
        if self.state == Some((front, minimized)) {
            return None;
        }
        let before = match (self.state, self.since) {
            (Some((f, m)), Some(since)) => Some((f, m, now.saturating_duration_since(since), made.saturating_sub(self.made_then))),
            _ => None,
        };
        self.state = Some((front, minimized));
        self.since = Some(now);
        self.made_then = made;
        (self.said < Self::MOST).then(|| {
            self.said += 1;
            Change { front, minimized, before }
        })
    }
}

/// `LARP_SPLASH_HEADROOM`: while the screen is in front and covers the game,
/// the pipeline workers leave this many of the fastest cores to the rest of
/// the PC (the desktop, the mouse); 0 (the default) leaves none.
/// `on` is 2, and never more than 2 (the pipeline workers bound it again
/// to the processor: none on one of 4 to 7 cores, `make::headroom_sets`).
fn headroom_cores() -> usize {
    static CORES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *CORES.get_or_init(|| {
        let cores = parse_headroom(std::env::var("LARP_SPLASH_HEADROOM").ok().as_deref());
        if cores != 0 {
            tracing::info!(cores, "splash: the pipeline workers leave cores to the PC while the screen is in front (LARP_SPLASH_HEADROOM)");
        }
        cores
    })
}

fn parse_headroom(value: Option<&str>) -> usize {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("" | "0" | "off" | "no") => 0,
        Some("on" | "yes") => 2,
        Some(n) => n.parse::<usize>().map_or(0, |n| n.min(2)),
    }
}

/// The screen's side at `dpi` dots per inch: 480 at 96 (720 at 144, 960 at
/// 192), never past nine tenths of the work area's shorter side.
fn side_for(dpi: u32, area_w: i32, area_h: i32) -> i32 {
    let side = (480 * dpi.clamp(96, 480) / 96) as i32;
    side.min((area_w.min(area_h) as f32 * 0.9) as i32).max(1)
}

/// A square of `side` centred in the work area from (`left`, `top`) to
/// (`right`, `bottom`). Left, top and side.
fn placed(left: i32, top: i32, right: i32, bottom: i32, side: i32) -> (i32, i32, i32) {
    let (area_w, area_h) = ((right - left).max(1), (bottom - top).max(1));
    (left + (area_w - side) / 2, top + (area_h - side) / 2, side)
}

/// Eased: slow at both ends.
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// The screen's rectangle (left, top, right, bottom) at `t` (0 to 1) of
/// growing from `from` into `to`.
fn grown(from: [i32; 4], to: [i32; 4], t: f32) -> [i32; 4] {
    let e = ease(t);
    std::array::from_fn(|i| from[i] + ((to[i] - from[i]) as f32 * e).round() as i32)
}

/// Where a picture `pw` by `ph` goes to fill (`cover`) or fit inside a
/// window `w` by `h`, centred, its shape kept: left, top, width, height.
fn fitted(pw: f32, ph: f32, w: f32, h: f32, cover: bool) -> (f32, f32, f32, f32) {
    let (pw, ph) = (pw.max(1.0), ph.max(1.0));
    let (sx, sy) = (w / pw, h / ph);
    let s = if cover { sx.max(sy) } else { sx.min(sy) };
    let (dw, dh) = (pw * s, ph * s);
    ((w - dw) * 0.5, (h - dh) * 0.5, dw, dh)
}

/// The screen's window, on its own thread (GDI: nothing of the host's).
mod screen {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{PCWSTR, w};

    use super::{SCREEN, SHOW};

    const CLASS: PCWSTR = w!("FAVELA-splash");
    const TIMER: usize = 1;
    const ESCAPE: i32 = 0x1b;
    /// The screen is laid out in a square of this side, then scaled.
    pub(super) const BASE: f32 = 480.0;

    /// The launcher's colours.
    mod tint {
        /// The launcher's new graphite (`#0E0F11` at the foot, `#17181B` at the top) and amber (`#E8A04A`).
        pub(super) const GROUND: [u8; 3] = [0x0e, 0x0f, 0x11];
        pub(super) const GRAPHITE_TOP: [u8; 3] = [0x17, 0x18, 0x1b];
        pub(super) const AMBER_GLOW: [u8; 3] = [0xe8, 0xa0, 0x4a];
        pub(super) const TEXT: [u8; 3] = [0xff, 0xf2, 0xe9];
        pub(super) const TEXT_2: [u8; 3] = [0xc7, 0xb4, 0xb2];
        pub(super) const DIM: [u8; 3] = [0x9a, 0x88, 0x90];
        pub(super) const COUNT: [u8; 3] = [0xff, 0xce, 0x92];
        pub(super) const EDGE: [u8; 3] = [0x66, 0x50, 0x5d];
        pub(super) const TRACK: [u8; 3] = [0x48, 0x37, 0x46];
        pub(super) const AMBER: [u8; 3] = [0xf3, 0xa5, 0x6c];
        pub(super) const ROSE: [u8; 3] = [0xd6, 0x73, 0x7c];
    }

    /// A picture: its size and its pixels, red green blue alpha with the
    /// alpha multiplied in.
    pub(super) struct Picture {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    }

    /// The picture `LARP_SPLASH_IMAGE` names, or none: then the screen has the
    /// neutral backdrop ([`background`]). Where the picture came from, and why
    /// there is none, is always in the log.
    fn picture_of_the_screen() -> Option<Picture> {
        let (picture, source) = pick_picture(std::env::var_os("LARP_SPLASH_IMAGE"));
        match (&picture, &source) {
            (Some(p), Source::Variable(path)) => {
                tracing::info!(source = "variable", path = %path.display(), width = p.width, height = p.height, "splash: the picture is the one LARP_SPLASH_IMAGE names");
            }
            (_, Source::Fallback(why)) => {
                tracing::info!(source = "fallback", why = %why, "splash: no picture, the neutral backdrop (graphite and amber) instead");
            }
            _ => {}
        }
        picture
    }

    /// Where the screen's picture is from.
    #[derive(Debug, PartialEq)]
    pub(super) enum Source {
        Variable(PathBuf),
        Fallback(String),
    }

    /// The picture `variable` (the value of `LARP_SPLASH_IMAGE`) names and
    /// where it came from; or none and why.
    pub(super) fn pick_picture(variable: Option<std::ffi::OsString>) -> (Option<Picture>, Source) {
        let Some(value) = variable else {
            return (None, Source::Fallback("LARP_SPLASH_IMAGE is not set (the launcher did not pass a picture)".into()));
        };
        if value.is_empty() {
            return (None, Source::Fallback("LARP_SPLASH_IMAGE is empty".into()));
        }
        let path = PathBuf::from(value);
        match crate::menu::picture(&path) {
            Some(((width, height), rgba)) => (Some(Picture { width, height, rgba }), Source::Variable(path)),
            None => {
                let why = format!("{}: the file is missing, is no PNG, or is too large", path.display());
                (None, Source::Fallback(why))
            }
        }
    }

    /// Whether `window` is still a window.
    pub(super) fn exists(window: isize) -> bool {
        // SAFETY: a plain query of a handle (one that is gone is refused).
        unsafe { IsWindow(Some(HWND(window as *mut _))) }.as_bool()
    }

    /// Whether `window` is one of this process's that the taskbar gives a
    /// button by itself (`super::has_button`).
    pub(super) fn on_taskbar(window: isize) -> bool {
        if window == 0 || !exists(window) {
            return false;
        }
        let hwnd = HWND(window as *mut _);
        let mut process = 0;
        // SAFETY: plain queries of a handle (one that is gone is refused); no
        // message is sent to its thread.
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            if process != windows::Win32::System::Threading::GetCurrentProcessId() {
                return false;
            }
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.0.is_null());
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            super::has_button(IsWindowVisible(hwnd).as_bool(), owned, ex_style)
        }
    }

    /// What the screen covers over the game's `window` (`super::cover_rect`):
    /// its monitor, or its frame if it has one. In this thread's pixels: on
    /// the screen's thread (per monitor, version 2) the monitor's own, which
    /// the screen's window is made in. (Before 16/12 this was asked on the
    /// title's thread, which declares nothing and is told 96 DPI: at 150%
    /// the screen covered two thirds of the monitor, in its top left corner.)
    pub(super) fn cover_of(window: isize) -> Option<[i32; 4]> {
        let hwnd = HWND(window as *mut _);
        // SAFETY: a plain query of a handle (one that is gone gives 0).
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
        let framed = crate::display_mode::framed(style);
        super::cover_rect(framed, frame_bounds(hwnd).or_else(|| rect(hwnd)), monitor(hwnd))
    }

    /// `window`'s frame as the window manager draws it (without the shadow),
    /// in pixels of the monitor whatever the thread declared.
    fn frame_bounds(window: HWND) -> Option<[i32; 4]> {
        #[link(name = "dwmapi")]
        unsafe extern "system" {
            // (As the tests declare it: one signature in the program.)
            fn DwmGetWindowAttribute(window: isize, attribute: u32, value: *mut u32, size: u32) -> i32;
        }
        const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;
        let mut r = RECT::default();
        // SAFETY: a RECT of its size, written by the system; a window that is gone is refused.
        let result = unsafe { DwmGetWindowAttribute(window.0 as isize, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast::<u32>(), size_of::<RECT>() as u32) };
        (result >= 0 && r.right > r.left && r.bottom > r.top).then_some([r.left, r.top, r.right, r.bottom])
    }

    /// Whether `window` is minimized.
    pub(super) fn iconic(window: isize) -> bool {
        // SAFETY: a plain query of a handle.
        unsafe { IsIconic(HWND(window as *mut _)) }.as_bool()
    }

    /// Whether `window` is the one in front.
    pub(super) fn front_is(window: isize) -> bool {
        // SAFETY: a plain query.
        window != 0 && unsafe { GetForegroundWindow() }.0 as isize == window
    }

    /// Whether `key` (a virtual key) is down now.
    pub(super) fn key_down(key: i32) -> bool {
        // SAFETY: a plain query of a key.
        (unsafe { GetAsyncKeyState(key) }) < 0
    }

    /// Waits `time` while serving this thread's messages (`larp-card`, which
    /// has no window: the taskbar's object lives in its COM apartment, and an
    /// apartment that serves nothing can hang whoever sends to it).
    pub(super) fn wait_pumping(time: std::time::Duration) {
        let until = Instant::now() + time;
        let mut message = MSG::default();
        loop {
            // SAFETY: this thread's own queue; the messages dispatched as any loop does.
            unsafe {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            // SAFETY: no handles; woken by a message for this thread, or at the time.
            let _ = unsafe { MsgWaitForMultipleObjects(None, false, left.as_millis().max(1) as u32, QS_ALLINPUT) };
        }
    }

    /// Minimizes the game's `window` without waiting for its thread (which
    /// may be in the title's wait).
    pub(super) fn minimize(window: isize) {
        // SAFETY: a window of this process; its thread is not waited for.
        let _ = unsafe { ShowWindowAsync(HWND(window as *mut _), SW_MINIMIZE) };
    }

    /// Where the mouse is over the game's `window`, in the pixels of its
    /// picture (`output`, the swap chain's buffers, stretched over the
    /// client area); none outside it.
    pub(super) fn cursor_in(window: isize, (width, height): (u32, u32)) -> Option<(i32, i32)> {
        let hwnd = HWND(window as *mut _);
        let mut at = windows::Win32::Foundation::POINT::default();
        let mut client = RECT::default();
        // SAFETY: plain queries of a window of this process (no message sent).
        unsafe {
            GetCursorPos(&mut at).ok()?;
            ScreenToClient(hwnd, &mut at).as_bool().then_some(())?;
            GetClientRect(hwnd, &mut client).ok()?;
        }
        let (cw, ch) = (client.right - client.left, client.bottom - client.top);
        if cw <= 0 || ch <= 0 || at.x < 0 || at.y < 0 || at.x >= cw || at.y >= ch {
            return None;
        }
        Some(((i64::from(at.x) * i64::from(width) / i64::from(cw)) as i32, (i64::from(at.y) * i64::from(height) / i64::from(ch)) as i32))
    }

    /// The menu's type, made private to this process, and its face's name;
    /// else the system's.
    fn face() -> (Option<Vec<u16>>, &'static str) {
        let Some(path) = crate::menu::draw::art_folder().map(|d| d.join("Manrope-Variable.ttf")).filter(|p| p.is_file()) else {
            return (None, "Segoe UI");
        };
        let wide: Vec<u16> = path.as_os_str().encode_wide_nul();
        // SAFETY: a path ending in a zero.
        let added = unsafe { AddFontResourceExW(PCWSTR(wide.as_ptr()), FR_PRIVATE, None) };
        if added > 0 { (Some(wide), "Manrope") } else { (None, "Segoe UI") }
    }

    trait Wide {
        fn encode_wide_nul(&self) -> Vec<u16>;
    }

    impl Wide for std::ffi::OsStr {
        fn encode_wide_nul(&self) -> Vec<u16> {
            use std::os::windows::ffi::OsStrExt;
            self.encode_wide().chain(Some(0)).collect()
        }
    }

    impl Wide for str {
        fn encode_wide_nul(&self) -> Vec<u16> {
            self.encode_utf16().chain(Some(0)).collect()
        }
    }

    /// The fonts of one size of the screen.
    struct Fonts {
        title: HFONT,
        count: HFONT,
        small: HFONT,
    }

    fn font(height: f32, weight: i32, face: &str) -> HFONT {
        let face = face.encode_wide_nul();
        // SAFETY: a description of plain values and a name ending in a zero.
        unsafe {
            CreateFontW(
                -(height.round() as i32).max(8),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                PCWSTR(face.as_ptr()),
            )
        }
    }

    /// What the screen is drawn into: a memory device of its size over our
    /// pixels (top-down, blue green red and a byte unused), and its
    /// background (the picture and the shade under the text), made once.
    struct Frame {
        dc: HDC,
        bitmap: HBITMAP,
        old: HGDIOBJ,
        bits: *mut u32,
        width: i32,
        height: i32,
        fonts: Fonts,
        back: Vec<u32>,
    }

    impl Frame {
        fn new(width: i32, height: i32, face: &str, picture: Option<&Picture>) -> Option<Frame> {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            // SAFETY: a description of plain values; the bitmap's pixels are
            // ours while it lives.
            unsafe {
                let dc = CreateCompatibleDC(None);
                if dc.is_invalid() {
                    return None;
                }
                let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                    let _ = DeleteDC(dc);
                    return None;
                };
                let old = SelectObject(dc, bitmap.into());
                SetBkMode(dc, TRANSPARENT);
                let unit = width.min(height) as f32 / BASE;
                let fonts = Fonts {
                    title: font(15.0 * unit, 700, face),
                    count: font(13.0 * unit, 600, face),
                    small: font(11.0 * unit, 500, face),
                };
                Some(Frame {
                    dc,
                    bitmap,
                    old,
                    bits: bits.cast(),
                    width,
                    height,
                    fonts,
                    back: background(width, height, picture),
                })
            }
        }

        fn pixels(&mut self) -> &mut [u32] {
            // SAFETY: the bitmap's pixels, its size, alive with it.
            unsafe { std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize) }
        }
    }

    impl Drop for Frame {
        fn drop(&mut self) {
            // SAFETY: ours, made in `new`.
            unsafe {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bitmap.into());
                let _ = DeleteDC(self.dc);
                for f in [self.fonts.title, self.fonts.count, self.fonts.small] {
                    let _ = DeleteObject(f.into());
                }
            }
        }
    }

    /// The end of the screen: growing over the game (`to`), or fading where
    /// it is when another program is in front.
    struct Leaving {
        from: [i32; 4],
        to: Option<[i32; 4]>,
        game: isize,
        began: Instant,
        /// The whole rectangle is covered since then.
        over: Option<Instant>,
    }

    struct Screen {
        picture: Option<Picture>,
        font_file: Option<Vec<u16>>,
        face: &'static str,
        frame: Option<Frame>,
        opened: Instant,
        alpha: u8,
        painted: Instant,
        leaving: Option<Leaving>,
        /// The screen is over the game's own window (the second part): it
        /// fades where it is, it does not grow.
        over_game: bool,
        /// What the last paint showed: the next is only for a change
        /// (`super::repaint_due`).
        shown: Option<super::View>,
        /// What its paints cost, said at its end.
        cost: super::PaintCost,
        /// Whether the window is layered now: only while it fades
        /// (`super::keep_layered`).
        layered: bool,
        /// What is in front, for the log.
        watch: super::Watch,
        /// Esc on the screen.
        esc: super::Esc,
        /// Whether this thread keeps the PC from sleeping now
        /// (`crate::prep::keeps_awake`; the state is the thread's).
        awake: bool,
        /// What the taskbar's button shows of the progress.
        progress: Option<super::taskbar::Progress>,
        /// When the power was last looked at ([`on_battery`]).
        power_looked: Option<Instant>,
    }

    /// Whether the PC runs on its battery now (`GetSystemPowerStatus`).
    pub(super) fn on_battery() -> bool {
        #[repr(C)]
        #[derive(Default)]
        struct PowerStatus {
            ac_line: u8,
            battery_flag: u8,
            battery_percent: u8,
            saver: u8,
            life_time: u32,
            full_life_time: u32,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetSystemPowerStatus(status: *mut PowerStatus) -> i32;
        }
        let mut status = PowerStatus::default();
        // SAFETY: a SYSTEM_POWER_STATUS of its size, written by the system.
        let ok = unsafe { GetSystemPowerStatus(&mut status) } != 0;
        // (0: offline, the battery; 1: on the mains; 255: not known)
        ok && status.ac_line == 0
    }

    thread_local! {
        static STATE: RefCell<Option<Screen>> = const { RefCell::new(None) };
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(key: i32) -> i16;
        fn SetThreadDpiAwarenessContext(context: isize) -> isize;
        fn GetDpiForSystem() -> u32;
    }

    fn rect(hwnd: HWND) -> Option<[i32; 4]> {
        let mut r = RECT::default();
        // SAFETY: a plain query into our structure.
        unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
        Some([r.left, r.top, r.right, r.bottom])
    }

    /// The monitor's rectangle the screen is on.
    fn monitor(hwnd: HWND) -> Option<[i32; 4]> {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: plain queries into our structure.
        unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool().then_some(())?;
        let r = info.rcMonitor;
        Some([r.left, r.top, r.right, r.bottom])
    }

    /// Whether the window in front is one of this process.
    fn in_front() -> bool {
        let mut process = 0;
        // SAFETY: plain queries.
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
            process == windows::Win32::System::Threading::GetCurrentProcessId()
        }
    }

    /// Whether `process` started this one: its parent, or the parent's
    /// parent and so on, a few steps up (the launcher may start it through
    /// a script).
    fn launcher(process: u32) -> bool {
        #[repr(C)]
        struct ProcessEntry {
            size: u32,
            usage: u32,
            process: u32,
            heap: usize,
            module: u32,
            threads: u32,
            parent: u32,
            priority: i32,
            flags: u32,
            exe: [u16; 260],
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> isize;
            fn Process32FirstW(snapshot: isize, entry: *mut ProcessEntry) -> i32;
            fn Process32NextW(snapshot: isize, entry: *mut ProcessEntry) -> i32;
            fn CloseHandle(handle: isize) -> i32;
        }
        const SNAP_PROCESS: u32 = 0x2;
        let mut parents = std::collections::HashMap::new();
        // SAFETY: a snapshot of the processes, read into our structure of its
        // size, and closed.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(SNAP_PROCESS, 0);
            if snapshot == -1 || snapshot == 0 {
                return false;
            }
            let mut entry: ProcessEntry = std::mem::zeroed();
            entry.size = size_of::<ProcessEntry>() as u32;
            let mut more = Process32FirstW(snapshot, &mut entry) != 0;
            while more {
                parents.insert(entry.process, entry.parent);
                more = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
        }
        let mut at = unsafe { windows::Win32::System::Threading::GetCurrentProcessId() };
        for _ in 0..4 {
            match parents.get(&at) {
                Some(&parent) if parent != 0 && parent != at => {
                    if parent == process {
                        return true;
                    }
                    at = parent;
                }
                _ => break,
            }
        }
        false
    }

    /// Flashes `window`'s taskbar button until it is in front.
    pub(super) fn flash(window: HWND) {
        let info = FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd: window, dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG, uCount: 0, dwTimeout: 0 };
        // SAFETY: a description of plain values; a window that is gone is refused.
        let _ = unsafe { FlashWindowEx(&info) };
    }

    /// Puts the game's `windows` under the screen (not activated, without
    /// waiting for their thread): the screen of the second part is above
    /// them without being above every program (`LARP_SPLASH_P2_TOPMOST=0`).
    pub(super) fn below_screen(windows: &[isize]) {
        let screen = SCREEN.load(Ordering::Acquire);
        if screen == 0 {
            return;
        }
        for &window in windows {
            // SAFETY: the place in the order of a window of this process (one
            // that is gone is refused); its thread is not waited for.
            let _ = unsafe {
                SetWindowPos(
                    HWND(window as *mut _),
                    Some(HWND(screen as *mut _)),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                )
            };
        }
    }

    /// Keeps the PC from sleeping (`on`) or lets it, for this thread: the
    /// system's state is by thread, so the screen's thread sets it and
    /// takes it back.
    pub(super) fn keep_awake(on: bool) {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetThreadExecutionState(flags: u32) -> u32;
        }
        const CONTINUOUS: u32 = 0x8000_0000;
        const SYSTEM_REQUIRED: u32 = 0x0000_0001;
        // SAFETY: a plain call on this thread's own state.
        let before = unsafe { SetThreadExecutionState(CONTINUOUS | if on { SYSTEM_REQUIRED } else { 0 }) };
        tracing::info!(on, done = before != 0, "prep: the PC is kept from sleeping while the shaders are prepared (LARP_PREP_KEEP_AWAKE=0: never)");
    }

    /// Makes the screen's window on this thread.
    pub(super) fn make(over: Option<isize>) -> bool {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
        // SAFETY: this thread's own settings, our class, once, and a window of it.
        unsafe {
            // Each monitor's own pixels (per monitor, version 2), whatever the process says.
            SetThreadDpiAwarenessContext(-4);
            // Every processor is busy with shaders meanwhile.
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
            let Ok(instance) = GetModuleHandleW(None) else { return false };
            let instance: HINSTANCE = instance.into();
            // The game's own icon (`crate::icon`: its folder is known before the screen opens).
            let icons = crate::icon::handles();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_APPSTARTING).unwrap_or_default(),
                // (else the program's own icon, if it has one)
                hIcon: match icons {
                    Some((big, _)) => HICON(big as *mut _),
                    None => LoadIconW(Some(instance), PCWSTR(std::ptr::without_provenance(1))).unwrap_or_default(),
                },
                hIconSm: icons.map(|(_, small)| HICON(small as *mut _)).unwrap_or_default(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassExW(&class);
            let mut work = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut work).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            if work.right <= work.left || work.bottom <= work.top {
                work = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
            }
            let side = super::side_for(GetDpiForSystem(), work.right - work.left, work.bottom - work.top);
            let (x, y, side) = super::placed(work.left, work.top, work.right, work.bottom, side);
            // Over the game's window (its second part, or the first in place of
            // the card), or the small one in the middle. Its rectangle asked
            // here, in this thread's pixels (`cover_of`), never in the title's.
            let covered = over.and_then(cover_of);
            let (x, y, wide, high) = match covered {
                Some([l, t, r, b]) if r > l && b > t => (l, t, r - l, b - t),
                _ => (x, y, side, side),
            };
            let over_game = over.is_some();
            if over_game {
                tracing::info!(covering_rect = ?covered, "splash: the screen covers the game's monitor (or its frame), in its own pixels");
            }
            let (font_file, face) = face();
            let now = Instant::now();
            STATE.with(|s| {
                *s.borrow_mut() = Some(Screen {
                    picture: picture_of_the_screen(),
                    font_file,
                    face,
                    frame: None,
                    opened: now,
                    // Over the game: whole from its first frame (the desktop is never seen).
                    alpha: if over_game { 255 } else { 0 },
                    painted: now,
                    leaving: None,
                    over_game,
                    shown: None,
                    cost: super::PaintCost::default(),
                    layered: true,
                    watch: super::Watch::new(),
                    esc: super::Esc::default(),
                    awake: false,
                    progress: None,
                    power_looked: None,
                })
            });
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_APPWINDOW, CLASS, w!("FAVELA"), WS_POPUP, x, y, wide, high, None, None, Some(instance), None);
            let Ok(hwnd) = hwnd else {
                forget();
                return false;
            };
            // Its taskbar button and Alt+Tab have the game's icon from the first frame
            // (the class has it too, but a second part's screen finds the class made).
            crate::icon::put_on(hwnd.0 as isize);
            SCREEN.store(hwnd.0 as isize, Ordering::Release);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), if over_game { 255 } else { 0 }, LWA_ALPHA);
            if over_game && super::p2_topmost() {
                // Above everything before it is first seen.
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            // The user's focus only if it is ours or the launcher's to give:
            // another program in front keeps it, and the button flashes.
            let front = GetForegroundWindow();
            let front_process = if front.0.is_null() {
                0
            } else {
                let mut process = 0;
                GetWindowThreadProcessId(front, Some(&mut process));
                process
            };
            let ours = front_process != 0 && front_process == windows::Win32::System::Threading::GetCurrentProcessId();
            let activate = super::should_activate(front.0.is_null(), ours, front_process != 0 && launcher(front_process));
            let _ = ShowWindow(hwnd, if activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
            if over_game {
                // Painted now, before this returns: the game's windows are hidden
                // only after (`super::cover_game`), over a screen already drawn.
                let _ = UpdateWindow(hwnd);
            }
            if activate {
                let _ = SetForegroundWindow(hwnd);
            } else {
                flash(hwnd);
                tracing::info!("splash: another program is in front: the screen opens behind it, its taskbar button flashes");
            }
            let _ = SetTimer(Some(hwnd), TIMER, 16, None);
            true
        }
    }

    /// Lets the screen's state and its type go.
    fn forget() {
        let state = STATE.with(|s| s.borrow_mut().take());
        if let Some(Screen { font_file: Some(file), .. }) = &state {
            // SAFETY: the path given to `AddFontResourceExW`.
            let _ = unsafe { RemoveFontResourceExW(PCWSTR(file.as_ptr()), FR_PRIVATE.0, None) };
        }
        drop(state);
    }

    pub(super) fn pump() {
        let mut message = MSG::default();
        // SAFETY: the standard message loop of this thread's window.
        unsafe {
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    /// What a tick asks of the window, done once the state is let go (each
    /// can send messages back to the window).
    #[derive(Default)]
    struct Asked {
        alpha: Option<u8>,
        place: Option<[i32; 4]>,
        above: bool,
        /// All of it painted again (growing), or only what changes as it
        /// loads (`super::band`).
        paint: bool,
        band: bool,
        /// Layered again (as it leaves, or fades in) or no more (shown whole).
        layered: Option<bool>,
        reveal: bool,
        /// The game's window to put in front (0: none), and the screen's end.
        close: Option<isize>,
        /// Esc was pressed: the screen is minimized.
        minimize: bool,
        /// The PC kept from sleeping, or let sleep.
        awake: Option<bool>,
        /// What the taskbar's button shows of the progress.
        progress: Option<super::taskbar::Progress>,
    }

    /// Whether the screen is over the game's own window (the second part).
    fn over_game() -> bool {
        STATE.with(|s| s.try_borrow().ok().is_some_and(|s| s.as_ref().is_some_and(|s| s.over_game)))
    }

    /// Which window is in front, for the log and the workers' headroom.
    fn front_now(hwnd: HWND) -> super::Front {
        // SAFETY: plain queries.
        unsafe {
            let front = GetForegroundWindow();
            if front.0.is_null() {
                return super::Front::Nothing;
            }
            if front.0 == hwnd.0 {
                return super::Front::Screen;
            }
            let mut process = 0;
            GetWindowThreadProcessId(front, Some(&mut process));
            if process == windows::Win32::System::Threading::GetCurrentProcessId() { super::Front::Game } else { super::Front::Other }
        }
    }

    /// Says in the log what is in front when it changes, with the rate the
    /// pipelines were made at before (in front, behind, minimized); and
    /// has the workers leave cores to the PC while the screen is in front
    /// (`super::headroom_cores`).
    fn watch(hwnd: HWND, s: &mut Screen, now: Instant) {
        let front = front_now(hwnd);
        // SAFETY: a plain query of our window.
        let minimized = unsafe { IsIconic(hwnd) }.as_bool();
        let made = super::MADE.load(Ordering::Relaxed);
        if let Some(change) = s.watch.look(now, front, minimized, made) {
            match change.before {
                Some((was, was_minimized, lasted, made_in)) => {
                    let per_s = if lasted.as_secs_f64() > 0.0 { made_in as f64 / lasted.as_secs_f64() } else { 0.0 };
                    tracing::info!(
                        front = ?change.front,
                        minimized = change.minimized,
                        made,
                        before = ?was,
                        before_minimized = was_minimized,
                        before_s = format_args!("{:.1}", lasted.as_secs_f64()),
                        made_before = made_in,
                        per_s_before = format_args!("{per_s:.0}"),
                        "splash: what is in front changed"
                    );
                }
                None => tracing::info!(front = ?change.front, minimized = change.minimized, made, "splash: what is in front at the start"),
            }
        }
        let cores = super::headroom_cores();
        if cores != 0 {
            let ours = matches!(front, super::Front::Screen | super::Front::Game);
            crate::pipeline::leave_cores(ours && !minimized && super::covering() && s.leaving.is_none(), cores);
        }
    }

    /// What painting the screen cost in this opening, in the log.
    fn say_cost() {
        STATE.with(|s| {
            let Ok(s) = s.try_borrow() else { return };
            let Some(s) = &*s else { return };
            let c = s.cost;
            let open = s.opened.elapsed();
            tracing::info!(
                part = super::PART.load(Ordering::Relaxed),
                paints = c.paints,
                whole = c.whole,
                grown = c.grown,
                avg_ms = format_args!("{:.3}", c.average_ms()),
                per_s = format_args!("{:.1}", c.per_second(open)),
                kpixels_per_paint = c.pixels / c.paints.max(1) / 1000,
                open_s = open.as_secs(),
                layered = if super::keep_layered() { "always (LARP_SPLASH_LAYERED=keep)" } else { "while it fades" },
                "splash: what painting the screen cost"
            );
        });
    }

    /// Why the game is shown now, if it is to be: its window (0: not known).
    /// Esc (`super::Esc`): a short press minimizes the screen (`minimize`
    /// is set), one held shows the game; the title's hold and its wait for
    /// the phases go on either way (only the screen goes).
    fn leaves(hwnd: HWND, s: &mut Screen, now: Instant, minimize: &mut bool) -> Option<isize> {
        let game = super::GAME.load(Ordering::Acquire);
        let any = || super::HIDDEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|h| h.last().copied()).unwrap_or(0);
        let part = super::PART.load(Ordering::Relaxed);
        let ready = super::ready_at();
        // The card's frames count only while it is up under the small screen
        // of the first part, or under the screen that covered a gap in the
        // game's frames (`super::card_gap`).
        let to_card = !s.over_game || super::CARD_GAP_COVER.load(Ordering::Acquire);
        let card_frames = if super::card_now() == super::Card::Up && to_card { super::CARD_FRAMES.load(Ordering::Relaxed) } else { 0 };
        let leave = super::leave_reason(part, ready.map(|r| r.elapsed()), game != 0, super::TOTAL.load(Ordering::Relaxed), s.opened.elapsed(), card_frames);
        let mode = super::esc_mode();
        // The key only counts with the screen in front (minimized, or another
        // program's, Esc is not ours); the old way, with any of our windows.
        let ours = match mode {
            super::EscMode::Minimize => front_now(hwnd) == super::Front::Screen,
            super::EscMode::Show => in_front(),
        };
        // SAFETY: a plain query of a key.
        let down = ready.is_none() && ours && unsafe { GetAsyncKeyState(ESCAPE) } < 0;
        let esc = s.esc.look(now, down, mode);
        super::ESC_HELD.store(s.esc.held(now), Ordering::Relaxed);
        let why = match (leave, esc) {
            (super::Leave::Game, _) => {
                let ms = super::HANDOFF_MS.load(Ordering::Relaxed);
                let (stay, fade) = (if s.over_game { super::STAY_P2 } else { super::STAY }, super::FADE);
                tracing::info!(
                    "splash: handoff ready_to_game_frame_ms={} second_frame={} stay_ms={} fade_ms={} part={part}",
                    if ms == u64::MAX { 0 } else { ms },
                    super::FRAMES_SINCE_READY.load(Ordering::Relaxed) >= 2,
                    stay.as_millis(),
                    fade.as_millis()
                );
                return Some(game);
            }
            (super::Leave::InGame, _) => {
                let window = crate::host::shown_in();
                super::HANDED_TO_CARD.store(true, Ordering::Release);
                super::CARD_GAP_COVER.store(false, Ordering::Release);
                tracing::info!(
                    part,
                    card_frames,
                    after_s = s.opened.elapsed().as_secs(),
                    "splash: the game's window has the card on its frames: the screen grows over it, shows it and fades; the card stays until the game is ready"
                );
                return Some(window);
            }
            (super::Leave::Early(why), _) => why,
            (_, super::EscDoes::Reveal) if mode == super::EscMode::Show => "Esc",
            (_, super::EscDoes::Reveal) => "Esc held: the user's choice; the title still waits for its pipelines",
            (_, super::EscDoes::Minimize) => {
                *minimize = true;
                tracing::info!(part, "splash: Esc: the screen is minimized, the shaders go on being prepared");
                return None;
            }
            _ => return None,
        };
        tracing::info!("splash: the game is shown before its first ready frame ({why})");
        // The game as it is: no card over it either (Esc held, or nothing came).
        super::CARD_REFUSED.store(true, Ordering::Release);
        super::card_off(why);
        Some(any())
    }

    /// The screen drawn into memory, no window: its pixels (blue green red)
    /// for a test. `opened` is when its part began.
    #[cfg(test)]
    pub(super) fn render(width: i32, height: i32, picture: Option<&Picture>, opened: Instant) -> Option<Vec<u32>> {
        render_steps(width, height, picture, &[(super::view(opened), None)])
    }

    /// The screen drawn into memory in steps, each a view and what of the
    /// screen is drawn again (none: all of it, as a new frame is): its
    /// pixels after the last, for a test.
    #[cfg(test)]
    pub(super) fn render_steps(width: i32, height: i32, picture: Option<&Picture>, steps: &[(super::View, Option<[i32; 4]>)]) -> Option<Vec<u32>> {
        let (font_file, face) = face();
        let mut frame = Frame::new(width, height, face, picture)?;
        for (view, area) in steps {
            draw(&mut frame, view, area.unwrap_or([0, 0, width, height]));
        }
        let pixels = frame.pixels().to_vec();
        drop(frame);
        if let Some(file) = font_file {
            // SAFETY: the path given to `AddFontResourceExW`.
            let _ = unsafe { RemoveFontResourceExW(PCWSTR(file.as_ptr()), FR_PRIVATE.0, None) };
        }
        Some(pixels)
    }

    /// The card's picture (`super::CardPicture`), drawn with the screen's own
    /// code on `larp-card`, at the size of the swap chain's buffers: all of it
    /// once for each size (the picture and the shade under the text), then
    /// only the band, when what it says changes (`super::band`,
    /// `super::repaint_due`, at most every `super::CARD_PAINT_GAP`).
    pub(super) struct Painter {
        picture: Option<Picture>,
        font_file: Option<Vec<u16>>,
        face: &'static str,
        frame: Option<Frame>,
        shown: Option<super::View>,
        painted: Instant,
        full: Option<std::sync::Arc<Vec<u8>>>,
        /// The numbers of the whole picture and of the band last drawn.
        numbers: (u64, u64),
    }

    impl Painter {
        pub(super) fn new() -> Painter {
            let (font_file, face) = face();
            Painter { picture: picture_of_the_screen(), font_file, face, frame: None, shown: None, painted: Instant::now(), full: None, numbers: (0, 0) }
        }

        /// The card for buffers of `width` by `height`, in the part that
        /// began at `opened`, if it changed since the last.
        pub(super) fn step(&mut self, (width, height): (u32, u32), opened: Instant) -> Option<std::sync::Arc<super::CardPicture>> {
            if !(64..=16384).contains(&width) || !(64..=16384).contains(&height) {
                return None;
            }
            let (w, h) = (width as i32, height as i32);
            let view = super::view(opened);
            if self.frame.as_ref().is_none_or(|f| f.width != w || f.height != h) {
                self.frame = None;
                let began = Instant::now();
                let mut frame = Frame::new(w, h, self.face, self.picture.as_ref())?;
                draw(&mut frame, &view, [0, 0, w, h]);
                self.full = Some(std::sync::Arc::new(rgba_of(frame.pixels(), w, [0, 0, w, h])));
                self.numbers.0 += 1;
                self.frame = Some(frame);
                tracing::info!(width, height, ms = began.elapsed().as_millis() as u64, "splash: the card is drawn at the size of the game's picture");
            } else {
                let since = self.painted.elapsed();
                if since < super::CARD_PAINT_GAP || !super::repaint_due(self.shown.as_ref(), &view, since) {
                    return None;
                }
                draw(self.frame.as_mut()?, &view, super::band(w, h));
            }
            self.painted = Instant::now();
            let [l, t, r, b] = super::band(w, h);
            let band = rgba_of(self.frame.as_mut()?.pixels(), w, [l, t, r, b]);
            self.numbers.1 += 1;
            self.shown = Some(view);
            Some(std::sync::Arc::new(super::CardPicture {
                size: (width, height),
                full_number: self.numbers.0,
                full: self.full.clone()?,
                band_number: self.numbers.1,
                band_at: (l as u32, t as u32),
                band_size: ((r - l).max(0) as u32, (b - t).max(0) as u32),
                band,
            }))
        }
    }

    impl Drop for Painter {
        fn drop(&mut self) {
            self.frame = None;
            if let Some(file) = &self.font_file {
                // SAFETY: the path given to `AddFontResourceExW`.
                let _ = unsafe { RemoveFontResourceExW(PCWSTR(file.as_ptr()), FR_PRIVATE.0, None) };
            }
        }
    }

    /// The pixels of `px` (blue green red, rows of `width`) in `[l, t, r, b]`
    /// as RGBA, opaque, rows top to bottom.
    pub(super) fn rgba_of(px: &[u32], width: i32, [l, t, r, b]: [i32; 4]) -> Vec<u8> {
        let mut out = Vec::with_capacity(((r - l).max(0) * (b - t).max(0) * 4) as usize);
        for y in t..b {
            let row = (y * width) as usize;
            for &p in &px[row + l as usize..row + r as usize] {
                out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]);
            }
        }
        out
    }

    /// The label's and the count's rectangles (left, right), the line's,
    /// whether the label is small and how wide the count is, as the screen
    /// lays them out at `width` by `height`.
    #[cfg(test)]
    pub(super) fn layout_at(width: i32, height: i32, said: &str, count: &str) -> Option<([i32; 2], [i32; 2], [i32; 2], bool, i32)> {
        let (font_file, face) = face();
        let frame = Frame::new(width, height, face, None)?;
        let unit = width.min(height) as f32 / BASE;
        let (ox, oy) = ((width as f32 - BASE * unit) * 0.5, (height as f32 - BASE * unit) * 0.5);
        let row = RECT { left: (ox + 32.0 * unit) as i32, top: (oy + 402.0 * unit) as i32, right: (ox + 448.0 * unit) as i32, bottom: (oy + 426.0 * unit) as i32 };
        let (label, count_at, small) = line_layout(frame.dc, &frame.fonts, said, count, row, unit);
        let count_w = measure(frame.dc, frame.fonts.count, count);
        drop(frame);
        if let Some(file) = font_file {
            // SAFETY: the path given to `AddFontResourceExW`.
            let _ = unsafe { RemoveFontResourceExW(PCWSTR(file.as_ptr()), FR_PRIVATE.0, None) };
        }
        Some(([label.left, label.right], [count_at.left, count_at.right], [row.left, row.right], small, count_w))
    }

    /// The taskbar while the screen covers the game (`super::Buttons`): the
    /// game's windows' buttons taken away, the game's name on the screen's,
    /// and the screen above the game's window when that is put in front.
    fn buttons(hwnd: HWND) {
        if !super::covering() {
            return;
        }
        let all: Vec<isize> = super::HIDDEN.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
        // Only the hidden windows the taskbar shows by themselves (not one
        // never shown, owned, or a tool window): those are the ones whose
        // button is taken now and given back at the end.
        let hidden: Vec<isize> = all.iter().copied().filter(|&window| on_taskbar(window)).collect();
        let asked = super::BUTTONS_ASKED.swap(false, Ordering::AcqRel);
        // SAFETY: a plain query.
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        let work = super::BUTTONS.lock().unwrap_or_else(|e| e.into_inner()).tick(Instant::now(), &hidden, asked, front);
        let leaving = STATE.with(|s| matches!(&*s.borrow(), Some(shown) if shown.leaving.is_some()));
        if work.raise && !leaving {
            // SAFETY: our own window, its place in the order only (not activated).
            let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
        if work.take.is_empty() {
            return;
        }
        let took = work.take.iter().filter(|&&window| super::taskbar::take(window)).count();
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!(hidden = all.len(), windows = work.take.len(), took, "splash: one taskbar button, the screen's (the game's icon), while it covers the game"));
        // The game's name on the screen's button, as it will be on the game's
        // own: the window it presents in, else the last with a button.
        let presenting = [super::GAME.load(Ordering::Acquire), super::LAST_SEEN.load(Ordering::Relaxed)];
        let Some(named_by) = presenting.into_iter().find(|w| *w != 0 && hidden.contains(w)).or_else(|| hidden.last().copied()) else { return };
        let named = super::BUTTONS.lock().unwrap_or_else(|e| e.into_inner()).named(caption(named_by));
        if let Some(name) = named {
            let wide = name.encode_wide_nul();
            // SAFETY: our own window and a text ending in a zero.
            let _ = unsafe { SetWindowTextW(hwnd, PCWSTR(wide.as_ptr())) };
        }
    }

    /// `window`'s text as the system keeps it: no message to its thread,
    /// which may be busy.
    fn caption(window: isize) -> String {
        let mut text = [0u16; 256];
        // SAFETY: a plain read into our buffer, its length given.
        let n = unsafe { InternalGetWindowText(HWND(window as *mut _), &mut text) };
        String::from_utf16_lossy(&text[..(n.max(0) as usize).min(text.len())])
    }

    fn tick(hwnd: HWND) {
        let now = Instant::now();
        let asked = STATE.with(|s| {
            let mut s = s.borrow_mut();
            let s = s.as_mut()?;
            let mut asked = Asked::default();
            // Over the game it is whole from its first frame (before 16/12 it faded
            // in over 400 ms, the desktop seen through it: "the game minimized").
            let mut alpha = if s.over_game { 255 } else { (255.0 * super::ease(now.duration_since(s.opened).as_secs_f32() / SHOW.as_secs_f32())) as u8 };
            if s.leaving.is_none()
                && let Some(game) = leaves(hwnd, s, now, &mut asked.minimize)
            {
                let from = rect(hwnd)?;
                let to = (game != 0 && in_front() && !s.over_game)
                    .then(|| rect(HWND(game as *mut _)).filter(|r| r[2] > r[0] && r[3] > r[1]).or_else(|| monitor(hwnd)))
                    .flatten();
                tracing::info!(after_s = s.opened.elapsed().as_secs(), grows = to.is_some(), "splash: the game's window opens");
                asked.above = to.is_some();
                let over = to.is_none().then_some(now);
                asked.reveal = over.is_some();
                s.leaving = Some(Leaving { from, to, game, began: now, over });
            }
            if let Some(l) = &mut s.leaving {
                if let (Some(to), None) = (l.to, l.over) {
                    let t = now.duration_since(l.began).as_secs_f32() / super::GROW.as_secs_f32();
                    asked.place = Some(super::grown(l.from, to, t));
                    asked.paint = true;
                    if t >= 1.0 {
                        l.over = Some(now);
                        asked.reveal = true;
                    }
                } else if let Some(over) = l.over {
                    let stay = if s.over_game { super::STAY_P2 } else { super::STAY };
                    let t = now.duration_since(over).saturating_sub(stay).as_secs_f32() / super::FADE.as_secs_f32();
                    if t >= 1.0 {
                        asked.close = Some(l.game);
                        return Some(asked);
                    }
                    alpha = alpha.min((255.0 * (1.0 - super::ease(t))).round() as u8);
                }
            } else {
                // Only when what it shows changed, or its bar moves, and only
                // the part that changes (before: all of it, 33 times a second).
                let since = now.duration_since(s.painted);
                if since >= super::PAINT_GAP && super::repaint_due(s.shown.as_ref(), &super::view(s.opened), since) {
                    s.painted = now;
                    asked.band = true;
                }
            }
            if alpha != s.alpha {
                s.alpha = alpha;
                asked.alpha = Some(alpha);
            }
            // Layered only while it fades in, and again from the moment it
            // leaves: shown whole, it is a plain window, which the window
            // manager need not blend. Layered again at the tick the game's
            // window opens, while the game is still hidden and the screen
            // still small (part 1) or as it was (over the game): the new
            // surface is painted cheaply before anything shows under it,
            // and it grows and fades layered, as it always did.
            if !super::keep_layered() {
                if s.layered && alpha == 255 && s.leaving.is_none() {
                    s.layered = false;
                    asked.layered = Some(false);
                } else if !s.layered && (alpha < 255 || s.leaving.is_some()) {
                    s.layered = true;
                    asked.layered = Some(true);
                }
            }
            watch(hwnd, s, now);
            // The PC kept awake while a part is prepared, from this thread.
            let awake = s.leaving.is_none() && crate::prep::keeps_awake();
            if awake != s.awake {
                s.awake = awake;
                asked.awake = Some(awake);
            }
            // The taskbar's button has the progress of the part.
            let (made, total) = (super::MADE.load(Ordering::Relaxed), super::TOTAL.load(Ordering::Relaxed));
            let progress = match super::taskbar::Progress::of(s.leaving.is_some() || super::ready_at().is_some(), made, total) {
                super::taskbar::Progress::Share(share) if crate::prep::notice(crate::prep::Notice::BigShader) => {
                    super::taskbar::Progress::Paused(share)
                }
                other => other,
            };
            // On battery: said beside the count (looked at every 5 s).
            if s.power_looked.is_none_or(|t| now.duration_since(t) >= std::time::Duration::from_secs(5)) {
                s.power_looked = Some(now);
                crate::prep::set_notice(crate::prep::Notice::OnBattery, s.leaving.is_none() && on_battery());
            }
            if s.progress != Some(progress) {
                s.progress = Some(progress);
                asked.progress = Some(progress);
            }
            Some(asked)
        });
        let Some(asked) = asked else { return };
        crate::prep::tick();
        if let Some(on) = asked.awake {
            keep_awake(on);
        }
        if let Some(progress) = asked.progress {
            super::taskbar::progress(hwnd.0 as isize, progress);
        }
        // SAFETY: calls on our own window and the title's, the state let go.
        unsafe {
            if let Some(game) = asked.close {
                super::reveal();
                if game != 0 && IsIconic(hwnd).as_bool() {
                    // Minimized: the game is shown minimized too, its button flashing.
                    let _ = ShowWindowAsync(HWND(game as *mut _), SW_SHOWMINNOACTIVE);
                    flash(HWND(game as *mut _));
                } else if game != 0 && in_front() {
                    let _ = SetForegroundWindow(HWND(game as *mut _));
                }
                let _ = DestroyWindow(hwnd);
                return;
            }
            if asked.minimize {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            if asked.above {
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            if let Some([l, t, r, b]) = asked.place {
                let _ = SetWindowPos(hwnd, None, l, t, r - l, b - t, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            if asked.layered == Some(true) {
                // Layered again as it leaves (before the game is shown,
                // below), opaque until the fade's first step, and painted
                // into the new surface at once.
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
            }
            if let Some(alpha) = asked.alpha {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
            }
            if asked.layered == Some(false) {
                // Shown whole: a plain window from now on (the system frees
                // what layering kept), painted again at once.
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as isize));
                let _ = RedrawWindow(Some(hwnd), None, None, RDW_ERASE | RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN | RDW_UPDATENOW);
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| tracing::info!("splash: shown whole, the screen is a plain window until it leaves (LARP_SPLASH_LAYERED=keep: layered throughout)"));
            }
            if asked.paint {
                let _ = InvalidateRect(Some(hwnd), None, false);
            } else if asked.band {
                let mut client = RECT::default();
                if GetClientRect(hwnd, &mut client).is_ok() {
                    let [l, t, r, b] = super::band(client.right - client.left, client.bottom - client.top);
                    if r > l && b > t {
                        let band = RECT { left: l, top: t, right: r, bottom: b };
                        let _ = InvalidateRect(Some(hwnd), Some(&band), false);
                    }
                }
            }
            if asked.reveal {
                let _ = UpdateWindow(hwnd);
                super::reveal();
            }
        }
    }

    /// `f`, and the end of the screen if it panics (nothing may unwind into
    /// the system; the thread's end shows the game).
    /// Whether (`x`, `y`) is on the button of the limit on the processor (`screen`: in the
    /// screen's coordinates, else the window's), while the title waits for its pipelines.
    fn cpu_button_at(hwnd: HWND, x: i32, y: i32, screen: bool) -> bool {
        if super::ready_at().is_some() {
            return false;
        }
        let mut client = RECT::default();
        let mut at = windows::Win32::Foundation::POINT { x, y };
        // SAFETY: plain queries of our own window.
        unsafe {
            if GetClientRect(hwnd, &mut client).is_err() || (screen && !ScreenToClient(hwnd, &mut at).as_bool()) {
                return false;
            }
        }
        super::on_cpu_button(at.x, at.y, client.right - client.left, client.bottom - client.top)
    }

    fn guarded(f: impl FnOnce()) -> LRESULT {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err() {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(1) };
        }
        LRESULT(0)
    }

    extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: the handling of our own window's messages.
        unsafe {
            match message {
                WM_TIMER if wparam.0 == TIMER => guarded(|| {
                    // (Before the tick, which may end the window.)
                    buttons(hwnd);
                    tick(hwnd);
                }),
                WM_PAINT => guarded(|| paint(hwnd)),
                WM_ERASEBKGND => LRESULT(1),
                // Dragged by any point in the first part; not over the game's window, nor over
                // the button of the limit on the processor (FAVELA 13/12).
                WM_NCHITTEST => {
                    let (x, y) = ((lparam.0 & 0xffff) as i16 as i32, ((lparam.0 >> 16) & 0xffff) as i16 as i32);
                    if cpu_button_at(hwnd, x, y, true) {
                        LRESULT(HTCLIENT as isize)
                    } else {
                        // (Over the game's window it is never dragged, in either part.)
                        let part = if over_game() { 2 } else { super::PART.load(Ordering::Relaxed) };
                        LRESULT(super::hit_test(part) as isize)
                    }
                }
                WM_SETCURSOR => {
                    let mut at = windows::Win32::Foundation::POINT::default();
                    let over = GetCursorPos(&mut at).is_ok() && cpu_button_at(hwnd, at.x, at.y, true);
                    let _ = SetCursor(LoadCursorW(None, if over { IDC_HAND } else { IDC_APPSTARTING }).ok());
                    LRESULT(1)
                }
                WM_LBUTTONDOWN => {
                    let (x, y) = ((lparam.0 & 0xffff) as i16 as i32, ((lparam.0 >> 16) & 0xffff) as i16 as i32);
                    if cpu_button_at(hwnd, x, y, false) {
                        guarded(|| super::cpu_press(true))
                    } else {
                        DefWindowProcW(hwnd, message, wparam, lparam)
                    }
                }
                // The arrows and C change the limit while the screen has the keyboard.
                WM_KEYDOWN if super::ready_at().is_none() && matches!(wparam.0, 0x25 | 0x27 | 0x43) => {
                    guarded(|| super::cpu_press(wparam.0 != 0x25))
                }
                WM_CLOSE => {
                    // Its X (the taskbar's) or Alt+F4 closes the game as the
                    // game's own window does: the title ends safely. Before
                    // the game's device there is nothing to end yet.
                    if crate::host::close_requested() {
                        tracing::info!("splash: closed by the user: the game ends");
                    } else {
                        super::reveal();
                        let _ = DestroyWindow(hwnd);
                    }
                    LRESULT(0)
                }
                WM_DISPLAYCHANGE | WM_DPICHANGED if over_game() => {
                    // Over the game's window: where that window is now.
                    let game = [super::GAME.load(Ordering::Acquire), super::LAST_SEEN.load(Ordering::Relaxed)]
                        .into_iter()
                        .find(|&w| w != 0 && exists(w));
                    if let Some([l, t, r, b]) = game.and_then(cover_of) {
                        let _ = SetWindowPos(hwnd, None, l, t, r - l, b - t, SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                    LRESULT(0)
                }
                WM_DESTROY => {
                    let _ = KillTimer(Some(hwnd), TIMER);
                    let awake = STATE.with(|s| s.try_borrow().ok().is_some_and(|s| s.as_ref().is_some_and(|s| s.awake)));
                    if awake {
                        keep_awake(false);
                    }
                    SCREEN.store(0, Ordering::Release);
                    // The workers have every core again.
                    crate::pipeline::leave_cores(false, 0);
                    say_cost();
                    forget();
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, message, wparam, lparam),
            }
        }
    }

    fn paint(hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let began = Instant::now();
        // SAFETY: the paint of our own window; the frame is ours.
        unsafe {
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let (width, height) = (client.right - client.left, client.bottom - client.top);
            // What it is to show, looked at once (before the paint, under a
            // short borrow). The copy to the window is clipped to the region
            // the system asks for: if the band is to change, or the frame
            // is to be made anew, that region takes the band, or all of
            // it, first, so what is said to be shown is what the window
            // shows, never a count left behind by a paint asked for
            // elsewhere (the screen dragged off the edge and back).
            let (view, widen) = STATE.with(|s| {
                let s = s.borrow();
                let Some(s) = s.as_ref() else { return (None, None) };
                if s.leaving.as_ref().is_some_and(|l| l.to.is_some()) {
                    return (None, None);
                }
                let view = super::view(s.opened);
                let widen = if s.frame.as_ref().is_none_or(|f| f.width != width || f.height != height) {
                    Some(None)
                } else if s.shown.as_ref() != Some(&view) {
                    Some(Some(super::band(width, height)))
                } else {
                    None
                };
                (Some(view), widen)
            });
            if width > 0 && height > 0 {
                match widen {
                    Some(None) => {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    Some(Some([l, t, r, b])) if r > l && b > t => {
                        let _ = InvalidateRect(Some(hwnd), Some(&RECT { left: l, top: t, right: r, bottom: b }), false);
                    }
                    _ => {}
                }
            }
            let dc = BeginPaint(hwnd, &mut ps);
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                let Some(s) = s.as_mut() else { return };
                if width <= 0 || height <= 0 {
                    return;
                }
                // Growing: the last picture of the screen, scaled to fit,
                // on the kit's dark colour.
                if let Some(leaving) = s.leaving.as_ref().filter(|l| l.to.is_some())
                    && let Some(frame) = s.frame.as_ref()
                {
                    // The picture fills the window (its shape kept, the excess cut), never a square in the middle with plain sides.
                    let brush = CreateSolidBrush(colour(tint::GROUND));
                    FillRect(dc, &client, brush);
                    let _ = DeleteObject(brush.into());
                    let (x, y, w, h) = super::fitted(frame.width as f32, frame.height as f32, width as f32, height as f32, true);
                    // The smooth way takes too long at each step: at the last alone.
                    SetStretchBltMode(dc, if leaving.over.is_some() { HALFTONE } else { COLORONCOLOR });
                    let _ = SetBrushOrgEx(dc, 0, 0, None);
                    let _ = StretchBlt(dc, x as i32, y as i32, w as i32, h as i32, Some(frame.dc), 0, 0, frame.width, frame.height, SRCCOPY);
                    s.cost.note(began.elapsed(), (width as u64) * (height as u64), true, true);
                    return;
                }
                let fresh = s.frame.as_ref().is_none_or(|f| f.width != width || f.height != height);
                if fresh {
                    s.frame = None;
                    s.frame = Frame::new(width, height, s.face, s.picture.as_ref());
                }
                let Some(frame) = s.frame.as_mut() else { return };
                // What the system asks for and what changes as it loads (a
                // new frame: all of it); the rest is as the last paint left it.
                let asked = ps.rcPaint;
                let area = if fresh {
                    [0, 0, width, height]
                } else {
                    super::repainted([asked.left, asked.top, asked.right, asked.bottom], width, height)
                };
                let view = view.unwrap_or_else(|| super::view(s.opened));
                draw(frame, &view, area);
                let [l, t, r, b] = area;
                let _ = BitBlt(dc, l, t, r - l, b - t, Some(frame.dc), l, t, SRCCOPY);
                s.shown = Some(view);
                let whole = area == [0, 0, width, height];
                s.cost.note(began.elapsed(), ((r - l) as u64) * ((b - t) as u64), whole, false);
            });
            let _ = EndPaint(hwnd, &ps);
        }
    }

    fn colour([r, g, b]: [u8; 3]) -> COLORREF {
        COLORREF(u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16))
    }

    fn channels(p: u32) -> [f32; 3] {
        [((p >> 16) & 0xff) as f32, ((p >> 8) & 0xff) as f32, (p & 0xff) as f32]
    }

    fn mix(a: [f32; 3], b: [u8; 3], t: f32) -> [f32; 3] {
        std::array::from_fn(|i| a[i] + (f32::from(b[i]) - a[i]) * t)
    }

    fn pack(c: [f32; 3]) -> u32 {
        let [r, g, b] = c.map(|v| v.round().clamp(0.0, 255.0) as u32);
        (r << 16) | (g << 8) | b
    }

    /// The screen's background once for its size: the picture filling it,
    /// its shape kept (cut at the sides if it is not square), and the shade
    /// at its foot under the text; without it, the neutral backdrop: graphite
    /// going darker to the foot with a soft amber glow high up (nothing of the
    /// game's, and never a flat blue).
    pub(super) fn background(width: i32, height: i32, picture: Option<&Picture>) -> Vec<u32> {
        let mut px = neutral(width, height);
        if let Some(p) = picture.filter(|p| p.width != 0 && p.height != 0) {
            let (x0, y0, w, h) = super::fitted(p.width as f32, p.height as f32, width as f32, height as f32, true);
            draw_picture(&mut px, width, height, p, x0, y0, w, h);
        }
        let unit = width.min(height) as f32 / BASE;
        let (from, to) = (318.0 * unit, height as f32);
        for y in (from as i32).max(0)..height {
            let t = ((y as f32 - from) / (to - from)).clamp(0.0, 1.0);
            let shade = 0.88 * t * t * (3.0 - 2.0 * t);
            for q in &mut px[(y * width) as usize..((y + 1) * width) as usize] {
                *q = pack(mix(channels(*q), tint::GROUND, shade));
            }
        }
        px
    }

    /// The neutral backdrop: the launcher's graphite (`#17181B` at the top to
    /// `#0E0F11` at the foot) with an amber glow (`#E8A04A`, at most 14%) high
    /// up in the middle.
    fn neutral(width: i32, height: i32) -> Vec<u32> {
        let (w, h) = (width.max(1) as usize, height.max(1) as usize);
        let mut px = Vec::with_capacity(w * h);
        let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.30);
        let reach = (w.max(h) as f32) * 0.55;
        for y in 0..h {
            let v = y as f32 / (h - 1).max(1) as f32;
            let base = mix(tint::GRAPHITE_TOP.map(f32::from), tint::GROUND, v);
            for x in 0..w {
                let d = (((x as f32 - cx).powi(2) + ((y as f32 - cy) * 1.25).powi(2)).sqrt() / reach).clamp(0.0, 1.0);
                let glow = 0.14 * (1.0 - d) * (1.0 - d);
                px.push(pack(mix(base, tint::AMBER_GLOW, glow)));
            }
        }
        px
    }

    /// `p` into the rectangle at (`x0`, `y0`) of `w` by `h` (which may pass
    /// the frame's edges), over what is there: each pixel the mean of
    /// enough samples to cover what it stands for when it is made smaller.
    #[allow(clippy::too_many_arguments)]
    fn draw_picture(px: &mut [u32], width: i32, height: i32, p: &Picture, x0: f32, y0: f32, w: f32, h: f32) {
        let (pw, ph) = (p.width as usize, p.height as usize);
        let at = |x: usize, y: usize| -> [f32; 4] {
            let i = (y.min(ph - 1) * pw + x.min(pw - 1)) * 4;
            std::array::from_fn(|c| f32::from(p.rgba[i + c]))
        };
        let sample = |u: f32, v: f32| -> [f32; 4] {
            let (u, v) = (u.max(0.0), v.max(0.0));
            let (ux, vy) = (u.floor() as usize, v.floor() as usize);
            let (fu, fv) = (u.fract(), v.fract());
            let (a, b, c, d) = (at(ux, vy), at(ux + 1, vy), at(ux, vy + 1), at(ux + 1, vy + 1));
            std::array::from_fn(|k| (a[k] * (1.0 - fu) + b[k] * fu) * (1.0 - fv) + (c[k] * (1.0 - fu) + d[k] * fu) * fv)
        };
        let (sx, sy) = (pw as f32 / w, ph as f32 / h);
        let n = (sx.max(sy).ceil() as usize).clamp(1, 4);
        let (ya, yb) = ((y0.floor() as i32).max(0), ((y0 + h).ceil() as i32).min(height));
        let (xa, xb) = ((x0.floor() as i32).max(0), ((x0 + w).ceil() as i32).min(width));
        for y in ya..yb {
            for x in xa..xb {
                let mut s = [0.0f32; 4];
                for j in 0..n {
                    for i in 0..n {
                        let fx = x as f32 + (i as f32 + 0.5) / n as f32 - x0;
                        let fy = y as f32 + (j as f32 + 0.5) / n as f32 - y0;
                        let one = sample(fx * sx - 0.5, fy * sy - 0.5);
                        for (sum, v) in s.iter_mut().zip(one) {
                            *sum += v;
                        }
                    }
                }
                let count = (n * n) as f32;
                let i = (y * width + x) as usize;
                let under = channels(px[i]);
                let keep = 1.0 - s[3] / count / 255.0;
                px[i] = pack(std::array::from_fn(|k| s[k] / count + under[k] * keep));
            }
        }
    }

    /// A bar with round ends from `a` to `b` (its ends' centres) at `cy`, of
    /// radius `r`, over what is there by `opacity`: in `left`'s colour at
    /// `from` going to `right`'s at `to`.
    #[allow(clippy::too_many_arguments)]
    fn capsule(px: &mut [u32], width: i32, height: i32, a: f32, b: f32, cy: f32, r: f32, (left, right, from, to): ([u8; 3], [u8; 3], f32, f32), opacity: f32) {
        if b < a {
            return;
        }
        let (ya, yb) = (((cy - r - 1.0).floor() as i32).max(0), ((cy + r + 1.0).ceil() as i32).min(height));
        let (xa, xb) = (((a - r - 1.0).floor() as i32).max(0), ((b + r + 1.0).ceil() as i32).min(width));
        for y in ya..yb {
            let dy = y as f32 + 0.5 - cy;
            for x in xa..xb {
                let fx = x as f32 + 0.5;
                let dx = if fx < a { a - fx } else if fx > b { fx - b } else { 0.0 };
                let cover = (r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) * opacity;
                if cover > 0.0 {
                    let t = ((fx - from) / (to - from).max(1.0)).clamp(0.0, 1.0);
                    let c = mix(left.map(f32::from), right, t);
                    let c = c.map(|v| v.round().clamp(0.0, 255.0) as u8);
                    let i = (y * width + x) as usize;
                    px[i] = pack(mix(channels(px[i]), c, cover));
                }
            }
        }
    }

    /// A frame line at the window's edge, where it is in `[l, t, r, b]` (what
    /// was just put back from the background: it is mixed over the pixel, so
    /// never twice over the same one).
    fn edge(px: &mut [u32], width: i32, height: i32, [l, t, r, b]: [i32; 4]) {
        let mut put = |x: i32, y: i32| {
            if x < l || x >= r || y < t || y >= b {
                return;
            }
            let i = (y * width + x) as usize;
            px[i] = pack(mix(channels(px[i]), tint::EDGE, 0.5));
        };
        for x in 0..width {
            put(x, 0);
            put(x, height - 1);
        }
        for y in 1..height - 1 {
            put(0, y);
            put(width - 1, y);
        }
    }

    /// How wide `s` is in `font` on `dc`, in its pixels.
    fn measure(dc: HDC, font: HFONT, s: &str) -> i32 {
        let wide: Vec<u16> = s.encode_utf16().collect();
        if wide.is_empty() {
            return 0;
        }
        let mut size = windows::Win32::Foundation::SIZE::default();
        // SAFETY: our memory device and font, a text of its length, and our structure.
        unsafe {
            let old = SelectObject(dc, font.into());
            let _ = GetTextExtentPoint32W(dc, &wide, &mut size);
            SelectObject(dc, old);
        }
        size.cx
    }

    /// Where the label (`said`) and the count go on the line `row`
    /// (`super::split_line`): the count measured, at the right; the label
    /// left of it, 8 units apart, in the small font if it does not fit in
    /// its own (`super::label_small`). The label's and the count's
    /// rectangles, and whether the label is small.
    fn line_layout(dc: HDC, fonts: &Fonts, said: &str, count: &str, row: RECT, unit: f32) -> (RECT, RECT, bool) {
        let count_w = measure(dc, fonts.count, count);
        let ([ll, lr], [cl, cr]) = super::split_line(count_w, row.left, row.right, (8.0 * unit).round() as i32);
        let small = super::label_small(measure(dc, fonts.title, said), lr - ll);
        (RECT { left: ll, right: lr, ..row }, RECT { left: cl, right: cr, ..row }, small)
    }

    fn text(dc: HDC, font: HFONT, c: [u8; 3], s: &str, mut r: RECT, format: DRAW_TEXT_FORMAT) {
        let mut wide: Vec<u16> = s.encode_utf16().collect();
        if wide.is_empty() {
            return;
        }
        // SAFETY: our memory device and font, a text of its length.
        unsafe {
            let old = SelectObject(dc, font.into());
            SetTextColor(dc, colour(c));
            DrawTextW(dc, &mut wide, &mut r, format | DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER);
            SelectObject(dc, old);
        }
    }

    /// The screen, laid out in a square of [`BASE`] scaled to the window's
    /// shorter side: the text over the shade at its foot, the bar, the time
    /// left and Esc, as `view` has them. Only `area` (left, top, right,
    /// bottom) is put back from the background first, and it holds all that
    /// changes (`super::band`, `super::repainted`): the rest of the frame is
    /// as the last draw left it, the same.
    fn draw(frame: &mut Frame, view: &super::View, area: [i32; 4]) {
        let (w, h) = (frame.width, frame.height);
        let unit = w.min(h) as f32 / BASE;
        let (ox, oy) = ((w as f32 - BASE * unit) * 0.5, (h as f32 - BASE * unit) * 0.5);
        let at = |x: f32, y: f32| (ox + x * unit, oy + y * unit);
        let area = super::inside(area, w, h);
        // SAFETY: GDI's work on the bitmap is done before ours.
        let _ = unsafe { GdiFlush() };
        let back = std::mem::take(&mut frame.back);
        let px = frame.pixels();
        let [left, top, right, bottom] = area;
        if area == [0, 0, w, h] {
            px.copy_from_slice(&back);
        } else {
            for y in top..bottom {
                let row = (y * w) as usize;
                let (from, to) = (row + left as usize, row + right as usize);
                px[from..to].copy_from_slice(&back[from..to]);
            }
        }
        frame.back = back;
        let px = frame.pixels();
        // The bar: the share made, or (before there is a count) a piece
        // that moves.
        let ((x0, cy), (x1, _)) = (at(32.0, 436.0), at(448.0, 436.0));
        let r = (3.0 * unit).max(1.5);
        let (a, b) = (x0 + r, x1 - r);
        let paint = (tint::AMBER, tint::ROSE, a, b);
        capsule(px, w, h, a, b, cy, r, (tint::TRACK, tint::TRACK, a, b), 1.0);
        match view.bar {
            super::Bar::Share(made, total) => {
                let share = if total == 0 { 1.0 } else { made as f32 / total.max(1) as f32 };
                capsule(px, w, h, a, a + (b - a) * share.clamp(0.0, 1.0), cy, r, paint, 1.0);
            }
            super::Bar::Moving(t) => {
                let (s0, s1) = (t.clamp(0.0, 1.0), (t + 0.3).clamp(0.0, 1.0));
                capsule(px, w, h, a + (b - a) * s0, a + (b - a) * s1, cy, r, paint, 0.9);
            }
        }
        edge(px, w, h, area);
        let dc = frame.dc;
        let line = |y: f32, half: f32| {
            let ((l, t), (rr, bb)) = (at(32.0, y - half), at(448.0, y + half));
            RECT { left: l as i32, top: t as i32, right: rr as i32, bottom: bb as i32 }
        };
        if let Some(note) = &view.note {
            let mut room = line(392.0, 10.0);
            if view.cpu.is_some() {
                room.right = super::cpu_button(w, h)[0] - (6.0 * unit) as i32;
            }
            text(dc, frame.fonts.small, tint::DIM, note, room, DT_LEFT | DT_END_ELLIPSIS);
        }
        if let Some(cpu) = &view.cpu {
            let at_100 = crate::prep::cpu_limit() >= 100;
            text(dc, frame.fonts.small, if at_100 { tint::DIM } else { tint::COUNT }, cpu, line(392.0, 10.0), DT_RIGHT);
        }
        // What is being done and the count on one line, never over each other
        // (FAVELA 16/12: the count was drawn over a long label, "2.295 / 21.489"
        // over "Parte 2 de 2: o jogo está pedindo os shaders do mundo…").
        let (label, count, small) = line_layout(dc, &frame.fonts, view.said, &view.count, line(414.0, 12.0), unit);
        text(dc, if small { frame.fonts.small } else { frame.fonts.title }, tint::TEXT, view.said, label, DT_LEFT | DT_END_ELLIPSIS);
        text(dc, frame.fonts.count, tint::COUNT, &view.count, count, DT_RIGHT);
        // The times at the left and Esc at the right, the same way (Esc never more than half).
        let times_line = line(457.0, 10.0);
        let skip_w = view.skip.map_or(0, |skip| measure(dc, frame.fonts.small, skip).min((times_line.right - times_line.left) * 11 / 20));
        let (times_at, skip_at) = super::split_line(skip_w, times_line.left, times_line.right, (8.0 * unit).round() as i32);
        if let Some(times) = &view.times {
            text(dc, frame.fonts.small, tint::TEXT_2, times, RECT { left: times_at[0], right: times_at[1], ..times_line }, DT_LEFT | DT_END_ELLIPSIS);
        }
        if let Some(skip) = view.skip {
            text(dc, frame.fonts.small, tint::DIM, skip, RECT { left: skip_at[0], right: skip_at[1], ..times_line }, DT_RIGHT | DT_END_ELLIPSIS);
        }
        // SAFETY: GDI's text is in the bitmap before it is copied.
        let _ = unsafe { GdiFlush() };
    }
}

/// The taskbar's buttons, by the shell's `ITaskbarList` (called by hand: no
/// feature of the `windows` crate is needed). Made on the screen's thread
/// when first needed, used there only, and let go at its end.
mod taskbar {
    use std::cell::Cell;
    use std::ffi::c_void;

    /// A COM class or interface id (read by COM only).
    #[repr(C)]
    #[allow(dead_code)]
    struct Guid(u32, u16, u16, [u8; 8]);

    /// `CLSID_TaskbarList`, {56FDF344-FD6D-11D0-958A-006097C9A090}.
    const CLASS: Guid = Guid(0x56FD_F344, 0xFD6D, 0x11D0, [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90]);
    /// `IID_ITaskbarList`, {56FDF342-FD6D-11D0-958A-006097C9A090}.
    const INTERFACE: Guid = Guid(0x56FD_F342, 0xFD6D, 0x11D0, [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90]);
    /// `IID_ITaskbarList3`, {EA1AFB91-9E28-4B86-90E9-9E9F8A5EEFAF}: the same
    /// and the button's progress.
    const INTERFACE3: Guid = Guid(0xEA1A_FB91, 0x9E28, 0x4B86, [0x90, 0xE9, 0x9E, 0x9F, 0x8A, 0x5E, 0xEF, 0xAF]);
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const CLSCTX_INPROC_SERVER: u32 = 0x1;

    /// The functions of `ITaskbarList3`, in its order (`IUnknown`'s three
    /// first, then `ITaskbarList`'s and `ITaskbarList2`'s); past
    /// `delete_tab` only when the object is one ([`THREE`]).
    #[repr(C)]
    struct Functions {
        _query_interface: usize,
        _add_ref: usize,
        release: unsafe extern "system" fn(this: *mut c_void) -> u32,
        hr_init: unsafe extern "system" fn(this: *mut c_void) -> i32,
        add_tab: unsafe extern "system" fn(this: *mut c_void, window: isize) -> i32,
        delete_tab: unsafe extern "system" fn(this: *mut c_void, window: isize) -> i32,
        _activate_tab: usize,
        _set_active_alt: usize,
        _mark_fullscreen_window: usize,
        set_progress_value: unsafe extern "system" fn(this: *mut c_void, window: isize, done: u64, total: u64) -> i32,
        set_progress_state: unsafe extern "system" fn(this: *mut c_void, window: isize, flags: u32) -> i32,
    }

    /// What the screen's button shows of the progress.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Progress {
        /// Nothing (the game is about to be shown).
        None,
        /// Moving, with no count yet.
        Moving,
        /// Thousandths made.
        Share(u32),
        /// Thousandths made, paused: a big shader takes its time.
        Paused(u32),
    }

    impl Progress {
        /// For `made` of `total`, or nothing once `done` (the title has its
        /// input, or the screen leaves).
        pub(super) fn of(done: bool, made: u64, total: u64) -> Progress {
            match (done, total) {
                (true, _) => Progress::None,
                (false, 0) => Progress::Moving,
                (false, total) => Progress::Share((made.min(total) * 1000 / total) as u32),
            }
        }
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *const c_void, model: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(class: *const Guid, outer: *mut c_void, context: u32, interface: *const Guid, object: *mut *mut c_void) -> i32;
    }

    thread_local! {
        /// Whether this is the screen's thread, the only one that makes the object.
        static HERE: Cell<bool> = const { Cell::new(false) };
        /// Whether the object was asked for on this thread.
        static TRIED: Cell<bool> = const { Cell::new(false) };
        /// The object; null before it is made, or when it could not be.
        static LIST: Cell<*mut c_void> = const { Cell::new(std::ptr::null_mut()) };
        /// Whether COM was started here (and is to be ended).
        static COM: Cell<bool> = const { Cell::new(false) };
        /// Whether the object is an `ITaskbarList3` (has the progress).
        static THREE: Cell<bool> = const { Cell::new(false) };
    }

    /// This thread is the screen's.
    pub(super) fn here() {
        HERE.with(|h| h.set(true));
    }

    /// The functions of `object`.
    ///
    /// # Safety
    /// `object` is a live `ITaskbarList`.
    unsafe fn functions<'a>(object: *mut c_void) -> &'a Functions {
        // SAFETY: a COM object starts with the address of its functions.
        unsafe { &**object.cast::<*const Functions>() }
    }

    /// The object, made at the first call on the screen's thread; none on
    /// another thread or if the shell gave none.
    fn list() -> Option<*mut c_void> {
        if !HERE.with(Cell::get) {
            return None;
        }
        if !TRIED.with(|t| t.replace(true)) {
            // SAFETY: COM on this thread (an apartment of its own: the screen's
            // message loop serves it), then one object of the shell's, kept.
            unsafe {
                let started = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED);
                COM.with(|c| c.set(started >= 0));
                let mut object: *mut c_void = std::ptr::null_mut();
                let mut made = CoCreateInstance(&CLASS, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &INTERFACE3, &mut object);
                THREE.with(|t| t.set(made >= 0 && !object.is_null()));
                if made < 0 || object.is_null() {
                    object = std::ptr::null_mut();
                    made = CoCreateInstance(&CLASS, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &INTERFACE, &mut object);
                }
                if made < 0 || object.is_null() {
                    tracing::warn!(result = format_args!("{made:#010x}"), "splash: no taskbar list: the screen and the game may each have a button");
                } else {
                    let init = (functions(object).hr_init)(object);
                    if init < 0 {
                        tracing::warn!(result = format_args!("{init:#010x}"), "splash: the taskbar list did not start: the screen and the game may each have a button");
                        (functions(object).release)(object);
                    } else {
                        LIST.with(|l| l.set(object));
                    }
                }
            }
        }
        let object = LIST.with(Cell::get);
        (!object.is_null()).then_some(object)
    }

    /// Takes `window`'s taskbar button away; whether the taskbar did.
    pub(super) fn take(window: isize) -> bool {
        let Some(object) = list() else { return false };
        // SAFETY: this thread's live object; a window that is gone is refused.
        let result = unsafe { (functions(object).delete_tab)(object, window) };
        result >= 0
    }

    /// Gives `window` its taskbar button again; whether the taskbar did.
    pub(super) fn give(window: isize) -> bool {
        let Some(object) = list() else { return false };
        // SAFETY: this thread's live object; a window that is gone is refused.
        let result = unsafe { (functions(object).add_tab)(object, window) };
        result >= 0
    }

    /// Shows `progress` on `window`'s button (the screen's); nothing if the
    /// shell has no `ITaskbarList3`.
    pub(super) fn progress(window: isize, progress: Progress) {
        let Some(object) = list() else { return };
        if !THREE.with(Cell::get) {
            return;
        }
        const NO_PROGRESS: u32 = 0;
        const INDETERMINATE: u32 = 0x1;
        const NORMAL: u32 = 0x2;
        // SAFETY: this thread's live `ITaskbarList3`; a window that is gone is refused.
        unsafe {
            let f = functions(object);
            match progress {
                Progress::None => {
                    (f.set_progress_state)(object, window, NO_PROGRESS);
                }
                Progress::Moving => {
                    (f.set_progress_state)(object, window, INDETERMINATE);
                }
                Progress::Share(share) => {
                    (f.set_progress_state)(object, window, NORMAL);
                    (f.set_progress_value)(object, window, u64::from(share), 1000);
                }
                Progress::Paused(share) => {
                    const PAUSED: u32 = 0x8;
                    (f.set_progress_state)(object, window, PAUSED);
                    (f.set_progress_value)(object, window, u64::from(share), 1000);
                }
            }
        }
    }

    /// Lets the object and COM go, at the end of the screen's thread.
    pub(super) fn end() {
        let object = LIST.with(|l| l.replace(std::ptr::null_mut()));
        if !object.is_null() {
            // SAFETY: our one reference to it.
            unsafe { (functions(object).release)(object) };
        }
        if COM.with(|c| c.replace(false)) {
            // SAFETY: once, for the start that succeeded on this thread.
            unsafe { CoUninitialize() };
        }
        TRIED.with(|t| t.set(false));
        THREE.with(|t| t.set(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_left_is_the_rates() {
        let s = Duration::from_secs;
        assert_eq!(eta(s(1), 500, 100), None);
        assert_eq!(eta(s(10), 0, 100), None);
        assert_eq!(eta(s(10), 1000, 2500), Some(25));
        assert_eq!(thousands(88_576), "88.576");
        assert_eq!(thousands(7), "7");
    }

    #[test]
    fn one_taskbar_button_the_screens_while_it_covers_then_the_games() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut b = Buttons::new();
        // No window of the game's yet: nothing to take (the screen's is the one button).
        assert_eq!(b.tick(t0, &[], false, 0), ButtonWork::default());
        // The game's window comes: its button goes at once...
        assert_eq!(b.tick(ms(16), &[7], true, 0), ButtonWork { take: vec![7], raise: false });
        // ...not at every tick...
        assert!(b.tick(ms(32), &[7], false, 0).take.is_empty());
        // ...again a little after (the taskbar adds it when the window is shown)...
        assert_eq!(b.tick(ms(16 + 300), &[7], false, 0).take, [7]);
        assert!(b.tick(ms(400), &[7], false, 0).take.is_empty());
        // ...and every while in any case.
        assert!(b.tick(ms(316 + 1499), &[7], false, 0).take.is_empty());
        assert_eq!(b.tick(ms(316 + 1500), &[7], false, 0).take, [7]);
        // The game's window put in front: the screen goes above it, its button is taken again.
        assert_eq!(b.tick(ms(2000), &[7], false, 7), ButtonWork { take: vec![7], raise: true });
        // Still in front: raised once.
        assert!(!b.tick(ms(2016), &[7], false, 7).raise);
        // Another program in front, then a window that is not the game's: nothing.
        assert!(!b.tick(ms(2032), &[7], false, 99).raise);
        assert!(!b.tick(ms(2048), &[7], false, 0).raise);
        // A second window of the game's (the second part hides them all).
        assert_eq!(b.tick(ms(2064), &[7, 8], true, 0).take, [7, 8]);
        // The game is shown: every window whose button was taken gets it back, once.
        assert_eq!(b.give_back(), Some(vec![7, 8]));
        assert_eq!(b.give_back(), None);
        // And nothing is taken afterwards.
        assert_eq!(b.tick(ms(9000), &[7], true, 7), ButtonWork::default());
    }

    #[test]
    fn a_window_with_a_button_that_comes_later_loses_it_at_once_and_only_those_get_one_back() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut b = Buttons::new();
        // Window 8 hidden too, but never shown (or owned, or a tool window):
        // left out of the list by `screen::buttons`; 7 is.
        assert_eq!(b.tick(t0, &[7], true, 0).take, [7]);
        assert!(b.tick(ms(16), &[7], false, 0).take.is_empty());
        // 9 is shown later, with nothing asked: its button goes at this tick,
        // not at the next while.
        assert_eq!(b.tick(ms(32), &[7, 9], false, 0).take, [7, 9]);
        assert!(b.tick(ms(48), &[7, 9], false, 0).take.is_empty());
        // Given back: only what was taken (never 8, which had no button).
        assert_eq!(b.give_back(), Some(vec![7, 9]));
    }

    #[test]
    fn only_the_windows_the_taskbar_shows_by_themselves_have_a_button() {
        let (tool, app, plain) = (TOOL_WINDOW, APP_WINDOW, 0x0000_0100); // WS_EX_WINDOWEDGE: no matter
        // A plain top-level window shown: yes; not shown: no.
        assert!(has_button(true, false, 0));
        assert!(has_button(true, false, plain));
        assert!(!has_button(false, false, 0));
        // Owned, or a tool window: no...
        assert!(!has_button(true, true, 0));
        assert!(!has_button(true, false, tool));
        // ...unless it asks for one.
        assert!(has_button(true, true, app));
        assert!(has_button(true, false, tool | app));
        assert!(!has_button(false, false, app));
    }

    #[test]
    fn a_screen_that_covered_no_window_still_gives_its_button_up() {
        let mut b = Buttons::new();
        // Shown before the game had a window (Esc, or nothing listed): nothing to
        // give back, and the screen's own button goes all the same.
        assert_eq!(b.give_back(), Some(Vec::new()));
        assert_eq!(b.give_back(), None);
    }

    #[test]
    fn the_screens_button_has_the_games_name_once_it_has_one() {
        let mut b = Buttons::new();
        assert_eq!(b.named(String::new()), None);
        assert_eq!(b.named("   ".into()), None);
        assert_eq!(b.named("Game".into()), Some("Game".into()));
        // The same again: nothing to do.
        assert_eq!(b.named("Game".into()), None);
        assert_eq!(b.named("Game (DX12)".into()), Some("Game (DX12)".into()));
        // The rates the engine adds to the game's window's text are left out.
        assert_eq!(b.named("Game | larp 31 fps 32.1 ms/frame 4100 draws/frame".into()), Some("Game".into()));
        assert_eq!(b.named("Game | larp 29 fps 34.0 ms/frame 3900 draws/frame".into()), None);
        assert_eq!(b.named(" | larp 30 fps".into()), None);
    }

    #[test]
    fn the_screen_is_in_the_middle_and_grows_to_the_games() {
        assert_eq!(side_for(96, 1920, 1040), 480);
        assert_eq!(side_for(192, 3840, 2080), 960);
        assert_eq!(side_for(192, 1000, 500), 450);
        assert_eq!(placed(0, 0, 1920, 1040, 480), (720, 280, 480));
        let (from, to) = ([720, 280, 1200, 760], [0, 0, 3840, 2160]);
        assert_eq!(grown(from, to, 0.0), from);
        assert_eq!(grown(from, to, 1.0), to);
        assert_eq!(grown(from, to, 7.0), to);
    }

    #[test]
    fn a_square_picture_fills_a_wide_screen_cut_not_boxed() {
        // 480 by 480 into 1920 by 1080: as wide as the screen, taller than it, centred.
        let (x, y, w, h) = fitted(480.0, 480.0, 1920.0, 1080.0, true);
        assert_eq!((x, w), (0.0, 1920.0));
        assert!(h >= 1080.0 && y <= 0.0 && (y + h - 1080.0 - (-y)).abs() < 0.5);
        // Fitted (the old way) is a box with plain sides.
        let (x, _, w, _) = fitted(480.0, 480.0, 1920.0, 1080.0, false);
        assert!(x > 0.0 && w < 1920.0);
    }

    #[test]
    fn each_part_says_what_it_is_doing() {
        assert_eq!(status_key(false, 1, true, 0), "splash.starting");
        assert_eq!(status_key(false, 1, true, 60_621), "splash.part1");
        assert_eq!(status_key(false, 2, true, 22_900), "splash.part2");
        // A warm cache has one part, and says only that it loads.
        assert_eq!(status_key(false, 1, false, 88_593), "splash.loading");
        assert_eq!(status_key(false, 2, false, 5_000), "splash.loading");
        assert_eq!(status_key(true, 1, true, 60_621), "splash.opening");
        assert_eq!(status_key(true, 2, true, 22_900), "splash.opening");
        // The second part's screen up before the title created it: counting.
        assert_eq!(status_key(false, 2, true, 0), "splash.counting");
    }

    #[test]
    fn part2_counting_ignores_no_count() {
        let s = Duration::from_secs;
        // The first part with nothing listed for 3 minutes: the game is shown.
        assert_eq!(leave_reason(1, None, false, 0, s(180), 0), Leave::Early("no shaders were listed"));
        assert_eq!(leave_reason(1, None, false, 0, s(179), 0), Leave::Stay);
        // The second part counting (no total while the title creates it): never.
        assert_eq!(leave_reason(2, None, false, 0, s(180), 0), Leave::Stay);
        assert_eq!(leave_reason(2, None, false, 0, s(3600), 0), Leave::Stay);
    }

    #[test]
    fn no_most_never_reveals_by_total_time() {
        let s = Duration::from_secs;
        // However long a part takes (a slow PC: hours), the screen stays while it loads.
        for part in [1, 2] {
            for open in [s(1800), s(3 * 3600), s(24 * 3600)] {
                assert_eq!(leave_reason(part, None, false, 21_579, open, 0), Leave::Stay, "part {part}, {open:?}");
            }
        }
        // Once the title has its input: its frame, or no frame for too long.
        assert_eq!(leave_reason(2, Some(s(1)), true, 21_579, s(9000), 0), Leave::Game);
        assert_eq!(leave_reason(2, Some(s(1)), false, 21_579, s(9000), 0), Leave::Stay);
        assert_eq!(leave_reason(2, Some(NO_FRAME), false, 21_579, s(9000), 0), Leave::Early("no frame came once it had its input"));
    }

    #[test]
    fn game_registered_on_second_frame_after_ready() {
        // The first part: its first frame.
        assert!(!takes_game(1, 0));
        assert!(takes_game(1, 1));
        // The second, over the game's window: its second, so a whole frame
        // of the game's is under the screen as it fades.
        assert!(!takes_game(2, 1));
        assert!(takes_game(2, 2));
        assert!(takes_game(2, 3));
    }

    #[test]
    fn esc_short_minimizes_long_reveals_hold_stays() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut esc = Esc::default();
        // A short press: nothing while held, minimized when let go.
        assert_eq!(esc.look(ms(0), true, EscMode::Minimize), EscDoes::Nothing);
        assert_eq!(esc.look(ms(200), true, EscMode::Minimize), EscDoes::Nothing);
        assert!(!esc.held(ms(200)));
        assert_eq!(esc.look(ms(250), false, EscMode::Minimize), EscDoes::Minimize);
        assert_eq!(esc.look(ms(300), false, EscMode::Minimize), EscDoes::Nothing);
        // Held: the screen says to keep holding, and at 2 s the game is shown, once.
        assert_eq!(esc.look(ms(1000), true, EscMode::Minimize), EscDoes::Nothing);
        assert!(esc.held(ms(1400)));
        assert_eq!(esc.look(ms(2999), true, EscMode::Minimize), EscDoes::Nothing);
        assert_eq!(esc.look(ms(3000), true, EscMode::Minimize), EscDoes::Reveal);
        assert!(!esc.held(ms(3100)));
        assert_eq!(esc.look(ms(3100), true, EscMode::Minimize), EscDoes::Nothing);
        // Let go after showing it: no minimize on top.
        assert_eq!(esc.look(ms(3200), false, EscMode::Minimize), EscDoes::Nothing);
        // The old way: at once.
        let mut old = Esc::default();
        assert_eq!(old.look(ms(0), true, EscMode::Show), EscDoes::Reveal);
        assert_eq!(old.look(ms(10), false, EscMode::Show), EscDoes::Nothing);
        assert_eq!(parse_esc_mode(None), EscMode::Minimize);
        assert_eq!(parse_esc_mode(Some("minimizar")), EscMode::Minimize);
        assert_eq!(parse_esc_mode(Some(" Mostrar ")), EscMode::Show);
        // What the screen says.
        assert_eq!(skip_key(EscMode::Minimize, 1, false), "splash.esc_background");
        assert_eq!(skip_key(EscMode::Minimize, 2, true), "splash.esc_hold_show");
        assert_eq!(skip_key(EscMode::Show, 1, false), "splash.skip");
        assert_eq!(skip_key(EscMode::Show, 2, false), "splash.skip_part2");
        // Showing the game takes the screen away only: the title's hold and
        // its wait are the pipelines' (`crate::pipeline`), and nothing here
        // writes them.
        let holding = crate::pipeline::holding_input();
        let _ = esc.look(ms(9000), true, EscMode::Show);
        assert_eq!(crate::pipeline::holding_input(), holding);
    }

    #[test]
    fn should_activate_cases() {
        // Nothing in front, ours, or the launcher's: the screen takes the focus.
        assert!(should_activate(true, false, false));
        assert!(should_activate(false, true, false));
        assert!(should_activate(false, false, true));
        // Another program the user went to: it keeps it.
        assert!(!should_activate(false, false, false));
    }

    #[test]
    fn part2_hit_test_is_client() {
        use windows::Win32::UI::WindowsAndMessaging::{HTCAPTION, HTCLIENT};
        assert_eq!(hit_test(1), HTCAPTION);
        assert_eq!(hit_test(2), HTCLIENT);
    }

    #[test]
    fn the_taskbar_button_has_the_share_made() {
        use taskbar::Progress;
        assert_eq!(Progress::of(false, 0, 0), Progress::Moving);
        assert_eq!(Progress::of(false, 500, 1000), Progress::Share(500));
        assert_eq!(Progress::of(false, 21_579, 21_579), Progress::Share(1000));
        assert_eq!(Progress::of(false, 30, 20), Progress::Share(1000));
        assert_eq!(Progress::of(true, 5, 10), Progress::None);
    }

    #[test]
    fn the_texts_name_the_parts_and_the_pipelines() {
        let pt = include_str!("../../../locales/pt-BR.json");
        let en = include_str!("../../../locales/en.json");
        for text in [
            "\"splash.part1\": \"Parte 1 de 2: preparando shaders\"",
            "\"splash.part2\": \"Parte 2 de 2: montando pipelines\"",
            "\"splash.loading\": \"Carregando pipelines\"",
            "\"splash.elapsed\": \"decorrido {0}\"",
            "\"overlay.compiling_hint\"",
            "\"splash.counting\": \"Parte 2 de 2: o jogo está pedindo os shaders do mundo…\"",
        ] {
            assert!(pt.contains(text), "pt-BR: {text}");
        }
        for key in [
            "splash.counting",
            "splash.part2_next",
            "splash.reason_cold",
            "splash.reason_resume",
            "splash.reason_newbuild",
            "splash.reason_newdriver",
            "splash.slow_memory",
            "splash.on_battery",
            "splash.big_shader",
            "splash.esc_background",
            "splash.esc_hold_show",
            "splash.new_since_last",
        ] {
            let quoted = format!("\"{key}\":");
            assert!(pt.contains(&quoted) && en.contains(&quoted), "{key}");
        }
        for text in [
            "\"splash.part1\": \"Part 1 of 2: preparing shaders\"",
            "\"splash.part2\": \"Part 2 of 2: building pipelines\"",
            "\"splash.loading\": \"Loading pipelines\"",
            "\"splash.elapsed\": \"{0} elapsed\"",
            "\"overlay.compiling_hint\": \"You can continue once the pipelines are compiled.\"",
        ] {
            assert!(en.contains(text), "en: {text}");
        }
    }

    fn a_view(made: u64, total: u64, times: Option<&str>) -> View {
        View {
            said: "Carregando pipelines",
            count: if total == 0 { String::new() } else { format!("{} / {}", thousands(made), thousands(total)) },
            bar: if total == 0 { Bar::Moving(0.25) } else { Bar::Share(made, total) },
            times: times.map(Into::into),
            skip: Some("Esc: seguir sem esperar"),
            note: None,
            cpu: None,
        }
    }

    #[test]
    fn only_a_change_or_the_moving_bar_paints_again_and_never_past_30_a_second() {
        let ms = Duration::from_millis;
        let (a, b) = (a_view(100, 88_000, Some("1 min · 0:10")), a_view(140, 88_000, Some("1 min · 0:10")));
        // Nothing painted yet: painted.
        assert!(repaint_due(None, &a, ms(30)));
        // The same as the last: not painted again (before: 33 times a second).
        assert!(!repaint_due(Some(&a), &a, ms(30)));
        assert!(!repaint_due(Some(&a), &a, ms(5000)));
        // The count changed: painted, but not sooner than the gap.
        assert!(repaint_due(Some(&a), &b, ms(30)));
        assert!(!repaint_due(Some(&a), &b, ms(29)));
        // The time gone by changed (once a second): painted.
        let c = a_view(100, 88_000, Some("1 min · 0:11"));
        assert!(repaint_due(Some(&a), &c, ms(40)));
        // Before a count the bar moves: about 30 a second, as before.
        let moving = a_view(0, 0, None);
        assert!(repaint_due(Some(&moving), &moving, ms(30)));
        assert!(!repaint_due(Some(&moving), &moving, ms(16)));
        // Once the title has its input the bar is full and still.
        let mut ready = a_view(88_000, 88_000, None);
        ready.skip = None;
        assert!(!repaint_due(Some(&ready), &ready.clone(), ms(100)));
    }

    #[test]
    fn the_band_holds_the_text_and_the_bar_inside_the_window_and_little_else() {
        for (w, h) in [(480, 480), (720, 720), (960, 960), (1920, 1080), (2560, 1600), (3840, 2160), (1080, 1920), (40, 40)] {
            let [l, t, r, b] = band(w, h);
            assert!(0 <= l && l < r && r <= w && 0 <= t && t < b && b <= h, "{w}x{h}: {l} {t} {r} {b}");
            // As `screen::draw` lays it out: the text's lines and the bar with its soft edge.
            let unit = w.min(h) as f32 / screen::BASE;
            let (ox, oy) = ((w as f32 - screen::BASE * unit) * 0.5, (h as f32 - screen::BASE * unit) * 0.5);
            let at = |x: f32, y: f32| (ox + x * unit, oy + y * unit);
            for (y, half) in [(392.0, 10.0), (414.0, 12.0), (457.0, 10.0)] {
                let ((tl, tt), (tr, tb)) = (at(32.0, y - half), at(448.0, y + half));
                assert!(l <= tl as i32 && t <= tt as i32 && tr as i32 <= r && tb as i32 <= b, "{w}x{h}: line {y}");
            }
            let ((x0, cy), (x1, _)) = (at(32.0, 436.0), at(448.0, 436.0));
            let rad = (3.0 * unit).max(1.5);
            let (ya, yb) = (((cy - rad - 1.0).floor() as i32).max(0), ((cy + rad + 1.0).ceil() as i32).min(h));
            let (xa, xb) = (((x0 - 1.0).floor() as i32).max(0), ((x1 + 1.0).ceil() as i32).min(w));
            assert!(l <= xa && xb <= r && t <= ya && yb <= b, "{w}x{h}: bar");
            // A small share of the window: no more the whole of it at each paint.
            if w >= 480 {
                let share = ((r - l) * (b - t)) as f32 / (w * h) as f32;
                assert!(share < 0.2, "{w}x{h}: {share}");
            }
        }
    }

    #[test]
    fn a_paint_draws_what_the_system_asks_and_the_band_together() {
        let (w, h) = (720, 720);
        let band = band(w, h);
        // None asked (empty), or inside the band: the band.
        assert_eq!(repainted([0, 0, 0, 0], w, h), band);
        assert_eq!(repainted(band, w, h), band);
        assert_eq!(repainted([band[0] + 5, band[1] + 5, band[0] + 9, band[1] + 9], w, h), band);
        // All of it (shown again, a new size): all of it.
        assert_eq!(repainted([0, 0, w, h], w, h), [0, 0, w, h]);
        // A corner uncovered: the corner and the band in one rectangle.
        assert_eq!(repainted([0, 0, 100, 50], w, h), [0, 0, band[2], band[3]]);
        // Past the window: cut to it.
        assert_eq!(repainted([-50, -50, w + 50, 10], w, h), [0, 0, w, band[3]]);
        assert_eq!(inside([10, 10, 5, 5], w, h), [10, 10, 10, 10]);
    }

    #[test]
    fn the_cost_of_painting_is_counted() {
        let mut c = PaintCost::default();
        assert_eq!(c.average_ms(), 0.0);
        assert_eq!(c.per_second(Duration::ZERO), 0.0);
        c.note(Duration::from_micros(500), 100, true, false);
        c.note(Duration::from_micros(1500), 300, false, false);
        c.note(Duration::from_micros(1000), 900, true, true);
        assert_eq!((c.paints, c.whole, c.grown, c.pixels), (3, 2, 1, 1300));
        assert!((c.average_ms() - 1.0).abs() < 1e-9);
        assert!((c.per_second(Duration::from_secs(2)) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn what_is_in_front_is_said_when_it_changes_with_the_rate_before() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let mut w = Watch::new();
        assert_eq!(w.look(t0, Front::Screen, false, 0), Some(Change { front: Front::Screen, minimized: false, before: None }));
        assert_eq!(w.look(s(1), Front::Screen, false, 500), None);
        // Minimized after 10 s in front, 7,000 made meanwhile.
        assert_eq!(
            w.look(s(10), Front::Other, true, 7_000),
            Some(Change { front: Front::Other, minimized: true, before: Some((Front::Screen, false, Duration::from_secs(10), 7_000)) })
        );
        let back = w.look(s(30), Front::Screen, false, 9_000).unwrap();
        assert_eq!(back.before, Some((Front::Other, true, Duration::from_secs(20), 2_000)));
        // Said a few dozen times at most.
        let mut said = 3;
        for i in 0..200u64 {
            if w.look(s(31 + i), if i % 2 == 0 { Front::Game } else { Front::Screen }, false, 9_000).is_some() {
                said += 1;
            }
        }
        assert_eq!(said, Watch::MOST);
    }

    #[test]
    fn the_switches_of_the_screen_read_as_written() {
        assert!(!parse_keep_layered(None));
        assert!(!parse_keep_layered(Some("")));
        assert!(!parse_keep_layered(Some("fade")));
        assert!(parse_keep_layered(Some("keep")));
        assert!(parse_keep_layered(Some(" KEEP ")));
        assert!(parse_keep_layered(Some("1")));
        assert_eq!(parse_headroom(None), 0);
        assert_eq!(parse_headroom(Some("0")), 0);
        assert_eq!(parse_headroom(Some("off")), 0);
        assert_eq!(parse_headroom(Some("on")), 2);
        assert_eq!(parse_headroom(Some("1")), 1);
        assert_eq!(parse_headroom(Some("3")), 2);
        assert_eq!(parse_headroom(Some("99")), 2);
        assert_eq!(parse_headroom(Some("muito")), 0);
    }

    /// Drawing only the band over the last frame gives the same pixels as
    /// drawing the whole screen anew: the bar's soft edge and the frame line
    /// are never mixed in twice, and nothing of the last count is left.
    #[test]
    fn drawing_the_band_alone_is_the_same_as_drawing_it_all() {
        for (w, h) in [(720, 720), (1280, 720)] {
            let before = a_view(1_000, 88_412, Some("2 min 10 s · 0:12"));
            let after = a_view(52_300, 88_412, Some("1 min 00 s · 1:05"));
            let whole = screen::render_steps(w, h, None, &[(after.clone(), None)]).expect("drawn");
            let band = band(w, h);
            let steps = screen::render_steps(w, h, None, &[(before.clone(), None), (after.clone(), Some(band))]).unwrap();
            assert!(whole == steps, "{w}x{h}: the band alone");
            // A strip at the top asked by the system too, the frame line in it.
            let strip = repainted([0, 0, w, 12], w, h);
            let steps = screen::render_steps(w, h, None, &[(before.clone(), None), (after.clone(), Some(strip))]).unwrap();
            assert!(whole == steps, "{w}x{h}: a strip and the band");
            // The moving bar, before a count, over the same.
            let moving = a_view(0, 0, None);
            let whole = screen::render_steps(w, h, None, &[(moving.clone(), None)]).unwrap();
            let steps = screen::render_steps(w, h, None, &[(before, None), (moving, Some(band))]).unwrap();
            assert!(whole == steps, "{w}x{h}: the moving bar");
            // And something changed between the two counts (the test sees it).
            let first = screen::render_steps(w, h, None, &[(a_view(1_000, 88_412, None), None)]).unwrap();
            assert!(first != whole);
        }
    }

    #[test]
    fn the_time_that_went_by_is_in_minutes_and_seconds() {
        assert!(says_elapsed(75).contains("1:15"));
        assert!(says_elapsed(0).contains("0:00"));
        assert!(says_elapsed(313).contains("5:13"));
    }

    #[test]
    fn without_a_picture_the_backdrop_is_neutral_not_a_flat_blue() {
        let (w, h) = (480, 480);
        let px = screen::background(w, h, None);
        assert_eq!(px.len(), (w * h) as usize);
        let rgb = |p: u32| ((p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff);
        assert!(px.iter().any(|&p| p != px[0]), "a gradient, not one colour");
        // No pixel leans to blue (the old flat `#15151F` did): graphite is grey, the glow amber.
        for &p in &px {
            let (r, g, b) = rgb(p);
            assert!(b <= r + 6 && b <= g + 6, "{r} {g} {b}");
        }
        let (r, g, b) = rgb(px[(w + 3) as usize]);
        assert!((0x10..=0x30).contains(&r) && (0x10..=0x30).contains(&g) && (0x10..=0x30).contains(&b), "top {r} {g} {b}");
        let (r, _, b) = rgb(px[((h - 1) * w + 3) as usize]);
        assert!(r <= 0x14 && b <= 0x14, "foot {r} {b}");
        // The amber glow high up is warmer than the corner.
        let (gr, _, gb) = rgb(px[((h as f32 * 0.30) as i32 * w + w / 2) as usize]);
        assert!(gr > gb + 8, "glow {gr} {gb}");
    }

    #[test]
    fn the_picture_always_says_where_it_came_from() {
        use screen::{Source, pick_picture};
        let (none, why) = pick_picture(None);
        assert!(none.is_none());
        assert!(matches!(&why, Source::Fallback(m) if m.contains("not set")), "{why:?}");
        let (none, why) = pick_picture(Some("".into()));
        assert!(none.is_none());
        assert!(matches!(&why, Source::Fallback(m) if m.contains("empty")), "{why:?}");
        let missing = std::env::temp_dir().join("larp-splash-no-such-picture.png");
        let (none, why) = pick_picture(Some(missing.clone().into_os_string()));
        assert!(none.is_none());
        assert!(matches!(&why, Source::Fallback(m) if m.contains("missing")), "{why:?}");
        // A real PNG is the variable's.
        let dir = std::env::temp_dir().join(format!("larp-splash-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.png");
        let mut data = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut data, 4, 2);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&[200u8; 4 * 2 * 3]).unwrap();
        }
        std::fs::write(&path, &data).unwrap();
        let (picture, from) = pick_picture(Some(path.clone().into_os_string()));
        assert!(picture.is_some());
        assert_eq!(from, Source::Variable(path.clone()));
        // A file that is no PNG is the fallback, with the path in the reason.
        std::fs::write(&path, b"not a png").unwrap();
        let (none, why) = pick_picture(Some(path.clone().into_os_string()));
        assert!(none.is_none());
        assert!(matches!(&why, Source::Fallback(m) if m.contains("p.png")), "{why:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each part's screen drawn into memory (no window, no title) and saved as
    /// PNG for the eye: `LARP_SPLASH_PNG_DIR`, else `X:\favela\integ\telinha-0912`.
    /// The picture is `LARP_SPLASH_IMAGE`, else the user's, if it is there.
    #[test]
    #[ignore = "draws with GDI into memory for a few seconds; writes PNGs; no title"]
    fn the_screen_of_each_part_is_drawn_off_screen() {
        larp_core::i18n::set_language(Some("pt-BR"));
        let dir = std::env::var_os("LARP_SPLASH_PNG_DIR").map_or_else(|| std::path::PathBuf::from(r"X:\favela\integ\telinha-0912"), Into::into);
        std::fs::create_dir_all(&dir).unwrap();
        let image = std::env::var_os("LARP_SPLASH_IMAGE").or_else(|| Some(r"X:\favela\favela-dados\splash\carregar-shaders.png".into()));
        let (picture, source) = screen::pick_picture(image);
        eprintln!("picture: {source:?}");
        let ago = |s: u64| Instant::now().checked_sub(Duration::from_secs(s)).unwrap();
        let set = |ready: bool, part: u8, cold: bool, made: u64, total: u64, left: Option<u64>| {
            *READY.lock().unwrap() = ready.then(Instant::now);
            PART.store(part, Ordering::Relaxed);
            COLD.store(cold, Ordering::Relaxed);
            MADE.store(made, Ordering::Relaxed);
            TOTAL.store(total, Ordering::Relaxed);
            LEFT_S.store(left.unwrap_or(u64::MAX), Ordering::Relaxed);
        };
        let save = |name: &str, w: i32, h: i32, picture: Option<&screen::Picture>, since: u64| {
            let px = screen::render(w, h, picture, ago(since)).expect("the screen is drawn");
            let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            let file = std::fs::File::create(dir.join(name)).unwrap();
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&rgb).unwrap();
        };
        let p = picture.as_ref();
        // The first opening: the list of earlier runs is empty, two parts.
        set(false, 1, true, 0, 0, None);
        save("0-comecando.png", 720, 720, p, 2);
        set(false, 1, true, 21_108, 60_621, Some(212));
        save("1-parte1-primeira-abertura.png", 720, 720, p, 95);
        set(false, 1, true, 59_900, 60_621, Some(4));
        save("2-parte1-quase-pronta.png", 720, 720, p, 405);
        // The second part, over the game's whole window (here 1920 by 1080).
        set(false, 2, true, 9_800, 22_900, Some(131));
        save("3-parte2-tela-cheia.png", 1920, 1080, p, 150);
        set(false, 2, true, 9_800, 22_900, Some(131));
        save("3b-parte2-janelinha.png", 720, 720, p, 150);
        // A warm cache: one part.
        set(false, 1, false, 40_000, 88_593, Some(6));
        save("4-cache-quente.png", 720, 720, p, 5);
        set(true, 1, false, 88_593, 88_593, None);
        save("5-abrindo-o-jogo.png", 720, 720, p, 12);
        // No picture: the neutral backdrop.
        set(false, 1, true, 21_108, 60_621, Some(212));
        save("6-sem-imagem-parte1.png", 720, 720, None, 95);
        set(false, 2, true, 9_800, 22_900, Some(131));
        save("7-sem-imagem-parte2-tela-cheia.png", 1920, 1080, None, 150);
        set(false, 1, false, 0, 0, None);
    }

    /// The whole of it without the title: the screen, a window of ours hidden
    /// behind it, a count, and the window shown at the end.
    #[test]
    #[ignore = "opens windows on the desktop for about six seconds; no title"]
    fn the_screen_hides_a_window_and_shows_it_at_the_end() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::core::w;
        #[link(name = "dwmapi")]
        unsafe extern "system" {
            fn DwmGetWindowAttribute(window: isize, attribute: u32, value: *mut u32, size: u32) -> i32;
        }
        let cloaked = |w: HWND| {
            let mut v = 0u32;
            // SAFETY: a DWORD of its size (DWMWA_CLOAKED).
            unsafe { DwmGetWindowAttribute(w.0 as isize, 14, &mut v, 4) };
            v
        };
        open();
        assert!(covering() && seen());
        // SAFETY: a plain window of a system class on this thread.
        let game = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("game"), WS_POPUP, 0, 0, 2560, 1440, None, None, None, None).unwrap() };
        hide(game.0 as isize);
        // SAFETY: our window.
        let _ = unsafe { ShowWindow(game, SW_SHOW) };
        let wait = |ms: u64| {
            let until = Instant::now() + Duration::from_millis(ms);
            let mut m = MSG::default();
            while Instant::now() < until {
                // SAFETY: this thread's messages.
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                    unsafe { DispatchMessageW(&m) };
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        for i in 0..=12u64 {
            assert!(count(i * 7000, 84_000));
            wait(300);
        }
        // SAFETY: plain queries of our window.
        assert!(unsafe { IsWindowVisible(game) }.as_bool());
        assert_eq!(cloaked(game), 1);
        ready();
        presented(game.0 as usize);
        wait(2500);
        assert!(!covering() && !seen());
        assert_eq!(cloaked(game), 0);
        let _ = unsafe { DestroyWindow(game) };
    }

    /// FAVELA 13/12: the button of the limit on the processor is inside the band painted
    /// again, right of the note, at any size; a point on it is on it, one left of it is not.
    #[test]
    fn the_cpu_button_is_in_the_band() {
        for (w, h) in [(480, 480), (720, 720), (1920, 1080), (960, 960)] {
            let [l, t, r, b] = super::cpu_button(w, h);
            let [bl, bt, br, bb] = super::band(w, h);
            assert!(l >= bl && t >= bt && r <= br && b <= bb, "{w}x{h}");
            assert!(super::on_cpu_button((l + r) / 2, (t + b) / 2, w, h));
            assert!(!super::on_cpu_button(l - 1, (t + b) / 2, w, h));
        }
        assert_eq!(super::says_cpu(50).contains("50"), true);
    }

    /// FAVELA 16/12: the label and the count of a line never over each other,
    /// nor past the line, whatever their length (the pure layout).
    #[test]
    fn a_line_splits_between_the_label_and_the_count() {
        for (left, right) in [(32, 448), (48, 672), (64, 896), (0, 1872), (100, 101), (5, 5)] {
            for count_w in [0, 1, 40, 120, 300, 2000] {
                for gap in [0, 8, 36] {
                    let ([ll, lr], [cl, cr]) = split_line(count_w, left, right, gap);
                    assert!(left <= ll && ll <= lr && lr <= cl.max(lr) && cr == right.max(left), "{left}..{right} count {count_w} gap {gap}");
                    assert!(cl >= left && cl <= cr, "the count inside the line");
                    if count_w > 0 && count_w + gap <= right - left {
                        // Room for both: the count whole, the gap between them.
                        assert_eq!(cr - cl, count_w);
                        assert!(lr + gap <= cl, "{left}..{right} count {count_w} gap {gap}");
                    }
                    if count_w == 0 {
                        assert_eq!(lr, right.max(left), "no count: the label has the line");
                    }
                }
            }
        }
        assert!(!label_small(100, 100));
        assert!(label_small(101, 100));
    }

    /// FAVELA 16/12: as the screen and the card lay it out with their own
    /// fonts (GDI, into memory), at several sizes (the screen's 480, 720 and
    /// 960 sides, a 1080p, 1440p and 4K card), with the long label of the
    /// user's report and long counts: the count is whole and right of the
    /// label, at least 8 units apart.
    #[test]
    fn the_count_is_never_drawn_over_the_label_at_any_size() {
        let said = "Parte 2 de 2: o jogo está pedindo os shaders do mundo…";
        for (w, h) in [(480, 480), (720, 720), (960, 960), (1920, 1080), (2560, 1440), (3840, 2160)] {
            for count in ["2.295 / 21.489", "121.489 / 121.489", ""] {
                let Some((label, at, line, _small, count_w)) = screen::layout_at(w, h, said, count) else {
                    panic!("drawn at {w}x{h}");
                };
                let unit = w.min(h) as f32 / screen::BASE;
                assert!(label[0] == line[0] && at[1] == line[1], "{w}x{h} {count:?}: {label:?} {at:?} {line:?}");
                assert!(at[1] - at[0] >= count_w, "{w}x{h} {count:?}: the count whole");
                if !count.is_empty() {
                    assert!(label[1] + (8.0 * unit).round() as i32 <= at[0], "{w}x{h} {count:?}: {label:?} {at:?}");
                }
            }
        }
    }

    /// FAVELA 16/12: what the screen covers over the game's window, in its
    /// own pixels: the monitor without a frame, the frame with one, the other
    /// where one is not known or too small.
    #[test]
    fn the_screen_covers_the_games_monitor_or_its_frame() {
        // A 4K monitor at 150%: the screen's thread (per monitor) sees it whole.
        let monitor = Some([0, 0, 3840, 2160]);
        let framed = Some([100, 80, 2020, 1180]);
        assert_eq!(cover_rect(false, framed, monitor), monitor);
        assert_eq!(cover_rect(true, framed, monitor), framed);
        assert_eq!(cover_rect(true, None, monitor), monitor);
        assert_eq!(cover_rect(false, framed, None), framed);
        // A window too small to be the game's (minimized, being made): the monitor.
        assert_eq!(cover_rect(true, Some([-32000, -32000, -31840, -31972]), monitor), monitor);
        assert_eq!(cover_rect(true, None, None), None);
        // The old way (asked on the title's thread, told 96 DPI: 2560 by 1440
        // of a 3840 by 2160 monitor at 150%) covered 2/3 of it, in its corner;
        // the monitor in the screen's own pixels covers all of it.
        let [l, t, r, b] = cover_rect(false, None, monitor).unwrap();
        assert_eq!((l, t, r - l, b - t), (0, 0, 3840, 2160));
        // A second monitor left of the first, at its own scale: as it is.
        assert_eq!(cover_rect(false, None, Some([-2560, 0, 0, 1440])), Some([-2560, 0, 0, 1440]));
    }

    /// FAVELA 16/12: when the card goes up in the game's window, and when the
    /// screen takes its place.
    #[test]
    fn the_card_goes_up_only_where_it_can_be_drawn() {
        let ms = Duration::from_millis;
        let recent = Some(ms(16));
        assert_eq!(card_eligible(true, true, recent, true, false, false), Ok(()));
        assert!(card_eligible(false, true, recent, true, false, false).is_err(), "LARP_PREP_IN_GAME=0");
        assert!(card_eligible(true, true, recent, true, false, true).is_err(), "taken away in this part");
        assert!(card_eligible(true, false, recent, true, false, false).is_err(), "no swap chain");
        assert!(card_eligible(true, true, None, true, false, false).is_err(), "nothing presented yet");
        assert!(card_eligible(true, true, Some(ms(501)), true, false, false).is_err(), "nothing presented lately");
        assert_eq!(card_eligible(true, true, Some(ms(500)), true, false, false), Ok(()));
        assert!(card_eligible(true, true, recent, false, false, false).is_err(), "a format it is not drawn in");
        assert!(card_eligible(true, true, recent, true, true, false).is_err(), "AMD's swap chain");
        assert!(parse_in_game(None));
        assert!(parse_in_game(Some("1")));
        assert!(!parse_in_game(Some("0")));
        assert!(!parse_in_game(Some(" OFF ")));
        assert!(!parse_in_game(Some("tela")));
        // The first part goes to the card on a first opening; with one part,
        // only when a while is left (else the small screen to the end).
        assert!(card_worth_it(2, u64::MAX));
        assert!(card_worth_it(2, 1));
        assert!(!card_worth_it(1, u64::MAX));
        assert!(!card_worth_it(1, CARD_WORTH_S - 1));
        assert!(card_worth_it(1, CARD_WORTH_S));
    }

    #[test]
    fn the_screen_takes_the_cards_place_when_it_is_not_drawn() {
        let ms = Duration::from_millis;
        let s = Duration::from_secs;
        // Up, drawn, the game presenting: kept, however long.
        assert_eq!(card_check(s(600), true, Some(ms(16)), 0, false), CardCheck::Keep);
        // No picture yet: kept for 3 s, then the screen.
        assert_eq!(card_check(ms(2999), false, Some(ms(16)), 0, false), CardCheck::Keep);
        assert!(matches!(card_check(s(3), false, Some(ms(16)), 0, false), CardCheck::Screen(_)));
        // No frame for three seconds: a gap (the screen until frames come
        // again, not for good); a hitch under that, nothing; minimized, no
        // frame is no fault.
        assert_eq!(card_check(s(5), true, Some(s(3)), 0, false), CardCheck::Gap);
        assert_eq!(card_check(s(5), true, Some(ms(2999)), 0, false), CardCheck::Keep);
        assert_eq!(card_check(s(5), true, Some(s(1)), 0, false), CardCheck::Keep);
        assert_eq!(card_check(s(5), true, Some(s(30)), 0, true), CardCheck::Keep);
        assert_eq!(card_check(s(5), true, None, 0, false), CardCheck::Gap);
        // Just up: three seconds to see a frame.
        assert_eq!(card_check(ms(2999), true, None, 0, false), CardCheck::Keep);
        // Frames without it: the screen after 30.
        assert_eq!(card_check(s(5), true, Some(ms(16)), 29, false), CardCheck::Keep);
        assert!(matches!(card_check(s(5), true, Some(ms(16)), 30, false), CardCheck::Screen(_)));
    }

    #[test]
    fn the_card_fades_after_it_stays_and_hands_the_first_parts_window_over() {
        let ms = Duration::from_millis;
        // Whole while it stays over the game's first frames, then down to nothing.
        assert_eq!(card_alpha(Duration::ZERO), Some(1.0));
        assert_eq!(card_alpha(STAY_P2), Some(1.0));
        let mid = card_alpha(STAY_P2 + FADE / 2).unwrap();
        assert!(mid > 0.2 && mid < 0.8, "{mid}");
        assert!(card_alpha(STAY_P2 + FADE - ms(1)).unwrap() < 0.05);
        assert_eq!(card_alpha(STAY_P2 + FADE), None);
        // The first part's screen hands the game over once the card was on two frames...
        let s = Duration::from_secs;
        assert_eq!(leave_reason(1, None, false, 60_000, s(20), 1), Leave::Stay);
        assert_eq!(leave_reason(1, None, false, 60_000, s(20), 2), Leave::InGame);
        // ...before saying nothing was listed...
        assert_eq!(leave_reason(1, None, false, 0, s(200), 2), Leave::InGame);
        // ...in the second part too, where its screen covered a gap in the frames
        // (`leaves` counts the card's frames only then)...
        assert_eq!(leave_reason(2, None, false, 22_000, s(20), 9), Leave::InGame);
        assert_eq!(leave_reason(2, None, false, 22_000, s(20), 0), Leave::Stay);
        // ...and the game's own frame still comes first once it has its input.
        assert_eq!(leave_reason(1, Some(ms(10)), true, 60_000, s(20), 9), Leave::Game);
        assert_eq!(card_skip_key(EscMode::Minimize, 2, false), "splash.esc_background");
        assert_eq!(card_skip_key(EscMode::Minimize, 2, true), "splash.esc_hold_card");
        assert_eq!(card_skip_key(EscMode::Show, 1, false), "splash.skip");
        assert_eq!(card_skip_key(EscMode::Show, 2, true), "splash.skip_part2");
    }

    /// FAVELA 16/12: the card's band, as the card sends it, is the screen's
    /// band (the same pixels, opaque), inside the picture.
    #[test]
    fn the_cards_band_is_the_screens_and_opaque() {
        let (w, h) = (64, 48);
        let px: Vec<u32> = (0..w * h).map(|i| 0x0010_2030 + i as u32).collect();
        let all = screen::rgba_of(&px, w, [0, 0, w, h]);
        assert_eq!(all.len(), (w * h * 4) as usize);
        assert_eq!(&all[..4], &[0x10, 0x20, 0x30, 255]);
        let band = screen::rgba_of(&px, w, [3, 5, 10, 9]);
        assert_eq!(band.len(), 7 * 4 * 4);
        let at = |x: i32, y: i32| px[(y * w + x) as usize];
        let first = at(3, 5);
        assert_eq!(&band[..4], &[(first >> 16) as u8, (first >> 8) as u8, first as u8, 255]);
        let last = at(9, 8);
        assert_eq!(&band[band.len() - 4..], &[(last >> 16) as u8, (last >> 8) as u8, last as u8, 255]);
        assert!(band.chunks_exact(4).all(|p| p[3] == 255));
        for (bw, bh) in [(1920, 1080), (2560, 1440), (3840, 2160)] {
            let [l, t, r, b] = band_of(bw, bh);
            assert!(l >= 0 && t >= 0 && r <= bw && b <= bh && r > l && b > t, "{bw}x{bh}");
        }
    }

    fn band_of(w: i32, h: i32) -> [i32; 4] {
        band(w, h)
    }
}
