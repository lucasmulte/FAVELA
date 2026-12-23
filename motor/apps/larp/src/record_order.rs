//! FAVELA: which item a recording thread takes next (`LARP_RECORD_ORDER`,
//! off by default: then not a byte of the title is changed).
//!
//! The title's recording threads take a frame's parallel items from a ring
//! in the order their lists are sent (`larp_game::record_order`). The
//! longest one, ray tracing's (about 19 ms), stands about twentieth in it,
//! so the recording ends when that one does. The order the lists are *sent*
//! in does not come from the ring: the render thread waits for each
//! execution record in turn and sends it, whoever recorded it and when. So
//! the ring's head may be another item than the oldest, and that is all
//! this changes: the load of the pointer at the head, under the title's own
//! lock, becomes a call that may first move a later pointer to the head
//! ([`pick`]). The head, the count and the semaphore step once for each
//! take, as before, and the title's own wait for the item's signal still
//! follows.
//!
//! `long`: ray tracing's item goes first, then the second longest, each only
//! once
//! - the item that waits for the update's signals (id 0x5a) was taken from
//!   this same batch and has been recorded, and
//! - its own signal is there and released. An item without a signal is not
//!   moved: the title leaves it out for several reasons, none of which says
//!   that the item's data are ready, and
//! - every older item whose code shares a global with it has been recorded
//!   (`RecordOrder::before_ray_tracing`, `before_second`). The title has no
//!   signal there: only the time between them keeps their order.
//!
//! The second is never moved before ray tracing's has been taken, and the
//! third longest is never moved (`RecordOrder::third` says why).
//!
//! `rt`: as `long`, but ray tracing's item alone; the second longest stays in
//! its place. What `long` leaves open is the third longest, whose first draws
//! read the byte the second clears for a moment (+0x9dd8f64): in the title's
//! order that is about 2 ms before, with the second moved it can be at once.
//! It can matter only before the first cascade of still shadows is drawn; the
//! bit the byte decides then stays set.
//!
//! `ready`: where the item at the head would put its thread to sleep on its
//! signal, the first one behind it that would not is taken in its place, by
//! the title's own test (no signal, or a released one). The three long items
//! are neither taken nor passed by this rule. It changes the order of many
//! more items than `long`, and what those read from each other has not been
//! gone through: for measurements.
//!
//! `both`: `long` where it applies, else `ready`.
//!
//! What must hold for the title not to stop:
//! - A null in the ring ends a recording thread's batch. Nothing is taken
//!   from behind one, and a null at the head is taken as it is.
//! - An item recorded early can wait for memory pages or for its turn to
//!   send, that is, for older items. At most [`MOST_AHEAD`] items are under
//!   way with an older one still in the ring; every other thread takes the
//!   head, so the oldest is always recorded. With fewer than
//!   [`LEAST_THREADS`] threads nothing is moved.

use std::sync::atomic::{AtomicI32, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use larp_game::record_order::{EXEC_DONE, EXEC_ITEM, EXEC_SIZE, ITEM_FUNCTION, ITEM_ID, ITEM_SIGNAL, RecordOrder};

/// The ring's pointers.
const RING: usize = 128;
/// The most items under way that were taken before an older one.
const MOST_AHEAD: usize = 2;
/// The fewest recording threads with which an item is moved: the build's.
const LEAST_THREADS: u32 = 5;
/// How many items a long one may not pass are watched at once: more than there
/// are recording threads.
const MOST_FIRST: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Rt,
    Long,
    Ready,
    Both,
}

impl Mode {
    fn long(self) -> bool {
        self != Mode::Ready
    }

    fn second(self) -> bool {
        matches!(self, Mode::Long | Mode::Both)
    }

    fn ready(self) -> bool {
        matches!(self, Mode::Ready | Mode::Both)
    }

    /// What the variable's value asks for: `Ok(None)` for off, `Err` for a
    /// word it does not have.
    fn parse(value: &str) -> Result<Option<Mode>, ()> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "0" | "off" | "false" | "no" => Ok(None),
            "rt" => Ok(Some(Mode::Rt)),
            "long" => Ok(Some(Mode::Long)),
            "ready" => Ok(Some(Mode::Ready)),
            "both" => Ok(Some(Mode::Both)),
            _ => Err(()),
        }
    }
}

/// An item, as far as the choice is concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    RayTracing,
    Second,
    /// Never moved nor passed: the third longest, and the function of one
    /// of the first two posted with another id.
    Fixed,
    /// The wait for the update's signals.
    Wait,
    Other,
}

