//! FAVELA (22/12): the subtitle read aloud, for who cannot read it while
//! playing: each line, as it comes on the screen ([`super::legenda`]), is said
//! by a voice in the language of the game's texts, cutscenes too, while the
//! title's own voices go down a little ([`super::abaixa`]). Off from the
//! factory: with it off at the start nothing of it is placed.
//!
//! The voice is not made here. The launcher says where its program is
//! (`LARP_LEITOR_EXE`), and this thread opens it as a reader: it makes the
//! voice (Windows', a local one, or the player's own cloud account), queues
//! and plays it. So no speech engine is loaded in the game's process, no key
//! is ever seen here, and nothing here uses the network. The two talk through
//! the reader's own input and output, which no other program can open; the
//! reader ends when this process does.
//!
//! Lines of text, fields apart by tabs. To the reader:
//! `favela-leitor 1`; `ajuste VOICE LANGUAGE SPEED VOLUME EACH DEVICE`;
//! `le N MS KIND SPEAKER NAME TEXT`; `fim N` (it left the screen);
//! `pausa 0|1`; `cala` (stop and forget what waits); `repete` (the last line
//! again); `diz WORD`. From it:
//! `pronto VOICE`; `comeca N MS`; `acaba N`; `aviso CODE`.
//!
//! The title's threads only copy a text and `try_send` it. No text is ever
//! logged, only lengths.
//!
//! In the native program: the settings file is looked at again by this thread
//! ([`super::ajustes`]); the reader's key comes with the window's messages
//! ([`tecla_da_janela`]); the mixer's hook is [`super::som`]'s.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

use super::{abaixa, agora, ajustes, legenda, neste_pc};

/// The settings' keys (the menu's own section; the launcher writes them too).
pub const CHAVE: &str = "subtitle_reader";
/// (`local` last: the menu leaves it out while there is none, [`tem_local`].)
pub const VOZES: &[&str] = &["off", "windows", "cloud", "local"];
pub const VELOCIDADES: &[&str] = &["80", "90", "100", "110", "120", "135", "150", "175", "200"];
pub const VOLUMES: &[&str] = &["25", "50", "75", "100"];
pub const SOBRAS: &[&str] = &["100", "80", "60", "40", "20", "0"];
pub const QUEM: &[&str] = &["each", "one"];
pub const O_QUE: &[&str] = &["speech", "objectives", "all"];
pub const TECLAS: &[&str] = &["f7", "f1", "f2", "f3", "f4", "f5", "off"];

/// A reader that ends is opened again this many times within [`QUEDAS_MS`].
const QUEDAS: usize = 3;
const QUEDAS_MS: u64 = 60_000;
/// A line the drawer never showed is let go after this.
const NUNCA_VISTA_MS: u64 = 3_000;
/// The same words by the same speaker again within this are one line.
const REPETIDA_MS: u64 = 1_000;
/// Reading has this long past what the reader said, before the voices come back by themselves.
const FOLGA_MS: u64 = 500;
/// The longest line taken from the reader.
const MAIOR_RESPOSTA: usize = 256;

static MODO: AtomicU8 = AtomicU8::new(0);
static VELOCIDADE: AtomicU32 = AtomicU32::new(110);
static VOLUME: AtomicU32 = AtomicU32::new(100);
static CADA_UM: AtomicBool = AtomicBool::new(true);
static QUAIS: AtomicU8 = AtomicU8::new(0);
static TECLA: AtomicU8 = AtomicU8::new(0x76);
/// Quiet by the key, until it is pressed again (not kept for the next start).
static CALADO: AtomicBool = AtomicBool::new(false);
/// What the menu says under the option ([`Situacao`]).
static SITUACAO: AtomicU8 = AtomicU8::new(0);
static FILA: OnceLock<SyncSender<Evento>> = OnceLock::new();
/// The title's subtitles reach us (not when the voice was chosen after the start).
static GANCHOS: AtomicBool = AtomicBool::new(false);
/// Asked for at the start, and not this version of the title: no start will place it.
static RECUSADO: AtomicBool = AtomicBool::new(false);
static PERDIDOS: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Situacao {
    Nada = 0,
    Pronto,
    SemVoz,
    SemChave,
    Limite,
    Rede,
    SemLocal,
    Parou,
}

