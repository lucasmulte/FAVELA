//! The window shown while a start of the native version makes what it needs ([`super::making`], [`super::prepare`]): what step it is at, how far, about how
//! long it still takes, and two buttons: go on without it (the work stops, what it made is kept, and the next start goes on from there) or quit
//! (nothing starts).
//!
//! The work is done in a process of its own (`tequila native-...`), which prints how far it is ([`step_line`]). That is shown as a bar, and said on
//! this process' own output each time another hundredth is done, for the launcher and for a console:
//!
//! ```text
//! PROGRESS 1234/5678 Converting the game's shaders (step 1 of 2), 21 %
//! ```
//!
//! A first start has two such windows, one after the other, and counts their steps through ([`show`]'s `among`): the player sees one preparation.
//!
//! Everything else it prints goes there as it is, and so into the launcher's log. Drawn by hand with GDI, so it needs no manifest and no common
//! controls, in the colours and letters of the FAVELA's menu, as the panels over the game are, and in Portuguese where that is the player's language
//! ([`says`]). From Darner's `preload_ui.rs` (GPL-3.0-or-later).

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// What the window says of the work it shows.
pub(super) struct Look {
    pub(super) title: &'static str,
    pub(super) about: &'static str,
    /// The button that stops the work and goes on without it, and the line that explains it. Empty where there is no going on without.
    pub(super) play: &'static str,
    pub(super) play_about: &'static str,
    /// The game starts behind it.
    pub(super) then_plays: bool,
}

/// How the work ended.
pub(super) enum Outcome {
    /// It ran to its end (or could not be started).
    Finished(std::io::Result<ExitStatus>),
    /// Stopped by the player, who goes on without; what was made is kept.
    PlayNow,
    /// The window was closed or "Quit" pressed: nothing is started.
    Quit,
}

/// The steps there are: the word in a [`step_line`], and what the window calls it.
pub(super) const PROGRAMS: &str = "programs";
pub(super) const PIPELINES: &str = "pipelines";
const LABELS: [(&str, &str); 2] = [(PROGRAMS, "Converting the game's shaders"), (PIPELINES, "Building pipelines")];
const STEP: &str = "step ";
/// The work's last line, and the one that says why it stopped.
pub(super) const STEPS_DONE: &str = "steps done";
pub(super) const FAILED: &str = "failed: ";
/// When set by the launcher, progress is written here instead of opening a separate Win32 window.
pub(super) const EMBED_ENV: &str = "TEQUILA_NATIVE_EMBED_DIR";

pub(super) fn clear_embed() {
    if let Some(dir) = std::env::var_os(EMBED_ENV).filter(|v| !v.is_empty()).map(std::path::PathBuf::from) {
        embed::clear(&dir);
    }
}

/// A count of pipelines standing still this long gets a note.
const STILL_AFTER: Duration = Duration::from_secs(60);
/// The time left follows the pace of the last this long to twice this long: what was there already goes by at once at the start, and big
/// pipelines come in runs.
const PACE_OVER: Duration = Duration::from_secs(60);
/// No time left is said before the pace has been taken over this long, nor before one part in so many is done.
const PACE_AFTER: f64 = 20.0;
const PACE_SHARE: u64 = 20;

#[derive(Clone)]
struct Progress {
    /// So many steps of the same preparation were shown before this window's, and so many come after them.
    among: (usize, usize),
    /// 0 before the first line, then from 1, and of how many: of all.
    step: usize,
    steps: usize,
    label: &'static str,
    done: u64,
    total: u64,
    /// The pipelines made and to be made, where that is not what the bar goes by.
    pipelines: Option<(u64, u64)>,
    /// The counts the pace is taken from, for the time left: when, and how much was done. The first is one to two [`PACE_OVER`] old, once the step
    /// has run that long.
    pace: [Option<(Instant, u64)>; 2],
    /// When the step began, and when its count last changed.
    since: Option<Instant>,
    changed: Option<Instant>,
    /// The work's last line was seen.
    finished: bool,
    /// The hundredth said last.
    said: Option<(usize, u64)>,
}

impl Progress {
    const NEW: Progress = Progress {
        among: (0, 0),
        step: 0,
        steps: 0,
        label: "",
        done: 0,
        total: 0,
        pipelines: None,
        pace: [None; 2],
        since: None,
        changed: None,
        finished: false,
        said: None,
    };

    fn percent(&self) -> u64 {
        if self.finished { 100 } else { (self.done.min(self.total) * 100).checked_div(self.total).unwrap_or(0) }
    }
}

static LOOK: Mutex<Option<&'static Look>> = Mutex::new(None);
static PROGRESS: Mutex<Progress> = Mutex::new(Progress::NEW);
/// Why the work shown last stopped, as it said itself.
static WHY: Mutex<Option<String>> = Mutex::new(None);
/// The work's process ended by itself.
static ENDED: AtomicBool = AtomicBool::new(false);
/// 0: nothing chosen; 1: go on without; 2: quit.
static CHOICE: AtomicU8 = AtomicU8::new(0);
/// The button under the pointer, by the same numbers.
static HOVER: AtomicU8 = AtomicU8::new(0);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn why() -> Option<String> {
    lock(&WHY).clone()
}

/// FAVELA: até onde o trabalho que se vê foi, para a linha de quem parou.
pub(super) fn far() -> (u64, u64) {
    let p = lock(&PROGRESS);
    (p.done.min(p.total), p.total)
}

/// The line that says how far the work is: step `step` of `steps`, called `label` (one of [`LABELS`]), `done` of `total` by what it costs, and the
/// pipelines made of those there are, where it makes some.
pub(super) fn step_line(step: usize, steps: usize, label: &str, (done, total): (u64, u64), pipelines: Option<(u64, u64)>) -> String {
    let counted = pipelines.map_or(String::new(), |(made, of)| format!(" {made} {of}"));
    format!("{STEP}{step} {steps} {label} {done} {total}{counted}")
}

