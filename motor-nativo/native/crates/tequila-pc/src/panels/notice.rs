//! Words that come over the picture by themselves for a few seconds: a picture taken, what a key did. (A trophy has its own: [`super::trophy`].)
//!
//! They look as in the FAVELA's older engine (`larp-gpu/src/menu/look.rs`, `paint_other`, GPL-3.0-or-later): a pill at the right side near the top, a
//! round badge, a small line and what it says; [`super::cartao`] has its place and how it comes and goes.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::cartao::{self, Badge, Pose};
use super::page::*;
use super::{Event, Pane, lock, paint, tell};

/// How long each is seen whole: it answers what the player did. What is longer to read stays longer.
const STAYS: Duration = Duration::from_millis(2500);
const A_LETTER: Duration = Duration::from_millis(60);
const MOST_STAYS: Duration = Duration::from_secs(7);
/// How long what a key just did is.
const BRIEF: Duration = Duration::from_millis(1800);
/// So many may wait; what comes then is only in the log.
const MOST: usize = 16;

/// What one says: a line in small letters, and what it is about.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Notice {
    /// (Nothing: only the text, and for a shorter time.)
    head: String,
    text: String,
    badge: Badge,
}

impl Notice {
    fn stays(&self) -> Duration {
        if self.head.is_empty() { BRIEF } else { (A_LETTER * self.text.chars().count() as u32).clamp(STAYS, MOST_STAYS) }
    }
}

static WAITING: Mutex<VecDeque<Notice>> = Mutex::new(VecDeque::new());
static AT_ONCE: Mutex<Option<Notice>> = Mutex::new(None);
/// A line that stays while nothing else is said, until it is taken away: the free camera's keys. (A picture taken there has no panel of ours on
/// it. From Xiaohu 4.3.0, GPL-3.0-or-later.)
static STRIP: Mutex<Option<String>> = Mutex::new(None);

/// Shows `line` wherever no other words are seen, from now until `None` takes it away. From any thread.
pub(crate) fn strip(line: Option<String>) {
    *lock(&STRIP) = line;
    tell(Event::Changed);
}

/// What is drawn on the badge of what the program says under this heading (as it has it, in English).
fn badge_of(head: &str, text: &str) -> Badge {
    match head {
        "Screenshot" | "Photo" | "Photo saved" => if text.starts_with("not ") { Badge::Warning } else { Badge::Camera },
        "Memory" | "Graphics memory" | "Graphics driver" | "Path Tracing" | "Path Tracing is not running" | "settings.ini was not read" => Badge::Warning,
        _ if head.ends_with(" is off now") => Badge::Warning,
        _ => Badge::Info,
    }
}

/// Shows it as soon as those before it have been seen. From any thread; it does not wait.
pub(crate) fn show(head: impl Into<String>, text: impl Into<String>) {
    let (head, text) = (head.into(), text.into());
    let badge = badge_of(&head, &text);
    waits(head, text, badge);
}

/// ... with the flag of a marked moment.
pub(super) fn marked(head: String, text: String) {
    waits(head, text, Badge::Flag);
}

fn waits(head: String, text: String, badge: Badge) {
    tracing::info!("notice: {head}: {text}");
    let notice = Notice { head: said(&head), text: said(&text), badge };
    let mut waiting = lock(&WAITING);
    if waiting.len() < MOST {
        waiting.push_back(notice);
        drop(waiting);
        tell(Event::Changed);
    }
}

