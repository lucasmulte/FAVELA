//! The pad's buttons that open FAVELA's small window of mods: a shoulder held and then down, or View, Menu or PS held alone.
//!
//! What they do is as in FAVELA's own engine (`larp-hle` `gameinput/hold.rs` and `mods_janela.rs`, GPL-3.0-or-later): a button that is to be held alone
//! is kept back from the game while it may still become that; let go before its time it is given on as the short press it was, and with another button
//! beside it it is the game's at once.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use crate::pad::{CREATE, DOWN, GUIDE, LEFT_SHOULDER, MENU, PadState, RIGHT_SHOULDER, VIEW};

/// How long a short press that was kept back is given on for, so that the game sees it.
const TAP_MS: u64 = 60;

/// How the pad opens the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Como {
    Nada,
    /// RB held, then down.
    Rb,
    Lb,
    /// View (a PlayStation pad's Create) held alone.
    View,
    Menu,
    /// PS or Guide held alone.
    Guia,
}

const TODOS: [Como; 6] = [Como::Nada, Como::Rb, Como::Lb, Como::View, Como::Menu, Como::Guia];
static COMO: AtomicU32 = AtomicU32::new(0);
static TEMPO: AtomicU32 = AtomicU32::new(1000);
/// The window has the input: the same buttons close it.
static TOMA: AtomicBool = AtomicBool::new(false);

/// What opens the window from now on, and how long a button alone is held for it.
pub fn set(como: Como, hold_ms: u32) {
    COMO.store(como as u32, Relaxed);
    TEMPO.store(hold_ms.clamp(100, 5000), Relaxed);
}

pub fn como() -> Como {
    TODOS[COMO.load(Relaxed) as usize % TODOS.len()]
}

/// Whether the window has the input now. (Another panel of ours that has it gets every button as it is.)
pub fn toma(is: bool) {
    TOMA.store(is, Relaxed);
}

