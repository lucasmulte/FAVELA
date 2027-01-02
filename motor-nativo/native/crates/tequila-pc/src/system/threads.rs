//! The game's threads and the process they run in (docs/PC_SYSTEM.md, "Threads").
//!
//! The engine lays its threads out for the console: each on one of fourteen processors, some of them far above the rest. Windows knows better
//! where they run on a PC, so its wishes for places are not passed on; `engine::placement` says which kind of processor they have. What its arithmetic counts on is kept: numbers next to nothing are nothing.
use std::ffi::c_void;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Media::timeBeginPeriod;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::SystemInformation::{
    GROUP_AFFINITY, GetLogicalProcessorInformationEx, GetSystemCpuSetInformation, RelationCache,
    SYSTEM_CPU_SET_INFORMATION,
};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

use super::imports::Ours;
use super::tasks::lock;
use crate::engine::placement;

pub(super) fn imports() -> Vec<Ours> {
    const THREADS: &str = "api-ms-win-core-processthreads-l1-1-0.dll";
    vec![
        (THREADS, "CreateThread", create as *const () as usize),
        (THREADS, "SetThreadPriority", priority as *const () as usize),
        ("api-ms-win-core-processthreads-l1-1-2.dll", "SetProcessPriorityBoost", boost as *const () as usize),
        ("api-ms-win-core-processtopology-l1-1-0.dll", "SetThreadGroupAffinity", place as *const () as usize),
    ]
}

const CONSOLE_LOGICAL_CPUS: usize = 14;

fn want_above_normal_process(raw: Option<&str>, logical_cpus: usize) -> bool {
    let Some(v) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return logical_cpus >= CONSOLE_LOGICAL_CPUS;
    };
    if v.eq_ignore_ascii_case("auto") {
        return logical_cpus >= CONSOLE_LOGICAL_CPUS;
    }
    if matches!(v.to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no" | "normal") {
        return false;
    }
    if matches!(v.to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes" | "above" | "above_normal") {
        return true;
    }
    logical_cpus >= CONSOLE_LOGICAL_CPUS
}

/// What the process asks of Windows for as long as the game runs. On its first thread, before there is a window.
pub(super) fn process() {
    let logical_cpus = std::thread::available_parallelism().map_or(0, std::num::NonZero::get);
    // SAFETY: plain settings of this process and this thread.
    unsafe {
        if want_above_normal_process(std::env::var("LARP_PC_PROCESS_PRIORITY").ok().as_deref(), logical_cpus) {
            SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
        }
        // It counts in the screen's own pixels.
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // The engine paces itself with waits of a few milliseconds, which take up to sixteen unless one asks. And it is not slowed down when its
        // window is behind another. (Each by itself: older versions of Windows know only the first.)
        for what in [PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION] {
            let never = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: what, StateMask: 0 };
            let bytes = size_of_val(&never) as u32;
            SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const never).cast(), bytes);
        }
        timeBeginPeriod(1);
    }
    near_nothing_is_nothing();
    apply_x3d_current_thread(true);
}

/// On this thread numbers too small to be written in the usual way count as zero, as in every thread of the game's on the console.
/// (`LARP_DENORMALS=keep`: they stay what they are.)
fn near_nothing_is_nothing() {
    static KEPT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *KEPT.get_or_init(|| std::env::var("LARP_DENORMALS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("keep"))) {
        return;
    }
    const RESULTS: u32 = 0x8000;
    const OPERANDS: u32 = 0x0040;
    let mut control = 0u32;
    // SAFETY: the thread's own control word for such arithmetic.
    unsafe {
        std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut control, options(nostack));
        control |= RESULTS | OPERANDS;
        std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const control, options(nostack));
    }
}

struct Begins {
    routine: LPTHREAD_START_ROUTINE,
    own: *mut c_void,
}

unsafe extern "system" fn begins(at: *mut c_void) -> u32 {
    // SAFETY: made by `create` for this thread alone.
    let Begins { routine, own } = *unsafe { Box::from_raw(at.cast::<Begins>()) };
    near_nothing_is_nothing();
    apply_x3d_current_thread(true);
    // SAFETY: the engine's routine, with what it wants to have there.
    routine.map_or(0, |routine| unsafe { routine(own) })
}

