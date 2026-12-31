//! Becoming someone else, and coming back.
//!
//! The FAVELA's other engine asked it of `SET_PLAYER_MODEL`, which only queues a request nothing in build 1.0.2.1 reads. Here a person of the
//! model is made as the title's scripts make one ([`super::gerar`]) and the title's own change of player (`CHANGE_PLAYER_TO_PED`, the one its
//! story uses) hands the player over to it. The player's own person is never deleted: it waits hidden, still and unhurt, and gets the player
//! back. The method is that of VilocityMod (`player_ped.rs`) and of PengVIn's villain-wear (`model_swap.rs`), both GPL-3.0-or-later.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use super::executor::{self, Tick};
use super::gerar::{Fazendo, tira};
use super::sitios::*;

/// The new person comes beside the player, and the own one comes back beside the other.
const SIDE: f32 = 1.5;
/// Between putting a person somewhere and handing the player over to it: never on one frame.
const SETTLE_MS: u64 = 300;
const CONTROL_MS: u64 = 1500;
/// The own person is kept near the player (under the ground), so that the title keeps it.
const FOLLOW_MS: u64 = 1000;
const FOLLOW_FROM: f32 = 60.0;
const UNDER: f32 = 25.0;
/// The story's characters, for when the own person was lost.
const STORY: [u32; 2] = [0x072B_3FF4, 0xD058_819F];
const NEEDS: &[&str] = &[
    "PLAYER_PED_ID",
    "GET_PLAYER_INDEX",
    "CHANGE_PLAYER_TO_PED",
    "SET_ENTITY_VISIBLE",
    "FREEZE_ENTITY_POSITION",
    "SET_ENTITY_COLLISION",
    "SET_ENTITY_INVINCIBLE",
    "SET_ENTITY_COORDS",
    "DOES_ENTITY_EXIST",
    "DELETE_PED",
    "IS_PLAYER_SWITCH_IN_PROGRESS",
    "CHARACTER_IS_SWITCHING",
    "IS_SCREEN_FADED_OUT",
];

/// While the player is someone else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Outro {
    /// The player's own person, and which of the story's it is (0: not known).
    eu: [u64; 2],
    quem: u32,
    /// The person made for it.
    feito: [u64; 2],
}

static OUTRO: Mutex<Option<Outro>> = Mutex::new(None);
/// [`OUTRO`] has one, without the lock.
static VIROU: AtomicBool = AtomicBool::new(false);

fn outro() -> Option<Outro> {
    *OUTRO.lock().unwrap_or_else(PoisonError::into_inner)
}

fn poe(novo: Option<Outro>) {
    *OUTRO.lock().unwrap_or_else(PoisonError::into_inner) = novo;
    VIROU.store(novo.is_some(), Ordering::Release);
}

/// Whether the player is someone else now.
pub(super) fn virou() -> bool {
    VIROU.load(Ordering::Acquire)
}

/// Whether one of the two is under way.
pub(super) fn ocupado() -> bool {
    executor::waits("become") || executor::waits("become_original")
}

/// Why the player cannot be handed over now, if so.
///
/// # Safety
/// On the title's script thread.
unsafe fn impede(base: usize) -> Option<&'static str> {
    // SAFETY: as the caller says; they take nothing.
    unsafe {
        if crate::trainer::cutscene_plays() || ["IS_PLAYER_SWITCH_IN_PROGRESS", "CHARACTER_IS_SWITCHING", "IS_SCREEN_FADED_OUT"].iter().any(|n| sim(n, &[])) {
            return Some("mods.result.not_now");
        }
    }
    (!a_pe(base)).then_some("mods.result.on_foot")
}

/// The player handed over to `ped` (`fresh`: one made for it).
///
/// # Safety
/// On the title's script thread; `ped` is a live person.
unsafe fn passa(ped: [u64; 2], fresh: bool) -> Result<(), &'static str> {
    // SAFETY: as the caller says: the player's number, the person, three yes or no.
    unsafe { chama("CHANGE_PLAYER_TO_PED", &[numero()?, ped[0], ped[1], u64::from(fresh), 0, 0]) }.map(drop)
}

/// The own person put away (hidden, still, unhurt, in nobody's way), or brought back.
///
/// # Safety
/// On the title's script thread.
unsafe fn guarda(ped: [u64; 2], guardado: bool) {
    let (sim, nao) = (u64::from(guardado), u64::from(!guardado));
    // SAFETY: as the caller says; each takes the person and yes or no.
    unsafe {
        let _ = chama_em("SET_ENTITY_VISIBLE", ped, &[nao]);
        let _ = chama_em("SET_ENTITY_COLLISION", ped, &[nao, nao, 0]);
        let _ = chama_em("FREEZE_ENTITY_POSITION", ped, &[sim]);
        let _ = chama_em("SET_ENTITY_INVINCIBLE", ped, &[sim]);
    }
}

/// # Safety
/// On the title's script thread.
unsafe fn leva(ped: [u64; 2], onde: [f32; 3]) {
    let p = vector_cells(onde);
    // SAFETY: as the caller says; as the trainer puts an entity somewhere.
    let _ = unsafe { chama_em("SET_ENTITY_COORDS", ped, &[p[0], p[1], 0, 1, 1, 0, f(-1.0)]) };
}

