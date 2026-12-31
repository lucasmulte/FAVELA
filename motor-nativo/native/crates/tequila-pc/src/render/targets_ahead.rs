//! The engine's own textures, made before it asks for them (the log's "made ahead").
//!
//! With the first picture of the world the engine wants some six hundred textures to draw and compute into, all within one frame, and more in the few
//! after it. The driver takes milliseconds for a large one, and many threads that ask at once stand in each other's way: the game stood still for half
//! a second, and then for a tenth, three times over. Which ones it wants is nearly the same from run to run. So their descriptions are written down when
//! the world is there, and while the game loads the next time a thread of ours makes them. Whoever wants a texture takes one of its description. What
//! nobody wanted goes when the world has been there for a while, or sooner where the card gets full.
//!
//! `LARP_PC_TARGETS_AHEAD=0`: each is made when it is needed. From Mandy (OreoFR, `render/targets_ahead.rs`, `28edffc7`), after Hustler AMD, both
//! GPL-3.0-or-later. Ours: with a texture goes the clear it was made for, so that the card clears it as fast as one made in its time, and on a card that
//! is short of memory nothing is made ahead.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::textures::{Shape, Tex, Textures};

/// What tells one texture from another: its description, and the clear it is made for, four words as the API has them.
pub(super) type Kind = (Shape, Option<[u32; 4]>);