impl Kind {
    fn is_long(self) -> bool {
        matches!(self, Kind::RayTracing | Kind::Second | Kind::Fixed)
    }

    /// The bit of [`Look::first`] that stands for this long item.
    fn bit(self) -> u8 {
        match self {
            Kind::RayTracing => 1,
            Kind::Second => 2,
            Kind::Fixed | Kind::Wait | Kind::Other => 0,
        }
    }
}

/// An item's signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Signal {
    /// None: the title does not wait.
    Absent,
    Closed,
    Released,
}

/// What the choice asks of an execution record. `kind`, `signal` and `first`
/// only of one still in the ring (its item is given back once recorded).
trait Look {
    fn kind(&self, exec: usize) -> Kind;
    fn signal(&self, exec: usize) -> Signal;
    /// The long items ([`Kind::bit`]) that may only pass it once it has been
    /// recorded.
    fn first(&self, exec: usize) -> u8;
    /// Whether it has been recorded.
    fn done(&self, exec: usize) -> bool;
}

/// Which place from the head to take, and by which rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Head,
    Long,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Choice {
    at: usize,
    by: By,
    /// The signal of the long item looked for, if it was in the ring behind
    /// the head.
    long: Option<Signal>,
    /// Whether that item was left there for one that must come first.
    held: bool,
}

/// The long item to take first, and whether an item it may not pass was
/// taken and is not recorded yet.
#[derive(Clone, Copy, Debug)]
struct Wanted {
    kind: Kind,
    held: bool,
}

/// Chooses among the `count` pointers of `ring` from `head` on, whose first
/// is no null. `wanted` is the long item to take first, if one may be.
fn choose(mode: Mode, wanted: Option<Wanted>, ring: &[usize; RING], head: usize, count: usize, look: &impl Look) -> Choice {
    let exec = |at: usize| ring[(head + at) % RING];
    let mut long = None;
    let mut held = false;
    if let Some(wanted) = wanted {
        let at = (0..count).take_while(|&at| exec(at) != 0).find(|&at| look.kind(exec(at)) == wanted.kind);
        if let Some(at) = at.filter(|&at| at > 0) {
            let signal = look.signal(exec(at));
            held = wanted.held || (0..at).any(|k| look.first(exec(k)) & wanted.kind.bit() != 0);
            if signal == Signal::Released && !held {
                return Choice { at, by: By::Long, long: Some(signal), held };
            }
            long = Some(signal);
        }
    }
    if mode.ready() && look.signal(exec(0)) == Signal::Closed && !look.kind(exec(0)).is_long() {
        let ready = (1..count)
            .take_while(|&at| exec(at) != 0 && !look.kind(exec(at)).is_long())
            .find(|&at| look.signal(exec(at)) != Signal::Closed);
        if let Some(at) = ready {
            return Choice { at, by: By::Ready, long, held };
        }
    }
    Choice { at: 0, by: By::Head, long, held }
}

/// Takes the pointer `at` places behind `head` out of the ring: those before
/// it move one place back, in their order, over the place it leaves. The
/// place at `head` is the one the title counts as taken.
fn take_at(ring: &mut [usize; RING], head: usize, at: usize) -> usize {
    let taken = ring[(head + at) % RING];
    for k in (0..at).rev() {
        ring[(head + k + 1) % RING] = ring[(head + k) % RING];
    }
    taken
}

/// What has been taken since the last null: the render thread starts a new
/// batch only when every recording thread has taken its null.
#[derive(Debug)]
struct Batch {
    /// The record of the item that waits for the update (0: not taken yet).
    wait: usize,
    ray_tracing: bool,
    second: bool,
    /// Records taken with an older one in the ring (0: a free place).
    ahead: [usize; MOST_AHEAD],
    /// Records taken that a long item may not pass before they are recorded
    /// (0: a free place), with [`Look::first`] of each.
    first: [(usize, u8); MOST_FIRST],
    /// The long items one of those had no place for: not moved in this batch.
    lost: u8,
}

impl Batch {
    const NEW: Batch =
        Batch { wait: 0, ray_tracing: false, second: false, ahead: [0; MOST_AHEAD], first: [(0, 0); MOST_FIRST], lost: 0 };

