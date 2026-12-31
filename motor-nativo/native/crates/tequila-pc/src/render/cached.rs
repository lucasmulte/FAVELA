//! Memory the engine writes for the card and reads itself: the processor's own, with a copy on the card.
//!
//! On the console three of the frame heaps and a few pools (what is placed in the world, draws, transforms) are memory the processor keeps
//! in its caches, and the card does not look into those. So the engine says of every stretch when it is done with it, and has the caches
//! written back: of the frame heaps once a frame, in a job whose end the card waits for, and piece by piece of what is added later. (One
//! function does it, called from 33 places.)
//!
//! On a PC such memory is ordinary memory, which the card reads over the bus, and it reads much of it in small pieces: 1.5 ms of a frame at
//! 2560x1440. In the card's memory it cannot be: the processor reads that 65 times slower, and the game went at 12 frames a second. So there
//! are both, and a stretch goes to the card when the engine says that it is done. The rule is the engine's own; nothing is watched, compared
//! or guessed.
//!
//! The engine forgets one thing, which nobody sees on the console because the caches are small there and what is in them reaches the memory
//! soon enough: the record of a draw that no batch takes ([`super::hooks`], `draw_described`). We say that for it.
//! `LARP_PC_RENDER_CACHED_CHECK=1` looks for more of that kind, in the frame heaps at each of their turns and in all of it now and then.
//!
//! Exactly the bytes that were named are copied, though the console writes back whole lines of a cache: two threads that are done with
//! neighbours in one line would else put the other's old bytes over its new ones.
//!
//! What the job copies is large, and threads go on with the lasting data in it. A cache has the newest bytes whoever writes them back; of two
//! copies the last one stays, and that may have begun first. So the job looks after each [`BLOCK`] whether somebody was done with a piece of
//! it meanwhile, and copies that block again.
//!
//! The lasting data is copied whole in every frame. With `LARP_PC_CACHED_DIFF=1` the job looks at what the card was last sent and sends only the
//! lines that are others ([`Known`]). Off unless asked for: with 16 MiB all the same the look took 1.4 to 1.6 ms and the plain copy 1.7 to 1.9
//! (slow cores of a laptop, noisy), so whether a frame gains is for the game to say. The log's line of the frames' data has what was left out.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::Release, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

/// A line of a cache, and what the card's memory is best written in.
const LINE: usize = 64;
/// What the check looks at in one piece.
const PAGE: usize = 4096;
/// A large stretch is copied in blocks of this many bytes, each until nobody was at work in it.
const BLOCK: usize = 64 << 10;
/// From this many bytes on the time of a copy is taken.
const LARGE: usize = 64 << 10;
/// One stretch in [`Cached::sent`]; the bytes lie below.
const ONE: u64 = 1 << 40;

// Pass 12, Nerr / beef-71 (d0e52bc, GPL-3.0-or-later). Separate hot counters from read-only mappings.
const SHARDS: usize = 16;
static NEXT: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static SLOT: usize = NEXT.fetch_add(1, Relaxed) % SHARDS;
}

#[repr(align(64))]
#[derive(Default)]
struct Sent(AtomicU64);

#[repr(align(64))]
#[derive(Default)]
struct Counters {
    large: AtomicU64,
    ns: AtomicU64,
    again: AtomicU64,
}

/// Lines of a block, a bit for each.
type Lines = [u64; BLOCK / LINE / 64];
/// After so many rounds a block is judged, and one that is mostly new rests for so many (it is sent whole then, and nothing is compared).
const JUDGED: u32 = 8;
const REST: u32 = 120;

/// What the card has, as the job sent it. (FAVELA, GPL-3.0-or-later.)
///
/// A line whose bit in [`Of::open`] is not set holds on the card what `sent` has. Only the job writes `sent`, under the block's lock, and it
/// sends the very bytes it put there. Whoever sends a piece of his own sets the bits of its lines after he counted in [`Cached::pieces`] and before
/// he copies, and counts in [`Of::done`] when he is through. The job closes a line only if nobody was between the two when it began and
/// nobody began until it had closed it. So it never takes a line for sent while somebody else may still write to it.
/// Where the card itself may write, nothing is known, for good.
struct Known {
    /// As long as the memory, on a line; nought at first (Windows gives its pages when they are first used).
    sent: usize,
    layout: std::alloc::Layout,
    of: Box<[Of]>,
    looked: AtomicU64,
    left: AtomicU64,
    rested: AtomicU64,
}

struct Of {
    open: [AtomicU64; BLOCK / LINE / 64],
    done: AtomicU32,
    /// The card may write here.
    card: AtomicBool,
    habit: Mutex<Habit>,
}

#[derive(Default)]
struct Habit {
    rounds: u32,
    looked: u64,
    left: u64,
    rest: u32,
}

impl Known {
    fn new(own: usize, len: usize) -> Option<Known> {
        if own % LINE != 0 || len == 0 || !std::is_x86_feature_detected!("avx2") {
            return None;
        }
        let layout = std::alloc::Layout::from_size_align(len.next_multiple_of(LINE), LINE).ok()?;
        // SAFETY: a layout that is not empty.
        let sent = unsafe { std::alloc::alloc_zeroed(layout) } as usize;
        let of = || Of { open: std::array::from_fn(|_| AtomicU64::new(!0)), done: AtomicU32::new(0), card: AtomicBool::new(false), habit: Mutex::default() };
        (sent != 0).then(|| Known {
            sent, layout, of: (0..len.div_ceil(BLOCK)).map(|_| of()).collect(),
            looked: AtomicU64::new(0), left: AtomicU64::new(0), rested: AtomicU64::new(0),
        })
    }