fn read_step(text: &str, p: &mut Progress) -> Option<()> {
    let words: Vec<&str> = text.split(' ').collect();
    let (&[step, steps, label, done, total], rest) = words.split_first_chunk::<5>()?;
    let label = LABELS.into_iter().find(|l| l.0 == label)?.1;
    let (step, steps, done, total): (usize, usize, _, _) = (step.parse().ok()?, steps.parse().ok()?, done.parse().ok()?, total.parse().ok()?);
    let (step, steps) = (step + p.among.0, steps + p.among.0 + p.among.1);
    p.pipelines = match rest {
        [made, of] => Some((made.parse().ok()?, of.parse().ok()?)),
        _ => None,
    };
    let now = Instant::now();
    if p.step != step {
        p.pace = [None; 2];
        (p.since, p.changed) = (Some(now), Some(now));
    }
    if done > 0 {
        match p.pace {
            [None, _] => p.pace = [Some((now, done)); 2],
            [_, Some((when, _))] if now.duration_since(when) >= PACE_OVER => p.pace = [p.pace[1], Some((now, done))],
            _ => {}
        }
    }
    if (p.done, p.total) != (done, total) {
        p.changed = Some(now);
    }
    (p.step, p.steps, p.label, p.done, p.total) = (step, steps, label, done, total);
    Some(())
}

/// Takes in a line the work printed. What is to be said of it here: a line of progress only each hundredth, any other as it is.
fn note(line: &str, p: &mut Progress) -> Option<String> {
    let line = line.trim_end();
    if let Some(step) = line.strip_prefix(STEP)
        && read_step(step, p).is_some()
    {
        let now = (p.step, p.percent());
        if p.total == 0 || p.said == Some(now) {
            return None;
        }
        p.said = Some(now);
        return Some(format!("PROGRESS {}/{} {} (step {} of {}), {} %", p.done.min(p.total), p.total, p.label, p.step, p.steps, now.1));
    }
    // (FAVELA: o código do que parou o trabalho, para o lançador.)
    if super::favela::ouve(line) {
        return None;
    }
    if let Some(why) = line.strip_prefix(FAILED) {
        *lock(&WHY) = Some(why.to_owned());
    }
    if line == STEPS_DONE {
        p.finished = true;
        return None;
    }
    Some(line.to_owned())
}

/// `n` with a comma every three digits.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The longest time left that is told, in seconds: a longer one is too uncertain to be of use.
const LONGEST_LEFT: f64 = 30.0 * 60.0;

/// "about 30 min left" from the step's recent pace, once there is enough of it to go by. More than [`LONGEST_LEFT`] is not told.
fn time_left(p: &Progress, now: Instant) -> Option<String> {
    let (when, was) = p.pace[0]?;
    let secs = now.duration_since(when).as_secs_f64();
    if secs < PACE_AFTER || p.done <= was || p.total <= p.done || p.done.saturating_mul(PACE_SHARE) < p.total {
        return None;
    }
    let left = secs * (p.total - p.done) as f64 / (p.done - was) as f64;
    if left > LONGEST_LEFT {
        return None;
    }
    let of = if p.step < p.steps { " in this step" } else { "" };
    Some(if left < 90.0 {
        format!("about a minute left{of}")
    } else {
        format!("about {:.0} min left{of}", left / 60.0)
    })
}

/// "7:05" or "1:02:09".
fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The lines of the window: the step with the time in it, the count under the bar, and what it is doing.
fn lines(p: &Progress, now: Instant) -> (String, String, String) {
    if p.finished {
        return ("Done".into(), "100 %".into(), String::new());
    }
    if p.step == 0 {
        return ("Getting started".into(), "Reading what is already made".into(), String::new());
    }
    let mut step = format!("Step {} of {}: {}", p.step, p.steps, p.label);
    if let Some(began) = p.since {
        step.push_str(&format!("  ({} in this step)", clock(now.duration_since(began).as_secs())));
    }
    if p.total == 0 {
        return (step, "Counting".into(), String::new());
    }
    let mut count = match p.pipelines {
        Some((made, of)) => format!("{} of {} pipelines  ({} %)", grouped(made), grouped(of), p.percent()),
        None => format!("{} %", p.percent()),
    };
    if let Some(left) = time_left(p, now) {
        count.push_str("  ");
        count.push_str(&left);
    }
    let still = p.changed.map(|c| now.duration_since(c)).filter(|quiet| *quiet >= STILL_AFTER);
    let doing = match (p.pipelines, still) {
        (None, _) if p.among.1 > 0 && p.step + p.among.1 == p.steps => "Next: building pipelines.".into(),
        (None, _) => String::new(),
        (_, None) => "Making pipelines. A slow one can take seconds.".into(),
        (_, Some(quiet)) => format!("Still working: no new count for {} s. Large pipelines take a while.", quiet.as_secs()),
    };
    (step, count, doing)
}

fn read_lines(from: impl Read, mut each: impl FnMut(&str)) {
    let (mut from, mut bytes) = (BufReader::new(from), Vec::new());
    while from.read_until(b'\n', &mut bytes).is_ok_and(|n| n > 0) {
        each(String::from_utf8_lossy(&bytes).trim_end_matches(['\n', '\r']));
        bytes.clear();
    }
}

