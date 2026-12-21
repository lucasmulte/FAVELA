//! Where a notice ([`super::toast`]) is on the screen at a moment: it slides
//! in from past the right edge, slowing down, a light passes over it once, it
//! stays, and it slides out to the right, speeding up.
//!
//! FAVELA (20/12/2026), our own code (GPL-3.0-or-later, as the rest of the
//! engine). The card is laid out once, at its place ([`Card`]); every picture
//! presented, the title's own and the generated ones alike, draws the same
//! triangles moved ([`Card::at`]) to where the clock ([`Clock`]) says they
//! are then. So the movement goes by time, not by frame, costs no layout, and
//! no generated picture is ever made from it (it is drawn after them).
//! With reduced motion (`menu_reduce_motion`) it is there, then it is not.
//!
//! FAVELA (20/12, the owner's choice after the game): while DLSS-G through
//! Streamline makes frames from the picture with the notice in, the notice
//! does not move: it fades in and out in its place, and no light passes over
//! it. DLSS-G bends letters that move (with the colour without the
//! interface and with the UI layer too), and pausing generation while it
//! slid (candidate 2) switched DLSS-G off and on twice for every notice.
//! `LARP_NOTICE_FG=1`: it slides anyway (letters bent); `LARP_NOTICE_PAUSE=1`:
//! it slides and generation waits while it does (candidate 2).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use egui::{Pos2, Rect, Vec2, pos2, vec2};

/// How long it takes to come in, and to go.
pub(super) const COMES: Duration = Duration::from_millis(600);
pub(super) const GOES: Duration = Duration::from_millis(400);
/// The light over it: when it starts after the card starts to come, and how
/// long it takes to pass.
const SHEEN_AT: f32 = 0.45;
const SHEEN_LASTS: f32 = 0.8;
/// How bright it is at its middle, of white (the shader's `STRENGTH`), and
/// its colour.
#[cfg(any(test, feature = "render-check"))]
pub(super) const SHEEN: [f32; 3] = [0.20, 0.186, 0.16];
/// How much it leans: pixels across for one down (the shader's too).
pub(super) const LEAN: f32 = 0.35;
/// Half its width, in points.
const SHEEN_WIDE: f32 = 34.0;
/// Kept free between the card and what it must not cover, and the output's
/// top and bottom, in points.
const GAP: f32 = 16.0;

/// Reduced motion (the menu's `menu_reduce_motion`).
static CALM: AtomicBool = AtomicBool::new(false);

pub(super) fn set_calm(on: bool) {
    CALM.store(on, Ordering::Relaxed);
}

/// Presents left for which the picture has a notice on its way, or had one in
/// the present before (for `LARP_NOTICE_PAUSE=1` alone).
static MOVING: AtomicU8 = AtomicU8::new(0);

/// How a notice comes and goes while DLSS-G makes frames from it: fading in
/// its place unless `LARP_NOTICE_FG=1` or `LARP_NOTICE_PAUSE=1` (sliding).
/// Read once.
fn fades_under_generation() -> bool {
    static FADES: OnceLock<bool> = OnceLock::new();
    *FADES.get_or_init(|| {
        let slides = larp_core::switch::on("LARP_NOTICE_FG") || pauses();
        if slides {
            tracing::info!(
                pause = pauses(),
                "notices: they slide with DLSS-G's frame generation too (LARP_NOTICE_FG / LARP_NOTICE_PAUSE), not fade in their place"
            );
        }
        !slides
    })
}

/// `LARP_NOTICE_PAUSE=1`: generation waits while a notice slides (DLSS-G off
/// and on twice a notice). Off by default. Read once.
fn pauses() -> bool {
    static PAUSES: OnceLock<bool> = OnceLock::new();
    *PAUSES.get_or_init(|| larp_core::switch::on("LARP_NOTICE_PAUSE"))
}

/// Whether frames are generated from the picture with the notice in, by
/// DLSS-G through Streamline, as the player asked (not its offs of a moment:
/// a menu, a load). Our own frame generation draws the notice in each
/// generated picture, so there it slides.
fn generated_from_it() -> bool {
    crate::slfg::live() && crate::dlssfg::sl_want() != crate::slfg::Want::Off
}

