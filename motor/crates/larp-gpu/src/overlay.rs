//! Panels of text the layer draws over the frame it presents: the settings
//! menu (`larp_hle::settings`) in the middle, the performance panel
//! ([`perf`]) in a corner (the top left one, unless `overlay_position` asks
//! for another), and the pipelines' progress
//! (`crate::pipeline`) in the middle of the top, each shown and hidden on
//! its own.
//! Drawn on the host side, at the output size, after the title's frame is
//! copied into the swap chain's buffer.
//!
//! A panel is opaque. It is drawn into pixels on the processor once per
//! change of its content, into an upload buffer of its own, and each
//! present while it shows copies that buffer into the back buffer
//! (`CopyTextureRegion`), on either path a picture reaches the swap chain
//! by (`Host::present`, and frame generation's own presents). With none
//! shown, the present reads one flag and nothing else is done; nothing runs
//! on the recording threads.

mod font;
pub mod marca;
pub mod perf;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

/// The colour of a span of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    Heading,
    /// (The default since contract C13: the menu's lines' `Default`.)
    #[default]
    Text,
    Dim,
    /// A value as it stands.
    Value,
    /// A value fixed elsewhere (by the environment).
    Fixed,
    /// "Takes effect at once".
    Now,
    /// "Takes effect at the next start".
    Later,
    /// A colour of its own (the performance panel's memory pools).
    Rgb([u8; 3]),
}

/// What a row is, which sets its height and its background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Band {
    Plain,
    /// The panel's title row.
    Title,
    /// The row the cursor is on.
    Selected,
    /// A thin row with a line across.
    Rule,
    /// A bar graph across the row, oldest bar first, the newest against
    /// the right margin: each bar's height (255 the row's) and colour.
    /// Its spans are not drawn.
    Bars(Vec<(u8, Tone)>),
    /// FAVELA (19/12): the frame times of a stretch of time, the row's full
    /// width divided evenly between the bars (each as [`Band::Bars`]' own),
    /// and thin lines across at `marks` (heights, 255 the row's): three rows
    /// high. Its spans are not drawn.
    Graph { bars: Vec<(u8, Tone)>, marks: Vec<u8> },
    /// A row of two lines' height whose first span is drawn at twice the
    /// size (each of its characters takes two columns); the other spans
    /// stand on its baseline.
    Head,
    /// A thin bar across the row, `thick` pixels high before scaling, a
    /// pixel below the row's top: a dim track, the parts laid on it from
    /// the left (each's length in 65,535ths of the track, and its colour),
    /// and a light mark across the row's height at `mark` (the same
    /// scale). The row is three pixels higher than the bar. Its spans are
    /// not drawn.
    Meter { parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8 },
}

/// Text at a column of the panel's grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub column: u16,
    pub text: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub band: Band,
    pub spans: Vec<Span>,
}

/// A panel: rows of spans on a grid `columns` characters wide (what is
/// past the edge is cut).
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
}

/// A place a panel is drawn at, each with a panel of its own: the middle
/// of the output (the menu's, [`show`]), its top left corner
/// ([`show_in_corner`]) and the middle of its top ([`show_at_top`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Middle = 0,
    Corner = 1,
    Top = 2,
}

const PLACES: [Place; 3] = [Place::Middle, Place::Corner, Place::Top];

/// A place's panel: whether it shows, and the panel with its number (one
/// more at each show, over all places).
struct Slot {
    shown: AtomicBool,
    panel: Mutex<Option<(u64, Panel)>>,
}

static SLOTS: [Slot; 3] = [const { Slot { shown: AtomicBool::new(false), panel: Mutex::new(None) } }; 3];
/// Whether any panel shows: the one thing the present reads while none does.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Held while a place's flag and [`SHOWN`] change together, so that one
/// place hiding does not clear [`SHOWN`] while the other is being shown.
static CHANGING: Mutex<()> = Mutex::new(());
static NUMBER: AtomicU64 = AtomicU64::new(0);

fn put(place: Place, panel: Panel) {
    let slot = &SLOTS[place as usize];
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *slot.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, panel));
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    slot.shown.store(true, Ordering::Release);
    SHOWN.store(true, Ordering::Release);
}

fn take_away(place: Place) {
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    SLOTS[place as usize].shown.store(false, Ordering::Release);
    SHOWN.store(SLOTS.iter().any(|s| s.shown.load(Ordering::Acquire)), Ordering::Release);
}

/// Shows `panel` in the middle from the next present on, in place of the
/// one shown there.
pub fn show(panel: Panel) {
    put(Place::Middle, panel);
}

/// Shows no panel in the middle from the next present on.
pub fn hide() {
    take_away(Place::Middle);
}

/// Shows `panel` in the top left corner from the next present on, in place
/// of the one shown there.
pub(crate) fn show_in_corner(panel: Panel) {
    put(Place::Corner, panel);
}

/// FAVELA: whether the corner's panel is drawn bare, its text alone with a
/// dark outline over the game (the frame counter's small view); else on its
/// opaque ground, as before.
static CORNER_BARE: AtomicBool = AtomicBool::new(false);

/// The corner's panel from now on drawn bare ([`CORNER_BARE`]) if `bare`
/// and `LARP_FPS_BACKDROP` does not ask for the ground back.
pub(crate) fn corner_bare(bare: bool) {
    CORNER_BARE.store(bare && !backdrop_asked(), Ordering::Relaxed);
}

/// `LARP_FPS_BACKDROP=1`: the frame counter keeps its opaque ground.
fn backdrop_asked() -> bool {
    static ASKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| std::env::var("LARP_FPS_BACKDROP").is_ok_and(|v| v.trim() == "1"))
}

/// FAVELA (19/12): where and how the corner's panel (the frame counter, F9's
/// panel) is drawn, as the settings have it (`overlay_position`,
/// `overlay_size`, `overlay_opacity`): its corner ([`Corner`]'s number), its
/// size and how opaque its ground is, both in percent.
static CORNER_AT: AtomicU8 = AtomicU8::new(0);
static CORNER_SIZE: AtomicU32 = AtomicU32::new(100);
static CORNER_OPACITY: AtomicU32 = AtomicU32::new(100);

/// The corner of the output the panel is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    fn of(number: u8) -> Corner {
        match number {
            1 => Corner::TopRight,
            2 => Corner::BottomLeft,
            3 => Corner::BottomRight,
            _ => Corner::TopLeft,
        }
    }

    /// Where a picture of `size` goes on an output, `inset` from its edges;
    /// none if it does not fit.
    fn place(self, output: (u32, u32), size: (u32, u32), inset: u32) -> Option<(u32, u32)> {
        let right = output.0.checked_sub(size.0 + inset)?;
        let bottom = output.1.checked_sub(size.1 + inset)?;
        Some((
            if matches!(self, Corner::TopRight | Corner::BottomRight) { right } else { inset.min(right) },
            if matches!(self, Corner::BottomLeft | Corner::BottomRight) { bottom } else { inset.min(bottom) },
        ))
    }
}

fn corner_at() -> Corner {
    Corner::of(CORNER_AT.load(Ordering::Relaxed))
}

/// The settings' `overlay_position`: 0 top left, 1 top right, 2 bottom left, 3 bottom right.
pub fn ask_position(corner: u32) {
    let corner = corner.min(3) as u8;
    if CORNER_AT.swap(corner, Ordering::Relaxed) != corner {
        tracing::info!(target: "larp_gpu::host", position = ?corner_at(), "overlay: the frame counter's corner (overlay_position)");
    }
}

/// The settings' `overlay_size`, in percent (50 to 200).
pub fn ask_size(percent: u32) {
    let percent = percent.clamp(50, 200);
    if CORNER_SIZE.swap(percent, Ordering::Relaxed) != percent {
        tracing::info!(target: "larp_gpu::host", percent, "overlay: the frame counter's size (overlay_size)");
    }
}

/// The settings' `overlay_opacity`, in percent (0 to 100): the ground's; the
/// text, the graph and the bars stay whole.
pub fn ask_opacity(percent: u32) {
    let percent = percent.min(100);
    if CORNER_OPACITY.swap(percent, Ordering::Relaxed) != percent {
        tracing::info!(target: "larp_gpu::host", percent, "overlay: the F9 panel's ground (overlay_opacity)");
    }
}