pub(super) const SITUACOES: [(Situacao, &str, &str); 7] = [
    (Situacao::Pronto, "", "ready"),
    (Situacao::SemVoz, "sem_voz", "no_voice"),
    (Situacao::SemChave, "sem_chave", "no_key"),
    (Situacao::Limite, "limite", "limit"),
    (Situacao::Rede, "rede", "network"),
    (Situacao::SemLocal, "sem_local", "no_local"),
    (Situacao::Parou, "", "stopped"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    Fala,
    Objetivo,
    Ajuda,
}

pub enum Evento {
    Legenda { tipo: Tipo, numero: u32, dura: u32, quem: u32, nome: Option<Box<[u8]>>, texto: Box<[u8]>, ms: u64 },
    /// The key: quiet, or reading again.
    Tecla,
    /// The key held: the last line again.
    Repete,
    /// The menu asks for the invented sentence.
    Exemplo,
    /// A line of the reader opened in this turn; `None`: it ended.
    Leitor(u32, Option<String>),
}

pub(super) struct Inicio {
    sonda: bool,
    voz: u8,
    exe: Option<PathBuf>,
}

fn palavra(v: &str) -> Option<u8> {
    VOZES.iter().position(|w| w.eq_ignore_ascii_case(v.trim())).map(|i| i as u8)
}

impl Inicio {
    /// `var`: the environment; `ajuste`: the settings file's [`CHAVE`].
    fn de(var: impl Fn(&str) -> Option<String>, ajuste: Option<&str>, existe: impl Fn(&std::path::Path) -> bool) -> Self {
        let exe = var("LARP_LEITOR_EXE").map(|v| PathBuf::from(v.trim())).filter(|p| neste_pc(p) && existe(p));
        // (The variable, whatever it says, wins over the settings.)
        let voz = var("LARP_LEITOR").as_deref().or(ajuste).and_then(palavra).unwrap_or(0);
        Self { sonda: var("LARP_LEGENDA_SONDA").is_some_and(|v| v.trim() == "1"), voz: if exe.is_some() { voz } else { 0 }, exe }
    }
}

fn inicio() -> &'static Inicio {
    static I: OnceLock<Inicio> = OnceLock::new();
    I.get_or_init(|| Inicio::de(|k| std::env::var(k).ok(), ajustes::escrito(CHAVE).as_deref(), |p| p.is_file()))
}

/// Whether the reader or its probe was asked for at the start: without either no hook is placed.
pub fn no_inicio() -> bool {
    let i = inicio();
    i.sonda || i.voz != 0
}

/// Whether the launcher gave a reader: without one the menu has none of its
/// options.
pub fn oferecido() -> bool {
    static O: OnceLock<bool> = OnceLock::new();
    *O.get_or_init(|| Inicio::de(|k| std::env::var(k).ok(), None, |p| p.is_file()).exe.is_some())
}

/// Whether the hooks are in.
#[cfg(test)]
pub fn no_som() -> bool {
    GANCHOS.load(Relaxed)
}

/// Whether the launcher found a local voice on this PC: without one the menu
/// does not offer it.
pub fn tem_local() -> bool {
    static L: OnceLock<bool> = OnceLock::new();
    *L.get_or_init(|| std::env::var("LARP_LEITOR_LOCAL").is_ok_and(|v| v.trim() == "1"))
}

/// No voice is chosen.
pub fn desligado() -> bool {
    MODO.load(Relaxed) == 0
}

fn le_agora() -> bool {
    MODO.load(Relaxed) != 0 && !CALADO.load(Relaxed)
}

/// A subtitle is wanted now (on the title's threads).
pub(super) fn quer() -> bool {
    FILA.get().is_some() && (le_agora() || inicio().sonda)
}

pub(super) fn quer_ajuda() -> bool {
    FILA.get().is_some() && le_agora() && QUAIS.load(Relaxed) >= 2
}

pub(super) fn manda(e: Evento) {
    if FILA.get().is_some_and(|f| f.try_send(e).is_err()) {
        PERDIDOS.fetch_add(1, Relaxed);
    }
}

// ---- the menu's options, live ----

pub(super) fn numero(w: Option<&str>, padrao: u32, de: u32, ate: u32) -> u32 {
    // (By hand a `%` may come after it: the launcher reads it so too.)
    w.and_then(|w| w.trim().trim_end_matches('%').trim_end().parse::<f32>().ok()).filter(|n| n.is_finite()).map_or(padrao, |n| (n.round().max(0.0) as u32).clamp(de, ate))
}

/// The voice that `LARP_LEITOR` holds, whatever the menu says.
pub fn presa() -> Option<u8> {
    static P: OnceLock<Option<u8>> = OnceLock::new();
    *P.get_or_init(|| std::env::var("LARP_LEITOR").ok().and_then(|v| palavra(&v)))
}

