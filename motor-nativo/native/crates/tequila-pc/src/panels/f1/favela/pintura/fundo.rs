//! What the menu is painted on: the box with its thin edge, its glass and its shadow, made once for a size and kept. It is the kit's picture
//! stretched between its corners; without the pictures it is drawn here, near the same. (The look is that of FAVELA's older engine, `larp-gpu`
//! `menu/look.rs`, GPL-3.0-or-later.)
use super::super::arte;
use std::sync::{Arc, Mutex, PoisonError};

/// What there is around the box, for its shadow, in units.
pub(super) const FORA: f32 = 12.0;
/// The corners of the picture in its own pixels, and what they measure on the screen in units.
const CANTO_DA_ARTE: usize = 96;
const CANTO: f32 = 32.0;
/// How solid the picture's own glass is.
const DA_ARTE: f32 = 0.76;

/// How solid the glass is for how much of the game the player lets through (`cobre`, in percent): the picture's own at 80.
pub(super) fn vidro(cobre: u8) -> f32 {
    let c = f32::from(cobre.clamp(40, 100));
    if c <= 80.0 { 0.60 + (c - 40.0) / 40.0 * (DA_ARTE - 0.60) } else { DA_ARTE + (c - 80.0) / 20.0 * (0.90 - DA_ARTE) }
}

/// One side of the picture for each pixel of the canvas's: where it begins and ends there.
fn faixas(de: usize, para: usize, canto: f32) -> Vec<(f32, f32)> {
    let c = CANTO_DA_ARTE as f32;
    let canto = canto.min(para as f32 / 2.0);
    let (meio, sobra) = ((para as f32 - 2.0 * canto).max(0.001), (de - 2 * CANTO_DA_ARTE) as f32);
    let na_arte = |v: f32| {
        if v <= canto {
            v * c / canto
        } else if v >= para as f32 - canto {
            de as f32 - (para as f32 - v) * c / canto
        } else {
            c + (v - canto) * sobra / meio
        }
    };
    (0..para).map(|n| (na_arte(n as f32), na_arte((n + 1) as f32))).collect()
}

/// The mean of the picture's row or column `de` over each of `faixas`: what each is made of, and how much of each.
fn partes(faixas: &[(f32, f32)], de: usize) -> Vec<Vec<(usize, f32)>> {
    let de_uma = |&(a, b): &(f32, f32)| {
        // (A picture smaller than its place: the pixel in the middle and the one after it.)
        if b - a < 1.0 {
            let meio = ((a + b) / 2.0 - 0.5).clamp(0.0, (de - 1) as f32);
            let n = meio as usize;
            return vec![(n, 1.0 - meio.fract()), ((n + 1).min(de - 1), meio.fract())];
        }
        let todas: Vec<(usize, f32)> = (a.floor() as usize..(b.ceil() as usize).min(de)).map(|n| (n, (b.min((n + 1) as f32) - a.max(n as f32)).max(0.0))).collect();
        let soma: f32 = todas.iter().map(|p| p.1).sum::<f32>().max(0.0001);
        todas.into_iter().map(|(n, p)| (n, p / soma)).collect()
    };
    faixas.iter().map(de_uma).collect()
}

/// A pixel as the canvas keeps it: blue, green, red, and its cover (1: nothing is there).
fn guarda(cor: [f32; 3], a: f32) -> [u8; 4] {
    let [b, g, r] = cor.map(|c| c.round().clamp(0.0, 255.0) as u8);
    [b, g, r, ((a * 255.0).round() as u8).max(1)]
}

fn da_arte(f: &arte::Figura, (w, h): (usize, usize), k: f32, vidro: f32) -> Vec<u8> {
    let (fw, fh) = (f.tamanho.0 as usize, f.tamanho.1 as usize);
    // (The glass of the picture is thinner or thicker as the player has it; its edge and its shadow are as they are.)
    let limpa = |t: &[u8]| -> [f32; 4] {
        let e_vidro = (188..=200).contains(&t[3]) && t[2] < 90;
        let a = f32::from(t[3]) / 255.0 * if e_vidro { vidro / DA_ARTE } else { 1.0 };
        [f32::from(t[0]) * a, f32::from(t[1]) * a, f32::from(t[2]) * a, a]
    };
    let colunas = partes(&faixas(fw, w, CANTO * k), fw);
    let linhas = partes(&faixas(fh, h, CANTO * k), fh);
    // Each row of the picture made as wide as the canvas is, once: the next one down is made of the same ones and one more.
    let mut feitas: Vec<(usize, Vec<[f32; 4]>)> = Vec::new();
    let mut saida = Vec::with_capacity(w * h * 4);
    for linha in &linhas {
        feitas.retain(|(n, _)| linha.iter().any(|(m, _)| m == n));
        for &(n, _) in linha {
            if feitas.iter().any(|(m, _)| *m == n) {
                continue;
            }
            let da_arte = &f.texels[n * fw * 4..][..fw * 4];
            let larga = colunas
                .iter()
                .map(|partes| {
                    let mut soma = [0f32; 4];
                    for &(u, quanto) in partes {
                        for (s, c) in soma.iter_mut().zip(limpa(&da_arte[u * 4..][..4])) {
                            *s += c * quanto;
                        }
                    }
                    soma
                })
                .collect();
            feitas.push((n, larga));
        }
        let usadas: Vec<(&[[f32; 4]], f32)> = linha.iter().filter_map(|&(n, quanto)| Some((feitas.iter().find(|(m, _)| *m == n)?.1.as_slice(), quanto))).collect();
        for x in 0..w {
            let mut soma = [0f32; 4];
            for &(larga, quanto) in &usadas {
                for (s, c) in soma.iter_mut().zip(larga[x]) {
                    *s += c * quanto;
                }
            }
            let a = soma[3].min(1.0);
            let cor = if a > 0.002 { [soma[0] / soma[3], soma[1] / soma[3], soma[2] / soma[3]] } else { [0.0; 3] };
            saida.extend_from_slice(&guarda(cor, a));
        }
    }
    saida
}

