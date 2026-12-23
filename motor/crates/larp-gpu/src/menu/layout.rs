//! Contract C13 (F10 art, 17/12/2026): where each thing of a screen was
//! drawn, in egui's points (one point is a pixel of a picture 1080 high
//! times the player's size), kept from the last layout so that `hit()` and
//! `compact_hit()` answer from it and the offscreen test (`render_check`)
//! checks it. `look.rs` fills them as it paints.
//!
//! Before C13 nothing kept the rectangles (the merged packages had none:
//! `hit()` answered `None`), so this is the one place they live.

// (Some of what is kept is read by the render check only.)
#![allow(dead_code)]

use egui::{Pos2, Rect};

use super::{CompactHit, Hit, ScrollPart};

/// Which picture was drawn: its atlas (32 or 64, the kit's `-32` or `-64`;
/// 0: a picture of its own, a footer's key) and its entry there, and its
/// file's name for the tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fig {
    pub atlas: u8,
    pub entry: u16,
    pub name: &'static str,
}

/// The F10 menu as laid out.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Layout {
    /// Pixels a point (the picture's and the player's size, once).
    pub scale: f32,
    /// The player's size of the menu (contract C8), within it.
    pub ui_scale: f32,
    pub panel: Rect,
    /// The panel's picture in nine, where it is drawn.
    pub nine: Option<[Rect; 9]>,
    pub tabs: Vec<TabRects>,
    /// FAVELA (20/12): the bar of the groups, each at its place.
    pub groups: Vec<Rect>,
    /// The virtual keyboard: its panel and its keys, each at its place.
    pub keyboard: Option<(Rect, Vec<Rect>)>,
    /// 22/12: the drawing's labels and parts, by their place in it, the first
    /// that has the pointer answering.
    pub parts: Vec<(usize, Rect)>,
    pub rows: Vec<RowRects>,
    pub scroll: Option<ScrollRects>,
    pub dropdown: Option<DropRects>,
    /// The hints' pieces, each with its picture if it has one.
    pub hints: Vec<(Rect, Option<Fig>)>,
    /// Every piece of text drawn.
    pub texts: Vec<(Rect, String)>,
}

/// A tab as laid out.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TabRects {
    pub row: Rect,
    pub icon: Option<(Rect, Fig)>,
    pub name: Rect,
    pub marks: Vec<Rect>,
}

/// The steps under a value as laid out: every one (or the one bar, of a long
/// scale), those full, and the game's own, in outline.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LadderRects {
    pub steps: Vec<Rect>,
    pub full: Vec<Rect>,
    pub own: Option<Rect>,
}

/// A line as laid out (the menu's and the small window's).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RowRects {
    /// Its place in the screen's lines.
    pub at: usize,
    /// A group's name: in the F10 menu it answers the pointer as a line
    /// (the mods' groups open and fold; `larp-hle` passes over the
    /// others), in the small window never.
    pub header: bool,
    pub row: Rect,
    pub label: Rect,
    pub value: Option<Rect>,
    /// FAVELA (20/12): the steps under the value, where it is on a scale.
    pub ladder: Option<LadderRects>,
    /// The ‹ and the ›, where they are drawn: what answers the pointer.
    pub left: Option<Rect>,
    pub right: Option<Rect>,
    pub lead: Option<(Rect, Fig)>,
    pub badges: Vec<(Rect, Fig)>,
    /// The keyboard's or the pad's focus, drawn around it (its outer edge).
    pub ring: Option<Rect>,
}

/// A scroll bar as laid out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScrollRects {
    /// What answers the pointer (24 points wide).
    pub area: Rect,
    pub track: Rect,
    pub thumb: Rect,
}

impl ScrollRects {
    /// The part of the bar at `at`, if it is on it.
    fn part(&self, at: Pos2) -> Option<ScrollPart> {
        if !self.area.contains(at) {
            return None;
        }
        // (The thumb answers across the whole width of the area.)
        let thumb = self.thumb.min.y <= at.y && at.y <= self.thumb.max.y;
        Some(if thumb { ScrollPart::Thumb } else { ScrollPart::Track })
    }
}

/// An open dropdown as laid out.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DropRects {
    pub panel: Rect,
    pub header: Rect,
    /// The field of what was typed, where it shows.
    pub prefix: Option<Rect>,
    /// Each item shown, by its place in the list.
    pub items: Vec<(usize, Rect)>,
    pub scroll: Option<ScrollRects>,
}

