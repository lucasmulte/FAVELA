//! A person or an animal made as the title's own scripts make one, on the script executor, and what was made, for "delete what I made".
//! From the FAVELA engine's `mods_engine.rs` (`start_spawn_ped`, GPL-3.0-or-later).

use std::sync::{Mutex, PoisonError};

use super::executor::{self, Making, Tick};
use super::fabrica::anota;
use super::sitios::*;

/// For a script that may own the person; for the title to make it; how often a refusal is asked again.
const OWNER_MS: u64 = 10_000;
const MAKE_MS: u64 = 15_000;
const TRIES: u32 = 20;
/// How far ahead of the player.
const AHEAD: f32 = 4.0;

/// The people made, by their references.
static FEITAS: Mutex<Vec<[u64; 2]>> = Mutex::new(Vec::new());

/// A person being made.
pub(super) struct Fazendo {
    model: u64,
    place: [f32; 3],
    heading: f32,
    making: Option<Making>,
    began: Option<u64>,
    tries: u32,
}

impl Fazendo {
    pub(super) fn novo(model: u64, place: [f32; 3], heading: f32) -> Self {
        Self { model, place, heading, making: None, began: None, tries: 0 }
    }

    /// A turn: `None` while the title is at it; then the person (still hidden, still the script's), or why there is none.
    ///
    /// # Safety
    /// From a job of the executor, on its thread.
    pub(super) unsafe fn turno(&mut self, t: &Tick) -> Option<Result<[u64; 2], &'static str>> {
        // SAFETY: as the caller says; each function takes these cells.
        unsafe {
            let Some(began) = self.began else {
                self.began = Some(t.now);
                if !sim("IS_MODEL_VALID", &[self.model]) {
                    return Some(Err("mods.result.no_model"));
                }
                let _ = chama("REQUEST_MODEL", &[self.model, 0]);
                return None;
            };
            let waited = t.now.saturating_sub(began);
            let Some(m) = &self.making else {
                return match executor::start_person(t, self.model, self.place, self.heading) {
                    Ok(Some(m)) => {
                        (self.making, self.began) = (Some(m), Some(t.now));
                        None
                    }
                    Ok(None) if waited < OWNER_MS => None,
                    Ok(None) => Some(Err("mods.result.script")),
                    Err(why) => {
                        tracing::warn!("mods: no person made: {why}");
                        Some(Err("mods.result.refused"))
                    }
                };
            };
            match m.made() {
                None if waited < MAKE_MS => None,
                None => {
                    // (A task still under way is never let go: that spoils the title's heap.)
                    if let Some(m) = self.making.take() {
                        m.keep();
                    }
                    Some(Err("mods.result.no_load"))
                }
                Some(made) => {
                    if let Some(m) = self.making.take() {
                        m.let_go(t);
                    }
                    if let Some(r) = made {
                        let _ = chama("SET_MODEL_AS_NO_LONGER_NEEDED", &[self.model]);
                        return Some(Ok(r));
                    }
                    self.tries += 1;
                    self.began = Some(t.now);
                    (self.tries >= TRIES).then_some(Err("mods.result.refused"))
                }
            }
        }
    }
}

/// A person or an animal of `model` in front of the player, facing it. It is the title's own from then on: it goes when the title wants.
pub(super) fn gera(base: usize, model: u64) -> Result<(), &'static str> {
    if executor::waits("spawn_ped") {
        return Err("mods.result.busy");
    }
    let quem = jogador(base).ok_or("mods.result.no_player")?;
    let [x, y, z] = lugar(quem.onde).ok_or("mods.result.no_player")?;
    let (fx, fy) = frente(quem.onde).ok_or("mods.result.no_player")?;
    let mut fazendo = Fazendo::novo(model, [x + fx * AHEAD, y + fy * AHEAD, z], heading_of(-fx, -fy));
    executor::post(
        "spawn_ped",
        Box::new(move |t| {
            // SAFETY: a job of the executor, on its thread.
            let Some(fim) = (unsafe { fazendo.turno(t) }) else { return false };
            super::diz(match fim {
                Ok(r) => {
                    anota(&mut FEITAS.lock().unwrap_or_else(PoisonError::into_inner), r);
                    // SAFETY: as above; the reference was made just now, and lives over the call that takes it by its address.
                    unsafe {
                        let _ = chama_em("SET_ENTITY_VISIBLE", r, &[1]);
                        let mut handle = r;
                        let _ = chama("SET_PED_AS_NO_LONGER_NEEDED", &[handle.as_mut_ptr() as u64]);
                    }
                    "mods.result.ped_made"
                }
                Err(why) => why,
            });
            true
        }),
    )
    .map_err(|why| {
        tracing::warn!("mods: spawn_ped: {why}");
        "mods.result.not_matched"
    })
}

/// Person `r` deleted, if there still is one.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn tira(r: [u64; 2]) -> bool {
    // SAFETY: as the caller says; the reference is one the title gave, and lives over the call that takes it by its address.
    unsafe {
        if !sim("DOES_ENTITY_EXIST", &r) {
            return false;
        }
        let mut handle = r;
        chama("DELETE_PED", &[handle.as_mut_ptr() as u64]).is_ok()
    }
}

/// The people made that are still there deleted: how many.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn apaga() -> usize {
    let todas = std::mem::take(&mut *FEITAS.lock().unwrap_or_else(PoisonError::into_inner));
    // SAFETY: as the caller says.
    todas.into_iter().filter(|r| unsafe { tira(*r) }).count()
}
