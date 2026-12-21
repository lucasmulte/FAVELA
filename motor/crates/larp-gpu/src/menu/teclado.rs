//! FAVELA (20/12/2026): the menu's virtual keyboard, for a search written
//! with a pad: which keys there are, where each is and how the focus goes
//! from one to the next. Only data and pure functions: `look` draws it,
//! `larp_hle::settings` moves in it. Measures and colours of Codex's design
//! (`integ/FASE2-CODEX-INTEGRAR.md`, 4.2).

use egui::{Pos2, Rect, Vec2, pos2, vec2};

/// The keyboard's page: the letters and numbers, or the accents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyPage {
    #[default]
    Abc,
    Accents,
}

/// The keyboard as it stands.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Keyboard {
    pub page: KeyPage,
    /// The focused key, by its place in [`cells`].
    pub at: usize,
    /// There is something to erase (else that key is off and never focused).
    pub can_erase: bool,
}

/// What a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellKind {
    Char(char),
    /// To the other page.
    Page,
    Space,
    Erase,
    Done,
}

/// A key: its row, its first column and how many it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub row: usize,
    pub col: usize,
    pub span: usize,
    pub kind: CellKind,
}

/// The keyboard's columns.
pub const COLUMNS: usize = 7;

/// The keys of `page`, in their order.
pub fn cells(page: KeyPage) -> Vec<Cell> {
    let mut all = Vec::new();
    let mut line = |row: usize, from: usize, keys: &str| {
        all.extend(keys.chars().enumerate().map(|(n, c)| Cell { row, col: from + n, span: 1, kind: CellKind::Char(c) }));
    };
    let row = match page {
        KeyPage::Abc => {
            line(0, 0, "ABCDEFG");
            line(1, 0, "HIJKLMN");
            line(2, 0, "OPQRSTU");
            line(3, 0, "VWXYZ");
            line(4, 1, "01234");
            line(5, 1, "56789");
            6
        }
        KeyPage::Accents => {
            line(0, 0, "\u{e1}\u{e0}\u{e2}\u{e3}\u{e9}\u{ea}\u{ed}");
            line(1, 0, "\u{f3}\u{f4}\u{f5}\u{fa}\u{e7}");
            2
        }
    };
    all.extend([
        Cell { row, col: 0, span: 2, kind: CellKind::Page },
        Cell { row, col: 2, span: 2, kind: CellKind::Space },
        Cell { row, col: 4, span: 2, kind: CellKind::Erase },
        Cell { row, col: 6, span: 1, kind: CellKind::Done },
    ]);
    all
}

/// A direction of the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Up,
    Down,
    Left,
    Right,
}

/// Where the focus goes from key `at` of `page`: the gaps and the erasing
/// key with nothing to erase are passed over; left and right stop at the
/// edge, up and down at the first and the last row. Up and down go to the
/// key over the column the focus is in (`from`, the column a wide key was
/// entered by), else to the nearest one. The new key and the new `from`.
pub fn step(page: KeyPage, at: usize, way: Way, can_erase: bool, from: Option<usize>) -> (usize, Option<usize>) {
    let cells = cells(page);
    let Some(&here) = cells.get(at) else { return (0, None) };
    let open = |c: &Cell| can_erase || c.kind != CellKind::Erase;
    if matches!(way, Way::Left | Way::Right) {
        let mut row: Vec<usize> = (0..cells.len()).filter(|&n| cells[n].row == here.row && open(&cells[n])).collect();
        row.sort_by_key(|&n| cells[n].col);
        let place = row.iter().position(|&n| cells[n].col >= here.col).unwrap_or(0);
        let next = if way == Way::Left { place.checked_sub(1) } else { Some(place + 1) };
        return (next.and_then(|p| row.get(p).copied()).unwrap_or(at), None);
    }
    let column = from.unwrap_or(here.col);
    let row = if way == Way::Up { here.row.checked_sub(1) } else { Some(here.row + 1) };
    let Some(row) = row else { return (at, from) };
    let middle = |c: &Cell| 2 * c.col + c.span - 1;
    let far = |c: &Cell| if (c.col..c.col + c.span).contains(&column) { 0 } else { 1 + middle(c).abs_diff(2 * column) };
    let next = (0..cells.len()).filter(|&n| cells[n].row == row && open(&cells[n])).min_by_key(|&n| (far(&cells[n]), cells[n].col));
    match next {
        Some(n) => (n, (cells[n].span > 1).then_some(column)),
        None => (at, from),
    }
}