/// The small window as laid out.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CompactLayout {
    pub scale: f32,
    pub panel: Rect,
    pub search: Rect,
    pub search_icon: Option<(Rect, Fig)>,
    pub rows: Vec<RowRects>,
    pub scroll: Option<ScrollRects>,
    pub dropdown: Option<DropRects>,
    pub footer: Vec<(Rect, Option<Fig>)>,
    pub texts: Vec<(Rect, String)>,
}

/// What a frame laid out: the menu or the small window.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Laid {
    Menu(Layout),
    Compact(CompactLayout),
}

impl Layout {
    /// What is at `at` (points): the open list first, then the ‹ and ›, the
    /// scroll bar, the lines and the tabs (§4.6).
    pub(crate) fn hit(&self, at: Pos2) -> Option<Hit> {
        if let Some(drop) = &self.dropdown
            && drop.panel.contains(at)
        {
            if let Some(part) = drop.scroll.and_then(|s| s.part(at)) {
                return Some(Hit::ListScroll(part));
            }
            // (Its head and its margins are nothing to act on.)
            return drop.items.iter().find(|(_, r)| r.contains(at)).map(|(n, _)| Hit::List(*n));
        }
        if let Some((panel, keys)) = &self.keyboard
            && panel.contains(at)
        {
            return keys.iter().position(|k| k.contains(at)).map(Hit::Key);
        }
        if let Some(&(n, _)) = self.parts.iter().find(|(_, r)| r.contains(at)) {
            return Some(Hit::Part(n));
        }
        for row in &self.rows {
            if row.left.is_some_and(|r| r.contains(at)) {
                return Some(Hit::StepLeft(row.at));
            }
            if row.right.is_some_and(|r| r.contains(at)) {
                return Some(Hit::StepRight(row.at));
            }
        }
        if let Some(part) = self.scroll.and_then(|s| s.part(at)) {
            return Some(Hit::Scroll(part));
        }
        if let Some(row) = self.rows.iter().find(|r| r.row.contains(at)) {
            return Some(Hit::Row(row.at));
        }
        if let Some(g) = self.groups.iter().position(|g| g.contains(at)) {
            return Some(Hit::Group(g));
        }
        self.tabs.iter().position(|t| t.row.contains(at)).map(Hit::Tab)
    }
}

