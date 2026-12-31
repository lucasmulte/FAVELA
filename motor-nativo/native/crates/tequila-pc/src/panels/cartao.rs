//! A card that comes over the picture by itself (a notice, an achievement): its lengths, its place and how it comes and goes, as in the FAVELA's
//! older engine (`larp-gpu/src/menu/slide.rs` and `look.rs`, GPL-3.0-or-later): at the right side near the top, beside what lies there already; it
//! slides in from past the right edge, stays and slides out again. While pictures are generated between the game's it fades in its place instead:
//! letters that move are bent in those.
//!
//! It is painted once. What moves is a cut of those texels, and only for the parts of a second in which it does.
use std::sync::Arc;
use std::time::Duration;

use super::Pane;
use super::page::{Colour, GROUND, Page};

/// How long it takes to come and to go.
pub(super) const COMES: Duration = Duration::from_millis(600);
pub(super) const GOES: Duration = Duration::from_millis(400);
/// How often it is looked at while it does.
pub(super) const MOVES: Duration = Duration::from_millis(8);
/// Free between it and what else lies there, in points.
const GAP: f32 = 16.0;

/// How many texels a point has on a picture of this size: the card's lengths are in points, 1080 of them on a picture 1080 lines high.
pub(super) fn point([_, height]: [u32; 2]) -> f32 {
    (height as f32 / 1080.0).clamp(1.0, 3.0)
}

/// ... for a card this wide, which is not to be wider than the picture.
pub(super) fn point_for(picture: [u32; 2], wide: f32) -> f32 {
    point(picture).min(0.94 * picture[0] as f32 / wide.max(1.0))
}

/// How it is seen: how far past the right edge (1: gone), and how much of it there is.
pub(super) type Pose = (f32, f32);
/// In its place, whole.
#[cfg(test)]
pub(super) const REST: Pose = (0.0, 1.0);

/// How it is seen `since` it came, when it stays `whole` in between; `fades`: in its place.
pub(super) fn pose(since: Duration, whole: Duration, fades: bool) -> Pose {
    let part = |of: Duration, all: Duration| (of.as_secs_f32() / all.as_secs_f32()).clamp(0.0, 1.0);
    let there = if since < COMES {
        1.0 - (1.0 - part(since, COMES)).powi(3)
    } else {
        1.0 - part(since.saturating_sub(COMES + whole), GOES).powi(3)
    };
    if fades { (0.0, there) } else { (1.0 - there, 1.0) }
}

/// Whether nothing moves then.
pub(super) fn rests(since: Duration, whole: Duration) -> bool {
    (COMES..COMES + whole).contains(&since)
}

/// All the time a card is there that stays `whole` in between.
pub(super) fn lasts(whole: Duration) -> Duration {
    COMES + whole + GOES
}

/// Where a card of this size lies on a picture: at the right side near the top, or the nearest place along that side where it covers nothing of
/// `others` (left, top, width, height); beside them where there is none.
pub(super) fn place(picture: [u32; 2], size: [u32; 2], others: &[[u32; 4]]) -> [u32; 2] {
    let s = point(picture);
    let [width, height] = picture.map(|n| n as f32);
    let [w, h] = size.map(|n| n as f32);
    let gap = GAP * s;
    let side = (width * 0.025).clamp(24.0 * s, 64.0 * s);
    let home = [(width - side - w).max(0.0), (height * 0.11).min(120.0 * s)];
    let others: Vec<[f32; 4]> = others.iter().map(|o| o.map(|n| n as f32)).filter(|o| o[2] > 0.0 && o[3] > 0.0).collect();
    let free = |[x, y]: [f32; 2]| !others.iter().any(|o| x < o[0] + o[2] && x + w > o[0] && y < o[1] + o[3] && y + h > o[1]);
    let fits = |y: f32| y >= gap && y + h + gap <= height;
    let below = others.iter().map(|o| [home[0], o[1] + o[3] + gap]);
    let above = others.iter().map(|o| [home[0], o[1] - h - gap]);
    let near = below.chain(above).filter(|&at| fits(at[1]) && free(at)).min_by(|a, b| (a[1] - home[1]).abs().total_cmp(&(b[1] - home[1]).abs()));
    let beside = || others.iter().map(|o| [o[0] - w - gap, home[1]]).filter(|&at| at[0] >= gap && free(at)).max_by(|a, b| a[0].total_cmp(&b[0]));
    let at = if free(home) { home } else { near.or_else(beside).unwrap_or(home) };
    [0, 1].map(|i| (at[i].round() as u32).min(picture[i].saturating_sub(size[i])))
}