unsafe extern "system" fn create(
    security: *const SECURITY_ATTRIBUTES,
    stack: usize,
    routine: LPTHREAD_START_ROUTINE,
    own: *mut c_void,
    flags: u32,
    number: *mut u32,
) -> HANDLE {
    // SAFETY: the program's base, and what its thread is given, which does not run yet.
    let what = unsafe { placement::what(super::base(), routine.map_or(0, |r| r as usize), own) };
    let at = Box::into_raw(Box::new(Begins { routine, own }));
    // SAFETY: as the engine asked, with ours in front. It waits until it is known and has its place.
    unsafe {
        let mut which = 0;
        let thread = CreateThread(security, stack, Some(begins), at.cast(), flags | CREATE_SUSPENDED, &mut which);
        if thread.is_null() {
            drop(Box::from_raw(at));
            return thread;
        }
        if !number.is_null() {
            number.write_unaligned(which);
        }
        {
            // (A number that was another thread's before is no longer that one's.)
            let mut kinds = lock(&KINDS);
            let kinds = kinds.get_or_insert_default();
            match what.filter(|&w| placement::has_a_rank(w)) {
                Some(what) => kinds.insert(which, what),
                None => kinds.remove(&which),
            };
        }
        crate::journal::thread_begins(which, what.map_or(routine.map_or(0, |r| r as usize), |at| super::base() + at));
        placement::begins(thread, what);
        if flags & CREATE_SUSPENDED == 0 {
            ResumeThread(thread);
        }
        thread
    }
}

/// The engine's threads that draw and record go before its workers, which spin while they wait ([`placement::rank`]).
static HOLDS: AtomicBool = AtomicBool::new(true);
/// What those of its threads are for whose rank changes, by their numbers.
static KINDS: Mutex<Option<HashMap<u32, usize>>> = Mutex::new(None);

/// Before the engine makes its threads.
pub(crate) fn hold_render_threads(on: bool) {
    HOLDS.store(on, Relaxed);
}

extern "system" fn priority(thread: HANDLE, wish: i32) -> i32 {
    // SAFETY: the engine's thread.
    unsafe {
        let what = lock(&KINDS).as_ref().and_then(|kinds| kinds.get(&GetThreadId(thread)).copied());
        placement::widen(thread, what, wish);
        SetThreadPriority(thread, placement::at_most(if HOLDS.load(Relaxed) { placement::rank(what, wish) } else { wish }))
    }
}

/// (Windows lifts a thread that was just woken a little. The console's games do without. `LARP_PRIORITY_BOOST=0` or `allow`: as the engine wishes.)
extern "system" fn boost(process: HANDLE, off: i32) -> i32 {
    static WISHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let allowed = |v: String| v.trim() == "0" || v.trim().eq_ignore_ascii_case("allow");
    if !*WISHED.get_or_init(|| std::env::var("LARP_PRIORITY_BOOST").is_ok_and(allowed)) {
        return 1;
    }
    // SAFETY: the engine's own process.
    unsafe { SetProcessPriorityBoost(process, off) }
}

/// The thread stays where Windows puts it, unless the player wants the console's places ([`placement::of_the_console`]).
extern "system" fn place(thread: HANDLE, wish: *const GROUP_AFFINITY, before: *mut GROUP_AFFINITY) -> i32 {
    // SAFETY: what the engine wishes for.
    let wish = (!wish.is_null()).then(|| unsafe { wish.read_unaligned() });
    if let Some(mask) = wish.and_then(|w| placement::of_the_console(w.Mask)) {
        // SAFETY: the engine's thread, its room for the answer, and processors there are.
        return unsafe { SetThreadGroupAffinity(thread, &GROUP_AFFINITY { Mask: mask, Group: 0, Reserved: [0; 3] }, before) };
    }
    // SAFETY: the engine's thread, and its room for the answer.
    if before.is_null() { 1 } else { unsafe { GetThreadGroupAffinity(thread, before) } }
}

// ---- Dual-CCD Ryzen X3D soft CPU-set placement (`LARP_X3D_CCD`, adapted from larp-nerr `857296de`) ----

const _: () = assert!(size_of::<SYSTEM_CPU_SET_INFORMATION>() == 32);

