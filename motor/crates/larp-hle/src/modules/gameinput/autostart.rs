//! `LARP_AUTO_START=1` (off unless set; the FAVELA launcher sets it unless
//! the player turns it off): the title's start screen ("press to begin") is
//! answered for the player, once per run, so that opening the game goes on
//! into it with nothing pressed.
//!
//! When: A is held for [`HOLD`] on the pads the title sees, only while
//! - the game's own picture has been up for [`SETTLE`] (its window in front,
//!   our loading screen gone): its start screen has come;
//! - no opening scene plays: none (one the title's own `-skipToIIS` plays
//!   through, bit 0 of the scene's byte +0x7c) has updated for [`QUIET`]
//!   (`scene_update`, from the title's scene playback update, hooked in
//!   `apps/larp`). The opening is never cut: a press while it plays could
//!   skip it. In this title the start screen comes BEFORE the opening (the
//!   opening plays after the press, then a loading screen): waiting for the
//!   opening first, as this did until 09/12, never pressed at all;
//! - the start has not been taken: the title has not begun to build its
//!   render phases (`start_taken`, from `frame_render_phases_create`, which
//!   follows the start press) and no game tick has run (`in_game`);
//! - nobody else is at it: the F10 menu is shut, our loading screen does not
//!   hold the input, the game's window is in front, and the player has
//!   pressed nothing for [`PLAYER_QUIET`]; a player who presses anything once
//!   the opening is over is left to it for the rest of the run;
//! - the title's saves hold one to continue from: the save provider's listing of the
//!   containers (`saves_listed`, from `saveinfo`) has a slot of saves (`SARC*`). With none (an
//!   empty profile: a first opening, or the launcher's preparation on its copy without saves)
//!   nothing is ever pressed: the screen up could be a first-run or legal one, and a press would
//!   answer it for the player. Before the listing, nothing either (it comes at the save
//!   provider's opening, seconds before the start screen);
//! - at most [`MOST`] presses, [`RETRY`] apart, and none once an opening
//!   scene has played after a press of ours (the press was taken; a pause
//!   between two scenes of the opening is no start screen): a second press is
//!   only for a first one the title missed while its screen was still coming
//!   up, and comes long after (the way from the start screen to the render
//!   phases took some 39 s on 09/12's log).
//!
//! "In front" here means a window of the game is up on the screen, in
//! front or behind another program's window, but not minimized (09/12: the
//! press goes to the title's own pads only, and a player who looked at
//! another window while the game loaded was left at the start screen). The
//! opening's quiet is counted only while it is up: a minimized title is held
//! back and not taken for one whose opening is over.
//!
//! In the launcher's preparation of the shaders (`larp_gpu::prep_only`) the title's window is
//! cloaked and never activated, by design: there it counts as in front always ([`in_front`]),
//! so the press its part 2 waits for is not held back by the window. A normal game keeps the
//! rule above.
//!
//! Without the scene hook (another build of the title) nothing is pressed:
//! the start screen cannot be told from the opening then.
//!
//! `LARP_AUTO_START_SCREEN` (on unless `0`, since 0.6.28; FAVELA, 22/12/2026): the press waits for the start
//! screen itself, not for [`SETTLE`]. The title looks up its button's picture when that screen
//! comes up (`larp_game::prompts::hook::first_icon_at`), and takes a press from then on. Since
//! 20/12 (`LARP_SPLASH_EARLY_INPUT`) the title has its input some 4 s before that screen comes, so
//! [`SETTLE`] ran out too soon: the press was lost and the next came [`RETRY`] later. In the 397
//! recorded openings of 22/12, all 211 presses made after the picture's lookup were answered
//! within 0.5 s and none of the 185 made before it was. With it on:
//! - A is pressed [`SCREEN_SETTLE`] after the lookup, all the other rules above kept;
//! - a player who presses before that screen is up is not taken for one who took over (that press
//!   is lost to the title as well): A is still pressed for them, [`PLAYER_QUIET`] after;
//! - no lookup by [`SCREEN_LATE`]: pressed then, as the second press was before;
//! - where the lookup is not seen (another build, `LARP_PROMPTS=xbox`): [`SETTLE`] again, but
//!   counted from the end of the first part of the preparation, as before 20/12.
//!
//! The idea of answering the start screen comes from Darner's
//! `DARNER_SKIP_START` (GPL-3.0, as ours), which presses A every 2 s until
//! the world shows; this one waits for the opening and stops at the start.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// How long each press is held.
pub(super) const HOLD: Duration = Duration::from_millis(150);
/// No opening scene for this long: none plays now.
pub(super) const QUIET: Duration = Duration::from_secs(2);
/// The game's picture up (window in front, input not held) for this long:
/// its start screen has come up and can take a press.
pub(super) const SETTLE: Duration = Duration::from_secs(5);
/// `LARP_AUTO_START_SCREEN`: after the start screen's picture was looked up (its button is drawn
/// some frames later; the soonest press on record, 13 ms after it, was taken).
pub(super) const SCREEN_SETTLE: Duration = Duration::from_millis(250);
/// `LARP_AUTO_START_SCREEN`: the picture never looked up, though it would be seen, with the input
/// free for this long (23.5 s at most on record, on a cold cache): pressed without it.
pub(super) const SCREEN_LATE: Duration = Duration::from_secs(45);
/// The player pressed nothing for this long.
pub(super) const PLAYER_QUIET: Duration = Duration::from_secs(3);
/// Between two presses: longer than the start screen's way to the render
/// phases (the input free at 07:50:06.7, render phases at 07:50:45.8 in the
/// log of 09/12 08:44, some 39 s), so a second press is only for a first one
/// the title missed. An opening scene after a press of ours ends it all.
pub(super) const RETRY: Duration = Duration::from_secs(45);
/// Presses at most, per run.
pub(super) const MOST: u32 = 2;

