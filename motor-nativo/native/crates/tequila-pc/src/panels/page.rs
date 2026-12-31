//! What a panel says and where: words, boxes and columns, measured in the height of its text. Nothing of texels or of Windows.

/// Red, green, blue.
pub(super) type Colour = [u8; 3];

// The FAVELA's colours, as its menu of F10 and the older engine have them (`larp-gpu/src/menu/look.rs`, `colour`).
/// The ground of notices and fields, the glass of the small window, a card on it, the line that is chosen.
pub(super) const GROUND: Colour = [0x15, 0x15, 0x1f];
pub(super) const GLASS: Colour = [0x17, 0x18, 0x1b];
pub(super) const HEAD: Colour = [0x20, 0x20, 0x2b];
pub(super) const CHOSEN: Colour = [0x3a, 0x2d, 0x2e];
/// A quiet line, and the edge of what is not chosen.
pub(super) const LINE: Colour = [0x3d, 0x33, 0x38];
pub(super) const EDGE: Colour = [0x66, 0x50, 0x5d];
pub(super) const TEXT: Colour = [0xff, 0xf2, 0xe9];
pub(super) const QUIET: Colour = [0xc7, 0xb4, 0xb2];
/// Titles, the edge of a panel, what is chosen; and what is written on it.
pub(super) const ACCENT: Colour = [0xf3, 0xa5, 0x6c];
pub(super) const INK: Colour = [0x25, 0x18, 0x23];
pub(super) const VALUE: Colour = ACCENT;
/// The ring around the line that has the input.
pub(super) const FOCUS: Colour = [0xff, 0xd0, 0x9a];
/// The rarest of the achievements.
pub(super) const PLATINUM: Colour = [0xd6, 0xe2, 0xf4];
pub(super) const GOOD: Colour = [0xa9, 0xd7, 0xb5];
pub(super) const WARN: Colour = [0xff, 0xce, 0x92];
pub(super) const BAD: Colour = [0xd6, 0x73, 0x7c];

/// Where words stand in the room they have.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Side {
    Left,
    Middle,
    Right,
}

/// How words look.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct How {
    pub(super) colour: Colour,
    /// How much larger than the panel's text.
    pub(super) em: f32,
    pub(super) bold: bool,
    pub(super) side: Side,
    /// They go on in the next line. (Otherwise they are one line in the middle of their room, a little smaller where it is short and cut off where
    /// that does not do.)
    pub(super) wrap: bool,
}

impl How {
    pub(super) const fn of(colour: Colour) -> How {
        How { colour, em: 1.0, bold: false, side: Side::Left, wrap: false }
    }

    pub(super) const fn em(self, em: f32) -> How {
        How { em, ..self }
    }

    pub(super) const fn bold(self) -> How {
        How { bold: true, ..self }
    }

    pub(super) const fn at(self, side: Side) -> How {
        How { side, ..self }
    }

    pub(super) const fn wrap(self) -> How {
        How { wrap: true, ..self }
    }
}

#[derive(Clone, Debug)]
pub(super) enum Mark {
    Box { at: [f32; 2], size: [f32; 2], colour: Colour },
    Words { at: [f32; 2], size: [f32; 2], text: String, how: How },
    /// Numbers side by side, the last at the right, each as a column as high as it is large: one of `top` fills the room. Each of `lines` is a
    /// line across.
    Columns { at: [f32; 2], size: [f32; 2], numbers: Vec<f32>, top: f32, lines: Vec<f32>, colour: fn(f32) -> Colour },
    /// A box with round corners, which hides so much of what is under it; `line`: only a line so wide along the inside of its edge.
    Round { at: [f32; 2], size: [f32; 2], round: f32, colour: Colour, hides: f32, line: Option<f32> },
    /// A line with round ends.
    Stroke { from: [f32; 2], to: [f32; 2], wide: f32, colour: Colour },
    /// A picture of the kit ([`super::arte`]), as high as it is wide. (Nothing where there is none.)
    Icon { at: [f32; 2], side: f32, name: &'static str },
    /// A picture that fills its room, with round corners.
    Photo { at: [f32; 2], size: [f32; 2], round: f32, photo: Photo },
}

/// A picture row by row: red, green, blue and how much it covers, the colours multiplied by that.
#[derive(Clone)]
pub(super) struct Photo(pub(super) std::sync::Arc<tequila_overlay::overlay::trophy::Picture>);

impl std::fmt::Debug for Photo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Photo({:p})", std::sync::Arc::as_ptr(&self.0))
    }
}