/// What only notices say (the rest is with the menu's sentences), in Portuguese: how it begins and ends, `{}` being what stands between, which stays as it is.
const PORTUGUESE: [(&str, &str); 12] = [
    ("not taken: {}", "n\u{e3}o foi tirada: {}"),
    ("not saved: {}", "n\u{e3}o foi guardada: {}"),
    ("Benchmark", "Teste de desempenho"),
    ("settings.ini was not read", "As configura\u{e7}\u{f5}es n\u{e3}o foram lidas"),
    ("Nothing in it counts until the next start. The log says why.", "Nada do settings.ini vale at\u{e9} a pr\u{f3}xima abertura. O registro diz por qu\u{ea}."),
    ("{} is off now", "{}: desligado"),
    ("The last run ended because of it. F10 has the switch.", "O jogo fechou por causa disso da \u{fa}ltima vez. Para ligar de novo, use o F10."),
    ("Previous {} setting reverted", "Ajuste desfeito: {}"),
    ("The previous run ended before it was proven. Restored: {}.", "A \u{fa}ltima partida fechou antes de mostrar imagem com ele. Voltou para: {}."),
    ("Graphics memory", "Mem\u{f3}ria da placa"),
    (
        "Windows moved the game's memory off the graphics card. Restart the game: it then works around this.",
        "O Windows tirou a mem\u{f3}ria do jogo da placa de v\u{ed}deo. Feche e abra o jogo: ele passa a contornar isso.",
    ),
    ("It runs at {}: XMP or EXPO is off in the BIOS.", "Ela est\u{e1} a {}: o XMP ou EXPO est\u{e1} desligado na BIOS."),
];

fn in_portuguese(text: &str) -> Option<String> {
    PORTUGUESE.iter().find_map(|(english, own)| match english.split_once("{}") {
        None => (text == *english).then(|| (*own).to_owned()),
        Some((begins, ends)) => text.strip_prefix(begins)?.strip_suffix(ends).map(|what| own.replace("{}", &what.replace(" and is made for ", " e foi feita para ").replace("frame generation", "gera\u{e7}\u{e3}o de quadros").replace("upscaler", "amplia\u{e7}\u{e3}o"))),
    })
}

/// A sentence in the player's language, as far as there is one for it.
fn said(text: &str) -> String {
    // (Windows' number of a failure stands after its own words for it.)
    let text = text.split_once(" (os error ").map_or(text, |(says, _)| says);
    let of_the_menu = super::f1::said(text);
    if of_the_menu != text || !larp_core::i18n::language().starts_with("pt") {
        return of_the_menu;
    }
    in_portuguese(text).unwrap_or(of_the_menu)
}

/// Shows what a key just did, at once and in the place of what is seen: that comes again afterwards, unless it was one of these.
pub(crate) fn brief(text: &str) {
    tracing::info!("notice: {text}");
    *lock(&AT_ONCE) = Some(Notice { head: String::new(), text: said(text), badge: if text.contains(": ") { Badge::Info } else { Badge::Done } });
    tell(Event::Changed);
}

#[cfg(test)]
pub(super) fn take_brief() -> Option<String> {
    lock(&AT_ONCE).take().map(|notice| notice.text)
}

/// The one that is seen, since when, and whether it fades in its place.
struct Seen {
    notice: Notice,
    came: Instant,
    fades: bool,
}

impl Seen {
    fn new(notice: Notice, came: Instant) -> Seen {
        Seen { notice, came, fades: cartao::between() }
    }

    fn until(&self) -> Instant {
        self.came + cartao::lasts(self.notice.stays())
    }

    fn pose(&self, now: Instant) -> Pose {
        cartao::pose(now.saturating_duration_since(self.came), self.notice.stays(), self.fades)
    }
}

#[derive(Default)]
pub(super) struct Notices {
    now: Option<Seen>,
    /// The line that stays, as it was looked at last.
    strip: Option<String>,
    /// It as it was laid over the picture last: how, where, and for which painted one.
    laid: Option<(Pose, [u32; 2], Arc<Pane>, Option<Arc<Pane>>)>,
}

impl Notices {
    /// When it is to be looked at again.
    pub(super) fn next(&self, now: Instant) -> Option<Instant> {
        self.now.as_ref().map(|seen| {
            let whole = seen.notice.stays();
            if cartao::rests(now.saturating_duration_since(seen.came), whole) { seen.came + cartao::COMES + whole } else { now + cartao::MOVES }
        })
    }

    /// Goes on to the next one when it is time. Whether another is seen now, or none any more.
    pub(super) fn turn(&mut self, now: Instant) -> bool {
        let strip = lock(&STRIP).clone();
        let another_strip = std::mem::replace(&mut self.strip, strip) != self.strip;
        let at_once = lock(&AT_ONCE).take();
        let mut waiting = lock(&WAITING);
        if let Some(brief) = at_once {
            self.interrupt(brief, &mut waiting, now);
            return true;
        }
        self.turn_with(&mut waiting, now) || another_strip
    }

