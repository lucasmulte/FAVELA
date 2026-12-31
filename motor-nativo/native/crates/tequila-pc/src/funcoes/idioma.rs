//! The language chosen in the launcher: `language` in `settings.ini` (`en`, `pt-BR`, `de`, `fr`, `pl`, `tr`, `zh-CN`, `zh-TW`), for the texts of ours and
//! for the game's own. What the launcher says by variable (`LARP_LANGUAGE`, `LARP_GAME_LANGUAGE`) comes first.
use std::path::Path;

/// The languages the launcher offers, and what the game calls each.
const LANGUAGES: [(&str, &str); 8] = [
    ("en", "en-US"),
    ("pt-BR", "pt-BR"),
    ("de", "de-DE"),
    ("fr", "fr-FR"),
    ("pl", "pl-PL"),
    ("tr", "tr-TR"),
    ("zh-CN", "zh-CN"),
    ("zh-TW", "zh-TW"),
];

/// The launcher's name of a language, however it is written; `None`: not one of them, or none asked for.
fn of(tag: &str) -> Option<(&'static str, &'static str)> {
    let tag = tag.trim().replace('_', "-");
    let whole = |(short, long): &&(&str, &str)| short.eq_ignore_ascii_case(&tag) || long.eq_ignore_ascii_case(&tag);
    let first = tag.split('-').next().unwrap_or_default();
    let by_first = || LANGUAGES.iter().find(|(short, _)| short.split('-').next().is_some_and(|s| s.eq_ignore_ascii_case(first)));
    LANGUAGES.iter().find(whole).or_else(by_first).copied()
}

fn set(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "auto" | "default" | "system"))
}

/// `language` of a `settings.ini`.
fn in_settings(text: &str) -> Option<(&'static str, &'static str)> {
    let line = text.lines().find_map(|line| {
        let (key, value) = line.split(['#', ';']).next()?.split_once('=')?;
        key.trim().eq_ignore_ascii_case("language").then(|| value.trim().to_owned())
    })?;
    of(&line)
}

/// What is to be set, by what is set already (`ours`, `game`) and what the file says.
fn chosen(ours: Option<&str>, game: Option<&str>, file: Option<(&'static str, &'static str)>) -> [Option<&'static str>; 2] {
    let now = match ours {
        Some(tag) => of(tag),
        None => file,
    };
    [now.filter(|_| ours.is_none()).map(|l| l.0), now.filter(|_| game.is_none()).map(|l| l.1)]
}

/// Before the first text of ours and before the game asks for its language.
pub(crate) fn begins(settings: &Path) {
    let file = larp_core::text::read(settings).ok().and_then(|text| in_settings(&text));
    let [ours, game] = chosen(set("LARP_LANGUAGE").as_deref(), set("LARP_GAME_LANGUAGE").as_deref(), file);
    for (name, value) in [("LARP_LANGUAGE", ours), ("LARP_GAME_LANGUAGE", game)] {
        if let Some(value) = value {
            tracing::info!("language: {name}={value}, as the launcher's settings say");
            // SAFETY: Windows guards its environment block, and nobody has read these yet.
            unsafe { std::env::set_var(name, value) };
        }
    }
}

/// `LARP_AUTO_START=1`, the launcher's "straight into the game", is `LARP_SKIP_START` here.
pub(super) fn entrada_direta() {
    if std::env::var("LARP_AUTO_START").is_ok_and(|v| v.trim() == "1") && std::env::var_os("LARP_SKIP_START").is_none() {
        // SAFETY: as above.
        unsafe { std::env::set_var("LARP_SKIP_START", "on") };
    }
}

/// The player's language as FAVELA's texts name it: the one asked for, else that of Windows; English for one they are not in.
pub(crate) fn do_jogador() -> String {
    let tag = set("LARP_LANGUAGE").unwrap_or_else(|| {
        let mut name = [0; 85];
        // SAFETY: room for a name as long as they get.
        let n = unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
        String::from_utf16_lossy(&name[..(n.max(1) - 1) as usize])
    });
    of(&tag).map_or("en", |l| l.0).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launchers_language_is_ours_and_the_games() {
        let file = in_settings("# x\r\n[picture]\r\nlanguage = pt-BR ; the player's\r\n");
        assert_eq!(chosen(None, None, file), [Some("pt-BR"), Some("pt-BR")]);
        assert_eq!(chosen(None, None, in_settings("language=de")), [Some("de"), Some("de-DE")]);
        // What is said by variable stays; the game follows ours unless told otherwise.
        assert_eq!(chosen(Some("fr"), None, file), [None, Some("fr-FR")]);
        assert_eq!(chosen(None, Some("en-US"), file), [Some("pt-BR"), None]);
        for none in ["language = auto", "language =", "lang = de", ""] {
            assert_eq!(chosen(None, None, in_settings(none)), [None, None], "{none}");
        }
        // One of this renderer's own that the launcher has not: the game's is left to Windows.
        assert_eq!(chosen(Some("ru"), None, None), [None, None]);
    }

    #[test]
    fn a_language_is_known_however_it_is_written() {
        for (tag, short) in [("pt_br", "pt-BR"), ("PT", "pt-BR"), ("en-GB", "en"), ("zh-TW", "zh-TW"), ("zh-Hans", "zh-CN"), ("de-DE", "de")] {
            assert_eq!(of(tag).unwrap().0, short, "{tag}");
        }
        assert_eq!(of("ru"), None);
    }
}
