//! The notice of an unlocked trophy: a card at the right side near the top with the achievement's picture and a cup on its corner, "achievement
//! unlocked", its name and what it is for, as in the FAVELA's older engine (`larp-gpu/src/menu/look.rs`, `paint_toast_on`, GPL-3.0-or-later). When it
//! comes and goes is here; its place and how it moves is [`super::cartao`]'s.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tequila_overlay::overlay::trophy::Look;
pub(crate) use tequila_overlay::overlay::trophy::Notice;

use super::cartao::{self, Pose};
use super::page::*;
use super::{Event, Pane, lock, paint, tell};

/// How long it is seen whole; the rarest, once in a player's life, longer.
const STAYS: Duration = Duration::from_secs(5);
const STAYS_SPECIAL: Duration = Duration::from_secs(9);
/// Between one and the next.
const BETWEEN: Duration = Duration::from_millis(600);
/// So many may wait; what comes then is only in the log.
const MOST: usize = 16;

/// What is done as one appears: its sound.
type With = Box<dyn FnOnce() + Send>;

static WAITING: Mutex<VecDeque<(Notice, With)>> = Mutex::new(VecDeque::new());

/// Shows it as soon as those before it have been seen, and does `with` then. From any thread; it does not wait.
pub(crate) fn show(notice: Notice, with: impl FnOnce() + Send + 'static) {
    tracing::info!("trophy: {}: {}, {} {}", notice.heading, notice.name, notice.worth, notice.unit);
    let mut waiting = lock(&WAITING);
    if waiting.len() < MOST {
        waiting.push_back((notice, Box::new(with)));
        drop(waiting);
        tell(Event::Changed);
    }
}

/// All of them are got: it is worth no points of its own.
fn special(notice: &Notice) -> bool {
    notice.rich && (notice.worth.is_empty() || notice.unit == "%")
}

/// What it looks like, and how many texels a point of that has.
fn page(notice: &Notice, picture: [u32; 2]) -> (Page, f32) {
    const PAD: f32 = 12.0;
    const GAP: f32 = 18.0;
    const PICTURE: [f32; 2] = [128.0, 72.0];
    let special = special(notice);
    let accent = if special { PLATINUM } else { ACCENT };
    let s = cartao::point(picture) * asked_size();
    let most = (picture[0] as f32 / s - PICTURE[0] - GAP - 2.0 * PAD - 32.0).clamp(1.0, 420.0);
    let says = if notice.worth.is_empty() { notice.heading.clone() } else { format!("{}  \u{b7}  {} {}", notice.heading, notice.worth, notice.unit) };
    let title = if special { 23.0 } else { 20.0 };
    // (Two lines at the most, but for the first one.)
    let lines = [(says.as_str(), 13.5, 1.0, accent), (notice.name.trim(), title, 2.0, TEXT), (notice.about.trim(), 13.5, 2.0, QUIET)];
    let lines: Vec<_> = lines
        .into_iter()
        .filter(|line| !line.0.is_empty())
        .map(|(text, em, rows, colour)| {
            let one = paint::room("Ay", em * s, false, 1e4)[1];
            let [w, h] = if rows > 1.0 { paint::room(text, em * s, false, most * s) } else { [paint::width(text, em * s, false), one] };
            (text, em, colour, rows > 1.0, [(w / s).ceil().min(most) + 2.0, h.min(rows * one) / s + 1.0])
        })
        .collect();
    let wide = lines.iter().map(|line| line.4[0]).fold(0.0, f32::max);
    let high = lines.iter().map(|line| line.4[1]).sum::<f32>() + 2.0 * lines.len().saturating_sub(1) as f32;
    let size = [PICTURE[0] + GAP + wide + 2.0 * PAD + 10.0, PICTURE[1].max(high) + 2.0 * PAD];
    let mut p = Page::wide(size[0]);
    p.more(size[1]);
    p.covers = 0.93;
    p.frame = Frame { round: 18.0, wide: if special { 2.0 } else { 1.5 }, colour: accent, hides: 0.7 };
    if special {
        p.marks.push(Mark::Round { at: [5.0; 2], size: size.map(|n| n - 10.0), round: 13.0, colour: accent, hides: 0.35, line: Some(1.0) });
        for (x, y, r) in [(-26.0, 22.0, 7.0), (-44.0, 15.0, 3.5), (-19.0, 40.0, 3.0)] {
            cartao::spark(&mut p, [size[0] + x, y], r, accent);
        }
    }
    let at = [PAD, (size[1] - PICTURE[1]) / 2.0];
    let far = [at[0] + PICTURE[0], at[1] + PICTURE[1]];
    match &notice.picture {
        Some(photo) => p.marks.push(Mark::Photo { at, size: PICTURE, round: 9.0, photo: Photo(photo.clone()) }),
        None => p.round(at, PICTURE, 9.0, CHOSEN),
    }
    p.marks.push(Mark::Round { at, size: PICTURE, round: 9.0, colour: accent, hides: 0.45, line: Some(1.0) });
    match (&notice.picture, special) {
        // (The picture of the rarest is of a cup.)
        (Some(_), true) => {}
        (Some(_), false) => cartao::cup(&mut p, far.map(|n| n - 10.0), 34.0, accent),
        (None, _) => cartao::cup(&mut p, [0, 1].map(|i| (at[i] + far[i]) / 2.0), 52.0, accent),
    }
    let (x, mut y) = (far[0] + GAP, (size[1] - high) / 2.0);
    for (text, em, colour, wrap, room) in lines {
        let how = How::of(colour).em(em);
        p.words([x, y], [room[0], room[1]], text, if wrap { how.wrap() } else { how });
        y += room[1] + 2.0;
    }
    (p, cartao::point_for(picture, size[0]).min(s))
}