/// Runs the process and shows how far it is until it ends or the player chooses. Without a window (none could be made) it runs to its end. `among`: so
/// many steps of the same preparation came before, and so many come after.
pub(super) fn show(mut command: Command, look: &'static Look, among: (usize, usize)) -> Outcome {
    use std::os::windows::process::CommandExt;
    // The player's other programs go first.
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
    *lock(&LOOK) = Some(look);
    *lock(&WHY) = None;
    *lock(&PROGRESS) = Progress { among, ..Progress::NEW };
    ENDED.store(false, Ordering::Relaxed);
    CHOICE.store(0, Ordering::Relaxed);
    HOVER.store(0, Ordering::Relaxed);
    // (The file of `LARP_LOG_FILE` is this process' own.)
    command.env_remove("LARP_LOG_FILE").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command.creation_flags(super::CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return Outcome::Finished(Err(e)),
    };
    // Whoever ends this process (the launcher's Stop) ends the work with it.
    let bound = super::follow::Bound::new(&child);
    if let Err(why) = &bound {
        println!("native         the work goes on if this process is ended: {why}");
    }
    // `writeln!`, not `println!`: a console that is gone must not end the start.
    let out = child.stdout.take().map(|out| {
        std::thread::spawn(move || {
            read_lines(out, |line| {
                let says = note(line, &mut lock(&PROGRESS));
                if let Some(says) = says {
                    let _ = writeln!(std::io::stdout(), "{says}");
                }
            });
            ENDED.store(true, Ordering::Relaxed);
        })
    });
    let err = child.stderr.take().map(|err| {
        std::thread::spawn(move || {
            read_lines(err, |line| {
                let _ = writeln!(std::io::stderr(), "{line}");
            });
        })
    });
    let embed_dir = std::env::var_os(EMBED_ENV).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    if let Some(dir) = &embed_dir {
        embed::show(dir);
    } else {
        gdi::show();
    }
    // Stopping the process closes its output and sets ENDED too: the state at the decision counts.
    let (choice, ended) = (CHOICE.load(Ordering::Relaxed), ENDED.load(Ordering::Relaxed));
    let resolved = resolve(choice, ended);
    if !ended {
        // It makes pipelines in a process of its own: all of them go.
        match &bound {
            Ok(bound) => bound.end(),
            Err(_) => _ = child.kill(),
        }
    }
    let status = child.wait();
    for reader in [out, err].into_iter().flatten() {
        let _ = reader.join();
    }
    if let Some(dir) = &embed_dir {
        match resolved {
            Resolved::Quit => embed::clear(dir),
            Resolved::PlayNow | Resolved::Finished if among.1 == 0 => {
                if look.then_plays {
                    embed::write_starting(dir, look);
                } else {
                    embed::clear(dir);
                }
            }
            Resolved::PlayNow | Resolved::Finished => {}
        }
    }
    match resolved {
        Resolved::PlayNow => Outcome::PlayNow,
        Resolved::Quit => Outcome::Quit,
        Resolved::Finished => Outcome::Finished(status),
    }
}

/// What comes of a `choice` made when the work had `ended` or not. "Play now" after the end is not a stop: everything was made.
fn resolve(choice: u8, ended: bool) -> Resolved {
    match choice {
        1 if !ended => Resolved::PlayNow,
        2 => Resolved::Quit,
        _ => Resolved::Finished,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Resolved {
    Finished,
    PlayNow,
    Quit,
}

/// A colour (sRGB, 0 to 255 each).
type Rgb = [u8; 3];

/// The colours of the FAVELA's menu, as far as this window needs them (the native version's `panels/page.rs`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Theme {
    bg: Rgb,
    surface_hover: Rgb,
    border: Rgb,
    fg: Rgb,
    fg_muted: Rgb,
    accent: Rgb,
    /// Text on the accent.
    on_accent: Rgb,
    ok: Rgb,
    warn: Rgb,
}

const fn rgb(hex: u32) -> Rgb {
    [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]
}

const FAVELA: Theme = Theme {
    bg: rgb(0x15151f),
    surface_hover: rgb(0x3a2d2e),
    border: rgb(0x66505d),
    fg: rgb(0xfff2e9),
    fg_muted: rgb(0xc7b4b2),
    accent: rgb(0xf3a56c),
    on_accent: rgb(0x251823),
    ok: rgb(0xa9d7b5),
    warn: rgb(0xffce92),
};

impl Theme {
    /// The gradient of the bar and of the line on top.
    fn stops(&self) -> [Rgb; 3] {
        let end = mix(self.accent, self.warn, 0.35);
        [self.accent, mix(self.accent, end, 0.5), end]
    }
}

/// What the window says, and the same in Portuguese: whole sentences first, then the words between the numbers.
const PORTUGUESE: [(&str, &str); 34] = [
    ("The game is starting\u{2026}", "O jogo est\u{e1} abrindo\u{2026}"),
    ("Preparing the game", "Preparando o jogo"),
    ("Made once from your own game files. It all stays on this PC.", "Feito uma vez, com os arquivos do seu jogo. Fica tudo neste PC."),
    ("Made once from your own game files. This first session may stutter; later ones less.", "Feito uma vez, com os arquivos do seu jogo. A primeira partida pode engasgar."),
    ("The game's shaders here were made by another version. This one makes its own.", "Os shaders que estão aqui são de outra versão. Esta faz os dela."),
    ("Built once, so the game does not stop to make them while you play.", "Feito uma vez, para o jogo não parar enquanto você joga."),
    ("Start classic keeps what is made and starts the classic version this time.", "Abrir o clássico guarda o que está feito e, desta vez, abre a versão clássica."),
    ("Play now keeps what is made and uses the old shaders; the next start goes on.", "Jogar agora guarda o que está feito; a próxima abertura continua daí."),
    ("Play now keeps what is built; the rest is built after you close the game.", "Jogar agora guarda o que está feito; o resto é feito depois do jogo."),
    ("Start classic", "Abrir o clássico"),
    ("Play now", "Jogar agora"),
    ("Cancel", "Cancelar"),
    ("Quit", "Sair"),
    ("Getting started", "Começando"),
    ("Reading what is already made", "Vendo o que já está pronto"),
    ("Counting", "Contando"),
    ("Done", "Pronto"),
    ("Next: building pipelines.", "Depois: preparar os pipelines."),
    ("Making pipelines. A slow one can take seconds.", "Preparando os pipelines. Um mais lento pode levar segundos."),
    ("Still working: no new count for ", "Ainda trabalhando: a conta está parada há "),
    (" s. Large pipelines take a while.", " s. Os pipelines grandes demoram."),
    ("Converting the game's shaders", "Convertendo os shaders do jogo"),
    ("Building pipelines", "Preparando os pipelines"),
    ("about a minute left", "falta cerca de um minuto"),
    ("about 1 min left", "falta cerca de um minuto"),
    ("about ", "faltam cerca de "),
    (" min left", " minutos"),
    (" in this step", " neste passo"),
    ("Step 1 of ", "Passo 1 de "),
    ("Step 2 of ", "Passo 2 de "),
    ("Step 3 of ", "Passo 3 de "),
    ("Step 4 of ", "Passo 4 de "),
    ("Step ", "Passo "),
    (" of ", " de "),
];

/// `text` in the player's language: Portuguese, or English for every other one.
fn says(text: &str, portuguese: bool) -> String {
    if !portuguese {
        return text.to_owned();
    }
    PORTUGUESE.iter().fold(text.to_owned(), |text, (english, own)| text.replace(english, own))
}

/// Whether that is the player's: what the launcher says (`LARP_LANGUAGE`), else Windows' own.
fn portuguese() -> bool {
    static IS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *IS.get_or_init(|| {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        const PORTUGUESE_OF_ANY_LAND: u16 = 0x16;
        match std::env::var("LARP_LANGUAGE").map(|tag| tag.trim().to_ascii_lowercase()) {
            Ok(tag) if !tag.is_empty() && tag != "auto" && tag != "system" => tag.starts_with("pt"),
            // SAFETY: a plain question.
            _ => (unsafe { GetUserDefaultUILanguage() } & 0x3ff) == PORTUGUESE_OF_ANY_LAND,
        }
    })
}

/// `a` towards `b` by `t` (0 to 1).
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8)
}