    /// Whether one more item may be taken early, `oldest` being the oldest
    /// record in the ring. One taken early counts until it is recorded or
    /// until no older one is left in the ring.
    fn room(&mut self, oldest: usize, look: &impl Look) -> bool {
        for exec in &mut self.ahead {
            if *exec != 0 && (*exec < oldest || look.done(*exec)) {
                *exec = 0;
            }
        }
        self.ahead.contains(&0)
    }

    /// The long item to look for, if any is left that may be moved.
    fn wanted(&self, mode: Mode, look: &impl Look) -> Option<Wanted> {
        let kind = match (self.ray_tracing, self.second) {
            (false, _) => Kind::RayTracing,
            (true, false) if mode.second() => Kind::Second,
            (true, _) => return None,
        };
        let waits = |&(exec, first): &(usize, u8)| exec != 0 && first & kind.bit() != 0 && !look.done(exec);
        Some(Wanted { kind, held: self.lost & kind.bit() != 0 || self.first.iter().any(waits) })
    }

    /// Notes a record that long items may not pass before it is recorded.
    fn must_be_first(&mut self, exec: usize, first: u8, look: &impl Look) {
        if first == 0 {
            return;
        }
        match self.first.iter_mut().find(|(taken, _)| *taken == 0 || look.done(*taken)) {
            Some(place) => *place = (exec, first),
            None => self.lost |= first,
        }
    }

    fn took(&mut self, exec: usize, kind: Kind, early: bool) {
        match kind {
            Kind::RayTracing => self.ray_tracing = true,
            Kind::Second => self.second = true,
            Kind::Wait => self.wait = exec,
            Kind::Fixed | Kind::Other => {}
        }
        if early && let Some(place) = self.ahead.iter_mut().find(|place| **place == 0) {
            *place = exec;
        }
    }
}

/// A take, for the counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Taken {
    /// The execution record; 0 for a null.
    exec: usize,
    kind: Kind,
    choice: Choice,
    /// Whether the item that waits for the update had been recorded.
    waited: bool,
    /// Whether an item could have been moved, by the number under way.
    room: bool,
}

/// One take from the ring, whose `count` pointers start at `head`.
fn pick(batch: &mut Batch, mode: Mode, ring: &mut [usize; RING], head: usize, count: usize, threads: u32, look: &impl Look) -> Taken {
    const HEAD: Choice = Choice { at: 0, by: By::Head, long: None, held: false };
    let oldest = ring[head];
    if oldest == 0 {
        *batch = Batch::NEW;
        return Taken { exec: 0, kind: Kind::Other, choice: HEAD, waited: false, room: false };
    }
    let waited = batch.wait != 0 && look.done(batch.wait);
    let room = threads >= LEAST_THREADS && batch.room(oldest, look);
    let choice = if room {
        let wanted = if mode.long() && waited { batch.wanted(mode, look) } else { None };
        choose(mode, wanted, ring, head, count, look)
    } else {
        HEAD
    };
    let exec = take_at(ring, head, choice.at);
    let kind = look.kind(exec);
    batch.took(exec, kind, choice.at > 0);
    batch.must_be_first(exec, look.first(exec), look);
    Taken { exec, kind, choice, waited, room }
}

struct Live {
    table: &'static RecordOrder,
    base: usize,
    mode: Mode,
}

static LIVE: OnceLock<Live> = OnceLock::new();
/// Only used with the ring's lock held, so never waited for.
static BATCH: Mutex<Batch> = Mutex::new(Batch::NEW);

impl Live {
    /// The function (its offset in the image) and the id of a record's item.
    fn task(&self, exec: usize) -> (usize, u32) {
        // SAFETY: a record of the ring points to its item, which is the
        // title's until it has been recorded ([`Look`]'s contract).
        let (function, id) = unsafe {
            let item = ((exec + EXEC_ITEM) as *const usize).read();
            (((item + ITEM_FUNCTION) as *const usize).read(), ((item + ITEM_ID) as *const u32).read())
        };
        (function.wrapping_sub(self.base), id)
    }
}

impl Look for Live {
    fn kind(&self, exec: usize) -> Kind {
        let (function, id) = self.task(exec);
        let t = self.table;
        if function == t.ray_tracing.function {
            if id == t.ray_tracing.id { Kind::RayTracing } else { Kind::Fixed }
        } else if function == t.second.function {
            if id == t.second.id { Kind::Second } else { Kind::Fixed }
        } else if function == t.third.function {
            Kind::Fixed
        } else if function == t.wait.function && id == t.wait.id {
            Kind::Wait
        } else {
            Kind::Other
        }
    }