/// Parsed policy for `LARP_X3D_CCD`. Always applies soft `SetThreadSelectedCpuSets` hints only
/// (never hard affinity masks), and is a 0-cost no-op on single-CCD / symmetric CPUs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum X3dMode {
    /// Automatic asymmetric L3 detection (`auto` / `soft` / default): prefer the larger V-Cache CCD.
    Auto,
    /// Explicit group-0 L3 domain index (`ccd0`, `ccd1`, `ccd:0`, ...): soft placement on that CCD.
    Ccd(usize),
    /// Disabled (`0` / `off` / `false` / `no`, or forced off by `TEQUILA_FPS_ALL=0`).
    Off,
}

fn parse_x3d_mode(val: Option<&str>) -> X3dMode {
    let Some(trimmed) = val.map(str::trim).filter(|s| !s.is_empty()) else {
        return X3dMode::Auto;
    };
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "0" | "off" | "false" | "no" => X3dMode::Off,
        "auto" | "soft" | "1" | "on" | "true" | "yes" => X3dMode::Auto,
        _ => {
            if let Some(rest) = lower.strip_prefix("ccd") {
                let digits = rest.strip_prefix(':').unwrap_or(rest);
                if !digits.is_empty()
                    && let Ok(index) = digits.parse::<usize>()
                {
                    return X3dMode::Ccd(index);
                }
            }
            X3dMode::Auto
        }
    }
}

fn eval_x3d_mode(all_disabled: bool, val: Option<&str>) -> X3dMode {
    if all_disabled {
        return X3dMode::Off;
    }
    parse_x3d_mode(val)
}

fn configured_x3d_mode() -> X3dMode {
    static MODE: OnceLock<X3dMode> = OnceLock::new();
    *MODE.get_or_init(|| eval_x3d_mode(larp_core::fps::all_disabled(), std::env::var("LARP_X3D_CCD").ok().as_deref()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct X3dMasks {
    vcache_mask: usize,
    other_mask: usize,
    vcache_l3_bytes: u32,
    other_l3_bytes: u32,
}

/// Classifies group-0 L3 cache domains `(size_bytes, proc_mask)` constrained by `process_mask`.
/// - In [`X3dMode::Auto`], returns `Some(X3dMasks)` iff at least 2 distinct L3 domains exist with
///   strictly asymmetric sizes (`max_l3 > min_l3`, e.g. 96 MiB V-Cache CCD vs 32 MiB frequency CCD)
///   and non-overlapping non-empty processor masks. Single-CCD X3D (5800X3D/7800X3D/9800X3D) and
///   symmetric CPUs (7950X/9950X, Intel) return `None`.
/// - In [`X3dMode::Ccd(idx)`], selects the `idx`-th L3 domain (ordered by lowest logical processor)
///   when at least 2 distinct L3 domains exist under `process_mask`.
fn classify_l3_domains(domains: &[(u32, u64)], process_mask: usize, mode: X3dMode) -> Option<X3dMasks> {
    if mode == X3dMode::Off {
        return None;
    }
    let mut filtered: Vec<(u32, usize)> = domains
        .iter()
        .filter_map(|&(size, mask)| {
            let m = (mask as usize) & process_mask;
            (size > 0 && m != 0).then_some((size, m))
        })
        .collect();
    // Order domains deterministically by lowest logical processor index (CCD0, CCD1, ...).
    filtered.sort_unstable_by_key(|&(size, mask)| (mask.trailing_zeros(), mask, size));
    filtered.dedup();
    if filtered.len() < 2 {
        return None;
    }
    match mode {
        X3dMode::Off => None,
        X3dMode::Auto => {
            let max_l3 = filtered.iter().map(|&(s, _)| s).max()?;
            let min_l3 = filtered.iter().map(|&(s, _)| s).min()?;
            if max_l3 <= min_l3 {
                return None;
            }
            let mut vcache_mask = 0usize;
            let mut other_mask = 0usize;
            for &(size, mask) in &filtered {
                if size == max_l3 {
                    vcache_mask |= mask;
                } else {
                    other_mask |= mask;
                }
            }
            if vcache_mask == 0 || other_mask == 0 || (vcache_mask & other_mask) != 0 {
                return None;
            }
            Some(X3dMasks { vcache_mask, other_mask, vcache_l3_bytes: max_l3, other_l3_bytes: min_l3 })
        }
        X3dMode::Ccd(idx) => {
            let &(chosen_l3, chosen_mask) = filtered.get(idx)?;
            let mut other_mask = 0usize;
            let mut other_l3 = 0u32;
            for (i, &(size, mask)) in filtered.iter().enumerate() {
                if i != idx {
                    other_mask |= mask;
                    other_l3 = other_l3.max(size);
                }
            }
            if chosen_mask == 0 || other_mask == 0 || (chosen_mask & other_mask) != 0 {
                return None;
            }
            Some(X3dMasks { vcache_mask: chosen_mask, other_mask, vcache_l3_bytes: chosen_l3, other_l3_bytes: other_l3 })
        }
    }
}

/// Queries group-0 L3 cache domains `(cache_size_bytes, processor_mask)` via `GetLogicalProcessorInformationEx(RelationCache)`.
fn query_l3_domains() -> Vec<(u32, u64)> {
    // `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` for `RelationCache`:
    // Relationship u32 at 0, Size u32 at 4, Level u8 at 8, CacheSize u32 at 12,
    // GroupCount u16 at 38, GroupMask.Mask u64 at 40, GroupMask.Group u16 at 48.
    const ENTRY_MIN: usize = 56;
    let mut len = 0u32;
    // SAFETY: queries required byte length into a stack local.
    unsafe { GetLogicalProcessorInformationEx(RelationCache, std::ptr::null_mut(), &mut len) };
    if len == 0 {
        return Vec::new();
    }
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: 8-byte aligned buffer of the queried size.
    let ok = unsafe { GetLogicalProcessorInformationEx(RelationCache, words.as_mut_ptr().cast(), &mut len) };
    if ok == 0 {
        return Vec::new();
    }
    // SAFETY: `words` holds at least `len` initialized bytes.
    let buf = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), (len as usize).min(words.len() * 8)) };
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 8 <= buf.len() {
        let rel = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap_or([0; 4]));
        let size = u32::from_le_bytes(buf[off + 4..off + 8].try_into().unwrap_or([0; 4])) as usize;
        if size < 8 || off + size > buf.len() {
            break;
        }
        if rel == RelationCache as u32 && size >= ENTRY_MIN && buf[off + 8] == 3 {
            let group_count = u16::from_le_bytes(buf[off + 38..off + 40].try_into().unwrap_or([0; 2])) as usize;
            let needed = 40usize.saturating_add(16usize.saturating_mul(group_count.max(1)));
            if size >= needed && group_count <= 1 {
                let group = u16::from_le_bytes(buf[off + 48..off + 50].try_into().unwrap_or([0; 2]));
                if group == 0 {
                    let l3_bytes = u32::from_le_bytes(buf[off + 12..off + 16].try_into().unwrap_or([0; 4]));
                    let mask = u64::from_le_bytes(buf[off + 40..off + 48].try_into().unwrap_or([0; 8]));
                    if mask != 0 {
                        out.push((l3_bytes, mask));
                    }
                }
            }
        }
        off += size;
    }
    out
}

