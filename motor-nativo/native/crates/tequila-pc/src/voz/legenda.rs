//! FAVELA (22/12): the subtitle as it comes on the screen. The title has one
//! drawer of subtitles and two functions that give it a line: one with who
//! speaks, one without; its manager of spoken lines calls no other. Both are
//! wrapped here: the title's own goes first, then the text, its time and the
//! speaker are copied and sent to [`super::leitor`]'s thread. The end of a
//! line is read from the drawer's three places ([`na_tela`]), with no hook.
//!
//! The objective line and the help box are other objects of the title's, so
//! what is speech is told from them by where it came from, never by its
//! words: the objective is read from its object ([`objetivo`]), a help box as
//! it is posted (message type 7).
//!
//! Build 1.0.2.1. The places and the drawer's layout: VISE's notes and
//! signatures (letilav0, MIT; `CREDITS.md`), each read again in the title's
//! code here. **Not seen in a run yet**: that a cutscene's lines come this
//! way too (the screen has no other drawer), and the help box's text.
//! The first bytes of each function are compared before anything is written;
//! if one differs, none of them is wrapped and the log says so. One that a mod
//! or another part of ours wrapped before is wrapped over that ([`gancho`]).

use std::ffi::c_char;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use super::leitor::{self, Evento, Tipo};
use super::{TEXTO, agora, gancho, here, numero, numero32, vale};

const PREFERRED: usize = 0x1_4000_0000;

/// `add(drawer, ms, text) -> handle`, and the same with who speaks: `add(drawer,
/// ms, text, speaker, colour) -> handle`. The first ten bytes of each are whole
/// instructions (pushes, and a `sub rsp` of the first).
const SEM_QUEM: usize = 0x27f_76f0;
pub(super) const SEM_QUEM_ENTRADA: [u8; 16] = [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x4D, 0x89, 0xC6, 0x89, 0xD5, 0x48];
const COM_QUEM: usize = 0x27f_78e0;
pub(super) const COM_QUEM_ENTRADA: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0xB8, 0x30, 0x18, 0x00, 0x00, 0xE8];
/// `text(key, 1) -> UTF-8`: the title's text of a key, empty if it has none. Only called.
const TEXTO_DA_CHAVE: usize = 0x10f_bf80;
const TEXTO_DA_CHAVE_ENTRADA: [u8; 16] = [0x48, 0x83, 0xEC, 0x28, 0x41, 0x89, 0xD0, 0x89, 0xCA, 0x48, 0x8D, 0x4C, 0x24, 0x20, 0x48, 0xB8];
/// `post(manager, type, message)`: every message of the HUD. Eleven bytes are whole instructions.
const RECADO: usize = 0x1ca_1cd0;
pub(super) const RECADO_ENTRADA: [u8; 16] = [0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x4C, 0x89, 0xC6, 0x45, 0x8B, 0x40, 0x34, 0x89];
/// The help box's type, and where a message has its type and its text.
const RECADO_AJUDA: u32 = 7;
const RECADO_TIPO: usize = 0x48;
const RECADO_TEXTO: usize = 0x70;

/// The bytes moved from each entry.
pub(super) const MOVIDOS: usize = 10;
pub(super) const MOVIDOS_RECADO: usize = 11;

/// The drawer: where its pointer is, its three places and the handle in each.
const DESENHISTA: usize = 0xab8_3dc8;
const LUGARES: usize = 0x30;
const LUGAR: usize = 0x18;
const LUGAR_NUMERO: usize = 0xC;
/// The objective's object: where its pointer is, its words, and whether it shows.
const OBJETIVO: usize = 0x9e2_4de8;
const OBJETIVO_TEXTO: usize = 0x130;
const OBJETIVO_MOSTRA: usize = 0x535;

/// The speaker that stands for none.
const NINGUEM: u32 = 0x3adb_3357;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_SEM: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_COM: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_RECADO: AtomicUsize = AtomicUsize::new(0);
/// Speakers whose name was asked for already, each at its low bits.
static NOMEADOS: [AtomicU32; 256] = [const { AtomicU32::new(0) }; 256];

type SemQuem = unsafe extern "system" fn(usize, u32, *const u8) -> u32;
type ComQuem = unsafe extern "system" fn(usize, u32, *const u8, u32, u32) -> u32;
type Recado = unsafe extern "system" fn(usize, u32, usize, usize) -> usize;
type TextoDaChave = unsafe extern "system" fn(u32, u8) -> *const c_char;

