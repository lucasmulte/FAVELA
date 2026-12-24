//! Infinities stopped where they are made (FAVELA 23/12, s28-nascentes; `LARP_FINITE_SOURCES`,
//! off by default).
//!
//! The console's legacy product is +0 where a factor is 0, whatever the other one is. The lowering
//! writes that out, `select (a == 0 || b == 0), +0, a * b`, because an infinity or a NaN times
//! zero is a NaN. Where the other factor can be neither, the plain product says the same. This
//! pass works out what every value of the program may be ([`Span`]: a fixed point over all of
//! them, loops too) and leaves each product only what it has to ask:
//!
//! - nothing: the plain product (`+ 0` behind it where the sign of its zero is asked for);
//! - about one factor: the test of that one;
//! - about both: whether the product is a number other than 0, else +0 (the idea of
//!   `LARP_LEGACY_AFTER`, FAVELA `s28-solto`), one test for two.
//!
//! In a program of vertices none is left plain: of plain products the host's compiler takes
//! `k * (x * y)` for `(k * x) * y`, a unit in the last place away (FAVELA `s28-guardas`, on the
//! card, 22/12), and what a depth pass makes of a vertex and what the colour pass behind it makes
//! have to agree to the bit. The one test and its select keep a chain in its order.
//!
//! What a program can prove by itself is little: of the title's products one in five
//! ([`Trust::Nothing`]). An infinity may come of the program's own arithmetic (a reciprocal, a
//! root, a logarithm, an exponential) or out of memory, and to stop the first kind alone frees one
//! in twenty more. So the world is closed ([`Trust::Memory`]): every program stops its own
//! infinities where they are made, those that reach a product still asked about or a write, and
//! takes what it reads for numbers. `min(1 / x, 2^60)` is one instruction beside a reciprocal; the
//! tests it spares are two and a select for every product behind it.
//!
//! What a stopped infinity does to what reads it: a sum, a product, a minimum, a maximum, a
//! saturate, a comparison, an exponential of -2^60 give what they gave of the infinity, or a
//! number of its size for it. A source is left as it is where the program asks for the infinity
//! itself: a test of class, a comparison with something as large ([`Flow::questions`]), a vertex's
//! position (a primitive goes away by it). And where the program may make a NaN of it (0 times it
//! outside the rule, one taken from another: [`Flow::births`]) or have a NaN of the source itself
//! (the root of a number below 0), and does not write that: what its own clamps make of the NaN
//! stays what it was. One that is written is stopped for all that, the others take it for a
//! number; [`Limits::nans`] stops all of them.
//!
//! What is taken for granted is wrong where memory does hold an infinity: written by the title's
//! own processor code, or by a program this pass left alone. A zero times it is a NaN then, and
//! where that shows it shows plainly.

use std::collections::{HashMap, HashSet};

use super::opt::{self, Effect};
use super::{Attr, Bin, Cast, Const, Inst, Module, Op, Term, Ty, TypeDef, V, for_each_operand, pred};

type Why = &'static str;

const MALFORMED: Why = "finite sources: the rewritten program is not well formed";
const UNSETTLED: Why = "finite sources: what the values may be does not settle";

/// The largest number, and the smallest the card tells from 0.
const MOST: f64 = f32::MAX as f64;
const LEAST: f64 = f32::MIN_POSITIVE as f64;
/// The same of a 16-bit float; from the second on, one becomes an infinity.
const HALF_MOST: f64 = 65504.0;
const HALF_OVER: f64 = 65520.0;
const HALF_LEAST: f64 = 6.2e-5;
/// What a number out of memory does not pass.
const MEMORY: f64 = (1u64 << 40) as f64;
/// What an infinity becomes: large enough that no reciprocal of a number the title means is cut
/// (1 / 8.7e-19), small enough that the product of two is one still. An exponential's own.
const STOP: u32 = 0x5D80_0000;
const STOP_EXP: u32 = 0x6F80_0000;
/// A comparison with a constant from here on asks for an infinity (2^58).
const AS_LARGE: f32 = 288_230_376_151_711_744.0;
/// The rounds in which the values have to settle, and the changes of a join before it is widened.
const ROUNDS: usize = 64;
const PATIENCE: u8 = 2;
/// The ends a widened range goes to, one after the other.
const LADDER: [f64; 14] = [
    0.0,
    1.0,
    2.0,
    16.0,
    256.0,
    65536.0,
    16777216.0,
    4294967296.0,
    2199023255552.0,
    1.441151880758559e17,
    3.689348814741910e19,
    1.208925819614629e24,
    1.267650600228229e30,
    4.253529586511731e37,
];
/// The reader that stands for a branch on a value.
const BRANCH: u32 = u32::MAX;
/// The fast-math flags that let a compiler write a NaN or an infinity off.
const LOOSE: u8 = 1 | 2 | 4;
/// The most readers followed to learn whether the sign of a zero is asked for.
const FOLLOWED: u32 = 96;

// `dx.op` codes.
const FABS: i64 = 6;
const SATURATE: i64 = 7;
const EXP: i64 = 21;
const FRC: i64 = 22;
const LOG: i64 = 23;
const SQRT: i64 = 24;
const RSQRT: i64 = 25;
const FMAX: i64 = 35;
const FMIN: i64 = 36;
const FMAD: i64 = 46;

/// What is taken for granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Trust {
    /// Nothing: what the program proves. No infinity is stopped then: to stop them costs more than
    /// it frees.
    Nothing,
    /// That memory holds numbers, none past 2^40 (textures, buffers, constants, inputs, group
    /// memory, floats made of whole numbers' bits).
    #[default]
    Memory,
    /// That a sum or a product of numbers is a number, too.
    Sums,
}

/// What the pass may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Limits {
    pub trust: Trust,
    /// Whether the zero may be asked of the product (not on an AMD host, whose driver takes the
    /// ordered "not equal" for the unordered one).
    pub after: bool,
    /// The number of the output that is a vertex's position.
    pub position: Option<u32>,
    /// Whether it is a program of vertices, none of whose products is left plain (see the module
    /// notes).
    pub vertices: bool,
    /// Whether the sources are stopped too that give a NaN, or an infinity the program makes one
    /// of, and that it does not write.
    pub nans: bool,
}

/// What the pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Stopped {
    /// The products under the rule.
    pub ruled: u32,
    /// Those with nothing to ask, and those of them written with `+ 0`.
    pub plain: u32,
    pub signed: u32,
    /// Those with one factor asked for two, and those with the zero asked of the product.
    pub one: u32,
    pub after: u32,
    /// Those left as they were.
    pub left: u32,
    /// The sources stopped, and the instructions that took.
    pub sources: u32,
    pub clamps: u32,
    /// The sources left because something asks for the infinity, and because the program makes a
    /// NaN of it (or has one of the source).
    pub asked: u32,
    pub nans: u32,
    /// The values written that may be an infinity still.
    pub leaks: u32,
}

/// What a float may be, or a register that holds the bits of one.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    /// The numbers it may be, the lowest and the highest; none: `low > high`.
    low: f64,
    high: f64,
    /// None of them is closer to 0 than this; 0.0: it may be 0.
    least: f64,
    /// Whether it may be a NaN, +infinity, -infinity.
    nan: bool,
    up: bool,
    down: bool,
}

impl Span {
    /// No value (yet).
    const NOTHING: Span = Span { low: 1.0, high: -1.0, least: 0.0, nan: false, up: false, down: false };
    const ZERO: Span = Span { low: 0.0, high: 0.0, least: 0.0, nan: false, up: false, down: false };
    const ANY: Span = Span { low: -MOST, high: MOST, least: 0.0, nan: true, up: true, down: true };

    /// The numbers whose size does not pass `most`.
    fn within(most: f64) -> Span {
        Span { low: -most, high: most, ..Span::ZERO }
    }

    fn number(x: f32) -> Span {
        if x.is_nan() {
            Span { nan: true, ..Span::NOTHING }
        } else if x.is_infinite() {
            Span { up: x > 0.0, down: x < 0.0, ..Span::NOTHING }
        } else if x.abs() < f32::MIN_POSITIVE {
            Span::ZERO
        } else {
            let x = f64::from(x);
            Span { low: x, high: x, least: x.abs(), ..Span::ZERO }
        }
    }

    /// The numbers from `low` to `high`, none closer to 0 than `least`, as the card gives them:
    /// rounded, and past its floats an infinity if that counts (`spills`).
    fn ranged(low: f64, high: f64, least: f64, wild: Span, spills: bool) -> Span {
        let mut r = Span { nan: wild.nan, up: wild.up, down: wild.down, ..Span::NOTHING };
        if low > high {
            return r;
        }
        let single = |x: f64| if x.abs() > MOST { x } else { f64::from(x as f32) };
        (r.low, r.high) = (single(low), single(high));
        if r.high > MOST {
            r.up |= spills;
            (r.low, r.high) = (r.low.min(MOST), MOST);
        }
        if r.low < -MOST {
            r.down |= spills;
            (r.low, r.high) = (-MOST, r.high.max(-MOST));
        }
        r.least = single(least).max(r.low).max(-r.high);
        if r.least < LEAST {
            // (one too small for the card's floats is a zero)
            (r.low, r.high, r.least) = (r.low.min(0.0), r.high.max(0.0), 0.0);
        }
        r
    }

