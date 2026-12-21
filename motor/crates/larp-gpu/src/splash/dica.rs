//! FAVELA (20/12/2026): the tip of a long wait, in the game's own loading
//! screen (`super::Estilo::Jogo`): a small card that comes down from the top,
//! says one thing, and goes up again. Never there all the time: the first
//! after 20 s of waiting, one each 75 s at most, three in an opening.
//! `LARP_SPLASH_TIPS=0`: none.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::linha::{Letras, bytes, escala, sobre};

const PRIMEIRA: Duration = Duration::from_secs(20);
const CADA: Duration = Duration::from_secs(75);
const NO_MAXIMO: usize = 3;
/// No tip with less than this left: it would be cut short.
const FALTANDO: u64 = 30;

const DESCE: Duration = Duration::from_millis(420);
const SOBE: Duration = Duration::from_millis(320);
/// With reduced motion it comes and goes where it is.
const CALMA: Duration = Duration::from_millis(150);

const DO_ALTO: f32 = 40.0;
const LARGURA: f32 = 480.0;
const DENTRO: (f32, f32) = (20.0, 13.0);
const CANTO: f32 = 8.0;

/// The tips (i18n keys), in their order; the first opening's own first.
const DICAS: [&str; 5] = ["splash.tip.menu", "splash.tip.search", "splash.tip.preset", "splash.tip.mods", "splash.tip.mark"];

/// The `n`th tip of an opening (`cold`: the first of this cache).
fn dica(n: usize, cold: bool) -> &'static str {
    match (n, cold) {
        (0, true) => "splash.tip.once",
        (n, true) => DICAS[(n - 1) % DICAS.len()],
        (n, false) => DICAS[n % DICAS.len()],
    }
}

/// Which tips were shown, and when the last was.
#[derive(Debug, Default)]
pub(super) struct Agenda {
    shown: usize,
    last: Option<Instant>,
}

impl Agenda {
    /// The tip to show `now`, if one is due: waiting since `since`, `left`
    /// seconds to go (none: not known). `quiet`: not now (the preparation
    /// ended, or a key is held).
    pub(super) fn vez(&mut self, now: Instant, since: Instant, left: Option<u64>, cold: bool, quiet: bool) -> Option<&'static str> {
        if quiet || self.shown >= NO_MAXIMO || left.is_some_and(|s| s < FALTANDO) {
            return None;
        }
        let due = match self.last {
            None => now.saturating_duration_since(since) >= PRIMEIRA,
            Some(last) => now.saturating_duration_since(last) >= CADA,
        };
        due.then(|| {
            self.last = Some(now);
            self.shown += 1;
            dica(self.shown - 1, cold)
        })
    }
}

/// How long a tip of `letters` stays still, to be read.
fn fica(letters: usize) -> Duration {
    Duration::from_millis((letters as u64 * 60).clamp(6_000, 9_000))
}

/// A tip drawn: RGBA with the alpha multiplied in.
#[derive(Debug)]
pub(crate) struct Cartao {
    pub(crate) number: u64,
    pub(crate) size: (u32, u32),
    pub(crate) rgba: Vec<u8>,
    /// Its left side, and its top once it is down.
    at: (i32, i32),
    /// The picture it was drawn for.
    pub(crate) output: (u32, u32),
    began: Instant,
    stays: Duration,
}

/// Where a card `high` pixels tall is `since` it began to come: its top and
/// its alpha; none once it is gone. `down`: its top when it is down.
fn onde(since: Duration, stays: Duration, high: i32, down: i32, calm: bool) -> Option<(i32, f32)> {
    let (come, go) = if calm { (CALMA, CALMA) } else { (DESCE, SOBE) };
    let t = |d: Duration, of: Duration| (d.as_secs_f32() / of.as_secs_f32()).clamp(0.0, 1.0);
    // How much of it is down, 0 to 1.
    let far = if since < come {
        // Fast, then slowing down to its place.
        1.0 - (1.0 - t(since, come)).powi(4)
    } else if since < come + stays {
        1.0
    } else if since < come + stays + go {
        1.0 - t(since - come - stays, go).powi(3)
    } else {
        return None;
    };
    Some(if calm { (down, far) } else { (down - ((1.0 - far) * (down + high) as f32).round() as i32, 1.0) })
}

static AGORA: Mutex<Option<Arc<Cartao>>> = Mutex::new(None);

/// The tip to lay over this frame: its picture, where, and its alpha.
pub(crate) fn no_quadro(output: (u32, u32)) -> Option<(Arc<Cartao>, (i32, i32), f32)> {
    // (Never waited for on the present's thread.)
    let card = AGORA.try_lock().ok()?.clone()?;
    if card.output != output {
        return None;
    }
    let (y, alpha) = onde(card.began.elapsed(), card.stays, card.size.1 as i32, card.at.1, super::calm())?;
    Some((card.clone(), (card.at.0, y), alpha))
}