/// Where the corner's panel was last drawn, on an output of what size: its
/// left, top, right and bottom, in pixels.
static CORNER_DRAWN: Mutex<Option<((u32, u32), [u32; 4])>> = Mutex::new(None);

fn corner_drawn(output: (u32, u32), at: (u32, u32), size: (u32, u32)) {
    *CORNER_DRAWN.lock().unwrap_or_else(|e| e.into_inner()) = Some((output, [at.0, at.1, at.0 + size.0, at.1 + size.1]));
}

/// The corner's panel on an `output`, in pixels, if it shows: what a notice
/// keeps clear of (`crate::menu`).
pub(crate) fn corner_rect(output: (u32, u32)) -> Option<egui::Rect> {
    if !SLOTS[Place::Corner as usize].shown.load(Ordering::Acquire) {
        return None;
    }
    let (of, [left, top, right, bottom]) = (*CORNER_DRAWN.lock().unwrap_or_else(|e| e.into_inner()))?;
    let at = |x: u32, y: u32| egui::pos2(x as f32, y as f32);
    (of == output).then(|| egui::Rect::from_min_max(at(left, top), at(right, bottom)))
}

/// Shows no panel in the corner from the next present on.
pub(crate) fn hide_corner() {
    take_away(Place::Corner);
}

/// Shows `panel` in the middle of the top from the next present on, in
/// place of the one shown there.
pub(crate) fn show_at_top(panel: Panel) {
    put(Place::Top, panel);
}

/// Shows no panel at the top from the next present on.
pub(crate) fn hide_top() {
    take_away(Place::Top);
}

/// The widest a notice of ours is ([`notice_at_top`]), in columns.
const NOTICE_COLUMNS: u16 = 76;

/// The panel of a notice: `lines`, the first as its title, each cut at
/// [`NOTICE_COLUMNS`] less the margin of a column on each side.
fn notice_panel(lines: &[&str]) -> Panel {
    let most = usize::from(NOTICE_COLUMNS) - 2;
    let cut = |line: &str| -> String {
        let mut width = 0;
        line.chars()
            .take_while(|c| {
                width += larp_core::i18n::char_width(*c);
                width <= most
            })
            .collect()
    };
    let rows: Vec<Row> = lines
        .iter()
        .enumerate()
        .map(|(i, line)| Row {
            band: if i == 0 { Band::Title } else { Band::Plain },
            spans: vec![Span { column: 1, text: cut(line), tone: if i == 0 { Tone::Heading } else { Tone::Text } }],
        })
        .collect();
    let widest = rows.iter().flat_map(|r| &r.spans).map(|s| larp_core::i18n::display_width(&s.text)).max().unwrap_or(0);
    Panel { columns: (widest as u16).saturating_add(2).min(NOTICE_COLUMNS), rows }
}

/// FAVELA (10/12/2026): a notice of ours over the game, in the middle of
/// the top, for `for_ms`; then taken away unless another panel was shown
/// there since (the pipelines' progress shares the place). The pause
/// menu's "Sair do jogo" asks for its confirmation with it.
pub fn notice_at_top(lines: &[&str], for_ms: u64) {
    let panel = notice_panel(lines);
    let slot = &SLOTS[Place::Top as usize];
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *slot.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, panel));
    {
        let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
        slot.shown.store(true, Ordering::Release);
        SHOWN.store(true, Ordering::Release);
    }
    let _ = std::thread::Builder::new().name("favela-notice".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(for_ms));
        // (The panel's lock first, as `put` takes them.)
        let panel = SLOTS[Place::Top as usize].panel.lock().unwrap_or_else(|e| e.into_inner());
        if panel.as_ref().is_some_and(|(n, _)| *n == number) {
            take_away(Place::Top);
        }
    });
}

/// Whether a panel is to be drawn, or the preparation's card
/// (`crate::splash::card_up`).
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire) || crate::splash::card_up() || crate::bench_panel::shown()
}

/// Whether a panel of ours is shown: what the UI layer (`crate::uilayer`)
/// has to carry (the preparation's card has a present of its own).
pub(crate) fn ours_shown() -> bool {
    SHOWN.load(Ordering::Acquire) || crate::bench_panel::shown()
}

/// Whether the preparation's card can be drawn into a back buffer of
/// `format` (a `DXGI_FORMAT`): the formats the panels are.
pub(crate) fn supports(format: i32) -> bool {
    copy::texel(windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(format)).is_some()
}

/// A cell of the grid before scaling: the smoothed glyph (10 x 18) and a
/// pixel of space on either side and below it.
const CELL_W: u32 = 12;
const GLYPH_H: u32 = 18;
/// Rows' heights before scaling, and the panel's margin.
const ROW_H: u32 = 26;
const TITLE_H: u32 = 34;
const RULE_H: u32 = 12;
const MARGIN: u32 = 20;

/// How a panel is drawn: the scale of its pixels, and its spacing before
/// scaling.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    /// Pixels of the picture for one before scaling; need not be whole.
    scale: f32,
    /// Around the rows, and between the panel's sides and its text.
    margin: u32,
    /// A plain row's height.
    row: u32,
    /// A line around the panel.
    border: bool,
    /// FAVELA (20/12): the corner panel's own identity (night-blue plate with
    /// rounded corners and an amber edge, the kit's type, its warm tones).
    favela: bool,
}

impl Look {
    /// The settings menu's, at a whole scale.
    fn menu(scale: u32) -> Look {
        Look { scale: scale as f32, margin: MARGIN, row: ROW_H, border: true, favela: false }
    }

    /// The corner panel's: closer set, with no line around it.
    fn corner(scale: f32) -> Look {
        Look { scale, margin: 12, row: 22, border: false, favela: false }
    }

    /// FAVELA (20/12): F9's panel: roomier, on its own rounded plate.
    fn favela(scale: f32) -> Look {
        Look { scale, margin: 16, row: 24, border: false, favela: true }
    }

    /// A length before scaling, in the picture's pixels.
    fn px(&self, v: u32) -> u32 {
        (v as f32 * self.scale).round() as u32
    }
}

const BACKGROUND: [u8; 3] = [16, 18, 24];
const BORDER: [u8; 3] = [58, 74, 102];
const TITLE_BAND: [u8; 3] = [26, 32, 46];
const SELECTED_BAND: [u8; 3] = [36, 54, 86];
const RULE: [u8; 3] = [46, 54, 70];
const MARK: [u8; 3] = [238, 241, 246];

/// FAVELA (20/12): the F9 panel's plate (`#1E1F2E`, night blue), its edge (the
/// kit's amber, a little deeper), its lines and the rounding of its corners
/// (before scaling).
const PLATE: [u8; 3] = [30, 31, 46];
const PLATE_EDGE: [u8; 3] = [226, 150, 96];
const PLATE_RULE: [u8; 3] = [56, 57, 80];
const PLATE_MARK: [u8; 3] = [255, 242, 233];
const PLATE_RADIUS: u32 = 11;

/// The ground a look draws on.
fn ground(look: &Look) -> [u8; 3] {
    if look.favela { PLATE } else { BACKGROUND }
}

/// A text tone in `look`: the kit's warm whites and amber on the F9 plate,
/// the classic colours elsewhere.
fn tone_in(look: &Look, t: Tone) -> [u8; 3] {
    if !look.favela {
        return tone(t);
    }
    match t {
        Tone::Heading => [255, 242, 233],
        Tone::Text => [236, 226, 220],
        Tone::Dim => [160, 156, 178],
        Tone::Value => [248, 236, 227],
        Tone::Fixed => [255, 206, 146],
        Tone::Now | Tone::Later => [243, 165, 108],
        Tone::Rgb(colour) => colour,
    }
}

/// A graph bar's colour in `look`: quiet amber for a frame as the others, the
/// light amber for a long one; a colour of its own as given.
fn bar_in(look: &Look, t: Tone) -> [u8; 3] {
    if !look.favela {
        return tone(t);
    }
    match t {
        Tone::Value | Tone::Text | Tone::Heading | Tone::Now => [196, 138, 92],
        Tone::Fixed | Tone::Later => [255, 206, 146],
        Tone::Dim => [110, 108, 134],
        Tone::Rgb(colour) => colour,
    }
}

