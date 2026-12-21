//! The voices made on this PC by the launcher, its contract with this engine
//! (`docs\VOZ-IA.md` there): `voz-ia.jsonl` in the player's folder
//! (`%LOCALAPPDATA%\FAVELA\voz-ia`) and the sounds in
//! `falas\<2 hex>\<sha256>.<codec>`.
//!
//! ```json
//! {"formato":1,"tipo":"voz-ia-local","idioma":"pt-BR","voz_sintetica":true,"voz_clonada":false,"jogo":"<that of falas.jsonl>"}
//! {"id":"..","rotulo":"..","arquivo":"falas/ab/ab...wav","codec":"wav","sha256":"ab..","duracao_ms":1900,
//!  "duracao_original_ms":2100,"texto_sha256":"..","receita":".."}
//! ```
//!
//! The launcher adds lines to it while it makes voices; the last of a line
//! wins. A file is Ogg Opus or 16-bit PCM WAV at 48 kHz, mono or stereo. One
//! that is missing, changed or longer than the line it stands for leaves that
//! line in English. A dubbing by people (`voz.json`, signed) is another thing
//! and is not read here.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use larp_gpu::achievements::json::{self, Value};

/// The longest line of the list, and the most of them.
const MAIOR_LINHA: usize = 16 << 10;
const MAIS_FALAS: usize = 2_000_000;
const RUIM: &str = "voz-ia.jsonl nao foi lido";
const MAIOR_FALA: u64 = 16 << 20;
/// The longest voice: 60 s.
const MAIS_AMOSTRAS: usize = 60 * 48_000;
/// Voices kept decoded (a conversation's lines come queued).
const GUARDADAS: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub struct Entrada {
    sha256: String,
    ext: &'static str,
    original_ms: u64,
    /// The sum of the text it was made from.
    texto: String,
}

/// A line's voice, and the sum of the text it says.
#[derive(Debug, Clone)]
pub struct Audio {
    pub som: Arc<[f32]>,
    pub texto: String,
}

pub struct Pacote {
    pasta: PathBuf,
    motor: String,
    de: Option<(SystemTime, u64)>,
    /// The first line of the list read, and up to where it was read.
    cabeca: String,
    lido: u64,
    falas: HashMap<(String, String), Entrada>,
    guardadas: Vec<(String, Arc<[f32]>)>,
}

/// Why the list that begins with `linha` is not for the title `motor`.
pub fn recusa(linha: &str, motor: &str) -> Option<&'static str> {
    let Some(v) = json::parse(linha.trim()) else {
        return Some("a primeira linha nao e JSON");
    };
    let diz = |k: &str| v.get(k).and_then(Value::as_str);
    let e = |k: &str| v.get(k).and_then(Value::as_bool);
    if v.get("formato").and_then(Value::as_f64) != Some(1.0) {
        return Some("formato desconhecido");
    }
    if diz("tipo") != Some("voz-ia-local") || e("voz_sintetica") != Some(true) {
        return Some("nao e um pacote de voz por IA feito neste PC");
    }
    // (A copy of a person's voice is never played.)
    if e("voz_clonada") != Some(false) {
        return Some("voz clonada");
    }
    if diz("idioma") != Some("pt-BR") {
        return Some("outro idioma");
    }
    (diz("jogo") != Some(motor)).then_some("feito para outra versao do jogo")
}