/// The tip goes now (the preparation ended): up, from where it stands.
pub(super) fn recolhe() {
    let mut now = AGORA.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(card) = now.as_ref()
        && card.began.elapsed() >= DESCE
        && card.began.elapsed() < DESCE + card.stays
    {
        let went = Cartao {
            number: card.number,
            size: card.size,
            rgba: card.rgba.clone(),
            at: card.at,
            output: card.output,
            began: card.began,
            stays: card.began.elapsed().saturating_sub(DESCE),
        };
        *now = Some(Arc::new(went));
    }
}

/// What a tip holds is let go: at once (`all`), or once it is gone.
pub(super) fn solta(all: bool) {
    let mut now = AGORA.lock().unwrap_or_else(|e| e.into_inner());
    if now.as_ref().is_some_and(|c| all || c.began.elapsed() > DESCE + c.stays + SOBE) {
        *now = None;
    }
}

/// Draws `key`'s tip for a picture of `output` and begins to show it.
pub(super) fn mostra(key: &'static str, output: (u32, u32), face: &str) {
    let text = larp_core::i18n::text(key);
    static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let Some((size, rgba)) = desenha(text, output, face) else { return };
    let u = escala(output.0 as i32, output.1 as i32);
    let at = ((output.0 as i32 - size.0 as i32) / 2, (DO_ALTO * u).round() as i32);
    let stays = fica(text.chars().count());
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    tracing::info!(target: "larp_gpu::host", tip = key, stays_ms = stays.as_millis() as u64, "splash: a tip comes down and goes (LARP_SPLASH_TIPS=0: none)");
    *AGORA.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(Cartao { number, size, rgba, at, output, began: Instant::now(), stays }));
}

/// `text` in lines no wider than `most` (`wide` gives a text's width): one,
/// or two, parted at the end of a sentence, else where they are nearest to each
/// other in width; none if two do not do.
fn linhas(text: &str, most: i32, mut wide: impl FnMut(&str) -> i32) -> Option<Vec<String>> {
    if wide(text) <= most {
        return Some(vec![text.to_owned()]);
    }
    let spaced = text.split(' ').count() > 4;
    text.char_indices()
        .skip(1)
        .filter(|(_, c)| if spaced { *c == ' ' } else { !"，。、：；？！”）」".contains(*c) })
        .map(|(at, _)| (text[..at].trim_end().to_owned(), text[at..].trim_start().to_owned()))
        .map(|(a, b)| (wide(&a).max(wide(&b)), a, b))
        .filter(|(w, ..)| *w <= most)
        .min_by_key(|(w, a, _)| (!a.ends_with(['.', '?', '!', '。', '？', '！']), *w))
        .map(|(_, a, b)| vec![a, b])
}

/// The card's picture and its size.
pub(super) fn desenha(text: &str, output: (u32, u32), face: &str) -> Option<((u32, u32), Vec<u8>)> {
    let u = escala(output.0 as i32, output.1 as i32);
    let px = |v: f32| (v * u).round() as i32;
    let most = px(LARGURA - 2.0 * DENTRO.0).min(output.0 as i32 - 2 * px(DENTRO.0) - 16);
    let row = px(23.0);
    let mut letras = Letras::new(most.max(1), 2 * row, face)?;
    let mut size = 16.0 * u;
    let lines = loop {
        if let Some(lines) = linhas(text, most, |s| letras.largura(s, size, 500)) {
            break lines;
        }
        size *= 0.94;
        if size < 8.0 {
            return None;
        }
    };
    letras.limpa();
    let widths: Vec<i32> = lines.iter().map(|s| letras.largura(s, size, 500)).collect();
    let text_w = widths.iter().copied().max()?.min(most);
    for (i, (line, w)) in lines.iter().zip(&widths).enumerate() {
        letras.escreve(line, size, 500, ((text_w - w) / 2, i as i32 * row), row);
    }
    let (pad_x, pad_y) = (px(DENTRO.0), px(DENTRO.1));
    let (w, h) = (text_w + 2 * pad_x, lines.len() as i32 * row + 2 * pad_y);
    let (radius, line) = (CANTO * u, u.round().max(1.0));
    let cover = letras.cobre();
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            // How far inside the rounded rectangle the pixel's middle is.
            let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5);
            let (dx, dy) = ((x as f32 + 0.5 - cx).abs() - (cx - radius), (y as f32 + 0.5 - cy).abs() - (cy - radius));
            let inside = radius - (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0));
            let ground = (inside + 0.5).clamp(0.0, 1.0);
            let mut p = sobre([0.0; 4], [13, 14, 16], 0.84 * ground);
            let edge = ground * (1.0 - (inside - line + 0.5).clamp(0.0, 1.0));
            p = sobre(p, [0xf4, 0xf1, 0xea], 0.10 * edge);
            let (tx, ty) = (x - pad_x, y - pad_y);
            if tx >= 0 && tx < text_w && ty >= 0 && ty < lines.len() as i32 * row {
                let c = (cover[(ty * most + tx) as usize] >> 8 & 0xff) as f32 / 255.0;
                p = sobre(p, [0xf4, 0xf1, 0xea], c);
            }
            out.extend_from_slice(&bytes(p));
        }
    }
    Some(((w as u32, h as u32), out))
}