/// `LARP_ACHIEVEMENT_SIZE`: `small` or `large` for another size.
fn asked_size() -> f32 {
    match std::env::var("LARP_ACHIEVEMENT_SIZE").as_deref() {
        Ok("small") => 0.85,
        Ok("large") => 1.25,
        _ => 1.0,
    }
}

/// `LARP_ACHIEVEMENT_PLACE`: the player wants it elsewhere than at the right near the top.
fn elsewhere() -> bool {
    std::env::var("LARP_ACHIEVEMENT_PLACE").is_ok_and(|place| !place.trim().is_empty())
}

struct Seen {
    card: Arc<Pane>,
    /// How long it has been seen, and when that was counted last.
    t: Duration,
    last: Instant,
    whole: Duration,
    fades: bool,
}

impl Seen {
    fn pose(&self) -> Pose {
        cartao::pose(self.t, self.whole, self.fades)
    }
}

/// The one that is seen.
#[derive(Default)]
pub(super) struct Trophies {
    now: Option<Seen>,
    /// How it was laid over the picture last, where, and that; whether the menu hid it.
    laid: Option<(Pose, [u32; 2], Option<Arc<Pane>>)>,
    hidden: bool,
    /// No other comes before.
    not_before: Option<Instant>,
}

impl Trophies {
    /// How soon it wants to be looked at again.
    pub(super) fn soon(&self) -> Option<Duration> {
        self.now.as_ref().map(|seen| if cartao::rests(seen.t, seen.whole) { (cartao::COMES + seen.whole - seen.t).max(Duration::from_millis(1)) } else { cartao::MOVES })
    }

