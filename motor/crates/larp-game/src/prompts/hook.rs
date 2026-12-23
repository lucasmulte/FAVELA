//! Hands the redrawn icon movie to the title.
//!
//! The UI runtime asks one title function, through a pointer, for the address
//! of every movie it loads. [`install`] puts [`movie_address`] in that
//! pointer. The streaming store hands a movie over as an address in memory;
//! when that movie is the icon movie, a redrawn copy in each style is kept.
//! A movie that later loads the icon movie by name is answered with the
//! address of the copy in the style wanted then (or with the original, if
//! the title's own pictures are); one that asks while the copies are still
//! being drawn gets the original.
//! Nothing else about a request changes.
//!
//! Each copy served carries every look, each under its own class names. A
//! second hook ([`class_lookup`]) answers the title's lookup of an icon
//! class with a live icon that holds all the looks and shows the one
//! [`Wanted`] gives now, so prompts already on screen follow the last
//! device used.
//!
//! FAVELA: the copies with every look and the lookup hook are from
//! larpcity/larp 69cb4e3 (PR #3135, GPL-3.0-or-later), adapted to the
//! copies this module already drew in each style.

use std::cell::OnceCell;
use std::ffi::{CString, c_char, c_void};
use std::mem::offset_of;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use larp_formats::gfx;
use larp_loader::{LoadedImage, SlotError};

use super::{
    Exported, HookOffsets, ICON_CLASS, LIVE_PLATFORM, LOOK_MARKERS, LOOK_PROBE, LOOKS, Refusal,
    Style, font::Fonts, icon_class, icon_number, with_alternates,
};

/// The size of the buffer a string's text is read into: text of 511 bytes
/// and its NUL at most.
const TEXT_BUFFER_BYTES: usize = 512;
/// The largest movie copied: the icon movie is 28 KB (Series 1.0.2.1), and
/// a larger one costs a copy and a parse on the loading thread for nothing.
const LARGEST_MOVIE_BYTES: usize = 256 << 10;
/// The most distinct icon movies redrawn in one run; the title has one.
const MOST_DRAWN: usize = 8;
/// The most places in the store remembered at once; the oldest go first.
const MOST_STORED: usize = 64;
/// A UI runtime string is a pointer to a block, with flags in these bits
/// (seen in the strings the title passes, Series 1.0.2.1).
const STRING_FLAG_MASK: usize = 3;
/// Where the text starts in a string's block, after a size and a count
/// (seen there too).
const STRING_TEXT_OFFSET_BYTES: usize = 12;

/// A UI runtime string: a pointer to a block, with flags in its low bits.
#[repr(transparent)]
#[derive(Clone, Copy, Debug)]
struct UiString(usize);

/// The start of what the UI runtime passes to describe the movie it wants:
/// the kind of request and the movie's name. The parent's path follows, and
/// is not read.
#[repr(C)]
struct Location {
    kind: u32,
    name: UiString,
}

const _: () = assert!(offset_of!(Location, kind) == 0 && offset_of!(Location, name) == 8);

/// The requests the hook acts on, by the kind the record names (seen in the
/// title's requests while its first screen loads, Series 1.0.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    /// Kind 0: the streaming store has just read the movie into memory.
    HandedOver,
    /// Kind 3: a movie loads another movie by name.
    LoadedByAMovie,
}

impl TryFrom<u32> for Request {
    type Error = u32;

    fn try_from(kind: u32) -> Result<Self, u32> {
        match kind {
            0 => Ok(Self::HandedOver),
            3 => Ok(Self::LoadedByAMovie),
            other => Err(other),
        }
    }
}

type BuildAddress = unsafe extern "system" fn(*mut c_void, *mut UiString, *const Location);
type AssignString = unsafe extern "system" fn(*mut UiString, *const c_char);

/// The title's own functions, set once before the pointer is replaced.
struct Title {
    build_address: BuildAddress,
    assign_string: AssignString,
}

static TITLE: OnceLock<Title> = OnceLock::new();

/// Says which pictures a movie that loads the icon movie now gets: a
/// style's, or the title's own (`None`).
pub type Wanted = fn() -> Option<Style>;

/// Set once with the hook; key caps until then.
static WANTED: OnceLock<Wanted> = OnceLock::new();

/// The look wanted now: the device in use's ([`Wanted`]), under the F10
/// menu's choice and the seat (M-K8, B13: `super::look_now`).
fn wanted() -> Option<Style> {
    super::look_now(WANTED.get().map_or(Some(Style::KeyCaps), |wanted| wanted()))
}

/// The styles a movie is redrawn in, in the order [`Copies`] keeps them.
const STYLES: [Style; 4] = [Style::KeyCaps, Style::PlayStation, Style::KeyCapsDriving, Style::KeyCapsFlying];

