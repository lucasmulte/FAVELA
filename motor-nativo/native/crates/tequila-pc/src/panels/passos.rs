//! How far each of the FAVELA's letters goes, as the older engine set them: by the letters' own measure, each one's place in whole pixels. (Windows
//! takes each letter's step in whole pixels instead: in small letters most steps lose a part of one, and the space between two words the most, so
//! that the words run into each other.)
use std::collections::HashMap;
use std::ptr::null_mut;
use std::sync::Mutex;

use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::*;

/// The size the letters are measured in: here a step in whole pixels is as good as the letter's own.
const MEDIDA: i32 = 1024;

/// A face by its name for this program, and whether it is bold; `de_windows` is what Windows calls it, with a nought at its end.
#[derive(Clone, Copy)]
pub(in crate::panels) struct Letra<'a> {
    pub(in crate::panels) nome: &'static str,
    pub(in crate::panels) de_windows: &'a [u16],
    pub(in crate::panels) forte: bool,
}

/// Whether each letter of a text stands for itself. (Where one is made of several, Windows alone knows how far they go.)
fn sozinhas(texto: &[u16]) -> bool {
    !texto.iter().any(|u| matches!(u, 0x0300..=0x036f | 0x0590..=0x1fff | 0xd800..=0xdfff))
}

/// Each letter's step, as a part of the letters' height.
fn medidas(letra: Letra<'_>, texto: &[u16]) -> Option<Vec<f32>> {
    type Vistas = HashMap<(&'static str, bool), HashMap<u16, f32>>;
    static VISTAS: Mutex<Option<Vistas>> = Mutex::new(None);
    if !sozinhas(texto) || letra.de_windows.last() != Some(&0) {
        return None;
    }
    let mut vistas = super::lock(&VISTAS);
    let desta = vistas.get_or_insert_default().entry((letra.nome, letra.forte)).or_default();
    if texto.iter().any(|u| !desta.contains_key(u)) {
        let peso = if letra.forte { FW_BOLD } else { FW_NORMAL } as i32;
        // SAFETY: a context and a font of its own, both gone at the end; the name ends with a nought, and there is room for each answer.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let (tipo, precisao, corte) = (DEFAULT_CHARSET as u32, OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32);
            let feita = CreateFontW(-MEDIDA, 0, 0, 0, peso, 0, 0, 0, tipo, precisao, corte, ANTIALIASED_QUALITY as u32, u32::from(DEFAULT_PITCH), letra.de_windows.as_ptr());
            if !dc.is_null() && !feita.is_null() {
                let antes = SelectObject(dc, feita);
                for &u in texto {
                    desta.entry(u).or_insert_with(|| {
                        let mut quanto = SIZE { cx: 0, cy: 0 };
                        GetTextExtentPoint32W(dc, &u, 1, &mut quanto);
                        quanto.cx as f32 / MEDIDA as f32
                    });
                }
                SelectObject(dc, antes);
            }
            if !feita.is_null() {
                DeleteObject(feita);
            }
            if !dc.is_null() {
                DeleteDC(dc);
            }
        }
    }
    texto.iter().map(|u| desta.get(u).copied()).collect()
}

/// Each letter's step in letters `px` high. The space between two words is a whole number of pixels, never less than its own: all of them are as
/// wide then, wherever in the line they come.
fn passadas(letra: Letra<'_>, px: i32, texto: &[u16]) -> Option<Vec<f32>> {
    let de = |(passo, u): (f32, &u16)| if matches!(u, 0x20 | 0xa0) { (passo * px as f32).ceil() } else { passo * px as f32 };
    medidas(letra, texto).map(|m| m.into_iter().zip(texto).map(de).collect())
}

/// How wide a text is in letters `px` high; none: Windows is to be asked.
pub(in crate::panels) fn larga(letra: Letra<'_>, px: i32, texto: &[u16]) -> Option<i32> {
    passadas(letra, px, texto).map(|m| m.iter().sum::<f32>().ceil() as i32)
}

/// How many of the text's first letters are no wider than `espaco`.
pub(in crate::panels) fn cabem(letra: Letra<'_>, px: i32, texto: &[u16], espaco: i32) -> Option<usize> {
    let mut soma = 0.0;
    passadas(letra, px, texto).map(|m| {
        let mut de = |passo: &f32| {
            soma += passo;
            soma.ceil() as i32 <= espaco
        };
        m.iter().take_while(|passo| de(passo)).count()
    })
}

/// What each letter of a text goes on by, in whole pixels, for `ExtTextOutW`.
pub(in crate::panels) fn saltos(letra: Letra<'_>, px: i32, texto: &[u16]) -> Option<Vec<i32>> {
    let (mut soma, mut antes) = (0.0, 0);
    let mut salto = |passo: f32| {
        soma += passo;
        let aqui = soma.round() as i32;
        aqui - std::mem::replace(&mut antes, aqui)
    };
    passadas(letra, px, texto).map(|m| m.into_iter().map(&mut salto).collect())
}

