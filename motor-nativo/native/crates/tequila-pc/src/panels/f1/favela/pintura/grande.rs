//! "Meu controle": the player's pad drawn large over the rows of its tab, with a line from each button to a label with what it does; the button of the
//! row picked is lit, and a click on a label or on the pad picks its row. (`larp-gpu` `menu/desenho.rs`, `paint` and `pad_layout`, GPL-3.0-or-later.)
use super::super::desenho::{self, Grande};
use super::*;

/// The labels' words: a button's name, and what it does; a label's inner margin, and the most it is high.
const NOME: f32 = 12.5;
const FAZ: f32 = 14.0;
const DENTRO: f32 = 8.0;
const ROTULO: f32 = 28.0;
/// What is between the drawing and the list under it.
const SOB: f32 = 14.0;

/// The room of the drawing, and the list's under it.
pub(super) fn reparte((x0, y0, x1, y1): Caixa) -> (Caixa, Caixa) {
    let alta = ((y1 - y0) * 0.56).min(560.0);
    ((x0, y0, x1, y0 + alta), (x0, y0 + alta + SOB, x1, y1))
}

struct Rotulo<'a> {
    parte: &'a desenho::Parte,
    caixa: Caixa,
    /// Its line, from it to the part.
    pontos: Vec<(f32, f32)>,
    /// How wide its two words are.
    nome: f32,
    faz: f32,
    esquerda: bool,
}

pub(super) fn pinta(t_: &mut Tela, g: &Grande, area: Caixa, hits: &mut Hits) {
    let (largo, alto) = (area.2 - area.0, area.3 - area.1);
    let coluna = (largo * 0.27).clamp(60.0, 320.0);
    let larga = (largo - 2.0 * coluna - 60.0).min(alto * 0.97 / g.razao).max(1.0);
    let alta = larga * g.razao;
    let k = t_.k;
    // (On whole pixels: the picture is made at just that size.)
    let em_px = [((area.0 + area.2 - larga) / 2.0 * k).round(), ((area.1 + area.3 - alta) / 2.0 * k).round(), (larga * k).round().max(1.0), (alta * k).round().max(1.0)];
    let da_figura = |t_: &mut Tela, arquivo: &str, [x, y, w, h]: [f32; 4]| {
        let (x0, y0) = ((em_px[0] + x * em_px[2]).round(), (em_px[1] + y * em_px[3]).round());
        let (w, h) = ((w * em_px[2]).round(), (h * em_px[3]).round());
        if let Some(pixels) = desenho::reduzida(&g.nome, arquivo, (w as u32, h as u32)) {
            t_.c.imagem(&pixels, (w as u32, h as u32), (x0, y0, w, h), 1.0, None);
        }
    };
    da_figura(t_, "base.png", [0.0, 0.0, 1.0, 1.0]);
    for p in g.partes.iter().filter(|p| p.acesa) {
        da_figura(t_, &format!("acesa/{}.png", p.peca), p.lugar.imagem);
    }
    let no_desenho = |[x, y]: [f32; 2]| ((em_px[0] + x * em_px[2]) / k, (em_px[1] + y * em_px[3]) / k);
    let (esquerdo, direito) = (em_px[0] / k, (em_px[0] + em_px[2]) / k);

    let (letra_nome, letra_faz) = (t_.face(NOME), t_.face(FAZ));
    let mut rotulos = Vec::new();
    for esquerda in [true, false] {
        let mut lado: Vec<&desenho::Parte> = g.partes.iter().filter(|p| p.lugar.esquerda == Some(esquerda) && p.lugar.ancora.is_some()).collect();
        lado.sort_by(|a, b| a.lugar.y.total_cmp(&b.lugar.y));
        // (Every label has its own row, also where the drawing is small.)
        let passo = alto / lado.len().max(1) as f32;
        let alta = ROTULO.min(passo - 2.0).max(1.0);
        for (n, parte) in lado.into_iter().enumerate() {
            let nome = t_.largura(&parte.botao, letra_nome).min(coluna * 0.45);
            let faz = t_.largura(&parte.faz, letra_faz).min(coluna - nome - 3.0 * DENTRO);
            let usa = nome + faz + 3.0 * DENTRO;
            let y = area.1 + (n as f32 + 0.5) * passo;
            let borda = if esquerda { esquerdo - 26.0 } else { direito + 26.0 };
            let x = if esquerda { borda - usa } else { borda };
            let mut pontos = vec![(borda, y), (borda + if esquerda { 14.0 } else { -14.0 }, y)];
            pontos.extend([parte.lugar.dobra, parte.lugar.ancora].into_iter().flatten().map(no_desenho));
            rotulos.push(Rotulo { parte, caixa: (x, y - alta / 2.0, x + usa, y + alta / 2.0), pontos, nome, faz, esquerda });
        }
    }
    // The lines first, each over a dark edge so that it is seen on any part of the drawing; the one picked last.
    for forte in [false, true] {
        for r in rotulos.iter().filter(|r| r.parte.escolhida == forte) {
            let (cor, grossa, alfa) = if forte { (AMBAR, 2.0, 1.0) } else { (TEXTO_2, 1.2, 0.8) };
            for (cor, grossa, alfa) in [(FUNDO, grossa + 2.0, 0.7), (cor, grossa, alfa)] {
                for par in r.pontos.windows(2) {
                    t_.c.traco((par[0].0 * k, par[0].1 * k), (par[1].0 * k, par[1].1 * k), grossa * k, cor, alfa);
                }
            }
            if let Some(&(x, y)) = r.pontos.last() {
                t_.placa((x - 4.5, y - 4.5, x + 4.5, y + 4.5), 4.5, FUNDO, 1.0);
                t_.placa((x - 3.5, y - 3.5, x + 3.5, y + 3.5), 3.5, cor, 1.0);
            }
        }
    }
    for r in rotulos {
        let escolhida = r.parte.escolhida;
        t_.placa(r.caixa, 6.0, FUNDO, 1.0);
        t_.borda(r.caixa, 6.0, if escolhida { 1.5 } else { 1.0 }, if escolhida { AMBAR } else { CONTORNO }, 1.0);
        let meio = (r.caixa.1 + r.caixa.3) / 2.0;
        let mut x = r.caixa.0 + DENTRO;
        let (nome, faz) = ((r.parte.botao.as_str(), letra_nome, TEXTO_2, r.nome), (r.parte.faz.as_str(), letra_faz, TEXTO, r.faz));
        // (Nearest the drawing is the button's own name.)
        for (texto, face, cor, usa) in if r.esquerda { [faz, nome] } else { [nome, faz] } {
            t_.cabe(x, meio, texto, face, cor, false, usa + 1.0);
            x += usa + DENTRO;
        }
        hits.rows.push((r.parte.linha, t_.lugar(r.caixa), None, None));
    }
    // (The smaller part before the larger.)
    let mut partes: Vec<(f32, usize, Caixa)> = Vec::new();
    for p in &g.partes {
        let Some([x, y, w, h]) = p.lugar.area else { continue };
        let ((x0, y0), (x1, y1)) = (no_desenho([x, y]), no_desenho([x + w, y + h]));
        partes.push((w * h, p.linha, (x0, y0, x1, y1)));
    }
    partes.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, linha, caixa) in partes {
        hits.rows.push((linha, t_.lugar(caixa), None, None));
    }
}