impl CompactLayout {
    /// What of the small window is at `at` (points), in the same order;
    /// `Outside` past its edge.
    pub(crate) fn hit(&self, at: Pos2) -> Option<CompactHit> {
        if let Some(drop) = &self.dropdown
            && drop.panel.contains(at)
        {
            // (The list's own bar is not the window's: nothing to send for it yet.)
            if drop.scroll.is_some_and(|s| s.area.contains(at)) {
                return None;
            }
            return drop.items.iter().find(|(_, r)| r.contains(at)).map(|(n, _)| CompactHit::List(*n));
        }
        for row in &self.rows {
            if row.left.is_some_and(|r| r.contains(at)) {
                return Some(CompactHit::StepLeft(row.at));
            }
            if row.right.is_some_and(|r| r.contains(at)) {
                return Some(CompactHit::StepRight(row.at));
            }
        }
        if let Some(part) = self.scroll.and_then(|s| s.part(at)) {
            return Some(CompactHit::Scroll(part));
        }
        if self.search.contains(at) {
            return Some(CompactHit::Search);
        }
        if let Some(row) = self.rows.iter().find(|r| !r.header && r.row.contains(at)) {
            return Some(CompactHit::Row(row.at));
        }
        if self.panel.contains(at) { None } else { Some(CompactHit::Outside) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    fn row(at: usize, y: f32, header: bool) -> RowRects {
        let r = Rect::from_min_size(pos2(100.0, y), vec2(400.0, 40.0));
        RowRects {
            at,
            header,
            row: r,
            label: r,
            value: None,
            ladder: None,
            left: (!header).then(|| Rect::from_min_size(pos2(380.0, y + 2.0), vec2(40.0, 36.0))),
            right: (!header).then(|| Rect::from_min_size(pos2(452.0, y + 2.0), vec2(40.0, 36.0))),
            lead: None,
            badges: Vec::new(),
            ring: None,
        }
    }

    /// §4.6: the open list first, then the arrows, the bar, the lines, the
    /// tabs; a group's name is a line (the mods' fold by it).
    #[test]
    fn hit_answers_in_its_order() {
        let scroll = ScrollRects {
            area: Rect::from_min_max(pos2(510.0, 0.0), pos2(534.0, 400.0)),
            track: Rect::from_min_max(pos2(518.0, 0.0), pos2(526.0, 400.0)),
            thumb: Rect::from_min_max(pos2(518.0, 100.0), pos2(526.0, 200.0)),
        };
        let mut l = Layout {
            scale: 1.0,
            ui_scale: 1.0,
            panel: Rect::from_min_max(pos2(0.0, 0.0), pos2(600.0, 600.0)),
            nine: None,
            tabs: vec![TabRects { row: Rect::from_min_size(pos2(0.0, 0.0), vec2(90.0, 44.0)), icon: None, name: Rect::NOTHING, marks: Vec::new() }],
            groups: Vec::new(),
            keyboard: None,
            parts: Vec::new(),
            rows: vec![row(0, 0.0, true), row(1, 46.0, false)],
            scroll: Some(scroll),
            dropdown: None,
            hints: Vec::new(),
            texts: Vec::new(),
        };
        assert_eq!(l.hit(pos2(10.0, 10.0)), Some(Hit::Tab(0)));
        assert_eq!(l.hit(pos2(200.0, 10.0)), Some(Hit::Row(0)), "a group's name");
        assert_eq!(l.hit(pos2(200.0, 60.0)), Some(Hit::Row(1)));
        assert_eq!(l.hit(pos2(390.0, 60.0)), Some(Hit::StepLeft(1)));
        assert_eq!(l.hit(pos2(470.0, 60.0)), Some(Hit::StepRight(1)));
        assert_eq!(l.hit(pos2(512.0, 150.0)), Some(Hit::Scroll(ScrollPart::Thumb)));
        assert_eq!(l.hit(pos2(512.0, 300.0)), Some(Hit::Scroll(ScrollPart::Track)));
        l.parts = vec![(4, Rect::from_min_size(pos2(200.0, 420.0), vec2(20.0, 20.0))), (2, Rect::from_min_size(pos2(190.0, 410.0), vec2(90.0, 90.0)))];
        assert_eq!(l.hit(pos2(205.0, 425.0)), Some(Hit::Part(4)), "the first that has it");
        assert_eq!(l.hit(pos2(260.0, 480.0)), Some(Hit::Part(2)));
        l.parts.clear();
        l.dropdown = Some(DropRects {
            panel: Rect::from_min_max(pos2(300.0, 40.0), pos2(560.0, 300.0)),
            header: Rect::from_min_max(pos2(300.0, 40.0), pos2(560.0, 96.0)),
            prefix: None,
            items: vec![(7, Rect::from_min_max(pos2(308.0, 108.0), pos2(520.0, 148.0)))],
            scroll: None,
        });
        assert_eq!(l.hit(pos2(400.0, 120.0)), Some(Hit::List(7)));
        assert_eq!(l.hit(pos2(470.0, 60.0)), None, "the list's head covers the arrow");
        assert_eq!(l.hit(pos2(200.0, 60.0)), Some(Hit::Row(1)), "outside the list: what is there");
    }

    #[test]
    fn compact_hit_says_outside_past_the_window() {
        let c = CompactLayout {
            scale: 1.0,
            panel: Rect::from_min_max(pos2(80.0, -20.0), pos2(520.0, 400.0)),
            search: Rect::from_min_size(pos2(100.0, -10.0), vec2(400.0, 8.0)),
            search_icon: None,
            rows: vec![row(0, 0.0, true), row(3, 46.0, false)],
            scroll: None,
            dropdown: None,
            footer: Vec::new(),
            texts: Vec::new(),
        };
        assert_eq!(c.hit(pos2(200.0, -6.0)), Some(CompactHit::Search));
        assert_eq!(c.hit(pos2(200.0, 60.0)), Some(CompactHit::Row(3)));
        assert_eq!(c.hit(pos2(470.0, 60.0)), Some(CompactHit::StepRight(3)));
        assert_eq!(c.hit(pos2(200.0, 10.0)), None);
        assert_eq!(c.hit(pos2(600.0, 10.0)), Some(CompactHit::Outside));
    }
}
