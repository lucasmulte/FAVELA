//! Let the title see the pad in use drop out. The keyboard's stand-in pad
//! connects whenever the host has no pad, so when the last one went the
//! title was handed another gamepad in the same poll: it never showed its
//! own "controller disconnected" screen (which pauses play, and which it did
//! show later, when the stand-in it had taken to went as the pad came
//! back). Now, when the pad in use goes, the stand-in is held back: the
//! title has no gamepad and shows that screen. The next use of the keyboard
//! or mouse brings the stand-in (the keyboard and mouse carry on, the
//! title's screen asks for its A); a pad connecting again is the title's to
//! take.
//!
//! "In use" is the device the player used last, as the button prompts
//! follow it ([`super::last_used`]): a pad left idle, say switched off on
//! its own while the keyboard plays, changes nothing. Not while F10 or the
//! pipeline hold owns input.
//!
//! Port of larpcity/larp #6582 (09efe789, tasoby; LloydNicholson's #4737
//! rebased, fixes #4735), GPL-3.0, on this tree's record of the device used
//! last ([`super::Used`]) instead of upstream's `last_input`. FAVELA:
//! `LARP_PAD_DROP_SCREEN=0` connects the stand-in at once, as before.

use super::Used;

/// The host's input at one poll.
#[derive(Clone, Copy)]
pub(super) struct Seen {
    /// A host pad is connected.
    pub any_pad: bool,
    /// The device the player used last, this poll's input included.
    pub last: Used,
    /// F10 or the pipeline hold owns input.
    pub blocked: bool,
}

#[derive(Default)]
pub(super) struct DropPause {
    had_pad: bool,
    held: bool,
}

impl DropPause {
    /// One poll: whether the keyboard's stand-in pad is held back.
    pub(super) fn poll(&mut self, seen: Seen) -> bool {
        let lost = self.had_pad && !seen.any_pad;
        let found = !self.had_pad && seen.any_pad;
        self.had_pad = seen.any_pad;
        if self.held {
            if found {
                tracing::info!("input: a pad connected after the pad in use dropped out");
                self.held = false;
            } else if seen.last == Used::Keys {
                tracing::info!(
                    "input: keyboard or mouse used after the pad dropped out: the keyboard's stand-in pad connects"
                );
                self.held = false;
            }
        } else if lost {
            if seen.blocked {
                tracing::info!(
                    "input: the pad in use is gone while F10 or the pipeline hold owns input: the stand-in pad connects"
                );
            } else if matches!(seen.last, Used::Nothing | Used::Keys) {
                tracing::info!(
                    last = ?seen.last,
                    "input: a pad is gone, but it was not the device used last: the stand-in pad connects"
                );
            } else {
                tracing::info!(
                    "input: the pad in use is gone: the title is left with no gamepad (its own controller-disconnected \
                     screen) until the keyboard, mouse or a pad"
                );
                self.held = true;
            }
        }
        self.held
    }
}

/// `LARP_PAD_DROP_SCREEN`: on unless `0`/`off`/`false`/`no`.
pub(super) fn enabled() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = parse_enabled(std::env::var("LARP_PAD_DROP_SCREEN").ok().as_deref());
        if !on {
            tracing::info!(
                "input: the keyboard's stand-in pad connects as soon as the last pad goes (LARP_PAD_DROP_SCREEN=0)"
            );
        }
        on
    });
    *ON
}

fn parse_enabled(value: Option<&str>) -> bool {
    value.map(str::trim).is_none_or(|v| {
        !(v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("no"))
    })
}

// Tests after larpcity/larp #6582's `drop_pause::tests` (tasoby, LloydNicholson).
#[cfg(test)]
mod tests {
    use super::*;

    const PAD: Seen = Seen { any_pad: true, last: Used::Pad, blocked: false };
    const GONE: Seen = Seen { any_pad: false, ..PAD };
    const KBM: Seen = Seen { any_pad: false, last: Used::Keys, blocked: false };

    #[test]
    fn the_pad_in_use_going_holds_the_stand_in_back_until_the_keyboard_or_mouse() {
        let mut p = DropPause::default();
        assert!(!p.poll(PAD));
        assert!((0..1000).all(|_| p.poll(GONE)));
        // The input that ends it reaches the title on the stand-in.
        assert!(!p.poll(KBM));
        assert!(!p.poll(KBM));
    }

    #[test]
    fn every_kind_of_pad_counts_as_the_pad_in_use() {
        for kind in [Used::Pad, Used::PlayStation] {
            let mut p = DropPause::default();
            p.poll(Seen { last: kind, ..PAD });
            assert!(p.poll(Seen { last: kind, ..GONE }), "{kind:?}");
        }
    }

    #[test]
    fn a_pad_connecting_again_ends_it_and_another_drop_holds_again() {
        let mut p = DropPause::default();
        p.poll(PAD);
        assert!(p.poll(GONE));
        assert!(!p.poll(PAD));
        // Still the device used last: going again holds again.
        assert!(p.poll(GONE));
        assert!(!p.poll(PAD));
        // The keyboard used since: a drop does not hold.
        p.poll(Seen { last: Used::Keys, ..PAD });
        assert!(!p.poll(KBM));
        assert!(!p.poll(PAD));
        assert!(p.poll(GONE));
    }

    #[test]
    fn no_hold_when_the_keyboard_was_used_last_nothing_was_used_or_f10_holds_input() {
        let mut p = DropPause::default();
        p.poll(Seen { last: Used::Keys, ..PAD });
        assert!(!p.poll(KBM));
        let mut p = DropPause::default();
        p.poll(Seen { last: Used::Nothing, ..PAD });
        assert!(!p.poll(Seen { last: Used::Nothing, ..GONE }));
        let mut p = DropPause::default();
        p.poll(PAD);
        assert!(!p.poll(Seen { blocked: true, ..GONE }));
        assert!(!p.poll(GONE));
        // Starting with no pad holds nothing.
        let mut p = DropPause::default();
        assert!(!p.poll(GONE));
    }

    #[test]
    fn the_switch_is_on_unless_an_off_word() {
        assert!(parse_enabled(None));
        assert!(parse_enabled(Some("1")));
        assert!(parse_enabled(Some("")));
        for off in ["0", "off", "False", " no "] {
            assert!(!parse_enabled(Some(off)), "{off}");
        }
    }
}
