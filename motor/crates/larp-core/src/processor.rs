//! The host's processor: its brand and generation, its cores by kind, which
//! of them share the larger cache, and what the layer chooses from that.
//!
//! What is told apart:
//! - an Intel hybrid's performance cores (the highest efficiency class), its
//!   efficient cores (a lower class) and its low-power ones, on the
//!   processor's other die with no third-level cache over them;
//! - an AMD processor of two core blocks (CCDs), and which block has the
//!   larger third-level cache (a Ryzen X3D of 12 or 16 cores);
//! - whether a core has two hardware threads.
//!
//! The choices ([`Processor::best`], [`Processor::background`]) are pure:
//! the tests give them made-up processors. Only [`this`] and the functions
//! after it ask Windows.
//!
//! Processors in more than one group (over 64 hardware threads) are not
//! described: a thread's mask names processors of one group only.
//!
//! Written for FAVELA. The ideas are of skuza-oss/vodka 0.9.0 (work kept off
//! the frame's cores on a hybrid), larp-more-better (a core with no
//! third-level cache is a low-power one; the fourteen threads a block needs)
//! and Victory Bogdy (a block's cache read with the cores under it); see
//! CREDITOS.md.

use std::ffi::c_void;
use std::sync::OnceLock;

/// The hardware threads the console gives a title: what a part of the host's
/// processor needs for the title to be kept on it.
pub const CONSOLE_THREADS: u32 = 14;

/// Who made the processor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Brand {
    Intel,
    Amd,
    /// Another, or one the host would not name.
    #[default]
    Other,
}

/// A core: its efficiency class (higher is faster) and its hardware threads,
/// as a mask of the group's processors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Core {
    pub class: u8,
    pub threads: u64,
}

/// A third-level cache: its bytes and the hardware threads under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cache {
    pub size: u64,
    pub threads: u64,
}

/// The two blocks of a processor whose third-level caches differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitCache {
    pub big: u64,
    pub small: u64,
}

/// Where the title runs best ([`Processor::best`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Best {
    /// On these threads: the block with the larger cache.
    Block(u64),
    /// On these threads: all but the low-power cores'.
    Without(u64),
    /// Anywhere: nothing to choose, or nothing known to be better.
    Free,
}

/// The threads work the frame does not wait for may be kept on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Background {
    pub threads: u64,
    /// Whether that is done unless the user says otherwise.
    pub by_default: bool,
}

/// A processor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Processor {
    pub brand: Brand,
    pub family: u32,
    pub model: u32,
    pub name: String,
    pub cores: Vec<Core>,
    /// Third-level caches.
    pub l3: Vec<Cache>,
}

/// The performance threads a hybrid needs before background work is kept off
/// them by default (six cores of two), and the efficient cores it needs to
/// take that work without holding it up.
const BACKGROUND_FAST_THREADS: u32 = 12;
const BACKGROUND_EFFICIENT: u32 = 8;
/// The least of each for it to be done when asked for.
const BACKGROUND_LEAST: u32 = 4;

impl Processor {
    /// Every hardware thread.
    pub fn threads(&self) -> u64 {
        self.cores.iter().fold(0, |all, core| all | core.threads)
    }

    /// An Intel processor's low-power cores: those with no third-level cache
    /// over them, where others have one. None where no core is told to have
    /// one (a virtual machine).
    pub fn low_power(&self) -> u64 {
        let under = self.l3.iter().fold(0, |all, cache| all | cache.threads);
        if self.brand != Brand::Intel || self.threads() & under == 0 {
            return 0;
        }
        self.cores.iter().filter(|core| core.threads & under == 0).fold(0, |all, core| all | core.threads)
    }

    /// The highest class among the cores that are not low-power ones.
    fn fastest(&self) -> Option<u8> {
        let low = self.low_power();
        self.cores.iter().filter(|core| core.threads & low == 0).map(|core| core.class).max()
    }

    /// The fastest cores: a hybrid's performance cores, every core of another.
    pub fn fast(&self) -> u64 {
        let (low, fastest) = (self.low_power(), self.fastest());
        self.cores
            .iter()
            .filter(|core| core.threads & low == 0 && Some(core.class) == fastest)
            .fold(0, |all, core| all | core.threads)
    }

    /// A hybrid's efficient cores, low-power ones left out.
    pub fn efficient(&self) -> u64 {
        self.threads() & !self.fast() & !self.low_power()
    }

    /// Whether it has cores of more than one kind.
    pub fn hybrid(&self) -> bool {
        self.fast() != self.threads()
    }

    /// Whether a fast core has two hardware threads.
    pub fn smt(&self) -> bool {
        let fast = self.fast();
        self.cores.iter().any(|core| (core.threads & fast).count_ones() > 1)
    }

