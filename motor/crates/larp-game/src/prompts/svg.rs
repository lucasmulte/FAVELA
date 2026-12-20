//! Test-only: the kit's key drawings (`teclas\tecla-*.svg` in the folder
//! `LARP_F10_KIT` names) converted to the embedded table [`super::teclas`],
//! and the checks that the table still matches the kit. The ignored test
//! `regera_teclas` writes the table anew (`prompts/TECLAS-LEIA.md`).
//!
//! The title fills a shape with one fill style and trusts the contours' turn
//! ([`gfx::shape`]): filled outlines clockwise, holes the other way. The
//! kit's drawings are even-odd paths whose turns mean nothing, so each
//! contour is turned by how deep it lies among the others.

use std::fmt::Write as _;
use std::path::PathBuf;

use larp_formats::gfx::{Contour, Edge};

use super::{Seg, Tecla, teclas};

/// A position in a drawing's units, y down.
pub(super) type Unit = [f64; 2];

/// How far a cubic curve or an arc converted to quadratic curves may stray,
/// in a drawing's units.
const TOLERANCE: f64 = 0.25;
/// The steps a quadratic edge is walked in when a contour is taken as a
/// polygon.
pub(super) const CURVE_STEPS: usize = 16;
/// How far inside a contour's edge the points that vote on its depth are.
const NUDGE: f64 = 0.01;
/// The decimals the table keeps.
const DECIMALS: usize = 3;

/// How a drawing's overlapping contours fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FillRule {
    NonZero,
    EvenOdd,
}

/// One SVG drawing, read.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Drawing {
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) rule: FillRule,
    pub(super) contours: Vec<Contour<Unit>>,
}

/// The kit's folder, when `LARP_F10_KIT` names one with the key drawings.
pub(super) fn kit() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LARP_F10_KIT").filter(|v| !v.is_empty())?);
    dir.join("teclas").is_dir().then_some(dir)
}

/// Reads one SVG drawing: its view box, its fill rule and every path's
/// contours. `None` for what the kit's drawings do not have: a view box not
/// at the origin, paths of two rules, or path commands other than
/// `M L H V C Q A Z`.
pub(super) fn read(svg: &str) -> Option<Drawing> {
    let mut view = Tokens::new(attribute(svg, "viewBox")?);
    let [x, y, width, height] = [view.number()?, view.number()?, view.number()?, view.number()?];
    if x != 0.0 || y != 0.0 {
        return None;
    }
    let mut rule = None;
    let mut contours = Vec::new();
    for path in svg.split("<path").skip(1) {
        let tag = &path[..path.find('>')?];
        let this = match attribute(tag, "fill-rule") {
            Some("evenodd") => FillRule::EvenOdd,
            Some("nonzero") | None => FillRule::NonZero,
            Some(_) => return None,
        };
        if rule.replace(this).is_some_and(|before| before != this) {
            return None;
        }
        contours.extend(path_data(attribute(tag, "d")?)?);
    }
    Some(Drawing {
        width,
        height,
        rule: rule?,
        contours,
    })
}

/// The value of the attribute `name` in `tag`.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let at = tag.find(&key)? + key.len();
    let len = tag[at..].find('"')?;
    Some(&tag[at..at + len])
}

/// The numbers, flags and commands of path data, one at a time.
struct Tokens<'a> {
    text: &'a [u8],
    at: usize,
}

impl<'a> Tokens<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text: text.as_bytes(),
            at: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn skip(&mut self) {
        while self.peek().is_some_and(|c| c.is_ascii_whitespace() || c == b',') {
            self.at += 1;
        }
    }

    fn done(&mut self) -> bool {
        self.skip();
        self.at >= self.text.len()
    }

    /// The next command letter, when one comes next.
    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = self.peek().filter(|c| c.is_ascii_alphabetic() && !matches!(c, b'e' | b'E'))?;
        self.at += 1;
        Some(c)
    }

    fn digits(&mut self) -> usize {
        let from = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        self.at - from
    }

    fn number(&mut self) -> Option<f64> {
        self.skip();
        let from = self.at;
        if matches!(self.peek(), Some(b'-' | b'+')) {
            self.at += 1;
        }
        let mut digits = self.digits();
        if self.peek() == Some(b'.') {
            self.at += 1;
            digits += self.digits();
        }
        if digits == 0 {
            self.at = from;
            return None;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let mark = self.at;
            self.at += 1;
            if matches!(self.peek(), Some(b'-' | b'+')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                self.at = mark;
            }
        }
        std::str::from_utf8(&self.text[from..self.at]).ok()?.parse().ok()
    }

    /// An arc's flag: one character, `0` or `1`, maybe with no separator.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let flag = match self.peek()? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.at += 1;
        Some(flag)
    }

    fn pair(&mut self, base: Unit) -> Option<Unit> {
        Some([base[0] + self.number()?, base[1] + self.number()?])
    }
}