    fn empty(&self) -> bool {
        self.low > self.high
    }

    /// Whether it may be no number.
    fn wild(&self) -> bool {
        self.nan || self.up || self.down
    }

    fn endless(&self) -> bool {
        self.up || self.down
    }

    fn nothing(&self) -> bool {
        self.empty() && !self.wild()
    }

    fn zero(&self) -> bool {
        !self.empty() && self.least == 0.0 && self.low <= 0.0 && self.high >= 0.0
    }

    /// Whether it is 0 whatever happens.
    fn only_zero(&self) -> bool {
        self.low == 0.0 && self.high == 0.0 && !self.wild()
    }

    fn above(&self) -> bool {
        self.up || (!self.empty() && self.high > 0.0)
    }

    fn below(&self) -> bool {
        self.down || (!self.empty() && self.low < 0.0)
    }

    /// The largest its numbers get, their signs aside.
    fn size(&self) -> f64 {
        if self.empty() { 0.0 } else { self.low.abs().max(self.high.abs()) }
    }

    fn join(self, o: Span) -> Span {
        let (nan, up, down) = (self.nan || o.nan, self.up || o.up, self.down || o.down);
        let r = if self.empty() {
            o
        } else if o.empty() {
            self
        } else {
            Span { low: self.low.min(o.low), high: self.high.max(o.high), least: self.least.min(o.least), ..self }
        };
        Span { nan, up, down, ..r }
    }

    fn neg(self) -> Span {
        let r = Span { up: self.down, down: self.up, ..self };
        if self.empty() { r } else { Span { low: -self.high, high: -self.low, ..r } }
    }

    fn abs(self) -> Span {
        let r = Span { up: self.endless(), down: false, ..self };
        if self.empty() { r } else { Span { low: self.least, high: self.size(), ..r } }
    }

    /// One sign or the other.
    fn either_sign(self) -> Span {
        self.join(self.neg())
    }

    fn plus(self, o: Span, spills: bool) -> Span {
        if self.nothing() || o.nothing() {
            return Span::NOTHING;
        }
        let wild = Span {
            nan: self.nan || o.nan || (self.up && o.down) || (self.down && o.up),
            up: self.up || o.up,
            down: self.down || o.down,
            ..Span::NOTHING
        };
        if self.empty() || o.empty() {
            return wild;
        }
        Span::ranged(self.low + o.low, self.high + o.high, 0.0, wild, spills)
    }

    /// The product; `asks`: the factors a zero of which makes it 0, whatever the other is.
    fn times(self, o: Span, asks: [bool; 2], spills: bool) -> Span {
        if self.nothing() || o.nothing() {
            return Span::NOTHING;
        }
        let (x, y) = (self, o);
        if (asks[0] && x.only_zero()) || (asks[1] && y.only_zero()) {
            return Span::ZERO;
        }
        let wild = Span {
            nan: x.nan || y.nan || (x.endless() && y.zero() && !asks[1]) || (y.endless() && x.zero() && !asks[0]),
            up: (x.up && y.above()) || (x.down && y.below()) || (y.up && x.above()) || (y.down && x.below()),
            down: (x.up && y.below()) || (x.down && y.above()) || (y.up && x.below()) || (y.down && x.above()),
            ..Span::NOTHING
        };
        let r = if x.empty() || y.empty() {
            wild
        } else {
            let ends = [x.low * y.low, x.low * y.high, x.high * y.low, x.high * y.high];
            let (low, high) = ends.iter().fold((f64::MAX, f64::MIN), |(l, h), &e| (l.min(e), h.max(e)));
            Span::ranged(low, high, x.least * y.least, wild, spills)
        };
        if (asks[0] && x.zero() && y.wild()) || (asks[1] && y.zero() && x.wild()) { r.join(Span::ZERO) } else { r }
    }

    /// The product of it and itself.
    fn squared(self, spills: bool) -> Span {
        if self.nothing() {
            return Span::NOTHING;
        }
        let wild = Span { nan: self.nan, up: self.endless(), ..Span::NOTHING };
        if self.empty() {
            return wild;
        }
        let (least, size) = (self.least * self.least, self.size() * self.size());
        Span::ranged(least, size, least, wild, spills)
    }

    /// The larger of the two (a NaN: the other).
    fn larger(self, o: Span) -> Span {
        if self.nothing() || o.nothing() {
            return Span::NOTHING;
        }
        let (x, y) = (self, o);
        let gives_way = |s: &Span| s.nan || s.down;
        let wild = Span {
            nan: x.nan && y.nan,
            up: x.up || y.up,
            down: gives_way(&x) && gives_way(&y) && (x.down || y.down),
            ..Span::NOTHING
        };
        if x.empty() && y.empty() {
            return wild;
        }
        if x.empty() || y.empty() {
            let r = if x.empty() { y } else { x };
            return Span { nan: wild.nan, up: wild.up, down: wild.down, ..r };
        }
        let mut low = x.low.max(y.low);
        if gives_way(&x) {
            low = low.min(y.low);
        }
        if gives_way(&y) {
            low = low.min(x.low);
        }
        Span::ranged(low, x.high.max(y.high), x.least.min(y.least), wild, false)
    }

    fn smaller(self, o: Span) -> Span {
        self.neg().larger(o.neg()).neg()
    }

    fn saturated(self) -> Span {
        if self.nothing() {
            return Span::NOTHING;
        }
        let none = self.empty();
        let mut low = if none { 1.0 } else { self.low.clamp(0.0, 1.0) };
        let mut high = if none { 0.0 } else { self.high.clamp(0.0, 1.0) };
        if self.nan || self.down {
            (low, high) = (0.0, high.max(0.0));
        }
        if self.up {
            (low, high) = (low.min(1.0), 1.0);
        }
        Span::ranged(low, high, 0.0, Span::NOTHING, false)
    }

    /// As a 16-bit float.
    fn narrow(self, spills: bool) -> Span {
        if self.empty() {
            return self;
        }
        let mut r = self;
        if r.high >= HALF_OVER {
            r.up |= spills;
        }
        if r.low <= -HALF_OVER {
            r.down |= spills;
        }
        (r.low, r.high) = (r.low.clamp(-HALF_MOST, HALF_MOST), r.high.clamp(-HALF_MOST, HALF_MOST));
        if r.least < HALF_LEAST {
            (r.low, r.high, r.least) = (r.low.min(0.0), r.high.max(0.0), 0.0);
        }
        r
    }

    /// What a join that was `was` and is now `self` goes on as: an end that moved goes to the next
    /// step of the ladder, so that a loop's settles.
    fn widened(self, was: Span) -> Span {
        if was.nothing() {
            return self;
        }
        let mut r = was.join(self);
        if r.empty() {
            return r;
        }
        let next = |x: f64| LADDER.iter().copied().find(|&t| t >= x).unwrap_or(MOST);
        if was.empty() || r.high > was.high {
            r.high = next(r.high);
        }
        if was.empty() || r.low < was.low {
            r.low = -next(-r.low);
        }
        if !was.empty() && r.least < was.least {
            r.least = 0.0;
        }
        if r.least == 0.0 {
            (r.low, r.high) = (r.low.min(0.0), r.high.max(0.0));
        }
        r
    }
}

/// What a source makes of numbers that is none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Made {
    nan: bool,
    up: bool,
    down: bool,
}

impl Made {
    fn any(self) -> bool {
        self.nan || self.up || self.down
    }

    fn wild(self, x: Span) -> Span {
        Span { nan: self.nan || x.nan, up: self.up || x.up, down: self.down || x.down, ..Span::NOTHING }
    }
}

