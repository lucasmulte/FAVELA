//! What keys and buttons do, in the lines at the foot of a panel: each key's name in a small box, each button as its picture. (As the FAVELA's older
//! engine has it: `larp-gpu/src/menu/look.rs`, `parts`, GPL-3.0-or-later.)
//!
//! Lengths are in points, 1080 of them on a picture 1080 lines high.
use super::page::{How, Page, QUIET, Side, TEXT};

const LINE: f32 = 20.0;

/// A part of the line at the foot.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Peca {
    /// A key: its name in a small box.
    Tecla(String),
    /// A button's picture.
    Figura(&'static str),
    Texto(String),
}

/// A part as it lies in the foot: where it begins, and how wide it is.
pub(super) type Posta = (Peca, [f32; 2], f32);

/// Lays the parts of the foot in lines `wide` long, each group whole where it fits, and how high all is. `long`: how wide a text is with letters so
/// high.
pub(super) fn rodape(groups: Vec<Vec<Peca>>, wide: f32, long: &impl Fn(&str, f32) -> f32) -> (Vec<Posta>, f32) {
    const GAP: f32 = 4.0;
    const APART: f32 = 12.0;
    let width = |what: &Peca| match what {
        Peca::Tecla(name) => (long(name, 11.0) + 10.0).max(18.0),
        Peca::Figura(_) => 16.0,
        Peca::Texto(text) => long(text, 11.5) + 2.0,
    };
    let (mut laid, mut x, mut y) = (Vec::new(), 0.0f32, 0.0f32);
    for group in groups {
        let widths: Vec<f32> = group.iter().map(width).collect();
        let all = widths.iter().sum::<f32>() + GAP * widths.len().saturating_sub(1) as f32;
        if x > 0.0 && x + all > wide {
            (x, y) = (0.0, y + LINE);
        }
        for (what, room) in group.into_iter().zip(widths) {
            // (A sentence that is longer than what is left of the line gets one of its own.)
            if x > 0.0 && x + room > wide {
                (x, y) = (0.0, y + LINE);
            }
            let room = room.min(wide);
            laid.push((what, [x, y], room));
            x += room + GAP;
        }
        x += APART - GAP;
    }
    (laid, y + LINE)
}

/// The groups a sentence has between its dots (or between four blanks), what stands in braces being the names of keys: "{confirm} does it \u{b7}
/// {back} closes".
pub(super) fn grupos(sentence: &str, keys: &[(&str, &str)]) -> Vec<Vec<Peca>> {
    let key = |name: &str| Peca::Tecla(name.to_owned());
    let of = |group: &str| {
        let mut parts = Vec::new();
        for piece in group.split('{') {
            let (name, says) = piece.split_once('}').unwrap_or(("", piece));
            if let Some((_, names)) = keys.iter().find(|known| known.0 == name) {
                parts.extend(names.split_whitespace().filter(|name| *name != "/").map(key));
            }
            // (Arrows are keys as they stand.)
            let mut says = says.trim();
            while let Some(word) = says.split_whitespace().next().filter(|word| word.chars().all(|c| "\u{2190}\u{2191}\u{2192}\u{2193}".contains(c))) {
                parts.push(key(word));
                says = says[word.len()..].trim_start();
            }
            if !says.is_empty() {
                parts.push(Peca::Texto(says.to_owned()));
            }
        }
        parts
    };
    sentence.split('\u{b7}').flat_map(|part| part.split("    ")).map(of).filter(|parts| !parts.is_empty()).collect()
}

/// Draws the foot on a page, `point` being how much of the page a point is.
pub(super) fn poe(p: &mut Page, foot: Vec<Posta>, [left, top]: [f32; 2], point: f32) {
    let s = |n: f32| n * point;
    for (what, [x, y], room) in foot {
        let (x, y) = (left + s(x), top + s(y));
        match what {
            Peca::Tecla(name) => {
                p.ring([x, y + s(1.0)], [s(room), s(18.0)], s(4.0), s(1.3), QUIET);
                p.words([x, y + s(0.5)], [s(room), s(18.0)], name, How::of(TEXT).em(s(11.0)).at(Side::Middle));
            }
            Peca::Figura(name) => p.icon([x, y + s(2.0)], s(16.0), name),
            Peca::Texto(text) => p.words([x, y], [s(room), s(LINE)], text, How::of(QUIET).em(s(11.5))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_foot_goes_on_in_the_next_line_and_a_group_stays_whole() {
        let long = |text: &str, size: f32| text.chars().count() as f32 * size / 2.0;
        let group = || vec![Peca::Tecla("Esc".into()), Peca::Texto("back to the game".into())];
        let (one, high) = rodape(vec![group()], 400.0, &long);
        assert!(high == 20.0 && one.len() == 2 && one[1].1[0] > one[0].2);
        let (three, high) = rodape(vec![group(), group(), group()], 200.0, &long);
        assert!(high == 60.0 && three.chunks(2).all(|pair| pair[0].1[0] == 0.0 && pair[0].1[1] == pair[1].1[1]));
        assert!(rodape(vec![vec![Peca::Texto("a".repeat(99))]], 200.0, &long).0[0].2 <= 200.0);
    }

    #[test]
    fn a_sentence_becomes_keys_in_boxes_and_words() {
        let keys = [("confirm", "Enter / A"), ("tabs", "Q E")];
        let of = grupos("{confirm} does it \u{b7} {tabs}    \u{2191}\u{2193} a word", &keys);
        let key = |name: &str| Peca::Tecla(name.into());
        assert_eq!(of, [vec![key("Enter"), key("A"), Peca::Texto("does it".into())], vec![key("Q"), key("E")], vec![key("\u{2191}\u{2193}"), Peca::Texto("a word".into())]]);
        let mut page = Page::wide(40.0);
        poe(&mut page, rodape(of, 400.0, &|text: &str, size: f32| text.len() as f32 * size / 2.0).0, [1.0, 1.0], 0.1);
        assert_eq!(page.text(), ["Enter", "A", "does it", "Q", "E", "\u{2191}\u{2193}", "a word"]);
    }
}
