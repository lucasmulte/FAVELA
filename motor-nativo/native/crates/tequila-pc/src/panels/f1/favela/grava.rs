//! The player's own chord for the menu, recorded from the pad: the row is done, its button let go, and what is then held together is the chord
//! ([`Capture`], as FAVELA's own engine has it). Meanwhile no chord is made and no binding counts.
use super::super::*;
use super::acoes;
use crate::panels::f1::base::core::i18n;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;
use tequila_input::favela_chord::{self as combinacao, Capture, Heard};

/// The recording there is: since when, how it stands, and the seconds last shown.
static GRAVA: Mutex<Option<(Instant, Capture, u64)>> = Mutex::new(None);

fn grava() -> std::sync::MutexGuard<'static, Option<(Instant, Capture, u64)>> {
    GRAVA.lock().unwrap_or_else(PoisonError::into_inner)
}

fn faltam(segundos: u64) -> String {
    i18n::format("favela.record.listening", &[&segundos])
}

pub(super) fn comeca(s: &mut State) {
    let capture = Capture::new(0);
    let segundos = capture.left_s(0);
    *grava() = Some((Instant::now(), capture, segundos));
    bindings::finding(true);
    combinacao::set_recording(true);
    s.menu.note = Some(faltam(segundos));
}

/// It is over, if there was one (the menu closed).
pub(in crate::panels::f1) fn para() {
    if grava().take().is_some() {
        bindings::finding(false);
        combinacao::set_recording(false);
    }
}

/// A look at the pad while it records: none when it does not, else whether the menu is to be painted again.
pub(in crate::panels::f1) fn escuta(s: &mut State, keys: &[u8], now: Instant) -> Option<bool> {
    let ms = now.saturating_duration_since(grava().as_ref()?.0).as_millis() as u64;
    ouve(s, combinacao::from_raw(bindings::raw_held()), keys, ms)
}

/// [`escuta`] for the buttons held `ms` after it began.
pub(super) fn ouve(s: &mut State, botoes: u32, keys: &[u8], ms: u64) -> Option<bool> {
    let mut guarda = grava();
    let (_, capture, ditos) = guarda.as_mut()?;
    // (Esc, and the menu's own key.)
    let ouvido = if keys.iter().any(|k| matches!(k, 0x1B | 0x79)) { Heard::Cancelled } else { capture.step(botoes, ms) };
    match ouvido {
        Heard::Waiting => {
            let segundos = capture.left_s(ms);
            if segundos == *ditos {
                return Some(false);
            }
            *ditos = segundos;
            s.menu.note = Some(faltam(segundos));
        }
        // (It goes on from there: said until the next second.)
        Heard::Refused(_) => s.menu.note = Some(t("favela.record.refused").to_owned()),
        fim => {
            drop(guarda);
            para();
            s.menu.note = Some(match fim {
                Heard::Got(botoes) => acoes::poe_combinacao(s, botoes).unwrap_or_else(|| i18n::format("favela.record.done", &[&acoes::nome_da_combinacao(botoes)])),
                Heard::Late => t("favela.record.late").to_owned(),
                _ => t("favela.record.cancelled").to_owned(),
            });
        }
    }
    Some(true)
}