/// A key's size (one column), the gap between two, and the room round them.
pub const KEY: Vec2 = vec2(76.0, 44.0);
pub const GAP: f32 = 8.0;
pub const AROUND: Vec2 = vec2(24.0, 14.0);

/// The keyboard's own size on `page`, its room round the keys with it. (The
/// letters' page gives the height of both: the panel does not jump.)
pub fn size() -> Vec2 {
    let rows = 7.0;
    let columns = COLUMNS as f32;
    vec2(columns * KEY.x + (columns - 1.0) * GAP, rows * KEY.y + (rows - 1.0) * GAP) + AROUND * 2.0
}

/// Where key `cell` is, the keyboard's top left corner at `origin`.
pub fn rect(cell: &Cell, origin: Pos2) -> Rect {
    let min = pos2(
        origin.x + AROUND.x + cell.col as f32 * (KEY.x + GAP),
        origin.y + AROUND.y + cell.row as f32 * (KEY.y + GAP),
    );
    let span = cell.span as f32;
    Rect::from_min_size(min, vec2(span * KEY.x + (span - 1.0) * GAP, KEY.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(page: KeyPage, kind: CellKind) -> usize {
        cells(page).iter().position(|c| c.kind == kind).expect("the key")
    }

    fn down(c: char, can_erase: bool) -> CellKind {
        let (to, _) = step(KeyPage::Abc, find(KeyPage::Abc, CellKind::Char(c)), Way::Down, can_erase, None);
        cells(KeyPage::Abc)[to].kind
    }

    #[test]
    fn the_focus_goes_to_the_key_under_or_the_nearest() {
        assert_eq!(down('A', true), CellKind::Char('H'));
        assert_eq!(down('V', true), CellKind::Char('0'));
        assert_eq!(down('Z', true), CellKind::Char('3'));
        assert_eq!(down('9', true), CellKind::Erase);
        assert_eq!(down('9', false), CellKind::Done, "nothing to erase: that key is passed over");
        let done = find(KeyPage::Abc, CellKind::Done);
        let (up, _) = step(KeyPage::Abc, done, Way::Up, true, None);
        assert_eq!(cells(KeyPage::Abc)[up].kind, CellKind::Char('9'));
    }

    #[test]
    fn a_wide_key_goes_back_to_the_column_it_was_entered_by() {
        let five = find(KeyPage::Abc, CellKind::Char('9'));
        let (erase, from) = step(KeyPage::Abc, five, Way::Down, true, None);
        assert_eq!(step(KeyPage::Abc, erase, Way::Up, true, from).0, five);
    }

    #[test]
    fn the_edges_stop_the_focus_and_every_key_is_reached() {
        for page in [KeyPage::Abc, KeyPage::Accents] {
            let all = cells(page);
            let mut seen = vec![false; all.len()];
            let mut open = vec![0];
            while let Some(at) = open.pop() {
                if std::mem::replace(&mut seen[at], true) {
                    continue;
                }
                open.extend([Way::Up, Way::Down, Way::Left, Way::Right].map(|w| step(page, at, w, true, None).0));
            }
            assert!(seen.iter().all(|&s| s), "{page:?}: {seen:?}");
            assert_eq!(step(page, 0, Way::Up, true, None).0, 0);
            assert_eq!(step(page, 0, Way::Left, true, None).0, 0);
            let done = find(page, CellKind::Done);
            assert_eq!(step(page, done, Way::Right, true, None).0, done);
            assert_eq!(step(page, done, Way::Down, true, None).0, done);
        }
    }

    #[test]
    fn no_two_keys_touch_and_all_are_inside() {
        for page in [KeyPage::Abc, KeyPage::Accents] {
            let whole = Rect::from_min_size(Pos2::ZERO, size());
            let all: Vec<Rect> = cells(page).iter().map(|c| rect(c, Pos2::ZERO)).collect();
            for (n, r) in all.iter().enumerate() {
                assert!(whole.contains_rect(*r) && r.width() >= 24.0 && r.height() >= 24.0);
                assert!(all[..n].iter().all(|o| !o.intersects(*r)));
            }
        }
        assert_eq!(size(), vec2(628.0, 384.0));
    }
}
