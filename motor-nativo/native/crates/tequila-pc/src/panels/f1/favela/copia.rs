//! What an export of the settings has of the launcher's `[menu]` and of who reads the subtitles aloud, in a section of its own: a program from before it
//! passes that section over, and a file without it is read as ever.
//!
//! Who reads the pads (`pad_source`) goes too, and counts at the next start where it comes to: the import says so.
//!
//! The places kept by the mods go too, and fill only the free ones where they come to.
//!
//! What this engine keeps elsewhere and the export has from there (`antigas`) is not in it: the line in the launcher's file may be older.
use super::{acoes, antigas, vigia};
use crate::panels::f1::State;
use crate::settings::chaves::Chave;
use crate::trainer;
use crate::voz::{ajustes as leitor, leitor as voz};
use std::path::Path;

pub(in crate::panels::f1) const SECAO: &str = "favela_menu";
const PADRAO: &str = "default";

fn nossas() -> Vec<Chave> {
    super::chaves().into_iter().filter(|c| !antigas::CHAVES.contains(&c.chave) && c.chave != trainer::PLACES_KEY).collect()
}

/// Every key and what it is, `default` where the player's file does not say.
pub(in crate::panels::f1) fn linhas(ajustes: &Path) -> Vec<(&'static str, String)> {
    let texto = acoes::do_lancador(ajustes);
    let do_menu = nossas().into_iter().map(|c| (c.chave, acoes::no_texto(&texto, c.chave).map_or_else(|| PADRAO.to_owned(), |v| liga_desliga(&c, &v).unwrap_or(v))));
    let do_leitor = leitor::OPCOES.iter().filter_map(|o| Some((o.chave, leitor::valor(o.chave)?)));
    do_menu.chain(do_leitor).chain(trainer::shared_places().map(|lugares| (trainer::PLACES_KEY, lugares))).collect()
}

/// A switch written by hand in another way (`1`, `true`, `yes`) in the words of its key; none: it is no such switch, or no such word.
fn liga_desliga(c: &Chave, valor: &str) -> Option<String> {
    let palavra = match valor.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" => "on",
        "0" | "false" | "no" => "off",
        _ => return None,
    };
    (["on", "off"].iter().all(|p| c.valores.contains(p)) && !c.valores.contains(&valor)).then(|| palavra.to_owned())
}

/// Whether `valor` is one the key takes. (Whoever reads it later looks again: a number too large is the usual one there.)
fn aceita(c: &Chave, valor: &str) -> bool {
    let numero = |v: &str| v.trim_end_matches(['%', 'x']).trim().parse::<f32>().is_ok_and(|n| (0.0..=10_000.0).contains(&n));
    valor.eq_ignore_ascii_case(PADRAO)
        || c.valores.iter().any(|v| v.eq_ignore_ascii_case(valor))
        || liga_desliga(c, valor).is_some()
        || c.chave == "menu_chord" && tequila_input::favela_chord::parse(valor).is_some()
        || c.chave == "ds_lightbar_color" && valor.len() == 6 && valor.bytes().all(|b| b.is_ascii_hexdigit())
        || c.chave != "ds_lightbar_color" && numero(valor) && c.valores.iter().any(|v| numero(v))
}

/// Whether a line of the section can be taken; none: there is no such key.
pub(in crate::panels::f1) fn serve(chave: &str, valor: &str) -> Option<bool> {
    if let Some(o) = leitor::OPCOES.iter().find(|o| o.chave == chave) {
        let numero = valor.parse::<u32>().is_ok_and(|n| n <= 250) && o.padrao.bytes().all(|b| b.is_ascii_digit());
        return Some(numero || o.valores.contains(&valor));
    }
    if chave == trainer::PLACES_KEY {
        return Some(trainer::places_are_shared(valor));
    }
    nossas().iter().find(|c| c.chave == chave).map(|c| aceita(c, valor))
}

