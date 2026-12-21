use std::sync::atomic::AtomicBool;
use std::sync::{Barrier, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use larp_game::hooks::Function;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

use super::*;

const RETAIL: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// The wrappers' statics are the process's: one test at a time uses them.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- A model of the title's range allocator ----

const SLOTS: usize = 8;
/// The first node of the free ranges, and the two heads (the title's init).
const FREE: usize = 2 * SLOTS;
const CAPACITY: usize = 4 * SLOTS + 3;
const FIRST: usize = CAPACITY - 2;
const LAST: usize = CAPACITY - 1;
const NONE: usize = 0xFFFF;

#[derive(Clone, Copy)]
struct Node {
    next: usize,
    prev: usize,
    free_next: usize,
    free_prev: usize,
    offset: u32,
    size: u32,
}

struct Ranges {
    nodes: Vec<Node>,
}

#[derive(Debug, PartialEq)]
struct Endless;

impl Ranges {
    fn new(room: u32) -> Self {
        let none = Node { next: NONE, prev: NONE, free_next: NONE, free_prev: NONE, offset: 0, size: 0 };
        let mut nodes = vec![none; CAPACITY];
        nodes[FIRST] = Node { next: FREE, free_next: FREE, ..none };
        nodes[LAST] = Node { prev: FREE, free_prev: FREE, ..none };
        nodes[FREE] = Node { next: LAST, prev: FIRST, free_next: LAST, free_prev: FIRST, offset: 0, size: room };
        Self { nodes }
    }

    /// The title's allocation from the front (`+0x2626830`) for node `n`,
    /// the case that leaves some of the free range. Like the title's, it
    /// does not look at whether `n` is in the list already.
    fn take(&mut self, n: usize, size: u32) -> bool {
        let mut f = self.nodes[FIRST].free_next;
        while f != LAST {
            if self.nodes[f].size > size {
                self.nodes[n].size = size;
                self.nodes[n].offset = self.nodes[f].offset;
                self.nodes[f].size -= size;
                self.nodes[f].offset += size;
                let prev = self.nodes[f].prev;
                self.nodes[n].prev = prev;
                self.nodes[prev].next = n;
                self.nodes[n].next = f;
                self.nodes[f].prev = n;
                return true;
            }
            f = self.nodes[f].free_next;
        }
        false
    }

    fn is_free(n: usize) -> bool {
        (FREE..FIRST).contains(&n)
    }

    /// The title's free (`+0xAD5100`) of node `n`, between two used
    /// neighbours: the walk back to the free range before it, bounded here.
    fn give(&mut self, n: usize) -> Result<(), Endless> {
        let Node { next, prev, offset, size, .. } = self.nodes[n];
        if size == 0 {
            return Ok(());
        }
        self.nodes[n].size = 0;
        self.nodes[n].next = NONE;
        self.nodes[n].prev = NONE;
        if Self::is_free(next) {
            // Merged into the free range after it.
            self.nodes[next].size += size;
            self.nodes[next].offset = offset;
            self.nodes[next].prev = prev;
            if prev != NONE {
                self.nodes[prev].next = next;
            }
            return Ok(());
        }
        let new = (FREE..FIRST).find(|&i| self.nodes[i].size == 0).expect("a spare node");
        self.nodes[new] = Node { next, prev, offset, size, ..self.nodes[new] };
        self.nodes[prev].next = new;
        self.nodes[next].prev = new;
        let mut before = prev;
        let mut steps = 0;
        while before < FREE {
            before = self.nodes[before].prev;
            steps += 1;
            if steps > 4 * CAPACITY {
                return Err(Endless);
            }
        }
        let after = self.nodes[before].free_next;
        self.nodes[new].free_prev = before;
        self.nodes[new].free_next = after;
        self.nodes[before].free_next = new;
        self.nodes[after].free_prev = new;
        Ok(())
    }

    /// Bytes of every range reachable from the first head: less than the
    /// whole room is lost for good.
    fn reachable(&self) -> Result<u32, Endless> {
        let (mut n, mut sum) = (self.nodes[FIRST].next, 0);
        for _ in 0..2 * CAPACITY {
            if n == LAST {
                return Ok(sum);
            }
            sum += self.nodes[n].size;
            n = self.nodes[n].next;
        }
        Err(Endless)
    }
}

const ROOM: u32 = 1000;
const WANTED: u32 = 64;
static RANGES: Mutex<Option<Ranges>> = Mutex::new(None);
/// How many threads passed the size test, and how long one waits for a
/// second: the window between the title's test and its lock, held open.
static PASSED: AtomicUsize = AtomicUsize::new(0);

fn ranges<R>(f: impl FnOnce(&mut Ranges) -> R) -> R {
    let mut r = RANGES.lock().unwrap_or_else(|e| e.into_inner());
    f(r.as_mut().expect("made by the test"))
}

/// The title's `slot_ensure` as it stands: the test, then the free and the
/// allocation, each in a lock section of its own (`ranges`).
extern "system" fn model_ensure(_object: usize, size: u32, slot: usize) -> usize {
    if ranges(|r| r.nodes[slot].size) < size {
        PASSED.fetch_add(1, Ordering::SeqCst);
        let until = Instant::now() + Duration::from_millis(200);
        while PASSED.load(Ordering::SeqCst) < 2 && Instant::now() < until {
            std::thread::yield_now();
        }
        // As the title's, idempotent on a slot with nothing (both threads here).
        if MEET.load(Ordering::SeqCst) {
            BOTH.wait();
        }
        ranges(|r| r.take(slot, size));
    }
    slot + 1
}
/// Makes both threads of the unguarded run take after both tested.
static MEET: AtomicBool = AtomicBool::new(false);
static BOTH: Barrier = Barrier::new(2);

/// A recursive lock's stand-in: owner and depth (the title's is recursive).
static OWNER: AtomicUsize = AtomicUsize::new(0);
static DEPTH: AtomicUsize = AtomicUsize::new(0);
thread_local!(static ME: u8 = const { 0 });

extern "system" fn model_lock(_at: usize) {
    let me = ME.with(|m| std::ptr::from_ref(m) as usize);
    while OWNER.load(Ordering::Acquire) != me
        && OWNER.compare_exchange(0, me, Ordering::AcqRel, Ordering::Relaxed).is_err()
    {
        std::thread::yield_now();
    }
    DEPTH.fetch_add(1, Ordering::Relaxed);
}

extern "system" fn model_unlock(_at: usize) {
    if DEPTH.fetch_sub(1, Ordering::Relaxed) == 1 {
        OWNER.store(0, Ordering::Release);
    }
}

/// Two used ranges around slot 3's, after two threads ask for it at once
/// through `ensure`; then slot 4's, which lies after it, is given back.
fn two_threads(ensure: extern "system" fn(usize, u32, usize) -> usize) -> (usize, Result<(), Endless>, Result<u32, Endless>) {
    *RANGES.lock().unwrap_or_else(|e| e.into_inner()) = Some(Ranges::new(ROOM));
    PASSED.store(0, Ordering::SeqCst);
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| assert_eq!(ensure(0, WANTED, 3), 4));
        }
    });
    ranges(|r| {
        assert!(r.take(4, WANTED) && r.take(5, WANTED));
        (PASSED.load(Ordering::SeqCst), r.give(4), r.reachable())
    })
}