    /// Somebody is about to send these bytes himself.
    fn opens(&self, off: usize, n: usize) {
        for i in off / BLOCK..=(off + n - 1) / BLOCK {
            let at = i * BLOCK;
            let lines = lines(off.max(at) - at, (off + n).min(at + BLOCK) - at);
            self.of[i].open.iter().zip(lines).filter(|(_, l)| *l != 0).for_each(|(open, l)| _ = open.fetch_or(l, SeqCst));
        }
    }
}

impl Drop for Known {
    fn drop(&mut self) {
        // SAFETY: made with this layout.
        unsafe { std::alloc::dealloc(self.sent as *mut u8, self.layout) };
    }
}

/// The lines of a block that some of its bytes lie in.
fn lines(from: usize, to: usize) -> Lines {
    let (first, past) = (from / LINE, to.div_ceil(LINE));
    std::array::from_fn(|w| {
        let (a, b) = (first.max(64 * w), past.min(64 * w + 64));
        if a < b { (u64::MAX >> (64 - (b - a))) << (a - 64 * w) } else { 0 }
    })
}

pub(crate) struct Cached {
    /// Where the processor has it, and where it finds the card's copy.
    own: usize,
    card: usize,
    len: usize,
    small_copy: bool,
    /// One stretch (ONE) and the byte count per update, distributed over cache lines.
    sent: Box<[Sent]>,
    counters: Counters,
    /// Of each block how often somebody was done with a piece of it; and how many blocks were copied again since the last line.
    pieces: Box<[AtomicU32]>,
    /// With `LARP_PC_RENDER_CACHED_CHECK=1`.
    watch: Option<Watch>,
    /// With `LARP_PC_CACHED_DIFF=1`, but not with the check.
    known: Option<Known>,
}

/// What the engine said, to find what it did not.
struct Watch {
    /// What the card must have.
    shadow: Mutex<Vec<u8>>,
    /// Who said something: the place in the engine's code, how often, and of how many bytes.
    who: Mutex<HashMap<usize, (u64, u64)>>,
    /// Pages with bytes it had not said when last looked at, each with a mark of what was in it.
    open: Mutex<Vec<(usize, u64)>>,
}

impl Watch {
    fn new(len: usize) -> Watch {
        Watch { shadow: Mutex::new(vec![0; len]), who: Mutex::default(), open: Mutex::default() }
    }

    fn shadow(&self) -> MutexGuard<'_, Vec<u8>> {
        self.shadow.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Bytes that are others now than the engine last said: where a stretch of them begins, its length, and how many of it they are.
pub(crate) type Unsaid = (usize, usize, usize);

/// Whether what the engine never said is looked for.
fn checked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_RENDER_CACHED_CHECK").is_ok_and(|v| v.trim() == "1"))
}

impl Cached {
    /// # Safety
    /// Both are `len` bytes of nought, mapped for as long as this lives, and lie alike within a [`LINE`].
    pub(crate) unsafe fn new(own: usize, card: usize, len: usize) -> Cached {
        debug_assert_eq!(own % LINE, card % LINE);
        let pieces = (0..len.div_ceil(BLOCK)).map(|_| AtomicU32::new(0)).collect();
        let shards = if super::dlss_inputs::says("LARP_PC_CACHED_SHARDS") { SHARDS } else { 1 };
        Cached {
            own, card, len, pieces,
            small_copy: super::dlss_inputs::says("LARP_PC_CACHED_SMALL_COPY"),
            sent: (0..shards).map(|_| Sent::default()).collect(),
            counters: Counters::default(),
            watch: checked().then(|| Watch::new(len)),
            known: (super::screen::on("LARP_PC_CACHED_DIFF") && !checked()).then(|| Known::new(own, len)).flatten(),
        }
    }

    /// The engine is done with a stretch of memory: the card is to see it. `false`: nothing of it is in here.
    ///
    /// # Safety
    /// As the engine promises: the stretch is memory of its own, and nobody writes to it now.
    pub(crate) unsafe fn written_back(&self, at: usize, bytes: usize) -> bool {
        let Some((off, n)) = self.inside(at, bytes) else { return false };
        let began = (n >= LARGE).then(Instant::now);
        // (First: who is copying the block sees it, or is over before this begins.)
        self.pieces[off / BLOCK..=(off + n - 1) / BLOCK].iter().for_each(|p| _ = p.fetch_add(1, SeqCst));
        if let Some(k) = &self.known {
            k.opens(off, n);
        }
        // SAFETY: inside; the rest is the caller's.
        unsafe { self.copy(off, n) };
        if let Some(k) = &self.known {
            k.of[off / BLOCK..=(off + n - 1) / BLOCK].iter().for_each(|of| _ = of.done.fetch_add(1, SeqCst));
        }
        self.said(n, began);
        true
    }

    /// The same for a large stretch in which threads may be at work: whatever they are done with, here too, the card has their newest bytes in
    /// the end.
    ///
    /// # Safety
    /// The stretch is memory of the engine's. What is written to it meanwhile is said to be done, or comes with the next call.
    pub(crate) unsafe fn written_back_whole(&self, at: usize, bytes: usize) {
        if let Some(k) = &self.known {
            // SAFETY: the caller's.
            unsafe { self.changed(k, at, bytes, |_| ()) };
            return;
        }
        // SAFETY: inside; the rest is the caller's.
        self.whole(at, bytes, |off, n| unsafe { self.copy(off, n) });
    }