    fn signal(&self, exec: usize) -> Signal {
        // SAFETY: as above; the signal is the title's, which reads the same
        // counter right after the take. Only read here: the title's own test
        // adds one, which enters the thread as a waiter.
        unsafe {
            let item = ((exec + EXEC_ITEM) as *const usize).read();
            let signal = ((item + ITEM_SIGNAL) as *const *const AtomicI32).read();
            match signal.as_ref() {
                None => Signal::Absent,
                Some(counter) if counter.load(Ordering::Acquire) < 0 => Signal::Released,
                Some(_) => Signal::Closed,
            }
        }
    }

    fn first(&self, exec: usize) -> u8 {
        let (function, _) = self.task(exec);
        let t = self.table;
        [(t.before_ray_tracing, Kind::RayTracing), (t.before_second, Kind::Second)]
            .iter()
            .filter(|(before, _)| before.contains(&function))
            .fold(0, |bits, (_, long)| bits | long.bit())
    }

    fn done(&self, exec: usize) -> bool {
        // SAFETY: a record of the title's static array.
        unsafe { (*((exec + EXEC_DONE) as *const AtomicU8)).load(Ordering::Acquire) != 0 }
    }
}

/// In place of the load of the pointer at `head`: the record to record next,
/// or null. The title holds the ring's lock.
extern "C" fn take(head: usize) -> usize {
    let live = LIVE.get().expect("set before the call was placed");
    let t = live.table;
    // SAFETY: the ring and its counters in the mapped image; every use of
    // the ring is under the lock the calling thread holds.
    let (ring, count, threads) = unsafe {
        (
            &mut *((live.base + t.ring) as *mut [usize; RING]),
            ((live.base + t.count) as *const i32).read_volatile(),
            ((live.base + t.threads) as *const u32).read_volatile(),
        )
    };
    let count = usize::try_from(count).unwrap_or(0).min(RING);
    let mut batch = BATCH.lock().unwrap_or_else(|e| e.into_inner());
    let taken = pick(&mut batch, live.mode, ring, head % RING, count, threads, live);
    COUNTS.add(&taken, taken.exec.wrapping_sub(live.base + t.execs) / EXEC_SIZE);
    taken.exec
}

unsafe extern "C" {
    fn larp_record_take();
}

// Called in place of `mov r14, [rbp + 8*rax]`, with the stack aligned to 16
// before the call. r14 is what that load gives; rcx, the lock's address for
// the unlock that follows, is set again from rbx. The unlock is a call, so
// the title keeps nothing in the other volatile registers or the flags, and
// `take` keeps the rest.
std::arch::global_asm!(
    "
    .globl larp_record_take
larp_record_take:
    sub rsp, 0x28
    mov ecx, eax
    call {take}
    mov r14, rax
    mov rcx, rbx
    add rsp, 0x28
    ret
    ",
    take = sym take,
);

/// What the proof line says, since the last one: in every build, about sixty takes a frame.
struct Counts {
    batches: AtomicU64,
    takes: AtomicU64,
    /// Of ray tracing's item and the second longest: how often taken, moved,
    /// and the sum of their places in the order of the sends.
    long: [[AtomicU64; 3]; 2],
    ready: AtomicU64,
    /// Items a moved one was taken before.
    passed: AtomicU64,
    /// Takes that found the long item with no signal, and with a closed one.
    absent: AtomicU64,
    closed: AtomicU64,
    /// Takes that left it behind an item that must come first.
    held: AtomicU64,
    /// Long items taken at the head before the wait for the update was over.
    early: AtomicU64,
    /// Takes with as many items under way ahead as may be.
    full: AtomicU64,
}

static COUNTS: Counts = Counts {
    batches: AtomicU64::new(0),
    takes: AtomicU64::new(0),
    long: [const { [const { AtomicU64::new(0) }; 3] }; 2],
    ready: AtomicU64::new(0),
    passed: AtomicU64::new(0),
    absent: AtomicU64::new(0),
    closed: AtomicU64::new(0),
    held: AtomicU64::new(0),
    early: AtomicU64::new(0),
    full: AtomicU64::new(0),
};