#[test]
fn two_threads_on_one_slot_make_an_endless_list_and_under_the_lock_do_not() {
    let _one = alone();
    MEET.store(true, Ordering::SeqCst);
    let (passed, freed, _) = two_threads(model_ensure);
    MEET.store(false, Ordering::SeqCst);
    assert_eq!(passed, 2, "both pass the test");
    assert_eq!(freed, Err(Endless), "the walk back goes round the node that is its own neighbour");
    ranges(|r| assert_eq!(r.nodes[3].prev, 3));

    LOCK_OBJECT.store(1, Ordering::Release);
    LOCK.store(model_lock as *const () as usize, Ordering::Release);
    UNLOCK.store(model_unlock as *const () as usize, Ordering::Release);
    SLOT_ENSURE.store(model_ensure as *const () as usize, Ordering::Release);
    for _ in 0..3 {
        let (passed, freed, reachable) = two_threads(slot_ensure_locked);
        assert_eq!(passed, 1, "the second finds the slot large enough");
        assert_eq!((freed, reachable), (Ok(()), Ok(ROOM)), "nothing lost");
    }
    assert_eq!(DEPTH.load(Ordering::Relaxed), 0);
}

#[test]
fn the_unguarded_race_also_loses_a_range() {
    let mut r = Ranges::new(ROOM);
    assert!(r.take(3, WANTED) && r.take(3, WANTED));
    // Two ranges were cut from the free one and one node holds one of them.
    assert_eq!(r.nodes[FREE].size, ROOM - 2 * WANTED);
    assert_eq!(r.nodes[3].size, WANTED);
}