    /// An AMD processor's two core blocks where one has the larger cache:
    /// exactly two third-level caches, of different sizes, that share no
    /// thread and leave no fast core out.
    pub fn split_cache(&self) -> Option<SplitCache> {
        let &[a, b] = self.l3.as_slice() else { return None };
        if self.brand != Brand::Amd || a.size == b.size || a.size == 0 || b.size == 0 || a.threads & b.threads != 0 {
            return None;
        }
        let (big, small) = if a.size > b.size { (a.threads, b.threads) } else { (b.threads, a.threads) };
        (big != 0 && small != 0 && self.threads() & !(big | small) == 0).then_some(SplitCache { big, small })
    }

    /// Where the title runs best. A part is chosen only where it has the
    /// console's [`CONSOLE_THREADS`]: with fewer, the title's threads wait
    /// for one another while the rest of the processor idles (a 7900X3D's
    /// larger block has twelve). Performance cores alone are never chosen on
    /// a hybrid: that froze the title for 2.5 s at a time on eight of them.
    pub fn best(&self) -> Best {
        if let Some(split) = self.split_cache()
            && split.big.count_ones() >= CONSOLE_THREADS
        {
            return Best::Block(split.big);
        }
        let low = self.low_power();
        let rest = self.threads() & !low;
        if low != 0 && rest.count_ones() >= CONSOLE_THREADS {
            return Best::Without(rest);
        }
        Best::Free
    }

    /// Where work the frame does not wait for may be kept: a hybrid's
    /// efficient cores, or an X3D's block without the larger cache while the
    /// title is on the other.
    ///
    /// By default only on an Intel hybrid whose performance cores have two
    /// threads each and are enough for the title. Without the second thread
    /// (Core Ultra 200) the title's own threads run on the efficient cores
    /// too, and the work would be put where they are.
    pub fn background(&self) -> Option<Background> {
        if let (Some(split), Best::Block(_)) = (self.split_cache(), self.best()) {
            return Some(Background { threads: split.small, by_default: false });
        }
        let (fast, efficient) = (self.fast().count_ones(), self.efficient().count_ones());
        if self.brand != Brand::Intel || fast < BACKGROUND_LEAST || efficient < BACKGROUND_LEAST {
            return None;
        }
        let by_default = self.smt() && fast >= BACKGROUND_FAST_THREADS && efficient >= BACKGROUND_EFFICIENT;
        Some(Background { threads: self.efficient(), by_default })
    }

    /// The one processor whose defaults stay as they were until measured:
    /// the Core Ultra 9 290HX Plus of the PC this project is measured on.
    /// What an A/B there shows takes it off. By its name, not by its model
    /// alone (22/12): that is every Core Ultra 200S and 200HX, which went
    /// without what the other Intels get.
    pub fn awaits_measure(&self) -> bool {
        self.brand == Brand::Intel && self.family == 6 && self.model == 0xC6 && self.name.contains("290HX")
    }

    /// The name of its generation, where known.
    pub fn generation(&self) -> &'static str {
        match (self.brand, self.family, self.model) {
            (Brand::Intel, 6, 0x9E | 0x8E | 0xA5 | 0xA6) => "Core 7th to 10th (Kaby, Coffee or Comet Lake)",
            (Brand::Intel, 6, 0x7D | 0x7E | 0x8C | 0x8D | 0xA7) => "Core 10th or 11th (Ice, Tiger or Rocket Lake)",
            (Brand::Intel, 6, 0x97 | 0x9A) => "Core 12th (Alder Lake)",
            (Brand::Intel, 6, 0xB7 | 0xBA | 0xBF) => "Core 13th or 14th (Raptor Lake)",
            (Brand::Intel, 6, 0xAA | 0xAC) => "Core Ultra 100 (Meteor Lake)",
            (Brand::Intel, 6, 0xBD) => "Core Ultra 200V (Lunar Lake)",
            (Brand::Intel, 6, 0xB5 | 0xC5 | 0xC6) => "Core Ultra 200 (Arrow Lake)",
            (Brand::Intel, 6, 0xCC) => "Core Ultra 300 (Panther Lake)",
            (Brand::Amd, 0x17, 0..=0x2F) => "Zen or Zen+",
            (Brand::Amd, 0x17, _) => "Zen 2",
            (Brand::Amd, 0x19, 0x10..=0x1F | 0x60..=0xAF) => "Zen 4",
            (Brand::Amd, 0x19, _) => "Zen 3",
            (Brand::Amd, 0x1A, _) => "Zen 5 or newer",
            _ => "unknown",
        }
    }

    /// It in one line, for the log.
    pub fn described(&self) -> String {
        let of = |mask: u64| self.cores.iter().filter(|core| core.threads & mask != 0).count();
        let cores = if self.hybrid() {
            format!(
                "{} cores ({} performance, {} efficient, {} low-power)",
                self.cores.len(),
                of(self.fast()),
                of(self.efficient()),
                of(self.low_power())
            )
        } else {
            format!("{} cores", self.cores.len())
        };
        let caches: Vec<String> = self
            .l3
            .iter()
            .map(|cache| format!("{} MB over {} threads", cache.size >> 20, cache.threads.count_ones()))
            .collect();
        format!(
            "{} [{:?}, {}, family {:#x} model {:#x}]: {cores}, {} threads{}; L3: {}",
            if self.name.is_empty() { "unnamed" } else { &self.name },
            self.brand,
            self.generation(),
            self.family,
            self.model,
            self.threads().count_ones(),
            if self.smt() { ", two a core" } else { "" },
            if caches.is_empty() { "not told".to_owned() } else { caches.join(", ") }
        )
    }
}

