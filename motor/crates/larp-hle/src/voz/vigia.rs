//! The lines alive, from what the hooks saw and the state of their sounds:
//! which one is heard, for how long, with which text. Decides when a voice of
//! ours plays and which lines are asked of the launcher. No access to the
//! title here: the state's reader and the mixer are given.

use std::collections::{HashSet, VecDeque};

use larp_gpu::achievements::json::quote;

use super::mesa::{COMECO_MS, Pede};
use super::pacote::{Audio, sha256};
use super::{FalaVista, Falante, MORTO, chaves};

/// A line whose end is not seen is let go after this.
const VIDA_MS: u64 = 120_000;
/// A line that ended is kept this long for a text that comes late.
const GUARDA_MS: u64 = 5_000;
/// A frame's loudness counts for a tick this long.
const ALTO_MS: u64 = 25;
/// The most texts kept for a line not seen yet.
const SOLTOS: usize = 32;
/// The probe's most lines in a run.
const LINHAS: u32 = 20_000;

/// A line to be made: text and length known.
#[derive(Debug, PartialEq)]
pub struct Pedido {
    pub id: String,
    pub rotulo: String,
    pub texto: String,
    /// Who says it (`super::Falante::personagem`); empty: not known.
    pub personagem: String,
    pub original_ms: u64,
}

impl Pedido {
    /// The line of `falas.jsonl` (`super::lista`).
    pub fn json(&self) -> String {
        format!(
            r#"{{"id":{},"rotulo":{},"texto":{},"personagem":{},"duracao_original_ms":{}}}"#,
            quote(&self.id),
            quote(&self.rotulo),
            quote(&self.texto),
            quote(&self.personagem),
            self.original_ms
        )
    }
}