/// A character of the story's person, if it is in the world.
///
/// # Safety
/// On the title's script thread.
unsafe fn da_historia(quem: u32) -> Option<[u64; 2]> {
    // SAFETY: as the caller says; the first gives the index (two cells) the second takes.
    unsafe {
        let e = chama("QUERY_PERSCHAR_INDEX_FROM_HASH", &[u64::from(quem)]).ok().filter(|r| r[0] != 0)?;
        let p = chama("GET_PERSCHAR_PED_INDEX", &[e[0], e[1]]).ok()?;
        (p[0] != 0 && sim("DOES_ENTITY_EXIST", &[p[0], p[1]])).then_some([p[0], p[1]])
    }
}

/// Beside `onde`, on the right of a way facing `(fx, fy)`.
fn ao_lado([x, y, z]: [f32; 3], (fx, fy): (f32, f32)) -> [f32; 3] {
    [x + fy * SIDE, y - fx * SIDE, z]
}

enum Passo {
    Faz(Box<Fazendo>),
    Espera { novo: [u64; 2], ate: u64 },
    Confere { novo: [u64; 2], ate: u64 },
}

/// The player becomes a person or an animal of `model`.
pub(super) fn vira(base: usize, model: u64) -> Result<(), &'static str> {
    if ocupado() {
        return Err("mods.result.busy");
    }
    if !tem(NEEDS) {
        return Err("mods.result.not_matched");
    }
    // SAFETY: called in a turn, on the script thread.
    if let Some(why) = unsafe { impede(base) } {
        return Err(why);
    }
    let quem = jogador(base).ok_or("mods.result.no_player")?;
    let (onde, para) = lugar(quem.onde).zip(frente(quem.onde)).ok_or("mods.result.no_player")?;
    let mut passo = Passo::Faz(Box::new(Fazendo::novo(model, ao_lado(onde, para), heading_of(para.0, para.1))));
    executor::post(
        "become",
        Box::new(move |t| {
            // SAFETY: a job of the executor, on its thread.
            match unsafe { vira_um_passo(t, &mut passo) } {
                Ok(false) => false,
                Ok(true) => {
                    super::diz("mods.result.became");
                    true
                }
                Err((why, novo)) => {
                    if let Some(novo) = novo {
                        // SAFETY: as above; the person made for nothing, that the player never was.
                        unsafe { tira(novo) };
                    }
                    super::diz(why);
                    true
                }
            }
        }),
    )
    .map_err(|_| "mods.result.not_matched")
}

type Falhou = (&'static str, Option<[u64; 2]>);

/// # Safety
/// From a job of the executor, on its thread.
unsafe fn vira_um_passo(t: &Tick, passo: &mut Passo) -> Result<bool, Falhou> {
    // SAFETY: as the caller says.
    unsafe {
        match passo {
            Passo::Faz(fazendo) => {
                let Some(fim) = fazendo.turno(t) else { return Ok(false) };
                let novo = fim.map_err(|why| (why, None))?;
                let _ = chama_em("SET_ENTITY_VISIBLE", novo, &[1]);
                let _ = chama_em("SET_ENTITY_AS_MISSION_ENTITY", novo, &[1, 1]);
                *passo = Passo::Espera { novo, ate: t.now + SETTLE_MS };
                Ok(false)
            }
            Passo::Espera { ate, .. } if t.now < *ate => Ok(false),
            Passo::Espera { novo, .. } => {
                let novo = *novo;
                if !sim("DOES_ENTITY_EXIST", &novo) {
                    return Err(("mods.result.refused", None));
                }
                if let Some(why) = impede(t.base) {
                    return Err((why, Some(novo)));
                }
                let agora = eu().map_err(|why| (why, Some(novo)))?;
                let antes = outro().filter(|o| o.feito == agora);
                let dono = match antes {
                    Some(o) => (o.eu, o.quem),
                    None => (agora, STORY.into_iter().find(|q| da_historia(*q) == Some(agora)).unwrap_or(0)),
                };
                passa(novo, true).map_err(|why| (why, Some(novo)))?;
                // (Noted before it is looked at: whatever comes now, the way back is known.)
                poe(Some(Outro { eu: dono.0, quem: dono.1, feito: novo }));
                *passo = Passo::Confere { novo, ate: t.now + CONTROL_MS };
                VELHO.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&antes.map(|o| o.feito));
                Ok(false)
            }
            Passo::Confere { novo, ate } => {
                let (novo, ate) = (*novo, *ate);
                let agora = eu().ok();
                if agora == Some(novo) {
                    if let Some(o) = outro() {
                        guarda(o.eu, true);
                    }
                    // (The one the player was before this: made too, not needed any more.)
                    if let Some(velho) = VELHO.lock().unwrap_or_else(PoisonError::into_inner).take() {
                        tira(velho);
                    }
                    tracing::info!("mods: become: the player is the person made for it now");
                    return Ok(true);
                }
                if t.now < ate {
                    return Ok(false);
                }
                let velho = VELHO.lock().unwrap_or_else(PoisonError::into_inner).take();
                poe(outro().and_then(|o| velho.map(|feito| Outro { feito, ..o })));
                Err(("mods.result.refused", Some(novo)))
            }
        }
    }
}