impl Counts {
    /// Counts a take of the record `place` places from the first.
    fn add(&self, taken: &Taken, place: usize) {
        let add = |count: &AtomicU64, n: u64| {
            count.fetch_add(n, Ordering::Relaxed);
        };
        if taken.exec == 0 {
            return;
        }
        add(&self.takes, 1);
        if place == 0 {
            add(&self.batches, 1);
        }
        let long = match taken.kind {
            Kind::RayTracing => Some(&self.long[0]),
            Kind::Second => Some(&self.long[1]),
            _ => None,
        };
        if let Some([times, moved, places]) = long {
            add(times, 1);
            add(moved, u64::from(taken.choice.by == By::Long));
            add(places, place as u64);
            add(&self.early, u64::from(!taken.waited));
        }
        add(&self.ready, u64::from(taken.choice.by == By::Ready));
        add(&self.passed, taken.choice.at as u64);
        match taken.choice.long {
            Some(Signal::Absent) => add(&self.absent, 1),
            Some(Signal::Closed) => add(&self.closed, 1),
            Some(Signal::Released) | None => {}
        }
        add(&self.held, u64::from(taken.choice.held));
        add(&self.full, u64::from(!taken.room));
    }

    /// Writes the counts since the last call, if there were any takes.
    fn report(&self, mode: Mode) {
        let take = |count: &AtomicU64| count.swap(0, Ordering::Relaxed);
        let takes = take(&self.takes);
        let [ray_tracing, second] = self.long.each_ref().map(|l| l.each_ref().map(take));
        let place = |[times, _, places]: [u64; 3]| places as f64 / times.max(1) as f64;
        let (batches, ready, passed) = (take(&self.batches), take(&self.ready), take(&self.passed));
        let (absent, closed) = (take(&self.absent), take(&self.closed));
        let (held, early, full) = (take(&self.held), take(&self.early), take(&self.full));
        if takes == 0 {
            return;
        }
        tracing::info!(
            "record order (LARP_RECORD_ORDER, {mode:?}), last second: {batches} batches, {takes} items; ray tracing moved \
             {} of {}, its place {:.1}; second longest moved {} of {}, its place {:.1}; {ready} taken past a closed \
             signal; {passed} items passed; not moved: no signal {absent}, signal closed {closed}, an older item it \
             shares data with not recorded {held}, before the update's wait ended {early}, {MOST_AHEAD} ahead already \
             or too few threads {full}",
            ray_tracing[1],
            ray_tracing[0],
            place(ray_tracing),
            second[1],
            second[0],
            place(second),
        );
    }
}