/// Maps group-0 logical processor masks `(vcache_mask, other_mask)` to Windows CPU Set IDs.
fn query_x3d_cpu_sets(vcache_mask: usize, other_mask: usize) -> (Vec<u32>, Vec<u32>) {
    let mut needed = 0u32;
    // SAFETY: queries required buffer size for system CPU sets.
    unsafe { GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &mut needed, GetCurrentProcess(), 0) };
    if needed == 0 {
        return (Vec::new(), Vec::new());
    }
    let mut words = vec![0u64; (needed as usize).div_ceil(8)];
    let cap = (words.len() * 8) as u32;
    // SAFETY: 8-byte aligned buffer large enough for `needed` bytes.
    let ok = unsafe { GetSystemCpuSetInformation(words.as_mut_ptr().cast(), cap, &mut needed, GetCurrentProcess(), 0) };
    if ok == 0 {
        return (Vec::new(), Vec::new());
    }
    // SAFETY: `words` holds at least `needed` initialized bytes.
    let buf = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), (needed as usize).min(words.len() * 8)) };
    let mut vcache_ids = Vec::new();
    let mut other_ids = Vec::new();
    let mut off = 0usize;
    while off + 8 <= buf.len() {
        let size = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap_or([0; 4])) as usize;
        let kind = u32::from_le_bytes(buf[off + 4..off + 8].try_into().unwrap_or([0; 4]));
        if size < 8 || off + size > buf.len() {
            break;
        }
        if kind == 0 && size >= 32 {
            let id = u32::from_le_bytes(buf[off + 8..off + 12].try_into().unwrap_or([0; 4]));
            let group = u16::from_le_bytes(buf[off + 12..off + 14].try_into().unwrap_or([0; 2]));
            let lp_index = buf[off + 14];
            let flags = buf[off + 19];
            let reserved_for_other = (flags & 0x02 != 0) && (flags & 0x04 == 0);
            if group == 0 && id != 0 && !reserved_for_other && u32::from(lp_index) < usize::BITS {
                let bit = 1usize << lp_index;
                if (vcache_mask & bit) != 0 {
                    vcache_ids.push(id);
                } else if (other_mask & bit) != 0 {
                    other_ids.push(id);
                }
            }
        }
        off += size;
    }
    (vcache_ids, other_ids)
}

