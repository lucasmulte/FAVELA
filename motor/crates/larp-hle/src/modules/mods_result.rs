//! What became of the mods in this run, for the launcher's "last game" badges
//! (Mods tab: Carregado / Recusado per mod).
//!
//! The launcher names a file in `FAVELA_MODS_RESULT` (its log's path plus
//! `.mods.json`). Two parts of the engine report here: the file mods' list
//! ([`super::mod_overlay`], section `dados`) and the native mod loader
//! (`apps/larp` `mods.rs`, section `codigo`). Each report updates its own
//! section and the whole file is written again, through `<file>.<pid>.tmp`
//! and a rename (on Windows `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING`;
//! tried again, briefly, while the launcher holds the file open), so the launcher
//! never reads half a file.
//!
//! The native loader's files are written one by one for the first
//! [`WRITE_EVERY`], then every [`WRITE_EVERY`] files and once more at its end
//! ([`codigo_fim`]): a few mods cost a few small writes, thousands do not
//! cost thousands of whole-file writes.
//!
//! A relaunched engine (the title restarting itself, `LARP_RELAUNCHED_FROM`)
//! keeps what the process it replaces wrote until it reports the same section
//! itself, so its own first report does not wipe the other section.
//!
//! With no variable, nothing is written. A relative path is refused (said
//! once). A write that fails is said once and never touches the game: no
//! panic, no error goes back to the caller.
//!
//! Format 1 (the launcher's `Core/ModsUltimaPartida.cs` reads it):
//!
//! ```json
//! {"formato":1,
//!  "dados":{"estado":"usada","motivo":"",
//!           "mods":[{"id":"carro","nome":"Carro novo","aceitos":12,"pulados":1,
//!                    "motivos":["data\\x.dat: fora da pasta do mod"]}]},
//!  "codigo":{"estado":"carregando",
//!            "arquivos":[{"caminho":"C:\\...\\mods\\a.asi","resultado":"falhou","erro":126}]}}
//! ```
//!
//! - `dados` absent: the list was not read (no `FAVELA_MODS_LIST`, or the game
//!   stopped before). `estado` is `usada` or `recusada`; `motivo` is empty when
//!   used, the engine's reason when refused (`mods` then empty).
//! - `codigo` absent: the native loader did not run. `estado` is `carregando`
//!   (the loader ran; `arquivos` may be empty) or `desligado` (`LARP_NO_MODS=1`,
//!   `arquivos` empty). `resultado` is `carregado`, `falhou` (with `erro`, the
//!   Windows error), `deixado_ao_host` or `duplicado`.
//! - `carregando` in `codigo` (22/12, only with `LARP_MODS_MARK=1`): the file whose
//!   `LoadLibraryW` is running right now, written before the call and taken out
//!   after it. Still there once the engine is gone: that mod took it down.
//!
//! FAVELA (17/12/2026), our own code (GPL-3.0-or-later, as the rest of the
//! engine).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use larp_gpu::achievements::json::{self, Value, quote};

/// The variable the launcher sets to the result file's path.
pub const ENV: &str = "FAVELA_MODS_RESULT";
/// The format written; the launcher treats a larger one as absent.
pub const FORMAT: u32 = 1;
/// At most this many reasons are kept per mod (`pulados` still counts all).
pub const MOST_REASONS: usize = 20;
/// At most this many native files are listed; later ones are dropped.
pub const MOST_FILES: usize = 4096;
/// Native files: each of the first this many is written at once, then one
/// write per this many (and one at the loader's end).
pub const WRITE_EVERY: usize = 32;
/// Set in a relaunched engine's environment (`lifecycle.rs` has the same
/// name; a test keeps the two equal).
const RELAUNCHED_FROM: &str = "LARP_RELAUNCHED_FROM";
/// Tries of the rename while another process holds the file open.
const RENAME_TRIES: u32 = 5;
const RENAME_WAIT: Duration = Duration::from_millis(20);

/// One file mod of the list: how many of its files the game reads from it
/// (`aceitos`) and how many were skipped (`pulados`), with why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModCount {
    /// The mod's `id` in the list (the launcher's key for it; empty if none).
    pub id: String,
    /// The mod's `nome` in the list.
    pub nome: String,
    pub aceitos: u32,
    pub pulados: u32,
    /// `<game path>: <reason>`, at most [`MOST_REASONS`].
    pub motivos: Vec<String>,
}

