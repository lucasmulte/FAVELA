//! The people's and the vehicles' mods of the FAVELA's F10 that the trainer around this one does not have: becoming a person or an animal and
//! coming back, making one, the character's size, a faster run; a vehicle of any model added or swapped for the player's, its jump, its
//! gravity, its top speed, the last one used, everything made taken away; one star less, the most stars, the enemies' damage.
//!
//! Copied from the FAVELA's other engine (`larp-hle`: `mods_engine.rs`, `mods_script.rs`, `mods_lista.rs`, `mods_peds.rs`, `mods_vehicles.rs`,
//! GPL-3.0-or-later; whose work each came from is in `CREDITS.md`). The menu asks ([`menu`]), a turn after the title's script update does it
//! ([`turno`]). Every mod begins off at every start, works in the story and online alike, and is put back when it goes off. Each place of the
//! title is compared before it is used. `LARP_MODS=0`: none of it.

mod efeitos;
mod executor;
mod fabrica;
mod gerar;
mod lista;
mod menu;
mod pessoas;
mod sitios;
mod veiculos;
mod virar;

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use sitios::Coisa;

#[cfg(not(test))]
pub(crate) use menu::registra;
pub(crate) use menu::{QUANTOS, atalho, dito, e_mod, indice, nome};

/// What the menu asks for; done at the next turn.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pedido {
    Vira(u64),
    Volta,
    Gera(u64),
    Tamanho(usize),
    Troca(u64),
    Adiciona(u64),
    Pula,
    Gravidade(bool),
    Potencia(usize),
    Ultimo,
    Apaga,
    Corrida(bool),
    MenosUma,
    Teto(i32),
    Dano(usize),
    /// Everything back as the title has it.
    Tudo,
}

static PEDIDOS: Mutex<Vec<Pedido>> = Mutex::new(Vec::new());
static HA_PEDIDOS: AtomicBool = AtomicBool::new(false);
static PRONTO: AtomicBool = AtomicBool::new(false);

/// What is on: what the menu shows and every turn holds.
static CORRIDA: AtomicBool = AtomicBool::new(false);
static SEM_GRAVIDADE: AtomicBool = AtomicBool::new(false);
static TAMANHO: AtomicUsize = AtomicUsize::new(0);
/// The most stars; negative: the title's own.
static TETO: AtomicI32 = AtomicI32::new(-1);
static DANO: AtomicUsize = AtomicUsize::new(0);

/// What became of the last thing asked for (a key of the texts), and when.
static DITO: Mutex<Option<(&'static str, Instant)>> = Mutex::new(None);

fn diz(chave: &'static str) {
    tracing::info!("mods: {chave}");
    *DITO.lock().unwrap_or_else(PoisonError::into_inner) = Some((chave, Instant::now()));
}

fn agora_ms() -> u64 {
    static COMECO: OnceLock<Instant> = OnceLock::new();
    // (Never 0, which stands for "never".)
    COMECO.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// What the turns keep between them.
#[derive(Default)]
struct Turno {
    obra: Option<fabrica::Obra>,
    ultima_obra: u64,
    flutuam: efeitos::Tocados,
    mais_rapidos: efeitos::Tocados,
    corredor: Option<Coisa>,
    teto: efeitos::Teto,
    /// Whose size is held.
    medido: Option<Coisa>,
    segundo: u64,
    seguido: u64,
}

static TURNO: Mutex<Option<Turno>> = Mutex::new(None);

/// The title's thread-local block of the calling thread; 0 without one.
fn tls_block() -> usize {
    let Some(index) = larp_loader::title_tls_index() else { return 0 };
    let array: usize;
    // SAFETY: the thread's TLS array pointer, a plain load.
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    sitios::peek::<8>(array + index as usize * 8).unwrap_or(0) as usize
}

/// The mods can be asked for from now on, once the script update is hooked (`crate::scripthook`).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(crate) unsafe fn install(base: usize) {
    if std::env::var("LARP_MODS").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no")) {
        tracing::info!("mods: people and vehicles: none (LARP_MODS=0)");
        return;
    }
    if !crate::scripthook::hooked() {
        tracing::info!("mods: people and vehicles: none (the script update is not hooked)");
        return;
    }
    // SAFETY: the caller's promise.
    unsafe { executor::install(base, tls_block) };
    PRONTO.store(true, Ordering::Release);
    crate::scripthook::each_update(turno);
}

fn pronto() -> bool {
    PRONTO.load(Ordering::Acquire) && !crate::trainer::locked()
}

fn pede(pedido: Pedido) {
    PEDIDOS.lock().unwrap_or_else(PoisonError::into_inner).push(pedido);
    HA_PEDIDOS.store(true, Ordering::Release);
}