/// Writes a text with its upper left corner at `x`, `y`, in the font that is chosen in `dc`, which is `letra`'s in `px`.
///
/// # Safety
/// `dc` is a context of the caller's.
pub(in crate::panels) unsafe fn escreve(dc: HDC, letra: Letra<'_>, px: i32, [x, y]: [i32; 2], texto: &[u16]) {
    let saltos = saltos(letra, px, texto);
    let passos = saltos.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
    // SAFETY: the caller's context; the text and its steps are as many as is said.
    unsafe { ExtTextOutW(dc, x, y, 0, std::ptr::null(), texto.as_ptr(), texto.len() as u32, passos) };
}

/// A text in lines for which `cabe` holds: broken between words, between the signs of a script that has none, and within a word that is longer than
/// a line. (A line the text itself ends is one here too.)
pub(in crate::panels) fn linhas(texto: &str, mut cabe: impl FnMut(&str) -> bool) -> Vec<String> {
    let do_oriente = |c: char| ('\u{2e80}'..='\u{9fff}').contains(&c) || ('\u{f900}'..='\u{ffef}').contains(&c);
    let mut todas = Vec::new();
    for paragrafo in texto.split('\n') {
        let mut linha = String::new();
        // A word with the spaces before it.
        let mut pedaco = String::new();
        let mut poe = |linha: &mut String, pedaco: &mut String| {
            if pedaco.is_empty() {
                return;
            }
            if !cabe(&format!("{linha}{pedaco}")) {
                if !linha.trim().is_empty() {
                    todas.push(std::mem::take(linha).trim_end().to_owned());
                }
                *pedaco = pedaco.trim_start().to_owned();
                while pedaco.chars().count() > 1 && !cabe(pedaco) {
                    let mut fim = 0;
                    for (n, c) in pedaco.char_indices() {
                        if n > 0 && !cabe(&pedaco[..n + c.len_utf8()]) {
                            break;
                        }
                        fim = n + c.len_utf8();
                    }
                    let resto = pedaco.split_off(fim);
                    todas.push(std::mem::replace(pedaco, resto));
                }
            }
            linha.push_str(pedaco);
            pedaco.clear();
        };
        for c in paragrafo.trim_end_matches('\r').chars() {
            let acaba = c.is_whitespace() && !pedaco.trim().is_empty() || do_oriente(c) || pedaco.chars().next_back().is_some_and(do_oriente);
            // (What ends a sentence is not at the beginning of a line.)
            if acaba && !matches!(c, '\u{3001}' | '\u{3002}' | '\u{ff0c}' | '\u{ff01}' | '\u{ff1a}' | '\u{ff1b}' | '\u{ff1f}' | '\u{ff09}') {
                poe(&mut linha, &mut pedaco);
            }
            pedaco.push(c);
        }
        poe(&mut linha, &mut pedaco);
        todas.push(linha.trim_end().to_owned());
    }
    todas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letra() -> (Vec<u16>, &'static str) {
        let nome = crate::panels::arte::letra_de("a", false);
        (nome.encode_utf16().chain([0]).collect(), nome)
    }

    #[test]
    fn the_steps_add_up_and_a_space_is_as_wide_as_it_is_in_the_letters() {
        let (de_windows, nome) = letra();
        let letra = Letra { nome, de_windows: &de_windows, forte: false };
        let texto: Vec<u16> = "Mods do jogo, e o que eles fazem".encode_utf16().collect();
        for px in 9..60 {
            let saltos = saltos(letra, px, &texto).unwrap();
            let larga = larga(letra, px, &texto).unwrap();
            assert_eq!(saltos.len(), texto.len());
            assert!((saltos.iter().sum::<i32>() - larga).abs() <= 1, "{px}");
            // Every space is as wide as the others, and no narrower than the letters say. (A pixel more: where a sum falls on a half.)
            let espaco = (medidas(letra, &[0x20]).unwrap()[0] * px as f32).ceil() as i32;
            for (salto, _) in saltos.iter().zip(&texto).filter(|(_, u)| **u == 0x20) {
                assert!((espaco..=espaco + 1).contains(salto), "{px}: {salto} of {espaco}");
            }
            assert_eq!(cabem(letra, px, &texto, larga), Some(texto.len()));
            assert!(cabem(letra, px, &texto, larga / 2).unwrap() < texto.len());
            assert_eq!(cabem(letra, px, &texto, 0), Some(0));
        }
        assert!(larga(letra, 20, &"\u{1f600}".encode_utf16().collect::<Vec<_>>()).is_none(), "Windows is asked");
    }

    #[test]
    fn a_text_is_broken_between_words_and_within_one_that_is_too_long() {
        let em = |texto: &str, letras: usize| linhas(texto, |l| l.trim_end().chars().count() <= letras);
        assert_eq!(em("um dois tres", 7), ["um dois", "tres"]);
        assert_eq!(em("um dois tres", 99), ["um dois tres"]);
        assert_eq!(em("a\n\nb", 9), ["a", "", "b"]);
        assert_eq!(em("ver github.com/uma/pagina aqui", 10), ["ver", "github.com", "/uma/pagin", "a aqui"]);
        assert_eq!(em("保存设置。好", 3), ["保存设", "置。好"]);
        assert_eq!(em("", 3), [""]);
        // Not even one letter: one each, and it ends.
        assert_eq!(em("abc", 0), ["a", "b", "c"]);
    }
}
