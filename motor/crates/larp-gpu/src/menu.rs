//! FAVELA's menu over the game: a see-through panel with its tabs down the
//! left side and the chosen tab's options beside them.
//!
//! `larp_hle::settings` says what it shows ([`Screen`]) and moves through
//! it; nothing here knows an option. [`look`] lays a screen out and turns it
//! into triangles with egui (text with every accent, round corners), and
//! [`draw`] records them over the frame, blended, where the layer's other
//! panels are copied in (`crate::overlay`). A screen is laid out once: the
//! presents after it draw the same triangles until it changes.
//!
//! The look is the FAVELA launcher's: its colours, type, logo and icons, read
//! at the first opening from `LARP_MENU_ART`, else from the folder `menu-arte`
//! beside the program. A file that is not there is drawn plain or written in
//! the system's type. If the menu cannot be drawn at all, the same screen
//! shows as one of the layer's plain panels ([`plain`]).
//!
//! Adapted from the menu of our engine before this one (its `menu/desenho.rs`
//! and `menu/telas.rs`, of 02/12/2026), GPL-3.0-or-later as this repository.

pub(crate) mod draw;
mod look;

use std::sync::Mutex;

use crate::overlay::{Band, Panel, Row, Span, Tone};

/// A tab's picture (the launcher's kit).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Upscaling,
    Image,
    Light,
    Geometry,
    Textures,
    Water,
    RayTracing,
    Speed,
    Screen,
    /// The mods of the story mode.
    Mods,
    /// The pad's chord that opens the menu.
    Controle,
    /// FAVELA: the gameplay mechanics (first person, field of view, ...).
    Mechanics,
}

/// The icons' files, in [`Icon`]'s order. One the folder does not have is
/// looked for under its stand-in's name ([`ICON_STAND_IN`]).
const ICONS: [&str; 12] = [
    "ic-upscaling-64.png",
    "ic-imagem-64.png",
    "ic-motores-64.png",
    "ic-preparar-64.png",
    "ic-mundo-64.png",
    "ic-mods-64.png",
    "ic-ray-tracing-64.png",
    "ic-desempenho-64.png",
    "ic-medidores-64.png",
    "ic-trapacas-64.png",
    "ic-controle-64.png",
    "ic-mecanicas-64.png",
];

/// The kit's file drawn for an icon whose own file is not there: the
/// Controle and Mecânicas tabs' have none yet in the launcher's kit.
pub(crate) const ICON_STAND_IN: [(Icon, &str); 2] =
    [(Icon::Controle, "ic-medidores-64.png"), (Icon::Mechanics, "ic-motores-64.png")];

/// FAVELA (13/12/2026): whose an option or a tab is, by a small mark beside
/// it: drawn in the menu's text colour, see-through, never in a brand's own
/// colour, only so that the player sees at a glance "this is NVIDIA's, this
/// is AMD's". The pictures are in the program ([`MARKS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// DLSS, DLSS 5, Reflex, Reflex 2, NVIDIA's frame generation.
    Nvidia,
    /// FSR, Anti-Lag 2, FSR's frame generation.
    Amd,
    /// The consoles the title runs as (Series S, Series X) and their presets.
    Xbox,
    /// The PS5 Pro's preset, the DualSense.
    PlayStation,
    /// What only a PC has: the window, the output's size, the sync.
    Pc,
    /// FAVELA (14/12): Intel XeSS Super Resolution, XeSS Frame Generation
    /// and Xe Low Latency.
    Intel,
}