/// The card as it is seen at `at` in that pose; none: nothing of it is.
pub(super) fn seen(card: &Arc<Pane>, at: [u32; 2], (out, shown): Pose, picture: [u32; 2]) -> Option<Arc<Pane>> {
    let x = at[0] + (out * picture[0].saturating_sub(at[0]) as f32).round() as u32;
    let wide = card.size[0].min(picture[0].saturating_sub(x));
    if wide == 0 || shown <= 0.0 {
        return None;
    }
    if (x, at[1], wide) == (card.at[0], card.at[1], card.size[0]) && shown >= 1.0 {
        return Some(card.clone());
    }
    let part = |t: u32| [24, 16, 8, 0].into_iter().fold(0, |all, shift| all | (((t >> shift & 255) as f32 * shown).round() as u32) << shift);
    let rows = card.texels.chunks_exact(card.size[0].max(1) as usize).flat_map(|row| &row[..wide as usize]);
    let texels = if shown >= 1.0 { rows.copied().collect() } else { rows.map(|&t| part(t)).collect() };
    Some(Arc::new(Pane { at: [x, at[1]], size: [wide, card.size[1]], texels }))
}

/// Whether pictures are generated between the game's now.
pub(super) fn between() -> bool {
    crate::render::frames::with_generated().is_some()
}

/// What is drawn on the round badge of a notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Badge {
    /// A picture was taken.
    Camera,
    /// The moment was marked in the log.
    Flag,
    /// A key did it.
    Done,
    Info,
    Warning,
}

/// A round ground with a thin ring near its edge.
fn disc(p: &mut Page, [x, y]: [f32; 2], across: f32, colour: Colour) {
    let half = across / 2.0;
    p.round([x - half, y - half], [across; 2], half, colour);
    let ring = half - 3.0 * across / 52.0;
    p.ring([x - ring, y - ring], [2.0 * ring; 2], ring, 1.5 * across / 52.0, shade(colour));
}

/// `colour` with half of the ground over it.
fn shade(colour: Colour) -> Colour {
    [0, 1, 2].map(|i| colour[i].midpoint(GROUND[i]))
}

/// The badge, `across` points wide around its middle.
pub(super) fn badge(p: &mut Page, badge: Badge, at: [f32; 2], across: f32, colour: Colour) {
    disc(p, at, across, colour);
    let k = across / 52.0;
    let to = |x: f32, y: f32| [at[0] + x * k, at[1] + y * k];
    match badge {
        Badge::Camera => {
            p.round(to(-6.0, -11.0), [12.0 * k, 8.0 * k], 2.5 * k, GROUND);
            p.round(to(-13.0, -7.5), [26.0 * k, 18.0 * k], 4.0 * k, GROUND);
            p.ring(to(-6.0, -4.5), [12.0 * k; 2], 6.0 * k, 2.2 * k, colour);
        }
        Badge::Flag => {
            p.stroke(to(-7.5, -11.0), to(-7.5, 12.0), 3.0 * k, GROUND);
            p.round(to(-6.5, -11.5), [16.0 * k, 11.5 * k], 1.5 * k, GROUND);
        }
        Badge::Done => {
            p.stroke(to(-8.5, 0.5), to(-2.5, 7.0), 4.0 * k, GROUND);
            p.stroke(to(-2.5, 7.0), to(9.0, -7.0), 4.0 * k, GROUND);
        }
        Badge::Info => {
            p.stroke(to(0.0, -9.5), to(0.0, -9.2), 4.6 * k, GROUND);
            p.stroke(to(0.0, -2.0), to(0.0, 10.0), 4.2 * k, GROUND);
        }
        Badge::Warning => {
            p.stroke(to(0.0, -10.0), to(0.0, 2.5), 4.2 * k, GROUND);
            p.stroke(to(0.0, 9.5), to(0.0, 9.8), 4.6 * k, GROUND);
        }
    }
}