// ---- The record sets' sum ----

/// The title's size classes (`+0x4DA2FE0`); from 0x4FE1 a size is its own.
fn class(n: u32) -> u32 {
    const CLASSES: [u32; 27] = [
        0x8, 0x10, 0x20, 0x30, 0x38, 0x40, 0x50, 0x60, 0x80, 0xC0, 0x100, 0x1A0, 0x200, 0x260, 0x300, 0x400, 0x520,
        0x660, 0x800, 0xA30, 0xC00, 0x1000, 0x1800, 0x2000, 0x3000, 0x4000, 0x4FE0,
    ];
    CLASSES.into_iter().find(|&c| c >= n).unwrap_or(n)
}

/// The title's next capacity before the 16-bit store (`+0x4DA2FA0`).
fn grown(capacity: u32, need: u32) -> u32 {
    let twice = match capacity {
        0 => 0x100,
        1..=0x3FF => 2 * capacity,
        _ => 2 * (capacity + 0x100),
    };
    class(twice.max(need))
}

/// The title's `grow` for a set all of whose records are live (its
/// compaction then leaves it as it is), with the 16-bit stores.
fn grow_live(s: &mut Set, bytes: u32) {
    let need = u32::from(s.used) + bytes;
    if need > u32::from(s.capacity) {
        s.capacity = grown(s.capacity.into(), need) as u16;
    }
    s.used = need as u16;
}

#[test]
fn the_sum_wraps_at_1365_records_at_the_most_and_by_doubling_long_before() {
    assert_eq!(1365 * 48, 65_520);
    assert!(1365 * 48 <= u32::from(u16::MAX) && 1366 * 48 > u32::from(u16::MAX));

    // The least capacity whose growth passes 16 bits.
    assert!(grown(WRAPS_FROM - 1, 0) <= u32::from(u16::MAX));
    assert_eq!(grown(WRAPS_FROM, 0), 0x1_0000);

    // From an empty set, live records of 48 bytes: the 694th.
    let mut s = Set { records: 0, used: 0, capacity: 0 };
    let mut warned = None;
    let wrapped = loop {
        grow_live(&mut s, 48);
        match state(s, 48) {
            State::Wrapped => break s.records + 1,
            State::Near if warned.is_none() => warned = Some(s.records + 1),
            _ => {}
        }
        s.records += 1;
    };
    assert_eq!((warned, wrapped), (Some(598), 694));
    assert_eq!((s.used, s.capacity), (33_312, 0x600));
}

#[test]
fn a_set_is_judged_by_its_three_fields() {
    let set = |records, used, capacity| state(Set { records, used, capacity }, 0);
    assert_eq!(set(0, 0, 0), State::Fine);
    assert_eq!(set(10, 480, 0x200), State::Fine);
    assert_eq!(set(597, 0x6FFF, 0x8200), State::Fine);
    assert_eq!(set(597, 0x7000, 0x8200), State::Near);
    assert_eq!(set(1360, 65_280, 0xFF00), State::Near);
    assert_eq!(set(693, 33_312, 0x600), State::Wrapped);
    // Used itself wrapped, with a capacity that agrees with it.
    assert_eq!(set(1365, 32, 0x100), State::Wrapped);
}