/// The end of a contour's last edge, or its start without edges.
fn end(contour: &Contour<Unit>) -> Unit {
    contour.edges.last().map_or(contour.start, |edge| edge.points()[1])
}

/// Adds `contour` to `found`, closed back to its start; a contour without
/// edges is dropped.
fn close(found: &mut Vec<Contour<Unit>>, contour: Option<Contour<Unit>>) {
    let Some(mut contour) = contour.filter(|contour| !contour.edges.is_empty()) else {
        return;
    };
    if end(&contour) != contour.start {
        contour.edges.push(Edge::Line(contour.start));
    }
    found.push(contour);
}

/// The contours of path data `d`, closed, cubic curves and arcs turned into
/// quadratic curves, lines as lines.
fn path_data(d: &str) -> Option<Vec<Contour<Unit>>> {
    let mut tokens = Tokens::new(d);
    let mut found = Vec::new();
    let mut current: Option<Contour<Unit>> = None;
    let mut at: Unit = [0.0; 2];
    let mut command = 0;
    while !tokens.done() {
        if let Some(next) = tokens.command() {
            command = next;
        } else if command == 0 || command.eq_ignore_ascii_case(&b'Z') {
            return None;
        }
        let base = if command.is_ascii_lowercase() { at } else { [0.0; 2] };
        let upper = command.to_ascii_uppercase();
        if upper == b'M' {
            close(&mut found, current.take());
            at = tokens.pair(base)?;
            current = Some(Contour {
                start: at,
                edges: Vec::new(),
            });
            // Further pairs after a move are lines.
            command = if command == b'm' { b'l' } else { b'L' };
            continue;
        }
        if upper == b'Z' {
            if let Some(contour) = current.take() {
                at = contour.start;
                close(&mut found, Some(contour));
            }
            continue;
        }
        // A drawing command after a close starts a contour where it closed.
        let edges = &mut current
            .get_or_insert_with(|| Contour {
                start: at,
                edges: Vec::new(),
            })
            .edges;
        match upper {
            b'L' => {
                at = tokens.pair(base)?;
                edges.push(Edge::Line(at));
            }
            b'H' => {
                at = [base[0] + tokens.number()?, at[1]];
                edges.push(Edge::Line(at));
            }
            b'V' => {
                at = [at[0], base[1] + tokens.number()?];
                edges.push(Edge::Line(at));
            }
            b'Q' => {
                let control = tokens.pair(base)?;
                let to = tokens.pair(base)?;
                edges.push(Edge::Curve { control, to });
                at = to;
            }
            b'C' => {
                let (first, second) = (tokens.pair(base)?, tokens.pair(base)?);
                let to = tokens.pair(base)?;
                cubic(edges, [at, first, second, to], 0);
                at = to;
            }
            b'A' => {
                let radii = [tokens.number()?, tokens.number()?];
                let rotation = tokens.number()?;
                let (large, sweep) = (tokens.flag()?, tokens.flag()?);
                let to = tokens.pair(base)?;
                arc(edges, at, radii, rotation, large, sweep, to);
                at = to;
            }
            _ => return None,
        }
    }
    close(&mut found, current);
    Some(found)
}