/// Whether generation waits for the picture about to be presented (asked once
/// a present): only with `LARP_NOTICE_PAUSE=1`, while a notice slides.
pub(super) fn moving() -> bool {
    pauses() && one_less(&MOVING)
}

/// Takes one of the presents `left`, if there is one.
fn one_less(left: &AtomicU8) -> bool {
    left.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_ok()
}

/// When a notice came and when it goes: one for each showing. Two are the
/// same only if they are the same one.
#[derive(Clone, Debug)]
pub(crate) struct Clock(Arc<Times>);

#[derive(Debug)]
struct Times {
    calm: bool,
    /// It fades in its place instead of sliding: decided when it is first drawn.
    still: OnceLock<bool>,
    came: OnceLock<Instant>,
    goes: OnceLock<Instant>,
}

impl PartialEq for Clock {
    fn eq(&self, other: &Clock) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Clock {
    /// Of a notice about to be shown, with reduced motion as asked now.
    pub(super) fn new() -> Clock {
        Clock::of(CALM.load(Ordering::Relaxed))
    }

    pub(super) fn of(calm: bool) -> Clock {
        Clock(Arc::new(Times { calm, still: OnceLock::new(), came: OnceLock::new(), goes: OnceLock::new() }))
    }

    /// [`Clock::of`], fading in its place (`still`) or sliding, whatever
    /// generation does.
    #[cfg(test)]
    pub(super) fn held(calm: bool, still: bool) -> Clock {
        let clock = Clock::of(calm);
        let _ = clock.0.still.set(still);
        clock
    }

    /// Whether it fades in its place: as frame generation is when it is
    /// first asked (so it does not change its way while shown).
    fn still(&self) -> bool {
        *self.0.still.get_or_init(|| generated_from_it() && fades_under_generation())
    }

    /// It is first drawn at `now`, unless it was before: when it came.
    pub(super) fn came(&self, now: Instant) -> Instant {
        *self.0.came.get_or_init(|| now)
    }

    /// When it was first drawn, if it was.
    pub(super) fn drawn(&self) -> Option<Instant> {
        self.0.came.get().copied()
    }

    /// It goes from `now` on.
    pub(super) fn goes(&self, now: Instant) {
        let _ = self.0.goes.set(now);
    }

    /// How long until it is in its place, and how long its going takes.
    pub(super) fn takes(&self) -> (Duration, Duration) {
        if self.0.calm { (Duration::ZERO, Duration::ZERO) } else { (COMES, GOES) }
    }

    /// How it is drawn at `now` (the first time is when it comes); none once
    /// it is gone.
    pub(super) fn pose(&self, now: Instant) -> Option<Pose> {
        let since = now.saturating_duration_since(self.came(now)).as_secs_f32();
        let going = self.0.goes.get().and_then(|at| now.checked_duration_since(*at)).map(|d| d.as_secs_f32());
        let pose = pose(since, going, self.0.calm, self.still());
        // (Two: this present, and the next, whose generated frames begin at this one.)
        if pose.is_some_and(|p| p.out > 0.0) {
            MOVING.store(2, Ordering::Relaxed);
        }
        pose
    }
}

/// How a notice is drawn at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Pose {
    /// 1 past the right edge, 0 in its place.
    pub(super) out: f32,
    /// How far the light has passed over it (0 to 1), while it does.
    pub(super) sheen: Option<f32>,
    /// How much of it is shown: 1 whole, 0 not at all (it fades in its place).
    pub(super) shown: f32,
}

impl Pose {
    /// In its place, whole, and no light.
    pub(super) const REST: Pose = Pose { out: 0.0, sheen: None, shown: 1.0 };
}