    /// The card may write to these bytes from now on: what it was sent says nothing of what it has.
    pub(crate) fn card_writes(&self, at: usize, bytes: usize) {
        if let Some(k) = &self.known
            && let Some((off, n)) = self.inside(at, bytes)
        {
            k.of[off / BLOCK..=(off + n - 1) / BLOCK].iter().for_each(|of| of.card.store(true, Release));
        }
    }

    /// [`Self::whole`], but only the lines that are others than what the card was sent ([`Known`]). `between`: a block was looked at once.
    ///
    /// # Safety
    /// As [`Self::written_back_whole`].
    unsafe fn changed(&self, k: &Known, at: usize, bytes: usize, between: impl Fn(usize)) {
        let Some((off, n)) = self.inside(at, bytes) else { return };
        let began = Instant::now();
        let mut from = off;
        while from < off + n {
            let i = from / BLOCK;
            let (of, pieces, to) = (&k.of[i], &self.pieces[i], ((i + 1) * BLOCK).min(off + n));
            let mut habit = of.habit.lock().unwrap_or_else(|e| e.into_inner());
            let plain = habit.rest != 0 || of.card.load(Acquire);
            if plain {
                habit.rest = habit.rest.saturating_sub(1);
                of.open.iter().for_each(|open| open.store(!0, SeqCst));
                k.rested.fetch_add((to - from) as u64, Relaxed);
            }
            for _ in 0..1000 {
                // (In this order: whoever is counted as done was counted as begun.)
                let done = of.done.load(SeqCst);
                let before = pieces.load(SeqCst);
                let mut open: Lines = [0; _];
                if plain {
                    // SAFETY: inside; the rest is the caller's.
                    unsafe { self.copy(from, to - from) };
                } else {
                    open = std::array::from_fn(|w| of.open[w].load(SeqCst));
                    // SAFETY: inside, with AVX2 ([`Known::new`]); `sent` is as long and this thread has the block's lock.
                    let left = unsafe { send_changed(self.own + i * BLOCK, self.card + i * BLOCK, k.sent + i * BLOCK, from - i * BLOCK, to - i * BLOCK, &open) };
                    habit.looked += (to - from) as u64;
                    habit.left += left as u64;
                    k.looked.fetch_add((to - from) as u64, Relaxed);
                    k.left.fetch_add(left as u64, Relaxed);
                }
                between(i);
                // As in [`Self::whole`].
                // SAFETY: every x86-64 processor has it.
                unsafe { std::arch::x86_64::_mm_mfence() };
                if pieces.load(SeqCst) != before {
                    self.counters.again.fetch_add(1, Relaxed);
                    continue;
                }
                if !plain && done == before {
                    // Only lines all of which were sent just now.
                    let (first, past) = ((from - i * BLOCK).next_multiple_of(LINE), (to - i * BLOCK) / LINE * LINE);
                    let sent = if first < past { lines(first, past) } else { [0; _] };
                    let closed: Lines = std::array::from_fn(|w| open[w] & sent[w]);
                    let each = || of.open.iter().zip(closed).filter(|(_, c)| *c != 0);
                    each().for_each(|(open, c)| _ = open.fetch_and(!c, SeqCst));
                    // Somebody who began meanwhile may have opened one of them before it was closed.
                    if pieces.load(SeqCst) != before {
                        each().for_each(|(open, c)| _ = open.fetch_or(c, SeqCst));
                    }
                }
                break;
            }
            if !plain {
                habit.rounds += 1;
                if habit.rounds == JUDGED {
                    let rest = if habit.left * 3 < habit.looked { REST } else { 0 };
                    *habit = Habit { rest, ..Habit::default() };
                }
            }
            from = to;
        }
        self.said(n, Some(began));
    }

    /// `copy` copies some bytes at a place in here.
    fn whole(&self, at: usize, bytes: usize, copy: impl Fn(usize, usize)) {
        let Some((off, n)) = self.inside(at, bytes) else { return };
        let began = Instant::now();
        let mut from = off;
        while from < off + n {
            let (block, to) = (&self.pieces[from / BLOCK], ((from / BLOCK + 1) * BLOCK).min(off + n));
            // (An end, should somebody never stop: then he is the last one to copy.)
            for _ in 0..1000 {
                let before = block.load(Acquire);
                copy(from, to - from);
                // What was copied is there before it is looked: a load does not wait for the stores in front of it.
                // SAFETY: every x86-64 processor has it.
                unsafe { std::arch::x86_64::_mm_mfence() };
                if block.load(Acquire) == before {
                    break;
                }
                self.counters.again.fetch_add(1, Relaxed);
            }
            from = to;
        }
        self.said(n, Some(began));
    }

    /// The part of a stretch that is in here: where it begins, and its bytes.
    fn inside(&self, at: usize, bytes: usize) -> Option<(usize, usize)> {
        let (from, to) = (at.max(self.own), at.saturating_add(bytes).min(self.own + self.len));
        (from < to).then(|| (from - self.own, to - from))
    }