const NAME: &str = "targets.bin";
const TAG: &[u8; 8] = b"FVPCTGT1";
const WORDS: usize = 14;
/// More than any run wants.
const MOST: usize = 4096;
/// Bytes that are made ahead at the most, and what Windows must let us have beyond them.
const BYTES: u64 = 4 << 30;
const LEFT: u64 = 2 << 30;
/// With less than this left on the card nothing that nobody wanted stays.
const SHORT: u64 = 512 << 20;
/// The game has shown something by then.
const FIRST: Duration = Duration::from_secs(5);
/// What was made so long before the world was seen, and until so long after it, is wanted at its entry.
const BEFORE: Duration = Duration::from_secs(3);
const AFTER: Duration = Duration::from_secs(10);
const TURN: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(crate) struct Ahead {
    there: Mutex<HashMap<Kind, Vec<Tex>>>,
    /// Whether there may be some, and whether what the engine wants is still written down.
    some: AtomicBool,
    notes: AtomicBool,
    wanted: Mutex<Vec<(Instant, Kind)>>,
    taken: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Ahead {
    /// The engine wants a texture: one of that description, if there is one.
    pub(super) fn take(&self, kind: &Kind) -> Option<Tex> {
        if self.notes.load(Relaxed) {
            let mut wanted = lock(&self.wanted);
            // (Most of those before the world are of no interest: only the last count.)
            if wanted.len() >= 4 * MOST {
                wanted.drain(..2 * MOST);
            }
            wanted.push((Instant::now(), *kind));
        }
        if !self.some.load(Relaxed) {
            return None;
        }
        // (Nobody has done anything with it: whoever takes it writes down that it is used now.)
        let t = lock(&self.there).get_mut(kind)?.pop()?;
        self.taken.fetch_add(1, Relaxed);
        Some(t)
    }

    fn put(&self, kind: Kind, t: Tex) {
        lock(&self.there).entry(kind).or_default().push(t);
        self.some.store(true, Relaxed);
    }

    /// All that nobody wanted.
    fn rest(&self) -> Vec<Tex> {
        self.some.store(false, Relaxed);
        std::mem::take(&mut *lock(&self.there)).into_values().flatten().collect()
    }
}

/// The descriptions of a file. Anything that is no such file is none.
fn read(bytes: &[u8]) -> Vec<Kind> {
    let Some(rest) = bytes.strip_prefix(TAG) else { return Vec::new() };
    let (each, over) = rest.as_chunks::<{ 4 * WORDS }>();
    if !over.is_empty() || each.len() > MOST {
        return Vec::new();
    }
    let shape = |e: &[u8; 4 * WORDS]| {
        let w = |n: usize| u32::from_le_bytes(*e[4 * n..].first_chunk().expect("four bytes"));
        let shape = Shape { dimension: w(0), width: u64::from(w(1)) | u64::from(w(2)) << 32, height: w(3), depth: w(4), mips: w(5), format: w(6), samples: w(7), flags: w(8) };
        (shape, (w(9) != 0).then(|| [w(10), w(11), w(12), w(13)]))
    };
    each.iter().map(shape).collect()
}

fn written(kinds: &[Kind]) -> Vec<u8> {
    let mut all = TAG.to_vec();
    for (s, clear) in kinds.iter().take(MOST) {
        let [a, b, c, d] = clear.unwrap_or_default();
        let words: [u32; WORDS] = [s.dimension, s.width as u32, (s.width >> 32) as u32, s.height, s.depth, s.mips, s.format, s.samples, s.flags, clear.is_some().into(), a, b, c, d];
        all.extend(words.iter().flat_map(|w| w.to_le_bytes()));
    }
    all
}

fn keep(path: &Path, kinds: &[Kind]) -> std::io::Result<()> {
    let new = path.with_extension("new");
    std::fs::write(&new, written(kinds))?;
    std::fs::rename(new, path)
}

/// Whether Windows lets us have so much more of the card's memory.
fn room(budget: &dyn Fn() -> Option<(u64, u64)>, more: u64) -> bool {
    budget().is_none_or(|(budget, used)| used + more <= budget)
}

/// Makes those of the last run, waits for the world, writes down what it wanted, and lets go what is left over. (A thread of its own.) `budget`: what
/// Windows lets us have of the card's memory, and what we have.
pub(super) fn work(textures: &Textures, folder: &Path, budget: &dyn Fn() -> Option<(u64, u64)>) {
    if !super::dlss_inputs::says("LARP_PC_TARGETS_AHEAD") {
        return;
    }
    let path: PathBuf = folder.join(NAME);
    let ahead = &textures.ahead;
    ahead.notes.store(true, Relaxed);
    std::thread::sleep(FIRST);
    // (A card that is short of memory has none for what may never be wanted.)
    if super::limit::pressure() == super::limit::Pressure::Normal {
        make(textures, &std::fs::read(&path).map(|b| read(&b)).unwrap_or_default(), budget, &super::frames::world_drawn);
    }
    let mut rest = 0;
    // (A player may stay in the menus for long, and the world's own files come before it is drawn.)
    while !super::frames::world_drawn() {
        std::thread::sleep(TURN);
        rest += go_if_short(textures, budget);
    }
    let there = Instant::now();
    while there.elapsed() < AFTER {
        std::thread::sleep(TURN);
        rest += go_if_short(textures, budget);
    }
    ahead.notes.store(false, Relaxed);
    let wanted: Vec<Kind> = std::mem::take(&mut *lock(&ahead.wanted)).into_iter().filter(|w| w.0 + BEFORE >= there).map(|w| w.1).collect();
    let taken = ahead.taken.load(Relaxed);
    let late = ahead.rest();
    textures.unwanted(&late);
    tracing::info!("PC renderer: at the entry to the world the engine wanted {} textures of its own; {taken} were there, {} nobody wanted", wanted.len(), rest + late.len());
    if !wanted.is_empty()
        && let Err(why) = keep(&path, &wanted)
    {
        tracing::warn!(%why, "PC renderer: the textures of the world's entry are not written down");
    }
}

/// Lets go all that is left where the card gets full. How many that were.
fn go_if_short(textures: &Textures, budget: &dyn Fn() -> Option<(u64, u64)>) -> usize {
    if !textures.ahead.some.load(Relaxed) || room(budget, SHORT) {
        return 0;
    }
    let rest = textures.ahead.rest();
    textures.unwanted(&rest);
    rest.len()
}

/// `there`: whether the world is.
fn make(textures: &Textures, kinds: &[Kind], budget: &dyn Fn() -> Option<(u64, u64)>, there: &dyn Fn() -> bool) {
    let began = Instant::now();
    let (mut count, mut bytes) = (0, 0);
    for &kind in kinds {
        // (It is there already: the game was faster.)
        if there() || bytes >= BYTES || !room(budget, LEFT) {
            break;
        }
        // (One the card does not take is told of when the engine wants it.)
        let Ok(t) = textures.make_of(kind) else { continue };
        bytes += t.bytes();
        count += 1;
        textures.ahead.put(kind, t);
    }
    if !kinds.is_empty() {
        let ms = began.elapsed().as_secs_f64() * 1e3;
        tracing::info!("PC renderer: {count} of {} textures for the entry to the world are made ahead, {} MiB in {ms:.0} ms", kinds.len(), bytes >> 20);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::testgpu::Gpu;

    fn kind(side: u32, clear: Option<[u32; 4]>) -> Kind {
        (Shape { dimension: 3, width: side.into(), height: side, depth: 1, mips: 1, format: 10, samples: 1, flags: 1 }, clear)
    }

    #[test]
    fn descriptions_are_read_as_they_were_written() {
        let (shape, _) = kind(9, None);
        let all = [kind(64, None), kind(64, Some([0; 4])), (Shape { width: 1 << 33, depth: 6, mips: 7, flags: 5, ..shape }, Some([1, 2, 3, 4]))];
        assert_eq!(read(&written(&all)), all);
        assert_eq!(read(&written(&[])), []);
        let mut short = written(&all);
        short.pop();
        assert!(read(&short).is_empty() && read(b"").is_empty() && read(b"FVPCTGT2").is_empty());
    }

    #[test]
    fn a_texture_made_ahead_is_taken_once_and_only_for_its_clear() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::new(&gpu.device).expect("textures");
        let white = Some([1f32.to_bits(); 4]);
        make(&all, &[kind(64, None), kind(64, None), kind(64, white), kind(128, None)], &|| None, &|| false);
        assert!(all.ahead.take(&kind(32, None)).is_none());
        let (a, b) = (all.ahead.take(&kind(64, None)).expect("one"), all.ahead.take(&kind(64, None)).expect("two"));
        assert!(a.id != b.id && a.fits(&kind(64, None).0) && all.ahead.take(&kind(64, None)).is_none());
        assert!(all.ahead.take(&kind(64, white)).is_some() && all.ahead.take(&kind(64, Some([0; 4]))).is_none());
        let rest = all.ahead.rest();
        assert!(rest.len() == 1 && rest[0].fits(&kind(128, None).0) && all.ahead.take(&kind(128, None)).is_none());
        all.unwanted(&rest);
        // They stay as long as there is room, and go where the card gets full.
        make(&all, &[kind(64, None), kind(128, None)], &|| None, &|| false);
        assert_eq!([Some((SHORT, 0)), None, Some((SHORT, 1)), Some((SHORT, 1))].map(|b| go_if_short(&all, &|| b)), [0, 0, 2, 0]);
        assert!(all.ahead.take(&kind(64, None)).is_none());
        // Where Windows has no room for us nothing is made ahead.
        make(&all, &[kind(64, None)], &|| Some((LEFT, 1)), &|| false);
        // Nor once the world is there.
        make(&all, &[kind(64, None)], &|| None, &|| true);
        assert!(all.ahead.take(&kind(64, None)).is_none());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