/// The marks' pictures, in [`Mark`]'s order: white on clear, 64 pixels high.
/// NVIDIA, AMD, Xbox, PlayStation and (14/12) Intel are the paths of Simple
/// Icons 11.15.0 (CC0, the same the launcher draws), the PC's ours; made into
/// pictures by `src/menu/marcas/LEIA.md`.
pub(crate) const MARKS: [&[u8]; 6] = [
    include_bytes!("menu/marcas/marca-nvidia.png"),
    include_bytes!("menu/marcas/marca-amd.png"),
    include_bytes!("menu/marcas/marca-xbox.png"),
    include_bytes!("menu/marcas/marca-ps.png"),
    include_bytes!("menu/marcas/marca-pc.png"),
    include_bytes!("menu/marcas/marca-intel.png"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub name: String,
    pub icon: Icon,
    /// FAVELA (13/12): the marks of whose options the tab has, drawn after
    /// its name where there is room.
    pub marks: Vec<Mark>,
}

/// One option of the chosen tab.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub label: String,
    pub value: String,
    /// The value shown is being chosen and not set yet.
    pub choosing: bool,
    /// What the option does, and how it stands: shown under the chosen one.
    pub about: String,
    pub status: String,
    /// When a change takes effect.
    pub seal: String,
    pub tone: Tone,
    /// A group's name over the lines below it (the mods' tab): drawn plain,
    /// never chosen.
    pub header: bool,
    /// FAVELA (13/12): whose the option is, drawn after its label.
    pub mark: Option<Mark>,
}

/// What the menu shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub title: String,
    pub tabs: Vec<Tab>,
    pub tab: usize,
    pub lines: Vec<Line>,
    /// The chosen line.
    pub at: usize,
    /// A line above the hints, and its colour.
    pub note: Option<(String, Tone)>,
    pub hints: String,
}

/// The notice that the menu is there ([`hint`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hint {
    /// What the key has written on it.
    key: String,
    says: String,
    about: String,
    /// 0 to 1.
    opacity: f32,
}

/// The small window of mods (FAVELA 2026-12-13, `larp_hle::settings`'s
/// `compact`): a narrow panel at a side of the screen, over the game while
/// it is played.
#[derive(Debug, Clone, PartialEq)]
pub struct Compact {
    pub title: String,
    /// What is typed to look for, and how many of how many match.
    pub search: String,
    pub count: String,
    pub lines: Vec<CompactLine>,
    /// The chosen line (with none chosen while the game has the input).
    pub at: usize,
    /// At the right side (else the left).
    pub right: bool,
    /// The window takes the input now (else the game has it).
    pub focused: bool,
    /// The keys, and what the last mod did.
    pub footer: String,
    pub status: Option<(String, Tone)>,
}

/// A line of the small window: a mod, its value, its colour; or a group's name.
#[derive(Debug, Clone, PartialEq)]
pub struct CompactLine {
    pub label: String,
    pub value: String,
    pub tone: Tone,
    pub header: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Shown {
    Menu(Screen),
    Hint(Hint),
    Toast(Toast),
    Compact(Compact),
}

/// The notice of an achievement unlocked ([`toast`]): a round badge, a line
/// that says so and the achievement's name, low in the middle.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Toast {
    says: String,
    title: String,
    /// 0 to 1, its coming and its going.
    opacity: f32,
}

/// What is shown and its number, one more at each change. Held while the
/// overlay is told, which never takes it with a lock of its own.
static SCREEN: Mutex<Option<(u64, Shown)>> = Mutex::new(None);
static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Shows the small window `compact` from the next present on, unless the
/// menu is shown (it is never covered).
pub fn show_compact(compact: Compact) {
    let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(slot.as_ref(), Some((_, Shown::Menu(_)))) {
        return;
    }
    let panel = plain_compact(&compact);
    put(&mut slot, Shown::Compact(compact), panel);
}

/// The small window taken away, if it is what is shown.
pub fn hide_compact() {
    let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(slot.as_ref(), Some((_, Shown::Compact(_)))) {
        crate::overlay::hide();
        *slot = None;
    }
}