/// `x / y`; `minus`: whether a zero of `y` may be -0.
fn quotient(x: Span, y: Span, minus: bool) -> (Span, Made) {
    let mut made = Made::default();
    if x.nothing() || y.nothing() {
        return (Span::NOTHING, made);
    }
    let z = y.zero();
    // (an infinity divided)
    let wild = Span {
        nan: x.nan || y.nan || (x.endless() && y.endless()),
        up: (x.up && (y.above() || z)) || (x.down && (y.below() || (z && minus))),
        down: (x.up && (y.below() || (z && minus))) || (x.down && (y.above() || z)),
        ..Span::NOTHING
    };
    if x.empty() || (y.empty() && !y.endless()) {
        return (wild, made);
    }
    let (mut low, mut high) = (0.0f64, 0.0f64);
    let mut least = if y.size() > 0.0 { x.least / y.size() } else { 0.0 };
    if y.empty() {
        // (over an infinity: 0)
    } else if y.least == 0.0 {
        let (plus_x, minus_x) = (x.high > 0.0, x.low < 0.0);
        let (to_plus, to_minus) = ((plus_x && y.high > 0.0) || (minus_x && y.low < 0.0), (plus_x && y.low < 0.0) || (minus_x && y.high > 0.0));
        // (a number divided by one that is only just none)
        let large = x.size() / LEAST > MOST;
        made.nan = z && x.zero();
        made.up = (z && (plus_x || (minus_x && minus))) || (large && to_plus);
        made.down = (z && (minus_x || (plus_x && minus))) || (large && to_minus);
        if to_plus {
            high = MOST;
        }
        if to_minus {
            low = -MOST;
        }
    } else {
        if y.low > 0.0 || y.high < 0.0 {
            let ends = [x.low / y.low, x.low / y.high, x.high / y.low, x.high / y.high];
            (low, high) = ends.iter().fold((f64::MAX, f64::MIN), |(l, h), &e| (l.min(e), h.max(e)));
        } else {
            high = x.size() / y.least;
            low = -high;
        }
        made.up = high > MOST;
        made.down = low < -MOST;
    }
    if y.endless() {
        (low, high, least) = (low.min(0.0), high.max(0.0), 0.0);
    }
    (Span::ranged(low, high, least, made.wild(wild), false), made)
}

/// What the function `code` gives of `x`; `minus`: whether a zero of `x` may be -0.
fn function(code: i64, x: Span, minus: bool) -> (Span, Made) {
    let mut made = Made::default();
    if x.nothing() {
        return (Span::NOTHING, made);
    }
    let negative = !x.empty() && x.low < 0.0;
    // Its numbers above 0, from the smallest that is not 0 (a card may keep one that is small
    // enough to be one).
    let floor = if x.least > 0.0 { x.least.max(x.low) } else { 1e-45 };
    let some = !x.empty() && x.high > 0.0;
    let none = |nan: bool, up: bool, down: bool| Span { nan, up, down, ..Span::NOTHING };
    let r = match code {
        RSQRT => {
            made = Made { nan: negative, up: x.zero(), down: x.zero() && minus };
            let wild = made.wild(none(x.nan || x.down, false, false));
            let (mut low, mut high) = if some { (0.9999 / x.high.sqrt(), 1.0001 / floor.sqrt()) } else { (1.0, -1.0) };
            if x.up {
                (low, high) = (0.0, high.max(0.0));
            }
            Span::ranged(low, high, low, wild, false)
        }
        SQRT => {
            made.nan = negative;
            let wild = none(x.nan || x.down || negative, x.up, false);
            if x.empty() || x.high < 0.0 {
                wild
            } else {
                let least = if x.least > 0.0 && some { floor.sqrt() * 0.9999 } else { 0.0 };
                Span::ranged(least, x.high.sqrt() * 1.0001, least, wild, false)
            }
        }
        LOG => {
            made = Made { nan: negative, up: false, down: x.zero() };
            let wild = made.wild(none(x.nan || x.down, x.up, false));
            if some { Span::ranged(floor.log2() - 0.001, x.high.log2() + 0.001, 0.0, wild, false) } else { wild }
        }
        EXP => {
            made.up = !x.empty() && x.high >= 127.99;
            let wild = made.wild(none(x.nan, x.up, false));
            let (mut low, mut high) = if x.empty() {
                (1.0, -1.0)
            } else {
                (x.low.min(127.9).exp2() * 0.9999, (x.high.min(128.0).exp2() * 1.0001).min(MOST))
            };
            if x.down {
                (low, high) = (0.0, high.max(0.0));
            }
            Span::ranged(low, high, low.max(0.0), wild, false)
        }
        // cosine, sine
        12 | 13 => Span { nan: x.wild(), ..Span::within(1.0) },
        FRC => Span { nan: x.wild(), low: 0.0, high: 1.0, ..Span::ZERO },
        // the four roundings
        26..=29 if x.empty() => x,
        26..=29 => {
            let round = |v: f64| match code {
                26 => v.round_ties_even(),
                27 => v.floor(),
                28 => v.ceil(),
                _ => v.trunc(),
            };
            let r = Span { low: round(x.low), high: round(x.high), ..x };
            let least = if r.low >= 1.0 { r.low } else if r.high <= -1.0 { -r.high } else { 0.0 };
            Span { least, ..r }
        }
        _ => Span::ANY,
    };
    (r, made)
}

/// A product under the rule, as the lowering writes it.
#[derive(Debug, Clone, Copy)]
struct Ruled {
    /// `a * b` as it is, its fast-math flags, its factors.
    product: V,
    flags: u8,
    a: V,
    b: V,
    /// The test of each factor asked to be 0.
    tests: [Option<V>; 2],
    /// Whether the zero is asked of the product already.
    after: bool,
}

impl Ruled {
    fn asks(&self) -> [bool; 2] {
        if self.after { [true; 2] } else { self.tests.map(|t| t.is_some()) }
    }
}

/// `v` without its sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Root {
    v: V,
    /// Whether it was turned (outside an absolute value).
    minus: bool,
    /// Whether an absolute value was taken.
    size: bool,
}

/// What every value of a program may be.
struct Flow<'m> {
    m: &'m Module,
    trust: Trust,
    /// Whether a sum or a product may pass the largest number.
    spills: bool,
    effects: &'m [Effect],
    ruled: &'m HashMap<u32, Ruled>,
    /// Per instruction: what it may be.
    is: Vec<Span>,
    /// Per instruction: what it makes of numbers that is none.
    made: Vec<Made>,
    /// Per instruction: for a quotient and a root, whether what it divides by, or takes it of, may
    /// be -0; for a whole number made a float, the largest it may be.
    minus: Vec<bool>,
    whole: HashMap<u32, u32>,
    /// Per instruction: how often a join changed.
    turns: Vec<u8>,
}

impl<'m> Flow<'m> {
    /// `None`: it does not settle.
    fn of(m: &'m Module, order: &[usize], effects: &'m [Effect], ruled: &'m HashMap<u32, Ruled>, trust: Trust, spills: bool) -> Option<Self> {
        let n = m.insts.len();
        let mut flow = Flow {
            m,
            trust,
            spills,
            effects,
            ruled,
            is: vec![Span::ANY; n],
            made: vec![Made::default(); n],
            minus: vec![false; n],
            whole: HashMap::new(),
            turns: vec![0; n],
        };
        // The instructions followed, in order: those that give a float or a register.
        let mut code: Vec<u32> = Vec::new();
        for &b in order {
            for &i in m.blocks[b].phis.iter().chain(&m.blocks[b].body) {
                let inst = &m.insts[i as usize];
                if !matches!(m.types[inst.ty.0 as usize], TypeDef::Float | TypeDef::Half | TypeDef::Int(32)) {
                    continue;
                }
                flow.is[i as usize] = Span::NOTHING;
                code.push(i);
                match &inst.op {
                    Op::Bin(Bin::SDiv, _, y) if m.int_bits(inst.ty).is_none() => {
                        flow.minus[i as usize] = !never_minus_zero(m, *y, &[], 5);
                    }
                    Op::Call(_, args) if args.len() == 2 && m.dx_code(i) == Some(RSQRT) => {
                        flow.minus[i as usize] = !never_minus_zero(m, args[1], &[], 5);
                    }
                    Op::Cast(Cast::UiToFp | Cast::SiToFp, x) if m.int_bits(m.type_of(*x)) == Some(32) => {
                        flow.whole.insert(i, m.known_u32_max(*x, 6));
                    }
                    _ => {}
                }
            }
        }
        for _ in 0..ROUNDS {
            let mut changed = false;
            for &i in &code {
                let k = i as usize;
                let was = flow.is[k];
                let (mut now, made) = flow.step(i);
                flow.made[k] = made;
                if now == was {
                    continue;
                }
                if matches!(m.insts[k].op, Op::Phi(_)) && !was.nothing() {
                    flow.turns[k] = flow.turns[k].saturating_add(1);
                    if flow.turns[k] > PATIENCE {
                        now = now.widened(was);
                        if now == was {
                            continue;
                        }
                    }
                }
                flow.is[k] = now;
                changed = true;
            }
            if !changed {
                return Some(flow);
            }
        }
        None
    }

    /// Whether `v` is a float, or a register that may hold one.
    fn follows(&self, v: V) -> bool {
        matches!(self.m.types[self.m.type_of(v).0 as usize], TypeDef::Float | TypeDef::Half | TypeDef::Int(32))
    }

