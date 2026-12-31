//! In front of the mixer's output step for each of its groups: those of speech pass through [`abaixa`] while the reader speaks. The pads' haptics
//! (`tequila-input`) wrap the same function first; this goes over them ([`super::gancho`]), so that a pad's speaker hears what the PC's do.
//!
//! The places and the group's layout are `tequila-input` `haptics.rs`'s and the FAVELA engine's, of build 1.0.2.1. With nobody reading this is one
//! byte read and the call passed on.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{abaixa, agora, gancho, leitor};

/// The step, and its first instructions (three pushes, `sub rsp, 0A0h` and `mov rsi, [rcx+7B0h]`).
const PASSO: usize = 0x4e5_9960;
pub(super) const PASSO_ENTRADA: [u8; 17] = [0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xA0, 0x00, 0x00, 0x00, 0x48, 0x8B, 0xB1, 0xB0, 0x07, 0x00, 0x00];
/// Where the pointer to the manager of the groups is; in it, how many there are and where.
const GERENTE: usize = 0xa92_4088;
const QUANTOS: usize = 0x14;
const GRUPOS: usize = 0x18;
const TAMANHO: usize = 0x820;
const MAIS_GRUPOS: usize = 4096;
/// In a group: its channels' samples, how many channels, and the hash of its name.
const CANAIS: usize = 0x670;
const QUANTOS_CANAIS: usize = 0x7d0;
const NOME: usize = 0x810;
const MAIS_CANAIS: usize = 16;
/// The samples of one step.
pub(super) const QUADRO: usize = 256;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