/// The signed distance, in pixels, of the middle of pixel (`x`, `y`) from the
/// edge of a `w` x `h` rounded plate of corner radius `r` (negative inside).
fn plate_distance(x: u32, y: u32, w: u32, h: u32, r: f32) -> f32 {
    let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
    let (px, py) = (x as f32 + 0.5 - hw, y as f32 + 0.5 - hh);
    let r = r.min(hw).min(hh);
    let (qx, qy) = (px.abs() - (hw - r), py.abs() - (hh - r));
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// How much of pixel (`x`, `y`) the rounded plate covers, 0 to 1.
fn plate_cover(look: &Look, x: u32, y: u32, w: u32, h: u32) -> f32 {
    (0.5 - plate_distance(x, y, w, h, look.px(PLATE_RADIUS) as f32)).clamp(0.0, 1.0)
}

fn tone(tone: Tone) -> [u8; 3] {
    match tone {
        Tone::Heading => [238, 241, 246],
        Tone::Text => [214, 220, 230],
        Tone::Dim => [128, 138, 152],
        Tone::Value => [146, 210, 255],
        Tone::Fixed => [228, 182, 100],
        Tone::Now => [132, 204, 148],
        Tone::Later => [212, 170, 112],
        Tone::Rgb(colour) => colour,
    }
}

fn row_height(band: &Band, look: &Look) -> u32 {
    match band {
        Band::Title => TITLE_H,
        Band::Rule => RULE_H,
        Band::Bars(_) | Band::Head => 2 * look.row,
        Band::Graph { .. } => 3 * look.row,
        Band::Meter { thick, .. } => u32::from(*thick) + 3,
        Band::Plain | Band::Selected => look.row,
    }
}

/// Where the first row starts before scaling: a title row against the
/// border, any other a margin below it.
fn top(panel: &Panel, look: &Look) -> u32 {
    if panel.rows.first().is_some_and(|r| r.band == Band::Title) { 1 } else { look.margin }
}

/// The panel's size in pixels before scaling.
fn size(panel: &Panel, look: &Look) -> (u32, u32) {
    let width = 2 * look.margin + u32::from(panel.columns) * CELL_W;
    let height = top(panel, look) + look.margin + panel.rows.iter().map(|r| row_height(&r.band, look)).sum::<u32>();
    (width, height)
}

/// The largest whole scale at which the menu's panel fits the output, from
/// one for each 1080 rows of it; 0 if it does not fit at 1.
fn scale(panel: &Panel, width: u32, height: u32) -> u32 {
    let (w, h) = size(panel, &Look::menu(1));
    let mut s = (height / 1080).max(1);
    while s > 0 && (w * s > width || h * s > height) {
        s -= 1;
    }
    s
}

/// A panel drawn: `width` x `height` pixels, RGB, rows top to bottom.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<[u8; 3]>,
}

/// Draws `panel` as `look` has it. An edge is its place before scaling
/// times the look's scale, rounded to a pixel. A glyph's pixels are laid
/// over the picture by how much of each of the picture's they cover, so
/// text keeps its shape at a scale that is not whole; at a whole scale
/// every pixel is covered wholly or not at all.
fn raster(panel: &Panel, look: Look) -> Picture {
    raster_with(panel, look, false, look.favela).0
}