pub fn poe_voz(w: Option<&str>) {
    let modo = presa().or_else(|| w.and_then(palavra)).unwrap_or(0);
    if MODO.swap(modo, Relaxed) != modo {
        // (A voice chosen again speaks, whatever the key said before.)
        CALADO.store(false, Relaxed);
    }
}
pub fn poe_velocidade(w: Option<&str>) {
    VELOCIDADE.store(numero(w, 110, 50, 250), Relaxed);
}
pub fn poe_volume(w: Option<&str>) {
    VOLUME.store(numero(w, 100, 0, 100), Relaxed);
}
pub fn poe_sobra(w: Option<&str>) {
    abaixa::sobra(numero(w, 40, 0, 100));
}
pub fn poe_quem(w: Option<&str>) {
    CADA_UM.store(w != Some("one"), Relaxed);
}
pub fn poe_o_que(w: Option<&str>) {
    QUAIS.store(O_QUE.iter().position(|x| Some(*x) == w).unwrap_or(0) as u8, Relaxed);
}
pub fn poe_tecla(w: Option<&str>) {
    let vk = w.unwrap_or(TECLAS[0]).strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=12).contains(n)).map_or(0, |n| 0x6F + n);
    TECLA.store(vk, Relaxed);
}

/// The menu's word for how the reader is (`own.subtitle_reader.status.*`);
/// `None`: nothing to say.
pub fn situacao() -> Option<&'static str> {
    if MODO.load(Relaxed) == 0 {
        return None;
    }
    if RECUSADO.load(Relaxed) {
        return Some("unavailable");
    }
    if !GANCHOS.load(Relaxed) {
        // (Chosen now, with nothing placed at the start.)
        return Some("next_start");
    }
    if CALADO.load(Relaxed) {
        return Some("quiet");
    }
    let s = SITUACAO.load(Relaxed);
    SITUACOES.iter().find(|x| x.0 as u8 == s).map(|x| x.2)
}

/// What the reader's key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Aperto {
    Toque,
    Segurou,
}

/// Held this long, the key asks for the last line again.
const SEGURA_MS: u64 = 500;
/// [`aperto`]'s `desde`: up, and down but already told.
const SOLTA: u64 = 0;
const CONTADA: u64 = u64::MAX;

/// A press let go is a touch; one held is told once, while it is down.
pub(super) fn aperto(desde: &mut u64, baixa: bool, ms: u64) -> Option<Aperto> {
    match (baixa, *desde) {
        (true, SOLTA) => *desde = ms.max(1),
        (true, d) if d != CONTADA && ms.saturating_sub(d) >= SEGURA_MS => {
            *desde = CONTADA;
            return Some(Aperto::Segurou);
        }
        (true, _) => {}
        (false, d) => {
            *desde = SOLTA;
            return (d != SOLTA && d != CONTADA).then_some(Aperto::Toque);
        }
    }
    None
}

/// Whether key `vk` is the reader's now: a voice was chosen and its hooks are in. (F7 is the camera's otherwise, `crate::panels`.)
pub(crate) fn tem_a_tecla(vk: u8) -> bool {
    GANCHOS.load(Relaxed) && MODO.load(Relaxed) != 0 && TECLA.load(Relaxed) == vk
}

/// Whether somebody else has key `vk`: the figures' overlay, the pictures', the small window of mods, the mark in the log, a mod. It is theirs then, and the reader does without.
pub(super) fn ocupada(vk: u8) -> bool {
    let tecla = usize::from(vk);
    crate::panels::is_overlay_key(tecla) || crate::screenshot::is_key(tecla) || crate::panels::is_window_key(tecla) || crate::funcoes::marca::e_a_tecla(tecla) || tequila_input::mod_key(tecla) || (vk == 0x73 && crate::mods::kerosene_menu())
}

/// Whether `vk` is down with the game's window in front, no menu of ours open and no control waiting for a key.
fn em_baixo(vk: u8) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: plain questions.
    let baixa = |vk: u16| unsafe { GetAsyncKeyState(vk.into()) } < 0;
    // SAFETY: a plain question.
    let na_frente = || crate::system::window::handle() == Some(unsafe { GetForegroundWindow() } as usize);
    baixa(vk.into()) && !baixa(VK_MENU) && na_frente() && !crate::panels::open() && !tequila_input::mnk::capturing_rebind()
}

/// Down this long with nobody having told that it was let go, and it is up: its release went to a menu or another window.
const PERDIDA_MS: u64 = 2_000;

/// The reader's key, down since when ([`aperto`]): the window's thread tells of it, the reader's sees one that is held.
pub(super) struct Tecla(AtomicU64);

impl Tecla {
    pub const fn nova() -> Self {
        Self(AtomicU64::new(SOLTA))
    }

    pub fn desce(&self, ms: u64) {
        self.0.store(ms.max(1), Relaxed);
    }

