//! FAVELA (20/12/2026): the preparation's progress inside the game's own
//! loading screen (`super::Estilo::Jogo`, the default): a small block in the
//! lower left corner, a label, a percentage, a thin line and the time left,
//! over a soft shade. Nothing else: no picture of ours, no name, no count, no
//! key written all the time.
//!
//! Here what it says ([`diz`], pure), the percentage that never goes back
//! ([`Conta`]) and its drawing ([`Pintor`]: GDI's letters as coverage, so that
//! the block is laid over the game's picture with its alpha, no ground of its
//! own). Who lays it: the present (`crate::overlay`) over the game's frames,
//! and the black window before the game presents any (`super::screen`).

use std::time::Duration;

/// The text's colour and the thin line's: one warm white.
const BRANCO: [u8; 3] = [0xf4, 0xf1, 0xea];
/// The shade behind the block (black's alpha): enough for 4.5:1 on plain white,
/// whole just round what is written ([`JUNTO`]) and then to nothing over
/// [`ALCANCE`], round, so that no box is seen.
const SOMBRA: f32 = 0.62;
const JUNTO: f32 = 6.0;
const ALCANCE: f32 = 180.0;
/// The second line's opacity, and the empty part of the thin line's.
const SEGUNDA: f32 = 0.92;
const TRILHO: f32 = 0.24;

/// The block's measures, for a picture 1080 high ([`escala`]).
const MARGEM: f32 = 96.0;
const PE: f32 = 54.0;
const LARGURA: f32 = 340.0;
const MAIOR: f32 = 400.0;
const ENTRE: f32 = 20.0;
/// With room for the shade to go to nothing slowly: no edge to be seen.
const REGIAO: (f32, f32) = (700.0, 304.0);
/// The widest the second line is (alone in its row).
const ABAIXO_MAIOR: f32 = 500.0;

/// How long the block takes to come, what "ready" stays and how long it takes
/// to go; a preparation that stopped stays longer, to be read.
pub(super) const ENTRA: Duration = Duration::from_millis(300);
pub(super) const PRONTO: Duration = Duration::from_millis(600);
pub(super) const PAROU: Duration = Duration::from_secs(4);
pub(super) const SAI: Duration = Duration::from_millis(300);
/// Without a count the line's light goes across it in this long.
const VOLTA: Duration = Duration::from_millis(2400);
const LUZ: f32 = 0.22;
/// No time left is said before this long.
const SEM_TEMPO: Duration = Duration::from_secs(10);

/// One unit of the design in the picture's pixels: readable at 720 lines, the
/// same share of the picture above.
pub(super) fn escala(width: i32, height: i32) -> f32 {
    (height as f32 / 1080.0).min(width as f32 / 1600.0).max(0.78)
}

// ---------------------------------------------------------------------------
// The percentage.

/// What the title's render phases create on a first opening, as measured
/// (13/12): counted in the total until they are known, so that the line does
/// not reach its end and begin again.
pub(super) const DAS_FASES: u64 = 22_850;

/// Of what the phases are to create, what is not in the count yet: `of` is the
/// count now, `from` what it was when the phases began (none: not yet).
pub(super) fn por_vir(parts: u8, counted: bool, of: u64, from: Option<u64>) -> u64 {
    if parts < 2 || counted {
        return 0;
    }
    from.map_or(DAS_FASES, |from| DAS_FASES.saturating_sub(of.saturating_sub(from)))
}

/// The count of the whole opening, in thousandths that never go back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Conta {
    /// Made in a part that ended before this one, in the same opening.
    antes: u64,
    /// The most shown so far.
    maior: u16,
    /// The last count looked at, of the whole opening: made, of, and whether
    /// that total is the true one (nothing foreseen in it).
    ultima: (u64, u64, bool),
}

impl Conta {
    pub(super) const fn nova() -> Conta {
        Conta { antes: 0, maior: 0, ultima: (0, 0, false) }
    }

    /// Whether anything was counted in this opening.
    pub(super) fn tocada(&self) -> bool {
        self.antes > 0 || self.maior > 0
    }

    /// The next part goes on from what this one `made`.
    pub(super) fn segue(&mut self, made: u64) {
        self.antes += made;
    }

    /// The share made, in thousandths: `made` of `of`, and `ahead` still to be
    /// counted. Never less than the last said, never whole (that is "ready").
    pub(super) fn parte(&mut self, made: u64, of: u64, ahead: u64) -> u16 {
        let (made, of) = (self.antes + made, self.antes + of + ahead);
        self.ultima = (made, of, ahead == 0);
        let now = if of == 0 { 0 } else { (u128::from(made) * 1000 / u128::from(of)) as u16 };
        self.maior = self.maior.max(now.min(999));
        self.maior
    }

    /// The whole opening's count last looked at: made and of.
    pub(super) fn feitos(&self) -> (u64, u64) {
        (self.ultima.0, self.ultima.1)
    }

    /// "N of M", only when M is the true total (nothing foreseen in it).
    pub(super) fn de(&self) -> Option<(u64, u64)> {
        let (made, of, exact) = self.ultima;
        (exact && of > 0).then_some((made.min(of), of))
    }
}