/// How the start screen is known to be up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Screen {
    /// By the time since the input is free alone ([`SETTLE`]).
    #[default]
    Clock,
    /// By its button's picture, not looked up yet.
    NotYet,
    /// By its button's picture, looked up this long ago.
    Up(Duration),
}

/// Whether the start screen can take a press: `ready_ago` as in [`Seen`]. Pure, for testing.
pub(super) fn takes_a_press(screen: Screen, ready_ago: Option<Duration>) -> bool {
    let Some(ready) = ready_ago else {
        return false;
    };
    match screen {
        Screen::Clock => ready >= SETTLE,
        Screen::NotYet => ready >= SCREEN_LATE,
        Screen::Up(ago) => ago >= SCREEN_SETTLE,
    }
}

/// What the decision looks at; times as ages at the moment it is made.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Seen {
    /// Since the last opening scene's update; `None`: none yet.
    pub(super) scene_ago: Option<Duration>,
    /// Since the game's picture came up with the input free (window in front,
    /// no menu, no loading screen of ours); `None`: not up now.
    pub(super) ready_ago: Option<Duration>,
    /// How the start screen is known, and since when.
    pub(super) screen: Screen,
    /// The start was taken (render phases begun) or the game ticks.
    pub(super) started: bool,
    /// The F10 menu is open, or our loading screen holds the input.
    pub(super) held: bool,
    /// Since the player last pressed anything; `None`: never.
    pub(super) player_ago: Option<Duration>,
    /// Presses made.
    pub(super) presses: u32,
    /// An opening scene played after a press of ours: the press was taken.
    pub(super) answered: bool,
    /// Since the last press began; `None`: none yet.
    pub(super) press_ago: Option<Duration>,
    /// The title's saves hold one to continue from (a slot of saves); `None`: not listed yet.
    pub(super) saves: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    /// Nothing now; later maybe.
    Wait,
    /// A press is being held.
    Hold,
    /// A new press begins.
    Press,
    /// Never again this run.
    Done,
}

/// The decision. Pure, for testing.
pub(super) fn decide(s: Seen) -> Act {
    if s.started {
        return Act::Done;
    }
    // A press under way is held to its end, unless the menu or the loading
    // screen takes the input meanwhile: it is let go then.
    if s.press_ago.is_some_and(|ago| ago < HOLD) {
        return if s.held { Act::Wait } else { Act::Hold };
    }
    if s.answered || s.presses >= MOST {
        return Act::Done;
    }
    // No save to continue from (an empty profile): never, so that no first-run or legal screen
    // is answered for the player. Not listed yet: wait for the listing.
    match s.saves {
        Some(false) => return Act::Done,
        None => return Act::Wait,
        Some(true) => {}
    }
    let settled = takes_a_press(s.screen, s.ready_ago);
    let opening_plays = s.scene_ago.is_some_and(|ago| ago < QUIET);
    let player_away = s.player_ago.is_none_or(|ago| ago >= PLAYER_QUIET);
    let rested = s.press_ago.is_none_or(|ago| ago >= RETRY);
    if settled && !opening_plays && player_away && rested && !s.held { Act::Press } else { Act::Wait }
}

