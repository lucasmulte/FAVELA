//! FAVELA: the subtitles read aloud by a voice ([`leitor`]), for who cannot read them while playing. From the FAVELA engine's `larp-hle` `voz`
//! (GPL-3.0-or-later), with the same settings, variables and words to the launcher's program that speaks; the voices, who gets which of them and
//! the files of each are that program's.
//!
//! * [`legenda`]: each subtitle as it comes on the screen, from the title's own two functions for it.
//! * [`leitor`]: a thread of ours that tells the reader's process of them, and hears when it speaks.
//! * [`som`], [`abaixa`]: the title's voices turned down meanwhile, in front of the mixer's output step.
//! * [`ajustes`], [`textos`], [`menu`]: the player's choices in `settings.ini`, their words, and the rows for whichever menu shows them.
//!
//! Off from the factory: then no hook is placed and no thread begins. The title's threads only copy a text and leave it; no lock is waited for on
//! them. `LARP_LEITOR` and `LARP_LEITOR_EXE` are the launcher's.
mod abaixa;
pub(crate) mod ajustes;
mod favela_f10;
mod legenda;
pub(crate) mod leitor;
mod menu;
mod som;
pub(crate) mod textos;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_encaixe;

use std::path::{Component, Path, Prefix};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use larp_loader::DetourError;

/// The longest subtitle taken, in bytes.
const TEXTO: usize = 1200;

/// Puts the reader in place if the player asked for it. After the settings were read, and after the pads' own hooks and the mods', the late
/// ones' too (`mods::late_plugins`): each function that one of them wrapped is wrapped over that.
///
/// # Safety
/// `base` is the mapped title image of this build and no title thread runs yet.
pub(crate) unsafe fn install(base: usize) {
    favela_f10::registra();
    ajustes::comeca();
    // SAFETY: by contract.
    unsafe {
        if legenda::install(base) {
            som::install(base);
        }
    }
}

/// Milliseconds since the first question, never 0.
fn agora() -> u64 {
    static COMECO: OnceLock<Instant> = OnceLock::new();
    COMECO.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// A program or folder by its drive's letter: nothing of a player's texts goes to another machine's.
fn neste_pc(p: &Path) -> bool {
    matches!(p.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
}

/// Our own memory, read without faulting.
fn here(at: usize, into: &mut [u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut got = 0;
    // SAFETY: our own process; an address that is not there only fails, and `into` has room for what is asked.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, into.as_mut_ptr().cast(), into.len(), &mut got) };
    ok != 0 && got == into.len()
}

fn numero(em: usize) -> Option<usize> {
    let mut b = [0u8; 8];
    (em != 0 && here(em, &mut b)).then(|| usize::from_le_bytes(b))
}

fn numero32(em: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    (em != 0 && here(em, &mut b)).then(|| u32::from_le_bytes(b))
}

fn lugar<const N: usize, T>(de: &[T; N], chave: u32) -> &T {
    &de[chave as usize % N]
}

/// A subtitle without the title's marks (`~..~`, `<..>`), on one line.
fn limpa(texto: &str) -> String {
    let (mut saida, mut resto) = (String::new(), texto);
    while let Some(i) = resto.find(['~', '<']) {
        saida.push_str(&resto[..i]);
        let fecha = if resto[i..].starts_with('~') { '~' } else { '>' };
        // (A mark not closed is no mark.)
        match resto[i + 1..].find(fecha) {
            Some(f) => {
                saida.push(' ');
                resto = &resto[i + f + 2..];
            }
            None => {
                saida.push_str(&resto[i..i + 1]);
                resto = &resto[i + 1..];
            }
        }
    }
    saida.push_str(resto);
    saida.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How many bytes the jump at the beginning of a function takes that somebody put there: near (`E9`), or by an address beside it (`FF 25`).
/// None: it does not begin with one.
fn salto(b: &[u8]) -> Option<usize> {
    match b {
        [0xE9, ..] => Some(5),
        // (With the address right behind it as a rule, which is then not the function's either.)
        [0xFF, 0x25, ..] => Some(14),
        _ => None,
    }
}

/// Whether these first bytes are the function's of this build, or a hook's jump with the function's own bytes after it.
fn vale(b: &[u8; 16], entrada: &[u8; 16]) -> bool {
    // (A hook may also take what is left of the last instruction it moved.)
    b == entrada || salto(b).is_some_and(|n| b[n.max(12)..] == entrada[n.max(12)..])
}

/// Our function in front of the one at `em`: [`larp_loader::detour`]; or, where another hook is in front of it already, in front of that one, which
/// `original` then calls.
///
/// # Safety
/// As [`larp_loader::detour`]: `movidos` are the function's first whole instructions, with no address in them, and no title code runs yet.
unsafe fn gancho(em: usize, movidos: &[u8], meu: usize, original: &AtomicUsize) -> Result<(), DetourError> {
    let mut b = [0u8; 6];
    if !here(em, &mut b) {
        return Err(DetourError::OtherCode(em));
    }
    let perto = |campo: &[u8], depois: usize| (em + depois).wrapping_add_signed(i32::from_le_bytes([campo[0], campo[1], campo[2], campo[3]]) as isize);
    let (jump, destino) = match salto(&b) {
        // SAFETY: by contract.
        None => return unsafe { larp_loader::detour(em, movidos, &[], meu, original) },
        Some(5) => (5, perto(&b[1..5], 5)),
        Some(_) => (6, numero(perto(&b[2..6], 6)).ok_or(DetourError::OtherCode(em))?),
    };
    original.store(destino, Ordering::Release);
    // SAFETY: the jump is one whole instruction at the function's beginning, which nobody runs yet; what it led to is what `original` calls.
    unsafe { larp_loader::replace(em, &b[..jump], meu) }
}