/// Puts the checked lines where the player's are, and they count at once: how many there were, what could not be kept, and whether one of them (who
/// reads the pads) waits for the next start.
pub(in crate::panels::f1) fn aplica(s: &mut State, linhas: &[(String, String)]) -> (usize, Vec<(String, String)>, bool) {
    let fonte = tequila_input::pads::native_source();
    let ajustes = s.path.clone();
    let texto = acoes::do_lancador(&ajustes);
    let (mut feitas, mut nao, mut mudaram) = (0, Vec::new(), Vec::new());
    for (chave, valor) in linhas {
        if chave == trainer::PLACES_KEY {
            trainer::take_shared_places(valor);
            feitas += 1;
            continue;
        }
        if leitor::nossa(chave) {
            // (`LARP_LEITOR` holds the voice.)
            if chave == voz::CHAVE && voz::presa().is_some() {
                nao.push((chave.clone(), "fixed by the environment".to_owned()));
            } else if leitor::valor(chave).as_deref() == Some(valor.as_str()) || leitor::escolhe(chave, valor) {
                feitas += 1;
            } else {
                nao.push((chave.clone(), format!("`{valor}` is not a value it takes")));
            }
            continue;
        }
        let ha = acoes::no_texto(&texto, chave);
        let igual = ha.as_ref().map_or_else(|| valor.eq_ignore_ascii_case(PADRAO), |ha| ha.eq_ignore_ascii_case(valor));
        if !igual {
            if let Some(dito) = acoes::escreve(&ajustes, chave, valor) {
                nao.push((chave.clone(), dito));
                continue;
            }
            mudaram.push(chave.as_str());
        }
        feitas += 1;
    }
    if !mudaram.is_empty() {
        vigia::le_de_novo(&ajustes, &|chave| mudaram.iter().any(|m| *m == chave), Some(s));
    }
    (feitas, nao, tequila_input::pads::native_source() != fonte)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn the_launchers_lines_go_with_the_export() {
        let pasta = std::env::temp_dir().join(format!("favela-copia-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let ajustes = pasta.join("settings-nativo.ini");
        std::fs::write(pasta.join("settings.ini"), "[menu]\nmenu_scale = 125 ; large\npad_dead_left = 12\nmnk_sensitivity = 1.5\nds_lightbar_color = 12AB34\nmnk_auto_sprint = 1\npad_source = native\n").unwrap();
        let todas = linhas(&ajustes);
        let tem = |chave: &str| todas.iter().find(|l| l.0 == chave).map(|l| l.1.as_str());
        assert_eq!([tem("menu_scale"), tem("pad_dead_left"), tem("ds_lightbar_color")], [Some("125"), Some("12"), Some("12AB34")]);
        assert_eq!((tem("mnk_auto_sprint"), tem("pad_source")), (Some("on"), Some("native")), "in the menu's words; and who reads the pads goes too");
        assert_eq!((tem("menu_opacity"), tem("mnk_sensitivity")), (Some("default"), None), "what the export has from elsewhere is not here twice");
        assert!(leitor::OPCOES.iter().all(|o| tem(o.chave).is_some()));
        // Every line it writes can be taken again.
        for (chave, valor) in &todas {
            assert_eq!(serve(chave, valor), Some(true), "{chave} = {valor}");
        }
        std::fs::remove_dir_all(pasta).unwrap();
    }

    #[test]
    fn a_line_is_taken_only_if_the_key_takes_it() {
        for (chave, valor, quer) in [
            ("menu_chord", "lb+down", Some(true)),
            ("menu_chord", "lb+wheel", Some(false)),
            ("menu_chord_hold", "450", Some(true)),
            ("menu_scale", "large", Some(false)),
            ("ds_lightbar_color", "12ab34", Some(true)),
            ("ds_lightbar_color", "12", Some(false)),
            ("mark_key", "F3", Some(true)),
            ("mark_key", "f12", Some(false)),
            ("mark_key", "3", Some(false)),
            ("mods_places", "10.50,-20.25,3.00|-|-|-|-", Some(true)),
            ("mods_places", "10.50", Some(false)),
            ("pad_source", "native", Some(true)),
            ("pad_source", "sdl", Some(false)),
            ("mnk_auto_sprint", "true", Some(true)),
            ("ds_lightbar", "true", Some(false)),
            ("pad_label_swap", "on", Some(true)),
            ("pad_drop_screen", "talvez", Some(false)),
            ("subtitle_reader_speed", "115", Some(true)),
            ("subtitle_reader", "115", Some(false)),
            ("subtitle_reader_key", "f7", Some(true)),
            ("reflex", "on", None),
            ("mnk_sensitivity", "1.5", None),
        ] {
            assert_eq!(serve(chave, valor), quer, "{chave} = {valor}");
        }
    }
}