/// The small window as one of the layer's plain panels (where the look cannot be drawn).
fn plain_compact(c: &Compact) -> Panel {
    let span = |column: u16, text: &str, tone: Tone| Span { column, text: text.to_owned(), tone };
    let row = |band: Band, spans: Vec<Span>| Row { band, spans };
    let mut rows = vec![row(Band::Title, vec![span(1, &c.title, Tone::Heading), span(28, &c.count, Tone::Dim)])];
    rows.push(row(Band::Plain, vec![span(1, &format!("> {}", c.search), Tone::Value)]));
    let top = (c.at + 1).saturating_sub(PLAIN_LINES);
    for slot in 0..PLAIN_LINES {
        let spans = c.lines.get(top + slot).map_or_else(Vec::new, |line| {
            if line.header {
                return vec![span(1, &line.label, Tone::Heading)];
            }
            vec![span(2, &line.label, Tone::Text), span(30, &line.value, line.tone)]
        });
        rows.push(row(if c.focused && top + slot == c.at { Band::Selected } else { Band::Plain }, spans));
    }
    rows.push(row(Band::Rule, Vec::new()));
    if let Some((status, tone)) = &c.status {
        rows.push(row(Band::Plain, vec![span(1, status, *tone)]));
    }
    rows.push(row(Band::Plain, vec![span(1, &c.footer, Tone::Dim)]));
    Panel { columns: 44, rows }
}

/// Shows `screen` from the next present on, in place of the one shown.
pub fn show(screen: Screen) {
    // FAVELA's "the engine's menu" achievement, told once a run.
    static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !TOLD.swap(true, std::sync::atomic::Ordering::Relaxed) {
        crate::achievements::note(crate::achievements::Note::MenuOpened);
    }
    let panel = plain(&screen);
    put(&mut SCREEN.lock().unwrap_or_else(|e| e.into_inner()), Shown::Menu(screen), panel);
}

fn put(slot: &mut Option<(u64, Shown)>, shown: Shown, panel: Panel) -> u64 {
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    *slot = Some((number, shown));
    crate::overlay::show(panel);
    number
}

/// The picture in the PNG file at `path`: its size and its pixels, RGBA with
/// the alpha multiplied in.
pub(crate) fn picture(path: &std::path::Path) -> Option<((u32, u32), Vec<u8>)> {
    look::file(path).and_then(look::png).map(|p| (p.size, p.rgba))
}

/// Shows no menu from the next present on.
pub fn hide() {
    let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    crate::overlay::hide();
    *slot = None;
}

/// The notice, once a run, that F10 opens the menu: when the game is first seen
/// with its input, for a few seconds, and gone at once if the menu is opened.
/// `LARP_MENU_HINT=0` leaves it out.
pub(crate) mod hint {
    use std::time::Duration;

    use super::{Hint, Panel, Row, SCREEN, Shown, Span, Tone, put};

    const AFTER: Duration = Duration::from_millis(1200);
    const STAYS: Duration = Duration::from_secs(8);
    /// The steps of its coming and of its going, and the time of each.
    const STEPS: u32 = 10;
    const STEP: Duration = Duration::from_millis(33);

    /// The notice at `opacity`, in place of `before` (its number; `None`: of
    /// nothing). None if something else is shown: the menu is never covered.
    pub(super) fn step(before: Option<u64>, opacity: f32) -> Option<u64> {
        use larp_core::i18n::text;
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().map(|s| s.0) != before {
            return None;
        }
        let hint = Hint { key: "F10".into(), says: text("hint.menu").into(), about: text("hint.menu_about").into(), opacity };
        let line = format!("{}: {}", hint.key, hint.says);
        let columns = larp_core::i18n::display_width(&line) as u16 + 2;
        let row = Row { band: super::Band::Plain, spans: vec![Span { column: 1, text: line, tone: Tone::Text }] };
        Some(put(&mut slot, Shown::Hint(hint), Panel { columns, rows: vec![row] }))
    }