/// [`raster`]; `bare`: on no ground (black, with how much each pixel is
/// covered, 0 to 1, beside the picture: the colours are then those of
/// pixels with their cover multiplied in). `plate`: the F9 look's amber edge
/// around the panel (not under bare text).
fn raster_with(panel: &Panel, look: Look, bare: bool, plate: bool) -> (Picture, Vec<f32>) {
    let (w, h) = size(panel, &look);
    let px = |v: u32| look.px(v);
    let (width, height) = (px(w).max(1), px(h).max(1));
    let one = px(1).max(1);
    let mut pixels = vec![if bare { [0, 0, 0] } else { ground(&look) }; (width * height) as usize];
    let (line, mark_colour) = if look.favela { (PLATE_RULE, PLATE_MARK) } else { (RULE, MARK) };
    let mut covered = vec![if bare { 0.0f32 } else { 1.0 }; (width * height) as usize];
    let mut fill = |x0: u32, y0: u32, x1: u32, y1: u32, colour: [u8; 3]| {
        let (x0, x1) = (x0.min(width), x1.min(width));
        for y in y0..y1.min(height) {
            let row = (y * width) as usize;
            if x0 < x1 {
                pixels[row + x0 as usize..row + x1 as usize].fill(colour);
                covered[row + x0 as usize..row + x1 as usize].fill(1.0);
            }
        }
    };
    if look.border {
        fill(0, 0, width, one, BORDER);
        fill(0, height - one, width, height, BORDER);
        fill(0, 0, one, height, BORDER);
        fill(width - one, 0, width, height, BORDER);
    }
    let mut y = top(panel, &look);
    // Text, drawn once the bands are down: column, top before scaling, the
    // glyphs' size (1, or 2 for a head row's first span), text, colour, and
    // for the kit's type where the row stands (its top and height before
    // scaling, its number) and whether the span ends at the panel's edge or
    // follows the one before it (a head row's).
    let mut texts: Vec<TextItem> = Vec::new();
    for (row_number, row) in panel.rows.iter().enumerate() {
        let rh = row_height(&row.band, &look);
        let (y0, y1) = (px(y), px(y + rh));
        match &row.band {
            Band::Title => fill(one, y0, width - one, y1, TITLE_BAND),
            Band::Selected => fill(px(look.margin / 2), y0, width - px(look.margin / 2), y1, SELECTED_BAND),
            Band::Rule => {
                let rule_at = px(y + rh / 2);
                fill(px(look.margin), rule_at, width - px(look.margin), rule_at + one, line);
            }
            Band::Bars(bars) => {
                // A baseline, and the bars standing on it in slots of three
                // (two of bar, one of gap) before scaling.
                let (left, right) = (look.margin, w - look.margin);
                let base = y + rh - 1;
                fill(px(left), px(base), px(right), y1, line);
                let shown = bars.len().min(((right - left) / 3) as usize);
                let mut x = right - shown as u32 * 3;
                for &(tall, tone_of) in &bars[bars.len() - shown..] {
                    let bar = (u32::from(tall) * (rh - 2) / 255).max(u32::from(tall > 0));
                    fill(px(x), px(base - bar), px(x + 2), px(base), bar_in(&look, tone_of));
                    x += 3;
                }
                y += rh;
                continue;
            }
            Band::Graph { bars, marks } => {
                // The marks, the bars side by side across the whole width
                // over them, and a baseline.
                let (left, right) = (px(look.margin), px(w - look.margin));
                let (top, base) = (y0 + one, px(y + rh - 2));
                let tall = base.saturating_sub(top);
                let high = |v: u8| base - (u32::from(v) * tall + 127) / 255;
                fill(left, base, right, base + one, line);
                let n = bars.len().max(1) as u64;
                let along = |i: u64| left + (i * u64::from(right - left) / n) as u32;
                for (i, &(v, tone_of)) in (0u64..).zip(bars) {
                    if v > 0 {
                        fill(along(i), high(v).min(base.saturating_sub(one)), along(i + 1), base, bar_in(&look, tone_of));
                    }
                }
                for &mark in marks {
                    fill(left, high(mark), right, high(mark) + one, if look.favela { [74, 76, 104] } else { BORDER });
                }
                y += rh;
                continue;
            }
            Band::Meter { parts, mark, thick } => {
                let (left, right) = (px(look.margin), px(w - look.margin));
                let (top, bottom) = (px(y + 1), px(y + 1 + u32::from(*thick)));
                let bottom = bottom.max(top + 1);
                fill(left, top, right, bottom, line);
                let along = |at: u64| left + (at * u64::from(right - left) / u64::from(u16::MAX)) as u32;
                let mut at = 0u64;
                for &(len, colour) in parts {
                    let next = (at + u64::from(len)).min(u64::from(u16::MAX));
                    fill(along(at), top, along(next), bottom, colour);
                    at = next;
                }
                if let Some(mark) = mark {
                    let x = along(u64::from(*mark)).min(right - one);
                    fill(x, y0, x + one, y1, mark_colour);
                }
                y += rh;
                continue;
            }
            Band::Plain | Band::Head => {}
        }
        // Glyphs sit in the middle of their row. In a head row the first
        // span's are twice the size and the others stand on its baseline (a
        // glyph's is 14 of its 18 rows down).
        let head = row.band == Band::Head;
        let first = y + rh.saturating_sub(GLYPH_H * if head { 2 } else { 1 }) / 2;
        for (n, span) in row.spans.iter().enumerate() {
            let (big, at) = match (head, n) {
                (true, 0) => (2, first),
                (true, _) => (1, first + 14),
                (false, _) => (1, first),
            };
            let ends_at_edge = span.column > 0
                && u32::from(span.column) + larp_core::i18n::display_width(&span.text) as u32 == u32::from(panel.columns);
            texts.push(TextItem {
                column: u32::from(span.column),
                top: at,
                big,
                text: span.text.as_str(),
                colour: tone_in(&look, span.tone),
                dim: span.tone == Tone::Dim,
                right: ends_at_edge,
                flow: head && n > 0 && !ends_at_edge,
                row_top: y,
                row_h: rh,
                row: row_number,
            });
        }
        y += rh;
    }
    let is_zh_tw = larp_core::i18n::language() == "zh-TW";
    let mut flowed: Option<(usize, i64)> = None;
    for item in texts {
        let TextItem { column, top, big, text, colour, .. } = item;
        if look.favela && text.chars().all(|c| larp_core::i18n::char_width(c) == 1) {
            let end = draw_run(&mut pixels, &mut covered, (width, height), &look, &item, panel.columns, flowed.filter(|f| f.0 == item.row).map(|f| f.1));
            if let Some(end) = end {
                flowed = Some((item.row, end));
                continue;
            }
        }
        let mut col = column;
        for c in text.chars() {
            let cw = larp_core::i18n::char_width(c) as u32 * big;
            if col + cw > u32::from(panel.columns) {
                break;
            }
            if c == ' ' {
                col += cw;
                continue;
            }
            if c.is_ascii() {
                let glyph = font::glyph(c);
                let left = look.margin + col * CELL_W + big;
                // The picture's pixels for one of the glyph's.
                let k = look.scale * big as f32;
                let (x0, y0) = (px(left), px(top));
                let x1 = px(left + glyph[0].len() as u32 * big).min(width);
                let y1 = px(top + GLYPH_H * big).min(height);
                for y in y0..y1 {
                    let (v0, v1) = ((y - y0) as f32 / k, (y + 1 - y0) as f32 / k);
                    for x in x0..x1 {
                        let (u0, u1) = ((x - x0) as f32 / k, (x + 1 - x0) as f32 / k);
                        let mut cover = 0.0f32;
                        for gy in (v0 as usize)..glyph.len().min(v1.ceil() as usize) {
                            let tall = v1.min(gy as f32 + 1.0) - v0.max(gy as f32);
                            for gx in (u0 as usize)..glyph[gy].len().min(u1.ceil() as usize) {
                                if glyph[gy][gx] {
                                    cover += tall * (u1.min(gx as f32 + 1.0) - u0.max(gx as f32));
                                }
                            }
                        }
                        let cover = (cover / ((u1 - u0) * (v1 - v0))).clamp(0.0, 1.0);
                        if cover > 0.0 {
                            let at = (y * width + x) as usize;
                            let under = pixels[at];
                            pixels[at] = std::array::from_fn(|n| {
                                (f32::from(under[n]) + (f32::from(colour[n]) - f32::from(under[n])) * cover).round() as u8
                            });
                            covered[at] += (1.0 - covered[at]) * cover;
                        }
                    }
                }
            } else {
                let left = look.margin + col * CELL_W;
                let (x0, y0) = (px(left), px(top));
                let cell_w_px = px(cw * CELL_W).max(1);
                let cell_h_px = px(GLYPH_H * big).max(1);
                if let Some(mask) = font::rasterize_unicode(c, cell_w_px, cell_h_px, is_zh_tw) {
                    let x1 = (x0 + cell_w_px).min(width);
                    let y1 = (y0 + cell_h_px).min(height);
                    for y in y0..y1 {
                        let my = (y - y0) as usize;
                        for x in x0..x1 {
                            let mx = (x - x0) as usize;
                            let alpha = mask[my * cell_w_px as usize + mx];
                            if alpha > 0 {
                                let cover = f32::from(alpha) / 255.0;
                                let at = (y * width + x) as usize;
                                let under = pixels[at];
                                pixels[at] = std::array::from_fn(|n| {
                                    (f32::from(under[n]) + (f32::from(colour[n]) - f32::from(under[n])) * cover).round()
                                        as u8
                                });
                                covered[at] += (1.0 - covered[at]) * cover;
                            }
                        }
                    }
                }
            }
            col += cw;
        }
    }
    if plate && look.favela {
        // The plate's edge: an amber ring one pixel wide along the rounded
        // outline, whole, over what the panel drew.
        let edge = one as f32;
        for y in 0..height {
            for x in 0..width {
                let d = plate_distance(x, y, width, height, look.px(PLATE_RADIUS) as f32);
                let ring = (0.5 - d).clamp(0.0, 1.0) * (d + edge + 0.5).clamp(0.0, 1.0);
                if ring > 0.0 {
                    let at = (y * width + x) as usize;
                    let under = pixels[at];
                    pixels[at] = std::array::from_fn(|n| {
                        (f32::from(under[n]) + (f32::from(PLATE_EDGE[n]) - f32::from(under[n])) * ring).round() as u8
                    });
                    covered[at] += (1.0 - covered[at]) * ring;
                }
            }
        }
    }
    (
        Picture {
            width,
            height,
            pixels,
        },
        covered,
    )
}

/// A span of text waiting to be drawn ([`raster_with`]).
#[derive(Clone, Copy)]
struct TextItem<'a> {
    column: u32,
    top: u32,
    big: u32,
    text: &'a str,
    colour: [u8; 3],
    /// A label (the kit's lighter weight).
    dim: bool,
    /// The span ends at the panel's right edge: set there, not at its column.
    right: bool,
    /// A head row's span after the first: follows the one before it.
    flow: bool,
    row_top: u32,
    row_h: u32,
    row: usize,
}

/// The size of the F9 panel's letters (the em, before scaling) and the weights
/// of the kit's type: labels, values, the head's number.
const EM: f32 = 17.0;
const WEIGHT_LABEL: i32 = 500;
const WEIGHT_VALUE: i32 = 600;
const WEIGHT_HEAD: i32 = 700;

/// FAVELA (20/12): `item` drawn in the kit's type (Manrope) at the F9 panel's
/// look: a glyph at a time, the digits all as wide as the zero (and the
/// spaces that stand for a missing digit, at the start of a text or in a run
/// of two, too), so that the figures keep their columns as they change.
/// Returns where the run ended (pixels), or none where the type could not be
/// had (the caller draws the bitmap font then).
fn draw_run(
    pixels: &mut [[u8; 3]],
    covered: &mut [f32],
    (width, height): (u32, u32),
    look: &Look,
    item: &TextItem,
    columns: u16,
    after: Option<i64>,
) -> Option<i64> {
    let em = EM * look.scale * item.big as f32;
    let px = em.round() as i32;
    let weight = if item.big > 1 {
        WEIGHT_HEAD
    } else if item.dim {
        WEIGHT_LABEL
    } else {
        WEIGHT_VALUE
    };
    let zero = font::type_glyph('0', px, weight)?;
    let chars: Vec<char> = item.text.chars().collect();
    let mut laid: Vec<(i64, std::sync::Arc<font::Glyph>)> = Vec::with_capacity(chars.len());
    let mut at = 0i64;
    for (i, &c) in chars.iter().enumerate() {
        let glyph = font::type_glyph(c, px, weight)?;
        let padding = c == ' ' && (i == 0 || chars.get(i + 1) == Some(&' ') || chars.get(i.wrapping_sub(1)) == Some(&' '));
        let cell = if c.is_ascii_digit() || padding { zero.advance } else { glyph.advance };
        // (A digit is centred in its cell.)
        let nudge = if c.is_ascii_digit() { (cell - glyph.advance) / 2 } else { 0 };
        laid.push((at + i64::from(nudge), glyph));
        at += i64::from(cell);
    }
    let run_width = at;
    let left = i64::from(look.px(look.margin)) + i64::from(item.column) * i64::from(look.px(CELL_W));
    let x0 = if item.right {
        i64::from(look.px(look.margin) + look.px(u32::from(columns) * CELL_W)) - run_width
    } else if let (true, Some(after)) = (item.flow, after) {
        left.max(after + i64::from(look.px(10)))
    } else {
        left
    };
    // The baseline: a head row's span stands on the one line; any other
    // centres the capitals in its row.
    let head_row = item.row_h >= 2 * look.row;
    let cap = 0.72 * if head_row { EM * look.scale * 2.0 } else { em };
    let baseline = look.px(item.row_top) as f32 + (look.px(item.row_h) as f32 + cap) / 2.0;
    for (gx, glyph) in &laid {
        let origin_x = x0 + gx - i64::from(glyph.pad);
        let origin_y = baseline.round() as i64 - i64::from(glyph.ascent);
        for gy in 0..glyph.height as i64 {
            let y = origin_y + gy;
            if y < 0 || y >= i64::from(height) {
                continue;
            }
            for xx in 0..glyph.width as i64 {
                let x = origin_x + xx;
                if x < 0 || x >= i64::from(width) {
                    continue;
                }
                let alpha = glyph.alpha[(gy * i64::from(glyph.width) + xx) as usize];
                if alpha == 0 {
                    continue;
                }
                let cover = f32::from(alpha) / 255.0;
                let at = (y as u32 * width + x as u32) as usize;
                let under = pixels[at];
                pixels[at] = std::array::from_fn(|n| {
                    (f32::from(under[n]) + (f32::from(item.colour[n]) - f32::from(under[n])) * cover).round() as u8
                });
                covered[at] += (1.0 - covered[at]) * cover;
            }
        }
    }
    Some(x0 + run_width)
}

