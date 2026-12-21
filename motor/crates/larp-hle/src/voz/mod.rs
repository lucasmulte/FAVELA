//! FAVELA (20/12): the voice by AI in Portuguese ("Português (voz por IA)"),
//! level 1, and the probe it has to be proved with. Off unless asked for;
//! with neither switch no hook of this module is placed and nothing changes.
//!
//! - `LARP_VOZ_SONDA=1`: a log line per spoken line: its two names, its
//!   length, the length of its subtitle's text (never the text), the states
//!   its sound went through, and the numbers of its description in which the
//!   speaker may be. Reads only.
//! - `LARP_VOZ_IA=1`: plays a ready voice file over a line, with the title's
//!   own voices turned down meanwhile. The files come from a folder of the
//!   player's ([`pacote`]; `LARP_VOZ_PASTA`), made on this PC by the launcher
//!   from the text of the subtitles alone. A line with no file stays in
//!   English, and is noted for the launcher in that folder ([`lista`]).
//!   No sound of the game's leaves this process; no key is ever seen here.
//!
//! **Not proved in the game** (hence no `voz_ia=1` in `VERSAO.txt`): that
//! the key of a line's subtitle is the hash of one of its names; which state
//! of the sound is "playing" (`LARP_VOZ_TOCANDO=<state>`, once the probe has
//! said it); who speaks (every line is noted with no character, so all of them
//! get one voice). The settings' `voice_language` is not read yet either: only
//! the variable turns this on. Until the state is known a voice plays only
//! while one line alone is alive, since conversations are queued several
//! lines at once; anything uncertain is left in English.
//!
//! The title's threads only copy a few bytes and `try_send` them; the files,
//! the list and the decisions are on threads of ours. The mixer's step
//! ([`mesa`]) takes no lock it could wait for.

mod lista;
mod mesa;
mod pacote;
#[cfg(test)]
mod tests;
mod vigia;

use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

use crate::menu_jogo::joaat;
use crate::mods::here;
use crate::modules::gameinput::haptics::speech_group;

/// The sound's fields, as the diagnostics hook reads them (`larp_game`
/// `hooks::Speech`): its state (6 is dead) and its owner.
const SOM_ESTADO: usize = 532;
const SOM_DONO: usize = 456;
const MORTO: u32 = 6;
/// The longest name kept.
const NOME: usize = 96;
/// The longest subtitle taken, in bytes.
const TEXTO: usize = 1200;

struct Ajustes {
    sonda: bool,
    ia: bool,
    /// The state in which a line's sound plays, once known.
    tocando: Option<u32>,
    /// The title's voices under ours, and ours, as gains.
    fundo: f32,
    ganho: f32,
    pasta: Option<PathBuf>,
}

impl Ajustes {
    fn de(var: impl Fn(&str) -> Option<String>) -> Self {
        let um = |k: &str| var(k).is_some_and(|v| v.trim() == "1");
        let db = |k: &str, padrao: f32| {
            let db = var(k).and_then(|v| v.trim().parse::<f32>().ok()).filter(|d| d.is_finite()).unwrap_or(padrao);
            10f32.powf(db.clamp(-60.0, 12.0) / 20.0)
        };
        Self {
            sonda: um("LARP_VOZ_SONDA"),
            ia: um("LARP_VOZ_IA"),
            tocando: var("LARP_VOZ_TOCANDO").and_then(|v| v.trim().parse().ok()).filter(|&e| e != MORTO),
            fundo: db("LARP_VOZ_FUNDO_DB", -24.0).min(1.0),
            ganho: db("LARP_VOZ_GANHO_DB", 0.0),
            pasta: var("LARP_VOZ_PASTA")
                .filter(|v| !v.trim().is_empty())
                .map(PathBuf::from)
                .or_else(|| Some(PathBuf::from(var("LOCALAPPDATA")?).join("FAVELA").join("voz-ia")))
                .filter(|p| neste_pc(p)),
        }
    }
}

/// A folder by its letter: the lines' texts are not written to another machine's.
fn neste_pc(p: &Path) -> bool {
    matches!(p.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
}

fn ajustes() -> &'static Ajustes {
    static A: OnceLock<Ajustes> = OnceLock::new();
    A.get_or_init(|| Ajustes::de(|k| std::env::var(k).ok()))
}

/// Whether the probe or the voice was asked for: without either no hook is placed.
pub fn ligada() -> bool {
    let a = ajustes();
    a.sonda || a.ia
}

/// A line as the title's thread saw it, with no allocation.
#[derive(Clone, Copy)]
pub struct Nomes {
    linha: usize,
    descricao: usize,
    nomes: [[u8; NOME]; 2],
}

struct FalaVista {
    nomes: Nomes,
    som: usize,
    dono: usize,
    rota: u32,
    /// The description from +16 and the line from +56, as numbers.
    campos: [u32; 24],
    ms: u64,
    /// How long before the line its text had been asked for, if it had.
    texto_antes: Option<u64>,
}

enum Evento {
    Fala(Box<FalaVista>),
    Texto { chave: u32, letras: u32, texto: Option<Box<[u8]>>, ms: u64 },
}