/// Whether the game's window counts as in front for the press: `front` (a window of the game up,
/// not minimized), or always in the launcher's preparation of the shaders (`prep_only`), whose
/// window is cloaked and never activated by design. Pure, for testing.
pub(super) fn in_front(front: bool, prep_only: bool) -> bool {
    front || prep_only
}

/// Whether `LARP_AUTO_START=1`, read once.
fn asked() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("LARP_AUTO_START").is_some_and(|v| v == "1");
        if on && SCENES_HOOKED.load(Ordering::Relaxed) {
            tracing::info!(
                settle_s = SETTLE.as_secs(),
                most = MOST,
                "LARP_AUTO_START: on: A at the start screen once the game's picture is up and no opening scene plays"
            );
        }
        if on && !SCENES_HOOKED.load(Ordering::Relaxed) {
            tracing::warn!(
                "LARP_AUTO_START=1: the title's scene playback is not hooked for this build: the start screen cannot be told from the opening, and nothing is pressed"
            );
        }
        on
    })
}

/// Whether `LARP_AUTO_START_SCREEN` is on (it is unless `0`), read once; says how the start screen is known.
fn by_screen() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::asked("LARP_AUTO_START_SCREEN").unwrap_or(true);
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                picture_seen_here = larp_game::prompts::hook::lookups_seen(),
                "LARP_AUTO_START_SCREEN: on: A once the start screen's own button is on it (picture_seen_here=false: 5 s after the first part of the preparation)"
            );
        }
        on
    })
}

/// How the start screen is known now ([`by_screen`]).
fn screen_now(now: Instant) -> Screen {
    if !by_screen() || !larp_game::prompts::hook::lookups_seen() {
        return Screen::Clock;
    }
    larp_game::prompts::hook::first_icon_at().map_or(Screen::NotYet, |at| Screen::Up(now.saturating_duration_since(at)))
}

/// The scene playback update is hooked (`apps/larp`).
static SCENES_HOOKED: AtomicBool = AtomicBool::new(false);
/// The title's saves, as last listed: [`SAVES_UNKNOWN`], [`SAVES_NONE`] or [`SAVES_SOME`].
static SAVES: AtomicU8 = AtomicU8::new(SAVES_UNKNOWN);
const SAVES_UNKNOWN: u8 = 0;
const SAVES_NONE: u8 = 1;
const SAVES_SOME: u8 = 2;
/// The preparation's cloaked window was let through once (said once).
static TOLD_CLOAKED: AtomicBool = AtomicBool::new(false);
/// Polls with the game's picture up and nothing pressed yet (some 8 ms
/// apart): for the one "why" line.
static STARTED_POLLS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// The start was taken or the game ticks: nothing more, ever.
static STARTED: AtomicBool = AtomicBool::new(false);
/// Nothing more this run (started, the presses made, or the player took
/// over): the poll's quick way out.
static DONE: AtomicBool = AtomicBool::new(false);

struct State {
    scene_at: Option<Instant>,
    /// When the game's picture came up with the input free (reset when the
    /// window goes back or the input is held).
    ready_at: Option<Instant>,
    /// An opening scene played after a press of ours.
    answered: bool,
    /// The player pressed at the last poll (a press counts when it begins).
    player_was: bool,
    /// The reason for waiting was said once.
    told_wait: bool,
    player_at: Option<Instant>,
    press_at: Option<Instant>,
    presses: u32,
}

static STATE: Mutex<State> = Mutex::new(State {
    scene_at: None,
    ready_at: None,
    answered: false,
    player_was: false,
    told_wait: false,
    player_at: None,
    press_at: None,
    presses: 0,
});

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The scene playback update is hooked; call once, where it is placed.
pub fn scenes_hooked() {
    SCENES_HOOKED.store(true, Ordering::Relaxed);
}

