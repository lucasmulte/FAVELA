//! A moment the player marks in the log ("it stuttered here", "this flickered"): one line with the time of day, the time since the start and what
//! the counters say, so that a report points at the place of the log to read. The key is F10's own (`mark_key`, F11 unless chosen otherwise; never
//! F12, which is Steam's), and the menu has a row for a pad. From FAVELA's older engine (`larp-gpu/src/overlay/marca.rs`, GPL-3.0-or-later).
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId};
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use crate::panels::f1::base::core::i18n;
use crate::render::{figures, frames};

/// The keys there are for it, as the file has them; the first is the usual one.
pub(crate) const TECLAS: &[&str] = &["f11", "f1", "f2", "f3", "f4", "f5", "off"];

/// A virtual key; 0: none.
static TECLA: AtomicU8 = AtomicU8::new(0x7A);

const CADA: Duration = Duration::from_millis(250);
const GUARDA: Duration = Duration::from_secs(5);

/// When, the game's frames and what the window had shown until then.
type Amostra = (Instant, u64, u64);

struct Marcas {
    primeira: Option<Instant>,
    amostras: VecDeque<Amostra>,
    quantas: u32,
    preparo: Preparo,
}

static MARCAS: Mutex<Marcas> = Mutex::new(Marcas { primeira: None, amostras: VecDeque::new(), quantas: 0, preparo: Preparo { antes: None, medido: None } });

/// Of the thread that ends the game's frames: which it is, the ticks it was on a processor for, and the ticks that went by.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fio {
    qual: u32,
    rodou: u64,
    passou: u64,
}

/// How long that thread has a processor in a frame: what is left of the frame's time once its waits (for the card, for the length of a frame) are out.
/// The older engine's "preparo" was the same of the thread that handed the lists over. Other threads' work beside it is not in it.
struct Preparo {
    antes: Option<(Instant, u64, Fio)>,
    /// Milliseconds a frame over a second, and when that ended.
    medido: Option<(Instant, f32)>,
}

const UM_SEGUNDO: Duration = Duration::from_secs(1);

impl Preparo {
    /// A frame is over: once a second `fio` is asked, and the second that went by counts.
    fn mede(&mut self, agora: Instant, quadros: impl FnOnce() -> u64, fio: impl FnOnce() -> Option<Fio>) {
        if self.antes.is_some_and(|a| agora.duration_since(a.0) < UM_SEGUNDO) {
            return;
        }
        let novo = fio().map(|f| (agora, quadros(), f));
        self.medido = self.antes.zip(novo).and_then(|(a, b)| por_quadro(a, b)).map(|ms| (agora, ms));
        self.antes = novo;
    }

    /// What was measured last, unless the game has stood still since.
    fn agora(&self, agora: Instant) -> Option<f32> {
        self.medido.filter(|m| agora.duration_since(m.0) < 3 * UM_SEGUNDO).map(|m| m.1)
    }
}

/// None where there is nothing to say: another thread ended the later frame, there was a pause, or no frame.
fn por_quadro(a: (Instant, u64, Fio), b: (Instant, u64, Fio)) -> Option<f32> {
    let passou = b.0.duration_since(a.0);
    let (quadros, ticks) = (b.1.checked_sub(a.1)?, b.2.passou.checked_sub(a.2.passou)?);
    if a.2.qual != b.2.qual || quadros == 0 || ticks == 0 || passou > GUARDA {
        return None;
    }
    let parte = (b.2.rodou.saturating_sub(a.2.rodou) as f64 / ticks as f64).min(1.0);
    Some((passou.as_secs_f64() * 1000.0 * parte / quadros as f64) as f32)
}

/// The calling thread's.
fn este_fio() -> Option<Fio> {
    let mut rodou = 0;
    // SAFETY: the calling thread's own handle, and room for the answer; the processor's clock.
    unsafe { (QueryThreadCycleTime(GetCurrentThread(), &mut rodou) != 0).then(|| Fio { qual: GetCurrentThreadId(), rodou, passou: std::arch::x86_64::_rdtsc() }) }
}

/// Milliseconds of the processor a frame takes on the thread that ends it, of the last second; none while that is not known.
pub(crate) fn preparo_ms() -> Option<f32> {
    MARCAS.lock().unwrap_or_else(PoisonError::into_inner).preparo.agora(Instant::now())
}

/// The game's frames over the last second and over all samples, the least of a quarter of a second, and what the window showed in the last second.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Ritmo {
    agora: f32,
    todos: f32,
    pior: f32,
    na_tela: f32,
}