/// How dark the outline under bare text is (its alpha at full cover).
const OUTLINE: f32 = 0.85;

/// `panel` drawn bare ([`raster_with`]) with a dark outline `radius` pixels
/// wide under its text, so that it reads over a light sky as over a dark
/// street: RGBA, the alpha multiplied in, rows top to bottom.
fn bare_rgba(panel: &Panel, look: Look) -> (u32, u32, Vec<u8>) {
    // FAVELA (20/12): over a light sky the labels are as the figures (the F9 look's).
    let mut panel = panel.clone();
    if look.favela {
        for span in panel.rows.iter_mut().flat_map(|r| &mut r.spans).filter(|s| s.tone == Tone::Dim) {
            span.tone = Tone::Text;
        }
    }
    let (picture, covered) = raster_with(&panel, look, true, false);
    let (width, height) = (picture.width as usize, picture.height as usize);
    let radius = (look.scale * 1.5).round().clamp(1.0, 3.0) as isize;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let at = y * width + x;
            let text = covered[at];
            // The outline: the most text cover within `radius` (a round pen).
            let mut near = 0.0f32;
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx * dx + dy * dy > radius * radius + radius {
                        continue;
                    }
                    let (nx, ny) = (x as isize + dx, y as isize + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < width && (ny as usize) < height {
                        near = near.max(covered[ny as usize * width + nx as usize]);
                    }
                }
            }
            // The text over its black outline: the colours stay the text's
            // (black adds none), the alpha grows by the outline's.
            let alpha = text + OUTLINE * near * (1.0 - text);
            let [r, g, b] = picture.pixels[at];
            rgba.extend_from_slice(&[r, g, b, (alpha.clamp(0.0, 1.0) * 255.0).round() as u8]);
        }
    }
    (picture.width, picture.height, rgba)
}

/// `panel` on a ground seen through (`opacity`, 0 to 1), its text, graph and
/// bars whole: RGBA, the alpha multiplied in, rows top to bottom.
fn see_through_rgba(panel: &Panel, look: Look, opacity: f32) -> (u32, u32, Vec<u8>) {
    // Dim text would be lost over a light sky: as the rest of the text there.
    let mut panel = panel.clone();
    if opacity < 0.95 {
        for span in panel.rows.iter_mut().flat_map(|r| &mut r.spans).filter(|s| s.tone == Tone::Dim) {
            span.tone = Tone::Text;
        }
    }
    let (picture, covered) = raster_with(&panel, look, true, look.favela);
    let mut rgba = Vec::with_capacity(picture.pixels.len() * 4);
    let under = ground(&look);
    for (at, (pixel, cover)) in picture.pixels.iter().zip(covered).enumerate() {
        // (The pixels have their cover multiplied in already.) The F9 plate's
        // ground has rounded corners.
        let shape = if look.favela { plate_cover(&look, at as u32 % picture.width, at as u32 / picture.width, picture.width, picture.height) } else { 1.0 };
        let ground = opacity * shape * (1.0 - cover);
        let alpha = ((cover + ground).clamp(0.0, 1.0) * 255.0).round() as u8;
        let colour: [u8; 3] = std::array::from_fn(|n| ((f32::from(pixel[n]) + f32::from(under[n]) * ground).round() as u8).min(alpha));
        rgba.extend_from_slice(&[colour[0], colour[1], colour[2], alpha]);
    }
    (picture.width, picture.height, rgba)
}

/// How a back buffer's texel is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Texel {
    Rgba8,
    Bgra8,
    Rgb10a2,
    /// Four half floats; the colours are made linear.
    Rgba16f,
    /// Four 16-bit unsigned normalised values, the display values as the
    /// ten-bit format has them: the UI layer's texture over an HDR10 back
    /// buffer (`crate::uilayer`).
    Rgba16,
}

impl Texel {
    pub(crate) fn bytes(self) -> usize {
        if matches!(self, Texel::Rgba16f | Texel::Rgba16) { 8 } else { 4 }
    }
}

/// An f32 in [0, 1] as an IEEE half (normal values and zero only).
fn half(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    ((exp as u16) << 10) | ((bits >> 13) & 0x3FF) as u16
}

/// Writes `picture` into `to`, rows `pitch` bytes apart, as `texel`s.
/// The colours are display values: stored as they are in the eight- and
/// ten-bit formats (which the title's frame fills with display values),
/// made linear for the float one.
///
/// # Safety
/// `to` must be writable for `pitch * picture.height` bytes, and `pitch`
/// at least `picture.width * texel.bytes()`.
pub(crate) unsafe fn encode(picture: &Picture, texel: Texel, to: *mut u8, pitch: usize) {
    let linear = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    for y in 0..picture.height as usize {
        let row = &picture.pixels[y * picture.width as usize..(y + 1) * picture.width as usize];
        // SAFETY: inside the caller's rows.
        let out = unsafe { to.add(y * pitch) };
        for (x, &[r, g, b]) in row.iter().enumerate() {
            // SAFETY: as above; `x` is below the width.
            unsafe {
                match texel {
                    Texel::Rgba8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([r, g, b, 255]),
                    Texel::Bgra8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([b, g, r, 255]),
                    Texel::Rgb10a2 => {
                        let ten = |v: u8| u32::from(v) * 1023 / 255;
                        let v = ten(r) | ten(g) << 10 | ten(b) << 20 | 3 << 30;
                        out.add(4 * x).cast::<u32>().write_unaligned(v);
                    }
                    Texel::Rgba16 => {
                        let wide = |v: u8| u16::from(v) * 257;
                        out.add(8 * x).cast::<[u16; 4]>().write_unaligned([wide(r), wide(g), wide(b), u16::MAX]);
                    }
                    Texel::Rgba16f => {
                        let v = [half(linear(r)), half(linear(g)), half(linear(b)), half(1.0)];
                        out.add(8 * x).cast::<[u16; 4]>().write_unaligned(v);
                    }
                }
            }
        }
    }
}

/// The panel to draw at `place`: its number, its picture and the look it
/// was drawn with (`look_of` gives it, or none if the panel does not fit),
/// unless it is the one numbered `drawn`. Drawn outside the place's lock,
/// which [`show`] takes.
fn picture(place: Place, drawn: u64, look_of: impl FnOnce(&Panel) -> Option<Look>) -> Option<(u64, Picture, Look)> {
    let (number, panel) = {
        let panel = SLOTS[place as usize].panel.lock().unwrap_or_else(|e| e.into_inner());
        let (number, panel) = panel.as_ref()?;
        if *number == drawn {
            return None;
        }
        (*number, panel.clone())
    };
    let look = look_of(&panel)?;
    Some((number, raster(&panel, look), look))
}

pub(crate) use copy::{PreparedPanels, prepare, record, texel};

/// The copy of the drawn panel into the back buffer (D3D12).
mod copy {
    use std::sync::Mutex;

    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::{Look, PLACES, Panel, Place, SLOTS, Texel, encode, picture, scale, size};

