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
//! FAVELA (22/12): who speaks. The title's conversation gives each line a
//! speaker ([`Falante`]): its entity and the hashes of its voice's name, read
//! from the line in front of its play, and the voice the play settled on,
//! read from the play's parameters after it. A line is noted with
//! `voz_<hash>` as its character: the same in every run, one per voice of
//! the title's, so the launcher gives each its own voice. The name behind
//! the hash is not known here (a hash is not undone), and the player names
//! the character in the launcher, by its lines.
//!
//! The settings' `voice_language = pt-BR-ia` (the launcher writes it for an
//! engine that says `voz_ia=1`) turns the voice on as `LARP_VOZ_IA=1` does;
//! `LARP_VOZ_IA=0` keeps it off whatever the settings say.
//!
//! **Not proved in the game** (hence no `voz_ia=1` in `VERSAO.txt`): that
//! the key of a line's subtitle is the hash of one of its names (the title's
//! play hashes the second name into its sound's parameters: read in its
//! code, not seen in a run); that the sound plays in state 4 (read in the
//! title's code: 2 prepares, 3 is prepared, 4 plays, 5 stops, 6 is dead;
//! `LARP_VOZ_TOCANDO=<state>` says another, `0` any living one); that the
//! speaker's fields are what the code reads them to be. The probe's line has
//! each of them. Cutscenes do not come through this play at all (the run of
//! 20/12): their voices are one stream, and stay in English. Anything
//! uncertain is left in English.
//!
//! FAVELA (22/12): beside it, and with no part of it, the subtitle read aloud
//! ([`leitor`], [`legenda`], [`abaixa`]): the mode for who cannot read while
//! playing. It has its own setting and needs no file made before.
//!
//! The title's threads only copy a few bytes and `try_send` them; the files,
//! the list and the decisions are on threads of ours. The mixer's step
//! ([`mesa`]) takes no lock it could wait for.

mod abaixa;
mod legenda;
pub mod leitor;
mod lista;
mod mesa;
mod pacote;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_leitor;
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
/// The state in which the sound plays, as the title's code has it (its play
/// of a prepared sound, title+0xE129C0, writes it; not seen in a run).
const TOCA: u32 = 4;
/// The line's conversation line (`line+40`), that one's speaker (`+168`), and
/// in the speaker its entity (`+88`; the low 17 bits all set: none) and the
/// hashes of its voice's two names (`+104`, `+108`: the title's caller of the
/// play, title+0x1AA94C0, takes the second, or the first for a line that
/// asks for it, as the voice; for six voices that only stand for "the
/// entity's own" it takes the entity's instead). The voice it took is in the
/// play's parameters (`params+280`).
const LINHA_CONVERSA: usize = 40;
const CONVERSA_FALANTE: usize = 168;
const FALANTE_ENTIDADE: usize = 88;
const FALANTE_VOZES: usize = 104;
const PARAMS_VOZ: usize = 280;
/// No entity.
const NENHUMA: u32 = 0x1_ffff;
/// The settings' key the launcher writes, and its value for this voice.
pub const CHAVE: &str = "voice_language";
const VALOR: &str = "pt-BR-ia";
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
    /// `var`: the environment; `ajuste`: the settings file's `voice_language`.
    fn de(var: impl Fn(&str) -> Option<String>, ajuste: Option<&str>) -> Self {
        let um = |k: &str| var(k).is_some_and(|v| v.trim() == "1");
        // (The variable, either way, wins over the settings.)
        let ia = match var("LARP_VOZ_IA").as_deref().map(str::trim) {
            Some("1") => true,
            Some("0") => false,
            _ => ajuste.is_some_and(|v| v.trim().eq_ignore_ascii_case(VALOR)),
        };
        let db = |k: &str, padrao: f32| {
            let db = var(k).and_then(|v| v.trim().parse::<f32>().ok()).filter(|d| d.is_finite()).unwrap_or(padrao);
            10f32.powf(db.clamp(-60.0, 12.0) / 20.0)
        };
        Self {
            sonda: um("LARP_VOZ_SONDA"),
            ia,
            // (None: any living state, as before the state was read in the code.)
            tocando: match var("LARP_VOZ_TOCANDO").and_then(|v| v.trim().parse::<u32>().ok()) {
                Some(0) => None,
                Some(e) if e != MORTO => Some(e),
                _ => Some(TOCA),
            },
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
    A.get_or_init(|| Ajustes::de(|k| std::env::var(k).ok(), crate::settings::own_get(CHAVE).as_deref()))
}

/// Whether the probe or the voice was asked for: without either no hook is placed.
pub fn ligada() -> bool {
    let a = ajustes();
    a.sonda || a.ia
}

/// Who says a line, as the title has it: the entity, the hashes of its
/// voice's two names, and the voice the play took (0: not read).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Falante {
    pub entidade: u32,
    pub vozes: [u32; 2],
    pub usada: u32,
}