/// A subtitle without the title's marks (`~..~`, `<..>`), on one line.
pub fn limpa(texto: &str) -> String {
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

struct Viva {
    id: String,
    rotulo: String,
    chaves: [u32; 4],
    som: usize,
    dono: usize,
    nasceu: u64,
    estado: u32,
    estados: Vec<(u64, u32)>,
    /// When it alone was first and last heard.
    ouvida: Option<(u64, u64)>,
    /// Heard together with another, or after a sound not its own: its length
    /// is not known and no voice of ours plays.
    misturada: bool,
    unica: bool,
    morreu: Option<u64>,
    /// The text's length, which key it had, and when it came (from the line's start).
    letras: Option<(u32, usize, i64)>,
    texto: Option<String>,
    audio: Option<Audio>,
    /// The subtitle is not the one the voice was made from.
    outro_texto: bool,
    ordem: Option<u32>,
    parada: bool,
    tocou: bool,
    rota: u32,
    falante: Falante,
    campos: [u32; 24],
    texto_antes: Option<u64>,
}

impl Viva {
    fn duracao(&self) -> Option<u64> {
        self.ouvida.filter(|_| !self.misturada).map(|(de, ate)| ate - de).filter(|&d| d > 0)
    }
}

pub struct Vigia {
    tocando: Option<u32>,
    sonda: bool,
    vivas: Vec<Viva>,
    /// Texts that came before their line did: the title may look one up
    /// inside its play of the line, which is told of after it.
    soltos: VecDeque<(u32, u32, Option<Box<[u8]>>, u64)>,
    ordem: u32,
    era_alto: bool,
    linhas: u32,
    pedidas: HashSet<(String, String)>,
}

impl Vigia {
    pub fn novo(tocando: Option<u32>, sonda: bool) -> Self {
        Self { tocando, sonda, vivas: Vec::new(), soltos: VecDeque::new(), ordem: 0, era_alto: false, linhas: 0, pedidas: HashSet::new() }
    }

    pub fn vazia(&self) -> bool {
        self.vivas.is_empty()
    }

    pub(super) fn fala(&mut self, f: &FalaVista, id: String, rotulo: String, audio: Option<Audio>) {
        // (The title may play a line again while its sound is pending.)
        if self.vivas.iter().any(|v| v.morreu.is_none() && v.som == f.som && v.dono == f.dono && v.id == id && v.rotulo == rotulo) {
            return;
        }
        self.vivas.push(Viva {
            chaves: chaves([&id, &rotulo]),
            id,
            rotulo,
            som: f.som,
            dono: f.dono,
            nasceu: f.ms,
            estado: u32::MAX,
            estados: Vec::new(),
            ouvida: None,
            misturada: false,
            unica: false,
            morreu: None,
            letras: None,
            texto: None,
            audio,
            outro_texto: false,
            ordem: None,
            parada: false,
            tocou: false,
            rota: f.rota,
            falante: f.falante,
            campos: f.campos,
            texto_antes: f.texto_antes,
        });
        self.soltos.retain(|&(.., ms)| f.ms.saturating_sub(ms) < GUARDA_MS);
        let deles = self.vivas.last().map_or([0; 4], |v| v.chaves);
        if let Some(i) = self.soltos.iter().position(|(c, ..)| deles.contains(c))
            && let Some((chave, letras, texto, ms)) = self.soltos.remove(i)
        {
            self.texto(chave, letras, texto.as_deref(), ms);
        }
    }

    pub fn texto(&mut self, chave: u32, letras: u32, texto: Option<&[u8]>, ms: u64) {
        // (The newest line of that key.)
        for v in self.vivas.iter_mut().rev() {
            if let Some(qual) = v.chaves.iter().position(|&c| c != 0 && c == chave) {
                if v.letras.is_none() {
                    v.letras = Some((letras, qual, ms as i64 - v.nasceu as i64));
                    v.texto = texto.and_then(|t| std::str::from_utf8(t).ok()).map(limpa).filter(|t| !t.is_empty());
                    // (A voice made from another text than this one: English.)
                    v.outro_texto = v.texto.as_ref().zip(v.audio.as_ref()).is_some_and(|(t, a)| sha256(t.as_bytes()).as_ref() != Some(&a.texto));
                }
                return;
            }
        }
        if self.soltos.len() >= SOLTOS {
            self.soltos.pop_front();
        }
        self.soltos.push_back((chave, letras, texto.map(Into::into), ms));
    }

    /// Every 10 ms while a line is alive. `alto`: when a speech group last
    /// sounded; `le`: a sound's state and owner. Returns the lines to ask for.
    pub fn tique(&mut self, ms: u64, alto: Option<u64>, le: &dyn Fn(usize) -> Option<(u32, usize)>, mesa: &dyn Pede) -> Vec<Pedido> {
        for v in self.vivas.iter_mut().filter(|v| v.morreu.is_none()) {
            // (A sound that went to another owner is no longer this line's.)
            let estado = le(v.som).filter(|&(_, dono)| dono == v.dono).map_or(MORTO, |(e, _)| e);
            if estado != v.estado {
                v.estado = estado;
                if v.estados.len() < 16 {
                    v.estados.push((ms.saturating_sub(v.nasceu), estado));
                }
            }
            if estado == MORTO || ms.saturating_sub(v.nasceu) > VIDA_MS {
                v.morreu = Some(ms);
            }
        }
        let alto = alto.filter(|&t| ms.saturating_sub(t) <= ALTO_MS);
        let (tocando, era_alto) = (self.tocando, self.era_alto);
        let soa = |v: &Viva| v.morreu.is_none() && tocando.is_none_or(|t| v.estado == t);
        let quantas = self.vivas.iter().filter(|v| soa(v)).count();
        for v in &mut self.vivas {
            let esta_soa = soa(v);
            let unica = esta_soa && quantas == 1;
            if unica && !v.unica && era_alto && alto.is_some() {
                // The sound was there before this line was alone in it.
                v.misturada = true;
            }
            v.unica = unica;
            if let Some(t) = alto.filter(|_| esta_soa) {
                if unica {
                    v.ouvida = Some((v.ouvida.map_or(t, |(de, _)| de), t));
                } else {
                    v.misturada = true;
                }
            }
            match v.ordem {
                None => {
                    let cedo = v.ouvida.is_none_or(|(de, _)| ms.saturating_sub(de) <= COMECO_MS);
                    if unica
                        && cedo
                        && !v.misturada
                        && !v.outro_texto
                        && let Some(audio) = &v.audio
                    {
                        self.ordem += 1;
                        v.ordem = Some(self.ordem);
                        mesa.prepara(self.ordem, audio.som.clone());
                    }
                }
                Some(ordem) => {
                    if !v.tocou && mesa.comecou() == ordem {
                        v.tocou = true;
                        tracing::info!(target: "larp_gpu::host", id = %v.id, "voz por IA: fala tocada em portugues");
                    }
                    if (!unica || v.outro_texto) && !v.parada {
                        v.parada = true;
                        mesa.para(ordem);
                    }
                }
            }
            if self.sonda && v.morreu == Some(ms) && self.linhas < LINHAS {
                self.linhas += 1;
                registra(v, ms);
            }
        }
        self.era_alto = alto.is_some();
        let mut pedidos = Vec::new();
        for v in self.vivas.iter_mut().filter(|v| v.morreu.is_some() && v.audio.is_none()) {
            if let (Some(original_ms), Some(texto)) = (v.duracao(), v.texto.take())
                && self.pedidas.insert((v.id.clone(), v.rotulo.clone()))
            {
                pedidos.push(Pedido { id: v.id.clone(), rotulo: v.rotulo.clone(), texto, personagem: v.falante.personagem(), original_ms });
            }
        }
        let sonda = self.sonda && self.linhas < LINHAS;
        self.vivas.retain(|v| {
            let Some(fim) = v.morreu.filter(|&t| ms.saturating_sub(t) >= GUARDA_MS) else {
                return true;
            };
            // (A text that came after the line's own log line.)
            if let Some((letras, qual, apos)) = v.letras.filter(|&(.., apos)| sonda && v.nasceu as i64 + apos > fim as i64) {
                tracing::info!(
                    target: "larp_gpu::host",
                    id = %v.id,
                    texto_letras = letras,
                    texto_chave = CHAVES[qual],
                    texto_apos_ms = apos,
                    "voz sonda: texto depois do fim da fala"
                );
            }
            false
        });
        pedidos
    }
}

/// Which hash of which name a text's key was.
const CHAVES: [&str; 4] = ["nome1", "nome1 minusculo", "nome2", "nome2 minusculo"];

/// The probe's line: never the text, only its length.
fn registra(v: &Viva, ms: u64) {
    let personagem = if v.falante.voz().is_some() { v.falante.personagem() } else { "desconhecido".to_owned() };
    tracing::info!(
        target: "larp_gpu::host",
        id = %v.id,
        rotulo = %v.rotulo,
        personagem = %personagem,
        entidade = format_args!("{:#x}", v.falante.entidade),
        vozes = format_args!("{:08x?}", v.falante.vozes),
        voz_usada = format_args!("{:08x}", v.falante.usada),
        duracao_ms = ?v.duracao(),
        vida_ms = ms.saturating_sub(v.nasceu),
        som_apos_ms = ?v.ouvida.map(|(de, _)| de as i64 - v.nasceu as i64),
        misturada = v.misturada,
        texto_letras = ?v.letras.map(|(n, ..)| n),
        texto_chave = v.letras.map_or("nenhuma", |(_, qual, _)| CHAVES[qual]),
        texto_apos_ms = ?v.letras.map(|(.., t)| t),
        texto_pedido_antes_ms = ?v.texto_antes,
        estados = ?v.estados,
        rota = format_args!("{:#010x}", v.rota),
        campos = format_args!("{:x?}", v.campos),
        "voz sonda: fala"
    );
}