    /// A place's drawn panel: an upload buffer laid out as a texture of the
    /// back buffer's format, for one output, and the number of the panel in
    /// it. A changed panel is drawn into a new buffer; the one before lives
    /// on with the lists that copy from it.
    struct Drawn {
        output: (u32, u32, i32),
        /// The size it was asked at (the corner's panel: `overlay_size`).
        asked: u32,
        buffer: Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
        number: u64,
        /// How far the picture stands in from the output's edges (the
        /// corner's panel).
        inset: u32,
    }

    /// Between the corner's panel and the output's edges, before scaling.
    const CORNER_INSET: u32 = 16;

    /// The scale the corner's panel is drawn at: the monitor's scale for
    /// text (its DPI over 96) times how much the picture is stretched into
    /// the window, so that the panel is as large on the screen as the
    /// system's setting asks of text. At 96 DPI it is 3/4: the font's lines
    /// are 18 pixels, a little above the system's own text. In eighths, so
    /// that the panel's edges fall the same from one drawing to the next.
    fn corner_scale(back_height: u32) -> f32 {
        const AT_96_DPI: f32 = 0.75;
        let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, back_height));
        let stretch = if client_height > 0 { back_height as f32 / client_height as f32 } else { 1.0 };
        ((dpi as f32 / 96.0 * AT_96_DPI * stretch * 8.0).round() / 8.0).clamp(0.5, 4.0)
    }

    /// FAVELA (19/12): the look the corner's panel is drawn with: at
    /// [`corner_scale`] times the size asked for (`overlay_size`), made
    /// smaller as far as it takes to fit the output; none if it never does.
    fn corner_look(panel: &Panel, width: u32, height: u32) -> Option<Look> {
        let percent = super::CORNER_SIZE.load(std::sync::atomic::Ordering::Relaxed);
        fitted_look(panel, corner_scale(height) * percent as f32 / 100.0, width, height)
    }

    pub(super) fn fitted_look(panel: &Panel, scale: f32, width: u32, height: u32) -> Option<Look> {
        let (w, h) = size(panel, &Look::favela(1.0));
        let (w, h) = (w + 2 * CORNER_INSET, h + 2 * CORNER_INSET);
        let most = (width as f32 / w as f32).min(height as f32 / h as f32);
        // (In sixteenths, so that the edges fall the same from one drawing to the next.)
        let scale = (scale.min(most) * 16.0).floor() / 16.0;
        let look = Look::favela(scale);
        (scale >= 0.375 && look.px(w) <= width && look.px(h) <= height).then_some(look)
    }

    static DRAWN: [Mutex<Option<Drawn>>; 3] = [const { Mutex::new(None) }; 3];
    /// The same for the UI layer's pass (`crate::uilayer`): its texture has
    /// another format, so it never takes the back buffer's out of its place.
    static DRAWN_LAYER: [Mutex<Option<Drawn>>; 3] = [const { Mutex::new(None) }; 3];

    /// One panel's copy: its upload buffer, laid out as a texture, and where it goes.
    #[derive(Clone)]
    struct PanelCopy {
        buffer: ID3D12Resource,
        footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        offset: [u32; 2],
    }

    impl PanelCopy {
        /// Records the copy into `back`, in the copy-destination state.
        fn record(&self, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource) {
            let to = D3D12_TEXTURE_COPY_LOCATION {
                // SAFETY: a borrowed pointer the location never releases.
                pResource: unsafe { std::mem::transmute_copy(back) },
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let from = D3D12_TEXTURE_COPY_LOCATION {
                // SAFETY: as above.
                pResource: unsafe { std::mem::transmute_copy(&self.buffer) },
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: self.footprint },
            };
            let [x, y] = self.offset;
            // SAFETY: an open list; the back buffer is a copy destination and holds the
            // footprint at (x, y); the caller keeps the buffer until the list has run.
            unsafe { list.CopyTextureRegion(&to, x, y, 0, &from, None) };
        }
    }

    /// The panels shown for one output, as copies, with their upload buffers kept alive: what
    /// AMD's swap chain's present callback copies over every picture it shows, real and
    /// generated (`crate::fsrfg`, `LARP_FSR_FG_PROXY`). Port of iceboerg00/larp-amd a4d98c24
    /// (pull request 622, GPL-3.0-or-later). Only the opaque panels: the see-through menu and
    /// the bare corner are draws of the host's list (`crate::menu::draw`), so under AMD's swap
    /// chain they show as their opaque panels.
    #[derive(Clone)]
    pub(crate) struct PreparedPanels(Vec<PanelCopy>);

    impl PartialEq for PreparedPanels {
        fn eq(&self, other: &Self) -> bool {
            // Each upload has one footprint, never written again.
            self.0.len() == other.0.len()
                && self.0.iter().zip(&other.0).all(|(a, b)| a.buffer == b.buffer && a.offset == b.offset)
        }
    }

    impl PreparedPanels {
        /// Records the copies into `back`, in the copy-destination state. The caller keeps this
        /// until the list has run.
        pub(crate) fn record(&self, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource) {
            for panel in &self.0 {
                panel.record(list, back);
            }
        }
    }

    /// The opaque panels shown, for an output of `width` x `height` of `format`, drawing a panel
    /// first if it changed ([`PreparedPanels`]); `None` if none shows.
    pub(crate) fn prepare(
        host: &crate::host::Host,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
    ) -> Option<PreparedPanels> {
        let texel = texel(format)?;
        // FAVELA (20/12): in the player's benchmark only its own panel is drawn.
        if crate::bench::product() {
            let panel = bench_copy(format, width, height)?;
            return Some(PreparedPanels(vec![panel]));
        }
        let panels: Vec<_> = PLACES
            .iter()
            .filter(|&&place| SLOTS[place as usize].shown.load(std::sync::atomic::Ordering::Acquire))
            .filter_map(|&place| prepare_one(host, format, texel, width, height, place))
            .collect();
        (!panels.is_empty()).then_some(PreparedPanels(panels))
    }

    /// FAVELA (20/12): the benchmark's panel, drawn and laid out in its upload buffer by the
    /// benchmark's own thread (`crate::bench_panel`): the present only copies it.
    fn bench_copy(format: DXGI_FORMAT, width: u32, height: u32) -> Option<PanelCopy> {
        let (buffer, footprint, offset) = crate::bench_panel::ready((width, height, format.0))?;
        Some(PanelCopy { buffer, footprint, offset })
    }

    pub(crate) fn texel(format: DXGI_FORMAT) -> Option<Texel> {
        Some(match format {
            DXGI_FORMAT_R8G8B8A8_UNORM => Texel::Rgba8,
            DXGI_FORMAT_B8G8R8A8_UNORM => Texel::Bgra8,
            DXGI_FORMAT_R10G10B10A2_UNORM => Texel::Rgb10a2,
            DXGI_FORMAT_R16G16B16A16_FLOAT => Texel::Rgba16f,
            DXGI_FORMAT_R16G16B16A16_UNORM => Texel::Rgba16,
            _ => return None,
        })
    }

    /// Records into `list` the copies of the panels shown into `back` (in
    /// the copy-destination state, `width` x `height` of `format`), drawing
    /// a panel first if it changed. Returns the buffers copied from, which
    /// the caller keeps until the list has run; `None` if nothing was
    /// recorded.
    pub(crate) fn record(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
    ) -> Option<Vec<ID3D12Resource>> {
        let texel = texel(format)?;
        let mut buffers: Vec<ID3D12Resource> = Vec::new();
        // FAVELA (16/12): the preparation's card over the whole frame
        // (`crate::splash`); the menu and the bar at the top are not drawn
        // with it (the menu cannot be opened meanwhile, the card has the count).
        // (Not in the UI layer's pass: the card has a present of its own.)
        let card = if crate::uilayer::in_pass() { None } else { crate::splash::card_frame() };
        // FAVELA (20/12): in the game's own loading screen the progress is a
        // small block with its alpha, under every panel (the menu and a notice
        // are drawn over it as ever), over the game's own picture held while it
        // presents black (`crate::splash::guardado`).
        let (block, card) = match card {
            Some((picture, alpha)) if picture.full.is_empty() => (Some((picture, alpha)), None),
            other => (None, other),
        };
        if let Some((picture, alpha)) = &block {
            use crate::menu::draw::{Layer, record_layer};
            let output = (width, height);
            buffers.extend(crate::splash::guardado::record(host, list, back, format, output));
            let at = [picture.band_at.0 as i32, picture.band_at.1 as i32];
            // (Drawn for another size: the next one is on its way.)
            if *alpha <= 0.0 {
                crate::splash::card_recorded();
            } else if picture.size == output
                && let Some(kept) =
                    record_layer(Layer::Progress, host, list, back, format, output, picture.band_number, picture.band_size, &picture.band, at, *alpha)
            {
                buffers.extend(kept);
                crate::splash::card_recorded();
            }
            if let Some((tip, (x, y), alpha)) = crate::splash::dica::no_quadro(output)
                && let Some(kept) = record_layer(Layer::Tip, host, list, back, format, output, tip.number, tip.size, &tip.rgba, [x, y], alpha)
            {
                buffers.extend(kept);
            }
        }
        let only_bench = crate::bench::product();
        if only_bench && card.is_none() && block.is_none() && let Some(panel) = bench_copy(format, width, height) {
            panel.record(list, back);
            buffers.push(panel.buffer);
        }
        for place in PLACES {
            if only_bench {
                break;
            }
            if !SLOTS[place as usize].shown.load(std::sync::atomic::Ordering::Acquire) {
                continue;
            }
            if card.is_some() && place != Place::Corner {
                continue;
            }
            // FAVELA: the settings menu is drawn over the frame, see-through
            // (`crate::menu`); its plain panel only where it cannot be.
            if place == Place::Middle
                && let Some(kept) = crate::menu::draw::record(host, list, back, format, (width, height))
            {
                buffers.extend(kept);
                continue;
            }
            // FAVELA: the frame counter's small view, its text alone over the
            // game ([`super::corner_bare`]); its opaque panel where it cannot be.
            // FAVELA (19/12): F9's panel too while its ground is seen through (`overlay_opacity`).
            // FAVELA (20/12): and always, for the plate's rounded corners.
            if place == Place::Corner
                && let Some(kept) = record_bare(host, list, back, format, width, height)
            {
                buffers.extend(kept);
                continue;
            }
            if let Some(panel) = prepare_one(host, format, texel, width, height, place) {
                panel.record(list, back);
                buffers.push(panel.buffer);
            }
        }
        // The card last, over everything (the frame counter too).
        if let Some((picture, alpha)) = card
            && let Some(kept) = crate::menu::draw::record_card(host, list, back, format, (width, height), &picture, alpha)
        {
            buffers.extend(kept);
            crate::splash::card_recorded();
        }
        (!buffers.is_empty()).then_some(buffers)
    }

    /// The corner's panel drawn bare, with the menu's blending; none if it
    /// cannot be (then the opaque panel is copied as before).
    fn record_bare(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
    ) -> Option<Vec<ID3D12Resource>> {
        use std::sync::atomic::Ordering::Relaxed;
        /// The last drawn: its number, its output and how it was asked for, its pixels and inset.
        struct Last {
            number: u64,
            asked: ((u32, u32), bool, u32, u32),
            inset: u32,
            size: (u32, u32),
            rgba: Vec<u8>,
        }
        static BARE: Mutex<Option<Last>> = Mutex::new(None);
        let asked = ((width, height), super::CORNER_BARE.load(Relaxed), super::CORNER_OPACITY.load(Relaxed), super::CORNER_SIZE.load(Relaxed));
        let (number, panel) = SLOTS[Place::Corner as usize].panel.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        let mut bare = BARE.lock().unwrap_or_else(|e| e.into_inner());
        if bare.as_ref().is_none_or(|b| b.number != number || b.asked != asked) {
            let look = corner_look(&panel, width, height)?;
            let (pw, ph, rgba) =
                if asked.1 { super::bare_rgba(&panel, look) } else { super::see_through_rgba(&panel, look, asked.2 as f32 / 100.0) };
            *bare = Some(Last { number, asked, inset: look.px(CORNER_INSET), size: (pw, ph), rgba });
        }
        let b = bare.as_ref()?;
        let at = super::corner_at().place((width, height), b.size, b.inset)?;
        super::corner_drawn((width, height), at, b.size);
        crate::menu::draw::record_picture(host, list, back, format, (width, height), b.number, b.size, &b.rgba, at)
    }

    /// The panel at `place` as a copy ([`record`], [`prepare`]), drawn first if it changed.
    fn prepare_one(
        host: &crate::host::Host,
        format: DXGI_FORMAT,
        texel: Texel,
        width: u32,
        height: u32,
        place: Place,
    ) -> Option<PanelCopy> {
        let slots = if crate::uilayer::in_pass() { &DRAWN_LAYER } else { &DRAWN };
        let mut drawn = slots[place as usize].lock().unwrap_or_else(|e| e.into_inner());
        let output = (width, height, format.0);
        // (Another size asked for: drawn again.)
        let asked = if place == Place::Corner { super::CORNER_SIZE.load(std::sync::atomic::Ordering::Relaxed) } else { 0 };
        if drawn.as_ref().is_some_and(|d| d.output != output || d.asked != asked) {
            *drawn = None;
        }
        let d = drawn.get_or_insert_with(|| Drawn { output, asked, buffer: None, number: 0, inset: 0 });
        let look_of = |panel: &Panel| match place {
            Place::Middle => {
                let s = scale(panel, width, height);
                (s > 0).then(|| Look::menu(s))
            }
            Place::Corner => corner_look(panel, width, height),
            Place::Top => {
                let look = Look::corner(corner_scale(height));
                let (w, h) = size(panel, &look);
                (look.px(w + 2 * CORNER_INSET) <= width && look.px(h + 2 * CORNER_INSET) <= height).then_some(look)
            }
        };
        if let Some((number, picture, look)) = picture(place, d.number, look_of) {
            let pitch = (picture.width as u64 * texel.bytes() as u64)
                .next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
            let (resource, data) = host.upload_buffer(crate::hostmem::Pool::Upload, pitch * u64::from(picture.height))?;
            let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: format,
                    Width: picture.width,
                    Height: picture.height,
                    Depth: 1,
                    RowPitch: pitch as u32,
                },
            };
            // SAFETY: the new buffer, mapped, is `pitch` bytes a row for the
            // picture's rows, and nothing reads it yet.
            unsafe { encode(&picture, texel, data, pitch as usize) };
            d.buffer = Some((resource, footprint));
            d.number = number;
            d.inset = if place == Place::Middle { 0 } else { look.px(CORNER_INSET) };
        }
        let (buffer, footprint) = d.buffer.as_ref()?;
        let f = footprint.Footprint;
        let inset = d.inset;
        if f.Width + inset > width || f.Height + inset > height {
            return None;
        }
        let offset = match place {
            // A notice's plain panel: at the right side, as the notice is.
            Place::Middle if crate::menu::notice_alone() => [width - f.Width - (width / 40).min(width - f.Width), (height / 9).min(height - f.Height)],
            Place::Middle => [(width - f.Width) / 2, (height - f.Height) / 2],
            Place::Corner => {
                let (x, y) = super::corner_at().place((width, height), (f.Width, f.Height), inset)?;
                super::corner_drawn((width, height), (x, y), (f.Width, f.Height));
                [x, y]
            }
            Place::Top => [(width - f.Width) / 2, inset],
        };
        Some(PanelCopy { buffer: buffer.clone(), footprint: *footprint, offset })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frame counter's small view, as `perf` makes it.
    fn counter() -> Panel {
        let span = |column: u16, text: &str, tone: Tone| Span { column, text: text.to_owned(), tone };
        Panel {
            columns: 22,
            rows: vec![Row {
                band: Band::Head,
                spans: vec![
                    span(0, "60", Tone::Heading),
                    span(5, "(60)", Tone::Rgb([140, 200, 255])),
                    span(10, "fps", Tone::Dim),
                    span(15, "16.7 ms", Tone::Value),
                ],
            }],
        }
    }

    #[test]
    fn a_notice_is_its_lines_the_first_a_title_and_never_too_wide() {
        let panel = notice_panel(&["Sair do jogo", "Escolha de novo em até 5 s."]);
        assert_eq!(panel.rows.len(), 2);
        assert_eq!(panel.rows[0].band, Band::Title);
        assert_eq!(panel.rows[1].band, Band::Plain);
        assert_eq!(panel.rows[1].spans[0].text, "Escolha de novo em até 5 s.");
        assert_eq!(panel.columns, 27 + 2, "the widest line and a column on each side");
        let long = "x".repeat(200);
        let panel = notice_panel(&[&long]);
        assert_eq!(panel.columns, NOTICE_COLUMNS);
        assert_eq!(panel.rows[0].spans[0].text.len(), usize::from(NOTICE_COLUMNS) - 2);
        assert_eq!(notice_panel(&[]).rows.len(), 0);
    }

    #[test]
    fn a_panel_on_its_ground_is_drawn_as_before() {
        let look = Look::corner(0.75);
        let (picture, covered) = raster_with(&counter(), look, false, false);
        assert!(covered.iter().all(|&c| c == 1.0));
        assert_eq!(picture.pixels[0], BACKGROUND);
        assert_eq!(picture.pixels, raster(&counter(), look).pixels);
    }

    #[test]
    fn the_bare_counter_is_its_text_and_an_outline_alone() {
        for scale in [0.5, 0.75, 1.0, 1.5, 2.25] {
            let look = Look::corner(scale);
            let opaque = raster(&counter(), look);
            let (width, height, rgba) = bare_rgba(&counter(), look);
            assert_eq!((width, height), (opaque.width, opaque.height), "the same size at {scale}");
            assert_eq!(rgba.len(), (width * height * 4) as usize);
            // Nothing over the game in the margin: its corners are clear.
            for (x, y) in [(0, 0), (width - 1, 0), (0, height - 1), (width - 1, height - 1)] {
                assert_eq!(rgba[((y * width + x) * 4 + 3) as usize], 0, "clear at ({x}, {y}), {scale}");
            }
            let pixels: Vec<&[u8]> = rgba.chunks_exact(4).collect();
            // The alpha is multiplied in: no colour above its alpha.
            assert!(pixels.iter().all(|p| p[..3].iter().all(|&c| c <= p[3])), "premultiplied at {scale}");
            // Text, whole: the rate's white shows at full alpha.
            assert!(pixels.iter().any(|p| p[3] == 255 && p[0] > 200), "text at {scale}");
            // An outline: dark pixels, part covered, around it.
            let dark = pixels.iter().filter(|p| p[3] > 150 && p[..3].iter().all(|&c| c < 24)).count();
            assert!(dark > 20, "an outline at {scale}: {dark} pixels");
            // And most of the panel shows the game through.
            let clear = pixels.iter().filter(|p| p[3] == 0).count();
            assert!(clear * 2 > pixels.len(), "mostly clear at {scale}: {clear} of {}", pixels.len());
        }
    }

    #[test]
    fn a_bare_corner_follows_the_counters_view() {
        corner_bare(true);
        assert_eq!(CORNER_BARE.load(Ordering::Relaxed), !backdrop_asked());
        corner_bare(false);
        assert!(!CORNER_BARE.load(Ordering::Relaxed));
    }

    /// FAVELA 19/12: the panel stays inside the output in every corner, and is
    /// nowhere if it does not fit.
    #[test]
    fn the_corner_asked_for_is_where_the_panel_goes() {
        let at = |n: u8| Corner::of(n).place((1920, 1080), (300, 200), 12);
        assert_eq!([at(0), at(1), at(2), at(3)], [Some((12, 12)), Some((1608, 12)), Some((12, 868)), Some((1608, 868))]);
        assert_eq!(Corner::of(9), Corner::TopLeft);
        assert_eq!(Corner::of(3).place((300, 200), (300, 200), 12), None);
    }

    #[test]
    fn a_panel_too_large_for_the_output_is_made_smaller_and_never_lost() {
        let panel = Panel { columns: 30, rows: vec![Row { band: Band::Plain, spans: Vec::new() }; 40] };
        for (w, h) in [(1280, 720), (1920, 1080), (3840, 2160)] {
            for asked in [0.5, 0.75, 1.5, 3.0, 4.0] {
                let look = copy::fitted_look(&panel, asked, w, h).expect("it fits made smaller");
                let (pw, ph) = size(&panel, &look);
                assert!(look.px(pw) < w && look.px(ph) < h && look.scale <= asked, "{w}x{h} {asked}: {}", look.scale);
            }
        }
        assert!(copy::fitted_look(&panel, 1.0, 100, 100).is_none());
    }

    #[test]
    fn a_ground_seen_through_keeps_the_text_and_the_graph_whole() {
        let mut panel = counter();
        panel.rows.push(Row { band: Band::Graph { bars: vec![(255, Tone::Value); 60], marks: vec![128] }, spans: Vec::new() });
        let look = Look::corner(1.0);
        let opaque = raster(&panel, look);
        let (w, h, rgba) = see_through_rgba(&panel, look, 1.0);
        assert_eq!((w, h), (opaque.width, opaque.height));
        assert!(rgba.chunks_exact(4).zip(&opaque.pixels).all(|(a, b)| a[3] == 255 && (0..3).all(|n| a[n].abs_diff(b[n]) <= 2)), "opaque: as the panel");
        let (_, _, rgba) = see_through_rgba(&panel, look, 0.4);
        assert!(rgba.chunks_exact(4).all(|p| p[3] >= 102 && p[..3].iter().all(|&c| c <= p[3])), "premultiplied");
        assert_eq!(rgba[3], 102, "the ground at 40 %");
        let blue = tone(Tone::Value);
        let bars = rgba.chunks_exact(4).filter(|p| p[3] == 255 && p[..3] == blue).count();
        assert!(bars > 1000, "the bars whole: {bars}");
    }

    /// `rgba` (premultiplied) over `under`, as the card blends it.
    fn over(under: [u8; 3], p: &[u8]) -> [u8; 3] {
        let a = f32::from(p[3]) / 255.0;
        std::array::from_fn(|n| (f32::from(p[n]) + f32::from(under[n]) * (1.0 - a)).round().min(255.0) as u8)
    }

    /// Pictures of the counter over a light sky and a dark street, bare
    /// and (for comparison) on its old ground, in `X:\favela\integ\fps-0912`
    /// (`LARP_FPS_PREVIEW_DIR` for another folder).
    #[test]
    #[ignore = "writes pictures for a person to look at"]
    fn preview_pictures() {
        let dir = std::env::var_os("LARP_FPS_PREVIEW_DIR").map_or_else(|| r"X:\favela\integ\fps-0912".into(), std::path::PathBuf::from);
        std::fs::create_dir_all(&dir).unwrap();
        // A light sky (bright, with a band of white cloud) and a dark street.
        let light = |x: u32, y: u32| -> [u8; 3] {
            if (x / 37 + y / 23) % 5 == 0 { [250, 251, 252] } else { [(170 + y % 60) as u8, (200 + y % 40) as u8, 235] }
        };
        let dark = |x: u32, y: u32| -> [u8; 3] { [(14 + (x + y) % 18) as u8, (16 + x % 14) as u8, 22] };
        for scale in [0.75f32, 1.5] {
            let look = Look::corner(scale);
            let inset = look.px(16);
            let (pw, ph, rgba) = bare_rgba(&counter(), look);
            let opaque = raster(&counter(), look);
            let (w, h) = (pw + 2 * inset, 2 * (ph + 2 * inset));
            for (name, ground) in [("claro", &light as &dyn Fn(u32, u32) -> [u8; 3]), ("escuro", &dark as &dyn Fn(u32, u32) -> [u8; 3])] {
                let mut out = Vec::with_capacity((w * h * 4) as usize);
                for y in 0..h {
                    for x in 0..w {
                        let under = ground(x, y);
                        // Top: bare. Bottom: the old opaque panel.
                        let (top, py) = if y < h / 2 { (true, y) } else { (false, y - h / 2) };
                        let inside = x >= inset && x < inset + pw && py >= inset && py < inset + ph;
                        let c = if !inside {
                            under
                        } else {
                            let at = ((py - inset) * pw + (x - inset)) as usize;
                            if top { over(under, &rgba[at * 4..at * 4 + 4]) } else { opaque.pixels[at] }
                        };
                        out.extend_from_slice(&[c[0], c[1], c[2], 255]);
                    }
                }
                let path = dir.join(format!("contador-{name}-x{scale}.png"));
                let file = std::fs::File::create(&path).unwrap();
                let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w, h);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder.write_header().unwrap().write_image_data(&out).unwrap();
                println!("{}", path.display());
            }
        }
    }
}