/// The title also grows a set by another's bytes at once (`+0x4FB2170`,
/// `+0x504EAD0`) and adds the other's count after: all three fields then
/// agree, and only the bytes asked for tell.
#[test]
fn a_set_appended_to_a_small_one_wraps_and_is_told() {
    let mut s = Set { records: 1, used: 0x30, capacity: 0x100 };
    grow_live(&mut s, 0xFFE0);
    assert_eq!((s.used, s.capacity), (0x10, 0x10));
    assert_eq!(state(s, 0), State::Fine, "by the fields alone");
    assert_eq!(state(s, 0xFFE0), State::Wrapped);
    // One that fits is not.
    let mut s = Set { records: 1, used: 0x30, capacity: 0x100 };
    grow_live(&mut s, 0x1000);
    assert_eq!(state(s, 0x1000), State::Fine);
}

#[test]
fn reports_thin_out_and_stop() {
    let count = AtomicU32::new(0);
    let lines: Vec<u32> = (0..1000).filter_map(|_| report(&count)).collect();
    assert_eq!(lines, [1, 2, 4, 8, 16, 32, 64, 128, 256, 512]);
    assert_eq!((1..=1 << 20).filter(|&n| logged(n)).count(), LINES as usize);
    count.store(u32::MAX, Ordering::Relaxed);
    assert_eq!(report(&count), None);
    assert_eq!(count.load(Ordering::Relaxed), u32::MAX);
}

// ---- The bytes ----

/// The entries of the title's two functions, as the tables have them.
const ENSURE_ENTRY: &[u8] = &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28];
const GROW_ENTRY: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
const OBJECT_AT: usize = 0x800;

/// A page that stands in for the image, with small functions of ours behind
/// the same entries: `ensure` at 0x100 (returns r8), `grow` at 0x200 (stores
/// dx in the set's used bytes), a lock at 0x300 and an unlock at 0x340 that
/// count at the object's +0x10 and, the lock, all its calls at +0x14.
fn image() -> &'static mut [u8] {
    // SAFETY: a fresh page, never freed.
    let page = unsafe {
        let p = VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
        assert!(!p.is_null());
        std::slice::from_raw_parts_mut(p.cast::<u8>(), 0x1000)
    };
    let mut put = |at: usize, code: &[&[u8]]| {
        let code = code.concat();
        page[at..at + code.len()].copy_from_slice(&code);
    };
    // mov rax, r8; add rsp, 28h; pop rbx, rbp, rdi, rsi; ret.
    put(0x100, &[ENSURE_ENTRY, &[0x4C, 0x89, 0xC0, 0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5D, 0x5F, 0x5E, 0xC3]]);
    // mov [rcx+26h], dx; mov eax, 7; pop rbx, rbp, rdi, rsi, r14; ret.
    put(0x200, &[GROW_ENTRY, &[0x66, 0x89, 0x51, 0x26, 0xB8, 7, 0, 0, 0, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5E, 0xC3]]);
    // inc dword [rcx+10h]; inc dword [rcx+14h]; ret.
    put(0x300, &[&[0xFF, 0x41, 0x10, 0xFF, 0x41, 0x14, 0xC3]]);
    // dec dword [rcx+10h]; ret.
    put(0x340, &[&[0xFF, 0x49, 0x10, 0xC3]]);
    page
}

const ALLOCATOR: RangeAllocator = RangeAllocator {
    slot_ensure: Function { rva: 0x100, entry: ENSURE_ENTRY, rip_relative: &[] },
    lock_object: OBJECT_AT,
    lock: 0x300,
    unlock: 0x340,
    sites: &[Site { rva: 0x300, bytes: &[0xFF, 0x41, 0x10] }, Site { rva: 0x340, bytes: &[0xFF, 0x49, 0x10] }],
};
const SETS: RecordSets = RecordSets {
    grow: Function { rva: 0x200, entry: GROW_ENTRY, rip_relative: &[] },
    sites: &[Site { rva: 0x206, bytes: &[0x66, 0x89, 0x51, 0x26] }],
};