    /// Takes it away if it is still what is shown.
    pub(super) fn end(number: u64) {
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|s| s.0 == number) {
            crate::overlay::hide();
            *slot = None;
        }
    }

    fn run() -> Option<()> {
        // The game is seen first.
        while crate::splash::seen() || crate::splash::covering() {
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(AFTER);
        let mut number = None;
        for i in 1..=STEPS {
            number = Some(step(number, i as f32 / STEPS as f32)?);
            std::thread::sleep(STEP);
        }
        std::thread::sleep(STAYS);
        for i in (1..STEPS).rev() {
            number = Some(step(number, i as f32 / STEPS as f32)?);
            std::thread::sleep(STEP);
        }
        end(number?);
        Some(())
    }

    /// The notice is no longer shown at the start of a run (the menu is the
    /// mods' now, and the pad opens it); `LARP_MENU_HINT=1` shows it as before.
    pub(crate) fn start() {
        if !std::env::var_os("LARP_MENU_HINT").is_some_and(|v| v == "1") {
            return;
        }
        let _ = std::thread::Builder::new().name("larp-menu-hint".into()).spawn(run);
    }
}

/// The notices of achievements unlocked, one after another, drawn by the
/// engine as the menu's key notice is: in after the menu is closed and the
/// game is shown, never over the menu (one shown when the menu opens goes
/// back to the queue's front and comes again). Our own look: no picture or
/// sound of the platform's. `LARP_ACHIEVEMENT_NOTICE=0` leaves them out.
pub mod toast {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::{Panel, Row, SCREEN, Shown, Span, Toast, Tone, put};

    const STAYS: Duration = Duration::from_secs(5);
    const BETWEEN: Duration = Duration::from_millis(600);
    const STEPS: u32 = 12;
    const STEP: Duration = Duration::from_millis(30);
    /// The most waiting: past it the oldest is dropped.
    const MOST: usize = 32;

    static QUEUE: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
    static RUNNING: AtomicBool = AtomicBool::new(false);

    /// Tells `title` as unlocked, after those before it.
    pub fn push(title: String) {
        if std::env::var_os("LARP_ACHIEVEMENT_NOTICE").is_some_and(|v| v == "0") {
            return;
        }
        {
            let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            if queue.len() >= MOST {
                queue.pop_front();
            }
            queue.push_back(title);
        }
        if !RUNNING.swap(true, Ordering::AcqRel) {
            let spawned = std::thread::Builder::new().name("favela-achievement-notice".into()).spawn(run);
            if spawned.is_err() {
                RUNNING.store(false, Ordering::Release);
            }
        }
    }

    /// The notice of `title` at `opacity`, in place of `before` (its number;
    /// `None`: of nothing). None if something else is shown.
    pub(crate) fn step(before: Option<u64>, title: &str, opacity: f32) -> Option<u64> {
        use larp_core::i18n::text;
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().map(|s| s.0) != before {
            return None;
        }
        let says = text("achievement.unlocked").to_owned();
        let line = format!("{says}: {title}");
        let columns = larp_core::i18n::display_width(&line) as u16 + 2;
        let row = Row { band: super::Band::Plain, spans: vec![Span { column: 1, text: line, tone: Tone::Text }] };
        let toast = Toast { says, title: title.to_owned(), opacity };
        Some(put(&mut slot, Shown::Toast(toast), Panel { columns, rows: vec![row] }))
    }