/// The person the player was when it became another one still.
static VELHO: Mutex<Option<[u64; 2]>> = Mutex::new(None);

/// The player is itself again. `forcado`: also from a vehicle's seat (the person made is dead).
pub(super) fn volta(base: usize, forcado: bool) -> Result<(), &'static str> {
    if !virou() {
        return Err("mods.result.already_you");
    }
    if ocupado() {
        return Err("mods.result.busy");
    }
    // SAFETY: called in a turn, on the script thread.
    if let Some(why) = unsafe { impede(base) }.filter(|_| !forcado) {
        return Err(why);
    }
    let mut pronto: Option<([u64; 2], u64, bool)> = None;
    executor::post(
        "become_original",
        Box::new(move |t| {
            // SAFETY: a job of the executor, on its thread.
            match unsafe { volta_um_passo(t, &mut pronto) } {
                Ok(None) => false,
                Ok(Some(dito)) | Err(dito) => {
                    super::diz(dito);
                    true
                }
            }
        }),
    )
    .map_err(|_| "mods.result.not_matched")
}

/// # Safety
/// From a job of the executor, on its thread.
unsafe fn volta_um_passo(t: &Tick, pronto: &mut Option<([u64; 2], u64, bool)>) -> Result<Option<&'static str>, &'static str> {
    let Some(o) = outro() else { return Ok(Some("mods.result.already_you")) };
    // SAFETY: as the caller says.
    unsafe {
        let Some((dono, quando, passou)) = *pronto else {
            // The own person; if the title took it away, the story's.
            let dono = if sim("DOES_ENTITY_EXIST", &o.eu) { Some(o.eu) } else { da_historia(o.quem) }.ok_or("mods.result.lost")?;
            let q = jogador(t.base).ok_or("mods.result.no_player")?;
            let (onde, para) = lugar(q.onde).zip(frente(q.onde)).ok_or("mods.result.no_player")?;
            leva(dono, ao_lado(onde, para));
            guarda(dono, false);
            *pronto = Some((dono, t.now + SETTLE_MS, false));
            return Ok(None);
        };
        if !passou {
            if t.now < quando {
                return Ok(None);
            }
            passa(dono, false)?;
            *pronto = Some((dono, t.now + CONTROL_MS, true));
            return Ok(None);
        }
        if eu().ok() == Some(dono) {
            tira(o.feito);
            poe(None);
            tracing::info!("mods: become: the player is itself again");
            return Ok(Some("mods.result.itself"));
        }
        if t.now < quando {
            return Ok(None);
        }
        guarda(dono, true);
        Err("mods.result.refused")
    }
}

/// What happens by itself while the player is someone else: the own person follows; the player goes back to it when the other dies or a
/// cutscene begins; and where the title changed the player on its own account, what was put away comes out.
///
/// # Safety
/// In a turn, on the script thread.
pub(super) unsafe fn cuida(base: usize, agora: u64, ultima: &mut u64) {
    let Some(o) = outro() else { return };
    if agora.saturating_sub(*ultima) < FOLLOW_MS || ocupado() {
        return;
    }
    *ultima = agora;
    // SAFETY: as the caller says.
    unsafe {
        let Ok(quem) = eu() else { return };
        if quem != o.feito {
            guarda(o.eu, false);
            tira(o.feito);
            poe(None);
            tracing::info!("mods: become: the title changed the player itself: over");
            super::diz("mods.result.itself");
            return;
        }
        let morto = chama_em("IS_PED_DEAD_OR_DYING", o.feito, &[1]).is_ok_and(|r| r[0] as u8 != 0);
        if morto || crate::trainer::cutscene_plays() {
            if let Err(why) = volta(base, true) {
                super::diz(why);
            }
            return;
        }
        // (By a cell's worth: the title forgets what is far from the player.)
        static LEVADO: Mutex<Option<[f32; 3]>> = Mutex::new(None);
        if let Some(onde) = jogador(base).and_then(|q| lugar(q.onde)) {
            let mut levado = LEVADO.lock().unwrap_or_else(PoisonError::into_inner);
            if levado.is_none_or(|l| (l[0] - onde[0]).hypot(l[1] - onde[1]) > FOLLOW_FROM) {
                *levado = Some(onde);
                leva(o.eu, [onde[0], onde[1], onde[2] - UNDER]);
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn beside_is_on_the_right() {
        assert_eq!(ao_lado([10.0, 20.0, 3.0], (0.0, 1.0)), [11.5, 20.0, 3.0]);
        assert_eq!(ao_lado([10.0, 20.0, 3.0], (1.0, 0.0)), [10.0, 18.5, 3.0]);
    }

    #[test]
    fn nobody_comes_back_who_never_left() {
        assert!(!virou() && !ocupado());
        assert_eq!(volta(0, false), Err("mods.result.already_you"));
    }
}