    /// (A press that began elsewhere is none.)
    pub fn sobe(&self, ms: u64) -> Option<Aperto> {
        self.passa(false, ms)
    }

    /// Held long enough by now; `baixa` says whether it is still down.
    pub fn segura(&self, ms: u64, baixa: impl Fn() -> bool) -> Option<Aperto> {
        let desde = self.0.load(Relaxed);
        if desde == SOLTA || desde == CONTADA || ms.saturating_sub(desde) < SEGURA_MS {
            return None;
        }
        if baixa() {
            return self.passa(true, ms);
        }
        // (One just let go is the window's to tell of.)
        if ms.saturating_sub(desde) >= PERDIDA_MS {
            let _ = self.0.compare_exchange(desde, SOLTA, Relaxed, Relaxed);
        }
        None
    }

    fn passa(&self, baixa: bool, ms: u64) -> Option<Aperto> {
        let mut feito = None;
        let _ = self.0.fetch_update(Relaxed, Relaxed, |mut desde| {
            // (Let go since it was looked at.)
            feito = if baixa && desde == SOLTA { None } else { aperto(&mut desde, baixa, ms) };
            Some(desde)
        });
        feito
    }
}

static NA_MAO: Tecla = Tecla::nova();

fn feito(o_que: Option<Aperto>) {
    match o_que {
        Some(Aperto::Toque) if MODO.load(Relaxed) != 0 => {
            if !CALADO.fetch_xor(true, Relaxed) {
                // (At once, however long the reader takes to hear of it.)
                abaixa::lendo(0);
            }
            manda(Evento::Tecla);
        }
        Some(Aperto::Segurou) if le_agora() => manda(Evento::Repete),
        _ => {}
    }
}

/// A message of the game's window that no panel wanted (an open menu wants every key; Alt with it is another message): the reader's key, once a
/// press. The title still gets it. Plain loads for every other message.
pub(crate) fn tecla_da_janela(mensagem: u32, tecla: usize, resto: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_KEYDOWN, WM_KEYUP, WM_SYSKEYUP};
    const JA_ESTAVA: isize = 1 << 30;
    if !matches!(mensagem, WM_KEYDOWN | WM_KEYUP | WM_SYSKEYUP) || !u8::try_from(tecla).is_ok_and(tem_a_tecla) {
        return;
    }
    if mensagem != WM_KEYDOWN {
        feito(NA_MAO.sobe(agora()));
    } else if resto & JA_ESTAVA == 0 && !tequila_input::mnk::capturing_rebind() && !ocupada(tecla as u8) {
        NA_MAO.desce(agora());
    }
}

/// "Ouvir exemplo" in the menu: an invented sentence in the voice chosen.
/// Heard too when the voice was chosen after the start (then only the
/// reader's thread is opened, no hook). Nothing with the reader off.
pub fn exemplo() {
    if MODO.load(Relaxed) == 0 || !oferecido() {
        return;
    }
    abre_fila();
    manda(Evento::Exemplo);
}

// ---- what is said ----

/// A subtitle as it is said, on one line: the title's marks out (a button's
/// mark is said in the reader, by its language: `{botao}`), and what is in
/// square brackets, a sound's description. `None`: nothing to say.
pub(super) fn falavel(texto: &[u8]) -> Option<String> {
    let mut texto = std::str::from_utf8(texto).ok()?.to_owned();
    for marca in ["~INPUT", "~PAD", "~BUTTON", "~KEY"] {
        while let Some(i) = texto.find(marca) {
            // (A mark not closed is no mark.)
            let Some(fim) = texto[i + 1..].find('~') else { break };
            texto.replace_range(i..i + fim + 2, " {botao} ");
        }
    }
    let mut limpo: String = super::limpa(&texto).chars().filter(|c| !c.is_control()).collect();
    while let Some(i) = limpo.find('[') {
        let Some(fim) = limpo[i..].find(']') else { break };
        limpo.replace_range(i..=i + fim, " ");
    }
    let mut limpo = limpo.split_whitespace().collect::<Vec<_>>().join(" ");
    // (The marks around a word left a space before what follows it.)
    for sinal in [".", ",", "!", "?", ";", ":"] {
        limpo = limpo.replace(&format!(" {sinal}"), sinal);
    }
    let so_som = limpo.starts_with('(') && limpo.find(')') == Some(limpo.len() - 1);
    (!so_som && limpo.chars().any(char::is_alphanumeric)).then_some(limpo)
}

/// A line on the screen.
struct Viva {
    n: u32,
    numero: u32,
    desde: u64,
    vista: bool,
}