    fn end(number: u64) {
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|s| s.0 == number) {
            crate::overlay::hide();
            *slot = None;
        }
    }

    /// Whether a notice may come in: the game shown and nothing else on it.
    fn free() -> bool {
        !crate::splash::seen() && !crate::splash::covering() && SCREEN.lock().unwrap_or_else(|e| e.into_inner()).is_none()
    }

    /// Shows `title` whole; false if something else came in its way.
    fn tell(title: &str) -> bool {
        let mut number = None;
        for i in 1..=STEPS {
            match step(number, title, i as f32 / STEPS as f32) {
                Some(n) => number = Some(n),
                None => return false,
            }
            std::thread::sleep(STEP);
        }
        std::thread::sleep(STAYS);
        for i in (1..STEPS).rev() {
            match step(number, title, i as f32 / STEPS as f32) {
                Some(n) => number = Some(n),
                None => return true,
            }
            std::thread::sleep(STEP);
        }
        if let Some(n) = number {
            end(n);
        }
        true
    }

    fn run() {
        loop {
            let next = QUEUE.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
            let Some(title) = next else {
                RUNNING.store(false, Ordering::Release);
                // One pushed in between starts no runner of its own: take it.
                if QUEUE.lock().unwrap_or_else(|e| e.into_inner()).is_empty() || RUNNING.swap(true, Ordering::AcqRel) {
                    return;
                }
                continue;
            };
            while !free() {
                std::thread::sleep(Duration::from_millis(200));
            }
            if !tell(&title) {
                // The menu came in its way: again, first, once it is closed.
                QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push_front(title);
            }
            std::thread::sleep(BETWEEN);
        }
    }
}

/// Lines a plain panel shows at once.
const PLAIN_LINES: usize = 16;