/// [`Clock::pose`], `since` seconds after it came, `going` seconds after it
/// began to go; `still`: it fades in its place, unlit, in the same times.
pub(super) fn pose(since: f32, going: Option<f32>, calm: bool, still: bool) -> Option<Pose> {
    if calm {
        return going.is_none().then_some(Pose::REST);
    }
    if let Some(t) = going.map(|s| s / GOES.as_secs_f32()) {
        let t = t.max(0.0).powi(3);
        let pose = if still { Pose { shown: 1.0 - t, ..Pose::REST } } else { Pose { out: t, ..Pose::REST } };
        return (t < 1.0).then_some(pose);
    }
    let left = (1.0 - (since / COMES.as_secs_f32()).clamp(0.0, 1.0)).powi(3);
    if still {
        return Some(Pose { shown: 1.0 - left, ..Pose::REST });
    }
    let passed = (since - SHEEN_AT) / SHEEN_LASTS;
    Some(Pose { out: left, sheen: (passed > 0.0 && passed < 1.0).then_some(passed), shown: 1.0 })
}

/// A notice laid out, in pixels of the output.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Card {
    /// Where it was laid out: against the right edge, in the upper part.
    pub(super) rect: Rect,
    /// The output.
    pub(super) screen: Vec2,
    /// Pixels a point, at the notice's own size.
    pub(super) scale: f32,
    /// The small window of mods, if it is shown.
    pub(super) window: Option<Rect>,
}

/// What the shader moves and lights a notice by, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Moved {
    pub(super) by: Vec2,
    /// The light's middle (where it crosses the output's top) and one over
    /// half its width; the second 0 for none.
    pub(super) sheen: [f32; 2],
    /// How much of it is shown (its colours and alpha times this).
    pub(super) fade: f32,
}

/// The card's place in a screen of `points`, of `size`: against the right
/// edge, in the upper part, under the title's own corner (its money and
/// stars). The margin at the side is a fortieth of the width, so that a
/// television's overscan leaves it whole.
pub(super) fn laid_at(points: Vec2, size: Vec2) -> Rect {
    let side = (points.x * 0.025).clamp(24.0, 64.0);
    let top = (points.y * 0.11).min(120.0);
    Rect::from_min_size(pos2((points.x - side - size.x).max(0.0), top), size)
}

impl Moved {
    /// Where it was laid out, and no light.
    pub(super) const STILL: Moved = Moved { by: Vec2::ZERO, sheen: [0.0, 0.0], fade: 1.0 };
}

impl Card {
    /// The card's corner at rest: as laid out, or the nearest place along the
    /// right edge where it covers neither the small window nor `panel` (F9's
    /// panel, in pixels); beside them where there is none. It stays where it
    /// was (`before`) while that covers neither.
    pub(super) fn rest(&self, panel: Option<Rect>, before: Option<Pos2>) -> Pos2 {
        let (gap, size) = (GAP * self.scale, self.rect.size());
        let taken: Vec<Rect> = [self.window, panel].into_iter().flatten().collect();
        // (The card, or all it goes over on its way to the edge.)
        let free = |at: Pos2, way: bool| {
            let card = Rect::from_min_size(at, size);
            let over = if way { card.with_max_x(self.screen.x) } else { card };
            !taken.iter().any(|t| t.expand(gap - 1.0).intersects(over))
                && (at == self.rect.min || (at.y >= gap - 1.0 && card.max.y <= self.screen.y - gap + 1.0 && at.x >= gap - 1.0))
        };
        if let Some(at) = before.filter(|&at| free(at, false)) {
            return at;
        }
        let first = self.rect.min;
        if free(first, true) {
            return first;
        }
        let along = taken.iter().flat_map(|t| [t.max.y + gap, t.min.y - gap - size.y]).map(|y| pos2(first.x, y.round()));
        let nearest = along.filter(|&at| free(at, true)).min_by(|a, b| (a.y - first.y).abs().total_cmp(&(b.y - first.y).abs()));
        let beside = || taken.iter().map(|t| pos2((t.min.x - gap - size.x).round(), first.y)).find(|&at| free(at, false));
        nearest.or_else(beside).unwrap_or(first)
    }