/// What the reader is told, from what the title shows. No access to the
/// title here: the places of the drawer are given.
#[derive(Default)]
pub(super) struct Roteiro {
    n: u32,
    vivas: Vec<Viva>,
    ultima: Option<(u32, String, u64)>,
    nomes: HashMap<u32, String>,
    objetivo: String,
    /// Lines of speech so far: with a name, with a code alone, with neither.
    pub falas: [u32; 3],
}

impl Roteiro {
    /// The order for a line, or none (nothing to say, or the one just said).
    #[allow(clippy::too_many_arguments)]
    pub fn legenda(&mut self, tipo: Tipo, numero: u32, dura: u32, quem: u32, nome: Option<&[u8]>, texto: &[u8], ms: u64) -> Option<String> {
        if let Some(nome) = nome.and_then(falavel) {
            self.nomes.insert(quem, nome.chars().take(60).collect());
        }
        let texto = falavel(texto)?;
        if self.ultima.as_ref().is_some_and(|(q, t, quando)| *q == quem && *t == texto && ms.saturating_sub(*quando) < REPETIDA_MS) {
            // (Put again under another handle: the line is on the screen while that one is.)
            if let Some(v) = self.vivas.iter_mut().find(|v| v.n == self.n).filter(|_| numero != 0) {
                (v.numero, v.vista) = (numero, false);
            }
            return None;
        }
        self.n += 1;
        if numero != 0 {
            self.vivas.push(Viva { n: self.n, numero, desde: ms, vista: false });
        }
        let tipo = match tipo {
            Tipo::Fala => "fala",
            Tipo::Objetivo => "objetivo",
            Tipo::Ajuda => "ajuda",
        };
        // (A time this long is none: the title takes the line off itself.)
        let dura = if dura > 60_000 { 0 } else { dura };
        let nome = self.nomes.get(&quem).map_or("", String::as_str);
        if tipo == "fala" {
            self.falas[if !nome.is_empty() { 0 } else if quem != 0 { 1 } else { 2 }] += 1;
        }
        let ordem = format!("le\t{}\t{dura}\t{tipo}\t{quem:08x}\t{nome}\t{texto}", self.n);
        self.ultima = Some((quem, texto, ms));
        Some(ordem)
    }

    /// The objective's words now; said when they come or change.
    pub fn objetivo(&mut self, texto: Option<&[u8]>, ms: u64) -> Option<String> {
        let texto = texto.and_then(falavel).unwrap_or_default();
        if texto == self.objetivo {
            return None;
        }
        self.objetivo = texto;
        let texto = std::mem::take(&mut self.objetivo);
        let ordem = if texto.is_empty() { None } else { self.legenda(Tipo::Objetivo, 0, 0, 0, None, texto.as_bytes(), ms) };
        self.objetivo = texto;
        ordem
    }

    /// The lines that left the screen.
    pub fn olha(&mut self, na_tela: Option<[u32; 3]>, ms: u64) -> Vec<(u32, u64)> {
        let mut foram = Vec::new();
        self.vivas.retain_mut(|v| {
            let esta = na_tela.is_some_and(|l| l.contains(&v.numero));
            v.vista |= esta;
            let fica = esta || (!v.vista && ms.saturating_sub(v.desde) < NUNCA_VISTA_MS);
            if !fica {
                foram.push((v.n, ms.saturating_sub(v.desde)));
            }
            fica
        });
        foram
    }

    pub fn esquece(&mut self) {
        self.vivas.clear();
        self.ultima = None;
    }
}

/// The settings as the reader takes them.
fn ajuste() -> String {
    let aparelho = tequila_sound::chosen_output().unwrap_or_default();
    format!(
        "ajuste\t{}\t{}\t{}\t{}\t{}\t{}",
        VOZES[usize::from(MODO.load(Relaxed)).min(VOZES.len() - 1)],
        crate::system::title_language().unwrap_or_default(),
        VELOCIDADE.load(Relaxed),
        VOLUME.load(Relaxed),
        u8::from(CADA_UM.load(Relaxed)),
        aparelho.replace(['\t', '\n', '\r'], " ")
    )
}

// ---- the reader's process ----

struct Leitor {
    filho: Child,
    escreve: ChildStdin,
    vez: u32,
}