fn ritmo(amostras: &VecDeque<Amostra>) -> Option<Ritmo> {
    let (&ultima, &primeira) = (amostras.back()?, amostras.front()?);
    let por_segundo = |a: Amostra, b: Amostra, de: fn(&Amostra) -> u64| {
        let s = b.0.duration_since(a.0).as_secs_f32();
        if s > 0.0 { de(&b).saturating_sub(de(&a)) as f32 / s } else { 0.0 }
    };
    if ultima.0 <= primeira.0 {
        return None;
    }
    let segundo = *amostras.iter().rev().find(|s| ultima.0.duration_since(s.0) >= Duration::from_millis(950)).unwrap_or(&primeira);
    let pior = amostras.iter().zip(amostras.iter().skip(1)).map(|(&a, &b)| por_segundo(a, b, |s| s.1)).fold(f32::MAX, f32::min);
    Some(Ritmo { agora: por_segundo(segundo, ultima, |s| s.1), todos: por_segundo(primeira, ultima, |s| s.1), pior, na_tela: por_segundo(segundo, ultima, |s| s.2) })
}

fn guarda(m: &mut Marcas, agora: Instant, conta: impl FnOnce() -> (u64, u64)) {
    m.primeira.get_or_insert(agora);
    // (After a pause the old ones say nothing of now.)
    if m.amostras.back().is_some_and(|s| agora.duration_since(s.0) > GUARDA) {
        m.amostras.clear();
    }
    if m.amostras.back().is_none_or(|s| agora.duration_since(s.0) >= CADA) {
        let (quadros, mostrados) = conta();
        m.amostras.push_back((agora, quadros, mostrados));
    }
    while m.amostras.front().is_some_and(|s| agora.duration_since(s.0) > GUARDA) {
        m.amostras.pop_front();
    }
}

fn contados() -> (u64, u64) {
    (frames::now(), figures::counted().frames)
}

/// A frame of the game is over.
pub(crate) fn quadro() {
    // (Somebody marks a moment right now: this sample is not missed.)
    if let Ok(mut m) = MARCAS.try_lock() {
        let agora = Instant::now();
        guarda(&mut m, agora, contados);
        m.preparo.mede(agora, frames::now, este_fio);
    }
}

pub(crate) fn usa_tecla(palavra: &str) {
    let vk = palavra.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=11).contains(n)).map_or(0, |n| 0x6F + n);
    TECLA.store(vk, Relaxed);
}

pub(crate) fn nome_da_tecla() -> Option<String> {
    let vk = TECLA.load(Relaxed);
    (vk != 0).then(|| format!("F{}", vk - 0x6F))
}

pub(crate) fn e_a_tecla(vk: usize) -> bool {
    vk != 0 && vk == usize::from(TECLA.load(Relaxed))
}

/// The key was pressed: the moment is marked. What the player reads of it.
pub(crate) fn apertada() -> [String; 2] {
    let numero = marca(&nome_da_tecla().unwrap_or_default());
    [i18n::lookup("mark.says").unwrap_or("Noted in the log").to_owned(), i18n::format("mark.title", &[&numero])]
}

/// Marks this moment (`de`: what asked for it) and gives its number, from 1 at each start.
pub(crate) fn marca(de: &str) -> u32 {
    let (numero, desde, ritmo, preparo) = {
        let mut m = MARCAS.lock().unwrap_or_else(PoisonError::into_inner);
        m.quantas += 1;
        (m.quantas, m.primeira.map_or(0.0, |p| p.elapsed().as_secs_f32()), ritmo(&m.amostras), m.preparo.agora(Instant::now()))
    };
    let contado = figures::counted();
    let linha = linha(numero, &relogio(), desde, frames::now(), ritmo, crate::render::card_busy(), preparo, figures::memory().map(|m| m[0]), [contado.pipelines, contado.late], de);
    tracing::warn!("{linha}");
    numero
}

/// The line of a mark. What is not known is left out, never a zero.
#[expect(clippy::too_many_arguments, reason = "each is one thing the line says")]
fn linha(numero: u32, relogio: &str, desde: f32, quadro: u64, ritmo: Option<Ritmo>, placa: Option<f32>, preparo: Option<f32>, vram: Option<[u64; 2]>, [pipelines, atrasados]: [u64; 2], de: &str) -> String {
    let gb = |b: u64| b as f64 / (1u64 << 30) as f64;
    let mut dito = format!("MARCA {numero} do jogador: {relogio}, {desde:.1} s de jogo, quadro {quadro}");
    if let Some(r) = ritmo {
        dito += &format!(", fps {:.1} (na tela {:.1}), ultimos 5 s {:.1}, pior quarto de segundo {:.1}", r.agora, r.na_tela, r.todos, r.pior);
    }
    if let Some(p) = placa {
        dito += &format!(", placa {p:.0}%");
    }
    if let Some(p) = preparo {
        dito += &format!(", preparo {p:.1} ms por quadro");
    }
    if let Some([usada, cabe]) = vram {
        dito += &format!(", VRAM {:.1} de {:.1} GB", gb(usada), gb(cabe));
    }
    if pipelines > 0 {
        dito += &format!(", {pipelines} pipelines prontos, {atrasados} desenhos sem o seu");
    }
    dito + &format!(" ({de})")
}