    /// How its triangles are moved and lit to be in `pose` with its place at
    /// `rest`.
    pub(super) fn at(&self, rest: Pos2, pose: Pose) -> Moved {
        // Past the edge whole, its outline too.
        let way = self.screen.x - rest.x + 2.0 * self.scale;
        let x = rest.x + way * pose.out;
        let by = vec2(x, rest.y) - self.rect.min.to_vec2();
        let sheen = pose.sheen.map_or([0.0, 0.0], |t| {
            let card = self.rect.translate(by);
            let wide = SHEEN_WIDE * self.scale;
            let from = card.min.x + LEAN * card.min.y - 2.5 * wide;
            let to = card.max.x + LEAN * card.max.y + 2.5 * wide;
            [from + (to - from) * t, 1.0 / wide]
        });
        Moved { by, sheen, fade: pose.shown.clamp(0.0, 1.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(size: (u32, u32), points: Vec2) -> Card {
        let scale = (size.1 as f32 / 1080.0).clamp(1.0, 3.0);
        let screen = vec2(size.0 as f32, size.1 as f32);
        let r = laid_at(screen / scale, points);
        Card { rect: Rect::from_min_max(r.min * scale, r.max * scale), screen, scale, window: None }
    }

    const SCREENS: [(u32, u32); 8] =
        [(1280, 720), (1920, 1080), (2560, 1080), (2560, 1440), (3440, 1440), (3840, 1600), (3840, 2160), (5120, 2160)];

    /// Generated frames wait for the presents counted (with
    /// `LARP_NOTICE_PAUSE=1` alone), then go on; a notice in its place, or
    /// with reduced motion, has them go on.
    #[test]
    fn os_quadros_gerados_esperam_o_deslize() {
        let left = AtomicU8::new(2);
        assert!(one_less(&left) && one_less(&left) && !one_less(&left) && !one_less(&left));
        let out = |since: f32, going: Option<f32>, calm: bool| pose(since, going, calm, false).is_some_and(|p| p.out > 0.0);
        let (comes, goes) = (COMES.as_secs_f32(), GOES.as_secs_f32());
        assert!(out(0.0, None, false) && out(comes * 0.5, None, false) && out(9.0, Some(goes * 0.5), false), "on its way");
        assert!(!out(comes * 1.01, None, false) && !out(9.0, Some(goes * 1.01), false), "in its place, and gone");
        assert!(!out(0.0, None, true) && !out(9.0, Some(0.0), true), "reduced motion");
        // (No pause by default: DLSS-G is never switched off for a notice.)
        if std::env::var_os("LARP_NOTICE_PAUSE").is_none() {
            MOVING.store(2, Ordering::Relaxed);
            assert!(!moving() && !moving());
        }
    }

    /// With DLSS-G making frames from it: it never moves and is never lit;
    /// it fades in, in the same time it slid in (half of it in by a sixth of
    /// that time, almost whole by half), stays whole, and fades out in the
    /// time it slid out, all of it shown till then; and once gone, gone.
    #[test]
    fn com_geracao_so_esmaece_no_lugar() {
        let (comes, goes) = (COMES.as_secs_f32(), GOES.as_secs_f32());
        let at = |since: f32| pose(since, None, false, true).unwrap();
        let leaving = |s: f32| pose(9.0, Some(s), false, true);
        let mut was = -1.0;
        for i in 0..=120 {
            let p = at(comes * i as f32 / 100.0);
            assert!(p.out == 0.0 && p.sheen.is_none(), "{i}: {p:?}");
            assert!(p.shown >= was && (0.0..=1.0).contains(&p.shown), "{i}: {p:?}");
            was = p.shown;
        }
        assert_eq!(at(0.0).shown, 0.0);
        assert!(at(comes / 6.0).shown > 0.4 && at(comes / 2.0).shown > 0.85);
        assert_eq!(at(comes).shown, 1.0);
        assert_eq!(at(60.0), Pose::REST);
        let mut was = 2.0;
        for i in 0..100 {
            let p = leaving(goes * i as f32 / 100.0).unwrap();
            assert!(p.out == 0.0 && p.sheen.is_none() && p.shown <= was, "{i}: {p:?}");
            was = p.shown;
        }
        assert_eq!(leaving(0.0), Some(Pose::REST));
        assert!(leaving(goes).is_none() && leaving(goes * 2.0).is_none(), "gone");
        // Where the card is, the same as at rest; only its fade changes.
        let c = card((3840, 2160), vec2(500.0, 100.0));
        let rest = c.rest(None, None);
        for s in [0.0, comes / 3.0, comes] {
            let m = c.at(rest, at(s));
            assert_eq!((m.by, m.sheen), (Moved::STILL.by, Moved::STILL.sheen));
            assert_eq!(m.fade, at(s).shown);
        }
        // Reduced motion is as before, either way.
        for s in [0.0, 0.3, 4.0] {
            assert_eq!(pose(s, None, true, true), pose(s, None, true, false));
        }
        assert_eq!(pose(5.0, Some(0.0), true, true), None);
        // The clock keeps the way it was given; one sliding slides.
        let t = Instant::now();
        assert_eq!(Clock::held(false, true).pose(t).unwrap().shown, 0.0);
        let sliding = Clock::held(false, false);
        assert_eq!(sliding.pose(t).unwrap(), Pose { out: 1.0, ..Pose::REST });
    }

    /// Against the right edge, in the upper part, whole, with a margin, in
    /// every shape of screen; and past the edge whole before and after.
    #[test]
    fn o_aviso_fica_na_lateral_direita_em_toda_tela() {
        for size in SCREENS {
            for points in [vec2(320.0, 72.0), vec2(600.0, 150.0)] {
                let c = card(size, points);
                let at = c.rest(None, None);
                assert_eq!(at, c.rect.min);
                let here = Rect::from_min_size(at, c.rect.size());
                let margin = (c.screen.x - here.max.x) / c.scale;
                assert!((24.0..=64.1).contains(&margin), "{size:?}: {margin}");
                assert!(here.center().x > c.screen.x * 0.5 && here.max.y < c.screen.y * 0.35, "{size:?}: {here:?}");
                assert!(here.min.y > c.screen.y * 0.05, "{size:?}: {here:?}");
                let away = c.rect.translate(c.at(at, Pose { out: 1.0, ..Pose::REST }).by);
                assert!(away.min.x > c.screen.x && away.min.y == here.min.y, "{size:?}: {away:?}");
                assert_eq!(c.at(at, Pose::REST), Moved::STILL);
            }
        }
    }

    /// It comes slowing down and goes speeding up, always one way, and is
    /// where the time says however many pictures are drawn.
    #[test]
    fn a_curva_no_tempo() {
        let comes = COMES.as_secs_f32();
        let out = |s: f32| pose(s, None, false, false).unwrap().out;
        assert_eq!(out(0.0), 1.0);
        assert_eq!(out(comes), 0.0);
        assert_eq!(out(60.0), 0.0);
        let goes = GOES.as_secs_f32();
        let left = |s: f32| pose(9.0, Some(s), false, false).map(|p| p.out);
        assert_eq!(left(0.0), Some(0.0));
        assert_eq!(left(goes), None, "gone");
        for rate in [30.0f32, 60.0, 144.0, 240.0] {
            let steps = |takes: f32| (1..).map(|i| i as f32 / rate).take_while(move |t| *t < takes);
            let (mut was, mut step) = (1.0, f32::MAX);
            for t in steps(comes) {
                let now = out(t);
                assert!(now < was && was - now < step, "{rate}: slows down at {t}");
                (step, was) = (was - now, now);
            }
            let (mut was, mut step) = (0.0, 0.0);
            for t in steps(goes) {
                let now = left(t).unwrap();
                assert!(now > was && now - was > step, "{rate}: speeds up at {t}");
                (step, was) = (now - was, now);
            }
        }
        // Half its time in, most of its way is done; half out, little of it.
        assert!(out(comes / 2.0) < 0.15 && left(goes / 2.0).unwrap() < 0.15);
    }

    /// The light passes once, over the whole card, and not while it goes.
    #[test]
    fn o_brilho_passa_uma_vez() {
        let seen: Vec<f32> = (0..500).filter_map(|i| pose(i as f32 / 100.0, None, false, false).unwrap().sheen).collect();
        assert!(seen.len() > 60 && seen.windows(2).all(|w| w[1] > w[0]), "once, one way");
        assert!((SHEEN_AT + SHEEN_LASTS) < 2.0);
        assert!(pose(0.6, Some(0.1), false, false).unwrap().sheen.is_none());
        let c = card((1920, 1080), vec2(500.0, 100.0));
        let at = |t| c.at(c.rect.min, Pose { sheen: Some(t), ..Pose::REST }).sheen;
        let (first, last) = (at(0.0), at(1.0));
        // At its ends it is clear of the card by more than twice its half width.
        assert!((c.rect.min.x + LEAN * c.rect.min.y - first[0]) * first[1] > 2.4);
        assert!((last[0] - c.rect.max.x - LEAN * c.rect.max.y) * last[1] > 2.4);
    }

    /// Reduced motion: there, in its place, at once; then not there.
    #[test]
    fn com_menos_movimento_so_aparece_e_some() {
        for s in [0.0, 0.1, 0.5, 4.0] {
            assert_eq!(pose(s, None, true, false), Some(Pose::REST));
        }
        assert_eq!(pose(5.0, Some(0.0), true, false), None);
        assert_eq!(Clock::of(true).takes(), (Duration::ZERO, Duration::ZERO));
    }

    /// The clock starts at the first picture that draws it, whenever that is.
    #[test]
    fn o_relogio_comeca_no_primeiro_quadro() {
        let clock = Clock::of(false);
        assert!(clock.drawn().is_none());
        let t = Instant::now() + Duration::from_secs(3);
        assert_eq!(clock.pose(t).unwrap().out, 1.0);
        assert_eq!(clock.drawn(), Some(t));
        assert_eq!(clock.pose(t + COMES).unwrap().out, 0.0);
        clock.goes(t + Duration::from_secs(5));
        assert_eq!(clock.pose(t + Duration::from_secs(4)).unwrap().out, 0.0, "a picture timed before it goes");
        assert!(clock.pose(t + Duration::from_secs(5) + GOES).is_none());
    }

    /// Neither the small window of mods nor F9's panel is covered, wherever
    /// the player put them; once it has a place it keeps it.
    #[test]
    fn nao_cobre_o_f9_nem_a_janela_de_mods() {
        for size in SCREENS {
            let s = (size.1 as f32 / 1080.0).clamp(1.0, 3.0);
            let (w, h) = (size.0 as f32, size.1 as f32);
            let wide = (360.0 * s).min(w * 0.3);
            let window = |top: f32| Rect::from_min_size(pos2(w - 24.0 * s - wide, top), vec2(wide, h * 0.62));
            let panel = |pw: f32, ph: f32, bottom: bool| {
                let top = if bottom { h - 16.0 * s - ph * s } else { 16.0 * s };
                Rect::from_min_size(pos2(w - 16.0 * s - pw * s, top), vec2(pw * s, ph * s))
            };
            let windows = [None, Some(window(h * 0.11)), Some(window(h * 0.03)), Some(window(h * 0.19))];
            let panels = [None, Some(panel(150.0, 40.0, false)), Some(panel(420.0, 300.0, false)), Some(panel(420.0, 300.0, true)), Some(panel(440.0, 680.0, false))];
            for points in [vec2(330.0, 72.0), vec2(600.0, 130.0)] {
                for window in windows {
                    for f9 in panels {
                        let c = Card { window, ..card(size, points) };
                        let at = c.rest(f9, None);
                        let here = Rect::from_min_size(at, c.rect.size());
                        let covers = [window, f9].into_iter().flatten().any(|t| t.intersects(here));
                        assert!(!covers, "{size:?} {points:?}: {here:?} over {window:?} or {f9:?}");
                        assert!(Rect::from_min_size(Pos2::ZERO, c.screen).contains_rect(here), "{size:?}: {here:?}");
                        assert_eq!(c.rest(f9, Some(at)), at, "it stays");
                    }
                }
            }
        }
    }
}
