//! The lines asked of the launcher, which makes the voices: `falas.jsonl` in
//! the player's folder, its contract with the launcher (`docs\VOZ-IA.md`
//! there). This engine only adds to it; the launcher reads it when its window
//! is opened, so the game may be closed by then.
//!
//! ```json
//! {"formato":1,"tipo":"voz-ia-falas","idioma":"pt-BR","jogo":"<the title's hash, 16 digits>"}
//! {"id":"..","rotulo":"..","texto":"..","personagem":"voz_1a2b3c4d","duracao_original_ms":2100}
//! ```
//!
//! The text of the subtitles and nothing else: no sound. The file stays on
//! this PC, in no log and no report.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use larp_gpu::achievements::json::{self, Value};

use super::vigia::Pedido;

/// What the launcher takes: names of these, and texts up to this long.
const MAIOR_NOME: usize = 96;
const MAIOR_TEXTO: usize = 1000;

pub struct Lista(SyncSender<Pedido>);

impl Lista {
    /// Leaves the line for the file's thread; a full queue drops it (it is
    /// noted in another run).
    pub fn pede(&self, p: Pedido) {
        let _ = self.0.try_send(p);
    }
}

pub fn abre(pasta: &Path, motor: &str) -> Option<Lista> {
    let (envia, recebe) = sync_channel(512);
    let (pasta, motor) = (pasta.to_owned(), motor.to_owned());
    std::thread::Builder::new().name("favela-voz-lista".into()).spawn(move || escreve(&pasta, &motor, &recebe)).ok()?;
    Some(Lista(envia))
}

fn escreve(pasta: &Path, motor: &str, recebe: &Receiver<Pedido>) {
    let mut arquivo = None;
    while let Ok(p) = recebe.recv() {
        let r = match arquivo.as_mut() {
            Some(a) => Ok(a),
            None => Arquivo::abre(pasta, motor).map(|a| arquivo.insert(a)),
        };
        if let Err(e) = r.and_then(|a| a.poe(&p)) {
            tracing::warn!(target: "larp_gpu::host", "voz por IA: falas.jsonl nao foi escrito ({e}): as falas que faltam nao serao pedidas");
            return;
        }
    }
}

/// Whether the launcher would take the line at all.
fn serve(p: &Pedido) -> bool {
    let nome = |n: &str| (1..=MAIOR_NOME).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    // (The character is ours, `voz_` and a hash, or empty.)
    nome(&p.id) && nome(&p.rotulo) && (p.personagem.is_empty() || nome(&p.personagem)) && p.texto.encode_utf16().count() <= MAIOR_TEXTO && p.texto.chars().any(char::is_alphanumeric)
}

pub struct Arquivo {
    em: std::fs::File,
    ja: HashSet<(String, String)>,
}

impl Arquivo {
    /// The list of `motor`, gone on with; one of another version of the
    /// title, or that is not a list, gives place to a new one.
    pub fn abre(pasta: &Path, motor: &str) -> std::io::Result<Self> {
        std::fs::create_dir_all(pasta)?;
        let em: PathBuf = pasta.join("falas.jsonl");
        let mut ja = HashSet::new();
        if !le(&em, motor, &mut ja) {
            ja.clear();
            let novo = pasta.join("falas.jsonl.tmp");
            std::fs::write(&novo, format!("{{\"formato\":1,\"tipo\":\"voz-ia-falas\",\"idioma\":\"pt-BR\",\"jogo\":{}}}\n", json::quote(motor)))?;
            std::fs::rename(&novo, &em)?;
        }
        let mut em = OpenOptions::new().read(true).append(true).open(em)?;
        // (A line cut by a stop: closed, so that the next one does not join it.)
        let mut fim = [0u8];
        em.seek(SeekFrom::End(-1))?;
        em.read_exact(&mut fim)?;
        if fim[0] != b'\n' {
            em.write_all(b"\n")?;
        }
        Ok(Self { em, ja })
    }

    /// Adds the line, whole, unless it is there. Returns whether it was added.
    pub fn poe(&mut self, p: &Pedido) -> std::io::Result<bool> {
        if !serve(p) || !self.ja.insert((p.id.clone(), p.rotulo.clone())) {
            return Ok(false);
        }
        self.em.write_all(format!("{}\n", p.json()).as_bytes())?;
        Ok(true)
    }
}

/// The lines already in the list; `false`: not a list for `motor`.
fn le(em: &Path, motor: &str, ja: &mut HashSet<(String, String)>) -> bool {
    let Ok(f) = std::fs::File::open(em) else {
        return false;
    };
    let mut f = BufReader::new(f);
    let mut linha = Vec::new();
    let mut primeira = true;
    loop {
        linha.clear();
        if f.read_until(b'\n', &mut linha).unwrap_or(0) == 0 {
            return !primeira;
        }
        let v = std::str::from_utf8(&linha).ok().and_then(|l| json::parse(l.trim()));
        let diz = |k: &str| v.as_ref().and_then(|v| v.get(k)).and_then(Value::as_str);
        if std::mem::take(&mut primeira) {
            if diz("tipo") != Some("voz-ia-falas") || diz("idioma") != Some("pt-BR") || diz("jogo") != Some(motor) {
                return false;
            }
        } else if let (Some(id), Some(rotulo)) = (diz("id"), diz("rotulo")) {
            ja.insert((id.to_owned(), rotulo.to_owned()));
        }
    }
}
