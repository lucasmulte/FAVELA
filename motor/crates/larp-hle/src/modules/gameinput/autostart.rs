//! `LARP_AUTO_START=1` (off unless set; the FAVELA launcher sets it unless
//! the player turns it off): the title's start screen ("press to begin") is
//! answered for the player, once per run, so that opening the game goes on
//! into it with nothing pressed.
//!
//! When: A is held for [`HOLD`] on the pads the title sees, only while
//! - the opening is over: an opening scene (one the title's own
//!   `-skipToIIS` plays through, bit 0 of the scene's byte +0x7c) has played
//!   and none has for [`QUIET`] (`scene_update`, from the title's scene
//!   playback update, hooked in `apps/larp`). The opening is never cut: a
//!   press while it plays could skip it;
//! - the start has not been taken: the title has not begun to build its
//!   render phases (`start_taken`, from `frame_render_phases_create`, which
//!   follows the start press) and no game tick has run (`in_game`);
//! - nobody else is at it: the F10 menu is shut, our loading screen does not
//!   hold the input, the game's window is in front, and the player has
//!   pressed nothing for [`PLAYER_QUIET`]; a player who presses anything once
//!   the opening is over is left to it for the rest of the run;
//! - at most [`MOST`] presses, [`RETRY`] apart: one the title missed while
//!   its screen was still coming up is pressed again, long after (the start
//!   screen goes to a loading screen for some 10 s before the render phases
//!   are built, measured 09/12, so a second press never lands on a menu).
//!
//! The opening's quiet is counted only while the window is in front: a title
//! held back (minimized, another window in front) is not taken for one whose
//! opening is over.
//!
//! Without the scene hook (another build of the title) nothing is pressed:
//! the start screen cannot be told from the opening then.
//!
//! The idea of answering the start screen comes from Darner's
//! `DARNER_SKIP_START` (GPL-3.0, as ours), which presses A every 2 s until
//! the world shows; this one waits for the opening and stops at the start.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long each press is held.
pub(super) const HOLD: Duration = Duration::from_millis(150);
/// No opening scene for this long: the opening is over.
pub(super) const QUIET: Duration = Duration::from_secs(2);
/// The player pressed nothing for this long.
pub(super) const PLAYER_QUIET: Duration = Duration::from_secs(3);
/// Between two presses: longer than the start screen's way to the render
/// phases (a loading screen, some 10 s on 09/12's log).
pub(super) const RETRY: Duration = Duration::from_secs(20);
/// Presses at most, per run.
pub(super) const MOST: u32 = 2;

/// What the decision looks at; times as ages at the moment it is made.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Seen {
    /// Since the last opening scene's update; `None`: none yet.
    pub(super) scene_ago: Option<Duration>,
    /// The start was taken (render phases begun) or the game ticks.
    pub(super) started: bool,
    /// The F10 menu is open, or our loading screen holds the input.
    pub(super) held: bool,
    /// Since the player last pressed anything; `None`: never.
    pub(super) player_ago: Option<Duration>,
    /// Presses made.
    pub(super) presses: u32,
    /// Since the last press began; `None`: none yet.
    pub(super) press_ago: Option<Duration>,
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
    if s.presses >= MOST {
        return Act::Done;
    }
    let opening_over = s.scene_ago.is_some_and(|ago| ago >= QUIET);
    let player_away = s.player_ago.is_none_or(|ago| ago >= PLAYER_QUIET);
    let rested = s.press_ago.is_none_or(|ago| ago >= RETRY);
    if opening_over && player_away && rested && !s.held { Act::Press } else { Act::Wait }
}

/// Whether `LARP_AUTO_START=1`, read once.
fn asked() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("LARP_AUTO_START").is_some_and(|v| v == "1");
        if on && !SCENES_HOOKED.load(Ordering::Relaxed) {
            tracing::warn!(
                "LARP_AUTO_START=1: the title's scene playback is not hooked for this build: the start screen cannot be told from the opening, and nothing is pressed"
            );
        }
        on
    })
}

/// The scene playback update is hooked (`apps/larp`).
static SCENES_HOOKED: AtomicBool = AtomicBool::new(false);
/// The start was taken or the game ticks: nothing more, ever.
static STARTED: AtomicBool = AtomicBool::new(false);
/// Nothing more this run (started, the presses made, or the player took
/// over): the poll's quick way out.
static DONE: AtomicBool = AtomicBool::new(false);

struct State {
    scene_at: Option<Instant>,
    player_at: Option<Instant>,
    press_at: Option<Instant>,
    presses: u32,
}

static STATE: Mutex<State> = Mutex::new(State { scene_at: None, player_at: None, press_at: None, presses: 0 });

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
        state().scene_at = Some(Instant::now());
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
    let held = !front || crate::settings::is_open() || larp_gpu::pipeline::holding_input();
    let now = Instant::now();
    let mut s = state();
    // The window not in front: the title may be held back mid-opening, so
    // its quiet does not count (it starts again once the window is back).
    if !front && s.scene_at.is_some() {
        s.scene_at = Some(now);
    }
    if player {
        // Once the opening is over, a player who presses is left to it.
        if s.scene_at.is_some_and(|at| now - at >= QUIET) && s.press_at.is_none_or(|at| now - at >= HOLD) {
            DONE.store(true, Ordering::Relaxed);
            tracing::info!("LARP_AUTO_START: the player pressed at the start screen; left to them");
            return 0;
        }
        s.player_at = Some(now);
    }
    let seen = Seen {
        scene_ago: s.scene_at.map(|at| now - at),
        started: STARTED.load(Ordering::Relaxed),
        held,
        player_ago: s.player_at.map(|at| now - at),
        presses: s.presses,
        press_ago: s.press_at.map(|at| now - at),
    };
    match decide(seen) {
        Act::Hold => super::A,
        Act::Press => {
            s.presses += 1;
            s.press_at = Some(now);
            tracing::info!(press = s.presses, of = MOST, "LARP_AUTO_START: A at the start screen, for the player");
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

    fn at_start_screen() -> Seen {
        Seen { scene_ago: S(5_000), ..Seen::default() }
    }

    #[test]
    fn the_start_screen_is_pressed_once_the_opening_is_quiet() {
        assert_eq!(decide(at_start_screen()), Act::Press);
    }

    #[test]
    fn nothing_during_the_opening_or_before_it() {
        // No opening scene yet (the title still loads, or the hook found none).
        assert_eq!(decide(Seen::default()), Act::Wait);
        // An opening scene a moment ago: it still plays.
        assert_eq!(decide(Seen { scene_ago: S(500), ..Seen::default() }), Act::Wait);
        assert_eq!(decide(Seen { scene_ago: S(1_999), ..Seen::default() }), Act::Wait);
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
        assert_eq!(decide(Seen { presses: 1, press_ago: S(20_000), ..at_start_screen() }), Act::Press);
        // No third.
        assert_eq!(decide(Seen { presses: MOST, press_ago: S(40_000), ..at_start_screen() }), Act::Done);
    }

    #[test]
    fn a_press_is_let_go_when_the_start_is_taken_or_the_input_is_held() {
        assert_eq!(decide(Seen { presses: 1, press_ago: S(100), started: true, ..at_start_screen() }), Act::Done);
        assert_eq!(decide(Seen { presses: 1, press_ago: S(100), held: true, ..at_start_screen() }), Act::Wait);
    }
}