/// Whether a processor of `threads` usable hardware threads is one where the
/// title's threads outnumber them by far (the 6-core, 12-thread class and
/// below).
pub fn few(threads: usize) -> bool {
    threads <= 12
}

/// The brand a vendor string of CPUID leaf 0 names.
fn brand_of(vendor: &[u8]) -> Brand {
    match vendor {
        b"GenuineIntel" => Brand::Intel,
        b"AuthenticAMD" => Brand::Amd,
        _ => Brand::Other,
    }
}

/// The family and model in EAX of CPUID leaf 1.
fn signature(eax: u32) -> (u32, u32) {
    let base = eax >> 8 & 0xF;
    let family = if base == 0xF { base + (eax >> 20 & 0xFF) } else { base };
    let model = eax >> 4 & 0xF | if matches!(base, 6 | 0xF) { (eax >> 16 & 0xF) << 4 } else { 0 };
    (family, model)
}

/// The `n` bytes of `bytes` at `at` as a number.
fn number(bytes: &[u8], at: usize, n: usize) -> u64 {
    bytes[at..at + n].iter().rev().fold(0u64, |v, &b| v << 8 | u64::from(b))
}

/// The records in `bytes`, each with its size at `size_at`; `None` for a
/// malformed one.
fn records(bytes: &[u8], size_at: usize) -> Option<Vec<&[u8]>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = number(bytes, at + size_at, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return None;
        }
        found.push(&bytes[at..at + size]);
        at += size;
    }
    Some(found)
}

/// `RelationProcessorCore` and `RelationCache`.
const CORE: u32 = 0;
const CACHE: u32 = 2;

/// The cores in what `GetLogicalProcessorInformationEx(RelationProcessorCore)`
/// writes; `None` with more than one processor group.
fn cores_in(bytes: &[u8]) -> Option<Vec<Core>> {
    let mut cores = Vec::new();
    // Relationship and size, flags, efficiency class at 9, the group count at
    // 30, the group's mask at 32 and its number at 40.
    for record in records(bytes, 4)?.into_iter().filter(|r| number(r, 0, 4) == u64::from(CORE)) {
        if record.len() < 48 || number(record, 30, 2) != 1 || number(record, 40, 2) != 0 {
            return None;
        }
        cores.push(Core { class: record[9], threads: number(record, 32, 8) });
    }
    (!cores.is_empty()).then_some(cores)
}

/// The third-level caches in what the same call writes for `RelationCache`.
fn caches_in(bytes: &[u8]) -> Vec<Cache> {
    // The level at 8, the size at 12, the group count at 38 (0 on a Windows
    // that has only one), the mask at 40 and its group at 48.
    let mut caches: Vec<Cache> = records(bytes, 4)
        .unwrap_or_default()
        .into_iter()
        .filter(|r| number(r, 0, 4) == u64::from(CACHE) && r.len() >= 56 && r[8] == 3)
        .filter(|r| number(r, 38, 2) <= 1 && number(r, 48, 2) == 0)
        .map(|r| Cache { size: number(r, 12, 4), threads: number(r, 40, 8) })
        .collect();
    caches.sort_unstable_by_key(|cache| cache.threads.trailing_zeros());
    caches.dedup();
    caches
}

/// Each processor of group 0 and its CPU set's id, in what
/// `GetSystemCpuSetInformation` writes (`Size` at 0, `Type` at 4, `Id` at 8,
/// `Group` at 12, `LogicalProcessorIndex` at 14).
fn sets_in(bytes: &[u8]) -> Vec<(u8, u32)> {
    records(bytes, 0)
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.len() >= 19 && number(r, 4, 4) == 0 && number(r, 12, 2) == 0)
        .map(|r| (r[14], number(r, 8, 4) as u32))
        .collect()
}

/// The ids in `sets` of the processors in `mask`.
fn ids_in(sets: &[(u8, u32)], mask: u64) -> Vec<u32> {
    sets.iter().filter(|(processor, _)| *processor < 64 && mask >> processor & 1 == 1).map(|&(_, id)| id).collect()
}