/// A cup on its disc: a bowl, two handles, a stem and a foot.
pub(super) fn cup(p: &mut Page, at: [f32; 2], across: f32, colour: Colour) {
    let k = across / 52.0;
    let to = |x: f32, y: f32| [at[0] + x * k, at[1] + y * k];
    let around = across / 2.0 + 2.5 * k;
    p.round([at[0] - around, at[1] - around], [2.0 * around; 2], around, GROUND);
    disc(p, at, across, colour);
    p.round(to(-9.0, -12.0), [18.0 * k, 8.0 * k], 2.0 * k, GROUND);
    p.round(to(-9.0, -12.0), [18.0 * k, 14.0 * k], 7.0 * k, GROUND);
    for side in [-14.0, 6.0] {
        p.ring(to(side, -10.0), [8.0 * k; 2], 4.0 * k, 2.0 * k, GROUND);
    }
    p.fill_over(to(-2.0, 1.5), [4.0 * k, 7.0 * k], GROUND);
    p.round(to(-7.0, 8.2), [14.0 * k, 3.5 * k], 1.0 * k, GROUND);
}

/// A spark of four points, `r` from its middle to each.
pub(super) fn spark(p: &mut Page, [x, y]: [f32; 2], r: f32, colour: Colour) {
    for [across, down] in [[r, 0.0], [0.0, r]] {
        p.stroke([x - across, y - down], [x + across, y + down], r * 0.16, colour);
        p.stroke([x - across * 0.5, y - down * 0.5], [x + across * 0.5, y + down * 0.5], r * 0.32, colour);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Duration = Duration::from_millis(2500);

    #[test]
    fn it_slides_in_stays_and_slides_out() {
        let at = |ms: u64| pose(Duration::from_millis(ms), WHOLE, false);
        assert_eq!((at(0), at(600), at(3000), at(3500)), ((1.0, 1.0), REST, REST, (1.0, 1.0)));
        assert!(at(100).0 > at(300).0 && at(3200).0 < at(3400).0 && at(3200).0 > 0.0);
        let fades = |ms: u64| pose(Duration::from_millis(ms), WHOLE, true);
        assert_eq!((fades(0), fades(1000), fades(3500)), ((0.0, 0.0), REST, (0.0, 0.0)));
        assert!(!rests(Duration::from_millis(599), WHOLE) && rests(COMES, WHOLE) && !rests(COMES + WHOLE, WHOLE));
        assert_eq!(lasts(WHOLE), Duration::from_millis(3500));
    }

    #[test]
    fn it_lies_at_the_right_and_covers_nothing_that_is_there() {
        for picture in [[1280, 720], [1280, 800], [1920, 1080], [2560, 1440], [3840, 2160], [3440, 1440], [2560, 1080]] {
            let s = point(picture);
            let size = [420.0, 96.0].map(|n| (n * s) as u32);
            let home = place(picture, size, &[]);
            assert!(home[0] > picture[0] / 2 && home[0] + size[0] < picture[0] && home[1] < picture[1] / 5, "{home:?} of {picture:?}");
            // The small window of mods is at the same side.
            let window = [picture[0] - (384.0 * s) as u32, picture[1] / 9, (360.0 * s) as u32, picture[1] * 62 / 100];
            let at = place(picture, size, &[window]);
            let apart = at[1] >= window[1] + window[3] || at[1] + size[1] <= window[1] || at[0] + size[0] <= window[0];
            assert!(apart && at[1] + size[1] <= picture[1], "{at:?} of {picture:?}");
        }
        // The whole side is taken: beside it.
        let at = place([1920, 1080], [400, 90], &[[1500, 0, 420, 1080]]);
        assert_eq!(at, [1500 - 400 - 16, 119]);
    }

    #[test]
    fn what_is_past_the_edge_is_cut_off() {
        let card = Arc::new(Pane { at: [80, 10], size: [10, 2], texels: (0..20).map(|i| 0xff00_0000 | i).collect() });
        assert!(Arc::ptr_eq(&seen(&card, [80, 10], REST, [100, 100]).unwrap(), &card));
        assert!(seen(&card, [80, 10], (1.0, 1.0), [100, 100]).is_none() && seen(&card, [80, 10], (0.0, 0.0), [100, 100]).is_none());
        let half = seen(&card, [80, 10], (0.75, 1.0), [100, 100]).unwrap();
        assert_eq!((half.at, half.size, half.texels.as_slice()), ([95, 10], [5, 2], &[0, 1, 2, 3, 4, 10, 11, 12, 13, 14].map(|i| 0xff00_0000 | i)[..]));
        assert_eq!(seen(&card, [80, 10], (0.0, 0.5), [100, 100]).unwrap().texels[0], 0x8000_0000);
    }
}