/// The title's text at `em`, cut at [`TEXTO`]; `None`: no text, or one cut (not whole).
///
/// # Safety
/// `em` is null or a text of the title's ending in a zero.
pub(super) unsafe fn copia(em: *const u8) -> Option<Box<[u8]>> {
    if em.is_null() {
        return None;
    }
    // SAFETY: the caller's; read up to its zero.
    let n = (0..TEXTO).take_while(|&i| unsafe { *em.add(i) } != 0).count();
    // SAFETY: the bytes just read.
    (n > 0 && n < TEXTO).then(|| unsafe { std::slice::from_raw_parts(em, n) }.into())
}

unsafe extern "system" fn sem_quem(desenhista: usize, ms: u32, texto: *const u8) -> u32 {
    // SAFETY: the title's function as it was, set before the hook could be reached.
    let original: SemQuem = unsafe { std::mem::transmute(ORIGINAL_SEM.load(Ordering::Acquire)) };
    // (Copied first: the text is the caller's, and it is whole now.)
    // SAFETY: the title's text.
    let copiado = leitor::quer().then(|| unsafe { copia(texto) }).flatten();
    // SAFETY: as the title called it.
    let numero = unsafe { original(desenhista, ms, texto) };
    if let Some(texto) = copiado {
        leitor::manda(Evento::Legenda { tipo: Tipo::Fala, numero, dura: ms, quem: 0, nome: None, texto, ms: agora() });
    }
    numero
}

unsafe extern "system" fn com_quem(desenhista: usize, ms: u32, texto: *const u8, quem: u32, cor: u32) -> u32 {
    // SAFETY: as in `sem_quem`.
    let original: ComQuem = unsafe { std::mem::transmute(ORIGINAL_COM.load(Ordering::Acquire)) };
    // SAFETY: the title's text.
    let copiado = leitor::quer().then(|| unsafe { copia(texto) }).flatten();
    // SAFETY: as the title called it.
    let numero = unsafe { original(desenhista, ms, texto, quem, cor) };
    if let Some(texto) = copiado {
        let quem = if quem == NINGUEM { 0 } else { quem };
        leitor::manda(Evento::Legenda { tipo: Tipo::Fala, numero, dura: ms, quem, nome: nome_novo(quem), texto, ms: agora() });
    }
    numero
}

/// The speaker's name as the title writes it, the first time it is seen:
/// asked as the function just called asks it, on the same thread.
fn nome_novo(quem: u32) -> Option<Box<[u8]>> {
    let base = BASE.load(Ordering::Acquire);
    if quem == 0 || base == 0 || super::lugar(&NOMEADOS, quem).swap(quem, Ordering::Relaxed) == quem {
        return None;
    }
    // SAFETY: the function's bytes were compared before `BASE` was set.
    let texto: TextoDaChave = unsafe { std::mem::transmute(base + TEXTO_DA_CHAVE) };
    // SAFETY: its answer is null or a text ending in a zero.
    unsafe { copia(texto(quem, 1).cast()) }
}

/// (The fourth register and the whole of what it returns are passed on as they are.)
unsafe extern "system" fn recado(quem: usize, tipo: u32, mensagem: usize, resto: usize) -> usize {
    // (Before the title takes it: after its post the message is the title's to free.)
    if leitor::quer_ajuda()
        && numero32(mensagem + RECADO_TIPO) == Some(RECADO_AJUDA)
        && let Some(texto) = numero(mensagem + RECADO_TEXTO).and_then(texto_em)
    {
        leitor::manda(Evento::Legenda { tipo: Tipo::Ajuda, numero: 0, dura: 0, quem: 0, nome: None, texto, ms: agora() });
    }
    // SAFETY: as in `sem_quem`.
    let original: Recado = unsafe { std::mem::transmute(ORIGINAL_RECADO.load(Ordering::Acquire)) };
    // SAFETY: as the title called it.
    unsafe { original(quem, tipo, mensagem, resto) }
}

