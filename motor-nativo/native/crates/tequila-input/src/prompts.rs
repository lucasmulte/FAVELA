//! Which symbols the game's button prompts show: the caps of the keys, a PlayStation pad's, or the game's own.
//!
//! `LARP_PROMPTS` says it (`auto`, `keys`, `playstation`, `xbox`), else `Prompts` in `bindings.ini`. With `auto` they follow the device the
//! player used last, from one load of the pictures to the next.

use larp_game::prompts::Style;
use larp_game::prompts::hook::{self, Pick};
use larp_loader::LoadedImage;

use crate::mnk::{self, PromptMode};
use crate::pad::{LastInput, last_input};
use crate::{BUILD, pads, playstation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    /// By the device used last.
    Auto,
    Always(Style),
    /// The game's own pictures.
    Own,
}

/// What the switch `asked` for, or the setting without one it knows.
fn choice(asked: Option<&str>, setting: impl FnOnce() -> PromptMode) -> Choice {
    match asked.map(|asked| asked.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "xbox" | "none") => Choice::Own,
        Some("playstation" | "ps" | "dualsense") => Choice::Always(Style::PlayStation),
        Some("keys" | "keycaps" | "keyboard" | "kb") => Choice::Always(Style::KeyCaps),
        Some("auto") => Choice::Auto,
        _ => match setting() {
            PromptMode::Auto => Choice::Auto,
            PromptMode::Keys => Choice::Always(Style::KeyCaps),
            PromptMode::PlayStation => Choice::Always(Style::PlayStation),
            PromptMode::Xbox => Choice::Own,
        },
    }
}

/// The style for the device used last; before any was, for what is there: a PlayStation pad that is `open`, else another pad. One that is only `listed`
/// counts without any other: Windows lists a paired one that sleeps too, and whoever has another pad in his hands would see the buttons of a pad
/// that is not there.
fn style(last: Option<LastInput>, open: bool, other_pad: bool, listed: impl Fn() -> bool, bindings: bool) -> Option<Style> {
    match last {
        Some(LastInput::KeyboardMouse) => Some(Style::KeyCaps),
        Some(LastInput::PlayStationPad) => Some(Style::PlayStation),
        Some(LastInput::Pad) => None,
        None if open => Some(Style::PlayStation),
        None if other_pad => None,
        None if listed() => Some(Style::PlayStation),
        None if !bindings => None,
        None => Some(Style::KeyCaps),
    }
}

/// Has the game's pictures of the buttons drawn anew where the player's choice wants others.
///
/// # Safety
/// `image` is the game's program, mapped and bound, and nothing of it runs yet.
pub(crate) unsafe fn install(image: &LoadedImage) {
    if mnk::enabled() {
        larp_game::prompts::use_bound_keys(mnk::bound_keys());
    }
    let asked = std::env::var("LARP_PROMPTS").ok();
    let pictures = crate::favela_keys::pictures();
    let remapped = pictures.vehicles.is_some() || !pictures.foot.is_empty();
    if remapped {
        tracing::info!(foot = pictures.foot.buttons.len(), vehicles = pictures.vehicles.is_some(), "prompts: the pads' pictures are of the buttons the player presses ([pad] in bindings.ini)");
        larp_game::prompts::use_pad_pictures(pictures);
    }
    let (styles, pick): (_, Pick) = match choice(asked.as_deref(), mnk::prompt_mode) {
        // (The game's own pictures, on the buttons the player has changed over.)
        Choice::Own if remapped => (vec![Style::PlayStation], Box::new(|| None)),
        Choice::Own => return,
        Choice::Always(style) => (vec![style], Box::new(move || Some(style))),
        Choice::Auto => (
            vec![Style::KeyCaps, Style::PlayStation],
            Box::new(|| {
                let style = style(last_input(), playstation::connected(), pads::connected(), playstation::present, mnk::enabled());
                // (TrueKeys puts its own key caps in the game's pictures.)
                style.filter(|&style| style != Style::KeyCaps || !crate::truekeys())
            }),
        ),
    };
    let Some(build) = larp_game::identify(BUILD) else {
        tracing::warn!("prompts: this build's pictures are not known; the game shows its own");
        return;
    };
    // SAFETY: the caller's promise.
    match unsafe { hook::install(image, build.key_prompts, styles.clone(), pick) } {
        Ok(()) => tracing::info!(?styles, "prompts: ours beside the game's own"),
        Err(why) => tracing::warn!(%why, "prompts: the game shows its own"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_comes_before_the_setting() {
        let choice = |asked, setting| choice(asked, || setting);
        for (asked, wanted) in [
            (" Auto ", Choice::Auto),
            ("keys", Choice::Always(Style::KeyCaps)),
            ("PS", Choice::Always(Style::PlayStation)),
            ("xbox", Choice::Own),
            ("0", Choice::Own),
        ] {
            assert_eq!(choice(Some(asked), PromptMode::PlayStation), wanted);
        }
        for asked in [None, Some(""), Some("unknown")] {
            assert_eq!(choice(asked, PromptMode::Auto), Choice::Auto);
            assert_eq!(choice(asked, PromptMode::Keys), Choice::Always(Style::KeyCaps));
            assert_eq!(choice(asked, PromptMode::PlayStation), Choice::Always(Style::PlayStation));
            assert_eq!(choice(asked, PromptMode::Xbox), Choice::Own);
        }
    }

    #[test]
    fn prompts_follow_the_device_used_last() {
        let every = [(false, false), (false, true), (true, false), (true, true)];
        for (playstation, other) in every {
            for bindings in [false, true] {
                let style = |last| style(last, playstation, other, || playstation, bindings);
                assert_eq!(style(Some(LastInput::KeyboardMouse)), Some(Style::KeyCaps));
                assert_eq!(style(Some(LastInput::PlayStationPad)), Some(Style::PlayStation));
                assert_eq!(style(Some(LastInput::Pad)), None);
            }
        }
        // Nothing was used yet: what is there decides, a PlayStation pad first.
        let before = |playstation: bool, other, bindings| style(None, playstation, other, || playstation, bindings);
        assert_eq!(before(true, true, true), Some(Style::PlayStation));
        assert_eq!(before(false, true, true), None);
        assert_eq!(before(false, false, true), Some(Style::KeyCaps));
        assert_eq!(before(false, false, false), None);
    }

    #[test]
    fn a_playstation_pad_that_sleeps_does_not_stand_before_the_one_in_use() {
        for bindings in [false, true] {
            let listed = |other| style(None, false, other, || true, bindings);
            assert_eq!(listed(true), None, "the other pad's pictures, the game's own");
            assert_eq!(listed(false), Some(Style::PlayStation), "it may only not be open yet");
        }
    }
}