impl ModCount {
    /// Counts one skipped file and keeps its reason while there is room.
    pub fn skip(&mut self, reason: String) {
        self.pulados = self.pulados.saturating_add(1);
        if self.motivos.len() < MOST_REASONS {
            self.motivos.push(reason);
        }
    }
}

/// What became of one native mod file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeResult {
    /// The engine loaded it.
    Carregado,
    /// `LoadLibraryW` failed with this Windows error.
    Falhou(u32),
    /// An `.asi` its plugin host loads.
    DeixadoAoHost,
    /// The same file name came first from an earlier mods folder.
    Duplicado,
}

impl CodeResult {
    fn word(self) -> &'static str {
        match self {
            CodeResult::Carregado => "carregado",
            CodeResult::Falhou(_) => "falhou",
            CodeResult::DeixadoAoHost => "deixado_ao_host",
            CodeResult::Duplicado => "duplicado",
        }
    }

    /// The word read back (`erro` for `falhou`, 0 if missing).
    fn from_word(word: &str, erro: u32) -> Option<CodeResult> {
        Some(match word {
            "carregado" => CodeResult::Carregado,
            "falhou" => CodeResult::Falhou(erro),
            "deixado_ao_host" => CodeResult::DeixadoAoHost,
            "duplicado" => CodeResult::Duplicado,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Dados {
    Usada(Vec<ModCount>),
    Recusada(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Codigo {
    desligado: bool,
    arquivos: Vec<(String, CodeResult)>,
    /// The file being loaded now ([`codigo_carregando`]).
    carregando: Option<String>,
}

/// What a report asks of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// Nothing changed.
    None,
    /// Changed; written with a later report.
    Later,
    /// Changed; written now.
    Now,
    /// Written now if a change waits.
    Flush,
}

/// The two sections, as far as they have been reported.
#[derive(Clone, Debug, Default, PartialEq)]
struct Sections {
    dados: Option<Dados>,
    codigo: Option<Codigo>,
}

impl Sections {
    fn dados_usada(&mut self, mut mods: Vec<ModCount>) {
        for m in &mut mods {
            m.motivos.truncate(MOST_REASONS);
        }
        self.dados = Some(Dados::Usada(mods));
    }

    fn dados_recusada(&mut self, motivo: &str) {
        self.dados = Some(Dados::Recusada(motivo.to_owned()));
    }

    fn codigo_inicio(&mut self) {
        self.codigo.get_or_insert_with(Codigo::default);
    }

    fn codigo_desligado(&mut self) {
        self.codigo = Some(Codigo { desligado: true, ..Codigo::default() });
    }

    /// [`Change::None`] when the file was not added (the list is full).
    fn codigo_arquivo(&mut self, caminho: &Path, resultado: CodeResult) -> Change {
        let c = self.codigo.get_or_insert_with(Codigo::default);
        // A mark still in the file must not outlive its load: written now.
        let marked = c.carregando.take().is_some();
        if c.arquivos.len() >= MOST_FILES {
            return if marked { Change::Now } else { Change::None };
        }
        c.arquivos.push((caminho.display().to_string(), resultado));
        let n = c.arquivos.len();
        if marked || n <= WRITE_EVERY || n % WRITE_EVERY == 0 { Change::Now } else { Change::Later }
    }

    fn codigo_carregando(&mut self, caminho: &Path) {
        self.codigo.get_or_insert_with(Codigo::default).carregando = Some(caminho.display().to_string());
    }

    fn to_json(&self) -> String {
        to_json(self.dados.as_ref(), self.codigo.as_ref())
    }
}

/// The file's text for these sections (`None`: section absent).
fn to_json(dados: Option<&Dados>, codigo: Option<&Codigo>) -> String {
    let mut out = format!("{{\"formato\":{FORMAT}");
    if let Some(d) = dados {
        let (estado, motivo, mods): (&str, &str, &[ModCount]) = match d {
            Dados::Usada(mods) => ("usada", "", mods.as_slice()),
            Dados::Recusada(why) => ("recusada", why.as_str(), &[]),
        };
        out.push_str(&format!(",\n \"dados\":{{\"estado\":\"{estado}\",\"motivo\":{},\"mods\":[", quote(motivo)));
        for (i, m) in mods.iter().enumerate() {
            let motivos: Vec<String> = m.motivos.iter().take(MOST_REASONS).map(|r| quote(r)).collect();
            out.push_str(&format!(
                "{}\n  {{\"id\":{},\"nome\":{},\"aceitos\":{},\"pulados\":{},\"motivos\":[{}]}}",
                if i == 0 { "" } else { "," },
                quote(&m.id),
                quote(&m.nome),
                m.aceitos,
                m.pulados,
                motivos.join(",")
            ));
        }
        out.push_str("]}");
    }
    if let Some(c) = codigo {
        let estado = if c.desligado { "desligado" } else { "carregando" };
        out.push_str(&format!(",\n \"codigo\":{{\"estado\":\"{estado}\",\"arquivos\":["));
        for (i, (caminho, r)) in c.arquivos.iter().take(MOST_FILES).enumerate() {
            let erro = match r {
                CodeResult::Falhou(code) => format!(",\"erro\":{code}"),
                _ => String::new(),
            };
            out.push_str(&format!(
                "{}\n  {{\"caminho\":{},\"resultado\":\"{}\"{erro}}}",
                if i == 0 { "" } else { "," },
                quote(caminho),
                r.word()
            ));
        }
        out.push(']');
        if let Some(path) = &c.carregando {
            out.push_str(&format!(",\"carregando\":{}", quote(path)));
        }
        out.push('}');
    }
    out.push_str("}\n");
    out
}

/// A file of this format read back (what a replaced process wrote). Anything
/// it cannot read is left out: an unreadable file gives no section.
fn sections_from(text: &str) -> Sections {
    let mut s = Sections::default();
    let Some(v) = json::parse(text) else { return s };
    if v.get("formato").and_then(Value::as_f64) != Some(f64::from(FORMAT)) {
        return s;
    }
    let text_of = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    // `as` saturates: a negative or huge count stays in range.
    let num_of = |v: &Value, key: &str| v.get(key).and_then(Value::as_f64).map_or(0, |n| n as u32);
    if let Some(d) = v.get("dados") {
        match d.get("estado").and_then(Value::as_str) {
            Some("recusada") => s.dados = Some(Dados::Recusada(text_of(d, "motivo"))),
            Some("usada") => {
                let mut mods = Vec::new();
                if let Some(Value::Arr(list)) = d.get("mods") {
                    for m in list {
                        let motivos = match m.get("motivos") {
                            Some(Value::Arr(r)) => {
                                r.iter().filter_map(Value::as_str).take(MOST_REASONS).map(str::to_owned).collect()
                            }
                            _ => Vec::new(),
                        };
                        mods.push(ModCount {
                            id: text_of(m, "id"),
                            nome: text_of(m, "nome"),
                            aceitos: num_of(m, "aceitos"),
                            pulados: num_of(m, "pulados"),
                            motivos,
                        });
                    }
                }
                s.dados = Some(Dados::Usada(mods));
            }
            _ => {}
        }
    }
    if let Some(c) = v.get("codigo") {
        let desligado = match c.get("estado").and_then(Value::as_str) {
            Some("desligado") => true,
            Some("carregando") => false,
            _ => return s,
        };
        let mut arquivos = Vec::new();
        if let Some(Value::Arr(list)) = c.get("arquivos") {
            for f in list.iter().take(MOST_FILES) {
                let word = f.get("resultado").and_then(Value::as_str).unwrap_or("");
                if let Some(r) = CodeResult::from_word(word, num_of(f, "erro")) {
                    arquivos.push((text_of(f, "caminho"), r));
                }
            }
        }
        // (A replaced process's mark is not kept: it ended by its own restart.)
        s.codigo = Some(Codigo { desligado, arquivos, carregando: None });
    }
    s
}

/// The result file named by the variable's value: `None` with no value (or an
/// empty one), an error for a relative path.
fn target_from(value: Option<OsString>) -> Result<Option<PathBuf>, String> {
    let Some(v) = value.filter(|v| !v.is_empty()) else { return Ok(None) };
    let path = PathBuf::from(v);
    if path.is_absolute() { Ok(Some(path)) } else { Err(format!("{} is not an absolute path", path.display())) }
}

/// The temporary file beside `path`: `<path>.<pid>.tmp` (a relaunched engine
/// and the one it replaces never share it).
fn tmp_for(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    path.with_file_name(name)
}

/// Renames `from` over `to`, again (a few times, briefly) while another
/// process holds `to` open (the launcher reading it: access denied).
fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 1;
    loop {
        match std::fs::rename(from, to) {
            Err(e) if held_open(&e) && tries < RENAME_TRIES => {
                tries += 1;
                std::thread::sleep(RENAME_WAIT);
            }
            done => return done,
        }
    }
}

/// The error of a rename over a file another process holds open: access
/// denied, or (Windows) a sharing violation.
fn held_open(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::PermissionDenied || (cfg!(windows) && e.raw_os_error() == Some(32))
}

/// Writes `text` to `path` whole: `<path>.<pid>.tmp`, then a rename over
/// `path`. The temporary file never stays behind.
fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = tmp_for(path);
    let written = std::fs::write(&tmp, text).and_then(|()| replace(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

struct State {
    /// `None`: no variable (or a refused one), nothing is written.
    target: Option<PathBuf>,
    /// What this process reported.
    sections: Sections,
    /// What the process this one replaced wrote (relaunched engine only);
    /// a section stands until this process reports its own.
    inherited: Sections,
    /// A change waits to be written.
    dirty: bool,
}

impl State {
    fn new(target: Option<PathBuf>, relaunched: bool) -> State {
        let inherited = match &target {
            Some(path) if relaunched => std::fs::read_to_string(path).map(|t| sections_from(&t)).unwrap_or_default(),
            _ => Sections::default(),
        };
        State { target, sections: Sections::default(), inherited, dirty: false }
    }

    fn text(&self) -> String {
        to_json(
            self.sections.dados.as_ref().or(self.inherited.dados.as_ref()),
            self.sections.codigo.as_ref().or(self.inherited.codigo.as_ref()),
        )
    }

    /// Runs `change` and writes the file when it asks to (target set only).
    fn apply(&mut self, change: impl FnOnce(&mut Sections) -> Change) -> std::io::Result<()> {
        let Some(path) = self.target.clone() else { return Ok(()) };
        match change(&mut self.sections) {
            Change::None => return Ok(()),
            Change::Later => {
                self.dirty = true;
                return Ok(());
            }
            Change::Flush if !self.dirty => return Ok(()),
            Change::Flush | Change::Now => {}
        }
        self.dirty = false;
        write_whole(&path, &self.text())
    }
}

static RESULT: Mutex<Option<State>> = Mutex::new(None);
static WRITE_WARNED: AtomicBool = AtomicBool::new(false);

/// Tests that set [`ENV`] (or call the public reports) hold this, so they
/// never cross when the tests run on several threads.
#[doc(hidden)]
pub static TEST_ENV: Mutex<()> = Mutex::new(());

/// Runs `change` on the sections and writes the file when it asks to
/// (variable set only).
fn update(change: impl FnOnce(&mut Sections) -> Change) {
    let mut guard = RESULT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let state = guard.get_or_insert_with(|| {
        let target = match target_from(std::env::var_os(ENV)) {
            Ok(t) => t,
            Err(why) => {
                tracing::warn!(%why, "mods: {ENV} refused; the mods' result is not written");
                None
            }
        };
        State::new(target, std::env::var_os(RELAUNCHED_FROM).is_some())
    });
    if let Err(e) = state.apply(change)
        && !WRITE_WARNED.swap(true, Ordering::Relaxed)
    {
        let file = state.target.as_deref().unwrap_or(Path::new("")).display().to_string();
        tracing::warn!(%file, error = %e, "mods: the mods' result could not be written");
    }
}

/// The file mods' list was read and used: one [`ModCount`] per mod, in the
/// list's order.
pub fn dados_usada(mods: Vec<ModCount>) {
    update(|s| {
        s.dados_usada(mods);
        Change::Now
    });
}

/// The file mods' list was not used, with the engine's reason.
pub fn dados_recusada(motivo: &str) {
    update(|s| {
        s.dados_recusada(motivo);
        Change::Now
    });
}

/// The native loader starts: `codigo` is written (`carregando`) even if it
/// finds no file, which tells "ran, found nothing" from "did not run".
pub fn codigo_inicio() {
    update(|s| {
        s.codigo_inicio();
        Change::Now
    });
}

/// `LARP_NO_MODS=1`: no native mod is loaded.
pub fn codigo_desligado() {
    update(|s| {
        s.codigo_desligado();
        Change::Now
    });
}

/// What became of one native mod file (written at once for the first
/// [`WRITE_EVERY`], then in batches; see [`codigo_fim`]).
pub fn codigo_arquivo(caminho: &Path, resultado: CodeResult) {
    update(|s| s.codigo_arquivo(caminho, resultado));
}

/// This native mod file is about to be loaded: written before the load, so that an engine
/// taken down by it leaves its name (`LARP_MODS_MARK=1` only; [`codigo_arquivo`] takes it out).
pub fn codigo_carregando(caminho: &Path) {
    update(|s| {
        s.codigo_carregando(caminho);
        Change::Now
    });
}

/// The native loader is done: what waits of its files is written.
pub fn codigo_fim() {
    update(|_| Change::Flush);
}

/// Forgets what was reported; the next report reads [`ENV`] again. For tests
/// (this crate's and `apps/larp`'s) that set the variable themselves.
#[doc(hidden)]
pub fn reset_for_tests() {
    *RESULT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    WRITE_WARNED.store(false, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(id: &str, aceitos: u32, motivos: &[&str]) -> ModCount {
        let mut m = ModCount { id: id.into(), nome: format!("Mod {id}"), aceitos, ..Default::default() };
        for r in motivos {
            m.skip((*r).into());
        }
        m
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("favela-mods-result-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names_in(dir: &Path) -> Vec<OsString> {
        let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_marca_sai_com_o_resultado_do_arquivo() {
        let mut s = Sections::default();
        s.codigo_inicio();
        let before = s.to_json();
        s.codigo_carregando(Path::new(r"C:\m\a.dll"));
        let during = s.to_json();
        assert!(during.contains(r#""arquivos":[],"carregando":"C:\\m\\a.dll"}"#), "{during}");
        assert!(json::parse(&during).is_some(), "{during}");
        // A relaunched engine does not inherit the mark.
        assert_eq!(sections_from(&during).codigo.unwrap().carregando, None);
        // With a mark, the result is written at once, whatever the batch.
        for i in 0..WRITE_EVERY + 3 {
            s.codigo_arquivo(Path::new(&format!("x{i}.dll")), CodeResult::Carregado);
        }
        s.codigo_carregando(Path::new("b.dll"));
        assert_eq!(s.codigo_arquivo(Path::new("b.dll"), CodeResult::Falhou(126)), Change::Now);
        assert!(!s.to_json().contains("\"carregando\":\""), "{}", s.to_json());
        assert!(!before.contains("\"carregando\":"), "no mark, the format is the old one: {before}");
    }

    #[test]
    fn sem_variavel_nao_grava() {
        assert_eq!(target_from(None), Ok(None));
        assert_eq!(target_from(Some(OsString::new())), Ok(None));
        let _env = TEST_ENV.lock().unwrap_or_else(|p| p.into_inner());
        // The process's own variable is not set in the tests: the public calls
        // write nothing and do not panic.
        if std::env::var_os(ENV).is_none() {
            reset_for_tests();
            dados_recusada("x");
            codigo_arquivo(Path::new(r"C:\m\a.dll"), CodeResult::Carregado);
            codigo_fim();
            let guard = RESULT.lock().unwrap_or_else(|p| p.into_inner());
            assert!(guard.as_ref().is_some_and(|s| s.target.is_none()));
            drop(guard);
            reset_for_tests();
        }
        // No target: no change is even kept.
        let mut s = State::new(None, false);
        assert!(s.apply(|s| s.codigo_arquivo(Path::new(r"C:\m\a.dll"), CodeResult::Carregado)).is_ok());
        assert_eq!(s.sections, Sections::default());
    }

    #[test]
    fn caminho_relativo_recusado() {
        assert!(target_from(Some("logs\\x.log.mods.json".into())).is_err());
        assert!(target_from(Some("x.json".into())).is_err());
        let abs = if cfg!(windows) { r"C:\FAVELA\logs\x.log.mods.json" } else { "/tmp/x.log.mods.json" };
        assert_eq!(target_from(Some(abs.into())), Ok(Some(PathBuf::from(abs))));
    }

    #[test]
    fn grava_via_tmp_e_troca() {
        let dir = temp_dir("tmp");
        let file = dir.join("favela.log.mods.json");
        let tmp = tmp_for(&file);
        assert_eq!(
            tmp.file_name().unwrap().to_string_lossy(),
            format!("favela.log.mods.json.{}.tmp", std::process::id()),
            "the temporary file carries this process's id"
        );
        let mut s = Sections::default();
        s.dados_usada(vec![count("a", 1, &[])]);
        write_whole(&file, &s.to_json()).unwrap();
        s.codigo_arquivo(Path::new(r"C:\m\a.dll"), CodeResult::Carregado);
        write_whole(&file, &s.to_json()).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), s.to_json());
        assert_eq!(names_in(&dir), [OsString::from("favela.log.mods.json")], "no .tmp left");
        // A folder that does not exist: an error, no file, no panic.
        assert!(write_whole(&dir.join("nao-existe").join("x.json"), "{}").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn troca_espera_quem_le() {
        use std::os::windows::fs::OpenOptionsExt;
        // The launcher (.NET) opens the file for reading without
        // FILE_SHARE_DELETE: the rename is refused while it reads, and tried
        // again shortly after.
        let dir = temp_dir("reader");
        let file = dir.join("favela.log.mods.json");
        std::fs::write(&file, "{\"formato\":1}\n").unwrap();
        const FILE_SHARE_READ: u32 = 1;
        let reader = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&file).unwrap();
        let held = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            drop(reader);
        });
        let text = "{\"formato\":1,\n \"codigo\":{\"estado\":\"desligado\",\"arquivos\":[]}}\n";
        let written = write_whole(&file, text);
        held.join().unwrap();
        written.expect("written once the reader let go");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        assert_eq!(names_in(&dir), [OsString::from("favela.log.mods.json")], "no .tmp left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dados_e_codigo_no_mesmo_arquivo() {
        let dados = |s: &mut Sections| s.dados_usada(vec![count("carro", 12, &["data\\x.dat: fora da pasta do mod"])]);
        let codigo = |s: &mut Sections| {
            s.codigo_arquivo(Path::new(r"C:\m\a.asi"), CodeResult::Falhou(126));
            s.codigo_arquivo(Path::new(r"C:\m\b.dll"), CodeResult::Carregado);
        };
        let mut first = Sections::default();
        dados(&mut first);
        codigo(&mut first);
        let mut second = Sections::default();
        codigo(&mut second);
        dados(&mut second);
        assert_eq!(first.to_json(), second.to_json(), "the order of arrival does not matter");
        let v = json::parse(&first.to_json()).expect("JSON");
        assert_eq!(v.get("formato").and_then(Value::as_f64), Some(1.0));
        let d = v.get("dados").unwrap();
        assert_eq!(d.get("estado").and_then(Value::as_str), Some("usada"));
        assert_eq!(d.get("motivo").and_then(Value::as_str), Some(""));
        let Some(Value::Arr(mods)) = d.get("mods") else { panic!("mods") };
        assert_eq!(mods[0].get("id").and_then(Value::as_str), Some("carro"));
        assert_eq!(mods[0].get("aceitos").and_then(Value::as_f64), Some(12.0));
        assert_eq!(mods[0].get("pulados").and_then(Value::as_f64), Some(1.0));
        let c = v.get("codigo").unwrap();
        assert_eq!(c.get("estado").and_then(Value::as_str), Some("carregando"));
        let Some(Value::Arr(files)) = c.get("arquivos") else { panic!("arquivos") };
        assert_eq!(files[0].get("resultado").and_then(Value::as_str), Some("falhou"));
        assert_eq!(files[0].get("erro").and_then(Value::as_f64), Some(126.0));
        assert_eq!(files[1].get("resultado").and_then(Value::as_str), Some("carregado"));
        assert!(files[1].get("erro").is_none());
    }

    #[test]
    fn secoes_ausentes_e_estados() {
        let s = Sections::default();
        assert_eq!(s.to_json(), "{\"formato\":1}\n");
        let mut s = Sections::default();
        s.dados_recusada("format 2 is newer than this engine reads (1)");
        s.codigo_inicio();
        let v = json::parse(&s.to_json()).expect("JSON");
        let d = v.get("dados").unwrap();
        assert_eq!(d.get("estado").and_then(Value::as_str), Some("recusada"));
        assert_eq!(d.get("motivo").and_then(Value::as_str), Some("format 2 is newer than this engine reads (1)"));
        assert_eq!(d.get("mods"), Some(&Value::Arr(vec![])));
        let c = v.get("codigo").unwrap();
        assert_eq!(c.get("estado").and_then(Value::as_str), Some("carregando"));
        assert_eq!(c.get("arquivos"), Some(&Value::Arr(vec![])));
        let mut s = Sections::default();
        s.codigo_desligado();
        let v = json::parse(&s.to_json()).expect("JSON");
        assert_eq!(v.get("codigo").and_then(|c| c.get("estado")).and_then(Value::as_str), Some("desligado"));
        for r in [CodeResult::DeixadoAoHost, CodeResult::Duplicado] {
            let mut s = Sections::default();
            s.codigo_arquivo(Path::new(r"C:\m\x.asi"), r);
            let v = json::parse(&s.to_json()).expect("JSON");
            let Some(Value::Arr(files)) = v.get("codigo").and_then(|c| c.get("arquivos")) else { panic!() };
            assert_eq!(files[0].get("resultado").and_then(Value::as_str), Some(r.word()));
        }
    }

    #[test]
    fn json_com_aspas_barras_e_acentos() {
        let nome = "Ação \"turbo\" \\ 😀\ttab\u{1}";
        let id = "pokémon\\ação";
        let motivo = r#"data\x "y".dat: o arquivo do mod sumiu"#;
        let caminho = r#"C:\Usuários\Zé\mods\"a".asi"#;
        let mut s = Sections::default();
        s.dados_usada(vec![ModCount { id: id.into(), nome: nome.into(), aceitos: 0, pulados: 1, motivos: vec![motivo.into()] }]);
        s.codigo_arquivo(Path::new(caminho), CodeResult::Carregado);
        let v = json::parse(&s.to_json()).expect("our own reader reads it back");
        let Some(Value::Arr(mods)) = v.get("dados").and_then(|d| d.get("mods")) else { panic!() };
        assert_eq!(mods[0].get("id").and_then(Value::as_str), Some(id));
        assert_eq!(mods[0].get("nome").and_then(Value::as_str), Some(nome));
        assert_eq!(mods[0].get("motivos"), Some(&Value::Arr(vec![Value::Str(motivo.into())])));
        let Some(Value::Arr(files)) = v.get("codigo").and_then(|c| c.get("arquivos")) else { panic!() };
        assert_eq!(files[0].get("caminho").and_then(Value::as_str), Some(caminho));
        let mut s = Sections::default();
        s.dados_recusada("not \"JSON\" \\ é");
        let v = json::parse(&s.to_json()).unwrap();
        assert_eq!(v.get("dados").and_then(|d| d.get("motivo")).and_then(Value::as_str), Some("not \"JSON\" \\ é"));
    }

    #[test]
    fn limite_de_motivos() {
        let mut m = ModCount::default();
        for i in 0..50 {
            m.skip(format!("f{i}.dat: fora da pasta do mod"));
        }
        assert_eq!((m.pulados, m.motivos.len()), (50, MOST_REASONS));
        // Reasons handed in already past the limit are cut when kept.
        let over = ModCount { motivos: (0..30).map(|i| format!("r{i}")).collect(), pulados: 30, ..Default::default() };
        let mut s = Sections::default();
        s.dados_usada(vec![over]);
        let v = json::parse(&s.to_json()).unwrap();
        let Some(Value::Arr(mods)) = v.get("dados").and_then(|d| d.get("mods")) else { panic!() };
        let Some(Value::Arr(reasons)) = mods[0].get("motivos") else { panic!() };
        assert_eq!(reasons.len(), MOST_REASONS);
        assert_eq!(mods[0].get("pulados").and_then(Value::as_f64), Some(30.0));
    }

    #[test]
    fn limite_de_arquivos() {
        let mut s = Sections::default();
        for i in 0..MOST_FILES {
            assert_ne!(s.codigo_arquivo(&PathBuf::from(format!(r"C:\m\{i}.dll")), CodeResult::Carregado), Change::None);
        }
        assert_eq!(
            s.codigo_arquivo(Path::new(r"C:\m\mais.dll"), CodeResult::Carregado),
            Change::None,
            "the 4097th is dropped"
        );
        let v = json::parse(&s.to_json()).unwrap();
        let Some(Value::Arr(files)) = v.get("codigo").and_then(|c| c.get("arquivos")) else { panic!() };
        assert_eq!(files.len(), MOST_FILES);
    }

    #[test]
    fn arquivos_em_lotes_e_no_fim() {
        let dir = temp_dir("lotes");
        let file = dir.join("favela.log.mods.json");
        let mut st = State::new(Some(file.clone()), false);
        let files_on_disk = || {
            let v = json::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
            let Some(Value::Arr(files)) = v.get("codigo").and_then(|c| c.get("arquivos")) else { panic!() };
            files.len()
        };
        st.apply(|s| {
            s.codigo_inicio();
            Change::Now
        })
        .unwrap();
        // The first WRITE_EVERY are written one by one.
        for i in 0..WRITE_EVERY {
            st.apply(|s| s.codigo_arquivo(&PathBuf::from(format!(r"C:\m\{i}.dll")), CodeResult::Carregado)).unwrap();
            assert_eq!(files_on_disk(), i + 1);
        }
        // Then one write per WRITE_EVERY.
        for i in WRITE_EVERY..WRITE_EVERY + 5 {
            st.apply(|s| s.codigo_arquivo(&PathBuf::from(format!(r"C:\m\{i}.dll")), CodeResult::Carregado)).unwrap();
        }
        assert_eq!(files_on_disk(), WRITE_EVERY, "waiting for the batch");
        for i in WRITE_EVERY + 5..2 * WRITE_EVERY {
            st.apply(|s| s.codigo_arquivo(&PathBuf::from(format!(r"C:\m\{i}.dll")), CodeResult::Carregado)).unwrap();
        }
        assert_eq!(files_on_disk(), 2 * WRITE_EVERY, "the batch is full");
        st.apply(|s| s.codigo_arquivo(Path::new(r"C:\m\ultimo.dll"), CodeResult::Falhou(193))).unwrap();
        assert_eq!(files_on_disk(), 2 * WRITE_EVERY);
        // The loader's end writes what waits; a second end writes nothing new.
        st.apply(|_| Change::Flush).unwrap();
        assert_eq!(files_on_disk(), 2 * WRITE_EVERY + 1);
        std::fs::remove_file(&file).unwrap();
        st.apply(|_| Change::Flush).unwrap();
        assert!(!file.exists(), "nothing waited: no write");
        // A report of the list also writes what waits.
        st.apply(|s| s.codigo_arquivo(Path::new(r"C:\m\mais.dll"), CodeResult::Carregado)).unwrap();
        st.apply(|s| {
            s.dados_recusada("not JSON");
            Change::Now
        })
        .unwrap();
        assert_eq!(files_on_disk(), 2 * WRITE_EVERY + 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lido_de_volta_igual() {
        let mut s = Sections::default();
        s.dados_usada(vec![
            count("carro", 12, &["data\\x.dat: fora da pasta do mod"]),
            ModCount { id: "ação".into(), nome: "Zé \"x\"".into(), ..Default::default() },
        ]);
        s.codigo_arquivo(Path::new(r"C:\m\a.asi"), CodeResult::Falhou(126));
        s.codigo_arquivo(Path::new(r"C:\m\b.dll"), CodeResult::Carregado);
        s.codigo_arquivo(Path::new(r"C:\m\c.asi"), CodeResult::DeixadoAoHost);
        s.codigo_arquivo(Path::new(r"C:\m\d.dll"), CodeResult::Duplicado);
        assert_eq!(sections_from(&s.to_json()), s);
        let mut s = Sections::default();
        s.dados_recusada("not JSON");
        s.codigo_desligado();
        assert_eq!(sections_from(&s.to_json()), s);
        assert_eq!(sections_from("{\"formato\":1}\n"), Sections::default());
        // Unreadable, or a format this engine does not write: nothing kept.
        assert_eq!(sections_from("{\"formato\":1,\"dados\""), Sections::default());
        assert_eq!(sections_from("{\"formato\":2,\"dados\":{\"estado\":\"recusada\",\"motivo\":\"x\"}}"), Sections::default());
    }

    #[test]
    fn relancado_mantem_o_que_o_anterior_gravou() {
        let dir = temp_dir("relancado");
        let file = dir.join("favela.log.mods.json");
        // The replaced process had read the list and loaded one native mod.
        let mut before = Sections::default();
        before.dados_usada(vec![count("carro", 3, &[])]);
        before.codigo_arquivo(Path::new(r"C:\m\velho.dll"), CodeResult::Carregado);
        std::fs::write(&file, before.to_json()).unwrap();
        // The relaunched one starts its loader first: the list stays.
        let mut st = State::new(Some(file.clone()), true);
        st.apply(|s| {
            s.codigo_inicio();
            Change::Now
        })
        .unwrap();
        let now = sections_from(&std::fs::read_to_string(&file).unwrap());
        assert_eq!(now.dados, before.dados, "the list's section is kept");
        assert_eq!(now.codigo, Some(Codigo::default()), "the loader's section is this process's own, fresh");
        // Its own list then replaces the inherited one.
        st.apply(|s| {
            s.dados_recusada("not JSON");
            Change::Now
        })
        .unwrap();
        let now = sections_from(&std::fs::read_to_string(&file).unwrap());
        assert_eq!(now.dados, Some(Dados::Recusada("not JSON".into())));
        // Not relaunched: an older file is never taken for this run's.
        std::fs::write(&file, before.to_json()).unwrap();
        let mut st = State::new(Some(file.clone()), false);
        st.apply(|s| {
            s.codigo_inicio();
            Change::Now
        })
        .unwrap();
        assert_eq!(sections_from(&std::fs::read_to_string(&file).unwrap()).dados, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nome_do_relancamento_igual_ao_do_lifecycle() {
        let lifecycle = include_str!("lifecycle.rs");
        let line = format!("const RELAUNCHED_FROM: &str = \"{RELAUNCHED_FROM}\";");
        assert_eq!(lifecycle.matches(line.as_str()).count(), 1, "{line}");
    }
}