// ---------------------------------------------------------------------------
// The time left (FAVELA 20/12, second take).
//
// The first opening the owner watched (`carga-fria-5`, 20/12): the first
// part's ~60,000 pipelines and then the render phases' 82,665 (22,850
// foreseen) at about 6 a second for three and a half minutes, then hundreds
// to over a thousand a second: any rate taken in the first minutes gives
// hours ("550 min", then "205 min" at 33 %), and an estimate that follows
// each new rate jumps. Here: the rate of the whole opening's count, a moving
// mean over half a minute; no minutes before 20 s of it, nor while the end it
// foresees (now + left / rate) still wanders in the last 30 s; what is shown
// goes down with the clock and slides to lower estimates, goes up only slowly
// and only after 10 s of a clearly longer one; and it is said coarsely
// ("less than 1 min", 1..10, then fives, tens, "more than an hour"), never up
// by a step it is not clearly past.

/// The moving mean's time constant, and the samples' least spacing.
const TAXA_TAU: f64 = 30.0;
const PASSO: f64 = 0.5;
/// A pause longer than this (the block not drawn: the menus between the two
/// parts) is not a time in which nothing was made.
const PAUSA: f64 = 3.0;
/// No minutes before this much sampling, this share made since it began,
/// nor while the foreseen ends of the last [`JANELA`] s differ by more than
/// [`ESPALHA`] of what is left.
const AMOSTRA_MIN: f64 = 20.0;
const FEITO_MIN: f64 = 0.01;
const JANELA: f64 = 30.0;
const ESPALHA: f64 = 0.25;
/// Down: towards a lower estimate in this time constant (and with the clock);
/// slower towards one not to be trusted yet (a rate that just leapt).
const DESCE_TAU: f64 = 8.0;
const DESCE_TAU_INCERTO: f64 = 25.0;
/// The first minutes said wait while what is shown is over twice the estimate
/// (still sliding down to it), so as not to count down from an hour in a minute.
const PRIMEIRO: f64 = 2.0;
/// Up: only after this long clearly over (by [`SOBE_MARGEM`] and 30 s), in this time constant.
const SOBE_APOS: f64 = 10.0;
const SOBE_MARGEM: f64 = 1.15;
const SOBE_TAU: f64 = 20.0;
/// What is said goes up a step only past it by this much.
const ROTULO_MARGEM: f64 = 1.10;

/// The time left as said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Rotulo {
    Menos,
    Minutos(u64),
    MaisDeHora,
}

/// The step `seconds` fall in: under a minute; whole minutes up to 10,
/// fives up to 30, tens up to 60 (all rounded up); over an hour.
pub(super) fn rotulo(seconds: f64) -> Rotulo {
    if seconds < 60.0 {
        return Rotulo::Menos;
    }
    let m = (seconds / 60.0).ceil() as u64;
    match m {
        0..=10 => Rotulo::Minutos(m),
        11..=30 => Rotulo::Minutos(m.div_ceil(5) * 5),
        31..=60 => Rotulo::Minutos(m.div_ceil(10) * 10),
        _ => Rotulo::MaisDeHora,
    }
}

/// The estimate of the time left, from the whole opening's count.
#[derive(Debug, Clone)]
pub(super) struct Tempo {
    /// The last sample: when (s) and how many made.
    ultimo: Option<(f64, u64)>,
    /// Made per second (moving mean), and seconds sampled.
    taxa: f64,
    amostrado: f64,
    /// Made when the sampling began.
    desde: Option<u64>,
    /// The ends foreseen (when, end), the last [`JANELA`] s.
    fins: std::collections::VecDeque<(f64, f64)>,
    /// What is shown, in seconds, and since when the estimate is clearly over it.
    mostrado: Option<f64>,
    acima: Option<f64>,
    dito: Option<Rotulo>,
}

impl Tempo {
    pub(super) const fn novo() -> Tempo {
        Tempo {
            ultimo: None,
            taxa: 0.0,
            amostrado: 0.0,
            desde: None,
            fins: std::collections::VecDeque::new(),
            mostrado: None,
            acima: None,
            dito: None,
        }
    }

