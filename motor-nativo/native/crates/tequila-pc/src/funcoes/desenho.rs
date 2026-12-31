//! The picture of an achievement's notice: the player's own copy on this PC (`icones/<id>.png` beside the names' file, where the launcher keeps them),
//! read on the achievements' own thread. A wide one fills a card's shape, what is past the edges cut; a square one is kept whole. No picture of the
//! game's is part of the program: without one the notice has its cup. From FAVELA's older engine (`larp-gpu/src/menu/notice_art.rs`, GPL-3.0-or-later).
use std::path::Path;
use std::sync::Arc;

use tequila_overlay::overlay::trophy::Picture;

/// Its height in pixels: twice what the notice draws at the most.
const ALTO: u32 = 256;
/// A file past this is none of the launcher's.
const MAIOR: u64 = 32 << 20;

/// Whether `nome` may be a picture's file name: letters, digits, hyphens, underlines, and dots in the middle (never a way out of the folder).
fn nome_simples(nome: &str) -> bool {
    !nome.is_empty() && nome.len() <= 128 && !nome.starts_with('.') && !nome.ends_with('.') && nome.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The picture `nome` of `pasta`; none: there is no such file, or it is no picture.
pub(crate) fn le(pasta: &Path, nome: &str) -> Option<Arc<Picture>> {
    if !nome_simples(nome) {
        return None;
    }
    let arquivo = pasta.join(format!("{nome}.png"));
    if std::fs::metadata(&arquivo).ok().filter(|m| m.is_file() && m.len() <= MAIOR).is_none() {
        tracing::debug!("trophy: no picture for {nome}");
        return None;
    }
    let Some((w, h, bgra)) = crate::achievements::picture_file(&arquivo) else {
        tracing::warn!("trophy: the picture of {nome} cannot be read");
        return None;
    };
    Some(Arc::new(pronto([w, h], &bgra)))
}

/// Cut to its shape, small, and its colours multiplied by how much they cover.
fn pronto([w, h]: [u32; 2], bgra: &[u8]) -> Picture {
    // (Wide: 16 to 9. Else as it is, at most that wide.)
    let corta_w = if w * 10 >= h * 14 { w.min(h * 16 / 9) } else { w }.max(1);
    let corta_h = if w * 10 >= h * 14 { h.min(w * 9 / 16) } else { h }.max(1);
    let [x0, y0] = [(w - corta_w) / 2, (h - corta_h) / 2];
    let alto = ALTO.min(corta_h);
    let largo = (corta_w * alto / corta_h).clamp(1, 2 * alto);
    let faixa = |n: u32, de: u32, para: u32| (n * de / para, ((n + 1) * de).div_ceil(para).max(n * de / para + 1).min(de));
    let mut pixels = Vec::with_capacity((largo * alto) as usize);
    for y in 0..alto {
        let (de_y, ate_y) = faixa(y, corta_h, alto);
        for x in 0..largo {
            let (de_x, ate_x) = faixa(x, corta_w, largo);
            let mut soma = [0u64; 4];
            for fy in de_y..ate_y {
                for fx in de_x..ate_x {
                    let at = (((y0 + fy) * w + x0 + fx) * 4) as usize;
                    let a = u64::from(bgra[at + 3]);
                    for (c, de) in [2, 1, 0].into_iter().enumerate() {
                        soma[c] += u64::from(bgra[at + de]) * a;
                    }
                    soma[3] += a;
                }
            }
            let n = u64::from((ate_y - de_y) * (ate_x - de_x));
            pixels.push([(soma[0] / (255 * n)) as u8, (soma[1] / (255 * n)) as u8, (soma[2] / (255 * n)) as u8, (soma[3] / n) as u8]);
        }
    }
    Picture { size: [largo, alto], pixels }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_picture_is_cut_and_a_square_one_kept_whole() {
        let liso = |w: u32, h: u32, cor: [u8; 4]| cor.repeat((w * h) as usize);
        let largo = pronto([1920, 600], &liso(1920, 600, [10, 20, 30, 255]));
        assert_eq!(largo.size, [1066 * 256 / 600, 256]);
        assert!(largo.pixels.iter().all(|p| *p == [30, 20, 10, 255]));
        let quadrado = pronto([512, 512], &liso(512, 512, [200, 100, 50, 128]));
        assert_eq!((quadrado.size, quadrado.pixels[0]), ([256, 256], [25, 50, 100, 128]));
        // A small one is not blown up.
        assert_eq!(pronto([64, 64], &liso(64, 64, [1, 2, 3, 0])).size, [64, 64]);
    }

    #[test]
    fn a_name_is_never_a_way_out_of_the_folder() {
        assert!(nome_simples("12") && nome_simples("favela.first-start"));
        assert!(!nome_simples("") && !nome_simples("..") && !nome_simples("a/b") && !nome_simples("..\\x") && !nome_simples("c:x"));
        assert!(le(Path::new("nowhere"), "3").is_none());
    }
}