    /// Goes on with it, for a picture of this size; `behind`: the menu is open, and it waits. Whether it looks any different now.
    pub(super) fn turn(&mut self, picture: [u32; 2], behind: bool, now: Instant) -> bool {
        // (Without a picture nobody would see it.)
        if picture[0] == 0 {
            return false;
        }
        if self.now.is_none() && !behind && self.not_before.is_none_or(|at| now >= at) {
            let next = lock(&WAITING).pop_front();
            self.now = next.and_then(|(notice, with)| {
                // (That takes a moment, which is not to be missing at its beginning.)
                let began = Instant::now();
                let (page, s) = page(&notice, picture);
                let painted = paint::paint(&page, s).inspect_err(|why| tracing::warn!("trophy: {why}")).ok();
                with();
                let (size, texels) = painted?;
                let whole = if special(&notice) { STAYS_SPECIAL } else { STAYS };
                let card = Arc::new(Pane { at: [0, 0], size, texels });
                Some(Seen { card, t: Duration::ZERO, last: now + began.elapsed(), whole, fades: cartao::between() || elsewhere() })
            });
            self.laid = None;
        }
        let Some(seen) = &mut self.now else { return false };
        let passed = now.saturating_duration_since(seen.last);
        seen.last = seen.last.max(now);
        if behind {
            return !std::mem::replace(&mut self.hidden, true);
        }
        let hidden = std::mem::take(&mut self.hidden);
        seen.t += passed;
        if seen.t >= cartao::lasts(seen.whole) {
            (self.now, self.laid) = (None, None);
            self.not_before = now.checked_add(BETWEEN);
            return true;
        }
        hidden || self.laid.as_ref().is_none_or(|laid| laid.0 != seen.pose())
    }