    /// At `t` (any clock that goes on), `made` of `of` in the whole opening:
    /// what is said of the time left (none: nothing yet).
    pub(super) fn olha(&mut self, t: Duration, made: u64, of: u64) -> Option<Rotulo> {
        let t = t.as_secs_f64();
        let Some((t0, m0)) = self.ultimo else {
            self.ultimo = Some((t, made));
            return self.dito;
        };
        let dt = t - t0;
        if dt < PASSO {
            return self.dito;
        }
        self.ultimo = Some((t, made));
        if dt > PAUSA || made < m0 {
            return self.dito;
        }
        // The rate: a plain mean until a time constant went by, then a moving one.
        let agora = (made - m0) as f64 / dt;
        self.taxa = if self.amostrado < TAXA_TAU {
            (self.taxa * self.amostrado + agora * dt) / (self.amostrado + dt)
        } else {
            self.taxa + (1.0 - (-dt / TAXA_TAU).exp()) * (agora - self.taxa)
        };
        self.amostrado += dt;
        let desde = *self.desde.get_or_insert(m0);
        let falta = of.saturating_sub(made) as f64;
        let bruto = if falta == 0.0 { 0.0 } else if self.taxa > 0.0 { falta / self.taxa } else { f64::INFINITY };
        self.fins.push_back((t, t + bruto));
        while self.fins.front().is_some_and(|&(w, _)| t - w > JANELA) {
            self.fins.pop_front();
        }
        let espalha = {
            let (lo, hi) = self.fins.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &(_, f)| (lo.min(f), hi.max(f)));
            hi - lo
        };
        let feito = if of == 0 { 0.0 } else { made.saturating_sub(desde) as f64 / of as f64 };
        let confia = bruto.is_finite()
            && self.amostrado >= AMOSTRA_MIN
            && feito >= FEITO_MIN
            && self.fins.front().is_some_and(|&(w, _)| t - w >= JANELA * 0.5)
            && espalha <= ESPALHA * bruto.max(30.0);
        self.mostrado = match self.mostrado {
            None => confia.then_some(bruto),
            Some(antes) => {
                let d = (antes - dt).max(0.0);
                if bruto <= d {
                    self.acima = None;
                    let tau = if confia { DESCE_TAU } else { DESCE_TAU_INCERTO };
                    Some(d + (bruto - d) * (1.0 - (-dt / tau).exp()))
                } else if !confia {
                    // Longer, but not to be trusted yet: held, not counted down.
                    self.acima = None;
                    Some(antes)
                } else if bruto > d * SOBE_MARGEM + 30.0 {
                    let desde = *self.acima.get_or_insert(t);
                    Some(if t - desde >= SOBE_APOS { d + (bruto - d) * (1.0 - (-dt / SOBE_TAU).exp()) } else { d })
                } else {
                    self.acima = None;
                    Some(d)
                }
            }
        };
        let primeiro = matches!(self.dito, None | Some(Rotulo::MaisDeHora));
        self.dito = match self.mostrado {
            None => None,
            Some(s) if primeiro && s > PRIMEIRO * bruto => self.dito,
            Some(s) => {
                let novo = rotulo(s);
                match self.dito {
                    // Up a step only when clearly past it.
                    Some(antes) if novo > antes && rotulo(s / ROTULO_MARGEM) <= antes => Some(antes),
                    _ => Some(novo),
                }
            }
        };
        self.dito
    }
}

// ---------------------------------------------------------------------------
// What it says.

/// How the preparation ended, for the block's last words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fim {
    /// Everything is made.
    Pronto = 0,
    /// The first part is made and the second comes after the start is
    /// pressed: the block goes as it is, "ready" would not be true.
    Segue = 1,
    /// It was let go with something left.
    Parou = 2,
}

/// The thin line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Barra {
    /// Thousandths of it, full.
    Parte(u16),
    /// No count yet: a light at this many thousandths of its way.
    Luz(u16),
    /// No count yet, with reduced motion: the empty line.
    Parada,
}

/// What the block says at a moment; drawn again only when it changes.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Diz {
    pub(super) rotulo: String,
    /// The percentage (empty: none).
    pub(super) direita: String,
    pub(super) barra: Barra,
    pub(super) abaixo: String,
}

/// What [`diz`] looks at.
#[derive(Debug, Clone, Copy)]
pub(super) struct Agora {
    pub(super) fim: Option<Fim>,
    /// Whether the title builds its render phases (its world), or not yet.
    pub(super) mundo: bool,
    /// Thousandths made; none while there is no total to trust.
    pub(super) parte: Option<u16>,
    /// The time left ([`Tempo`]); none: not said (yet).
    pub(super) tempo: Option<Rotulo>,
    /// "N of M", when M is the true total ([`Conta::de`]).
    pub(super) de: Option<(u64, u64)>,
    /// How long the block has been there.
    pub(super) ha: Duration,
    /// A text (an i18n key) in the second line's place: the key held, then a
    /// notice, then why this opening takes longer.
    pub(super) esc: Option<&'static str>,
    pub(super) aviso: Option<&'static str>,
    pub(super) razao: Option<&'static str>,
    pub(super) calmo: bool,
}

pub(super) fn diz(a: Agora) -> Diz {
    use larp_core::i18n::{format, text};
    let parte = a.parte.unwrap_or(0);
    match a.fim {
        Some(Fim::Pronto) => {
            return Diz { rotulo: text("splash.linha.pronto").into(), direita: String::new(), barra: Barra::Parte(1000), abaixo: String::new() };
        }
        Some(Fim::Parou) => {
            return Diz {
                rotulo: text("splash.linha.parou").into(),
                direita: String::new(),
                barra: Barra::Parte(parte),
                abaixo: text("splash.linha.parou_abre").into(),
            };
        }
        Some(Fim::Segue) | None => {}
    }
    let quase = parte >= 970;
    let rotulo = text(match (quase, a.mundo) {
        (true, _) => "splash.linha.quase",
        (false, true) => "splash.linha.mundo",
        (false, false) => "splash.linha.jogo",
    });
    let barra = match a.parte {
        Some(p) => Barra::Parte(p),
        None if a.calmo => Barra::Parada,
        None => {
            let t = (a.ha.as_secs_f32() / VOLTA.as_secs_f32()).fract();
            // (In the steps it is painted in: about 20 a second.)
            Barra::Luz(((t * 48.0) as u16 * 1000) / 48)
        }
    };
    let tempo = || {
        let quanto = (a.ha >= SEM_TEMPO).then_some(a.tempo).flatten().map(|r| match r {
            Rotulo::Menos => text("splash.linha.menos").to_owned(),
            Rotulo::Minutos(m) => format("splash.linha.minutos", &[&m]),
            // Over an hour on a first opening is not to be believed (its
            // costliest pipelines come first): nothing, the count says it.
            Rotulo::MaisDeHora => String::new(),
        }).filter(|q| !q.is_empty());
        let de = a.de.map(|(n, m)| {
            let sep = text("splash.linha.milhar");
            format("splash.linha.de", &[&milhares(n, sep), &milhares(m, sep)])
        });
        match (de, quanto) {
            (Some(de), Some(quanto)) => Some(format!("{de} · {quanto}")),
            (de, quanto) => de.or(quanto),
        }
    };
    let abaixo = match (a.esc, a.aviso) {
        (Some(key), _) | (None, Some(key)) => text(key).to_owned(),
        (None, None) => match (a.parte, a.razao) {
            (None, _) => text("splash.linha.verificando").to_owned(),
            (Some(_), Some(key)) if a.ha < SEM_TEMPO => text(key).to_owned(),
            _ => tempo().unwrap_or_default(),
        },
    };
    Diz { rotulo: rotulo.to_owned(), direita: a.parte.map_or_else(String::new, |p| format!("{}%", p / 10)), barra, abaixo }
}