struct X3dTopology {
    other_mask: usize,
    vcache_ids: Vec<u32>,
    other_ids: Vec<u32>,
}

/// Cached dual-CCD X3D soft CPU-set topology (`LARP_X3D_CCD=auto|ccd<N>|off`, default `auto`).
/// Returns `None` (0-cost no-op) on single-CCD CPUs, symmetric CPUs, or when disabled.
fn x3d() -> Option<&'static X3dTopology> {
    static X3D: OnceLock<Option<X3dTopology>> = OnceLock::new();
    X3D.get_or_init(|| {
        let mode = configured_x3d_mode();
        if mode == X3dMode::Off {
            return None;
        }
        let (mut process_mask, mut system_mask) = (0usize, 0usize);
        // SAFETY: queries current process affinity mask into stack locals.
        if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process_mask, &mut system_mask) } == 0
            || process_mask == 0
        {
            return None;
        }
        let masks = classify_l3_domains(&query_l3_domains(), process_mask, mode)?;
        let (vcache_ids, other_ids) = query_x3d_cpu_sets(masks.vcache_mask, masks.other_mask);
        if vcache_ids.is_empty() || other_ids.is_empty() {
            return None;
        }
        tracing::info!(
            mode = ?mode,
            vcache_l3_mib = masks.vcache_l3_bytes >> 20,
            other_l3_mib = masks.other_l3_bytes >> 20,
            vcache_cpus = masks.vcache_mask.count_ones(),
            other_cpus = masks.other_mask.count_ones(),
            vcache_mask = format_args!("{:#x}", masks.vcache_mask),
            other_mask = format_args!("{:#x}", masks.other_mask),
            "dual-CCD X3D topology detected: soft V-Cache CCD CPU-set placement active"
        );
        Some(X3dTopology { other_mask: masks.other_mask, vcache_ids, other_ids })
    })
    .as_ref()
}

/// Applies soft V-Cache (`vcache = true`) or non-V-Cache (`vcache = false`) CPU-set placement to
/// the current thread. Strict 0-cost no-op when no dual-CCD X3D topology is active.
fn apply_x3d_current_thread(vcache: bool) {
    let Some(t) = x3d() else { return };
    let ids = if vcache { &t.vcache_ids } else { &t.other_ids };
    if ids.is_empty() {
        return;
    }
    // SAFETY: applies soft CPU-set preference (`SetThreadSelectedCpuSets`) to the current thread.
    unsafe {
        SetThreadSelectedCpuSets(GetCurrentThread(), ids.as_ptr(), ids.len() as u32);
    }
}

/// Effective `LARP_X3D_CCD` status string for startup logging (`start.rs::log_fps_switches()`):
/// `"off"` when disabled (including via `TEQUILA_FPS_ALL=0`), `"active"` when soft dual-CCD X3D
/// placement is active, or `"noop"` on single-CCD / symmetric CPUs.
#[allow(dead_code)]
pub(crate) fn x3d_ccd_state() -> &'static str {
    match configured_x3d_mode() {
        X3dMode::Off => "off",
        X3dMode::Auto | X3dMode::Ccd(_) => {
            if x3d().is_some() { "active" } else { "noop" }
        }
    }
}

/// Whether `LARP_X3D_CCD` is enabled in the current environment (respecting `TEQUILA_FPS_ALL=0`).
#[allow(dead_code)]
pub(crate) fn x3d_ccd_enabled() -> bool {
    configured_x3d_mode() != X3dMode::Off
}

