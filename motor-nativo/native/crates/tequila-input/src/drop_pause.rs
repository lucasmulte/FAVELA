//! The pad in use goes in the middle of the game: the game loses its pad too, and shows its own "controller disconnected" screen.
//!
//! The engine's book has one pad that never leaves (all pads, keys and mouse of this PC together), so a pad whose battery ends leaves the player
//! standing in the street. With this on, that pad leaves the book with the one the player held, and is back with the next use of the keyboard or
//! the mouse, or with any pad that connects; the game's screen then asks for its A, as it does on the console.
//!
//! "In use" is the device the player used last, which the prompts on the screen follow: with the keyboard and the mouse a pad that goes changes
//! nothing. Nor does it outside play (menus, loading), nor while something of ours has the input.
//!
//! After FAVELA's own engine (`larp-hle` `gameinput/drop_pause.rs`), which ported larpcity/larp #6582 (09efe789, tasoby; LloydNicholson's #4737
//! rebased), GPL-3.0-or-later. New here: the wait of [`WAIT`], for a pad that only changes its way in (cable for Bluetooth).

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::pad::{LastInput, last_input};
use crate::{gameinput_shim, pads, playstation};

/// How long the pad must be gone.
const WAIT: Duration = Duration::from_millis(500);

/// What there is in a frame.
#[derive(Clone, Copy)]
struct Seen {
    any_pad: bool,
    /// The device the player used last, this frame's input included.
    last: Option<LastInput>,
    /// The player is in the world, nothing stands still, and nothing of ours has the input.
    playing: bool,
}

#[derive(Default)]
struct DropPause {
    had_pad: bool,
    /// Since when the pad that was in use is gone, while it is waited for.
    gone: Option<Duration>,
    held: bool,
}

impl DropPause {
    /// One frame, `now` after some beginning: whether the game is without a pad.
    fn poll(&mut self, seen: Seen, now: Duration) -> bool {
        let lost = self.had_pad && !seen.any_pad;
        self.had_pad = seen.any_pad;
        if seen.any_pad || seen.last == Some(LastInput::KeyboardMouse) {
            self.gone = None;
            self.held = false;
        } else if lost {
            self.gone = (seen.playing && seen.last.is_some()).then_some(now);
        } else if let Some(since) = self.gone
            && now.saturating_sub(since) >= WAIT
        {
            self.gone = None;
            self.held = seen.playing;
        }
        self.held
    }
}

static ON: AtomicBool = AtomicBool::new(false);
/// The game is without its pad now.
static TAKEN: AtomicBool = AtomicBool::new(false);

/// Whether the game is to notice that the pad in use went. From any thread; the next frame follows it.
pub fn set(on: bool) {
    ON.store(on, Relaxed);
}

/// Once a frame, after it was read: whether the game's pad comes (true) or leaves (false) now; `None` when nothing changes.
pub(crate) fn changed() -> Option<bool> {
    static STATE: Mutex<DropPause> = Mutex::new(DropPause { had_pad: false, gone: None, held: false });
    static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
    // (A mod with a pad of its own, and TrueKeys, play on without any of the player's; and a session with others, also one of a mod put in by hand,
    // does not stop for one.)
    let on = ON.load(Relaxed)
        && !crate::fastermp_keys()
        && !crate::truekeys()
        && !crate::external_input_mod()
        && !gameinput_shim::external_gameinput_hooked()
        && !gameinput_shim::shim_wrapped();
    if !on && !TAKEN.load(Relaxed) {
        return None;
    }
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let held = if on {
        let any_pad = playstation::connected() || pads::connected();
        state.poll(Seen { any_pad, last: last_input(), playing: crate::playing() && !crate::held_out() }, BEGAN.elapsed())
    } else {
        *state = DropPause::default();
        false
    };
    let change = TAKEN.swap(held, Relaxed) != held;
    if change && held {
        tracing::info!("pads: the pad in use is gone: the game has none until the keyboard, the mouse or a pad (pad_drop_screen)");
    } else if change {
        tracing::info!("pads: the game has its pad again");
    }
    change.then_some(!held)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAD: Seen = Seen { any_pad: true, last: Some(LastInput::Pad), playing: true };
    const GONE: Seen = Seen { any_pad: false, ..PAD };
    const KEYS: Seen = Seen { last: Some(LastInput::KeyboardMouse), ..GONE };

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// The pad was there, went at 0, and `seen` holds until after the wait.
    fn after(before: Seen, seen: Seen) -> bool {
        let mut state = DropPause::default();
        assert!(!state.poll(before, at(0)));
        assert!(!state.poll(seen, at(0)), "not before the wait");
        state.poll(seen, at(500))
    }

    #[test]
    fn the_pad_in_use_going_leaves_the_game_without_one_until_the_keyboard_or_the_mouse() {
        let mut state = DropPause::default();
        assert!(!state.poll(PAD, at(0)));
        assert!(!state.poll(GONE, at(10)) && !state.poll(GONE, at(509)));
        assert!((510..2000).all(|ms| state.poll(GONE, at(ms))));
        // (The game's own screen stands still: that does not end it.)
        assert!(state.poll(Seen { playing: false, ..GONE }, at(2000)));
        assert!(!state.poll(KEYS, at(2001)) && !state.poll(KEYS, at(9000)));
    }

    #[test]
    fn every_kind_of_pad_counts() {
        for last in [LastInput::Pad, LastInput::PlayStationPad] {
            let last = Some(last);
            assert!(after(Seen { last, ..PAD }, Seen { last, ..GONE }), "{last:?}");
        }
    }

    #[test]
    fn a_pad_that_connects_ends_it_and_another_drop_begins_it_again() {
        let mut state = DropPause::default();
        state.poll(PAD, at(0));
        state.poll(GONE, at(1));
        assert!(state.poll(GONE, at(600)));
        assert!(!state.poll(PAD, at(700)));
        assert!(!state.poll(GONE, at(800)));
        assert!(state.poll(GONE, at(1300)));
    }

    #[test]
    fn a_pad_that_is_back_at_once_changes_nothing() {
        let mut state = DropPause::default();
        state.poll(PAD, at(0));
        assert!(!state.poll(GONE, at(1)) && !state.poll(GONE, at(400)));
        assert!((401..3000).all(|ms| !state.poll(PAD, at(ms))));
    }

    #[test]
    fn who_plays_with_the_keyboard_or_is_not_in_play_is_left_alone() {
        assert!(!after(Seen { last: KEYS.last, ..PAD }, KEYS), "the keyboard was used last");
        assert!(!after(Seen { last: None, ..PAD }, Seen { last: None, ..GONE }), "nothing was used");
        assert!(!after(PAD, Seen { playing: false, ..GONE }), "a menu, or the F10");
        let mut state = DropPause::default();
        state.poll(PAD, at(0));
        state.poll(GONE, at(1));
        assert!(!state.poll(KEYS, at(100)) && !state.poll(GONE, at(600)), "a key within the wait");
        // Without a pad from the beginning.
        let mut state = DropPause::default();
        assert!((0..3000).all(|ms| !state.poll(GONE, at(ms))));
    }
}