/// An icon movie's redrawn copies, one per style of [`STYLES`]; a style it
/// could not be drawn in has none.
type Copies = [Option<&'static [u8]>; STYLES.len()];

/// The copies served of an icon movie, one per look of [`LOOKS`] its own
/// icon classes show (the title's Xbox pictures first), each exporting
/// every look under its alternate classes ([`with_alternates`]); a look
/// that could not be drawn has none.
type Served = [Option<&'static [u8]>; LOOKS.len()];

/// How many times a movie loaded the icon movie, so that the first
/// [`MOST_SAID`] are logged: with the time, they say which screens follow a
/// change of device.
static ASKED: AtomicU32 = AtomicU32::new(0);
const MOST_SAID: u32 = 200;

/// Warnings logged once each, however often their cause comes back.
#[derive(Clone, Copy, Debug)]
enum Warning {
    Unreadable,
    NothingDrawn,
    TooManyMovies,
    NoAlternates,
}

static WARNED: AtomicU8 = AtomicU8::new(0);

fn warn_once(warning: Warning) {
    let bit = 1 << warning as u8;
    if WARNED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        if matches!(warning, Warning::NoAlternates) {
            // The redrawn movie is served; only the change on screen is lost.
            tracing::warn!(
                ?warning,
                "prompts: icons on screen keep the look they loaded with (no alternate looks in the icon movie)"
            );
        } else {
            tracing::warn!(
                ?warning,
                "prompts: the icon movie keeps its gamepad pictures"
            );
        }
    }
}

/// A movie the store handed over and our redrawn copies of it.
struct Drawn {
    original: Box<[u8]>,
    redrawn: Copies,
}

/// Where the store keeps a movie we serve copies of.
struct Stored {
    tag: String,
    address: usize,
    len: usize,
    served: Served,
}

/// A served copy of an icon movie, made once for each distinct original and
/// look of its own icon classes.
struct Combined {
    original: Box<[u8]>,
    base: Option<Style>,
    movie: &'static [u8],
}

/// The redrawn movies, one per distinct original; icon movies that could
/// not be redrawn; the copies served, with every look; and where the store
/// keeps each original. A redrawn or served movie is never freed: the
/// title may read it for as long as it runs.
struct Kept {
    drawn: Vec<Drawn>,
    refused: Vec<Box<[u8]>>,
    combined: Vec<Combined>,
    stored: Vec<Stored>,
}

/// Held only to look up or change an entry: never across a call into the
/// title, a redraw or a log line.
static KEPT: Mutex<Kept> = Mutex::new(Kept {
    drawn: Vec::new(),
    refused: Vec::new(),
    combined: Vec::new(),
    stored: Vec::new(),
});

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why the hook was not placed.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    #[error("the pointer does not lead to code of the image")]
    NotATitlePointer,
    #[error("the hook is already placed")]
    AlreadyPlaced,
    #[error(transparent)]
    Slot(#[from] SlotError),
}

/// Replaces the title's movie address pointer with [`movie_address`], which
/// answers with the icon movie redrawn in the style `wanted` says at that
/// time, and detours the title's class lookup to [`class_lookup`], so that
/// icons already on screen show what `wanted` says frame by frame. The
/// pointer is read and checked, and the title's functions kept, before it
/// is written; a lookup whose first bytes are not the build's is left
/// alone (prompts then follow a change only where the icon movie loads).
///
/// # Safety
///
/// `image` is the mapped and bound image of the build `offsets` belong to,
/// and no title thread runs yet.
pub unsafe fn install(
    image: &LoadedImage,
    offsets: HookOffsets,
    wanted: Wanted,
) -> Result<(), Refused> {
    let assign_string = image.code_address(offsets.string_assign.0)?;
    let slot = offsets.movie_address_builder.0;
    // SAFETY: no title thread runs, per the caller.
    let build_address = unsafe { image.read_pointer(slot) }?;
    let builder_offset = build_address
        .checked_sub(image.base())
        .and_then(|offset| u32::try_from(offset).ok())
        .ok_or(Refused::NotATitlePointer)?;
    if image.code_address(builder_offset).is_err() {
        return Err(Refused::NotATitlePointer);
    }
    // SAFETY: both addresses are code of the build the offsets belong to,
    // checked to lie in its code sections, and the types are those
    // functions' arguments.
    let title = unsafe {
        Title {
            build_address: std::mem::transmute::<usize, BuildAddress>(build_address),
            assign_string: std::mem::transmute::<usize, AssignString>(assign_string),
        }
    };
    TITLE.set(title).map_err(|_| Refused::AlreadyPlaced)?;
    WANTED.set(wanted).map_err(|_| Refused::AlreadyPlaced)?;
    let hook: BuildAddress = movie_address;
    // SAFETY: no title thread runs, per the caller.
    unsafe { image.write_pointer(slot, hook as usize) }?;
    // Without the lookup hook, prompts follow the last device used only
    // from the icon movie's next load.
    let lookup = class_lookup as ClassLookup as usize;
    let placed = image.code_address(offsets.class_lookup.0).map_err(|e| e.to_string()).and_then(|at| {
        // SAFETY: the start of the lookup in the build the offsets belong
        // to, whose first bytes are checked against the entry, which holds
        // whole instructions with no relative operand; no title thread
        // runs, per the caller.
        unsafe { larp_loader::detour(at, offsets.class_lookup_entry, &[], lookup, &CLASS_LOOKUP) }
            .map_err(|e| e.to_string())
    });
    if let Err(error) = placed {
        tracing::warn!(%error, "prompts: icons on screen change look only when the icon movie loads again");
    }
    Ok(())
}

/// A movie in memory, as the title's address text names it:
/// `memory:$<address, hex>,<length>,<number>:<tag>`.
#[derive(Debug, PartialEq, Eq)]
struct InMemory<'a> {
    address: usize,
    len: usize,
    tag: &'a str,
}

impl<'a> InMemory<'a> {
    /// `None` when the text names no movie, or one shorter than a movie's
    /// header or larger than this module copies.
    fn parse(text: &'a str) -> Option<Self> {
        Self::parse_up_to(text, LARGEST_MOVIE_BYTES)
    }

    /// As [`Self::parse`], for a movie of `largest` bytes at most.
    fn parse_up_to(text: &'a str, largest: usize) -> Option<Self> {
        let (fields, tag) = text.strip_prefix("memory:$")?.split_once(':')?;
        let mut fields = fields.split(',');
        let address = usize::from_str_radix(fields.next()?, 16).ok()?;
        let len: usize = fields.next()?.parse().ok()?;
        (address != 0 && (gfx::HEADER_BYTES..=largest).contains(&len)).then_some(Self {
            address,
            len,
            tag,
        })
    }
}

/// The address text for one of our movies, tagged with the name the movie
/// was asked for by. With the store's own tag in the text instead, the
/// title's screen stayed black (Series 1.0.2.1, measured).
fn address_text(movie: &[u8], name: &str) -> Option<CString> {
    CString::new(format!(
        "memory:${:016X},{},0:darner:{name}",
        movie.as_ptr().addr(),
        movie.len()
    ))
    .ok()
}

/// The text of a UI runtime string, read into a buffer of our own.
struct UiText {
    bytes: [u8; TEXT_BUFFER_BYTES],
    len: usize,
}

impl UiText {
    fn as_str(&self) -> &str {
        self.bytes
            .get(..self.len)
            .and_then(|text| std::str::from_utf8(text).ok())
            .unwrap_or_default()
    }

    /// The text of `string`. `None` when it is empty, does not fit the
    /// buffer with its NUL, or is not UTF-8.
    ///
    /// # Safety
    ///
    /// `string` is a live UI runtime string that no other thread changes.
    unsafe fn read(string: UiString) -> Option<Self> {
        let block = string.0 & !STRING_FLAG_MASK;
        if block == 0 {
            return None;
        }
        let from = block.checked_add(STRING_TEXT_OFFSET_BYTES)? as *const u8;
        let mut text = Self {
            bytes: [0; TEXT_BUFFER_BYTES],
            len: 0,
        };
        for at in 0..TEXT_BUFFER_BYTES {
            // SAFETY: the text ends in a NUL, and the read stops at it.
            let byte = unsafe { from.add(at).read() };
            if byte == 0 {
                text.len = at;
                let valid = std::str::from_utf8(text.bytes.get(..at)?).is_ok();
                return (valid && at > 0).then_some(text);
            }
            *text.bytes.get_mut(at)? = byte;
        }
        None
    }
}