/// Non-V-Cache CCD processor mask when dual-CCD X3D placement is active, `None` otherwise.
#[allow(dead_code)]
pub(crate) fn non_vcache_ccd_mask() -> Option<usize> {
    x3d().map(|t| t.other_mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_priority_gates_auto_to_14_plus_threads_and_honors_overrides() {
        for small in [4, 8, 12, 13] {
            assert!(!want_above_normal_process(None, small));
            assert!(!want_above_normal_process(Some("auto"), small));
            assert!(want_above_normal_process(Some("above"), small));
            assert!(want_above_normal_process(Some("1"), small));
        }
        for roomy in [14, 16, 24, 32] {
            assert!(want_above_normal_process(None, roomy));
            assert!(want_above_normal_process(Some(" AUTO "), roomy));
            for normal in ["0", "off", "FALSE", "no", "normal", " NORMAL "] {
                assert!(!want_above_normal_process(Some(normal), roomy));
            }
        }
    }

    fn control() -> u32 {
        let mut control = 0u32;
        // SAFETY: as above.
        unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut control, options(nostack)) };
        control & 0x8040
    }

    #[test]
    fn a_thread_of_the_games_begins_with_its_arithmetic() {
        unsafe extern "system" fn routine(own: *mut c_void) -> u32 {
            // SAFETY: the test's own number.
            unsafe { own.cast::<u32>().write(control()) };
            41
        }
        let mut seen = 0u32;
        // SAFETY: a thread that is waited for.
        unsafe {
            let thread = create(std::ptr::null(), 0, Some(routine), (&raw mut seen).cast(), 0, std::ptr::null_mut());
            assert!(!thread.is_null());
            WaitForSingleObject(thread, INFINITE);
            let mut code = 0;
            assert!(GetExitCodeThread(thread, &mut code) != 0 && code == 41);
        }
        assert_eq!((seen, control()), (0x8040, 0));
    }

    #[test]
    fn the_engines_threads_are_known_by_what_they_are_for() {
        const BASE: usize = 0x1_4000_0000;
        let of = |begins: usize, what: usize| {
            let own = [BASE + what, 0];
            // SAFETY: a block of the test's.
            unsafe { placement::what(BASE, BASE + begins, own.as_ptr().cast()) }
        };
        assert_eq!([0x23C_EFB0, 0x43C_4140, 0x221_C1F0].map(|what| of(0x221_5EA0, what)), [Some(0x23C_EFB0), Some(0x43C_4140), Some(0x221_C1F0)]);
        assert_eq!(of(0x1234, 0x23C_EFB0), None);
    }

    #[test]
    fn places_are_asked_for_and_not_taken() {
        // SAFETY: this thread, and room for the answer.
        unsafe {
            let (mut now, mut before): (GROUP_AFFINITY, GROUP_AFFINITY) = (std::mem::zeroed(), std::mem::zeroed());
            let wish = GROUP_AFFINITY { Mask: 1, Group: 0, Reserved: [0; 3] };
            assert_eq!(place(GetCurrentThread(), &wish, &mut before), 1);
            assert!(GetThreadGroupAffinity(GetCurrentThread(), &mut now) != 0);
            assert!(before.Mask == now.Mask && now.Mask.count_ones() > 1);
        }
    }

    #[test]
    fn x3d_ccd_parsing_handles_auto_off_ccd_index_and_fps_all_override() {
        assert_eq!(parse_x3d_mode(None), X3dMode::Auto);
        assert_eq!(parse_x3d_mode(Some("")), X3dMode::Auto);
        assert_eq!(parse_x3d_mode(Some("auto")), X3dMode::Auto);
        assert_eq!(parse_x3d_mode(Some(" AUTO ")), X3dMode::Auto);
        assert_eq!(parse_x3d_mode(Some("soft")), X3dMode::Auto);
        assert_eq!(parse_x3d_mode(Some("1")), X3dMode::Auto);
        assert_eq!(parse_x3d_mode(Some("on")), X3dMode::Auto);
        assert_eq!(parse_x3d_mode(Some("0")), X3dMode::Off);
        assert_eq!(parse_x3d_mode(Some("off")), X3dMode::Off);
        assert_eq!(parse_x3d_mode(Some("OFF")), X3dMode::Off);
        assert_eq!(parse_x3d_mode(Some("false")), X3dMode::Off);
        assert_eq!(parse_x3d_mode(Some("no")), X3dMode::Off);
        assert_eq!(parse_x3d_mode(Some("ccd0")), X3dMode::Ccd(0));
        assert_eq!(parse_x3d_mode(Some("CCD1")), X3dMode::Ccd(1));
        assert_eq!(parse_x3d_mode(Some("ccd:0")), X3dMode::Ccd(0));
        assert_eq!(parse_x3d_mode(Some("ccd:1")), X3dMode::Ccd(1));
        assert_eq!(parse_x3d_mode(Some("unknown")), X3dMode::Auto);

        // TEQUILA_FPS_ALL=0 must unconditionally disable placement to restore stock behavior.
        assert_eq!(eval_x3d_mode(true, None), X3dMode::Off);
        assert_eq!(eval_x3d_mode(true, Some("auto")), X3dMode::Off);
        assert_eq!(eval_x3d_mode(true, Some("ccd0")), X3dMode::Off);
        assert_eq!(eval_x3d_mode(false, Some("auto")), X3dMode::Auto);
        assert_eq!(eval_x3d_mode(false, Some("ccd1")), X3dMode::Ccd(1));
        assert_eq!(eval_x3d_mode(false, Some("0")), X3dMode::Off);
    }

    #[test]
    fn x3d_l3_topology_is_noop_on_single_or_symmetric_and_groups_dual_ccd() {
        const MB32: u32 = 32 << 20;
        const MB96: u32 = 96 << 20;

        // Single-CCD X3D (5800X3D/7800X3D/9800X3D) and single-L3 Intel: strictly None (no-op).
        assert_eq!(classify_l3_domains(&[(MB96, 0xFFFF)], 0xFFFF, X3dMode::Auto), None);
        assert_eq!(classify_l3_domains(&[(MB96, 0xFFFF)], 0xFFFF, X3dMode::Ccd(0)), None);

        // Symmetric dual-CCD (7950X/9950X): Auto returns None (no-op); explicit CCD index selects it.
        let sym = [(MB32, 0x0000_FFFF), (MB32, 0xFFFF_0000)];
        assert_eq!(classify_l3_domains(&sym, 0xFFFF_FFFF, X3dMode::Auto), None);
        let sym_ccd1 = classify_l3_domains(&sym, 0xFFFF_FFFF, X3dMode::Ccd(1)).expect("explicit CCD1");
        assert_eq!((sym_ccd1.vcache_mask, sym_ccd1.other_mask), (0xFFFF_0000, 0x0000_FFFF));
        assert_eq!(classify_l3_domains(&sym, 0xFFFF_FFFF, X3dMode::Ccd(2)), None);

        // Asymmetric dual-CCD 8+8 (7950X3D/9950X3D): 96 MiB on CCD0 + 32 MiB on CCD1.
        let m = classify_l3_domains(&[(MB96, 0x0000_FFFF), (MB32, 0xFFFF_0000)], 0xFFFF_FFFF, X3dMode::Auto)
            .expect("7950X3D/9950X3D CCD0 V-Cache");
        assert_eq!((m.vcache_mask, m.other_mask), (0x0000_FFFF, 0xFFFF_0000));
        assert_eq!((m.vcache_l3_bytes, m.other_l3_bytes), (MB96, MB32));

        // Reversed asymmetric dual-CCD: 96 MiB on CCD1 + 32 MiB on CCD0.
        let rev = classify_l3_domains(&[(MB32, 0x0000_FFFF), (MB96, 0xFFFF_0000)], 0xFFFF_FFFF, X3dMode::Auto)
            .expect("reversed CCD1 V-Cache");
        assert_eq!((rev.vcache_mask, rev.other_mask), (0xFFFF_0000, 0x0000_FFFF));

        // Asymmetric 6+6 dual-CCD (7900X3D/9900X3D).
        let m12 = classify_l3_domains(&[(MB96, 0x000_FFF), (MB32, 0xFFF_000)], 0xFFF_FFF, X3dMode::Auto)
            .expect("7900X3D/9900X3D 6+6");
        assert_eq!((m12.vcache_mask, m12.other_mask), (0x000_FFF, 0xFFF_000));

        // Process affinity restricted to one CCD or Off mode disables placement.
        assert_eq!(classify_l3_domains(&[(MB96, 0x0000_FFFF), (MB32, 0xFFFF_0000)], 0x0000_FFFF, X3dMode::Auto), None);
        assert_eq!(classify_l3_domains(&[(MB96, 0x0000_FFFF), (MB32, 0xFFFF_0000)], 0xFFFF_FFFF, X3dMode::Off), None);
    }
}