static FILA: OnceLock<SyncSender<Evento>> = OnceLock::new();
/// Events that found the queue full.
static PERDIDOS: AtomicU32 = AtomicU32::new(0);

/// The keys of the texts waited for (0: none), each at its low bits.
static ESPERADAS: [AtomicU32; 1024] = [const { AtomicU32::new(0) }; 1024];
/// The last texts asked for, with the probe: key and time, each at its low bits.
static RECENTES: [AtomicU64; 4096] = [const { AtomicU64::new(0) }; 4096];

fn agora() -> u64 {
    crate::modules::gameinput::chord::now_ms()
}

fn lugar<const N: usize, T>(de: &[T; N], chave: u32) -> &T {
    &de[chave as usize % N]
}

fn numero(em: usize) -> Option<usize> {
    let mut b = [0u8; 8];
    (em != 0 && here(em, &mut b)).then(|| usize::from_le_bytes(b))
}

fn numero32(em: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    (em != 0 && here(em, &mut b)).then(|| u32::from_le_bytes(b))
}

/// A name of the title's at `em`, cut at [`NOME`]; never read past a page
/// that is not there.
fn nome_em(em: usize) -> [u8; NOME] {
    let mut nome = [0u8; NOME];
    let ate = (4096 - em % 4096).min(NOME);
    if em != 0 && here(em, &mut nome[..ate]) && ate < NOME && !nome[..ate].contains(&0) {
        here(em + ate, &mut nome[ate..]);
    }
    if let Some(fim) = nome.iter().position(|&b| b == 0) {
        nome[fim..].fill(0);
    }
    nome
}

fn texto_do_nome(nome: &[u8; NOME]) -> String {
    String::from_utf8_lossy(nome.split(|&b| b == 0).next().unwrap_or_default()).into_owned()
}

/// The keys a line's text may have: the hash of each name, as it is and in
/// lower case (not proved; the probe says which one, if any, is right).
fn chaves(nomes: [&str; 2]) -> [u32; 4] {
    let de = |n: &str| if n.is_empty() { [0; 2] } else { [joaat(n), joaat(&n.to_ascii_lowercase())] };
    let ([a, b], [c, d]) = (de(nomes[0]), de(nomes[1]));
    [a, b, c, d]
}

/// In front of the title's play of `linha`: its names, and their texts waited for.
pub fn antes(linha: usize) -> Nomes {
    let descricao = numero(linha + 48).unwrap_or(0);
    let nome = |em: usize| nome_em(if descricao == 0 { 0 } else { numero(descricao + em).unwrap_or(0) });
    let nomes = Nomes { linha, descricao, nomes: [nome(0), nome(8)] };
    let [a, b] = nomes.nomes.each_ref().map(texto_do_nome);
    for chave in chaves([&a, &b]).into_iter().filter(|&c| c != 0) {
        lugar(&ESPERADAS, chave).store(chave, Ordering::Relaxed);
    }
    nomes
}

/// After the title's play of that line: the sound it made, for the watcher.
pub fn depois(nomes: Nomes, params: usize, tocou: bool) {
    let Some(fila) = FILA.get().filter(|_| tocou) else {
        return;
    };
    let Some(som) = numero(nomes.linha + 24).filter(|&s| s != 0) else {
        return;
    };
    if numero32(som + SOM_ESTADO).is_none_or(|e| e == MORTO) {
        return;
    }
    let ms = agora();
    let (mut campos, mut texto_antes) = ([0; 24], None);
    if ajustes().sonda {
        let mut b = [0u8; 48];
        for (i, em) in [(0, nomes.descricao + 16), (12, nomes.linha + 56)] {
            if here(em, &mut b) {
                for (n, c) in campos[i..i + 12].iter_mut().enumerate() {
                    *c = u32::from_le_bytes([b[n * 4], b[n * 4 + 1], b[n * 4 + 2], b[n * 4 + 3]]);
                }
            }
        }
        let [a, b] = nomes.nomes.each_ref().map(texto_do_nome);
        texto_antes = chaves([&a, &b]).into_iter().filter(|&c| c != 0).find_map(|c| {
            let visto = lugar(&RECENTES, c).load(Ordering::Relaxed);
            ((visto >> 32) as u32 == c).then(|| u64::from((ms as u32).wrapping_sub(visto as u32)))
        });
    }
    let fala = FalaVista {
        nomes,
        som,
        dono: numero(som + SOM_DONO).unwrap_or(0),
        rota: numero32(params + 96).unwrap_or(0),
        campos,
        ms,
        texto_antes,
    };
    manda(fila, Evento::Fala(Box::new(fala)));
}

fn manda(fila: &SyncSender<Evento>, e: Evento) {
    if fila.try_send(e).is_err() {
        PERDIDOS.fetch_add(1, Ordering::Relaxed);
    }
}

