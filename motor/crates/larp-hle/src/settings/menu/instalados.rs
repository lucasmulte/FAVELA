//! The mods installed in the launcher, to read at the end of the Mods tab
//! (FAVELA, 22/12/2026; there since 23/12, `LARP_F10_INSTALADOS=0` for none):
//! each one's name and what became of it in this run. Nothing is switched
//! here: that is the launcher's, for the next game.
//!
//! Read as the menu opens, from the two files the launcher's "last game"
//! badges are made of: what it asked (`<log>.mods-pedido.json`, written by it
//! at PLAY) and what the engine did (`<log>.mods.json`, [`mods_result`]). No
//! file, another format or one that cannot be read: nothing is shown. The
//! rules are the ones agreed with the launcher's (`Core/ModsUltimaPartida.cs`):
//! a mod is only "carregado" when the engine's file says so.
//!
//! Our own code (GPL-3.0-or-later).

use super::*;
use crate::modules::mods_result;
use larp_core::i18n::{format, text};
use larp_gpu::achievements::json::{self, Value};

const SWITCH: &str = "LARP_F10_INSTALADOS";
const RESULT: &str = ".mods.json";
const ASKED: &str = ".mods-pedido.json";
/// No file larger than this is read (the menu waits for it).
const MOST_BYTES: u64 = 2 << 20;
/// At most this many mods are listed.
const MOST: usize = 200;

/// What became of one mod.
#[derive(Debug, Clone, PartialEq)]
enum Became {
    /// Switched off in the launcher.
    Off,
    /// The engine read it: with how many files of its were left out.
    Loaded(u32),
    /// Handed to the base (scripts, an `.asi` of its host): the engine does not know if it ran.
    Handed,
    /// Not used, with the reason in the launcher's or the engine's words (may be empty).
    Refused(String),
    /// Windows did not load its file: the error.
    Failed(u32),
    /// The same file came first from another mod.
    Repeated,
    /// Asked for, and the engine says nothing of it.
    Silent,
}

/// One mod installed in the launcher.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Installed {
    name: String,
    became: Became,
}

/// The mods installed, as the two files say now; none with the switch off.
pub(super) fn read() -> Vec<Installed> {
    if larp_core::switch::asked(SWITCH) == Some(false) {
        return Vec::new();
    }
    let Some(result) = std::env::var_os(mods_result::ENV).map(std::path::PathBuf::from).filter(|p| p.is_absolute()) else { return Vec::new() };
    let Some(asked) = asked_beside(&result) else { return Vec::new() };
    let Some(asked) = file(&asked) else { return Vec::new() };
    // (No answer yet, or an engine that could not write it: each says so.)
    list(&asked, file(&result).as_deref().unwrap_or(""))
}

/// The launcher's file beside the engine's: the same name, another end.
fn asked_beside(result: &std::path::Path) -> Option<std::path::PathBuf> {
    let name = result.file_name()?.to_str()?;
    Some(result.with_file_name(format!("{}{ASKED}", name.strip_suffix(RESULT)?)))
}

fn file(path: &std::path::Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > MOST_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// A file of format 1 (the launcher may write a byte order mark).
fn format_1(text: &str) -> Option<Value> {
    json::parse(text.trim_start_matches('\u{feff}')).filter(|v| v.get("formato").and_then(Value::as_f64) == Some(1.0))
}

fn items<'a>(v: Option<&'a Value>, key: &str) -> &'a [Value] {
    match v.and_then(|v| v.get(key)) {
        Some(Value::Arr(list)) => list,
        _ => &[],
    }
}

fn words(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}

fn number(v: &Value, key: &str) -> u32 {
    v.get(key).and_then(Value::as_f64).map_or(0, |n| n as u32)
}