impl Leitor {
    fn abre(exe: &std::path::Path, vez: u32) -> std::io::Result<Self> {
        let mut c = Command::new(exe);
        c.arg("--leitor").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        // (Nothing of the engine's own switches, or of a session online, is the reader's business.)
        for (k, _) in std::env::vars_os() {
            if k.to_str().map(str::to_ascii_uppercase).is_some_and(|k| ["LARP_", "TEQUILA_", "SIXM_", "FAVELA_ONLINE"].iter().any(|p| k.starts_with(p))) {
                c.env_remove(&k);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW and BELOW_NORMAL_PRIORITY_CLASS: the voice is made in
            // what the game leaves of the processor (its player raises itself).
            c.creation_flags(0x0800_0000 | 0x0000_4000);
        }
        let mut filho = c.spawn()?;
        let (escreve, le) = (filho.stdin.take(), filho.stdout.take());
        let (Some(escreve), Some(le)) = (escreve, le) else {
            let _ = filho.kill();
            return Err(std::io::Error::other("sem entrada ou saida"));
        };
        let envia = FILA.get().cloned();
        std::thread::Builder::new().name("favela-leitor-ouve".into()).spawn(move || {
            let mut le = BufReader::new(le);
            let mut linha = Vec::new();
            loop {
                linha.clear();
                // (A line longer than any of its own is not its own: read no further.)
                let lido = (&mut le).take(MAIOR_RESPOSTA as u64 + 1).read_until(b'\n', &mut linha);
                if lido.is_err() || linha.is_empty() || linha.len() > MAIOR_RESPOSTA {
                    break;
                }
                if let Some(e) = &envia {
                    let _ = e.send(Evento::Leitor(vez, Some(String::from_utf8_lossy(&linha).trim_end().to_owned())));
                }
            }
            if let Some(e) = &envia {
                let _ = e.send(Evento::Leitor(vez, None));
            }
        })?;
        Ok(Self { filho, escreve, vez })
    }

    fn diz(&mut self, linha: &str) -> bool {
        self.escreve.write_all(format!("{linha}\n").as_bytes()).and_then(|()| self.escreve.flush()).is_ok()
    }

    /// Its input closed, it ends by itself; one that does not is ended.
    fn fecha(self) {
        let Self { mut filho, escreve, .. } = self;
        drop(escreve);
        for _ in 0..20 {
            if !matches!(filho.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = filho.kill();
        let _ = filho.wait();
    }
}

/// The reader's thread, once.
fn abre_fila() {
    if FILA.get().is_some() {
        return;
    }
    let (envia, recebe) = sync_channel(128);
    if FILA.set(envia).is_ok()
        && let Err(e) = std::thread::Builder::new().name("favela-leitor".into()).spawn(move || trabalha(&recebe))
    {
        tracing::warn!("leitor de legendas: a thread nao abriu ({e}): nada e lido");
    }
}

/// The hooks could not be placed: the menu says so.
pub(super) fn recusa() {
    RECUSADO.store(true, Relaxed);
}

/// The hooks are in: starts the reader's thread.
pub(super) fn comeca() {
    abre_fila();
    GANCHOS.store(true, Relaxed);
    let i = inicio();
    tracing::info!(
        sonda = i.sonda,
        voz = VOZES[usize::from(i.voz)],
        leitor = i.exe.is_some(),
        "leitor de legendas: ganchos postos (subtitle_reader, LARP_LEITOR ou LARP_LEGENDA_SONDA)"
    );
}

static PAUSADO: AtomicBool = AtomicBool::new(false);

/// A frame is over (on the thread that ends them, which asks the game for its pause anyway): whether the game is paused, for the reader's thread.
/// That one does not look itself, for the game may be taking the tables of its screens down just then. One load with the reader off.
pub(crate) fn quadro() {
    if GANCHOS.load(Relaxed) {
        PAUSADO.store(tequila_input::paused(), Relaxed);
    }
}

fn pausado() -> bool {
    PAUSADO.load(Relaxed)
}

fn trabalha(recebe: &Receiver<Evento>) {
    let i = inicio();
    let mut roteiro = Roteiro::default();
    let mut leitor: Option<Leitor> = None;
    let (mut vez, mut quedas, mut desistiu) = (0u32, Vec::<u64>::new(), None::<u8>);
    let (mut ajustado, mut em_pausa, mut perdidos) = (String::new(), false, 0);
    loop {
        // (40 ms with a voice chosen: whether the reader's key is held is seen in this turn too.)
        let espera = if roteiro.vivas.is_empty() && MODO.load(Relaxed) == 0 { 200 } else { 40 };
        let mut evento = match recebe.recv_timeout(Duration::from_millis(espera)) {
            Ok(e) => Some(e),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let ms = agora();
        // (Whoever writes the settings file, the launcher or a menu, is heard here.)
        ajustes::rele(ms);
        feito(NA_MAO.segura(ms, || em_baixo(TECLA.load(Relaxed))));
        let modo = MODO.load(Relaxed);
        let mut ordens: Vec<String> = Vec::new();

        // The reader: open while a voice is chosen, closed with it off. One
        // that keeps ending is left alone until another voice is chosen.
        if desistiu.is_some_and(|m| m != modo) {
            (desistiu, quedas) = (None, Vec::new());
        }
        if modo == 0 {
            if let Some(l) = leitor.take() {
                abaixa::lendo(0);
                SITUACAO.store(Situacao::Nada as u8, Relaxed);
                l.fecha();
            }
        } else if leitor.is_none()
            && desistiu.is_none()
            && let Some(exe) = &i.exe
        {
            vez += 1;
            match Leitor::abre(exe, vez) {
                Ok(l) => {
                    leitor = Some(l);
                    ordens.push("favela-leitor\t1".to_owned());
                    ajustado.clear();
                    em_pausa = false;
                }
                Err(e) => {
                    desistiu = Some(modo);
                    SITUACAO.store(Situacao::Parou as u8, Relaxed);
                    tracing::warn!("leitor de legendas: o programa do lancador nao abriu ({e})");
                }
            }
        }
        if leitor.is_some() {
            let novo = ajuste();
            if novo != ajustado {
                ordens.push(novo.clone());
                ajustado = novo;
            }
        }
        // (With the menu open the game is paused too, but the sample must be heard: the reader says a `diz` in a pause.)
        let pausa = pausado();
        if pausa != em_pausa {
            em_pausa = pausa;
            ordens.push(format!("pausa\t{}", u8::from(pausa)));
            if pausa {
                abaixa::lendo(0);
            }
        }

        while let Some(e) = evento {
            match e {
                Evento::Legenda { tipo, numero, dura, quem, nome, texto, ms } => {
                    if i.sonda {
                        registra(tipo, numero, dura, quem, nome.as_deref(), &texto);
                    }
                    if let Some(o) = roteiro.legenda(tipo, numero, dura, quem, nome.as_deref(), &texto, ms) {
                        if tipo == Tipo::Fala {
                            conta_falas(roteiro.falas);
                        }
                        if le_agora() {
                            ordens.push(o);
                        }
                    }
                }
                Evento::Tecla => {
                    let calado = CALADO.load(Relaxed);
                    if calado {
                        abaixa::lendo(0);
                        roteiro.esquece();
                        ordens.push("cala".to_owned());
                    }
                    ordens.push(format!("diz\t{}", if calado { "desligada" } else { "ligada" }));
                }
                Evento::Repete => ordens.push("repete".to_owned()),
                Evento::Exemplo => ordens.push("diz\texemplo".to_owned()),
                Evento::Leitor(de, linha) if leitor.as_ref().is_some_and(|l| l.vez == de) => match linha {
                    Some(l) => ouve(&l, em_pausa),
                    None => {
                        abaixa::lendo(0);
                        if let Some(l) = leitor.take() {
                            l.fecha();
                        }
                        quedas.retain(|&t| ms.saturating_sub(t) < QUEDAS_MS);
                        quedas.push(ms);
                        tracing::warn!(vezes = quedas.len(), "leitor de legendas: o leitor terminou sozinho");
                        if quedas.len() >= QUEDAS {
                            desistiu = Some(modo);
                            SITUACAO.store(Situacao::Parou as u8, Relaxed);
                        }
                    }
                },
                Evento::Leitor(..) => {}
            }
            evento = recebe.try_recv().ok();
        }

        if !roteiro.vivas.is_empty() {
            for (n, durou) in roteiro.olha(legenda::na_tela(), ms) {
                if i.sonda {
                    tracing::info!(n, durou_ms = durou, sons = %sonda_dos_grupos(), "legenda sonda: saiu da tela");
                }
                ordens.push(format!("fim\t{n}"));
            }
        }
        if ((le_agora() && QUAIS.load(Relaxed) >= 1) || i.sonda)
            && !pausa
            && let Some(o) = legenda::objetivo().and_then(|t| roteiro.objetivo(t.as_deref(), ms))
        {
            if i.sonda {
                tracing::info!(letras = o.rsplit('\t').next().map_or(0, |t| t.chars().count()), "legenda sonda: objetivo");
            }
            if le_agora() && QUAIS.load(Relaxed) >= 1 {
                ordens.push(o);
            }
        }

        if let Some(l) = leitor.as_mut() {
            // (One that no longer listens ends its output too: told by it.)
            let _ = ordens.iter().all(|o| l.diz(o));
        }
        let n = PERDIDOS.load(Relaxed);
        if n != perdidos {
            perdidos = n;
            tracing::warn!(total = n, "leitor de legendas: fila cheia, linhas nao lidas");
        }
    }
}

/// How many lines of speech came with a speaker's name, with only the code
/// of one, and with neither: at the tenth, then at every fiftieth. No name,
/// no text.
fn conta_falas([com_nome, so_codigo, sem_quem]: [u32; 3]) {
    let falas = com_nome + so_codigo + sem_quem;
    if falas == 10 || falas % 50 == 0 {
        tracing::info!(falas, com_nome, so_codigo, sem_quem, "leitor de legendas: quem falou nas linhas ate aqui");
    }
}

/// A line of the reader's.
fn ouve(linha: &str, em_pausa: bool) {
    let campos: Vec<&str> = linha.split('\t').collect();
    match campos[..] {
        ["pronto", ref voz @ ..] => {
            SITUACAO.store(Situacao::Pronto as u8, Relaxed);
            // (Said when it is not the one last said: a reader opened again answers the same.)
            static DITA: AtomicU8 = AtomicU8::new(u8::MAX);
            let voz = voz.first().and_then(|v| VOZES.iter().position(|w| w == v)).unwrap_or(0);
            if DITA.swap(voz as u8, Relaxed) != voz as u8 {
                let voz = if voz == 0 { "outra" } else { VOZES[voz] };
                tracing::info!(voz, "leitor de legendas: voz pronta");
            }
        }
        ["comeca", _, dura] if !em_pausa => {
            let dura = dura.parse::<u64>().unwrap_or(0).min(60_000);
            abaixa::lendo(if dura == 0 { 0 } else { agora() + dura + FOLGA_MS });
        }
        ["acaba", ..] => abaixa::lendo(0),
        ["aviso", codigo] => {
            if let Some((s, ..)) = SITUACOES.iter().find(|s| !s.1.is_empty() && s.1 == codigo)
                && SITUACAO.swap(*s as u8, Relaxed) != *s as u8
            {
                tracing::warn!(aviso = ?s, "leitor de legendas: aviso do leitor");
            }
        }
        _ => {}
    }
}

// ---- the probe ----

/// Never the text, only its length; the name only as whether there is one.
fn registra(tipo: Tipo, numero: u32, dura: u32, quem: u32, nome: Option<&[u8]>, texto: &[u8]) {
    static LINHAS: AtomicU32 = AtomicU32::new(0);
    if LINHAS.fetch_add(1, Relaxed) >= 20_000 {
        return;
    }
    tracing::info!(
        tipo = ?tipo,
        numero,
        dura_ms = dura,
        quem = format_args!("{quem:08x}"),
        nome_novo = nome.is_some(),
        letras = String::from_utf8_lossy(texto).chars().count(),
        lidas = falavel(texto).map_or(0, |t| t.chars().count()),
        pausa = pausado(),
        "legenda sonda: apareceu"
    );
}

/// The mix groups heard since the last line, by their hashes: which of them
/// carries a cutscene's voices is not known (only `Speech` and the calls' are
/// turned down).
static SONS: [(AtomicU32, AtomicU32); 64] = [const { (AtomicU32::new(0), AtomicU32::new(0)) }; 64];

/// Whether the probe looks at every mix group, not the voices' alone.
pub fn sonda() -> bool {
    GANCHOS.load(Relaxed) && inicio().sonda
}

/// The probe's look at one frame of mix group `hash` (the mixer's thread only).
pub fn sonda_grupo(hash: u32, canais: &[&mut [f32]]) {
    if hash == 0 {
        return;
    }
    let alto = canais.iter().flat_map(|c| c.iter()).fold(0f32, |m, s| m.max(s.abs()));
    for (quem, pico) in &SONS {
        let q = quem.load(Relaxed);
        if q == 0 {
            quem.store(hash, Relaxed);
        }
        if q == 0 || q == hash {
            if alto > f32::from_bits(pico.load(Relaxed)) {
                pico.store(alto.to_bits(), Relaxed);
            }
            return;
        }
    }
}

fn sonda_dos_grupos() -> String {
    let mut sons: Vec<(u32, f32)> =
        SONS.iter().map(|(q, p)| (q.load(Relaxed), f32::from_bits(p.swap(0, Relaxed)))).filter(|s| s.0 != 0 && s.1 > 0.002).collect();
    sons.sort_by(|a, b| b.1.total_cmp(&a.1));
    sons.iter().take(6).map(|(q, p)| format!("{q:08x}={p:.3}")).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
pub(super) mod prova {
    //! For [`super::super::tests`].
    pub(in crate::voz) use super::{Inicio, SITUACOES, numero};
    impl Inicio {
        pub fn partes(&self) -> (bool, u8, bool) {
            (self.sonda, self.voz, self.exe.is_some())
        }
        pub fn novo(var: impl Fn(&str) -> Option<String>, ajuste: Option<&str>, existe: bool) -> Self {
            Self::de(var, ajuste, |_| existe)
        }
    }
}