/// A lower-case SHA-256 in hex, and nothing else.
fn soma(v: &str) -> Option<String> {
    (v.len() == 64 && v.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then(|| v.to_owned())
}

/// A line of the list; its file can only be the one its hash names.
pub fn entrada(linha: &str) -> Option<((String, String), Entrada)> {
    let v = json::parse(linha.trim())?;
    let diz = |k: &str| v.get(k).and_then(Value::as_str);
    let sha256 = soma(diz("sha256")?)?;
    let ext = ["opus", "wav"].into_iter().find(|e| diz("codec") == Some(e))?;
    if diz("arquivo")? != format!("falas/{}/{sha256}.{ext}", &sha256[..2]) {
        return None;
    }
    // (0: the original's time is not known, and no voice is known to fit.)
    let original_ms = v.get("duracao_original_ms").and_then(Value::as_f64).filter(|d| (0.0..=60_000.0).contains(d))? as u64;
    let texto = soma(diz("texto_sha256")?)?;
    Some(((diz("id")?.to_owned(), diz("rotulo")?.to_owned()), Entrada { sha256, ext, original_ms, texto }))
}

impl Pacote {
    pub fn novo(pasta: PathBuf, motor: String) -> Self {
        Self { pasta, motor, de: None, cabeca: String::new(), lido: 0, falas: HashMap::new(), guardadas: Vec::new() }
    }

    /// Reads what the list gained since the last time, or all of it if it is
    /// another one.
    pub fn rele(&mut self) {
        let em = self.pasta.join("voz-ia.jsonl");
        let de = std::fs::metadata(&em).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        if de == self.de {
            return;
        }
        self.de = de;
        let antes = self.falas.len();
        let r = if de.is_some() { self.le(&em) } else { Err("a lista sumiu") };
        match r {
            Ok(()) if antes == 0 && !self.falas.is_empty() => {
                tracing::info!(target: "larp_gpu::host", falas = self.falas.len(), "voz por IA: pacote lido");
            }
            Ok(()) => {}
            Err(porque) => {
                if porque == RUIM {
                    // (Held for a moment by who writes it: again next time.)
                    self.de = None;
                }
                self.cabeca.clear();
                self.falas.clear();
                tracing::warn!(target: "larp_gpu::host", "voz por IA: pacote recusado ({porque}): falas em ingles");
            }
        }
    }

    fn le(&mut self, em: &Path) -> Result<(), &'static str> {
        let mut f = BufReader::new(std::fs::File::open(em).map_err(|_| RUIM)?);
        let tamanho = f.get_ref().metadata().map_err(|_| RUIM)?.len();
        let mut linha = Vec::new();
        let n = linha_inteira(&mut f, &mut linha).map_err(|_| RUIM)?.ok_or("a primeira linha esta cortada")?;
        let cabeca = String::from_utf8(linha.clone()).map_err(|_| RUIM)?;
        if cabeca != self.cabeca || tamanho < self.lido {
            if let Some(porque) = recusa(&cabeca, &self.motor) {
                return Err(porque);
            }
            self.falas.clear();
            (self.cabeca, self.lido) = (cabeca, n);
        }
        f.seek(SeekFrom::Start(self.lido)).map_err(|_| RUIM)?;
        // (One still being written, with no end yet, is left for the next time.)
        while let Some(n) = linha_inteira(&mut f, &mut linha).map_err(|_| RUIM)? {
            self.lido += n;
            if let Some((qual, e)) = std::str::from_utf8(&linha).ok().and_then(entrada)
                && (self.falas.len() < MAIS_FALAS || self.falas.contains_key(&qual))
            {
                self.falas.insert(qual, e);
            }
        }
        Ok(())
    }

    /// The line's voice, checked and decoded; `None` leaves it in English.
    pub fn fala(&mut self, id: &str, rotulo: &str) -> Option<Audio> {
        let e = self.falas.get(&(id.to_owned(), rotulo.to_owned()))?;
        let cabe = |a: &[f32]| !a.is_empty() && a.len() as u64 <= e.original_ms * 48;
        let da = |som: Arc<[f32]>| Audio { som, texto: e.texto.clone() };
        if let Some((_, a)) = self.guardadas.iter().find(|(s, _)| *s == e.sha256) {
            return Some(a.clone()).filter(|a| cabe(a)).map(da);
        }
        let em = self.pasta.join("falas").join(&e.sha256[..2]).join(format!("{}.{}", e.sha256, e.ext));
        let lida = std::fs::metadata(&em)
            .map_err(|_| "o arquivo falta")
            .and_then(|m| if m.len() > MAIOR_FALA { Err("grande demais") } else { std::fs::read(&em).map_err(|_| "nao foi lido") })
            .and_then(|b| if sha256(&b).as_ref() == Some(&e.sha256) { Ok(b) } else { Err("o arquivo mudou") })
            .and_then(|b| if e.ext == "opus" { opus(&b) } else { wav(&b) })
            .and_then(|a| if cabe(&a) { Ok(a) } else { Err("mais longa que a original") });
        match lida {
            Ok(a) => {
                let a: Arc<[f32]> = a.into();
                // (One the mixer still holds stays, so that it never frees one.)
                if self.guardadas.len() >= GUARDADAS
                    && let Some(i) = self.guardadas.iter().position(|(_, a)| Arc::strong_count(a) == 1)
                {
                    self.guardadas.remove(i);
                }
                self.guardadas.push((e.sha256.clone(), a.clone()));
                Some(da(a))
            }
            Err(porque) => {
                tracing::warn!(target: "larp_gpu::host", id, "voz por IA: fala em ingles: {porque}");
                None
            }
        }
    }
}