/// The screen as one of the layer's plain panels.
fn plain(screen: &Screen) -> Panel {
    let span = |column: u16, text: &str, tone: Tone| Span { column, text: text.to_owned(), tone };
    let row = |band: Band, spans: Vec<Span>| Row { band, spans };
    let tab = screen.tabs.get(screen.tab).map_or("", |t| t.name.as_str());
    let head = format!("< {tab} >  {}/{}", screen.tab + 1, screen.tabs.len());
    let mut rows = vec![row(Band::Title, vec![span(1, &screen.title, Tone::Heading), span(40, &head, Tone::Value)])];
    let top = (screen.at + 1).saturating_sub(PLAIN_LINES);
    for slot in 0..PLAIN_LINES {
        let spans = screen.lines.get(top + slot).map_or_else(Vec::new, |line| {
            if line.header {
                return vec![span(1, &line.label, Tone::Heading)];
            }
            let value = if line.choosing { format!("< {} >", line.value) } else { line.value.clone() };
            vec![span(2, &line.label, Tone::Text), span(42, &value, Tone::Value), span(68, &line.seal, line.tone)]
        });
        rows.push(row(if top + slot == screen.at { Band::Selected } else { Band::Plain }, spans));
    }
    rows.push(row(Band::Rule, Vec::new()));
    if let Some(line) = screen.lines.get(screen.at) {
        rows.push(row(Band::Plain, vec![span(1, &line.about, Tone::Text)]));
        rows.push(row(Band::Plain, vec![span(1, &line.status, Tone::Dim)]));
    }
    if let Some((note, tone)) = &screen.note {
        rows.push(row(Band::Plain, vec![span(1, note, *tone)]));
    }
    rows.push(row(Band::Plain, vec![span(1, &screen.hints, Tone::Dim)]));
    Panel { columns: 96, rows }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// One test at a time has the shown screen.
    static ONE: Mutex<()> = Mutex::new(());

    #[test]
    fn the_notice_never_covers_the_menu_nor_comes_back_over_it() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        hide();
        let first = hint::step(None, 0.5).unwrap();
        let second = hint::step(Some(first), 1.0).unwrap();
        assert!(hint::step(Some(first), 1.0).is_none());
        show(screen(3, 1));
        assert!(hint::step(Some(second), 0.5).is_none());
        assert!(hint::step(None, 0.5).is_none());
        hint::end(second);
        assert!(matches!(&*SCREEN.lock().unwrap(), Some((_, Shown::Menu(_)))));
        hide();
        assert!(hint::step(Some(second), 0.5).is_none());
    }

    /// A screen of `n` lines with the cursor at `at`.
    pub(crate) fn compact(right: bool) -> Compact {
        let line = |label: &str, value: &str, tone: Tone, header: bool| CompactLine {
            label: label.into(),
            value: value.into(),
            tone,
            header,
        };
        Compact {
            title: "FAVELA · Mods".into(),
            search: "car".into(),
            count: "7 / 59".into(),
            lines: vec![
                line("★ Favoritos", "", Tone::Heading, true),
                line("Carro indestrutível", "Desligado", Tone::Now, false),
                line("Consertar o veículo", "fazer", Tone::Now, false),
                line("Veículo", "‹ banshee ›", Tone::Now, false),
                line("Trocar o carro", "‹ rhino ›", Tone::Now, false),
                line("Carro sem gravidade", "Ligado", Tone::Now, false),
                line("Pulo do carro", "fazer", Tone::Now, false),
                line("Desvirar o carro", "fazer", Tone::Now, false),
            ],
            at: 2,
            right,
            focused: true,
            footer: "F4 fecha · Esc volta ao jogo · ↑↓ ←→ Enter".into(),
            status: Some(("✓ Consertar o veículo: feito".into(), Tone::Now)),
        }
    }

    #[test]
    fn the_small_window_never_covers_the_menu() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        hide();
        show_compact(compact(false));
        assert!(matches!(SCREEN.lock().unwrap().as_ref(), Some((_, Shown::Compact(_)))));
        show(screen(3, 1));
        show_compact(compact(true));
        assert!(matches!(SCREEN.lock().unwrap().as_ref(), Some((_, Shown::Menu(_)))), "the menu stays");
        hide_compact();
        assert!(SCREEN.lock().unwrap().is_some(), "hiding the window leaves the menu");
        hide();
        show_compact(compact(true));
        hide_compact();
        assert!(SCREEN.lock().unwrap().is_none());
        assert!(plain_compact(&compact(false)).rows.len() > PLAIN_LINES);
    }

    pub(crate) fn screen(n: usize, at: usize) -> Screen {
        let line = |i: usize| Line {
            label: format!("Geração de quadros {i}"),
            value: "qualidade".into(),
            choosing: i == at,
            about: "Quadros criados entre os do jogo: 2x, 3x ou 4x. Precisa do DLSS ou do FSR ligado.".into(),
            status: "DLSS funcionando.".into(),
            seal: "na hora".into(),
            tone: Tone::Now,
            header: false,
            mark: None,
        };
        Screen {
            title: "Ajustes no jogo".into(),
            tabs: [
                ("Mods", Icon::Mods),
                ("Controle", Icon::Controle),
                ("Mecânicas", Icon::Mechanics),
                ("NVIDIA e DLSS", Icon::Upscaling),
                ("Imagem", Icon::Image),
                ("Luz e sombras", Icon::Light),
                ("Geometria", Icon::Geometry),
                ("Texturas", Icon::Textures),
                ("Água e efeitos", Icon::Water),
                ("Ray tracing", Icon::RayTracing),
                ("Desempenho", Icon::Speed),
                ("Tela e FPS", Icon::Screen),
            ]
            .map(|(name, icon)| Tab { name: name.into(), icon, marks: Vec::new() })
            .into(),
            tab: 3,
            lines: (0..n).map(line).collect(),
            at,
            note: Some(("Reiniciar agora? F12 ou △ de novo confirma.".into(), Tone::Later)),
            hints: "↑↓ mover    ←→ mudar    F12 ou △ reiniciar    Esc ou ○ fechar".into(),
        }
    }

    /// The tab of the mods, as the menu opens: some on, some waiting.
    pub(crate) fn mods_screen() -> Screen {
        let line = |label: &str, value: &str, about: &str, status: &str, tone: Tone| Line {
            label: label.into(),
            value: value.into(),
            choosing: false,
            about: about.into(),
            status: status.into(),
            seal: String::new(),
            tone,
            header: false,
            mark: None,
        };
        let ready = "Pronto.";
        let mut s = screen(0, 1);
        s.title = "Mods do modo história".into();
        s.tab = 0;
        s.lines = vec![
            line("Curar", "fazer", "Devolve toda a vida ao personagem.", ready, Tone::Now),
            line("Invencível", "ligado", "Tiros, fogo, explosões e quedas não tiram vida. Mortes de roteiro ainda valem.", ready, Tone::Now),
            line("Munição infinita", "ligado", "A arma não gasta balas nem pede recarga.", ready, Tone::Now),
            line("Fôlego infinito", "desligado", "Correr e nadar não cansam.", ready, Tone::Now),
            line("Corrida rápida", "desligado", "O personagem corre uma vez e meia mais rápido.", ready, Tone::Now),
            line("Limpar procurado", "fazer", "Tira todas as estrelas agora.", ready, Tone::Now),
            line("Nunca procurado", "desligado", "A polícia não ganha estrelas. Uma missão pode ligar de novo.", ready, Tone::Now),
            line("Avançar a hora", "fazer", "Passa para a manhã, o meio-dia, o entardecer ou a meia-noite.", ready, Tone::Now),
            line("Câmera lenta", "desligado", "O mundo anda a um terço da velocidade.", ready, Tone::Now),
            line("Consertar o veículo", "fazer", "Conserta e limpa o veículo em que você está.", "Este jogo não é a versão 1.0.2.1: função desligada.", Tone::Fixed),
            line("Próximo clima", "fazer", "Passa para o próximo tipo de clima e o mantém. Pode atrapalhar uma missão em andamento.", ready, Tone::Now),
            line("Clima natural", "fazer", "Solta o clima preso: o ciclo do próprio jogo volta a valer.", ready, Tone::Now),
            line("Sem trânsito", "desligado", "Não entram carros novos nas ruas. Pode atrapalhar uma missão que precise de trânsito.", ready, Tone::Now),
            line("Limpar a área", "fazer", "Tira até 30 carros e 10 pessoas a até 60 m. Pode atrapalhar uma missão em andamento.", ready, Tone::Now),
            line("Gerar veículo", "fazer", "Põe um veículo à sua frente, um modelo diferente a cada aperto.", ready, Tone::Now),
            line("Dar armas", "fazer", "Dá um conjunto de armas com munição. Elas ficam no save.", ready, Tone::Now),
            line("Ir ao marcador", "fazer", "Leva você, a pé, até o marcador do mapa. Pode fazer falhar uma missão.", ready, Tone::Now),
            line("Pular a cena", "fazer", "Pula a cena que está passando, só onde o próprio jogo deixa pular.", ready, Tone::Now),
        ];
        // (a group's name on top, as the tab has them)
        s.lines.insert(0, Line { header: true, ..line("★ Favoritos", "", "", "", Tone::Heading) });
        s.at = 2;
        s.note = None;
        s.hints = "↑↓ mover    ✕ ligar ou fazer    □ desligar tudo    L1/R1 aba    ○ fechar".into();
        s
    }

    /// The NVIDIA e DLSS tab with the marks of whose each option is (13/12):
    /// with DLSS, or with FSR (the mode, the sharpening and frame generation
    /// follow the upscaler and the generator).
    pub(crate) fn marks_screen(fsr: bool) -> Screen {
        let up = if fsr { Mark::Amd } else { Mark::Nvidia };
        let line = |label: &str, value: &str, mark: Option<Mark>| Line {
            label: label.into(),
            value: value.into(),
            choosing: false,
            about: String::new(),
            status: String::new(),
            seal: "na hora".into(),
            tone: Tone::Now,
            header: false,
            mark,
        };
        let mut s = screen(0, 0);
        s.title = "Ajustes no jogo".into();
        for (tab, marks) in s.tabs.iter_mut().zip([
            vec![],
            vec![Mark::PlayStation, Mark::Xbox],
            vec![],
            vec![Mark::Nvidia, Mark::Amd],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![Mark::Xbox],
            vec![Mark::Pc],
        ]) {
            tab.marks = marks;
        }
        s.tab = 3;
        s.lines = vec![
            line("Ampliação da imagem", if fsr { "FSR" } else { "DLSS" }, Some(up)),
            line("Modo do DLSS / FSR", "qualidade", Some(up)),
            line("Nitidez", "desligada", Some(up)),
            line("Geração de quadros", "2x", Some(up)),
            line("Gerador de quadros", if fsr { "FSR" } else { "DLSS" }, Some(up)),
            line("DLSS 5", "desligado", Some(Mark::Nvidia)),
            line("NVIDIA Reflex", "ligado + turbo", Some(Mark::Nvidia)),
            line("Reflex 2 (Frame Warp)", "desligado", Some(Mark::Nvidia)),
            line("AMD Anti-Lag 2", "desligado", Some(Mark::Amd)),
            line("Console", "Xbox Series X", Some(Mark::Xbox)),
            line("Modo de tela", "sem borda", Some(Mark::Pc)),
            line("Exposição", "0,0 EV", None),
        ];
        s.at = 1;
        s.note = None;
        s.hints = "↑↓ mover    ←→ mudar (aplica sozinho)    L1/R1 aba    ○ fechar".into();
        s
    }

    /// The Imagem tab with the graphics preset on top (13/12), as the F10 menu
    /// has it: the launcher's names and the marks of the presets.
    pub(crate) fn preset_screen() -> Screen {
        let mut s = marks_screen(false);
        let line = |label: &str, value: &str, mark: Option<Mark>, seal: &str| Line {
            label: label.into(),
            value: value.into(),
            choosing: false,
            about: String::new(),
            status: String::new(),
            seal: seal.into(),
            tone: Tone::Now,
            header: false,
            mark,
        };
        s.tab = 4;
        s.lines = vec![
            Line {
                about: "Xbox 360, Xbox One, Xbox Series S, Xbox Series X Médio, Xbox Series X Alto, PS5 Pro ou PC. Muda as opções de qualidade de uma vez; Personalizado quando alguma não bate.".into(),
                tone: Tone::Later,
                ..line("Predefinição gráfica", "Xbox Series X Alto", Some(Mark::Xbox), "na hora, refaz a imagem")
            },
            line("Exposição", "0,0 EV", None, "na hora"),
            line("Gama", "padrão", None, "na hora"),
            line("Escala de render (do jogo)", "padrão", None, "na hora, refaz a imagem"),
            line("Antisserrilhado temporal", "padrão", None, "na hora, refaz a imagem"),
            line("Desfoque de movimento", "padrão", None, "na hora, refaz a imagem"),
        ];
        s.at = 0;
        s
    }

    #[test]
    fn every_mark_is_a_white_picture_64_high() {
        for (at, bytes) in MARKS.iter().enumerate() {
            let p = look::png(bytes.to_vec()).unwrap_or_else(|| panic!("mark {at} is a picture"));
            assert_eq!(p.size.1, 64, "mark {at}");
            assert!(p.size.0 >= 32 && p.size.0 <= 320, "mark {at}: {:?}", p.size);
            // White (premultiplied: each colour the alpha, but for the rounding of the edges) where it is drawn.
            assert!(p.rgba.chunks_exact(4).all(|px| px[..3].iter().all(|c| c.abs_diff(px[3]) <= 3)), "mark {at} is not white");
            assert!(p.rgba.chunks_exact(4).any(|px| px[3] == 255) && p.rgba.chunks_exact(4).any(|px| px[3] == 0), "mark {at}");
        }
    }

    #[test]
    fn the_plain_panel_keeps_the_chosen_line_in_sight() {
        for at in [0, 3, PLAIN_LINES, 39] {
            let panel = plain(&screen(40, at));
            let chosen: Vec<_> = panel.rows.iter().filter(|r| r.band == Band::Selected).collect();
            assert_eq!(chosen.len(), 1);
            assert_eq!(chosen[0].spans[0].text, format!("Geração de quadros {at}"));
        }
        // A tab with nothing in it is a panel all the same.
        assert!(!plain(&Screen { lines: Vec::new(), at: 0, ..screen(0, 0) }).rows.is_empty());
    }
}