pub(super) const fn joaat(nome: &str) -> u32 {
    let b = nome.as_bytes();
    let (mut h, mut i) = (0u32, 0);
    while i < b.len() {
        h = h.wrapping_add(b[i].to_ascii_lowercase() as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// Which group of speech `hash` is: 0 is `Speech`, 1 to 16 the calls' `SpchDsp` groups.
pub(super) fn de_fala(hash: u32) -> Option<usize> {
    static NOMES: OnceLock<[u32; abaixa::GRUPOS]> = OnceLock::new();
    NOMES.get_or_init(|| std::array::from_fn(|n| if n == 0 { joaat("Speech") } else { joaat(&format!("SpchDsp_{}", n - 1)) })).iter().position(|&h| h == hash)
}

/// (Every register that may carry something goes on as it came.)
unsafe extern "system" fn passo(grupo: usize, b: usize, c: usize, d: usize) -> usize {
    let sonda = leitor::sonda();
    if abaixa::mexe() || sonda {
        // SAFETY: the mixer's own step, for a group of its own.
        unsafe { quadro(grupo, sonda) };
    }
    // SAFETY: the title's function as it was, or the hook that was in front of it, set before this could be reached.
    let original: unsafe extern "system" fn(usize, usize, usize, usize) -> usize = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    // SAFETY: as the title called it.
    unsafe { original(grupo, b, c, d) }
}

/// # Safety
/// The mixer's thread, in its output step for `grupo`.
unsafe fn quadro(grupo: usize, sonda: bool) {
    // SAFETY: globals of the image and the title's manager, alive while its mixer runs; `grupo` is one of its own before anything of it is read.
    let Some((hash, quantos, em)) = (unsafe { grupo_de(BASE.load(Ordering::Relaxed), grupo) }) else { return };
    let fala = de_fala(hash);
    // (The probe looks at every group: which one a cutscene's voices are in is not known.)
    if fala.is_none() && !sonda {
        return;
    }
    // (Channels that share their samples, or have none, are not two to write to: left alone.)
    if (0..quantos).any(|a| em[a].is_null() || (0..a).any(|b| (em[a] as usize).abs_diff(em[b] as usize) < QUADRO * size_of::<f32>())) {
        return;
    }
    // SAFETY: as many floats for each channel, apart from each other, which the title reads only after this.
    let mut canais: [&mut [f32]; MAIS_CANAIS] = std::array::from_fn(|c| if c < quantos { unsafe { std::slice::from_raw_parts_mut(em[c], QUADRO) } } else { &mut [][..] });
    let canais = &mut canais[..quantos];
    if sonda {
        leitor::sonda_grupo(hash, canais);
    }
    if let Some(fala) = fala {
        let ms = agora();
        abaixa::bloco(fala, ms, canais);
        abaixa::descansa(ms);
    }
}

/// The hash of a group's name, how many channels it has and where their samples are; none: it is no group of the manager's.
///
/// # Safety
/// As [`quadro`]; `base` is where the title is mapped.
unsafe fn grupo_de(base: usize, grupo: usize) -> Option<(u32, usize, [*mut f32; MAIS_CANAIS])> {
    // SAFETY: by contract.
    unsafe {
        let gerente = std::ptr::read_volatile((base + GERENTE) as *const usize);
        if gerente == 0 {
            return None;
        }
        let quantos = std::ptr::read_volatile((gerente + QUANTOS) as *const u32).min(MAIS_GRUPOS as u32) as usize;
        let grupos = std::ptr::read_volatile((gerente + GRUPOS) as *const usize);
        if grupos == 0 || grupo < grupos || !(grupo - grupos).is_multiple_of(TAMANHO) || (grupo - grupos) / TAMANHO >= quantos {
            return None;
        }
        let canais = std::ptr::read_volatile((grupo + QUANTOS_CANAIS) as *const u32) as usize;
        if canais == 0 || canais > MAIS_CANAIS {
            return None;
        }
        let em = std::array::from_fn(|c| if c < canais { std::ptr::read_volatile((grupo + CANAIS + c * 8) as *const *mut f32) } else { std::ptr::null_mut() });
        Some((std::ptr::read_volatile((grupo + NOME) as *const u32), canais, em))
    }
}

/// # Safety
/// `base` is the mapped title image of this build and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    BASE.store(base, Ordering::Relaxed);
    let meu: unsafe extern "system" fn(usize, usize, usize, usize) -> usize = passo;
    // SAFETY: by contract; the bytes are compared, and have no address in them.
    match unsafe { gancho(base + PASSO, &PASSO_ENTRADA, meu as usize, &ORIGINAL) } {
        Ok(()) => tracing::info!("leitor de legendas: as falas do jogo abaixam enquanto a voz le (subtitle_reader_duck)"),
        Err(e) => tracing::warn!("leitor de legendas: as falas do jogo nao abaixam, a voz le por cima: {e}"),
    }
}

#[cfg(test)]
pub(super) mod prova {
    //! For [`super::super::tests_encaixe`].
    use super::*;
    pub const IMAGEM: usize = GERENTE + 8;
    /// One group of a made-up manager, as the mixer has it.
    pub struct Mesa {
        imagem: Vec<u8>,
        _gerente: Box<[usize; 4]>,
        grupo: Vec<usize>,
        pub sons: [Vec<f32>; 2],
    }
    impl Mesa {
        pub fn nova(nome: &str) -> Mesa {
            let mut m = Mesa { imagem: vec![0; IMAGEM], _gerente: Box::new([0; 4]), grupo: vec![0; TAMANHO / 8], sons: [vec![1.0; QUADRO], vec![0.5; QUADRO]] };
            let g = m.grupo.as_mut_ptr() as usize;
            m.grupo[CANAIS / 8] = m.sons[0].as_mut_ptr() as usize;
            m.grupo[CANAIS / 8 + 1] = m.sons[1].as_mut_ptr() as usize;
            m.grupo[QUANTOS_CANAIS / 8] = 2;
            m.grupo[NOME / 8] = joaat(nome) as usize;
            m._gerente[QUANTOS / 8] = 1 << 32;
            m._gerente[GRUPOS / 8] = g;
            let gerente = m._gerente.as_ptr() as usize;
            m.imagem[GERENTE..].copy_from_slice(&gerente.to_le_bytes());
            m
        }
        pub fn passa(&mut self) {
            BASE.store(self.imagem.as_ptr() as usize, Ordering::Relaxed);
            // SAFETY: a manager and a group of ours, laid out as the title's.
            unsafe { quadro(self.grupo.as_ptr() as usize, false) };
        }
        /// Whether something beside the group is taken for one.
        pub fn estranho(&self) -> bool {
            let base = self.imagem.as_ptr() as usize;
            // SAFETY: as above; one that is none of its groups is not read.
            unsafe { grupo_de(base, self.grupo.as_ptr() as usize + TAMANHO).is_some() || grupo_de(base, self.grupo.as_ptr() as usize + 8).is_some() }
        }
    }
}