/// A copy of the movie at `memory`; `None` when its header does not name
/// an uncompressed movie of that length.
///
/// # Safety
///
/// `memory` names bytes the title holds readable for this call.
unsafe fn copy_of(memory: &InMemory) -> Option<Box<[u8]>> {
    let from = memory.address as *const u8;
    // SAFETY: the first bytes of the ones the title names; `InMemory`
    // names at least a header's worth.
    let header = unsafe { from.cast::<[u8; gfx::HEADER_BYTES]>().read_unaligned() };
    if !gfx::names_movie(&header, memory.len) {
        return None;
    }
    let mut copy = Vec::with_capacity(memory.len);
    // SAFETY: the title names these bytes, and the copy has room for them;
    // they are copied, since the store reuses its buffer.
    unsafe {
        from.copy_to_nonoverlapping(copy.as_mut_ptr(), memory.len);
        copy.set_len(memory.len);
    }
    Some(copy.into_boxed_slice())
}

/// The redrawn copies of `original`, drawn once for each distinct original.
/// `None` when it is not the icon movie or cannot be drawn in any style; an
/// icon movie that cannot be drawn is remembered, and not tried again.
fn redrawn(original: &[u8]) -> Option<Copies> {
    let drawn_before = |kept: &Kept| {
        kept.drawn
            .iter()
            .find(|drawn| *drawn.original == *original)
            .map(|drawn| drawn.redrawn)
    };
    {
        let kept = kept();
        if let Some(redrawn) = drawn_before(&kept) {
            return Some(redrawn);
        }
        if kept.refused.iter().any(|refused| **refused == *original) {
            return None;
        }
        if kept.drawn.len() >= MOST_DRAWN {
            drop(kept);
            warn_once(Warning::TooManyMovies);
            return None;
        }
    }
    let fonts = OnceCell::new();
    let glyph = |character| fonts.get_or_init(Fonts::open).glyph(character);
    let mut drawn: [Option<Box<[u8]>>; STYLES.len()] = [const { None }; STYLES.len()];
    let mut warning = None;
    for (style, drawn) in STYLES.into_iter().zip(&mut drawn) {
        match style.redraw(original, &glyph) {
            Ok(movie) => *drawn = Some(movie.into_boxed_slice()),
            Err(Refusal::NotIconMovie) => return None,
            Err(Refusal::Unreadable) => warning = Some(Warning::Unreadable),
            Err(Refusal::NothingDrawn) => warning = Some(Warning::NothingDrawn),
        }
    }
    if drawn.iter().any(Option::is_some) {
        let mut kept = kept();
        if let Some(redrawn) = drawn_before(&kept) {
            return Some(redrawn);
        }
        let redrawn: Copies = drawn.map(|movie| movie.map(|movie| &*Box::leak(movie)));
        kept.drawn.push(Drawn {
            original: original.into(),
            redrawn,
        });
        drop(kept);
        for (style, movie) in STYLES.into_iter().zip(redrawn) {
            tracing::info!(?style, bytes = movie.map(<[u8]>::len), "prompts: pictures drawn into the icon movie");
        }
        return Some(redrawn);
    }
    let warning = warning?;
    let mut kept = kept();
    if kept.refused.len() < MOST_DRAWN && !kept.refused.iter().any(|refused| **refused == *original) {
        kept.refused.push(original.into());
    }
    drop(kept);
    warn_once(warning);
    None
}

/// The copy of `original` served when its own icon classes show `base`:
/// that look (`base_movie`) with every look of `looks` exported under its
/// alternate classes; made once for each distinct original and base.
/// `base_movie` itself when that cannot be made, or the cache is full.
fn combined(
    original: &[u8],
    base: Option<Style>,
    base_movie: &'static [u8],
    looks: &[(Option<Style>, &[u8])],
) -> &'static [u8] {
    let made_before = |kept: &Kept| {
        kept.combined
            .iter()
            .find(|made| made.base == base && *made.original == *original)
            .map(|made| made.movie)
    };
    {
        let kept = kept();
        if let Some(movie) = made_before(&kept) {
            return movie;
        }
        if kept.combined.len() >= MOST_DRAWN * 3 {
            return base_movie;
        }
    }
    let (movie, exported) = match with_alternates(base_movie, looks) {
        Ok(made) => made,
        Err(_) => {
            warn_once(Warning::NoAlternates);
            return base_movie;
        }
    };
    let mut kept = kept();
    if let Some(movie) = made_before(&kept) {
        return movie;
    }
    let movie: &'static [u8] = Box::leak(movie.into_boxed_slice());
    kept.combined.push(Combined {
        original: original.into(),
        base,
        movie,
    });
    drop(kept);
    note_exported(&exported);
    tracing::info!(
        bytes = movie.len(),
        "prompts: the icon movie carries every look, for the prompts to follow the last device used"
    );
    movie
}

/// The title's own icon movie, kept for as long as it runs: once for each
/// distinct movie.
fn own_movie(original: &[u8]) -> &'static [u8] {
    static OWN: Mutex<Vec<&'static [u8]>> = Mutex::new(Vec::new());
    let mut own = OWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&movie) = own.iter().find(|&&movie| movie == original) {
        return movie;
    }
    let movie: &'static [u8] = Box::leak(original.into());
    if own.len() < MOST_DRAWN {
        own.push(movie);
    }
    movie
}

