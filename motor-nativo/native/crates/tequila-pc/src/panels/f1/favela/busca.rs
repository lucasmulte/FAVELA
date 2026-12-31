//! The search's own: words that are found with or without their accents, and the key that opens it whatever the keyboard.

/// The key this menu's own ways in (Ctrl+F, a pad's stick, a click) open the search with: the number pad's `/`, the same on every keyboard.
pub(in crate::panels::f1) const TECLA: u8 = 0x6F;

/// Whether the key that went down is `/`, by what it writes on the keyboard in use: 0xBF is `/` on an English one, `;` on a Brazilian one, whose
/// `/` is 0xC1. `letra`: what a key writes; where that is not known, the English place counts.
pub(in crate::panels::f1) fn abre(vk: u8, letra: impl FnOnce(u8) -> Option<char>) -> bool {
    match vk {
        TECLA => true,
        0xBA..=0xC2 | 0xDB..=0xDF | 0xE2 => letra(vk).map_or(vk == 0xBF, |c| c == '/'),
        _ => false,
    }
}

/// A text in small letters without accents, so that "agua" finds "Água". (After `mods_janela::fold` of FAVELA's own engine, for all the
/// languages the menu is in.)
pub(in crate::panels::f1) fn sem_acento(texto: &str) -> String {
    let simples = |c: char| match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' | 'ạ'..='ặ' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ẹ'..='ệ' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ỉ' | 'ị' => 'i',
        'ĺ' | 'ļ' | 'ľ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'ọ'..='ợ' => 'o',
        'ŕ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
        'ţ' | 'ť' | 'ț' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | 'ụ'..='ự' => 'u',
        'ý' | 'ÿ' | 'ỳ'..='ỹ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        'ё' => 'е',
        c => c,
    };
    // (An accent may also be a letter of its own after the one it is on.)
    texto.chars().flat_map(char::to_lowercase).filter(|c| !matches!(c, '\u{300}'..='\u{36f}')).map(simples).collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn accents_do_not_count() {
        for (com, sem) in [("Água", "agua"), ("Iluminação", "iluminacao"), ("Munição", "municao"), ("Geração", "geracao"), ("İSTANBUL ışık", "istanbul isik"), ("Độ sáng", "do sang"), ("Łódź", "lodz"), ("a\u{301}", "a"), ("水", "水")] {
            assert_eq!(sem_acento(com), sem);
        }
    }

    #[test]
    fn the_slash_opens_it_on_every_keyboard() {
        let brasil = |vk| match vk {
            0xC1 => Some('/'),
            0xBF => Some(';'),
            _ => None,
        };
        let ingles = |vk| (vk == 0xBF).then_some('/');
        assert_eq!([0x6F, 0xC1, 0xBF, 0xDE, b'A'].map(|vk| abre(vk, brasil)), [true, true, false, false, false]);
        assert_eq!([0x6F, 0xC1, 0xBF].map(|vk| abre(vk, ingles)), [true, false, true]);
        // (Nothing is known of the keyboard.)
        assert!(abre(0xBF, |_| None) && !abre(0xC1, |_| None));
    }
}