    /// # Safety
    /// `n` bytes at `off` are in here.
    unsafe fn copy(&self, off: usize, n: usize) {
        let from = (self.own + off) as *const u8;
        // SAFETY: the caller's.
        unsafe { send(from, (self.card + off) as *mut u8, n, self.small_copy) };
        if let Some(w) = &self.watch {
            // SAFETY: as above.
            unsafe { std::ptr::copy_nonoverlapping(from, w.shadow().as_mut_ptr().add(off), n) };
        }
    }

    fn said(&self, n: usize, began: Option<Instant>) {
        let slot = SLOT.with(|&i| i) & (self.sent.len() - 1);
        self.sent[slot].0.fetch_add(ONE + n as u64, Relaxed);
        if let Some(began) = began {
            self.counters.large.fetch_add(n as u64, Relaxed);
            self.counters.ns.fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
        }
    }

    /// The pages of 4 KiB with bytes that are others now than the engine last said, with a mark of what is in them.
    fn open(&self, w: &Watch) -> Vec<(usize, u64)> {
        let shadow = w.shadow();
        // SAFETY: mapped for as long as this lives; that others write to it meanwhile is what is looked for.
        let own = unsafe { std::slice::from_raw_parts(self.own as *const u8, self.len) };
        let pages = own.chunks(PAGE).zip(shadow.chunks(PAGE)).enumerate().filter(|(_, (a, b))| a != b);
        pages
            .map(|(i, (a, _))| {
                let mut mark = DefaultHasher::new();
                mark.write(a);
                (i * PAGE, mark.finish())
            })
            .collect()
    }

    /// Looks at all of it, for [`Self::forgotten`] some frames later. (There are such pages at any time: what the engine is writing for the
    /// next frame.)
    pub(crate) fn look(&self) {
        if let Some(w) = &self.watch {
            let now = self.open(w);
            *w.open.lock().unwrap_or_else(|e| e.into_inner()) = now;
        }
    }

    /// Stretches (address, length) of pages that hold what they held when last looked at, and the engine still did not say so.
    pub(crate) fn forgotten(&self) -> Vec<(usize, usize)> {
        let Some(w) = &self.watch else { return Vec::new() };
        let before: HashMap<_, _> = std::mem::take(&mut *w.open.lock().unwrap_or_else(|e| e.into_inner())).into_iter().collect();
        let mut all: Vec<(usize, usize)> = Vec::new();
        for (at, _) in self.open(w).into_iter().filter(|(at, mark)| before.get(at) == Some(mark)) {
            match all.last_mut() {
                Some((from, len)) if *from + *len == self.own + at => *len += PAGE,
                _ => all.push((self.own + at, PAGE)),
            }
        }
        all
    }

    /// Whether what the engine never said is looked for.
    pub(crate) fn watched(&self) -> bool {
        self.watch.is_some()
    }

    /// The bytes of a stretch of memory that are others now than the engine last said; what lies less than two lines apart is one.
    pub(crate) fn unsaid_of(&self, at: usize, bytes: usize) -> Vec<Unsaid> {
        let (from, to) = (at.max(self.own), at.saturating_add(bytes).min(self.own + self.len));
        let Some(w) = self.watch.as_ref().filter(|_| from < to) else { return Vec::new() };
        let shadow = w.shadow();
        // SAFETY: as in [`Self::open`].
        let own = unsafe { std::slice::from_raw_parts(from as *const u8, to - from) };
        let mut all: Vec<Unsaid> = Vec::new();
        for (i, _) in own.iter().zip(&shadow[from - self.own..to - self.own]).enumerate().filter(|(_, (a, b))| a != b) {
            match all.last_mut() {
                Some((first, len, n)) if from + i < *first + *len + 2 * LINE => (*len, *n) = (from + i + 1 - *first, *n + 1),
                _ => all.push((from + i, 1, 1)),
            }
        }
        all
    }

    /// The place in the engine's code said it is done with some bytes, if that is looked for.
    pub(crate) fn said_by(&self, by: impl FnOnce() -> usize, bytes: usize) {
        if let Some(w) = &self.watch {
            let by = by();
            let mut who = w.who.lock().unwrap_or_else(|e| e.into_inner());
            let (n, sum) = who.entry(by).or_default();
            (*n, *sum) = (*n + 1, *sum + bytes as u64);
        }
    }

    /// Who said so since the last time, the most bytes first: place in the code, how often, and of how many bytes.
    pub(crate) fn who(&self) -> Vec<(usize, u64, u64)> {
        let Some(w) = &self.watch else { return Vec::new() };
        let who = std::mem::take(&mut *w.who.lock().unwrap_or_else(|e| e.into_inner()));
        let mut all: Vec<_> = who.into_iter().map(|(by, (n, bytes))| (by, n, bytes)).collect();
        all.sort_by_key(|(_, _, bytes)| std::cmp::Reverse(*bytes));
        all
    }

    /// Its bytes.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// For the log.
    pub(crate) fn line(&self) -> String {
        let (mut stretches, mut bytes) = (0, 0);
        for shard in &self.sent {
            let sent = shard.0.swap(0, Relaxed);
            stretches += sent / ONE;
            bytes += sent % ONE;
        }
        let [large, ns, again] = [&self.counters.large, &self.counters.ns, &self.counters.again].map(|c| c.swap(0, Relaxed));
        format!(
            "{} stretches the engine was done with since the last line ({} MiB) copied there, the large ones ({} MiB) in {:.1} ms, {again} blocks of them \
             again because somebody was at work there",
            stretches,
            bytes >> 20,
            large >> 20,
            ns as f64 / 1e6
        ) + &self.known.as_ref().map_or_else(String::new, |k| {
            let [looked, left, rested] = [&k.looked, &k.left, &k.rested].map(|c| c.swap(0, Relaxed) >> 20);
            let card = k.of.iter().filter(|of| of.card.load(Relaxed)).count();
            format!(", {looked} MiB of them compared with what the card was sent and {left} MiB not sent again, {rested} MiB sent without a look, {card} blocks the card may write to")
        })
    }
}