/// `LARP_SPLASH_TIPS`: the tips (the default), or `0`: none.
pub(super) fn ligadas() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::chave(std::env::var("LARP_SPLASH_TIPS").ok().as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poucas_vezes_e_so_numa_espera_longa() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let mut a = Agenda::default();
        assert_eq!(a.vez(s(19), t0, None, true, false), None);
        assert_eq!(a.vez(s(20), t0, Some(25), true, false), None, "nearly over: none");
        assert_eq!(a.vez(s(20), t0, None, true, true), None, "a key held, or ended");
        assert_eq!(a.vez(s(21), t0, Some(200), true, false), Some("splash.tip.once"));
        assert_eq!(a.vez(s(95), t0, Some(200), true, false), None);
        assert_eq!(a.vez(s(96), t0, Some(200), true, false), Some(DICAS[0]));
        assert_eq!(a.vez(s(171), t0, Some(200), true, false), Some(DICAS[1]));
        assert_eq!(a.vez(s(4000), t0, None, true, false), None, "three and no more");
        // A cache that is not new never says it is the first opening.
        assert_eq!(Agenda::default().vez(s(30), t0, None, false, false), Some(DICAS[0]));
    }

    #[test]
    fn desce_fica_e_some() {
        let ms = Duration::from_millis;
        let stays = fica(60);
        assert_eq!((fica(10), stays, fica(500)), (ms(6000), ms(6000), ms(9000)));
        let at = |t: Duration, calm: bool| onde(t, stays, 70, 40, calm);
        assert_eq!(at(Duration::ZERO, false), Some((-70, 1.0)), "out of the picture");
        assert_eq!(at(DESCE, false), Some((40, 1.0)));
        assert_eq!(at(DESCE + stays - ms(1), false), Some((40, 1.0)));
        let up = at(DESCE + stays + SOBE - ms(5), false).unwrap().0;
        assert!(up < 0, "{up}");
        assert_eq!(at(DESCE + stays + SOBE, false), None, "nothing left of it");
        let tops: Vec<i32> = (0..=420).map(|t| at(ms(t), false).unwrap().0).collect();
        assert!(tops.windows(2).all(|w| w[0] <= w[1]), "only down");
        // Reduced motion: never moves.
        assert!((0..6300).step_by(50).filter_map(|t| at(ms(t), true)).all(|(y, _)| y == 40));
        assert_eq!(at(CALMA + stays + CALMA, true), None);
    }

    #[test]
    fn uma_frase_em_ate_duas_linhas() {
        let wide = |s: &str| s.chars().count() as i32 * 10;
        assert_eq!(linhas("curta", 100, wide), Some(vec!["curta".into()]));
        let two = linhas("uma frase que nao cabe em uma linha", 200, wide).unwrap();
        assert_eq!(two.len(), 2);
        assert_eq!(two.join(" "), "uma frase que nao cabe em uma linha");
        assert!((wide(&two[0]) - wide(&two[1])).abs() <= 40, "{two:?}");
        assert_eq!(linhas("uma frase que nao cabe nem em duas linhas destas", 100, wide), None);
        assert_eq!(linhas("Uma frase curta. E outra que vem logo depois dela", 400, wide).unwrap()[0], "Uma frase curta.");
        let zh = linhas("首次启动会一次性准备所有内容，之后会快得多。", 130, wide).unwrap();
        assert!(zh.len() == 2 && !zh[1].starts_with('，'), "{zh:?}");
    }

    #[test]
    fn o_cartao_e_pequeno_em_todos_os_idiomas() {
        let _idioma = super::super::idioma_de_teste();
        for l in ["pt-BR", "en", "de", "fr", "pl", "tr", "zh-CN", "zh-TW"] {
            larp_core::i18n::set_language(Some(l));
            for key in DICAS.iter().chain(&["splash.tip.once"]) {
                for out in [(1280u32, 720u32), (1920, 1080), (3440, 1440)] {
                    let u = escala(out.0 as i32, out.1 as i32);
                    let (size, rgba) = desenha(larp_core::i18n::text(key), out, "Segoe UI").expect(key);
                    assert!(size.0 as f32 <= 481.0 * u && size.1 as f32 <= 74.0 * u, "{l} {key}: {size:?}");
                    assert_eq!(rgba.len(), (size.0 * size.1 * 4) as usize);
                    assert!(rgba.chunks_exact(4).all(|p| p[..3].iter().all(|&c| c <= p[3])));
                    assert!(rgba[3] < 60, "a round corner");
                }
            }
        }
        larp_core::i18n::set_language(Some("pt-BR"));
    }
}