#[cfg(windows)]
mod host {
    use super::*;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentThread() -> *mut c_void;
        fn GetModuleHandleA(name: *const u8) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
        fn GetProcessAffinityMask(process: *mut c_void, process_mask: *mut usize, system_mask: *mut usize) -> i32;
        fn GetLogicalProcessorInformationEx(relation: u32, buffer: *mut u8, length: *mut u32) -> i32;
    }

    // Looked up at run time: Wine has not all of them, and a missing import
    // ends the process as it loads.
    type SystemSets = unsafe extern "system" fn(*mut u8, u32, *mut u32, *mut c_void, u32) -> i32;
    type SelectThread = unsafe extern "system" fn(*mut c_void, *const u32, u32) -> i32;
    type GetProcess = unsafe extern "system" fn(*mut c_void, *mut u32, u32, *mut u32) -> i32;

    struct Calls {
        system: Option<SystemSets>,
        thread: Option<SelectThread>,
        process: Option<SelectThread>,
        process_now: Option<GetProcess>,
    }

    fn calls() -> &'static Calls {
        static CALLS: OnceLock<Calls> = OnceLock::new();
        CALLS.get_or_init(|| {
            // SAFETY: a module always loaded, names that end in 0, and each
            // address taken as the documented function of that name.
            unsafe {
                let kernel = GetModuleHandleA(c"kernel32.dll".as_ptr().cast());
                let find = |name: &std::ffi::CStr| {
                    let at = GetProcAddress(kernel, name.as_ptr().cast());
                    (!at.is_null()).then_some(at)
                };
                Calls {
                    system: find(c"GetSystemCpuSetInformation").map(|at| std::mem::transmute::<*const c_void, SystemSets>(at)),
                    thread: find(c"SetThreadSelectedCpuSets").map(|at| std::mem::transmute::<*const c_void, SelectThread>(at)),
                    process: find(c"SetProcessDefaultCpuSets").map(|at| std::mem::transmute::<*const c_void, SelectThread>(at)),
                    process_now: find(c"GetProcessDefaultCpuSets").map(|at| std::mem::transmute::<*const c_void, GetProcess>(at)),
                }
            }
        })
    }

    /// Calls `write` for its length and again for its bytes.
    fn written(mut write: impl FnMut(*mut u8, &mut u32) -> i32) -> Option<Vec<u8>> {
        let mut length = 0u32;
        write(std::ptr::null_mut(), &mut length);
        if length == 0 || length > 1 << 20 {
            return None;
        }
        // (In 8-byte words: the records hold 8-byte masks.)
        let mut words = vec![0u64; (length as usize).div_ceil(8)];
        if write(words.as_mut_ptr().cast(), &mut length) == 0 {
            return None;
        }
        Some(words.iter().flat_map(|w| w.to_le_bytes()).take(length as usize).collect())
    }

    fn described(relation: u32) -> Option<Vec<u8>> {
        // SAFETY: a buffer of the length given with it, or none for the length.
        written(|buffer, length| unsafe { GetLogicalProcessorInformationEx(relation, buffer, length) })
    }

    pub(super) fn read() -> Option<Processor> {
        let cores = cores_in(&described(CORE)?)?;
        let l3 = caches_in(&described(CACHE).unwrap_or_default());
        let mut processor = Processor { cores, l3, ..Processor::default() };
        #[cfg(target_arch = "x86_64")]
        {
            use std::arch::x86_64::__cpuid;
            let vendor = __cpuid(0);
            let bytes: Vec<u8> = [vendor.ebx, vendor.edx, vendor.ecx].iter().flat_map(|r| r.to_le_bytes()).collect();
            processor.brand = brand_of(&bytes);
            (processor.family, processor.model) = signature(__cpuid(1).eax);
            if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
                let name: Vec<u8> = (0x8000_0002..=0x8000_0004u32)
                    .map(__cpuid_leaf)
                    .flat_map(|r| r.into_iter().flat_map(u32::to_le_bytes))
                    .take_while(|&b| b != 0)
                    .collect();
                processor.name = String::from_utf8_lossy(&name).trim().to_owned();
            }
        }
        Some(processor)
    }

    #[cfg(target_arch = "x86_64")]
    fn __cpuid_leaf(leaf: u32) -> [u32; 4] {
        let r = std::arch::x86_64::__cpuid(leaf);
        [r.eax, r.ebx, r.ecx, r.edx]
    }

    pub(super) fn masks() -> Option<(u64, u64)> {
        let (mut process, mut system) = (0usize, 0usize);
        // SAFETY: our own pseudo handle and two masks to write.
        let ok = unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process, &mut system) } != 0;
        (ok && process != 0).then_some((process as u64, system as u64))
    }

    pub(super) fn process_sets() -> Vec<u32> {
        let Some(get) = calls().process_now else { return Vec::new() };
        let mut count = 0u32;
        // SAFETY: our own pseudo handle; no buffer, only the count asked.
        unsafe { get(GetCurrentProcess(), std::ptr::null_mut(), 0, &mut count) };
        let mut ids = vec![0u32; count as usize];
        if count == 0 {
            return ids;
        }
        // SAFETY: a buffer of the length given with it.
        let ok = unsafe { get(GetCurrentProcess(), ids.as_mut_ptr(), count, &mut count) } != 0;
        ids.truncate(if ok { count as usize } else { 0 });
        ids
    }

    pub(super) fn sets() -> &'static [(u8, u32)] {
        static SETS: OnceLock<Vec<(u8, u32)>> = OnceLock::new();
        SETS.get_or_init(|| {
            let Some(get) = calls().system else { return Vec::new() };
            let mut held = 0u32;
            // SAFETY: a buffer of the length given with it, or none.
            let bytes = written(|buffer, length| {
                let ok = unsafe { get(buffer, held, length, std::ptr::null_mut(), 0) };
                held = *length;
                ok
            });
            sets_in(&bytes.unwrap_or_default())
        })
    }

    pub(super) fn keep(thread: Option<*mut c_void>, ids: &[u32]) -> bool {
        let Some(set) = calls().thread else { return false };
        let list = if ids.is_empty() { std::ptr::null() } else { ids.as_ptr() };
        // SAFETY: a thread of ours (the caller's word) and a list of its length.
        unsafe { set(thread.unwrap_or_else(|| GetCurrentThread()), list, ids.len() as u32) != 0 }
    }

    pub(super) fn prefer(ids: &[u32]) -> bool {
        let Some(set) = calls().process else { return false };
        let list = if ids.is_empty() { std::ptr::null() } else { ids.as_ptr() };
        // SAFETY: our own process's pseudo handle and a list of its length.
        unsafe { set(GetCurrentProcess(), list, ids.len() as u32) != 0 }
    }
}