/// Copies into memory of the card's that the processor writes: whole lines past the caches, as that memory takes them best.
///
/// # Safety
/// Both are `bytes` long, do not overlap, and lie alike within a [`LINE`].
unsafe fn send(from: *const u8, to: *mut u8, bytes: usize, small_copy: bool) {
    if small_copy && bytes < 256 {
        // SAFETY: same disjoint spans. The mapping can still be write-combined.
        unsafe {
            std::ptr::copy_nonoverlapping(from, to, bytes);
            std::arch::x86_64::_mm_sfence();
        }
        return;
    }
    let head = (from as usize).wrapping_neg() % LINE;
    let head = head.min(bytes);
    let lines = (bytes - head) / LINE * LINE;
    // SAFETY: the caller's; the parts lie one behind the other. (The game itself needs a processor with AVX2.)
    unsafe {
        std::ptr::copy_nonoverlapping(from, to, head);
        lines_of(from.add(head), to.add(head), lines);
        std::ptr::copy_nonoverlapping(from.add(head + lines), to.add(head + lines), bytes - head - lines);
        std::arch::x86_64::_mm_sfence();
    }
}

/// Of the bytes `from..to` of a block those in lines that are open or others than in `sent` go there and to the card, the very same ones to both.
/// The bytes that were left out.
///
/// # Safety
/// The three are the same block of three kinds of memory, each on a line, and nobody else uses `sent`. The processor has AVX2.
#[target_feature(enable = "avx2")]
unsafe fn send_changed(own: usize, card: usize, sent: usize, from: usize, to: usize, open: &Lines) -> usize {
    use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch, _mm256_load_si256, _mm256_or_si256, _mm256_store_si256, _mm256_stream_si256, _mm256_testz_si256, _mm256_xor_si256};
    /// Lines looked at in one step where none is open, and how far ahead both sides are asked for.
    const GROUP: usize = 4 * LINE;
    const AHEAD: usize = 1536;
    let mut left = 0;
    let mut at = from;
    while at < to {
        if at % GROUP == 0 && to - at >= GROUP {
            for line in (0..GROUP).step_by(LINE) {
                _mm_prefetch::<_MM_HINT_T0>((own + at + AHEAD + line) as *const i8);
                _mm_prefetch::<_MM_HINT_T0>((sent + at + AHEAD + line) as *const i8);
            }
            let line = at / LINE;
            if open[line / 64] >> (line % 64) & 0xf == 0 {
                // SAFETY: the caller's: four whole lines of both.
                let other = |n: usize| unsafe {
                    let (a, b) = ((own + at + 32 * n) as *const _, (sent + at + 32 * n) as *const _);
                    _mm256_xor_si256(_mm256_load_si256(a), _mm256_load_si256(b))
                };
                let two = |n| _mm256_or_si256(other(n), other(n + 1));
                let any = _mm256_or_si256(_mm256_or_si256(two(0), two(2)), _mm256_or_si256(two(4), two(6)));
                if _mm256_testz_si256(any, any) == 1 {
                    left += GROUP;
                    at += GROUP;
                    continue;
                }
            }
        }
        let past = (at / LINE * LINE + LINE).min(to);
        if past - at != LINE {
            // A line that is not all ours: just the part that is.
            let mut bytes = [0u8; LINE];
            // SAFETY: the caller's; at most a line.
            unsafe {
                std::ptr::copy_nonoverlapping((own + at) as *const u8, bytes.as_mut_ptr(), past - at);
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), (sent + at) as *mut u8, past - at);
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), (card + at) as *mut u8, past - at);
            }
            at = past;
            continue;
        }
        // SAFETY: the caller's: a whole line in each. (Its two halves are read once: what is kept is what is sent.)
        unsafe {
            let (a, b) = (_mm256_load_si256((own + at) as *const _), _mm256_load_si256((own + at + 32) as *const _));
            let (x, y) = (_mm256_load_si256((sent + at) as *const _), _mm256_load_si256((sent + at + 32) as *const _));
            let other = _mm256_or_si256(_mm256_xor_si256(a, x), _mm256_xor_si256(b, y));
            let line = at / LINE;
            if open[line / 64] >> (line % 64) & 1 == 0 && _mm256_testz_si256(other, other) == 1 {
                left += LINE;
            } else {
                _mm256_store_si256((sent + at) as *mut _, a);
                _mm256_store_si256((sent + at + 32) as *mut _, b);
                _mm256_stream_si256((card + at) as *mut _, a);
                _mm256_stream_si256((card + at + 32) as *mut _, b);
            }
        }
        at = past;
    }
    left
}

