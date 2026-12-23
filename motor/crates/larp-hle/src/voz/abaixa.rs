//! The title's voices turned down while a subtitle is read aloud: in front of
//! the mixer's output step of each speech group, one gain with a ramp (15 ms
//! down, 300 ms back). No lock, no allocation; with nobody reading and the
//! gains back at one, a load and a comparison. The voice that reads is not in
//! this mix: another process of the launcher's plays it ([`super::leitor`]).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use super::mesa::GRUPOS;

const DESCE: f32 = 1.0 / 720.0;
const SOBE: f32 = 1.0 / 14_400.0;

/// The reading goes on until this moment at most (0: nobody reads). An end
/// that is never told of does not leave the title's voices down.
static ATE: AtomicU64 = AtomicU64::new(0);
/// What is left of the title's voices meanwhile, in percent.
static SOBRA: AtomicU32 = AtomicU32::new(40);
/// Each group's gain now, as bits; only the mixer's thread changes them.
static GANHOS: [AtomicU32; GRUPOS] = [const { AtomicU32::new(0x3f80_0000) }; GRUPOS];

pub fn sobra(por_cento: u32) {
    SOBRA.store(por_cento.min(100), Relaxed);
}

/// Somebody reads until `ate` (ms); 0: nobody any more.
pub fn lendo(ate: u64) {
    ATE.store(ate, Relaxed);
}

/// One frame of `grupo`, on the title's mixer thread.
pub fn bloco(grupo: usize, ms: u64, canais: &mut [&mut [f32]]) {
    let ate = ATE.load(Relaxed);
    let alvo = if ate != 0 && ms < ate { SOBRA.load(Relaxed) as f32 / 100.0 } else { 1.0 };
    let Some(guardado) = GANHOS.get(grupo) else { return };
    let ganho = f32::from_bits(guardado.load(Relaxed));
    if alvo == 1.0 && ganho == 1.0 {
        return;
    }
    guardado.store(aplica(ganho, alvo, canais).to_bits(), Relaxed);
}

/// `canais` with a gain that goes from `ganho` to `alvo`; the gain it ends with.
pub fn aplica(mut ganho: f32, alvo: f32, canais: &mut [&mut [f32]]) -> f32 {
    for i in 0..canais.first().map_or(0, |c| c.len()) {
        ganho = if ganho > alvo { (ganho - DESCE).max(alvo) } else { (ganho + SOBE).min(alvo) };
        for c in canais.iter_mut() {
            if let Some(x) = c.get_mut(i) {
                *x *= ganho;
            }
        }
    }
    ganho
}