/// Puts [`take`] at the ring in the image at `base` if `LARP_RECORD_ORDER`
/// asks for it and we have the table for this build. Call after
/// `subrender::recording_threads` and before the title runs.
pub fn install(blake3_hex: &str, base: usize) {
    const VAR: &str = "LARP_RECORD_ORDER";
    const WITHOUT: &str = "the title's recording threads take their items in its own order";
    let Some(value) = std::env::var_os(VAR) else { return };
    let value = value.to_string_lossy();
    let mode = match Mode::parse(&value) {
        Ok(Some(mode)) => mode,
        Ok(None) => return,
        Err(()) => {
            tracing::warn!("record order: {VAR}={value} is not rt, long, ready or both; {WITHOUT}");
            return;
        }
    };
    let Some(table) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.record_order) else {
        tracing::warn!("hook: none for this build (record order); {WITHOUT}");
        return;
    };
    for site in [&table.bases, &table.step, &table.counted] {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`.
        let found = unsafe { std::slice::from_raw_parts((base + site.rva) as *const u8, site.old.len()) };
        if found != site.old {
            tracing::warn!("record order: the code at title+{:#x} is not the build's; {WITHOUT}", site.rva);
            return;
        }
    }
    LIVE.get_or_init(|| Live { table, base, mode });
    // `jmp [rip]` and the routine's address, as `subrender`'s: the title's
    // call of the stub goes on into the routine, which returns to the title.
    let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
    stub.extend((larp_record_take as *const () as usize as u64).to_le_bytes());
    // SAFETY: as above; the bytes replaced are compared, one instruction no
    // branch enters past its start; the routine does what it did and keeps
    // what the title needs after it; no title code runs yet.
    if let Err(e) = unsafe { larp_loader::call_stub(base + table.take.rva, table.take.old, &stub) } {
        tracing::warn!("record order: the take at title+{:#x} not replaced: {e}; {WITHOUT}", table.take.rva);
        return;
    }
    tracing::info!("record order: {mode:?} ({VAR}), at most {MOST_AHEAD} items ahead of an older one; the lists are sent in the title's order");
    let started = std::thread::Builder::new().name("larp-record-order".to_owned()).spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        COUNTS.report(mode);
    });
    if let Err(error) = started {
        tracing::warn!("record order: no counts, their thread did not start: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};

    /// Items by their record's address.
    #[derive(Default)]
    struct Items {
        items: HashMap<usize, (Kind, Signal)>,
        first: HashMap<usize, u8>,
        done: RefCell<HashSet<usize>>,
    }

    impl Look for Items {
        fn kind(&self, exec: usize) -> Kind {
            self.items[&exec].0
        }
        fn signal(&self, exec: usize) -> Signal {
            self.items[&exec].1
        }
        fn first(&self, exec: usize) -> u8 {
            self.first.get(&exec).copied().unwrap_or(0)
        }
        fn done(&self, exec: usize) -> bool {
            self.done.borrow().contains(&exec)
        }
    }

    use Kind::{Fixed, Other, RayTracing, Second, Wait};
    use Signal::{Absent, Closed, Released};

    /// Looking for `kind`, nothing taken that it would have to wait for.
    fn free(kind: Kind) -> Option<Wanted> {
        Some(Wanted { kind, held: false })
    }

    /// The record at place `k` of a batch.
    fn exec(k: usize) -> usize {
        0x1000 + k * EXEC_SIZE
    }

    /// A ring that holds `items` from `head` on, then `nulls` nulls; the
    /// places behind them hold a pointer nothing may read.
    fn ring(head: usize, items: &[(Kind, Signal)], nulls: usize) -> ([usize; RING], Items) {
        let mut ring = [0xBAD; RING];
        for k in 0..items.len() + nulls {
            ring[(head + k) % RING] = if k < items.len() { exec(k) } else { 0 };
        }
        let items = items.iter().enumerate().map(|(k, &item)| (exec(k), item)).collect();
        (ring, Items { items, ..Default::default() })
    }

    fn chosen(mode: Mode, wanted: Option<Kind>, head: usize, items: &[(Kind, Signal)], nulls: usize) -> (usize, By) {
        let (ring, look) = ring(head, items, nulls);
        let choice = choose(mode, wanted.and_then(free), &ring, head, items.len() + nulls, &look);
        (choice.at, choice.by)
    }

    #[test]
    fn the_variable_has_four_words() {
        assert_eq!(Mode::parse("RT"), Ok(Some(Mode::Rt)));
        assert_eq!(Mode::parse(" Long "), Ok(Some(Mode::Long)));
        assert_eq!(Mode::parse("ready"), Ok(Some(Mode::Ready)));
        assert_eq!(Mode::parse("BOTH"), Ok(Some(Mode::Both)));
        for off in ["", "0", "off", " no"] {
            assert_eq!(Mode::parse(off), Ok(None), "{off:?}");
        }
        assert_eq!(Mode::parse("1"), Err(()));
    }

    #[test]
    fn a_long_item_goes_first_only_with_a_released_signal() {
        let items = |signal| [(Other, Released), (Other, Absent), (RayTracing, signal), (Second, Released)];
        let long = |signal| chosen(Mode::Long, Some(RayTracing), 5, &items(signal), 2);
        assert_eq!(long(Released), (2, By::Long));
        assert_eq!(long(Closed), (0, By::Head));
        assert_eq!(long(Absent), (0, By::Head));
        // Not wanted: the head.
        assert_eq!(chosen(Mode::Long, None, 5, &items(Released), 2), (0, By::Head));
        // Several: the one wanted.
        assert_eq!(chosen(Mode::Long, Some(Second), 5, &items(Released), 2), (3, By::Long));
        // At the head already.
        assert_eq!(chosen(Mode::Long, Some(RayTracing), 5, &[(RayTracing, Released), (Other, Released)], 0), (0, By::Head));
    }

    #[test]
    fn nothing_is_taken_from_behind_a_null_or_past_the_count() {
        let (mut ring, mut look) = ring(0, &[(Other, Closed)], 1);
        ring[2] = exec(2);
        look.items.insert(exec(2), (RayTracing, Released));
        assert_eq!(choose(Mode::Both, free(RayTracing), &ring, 0, 3, &look).at, 0);
        ring[1] = exec(1);
        look.items.insert(exec(1), (Other, Closed));
        assert_eq!(choose(Mode::Both, free(RayTracing), &ring, 0, 2, &look).at, 0);
        assert_eq!(choose(Mode::Both, free(RayTracing), &ring, 0, 3, &look).at, 2);
        // A count of one: the head, whatever its signal.
        assert_eq!(choose(Mode::Both, free(RayTracing), &ring, 0, 1, &look).at, 0);
    }

    #[test]
    fn a_closed_head_lets_the_first_ready_item_by() {
        let ready = |items: &[(Kind, Signal)]| chosen(Mode::Ready, None, 126, items, 3);
        assert_eq!(ready(&[(Other, Closed), (Other, Closed), (Other, Released), (Other, Released)]), (2, By::Ready));
        assert_eq!(ready(&[(Other, Closed), (Wait, Absent), (Other, Released)]), (1, By::Ready));
        // The head would not sleep, or nothing else is ready.
        assert_eq!(ready(&[(Other, Absent), (Other, Released)]), (0, By::Head));
        assert_eq!(ready(&[(Other, Released), (Other, Released)]), (0, By::Head));
        assert_eq!(ready(&[(Other, Closed), (Other, Closed)]), (0, By::Head));
        assert_eq!(ready(&[(Other, Closed)]), (0, By::Head));
        // A long one is neither taken nor passed.
        for long in [RayTracing, Second, Fixed] {
            assert_eq!(ready(&[(Other, Closed), (long, Released), (Other, Released)]), (0, By::Head), "{long:?}");
            // Nor passed when it is itself the head that would sleep.
            assert_eq!(ready(&[(long, Closed), (Other, Released)]), (0, By::Head), "{long:?}");
        }
        // `long` alone does not look at the head's signal.
        assert_eq!(chosen(Mode::Long, None, 0, &[(Other, Closed), (Other, Released)], 0), (0, By::Head));
    }

    #[test]
    fn the_others_keep_their_order_around_the_rings_end() {
        for head in [0, 1, 124, 126, 127] {
            let (mut ring, _) = ring(head, &[(Other, Released); 5], 1);
            assert_eq!(take_at(&mut ring, head, 3), exec(3));
            let left: Vec<usize> = (1..6).map(|k| ring[(head + k) % RING]).collect();
            assert_eq!(left, [exec(0), exec(1), exec(2), exec(4), 0], "head {head}");
        }
        let (mut ring, _) = ring(127, &[(Other, Released); 2], 0);
        let before = ring;
        assert_eq!(take_at(&mut ring, 127, 0), exec(0));
        assert_eq!(ring, before);
    }

    /// Takes everything as the title does (the head and the count step once
    /// a take), each item recorded before the next take if `at_once`.
    fn all(mode: Mode, head: usize, items: &[(Kind, Signal)], threads: u32, at_once: bool) -> Vec<usize> {
        all_with(mode, head, items, &[], threads, |_| at_once)
    }

    /// As [`all`], with the places `first` that the long items of each one's
    /// bits may only pass once recorded, and `at_once` asked for each place.
    fn all_with(
        mode: Mode,
        head: usize,
        items: &[(Kind, Signal)],
        first: &[(usize, u8)],
        threads: u32,
        at_once: impl Fn(usize) -> bool,
    ) -> Vec<usize> {
        let nulls = 3;
        let (mut ring, mut look) = ring(head, items, nulls);
        look.first = first.iter().map(|&(k, bits)| (exec(k), bits)).collect();
        let mut batch = Batch::NEW;
        let mut order = Vec::new();
        for k in 0..items.len() + nulls {
            let left = items.len() + nulls - k;
            let taken = pick(&mut batch, mode, &mut ring, (head + k) % RING, left, threads, &look);
            if taken.exec == 0 {
                assert!(k >= items.len(), "a null before an item");
                assert_eq!((batch.wait, batch.ahead), (0, [0; MOST_AHEAD]), "a null ends the batch");
                assert_eq!((batch.first, batch.lost), ([(0, 0); MOST_FIRST], 0), "a null ends the batch");
                continue;
            }
            order.push((taken.exec - exec(0)) / EXEC_SIZE);
            if at_once((taken.exec - exec(0)) / EXEC_SIZE) {
                look.done.borrow_mut().insert(taken.exec);
            }
        }
        order
    }

    const FRAME: [(Kind, Signal); 8] = [
        (Other, Absent),
        (Wait, Absent),
        (Other, Released),
        (Other, Released),
        (RayTracing, Released),
        (Other, Released),
        (Fixed, Released),
        (Second, Released),
    ];

    #[test]
    fn the_long_items_follow_the_updates_wait() {
        for head in [0, 125] {
            assert_eq!(all(Mode::Long, head, &FRAME, 8, true), [0, 1, 4, 7, 2, 3, 5, 6]);
            // The wait not over: the title's order.
            assert_eq!(all(Mode::Long, head, &FRAME, 8, false), [0, 1, 2, 3, 4, 5, 6, 7]);
            // Too few threads: the title's order.
            assert_eq!(all(Mode::Both, head, &FRAME, 4, true), [0, 1, 2, 3, 4, 5, 6, 7]);
        }
        // No wait in the batch: the title's order.
        let mut without = FRAME;
        without[1] = (Other, Absent);
        assert_eq!(all(Mode::Long, 0, &without, 8, true), [0, 1, 2, 3, 4, 5, 6, 7]);
        // Ray tracing's cannot go: the second longest does not go before it.
        let mut closed = FRAME;
        closed[4] = (RayTracing, Closed);
        assert_eq!(all(Mode::Long, 0, &closed, 8, true), [0, 1, 2, 3, 4, 7, 5, 6]);
    }

    #[test]
    fn rt_leaves_the_second_longest_in_its_place() {
        assert_eq!(all(Mode::Rt, 0, &FRAME, 8, true), [0, 1, 4, 2, 3, 5, 6, 7]);
        // Nor does it let a ready item by.
        let mut closed = FRAME;
        closed[0] = (Other, Closed);
        assert_eq!(all(Mode::Rt, 0, &closed, 8, true), [0, 1, 4, 2, 3, 5, 6, 7]);
    }

    #[test]
    fn a_long_item_does_not_pass_one_it_shares_data_with() {
        let (rt, second) = (RayTracing.bit(), Second.bit());
        let long = |first: &[(usize, u8)]| all_with(Mode::Long, 126, &FRAME, first, 8, |_| true);
        // The item at place 3 first, then ray tracing's.
        assert_eq!(long(&[(3, rt)]), [0, 1, 2, 3, 4, 7, 5, 6]);
        // It holds only the one it is named for.
        assert_eq!(long(&[(5, second)]), [0, 1, 4, 2, 3, 5, 7, 6]);
        // One behind the long item does not hold it.
        assert_eq!(long(&[(5, rt), (6, rt)]), [0, 1, 4, 7, 2, 3, 5, 6]);
        // Taken is not enough: with place 2 never recorded, both long ones
        // stay where they are.
        let held = all_with(Mode::Long, 0, &FRAME, &[(2, rt | second)], 8, |k| k != 2);
        assert_eq!(held, [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn with_no_place_left_to_watch_one_the_long_item_stays() {
        let look = Items::default();
        let mut batch = Batch { ray_tracing: true, ..Batch::NEW };
        for k in 0..MOST_FIRST {
            batch.must_be_first(exec(k), Second.bit(), &look);
        }
        assert_eq!(batch.lost, 0);
        batch.must_be_first(exec(MOST_FIRST), Second.bit(), &look);
        assert_eq!(batch.lost, Second.bit());
        look.done.borrow_mut().extend((0..MOST_FIRST).map(exec));
        assert!(batch.wanted(Mode::Long, &look).is_some_and(|w| w.held));
        // A recorded one's place is used again.
        let mut batch = Batch { first: batch.first, ..Batch::NEW };
        batch.must_be_first(exec(MOST_FIRST), RayTracing.bit(), &look);
        assert_eq!((batch.lost, batch.first[0]), (0, (exec(MOST_FIRST), RayTracing.bit())));
        assert!(batch.wanted(Mode::Long, &look).is_some_and(|w| w.held));
    }

    #[test]
    fn at_most_two_are_ahead_of_an_older_one() {
        let mut items = [(Other, Released); 6];
        items[0] = (Other, Closed);
        // Two by, none of them recorded yet: then the head, closed or not.
        assert_eq!(all(Mode::Ready, 0, &items, 8, false), [1, 2, 0, 3, 4, 5]);
        // Recorded at once, they no longer count.
        assert_eq!(all(Mode::Ready, 0, &items, 8, true), [1, 2, 3, 4, 5, 0]);
        // Nor once no older one is left in the ring.
        items[3] = (Other, Closed);
        assert_eq!(all(Mode::Ready, 0, &items, 8, false), [1, 2, 0, 4, 5, 3]);
    }
}