/// `n` with `sep` between its thousands.
pub(super) fn milhares(n: u64, sep: &str) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 * sep.len());
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push_str(sep);
        }
        out.push(c);
    }
    out
}

// ---------------------------------------------------------------------------
// Where it is, and its drawing.

/// The block's rectangle (left, top, right, bottom) in a picture of `width`
/// by `height`: its lower left corner, the shade with it.
pub(super) fn regiao(width: i32, height: i32) -> [i32; 4] {
    let u = escala(width, height);
    let (w, h) = ((REGIAO.0 * u).ceil() as i32, (REGIAO.1 * u).ceil() as i32);
    [0, (height - h).max(0), w.min(width), height.max(0)]
}

/// Letters by GDI, read as how much each covers: a memory device of our own.
pub(super) struct Letras {
    tela: super::screen::Memoria,
    face: String,
}

impl Letras {
    pub(super) fn new(width: i32, height: i32, face: &str) -> Option<Letras> {
        Some(Letras { tela: super::screen::Memoria::new(width, height)?, face: face_de(larp_core::i18n::language(), face).to_owned() })
    }

    pub(super) fn limpa(&mut self) {
        self.tela.pixels().fill(0);
    }

    /// How wide `s` is at `size` pixels and `weight`.
    pub(super) fn largura(&mut self, s: &str, size: f32, weight: i32) -> i32 {
        self.tela.escreve(s, size, weight, &self.face, None)
    }

    /// Writes `s`, its row of `row` pixels beginning at (`x`, `y`); its width.
    pub(super) fn escreve(&mut self, s: &str, size: f32, weight: i32, (x, y): (i32, i32), row: i32) -> i32 {
        self.tela.escreve(s, size, weight, &self.face, Some((x, y, row)))
    }

    /// Digits each in a place as wide as the widest (a percentage that does
    /// not tremble), ending at `right`; with `draw` off, only measured.
    fn numero(&mut self, s: &str, size: f32, weight: i32, right: i32, y: i32, row: i32, draw: bool) -> i32 {
        let cell = ('0'..='9').map(|c| self.largura(c.encode_utf8(&mut [0; 4]), size, weight)).max().unwrap_or(0);
        let widths: Vec<(String, i32, i32)> = s
            .chars()
            .map(|c| {
                let one = c.to_string();
                let w = self.largura(&one, size, weight);
                let place = if c.is_ascii_digit() { cell } else { w };
                (one, w, place)
            })
            .collect();
        let total: i32 = widths.iter().map(|w| w.2).sum();
        if draw {
            let mut x = right - total;
            for (one, w, place) in &widths {
                self.escreve(one, size, weight, (x + (place - w) / 2, y), row);
                x += place;
            }
        }
        total
    }

    /// How much of the pixel (`i`, counted along the rows) is covered.
    pub(super) fn cobre(&mut self) -> &[u32] {
        self.tela.pixels()
    }
}

/// The face for `language`: the menu's has no Chinese.
fn face_de<'a>(language: &str, face: &'a str) -> &'a str {
    match language {
        "zh-CN" => "Microsoft YaHei",
        "zh-TW" => "Microsoft JhengHei",
        _ => face,
    }
}