/// The title's lookup of texts answered `achado` for `chave`
/// (`crate::menu_jogo`): taken if a line waits for it. The probe alone takes
/// its length only.
///
/// # Safety
/// `achado` is a text of the title's ending in a zero.
pub(crate) unsafe fn texto_visto(chave: u32, achado: *const u8) {
    let Some(fila) = FILA.get() else {
        return;
    };
    let a = ajustes();
    if a.sonda {
        lugar(&RECENTES, chave).store((u64::from(chave) << 32) | (agora() & 0xffff_ffff), Ordering::Relaxed);
    }
    let espera = lugar(&ESPERADAS, chave);
    if chave == 0 || espera.load(Ordering::Relaxed) != chave || espera.swap(0, Ordering::Relaxed) != chave {
        return;
    }
    // SAFETY: the caller's; read up to its zero.
    let n = (0..TEXTO).take_while(|&i| unsafe { *achado.add(i) } != 0).count();
    // SAFETY: the bytes just read.
    let bytes = unsafe { std::slice::from_raw_parts(achado, n) };
    // (A character is each byte that does not continue one.)
    let letras = bytes.iter().filter(|&&b| b & 0xc0 != 0x80).count() as u32;
    // (One cut at the limit is not a whole text: not taken.)
    let texto = (a.ia && n < TEXTO).then(|| bytes.into());
    manda(fila, Evento::Texto { chave, letras, texto, ms: agora() });
}

/// The frame of mix group `hash`, in front of the mixer's output step: its
/// loudness, and our voice over it (`crate::modules::gameinput::haptics`).
pub(crate) fn bloco(hash: u32, canais: &mut [&mut [f32]]) {
    if let Some(grupo) = speech_group(hash) {
        mesa::bloco(grupo, agora(), canais);
    }
}

/// The line hook is in: starts the watcher. `imagem` is the title's hash,
/// which a folder of voices has to be for.
pub fn comeca(imagem: &str) {
    let a = ajustes();
    let (envia, recebe) = sync_channel(256);
    let motor = imagem.get(..16).unwrap_or(imagem).to_owned();
    mesa::comeca(a.fundo, a.ganho);
    match std::thread::Builder::new().name("favela-voz".into()).spawn(move || trabalha(&recebe, motor)) {
        Ok(_) => {
            let _ = FILA.set(envia);
            tracing::info!(
                target: "larp_gpu::host",
                sonda = a.sonda,
                voz_ia = a.ia,
                estado_tocando = ?a.tocando,
                pasta = a.pasta.is_some(),
                "voz: gancho das falas posto (LARP_VOZ_SONDA, LARP_VOZ_IA)"
            );
        }
        Err(e) => tracing::warn!(target: "larp_gpu::host", "voz: a thread nao abriu ({e}): falas em ingles"),
    }
}

/// Whether the title's texts are Portuguese (the settings' language): only
/// then may a subtitle be asked for as such.
fn texto_em_portugues() -> bool {
    crate::settings::title_locale() == Some("pt-BR")
}

fn trabalha(recebe: &Receiver<Evento>, motor: String) {
    let a = ajustes();
    let pasta = a.pasta.as_deref().filter(|_| a.ia);
    let lista = pasta.and_then(|p| lista::abre(p, &motor));
    let mut pacote = pasta.map(|p| pacote::Pacote::novo(p.to_owned(), motor.clone()));
    let mut vigia = vigia::Vigia::novo(a.tocando, a.sonda);
    let (mut conferido, mut perdidos) = (None::<u64>, 0);
    if a.ia && !texto_em_portugues() {
        tracing::warn!(target: "larp_gpu::host", "voz por IA: os textos do jogo nao estao em pt-BR: nenhuma fala sera pedida");
    }
    loop {
        let espera = Duration::from_millis(if vigia.vazia() { 500 } else { 10 });
        let mut evento = match recebe.recv_timeout(espera) {
            Ok(e) => Some(e),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let ms = agora();
        if let Some(p) = pacote.as_mut()
            && conferido.is_none_or(|t| ms.saturating_sub(t) >= 2000)
        {
            conferido = Some(ms);
            p.rele();
        }
        while let Some(e) = evento {
            match e {
                Evento::Fala(f) => {
                    let [id, rotulo] = f.nomes.nomes.each_ref().map(texto_do_nome);
                    let audio = pacote.as_mut().and_then(|p| p.fala(&id, &rotulo));
                    vigia.fala(&f, id, rotulo, audio);
                }
                Evento::Texto { chave, letras, texto, ms } => vigia.texto(chave, letras, texto.as_deref(), ms),
            }
            evento = recebe.try_recv().ok();
        }
        let le = |som: usize| Some((numero32(som + SOM_ESTADO)?, numero(som + SOM_DONO)?));
        let pedidos = vigia.tique(agora(), mesa::alto_em(), &le, &mesa::Real);
        if let Some(l) = lista.as_ref().filter(|_| !pedidos.is_empty() && texto_em_portugues()) {
            pedidos.into_iter().for_each(|p| l.pede(p));
        }
        let n = PERDIDOS.load(Ordering::Relaxed);
        if n != perdidos {
            perdidos = n;
            tracing::warn!(target: "larp_gpu::host", total = n, "voz: fila cheia, falas ou textos sem registro");
        }
    }
}