fn yes(v: &Value, key: &str) -> bool {
    matches!(v.get(key), Some(Value::Bool(true)))
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The mods of the launcher's file (`asked`), the data ones first, as the
/// engine's (`result`) tells them.
fn list(asked: &str, result: &str) -> Vec<Installed> {
    let Some(asked) = format_1(asked) else { return Vec::new() };
    let result = format_1(result);
    let name = |m: &Value| Some(words(m, "nome")).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| words(m, "id"));
    let data = result.as_ref().and_then(|r| r.get("dados"));
    let code = result.as_ref().and_then(|r| r.get("codigo"));
    let mut out = Vec::new();
    for m in items(Some(&asked), "dados") {
        out.push(Installed { name: name(m), became: if yes(m, "ligado") { of_data(&words(m, "id"), data) } else { Became::Off } });
    }
    if let Some(launcher) = asked.get("codigo") {
        for m in items(Some(launcher), "instalados") {
            out.push(Installed { name: name(m), became: if yes(m, "ligado") { of_code(&words(m, "id"), launcher, code) } else { Became::Off } });
        }
    }
    out.truncate(MOST);
    out
}

/// A data mod switched on, by the engine's section `dados`.
fn of_data(id: &str, data: Option<&Value>) -> Became {
    let Some(d) = data else { return Became::Silent };
    if words(d, "estado") == "recusada" {
        return Became::Refused(words(d, "motivo"));
    }
    let Some(m) = items(data, "mods").iter().find(|m| same(&words(m, "id"), id)) else { return Became::Silent };
    match (number(m, "aceitos"), number(m, "pulados")) {
        (0, 0) => Became::Silent,
        (0, _) => Became::Refused(items(Some(m), "motivos").first().and_then(Value::as_str).unwrap_or("").to_owned()),
        (_, left_out) => Became::Loaded(left_out),
    }
}

/// A mod with code switched on: what the launcher refused, else what became
/// of its `.dll` and `.asi` in the engine's section `codigo`.
fn of_code(id: &str, launcher: &Value, code: Option<&Value>) -> Became {
    if let Some(r) = items(Some(launcher), "recusados").iter().find(|r| same(&words(r, "id"), id)) {
        return Became::Refused(words(r, "motivo"));
    }
    if !yes(launcher, "permitido") {
        return Became::Refused(words(launcher, "motivo"));
    }
    let owners: &[(String, Value)] = match launcher.get("donos") {
        Some(Value::Obj(members)) => members,
        _ => &[],
    };
    let native: Vec<&str> =
        owners.iter().filter(|(path, _)| [".dll", ".asi"].iter().any(|e| path.to_lowercase().ends_with(e))).map(|(path, _)| path.as_str()).collect();
    let its = |path: &str| owners.iter().any(|(p, of)| p == path && of.as_str().is_some_and(|of| same(of, id)));
    let mine: Vec<&str> = native.iter().copied().filter(|p| its(p)).collect();
    if mine.is_empty() {
        // Only scripts, or a package of them: the base's to run.
        return if owners.iter().any(|(_, of)| of.as_str().is_some_and(|of| same(of, id))) { Became::Handed } else { Became::Silent };
    }
    if code.is_some_and(|c| words(c, "estado") == "desligado") {
        return Became::Refused(String::new());
    }
    let files = items(code, "arquivos");
    let found: Vec<&Value> = mine.iter().filter_map(|path| answer(path, &native, files)).collect();
    let with = |word: &str| found.iter().find(|f| words(f, "resultado") == word);
    if let Some(f) = with("falhou") {
        Became::Failed(number(f, "erro"))
    } else if with("carregado").is_some() {
        Became::Loaded(0)
    } else if with("deixado_ao_host").is_some() {
        Became::Handed
    } else if with("duplicado").is_some() {
        Became::Repeated
    } else {
        Became::Silent
    }
}

/// The engine's answer for the file `path`: the same path, or the only file
/// of that name on both sides (an older engine's folder may be written another way).
fn answer<'a>(path: &str, asked: &[&str], files: &'a [Value]) -> Option<&'a Value> {
    let whole = plain(path);
    if let Some(f) = files.iter().find(|f| plain(&words(f, "caminho")) == whole) {
        return Some(f);
    }
    let name = last(path);
    let mut named = files.iter().filter(|f| last(&words(f, "caminho")) == name);
    let only = named.next()?;
    (named.next().is_none() && asked.iter().filter(|a| last(a) == name).count() == 1).then_some(only)
}

/// A path to compare: no `\\?\`, no `..`, one case.
fn plain(path: &str) -> String {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    std::path::absolute(path).map_or_else(|_| path.to_lowercase(), |p| p.to_string_lossy().trim_end_matches('\\').to_lowercase())
}