/// The title updates a scene object; `opening`: one of the opening scenes
/// (bit 0 of its byte +0x7c). From the title's thread, each frame a scene
/// plays: one lock only for an opening scene.
pub fn scene_update(opening: bool) {
    if opening && !STARTED.load(Ordering::Relaxed) {
        let mut s = state();
        if s.scene_at.is_none() {
            tracing::info!(after_press = s.press_at.is_some(), "LARP_AUTO_START: the first opening scene plays");
        }
        s.scene_at = Some(Instant::now());
        // Here, not by comparing times: the window-behind rule below moves
        // `scene_at`. An opening scene after our press: the press was taken.
        if s.press_at.is_some() && !s.answered {
            s.answered = true;
            tracing::info!(presses = s.presses, "LARP_AUTO_START: the opening began after the press; nothing more is pressed");
        }
    }
}

/// The title's saves were listed (when its save provider opens, and at each listing of its
/// containers: `saveinfo`): `to_continue` of the `containers` are slots of saves (`SARC*`), what
/// the start screen goes on from. None: an empty profile, and nothing is pressed this run (a
/// press could answer a first-run or legal screen for the player). Said when it changes.
pub fn saves_listed(to_continue: usize, containers: usize) {
    let now = if to_continue > 0 { SAVES_SOME } else { SAVES_NONE };
    let before = SAVES.swap(now, Ordering::Relaxed);
    // The launcher's preparation does not wait for a second part no press can begin.
    if larp_gpu::prep_only::on() && before != now {
        larp_gpu::prep_only::no_save_to_continue(now == SAVES_NONE);
    }
    // (Read here, not through `asked`, which says its line once and may come first from here.)
    let on = std::env::var_os("LARP_AUTO_START").is_some_and(|v| v == "1");
    if before == now || !on || STARTED.load(Ordering::Relaxed) {
        return;
    }
    if now == SAVES_SOME {
        tracing::info!(saves = to_continue, containers, "LARP_AUTO_START: the title's saves hold one to continue from; the start screen may be answered");
        return;
    }
    tracing::info!(
        containers,
        "LARP_AUTO_START: no save to continue from (an empty profile): nothing is pressed this run, so no first-run or legal screen is answered for the player"
    );
    if larp_gpu::prep_only::on() {
        tracing::info!(
            target: "larp_gpu::host",
            containers,
            "prep-only: no save in this data copy: the start screen is not pressed, and a second part (its render phases) is not waited for: left to the first game"
        );
    }
}

/// [`SAVES`] as the decision sees it.
fn saves_seen() -> Option<bool> {
    match SAVES.load(Ordering::Relaxed) {
        SAVES_SOME => Some(true),
        SAVES_NONE => Some(false),
        _ => None,
    }
}

/// The title began to build its render phases (the start was taken), or
/// ticks its game: nothing is pressed from now on.
pub fn start_taken() {
    // Each game tick comes here: a load, no write, once it is known.
    if STARTED.load(Ordering::Relaxed) {
        return;
    }
    if !STARTED.swap(true, Ordering::Relaxed) {
        DONE.store(true, Ordering::Relaxed);
        let s = state();
        if s.presses > 0 {
            tracing::info!(presses = s.presses, "LARP_AUTO_START: the start screen was answered; the game goes on");
        }
    }
}