impl Como {
    fn button(self) -> u32 {
        match self {
            Como::Nada => 0,
            Como::Rb => RIGHT_SHOULDER,
            Como::Lb => LEFT_SHOULDER,
            Como::View => VIEW | CREATE,
            Como::Menu => MENU,
            Como::Guia => GUIDE,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fase {
    #[default]
    Solto,
    /// Held alone since then, and kept back.
    Segurando { desde: u64, quais: u32 },
    /// The window heard it (or a combination has it): kept back until it is let go.
    Feito,
    /// A short press, given on until then.
    Toque { ate: u64, quais: u32 },
    /// The game's until it is let go.
    DoJogo,
}

#[derive(Debug, Default)]
pub(crate) struct Quem {
    fase: Fase,
    /// Down was held at the last reading.
    baixo: bool,
}

impl Quem {
    /// One reading at `now` (ms): `raw` is what the pad's buttons were before any combination took its own, `pad` what is left of them. True: the
    /// window is asked for. `out`: a panel of ours has the input.
    pub(crate) fn turn(&mut self, raw: u32, pad: &mut PadState, now: u64, out: bool) -> bool {
        self.made((como(), u64::from(TEMPO.load(Relaxed))), raw, pad, now, out && !TOMA.load(Relaxed))
    }

    fn made(&mut self, (como, hold): (Como, u64), raw: u32, pad: &mut PadState, now: u64, others: bool) -> bool {
        // (The PS button that opens the menu is the menu's.)
        let button = if como == Como::Guia && crate::favela_chord::has_guide() { 0 } else { como.button() };
        if button == 0 || others {
            *self = Quem { baixo: pad.buttons & DOWN != 0, fase: Fase::Solto };
            return false;
        }
        if matches!(como, Como::Rb | Como::Lb) { self.shoulder(button, pad) } else { self.alone(button, hold, raw, pad, now) }
    }

    fn shoulder(&mut self, button: u32, pad: &mut PadState) -> bool {
        let baixo = pad.buttons & DOWN != 0;
        let novo = baixo && !std::mem::replace(&mut self.baixo, baixo);
        let held = pad.buttons & button != 0;
        let fires = self.fase != Fase::Feito && novo && held;
        if fires {
            self.fase = Fase::Feito;
        }
        if self.fase == Fase::Feito {
            if !held && !baixo {
                self.fase = Fase::Solto;
            }
            pad.buttons &= !(button | DOWN);
        }
        fires
    }

    fn alone(&mut self, button: u32, hold: u64, raw: u32, pad: &mut PadState, now: u64) -> bool {
        let is = pad.buttons & button;
        let others = pad.buttons & !button != 0 || pad.left_trigger > 0.5 || pad.right_trigger > 0.5;
        let mut fires = false;
        self.fase = match self.fase {
            Fase::Solto if is == 0 => Fase::Solto,
            Fase::Solto if others => Fase::DoJogo,
            Fase::Solto => Fase::Segurando { desde: now, quais: is },
            // (A combination of buttons took it.)
            Fase::Segurando { .. } if is == 0 && raw & button != 0 => Fase::Feito,
            Fase::Segurando { quais, .. } if is == 0 => Fase::Toque { ate: now + TAP_MS, quais },
            Fase::Segurando { .. } if others => Fase::DoJogo,
            Fase::Segurando { desde, .. } if now.saturating_sub(desde) >= hold => {
                fires = true;
                Fase::Feito
            }
            Fase::Toque { ate, .. } if now >= ate => {
                if is == 0 { Fase::Solto } else { Fase::DoJogo }
            }
            Fase::Feito | Fase::DoJogo if is == 0 && raw & button == 0 => Fase::Solto,
            stays => stays,
        };
        match self.fase {
            Fase::Segurando { .. } | Fase::Feito => pad.buttons &= !button,
            Fase::Toque { quais, .. } => pad.buttons |= quais,
            Fase::Solto | Fase::DoJogo => {}
        }
        fires
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::A;

    /// What the game gets of `buttons` at `now`, and whether the window is asked for.
    fn at(quem: &mut Quem, como: Como, buttons: u32, now: u64) -> (u32, bool) {
        let mut pad = PadState { buttons, ..PadState::REST };
        let fires = quem.made((como, 1000), buttons, &mut pad, now, false);
        (pad.buttons, fires)
    }

    #[test]
    fn a_short_press_still_reaches_the_game_and_a_long_one_asks_once() {
        let mut quem = Quem::default();
        assert_eq!(at(&mut quem, Como::Menu, MENU, 0), (0, false));
        assert_eq!(at(&mut quem, Como::Menu, 0, 200), (MENU, false));
        assert_eq!(at(&mut quem, Como::Menu, 0, 240), (MENU, false));
        assert_eq!(at(&mut quem, Como::Menu, 0, 200 + TAP_MS), (0, false));
        assert_eq!(at(&mut quem, Como::Menu, MENU, 1000), (0, false));
        assert_eq!(at(&mut quem, Como::Menu, MENU, 2000), (0, true));
        assert_eq!(at(&mut quem, Como::Menu, MENU, 4000), (0, false));
        assert_eq!(at(&mut quem, Como::Menu, 0, 4100), (0, false));
    }

    #[test]
    fn with_another_button_it_is_the_games() {
        let mut quem = Quem::default();
        assert_eq!(at(&mut quem, Como::View, VIEW, 0), (0, false));
        assert_eq!(at(&mut quem, Como::View, VIEW | A, 100), (VIEW | A, false));
        assert_eq!(at(&mut quem, Como::View, VIEW, 5000), (VIEW, false));
        assert_eq!(at(&mut quem, Como::View, 0, 5100), (0, false));
    }

    #[test]
    fn one_that_a_combination_took_is_no_short_press() {
        let mut quem = Quem::default();
        assert_eq!(at(&mut quem, Como::View, VIEW, 0), (0, false));
        let mut pad = PadState::REST;
        assert!(!quem.made((Como::View, 1000), VIEW | MENU, &mut pad, 200, false));
        assert_eq!((pad.buttons, at(&mut quem, Como::View, 0, 300)), (0, (0, false)));
    }

    #[test]
    fn a_shoulder_and_then_down_ask_and_down_and_then_a_shoulder_do_not() {
        let mut quem = Quem::default();
        assert_eq!(at(&mut quem, Como::Rb, RIGHT_SHOULDER, 0), (RIGHT_SHOULDER, false));
        assert_eq!(at(&mut quem, Como::Rb, RIGHT_SHOULDER | DOWN, 10), (0, true));
        assert_eq!(at(&mut quem, Como::Rb, RIGHT_SHOULDER | DOWN, 20), (0, false));
        assert_eq!(at(&mut quem, Como::Rb, 0, 30), (0, false));
        assert_eq!(at(&mut quem, Como::Rb, DOWN, 40), (DOWN, false));
        assert_eq!(at(&mut quem, Como::Rb, DOWN | RIGHT_SHOULDER, 50), (DOWN | RIGHT_SHOULDER, false));
        assert_eq!(at(&mut quem, Como::Lb, RIGHT_SHOULDER | DOWN, 60), (RIGHT_SHOULDER | DOWN, false));
    }

    #[test]
    fn nothing_is_kept_back_without_it_or_from_another_panel() {
        let mut quem = Quem::default();
        assert_eq!(at(&mut quem, Como::Nada, MENU | VIEW, 0), (MENU | VIEW, false));
        let mut pad = PadState { buttons: MENU, ..PadState::REST };
        assert!(!quem.made((Como::Menu, 0), MENU, &mut pad, 0, true) && pad.buttons == MENU);
    }
}