mod gdi {
    use super::{CHOICE, ENDED, FAVELA, HOVER, Look, Progress, Rgb, lines, lock, mix};
    use std::sync::OnceLock;
    use std::sync::atomic::Ordering;
    use std::time::Instant;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, SIZE as SIZE_T, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// The client area at 96 dots an inch.
    pub(super) const SIZE: (i32, i32) = (600, 276);
    const MARGIN: i32 = 26;
    /// The row of the buttons, right-aligned: top and bottom, the room left and right of a label, the gap between them, and the labels' size.
    const ROW: [i32; 2] = [222, 256];
    const PAD: i32 = 20;
    const GAP: i32 = 12;
    const BIG: i32 = 14;

    /// The letters: those of the FAVELA's kit (`menu-arte`, which its package has beside this program or a folder or two above it), else Windows' own.
    fn face() -> &'static str {
        static FACE: OnceLock<&str> = OnceLock::new();
        FACE.get_or_init(|| {
            use std::os::windows::ffi::OsStrExt;
            const FOR_US_ALONE: u32 = 0x10;
            #[link(name = "gdi32")]
            unsafe extern "system" {
                fn AddFontResourceExW(name: *const u16, fl: u32, res: *mut std::ffi::c_void) -> i32;
            }
            let said = std::env::var_os("LARP_MENU_ART").filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
            let exe = std::env::current_exe().ok();
            let near = exe.iter().flat_map(|exe| exe.ancestors().skip(1).take(3)).map(|folder| folder.join("menu-arte"));
            let file = said.into_iter().chain(near).map(|folder| folder.join("Manrope-Variable.ttf")).find(|file| file.is_file());
            let there = file.is_some_and(|file| {
                let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
                // SAFETY: the path has its end and lives through the call.
                unsafe { AddFontResourceExW(name.as_ptr(), FOR_US_ALONE, std::ptr::null_mut()) != 0 }
            });
            if there { "Manrope" } else { "Segoe UI" }
        })
    }

    fn says(text: &str) -> String {
        super::says(text, super::portuguese())
    }

    /// GDI's COLORREF.
    fn col([r, g, b]: Rgb) -> u32 {
        u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn dpi() -> i32 {
        // SAFETY: a plain query.
        (unsafe { GetDpiForSystem() } as i32).max(96)
    }

    pub(super) fn scaled(v: i32) -> i32 {
        v * dpi() / 96
    }

    fn rect(at: [i32; 4]) -> RECT {
        RECT { left: scaled(at[0]), top: scaled(at[1]), right: scaled(at[2]), bottom: scaled(at[3]) }
    }

    /// # Safety
    /// A plain creation; whoever calls deletes it.
    unsafe fn font(size: i32, bold: bool) -> HFONT {
        // SAFETY: the name has its end and lives through the call.
        unsafe { CreateFontW(-scaled(size), 0, 0, 0, if bold { 600 } else { 400 }, 0, 0, 0, 1, 0, 0, 5, 0, wide(face()).as_ptr()) }
    }

    /// The width of `what` as [`text`] draws it on a button, at 96 dots an inch.
    fn label_width(what: &str) -> i32 {
        width_of(&says(what), BIG, true)
    }

    fn width_of(what: &str, size: i32, bold: bool) -> i32 {
        // SAFETY: a screen DC taken and given back here; the font is selected out and deleted.
        unsafe {
            let dc = GetDC(std::ptr::null_mut());
            let font = font(size, bold);
            let old = SelectObject(dc, font);
            let w = wide(what);
            let mut extent = SIZE_T { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32 - 1, &mut extent);
            SelectObject(dc, old);
            DeleteObject(font);
            ReleaseDC(std::ptr::null_mut(), dc);
            extent.cx * 96 / dpi()
        }
    }

    /// The places of the buttons (96 dpi; left, top, right, bottom): optional primary button ("Play now"), and quit.
    fn buttons(look: &Look) -> (Option<[i32; 4]>, [i32; 4]) {
        let right = SIZE.0 - MARGIN;
        let quit_label = if look.play.is_empty() { "Cancel" } else { "Quit" };
        if look.play.is_empty() {
            let quit = [right - label_width(quit_label) - 2 * PAD, ROW[0], right, ROW[1]];
            return (None, quit);
        }
        let play = [right - label_width(look.play) - 2 * PAD, ROW[0], right, ROW[1]];
        let quit = [play[0] - GAP - label_width(quit_label) - 2 * PAD, ROW[0], play[0] - GAP, ROW[1]];
        (Some(play), quit)
    }

    /// The button at a point of the client area (pixels): 1 on without, 2 quit, 0 none.
    fn button_at(x: i32, y: i32) -> u8 {
        let Some(look) = *lock(&super::LOOK) else { return 0 };
        let inside = |r: RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let (play, quit) = buttons(look);
        if play.is_some_and(|at| inside(rect(at))) {
            1
        } else if inside(rect(quit)) {
            2
        } else {
            0
        }
    }

    /// # Safety
    /// `dc` is a device context to draw into.
    unsafe fn fill(dc: HDC, r: &RECT, colour: Rgb) {
        // SAFETY: the brush is made here, used while alive, and deleted.
        unsafe {
            let brush = CreateSolidBrush(col(colour));
            FillRect(dc, r, brush);
            DeleteObject(brush);
        }
    }

    /// The columns of `r` up to `to`, in the gradient that goes over all of `r`.
    ///
    /// # Safety
    /// `dc` is a device context to draw into.
    unsafe fn gradient(dc: HDC, r: &RECT, to: i32, stops: [Rgb; 3]) {
        for x in r.left..to {
            let t = (x - r.left) as f32 / (r.right - r.left - 1).max(1) as f32 * 2.0;
            let colour = if t < 1.0 { mix(stops[0], stops[1], t) } else { mix(stops[1], stops[2], t - 1.0) };
            // SAFETY: as the function's.
            unsafe { fill(dc, &RECT { left: x, right: x + 1, ..*r }, colour) };
        }
    }

    /// `draw` with its drawing cut to `r` with round corners.
    ///
    /// # Safety
    /// `dc` is a device context to draw into.
    unsafe fn rounded(dc: HDC, r: &RECT, radius: i32, draw: impl FnOnce()) {
        // SAFETY: the region is made, selected and deleted here.
        unsafe {
            let region = CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, radius * 2, radius * 2);
            SelectClipRgn(dc, region);
            draw();
            SelectClipRgn(dc, std::ptr::null_mut());
            DeleteObject(region);
        }
    }

    /// # Safety
    /// `dc` is a device context to draw into.
    unsafe fn text(dc: HDC, what: &str, at: [i32; 4], (size, bold): (i32, bool), colour: Rgb, format: u32) {
        // (A little smaller where it is too long: the languages and the letters are not all as wide.)
        let what = &says(what);
        let size = (11..=size).rev().find(|&size| width_of(what, size, bold) <= at[2] - at[0]).unwrap_or(11);
        // SAFETY: the texts have their ends and live through the calls; the font is selected out before it is deleted.
        unsafe {
            let font = font(size, bold);
            let old = SelectObject(dc, font);
            SetTextColor(dc, col(colour));
            let mut r = rect(at);
            DrawTextW(dc, wide(what).as_ptr(), -1, &mut r, format | DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER | DT_END_ELLIPSIS);
            SelectObject(dc, old);
            DeleteObject(font);
        }
    }

    /// Everything the window shows.
    ///
    /// # Safety
    /// `dc` is a device context the size of the client area.
    pub(super) unsafe fn paint(dc: HDC, client: &RECT, look: &Look, p: &Progress, hover: u8, now: Instant) {
        let (step, count, doing) = lines(p, now);
        let (theme, right) = (&FAVELA, SIZE.0 - MARGIN);
        // SAFETY: only the helpers above, on the caller's `dc`; brushes are deleted here.
        unsafe {
            fill(dc, client, theme.bg);
            gradient(dc, &RECT { bottom: scaled(3), ..*client }, client.right, theme.stops());
            SetBkMode(dc, TRANSPARENT as i32);
            text(dc, look.title, [MARGIN, 18, right, 48], (22, true), theme.fg, DT_LEFT);
            text(dc, "Motor FAVELA", [MARGIN, 18, right, 48], (13, true), theme.accent, DT_RIGHT);
            text(dc, &step, [MARGIN, 56, right, 78], (15, false), if p.finished { theme.ok } else { theme.fg }, DT_LEFT);
            let bar = rect([MARGIN, 88, right, 98]);
            let radius = (bar.bottom - bar.top) / 2;
            let width = i64::from(bar.right - bar.left);
            let full = if p.finished { width } else { (width as u128 * u128::from(p.done.min(p.total))).checked_div(p.total.into()).unwrap_or(0) as i64 };
            rounded(dc, &bar, radius, || {
                fill(dc, &bar, theme.surface_hover);
                gradient(dc, &bar, bar.left + full as i32, theme.stops());
            });
            text(dc, &count, [MARGIN, 106, right, 128], (15, false), theme.fg, DT_LEFT);
            text(dc, &doing, [MARGIN, 128, right, 148], (13, false), theme.warn, DT_LEFT);
            text(dc, look.about, [MARGIN, 160, right, 180], (13, false), theme.fg_muted, DT_LEFT);
            text(dc, look.play_about, [MARGIN, 180, right, 200], (13, false), theme.fg_muted, DT_LEFT);
            let (play, quit) = buttons(look);
            let corner = scaled(8);
            if let Some(play) = play {
                let ground = if hover == 1 { mix(theme.accent, theme.fg, 0.25) } else { theme.accent };
                rounded(dc, &rect(play), corner, || fill(dc, &rect(play), ground));
                text(dc, look.play, play, (BIG, true), theme.on_accent, DT_CENTER);
            }
            let quit_label = if look.play.is_empty() { "Cancel" } else { "Quit" };
            rounded(dc, &rect(quit), corner, || fill(dc, &rect(quit), if hover == 2 { theme.border } else { theme.surface_hover }));
            text(dc, quit_label, quit, (BIG, true), theme.fg, DT_CENTER);
        }
    }

    unsafe extern "system" fn proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let point = || ((lparam & 0xFFFF) as i16 as i32, (lparam >> 16 & 0xFFFF) as i16 as i32);
        // SAFETY: Windows calls this on the thread that made the window, with that window. The structures are plain and live through the calls; the
        // bitmap is selected out before it is deleted, and is as large as the client area.
        unsafe {
            match message {
                WM_ERASEBKGND => return 1,
                WM_PAINT => {
                    let mut ps: PAINTSTRUCT = std::mem::zeroed();
                    let dc = BeginPaint(hwnd, &mut ps);
                    let mut client: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut client);
                    // Drawn off screen and copied over, so nothing flickers.
                    let mem = CreateCompatibleDC(dc);
                    let bitmap = CreateCompatibleBitmap(dc, client.right, client.bottom);
                    let old = SelectObject(mem, bitmap);
                    let (look, progress) = (*lock(&super::LOOK), lock(&super::PROGRESS).clone());
                    if let Some(look) = look {
                        paint(mem, &client, look, &progress, HOVER.load(Ordering::Relaxed), Instant::now());
                    }
                    BitBlt(dc, 0, 0, client.right, client.bottom, mem, 0, 0, SRCCOPY);
                    SelectObject(mem, old);
                    DeleteObject(bitmap);
                    DeleteDC(mem);
                    EndPaint(hwnd, &ps);
                    return 0;
                }
                WM_TIMER => {
                    if ENDED.load(Ordering::Relaxed) {
                        DestroyWindow(hwnd);
                    } else {
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    return 0;
                }
                WM_MOUSEMOVE => {
                    let (x, y) = point();
                    let over = button_at(x, y);
                    if HOVER.swap(over, Ordering::Relaxed) != over {
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    return 0;
                }
                // (No key does it: the window comes to the front when it opens, and an Enter meant for another one would leave everything unmade.)
                WM_LBUTTONUP => {
                    let (x, y) = point();
                    let pressed = button_at(x, y);
                    if pressed != 0 {
                        CHOICE.store(pressed, Ordering::Relaxed);
                        DestroyWindow(hwnd);
                    }
                    return 0;
                }
                WM_CLOSE => {
                    CHOICE.store(2, Ordering::Relaxed);
                    DestroyWindow(hwnd);
                    return 0;
                }
                WM_DESTROY => {
                    KillTimer(hwnd, 1);
                    PostQuitMessage(0);
                    return 0;
                }
                _ => {}
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
    }

    /// Shows the window and returns once it is gone: the work ended, or a choice was made. Without a window it waits for the work's end.
    pub(super) fn show() {
        // SAFETY: a window of our own class on this thread, with its message loop.
        let made = unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class = wide("TequilaNative");
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(proc),
                hInstance: instance,
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassExW(&wc);
            let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
            let mut r = RECT { left: 0, top: 0, right: scaled(SIZE.0), bottom: scaled(SIZE.1) };
            AdjustWindowRect(&mut r, style, 0);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let (x, y) = ((GetSystemMetrics(SM_CXSCREEN) - w) / 2, (GetSystemMetrics(SM_CYSCREEN) - h) / 2);
            let (none, title) = (std::ptr::null_mut(), wide("Motor FAVELA"));
            let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), style, x.max(0), y.max(0), w, h, none, none, instance, std::ptr::null());
            if hwnd.is_null() {
                println!("native         the window could not be made ({}): it goes on without", std::io::Error::last_os_error());
            } else {
                SetTimer(hwnd, 1, 250, None);
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            !hwnd.is_null()
        };
        while !made && !ENDED.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
}