/// `t` eased at both ends.
fn suave(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Colour `c` covering `a` of a pixel over what is there (both with their
/// alpha multiplied in), 0 to 1.
pub(super) fn sobre(under: [f32; 4], c: [u8; 3], a: f32) -> [f32; 4] {
    let keep = 1.0 - a;
    [f32::from(c[0]) / 255.0 * a + under[0] * keep, f32::from(c[1]) / 255.0 * a + under[1] * keep, f32::from(c[2]) / 255.0 * a + under[2] * keep, a + under[3] * keep]
}

pub(super) fn bytes(p: [f32; 4]) -> [u8; 4] {
    let a = (p[3].clamp(0.0, 1.0) * 255.0).round() as u8;
    // (Never a colour above its alpha: what the blending takes.)
    let c = |k: usize| ((p[k].clamp(0.0, 1.0) * 255.0).round() as u8).min(a);
    [c(0), c(1), c(2), a]
}

/// The shade's alpha `far` units from the block.
fn sombra(far: f32) -> f32 {
    SOMBRA * (1.0 - suave((far - JUNTO) / ALCANCE)).powf(1.6)
}

/// The block's painter for one size of picture.
pub(super) struct Pintor {
    of: (i32, i32),
    letras: Letras,
}

impl Pintor {
    pub(super) fn new(width: i32, height: i32, face: &str) -> Option<Pintor> {
        let [l, t, r, b] = regiao(width, height);
        Some(Pintor { of: (width, height), letras: Letras::new(r - l, b - t, face)? })
    }

    /// The block as it says `d`: RGBA with the alpha multiplied in, the
    /// rows of [`regiao`] top to bottom.
    pub(super) fn pinta(&mut self, d: &Diz) -> Vec<u8> {
        let u = escala(self.of.0, self.of.1);
        let [l, t, r, b] = regiao(self.of.0, self.of.1);
        let (w, h) = (r - l, b - t);
        let px = |v: f32| (v * u).round() as i32;
        // (Nearer the edge where the picture is narrow: the small window.)
        let left = px(MARGEM).min((self.of.0 - px(LARGURA)) / 2).max(8);
        let room = (self.of.0 - 2 * left).max(1);
        let (mut size, weight) = (17.0 * u, 600);
        let number = if d.direita.is_empty() { 0 } else { self.letras.numero(&d.direita, size, weight, 0, 0, 0, false) };
        let need = |label: i32| label + if number > 0 { number + px(ENTRE) } else { 0 };
        let mut label = self.letras.largura(&d.rotulo, size, weight);
        let wide = need(label).clamp(px(LARGURA), px(MAIOR)).min(room);
        // Still too long: the label smaller, never cut.
        for _ in 0..12 {
            if need(label) <= wide {
                break;
            }
            size *= 0.95;
            label = self.letras.largura(&d.rotulo, size, weight);
        }
        // From the foot up: 54, the second line 20, 8, the thin line 2, 9, the first 24.
        let thin = px(2.0).max(2);
        let second = h - px(PE) - px(20.0);
        let bar = second - px(8.0) - thin;
        let first = bar - px(9.0) - px(24.0);
        self.letras.limpa();
        self.letras.escreve(&d.rotulo, size, weight, (left, first), px(24.0));
        if number > 0 {
            self.letras.numero(&d.direita, 17.0 * u, weight, left + wide, first, px(24.0), true);
        }
        let first_end = bar - px(4.0);
        if !d.abaixo.is_empty() {
            let mut size = 14.0 * u;
            let most = px(ABAIXO_MAIOR).min(self.of.0 - left - 8);
            for _ in 0..12 {
                if self.letras.largura(&d.abaixo, size, 500) <= most {
                    break;
                }
                size *= 0.95;
            }
            self.letras.escreve(&d.abaixo, size, 500, (left, second), px(20.0));
        }
        let below = if d.abaixo.is_empty() { 0 } else { self.letras.largura(&d.abaixo, 14.0 * u, 500) };
        let right = left + wide.max(below);
        let cover = self.letras.cobre();
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let dy = (first - y).max(y + 1 - second - px(20.0)).max(0) as f32;
            for x in 0..w {
                let dx = (left - x).max(x + 1 - right).max(0) as f32;
                let mut p = [0.0, 0.0, 0.0, sombra(dx.hypot(dy) / u)];
                if y >= bar && y < bar + thin && x >= left && x < left + wide {
                    let at = (x - left) as f32 + 0.5;
                    let of = wide as f32;
                    let full = match d.barra {
                        Barra::Parte(n) => (f32::from(n) / 1000.0 * of - at + 0.5).clamp(0.0, 1.0),
                        Barra::Luz(n) => {
                            // From before its beginning to past its end.
                            let middle = (f32::from(n) / 1000.0 * (1.0 + LUZ) - LUZ * 0.5) * of;
                            (1.0 - (at - middle).abs() / (LUZ * 0.5 * of)).clamp(0.0, 1.0)
                        }
                        Barra::Parada => 0.0,
                    };
                    p = sobre(p, BRANCO, TRILHO + (1.0 - TRILHO) * full);
                }
                let c = (cover[(y * w + x) as usize] >> 8 & 0xff) as f32 / 255.0;
                if c > 0.0 {
                    p = sobre(p, BRANCO, c * if y < first_end { 1.0 } else { SEGUNDA });
                }
                out.extend_from_slice(&bytes(p));
            }
        }
        out
    }
}

/// `rgba` (the alpha multiplied in, rows of `w`) over `px` (blue green red,
/// rows of `width`) at (`x0`, `y0`): the black window's way.
pub(super) fn por_cima(px: &mut [u32], width: i32, (x0, y0): (i32, i32), w: i32, rgba: &[u8]) {
    for (y, row) in rgba.chunks_exact((w.max(1) * 4) as usize).enumerate() {
        for (x, p) in row.chunks_exact(4).enumerate() {
            let at = ((y0 + y as i32) * width + x0 + x as i32) as usize;
            let Some(under) = px.get_mut(at) else { return };
            let keep = 255 - u32::from(p[3]);
            let mix = |shift: u32, c: u8| ((*under >> shift & 0xff) * keep / 255 + u32::from(c)).min(255) << shift;
            *under = mix(16, p[0]) | mix(8, p[1]) | mix(0, p[2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agora() -> Agora {
        Agora { fim: None, mundo: false, parte: Some(620), tempo: Some(Rotulo::Minutos(3)), de: None, ha: Duration::from_secs(40), esc: None, aviso: None, razao: None, calmo: false }
    }

    #[test]
    fn a_porcentagem_nunca_volta_nem_chega_ao_fim_sozinha() {
        let mut c = Conta::nova();
        // A first opening: what the phases are to create is in the total from the start.
        assert_eq!(c.parte(0, 100, por_vir(2, false, 100, None)), 0);
        let end1 = c.parte(60_621, 60_621, por_vir(2, false, 60_621, None));
        assert_eq!(end1, 726, "the first part's end is not the opening's");
        // The phases begin with the first part still pending: the total does not jump.
        let mut last = end1;
        for (made, of) in [(60_700, 60_900), (61_000, 75_000), (61_500, 83_471), (70_000, 83_471), (83_470, 83_471)] {
            let now = c.parte(made, of, por_vir(2, false, of, Some(60_621)));
            assert!(now >= last, "{now} after {last}");
            last = now;
        }
        assert_eq!(c.parte(83_471, 83_471, 0), 999, "whole is said as ready, not as 100%");
        // More than was foreseen: held, never back.
        assert_eq!(c.parte(83_471, 120_000, 0), 999);
        // A second part after the first ended goes on from it.
        let mut c = Conta::nova();
        c.parte(60_621, 60_621, por_vir(2, false, 60_621, None));
        c.segue(60_621);
        assert_eq!(c.parte(0, 0, por_vir(2, false, 0, Some(0))), 726);
        assert_eq!(c.parte(11_425, 22_850, por_vir(2, true, 22_850, Some(0))), 863);
        // One part: nothing is foreseen.
        assert_eq!(por_vir(1, false, 5, None), 0);
        assert_eq!(Conta::nova().parte(1, 2, 0), 500);
        assert_eq!(Conta::nova().parte(0, 0, 0), 0);
    }

    #[test]
    fn o_tempo_e_dito_em_degraus() {
        assert_eq!(rotulo(0.0), Rotulo::Menos);
        assert_eq!(rotulo(59.0), Rotulo::Menos);
        assert_eq!(rotulo(61.0), Rotulo::Minutos(2));
        assert_eq!(rotulo(170.0), Rotulo::Minutos(3));
        assert_eq!(rotulo(600.0), Rotulo::Minutos(10));
        assert_eq!(rotulo(11.0 * 60.0), Rotulo::Minutos(15));
        assert_eq!(rotulo(26.0 * 60.0), Rotulo::Minutos(30));
        assert_eq!(rotulo(41.0 * 60.0), Rotulo::Minutos(50));
        assert_eq!(rotulo(61.0 * 60.0), Rotulo::MaisDeHora);
        assert_eq!(rotulo(550.0 * 60.0), Rotulo::MaisDeHora, "never \"550 min\"");
        assert_eq!(milhares(0, "."), "0");
        assert_eq!(milhares(999, "."), "999");
        assert_eq!(milhares(82_665, "."), "82.665");
        assert_eq!(milhares(1_234_567, ","), "1,234,567");
    }

    /// The count of the first opening the owner watched (`carga-fria-5`,
    /// 20/12), second by second: the whole opening's made and of.
    fn carga_fria_5(t: u64) -> (u64, u64) {
        // An uneven trickle: some seconds nothing, some a burst (mean ~6/s).
        let irregular = |from: u64, to: u64| -> u64 { (from..to).map(|s| [0u64, 0, 14, 3, 0, 21, 2, 8, 0, 12][(s % 10) as usize]).sum() };
        let made = match t {
            0..=270 => irregular(0, t),
            271..=300 => irregular(0, 270) + (t - 270) * 1_700,
            _ => irregular(0, 270) + 30 * 1_700 + (t - 300) * 150,
        };
        let of = match t {
            // The first part being listed, then the render phases foreseen (22,850)...
            0..=14 => (t * 4_000).max(made + 1) + 22_850,
            15..=50 => 60_000 + 22_850,
            // ...and counted: 82,665 of them, more than foreseen.
            _ => 60_000 + 82_665,
        };
        (made.min(of), of)
    }

    #[test]
    fn o_tempo_da_carga_fria_do_dono_nao_pula() {
        let total = carga_fria_5(10_000).1;
        let fim = (0..2_000).find(|&t| carga_fria_5(t).0 >= total).unwrap();
        let mut tempo = Tempo::novo();
        let mut ditos: Vec<(u64, Option<Rotulo>)> = Vec::new();
        // Four looks a second, as the block is drawn.
        for q in 0..fim * 4 {
            let t = q / 4;
            let (made, of) = carga_fria_5(t);
            let dito = tempo.olha(Duration::from_millis(q * 250), made, of);
            if q % 4 == 0 {
                ditos.push((t, dito));
            }
        }
        let mut ultimo = None;
        for &(t, d) in &ditos {
            if d != ultimo {
                eprintln!("t={t:>3}s feitos={:>6}/{} real={:>4}s dito={d:?}", carga_fria_5(t).0, carga_fria_5(t).1, fim - t);
                ultimo = d;
            }
        }
        // Nothing in the first 20 s; never a count of minutes over an hour.
        assert!(ditos.iter().take(20).all(|(_, d)| d.is_none()), "{ditos:?}");
        assert!(ditos.iter().all(|(_, d)| !matches!(d, Some(Rotulo::Minutos(m)) if *m > 60)));
        // While shown it never goes up (the rate going from 6 to 1,700 a
        // second is a fall, not a jump up), and changes little.
        for w in ditos.windows(2) {
            if let ((_, Some(a)), (t, Some(b))) = (w[0], w[1]) {
                assert!(b <= a, "up at {t}s: {a:?} -> {b:?}");
            }
        }
        let mudancas = ditos.windows(2).filter(|w| w[0].1 != w[1].1).count();
        assert!(mudancas <= 14, "{mudancas} changes: {ditos:?}");
        // The first minutes said are not an hour's countdown: from half to
        // three quarters over the truth (the steps round up), and so to the end.
        let primeiro = ditos.iter().position(|(_, d)| matches!(d, Some(Rotulo::Minutos(_) | Rotulo::Menos))).expect("minutes said");
        for &(t, d) in &ditos[primeiro..] {
            let real = (fim - t) as f64;
            let said = match d.expect("said to the end") {
                Rotulo::Menos => 30.0,
                Rotulo::Minutos(m) => m as f64 * 60.0,
                Rotulo::MaisDeHora => 3_600.0,
            };
            assert!(said <= real * 1.75 + 60.0 && said >= real * 0.5 - 60.0, "t={t}s said {said} real {real}");
        }
    }

    #[test]
    fn o_tempo_nao_conta_a_pausa_entre_as_partes_e_sobe_devagar() {
        let s = Duration::from_secs;
        let mut tempo = Tempo::novo();
        // 100 a second, 60,000 to make: ten minutes.
        for t in 0..60 {
            tempo.olha(s(t), t * 100, 60_000);
        }
        let antes = tempo.olha(s(60), 6_000, 60_000).expect("said after a minute of a steady rate");
        assert_eq!(antes, Rotulo::Minutos(9), "540 s left");
        // Two minutes of menus (the block not drawn): not a stop.
        let depois = tempo.olha(s(180), 6_000, 60_000);
        assert_eq!(depois, Some(antes));
        for t in 181..190 {
            assert_eq!(tempo.olha(s(t), 6_000 + (t - 180) * 100, 60_000), Some(antes));
        }
        // Then the total doubles: what is said does not jump up.
        let mut ultimo = antes;
        for t in 190..400 {
            let d = tempo.olha(s(t), 6_900 + (t - 190) * 100, 120_000).unwrap();
            let degraus = |r: Rotulo| match r {
                Rotulo::Menos => 0,
                // The steps: 1..10, 15, 20, 25, 30, 40, 50, 60.
                Rotulo::Minutos(m) if m <= 10 => m,
                Rotulo::Minutos(m) if m <= 30 => 10 + (m - 10) / 5,
                Rotulo::Minutos(m) => 14 + (m - 30) / 10,
                Rotulo::MaisDeHora => 18,
            };
            assert!(degraus(d) <= degraus(ultimo) + 1, "t={t}: {ultimo:?} -> {d:?}");
            ultimo = d;
        }
        assert!(ultimo >= Rotulo::Minutos(15), "it does follow a longer truth: {ultimo:?}");
    }

    #[test]
    fn cada_estado_diz_o_seu() {
        let _idioma = super::super::idioma_de_teste();
        larp_core::i18n::set_language(Some("pt-BR"));
        let d = diz(agora());
        assert_eq!((d.direita.as_str(), d.barra), ("62%", Barra::Parte(620)));
        assert_eq!(d.abaixo, "cerca de 3 min");
        // "N of M" once the total is the true one, with the time beside it;
        // over an hour, the count alone.
        let de = diz(Agora { de: Some((51_234, 82_665)), ..agora() });
        assert_eq!(de.abaixo, "51.234 de 82.665 · cerca de 3 min");
        let hora = diz(Agora { de: Some((1_428, 142_665)), tempo: Some(Rotulo::MaisDeHora), ..agora() });
        assert_eq!(hora.abaixo, "1.428 de 142.665");
        assert_eq!(diz(Agora { tempo: Some(Rotulo::MaisDeHora), ..agora() }).abaixo, "");
        assert_eq!(diz(Agora { tempo: Some(Rotulo::Menos), ..agora() }).abaixo, "menos de 1 min");
        // No time left in the first seconds; why it takes long is said there.
        let cedo = diz(Agora { ha: Duration::from_secs(3), ..agora() });
        assert_eq!(cedo.abaixo, "");
        let retoma = diz(Agora { ha: Duration::from_secs(3), razao: Some("splash.reason_resume"), ..agora() });
        assert!(!retoma.abaixo.is_empty());
        assert_ne!(diz(Agora { razao: Some("splash.reason_resume"), ..agora() }).abaixo, retoma.abaixo);
        // No count: no percentage, a light that goes across (none with reduced motion).
        let sem = diz(Agora { parte: None, ..agora() });
        assert_eq!(sem.direita, "");
        assert!(matches!(sem.barra, Barra::Luz(_)));
        assert_eq!(diz(Agora { parte: None, calmo: true, ..agora() }).barra, Barra::Parada);
        // The world's part has another label; near the end, another.
        let rotulos: std::collections::BTreeSet<String> = [agora(), Agora { mundo: true, ..agora() }, Agora { parte: Some(985), ..agora() }, Agora { fim: Some(Fim::Pronto), ..agora() }, Agora { fim: Some(Fim::Parou), ..agora() }]
            .into_iter()
            .map(|a| diz(a).rotulo)
            .collect();
        assert_eq!(rotulos.len(), 5);
        // The end of the first part alone never says it is ready.
        assert_eq!(diz(Agora { fim: Some(Fim::Segue), ..agora() }), d);
        // The key held is above a notice, a notice above the time.
        let esc = diz(Agora { esc: Some("splash.esc_hold_card"), aviso: Some("splash.slow_memory"), ..agora() });
        let aviso = diz(Agora { aviso: Some("splash.slow_memory"), ..agora() });
        assert!(esc.abaixo != aviso.abaixo && aviso.abaixo != d.abaixo);
        // Nothing of ours by name, no key, unless it is held.
        for d in [&d, &cedo, &sem, &aviso] {
            for word in ["FAVELA", "F10", "Esc"] {
                assert!(!format!("{d:?}").contains(word), "{word}: {d:?}");
            }
        }
    }

    #[test]
    fn os_textos_existem_em_todos_os_idiomas() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../locales");
        for l in ["pt-BR", "en", "de", "fr", "pl", "tr", "zh-CN", "zh-TW"] {
            let json = std::fs::read_to_string(format!("{dir}/{l}.json")).unwrap();
            for key in ["jogo", "mundo", "quase", "pronto", "parou", "parou_abre", "verificando", "minutos", "menos", "de", "milhar"] {
                assert!(json.contains(&format!("\"splash.linha.{key}\":")), "{l}: {key}");
            }
        }
    }

    #[test]
    fn o_bloco_fica_no_canto_e_e_pequeno() {
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1600), (3440, 1440), (3840, 2160), (5120, 1440), (480, 480)] {
            let [l, t, r, b] = regiao(w, h);
            assert!(l == 0 && b == h && r <= w && t >= 0, "{w}x{h}");
            if w > 480 {
                assert!(((r - l) * (b - t)) as f32 <= (w * h) as f32 * 0.16, "{w}x{h}");
            }
        }
        assert_eq!((escala(1280, 720), escala(1920, 1080), escala(3840, 2160)), (0.78, 1.0, 2.0));
    }

    /// The contrast (WCAG) of two display colours.
    fn contraste(a: [f32; 3], b: [f32; 3]) -> f32 {
        let l = |c: [f32; 3]| {
            let x = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
            0.2126 * x[0] + 0.7152 * x[1] + 0.0722 * x[2] + 0.05
        };
        (l(a) / l(b)).max(l(b) / l(a))
    }

    #[test]
    fn le_se_sobre_branco_puro() {
        let _idioma = super::super::idioma_de_teste();
        larp_core::i18n::set_language(Some("pt-BR"));
        for (w, h) in [(1280, 720), (1920, 1080), (3840, 2160)] {
            let [l, t, r, b] = regiao(w, h);
            let (bw, bh) = ((r - l) as usize, (b - t) as usize);
            let px = Pintor::new(w, h, "Segoe UI").unwrap().pinta(&diz(agora()));
            let at = |x: usize, y: usize| &px[(y * bw + x) * 4..][..4];
            // What is beside each whole letter's pixel, over plain white: the
            // ground's own pixels (no colour of the letters in them).
            let (mut looked, mut sum) = (0, 0.0f64);
            let mut least = f32::MAX;
            for y in 2..bh - 2 {
                for x in 2..bw - 2 {
                    // (Letters whole, not their soft edges, as seen over the white.)
                    let p = at(x, y);
                    if p[0] < 224 {
                        continue;
                    }
                    let letter = [0, 1, 2].map(|k| f32::from(p[k]) / 255.0 + 1.0 - f32::from(p[3]) / 255.0);
                    for (nx, ny) in [(x - 2, y), (x + 2, y), (x, y - 2), (x, y + 2)] {
                        let n = at(nx, ny);
                        if n[0] == 0 {
                            let c = contraste(letter, [1.0 - f32::from(n[3]) / 255.0; 3]);
                            (looked, sum, least) = (looked + 1, sum + f64::from(c), least.min(c));
                        }
                    }
                }
            }
            assert!(looked > 200, "{w}x{h}: {looked}");
            assert!(least >= 4.5, "{w}x{h}: at least {least}, {} on average", sum / f64::from(looked));
        }
    }

    #[test]
    fn o_desenho_tem_alfa_de_verdade_e_cabe() {
        let _idioma = super::super::idioma_de_teste();
        for l in ["pt-BR", "de", "pl", "zh-CN"] {
            larp_core::i18n::set_language(Some(l));
            for (w, h) in [(1280, 720), (1920, 1080), (480, 480)] {
                let [x0, y0, x1, y1] = regiao(w, h);
                let mut p = Pintor::new(w, h, "Segoe UI").expect("a painter");
                let px = p.pinta(&diz(Agora { mundo: true, ..agora() }));
                let (bw, bh) = ((x1 - x0) as usize, (y1 - y0) as usize);
                assert_eq!(px.len(), bw * bh * 4);
                assert!(px.chunks_exact(4).all(|p| p[..3].iter().all(|&c| c <= p[3])), "premultiplied");
                // Clear at its top; letters whole; most of it only a shade.
                assert!(px[..bw * 4].chunks_exact(4).all(|p| p[3] <= 2), "{l} {w}x{h}: no edge at the top");
                if w > 480 {
                    assert!((0..bh).all(|y| px[(y * bw + bw - 1) * 4 + 3] <= 2), "{l} {w}x{h}: no edge at the side");
                }
                let letters = px.chunks_exact(4).filter(|p| p[0] > 200 && p[3] == 255).count();
                assert!(letters > 60, "{l} {w}x{h}: {letters}");
                assert!(letters * 10 < bw * bh);
            }
        }
        larp_core::i18n::set_language(Some("pt-BR"));
    }
}