/// The host's processor, read once; `None` where Windows would not describe
/// it or it has more than one processor group.
pub fn this() -> Option<&'static Processor> {
    static THIS: OnceLock<Option<Processor>> = OnceLock::new();
    THIS.get_or_init(|| {
        #[cfg(windows)]
        let read = host::read();
        #[cfg(not(windows))]
        let read = None;
        read
    })
    .as_ref()
}

/// The hardware threads this process may use.
pub fn allowed() -> Option<u64> {
    #[cfg(windows)]
    let masks = host::masks();
    #[cfg(not(windows))]
    let masks: Option<(u64, u64)> = None;
    masks.map(|(process, _)| process)
}

/// How many hardware threads this process may use.
pub fn usable() -> usize {
    allowed().map_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()), |mask| mask.count_ones() as usize)
}

/// Whether someone chose this process's processors before it started (the
/// player, or a program of theirs): a narrower affinity than the system's,
/// or CPU sets of its own. Read once, before the layer sets any. What was
/// chosen is not chosen over.
pub fn chosen_outside() -> bool {
    static CHOSEN: OnceLock<bool> = OnceLock::new();
    *CHOSEN.get_or_init(|| {
        #[cfg(windows)]
        let chosen = host::masks().is_some_and(|(process, system)| process != system) || !host::process_sets().is_empty();
        #[cfg(not(windows))]
        let chosen = false;
        chosen
    })
}

/// The CPU sets of the processors in `mask`; empty where Windows names none.
pub fn cpu_sets(mask: u64) -> Vec<u32> {
    #[cfg(windows)]
    return ids_in(host::sets(), mask);
    #[cfg(not(windows))]
    return ids_in(&[], mask);
}

/// Keeps the calling thread on the CPU sets `ids` (none: on the process's
/// again): a preference, not an affinity. Whether Windows took it.
pub fn keep_this_thread_on(ids: &[u32]) -> bool {
    #[cfg(windows)]
    return host::keep(None, ids);
    #[cfg(not(windows))]
    return ids.is_empty() && false;
}

/// [`keep_this_thread_on`] for another thread.
///
/// # Safety
/// `thread` is a live handle to a thread of this process with the right to
/// set its (limited) information.
pub unsafe fn keep_thread_on(thread: *mut c_void, ids: &[u32]) -> bool {
    #[cfg(windows)]
    return host::keep(Some(thread), ids);
    #[cfg(not(windows))]
    return !thread.is_null() && ids.is_empty() && false;
}

/// The CPU sets this process prefers now; empty for every one.
pub fn preferred_for_process() -> Vec<u32> {
    #[cfg(windows)]
    return host::process_sets();
    #[cfg(not(windows))]
    return Vec::new();
}

/// Has every thread of this process with no CPU sets of its own prefer
/// `ids`. Whether Windows took it.
pub fn prefer_for_process(ids: &[u32]) -> bool {
    // Before: what was there is what was chosen outside.
    chosen_outside();
    #[cfg(windows)]
    return host::prefer(ids);
    #[cfg(not(windows))]
    return ids.is_empty() && false;
}

/// Made-up processors, for the tests of this crate and of those that choose
/// by [`Processor`].
#[doc(hidden)]
pub mod simulated {
    use super::{Brand, Cache, Core, Processor};