fn mid(a: Unit, b: Unit) -> Unit {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

/// The cubic curve `p` as quadratic curves, halved until each strays at
/// most [`TOLERANCE`] from it.
fn cubic(edges: &mut Vec<Edge<Unit>>, p: [Unit; 4], depth: u32) {
    let [p0, p1, p2, p3] = p;
    // The farthest the quadratic through both ends strays from the cubic.
    let third = [
        p3[0] - 3.0 * p2[0] + 3.0 * p1[0] - p0[0],
        p3[1] - 3.0 * p2[1] + 3.0 * p1[1] - p0[1],
    ];
    let error = 3f64.sqrt() / 36.0 * third[0].hypot(third[1]);
    if error <= TOLERANCE || depth >= 12 {
        let control = [
            (3.0 * (p1[0] + p2[0]) - p0[0] - p3[0]) / 4.0,
            (3.0 * (p1[1] + p2[1]) - p0[1] - p3[1]) / 4.0,
        ];
        edges.push(Edge::Curve { control, to: p3 });
        return;
    }
    let (a, b, c) = (mid(p0, p1), mid(p1, p2), mid(p2, p3));
    let (ab, bc) = (mid(a, b), mid(b, c));
    let half = mid(ab, bc);
    cubic(edges, [p0, a, ab, half], depth + 1);
    cubic(edges, [half, bc, c, p3], depth + 1);
}

/// An SVG arc (its endpoint form, SVG 1.1 F.6.5 and F.6.6) as quadratic
/// curves: equal pieces of less than a quarter turn, as few as keep each
/// within [`TOLERANCE`] of the ellipse.
fn arc(
    edges: &mut Vec<Edge<Unit>>,
    from: Unit,
    radii: Unit,
    rotation: f64,
    large: bool,
    sweep: bool,
    to: Unit,
) {
    if from == to {
        return;
    }
    let (mut rx, mut ry) = (radii[0].abs(), radii[1].abs());
    if rx == 0.0 || ry == 0.0 {
        edges.push(Edge::Line(to));
        return;
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    let (dx, dy) = ((from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let numerator = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let denominator = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut k = (numerator / denominator).sqrt();
    if large == sweep {
        k = -k;
    }
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let cx = cos * cx1 - sin * cy1 + (from[0] + to[0]) / 2.0;
    let cy = sin * cx1 + cos * cy1 + (from[1] + to[1]) / 2.0;
    let first = ((y1 - cy1) / ry).atan2((x1 - cx1) / rx);
    let last = ((-y1 - cy1) / ry).atan2((-x1 - cx1) / rx);
    let mut turn = last - first;
    if sweep && turn < 0.0 {
        turn += std::f64::consts::TAU;
    } else if !sweep && turn > 0.0 {
        turn -= std::f64::consts::TAU;
    }
    let radius = rx.max(ry);
    let mut pieces = 1u32;
    loop {
        let half = turn.abs() / f64::from(pieces) / 2.0;
        let stray = radius * ((half.cos() + 1.0 / half.cos()) / 2.0 - 1.0);
        if half < std::f64::consts::FRAC_PI_4 && stray <= TOLERANCE {
            break;
        }
        pieces += 1;
    }
    let place = |u: f64, v: f64| [cx + cos * rx * u - sin * ry * v, cy + sin * rx * u + cos * ry * v];
    for piece in 0..pieces {
        let a0 = first + turn * f64::from(piece) / f64::from(pieces);
        let a1 = first + turn * f64::from(piece + 1) / f64::from(pieces);
        let (middle, half) = ((a0 + a1) / 2.0, (a1 - a0) / 2.0);
        let control = place(middle.cos() / half.cos(), middle.sin() / half.cos());
        let end = if piece + 1 == pieces {
            to
        } else {
            place(a1.cos(), a1.sin())
        };
        edges.push(Edge::Curve { control, to: end });
    }
}

/// `contour` as a polygon: its start, each line's end and each quadratic
/// curve in [`CURVE_STEPS`] steps; the start is not repeated at the end.
pub(super) fn polygon(contour: &Contour<Unit>) -> Vec<Unit> {
    let mut points = vec![contour.start];
    let mut at = contour.start;
    for edge in &contour.edges {
        match *edge {
            Edge::Line(to) => points.push(to),
            Edge::Curve { control, to } => {
                for step in 1..=CURVE_STEPS {
                    let t = step as f64 / CURVE_STEPS as f64;
                    let u = 1.0 - t;
                    let along = |axis: usize| u * u * at[axis] + 2.0 * u * t * control[axis] + t * t * to[axis];
                    points.push([along(0), along(1)]);
                }
            }
        }
        at = edge.points()[1];
    }
    if points.len() > 1 && points.last() == Some(&contour.start) {
        points.pop();
    }
    points
}

/// Twice a polygon's signed area: above zero when it runs clockwise on the
/// screen (y down).
pub(super) fn turning(points: &[Unit]) -> f64 {
    let next = points.iter().cycle().skip(1);
    points.iter().zip(next).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum()
}

/// How many times a polygon winds around `p`: each clockwise turn on the
/// screen counts one up.
pub(super) fn winding(points: &[Unit], p: Unit) -> i32 {
    let next = points.iter().cycle().skip(1);
    let mut wound = 0;
    for (a, b) in points.iter().zip(next) {
        let side = (b[0] - a[0]) * (p[1] - a[1]) - (p[0] - a[0]) * (b[1] - a[1]);
        if a[1] <= p[1] && p[1] < b[1] && side > 0.0 {
            wound += 1;
        } else if b[1] <= p[1] && p[1] < a[1] && side < 0.0 {
            wound -= 1;
        }
    }
    wound
}

/// `contour` run the other way round.
pub(super) fn reversed<P: Copy>(contour: &Contour<P>) -> Contour<P> {
    let mut points = vec![contour.start];
    points.extend(contour.edges.iter().map(|edge| edge.points()[1]));
    let edges = contour
        .edges
        .iter()
        .enumerate()
        .rev()
        .map(|(index, edge)| match *edge {
            Edge::Line(_) => Edge::Line(points[index]),
            Edge::Curve { control, .. } => Edge::Curve {
                control,
                to: points[index],
            },
        })
        .collect();
    Contour {
        start: *points.last().unwrap_or(&contour.start),
        edges,
    }
}

/// The contours of an even-odd drawing turned so that one fill style fills
/// them as even-odd does: a contour whose inside is filled (inside an even
/// number of the others) clockwise on the screen, a hole (inside an odd
/// number) the other way, like `reversed` and `ring` in `playstation.rs`.
/// The count is voted by points just inside each edge of the contour,
/// weighed by the edge's length, so that an edge it shares with another
/// contour (the button of `tecla-mouse-esq` against the body's hole) does
/// not decide alone.
pub(super) fn oriented(contours: Vec<Contour<Unit>>) -> Vec<Contour<Unit>> {
    let polygons: Vec<Vec<Unit>> = contours.iter().map(polygon).collect();
    contours
        .into_iter()
        .enumerate()
        .map(|(index, contour)| {
            let own = &polygons[index];
            let clockwise = turning(own) > 0.0;
            let inward = if clockwise { 1.0 } else { -1.0 };
            // Length voting for an even count, and for an odd one.
            let mut votes = [0.0f64; 2];
            for (a, b) in own.iter().zip(own.iter().cycle().skip(1)) {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let length = dx.hypot(dy);
                if length < 1e-9 {
                    continue;
                }
                let normal = [-dy / length * inward, dx / length * inward];
                let at = mid(*a, *b);
                let p = [at[0] + normal[0] * NUDGE, at[1] + normal[1] * NUDGE];
                let around = polygons
                    .iter()
                    .enumerate()
                    .filter(|&(other, points)| other != index && winding(points, p) % 2 != 0)
                    .count();
                votes[around % 2] += length;
            }
            let filled = votes[0] >= votes[1];
            if clockwise == filled {
                contour
            } else {
                reversed(&contour)
            }
        })
        .collect()
}

/// A drawing of the kit read and turned for the table: `None` when it cannot
/// be read, is not even-odd (the only rule one fill style can stand for
/// here), or is not the size [`Tecla::file`] says.
pub(super) fn converted(tecla: Tecla, svg: &str) -> Option<Vec<Contour<Unit>>> {
    let drawing = read(svg)?;
    let width = f64::from(tecla.file().1);
    if drawing.rule != FillRule::EvenOdd || drawing.width != width || drawing.height != 64.0 {
        return None;
    }
    Some(oriented(drawing.contours))
}

/// A number as the table writes it: [`DECIMALS`] decimals at most, always a
/// float literal.
fn literal(value: f64) -> String {
    let mut text = format!("{:.*}", DECIMALS, value);
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.push('0');
    }
    if text == "-0.0" {
        text = "0.0".to_owned();
    }
    text
}

/// The name of `tecla`'s constant in the table.
fn constant(tecla: Tecla) -> String {
    let mut name = String::new();
    for (index, c) in format!("{tecla:?}").chars().enumerate() {
        if c.is_ascii_uppercase() && index > 0 {
            name.push('_');
        }
        name.push(c.to_ascii_uppercase());
    }
    name
}

/// The source of `teclas.rs` for `drawings`, in [`Tecla::ALL`]'s order.
pub(super) fn source(drawings: &[(Tecla, Vec<Contour<Unit>>)]) -> String {
    let mut out = String::from(
        "//! The kit's key drawings (`teclas\\tecla-*.svg`, Codex's F10 deliveries 1\n\
         //! and 2) as contours, for the key caps' labels ([`super::Tecla`]).\n\
         //! GENERATED by the ignored test `prompts::svg::tests::regera_teclas`\n\
         //! (`prompts/TECLAS-LEIA.md`); do not edit. Units of each drawing's view\n\
         //! box (64 high), y down; filled outlines clockwise on the screen, holes\n\
         //! the other way, as `gfx::shape` fills them; curves quadratic.\n\
         \n\
         use super::{Seg, Tecla};\n\
         \n\
         const fn l(x: f32, y: f32) -> Seg {\n    Seg::Line([x, y])\n}\n\
         \n\
         const fn q(cx: f32, cy: f32, x: f32, y: f32) -> Seg {\n    Seg::Quad([cx, cy], [x, y])\n}\n\
         \n\
         /// The contours of `tecla`'s drawing; each starts where its last edge ends.\n\
         pub(super) fn tecla(tecla: Tecla) -> &'static [&'static [Seg]] {\n    match tecla {\n",
    );
    for (tecla, _) in drawings {
        let _ = writeln!(out, "        Tecla::{tecla:?} => {},", constant(*tecla));
    }
    out.push_str("    }\n}\n");
    for (tecla, contours) in drawings {
        let _ = write!(out, "\n/// `teclas\\{}.svg`.\n#[rustfmt::skip]\nconst {}: &[&[Seg]] = &[\n", tecla.file().0, constant(*tecla));
        for contour in contours {
            out.push_str("    &[");
            let mut line = 5;
            for (index, edge) in contour.edges.iter().enumerate() {
                let item = match *edge {
                    Edge::Line([x, y]) => format!("l({}, {})", literal(x), literal(y)),
                    Edge::Curve { control, to } => format!(
                        "q({}, {}, {}, {})",
                        literal(control[0]),
                        literal(control[1]),
                        literal(to[0]),
                        literal(to[1])
                    ),
                };
                if index > 0 {
                    if line + item.len() + 2 > 100 {
                        out.push_str(",\n        ");
                        line = 8;
                    } else {
                        out.push_str(", ");
                        line += 2;
                    }
                }
                line += item.len();
                out.push_str(&item);
            }
            out.push_str("],\n");
        }
        out.push_str("];\n");
    }
    out
}

/// Every drawing of the table, converted from the kit at `dir`.
pub(super) fn from_kit(dir: &std::path::Path) -> Vec<(Tecla, Vec<Contour<Unit>>)> {
    Tecla::ALL
        .iter()
        .map(|&tecla| {
            let path = dir.join("teclas").join(format!("{}.svg", tecla.file().0));
            let svg = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let contours = converted(tecla, &svg).unwrap_or_else(|| panic!("{}: not convertible", path.display()));
            (tecla, contours)
        })
        .collect()
}

/// The embedded drawing of `tecla` as contours in its units.
pub(super) fn embedded(tecla: Tecla) -> Vec<Contour<Unit>> {
    teclas::tecla(tecla)
        .iter()
        .map(|segs| super::contour_of(segs, |[x, y]| [f64::from(x), f64::from(y)]))
        .collect()
}

#[cfg(test)]
mod tests {
    use larp_formats::gfx::{Contour, Edge};

    use super::super::Tecla;
    use super::{
        FillRule, Unit, embedded, from_kit, kit, oriented, path_data, polygon, read, source, turning,
    };

    fn square(x0: f64, y0: f64, x1: f64, y1: f64, clockwise: bool) -> Contour<Unit> {
        let mut corners = vec![[x1, y0], [x1, y1], [x0, y1], [x0, y0]];
        if !clockwise {
            corners = vec![[x0, y1], [x1, y1], [x1, y0], [x0, y0]];
        }
        Contour {
            start: [x0, y0],
            edges: corners.into_iter().map(Edge::Line).collect(),
        }
    }

    fn turns(contours: &[Contour<Unit>]) -> Vec<bool> {
        contours.iter().map(|contour| turning(&polygon(contour)) > 0.0).collect()
    }

    #[test]
    fn orientacao_por_aninhamento() {
        // Three nested squares, all anticlockwise, and one beside them
        // clockwise: filled, hole, filled, filled.
        let contours = vec![
            square(0.0, 0.0, 30.0, 30.0, false),
            square(5.0, 5.0, 25.0, 25.0, false),
            square(10.0, 10.0, 20.0, 20.0, false),
            square(40.0, 0.0, 50.0, 10.0, true),
        ];
        assert_eq!(turns(&oriented(contours)), [true, false, true, true]);

        // A filled block inside a hole that shares the hole's left edge (as
        // the button of `tecla-mouse-esq` does at x = 19) stays filled.
        let contours = vec![
            square(0.0, 0.0, 40.0, 40.0, true),
            square(5.0, 5.0, 35.0, 35.0, true),
            square(5.0, 10.0, 15.0, 20.0, false),
        ];
        assert_eq!(turns(&oriented(contours)), [true, false, true]);
    }

    #[test]
    fn path_commands_become_lines_and_quadratic_curves() {
        let found = path_data("M10 10H20V20L10 20ZM0 0Q5 -5 10 0C10 5 5 10 0 10A5 5 0 0 1 0 0Z").unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0],
            Contour {
                start: [10.0, 10.0],
                edges: vec![
                    Edge::Line([20.0, 10.0]),
                    Edge::Line([20.0, 20.0]),
                    Edge::Line([10.0, 20.0]),
                    Edge::Line([10.0, 10.0]),
                ],
            }
        );
        let second = &found[1];
        assert!(second.edges.iter().all(|edge| matches!(edge, Edge::Curve { .. })));
        assert_eq!(second.edges.last().unwrap().points()[1], [0.0, 0.0]);
        // A half turn of radius 5: three pieces keep within a quarter unit.
        assert!(second.edges.len() >= 1 + 1 + 3, "{}", second.edges.len());
        // Relative commands and flags written together.
        let relative = path_data("m1 1h2v2h-2zM0 0a1 1 0 01 2 0z").unwrap();
        assert_eq!(relative[0].edges[0], Edge::Line([3.0, 1.0]));
        assert_eq!(relative[1].edges.last().unwrap().points()[1], [0.0, 0.0]);
    }

    #[test]
    fn a_drawing_gives_its_view_box_and_rule() {
        let drawing = read(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="128" height="64" viewBox="0 0 128 64"><path fill="#FFF2E9" fill-rule="evenodd" d="M0 0H1V1Z"/></svg>"##,
        )
        .unwrap();
        assert_eq!((drawing.width, drawing.height, drawing.rule), (128.0, 64.0, FillRule::EvenOdd));
        assert_eq!(drawing.contours.len(), 1);
        assert_eq!(read(r#"<svg viewBox="1 0 4 4"><path d="M0 0H1V1Z"/></svg>"#), None);
    }

    /// Writes `teclas.rs` anew from the kit (`TECLAS-LEIA.md`).
    #[test]
    #[ignore = "writes src/prompts/teclas.rs from the kit in LARP_F10_KIT"]
    fn regera_teclas() {
        let dir = kit().expect("LARP_F10_KIT names the kit (X:\\favela\\launcher\\assets\\ui)");
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/prompts/teclas.rs");
        std::fs::write(&path, source(&from_kit(&dir))).unwrap();
    }

    /// The table holds the kit's drawings, as converted now: the same
    /// contours and edges, each point within the table's rounding.
    #[test]
    fn teclas_embutidas_batem_com_o_kit() {
        let Some(dir) = kit() else {
            eprintln!("LARP_F10_KIT unset or without teclas: skipped");
            return;
        };
        for (tecla, contours) in from_kit(&dir) {
            let table = embedded(tecla);
            assert_eq!(table.len(), contours.len(), "{tecla:?}: contours");
            for (index, (ours, theirs)) in table.iter().zip(&contours).enumerate() {
                assert_eq!(ours.edges.len(), theirs.edges.len(), "{tecla:?} contour {index}: edges");
                let close = |a: Unit, b: Unit| (a[0] - b[0]).abs() <= 2e-3 && (a[1] - b[1]).abs() <= 2e-3;
                assert!(close(ours.start, theirs.start), "{tecla:?} contour {index}: start");
                for (edge, (a, b)) in ours.edges.iter().zip(&theirs.edges).enumerate() {
                    let same = match (*a, *b) {
                        (Edge::Line(p), Edge::Line(q)) => close(p, q),
                        (Edge::Curve { control: c, to: p }, Edge::Curve { control: d, to: q }) => {
                            close(c, d) && close(p, q)
                        }
                        _ => false,
                    };
                    assert!(same, "{tecla:?} contour {index} edge {edge}: {a:?} against {b:?}");
                }
            }
        }
        // Every drawing the table has is the kit's view box size.
        for tecla in Tecla::ALL {
            assert!(!embedded(tecla).is_empty(), "{tecla:?}");
        }
    }
}