/// "Turn every mod off": these too. (What was made stays; the player is itself again.)
pub(crate) fn desliga_tudo() {
    CORRIDA.store(false, Ordering::Relaxed);
    SEM_GRAVIDADE.store(false, Ordering::Relaxed);
    TAMANHO.store(0, Ordering::Relaxed);
    TETO.store(-1, Ordering::Relaxed);
    DANO.store(0, Ordering::Relaxed);
    // (Asked even with no switch on: a car's top speed is none, only the turns know of it.)
    if PRONTO.load(Ordering::Acquire) {
        pede(Pedido::Tudo);
    }
}

/// The player's wanted level at `to` stars, for the trainer's row; `Err`: this copy does not have what it takes.
///
/// # Safety
/// On the title's script thread, after its update.
pub(crate) unsafe fn estrelas_exatas(to: i32) -> Result<(), &'static str> {
    let base = crate::scripthook::base();
    if base == 0 {
        return Err("mods.result.not_matched");
    }
    // SAFETY: as the caller says.
    unsafe { efeitos::estrelas_exatas(base, to) }
}

/// The most stars the player chose; none: as many as the title gives.
pub(crate) fn teto_escolhido() -> Option<i32> {
    Some(TETO.load(Ordering::Relaxed)).filter(|cap| *cap >= 0)
}

/// The last vehicle the player used, for the trainer's repair on foot.
///
/// # Safety
/// On the title's script thread, after its update.
pub(crate) unsafe fn ultimo_veiculo() -> Option<[u64; 2]> {
    // SAFETY: as the caller says.
    unsafe { efeitos::ultimo_veiculo() }
}

/// Whether something is held.
fn segura() -> bool {
    CORRIDA.load(Ordering::Relaxed)
        || SEM_GRAVIDADE.load(Ordering::Relaxed)
        || TAMANHO.load(Ordering::Relaxed) != 0
        || TETO.load(Ordering::Relaxed) >= 0
        || DANO.load(Ordering::Relaxed) != 0
}

/// A vehicle the trainer's own "spawn" put the player in: "delete what I made" takes it too.
pub(crate) fn anota_carro_do_jogador() {
    if PRONTO.load(Ordering::Acquire)
        && let Some(c) = sitios::carro(crate::scripthook::base())
    {
        fabrica::anota_veiculo(c);
    }
}

/// After every script update of the title's, on its thread: what was asked for is done and what is on is held.
fn turno() {
    static OBRA: AtomicBool = AtomicBool::new(false);
    let trabalho = HA_PEDIDOS.load(Ordering::Acquire) || segura() || virar::virou() || OBRA.load(Ordering::Relaxed) || lista::pending() || executor::overdue();
    if !trabalho {
        return;
    }
    // (Another of the title's workers has the turn: the next update is soon.)
    let mut guarda = match TURNO.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    let (base, agora) = (crate::scripthook::base(), agora_ms());
    if base == 0 {
        return;
    }
    let t = guarda.get_or_insert_default();
    executor::look_after();
    let quem = sitios::jogador(base);
    if quem.is_some() {
        // SAFETY: on the title's script thread; the function takes a model's hash.
        lista::look(lista::AT_ONCE, |key| unsafe { sitios::chama("IS_MODEL_VALID", &[key]) }.ok().map(|r| r[0] as u8 != 0));
    }
    if HA_PEDIDOS.swap(false, Ordering::AcqRel) {
        let pedidos = std::mem::take(&mut *PEDIDOS.lock().unwrap_or_else(PoisonError::into_inner));
        for pedido in pedidos {
            // SAFETY: on the title's script thread, after its update.
            if let Some(dito) = unsafe { faz(base, t, pedido, agora) } {
                diz(dito);
            }
        }
    }
    // SAFETY: as above.
    unsafe {
        if let Some(fim) = fabrica::anda(base, &mut t.obra, agora) {
            t.ultima_obra = agora;
            diz(fim.unwrap_or_else(|why| why));
        }
        OBRA.store(t.obra.is_some(), Ordering::Relaxed);
        segura_o_tamanho(t, quem);
        virar::cuida(base, agora, &mut t.seguido);
        if agora >= t.segundo + 1000 {
            t.segundo = agora;
            if CORRIDA.load(Ordering::Relaxed) {
                let _ = efeitos::corre(base, true, &mut t.corredor);
            }
            if SEM_GRAVIDADE.load(Ordering::Relaxed) {
                let _ = efeitos::flutua(base, &mut t.flutuam);
            }
            if let cap @ 0.. = TETO.load(Ordering::Relaxed) {
                let _ = efeitos::teto(base, cap, nunca_procurado(), &mut t.teto);
            }
            if let d @ 1.. = DANO.load(Ordering::Relaxed) {
                let _ = efeitos::dano(efeitos::DAMAGE[d]);
            }
        }
    }
}

fn nunca_procurado() -> bool {
    crate::trainer::action_index("never_wanted").is_some_and(crate::trainer::is_on)
}