/// The time of day, as the player's clock has it.
fn relogio() -> String {
    // SAFETY: Windows fills a structure of ours.
    let t = unsafe {
        let mut t = std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rates_are_of_the_last_seconds_and_show_a_hitch() {
        let t0 = Instant::now();
        let mut m = Marcas { primeira: None, amostras: VecDeque::new(), quantas: 0, preparo: Preparo { antes: None, medido: None } };
        let (mut quadros, mut mostrados) = (0u64, 0u64);
        // 40 fps, twice that on the screen; a quarter of a second with one frame at 8 s.
        for quarto in 0..48u64 {
            let feitos = if quarto == 32 { 1 } else { 10 };
            quadros += feitos;
            mostrados += 2 * feitos;
            guarda(&mut m, t0 + CADA * quarto as u32, || (quadros, mostrados));
        }
        assert!(m.amostras.len() <= 21, "only the last five seconds: {}", m.amostras.len());
        let r = ritmo(&m.amostras).unwrap();
        assert!((r.agora - 40.0).abs() < 0.5 && (r.na_tela - 80.0).abs() < 1.0, "{r:?}");
        assert!((r.pior - 4.0).abs() < 0.5 && r.todos < 40.0, "{r:?}");
        guarda(&mut m, t0 + Duration::from_secs(60), || (quadros, mostrados));
        assert_eq!(ritmo(&m.amostras), None);
    }

    #[test]
    fn the_line_says_what_is_known_and_nothing_else() {
        let r = Ritmo { agora: 31.96, todos: 30.0, pior: 12.0, na_tela: 63.9 };
        let tudo = linha(2, "2026-12-20 12:00:00.000", 61.24, 1900, Some(r), Some(97.2), Some(8.44), Some([6 << 30, 8 << 30]), [3, 1], "F11");
        for quer in ["MARCA 2 ", "12:00:00", "61.2 s", "quadro 1900", "fps 32.0 (na tela 63.9)", "12.0", "placa 97%", "preparo 8.4 ms por quadro", "VRAM 6.0 de 8.0 GB", "3 pipelines", "(F11)"] {
            assert!(tudo.contains(quer), "{quer} in {tudo}");
        }
        let pouco = linha(1, "x", 0.0, 0, None, None, None, None, [0, 0], "F10");
        assert!(!pouco.contains("fps") && !pouco.contains("VRAM") && !pouco.contains("placa") && !pouco.contains("preparo") && !pouco.contains("pipelines"), "{pouco}");
    }

    #[test]
    fn the_processors_time_of_a_frame_is_without_its_waits() {
        let t0 = Instant::now();
        let mut p = Preparo { antes: None, medido: None };
        let fio = |qual, rodou, passou| move || Some(Fio { qual, rodou, passou });
        p.mede(t0, || 100, fio(7, 1_000, 10_000));
        assert_eq!(p.agora(t0), None, "one look says nothing");
        // Within the second nobody is asked.
        p.mede(t0 + CADA, || panic!(), || panic!());
        // A second with 50 frames, a quarter of it on a processor: 5 ms each.
        let t1 = t0 + UM_SEGUNDO;
        p.mede(t1, || 150, fio(7, 26_000, 110_000));
        assert!((p.agora(t1).unwrap() - 5.0).abs() < 0.01);
        assert_eq!(p.agora(t1 + 4 * UM_SEGUNDO), None, "the game stands still");
        // Another thread, or no frame at all: nothing is said, and the next second counts again.
        p.mede(t1 + UM_SEGUNDO, || 200, fio(8, 5, 210_000));
        assert_eq!(p.agora(t1 + UM_SEGUNDO), None);
        p.mede(t1 + 2 * UM_SEGUNDO, || 200, fio(8, 9, 310_000));
        assert_eq!(p.agora(t1 + 2 * UM_SEGUNDO), None);
        p.mede(t1 + 3 * UM_SEGUNDO, || 210, fio(8, 900_000, 410_000));
        assert!((p.agora(t1 + 3 * UM_SEGUNDO).unwrap() - 100.0).abs() < 0.01, "never more than there is");
        assert!(este_fio().is_some_and(|f| f.qual != 0 && f.passou > 0));
    }

    #[test]
    fn the_key_is_the_one_chosen() {
        usa_tecla("f3");
        assert!(e_a_tecla(0x72) && !e_a_tecla(0x7A) && nome_da_tecla().as_deref() == Some("F3"));
        usa_tecla("off");
        assert!(!e_a_tecla(0) && nome_da_tecla().is_none());
        usa_tecla(TECLAS[0]);
        assert!(e_a_tecla(0x7A));
    }
}