/// The line along the edge of a panel, and how round its corners are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub(super) round: f32,
    pub(super) wide: f32,
    pub(super) colour: Colour,
    /// How much of the panel it hides.
    pub(super) hides: f32,
}

/// The one of a panel measured in the height of its text.
const FRAME: Frame = Frame { round: 0.75, wide: 0.09, colour: ACCENT, hides: 0.7 };

/// How much a panel covers of the picture under it.
const COVERS: f32 = 0.94;

/// A panel. (Everything lies in the order it was put there, but for the words, which lie over all of it.)
#[derive(Clone, Debug)]
pub(super) struct Page {
    pub(super) size: [f32; 2],
    pub(super) covers: f32,
    pub(super) ground: Colour,
    pub(super) frame: Frame,
    pub(super) marks: Vec<Mark>,
}

impl Page {
    pub(super) fn wide(width: f32) -> Page {
        Page { size: [width, 0.0], covers: COVERS, ground: GROUND, frame: FRAME, marks: Vec::new() }
    }

    /// Room as high as this below what there is: where it begins.
    pub(super) fn more(&mut self, height: f32) -> f32 {
        let y = self.size[1];
        self.size[1] += height;
        y
    }

    pub(super) fn fill(&mut self, at: [f32; 2], size: [f32; 2], colour: Colour) {
        self.marks.push(Mark::Box { at, size, colour });
    }

    /// A box with round corners.
    pub(super) fn round(&mut self, at: [f32; 2], size: [f32; 2], round: f32, colour: Colour) {
        self.marks.push(Mark::Round { at, size, round, colour, hides: 1.0, line: None });
    }

    /// A box that hides all of what is under it, also where the panel does not.
    pub(super) fn fill_over(&mut self, at: [f32; 2], size: [f32; 2], colour: Colour) {
        self.round(at, size, 0.0, colour);
    }

    /// A line so wide along the inside of the edge of such a box.
    pub(super) fn ring(&mut self, at: [f32; 2], size: [f32; 2], round: f32, wide: f32, colour: Colour) {
        self.marks.push(Mark::Round { at, size, round, colour, hides: 1.0, line: Some(wide) });
    }

    pub(super) fn stroke(&mut self, from: [f32; 2], to: [f32; 2], wide: f32, colour: Colour) {
        self.marks.push(Mark::Stroke { from, to, wide, colour });
    }

    pub(super) fn icon(&mut self, at: [f32; 2], side: f32, name: &'static str) {
        self.marks.push(Mark::Icon { at, side, name });
    }

    pub(super) fn words(&mut self, at: [f32; 2], size: [f32; 2], text: impl Into<String>, how: How) {
        self.marks.push(Mark::Words { at, size, text: text.into(), how });
    }

    /// A thin line across, `margin` from both sides.
    pub(super) fn rule(&mut self, margin: f32) {
        let y = self.more(0.06);
        self.fill([margin, y], [self.size[0] - 2.0 * margin, 0.06], LINE);
    }

    /// All words on it, for tests.
    #[cfg(test)]
    pub(super) fn text(&self) -> Vec<&str> {
        let words = |m| if let &Mark::Words { ref text, .. } = m { Some(text.as_str()) } else { None };
        self.marks.iter().filter_map(words).collect()
    }
}