/// The box without the kit's picture.
fn desenhado((w, h): (usize, usize), k: f32, vidro: f32) -> Vec<u8> {
    const EM_CIMA: [f32; 3] = [45.0, 32.0, 35.0];
    const EM_BAIXO: [f32; 3] = [35.0, 24.0, 25.0];
    const BORDA: [f32; 3] = [111.0, 144.0, 211.0];
    let (fora, raio, grossa) = (FORA * k, 15.0 * k, (1.5 * k).max(1.0));
    let (hx, hy) = (w as f32 / 2.0 - fora - raio, h as f32 / 2.0 - fora - raio);
    let mut saida = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let t = y as f32 / h as f32;
        let cor: [f32; 3] = std::array::from_fn(|n| EM_CIMA[n] + (EM_BAIXO[n] - EM_CIMA[n]) * t);
        let qy = (y as f32 + 0.5 - h as f32 / 2.0).abs() - hy;
        for x in 0..w {
            let qx = (x as f32 + 0.5 - w as f32 / 2.0).abs() - hx;
            let longe = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - raio;
            let dentro = (0.5 - longe).clamp(0.0, 1.0);
            let borda = dentro * (0.5 + longe + grossa).clamp(0.0, 1.0);
            // The shadow, less and less away from the box.
            let sombra = if dentro < 1.0 { 0.30 * (1.0 - longe.max(0.0) / fora).clamp(0.0, 1.0).powi(2) } else { 0.0 };
            let caixa = vidro + (1.0 - vidro) * borda;
            let a = dentro * caixa + (1.0 - dentro) * sombra;
            let parte = if a > 0.0 { dentro * caixa / a } else { 0.0 };
            saida.extend_from_slice(&guarda(std::array::from_fn(|n| (cor[n] + (BORDA[n] - cor[n]) * borda) * parte), a));
        }
    }
    saida
}

/// The box `w` by `h` pixels with what is around it, a unit being `k` pixels and its glass `cobre` percent solid.
pub(super) fn feito(w: u32, h: u32, k: f32, cobre: u8) -> Arc<Vec<u8>> {
    type Feito = ((u32, u32, u8), Arc<Vec<u8>>);
    static FEITO: Mutex<Option<Feito>> = Mutex::new(None);
    if let Some((quem, chao)) = FEITO.lock().unwrap_or_else(PoisonError::into_inner).as_ref()
        && *quem == (w, h, cobre)
    {
        return chao.clone();
    }
    let (tamanho, vidro) = ((w as usize, h as usize), vidro(cobre));
    let chao = Arc::new(arte::painel().map_or_else(|| desenhado(tamanho, k, vidro), |f| da_arte(&f, tamanho, k, vidro)));
    *FEITO.lock().unwrap_or_else(PoisonError::into_inner) = Some(((w, h, cobre), chao.clone()));
    chao
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn the_box_has_its_glass_its_edge_and_nothing_at_the_corners() {
        assert!((vidro(80) - DA_ARTE).abs() < 1e-4 && (vidro(40) - 0.60).abs() < 1e-4 && (vidro(100) - 0.90).abs() < 1e-4);
        let (w, h) = (400usize, 300usize);
        let px = |chao: &[u8], x: usize, y: usize| <[u8; 4]>::try_from(&chao[(y * w + x) * 4..][..4]).unwrap();
        let chao = desenhado((w, h), 1.0, vidro(80));
        assert_eq!(chao.len(), w * h * 4);
        assert!((190..=197).contains(&px(&chao, 200, 150)[3]), "the glass");
        assert!(px(&chao, 12, 150)[3] == 255 && px(&chao, 12, 150)[2] > 180, "the edge, and it is amber");
        assert!(px(&chao, 0, 0)[3] < 12, "nothing at the corner");
        // A picture of one colour is that colour everywhere, whatever the size: its corners keep theirs.
        let (fw, fh) = (300u32, 280u32);
        let f = arte::Figura { tamanho: (fw, fh), texels: [40, 30, 35, 194].repeat((fw * fh) as usize) };
        for k in [0.67, 1.0, 2.0] {
            let feito = da_arte(&f, (w, h), k, 0.60);
            assert_eq!(feito.len(), w * h * 4);
            assert!(feito.chunks_exact(4).all(|t| t[..3] == [40, 30, 35] && (152..=154).contains(&t[3])), "{k}");
        }
        let lados = faixas(1920, 1504, 32.0);
        assert!(lados[0].0 == 0.0 && (lados[1503].1 - 1920.0).abs() < 0.01 && lados.windows(2).all(|p| (p[0].1 - p[1].0).abs() < 0.01));
    }
}