    fn value(&self, v: V) -> Span {
        match v {
            V::Inst(i) => self.is[i as usize],
            V::Const(c) => {
                let (ty, c) = &self.m.consts[c as usize];
                match c {
                    Const::Float(bits) => Span::number(f32::from_bits(*bits)),
                    Const::Half(bits) => Span::number(half(*bits)),
                    // (nobody reads one on purpose)
                    Const::Undef => Span::ZERO,
                    Const::Int(x) if self.m.int_bits(*ty) == Some(32) => {
                        let x = f32::from_bits(*x as u32);
                        // (a register's -1 is a number of its own, which shares a join with floats)
                        if x.is_nan() && self.trust != Trust::Nothing { Span::NOTHING } else { Span::number(x) }
                    }
                    _ => Span::ANY,
                }
            }
            _ => Span::ANY,
        }
    }

    /// What memory gives.
    fn read(&self, ty: Ty) -> Span {
        let half = self.m.types[ty.0 as usize] == TypeDef::Half;
        let most = if half { HALF_MOST } else { MEMORY };
        match self.trust {
            Trust::Nothing if half => Span { nan: true, up: true, down: true, ..Span::within(HALF_MOST) },
            Trust::Nothing => Span::ANY,
            _ => Span::within(most),
        }
    }

    /// What instruction `i` may give, as far as is known, and what it makes of numbers.
    fn step(&self, i: u32) -> (Span, Made) {
        let inst = &self.m.insts[i as usize];
        let none = Made::default();
        if let Some(p) = self.ruled.get(&i) {
            let r = self.product(p.a, p.b, p.asks());
            // (asked of the product, a factor's NaN comes out as a zero)
            return (if p.after && r.nan { r.join(Span::ZERO) } else { r }, none);
        }
        if self.m.int_bits(inst.ty).is_some() {
            return (self.register(i, inst), none);
        }
        let (r, made) = self.float(i, inst);
        match self.m.types[inst.ty.0 as usize] {
            TypeDef::Half => (r.narrow(self.spills), made),
            _ => (r, made),
        }
    }

    fn float(&self, i: u32, inst: &Inst) -> (Span, Made) {
        let none = Made::default();
        let r = match &inst.op {
            Op::Bin(Bin::Add, x, y) => self.value(*x).plus(self.value(*y), self.spills),
            Op::Bin(Bin::Sub, x, y) if x == y => {
                let x = self.value(*x);
                if x.nothing() { x } else { Span { nan: x.wild(), ..Span::ZERO } }
            }
            Op::Bin(Bin::Sub, x, y) if self.a_zero(*x) => self.value(*y).neg(),
            Op::Bin(Bin::Sub, x, y) => self.value(*x).plus(self.value(*y).neg(), self.spills),
            Op::Bin(Bin::Mul, x, y) => self.product(*x, *y, [false; 2]),
            Op::Bin(Bin::SDiv, x, y) => return quotient(self.value(*x), self.value(*y), self.minus[i as usize]),
            Op::Cast(Cast::UiToFp, x) => {
                let bits = self.m.int_bits(self.m.type_of(*x)).unwrap_or(64);
                let most = self.whole.get(&i).map_or((bits as f64).exp2() - 1.0, |&n| f64::from(n));
                Span::ranged(0.0, most, 0.0, Span::NOTHING, false)
            }
            Op::Cast(Cast::SiToFp, x) => match self.whole.get(&i) {
                Some(&n) if n <= i32::MAX as u32 => Span::ranged(0.0, f64::from(n), 0.0, Span::NOTHING, false),
                _ => Span::within((f64::from(self.m.int_bits(self.m.type_of(*x)).unwrap_or(64)) - 1.0).exp2()),
            },
            Op::Cast(Cast::Bitcast | Cast::FpExt | Cast::FpTrunc, x) => {
                match self.m.types[self.m.type_of(*x).0 as usize] {
                    TypeDef::Float | TypeDef::Half | TypeDef::Int(32) => self.value(*x),
                    // (the bits of a 16-bit float)
                    _ => self.read(inst.ty),
                }
            }
            Op::Select(c, yes, no) => self.chosen(*c, *yes, *no),
            Op::Phi(inc) => inc.iter().fold(Span::NOTHING, |r, x| r.join(self.value(x.0))),
            Op::Extract(from, k) => match self.callee(*from) {
                Some(name) if *k < 4 && (name.starts_with("sampleCmp") || name.starts_with("textureGatherCmp")) => {
                    Span { low: 0.0, high: 1.0, ..Span::ZERO }
                }
                _ => self.read(inst.ty),
            },
            Op::Call(_, args) => return self.call(i, inst.ty, args),
            _ => self.read(inst.ty),
        };
        (r, none)
    }

    /// A register: the float whose bits it holds.
    fn register(&self, i: u32, inst: &Inst) -> Span {
        const TOP: u64 = 0x8000_0000;
        let bits = |v: V| self.m.int_k(v).map(|(_, x)| x);
        // A register whose bits do not pass `most`.
        let small = |most: u64| match f32::from_bits(most as u32) {
            _ if most < 0x0080_0000 => Span::ZERO,
            x if most < 0x7F80_0000 => Span { low: 0.0, high: f64::from(x), ..Span::ZERO },
            _ => self.read(inst.ty),
        };
        match &inst.op {
            Op::Cast(Cast::Bitcast, x) => match self.m.types[self.m.type_of(*x).0 as usize] {
                TypeDef::Float => self.value(*x),
                _ => self.read(inst.ty),
            },
            Op::Cast(Cast::ZExt, x) if self.m.int_bits(self.m.type_of(*x)).is_some_and(|b| b <= 16) => Span::ZERO,
            Op::Select(_, yes, no) => self.value(*yes).join(self.value(*no)),
            Op::Phi(inc) => inc.iter().fold(Span::NOTHING, |r, x| r.join(self.value(x.0))),
            Op::Bin(op, x, y) => {
                let (x, y, k) = match (bits(*x), bits(*y)) {
                    (_, Some(k)) => (*x, *y, Some(k)),
                    (Some(k), _) if matches!(op, Bin::And | Bin::Or | Bin::Xor) => (*y, *x, Some(k)),
                    _ => (*x, *y, None),
                };
                match (op, k) {
                    (Bin::And, Some(0x7FFF_FFFF)) => self.value(x).abs(),
                    (Bin::And, Some(TOP)) => Span::ZERO,
                    (Bin::And, Some(k)) => small(k),
                    (Bin::Or, Some(TOP)) => self.value(x).abs().neg(),
                    (Bin::Xor, Some(TOP)) => self.value(x).neg(),
                    (Bin::Or | Bin::Xor, Some(0)) => self.value(x),
                    // (an infinity made of its bits)
                    (Bin::Or, Some(k)) if k & 0x7F80_0000 == 0x7F80_0000 => Span::ANY,
                    // (one's size, another's sign)
                    (Bin::Or | Bin::Xor, None) if self.a_sign(y) => self.value(x).either_sign(),
                    (Bin::Or | Bin::Xor, None) if self.a_sign(x) => self.value(y).either_sign(),
                    (Bin::LShr, Some(k)) if k & 31 != 0 => small(u64::from(u32::MAX >> (k & 31))),
                    _ => self.read(inst.ty),
                }
            }
            Op::Call(_, args) => match (self.m.dx_code(i), &args[..]) {
                (Some(117 | 118 | 122 | 123 | 127), [_, x, ..]) => self.value(*x),
                // (a 16-bit float's bits, alone in the register)
                (Some(130), _) => Span::ZERO,
                _ => self.read(inst.ty),
            },
            _ => self.read(inst.ty),
        }
    }

    fn call(&self, i: u32, ty: Ty, args: &[V]) -> (Span, Made) {
        let none = Made::default();
        let Op::Call(f, _) = self.m.insts[i as usize].op else { return (Span::ANY, none) };
        let name = self.m.funcs[f as usize].name.strip_prefix("dx.op.").unwrap_or("");
        let code = self.m.dx_code(i).unwrap_or(-1);
        let arithmetic = ["unary.", "binary.", "tertiary.", "quaternary.", "dot"].iter().any(|k| name.starts_with(k));
        let at = |k: usize| self.value(args[k]);
        let r = match (code, args.len()) {
            (FABS, 2) => at(1).abs(),
            (SATURATE, 2) => at(1).saturated(),
            (12 | 13 | EXP | FRC | LOG | SQRT | RSQRT | 26..=29, 2) if arithmetic => {
                return function(code, at(1), self.minus[i as usize]);
            }
            (FMAX, 3) if arithmetic => at(1).larger(at(2)),
            (FMIN, 3) if arithmetic => at(1).smaller(at(2)),
            (FMAD, 4) if arithmetic => self.product(args[1], args[2], [false; 2]).plus(at(3), self.spills),
            (54..=56, n) if arithmetic && n % 2 == 1 => {
                let n = (n - 1) / 2;
                let part = |k: usize| self.product(args[k], args[k + n], [false; 2]);
                (2..=n).fold(part(1), |sum, k| sum.plus(part(k), self.spills))
            }
            // a derivative: the difference of two of them
            (83..=86, 2) if arithmetic => at(1).plus(at(1).neg(), self.spills),
            _ if arithmetic => Span::ANY,
            (131, _) => match self.trust {
                Trust::Nothing => Span { nan: true, up: true, down: true, ..Span::within(HALF_MOST) },
                _ => Span::within(HALF_MOST),
            },
            // the level a texture would be read at: of a place that does not move, the logarithm of 0
            (81, _) => {
                let any = self.trust == Trust::Nothing;
                Span { nan: any, up: any, down: true, ..Span::within(128.0) }
            }
            // another lane's, a quad's, bits as they are
            (117 | 118 | 122 | 123 | 126, n) if n >= 2 => at(1),
            // a wave's sum, smallest and largest
            (119, 4) => match self.m.int_value(args[2]) {
                Some(0) => at(1).times(Span::number(128.0), [false; 2], self.spills).join(Span::ZERO),
                Some(2 | 3) => at(1),
                _ => Span::ANY,
            },
            (121, _) => Span::ANY,
            // (how far a ray goes may be the largest number there is)
            _ if name.starts_with("rayQuery") && self.trust != Trust::Nothing => Span::within(MOST),
            _ => self.read(ty),
        };
        (r, none)
    }