#[test]
fn off_or_on_other_bytes_not_one_byte_changes() {
    let _one = alone();
    let image = image();
    let base = image.as_ptr() as usize;
    let before = image.to_vec();
    // SAFETY: the page above; nothing runs in it.
    unsafe {
        assert!(!race_fix(false, Some(&ALLOCATOR), base) && !watch(false, Some(&SETS), base));
        assert!(!race_fix(true, None, base) && !watch(true, None, base));
        assert!(*image == before[..]);
        // A site's byte, then an entry's.
        for (allocator_at, sets_at) in [(0x341, 0x209), (0x107, 0x205)] {
            image[allocator_at] ^= 1;
            image[sets_at] ^= 1;
            let other = image.to_vec();
            assert!(!race_fix(true, Some(&ALLOCATOR), base) && !watch(true, Some(&SETS), base));
            assert!(*image == other[..]);
            image[allocator_at] ^= 1;
            image[sets_at] ^= 1;
        }
    }
    // Another build has no table, and unset switches place nothing at an address that is no image.
    assert!(larp_game::hooks::hooks("00").is_none());
    if std::env::var_os(RACE_FIX).is_none() && std::env::var_os(WATCH).is_none() {
        install(RETAIL, 0);
    }
}

#[test]
fn placed_both_run_the_function_as_it_was() {
    let _one = alone();
    let image = image();
    let base = image.as_ptr() as usize;
    // SAFETY: the page above, its functions with the signatures they are called by.
    unsafe {
        assert!(race_fix(true, Some(&ALLOCATOR), base) && watch(true, Some(&SETS), base));
        let ensure: extern "system" fn(usize, u32, usize) -> usize = std::mem::transmute(base + 0x100);
        assert_eq!(ensure(1, 2, 0x1234_5678_9ABC), 0x1234_5678_9ABC);
        let count = |at: usize| ((base + OBJECT_AT + at) as *const u32).read_volatile();
        assert_eq!((count(0x10), count(0x14)), (0, 1), "locked once and given back");

        let grow: extern "system" fn(*const u8, u32) -> u64 = std::mem::transmute(base + 0x200);
        let mut set = [0u8; 0x30];
        set[0x28..0x2A].copy_from_slice(&0x8200u16.to_le_bytes());
        let (nears, wraps) = (NEARS.load(Ordering::Relaxed), WRAPS.load(Ordering::Relaxed));
        for used in [0x100u16, 0x7000, 0x8201] {
            let mut expected = set;
            expected[0x26..0x28].copy_from_slice(&used.to_le_bytes());
            assert_eq!(grow(set.as_mut_ptr(), used.into()), 7);
            assert_eq!(set, expected, "the watch writes nothing");
        }
        assert_eq!((NEARS.load(Ordering::Relaxed) - nears, WRAPS.load(Ordering::Relaxed) - wraps), (1, 1));
    }
}

/// The tables against the title itself, read only:
/// `LARP_TEST_TITLE_EXE=<path>` and `--ignored`.
#[test]
#[ignore = "reads the player's own executable"]
fn the_tables_are_the_executables() {
    let path = std::env::var("LARP_TEST_TITLE_EXE").expect("LARP_TEST_TITLE_EXE");
    let file = std::fs::read(path).expect("the executable");
    assert_eq!(blake3::hash(&file).to_hex().as_str(), RETAIL);
    let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let half = |at: usize| usize::from(u16::from_le_bytes(file[at..at + 2].try_into().unwrap()));
    let pe = word(0x3C);
    let sections = pe + 24 + half(pe + 20);
    let at = |rva: usize| {
        (0..half(pe + 6))
            .map(|i| sections + 40 * i)
            .find(|s| (word(s + 12)..word(s + 12) + word(s + 16)).contains(&rva))
            .map(|s| rva - word(s + 12) + word(s + 20))
            .expect("in a section")
    };
    let h = larp_game::hooks::hooks(RETAIL).expect("the build");
    let (a, r) = (h.range_allocator.expect("a table"), h.record_sets.expect("a table"));
    for (rva, bytes) in (a.sites.iter().chain(r.sites).map(|s| (s.rva, s.bytes)))
        .chain([a.slot_ensure, r.grow].map(|f| (f.rva, f.entry)))
    {
        assert_eq!(&file[at(rva)..at(rva) + bytes.len()], bytes, "title+{rva:#x}");
    }
}