/// The size held on the player, whoever it is now (the title writes its axes again as it moves); the last one at its own once it goes off.
///
/// # Safety
/// On the title's script thread.
unsafe fn segura_o_tamanho(t: &mut Turno, quem: Option<Coisa>) {
    let size = efeitos::SIZES[TAMANHO.load(Ordering::Relaxed).min(efeitos::SIZES.len() - 1)];
    if size == 1.0 && t.medido.is_none() {
        return;
    }
    let Some(quem) = quem else { return };
    if t.medido != Some(quem) {
        if let Some(outro) = t.medido.filter(Coisa::ainda) {
            // SAFETY: as the caller says; a live person.
            unsafe { efeitos::tamanho(outro.onde, 1.0) };
            // (Its bone goes back with the others', once the size goes off.)
            efeitos::osso(size);
        }
    }
    // SAFETY: as above.
    unsafe { efeitos::tamanho(quem.onde, size) };
    t.medido = (size != 1.0).then_some(quem);
}

/// What was asked for: what to say of it (`None`: it goes on, and says so itself at its end).
///
/// # Safety
/// On the title's script thread, after its update.
unsafe fn faz(base: usize, t: &mut Turno, pedido: Pedido, agora: u64) -> Option<&'static str> {
    const FEITO: &str = "mods.result.done";
    let dito = |r: Result<(), &'static str>| Some(r.err().unwrap_or(FEITO));
    // SAFETY: as the caller says.
    unsafe {
        match pedido {
            Pedido::Vira(model) => virar::vira(base, model).err(),
            Pedido::Volta => virar::volta(base, false).err(),
            Pedido::Gera(model) => gerar::gera(base, model).err(),
            Pedido::Troca(model) => fabrica::comeca(base, model, true, &mut t.obra, t.ultima_obra, agora).err(),
            Pedido::Adiciona(model) => fabrica::comeca(base, model, false, &mut t.obra, t.ultima_obra, agora).err(),
            Pedido::Tamanho(n) => {
                efeitos::osso(efeitos::SIZES[n]);
                dito(sitios::jogador(base).map(drop).ok_or("mods.result.no_player"))
            }
            Pedido::Pula => dito(efeitos::pula(base)),
            // (On foot it waits for a vehicle: every second it looks again.)
            Pedido::Gravidade(true) => dito(efeitos::flutua(base, &mut t.flutuam)),
            Pedido::Gravidade(false) => {
                efeitos::devolve("SET_VEHICLE_GRAVITY", 1, &mut t.flutuam);
                Some(FEITO)
            }
            Pedido::Potencia(n) => dito(efeitos::acelera(base, efeitos::POWERS[n], &mut t.mais_rapidos)),
            Pedido::Ultimo => dito(efeitos::entra_no_ultimo()),
            Pedido::Apaga => {
                let quantos = gerar::apaga() + fabrica::apaga(base);
                Some(if quantos > 0 { "mods.result.deleted" } else { "mods.result.nothing" })
            }
            Pedido::Corrida(on) => dito(efeitos::corre(base, on, &mut t.corredor)),
            Pedido::MenosUma => dito(efeitos::uma_a_menos(base)),
            Pedido::Teto(cap) => dito(efeitos::teto(base, cap, nunca_procurado(), &mut t.teto)),
            Pedido::Dano(n) => {
                DANO_MUDADO.store(n != 0, Ordering::Relaxed);
                dito(efeitos::dano(efeitos::DAMAGE[n]))
            }
            Pedido::Tudo => {
                if t.corredor.is_some() {
                    let _ = efeitos::corre(base, false, &mut t.corredor);
                }
                efeitos::devolve("SET_VEHICLE_GRAVITY", 1, &mut t.flutuam);
                efeitos::devolve("MODIFY_VEHICLE_TOP_SPEED", sitios::f(0.0), &mut t.mais_rapidos);
                let _ = efeitos::teto(base, -1, nunca_procurado(), &mut t.teto);
                if DANO_MUDADO.swap(false, Ordering::Relaxed) {
                    let _ = efeitos::dano(1.0);
                }
                efeitos::osso(1.0);
                if virar::virou() { virar::volta(base, false).err() } else { None }
            }
        }
    }
}

/// The enemies' damage was other than the title's.
static DANO_MUDADO: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
mod testes;
#[cfg(test)]
pub(crate) use menu::testes::para_o_menu;

/// What the menu asked for since the last time (a test's; the other tests turn everything off now and then).
#[cfg(test)]
pub(crate) fn pedidos_do_teste() -> Vec<String> {
    HA_PEDIDOS.store(false, Ordering::Relaxed);
    std::mem::take(&mut *PEDIDOS.lock().unwrap_or_else(PoisonError::into_inner))
        .iter()
        .filter(|p| **p != Pedido::Tudo)
        .map(|p| format!("{p:?}"))
        .collect()
}