    /// It where the player wants it, next to what is there already.
    pub(super) fn pane(&mut self, others: &[Arc<Pane>], picture: [u32; 2]) -> Option<Arc<Pane>> {
        let seen = self.now.as_ref().filter(|_| !self.hidden)?;
        let others: Vec<_> = others.iter().map(|o| [o.at[0], o.at[1], o.size[0], o.size[1]]).collect();
        let (pose, size) = (seen.pose(), seen.card.size);
        let at = if elsewhere() { Look::chosen().at(picture, size, &others) } else { None }.unwrap_or_else(|| cartao::place(picture, size, &others));
        if let Some((p, a, pane)) = &self.laid
            && (*p, *a) == (pose, at)
        {
            return pane.clone();
        }
        let pane = cartao::seen(&seen.card, at, pose, picture);
        self.laid = Some((pose, at, pane.clone()));
        pane
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(name: &str) -> Notice {
        Notice { heading: "Trophy unlocked".into(), name: name.into(), worth: "5".into(), unit: "G".into(), ..Notice::default() }
    }

    #[test]
    fn one_after_the_other_and_none_behind_the_menu() {
        static HEARD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let heard = || HEARD.load(std::sync::atomic::Ordering::Relaxed);
        let one = |name: &str| -> (Notice, With) { (of(name), Box::new(|| _ = HEARD.fetch_add(1, std::sync::atomic::Ordering::Relaxed))) };
        lock(&WAITING).extend([one("first"), one("second")]);
        let (mut trophies, picture) = (Trophies::default(), [1920, 1080]);
        let begins = Instant::now();
        assert!(!trophies.turn([0, 0], false, begins) && !trophies.turn(picture, true, begins) && trophies.soon().is_none());
        assert!(trophies.turn(picture, false, begins) && trophies.soon() == Some(cartao::MOVES) && heard() == 1);
        // (It was painted meanwhile, which may take longer here than it takes to come.)
        let t = begins + Duration::from_secs(1);
        trophies.now.as_mut().unwrap().last = t;
        assert!(trophies.turn(picture, false, t + Duration::from_secs(1)));
        let pane = trophies.pane(&[], picture).unwrap();
        assert!(pane.at[0] > 960 && pane.at[0] + pane.size[0] < 1920 && pane.at[1] == 119, "{:?}", pane.at);
        assert_eq!(pane.texels.len(), (pane.size[0] * pane.size[1]) as usize);
        // Nothing moves for a while, so it is not made again; and it makes room for a panel at the same place.
        assert!(!trophies.turn(picture, false, t + Duration::from_millis(1100)) && trophies.soon() > Some(cartao::MOVES));
        assert!(Arc::ptr_eq(&pane, &trophies.pane(&[], picture).unwrap()));
        let bar = Arc::new(Pane { at: [1500, 100], size: [320, 60], texels: Vec::new() });
        assert_eq!(trophies.pane(&[bar], picture).unwrap().at[1], 176);
        // The menu hides it, and no time passes for it meanwhile.
        assert!(trophies.turn(picture, true, t + Duration::from_millis(1200)) && trophies.pane(&[], picture).is_none());
        assert!(!trophies.turn(picture, true, t + Duration::from_secs(60)));
        assert!(trophies.turn(picture, false, t + Duration::from_secs(60)) && trophies.pane(&[], picture).is_some());
        // It ends, and the next one comes.
        assert!(trophies.turn(picture, false, t + Duration::from_secs(70)) && trophies.now.is_none());
        assert!(!trophies.turn(picture, false, t + Duration::from_secs(70)), "a moment between them");
        assert!(trophies.turn(picture, false, t + Duration::from_secs(71)) && trophies.now.is_some());
        assert!(lock(&WAITING).is_empty() && heard() == 2);
    }

    #[test]
    fn the_card_says_all_of_it_and_fits_every_picture() {
        let long = Notice { about: "what it is for, in so many words that they go on in the next line and in the one after that ".repeat(3), rich: true, ..of("A name") };
        for picture in [[1280, 720], [1280, 800], [1920, 1080], [2560, 1440], [3840, 2160], [3440, 1440]] {
            for notice in [&of("A name"), &long, &Notice { worth: String::new(), rich: true, ..of("All of them") }] {
                let (page, s) = page(notice, picture);
                let text = page.text().join("|");
                assert!(text.contains(&notice.name) && text.contains("Trophy unlocked"), "{text}");
                let (size, _) = paint::paint(&page, s).unwrap();
                assert!(size[0] < picture[0] * 6 / 10 && size[1] < picture[1] / 4, "{size:?} of {picture:?}");
            }
        }
        assert!(special(&Notice { worth: String::new(), rich: true, ..of("a") }) && !special(&Notice { rich: true, ..of("a") }) && !special(&of("a")));
    }

    #[test]
    fn retrato_das_conquistas() {
        use crate::panels::retratos::{TELAS, grava, nas_duas};
        use tequila_overlay::overlay::trophy::Picture;
        nas_duas(|lingua| {
            let (w, h) = (128u32, 72u32);
            let desenho = Arc::new(Picture { size: [w, h], pixels: (0..w * h).map(|i| [(60 + i % w) as u8, (40 + i / w) as u8, 90, 255]).collect() });
            let texto = |chave: &str| crate::achievements::text(chave);
            let uma = |i: usize| Notice {
                heading: if lingua == "en" { "Achievement unlocked" } else { "Conquista desbloqueada" }.to_owned(),
                name: texto(&format!("achievements.{i:02}.name")),
                about: texto(&format!("achievements.{i:02}.desc")),
                worth: "20".into(),
                unit: if lingua == "en" { "points" } else { "pontos" }.into(),
                ..Notice::default()
            };
            for (nome, notice) in [("com-figura", Notice { picture: Some(desenho.clone()), ..uma(2) }), ("sem-figura", uma(3)), ("todas", Notice { worth: String::new(), rich: true, ..uma(1) })] {
                for picture in TELAS.into_iter().take(if nome == "com-figura" { 4 } else { 1 }) {
                    let mut trophies = Trophies::default();
                    lock(&WAITING).push_back((notice.clone(), Box::new(|| {})));
                    let t = Instant::now();
                    trophies.turn(picture, false, t);
                    trophies.now.as_mut().unwrap().last = t + Duration::from_secs(1);
                    trophies.turn(picture, false, t + Duration::from_secs(2));
                    let pane = trophies.pane(&[], picture).unwrap();
                    grava(&format!("conquista-{nome}-{lingua}"), picture, &[&pane]);
                }
            }
        });
    }
}