/// A text of the title's whose place is not vouched for: read a page at a
/// time, never past one that is not there.
pub(super) fn texto_em(em: usize) -> Option<Box<[u8]>> {
    let (mut lido, mut onde) = (Vec::new(), em);
    while em != 0 && lido.len() < TEXTO {
        let ate = (4096 - onde % 4096).min(TEXTO - lido.len()).min(256);
        let mut b = [0u8; 256];
        if !here(onde, &mut b[..ate]) {
            return None;
        }
        if let Some(fim) = b[..ate].iter().position(|&c| c == 0) {
            lido.extend_from_slice(&b[..fim]);
            return (!lido.is_empty()).then(|| lido.into());
        }
        lido.extend_from_slice(&b[..ate]);
        onde += ate;
    }
    None
}

/// The handles of the lines the drawer shows now; `None`: not known.
pub(super) fn na_tela() -> Option<[u32; 3]> {
    let base = Some(BASE.load(Ordering::Acquire)).filter(|&b| b != 0)?;
    let desenhista = numero(base + DESENHISTA).filter(|&d| d != 0)?;
    let mut b = [0u8; LUGAR * 3];
    here(desenhista + LUGARES, &mut b).then(|| {
        std::array::from_fn(|i| {
            let em = i * LUGAR + LUGAR_NUMERO;
            u32::from_le_bytes([b[em], b[em + 1], b[em + 2], b[em + 3]])
        })
    })
}

/// The objective's words while they show; `Some(None)`: none shows.
pub(super) fn objetivo() -> Option<Option<Box<[u8]>>> {
    let base = Some(BASE.load(Ordering::Acquire)).filter(|&b| b != 0)?;
    let objeto = numero(base + OBJETIVO).filter(|&o| o != 0)?;
    let mut mostra = [0u8; 1];
    if !here(objeto + OBJETIVO_MOSTRA, &mut mostra) {
        return None;
    }
    // (Another value than these two and the place is not the flag.)
    match mostra[0] {
        0 => Some(None),
        1 => Some(texto_em(objeto + OBJETIVO_TEXTO).filter(|t| t.len() < 0x200)),
        _ => None,
    }
}

/// Wraps the two functions (and the help box's, when it may be read), if the
/// reader or its probe was asked for. Whether they are in.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) -> bool {
    static FEITO: OnceLock<bool> = OnceLock::new();
    *FEITO.get_or_init(|| {
        if !leitor::no_inicio() {
            return false;
        }
        let lugares: [(&str, usize, &[u8; 16]); 4] = [
            ("legenda sem quem fala", SEM_QUEM, &SEM_QUEM_ENTRADA),
            ("legenda com quem fala", COM_QUEM, &COM_QUEM_ENTRADA),
            ("texto de uma chave", TEXTO_DA_CHAVE, &TEXTO_DA_CHAVE_ENTRADA),
            ("recado da tela", RECADO, &RECADO_ENTRADA),
        ];
        for (nome, rva, entrada) in lugares {
            let mut b = [0u8; 16];
            if !here(base + rva, &mut b) || !vale(&b, entrada) {
                tracing::warn!(
                    "leitor de legendas: {nome} em {:#x} nao e o desta versao do jogo: nada e lido",
                    PREFERRED + rva
                );
                leitor::recusa();
                return false;
            }
        }
        BASE.store(base, Ordering::Release);
        let ganchos: [(usize, &[u8], usize, &AtomicUsize); 3] = [
            (COM_QUEM, &COM_QUEM_ENTRADA[..MOVIDOS], com_quem as *const () as usize, &ORIGINAL_COM),
            (SEM_QUEM, &SEM_QUEM_ENTRADA[..MOVIDOS], sem_quem as *const () as usize, &ORIGINAL_SEM),
            (RECADO, &RECADO_ENTRADA[..MOVIDOS_RECADO], recado as *const () as usize, &ORIGINAL_RECADO),
        ];
        for (rva, movidos, meu, original) in ganchos {
            // SAFETY: the bytes were compared, they are whole instructions with no
            // address in them, and no title code runs yet.
            if let Err(e) = unsafe { gancho(base + rva, movidos, meu, original) } {
                // (Those already in only pass the call on: nothing is sent without the reader's thread.)
                tracing::warn!("leitor de legendas: gancho em {:#x} nao posto: {e}: nada e lido", PREFERRED + rva);
                leitor::recusa();
                return false;
            }
        }
        leitor::comeca();
        true
    })
}

#[cfg(test)]
pub(super) mod prova {
    //! For [`super::super::tests`].
    pub(in crate::voz) use super::{COM_QUEM_ENTRADA, MOVIDOS, MOVIDOS_RECADO, RECADO_ENTRADA, SEM_QUEM_ENTRADA, copia, texto_em};
}