    fn interrupt(&mut self, brief: Notice, waiting: &mut VecDeque<Notice>, now: Instant) {
        let before = self.now.take().filter(|seen| now < seen.until());
        // (One key after the other: the pill is there already, only what it says is another.)
        let there = before.as_ref().is_some_and(|seen| seen.notice.head.is_empty());
        let mut seen = Seen::new(brief, now);
        if there && let Some(came) = now.checked_sub(cartao::COMES) {
            seen.came = came;
        }
        self.now = Some(seen);
        if let Some(seen) = before.filter(|seen| !seen.notice.head.is_empty()) {
            waiting.push_front(seen.notice);
        }
    }

    fn turn_with(&mut self, waiting: &mut VecDeque<Notice>, now: Instant) -> bool {
        if self.now.as_ref().is_some_and(|seen| now < seen.until()) {
            return false;
        }
        let before = self.now.take().is_some();
        self.now = waiting.pop_front().map(|notice| Seen::new(notice, now));
        before || self.now.is_some()
    }

    /// Whether it is seen another way than when it was laid last.
    pub(super) fn moves(&self, now: Instant) -> bool {
        self.now.as_ref().is_some_and(|seen| self.laid.as_ref().is_none_or(|laid| laid.0 != seen.pose(now)))
    }

    /// It as it lies over the picture now, beside `others`.
    pub(super) fn lay(&mut self, painted: Option<&Arc<Pane>>, others: &[Arc<Pane>], picture: [u32; 2], now: Instant) -> Option<Arc<Pane>> {
        let Some(card) = painted else {
            self.laid = None;
            return None;
        };
        // (The line that stays is just there.)
        let pose = self.now.as_ref().map_or(cartao::REST, |seen| seen.pose(now));
        let others: Vec<_> = others.iter().map(|o| [o.at[0], o.at[1], o.size[0], o.size[1]]).collect();
        let at = cartao::place(picture, card.size, &others);
        if let Some((p, a, of, pane)) = &self.laid
            && (*p, *a) == (pose, at)
            && Arc::ptr_eq(of, card)
        {
            return pane.clone();
        }
        let pane = cartao::seen(card, at, pose, picture);
        self.laid = Some((pose, at, card.clone(), pane.clone()));
        pane
    }