/// The next line, with its end, into `linha`, and how many bytes it took
/// (a line past [`MAIOR_LINHA`] comes empty); `None` without an end.
fn linha_inteira(f: &mut impl BufRead, linha: &mut Vec<u8>) -> std::io::Result<Option<u64>> {
    linha.clear();
    let (mut n, mut longa) = (0u64, false);
    loop {
        let b = f.fill_buf()?;
        if b.is_empty() {
            return Ok(None);
        }
        let fim = b.iter().position(|&c| c == b'\n');
        let parte = &b[..fim.map_or(b.len(), |i| i + 1)];
        longa |= linha.len() + parte.len() > MAIOR_LINHA;
        if !longa {
            linha.extend_from_slice(parte);
        }
        let usados = parte.len();
        f.consume(usados);
        n += usados as u64;
        if fim.is_some() {
            if longa {
                linha.clear();
            }
            return Ok(Some(n));
        }
    }
}

/// The SHA-256 of `bytes` in lower-case hex (Windows' own).
#[cfg(windows)]
pub fn sha256(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut d = [0u8; 32];
    let n = u32::try_from(bytes.len()).ok()?;
    // SAFETY: the SHA-256 pseudo-handle, `n` bytes to read and 32 to write.
    let r = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, bytes.as_ptr(), n, d.as_mut_ptr(), 32) };
    (r == 0).then(|| d.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(not(windows))]
pub fn sha256(_: &[u8]) -> Option<String> {
    None
}

/// Frames of `canais` channels made one.
fn mono(amostras: impl Iterator<Item = f32>, canais: usize) -> Vec<f32> {
    let todas: Vec<f32> = amostras.map(|s| if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 }).collect();
    todas.chunks_exact(canais).map(|f| f.iter().sum::<f32>() / canais as f32).collect()
}

fn opus(bytes: &[u8]) -> Result<Vec<f32>, &'static str> {
    const RUIM: &str = "Opus ilegivel";
    let mut le = opus_pure::OggOpusReader::new(bytes).map_err(|_| RUIM)?;
    let mut decoder = le.head().decoder(48_000).map_err(|_| RUIM)?;
    let canais = decoder.channels();
    let mut corte = opus_pure::Trim::new(le.head(), 48_000, canais).map_err(|_| RUIM)?;
    let (mut pcm, mut saida) = (vec![0f32; 5760 * canais], Vec::new());
    while let Some(p) = le.read_packet().map_err(|_| RUIM)? {
        let n = decoder.decode(&p.data, 5760, &mut pcm).map_err(|_| RUIM)?;
        saida.extend_from_slice(corte.keep(&p, &pcm[..n * canais]));
        if saida.len() > MAIS_AMOSTRAS * canais {
            return Err("mais de 60 s");
        }
    }
    Ok(mono(saida.into_iter(), canais))
}

fn wav(b: &[u8]) -> Result<Vec<f32>, &'static str> {
    const RUIM: &str = "WAV ilegivel (esperado PCM de 16 bits a 48000)";
    if b.get(..4) != Some(b"RIFF") || b.get(8..12) != Some(b"WAVE") {
        return Err(RUIM);
    }
    let (mut resto, mut canais) = (&b[12..], None);
    while resto.len() >= 8 {
        let n = u32::from_le_bytes([resto[4], resto[5], resto[6], resto[7]]) as usize;
        let corpo = resto.get(8..8usize.saturating_add(n)).ok_or(RUIM)?;
        match &resto[..4] {
            b"fmt " if n >= 16 => {
                let u16_em = |i: usize| u16::from_le_bytes([corpo[i], corpo[i + 1]]);
                let taxa = u32::from_le_bytes([corpo[4], corpo[5], corpo[6], corpo[7]]);
                if u16_em(0) != 1 || taxa != 48_000 || u16_em(14) != 16 || !(1..=2).contains(&u16_em(2)) {
                    return Err(RUIM);
                }
                canais = Some(usize::from(u16_em(2)));
            }
            b"data" => {
                let canais = canais.ok_or(RUIM)?;
                if n / 2 > MAIS_AMOSTRAS * canais {
                    return Err("mais de 60 s");
                }
                return Ok(mono(corpo.chunks_exact(2).map(|s| f32::from(i16::from_le_bytes([s[0], s[1]])) / 32768.0), canais));
            }
            _ => {}
        }
        resto = resto.get(8 + n + (n & 1)..).unwrap_or_default();
    }
    Err(RUIM)
}