/// The buttons to add to the pads the title sees at this poll (A while a
/// press is held, else none); `player`: whether the player presses anything
/// now (pads, keys); `front`: whether the game's window is in front. From the
/// poll thread.
pub(super) fn buttons(player: bool, front: bool) -> u32 {
    if DONE.load(Ordering::Relaxed) || !asked() || !SCENES_HOOKED.load(Ordering::Relaxed) {
        return 0;
    }
    // The launcher's preparation of the shaders: its window is cloaked and never activated, and
    // counts as in front (a normal game keeps the rule).
    let prep_only = larp_gpu::prep_only::on();
    if prep_only && !front && !TOLD_CLOAKED.swap(true, Ordering::Relaxed) {
        tracing::info!(
            target: "larp_gpu::host",
            "prep-only: the title's window is cloaked and not in front; the start screen's press does not wait for it"
        );
    }
    let front = in_front(front, prep_only);
    let now = Instant::now();
    let screen = screen_now(now);
    let held = !front
        || crate::settings::is_open()
        || larp_gpu::pipeline::holding_input()
        || larp_gpu::splash::holds_input()
        // By the clock, and the clock cannot tell the start screen while the title has its input early.
        || (by_screen() && screen == Screen::Clock && larp_gpu::pipeline::first_part_making());
    let mut s = state();
    // The window not in front: the title may be held back mid-opening, so
    // its quiet does not count (it starts again once the window is back).
    if !front && s.scene_at.is_some() {
        s.scene_at = Some(now);
    }
    // The game's picture with the input free: counted from when it came up.
    if held {
        s.ready_at = None;
    } else if s.ready_at.is_none() {
        s.ready_at = Some(now);
    }
    // A press counts when it begins: a key held (or held by another
    // program) is one press, not one at every poll.
    let player_began = player && !s.player_was;
    s.player_was = player;
    let player = player_began;
    if player {
        // Once the start screen has settled (no opening scene playing), a
        // player who presses is left to it.
        let settled = takes_a_press(screen, s.ready_at.map(|at| now - at));
        let opening_plays = s.scene_at.is_some_and(|at| now - at < QUIET);
        if settled && !opening_plays && s.press_at.is_none_or(|at| now - at >= HOLD) {
            DONE.store(true, Ordering::Relaxed);
            tracing::info!("LARP_AUTO_START: the player pressed at the start screen; left to them");
            return 0;
        }
        s.player_at = Some(now);
    }
    let seen = Seen {
        scene_ago: s.scene_at.map(|at| now - at),
        ready_ago: s.ready_at.map(|at| now - at),
        screen,
        started: STARTED.load(Ordering::Relaxed),
        held,
        player_ago: s.player_at.map(|at| now - at),
        presses: s.presses,
        answered: s.answered,
        press_ago: s.press_at.map(|at| now - at),
        saves: saves_seen(),
    };
    // Waiting with the picture long up: why, said once (to tell from the log
    // why the start screen was not answered).
    // Counted only once our loading screen is gone, so the line says the
    // reason at the start screen, not "loading".
    if !s.told_wait && s.presses == 0 && !larp_gpu::splash::holds_input() && !larp_gpu::pipeline::holding_input() {
        // Some 10 s of polls (8 ms apart) with the game's picture up.
        let waited = STARTED_POLLS.fetch_add(1, Ordering::Relaxed) >= 1_250;
        if waited && decide(seen) == Act::Wait {
            s.told_wait = true;
            tracing::info!(
                front,
                menu = crate::settings::is_open(),
                scene_ago_ms = seen.scene_ago.map(|d| d.as_millis() as u64),
                ready_ago_ms = seen.ready_ago.map(|d| d.as_millis() as u64),
                player_ago_ms = seen.player_ago.map(|d| d.as_millis() as u64),
                screen = ?seen.screen,
                saves = ?seen.saves,
                "LARP_AUTO_START: waiting at the start; why"
            );
        }
    }
    match decide(seen) {
        Act::Hold => super::A,
        Act::Press => {
            s.presses += 1;
            s.press_at = Some(now);
            tracing::info!(press = s.presses, of = MOST, "LARP_AUTO_START: A at the start screen, for the player");
            if by_screen() {
                tracing::info!(
                    target: "larp_gpu::host",
                    press = s.presses,
                    screen = ?seen.screen,
                    input_free_ms = seen.ready_ago.map(|d| d.as_millis() as u64),
                    first_part_making = larp_gpu::pipeline::first_part_making(),
                    "LARP_AUTO_START_SCREEN: A pressed"
                );
            }
            super::A
        }
        Act::Done => {
            DONE.store(true, Ordering::Relaxed);
            0
        }
        Act::Wait => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Option<Duration> = |ms| Some(Duration::from_millis(ms));

    /// This title's start screen: its picture up for a while, no opening
    /// scene yet (the opening comes after the press).
    fn at_start_screen() -> Seen {
        Seen { ready_ago: S(6_000), saves: Some(true), ..Seen::default() }
    }

    #[test]
    fn the_start_screen_is_pressed_once_the_picture_has_settled() {
        assert_eq!(decide(at_start_screen()), Act::Press);
        // With an opening scene long gone too (a title whose opening came first).
        assert_eq!(decide(Seen { scene_ago: S(5_000), ..at_start_screen() }), Act::Press);
    }

    #[test]
    fn nothing_before_the_picture_settles_or_while_an_opening_scene_plays() {
        // Nothing up yet (still loading, our loading screen, window behind).
        assert_eq!(decide(Seen::default()), Act::Wait);
        assert_eq!(decide(Seen { ready_ago: S(4_999), ..Seen::default() }), Act::Wait);
        // An opening scene a moment ago: it still plays, never cut.
        assert_eq!(decide(Seen { scene_ago: S(500), ..at_start_screen() }), Act::Wait);
        assert_eq!(decide(Seen { scene_ago: S(1_999), ..at_start_screen() }), Act::Wait);
        assert_eq!(decide(Seen { scene_ago: S(2_000), ..at_start_screen() }), Act::Press);
    }

    #[test]
    fn by_the_screen_nothing_is_pressed_before_its_button_shows() {
        // 22/12's opening: the input free 5 s, the button's picture still 3.7 s away. By the clock the
        // press is lost there; by the screen it waits.
        let early = Seen { ready_ago: S(5_000), ..at_start_screen() };
        assert_eq!(decide(early), Act::Press);
        assert_eq!(decide(Seen { screen: Screen::NotYet, ..early }), Act::Wait);
        assert_eq!(decide(Seen { screen: Screen::NotYet, ready_ago: S(23_500), ..at_start_screen() }), Act::Wait);
        let up = |ms| Screen::Up(Duration::from_millis(ms));
        assert_eq!(decide(Seen { screen: up(0), ready_ago: S(8_700), ..at_start_screen() }), Act::Wait);
        assert_eq!(decide(Seen { screen: up(249), ready_ago: S(8_900), ..at_start_screen() }), Act::Wait);
        assert_eq!(decide(Seen { screen: up(250), ready_ago: S(8_950), ..at_start_screen() }), Act::Press);
        // Known to be up, no clock beside it: the input freed a moment ago (the player shut F10).
        assert_eq!(decide(Seen { screen: up(9_000), ready_ago: S(0), ..at_start_screen() }), Act::Press);
        // Up, but the input is not the title's.
        assert_eq!(decide(Seen { screen: up(9_000), ready_ago: None, ..at_start_screen() }), Act::Wait);
    }

    #[test]
    fn by_the_screen_every_other_rule_stays() {
        let up = Seen { screen: Screen::Up(Duration::from_secs(1)), ready_ago: S(9_700), ..at_start_screen() };
        assert_eq!(decide(up), Act::Press);
        assert_eq!(decide(Seen { held: true, ..up }), Act::Wait);
        assert_eq!(decide(Seen { scene_ago: S(500), ..up }), Act::Wait);
        assert_eq!(decide(Seen { saves: None, ..up }), Act::Wait);
        assert_eq!(decide(Seen { saves: Some(false), ..up }), Act::Done);
        assert_eq!(decide(Seen { started: true, ..up }), Act::Done);
        assert_eq!(decide(Seen { answered: true, presses: 1, press_ago: S(20_000), ..up }), Act::Done);
        assert_eq!(decide(Seen { presses: 1, press_ago: S(20_000), ..up }), Act::Wait);
        assert_eq!(decide(Seen { presses: MOST, press_ago: S(60_000), ..up }), Act::Done);
        // A press of the player's before the screen was up: A for them once they rest.
        assert_eq!(decide(Seen { player_ago: S(1_000), ..up }), Act::Wait);
        assert_eq!(decide(Seen { player_ago: S(3_000), ..up }), Act::Press);
    }

    #[test]
    fn a_picture_never_looked_up_does_not_leave_the_player_at_the_start_screen() {
        assert_eq!(decide(Seen { screen: Screen::NotYet, ready_ago: S(44_999), ..at_start_screen() }), Act::Wait);
        assert_eq!(decide(Seen { screen: Screen::NotYet, ready_ago: S(45_000), ..at_start_screen() }), Act::Press);
    }

    #[test]
    fn a_player_takes_over_only_at_a_screen_that_takes_a_press() {
        // What `buttons` asks when the player presses: before the start screen is up their press is
        // lost to the title too, and the run is not left to them.
        assert!(takes_a_press(Screen::Clock, S(5_250)), "by the clock: left to them, 4 s too soon");
        assert!(!takes_a_press(Screen::NotYet, S(5_250)));
        assert!(!takes_a_press(Screen::Up(Duration::from_millis(100)), S(9_000)));
        assert!(takes_a_press(Screen::Up(Duration::from_millis(300)), S(9_200)));
        assert!(!takes_a_press(Screen::Up(Duration::from_millis(300)), None));
    }

    #[test]
    fn without_the_switch_the_clock_decides() {
        assert_eq!(Seen::default().screen, Screen::Clock);
        assert!(!takes_a_press(Screen::Clock, S(4_999)));
        assert!(takes_a_press(Screen::Clock, S(5_000)));
    }

    #[test]
    fn never_once_the_start_is_taken_or_in_game() {
        assert_eq!(decide(Seen { started: true, ..at_start_screen() }), Act::Done);
    }

    #[test]
    fn not_with_the_menu_or_the_loading_screen_or_the_player_at_it() {
        assert_eq!(decide(Seen { held: true, ..at_start_screen() }), Act::Wait);
        assert_eq!(decide(Seen { player_ago: S(1_000), ..at_start_screen() }), Act::Wait);
        assert_eq!(decide(Seen { player_ago: S(3_000), ..at_start_screen() }), Act::Press);
    }

    #[test]
    fn a_press_is_held_then_tried_again_once_long_after() {
        // Held for its length.
        assert_eq!(decide(Seen { presses: 1, press_ago: S(100), ..at_start_screen() }), Act::Hold);
        // Released, then a long wait before the next: the loading screen
        // after a taken start (some 10 s) never gets a second press.
        assert_eq!(decide(Seen { presses: 1, press_ago: S(200), ..at_start_screen() }), Act::Wait);
        assert_eq!(decide(Seen { presses: 1, press_ago: S(12_000), ..at_start_screen() }), Act::Wait);
        assert_eq!(decide(Seen { presses: 1, press_ago: S(20_000), ..at_start_screen() }), Act::Wait);
        assert_eq!(decide(Seen { presses: 1, press_ago: S(45_000), ..at_start_screen() }), Act::Press);
        // Not while the opening the press began plays.
        assert_eq!(decide(Seen { presses: 1, press_ago: S(50_000), scene_ago: S(100), ..at_start_screen() }), Act::Wait);
        // An opening scene came after our press: the press was taken, never again
        // (a pause between two scenes of the opening is not a start screen).
        assert_eq!(decide(Seen { presses: 1, press_ago: S(50_000), scene_ago: S(5_000), answered: true, ..at_start_screen() }), Act::Done);
        // No more than MOST.
        assert_eq!(decide(Seen { presses: MOST, press_ago: S(40_000), ..at_start_screen() }), Act::Done);
    }

    #[test]
    fn never_without_a_save_to_continue_from() {
        // An empty profile (the listing has no slot of saves): never, not even once the picture
        // has settled, so that no first-run or legal screen is answered for the player.
        assert_eq!(decide(Seen { saves: Some(false), ..at_start_screen() }), Act::Done);
        assert_eq!(decide(Seen { saves: Some(false), ready_ago: S(600_000), ..at_start_screen() }), Act::Done);
        // Not listed yet: wait for the listing, however long the picture has been up.
        assert_eq!(decide(Seen { saves: None, ..at_start_screen() }), Act::Wait);
        assert_eq!(decide(Seen { saves: None, ready_ago: S(600_000), ..at_start_screen() }), Act::Wait);
        // Nor a second press after a first one with no scene: a profile without saves never
        // gets the second press that could answer a second screen.
        assert_eq!(decide(Seen { saves: Some(false), presses: 1, press_ago: S(45_000), ..at_start_screen() }), Act::Done);
        // A save to continue from: as before.
        assert_eq!(decide(Seen { saves: Some(true), ..at_start_screen() }), Act::Press);
    }

    #[test]
    fn the_preparation_presses_with_its_window_cloaked_and_a_game_keeps_the_focus_rule() {
        // The launcher's preparation: its cloaked window counts as in front.
        assert!(in_front(false, true));
        assert!(in_front(true, true));
        // A normal game: in front only when a window of the game is up.
        assert!(!in_front(false, false));
        assert!(in_front(true, false));
    }

    #[test]
    fn a_press_is_let_go_when_the_start_is_taken_or_the_input_is_held() {
        assert_eq!(decide(Seen { presses: 1, press_ago: S(100), started: true, ..at_start_screen() }), Act::Done);
        assert_eq!(decide(Seen { presses: 1, press_ago: S(100), held: true, ..at_start_screen() }), Act::Wait);
    }
}