    fn mask(from: u32, count: u32) -> u64 {
        (0..count).fold(0, |all, k| all | 1 << (from + k))
    }

    /// `count` cores of `each` threads and class `class`, from thread `from`.
    fn cores(from: u32, count: u32, each: u32, class: u8) -> Vec<Core> {
        (0..count).map(|k| Core { class, threads: mask(from + k * each, each) }).collect()
    }

    fn amd(name: &str, family: u32, model: u32, blocks: &[(u32, u64)]) -> Processor {
        let (mut all, mut l3, mut from) = (Vec::new(), Vec::new(), 0);
        for &(count, mb) in blocks {
            all.extend(cores(from, count, 2, 0));
            l3.push(Cache { size: mb << 20, threads: mask(from, count * 2) });
            from += count * 2;
        }
        Processor { brand: Brand::Amd, family, model, name: name.into(), cores: all, l3 }
    }

    /// An Intel processor of `p` performance cores of `each` threads, `e`
    /// efficient ones under the same cache and `low` with none.
    fn intel(name: &str, model: u32, p: u32, each: u32, e: u32, low: u32, mb: u64) -> Processor {
        let hybrid = u8::from(e + low > 0);
        let mut all = cores(0, p, each, hybrid);
        all.extend(cores(p * each, e, 1, 0));
        all.extend(cores(p * each + e, low, 1, 0));
        let l3 = vec![Cache { size: mb << 20, threads: mask(0, p * each + e) }];
        Processor { brand: Brand::Intel, family: 6, model, name: name.into(), cores: all, l3 }
    }

    pub fn ryzen_7950x3d() -> Processor {
        amd("AMD Ryzen 9 7950X3D", 0x19, 0x61, &[(8, 96), (8, 32)])
    }

    /// The larger cache on the second block, as no Ryzen sold has it.
    pub fn x3d_second_block() -> Processor {
        amd("AMD Ryzen 9 9950X3D", 0x1A, 0x44, &[(8, 32), (8, 96)])
    }

    pub fn ryzen_7900x3d() -> Processor {
        amd("AMD Ryzen 9 7900X3D", 0x19, 0x61, &[(6, 96), (6, 32)])
    }

    pub fn ryzen_9950x() -> Processor {
        amd("AMD Ryzen 9 9950X", 0x1A, 0x44, &[(8, 32), (8, 32)])
    }

    pub fn ryzen_9800x3d() -> Processor {
        amd("AMD Ryzen 7 9800X3D", 0x1A, 0x44, &[(8, 96)])
    }

    pub fn ryzen_7600() -> Processor {
        amd("AMD Ryzen 5 7600", 0x19, 0x61, &[(6, 32)])
    }

    /// Four Zen 5 and eight Zen 5c cores: two caches of different sizes, and
    /// no X3D.
    pub fn ryzen_ai_9_370() -> Processor {
        amd("AMD Ryzen AI 9 HX 370", 0x1A, 0x24, &[(4, 16), (8, 8)])
    }

    pub fn core_14900k() -> Processor {
        intel("Intel Core i9-14900K", 0xB7, 8, 2, 16, 0, 36)
    }

    pub fn core_13600k() -> Processor {
        intel("Intel Core i5-13600K", 0xB7, 6, 2, 8, 0, 24)
    }

    pub fn core_12700k() -> Processor {
        intel("Intel Core i7-12700K", 0x97, 8, 2, 4, 0, 25)
    }

    pub fn core_12400f() -> Processor {
        intel("Intel Core i5-12400F", 0x97, 6, 2, 0, 0, 18)
    }

    pub fn core_12100f() -> Processor {
        intel("Intel Core i3-12100F", 0x97, 4, 2, 0, 0, 12)
    }

    pub fn core_ultra_155h() -> Processor {
        intel("Intel Core Ultra 7 155H", 0xAA, 6, 2, 8, 2, 24)
    }

    pub fn core_ultra_258v() -> Processor {
        intel("Intel Core Ultra 7 258V", 0xBD, 4, 1, 0, 4, 12)
    }

    /// The owner's generation, on a desktop.
    pub fn core_ultra_285k() -> Processor {
        intel("Intel(R) Core(TM) Ultra 9 285K", 0xC6, 8, 1, 16, 0, 36)
    }

    /// The PC this project is measured on: eight performance cores among
    /// sixteen efficient ones, numbered as Windows numbers them there, one
    /// thread each, one cache over them all.
    pub fn owner() -> Processor {
        const FAST: [u32; 8] = [0, 1, 10, 11, 12, 13, 22, 23];
        let cores = (0..24).map(|k| Core { class: u8::from(FAST.contains(&k)), threads: 1 << k }).collect();
        Processor {
            brand: Brand::Intel,
            family: 6,
            model: 0xC6,
            name: "Intel Core Ultra 9 290HX Plus".into(),
            cores,
            l3: vec![Cache { size: 36 << 20, threads: 0xFF_FFFF }],
        }
    }

