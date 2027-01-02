//! The menu's words: the files of `textos` over the program's own catalogues, and this program's name in the texts that came from others.
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

/// A language's own words, then the ones the FAVELA's catalogues had for the same rows.
const TEXTOS: &[(&str, &[&str])] = &[
    ("pt-BR", &[include_str!("textos/pt-BR.txt"), include_str!("textos/comum-pt-BR.txt"), include_str!("textos/telas-pt-BR.txt")]),
    ("en", &[include_str!("textos/en.txt"), include_str!("textos/comum-en.txt"), include_str!("textos/telas-en.txt")]),
    ("es", &[include_str!("textos/es.txt")]),
    ("fr", &[include_str!("textos/fr.txt"), include_str!("textos/comum-fr.txt")]),
    ("de", &[include_str!("textos/de.txt"), include_str!("textos/comum-de.txt")]),
    ("it", &[include_str!("textos/it.txt")]),
    ("pl", &[include_str!("textos/pl.txt"), include_str!("textos/comum-pl.txt")]),
    ("tr", &[include_str!("textos/tr.txt"), include_str!("textos/comum-tr.txt")]),
    ("ru", &[include_str!("textos/ru.txt")]),
    ("cs", &[include_str!("textos/cs.txt")]),
    ("vi", &[include_str!("textos/vi.txt")]),
    ("zh-CN", &[include_str!("textos/zh-CN.txt"), include_str!("textos/comum-zh-CN.txt")]),
    ("zh-TW", &[include_str!("textos/zh-TW.txt"), include_str!("textos/comum-zh-TW.txt")]),
];

/// Sentences the engine says in English only, and what they are in Portuguese.
const FRASES: &str = include_str!("textos/frases-pt-BR.txt");

type Mapa = HashMap<&'static str, &'static str>;

fn le(texto: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    texto.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once(" = ")).map(|(k, v)| (k.trim(), v.trim()))
}

fn mapas() -> &'static HashMap<&'static str, Mapa> {
    static MAPAS: OnceLock<HashMap<&'static str, Mapa>> = OnceLock::new();
    MAPAS.get_or_init(|| {
        TEXTOS
            .iter()
            .map(|(tag, partes)| {
                let mut mapa = Mapa::new();
                for (k, v) in partes.iter().flat_map(|p| le(p)) {
                    mapa.entry(k).or_insert(v);
                }
                (*tag, mapa)
            })
            .collect()
    })
}

/// The languages the menu's own words are in.
#[cfg(test)]
pub(super) fn linguas() -> impl Iterator<Item = &'static str> {
    TEXTOS.iter().map(|(tag, _)| *tag)
}

/// The words of `key` in the language `tag`; `base`: what the program's catalogues have.
pub(super) fn extra(tag: &'static str, key: &str, base: Option<&'static str>) -> Option<&'static str> {
    if !super::on() {
        return base;
    }
    // (Four lines of the keys name what they do, not a button, while the engine finds the button: `AutoPadLayout`.)
    if matches!(key, "look.bind.sprint" | "look.bind.reload" | "look.bind.jump" | "look.bind.crouch")
        && let Some(texto) = mapas().get(tag).and_then(|m| m.get(format!("{key}.action").as_str()))
        && pela_acao()
    {
        return Some(texto);
    }
    if let Some(texto) = mapas().get(tag).and_then(|m| m.get(key)) {
        return Some(texto);
    }
    // (A row nobody translated: English.)
    let texto = match base {
        Some(texto) => texto,
        None => mapas()["en"].get(key)?,
    };
    Some(com_nome(key, texto))
}