mod embed {
    use std::path::Path;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use super::{CHOICE, ENDED, LOOK, Look, PROGRESS, Progress, lines, lock};

    fn json_esc(s: &str) -> String {
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => out.push(' '),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    fn write_file(dir: &Path, payload: &str) {
        let _ = std::fs::create_dir_all(dir);
        let tmp = dir.join("state.tmp");
        let dst = dir.join("state.json");
        if std::fs::write(&tmp, payload).is_ok() && std::fs::rename(&tmp, &dst).is_err() {
            let _ = std::fs::write(&dst, payload);
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// `text` as the launcher shows it: in the player's language, too.
    fn said(text: &str) -> String {
        json_esc(&super::says(text, super::portuguese()))
    }

    pub(super) fn write_state(dir: &Path, look: &Look, p: &Progress, now: Instant) {
        let (step_line, count_line, doing_line) = lines(p, now);
        let indeterminate = !p.finished && (p.step == 0 || p.total == 0);
        let percent = if indeterminate { 0 } else { p.percent().min(100) };
        let can_play_now = !p.finished && !look.play.is_empty();
        let payload = format!(
            "{{\"phase\":\"prepare\",\"title\":{},\"about\":{},\"stepLine\":{},\"countLine\":{},\"doingLine\":{},\"percent\":{},\"indeterminate\":{},\"canPlayNow\":{},\"playLabel\":{},\"playAbout\":{},\"begins\":false,\"hastens\":false}}",
            said(look.title),
            said(look.about),
            said(&step_line),
            said(&count_line),
            said(&doing_line),
            percent,
            indeterminate,
            can_play_now,
            said(look.play),
            said(look.play_about),
        );
        write_file(dir, &payload);
    }

    pub(super) fn write_starting(dir: &Path, look: &Look) {
        let payload = format!(
            "{{\"phase\":\"prepare\",\"title\":{},\"about\":{},\"stepLine\":{},\"countLine\":{},\"doingLine\":\"\", \"percent\":100,\"indeterminate\":false,\"canPlayNow\":false,\"playLabel\":{},\"playAbout\":{},\"begins\":true,\"hastens\":false}}",
            said(look.title),
            said(look.about),
            said("The game is starting\u{2026}"),
            json_esc("100 %"),
            said(look.play),
            said(look.play_about),
        );
        write_file(dir, &payload);
    }

    pub(super) fn clear(dir: &Path) {
        let _ = std::fs::remove_file(dir.join("state.json"));
        let _ = std::fs::remove_file(dir.join("state.tmp"));
        let _ = std::fs::remove_file(dir.join("action.txt"));
    }

    pub(super) fn show(dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::remove_file(dir.join("action.txt"));
        let Some(look) = *lock(&LOOK) else { return };
        loop {
            let p = lock(&PROGRESS).clone();
            write_state(dir, look, &p, Instant::now());
            if let Ok(action) = std::fs::read_to_string(dir.join("action.txt")) {
                let _ = std::fs::remove_file(dir.join("action.txt"));
                match action.trim() {
                    "play" if !look.play.is_empty() => {
                        CHOICE.store(1, Ordering::Relaxed);
                        break;
                    }
                    "quit" => {
                        CHOICE.store(2, Ordering::Relaxed);
                        break;
                    }
                    _ => {}
                }
            }
            if ENDED.load(Ordering::Relaxed) || CHOICE.load(Ordering::Relaxed) != 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(given: &[&str]) -> Progress {
        let mut p = Progress::NEW;
        given.iter().for_each(|line| _ = note(line, &mut p));
        p
    }

    #[test]
    fn the_work_says_its_steps() {
        let now = Instant::now();
        assert_eq!(lines(&Progress::NEW, now).0, "Getting started");
        let p = after(&[&step_line(2, 2, PROGRAMS, (30, 120), None)]);
        assert_eq!((p.step, p.done, p.total), (2, 30, 120));
        let (step, count, doing) = lines(&p, now);
        assert!(step.starts_with("Step 2 of 2: Converting the game's shaders"), "{step}");
        assert_eq!((&*count, &*doing), ("25 %", ""));
        // The bar goes by the work, the count by the pipelines.
        let p = after(&[&step_line(1, 1, PIPELINES, (500, 1000), Some((7000, 99000)))]);
        assert_eq!(lines(&p, now).1, "7,000 of 99,000 pipelines  (50 %)");
        assert_eq!(after(&["step 1 1 nosuchstep 1 2", "step 1", "step 1 1 pipelines x 2"]).step, 0);
        assert_eq!(lines(&after(&[&step_line(1, 1, PIPELINES, (0, 0), None)]), now).1, "Counting");
        let p = after(&[&step_line(1, 1, PIPELINES, (1, 1), None), "steps done\r"]);
        assert_eq!(lines(&p, now), ("Done".into(), "100 %".into(), String::new()));
    }

    #[test]
    fn the_launcher_hears_each_hundredth_once_and_everything_else() {
        let mut p = Progress::NEW;
        let mut says = |line: &str| note(line, &mut p);
        assert_eq!(says(&step_line(1, 1, PROGRAMS, (0, 0), None)), None);
        assert_eq!(says(&step_line(1, 1, PROGRAMS, (210, 1000), None)).unwrap(), "PROGRESS 210/1000 Converting the game's shaders (step 1 of 1), 21 %");
        assert_eq!(says(&step_line(1, 1, PROGRAMS, (211, 1000), None)), None);
        assert!(says(&step_line(1, 1, PROGRAMS, (220, 1000), None)).unwrap().ends_with(" 22 %"));
        assert_eq!(says("made by hand\r").as_deref(), Some("made by hand"));
        assert_eq!(says(STEPS_DONE), None);
    }

    #[test]
    fn two_windows_count_as_one_preparation() {
        let now = Instant::now();
        let mut first = Progress { among: (0, 1), ..Progress::NEW };
        assert_eq!(note(&step_line(1, 1, PROGRAMS, (210, 1000), None), &mut first).unwrap(), "PROGRESS 210/1000 Converting the game's shaders (step 1 of 2), 21 %");
        let ago = now.checked_sub(Duration::from_secs(100)).map(|when| (when, 0));
        let (step, count, doing) = lines(&Progress { pace: [ago, None], ..first }, now);
        assert!(step.starts_with("Step 1 of 2: ") && count == "21 %  about 6 min left in this step" && doing.starts_with("Next: "), "{step} | {count} | {doing}");
        let mut second = Progress { among: (1, 0), ..Progress::NEW };
        assert!(note(&step_line(1, 1, PIPELINES, (1, 100), Some((5, 500))), &mut second).unwrap().ends_with("Building pipelines (step 2 of 2), 1 %"));
        assert!(lines(&second, now).2.starts_with("Making pipelines"));
    }

    #[test]
    fn the_window_says_how_long() {
        let now = Instant::now();
        let from = |secs, was| [now.checked_sub(Duration::from_secs(secs)).map(|when| (when, was)), None];
        let p = Progress { step: 1, steps: 1, done: 21000, total: 84000, pace: from(100, 17500), ..Progress::NEW };
        assert_eq!(lines(&p, now).1, "25 %  about 30 min left");
        // A second slower, or much slower: how far it is stays, and no time is told.
        assert_eq!(lines(&Progress { pace: from(101, 17500), ..p.clone() }, now).1, "25 %");
        let slow = Progress { step: 1, steps: 1, done: 21000, total: 84000, pace: from(500, 20000), ..Progress::NEW };
        assert_eq!(lines(&slow, now).1, "25 %");
        // Too early to say; the slow ones at the start say nothing about the rest; and nothing new since the pace began.
        for (done, pace) in [(9000, from(2, 1)), (1056, from(100, 1)), (21000, from(90, 21000))] {
            assert_eq!(time_left(&Progress { done, pace, ..p.clone() }, now), None);
        }
        let ago = |s: u64| now.checked_sub(Duration::from_secs(s));
        let p = Progress { pipelines: Some((1, 9)), since: ago(125), changed: ago(30), pace: [None; 2], ..p };
        assert!(lines(&p, now).0.ends_with("(2:05 in this step)"));
        assert!(lines(&p, now).2.starts_with("Making pipelines"));
        assert!(lines(&Progress { changed: ago(90), ..p }, now).2.starts_with("Still working: no new count for 90 s."));
        assert_eq!([clock(5), clock(725), clock(3729)], ["0:05", "12:05", "1:02:09"]);
        assert_eq!([grouped(999), grouped(83559), grouped(1000000)], ["999", "83,559", "1,000,000"]);
    }

    #[test]
    fn a_choice_and_the_end_make_the_outcome() {
        assert_eq!([resolve(0, true), resolve(0, false)], [Resolved::Finished; 2]);
        assert_eq!([resolve(1, false), resolve(1, true)], [Resolved::PlayNow, Resolved::Finished]);
        assert_eq!([resolve(2, false), resolve(2, true)], [Resolved::Quit; 2]);
    }

    #[test]
    fn all_of_it_is_said_in_portuguese_too() {
        use super::super::{MAKING, MAKING_FIRST, PREPARE_MAKING, PREPARE_PIPELINES, PREPARING, UPDATING};
        for look in [&MAKING, &MAKING_FIRST, &UPDATING, &PREPARING, &PREPARE_MAKING, &PREPARE_PIPELINES] {
            for text in [look.title, look.about, look.play, look.play_about] {
                assert!(text.is_empty() || PORTUGUESE.iter().any(|(english, _)| *english == text), "{text}");
                assert_eq!(says(text, false), text);
            }
        }
        for (_, label) in LABELS {
            assert_ne!(says(label, true), label);
        }
        assert_eq!(says("Step 1 of 2: Converting the game's shaders  (2:05 in this step)", true), "Passo 1 de 2: Convertendo os shaders do jogo  (2:05 neste passo)");
        assert_eq!(says("41,000 of 83,559 pipelines  (49 %)  about 12 min left in this step", true), "41,000 de 83,559 pipelines  (49 %)  faltam cerca de 12 minutos neste passo");
    }

    /// WCAG's contrast of two colours.
    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let lum = |c: Rgb| {
            let [r, g, b] = c.map(|c| {
                let c = f64::from(c) / 255.0;
                if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn embed_writes_state_and_handles_actions() {
        let dir = std::env::temp_dir().join(format!("tequila-win-embed-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = after(&[&step_line(1, 2, PIPELINES, (50, 100), Some((40000, 80000)))]);
        let looks = [(&super::super::PREPARING, true), (&super::super::MAKING_FIRST, false), (&super::super::PREPARE_PIPELINES, false), (&super::super::PREPARE_MAKING, false)];
        for (look, can_play) in looks {
            embed::write_state(&dir, look, &p, Instant::now());
            let state = std::fs::read_to_string(dir.join("state.json")).unwrap();
            assert!(state.contains(&format!("\"canPlayNow\":{can_play}")) && state.contains("\"begins\":false"), "{state}");
        }
        embed::write_starting(&dir, &super::super::PREPARING);
        let starting = std::fs::read_to_string(dir.join("state.json")).unwrap();
        assert!(starting.contains("\"begins\":true") && starting.contains("\"percent\":100"), "{starting}");
        embed::clear(&dir);
        assert!(!dir.join("state.json").exists());
        assert_eq!(p.percent(), 50);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_of_it_can_be_read() {
        let t = FAVELA;
        for (what, ink, ground) in [("fg", t.fg, t.bg), ("muted", t.fg_muted, t.bg), ("quit", t.fg, t.surface_hover), ("play", t.on_accent, t.accent)] {
            assert!(contrast(ink, ground) >= 4.5, "{what}: {:.2}", contrast(ink, ground));
        }
    }

    /// Draws every state without a window; with `TEQUILA_TEST_PICTURE` as a bitmap, to look at.
    #[test]
    fn every_state_is_drawn() {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::Graphics::Gdi::*;
        let now = Instant::now();
        let (w, h) = (gdi::scaled(gdi::SIZE.0), gdi::scaled(gdi::SIZE.1));
        let half = after(&[&step_line(1, 1, PIPELINES, (500, 1000), Some((41000, 83559)))]);
        let pace = [now.checked_sub(Duration::from_secs(100)).map(|when| (when, 0)), None];
        let first = Progress { among: (0, 1), step: 1, steps: 2, label: LABELS[0].1, done: 300, total: 1000, pace, ..Progress::NEW };
        for (n, p) in [Progress::NEW, half, after(&[STEPS_DONE]), first].into_iter().enumerate() {
            let look = [&super::super::MAKING_FIRST, &super::super::PREPARING, &super::super::MAKING, &super::super::UPDATING][n];
            let mut pixels = vec![0u32; (w * h) as usize];
            // SAFETY: a memory DC with a bitmap of that size, read into as many pixels, all given back here.
            unsafe {
                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
                let screen = GetDC(std::ptr::null_mut());
                let (dc, bitmap) = (CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, w, h));
                let old = SelectObject(dc, bitmap);
                gdi::paint(dc, &RECT { left: 0, top: 0, right: w, bottom: h }, look, &p, 1, now);
                SelectObject(dc, old);
                assert_eq!(GetDIBits(dc, bitmap, 0, h as u32, pixels.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS), h);
                DeleteObject(bitmap);
                DeleteDC(dc);
                ReleaseDC(std::ptr::null_mut(), screen);
            }
            let colours: std::collections::HashSet<u32> = pixels.iter().map(|p| p & 0xff_ffff).collect();
            assert!(colours.len() > 50, "{n}: {}", colours.len());
            if let Some(to) = std::env::var_os("TEQUILA_TEST_PICTURE") {
                let mut file = b"BM".to_vec();
                [54 + 4 * pixels.len() as u32, 0, 54, 40, w as u32, (-h) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0].iter().for_each(|n| file.extend(n.to_le_bytes()));
                pixels.iter().for_each(|p| file.extend(p.to_le_bytes()));
                std::fs::write(std::path::Path::new(&to).join(format!("window-{n}.bmp")), file).unwrap();
            }
        }
    }
}
