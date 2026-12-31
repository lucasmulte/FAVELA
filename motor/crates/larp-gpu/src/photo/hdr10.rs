//! A cor de um quadro em HDR10 (PQ, BT.2020, 10 bits) como uma imagem comum a mostra (sRGB, 8 bits).
//!
//! Copiado do Tequila-FPS (GPL-3.0-or-later), `crates/larp-gpu/src/capture.rs`: `pq_to_nits`, `roll_off`
//! e o ramo `Rgb10A2Hdr10`. O motor nativo usa a mesma conta nas fotos dele, então as fotos dos dois saem
//! com a mesma cor.

use std::sync::LazyLock;

/// Quantos nits vale um sinal PQ de 0 a 1 (SMPTE ST 2084).
fn pq_to_nits(v: f32) -> f32 {
    const M1: f32 = 2610.0 / 16384.0;
    const M2: f32 = 2523.0 / 4096.0 * 128.0;
    const C1: f32 = 3424.0 / 4096.0;
    const C2: f32 = 2413.0 / 4096.0 * 32.0;
    const C3: f32 = 2392.0 / 4096.0 * 32.0;
    let p = v.clamp(0.0, 1.0).powf(1.0 / M2);
    10_000.0 * ((p - C1).max(0.0) / (C2 - C3 * p).max(1e-6)).powf(1.0 / M1)
}

/// [`pq_to_nits`] de cada um dos 1024 valores: um quadro tem milhões deles.
static NITS: LazyLock<Vec<f32>> = LazyLock::new(|| (0..1024).map(|code| pq_to_nits(code as f32 / 1023.0)).collect());

/// A luz, onde 1 é o branco da interface: igual até a metade dele, e dali para cima dobrada, para o que
/// brilha mais que o branco ainda ter diferença numa imagem que não passa dele.
fn roll_off(v: f32) -> f32 {
    const KNEE: f32 = 0.5;
    if v <= KNEE { v } else { KNEE + (1.0 - KNEE) * (v - KNEE) / (1.0 - 2.0 * KNEE + v) }
}

/// Luz linear de 0 a 1 em sRGB de 8 bits.
fn srgb(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round() as u8
}

/// Os três valores de 10 bits de um ponto em sRGB de 8 bits, numa tela com o branco da interface em
/// `paper_white` nits.
pub(super) fn to_srgb(codes: [u32; 3], paper_white: f32) -> [u8; 3] {
    let scale = 1.0 / paper_white.max(crate::hdr::PAPER_WHITE_RANGE.0);
    let [r, g, b] = codes.map(|code| NITS[(code & 0x3ff) as usize] * scale);
    // De BT.2020 para BT.709, em luz linear.
    [
        1.660_491 * r - 0.587_641 * g - 0.072_850 * b,
        -0.124_550 * r + 1.132_900 * g - 0.008_349 * b,
        -0.018_151 * r - 0.100_579 * g + 1.118_730 * b,
    ]
    .map(|light| srgb(roll_off(light.max(0.0))))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Nits em PQ, de 0 a 1.
    fn pq(nits: f32) -> f32 {
        let p = (nits / 10_000.0).clamp(0.0, 1.0).powf(2610.0 / 16384.0);
        ((0.835_937_5 + 18.851_562_5 * p) / (1.0 + 18.6875 * p)).powf(78.843_75)
    }

    /// O ponto que uma tela em HDR10 recebe para a cor sRGB `c`, com o branco em `paper_white` nits.
    pub(in crate::photo) fn signal(c: [u8; 3], paper_white: f32) -> u32 {
        let [r, g, b] = c.map(|c| {
            let c = f32::from(c) / 255.0;
            if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        });
        let wide = [
            0.627_403_9 * r + 0.329_283 * g + 0.043_313_1 * b,
            0.069_097_3 * r + 0.919_540_4 * g + 0.011_362_3 * b,
            0.016_391_4 * r + 0.088_013_3 * g + 0.895_595_3 * b,
        ];
        let [r, g, b] = wide.map(|light| (pq(light * paper_white) * 1023.0).round() as u32);
        r | g << 10 | b << 20
    }

    /// Um cinza de `nits` nas três cores.
    fn grey(nits: f32, paper_white: f32) -> [u8; 3] {
        to_srgb([(pq(nits) * 1023.0).round() as u32; 3], paper_white)
    }

    #[test]
    fn known_lights_have_their_grey() {
        // (O preto, o cinza de 18 %, metade do branco, o branco e dois brilhos acima dele.)
        for (nits, want) in [(0.0, 0u8), (27.0, 118), (75.0, 188), (150.0, 225), (450.0, 245), (1000.0, 251)] {
            for c in grey(nits, 150.0) {
                assert!(c.abs_diff(want) <= 2, "{nits} nits: {c}, e não {want}");
            }
        }
        // O branco da interface em outro brilho não muda a foto: 18 % dele é o mesmo cinza.
        for white in [80.0, 200.0, 500.0] {
            assert!(grey(0.18 * white, white).iter().all(|c| c.abs_diff(118) <= 2), "branco em {white} nits");
        }
    }

    #[test]
    fn the_light_only_rises_and_never_jumps() {
        let greys: Vec<u8> = (0..1024).map(|code| to_srgb([code; 3], 150.0)[1]).collect();
        assert!(greys.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] <= 2));
        assert_eq!((greys[0], roll_off(0.5)), (0, 0.5));
        assert!(greys[1023] >= 253);
    }

    #[test]
    fn a_colour_stays_the_colour_it_was() {
        for c in [[170u8, 40, 30], [40, 150, 60], [30, 60, 170], [180, 170, 40], [12, 14, 20]] {
            let v = signal(c, 150.0);
            let got = to_srgb([v & 0x3ff, v >> 10 & 0x3ff, v >> 20 & 0x3ff], 150.0);
            assert!((0..3).all(|i| got[i].abs_diff(c[i]) <= 3), "{c:?} virou {got:?}");
        }
    }
}