/// # Safety
/// As [`send`], with both on a line and whole lines of bytes.
#[target_feature(enable = "avx")]
unsafe fn lines_of(from: *const u8, to: *mut u8, bytes: usize) {
    use std::arch::x86_64::{_mm256_load_si256, _mm256_stream_si256};
    for at in (0..bytes).step_by(LINE) {
        // SAFETY: the caller's.
        unsafe {
            let (a, b) = (_mm256_load_si256(from.add(at).cast()), _mm256_load_si256(from.add(at + 32).cast()));
            _mm256_stream_si256(to.add(at).cast(), a);
            _mm256_stream_si256(to.add(at + 32).cast(), b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[repr(align(64))]
    struct Memory([u8; 1 << 14]);

    #[test]
    fn shards_count_each_stretch_once_and_small_copies_are_exact() {
        let mut from = Memory([0; 1 << 14]);
        let mut to = Memory([0; 1 << 14]);
        let (a, b) = (from.0.as_mut_ptr(), to.0.as_mut_ptr());
        // SAFETY: disjoint aligned arrays that outlive the test.
        let cached = unsafe { Cached::new(a as usize, b as usize, from.0.len()) };
        std::thread::scope(|scope| {
            for _ in 0..32 {
                scope.spawn(|| cached.said(1 << 15, None));
            }
        });
        assert!(cached.line().starts_with("32 stretches the engine was done with since the last line (1 MiB)"));
        assert!(cached.line().starts_with("0 stretches"));
        drop(cached);
        from.0.fill(7);
        for fast in [false, true] {
            for n in [1, 63, 64, 65, 255, 256, 257] {
                to.0.fill(0);
                // SAFETY: both ranges start three bytes into the arrays and fit.
                unsafe { send(from.0.as_ptr().add(3), to.0.as_mut_ptr().add(3), n, fast) };
                assert_eq!((to.0[2], to.0[3 + n]), (0, 0));
                assert_eq!(&to.0[3..3 + n], &from.0[3..3 + n]);
            }
        }
    }

    #[test]
    fn exactly_what_the_engine_names_is_copied() {
        let (mut own, mut card) = (Box::new(Memory([0; 1 << 14])), Box::new(Memory([0; 1 << 14])));
        own.0.iter_mut().enumerate().for_each(|(i, b)| *b = (i * 7 % 251 + 1) as u8);
        let at = own.0.as_ptr() as usize;
        // The memory in here begins a line into the test's and ends a line before its end.
        let (from, len) = (at + LINE, own.0.len() - 2 * LINE);
        // SAFETY: the test's memory, which outlives it.
        let mut c = unsafe { Cached::new(from, card.0.as_mut_ptr() as usize + LINE, len) };
        c.watch = Some(Watch::new(len));
        let mut must = vec![0u8; own.0.len()];
        // Within a line, over the edge of one, whole ones, many with a piece at both ends, and nothing.
        for (off, n) in [(70, 5), (190, 10), (256, 128), (1001, 3333), (5000, 0)] {
            // SAFETY: as above.
            assert_eq!(unsafe { c.written_back(at + off, n) }, n != 0);
            must[off..off + n].copy_from_slice(&own.0[off..off + n]);
            assert!(card.0[..] == must[..], "{off}+{n}");
        }
        // What begins before the memory or ends behind it: the part inside. What lies outside: nothing.
        let end = own.0.len();
        for (off, n, inside) in [(0, 80, LINE..80), (end - 100, 100, end - 100..end - LINE), (0, LINE, 0..0), (end - LINE, 64, 0..0)] {
            // SAFETY: as above.
            assert_eq!(unsafe { c.written_back(at + off, n) }, !inside.is_empty());
            must[inside.clone()].copy_from_slice(&own.0[inside]);
            assert!(card.0[..] == must[..], "{off}+{n}");
        }
        let line = c.line();
        assert!(line.starts_with("6 stretches the engine was done with since the last line (0 MiB)"), "{line}");
        assert!(c.line().starts_with("0 stretches"));
        // Everything said: nothing is missing. A byte written and not said: its page is.
        // SAFETY: as above.
        unsafe { c.written_back(from, len) };
        c.look();
        assert_eq!((c.forgotten(), c.unsaid_of(from, len)), (vec![], vec![]));
        for i in [5000, 5007, 5200] {
            own.0[LINE + i] ^= 1;
        }
        assert_eq!(c.unsaid_of(from, len), vec![(from + 5000, 8, 2), (from + 5200, 1, 1)]);
        assert_eq!((c.unsaid_of(from + 4990, 10), c.unsaid_of(from + 5001, 100)), (vec![], vec![(from + 5007, 1, 1)]));
        // Two pages with something new, one of which goes on changing: the other was forgotten.
        own.0[LINE + 9000] ^= 1;
        c.look();
        own.0[LINE + 9001] ^= 1;
        assert_eq!((c.forgotten(), c.forgotten()), (vec![(from + 4096, 4096)], vec![]));
        // Who said what, once.
        [(7, 100), (9, 5000), (7, 200)].into_iter().for_each(|(by, n)| c.said_by(|| by, n));
        assert_eq!((c.who(), c.who()), (vec![(9, 1, 5000), (7, 2, 300)], vec![]));
    }

    /// Two mappings of ordinary memory, on a line.
    fn pair(len: usize) -> (Vec<u64>, Vec<u64>, usize, usize) {
        let room = || vec![0u64; len / 8 + 8];
        let (own, card) = (room(), room());
        let line = |v: &[u64]| (v.as_ptr() as usize).next_multiple_of(LINE);
        let (from, to) = (line(&own), line(&card));
        (own, card, from, to)
    }

    /// The card's memory is spoiled where nothing must be sent: what is there afterwards says what was.
    #[test]
    fn only_lines_that_changed_go_to_the_card_again() {
        const LEN: usize = 2 * BLOCK + 256;
        let (_own, _card, from, to) = pair(LEN);
        // SAFETY: the test's memory, for as long as it runs; one thread.
        unsafe {
            let mut c = Cached::new(from, to, LEN);
            c.known = Known::new(from, LEN);
            let k = c.known.as_ref().expect("AVX2");
            let set = |at: usize, v: u8| ((from + at) as *mut u8).write(v);
            let has = |at: usize| ((to + at) as *const u8).read();
            (0..LEN).for_each(|i| set(i, (i * 7 % 251) as u8));
            c.written_back_whole(from, LEN);
            assert!((0..LEN).all(|i| has(i) == (i * 7 % 251) as u8));
            assert_eq!(k.left.load(Relaxed), 0);
            ((to + 640) as *mut u8).write(255);
            set(BLOCK + 70, 254);
            c.written_back_whole(from, LEN);
            assert_eq!((has(640), has(BLOCK + 70)), (255, 254), "sent though it was the same, or not sent though it was not");
            assert_eq!(k.left.load(Relaxed), LEN as u64 - 64);
            // Somebody sent a piece himself, and then the bytes are again what the job sent before.
            let was = (from as *const u8).add(1000).read();
            set(1000, was ^ 1);
            assert!(c.written_back(from + 1000, 1));
            set(1000, was);
            c.written_back_whole(from, LEN);
            assert_eq!(has(1000), was, "a piece somebody sent was taken for what the job had sent");
            // A stretch that begins and ends within lines: just that, and those lines stay open.
            c.written_back_whole(from + 10, 200);
            set(5, 77);
            c.written_back_whole(from + 10, 200);
            assert_ne!(has(5), 77);
            // Where the card may write all is sent, whatever it was.
            c.card_writes(from + BLOCK + 5, 1);
            ((to + BLOCK + 128) as *mut u8).write(253);
            c.written_back_whole(from, LEN);
            assert_eq!(has(BLOCK + 128), ((BLOCK + 128) * 7 % 251) as u8);
            assert_eq!(has(640), 255, "the other block is known still");
            let line = c.line();
            assert!(line.contains("0 MiB sent without a look, 1 blocks the card may write to"), "{line}");
        }
    }

    #[test]
    fn a_block_that_is_always_new_rests_and_is_whole_all_the_time() {
        let (_own, _card, from, to) = pair(BLOCK);
        // SAFETY: as above.
        unsafe {
            let mut c = Cached::new(from, to, BLOCK);
            c.known = Known::new(from, BLOCK);
            let k = c.known.as_ref().expect("AVX2");
            for round in 0..3 * (JUDGED + REST) {
                // New all the time at first, and then only its first word.
                let n = if round < JUDGED + REST { BLOCK / 4 } else { 1 };
                (0..n).for_each(|i| ((from + 4 * i) as *mut u32).write(round * 31 + i as u32));
                c.written_back_whole(from, BLOCK);
                assert!(std::slice::from_raw_parts(from as *const u8, BLOCK) == std::slice::from_raw_parts(to as *const u8, BLOCK), "round {round}");
            }
            assert_eq!(k.rested.load(Relaxed), u64::from(REST) * BLOCK as u64);
        }
    }

    /// The game writes in the middle, between the look at a block and its end, back to what was sent before, too.
    #[test]
    fn what_is_rewritten_while_the_job_looks_reaches_the_card() {
        const LEN: usize = 2 * BLOCK;
        let (_own, _card, from, to) = pair(LEN);
        // SAFETY: as above.
        unsafe {
            let mut c = Cached::new(from, to, LEN);
            c.known = Known::new(from, LEN);
            let k = c.known.as_ref().expect("AVX2");
            let word = |at: usize, v: u32| ((from + at) as *mut u32).write_volatile(v);
            let same = || std::slice::from_raw_parts(from as *const u8, LEN) == std::slice::from_raw_parts(to as *const u8, LEN);
            c.written_back_whole(from, LEN);
            for turn in 0..200u32 {
                let seen = std::cell::Cell::new(0);
                c.changed(k, from, LEN, |i| {
                    seen.set(seen.get() + 1);
                    match (i, seen.get()) {
                        // In the block at work, one line twice; the second time it is as it was sent.
                        (0, 1) => (word(64, turn + 1), c.written_back(from + 64, 4)),
                        (0, 2) => (word(64, 0), c.written_back(from + 64, 4)),
                        // In one to come, and in one that is over.
                        (0, 3) => (word(BLOCK + 128, turn), c.written_back(from + BLOCK + 128, 4)),
                        (1, 4) => (word(256, turn), c.written_back(from + 256, 4)),
                        _ => ((), true),
                    };
                });
                assert_eq!(seen.get(), 4);
                assert!(same(), "turn {turn}");
            }
        }
    }

    /// Threads write lines of their own and say so, while the job goes over all of it: in the end the card has the newest bytes.
    #[test]
    fn threads_at_work_never_leave_old_bytes_on_the_card() {
        const LEN: usize = 2 * BLOCK;
        const THREADS: usize = 4;
        let (_own, _card, from, to) = pair(LEN);
        // SAFETY: as above; each thread has lines of its own.
        let mut c = unsafe { Cached::new(from, to, LEN) };
        c.known = Known::new(from, LEN);
        let (c, stop) = (&c, &AtomicBool::new(false));
        for _ in 0..20 {
            stop.store(false, Relaxed);
            std::thread::scope(|s| {
                let writers: Vec<_> = (0..THREADS)
                    .map(|t| {
                        s.spawn(move || {
                            let mut x = t as u32 + 1;
                            for _ in 0..20_000 {
                                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                                let line = (x >> 8) as usize % 64 * THREADS + t + (x >> 30) as usize % 2 * (BLOCK / LINE);
                                // SAFETY: a line of this thread's. (Few values, so that old ones come back.)
                                unsafe {
                                    ((from + line * LINE) as *mut u32).write_volatile(x >> 20 & 1);
                                    c.written_back(from + line * LINE, 4);
                                }
                            }
                        })
                    })
                    .collect();
                // SAFETY: as above.
                s.spawn(move || while !stop.load(Relaxed) { unsafe { c.written_back_whole(from, LEN) } });
                writers.into_iter().for_each(|w| w.join().unwrap());
                stop.store(true, Relaxed);
            });
            // Nobody is at work any more. Also after one more job, which leaves out what it takes for sent.
            for _ in 0..2 {
                // SAFETY: as above.
                unsafe {
                    assert!(std::slice::from_raw_parts(from as *const u8, LEN) == std::slice::from_raw_parts(to as *const u8, LEN));
                    c.written_back_whole(from, LEN);
                }
            }
        }
    }

    /// `cargo test ... --ignored lasting_data_cost -- --nocapture`. Ordinary memory for the card's: the real one takes writes more slowly.
    #[test]
    #[ignore]
    fn lasting_data_cost() {
        const LEN: usize = 16 << 20;
        let (_own, _card, from, to) = pair(LEN);
        for (name, known, new) in [("all", false, 0), ("same", true, 0), ("a line in 16 new", true, 16), ("all new", true, 1)] {
            // SAFETY: as above.
            unsafe {
                let mut c = Cached::new(from, to, LEN);
                c.known = known.then(|| Known::new(from, LEN).unwrap());
                c.written_back_whole(from, LEN);
                let mut times: Vec<_> = (0..7u32)
                    .map(|round| {
                        if new != 0 {
                            (0..LEN / LINE).step_by(new).for_each(|l| ((from + l * LINE) as *mut u32).write(round + 1));
                        }
                        let began = Instant::now();
                        c.written_back_whole(from, LEN);
                        began.elapsed().as_secs_f64() * 1e3
                    })
                    .collect();
                times.sort_by(f64::total_cmp);
                println!("{name}: {:.2} ms for 16 MiB", times[3]);
            }
        }
    }

    /// Somebody changes a word and is done with it between the moment a block is read and the one it is written to the card.
    #[test]
    fn the_newest_bytes_stay_whoever_copies_last() {
        const LEN: usize = 3 * BLOCK + 4096;
        let room = || vec![0u64; LEN / 8 + 8];
        let (own, card) = (room(), room());
        let line = |v: &[u64]| (v.as_ptr() as usize).next_multiple_of(LINE);
        let (from, to) = (line(&own), line(&card));
        // SAFETY: the test's memory, which outlives it.
        let c = unsafe { Cached::new(from, to, LEN) };
        let words = |at: usize| (0..LEN / 4).map(move |i| unsafe { ((at + 4 * i) as *const u32).read_volatile() });
        let word = |off: usize, value: u32| unsafe { ((from + off) as *mut u32).write_volatile(value) };
        let blocks = Mutex::new(Vec::new());
        // SAFETY: as above, for all of these; nobody but this thread is there.
        c.whole(from, LEN, |off, n| unsafe {
            let read = std::slice::from_raw_parts((from + off) as *const u8, n).to_vec();
            let mut blocks = blocks.lock().unwrap();
            blocks.push(off / BLOCK);
            match blocks[..] {
                // In the block at work: twice, so that it is copied three times. In one that comes later, and in one that is over.
                [0] | [0, 0] => (word(8, 5 + blocks.len() as u32), c.written_back(from + 8, 4)),
                [0, 0, 0] => (word(BLOCK + 8, 8), c.written_back(from + BLOCK + 8, 4)),
                [0, 0, 0, 1] => (word(12, 9), c.written_back(from + 12, 4)),
                _ => ((), true),
            };
            std::ptr::copy_nonoverlapping(read.as_ptr(), (to + off) as *mut u8, n);
        });
        assert_eq!(*blocks.lock().unwrap(), [0, 0, 0, 1, 2, 3]);
        assert_eq!(words(to).take(4).collect::<Vec<_>>(), [0, 0, 7, 9]);
        assert!(words(from).eq(words(to)), "old bytes over new ones");
        let line = c.line();
        assert!(line.starts_with("5 stretches") && line.contains(", 2 blocks of them again"), "{line}");
        // A stretch within: just that.
        // SAFETY: as above.
        unsafe {
            (0..LEN / 4).for_each(|i| ((from + 4 * i) as *mut u32).write(77));
            c.written_back_whole(from + BLOCK - 100, BLOCK + 200);
        }
        let there: Vec<_> = words(to).enumerate().filter(|(_, w)| *w == 77).map(|(i, _)| i).collect();
        assert_eq!((there[0], there.len(), there[there.len() - 1]), ((BLOCK - 100) / 4, (BLOCK + 200) / 4, (2 * BLOCK + 100) / 4 - 1));
    }
}
