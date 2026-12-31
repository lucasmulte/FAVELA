//! The panels as pictures to look at, for whoever wants to see them without the game: the tests called `retrato_...` paint each of them and write it
//! into the folder `LARP_TEST_PICTURES` names, over a scene made here (the dark one the older engine's pictures of its menu have, or a light one).
//! Without that they only see to it that it can be painted.
use std::path::PathBuf;

use super::Pane;

/// Where they go.
pub(super) fn pasta() -> Option<PathBuf> {
    std::env::var_os("LARP_TEST_PICTURES").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The scene under a panel at a place, in points of a picture 1080 lines high (`larp-gpu` `menu/retrato.rs`, GPL-3.0-or-later).
fn cena([x, y]: [u32; 2], clara: bool) -> [u32; 3] {
    match clara {
        true if (x / 37 + y / 23) % 5 == 0 => [250, 251, 252],
        true => [170 + y % 60, 200 + y % 40, 235],
        false => [14 + (x + y) % 18, 16 + x % 14, 22],
    }
}

/// Writes the panels over that scene as `nome-LxA.png`; the light one is for names that end so.
pub(super) fn grava(nome: &str, [w, h]: [u32; 2], panes: &[&Pane]) {
    for pane in panes {
        assert!(pane.at[0] + pane.size[0] <= w && pane.at[1] + pane.size[1] <= h, "{nome}: {:?} {:?} of {w}x{h}", pane.at, pane.size);
        assert!(pane.texels.iter().any(|t| t >> 24 > 200), "{nome}: there is nothing of it");
    }
    let Some(pasta) = pasta() else { return };
    let (clara, k) = (nome.ends_with("-clara"), 1080.0 / h as f32);
    let mut texels = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut cor = cena([(x as f32 * k) as u32, (y as f32 * k) as u32], clara);
            for pane in panes {
                let (px, py) = (x.wrapping_sub(pane.at[0]), y.wrapping_sub(pane.at[1]));
                if px < pane.size[0] && py < pane.size[1] {
                    let t = pane.texels[(py * pane.size[0] + px) as usize];
                    for (c, shift) in cor.iter_mut().zip([16, 8, 0]) {
                        *c = (*c * (255 - (t >> 24)) / 255 + (t >> shift & 255)).min(255);
                    }
                }
            }
            texels.extend(cor.map(|c| c as u8));
        }
    }
    std::fs::create_dir_all(&pasta).unwrap();
    std::fs::write(pasta.join(format!("{nome}-{w}x{h}.png")), crate::render::pictures::png([w, h], &texels)).unwrap();
}

/// A page painted, at a place of its own.
pub(super) fn de_pagina(page: &super::page::Page, em: f32, at: impl FnOnce([u32; 2]) -> [u32; 2]) -> Pane {
    let (size, texels) = super::paint::paint(page, em).unwrap();
    Pane { at: at(size), size, texels }
}

/// In the middle.
pub(super) fn no_meio(picture: [u32; 2]) -> impl FnOnce([u32; 2]) -> [u32; 2] {
    move |size| [0, 1].map(|i| picture[i].saturating_sub(size[i]) / 2)
}

/// `faz` in Portuguese and in English, with no other test that has the language beside it.
pub(super) fn nas_duas(mut faz: impl FnMut(&'static str)) {
    let _so = crate::settings::alone();
    super::arte::letras();
    super::f1::look::favela::com_os_textos(true);
    // (As `start` does.)
    tequila_overlay::overlay::set_translator(larp_core::i18n::lookup);
    let era = larp_core::i18n::language();
    for lingua in ["pt-BR", "en"] {
        larp_core::i18n::set_language(Some(lingua));
        faz(lingua);
    }
    larp_core::i18n::set_language(Some(era));
    super::f1::look::favela::com_os_textos(false);
}

pub(super) const TELAS: [[u32; 2]; 4] = [[1920, 1080], [3840, 2160], [1280, 720], [2560, 1080]];