impl Falante {
    /// The voice that tells this speaker from the others: the one the play
    /// took, but the speaker's own second name where the play took the first
    /// (one character is then one voice, whichever of its two a line asks
    /// for). None: not known.
    pub fn voz(&self) -> Option<u32> {
        let [primeira, segunda] = self.vozes;
        let voz = if self.usada == 0 || (self.usada == primeira && segunda != 0) { segunda } else { self.usada };
        (voz != 0 && voz != u32::MAX).then_some(voz)
    }

    /// The character's name in the list: `voz_` and the voice's hash; empty
    /// when it is not known (the launcher then gives all such lines one voice).
    pub fn personagem(&self) -> String {
        self.voz().map(|v| format!("voz_{v:08x}")).unwrap_or_default()
    }
}

/// A line as the title's thread saw it, with no allocation.
#[derive(Clone, Copy)]
pub struct Nomes {
    linha: usize,
    descricao: usize,
    nomes: [[u8; NOME]; 2],
    falante: Falante,
}

struct FalaVista {
    nomes: Nomes,
    som: usize,
    dono: usize,
    rota: u32,
    falante: Falante,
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
/// The probe's count: plays of a line the title asked for, those it said
/// were played, and texts of the title's seen. A run with no line in its log
/// tells by these whether the title never came this way.
static CHAMADAS: AtomicU32 = AtomicU32::new(0);
static TOCADAS: AtomicU32 = AtomicU32::new(0);
static TEXTOS: AtomicU32 = AtomicU32::new(0);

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
    CHAMADAS.fetch_add(1, Ordering::Relaxed);
    let nomes = Nomes { linha, descricao, nomes: [nome(0), nome(8)], falante: falante_de(linha) };
    let [a, b] = nomes.nomes.each_ref().map(texto_do_nome);
    for chave in chaves([&a, &b]).into_iter().filter(|&c| c != 0) {
        lugar(&ESPERADAS, chave).store(chave, Ordering::Relaxed);
    }
    nomes
}

/// The speaker of `linha`, as the title's play reads it: through the line's
/// conversation line. Zeros where a pointer is not there.
fn falante_de(linha: usize) -> Falante {
    let falante = numero(linha + LINHA_CONVERSA).and_then(|conversa| numero(conversa + CONVERSA_FALANTE)).unwrap_or(0);
    let mut vozes = [0u8; 8];
    if falante == 0 || !here(falante + FALANTE_VOZES, &mut vozes) {
        return Falante::default();
    }
    let de = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    Falante { entidade: numero32(falante + FALANTE_ENTIDADE).unwrap_or(NENHUMA), vozes: [de(&vozes[..4]), de(&vozes[4..])], usada: 0 }
}

/// After the title's play of that line: the sound it made, for the watcher.
pub fn depois(mut nomes: Nomes, params: usize, tocou: bool) {
    if tocou {
        TOCADAS.fetch_add(1, Ordering::Relaxed);
    }
    let Some(fila) = FILA.get().filter(|_| tocou) else {
        return;
    };
    nomes.falante.usada = numero32(params + PARAMS_VOZ).unwrap_or(0);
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
        falante: nomes.falante,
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
        TEXTOS.fetch_add(1, Ordering::Relaxed);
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
/// loudness, and our voice over it (`crate::modules::gameinput::haptics`);
/// and turned down while a subtitle is read aloud ([`leitor`]).
pub(crate) fn bloco(hash: u32, canais: &mut [&mut [f32]]) {
    if leitor::sonda() {
        leitor::sonda_grupo(hash, canais);
    }
    if let Some(grupo) = speech_group(hash) {
        let ms = agora();
        if ligada() {
            mesa::bloco(grupo, ms, canais);
        }
        if leitor::no_som() {
            abaixa::bloco(grupo, ms, canais);
        }
    }
}

/// Whether the mixer's frames are wanted, before the hooks are placed: by the
/// voice by AI, by the reader of subtitles or by their probes.
pub fn quer_som() -> bool {
    ligada() || leitor::no_inicio()
}

/// The reader's hooks, if it was asked for (`apps/larp`).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn instala_leitor(base: usize) {
    // SAFETY: the caller's.
    unsafe { legenda::install(base) };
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
                "voz: gancho das falas posto (LARP_VOZ_SONDA, LARP_VOZ_IA ou voice_language = pt-BR-ia)"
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
    let (mut contado, mut contas) = (agora(), [0u32; 3]);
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
        // (Every 10 s in which the title came this way at all.)
        let ms = agora();
        if a.sonda && ms.saturating_sub(contado) >= 10_000 {
            contado = ms;
            let agora_sao = [&CHAMADAS, &TOCADAS, &TEXTOS].map(|c| c.load(Ordering::Relaxed));
            if agora_sao != contas {
                contas = agora_sao;
                let [chamadas, tocadas, textos] = contas;
                tracing::info!(target: "larp_gpu::host", chamadas, tocadas, textos, "voz sonda: contagem (falas pedidas ao jogo, tocadas, textos vistos)");
            }
        }
        let n = PERDIDOS.load(Ordering::Relaxed);
        if n != perdidos {
            perdidos = n;
            tracing::warn!(target: "larp_gpu::host", total = n, "voz: fila cheia, falas ou textos sem registro");
        }
    }
}