    /// Every one above.
    pub fn all() -> Vec<Processor> {
        vec![
            ryzen_7950x3d(),
            x3d_second_block(),
            ryzen_7900x3d(),
            ryzen_9950x(),
            ryzen_9800x3d(),
            ryzen_7600(),
            ryzen_ai_9_370(),
            core_14900k(),
            core_13600k(),
            core_12700k(),
            core_12400f(),
            core_12100f(),
            core_ultra_155h(),
            core_ultra_258v(),
            core_ultra_285k(),
            owner(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signature_gives_family_and_model() {
        // As the processors answer: 7950X3D, 14900K, 5600X, 9950X.
        assert_eq!(signature(0x00A6_0F12), (0x19, 0x61));
        assert_eq!(signature(0x000B_0671), (6, 0xB7));
        assert_eq!(signature(0x00A2_0F10), (0x19, 0x21));
        assert_eq!(signature(0x00B4_0F40), (0x1A, 0x44));
        assert_eq!(brand_of(b"GenuineIntel"), Brand::Intel);
        assert_eq!(brand_of(b"AuthenticAMD"), Brand::Amd);
        assert_eq!(brand_of(b"KVMKVMKVM\0\0\0"), Brand::Other);
    }

    #[test]
    fn cores_are_told_apart_by_kind() {
        let kinds = |p: &Processor| {
            [p.fast(), p.efficient(), p.low_power()].map(|m| m.count_ones())
        };
        assert_eq!(kinds(&simulated::core_14900k()), [16, 16, 0]);
        assert_eq!(kinds(&simulated::core_12400f()), [12, 0, 0]);
        assert_eq!(kinds(&simulated::core_ultra_155h()), [12, 8, 2]);
        assert_eq!(kinds(&simulated::core_ultra_258v()), [4, 0, 4]);
        assert_eq!(kinds(&simulated::ryzen_7950x3d()), [32, 0, 0]);
        let owner = simulated::owner();
        assert_eq!((owner.fast(), kinds(&owner)), (0xC0_3C03, [8, 16, 0]));
        assert!(owner.hybrid() && !owner.smt());
        assert!(simulated::core_14900k().smt() && !simulated::ryzen_7600().hybrid());
    }

    #[test]
    fn without_a_cache_told_no_core_is_low_power() {
        let mut machine = simulated::core_14900k();
        machine.l3.clear();
        assert_eq!(machine.low_power(), 0);
        assert_eq!(machine.fast().count_ones(), 16);
    }

    #[test]
    fn the_block_with_the_larger_cache_is_found() {
        let first = simulated::ryzen_7950x3d().split_cache().unwrap();
        assert_eq!((first.big, first.small), (0xFFFF, 0xFFFF_0000));
        let second = simulated::x3d_second_block().split_cache().unwrap();
        assert_eq!((second.big, second.small), (0xFFFF_0000, 0xFFFF));
        for alike in [simulated::ryzen_9950x(), simulated::ryzen_9800x3d(), simulated::ryzen_7600(), simulated::owner()] {
            assert_eq!(alike.split_cache(), None, "{}", alike.name);
        }
    }

    /// The part it is for, its neighbours, and the owner's PC.
    #[test]
    fn the_title_is_placed_only_where_the_part_is_enough_for_it() {
        assert_eq!(simulated::ryzen_7950x3d().best(), Best::Block(0xFFFF));
        assert_eq!(simulated::x3d_second_block().best(), Best::Block(0xFFFF_0000));
        assert_eq!(simulated::core_ultra_155h().best(), Best::Without(0xF_FFFF));
        for free in [
            // Twelve threads in the larger block, eight in the other's.
            simulated::ryzen_7900x3d(),
            simulated::ryzen_ai_9_370(),
            simulated::ryzen_9950x(),
            simulated::ryzen_9800x3d(),
            simulated::ryzen_7600(),
            simulated::core_14900k(),
            simulated::core_13600k(),
            simulated::core_12400f(),
            // Four cores would be left.
            simulated::core_ultra_258v(),
            simulated::owner(),
        ] {
            assert_eq!(free.best(), Best::Free, "{}", free.name);
        }
        // An X3D with its cores' second thread turned off: eight threads.
        let mut single = simulated::ryzen_7950x3d();
        for core in &mut single.cores {
            core.threads &= core.threads.wrapping_neg();
        }
        let all = single.threads();
        for cache in &mut single.l3 {
            cache.threads &= all;
        }
        assert_eq!(single.best(), Best::Free);
    }

    #[test]
    fn background_work_has_the_efficient_cores_by_default_only_beside_enough_others() {
        let background = |p: &Processor| p.background().map(|b| (b.threads.count_ones(), b.by_default));
        assert_eq!(background(&simulated::core_14900k()), Some((16, true)));
        assert_eq!(background(&simulated::core_13600k()), Some((8, true)));
        assert_eq!(background(&simulated::core_ultra_155h()), Some((8, true)));
        // Four efficient cores: only if asked for.
        assert_eq!(background(&simulated::core_12700k()), Some((4, false)));
        assert_eq!(background(&simulated::owner()), Some((16, false)));
        assert_eq!(background(&simulated::ryzen_7950x3d()), Some((16, false)));
        for none in [
            simulated::ryzen_7900x3d(),
            simulated::ryzen_9950x(),
            simulated::ryzen_9800x3d(),
            simulated::ryzen_7600(),
            simulated::core_12400f(),
            simulated::core_ultra_258v(),
        ] {
            assert_eq!(background(&none), None, "{}", none.name);
        }
    }

    #[test]
    fn only_the_measured_pc_waits_for_its_measure() {
        for p in simulated::all() {
            assert_eq!(p.awaits_measure(), p == simulated::owner(), "{}", p.name);
            assert_ne!(p.generation(), "unknown", "{}", p.name);
            assert!(p.described().contains(&p.name));
        }
    }

    #[test]
    fn few_threads_end_at_twelve() {
        assert!(few(8) && few(12));
        assert!(!few(16) && !few(24));
    }

    fn put(bytes: &mut [u8], at: usize, value: u64, n: usize) {
        bytes[at..at + n].copy_from_slice(&value.to_le_bytes()[..n]);
    }

    fn core_record(class: u8, threads: u64, groups: u16, group: u16) -> Vec<u8> {
        let mut r = vec![0u8; 48];
        put(&mut r, 4, 48, 4);
        r[9] = class;
        put(&mut r, 30, u64::from(groups), 2);
        put(&mut r, 32, threads, 8);
        put(&mut r, 40, u64::from(group), 2);
        r
    }

    fn cache_record(level: u8, size: u64, threads: u64, groups: u16) -> Vec<u8> {
        let mut r = vec![0u8; 56];
        put(&mut r, 0, u64::from(CACHE), 4);
        put(&mut r, 4, 56, 4);
        r[8] = level;
        put(&mut r, 12, size, 4);
        put(&mut r, 38, u64::from(groups), 2);
        put(&mut r, 40, threads, 8);
        r
    }

    #[test]
    fn windows_records_are_read_and_bad_ones_refused() {
        let bytes = [core_record(1, 0b11, 1, 0), core_record(0, 0b100, 1, 0)].concat();
        assert_eq!(
            cores_in(&bytes),
            Some(vec![Core { class: 1, threads: 0b11 }, Core { class: 0, threads: 0b100 }])
        );
        assert_eq!(cores_in(&core_record(0, 1, 2, 0)), None);
        assert_eq!(cores_in(&core_record(0, 1, 1, 1)), None);
        assert_eq!(cores_in(&[]), None);
        let mut cut = core_record(0, 1, 1, 0);
        put(&mut cut, 4, 4096, 4);
        assert_eq!(cores_in(&cut), None);

        let caches = [
            cache_record(3, 32 << 20, 0xFF00, 1),
            cache_record(2, 1 << 20, 0b11, 1),
            // (An older Windows leaves the count 0.)
            cache_record(3, 96 << 20, 0xFF, 0),
        ]
        .concat();
        assert_eq!(
            caches_in(&caches),
            [Cache { size: 96 << 20, threads: 0xFF }, Cache { size: 32 << 20, threads: 0xFF00 }]
        );
        assert!(caches_in(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn cpu_sets_are_named_by_processor() {
        let mut bytes = Vec::new();
        for (id, processor, group) in [(256u64, 0u8, 0u64), (257, 1, 0), (320, 0, 1)] {
            let mut r = vec![0u8; 32];
            put(&mut r, 0, 32, 4);
            put(&mut r, 8, id, 4);
            put(&mut r, 12, group, 2);
            r[14] = processor;
            bytes.extend(r);
        }
        let sets = sets_in(&bytes);
        assert_eq!(sets, [(0, 256), (1, 257)]);
        assert_eq!(ids_in(&sets, 0b10), [257]);
        assert!(ids_in(&sets, 0b100).is_empty());
    }

    /// What this PC says of itself holds together, and a thread's sets are
    /// taken and given back.
    #[cfg(windows)]
    #[test]
    fn this_processor_is_described() {
        let Some(p) = this() else { return };
        println!("{}", p.described());
        assert_eq!(p.fast() | p.efficient() | p.low_power(), p.threads());
        assert_eq!(p.cores.iter().map(|c| c.threads.count_ones()).sum::<u32>(), p.threads().count_ones());
        assert!(usable() >= 1);
        let ids = cpu_sets(p.fast() & allowed().unwrap());
        if !ids.is_empty() {
            assert!(keep_this_thread_on(&ids));
            assert!(keep_this_thread_on(&[]));
        }
    }
}