/// The copies served of `original`, one per look of [`LOOKS`]: the title's
/// own pictures and each style of `copies` drawn, each exporting every
/// look ([`combined`]).
fn served_for(original: &[u8], copies: Copies) -> Served {
    let mut looks: Vec<(Option<Style>, &'static [u8])> = vec![(None, own_movie(original))];
    looks.extend(STYLES.into_iter().zip(copies).filter_map(|(style, movie)| Some((Some(style), movie?))));
    LOOKS.map(|look| {
        let &(_, base_movie) = looks.iter().find(|(drawn, _)| *drawn == look)?;
        Some(combined(original, look, base_movie, &looks))
    })
}

/// Keeps the copies served of the movie at `memory` when it is the icon
/// movie, and forgets what the store kept under its tag before.
///
/// # Safety
///
/// `memory` names bytes the title holds readable for this call.
unsafe fn keep(memory: &InMemory) {
    // SAFETY: forwarded from the caller.
    let served = unsafe { copy_of(memory) }
        .and_then(|original| Some(served_for(&original, redrawn(&original)?)));
    let mut kept = kept();
    kept.stored.retain(|stored| stored.tag != memory.tag);
    let Some(served) = served else {
        return;
    };
    if kept.stored.len() >= MOST_STORED {
        kept.stored.remove(0);
    }
    kept.stored.push(Stored {
        tag: memory.tag.to_owned(),
        address: memory.address,
        len: memory.len,
        served,
    });
}

/// The copies served of the movie the store keeps at `memory`.
fn served(memory: &InMemory) -> Option<Served> {
    kept()
        .stored
        .iter()
        .find(|stored| {
            stored.tag == memory.tag && stored.address == memory.address && stored.len == memory.len
        })
        .map(|stored| stored.served)
}

/// Answers a movie that loads the icon movie by name with our copy whose
/// own icon classes show the look wanted now (the title's Xbox pictures,
/// in our copy with every look, when that look was not drawn).
fn serve(title: &Title, out: *mut UiString, name: UiString, memory: &InMemory) {
    let Some(served) = served(memory) else {
        return;
    };
    let style = wanted();
    let times = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
    if times <= MOST_SAID {
        tracing::info!(
            times,
            ?style,
            icon_lookups = ICON_LOOKUPS.load(Ordering::Relaxed),
            probes = PROBES.load(Ordering::Relaxed),
            "prompts: a screen loads the button pictures (no style: the title's own)"
        );
    }
    let Some(movie) = served[look_index(style)].or(served[look_index(None)]) else {
        return;
    };
    // SAFETY: the name in the caller's record, owned by the caller.
    let Some(text) =
        unsafe { UiText::read(name) }.and_then(|name| address_text(movie, name.as_str()))
    else {
        return;
    };
    // SAFETY: the title's own string assignment on the answer string, the
    // way the title's function has just assigned it; the text is copied.
    unsafe { (title.assign_string)(out, text.as_ptr()) };
}

/// FAVELA (10/12/2026, the pause menu's "Sair do jogo"): how many movies
/// asked for are still to be written to the log, and until when (ms of
/// [`watch_clock`]). 0: none, and nothing more is read.
static MOVIES_WATCHED: AtomicU32 = AtomicU32::new(0);
static MOVIES_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn watch_clock() -> u64 {
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    u64::try_from(EPOCH.get_or_init(std::time::Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Writes to the log the next `count` movies the UI runtime asks for in
/// the next `for_ms` (the kind of request, the name and the answer): the
/// movie of the pause menu, asked for when it opens. Only read and logged.
pub fn watch_movies(count: u32, for_ms: u64) {
    MOVIES_UNTIL.store(watch_clock().saturating_add(for_ms), Ordering::Relaxed);
    MOVIES_WATCHED.store(count, Ordering::Relaxed);
}

/// Logs one movie asked for, while [`watch_movies`] asks so.
///
/// # Safety
/// `location` and `out` are the caller's record and its answer string, the
/// title's function having just assigned the answer.
unsafe fn watched(location: *const Location, out: *mut UiString) {
    if watch_clock() > MOVIES_UNTIL.load(Ordering::Relaxed) {
        MOVIES_WATCHED.store(0, Ordering::Relaxed);
        return;
    }
    if MOVIES_WATCHED.fetch_sub(1, Ordering::Relaxed) == 0 {
        MOVIES_WATCHED.store(0, Ordering::Relaxed);
        return;
    }
    // SAFETY: the caller's.
    let (Location { kind, name }, answer) = unsafe { (location.read_unaligned(), out.read_unaligned()) };
    // SAFETY: strings of the caller's, alive for this call.
    let (name, answer) = unsafe { (UiText::read(name), UiText::read(answer)) };
    tracing::info!(
        kind,
        name = name.as_ref().map_or("", UiText::as_str),
        answer = answer.as_ref().map_or("", UiText::as_str),
        "pause exit: a movie asked for after the pause menu opened (to find the pause menu's movie)"
    );
}

/// The controls page's probe ([`super::sonda`]): the request and its answer,
/// and the movie's bytes when the store has just put them in memory. Only
/// read.
///
/// # Safety
/// `location` and `out` are the caller's record and its answer string, the
/// title's function having just assigned the answer.
unsafe fn probed(location: *const Location, out: *mut UiString) {
    // SAFETY: the caller's.
    let (Location { kind, name }, answer) = unsafe { (location.read_unaligned(), out.read_unaligned()) };
    // SAFETY: strings of the caller's, alive for this call.
    let (name, answer) = unsafe { (UiText::read(name), UiText::read(answer)) };
    let answer = answer.as_ref().map_or("", UiText::as_str);
    super::sonda::movie(kind, name.as_ref().map_or("", UiText::as_str), answer, || {
        if Request::try_from(kind) != Ok(Request::HandedOver) {
            return None;
        }
        let memory = InMemory::parse_up_to(answer, super::sonda::LARGEST_KEPT_BYTES)?;
        // SAFETY: the store has just read the movie into the bytes it names.
        Some(unsafe { std::slice::from_raw_parts(memory.address as *const u8, memory.len) }.into())
    });
}

/// The title's movie address function, with the icon movie's address
/// replaced by our copy's.
///
/// The UI runtime calls it from any thread that loads a movie. It takes the
/// [`KEPT`] lock to look up or change an entry, and redraws a movie the
/// store hands over outside it.
extern "system" fn movie_address(this: *mut c_void, out: *mut UiString, location: *const Location) {
    let Some(title) = TITLE.get() else {
        return;
    };
    // SAFETY: the title's own function with the title's own arguments.
    unsafe { (title.build_address)(this, out, location) };
    if out.is_null() || location.is_null() {
        return;
    }
    if super::sonda::on() {
        // SAFETY: as below: the caller's record and its answer string.
        unsafe { probed(location, out) };
    }
    if MOVIES_WATCHED.load(Ordering::Relaxed) > 0 {
        // SAFETY: as below: the caller's record and its answer string.
        unsafe { watched(location, out) };
    }
    // SAFETY: the caller's record and its answer string, which the caller
    // owns for this call.
    let (Location { kind, name }, answer) =
        unsafe { (location.read_unaligned(), out.read_unaligned()) };
    let Ok(request) = Request::try_from(kind) else {
        return;
    };
    // SAFETY: the answer the title has just assigned, owned by the caller.
    let Some(answer) = (unsafe { UiText::read(answer) }) else {
        return;
    };
    let Some(memory) = InMemory::parse(answer.as_str()) else {
        return;
    };
    match request {
        // SAFETY: the store has just read the movie into the bytes it names.
        Request::HandedOver => unsafe { keep(&memory) },
        Request::LoadedByAMovie => serve(title, out, name, &memory),
    }
}

/// Which icon numbers each look ([`look_index`]) is exported under in every
/// icon movie served, as bits; none until one is made.
static EXPORTED: [AtomicU64; LOOKS.len()] = [const { AtomicU64::new(0) }; LOOKS.len()];

fn look_index(style: Option<Style>) -> usize {
    match style {
        None => 0,
        Some(Style::KeyCaps) => 1,
        Some(Style::PlayStation) => 2,
        Some(Style::KeyCapsDriving) => 3,
        Some(Style::KeyCapsFlying) => 4,
    }
}

fn note_exported(exported: &[Exported]) {
    for look in exported {
        EXPORTED[look_index(look.style)].fetch_or(look.numbers, Ordering::Relaxed);
    }
}

/// The live class name of each icon number, made once.
fn live_names() -> &'static [Box<[u8]>] {
    static NAMES: OnceLock<Vec<Box<[u8]>>> = OnceLock::new();
    NAMES.get_or_init(|| {
        (0..u64::BITS)
            .map(|number| icon_class(LIVE_PLATFORM, number).into_boxed_slice())
            .collect()
    })
}

/// The class to look up in place of `name`: an icon class of the title's
/// becomes that icon's live class, which shows every look, when every icon
/// movie served exports it; the live icons' probe becomes the marker of the
/// look picked now.
fn redirected(name: &[u8]) -> Option<&'static [u8]> {
    if name == LOOK_PROBE {
        let look = look_index(wanted());
        note_look_shown(look);
        return Some(LOOK_MARKERS[look]);
    }
    name.strip_prefix(ICON_CLASS)?;
    let number = icon_number(name).filter(|&number| number < u64::BITS)?;
    let exported = EXPORTED.iter().fold(0, |all, look| all | look.load(Ordering::Relaxed));
    if exported & (1 << number) == 0 {
        return None;
    }
    live_names().get(usize::try_from(number).ok()?).map(|name| &**name)
}

/// FAVELA (13/12): the look the live icons on screen were last told to show
/// (an index of [`LOOKS`]; `u8::MAX` before the first), so that the log says
/// each change: the proof that a hint already on screen (the HUD's help)
/// follows the device the player picked up.
static LOOK_SHOWN: AtomicU8 = AtomicU8::new(u8::MAX);

/// The name of look `index` of [`LOOKS`], for the log.
fn look_name(index: usize) -> &'static str {
    match LOOKS.get(index) {
        Some(None) => "Xbox (the title's own)",
        Some(Some(Style::KeyCaps)) => "keyboard key caps",
        Some(Some(Style::PlayStation)) => "PlayStation",
        Some(Some(Style::KeyCapsDriving)) => "keyboard key caps, driving",
        Some(Some(Style::KeyCapsFlying)) => "keyboard key caps, flying",
        _ => "?",
    }
}

/// The live icons were told to show look `index` ([`LOOK_SHOWN`]): said when
/// it is another than the last. One atomic swap a frame for each icon shown.
fn note_look_shown(index: usize) {
    let code = u8::try_from(index).unwrap_or(u8::MAX - 1);
    let before = LOOK_SHOWN.swap(code, Ordering::Relaxed);
    if before != code {
        tracing::info!(
            look = look_name(index),
            before = if before == u8::MAX { "none yet" } else { look_name(usize::from(before)) },
            icon_lookups = ICON_LOOKUPS.load(Ordering::Relaxed),
            "prompts: the icons on screen show another look now (live icons, the device in use)"
        );
    }
}

/// `ApplicationDomain.getDefinition` as it was.
static CLASS_LOOKUP: AtomicUsize = AtomicUsize::new(0);

/// FAVELA (12/12): how many times the title looked up a class of the icon
/// movie's (`input_icons`) through the lookup, and how many times the live
/// icons asked for the look picked ([`LOOK_PROBE`]): said with each load of
/// the icon movie, they tell whether a part of the screen (the HUD's hints)
/// takes its icons through the lookup, which follows the device, or by
/// another way, which keeps the look of the load.
static ICON_LOOKUPS: AtomicU32 = AtomicU32::new(0);
static PROBES: AtomicU64 = AtomicU64::new(0);
/// When the title first looked up an icon class: its first screen with a
/// button to press, the start screen ([`first_icon_at`]).
static FIRST_ICON: OnceLock<std::time::Instant> = OnceLock::new();

/// Whether the title's lookup of its icon classes comes through here
/// ([`class_lookup`]): without it (another build, `LARP_PROMPTS=xbox`)
/// [`first_icon_at`] never says anything.
pub fn lookups_seen() -> bool {
    CLASS_LOOKUP.load(Ordering::Acquire) != 0
}

/// When the title first put a button's picture on a screen: its start
/// screen ("press to begin") has come up. `None`: not yet, or never seen
/// here ([`lookups_seen`]).
pub fn first_icon_at() -> Option<std::time::Instant> {
    FIRST_ICON.get().copied()
}

/// The first lookups of an icon class are said one by one.
const MOST_LOOKUPS_SAID: u32 = 24;

/// Counts and says one lookup of `name` ([`ICON_LOOKUPS`], [`PROBES`]);
/// `live`: it was answered with a live icon class.
fn note_lookup(name: &[u8], live: bool) {
    if name == LOOK_PROBE {
        if PROBES.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!("prompts: the live icons ask for the look picked (their frame handler runs)");
        }
        return;
    }
    if !name.windows(b"input_icons".len()).any(|part| part == b"input_icons") {
        return;
    }
    let times = ICON_LOOKUPS.fetch_add(1, Ordering::Relaxed) + 1;
    if times == 1 {
        let _ = FIRST_ICON.set(std::time::Instant::now());
    }
    if times <= MOST_LOOKUPS_SAID {
        tracing::info!(
            times,
            name = %String::from_utf8_lossy(name),
            live,
            "prompts: the title looks up an icon class (live: the class shows the device in use)"
        );
    }
}

