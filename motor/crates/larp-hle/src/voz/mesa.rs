//! Our voice in the title's mix: in front of the output step of a speech
//! group (256 samples at 48 kHz), the group is turned down and our voice
//! added to it, so it follows what the title does after that step. The group
//! is already mixed: every voice in it goes down together, and ours has
//! neither the line's place in the world nor its filter.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};

/// The speech groups: `Speech` and the sixteen of the calls.
pub const GRUPOS: usize = 17;
/// A frame louder than this has a voice in it.
const ALTO: f32 = 0.002;
/// A silence this long ends a run of sound; a voice starts within the first
/// [`COMECO_MS`] of one.
const SILENCIO_MS: u64 = 30;
pub const COMECO_MS: u64 = 60;
/// The ramp: 15 ms.
const PASSO: f32 = 1.0 / 720.0;
/// Our voice ends at most this many samples after its own end, if the line's
/// end is never seen.
const SOBRA: usize = 96_000;

/// When a speech group last sounded (ms plus one; 0 never).
static ALTO_EM: AtomicU64 = AtomicU64::new(0);
/// The last order started, and the order up to which all are to stop.
static COMECOU: AtomicU32 = AtomicU32::new(0);
static PARE: AtomicU32 = AtomicU32::new(0);
/// The voice waiting for its line's sound: put by the watcher, taken by the mixer.
static PROXIMA: Mutex<Option<Voz>> = Mutex::new(None);
/// The mixer's own; only its thread takes it.
static MESA: Mutex<Option<Mesa>> = Mutex::new(None);

pub struct Voz {
    ordem: u32,
    audio: Arc<[f32]>,
    em: usize,
    grupo: Option<usize>,
    parando: bool,
    /// The title's group and our voice, as gains now.
    deles: f32,
    nossa: f32,
    visto: u64,
}

impl Voz {
    pub fn nova(ordem: u32, audio: Arc<[f32]>) -> Self {
        Self { ordem, audio, em: 0, grupo: None, parando: false, deles: 1.0, nossa: 0.0, visto: 0 }
    }
}

pub struct Mesa {
    fundo: f32,
    ganho: f32,
    voz: Option<Voz>,
    /// Per group: when its run of sound began and when it last sounded.
    som: [Option<(u64, u64)>; GRUPOS],
}

fn rampa(de: f32, para: f32) -> f32 {
    if de < para { (de + PASSO).min(para) } else { (de - PASSO).max(para) }
}

impl Mesa {
    pub fn nova(fundo: f32, ganho: f32) -> Self {
        Self { fundo, ganho, voz: None, som: [None; GRUPOS] }
    }

    /// One frame of `grupo`; `pare`: the orders up to it end. Returns whether
    /// it sounded and the order that began in it.
    pub fn bloco(
        &mut self,
        grupo: usize,
        ms: u64,
        pare: u32,
        canais: &mut [&mut [f32]],
        proxima: impl FnOnce() -> Option<Voz>,
    ) -> (bool, Option<u32>) {
        let alto = canais.iter().any(|c| c.iter().any(|s| s.abs() > ALTO));
        if alto {
            self.som[grupo] = match self.som[grupo] {
                Some((desde, ultimo)) if ms.saturating_sub(ultimo) < SILENCIO_MS => Some((desde, ms)),
                _ => Some((ms, ms)),
            };
        }
        if let Some(v) = self.voz.as_mut() {
            v.parando |= v.ordem <= pare;
            // (A group that no longer runs has nothing left to ramp.)
            if v.parando && (v.grupo.is_none() || (v.grupo != Some(grupo) && ms.saturating_sub(v.visto) > 50)) {
                self.voz = None;
            }
        }
        if self.voz.is_none() {
            self.voz = proxima().filter(|v| v.ordem > pare);
        }
        let Some(v) = self.voz.as_mut() else {
            return (alto, None);
        };
        let mut comecou = None;
        if v.grupo.is_none() && alto && self.som[grupo].is_some_and(|(desde, _)| ms.saturating_sub(desde) <= COMECO_MS) {
            v.grupo = Some(grupo);
            v.nossa = self.ganho;
            comecou = Some(v.ordem);
        }
        if v.grupo != Some(grupo) {
            return (alto, comecou);
        }
        v.visto = ms;
        v.parando |= v.em >= v.audio.len() + SOBRA;
        let (deles, nossa) = if v.parando { (1.0, 0.0) } else { (self.fundo, self.ganho) };
        // (The first two channels are the front ones; in both, at the same loudness.)
        let parte = if canais.len() >= 2 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
        for i in 0..canais.first().map_or(0, |c| c.len()) {
            v.deles = rampa(v.deles, deles);
            v.nossa = rampa(v.nossa, nossa);
            let s = v.audio.get(v.em).copied().unwrap_or(0.0) * v.nossa * parte;
            v.em += 1;
            for (n, c) in canais.iter_mut().enumerate() {
                if let Some(x) = c.get_mut(i) {
                    *x = *x * v.deles + if n < 2 { s } else { 0.0 };
                }
            }
        }
        if v.parando && v.deles == 1.0 && v.nossa == 0.0 {
            self.voz = None;
        }
        (alto, comecou)
    }
}

pub fn comeca(fundo: f32, ganho: f32) {
    *MESA.lock().unwrap_or_else(|e| e.into_inner()) = Some(Mesa::nova(fundo, ganho));
}

/// On the title's mixer thread: waits for nothing.
pub fn bloco(grupo: usize, ms: u64, canais: &mut [&mut [f32]]) {
    let mut guarda = match MESA.try_lock() {
        Ok(g) => g,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    let Some(mesa) = guarda.as_mut() else {
        return;
    };
    let proxima = || PROXIMA.try_lock().ok().and_then(|mut p| p.take());
    let (alto, comecou) = mesa.bloco(grupo, ms, PARE.load(Ordering::Acquire), canais, proxima);
    if alto {
        ALTO_EM.store(ms + 1, Ordering::Relaxed);
    }
    if let Some(ordem) = comecou {
        COMECOU.store(ordem, Ordering::Release);
    }
}

/// When a speech group last sounded, before our voice was put in it.
pub fn alto_em() -> Option<u64> {
    ALTO_EM.load(Ordering::Relaxed).checked_sub(1)
}

/// What the watcher asks of the mixer (the tests give their own).
pub trait Pede {
    fn prepara(&self, ordem: u32, audio: Arc<[f32]>);
    fn para(&self, ordem: u32);
    fn comecou(&self) -> u32;
}

pub struct Real;

impl Pede for Real {
    fn prepara(&self, ordem: u32, audio: Arc<[f32]>) {
        // (What was there is dropped here, after the lock, not by the mixer.)
        let antiga = PROXIMA.lock().unwrap_or_else(|e| e.into_inner()).replace(Voz::nova(ordem, audio));
        drop(antiga);
    }

    fn para(&self, ordem: u32) {
        PARE.fetch_max(ordem, Ordering::AcqRel);
    }

    fn comecou(&self) -> u32 {
        COMECOU.load(Ordering::Acquire)
    }
}