    /// `a * b`, with the factors of `asks` asked to be 0.
    fn product(&self, a: V, b: V, asks: [bool; 2]) -> Span {
        let (x, y) = (self.root(a), self.root(b));
        if x.v == y.v {
            let r = self.value(a).squared(self.spills);
            return match (x.size == y.size, x.minus != y.minus) {
                (false, _) => r.either_sign(),
                (true, true) => r.neg(),
                (true, false) => r,
            };
        }
        // A part of a vector over the vector's length is at most 1 (2, where its square is too
        // small for the card).
        let part = [(x, y), (y, x)].into_iter().any(|(over, of)| {
            let V::Inst(i) = self.unstopped(over.v) else { return false };
            match &self.m.insts[i as usize].op {
                Op::Call(_, args) if args.len() == 2 && self.m.dx_code(i) == Some(RSQRT) => {
                    self.holds_square(args[1], of.v, 8)
                }
                _ => false,
            }
        });
        let r = self.value(a).times(self.value(b), asks, self.spills && !part);
        if !part || r.empty() {
            return r;
        }
        Span { low: r.low.clamp(-2.0, 2.0), high: r.high.clamp(-2.0, 2.0), ..r }
    }

    /// Whether `sum` is a sum of numbers not below 0 with the square of `of` among them.
    fn holds_square(&self, sum: V, of: V, depth: u32) -> bool {
        let (Some(depth), V::Inst(i)) = (depth.checked_sub(1), sum) else { return false };
        let square = |x: V, y: V| {
            let (x, y) = (self.root(x), self.root(y));
            (x.v == y.v && x.size == y.size && x.minus == y.minus).then_some(x.v)
        };
        let not_below = |v: V| !self.value(v).below();
        // (the maximum of a NaN and a number is the number)
        let sure = |v: V| !self.value(v).nan;
        if let Some(p) = self.ruled.get(&i) {
            return square(p.a, p.b) == Some(of);
        }
        match &self.m.insts[i as usize].op {
            Op::Bin(Bin::Mul, x, y) => square(*x, *y) == Some(of),
            Op::Bin(Bin::Add, x, y) => {
                (not_below(*y) && self.holds_square(*x, of, depth)) || (not_below(*x) && self.holds_square(*y, of, depth))
            }
            Op::Call(_, args) => match (self.m.dx_code(i), &args[..]) {
                (Some(FMAD), [_, x, y, z]) => {
                    let own = square(*x, *y);
                    (own == Some(of) && not_below(*z))
                        || ((own.is_some() || !self.product(*x, *y, [false; 2]).below()) && self.holds_square(*z, of, depth))
                }
                (Some(54..=56), all) if all.len() % 2 == 1 => {
                    let n = (all.len() - 1) / 2;
                    let parts: Vec<Option<V>> = (1..=n).map(|k| square(all[k], all[k + n])).collect();
                    parts.iter().all(|p| p.is_some()) && parts.contains(&Some(of))
                }
                (Some(FMAX), [_, x, y]) => {
                    (sure(*x) && self.holds_square(*x, of, depth)) || (sure(*y) && self.holds_square(*y, of, depth))
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// `v` before its infinities were stopped.
    fn unstopped(&self, mut v: V) -> V {
        for _ in 0..3 {
            let V::Inst(i) = v else { break };
            let Op::Call(_, args) = &self.m.insts[i as usize].op else { break };
            match (self.m.dx_code(i), &args[..]) {
                (Some(FMAX | FMIN), [_, x, k]) if self.m.float_k(*k).is_some_and(|k| k.abs() >= AS_LARGE) => v = *x,
                _ => break,
            }
        }
        v
    }

    fn root(&self, v: V) -> Root {
        let mut r = Root { v, minus: false, size: false };
        for _ in 0..8 {
            let V::Inst(i) = r.v else { break };
            match &self.m.insts[i as usize].op {
                Op::Cast(Cast::Bitcast, V::Inst(j)) => match self.m.insts[*j as usize].op {
                    Op::Cast(Cast::Bitcast, y) if self.m.type_of(y) == self.m.type_of(r.v) => r.v = y,
                    _ => break,
                },
                Op::Bin(Bin::Sub, z, x) if self.a_zero(*z) => {
                    r.v = *x;
                    r.minus ^= !r.size;
                }
                Op::Call(_, args) if args.len() == 2 && self.m.dx_code(i) == Some(FABS) => {
                    r.v = args[1];
                    r.size = true;
                }
                _ => break,
            }
        }
        r
    }

    /// `select c, yes, no`, each as what `c` says of it.
    fn chosen(&self, c: V, yes: V, no: V) -> Span {
        let (mut x, mut y) = (self.value(yes), self.value(no));
        if let V::Inst(i) = c
            && let Op::Cmp(p, a, b) = self.m.insts[i as usize].op
        {
            if p <= pred::TRUE {
                x = self.told(p, a, b, yes, x, true);
                y = self.told(p, a, b, no, y, false);
            } else if p == pred::EQ && self.two_zeros(a, b, yes) {
                x = Span::ZERO;
            }
        }
        x.join(y)
    }

    /// `x`, which `v` may be, where the comparison `p` of `a` and `b` holds (`holds`) or does not.
    fn told(&self, p: u8, a: V, b: V, v: V, x: Span, holds: bool) -> Span {
        if (v != a && v != b) || a == b {
            return x;
        }
        let other = self.value(if v == a { b } else { a });
        if other.empty() || x.nothing() {
            return x;
        }
        // as "`v` p other"
        let turned = |p: u8| (p & (1 | 8)) | ((p & 2) << 1) | ((p & 4) >> 1);
        let p = if v == a { p } else { turned(p) };
        // (what does not hold is everything else, a NaN among it)
        let p = if holds { p } else { !p & 15 };
        let mut r = x;
        r.nan &= p & 8 != 0;
        // (a NaN of the other's: nothing is said of this one)
        if p & 8 != 0 && other.nan {
            return r;
        }
        if p & 4 == 0 {
            // not below it
            r.down &= other.down && p & 1 != 0;
            if !other.down {
                r.low = r.low.max(other.low);
            }
        }
        if p & 2 == 0 {
            r.up &= other.up && p & 1 != 0;
            if !other.up {
                r.high = r.high.min(other.high);
            }
        }
        if r.low > r.high {
            return Span { nan: r.nan, up: r.up, down: r.down, ..Span::NOTHING };
        }
        r.least = r.least.max(r.low).max(-r.high);
        r
    }

    /// Whether `yes` is the zero the lowering's minimum and maximum give where both of theirs are
    /// zeros: `select ((x | y) & 0x7FFFFFFF) == 0, bits(x op y), ..`.
    fn two_zeros(&self, a: V, b: V, yes: V) -> bool {
        let op = |v: V| match v {
            V::Inst(i) => Some(&self.m.insts[i as usize].op),
            _ => None,
        };
        let k = |v: V| self.m.int_k(v).map(|(_, x)| x);
        let (Some(Op::Bin(Bin::And, x, y)), Some(Op::Cast(Cast::Bitcast, bits))) = (op(a), op(yes)) else { return false };
        if k(b) != Some(0) {
            return false;
        }
        let both = if k(*y) == Some(0x7FFF_FFFF) {
            *x
        } else if k(*x) == Some(0x7FFF_FFFF) {
            *y
        } else {
            return false;
        };
        let Some(Op::Bin(Bin::Or, p, q)) = op(both) else { return false };
        match op(*bits) {
            _ if *bits == both => true,
            Some(Op::Bin(Bin::And | Bin::Or, r, s)) => (r, s) == (p, q) || (r, s) == (q, p),
            _ => false,
        }
    }

    /// Whether `v` is a sign and nothing else.
    fn a_sign(&self, v: V) -> bool {
        let V::Inst(i) = v else { return false };
        let Op::Bin(Bin::And, x, y) = self.m.insts[i as usize].op else { return false };
        [x, y].iter().any(|&k| self.m.int_k(k) == Some((32, 0x8000_0000)))
    }

    fn a_zero(&self, v: V) -> bool {
        self.m.float_k(v) == Some(0.0) || matches!(v, V::Const(c) if matches!(self.m.consts[c as usize].1, Const::Half(0 | 0x8000)))
    }

    /// The `dx.op` that gave `v`.
    fn callee(&self, v: V) -> Option<&str> {
        let V::Inst(i) = v else { return None };
        let Op::Call(f, _) = self.m.insts[i as usize].op else { return None };
        self.m.funcs[f as usize].name.strip_prefix("dx.op.")
    }

    /// Which factors of product `p` have to be asked: one that may be 0, with the other an infinity
    /// or a NaN.
    fn needs(&self, p: &Ruled) -> [bool; 2] {
        if self.root(p.a).v == self.root(p.b).v {
            return [false; 2];
        }
        let (a, b, asks) = (self.value(p.a), self.value(p.b), p.asks());
        [asks[0] && a.zero() && b.wild(), asks[1] && b.zero() && a.wild()]
    }

    /// The sources an infinity or a NaN of which may reach one of `ends`.
    fn behind(&self, ends: Vec<V>) -> HashSet<u32> {
        let (mut seen, mut work, mut found) = (HashSet::new(), ends, HashSet::new());
        while let Some(v) = work.pop() {
            let V::Inst(i) = v else { continue };
            if !self.follows(v) || !self.is[i as usize].wild() || !seen.insert(i) {
                continue;
            }
            if self.made[i as usize].any() {
                found.insert(i);
            }
            if let Some(p) = self.ruled.get(&i) {
                work.extend([p.a, p.b]);
                continue;
            }
            match &self.m.insts[i as usize].op {
                Op::Extract(..) | Op::Load(_) => {}
                Op::Select(_, x, y) => work.extend([*x, *y]),
                Op::Call(_, args) => work.extend(args.iter().skip(1)),
                op => for_each_operand(op, |v| work.push(v)),
            }
        }
        found
    }

    /// The values the program asks to be infinities: tests of class, of being a NaN, comparisons
    /// with something as large, tests of the bits of the exponent, and what is written to output
    /// `position`.
    fn questions(&self, order: &[usize], position: Option<u32>) -> Vec<V> {
        let k = |v: V| self.m.int_k(v).map(|(_, x)| x);
        let bin = |v: V, want: Bin| match v {
            V::Inst(i) => match self.m.insts[i as usize].op {
                Op::Bin(op, x, y) if op == want => Some((x, y)),
                _ => None,
            },
            _ => None,
        };
        let mut of = Vec::new();
        for &i in order.iter().flat_map(|&b| &self.m.blocks[b].body) {
            match &self.m.insts[i as usize].op {
                Op::Cmp(pred::ORD | pred::UNO, x, y) => of.extend([*x, *y]),
                Op::Cmp(p, x, y) if *p <= pred::TRUE => {
                    for (v, k) in [(*x, *y), (*y, *x)] {
                        if self.m.float_k(k).is_some_and(|k| k.is_nan() || k.abs() >= AS_LARGE) {
                            of.push(v);
                        }
                    }
                }
                Op::Cmp(pred::EQ | pred::NE, x, y) => {
                    for (v, c) in [(*x, *y), (*y, *x)] {
                        match k(c) {
                            Some(0x7F80_0000 | 0xFF80_0000) => of.push(v),
                            // (the exponent, all ones)
                            Some(255) => {
                                if let Some((shifted, mask)) = bin(v, Bin::And)
                                    && k(mask) == Some(255)
                                    && let Some((x, by)) = bin(shifted, Bin::LShr)
                                    && k(by) == Some(23)
                                {
                                    of.push(x);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Op::Bin(Bin::And, x, y) => {
                    for (v, c) in [(*x, *y), (*y, *x)] {
                        if k(c) == Some(0x7F80_0000) {
                            of.push(v);
                        }
                    }
                }
                Op::Call(_, args) => match (self.m.dx_code(i), &args[..]) {
                    (Some(8..=11), [_, x]) => of.push(*x),
                    // an output, a mesh's vertex
                    (Some(5 | 171), [_, id, _, _, x, ..]) if position.is_some() && k(*id) == position.map(u64::from) => {
                        of.push(*x);
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        of
    }

    /// The values that may be a NaN while nothing they are made of is one: 0 times an infinity, one
    /// infinity taken from another, the root of a number below 0. Not the `a * b` a product under
    /// the rule is made of: the rule is there to hide that NaN.
    fn births(&self, order: &[usize]) -> Vec<V> {
        let nan = |v: V| self.follows(v) && self.value(v).nan;
        // The plain products only their rule reads (and its test of them, where the product is what
        // is asked).
        let tests: HashSet<u32> = self
            .ruled
            .iter()
            .filter(|(_, p)| p.after)
            .filter_map(|(&i, _)| match self.m.insts[i as usize].op {
                Op::Select(V::Inst(test), ..) => Some(test),
                _ => None,
            })
            .collect();
        let readers = readers(self.m, order, self.ruled);
        let hidden: HashSet<V> = self
            .ruled
            .values()
            .map(|p| p.product)
            .filter(|&v| matches!(v, V::Inst(i) if readers[i as usize].iter().all(|r| tests.contains(r))))
            .collect();
        let mut of = Vec::new();
        for &i in order.iter().flat_map(|&b| &self.m.blocks[b].body) {
            let inst = &self.m.insts[i as usize];
            if !nan(V::Inst(i)) || self.m.int_bits(inst.ty).is_some() || hidden.contains(&V::Inst(i)) {
                continue;
            }
            let mut given = false;
            match self.ruled.get(&i) {
                Some(p) => given = nan(p.a) || nan(p.b),
                None => for_each_operand(&inst.op, |v| given |= nan(v)),
            }
            if !given {
                of.push(V::Inst(i));
            }
        }
        of
    }

    /// The values the program writes, or hands to arithmetic on their bits.
    fn written(&self, order: &[usize], position: Option<u32>) -> Vec<V> {
        let mut of = Vec::new();
        for &i in order.iter().flat_map(|&b| &self.m.blocks[b].body) {
            match &self.m.insts[i as usize].op {
                Op::Store(_, x) | Op::AtomicRmw(_, _, x) | Op::CmpXchg(_, _, x) => of.push(*x),
                Op::Cast(Cast::Bitcast, x) if self.m.types[self.m.type_of(*x).0 as usize] == TypeDef::Half => of.push(*x),
                Op::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::Shl | Bin::LShr | Bin::AShr, x, y)
                    if self.m.int_bits(self.m.insts[i as usize].ty) == Some(32) =>
                {
                    of.extend([*x, *y]);
                }
                Op::Call(f, args) => {
                    let code = self.m.dx_code(i);
                    let place = matches!(code, Some(5 | 171)) && position.is_some() && self.m.int_value(args[1]) == position.map(i64::from);
                    let ray = self.m.funcs[*f as usize].name.starts_with("dx.op.rayQuery");
                    if code == Some(130) || (self.effects[*f as usize] == Effect::Writes && !place && !ray) {
                        of.extend(args.iter().skip(1));
                    }
                }
                _ => {}
            }
        }
        of.retain(|&v| self.follows(v));
        of
    }
}

/// The value of a 16-bit float.
fn half(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let (exp, frac) = (u32::from(bits >> 10 & 31), u32::from(bits & 0x3FF));
    match exp {
        0 => (frac as f32 / 16_777_216.0) * if sign == 0 { 1.0 } else { -1.0 },
        31 => f32::from_bits(sign | 0x7F80_0000 | frac << 13),
        _ => f32::from_bits(sign | (exp + 112) << 23 | frac << 13),
    }
}

/// The product instruction `i` gives, if it is one under the rule:
/// `select (a == 0 || b == 0), +0, a * b`, with one of the two asked, or
/// `select (a * b is a number other than 0), a * b, +0`.
fn under_rule(m: &Module, i: u32) -> Option<Ruled> {
    let inst = &m.insts[i as usize];
    let Op::Select(V::Inst(c), yes, no) = inst.op else { return None };
    let plus_zero = |v: V| m.float_k(v).is_some_and(|k| k.to_bits() == 0);
    let zero = |v: V| m.float_k(v) == Some(0.0);
    if m.types[inst.ty.0 as usize] != TypeDef::Float {
        return None;
    }
    let factors = |v: V| {
        let V::Inst(p) = v else { return None };
        match m.insts[p as usize] {
            Inst { op: Op::Bin(Bin::Mul, a, b), flags, .. } if flags & LOOSE == 0 => Some((a, b, flags)),
            _ => None,
        }
    };
    if let Op::Cmp(pred::ONE, x, y) = m.insts[c as usize].op {
        if !plus_zero(no) || x != yes || !zero(y) {
            return None;
        }
        let (a, b, flags) = factors(yes)?;
        return Some(Ruled { product: yes, flags, a, b, tests: [None; 2], after: true });
    }
    if !plus_zero(yes) {
        return None;
    }
    let (a, b, flags) = factors(no)?;
    let asked = |v: V| -> Option<V> {
        let V::Inst(t) = v else { return None };
        match m.insts[t as usize].op {
            Op::Cmp(pred::OEQ, x, y) if zero(y) => Some(x),
            Op::Cmp(pred::OEQ, x, y) if zero(x) => Some(y),
            _ => None,
        }
    };
    let found = match m.insts[c as usize].op {
        Op::Bin(Bin::Or, x, y) => [(x, asked(x)?), (y, asked(y)?)],
        _ => [(V::Inst(c), asked(V::Inst(c))?); 2],
    };
    if found.iter().any(|&(_, x)| x != a && x != b) {
        return None;
    }
    let test = |of: V| found.iter().find(|&&(_, x)| x == of).map(|&(t, _)| t);
    Some(Ruled { product: no, flags, a, b, tests: [test(a), test(b)], after: false })
}

/// What an instruction makes of the sign of a zero it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    /// Nothing: both zeros give the same.
    Lost,
    /// At most a zero of its own, with one sign or the other.
    Kept,
    /// Anything.
    Told,
}

/// Who reads each instruction, each once ([`BRANCH`] among them); a product under the rule reads
/// its factors.
fn readers(m: &Module, order: &[usize], ruled: &HashMap<u32, Ruled>) -> Vec<Vec<u32>> {
    let mut of: Vec<Vec<u32>> = vec![Vec::new(); m.insts.len()];
    let mut read = |v: V, by: u32| {
        if let V::Inst(x) = v
            && of[x as usize].last() != Some(&by)
        {
            of[x as usize].push(by);
        }
    };
    for &b in order {
        let blk = &m.blocks[b];
        for &i in blk.phis.iter().chain(&blk.body) {
            match ruled.get(&i) {
                Some(p) => [p.a, p.b].into_iter().for_each(|v| read(v, i)),
                None => for_each_operand(&m.insts[i as usize].op, |v| read(v, i)),
            }
        }
        if let Some(Term::CondBr(c, ..)) = blk.term {
            read(c, BRANCH);
        }
    }
    of
}

/// Whether anything behind product `g` can tell +0 from -0 in it. A product under the rule hands a
/// zero of either sign on unless `signed`.
fn sign_asked(m: &Module, g: u32, readers: &[Vec<u32>], ruled: &HashMap<u32, Ruled>, signed: &[bool]) -> bool {
    let mut seen: HashSet<u32> = HashSet::new();
    let mut work = vec![g];
    let mut followed = 0;
    while let Some(v) = work.pop() {
        if !seen.insert(v) {
            continue;
        }
        for &r in &readers[v as usize] {
            followed += 1;
            if followed > FOLLOWED || r == BRANCH {
                return true;
            }
            let sign = if ruled.contains_key(&r) {
                if signed[r as usize] { Sign::Lost } else { Sign::Kept }
            } else {
                sign_in(m, r, V::Inst(v), signed)
            };
            match sign {
                Sign::Lost => {}
                Sign::Kept => work.push(r),
                Sign::Told => return true,
            }
        }
    }
    false
}

/// What instruction `r` makes of the sign of the zero `v`, which it reads.
fn sign_in(m: &Module, r: u32, v: V, signed: &[bool]) -> Sign {
    let never = |x: V| never_minus_zero(m, x, signed, 4);
    let a_float = |ty: Ty| matches!(m.types[ty.0 as usize], TypeDef::Half | TypeDef::Float | TypeDef::Double);
    let inst = &m.insts[r as usize];
    match &inst.op {
        Op::Bin(op, x, y) if a_float(inst.ty) => match op {
            Bin::Add if x == y => Sign::Kept,
            Bin::Add if never(if *x == v { *y } else { *x }) => Sign::Lost,
            // `x - v`: only -0 shows which zero is taken from it
            Bin::Sub if *x != v && never(*x) => Sign::Lost,
            Bin::Mul if x == y => Sign::Lost,
            Bin::SDiv if *y == v => Sign::Told,
            Bin::Add | Bin::Sub | Bin::Mul | Bin::SDiv => Sign::Kept,
            _ => Sign::Told,
        },
        Op::Cast(Cast::Bitcast | Cast::FpTrunc | Cast::FpExt, _) => Sign::Kept,
        Op::Cast(Cast::FpToUi | Cast::FpToSi, _) => Sign::Lost,
        // (its bits without the one of the sign)
        Op::Bin(Bin::And, x, y)
            if m.int_bits(inst.ty) == Some(32) && [*x, *y].iter().any(|&k| m.int_k(k).is_some_and(|(_, k)| k & 0x8000_0000 == 0)) =>
        {
            Sign::Lost
        }
        Op::Cmp(p, ..) if *p <= pred::TRUE => Sign::Lost,
        Op::Select(c, ..) if *c != v => Sign::Kept,
        Op::Phi(_) => Sign::Kept,
        Op::Call(f, args) => {
            let name = m.funcs[*f as usize].name.as_str();
            let name = name.strip_prefix("dx.op.").unwrap_or("");
            let code = args.first().and_then(|&a| m.int_value(a)).unwrap_or(-1);
            match code {
                // absolute value, cosine, exponential, logarithm
                FABS | 12 | EXP | LOG if name.starts_with("unary.f") => Sign::Lost,
                // saturate, sine, fraction, square root, the four roundings, derivatives
                SATURATE | 13 | FRC | SQRT | 26..=29 | 83..=86 if name.starts_with("unary.f") => Sign::Kept,
                FMAX | FMIN if name.starts_with("binary.f") => Sign::Kept,
                FMAD if name.starts_with("tertiary.f") && args.len() == 4 => {
                    if args[3] != v && never(args[3]) { Sign::Lost } else { Sign::Kept }
                }
                54..=56 if name.starts_with("dot") => Sign::Kept,
                130 if name.starts_with("legacyF32ToF16") => Sign::Kept,
                // is it a NaN, an infinity, finite, normal
                8..=11 if name.starts_with("isSpecialFloat") => Sign::Lost,
                // where a texture is read, at which level, and what it is compared with (as a
                // number: a zero's bits taken for a whole one tell its sign)
                60..=66 | 73 | 74 | 81 if a_float(m.type_of(v)) => Sign::Lost,
                _ => Sign::Told,
            }
        }
        _ => Sign::Told,
    }
}

/// Whether `v` is never -0 (a result too small for the card's floats aside). `signed`: the
/// instructions known to be none.
fn never_minus_zero(m: &Module, v: V, signed: &[bool], depth: u32) -> bool {
    if let Some(k) = m.float_k(v) {
        return k.to_bits() != 0x8000_0000;
    }
    let V::Inst(i) = v else { return false };
    if signed.get(i as usize).copied().unwrap_or(false) {
        return true;
    }
    let Some(depth) = depth.checked_sub(1) else { return false };
    let inst = &m.insts[i as usize];
    if !matches!(m.types[inst.ty.0 as usize], TypeDef::Half | TypeDef::Float | TypeDef::Double) {
        return false;
    }
    let never = |x: V| never_minus_zero(m, x, signed, depth);
    match &inst.op {
        // (rounding to nearest, only -0 + -0 is -0, and `x - x` is +0)
        Op::Bin(Bin::Add, x, y) => never(*x) || never(*y),
        Op::Bin(Bin::Sub, x, _) => never(*x),
        Op::Bin(Bin::Mul, x, y) => x == y,
        Op::Select(_, x, y) => never(*x) && never(*y),
        Op::Phi(inc) => inc.len() <= 4 && inc.iter().all(|x| never(x.0)),
        Op::Cast(Cast::UiToFp | Cast::SiToFp, _) => true,
        Op::Cast(Cast::Bitcast, V::Inst(j)) => match m.insts[*j as usize].op {
            Op::Cast(Cast::Bitcast, y) => m.types[m.type_of(y).0 as usize] == TypeDef::Float && never(y),
            _ => false,
        },
        Op::Call(f, args) => {
            let name = m.funcs[*f as usize].name.as_str();
            match (args.first().and_then(|&a| m.int_value(a)), &args[..]) {
                (Some(FABS | EXP), [_, _]) => name.starts_with("dx.op.unary.f"),
                (Some(FMAD), [_, x, y, z]) => name.starts_with("dx.op.tertiary.f") && (x == y || never(*z)),
                _ => false,
            }
        }
        _ => false,
    }
}

impl Module {
    /// Stops the program's infinities and leaves its products under the zero rule what they still
    /// have to ask (see the module notes). Refused, the module is what it was.
    pub(crate) fn finite_sources(&mut self, limits: Limits) -> Result<Stopped, Why> {
        #[cfg(test)]
        finite_tests::SEEN.with_borrow_mut(|seen| {
            if let Some(seen) = seen {
                seen.push((self.clone(), limits));
            }
        });
        let (order, _, _) = self.analyze();
        let ruled: HashMap<u32, Ruled> = order
            .iter()
            .flat_map(|&b| &self.blocks[b].body)
            .filter_map(|&i| under_rule(self, i).map(|p| (i, p)))
            .collect();
        let effects = self.effects();
        let mut done = Stopped { ruled: ruled.len() as u32, ..Stopped::default() };
        let mut stops: HashMap<u32, Made> = HashMap::new();
        if limits.trust != Trust::Nothing {
            let flow = Flow::of(self, &order, &effects, &ruled, limits.trust, false).ok_or(UNSETTLED)?;
            let mut ends = flow.written(&order, limits.position);
            let (out, born) = if limits.nans {
                (HashSet::new(), HashSet::new())
            } else {
                (flow.behind(ends.clone()), flow.behind(flow.births(&order)))
            };
            for p in ruled.values() {
                let needs = flow.needs(p);
                ends.extend(needs[0].then_some(p.b));
                ends.extend(needs[1].then_some(p.a));
            }
            let asked = flow.behind(flow.questions(&order, limits.position));
            for i in flow.behind(ends) {
                // (a 16-bit one stays: nothing of its size stands for an infinity)
                if self.types[self.insts[i as usize].ty.0 as usize] != TypeDef::Float || asked.contains(&i) {
                    done.asked += 1;
                } else if !limits.nans && !out.contains(&i) && (flow.is[i as usize].nan || born.contains(&i)) {
                    done.nans += 1;
                } else {
                    stops.insert(i, flow.made[i as usize]);
                }
            }
        }
        if ruled.is_empty() && stops.is_empty() {
            return Ok(done);
        }
        let was = self.clone();
        done.sources = stops.len() as u32;
        done.clamps = self.stop(&stops);
        let effects = self.effects();
        let Some(flow) = Flow::of(self, &order, &effects, &ruled, limits.trust, limits.trust != Trust::Sums) else {
            *self = was;
            return Err(UNSETTLED);
        };
        done.leaks = flow.written(&order, limits.position).into_iter().collect::<HashSet<V>>().into_iter().filter(|&v| flow.value(v).wild()).count() as u32;
        let needs: HashMap<u32, [bool; 2]> = ruled.iter().map(|(&i, p)| (i, flow.needs(p))).collect();
        let nans: HashSet<u32> =
            ruled.iter().filter(|(_, p)| flow.value(p.a).nan || flow.value(p.b).nan).map(|(&i, _)| i).collect();
        self.rule(&order, &ruled, &needs, &nans, limits, &mut done);
        if done.sources + done.plain + done.one + done.after == 0 {
            *self = was;
            return Ok(done);
        }
        self.optimise(opt::DEAD);
        if self.well_formed().is_err() {
            *self = was;
            return Err(MALFORMED);
        }
        Ok(done)
    }

    /// Stops what the sources `stops` make that is no number: the instruction becomes the last of
    /// what stands behind a copy of it, so that all that read it read the number. How many
    /// instructions that took.
    fn stop(&mut self, stops: &HashMap<u32, Made>) -> u32 {
        if stops.is_empty() {
            return 0;
        }
        let (word, float) = (self.int(32), self.float());
        let ty = self.func_ty(float, vec![word, float, float]);
        self.ptr(ty);
        let V::Func(pick) = self.function("dx.op.binary.f32", ty, Some(Attr::ReadNone), false) else { return 0 };
        let (max, min, zero) = (self.i32(FMAX as u32), self.i32(FMIN as u32), self.f32(0));
        let mut took = 0;
        for b in 0..self.blocks.len() {
            if !self.blocks[b].body.iter().any(|i| stops.contains_key(i)) {
                continue;
            }
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut out = Vec::with_capacity(body.len() + 8);
            for i in body {
                let Some(made) = stops.get(&i) else {
                    out.push(i);
                    continue;
                };
                let code = self.dx_code(i);
                if code == Some(SQRT) {
                    // (of a number below 0: 0)
                    let Op::Call(_, args) = &self.insts[i as usize].op else { unreachable!() };
                    let of = args[1];
                    out.push(self.insts.len() as u32);
                    self.insts.push(Inst { ty: float, op: Op::Call(pick, vec![max, of, zero]), flags: 0 });
                    let of = V::Inst(self.insts.len() as u32 - 1);
                    if let Op::Call(_, args) = &mut self.insts[i as usize].op {
                        args[1] = of;
                    }
                    out.push(i);
                    took += 1;
                    continue;
                }
                let most = if code == Some(EXP) { STOP_EXP } else { STOP };
                let (most, least) = (self.f32(most), self.f32(most | 0x8000_0000));
                // (the lower end first: a NaN comes out as the lowest number, of which the title's
                // clamps make what they make of a NaN)
                let mut with = Vec::new();
                if made.down || made.nan {
                    with.push((max, least));
                }
                if made.up {
                    with.push((min, most));
                }
                let mut last = self.insts[i as usize].clone();
                for (how, k) in with {
                    let v = V::Inst(self.insts.len() as u32);
                    out.push(self.insts.len() as u32);
                    self.insts.push(last);
                    last = Inst { ty: float, op: Op::Call(pick, vec![how, v, k]), flags: 0 };
                    took += 1;
                }
                self.insts[i as usize] = last;
                out.push(i);
            }
            self.blocks[b].body = out;
        }
        took
    }

    /// Writes each product under the rule with what it `needs` to ask. `nans`: those a factor of
    /// which may be a NaN.
    fn rule(
        &mut self,
        order: &[usize],
        ruled: &HashMap<u32, Ruled>,
        needs: &HashMap<u32, [bool; 2]>,
        nans: &HashSet<u32>,
        limits: Limits,
        done: &mut Stopped,
    ) {
        let readers = readers(self, order, ruled);
        // Per instruction: whether it is a product whose zero is +0 as written.
        let mut signed = vec![false; self.insts.len()];
        for (&i, p) in ruled {
            signed[i as usize] = p.after || needs[&i] == p.asks();
        }
        let (zero, bit) = (self.f32(0), self.int(1));
        // (from the last to the first: what reads a product has its own sign settled)
        for &b in order.iter().rev() {
            // The body, the last instruction first.
            let mut body = Vec::with_capacity(self.blocks[b].body.len());
            for i in self.blocks[b].body.clone().into_iter().rev() {
                body.push(i);
                let Some(p) = ruled.get(&i) else { continue };
                let square = p.a == p.b;
                let told = || !square && sign_asked(self, i, &readers, ruled, &signed);
                let mut by_product = |m: &mut Module| {
                    let kept = m.insts.len() as u32;
                    m.insts.push(Inst { ty: bit, op: Op::Cmp(pred::ONE, p.product, zero), flags: 0 });
                    m.insts[i as usize].op = Op::Select(V::Inst(kept), p.product, zero);
                    body.push(kept);
                };
                match needs[&i] {
                    [false, false] if limits.vertices => {
                        let both = p.asks() == [true; 2];
                        // (asked of the product, a factor's NaN would come out as a zero nothing
                        // behind it knows of)
                        if limits.after && both && !p.after && !nans.contains(&i) {
                            by_product(self);
                            done.after += 1;
                        } else {
                            done.left += 1;
                        }
                        signed[i as usize] = both;
                    }
                    [false, false] => {
                        let told = told();
                        let inst = &mut self.insts[i as usize];
                        if told {
                            (inst.op, inst.flags) = (Op::Bin(Bin::Add, p.product, zero), 0);
                        } else {
                            (inst.op, inst.flags) = (Op::Bin(Bin::Mul, p.a, p.b), p.flags);
                        }
                        signed[i as usize] = told || square;
                        done.plain += 1;
                        done.signed += u32::from(told);
                    }
                    // (as it is written)
                    _ if p.after => done.left += 1,
                    n if n == p.asks() && n != [true; 2] => done.left += 1,
                    [true, true] if limits.after => {
                        by_product(self);
                        signed[i as usize] = true;
                        done.after += 1;
                    }
                    [true, true] => done.left += 1,
                    n => {
                        // One of two: its own test, unless the sign of the other's zero is asked for.
                        let test = p.tests[usize::from(n[1])];
                        match test {
                            Some(test) if !told() => {
                                self.insts[i as usize].op = Op::Select(test, zero, p.product);
                                done.one += 1;
                            }
                            _ if limits.after => {
                                by_product(self);
                                signed[i as usize] = true;
                                done.after += 1;
                            }
                            _ => {
                                signed[i as usize] = true;
                                done.left += 1;
                            }
                        }
                    }
                }
            }
            body.reverse();
            self.blocks[b].body = body;
        }
    }
}

#[cfg(test)]
mod finite_tests;