fn last(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase()
}

/// The lines after the Mods tab's own: a heading and one for each mod; none
/// with no mod to show.
pub(super) fn lines(s: &State) -> Vec<Line> {
    let mods = &s.menu.installed;
    if mods.is_empty() {
        return Vec::new();
    }
    let about = text("mods.installed.about");
    let heading = Line {
        label: text("mods.installed.title").to_owned(),
        value: mods.len().to_string(),
        about: about.to_owned(),
        tone: Tone::Heading,
        header: true,
        ..Default::default()
    };
    std::iter::once(heading).chain(mods.iter().map(|m| line(m, about))).collect()
}

/// How many lines [`lines`] gives.
pub(super) fn count(s: &State) -> usize {
    let n = s.menu.installed.len();
    n + usize::from(n > 0)
}

fn line(m: &Installed, about: &str) -> Line {
    let (value, status) = match &m.became {
        Became::Off => ("mods.installed.off", String::new()),
        Became::Loaded(0) => ("mods.installed.loaded", String::new()),
        Became::Loaded(left_out) => ("mods.installed.loaded", format("mods.installed.left_out", &[left_out])),
        Became::Handed => ("mods.installed.handed", text("mods.installed.handed_why").to_owned()),
        Became::Refused(why) => ("mods.installed.refused", why.clone()),
        Became::Failed(error) => ("mods.installed.failed", format("mods.installed.error", &[error])),
        Became::Repeated => ("mods.installed.refused", text("mods.installed.repeated").to_owned()),
        Became::Silent => ("mods.installed.silent", text("mods.installed.silent_why").to_owned()),
    };
    Line {
        label: m.name.clone(),
        value: text(value).to_owned(),
        about: about.to_owned(),
        status,
        tone: Tone::Fixed,
        dim: m.became == Became::Off,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASKED_FILE: &str = r#"{"formato":1,"build":"favela",
      "dados":[{"id":"carro","nome":"Carro novo","ligado":true},{"id":"roupa","nome":"Roupa","ligado":false},
               {"id":"placa","nome":"Placas","ligado":true},{"id":"mapa","nome":"Mapa","ligado":true}],
      "codigo":{"permitido":true,"motivo":"",
        "donos":{"C:\\m\\a\\a.dll":"a","C:\\m\\b\\x.asi":"b","C:\\m\\c\\c.luau":"c","C:\\velho\\d.dll":"d","C:\\m\\f\\f.dll":"f"},
        "recusados":[{"id":"e","motivo":"sem assinatura"}],
        "instalados":[{"id":"a","nome":"A","ligado":true},{"id":"b","nome":"B","ligado":true},{"id":"c","nome":"C","ligado":true},
                      {"id":"d","nome":"D","ligado":true},{"id":"e","nome":"E","ligado":true},{"id":"f","nome":"","ligado":true},{"id":"g","nome":"G","ligado":false}]}}"#;
    const RESULT_FILE: &str = r#"{"formato":1,
      "dados":{"estado":"usada","motivo":"","mods":[{"id":"carro","nome":"Carro novo","aceitos":12,"pulados":1,"motivos":["x"]},
               {"id":"placa","nome":"Placas","aceitos":0,"pulados":2,"motivos":["fora da pasta do mod"]}]},
      "codigo":{"estado":"carregando","arquivos":[{"caminho":"\\\\?\\C:\\m\\z\\..\\A\\a.dll","resultado":"carregado"},
               {"caminho":"C:\\m\\b\\x.asi","resultado":"deixado_ao_host"},{"caminho":"C:\\novo\\d.dll","resultado":"falhou","erro":126}]}}"#;

    /// Each mod as the two files tell it, and "loaded" only by the engine's word.
    #[test]
    fn each_installed_mod_is_what_the_two_files_say() {
        let got: Vec<(String, Became)> = list(ASKED_FILE, RESULT_FILE).into_iter().map(|m| (m.name, m.became)).collect();
        let want = [
            ("Carro novo", Became::Loaded(1)),
            ("Roupa", Became::Off),
            ("Placas", Became::Refused("fora da pasta do mod".into())),
            ("Mapa", Became::Silent),
            ("A", Became::Loaded(0)),
            ("B", Became::Handed),
            ("C", Became::Handed),
            ("D", Became::Failed(126)),
            ("E", Became::Refused("sem assinatura".into())),
            ("f", Became::Silent),
            ("G", Became::Off),
        ];
        assert_eq!(got, want.map(|(n, b)| (n.to_owned(), b)));
        assert!(list(ASKED_FILE, "").iter().all(|m| !matches!(m.became, Became::Loaded(_))), "no word of the engine's: nothing is loaded");
    }

    #[test]
    fn a_file_of_another_format_or_broken_shows_nothing() {
        for asked in ["", "{", r#"{"formato":2,"dados":[{"id":"a","nome":"A","ligado":true}]}"#, r#"{"formato":1}"#] {
            assert!(list(asked, RESULT_FILE).is_empty(), "{asked:?}");
        }
        assert_eq!(asked_beside(std::path::Path::new(r"C:\l\jogo.log.mods.json")).unwrap(), std::path::Path::new(r"C:\l\jogo.log.mods-pedido.json"));
        assert_eq!(asked_beside(std::path::Path::new(r"C:\l\outro.json")), None);
    }

    /// 23/12: the picture of the list, to `LARP_F10_RENDER_DIR`.
    #[test]
    #[ignore = "F10's pictures, drawn on the CPU; runs through the queue, in release"]
    fn f10_comparacao_instalados() {
        let Some(dir) = std::env::var_os("LARP_F10_RENDER_DIR").map(std::path::PathBuf::from) else { return };
        let kit = std::env::var_os("LARP_F10_KIT").map_or_else(|| std::path::PathBuf::from(r"X:\favela\launcher\assets\ui"), std::path::PathBuf::from);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut s, path) = super::super::tests::art_state("instalados-foto");
        s.menu.open = true;
        s.menu.tab = MODS_TAB;
        s.menu.installed = list(ASKED_FILE, RESULT_FILE);
        for tag in ["pt-BR", "en"] {
            larp_core::i18n::set_language(Some(tag));
            jump_end(&mut s, true);
            for back in [0, 4] {
                s.menu.cursor[MODS_TAB] -= back;
                let to = dir.join(format!("comparacao-{tag}-mods-instalados-{back}-1920x1080.png"));
                for c in larp_gpu::menu::retrato::fotografa(&screen_of(&s), (1920, 1080), false, &kit, &to).into_iter().flatten() {
                    println!("CORTADO\t{tag}\tinstalados\t{c}");
                }
            }
        }
        larp_core::i18n::set_language(Some("en"));
        let _ = std::fs::remove_file(path);
    }

    /// The lines come after the small window's, the cursor goes through them
    /// and none of them does anything.
    #[test]
    fn the_installed_mods_are_only_read() {
        let (mut s, path) = super::super::tests::art_state("instalados");
        s.menu.open = true;
        s.menu.tab = MODS_TAB;
        let own = mod_lines(&s).0.len();
        assert_eq!(count(&s), 0);
        s.menu.installed = list(ASKED_FILE, RESULT_FILE);
        let (all, _) = mod_lines(&s);
        assert_eq!(all.len(), own + count(&s));
        assert_eq!(all[own].value, "11");
        for l in &all[own..] {
            assert!(!l.steps && !l.value.starts_with("mods.") && !l.status.starts_with("mods.") && !l.about.is_empty(), "{l:?}");
        }
        jump_end(&mut s, true);
        assert_eq!(mod_lines(&s).1, all.len() - 1);
        act_on_mods(&mut s, CONFIRM);
        assert!(s.menu.note.is_none());
        act_on_mods(&mut s, DOWN);
        assert_eq!(s.menu.cursor[MODS_TAB], 0, "round to the first");
        act_on_mods(&mut s, UP);
        assert_eq!(s.menu.cursor[MODS_TAB], all.len() - 1);
        // The small window's line still opens it.
        s.menu.cursor[MODS_TAB] = own - 1;
        act_on_mods(&mut s, CONFIRM);
        assert!(s.menu.note.is_some());
        let _ = std::fs::remove_file(path);
    }
}