type ClassLookup = unsafe extern "system" fn(usize, usize, *mut u32, *const u8, u32);

/// A UI runtime value, as the lookup answers: its kind in the low 5 bits of
/// the first word, an object's pointer at +0x10.
const VALUE_KIND_MASK: u32 = 0x1F;
const VALUE_OBJECT: u32 = 0xC;
const VALUE_OBJECT_OFFSET_WORDS: usize = 4;

/// Whether the lookup's answer at `out` is a class it found: an object
/// with a pointer. Anything else (a null object, another kind of value)
/// counts as not found.
///
/// # Safety
/// `out` is null or points at a value of at least
/// `VALUE_OBJECT_OFFSET_WORDS + 2` words.
unsafe fn holds_object(out: *const u32) -> bool {
    !out.is_null()
        // SAFETY: a value of the caller's, readable as above.
        && unsafe {
            *out & VALUE_KIND_MASK == VALUE_OBJECT
                && out.add(VALUE_OBJECT_OFFSET_WORDS).cast::<usize>().read_unaligned() != 0
        }
}

/// In place of the UI runtime's `ApplicationDomain.getDefinition(name)`:
/// an icon class of the title's is looked up as the look picked now
/// ([`redirected`]); the title's own name when that lookup does not answer
/// with a class ([`holds_object`]), as for a movie we did not serve.
unsafe extern "system" fn class_lookup(vm: usize, domain: usize, out: *mut u32, name: *const u8, len: u32) {
    // SAFETY: the function as it was, same signature.
    let original: ClassLookup = unsafe { std::mem::transmute(CLASS_LOOKUP.load(Ordering::Acquire)) };
    let asked = (!out.is_null() && !name.is_null() && len > 0 && len <= 256)
        // SAFETY: the caller's string data, `len` bytes long, alive for the call.
        .then(|| unsafe { std::slice::from_raw_parts(name, len as usize) });
    if let Some(name) = asked.filter(|&name| name != LOOK_PROBE) {
        super::sonda::class(name);
    }
    if let Some(alternate) = asked.and_then(redirected) {
        // SAFETY: the title's arguments, with a name of ours that lives as
        // long as the process.
        unsafe { original(vm, domain, out, alternate.as_ptr(), alternate.len() as u32) };
        // SAFETY: `out` is not null, and the lookup has just written its
        // answer value there.
        if unsafe { holds_object(out) } {
            if let Some(name) = asked {
                note_lookup(name, alternate.starts_with(LIVE_PLATFORM));
            }
            return;
        }
    }
    if let Some(name) = asked {
        note_lookup(name, false);
    }
    // SAFETY: the title's own call.
    unsafe { original(vm, domain, out, name, len) }
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, c_char, c_void};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU8, Ordering};

    use super::super::playstation::tests::title_like;
    use super::super::{ICON_CLASS, LIVE_PLATFORM, LOOK_MARKERS, LOOK_PROBE, Style, icon_class};
    use super::{
        CLASS_LOOKUP, EXPORTED, FIRST_ICON, InMemory, LARGEST_MOVIE_BYTES, Location, Request,
        TEXT_BUFFER_BYTES, TITLE, Title, UiString, UiText, VALUE_OBJECT, VALUE_OBJECT_OFFSET_WORDS,
        WANTED, address_text, class_lookup, first_icon_at, holds_object, lookups_seen, movie_address, note_lookup, redirected,
    };

    /// A UI runtime string block: twelve bytes of header, then the text and
    /// its NUL, in words so that it is aligned like the title's.
    fn block(text: &[u8]) -> Vec<u64> {
        let mut bytes = vec![0u8; 12];
        bytes.extend(text);
        bytes.push(0);
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        let (words, _) = bytes.as_chunks::<8>();
        words.iter().map(|word| u64::from_le_bytes(*word)).collect()
    }

    fn string(block: &[u64]) -> UiString {
        UiString(block.as_ptr().addr())
    }

    #[test]
    fn an_address_in_memory_gives_its_address_length_and_tag() {
        assert_eq!(
            InMemory::parse("memory:$00000000DEADBEEF,300,0:tag-one"),
            Some(InMemory {
                address: 0xDEAD_BEEF,
                len: 300,
                tag: "tag-one",
            })
        );
    }

    #[test]
    fn other_addresses_are_not_in_memory() {
        for text in [
            "disk:/our/movie",
            "memory:$0000000000000000,10,0:tag",
            "memory:$00000000DEADBEEF,0,0:tag",
            "memory:$00000000DEADBEEF,7,0:tag",
            "memory:$00000000DEADBEEF,ten,0:tag",
            "memory:$00000000DEADBEEF,10,0",
            "memory:$XYZ,10,0:tag",
        ] {
            assert_eq!(InMemory::parse(text), None, "{text}");
        }
        let too_large = format!("memory:$00000000DEADBEEF,{},0:tag", LARGEST_MOVIE_BYTES + 1);
        assert_eq!(InMemory::parse(&too_large), None);
        assert!(InMemory::parse("memory:$00000000DEADBEEF,8,0:tag").is_some());
    }

    #[test]
    fn our_address_text_parses_back_to_our_movie() {
        let movie = [1u8; 9];

        let text = address_text(&movie, "our.movie").unwrap();

        assert_eq!(
            InMemory::parse(text.to_str().unwrap()),
            Some(InMemory {
                address: movie.as_ptr().addr(),
                len: 9,
                tag: "darner:our.movie",
            })
        );
    }

    #[test]
    fn a_string_gives_its_text_whatever_its_flag_bits() {
        let block = block(b"memory:$1,2,0:tag");

        // SAFETY: the block is ours and ends in a NUL.
        let read = unsafe { UiText::read(UiString(block.as_ptr().addr() | 2)) };

        assert_eq!(read.as_ref().map(UiText::as_str), Some("memory:$1,2,0:tag"));
    }

    #[test]
    fn a_null_an_empty_an_overlong_or_a_wrapping_string_gives_nothing() {
        let empty = block(b"");
        let longest = block(&[b'a'; TEXT_BUFFER_BYTES - 1]);
        let overlong = block(&[b'a'; TEXT_BUFFER_BYTES]);

        // SAFETY: a null string and one whose text would start past the end
        // of the address space are not read; the blocks are ours, end in a
        // NUL and are read no further than it.
        let read = unsafe {
            [
                UiText::read(UiString(1)).is_some(),
                UiText::read(UiString(usize::MAX)).is_some(),
                UiText::read(string(&empty)).is_some(),
                UiText::read(string(&longest)).is_some(),
                UiText::read(string(&overlong)).is_some(),
            ]
        };

        assert_eq!(read, [false, false, false, true, false]);
    }

    #[test]
    fn only_two_kinds_of_request_are_acted_on() {
        assert_eq!(Request::try_from(0), Ok(Request::HandedOver));
        assert_eq!(Request::try_from(3), Ok(Request::LoadedByAMovie));
        for kind in [1, 2, 4, u32::MAX] {
            assert_eq!(Request::try_from(kind), Err(kind));
        }
    }

    /// A stand-in for the title's function: the answer is the string its
    /// first argument names.
    unsafe extern "system" fn build_address(
        this: *mut c_void,
        out: *mut UiString,
        _: *const Location,
    ) {
        // SAFETY: the test passes a live answer slot.
        unsafe { out.write(UiString(this.addr())) };
    }

    static ASSIGNED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// A stand-in for the title's string assignment: it records the text.
    unsafe extern "system" fn assign_string(_: *mut UiString, text: *const c_char) {
        // SAFETY: the hook passes NUL-terminated text.
        let text = unsafe { CStr::from_ptr(text) }.to_str().unwrap().to_owned();
        ASSIGNED.lock().unwrap().push(text);
    }

    /// Asks the hook as the UI runtime would: `kind` of request, the name
    /// `name` names, and the store's answer `answer` names. Returns the
    /// texts the hook assigned.
    fn ask(kind: u32, name: &[u64], answer: &[u64]) -> Vec<String> {
        let location = Location {
            kind,
            name: string(name),
        };
        let mut out = UiString(0);
        movie_address(
            answer.as_ptr().cast_mut().cast(),
            &raw mut out,
            &raw const location,
        );
        assert_eq!(out.0, answer.as_ptr().addr());
        std::mem::take(&mut *ASSIGNED.lock().unwrap())
    }

    fn in_memory(movie: &[u8], tag: &str) -> Vec<u64> {
        block(
            format!(
                "memory:${:016X},{},0:{tag}",
                movie.as_ptr().addr(),
                movie.len()
            )
            .as_bytes(),
        )
    }

    /// What the test's [`wanted`] gives: 0 the title's own, 1 key caps, 2
    /// PlayStation symbols.
    static WANTED_NOW: AtomicU8 = AtomicU8::new(1);

    fn wanted() -> Option<Style> {
        match WANTED_NOW.load(Ordering::Relaxed) {
            1 => Some(Style::KeyCaps),
            2 => Some(Style::PlayStation),
            _ => None,
        }
    }

    fn want(style: Option<Style>) {
        let code = match style {
            None => 0,
            Some(Style::KeyCaps) => 1,
            Some(Style::PlayStation) => 2,
            Some(Style::KeyCapsDriving | Style::KeyCapsFlying) => 1,
        };
        WANTED_NOW.store(code, Ordering::Relaxed);
    }

    #[test]
    fn a_movie_loaded_by_name_is_answered_with_the_redrawn_copy_of_what_the_store_holds() {
        assert!(
            TITLE
                .set(Title {
                    build_address,
                    assign_string,
                })
                .is_ok()
        );
        assert!(WANTED.set(wanted).is_ok());
        let name = block(b"our.movie");
        // Drawn like the title's, so that both styles can redraw it.
        let icons = title_like();
        let again = icons.clone();
        let other = [&b"GFX\x0b"[..], &13u32.to_le_bytes(), &[0; 5]].concat();
        let (one, two) = (in_memory(&icons, "tag-one"), in_memory(&again, "tag-two"));

        // Nothing is kept yet: the title's answer stands.
        assert_eq!(ask(3, &name, &one), [""; 0]);

        assert_eq!(ask(0, &name, &one), [""; 0]);
        let served = ask(3, &name, &one);
        assert_eq!(served.len(), 1);
        let ours = InMemory::parse(&served[0]).unwrap();
        assert_eq!(ours.tag, "darner:our.movie");
        assert_ne!(ours.address, icons.as_ptr().addr());
        // Only a movie loaded by a movie is answered with the copy.
        assert_eq!(ask(2, &name, &one), [""; 0]);

        // The same movie under another tag shares the copy.
        assert_eq!(ask(0, &name, &two), [""; 0]);
        assert_eq!(ask(3, &name, &two), served);

        // The tag at another address is not the movie the copy was made of.
        let moved = in_memory(&again, "tag-one");
        assert_eq!(ask(3, &name, &moved), [""; 0]);

        // Another movie handed over under the tag ends the copy's use there.
        let replaced = in_memory(&other, "tag-one");
        assert_eq!(ask(0, &name, &replaced), [""; 0]);
        assert_eq!(ask(3, &name, &one), [""; 0]);
        assert_eq!(ask(3, &name, &two), served);

        // The style is picked again on every load: the last device used
        // changes what the next load shows.
        want(Some(Style::PlayStation));
        let symbols = ask(3, &name, &two);
        assert_eq!(symbols.len(), 1);
        assert_ne!(symbols, served);
        assert_eq!(InMemory::parse(&symbols[0]).unwrap().tag, "darner:our.movie");
        // The title's own Xbox pictures are served as our copy too, so that
        // it carries every look's alternate classes.
        want(None);
        let xbox = ask(3, &name, &two);
        assert_eq!(xbox.len(), 1);
        assert_ne!(xbox, served);
        assert_ne!(xbox, symbols);
        want(Some(Style::KeyCaps));
        assert_eq!(ask(3, &name, &two), served);
        want(Some(Style::PlayStation));
        assert_eq!(ask(3, &name, &two), symbols, "each style is drawn once");

        // Every served copy exports each look's icons, and an icon's class
        // is looked up as its live class, which shows the look picked now:
        // the probe the live icons ask each frame names that look's marker.
        let exported = EXPORTED.each_ref().map(|look| look.load(Ordering::Relaxed));
        assert!(exported.iter().all(|&numbers| numbers != 0), "{exported:x?}");
        let number = exported[1].trailing_zeros();
        let class = [ICON_CLASS, number.to_string().as_bytes()].concat();
        let live = icon_class(LIVE_PLATFORM, number);
        assert_eq!(redirected(&class).map(<[u8]>::to_vec), Some(live));
        want(Some(Style::PlayStation));
        assert_eq!(redirected(LOOK_PROBE), Some(LOOK_MARKERS[2]));
        want(Some(Style::KeyCaps));
        assert_eq!(redirected(LOOK_PROBE), Some(LOOK_MARKERS[1]));
        want(None);
        assert_eq!(redirected(LOOK_PROBE), Some(LOOK_MARKERS[0]));
        // Other classes, and icons no copy exports, are looked up as asked.
        assert_eq!(redirected(b"platform_xbsx.input_icons.Main"), None);
        assert_eq!(redirected(b"rockstar.input_icons.InputIconV2"), None);
        let all = exported.iter().fold(0, |all, &look| all | look);
        let missing = (0..u64::BITS).find(|&n| all & (1 << n) == 0).unwrap();
        assert_eq!(redirected(&[ICON_CLASS, missing.to_string().as_bytes()].concat()), None);
    }

    /// What the stand-in lookup answers for a name of ours.
    static ALTERNATE_ANSWER: AtomicU8 = AtomicU8::new(0);
    /// The names the stand-in lookup was asked, in order.
    static ASKED: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
    /// The object the stand-in answers for the title's own name.
    const TITLES_CLASS: usize = 0x7171;
    /// The object it answers for a name of ours that is found.
    const OUR_CLASS: usize = 0x0042;

    /// A value as the lookup writes it: its kind in the first word, an
    /// object's pointer at `VALUE_OBJECT_OFFSET_WORDS`.
    fn value(kind: u32, object: usize) -> [u32; 8] {
        let mut words = [0u32; 8];
        words[0] = kind;
        let pointer = object.to_le_bytes();
        for (word, bytes) in words[VALUE_OBJECT_OFFSET_WORDS..].iter_mut().zip(pointer.chunks(4)) {
            *word = u32::from_le_bytes(bytes.try_into().unwrap());
        }
        words
    }

    /// Stands in for the title's lookup: the title's own names are found;
    /// a name of ours gets [`ALTERNATE_ANSWER`] (0 found, 1 a null object,
    /// 2 a value of another kind).
    unsafe extern "system" fn stand_in(_vm: usize, _domain: usize, out: *mut u32, name: *const u8, len: u32) {
        // SAFETY: the name the hook passes, `len` bytes long.
        let name = unsafe { std::slice::from_raw_parts(name, len as usize) }.to_vec();
        let ours = LOOK_MARKERS.contains(&&*name);
        ASKED.lock().unwrap().push(name);
        let answer = match (ours, ALTERNATE_ANSWER.load(Ordering::Relaxed)) {
            (false, _) => value(VALUE_OBJECT, TITLES_CLASS),
            (true, 0) => value(VALUE_OBJECT, OUR_CLASS),
            (true, 1) => value(VALUE_OBJECT, 0),
            (true, _) => value(0, 0),
        };
        // SAFETY: the test's answer buffer, as long as `answer`.
        unsafe { std::ptr::copy_nonoverlapping(answer.as_ptr(), out, answer.len()) };
    }

    #[test]
    fn a_lookup_of_ours_that_finds_no_class_falls_back_to_the_titles_name() {
        CLASS_LOOKUP.store(stand_in as *const () as usize, Ordering::Release);
        // The live icons' probe is always looked up as a name of ours.
        let asked = LOOK_PROBE;
        let object = |out: &[u32; 8]| {
            let mut pointer = [0u8; 8];
            for (bytes, word) in pointer.chunks_mut(4).zip(&out[VALUE_OBJECT_OFFSET_WORDS..]) {
                bytes.copy_from_slice(&word.to_le_bytes());
            }
            usize::from_le_bytes(pointer)
        };
        for (answer, expected, calls) in [(0, OUR_CLASS, 1), (1, TITLES_CLASS, 2), (2, TITLES_CLASS, 2)] {
            ALTERNATE_ANSWER.store(answer, Ordering::Relaxed);
            ASKED.lock().unwrap().clear();
            let mut out = [0u32; 8];
            // SAFETY: a value buffer of eight words and a name of `asked.len()` bytes.
            unsafe { class_lookup(0, 0, out.as_mut_ptr(), asked.as_ptr(), asked.len() as u32) };
            let names = ASKED.lock().unwrap().clone();
            assert_eq!(names.len(), calls, "answer {answer}: {names:?}");
            assert!(LOOK_MARKERS.contains(&&*names[0]), "ours is asked first");
            if calls == 2 {
                assert_eq!(names[1], asked, "then the title's own name");
            }
            assert_eq!(object(&out), expected, "answer {answer}");
        }
    }

    /// The start screen's sign: the first lookup of one of the icon movie's classes, and it alone.
    #[test]
    fn the_first_icon_looked_up_is_kept_and_nothing_else_counts() {
        CLASS_LOOKUP.store(stand_in as *const () as usize, Ordering::Release);
        assert!(lookups_seen());
        if FIRST_ICON.get().is_none() {
            note_lookup(LOOK_PROBE, true);
            note_lookup(b"flash.display.MovieClip", false);
            assert_eq!(first_icon_at(), None, "the live icons' probe and other classes are no icon on a screen");
        }
        note_lookup(b"platform_xbsx.input_icons.Main_Button_33", true);
        let first = first_icon_at().expect("an icon class was looked up");
        note_lookup(b"platform_xbsx.input_icons.Main_Button_30", true);
        assert_eq!(first_icon_at(), Some(first), "the first one stays");
    }

    #[test]
    fn only_an_object_with_a_pointer_counts_as_a_found_class() {
        // SAFETY: null, or values of eight words.
        unsafe {
            assert!(!holds_object(std::ptr::null()));
            assert!(holds_object(value(VALUE_OBJECT, OUR_CLASS).as_ptr()));
            assert!(!holds_object(value(VALUE_OBJECT, 0).as_ptr()));
            assert!(!holds_object(value(0, OUR_CLASS).as_ptr()));
            assert!(!holds_object(value(VALUE_OBJECT | 0x20, 0).as_ptr()));
        }
    }
}

#[cfg(test)]
mod look_tests {
    use std::sync::atomic::Ordering;

    use super::super::{LOOKS, Style};
    use super::{LOOK_SHOWN, look_index, look_name, note_look_shown};

    #[test]
    fn each_look_has_a_name_and_the_change_is_kept() {
        assert_eq!(LOOKS.len(), 5);
        assert!(look_name(look_index(None)).starts_with("Xbox"));
        assert_eq!(look_name(look_index(Some(Style::KeyCaps))), "keyboard key caps");
        assert_eq!(look_name(look_index(Some(Style::PlayStation))), "PlayStation");
        assert_eq!(look_name(99), "?");
        let playstation = look_index(Some(Style::PlayStation));
        note_look_shown(playstation);
        assert_eq!(usize::from(LOOK_SHOWN.load(Ordering::Relaxed)), playstation);
        let keys = look_index(Some(Style::KeyCaps));
        note_look_shown(keys);
        assert_eq!(usize::from(LOOK_SHOWN.load(Ordering::Relaxed)), keys);
    }
}