    /// What it looks like, and how many texels a point of that has.
    pub(super) fn page(&self, picture: [u32; 2]) -> Option<(Page, f32)> {
        const ACROSS: f32 = 52.0;
        let stays;
        let notice = match &self.now {
            Some(seen) => &seen.notice,
            None => {
                stays = Notice { head: String::new(), text: self.strip.clone()?, badge: Badge::Camera };
                &stays
            }
        };
        let s = cartao::point(picture);
        let most = (picture[0] as f32 / s * 0.5).max(160.0);
        let measured = |text: &str, em: f32| paint::room(text, em * s, false, most * s).map(|n| (n / s).ceil());
        let (head, text) = (measured(&notice.head, 14.0), measured(&notice.text, 19.0));
        let apart = if notice.head.is_empty() { 0.0 } else { 2.0 };
        // (A texel more: Windows' letters may lean out of what it says they take.)
        let words = [head[0].max(text[0]).min(most) + 2.0, head[1] + apart + text[1]];
        let size = [ACROSS + 16.0 + words[0] + 28.0, ACROSS.max(words[1]) + 20.0];
        let mut p = Page::wide(size[0]);
        p.more(size[1]);
        p.covers = 0.9;
        p.frame = Frame { round: size[1] / 2.0, wide: 1.5, colour: ACCENT, hides: 0.7 };
        let middle = [10.0 + ACROSS / 2.0, size[1] / 2.0];
        let colour = if notice.badge == Badge::Warning { WARN } else { ACCENT };
        cartao::badge(&mut p, notice.badge, middle, ACROSS, colour);
        let (x, y) = (middle[0] + ACROSS / 2.0 + 16.0, (size[1] - words[1]) / 2.0);
        if !notice.head.is_empty() {
            p.words([x, y], [words[0], head[1]], &*notice.head, How::of(QUIET).em(14.0));
        }
        p.words([x, y + head[1] + apart], [words[0], text[1] + 1.0], &*notice.text, How::of(TEXT).em(19.0).wrap());
        Some((p, cartao::point_for(picture, size[0]).min(s)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: [u32; 2] = [1920, 1080];

    fn of(head: &str, text: &str) -> Notice {
        Notice { head: head.into(), text: text.into(), badge: badge_of(head, text) }
    }

    fn says(notices: &Notices) -> Vec<String> {
        notices.page(PICTURE).unwrap().0.text().into_iter().map(str::to_owned).collect()
    }

    #[test]
    fn one_after_the_other_each_for_its_time() {
        let mut waiting = VecDeque::from([of("head", "first"), of("head", "second")]);
        let (mut notices, t, all) = (Notices::default(), Instant::now(), cartao::lasts(STAYS));
        assert!(notices.page(PICTURE).is_none() && notices.next(t).is_none());
        assert!(notices.turn_with(&mut waiting, t));
        assert_eq!(says(&notices), ["head", "first"]);
        assert!(!notices.turn_with(&mut waiting, t + all / 2));
        assert_eq!(notices.next(t + all / 2), Some(t + cartao::COMES + STAYS), "nothing moves until it goes");
        assert!(notices.turn_with(&mut waiting, t + all));
        assert_eq!(says(&notices), ["head", "second"]);
        assert!(notices.turn_with(&mut waiting, t + 2 * all));
        assert!(notices.page(PICTURE).is_none() && !notices.turn_with(&mut waiting, t + 3 * all));
        // What takes longer to read stays longer.
        assert!(of("head", &"long ".repeat(12)).stays() > STAYS && of("head", &"long ".repeat(99)).stays() == MOST_STAYS);
    }

    #[test]
    fn a_line_that_stays_is_seen_while_nothing_else_is_said() {
        let (mut notices, t) = (Notices { strip: Some("keys".into()), ..Default::default() }, Instant::now());
        assert_eq!(says(&notices), ["keys"]);
        // (It is there whole, and nothing of it moves.)
        let (page, s) = notices.page(PICTURE).unwrap();
        let (size, texels) = paint::paint(&page, s).unwrap();
        let card = Arc::new(Pane { at: [0, 0], size, texels });
        assert!(!notices.moves(t) && notices.next(t).is_none());
        assert_eq!(notices.lay(Some(&card), &[], PICTURE, t).unwrap().size, size);
        let mut waiting = VecDeque::from([of("head", "first")]);
        assert!(notices.turn_with(&mut waiting, t));
        assert_eq!(says(&notices), ["head", "first"]);
        assert!(notices.turn_with(&mut waiting, t + cartao::lasts(STAYS)));
        assert_eq!(says(&notices), ["keys"]);
        notices.strip = None;
        assert!(notices.page(PICTURE).is_none());
    }

    #[test]
    fn what_a_key_did_is_seen_at_once_and_the_last_of_it_only() {
        let mut waiting = VecDeque::from([of("head", "first")]);
        let (mut notices, t) = (Notices::default(), Instant::now() + cartao::COMES);
        notices.turn_with(&mut waiting, t);
        let at = t + STAYS / 2;
        notices.interrupt(of("", "on"), &mut waiting, at);
        notices.interrupt(of("", "off"), &mut waiting, at);
        assert_eq!(says(&notices), ["off"]);
        // (The second is in its place already.)
        assert!(!notices.turn_with(&mut waiting, at + BRIEF / 2));
        assert!(notices.turn_with(&mut waiting, at + BRIEF + cartao::GOES));
        assert_eq!(says(&notices), ["head", "first"]);
    }

    #[test]
    fn it_is_a_pill_at_the_right_that_fits_every_picture() {
        for picture in [[1280, 720], [1280, 800], PICTURE, [2560, 1440], [3840, 2160], [3440, 1440]] {
            for (head, text) in [("Photo saved", "a.png"), ("", "on"), ("Memory", &*"many words that go on ".repeat(9))] {
                let mut waiting = VecDeque::from([of(head, text)]);
                let (mut notices, t) = (Notices::default(), Instant::now());
                notices.turn_with(&mut waiting, t);
                notices.now.as_mut().unwrap().fades = false;
                let (page, s) = notices.page(picture).unwrap();
                let (size, texels) = paint::paint(&page, s).unwrap();
                assert!(size[0] < picture[0] && size[1] < picture[1] / 2, "{size:?} of {picture:?}");
                let card = Arc::new(Pane { at: [0, 0], size, texels });
                assert!(notices.lay(Some(&card), &[], picture, t).is_none() && !notices.moves(t), "it has yet to come in");
                let there = t + cartao::COMES;
                assert!(notices.moves(there));
                let pane = notices.lay(Some(&card), &[], picture, there).unwrap();
                assert!(pane.at[0] + size[0] < picture[0] && pane.size == size && !notices.moves(there + STAYS / 3));
                // Nothing is made again while it stays.
                assert!(Arc::ptr_eq(&pane, &notices.lay(Some(&card), &[], picture, there + STAYS / 3).unwrap()));
            }
        }
    }

    #[test]
    fn what_stands_between_the_words_stays() {
        assert_eq!(in_portuguese("not taken: no room").as_deref(), Some("n\u{e3}o foi tirada: no room"));
        assert_eq!(said("not taken: no room (os error 112)").split(": ").last(), Some("no room"));
        assert_eq!(in_portuguese("Ray Tracing is off now").as_deref(), Some("Ray Tracing: desligado"));
        assert_eq!(in_portuguese("Benchmark").as_deref(), Some("Teste de desempenho"));
        assert!(in_portuguese("Benchmarks").is_none() && PORTUGUESE.iter().all(|(english, own)| english.contains("{}") == own.contains("{}")));
    }

    #[test]
    fn each_has_its_badge() {
        assert_eq!([of("Photo saved", "a.png").badge, of("Screenshot", "not taken: why").badge, of("Benchmark", "x").badge], [Badge::Camera, Badge::Warning, Badge::Info]);
    }

    /// (Pictures of it: `super::super::retratos`.)
    #[test]
    fn retrato_dos_avisos() {
        use crate::panels::retratos::{TELAS, grava, nas_duas};
        nas_duas(|lingua| {
            let casos = [
                ("foto", "Photo saved", "FAVELA-2026-12-31-15-09-17.png"),
                ("sem-foto", "Screenshot", "not taken: There is not enough space on the disk. (os error 112)"),
                ("memoria", "Memory", "It runs at 4800 MT/s and is made for 6000: XMP or EXPO is off in the BIOS."),
                ("driver", "Graphics driver", "Its room for shaders is small. Start the game as administrator once."),
                ("desligado", "Ray Tracing is off now", "The last run ended because of it. F10 has the switch."),
                ("curto", "", "First person"),
            ];
            for (nome, head, text) in casos {
                for picture in TELAS.into_iter().take(if nome == "foto" { 4 } else { 1 }) {
                    let mut waiting = VecDeque::from([Notice { head: said(head), text: said(text), badge: badge_of(head, text) }]);
                    let (mut notices, t) = (Notices::default(), Instant::now());
                    notices.turn_with(&mut waiting, t);
                    notices.now.as_mut().unwrap().fades = false;
                    let (page, s) = notices.page(picture).unwrap();
                    let (size, texels) = paint::paint(&page, s).unwrap();
                    let card = Arc::new(Pane { at: [0, 0], size, texels });
                    let there = t + cartao::COMES;
                    notices.moves(there);
                    let pane = notices.lay(Some(&card), &[], picture, there).unwrap();
                    grava(&format!("aviso-{nome}-{lingua}"), picture, &[&pane]);
                    if nome == "foto" {
                        grava(&format!("aviso-{nome}-{lingua}-clara"), picture, &[&pane]);
                    }
                }
            }
        });
    }
}