#[cfg(test)]
thread_local! {
    pub(super) static PELA_ACAO: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn pela_acao() -> bool {
    #[cfg(test)]
    if let Some(sim) = PELA_ACAO.get() {
        return sim;
    }
    // (In the game's Classic setting those buttons do just that.)
    tequila_input::mnk::auto_pad_layout_enabled() || tequila_input::on_foot_buttons() == tequila_input::OnFoot::Classic
}

/// Where a text may speak of the menu or of the engine: the menu's rows and what is said of them. Never a credit.
fn do_menu(key: &str) -> bool {
    const DE: [&str; 9] = ["look.", "advisor.", "bench.", "trainer.", "achievements.", "setting.", "heap_offer", "status.", "menu."];
    DE.iter().any(|de| key.starts_with(de))
}

/// This program's name and key in a text that came with another's.
fn com_nome(key: &str, texto: &'static str) -> &'static str {
    let outro = |t: &str| ["Tequila", "tequila", "TEQUILA", "Darner", "F1", "he title"].iter().any(|n| t.contains(n));
    if !do_menu(key) || !outro(texto) {
        return texto;
    }
    static FEITOS: Mutex<Option<HashMap<usize, &'static str>>> = Mutex::new(None);
    let mut feitos = FEITOS.lock().unwrap_or_else(PoisonError::into_inner);
    feitos.get_or_insert_default().entry(texto.as_ptr() as usize).or_insert_with(|| Box::leak(troca(texto).into_boxed_str()))
}

/// A choice's own word in the language shown.
pub(in crate::panels::f1) fn valor(texto: &str) -> String {
    use crate::panels::f1::base::core::i18n;
    if !super::on() {
        return texto.to_owned();
    }
    match texto {
        "dlss" => "DLSS".to_owned(),
        "fsr" => "FSR".to_owned(),
        "xess" => "XeSS".to_owned(),
        // (A key: "f7".)
        _ if texto.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok()) => texto.to_uppercase(),
        _ => i18n::lookup(&format!("favela.value.{texto}")).unwrap_or(texto).to_owned(),
    }
}

fn troca(texto: &str) -> String {
    let mut out = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some(c) = resto.chars().next() {
        let nome = ["Tequila", "tequila", "TEQUILA", "Darner"].iter().find(|n| resto.starts_with(**n));
        if let Some(depois) = resto.strip_prefix("tequila-") {
            // (A file's name.)
            out.push_str("favela-");
            resto = depois;
        } else if let Some(nome) = nome {
            out.push_str("FAVELA");
            resto = &resto[nome.len()..];
        } else if let Some(depois) = resto.strip_prefix("he title").filter(|d| !d.starts_with(char::is_alphanumeric)) {
            // (What those who write programs for a console call the game.)
            out.push_str("he game");
            resto = depois;
        } else if resto.starts_with("F1") && !resto[2..].starts_with(|c: char| c.is_ascii_digit()) {
            out.push_str("F10");
            resto = &resto[2..];
        } else {
            out.push(c);
            resto = &resto[c.len_utf8()..];
        }
    }
    out
}

/// A sentence the engine says in English only, in the language shown.
pub(in crate::panels::f1) fn frase(texto: &str) -> String {
    use crate::panels::f1::base::core::i18n;
    static EM_PORTUGUES: OnceLock<Mapa> = OnceLock::new();
    if i18n::language() != "pt-BR" {
        return texto.to_owned();
    }
    let frases = EM_PORTUGUES.get_or_init(|| le(FRASES).collect());
    if let Some(frase) = frases.get(texto) {
        return (*frase).to_owned();
    }
    // What VIPT does now, and what it waits for.
    for (ingles, nosso) in [("VIPT: ", "VIPT: "), ("Not yet: ", "Ainda n\u{e3}o: "), ("On: ", "Ligado: ")] {
        if let Some(porque) = texto.strip_prefix(ingles) {
            return format!("{nosso}{}", frases.get(porque).copied().unwrap_or(porque));
        }
    }
    // "Bound <row> -> <key> (saved to controls.ini)."
    if let Some((_, depois)) = texto.strip_prefix("Bound ").and_then(|t| t.split_once(" -> ")) {
        let tecla = depois.split(" (").next().unwrap_or(depois);
        let (_, tambem) = depois.split_once(" Also on: ").unwrap_or(("", ""));
        return if tambem.is_empty() { format!("Tecla trocada: {tecla}.") } else { format!("Tecla trocada: {tecla}. Ela também está em: {tambem}") };
    }
    if let Some(quais) = texto.strip_prefix("The previous run ended before it was proven. Restored: ") {
        return format!("A \u{fa}ltima partida acabou antes de essa escolha mostrar que funciona. Voltou: {quais}");
    }
    if texto.starts_with("Cleared ") {
        return "Tecla apagada.".to_owned();
    }
    // "<something of the menu's own> (<a word or a phrase in English>)"
    if let Some((antes, dentro)) = texto.strip_suffix(')').and_then(|t| t.split_once(" ("))
        && let Some(frase) = frases.get(dentro)
    {
        return format!("{antes} ({frase})");
    }
    texto.to_owned()
}
