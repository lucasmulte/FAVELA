//! More recording threads than the title's build has: eight, or what
//! `LARP_SUBRENDER_WORKERS` asks (6 to 10; 5 leaves the title as it is; 9
//! and 10 only when asked, FAVELA 23/12).
//!
//! The title records its parallel render phases on five threads, a count
//! compiled into it: its per-thread data are static arrays of five (by the
//! index byte in the thread's TLS block) or six (by index + flag, the
//! render thread first), addressed from some four thousand instructions,
//! and a setter called off those threads changes all six elements with
//! code written out six times. What is done about each, before the title
//! runs (the arrays first, the count last):
//!
//! 1. Every such array is moved to memory near the image with room behind
//!    it, and every instruction that addresses it is aimed there
//!    (`larp_loader::move_data`, which finds them itself and refuses on
//!    a count the build's table does not give). The first elements stay as
//!    they are laid out, so the title's code for its own five is unchanged.
//! 2. An added thread gets an index byte the build never used
//!    (`larp_game::subrender`, `added`), so its elements lie in that
//!    room, and the title's indexed code serves it as written.
//! 3. The setters that change "all six" are detoured to a thunk that runs
//!    each again for every added element (`larp_loader`, `replay`), from
//!    the first start of the recording threads on.
//! 4. What the title counts or encodes by thread: the count itself, the
//!    index byte a thread is given, the waiter's tag in a task's budget
//!    word (the thread's number, so it stays in four bits), the ranks that
//!    have a page reservation, and the mask of slots its contexts take in
//!    the textures' state records (a byte to the title: for more than
//!    eight threads its taking and giving back of a slot are made to work
//!    on 32 bits, `Subrender::context_take`). A record has two pointers for
//!    each of five such slots; an added thread's are kept here, by the
//!    record's address (`track_cell`).
//! 5. Arrays inside objects (the particle manager's, the async queue's
//!    events, the render-phase objects' viewports): the object is made
//!    longer and the added elements lie behind its end, or the array is
//!    used at its end. Where the title builds or rewrites an array element
//!    by element, with code written out for five, the added elements are
//!    done right after its last (`larp_loader::call_after`): the same
//!    call, or a copy of the last element where the title makes them alike.
//!
//! Async compute is turned off by the title's own switch: each recording
//! thread would have a second context for it, and the title has twelve
//! track slots for all its contexts (the render thread's and five threads'
//! two each are eleven; so are the render thread's and ten threads' one
//! each, which is why ten is the most). `LARP_TITLE_ASYNC_COMPUTE=1`
//! leaves the switch and the thread count as the title made them, so its
//! async work runs on its own queues (which the host runs on its compute
//! queue).
//! `LARP_PARALLEL_COMPUTE=1` makes room for the second contexts beside eight
//! threads instead ([`parallel`]).
//!
//! After the arrays are moved, a step that fails leaves the title's count
//! at five: the moved arrays alone change nothing it does.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use larp_game::subrender::{Act, By, Fill, Subrender, Table};

mod parallel;
mod waves;

/// The build's recording threads, and the elements it has by slot.
const BUILT: usize = 5;

/// The recording threads where nothing asks for a number, and the most that can be asked for
/// (FAVELA 23/12; eight until then): a context of the title's takes one of twelve numbers when
/// it is made, the render thread's and one for each recording thread with async compute off.
const USUAL: usize = 8;
const MOST: usize = 10;

struct Live {
    table: &'static Subrender,
    base: usize,
    /// Where each of the table's arrays is now.
    homes: Vec<usize>,
    /// The index bytes of the threads added.
    added: &'static [u8],
}

static LIVE: OnceLock<Live> = OnceLock::new();

/// Whether every step of `place` went in: the title has the threads `LIVE` names. (Where one
/// did not, the title keeps its five, whose contexts take the first slots as ever.)
static PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The element of an added thread (its number among the added ones, its
/// index byte) in an array addressed by `by`.
fn element(by: By, k: usize, index: u8) -> usize {
    match by {
        By::Slot => index as usize + 1,
        By::Worker => index as usize,
        By::Thread | By::Rank => BUILT + k,
    }
}

/// The elements the build has in an array, and the elements it gets.
fn elements(by: By, highest: u8) -> (usize, usize) {
    match by {
        By::Slot => (BUILT + 1, highest as usize + 2),
        By::Worker => (BUILT, highest as usize + 1),
        By::Thread | By::Rank => (BUILT, 16),
    }
}

/// The bytes a moved array gets: every row where it is, and the last one
/// as long as the highest element needs.
fn room(t: &Table, highest: u8) -> usize {
    let (built, all) = elements(t.by, highest);
    t.len - built * t.stride + all * t.stride
}

impl Live {
    /// Calls `each` with the address of every added thread's element in
    /// every row of array `i`, and of the build's last element in that row.
    fn added_elements(&self, i: usize, mut each: impl FnMut(usize, usize)) {
        let t = &self.table.tables[i];
        let (built, _) = elements(t.by, 0);
        for &row in t.rows {
            let first = self.homes[i] + row;
            for (k, &index) in self.added.iter().enumerate() {
                each(first + element(t.by, k, index) * t.stride, first + (built - 1) * t.stride);
            }
        }
    }
}

// Port of larpcity/larp#2697 (DriifterSelf), GPL-3.0: the lookups of
// `track_cell` and `shadow_view` go through a per-thread direct-mapped
// cache with no lock and no atomic, in front of maps split over 64 locks,
// in place of one `RwLock<HashMap>` each that every recording thread took
// on every call. A record's cells and an added thread's views are never
// taken away (the title's clearing resets the cells in place), so a cached
// pointer never goes stale. `LARP_SUBRENDER_CACHE=0` goes back to one lock
// and no per-thread cache (the old path), for A/B.

/// Lock shards of the maps behind `TRACK` and `SHADOW_VIEWS` (a power of two).
const SHARDS: usize = 64;
/// Slots of a thread's cache for `track_cell` (a power of two).
const TRACK_TLS_SIZE: usize = 2048;
/// Slots of a thread's cache for `shadow_view` (a power of two).
const SHADOW_TLS_SIZE: usize = 512;

/// Whether the per-thread caches and the 64 shards are used
/// (`LARP_SUBRENDER_CACHE`, on unless `0`/`off`). Set once by
/// [`recording_threads`] before any hook that reads it is placed, so
/// `track_cell` and `track_made` always agree on the shard.
static CACHE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Reads `LARP_TITLE_ASYNC_COMPUTE` (off when unset): the title keeps its
/// own async compute, and with it its own five recording threads (see the
/// module's notes on the twelve context numbers).
fn title_async_compute() -> bool {
    larp_core::switch::on("LARP_TITLE_ASYNC_COMPUTE")
}

/// Reads `LARP_SUBRENDER_CACHE` (on when unset).
fn cache_asked() -> bool {
    const VAR: &str = "LARP_SUBRENDER_CACHE";
    std::env::var_os(VAR).is_none() || larp_core::switch::on(VAR)
}

/// A multiplicative (Fibonacci) mix folded from the high bits, so that
/// addresses a power of two apart (records 1 or 4 KiB apart) spread over
/// all shards and cache slots instead of meeting in the low bits.
#[inline(always)]
fn hash_usize(x: usize) -> usize {
    let h = (x >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15usize);
    h ^ (h >> 32) ^ (h >> 16)
}

#[inline(always)]
fn hash_shadow_key(row: usize, thread: usize, index: usize) -> usize {
    let h = (hash_usize(row) ^ thread.wrapping_mul(0x517C_C1B7_2722_0A95usize)).wrapping_mul(0x9E37_79B9_7F4A_7C15usize) ^ index;
    h ^ (h >> 32) ^ (h >> 16)
}

/// The shard of a key's hash: always the first with the cache off, which
/// is the one lock of the old path.
#[inline(always)]
fn shard(hash: usize, cache: bool) -> usize {
    if cache { hash & (SHARDS - 1) } else { 0 }
}

/// The cells of a record: two pointers for each queue slot behind the build's five.
const CELLS: usize = 2 * (MOST - BUILT);

type Cells = &'static [std::sync::atomic::AtomicU64; CELLS];

/// The pointers a texture's state record would hold for the queue slots
/// behind the build's five (two for each: `first_use_rec`, `worker_xrec`),
/// by the record's address. A record's cells are never taken away: the
/// title clears a record it allocates, and so are they then.
static TRACK: [std::sync::RwLock<Option<std::collections::HashMap<usize, Cells>>>; SHARDS] = [const { std::sync::RwLock::new(None) }; SHARDS];

thread_local! {
    /// A recording thread's last record seen in each slot, and its cells.
    static TRACK_TLS: std::cell::UnsafeCell<Box<[(usize, Option<Cells>); TRACK_TLS_SIZE]>> =
        std::cell::UnsafeCell::new(vec![(0, None); TRACK_TLS_SIZE].into_boxed_slice().try_into().unwrap());
    /// A recording thread's last shadow view key seen in each slot, and its view.
    static SHADOW_TLS: std::cell::UnsafeCell<Box<[((usize, usize, usize), usize); SHADOW_TLS_SIZE]>> =
        std::cell::UnsafeCell::new(vec![((0, 0, 0), 0); SHADOW_TLS_SIZE].into_boxed_slice().try_into().unwrap());
}

/// Record `entry`'s cells from its shard, made on first use.
#[cold]
fn track_cell_slow(entry: usize, cache: bool) -> Cells {
    let shard = &TRACK[shard(hash_usize(entry), cache)];
    if let Some(cells) = shard.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|map| map.get(&entry).copied()) {
        return cells;
    }
    let mut map = shard.write().unwrap_or_else(|e| e.into_inner());
    *map.get_or_insert_with(Default::default)
        .entry(entry)
        .or_insert_with(|| Box::leak(Box::new([const { std::sync::atomic::AtomicU64::new(0) }; CELLS])))
}

/// Where record `entry` keeps pointer `kind` (0, 1) of queue slot `slot`
/// (5 to 9).
extern "C" fn track_cell(entry: usize, slot: usize, kind: usize) -> *const std::sync::atomic::AtomicU64 {
    let at = ((slot - BUILT) * 2 + kind).min(CELLS - 1);
    if !CACHE.load(Ordering::Relaxed) {
        return &track_cell_slow(entry, false)[at];
    }
    let idx = hash_usize(entry) & (TRACK_TLS_SIZE - 1);
    // `try_with`: a thread whose locals are already torn down (it is
    // ending) goes to the shard; a panic here would abort the title.
    let cells = TRACK_TLS
        .try_with(|tls| {
            // SAFETY: this thread's own table, used only inside this
            // closure, which calls nothing that comes back here.
            let slot = unsafe { &mut (*tls.get())[idx] };
            if slot.0 == entry
                && let Some(cells) = slot.1
            {
                return cells;
            }
            let cells = track_cell_slow(entry, true);
            *slot = (entry, Some(cells));
            cells
        })
        .unwrap_or_else(|_| track_cell_slow(entry, true));
    &cells[at]
}

/// After the title cleared a record it just allocated (`entry`). The
/// cells are reset in place, so the threads' caches stay right.
fn track_made(entry: usize, _: usize) {
    let shard = &TRACK[shard(hash_usize(entry), CACHE.load(Ordering::Relaxed))];
    if let Some(cells) = shard.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|map| map.get(&entry).copied()) {
        for cell in cells.iter() {
            cell.store(0, Ordering::Relaxed);
        }
    }
}

/// A view as the title keeps it (`rage_tex_view`): the texture at +8, the
/// range of its last transition at +0x12, its descriptor at +0x18.
#[repr(C, align(16))]
struct View([u8; 32]);

/// An added thread's views of the shadow maps' depth targets, by the row,
/// the thread and the target.
static SHADOW_VIEWS: [std::sync::RwLock<Option<std::collections::HashMap<(usize, usize, usize), usize>>>; SHARDS] = [const { std::sync::RwLock::new(None) }; SHARDS];

/// The view of `key` from its shard, made on first use.
#[cold]
fn shadow_view_slow(key: (usize, usize, usize), hash: usize, cache: bool) -> usize {
    let shard = &SHADOW_VIEWS[shard(hash, cache)];
    if let Some(known) = shard.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|map| map.get(&key).copied()) {
        return known;
    }
    let mut map = shard.write().unwrap_or_else(|e| e.into_inner());
    *map.get_or_insert_with(Default::default)
        .entry(key)
        .or_insert_with(|| Box::leak(Box::new(View([0; 32]))) as *mut View as usize)
}

/// The view of target `index` of the row at `row` for the thread whose
/// index byte is `scaled / 16`. The title's five views of a target differ
/// in nothing but the range each thread writes before it uses its own
/// (they have one descriptor), and a use begins and ends within one call
/// on one thread: an added thread's is a copy of the first thread's, taken
/// again at every use so that it follows the title's making the views anew.
extern "C" fn shadow_view(row: usize, scaled: usize, index: usize) -> usize {
    let thread = scaled >> 4;
    let key = (row, thread, index);
    let view = if CACHE.load(Ordering::Relaxed) {
        let hash = hash_shadow_key(row, thread, index);
        let idx = hash & (SHADOW_TLS_SIZE - 1);
        SHADOW_TLS
            .try_with(|tls| {
                // SAFETY: as in `track_cell`.
                let slot = unsafe { &mut (*tls.get())[idx] };
                if slot.0 == key && slot.1 != 0 {
                    return slot.1;
                }
                let view = shadow_view_slow(key, hash, true);
                *slot = (key, view);
                view
            })
            .unwrap_or_else(|_| shadow_view_slow(key, hash, true))
    } else {
        shadow_view_slow(key, 0, false)
    };
    unsafe {
        let first = *((*(row as *const usize) + index * 8) as *const usize);
        std::ptr::copy_nonoverlapping(first as *const u8, view as *mut u8, 32);
    }
    view
}

unsafe extern "C" {
    fn larp_shadow_view_r12();
    fn larp_shadow_view_r15();
    fn larp_track_load_first();
    fn larp_track_store_first();
    fn larp_track_clear_second();
    fn larp_track_load_second();
    fn larp_track_store_second();
    fn larp_track_clear_first();
}

// One routine for each of the six instructions (`track_slots`), called in
// its place: the instruction itself for a slot below five, else the same
// on the cell `track_cell` gives. `larp_track_cell` takes the record,
// the slot and the kind on the stack, returns the cell in rax and keeps
// every other register and the flags; the two that clear keep the flags
// themselves, the others stand before a `test` or a `cmp`.
std::arch::global_asm!(
    "
    .globl larp_track_cell
larp_track_cell:
    pushfq
    push rbp
    mov rbp, rsp
    push rcx
    push rdx
    push r8
    push r9
    push r10
    push r11
    lea rsp, [rsp - 0x80]
    and rsp, -16
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    movups [rsp + 0x60], xmm4
    movups [rsp + 0x70], xmm5
    mov rcx, [rbp + 40]
    mov rdx, [rbp + 32]
    mov r8, [rbp + 24]
    call {cell}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    movups xmm4, [rsp + 0x60]
    movups xmm5, [rsp + 0x70]
    lea rsp, [rbp - 48]
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdx
    pop rcx
    pop rbp
    popfq
    ret

    .globl larp_shadow_view
larp_shadow_view:
    pushfq
    push rbp
    mov rbp, rsp
    push rcx
    push rdx
    push r8
    push r9
    push r10
    push r11
    lea rsp, [rsp - 0x80]
    and rsp, -16
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    movups [rsp + 0x60], xmm4
    movups [rsp + 0x70], xmm5
    mov rcx, [rbp + 40]
    mov rdx, [rbp + 32]
    mov r8, [rbp + 24]
    call {view}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    movups xmm4, [rsp + 0x60]
    movups xmm5, [rsp + 0x70]
    lea rsp, [rbp - 48]
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdx
    pop rcx
    pop rbp
    popfq
    ret

    .globl larp_shadow_view_r12
larp_shadow_view_r12:
    pushfq
    cmp eax, 80
    jae 1f
    mov rax, [rax + rdx]
    mov r12, [rax + rcx*8]
    popfq
    ret
1:  push rdx
    push rax
    push rcx
    call larp_shadow_view
    lea rsp, [rsp + 24]
    mov r12, rax
    popfq
    ret

    .globl larp_shadow_view_r15
larp_shadow_view_r15:
    pushfq
    cmp eax, 80
    jae 1f
    mov rax, [rax + rdx]
    mov r15, [rax + rcx*8]
    popfq
    ret
1:  push rdx
    push rax
    push rcx
    call larp_shadow_view
    lea rsp, [rsp + 24]
    mov r15, rax
    popfq
    ret

    .globl larp_track_load_first
larp_track_load_first:
    cmp edi, 5
    jae 1f
    mov r12, [r13 + rdi*8]
    ret
1:  push rax
    push r13
    push rdi
    push 0
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov r12, [rax]
    pop rax
    ret

    .globl larp_track_store_first
larp_track_store_first:
    cmp edi, 5
    jae 1f
    mov [r13 + rdi*8], r12
    ret
1:  push rax
    push r13
    push rdi
    push 0
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov [rax], r12
    pop rax
    ret

    .globl larp_track_clear_second
larp_track_clear_second:
    pushfq
    cmp edi, 5
    jae 1f
    mov qword ptr [r13 + rdi*8 + 0x28], 0
    popfq
    ret
1:  push rax
    push r13
    push rdi
    push 1
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov qword ptr [rax], 0
    pop rax
    popfq
    ret

    .globl larp_track_load_second
larp_track_load_second:
    cmp r12d, 5
    jae 1f
    mov rbx, [r14 + r12*8 + 0x28]
    ret
1:  push rax
    push r14
    push r12
    push 1
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov rbx, [rax]
    pop rax
    ret

    .globl larp_track_store_second
larp_track_store_second:
    cmp r12d, 5
    jae 1f
    mov [r14 + r12*8 + 0x28], rbx
    ret
1:  push rax
    push r14
    push r12
    push 1
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov [rax], rbx
    pop rax
    ret

    .globl larp_track_clear_first
larp_track_clear_first:
    pushfq
    cmp r12d, 5
    jae 1f
    mov qword ptr [r14 + r12*8], 0
    popfq
    ret
1:  push rax
    push r14
    push r12
    push 0
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov qword ptr [rax], 0
    pop rax
    popfq
    ret
    ",
    cell = sym track_cell,
    view = sym shadow_view,
);

/// `frame_run_render_phases` as it was.
static RUN_PHASES: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_run_render_phases(list)`, whose first call makes the
/// recording threads: before that call, the added threads' elements of the
/// arrays marked so become copies of the build's last one (which no thread
/// has had for its own yet), their wait semaphores are made, and the
/// setters start to run for them too.
extern "system" fn run_phases(list: usize, b: usize, c: usize, d: usize) -> u64 {
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| {
        let Some(live) = LIVE.get() else { return };
        let s = live.table;
        for (i, t) in s.tables.iter().enumerate() {
            if t.fill == Fill::Copy {
                // SAFETY: elements of an array of ours, `stride` long each;
                // no thread has an added element's index yet.
                live.added_elements(i, |element, last| unsafe {
                    std::ptr::copy_nonoverlapping(last as *const u8, element as *mut u8, t.stride);
                    for &at in t.fix {
                        let pointer = (element + at) as *mut usize;
                        if let Some(inside) = pointer.read().checked_sub(last).filter(|&inside| inside < t.stride) {
                            pointer.write(element + inside);
                        }
                    }
                });
            }
        }
        // SAFETY: the title's own maker of these semaphores, on its render
        // thread; the table of handles is ours, 16 long.
        let create: extern "system" fn(u32) -> usize = unsafe { std::mem::transmute(live.base + s.semaphore_create) };
        live.added_elements(s.wait_semaphores, |element, _| unsafe { (element as *mut usize).write(create(0)) });
        larp_loader::replay_for(live.added);
        // (FAVELA 23/12) More than eight: the bits of the contexts' slot mask past its
        // first byte, which the title's initialiser does not store. No context has taken a
        // slot yet: only the recording threads' do, and the call below makes them. So the
        // mask is its first byte whole and nothing above it, and only then is it widened:
        // any other value is left as it is and said (the threads past the eighth then find
        // no slot, which the line of their contexts says too).
        let threads = BUILT + live.added.len();
        if threads > 8 && PLACED.load(Ordering::Acquire) {
            // SAFETY: four aligned bytes of the title's data in its mapped image, which
            // only the title's taking and giving back of a slot touch, with locked
            // instructions as this is.
            let mask = unsafe { &*((live.base + s.context_mask) as *const std::sync::atomic::AtomicU32) };
            let (low, whole) = (slot_mask(threads) & 0xFF, slot_mask(threads));
            if let Err(was) = mask.compare_exchange(low, whole, Ordering::AcqRel, Ordering::Acquire) {
                tracing::error!(
                    "recording threads: the contexts' slot mask was {was:#x} before the threads were made, not {low:#x}; left as it was"
                );
            }
        }
    });
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(RUN_PHASES.load(Ordering::Acquire)) };
    static RAISED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let _kept = larp_hle::timeline::span(larp_hle::timeline::What::Phases, 0, 0);
    waves::frame_begins();
    let result = if crate::few_cores::raises() && !RAISED.swap(true, Ordering::Relaxed) {
        // The threads this first call makes are the recording threads.
        let (result, made) = larp_hle::modules::placement::threads_made(|| original(list, b, c, d));
        crate::few_cores::raise(&made, BUILT + LIVE.get().map_or(0, |live| live.added.len()));
        result
    } else {
        original(list, b, c, d)
    };
    waves::frame_ends();
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(say_contexts);
    result
}

/// Says, once the first call of `frame_run_render_phases` has made the recording threads, the
/// slot and the number each thread's context took (FAVELA 23/12): each its own, the slots 0 to
/// the last thread's and the numbers below twelve, or the title's state records are written
/// out of place. With more than eight threads the slots past 7 are what the widened mask is
/// for; the line is the proof of it in the log, and an error says what is not so.
fn say_contexts() {
    let Some(live) = LIVE.get() else { return };
    // (the title made the threads `LIVE` names only where `place` went in whole)
    if !PLACED.load(Ordering::Acquire) {
        return;
    }
    let s = live.table;
    let threads = BUILT + live.added.len();
    let workers = live.homes[s.workers];
    let stride = s.tables[s.workers].stride;
    let (mut slots, mut numbers) = (Vec::with_capacity(threads), Vec::with_capacity(threads));
    for k in 0..threads {
        // SAFETY: the element of thread `k` in the table of the recording threads, which is
        // ours and has room for sixteen; the title stored the thread's context there in the
        // call that just returned, and a context is as long as both fields need.
        let (slot, number) = unsafe {
            match ((workers + k * stride + s.worker_context) as *const usize).read() {
                0 => (-1, -1),
                context => (((context + s.context_slot_at) as *const i32).read(), ((context + s.context_number_at) as *const i32).read()),
            }
        };
        slots.push(slot);
        numbers.push(number);
    }
    // SAFETY: the two masks, in the title's mapped image.
    let (mask, free) = unsafe { (((live.base + s.context_mask) as *const u32).read(), ((live.base + s.context_numbers) as *const u16).read()) };
    if contexts_each_their_own(&slots, &numbers) {
        tracing::info!(
            "recording threads: their contexts' slots {slots:?} and numbers {numbers:?}, each its own; slots left in the mask {mask:#x}, numbers left {free:#x}"
        );
    } else {
        tracing::error!(
            "recording threads: their contexts' slots {slots:?} and numbers {numbers:?} are NOT each its own (slots 0 to {}, numbers below 12): \
             the title's state records are written out of place; slots left in the mask {mask:#x}, numbers left {free:#x}",
            threads - 1
        );
    }
}

/// Whether the recording threads' contexts took each a slot of its own among 0 to their count
/// less one, and each a number of its own below twelve.
fn contexts_each_their_own(slots: &[i32], numbers: &[i32]) -> bool {
    let own = |all: &[i32], below: i32| {
        let mut seen = 0u32;
        all.iter().all(|&x| {
            let new = (0..below).contains(&x) && seen & (1 << x) == 0;
            seen |= 1u32.checked_shl(x as u32).unwrap_or(0);
            new
        })
    };
    own(slots, slots.len() as i32) && own(numbers, 12)
}

/// The function of `reset` as it was.
static RESET: AtomicUsize = AtomicUsize::new(0);

/// In place of the function that sets every element of an array to -1: the
/// function, then the same for the added threads' elements.
extern "system" fn reset(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(RESET.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    if let Some(live) = LIVE.get() {
        let i = live.table.reset.1;
        let stride = live.table.tables[i].stride;
        // SAFETY: elements of an array of ours.
        live.added_elements(i, |element, _| unsafe { std::ptr::write_bytes(element as *mut u8, 0xFF, stride) });
    }
    result
}

/// After call `k` of `built`, whose rcx was `first`: the same for each
/// added thread's element, which lies as far behind the build's last as
/// its index says.
fn built(first: usize, k: usize) {
    let Some(live) = LIVE.get() else { return };
    let built = &live.table.built[k];
    let (count, _) = elements(built.by, 0);
    let rel = i32::from_le_bytes([built.call.bytes[1], built.call.bytes[2], built.call.bytes[3], built.call.bytes[4]]);
    let callee = (live.base + built.call.rva + 5).wrapping_add_signed(rel as isize);
    for &row in built.rows {
        let last = first.wrapping_add_signed(row);
        for (k, &index) in live.added.iter().enumerate() {
            let added = match built.into {
                Some(table) => live.homes[table] + element(built.by, k, index) * built.stride,
                None => last + (element(built.by, k, index) - (count - 1)) * built.stride,
            };
            // SAFETY: an element of an array of ours, or of an object the
            // title allocated as long as `grown` says; the function is the
            // one the title's call names, which takes the element only.
            unsafe {
                match built.act {
                    Act::Call => {
                        let call: extern "system" fn(usize) -> usize = std::mem::transmute(callee);
                        call(added);
                    }
                    Act::Copy => std::ptr::copy_nonoverlapping(last as *const u8, added as *mut u8, built.stride),
                }
            }
        }
    }
}

/// The functions that make and that refresh the slots' viewports, as they
/// were.
static VIEWPORTS_CREATE: AtomicUsize = AtomicUsize::new(0);
static VIEWPORTS_REFRESH: AtomicUsize = AtomicUsize::new(0);

/// The added threads' viewports of the table of seven: allocated if the
/// build's last is and they are not, and its bytes.
fn slot_viewports() {
    let Some(live) = LIVE.get() else { return };
    let v = &live.table.slot_viewports;
    let table = live.homes[v.table] as *mut usize;
    // SAFETY: the table of ours, as long as the highest index needs; the
    // title's allocator, on a thread of the title's.
    unsafe {
        let last = table.add(BUILT + 1).read();
        if last == 0 {
            return;
        }
        let allocate: extern "system" fn(usize) -> usize = std::mem::transmute(live.base + v.allocate);
        for &index in live.added {
            // A thread's slot, and the one after it.
            for entry in [index as usize + 1, index as usize + 2] {
                let mut viewport = table.add(entry).read();
                if viewport == 0 {
                    viewport = allocate(v.size);
                    if viewport == 0 {
                        continue;
                    }
                }
                std::ptr::copy_nonoverlapping(last as *const u8, viewport as *mut u8, v.size);
                table.add(entry).write(viewport);
            }
        }
    }
}

extern "system" fn viewports_create(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(VIEWPORTS_CREATE.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    slot_viewports();
    result
}

extern "system" fn viewports_refresh(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(VIEWPORTS_REFRESH.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    slot_viewports();
    result
}

/// The particle manager's three arrays at its end: (offset, bytes, fill).
fn particle_arrays(s: &Subrender) -> ([(usize, usize, u8); 3], usize) {
    let all = *s.added.iter().max().unwrap_or(&0) as usize + 1;
    let mut at = s.particles.size;
    let arrays = s.particles.arrays.map(|(_, stride, fill)| {
        let array = (at, all * stride, fill);
        at += (all * stride).next_multiple_of(8);
        array
    });
    (arrays, at.next_multiple_of(16))
}

/// The particle manager's constructor as it was.
static PARTICLES: AtomicUsize = AtomicUsize::new(0);

/// In place of the particle manager's constructor: the constructor, then
/// the arrays at the object's end filled as it fills the build's.
extern "system" fn particles(this: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> usize = unsafe { std::mem::transmute(PARTICLES.load(Ordering::Acquire)) };
    let result = original(this, b, c, d);
    if let Some(live) = LIVE.get() {
        for (at, bytes, fill) in particle_arrays(live.table).0 {
            // SAFETY: the object is allocated as long as these arrays need.
            unsafe { std::ptr::write_bytes((this + at) as *mut u8, fill, bytes) };
        }
    }
    result
}

/// The async queue's length with an event for every slot.
fn async_queue_size(s: &Subrender) -> usize {
    (s.async_queue.events_at + (*s.added.iter().max().unwrap_or(&0) as usize + 2) * 8).next_multiple_of(16)
}

/// In place of the call of the async queue's constructor: the call, then
/// an event for every slot behind the build's six.
extern "system" fn async_queue(this: usize, b: usize, c: usize, d: usize) -> usize {
    let Some(live) = LIVE.get() else { return 0 };
    let q = &live.table.async_queue;
    let rel = i32::from_le_bytes([q.construct.bytes[1], q.construct.bytes[2], q.construct.bytes[3], q.construct.bytes[4]]);
    let target = (live.base + q.construct.rva + 5).wrapping_add_signed(rel as isize);
    // SAFETY: the constructor the title's call names, and its own maker of
    // these events; the object is allocated as long as the events need.
    unsafe {
        let constructor: extern "system" fn(usize, usize, usize, usize) -> usize = std::mem::transmute(target);
        let result = constructor(this, b, c, d);
        let create: extern "system" fn() -> usize = std::mem::transmute(live.base + q.event_create);
        for slot in BUILT + 1..(async_queue_size(live.table) - q.events_at) / 8 {
            ((this + q.events_at + slot * 8) as *mut usize).write(create());
        }
        // (`LARP_PARALLEL_COMPUTE`: a ring of the queue's for each added thread's compute context)
        parallel::queue_made(this, std::mem::transmute::<usize, extern "system" fn(usize) -> usize>(live.base + live.table.slot_viewports.allocate));
        result
    }
}

/// `mov byte [rax + flag], 1` as the title has it, then the index byte:
/// the thread's number (sil) for the build's five, an added one's from
/// `added`, which are consecutive.
fn index_store_stub(s: &Subrender) -> Vec<u8> {
    let mut stub = s.index_store.old.to_vec();
    stub.extend([0x40, 0x80, 0xFE, BUILT as u8, 0x72, 0x04]); // cmp sil, 5; jb +4
    stub.extend([0x40, 0x80, 0xC6, s.added[0] - BUILT as u8]); // add sil, first - 5
    stub.extend([0x40, 0x88, 0xB0]); // mov [rax + index], sil
    stub.extend((s.index_at as u32).to_le_bytes());
    stub.push(0xC3);
    stub
}

/// `movzx r10d, byte [rax + index]` as the title has it, then the
/// thread's number from an added thread's index byte.
fn tag_stub(s: &Subrender) -> Vec<u8> {
    let mut stub = s.tag_index.old.to_vec();
    stub.extend([0x41, 0x80, 0xFA, s.added[0], 0x72, 0x04]); // cmp r10b, first; jb +4
    stub.extend([0x41, 0x83, 0xEA, s.added[0] - BUILT as u8]); // sub r10d, first - 5
    stub.push(0xC3);
    stub
}

/// The recording threads to run, if more than the build's: what
/// `LARP_SUBRENDER_WORKERS` asks for (up to `most`), else `usual`, or fewer
/// on a processor of few cores with `LARP_FEW_CORES` ([`crate::few_cores`]).
fn asked(usual: usize, most: usize) -> Option<usize> {
    asked_of(std::env::var("LARP_SUBRENDER_WORKERS").ok().as_deref(), usual, most, crate::few_cores::workers)
}

/// [`asked`] of the variable's value, with `by_itself` saying how many of the usual number
/// this processor runs where nothing is asked.
fn asked_of(value: Option<&str>, usual: usize, most: usize, by_itself: impl FnOnce(usize) -> usize) -> Option<usize> {
    let Some(text) = value else {
        return (usual > BUILT).then(|| by_itself(usual));
    };
    match text.trim().parse::<usize>() {
        Ok(n) if n == BUILT => None,
        Ok(n) if (BUILT + 1..=most).contains(&n) => Some(n),
        _ => {
            tracing::warn!("recording threads: LARP_SUBRENDER_WORKERS={text} is not {BUILT} to {most}; the title keeps its {BUILT}");
            None
        }
    }
}

/// The contexts' slot mask for `threads` recording threads: a bit for each.
fn slot_mask(threads: usize) -> u32 {
    (1u32 << threads) - 1
}

/// The places of the title rewritten for the contexts' slot mask alone, for `threads`
/// recording threads: the mask's first byte in its initialiser for any number, and for more
/// than eight (FAVELA 23/12) the taking and the giving back of a slot on 32 bits. With eight
/// or fewer not a byte more than before.
fn mask_rewrites(s: &Subrender, threads: usize) -> Vec<(&'static str, usize, &'static [u8], Vec<u8>)> {
    let first = &s.context_slots;
    let mut new = first.old.to_vec();
    *new.last_mut().expect("the store's immediate") = slot_mask(threads) as u8;
    let mut all = vec![("the contexts' slot mask", first.rva, first.old, new)];
    if threads > 8 {
        all.push(("the taking of a context's slot", s.context_take.rva, s.context_take.old, s.context_take.new.to_vec()));
        all.push(("the giving back of a context's slot", s.context_give.rva, s.context_give.old, s.context_give.new.to_vec()));
    }
    all
}

/// Gives the title in the image at `base` the recording threads
/// [`asked`] says, if it is a build we have the table
/// for. Call before any other hook is placed (a detour's moved
/// instructions would keep an address this aims elsewhere) and before the
/// title runs.
pub fn recording_threads(blake3_hex: &str, base: usize) {
    let Some(s) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.subrender) else {
        tracing::warn!("hook: none for this build (recording threads); the title keeps its {BUILT}");
        return;
    };
    // Ten at most: every context of the title's takes one of twelve numbers. Eight unless
    // more are asked for: nine and ten have not been measured to be worth their threads.
    // FAVELA (26/12, catalog item 3): with the title's async compute on, a
    // recording thread takes two of the twelve context numbers, so the
    // expansion below is what the switch is turned off for. Asked for, the
    // title keeps its build as it is: nothing below runs, its own
    // `mov ..., 1` stands, and its async work goes to its own queues.
    if title_async_compute() {
        tracing::info!("recording threads: the title keeps its {BUILT} and its async compute (LARP_TITLE_ASYNC_COMPUTE=1)");
        return;
    }
    let most = (BUILT + s.added.len().min(larp_loader::MAX_ADDED)).min(MOST);
    let Some(threads) = asked(most.min(USUAL), most) else { return };
    let added = &s.added[..threads - BUILT];
    let Some(tls) = larp_loader::title_tls_index() else {
        tracing::warn!("recording threads: the title's TLS index is not known; the title keeps its {BUILT}");
        return;
    };
    let highest = *s.added.iter().max().unwrap_or(&0);

    // 1. The arrays.
    let moved: Vec<larp_loader::Moved> = s
        .tables
        .iter()
        .map(|t| larp_loader::Moved { rva: t.rva as u32, len: t.len as u32, room: room(t, highest) as u32, sites: t.sites, extra: t.extra, fields: t.fields })
        .collect();
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`; no title code has run and no hook is placed.
    let homes = match unsafe { larp_loader::move_data(base, &moved) } {
        Ok(homes) => homes,
        Err(e) => {
            tracing::warn!("recording threads: the title's arrays not moved: {e}; the title keeps its {BUILT}");
            return;
        }
    };
    let sites: u32 = s.tables.iter().map(|t| t.sites).sum();
    tracing::debug!("hook: recording threads: {} arrays moved, {sites} instructions aimed at them", s.tables.len());
    let live = LIVE.get_or_init(|| Live { table: s, base, homes, added });
    for (i, t) in s.tables.iter().enumerate() {
        if t.fill == Fill::Ones {
            // SAFETY: elements of an array of ours.
            live.added_elements(i, |element, _| unsafe { std::ptr::write_bytes(element as *mut u8, 0xFF, t.stride) });
        }
    }

    // Before `place`: no hook that reads it runs yet.
    let cache = cache_asked();
    CACHE.store(cache, Ordering::Relaxed);
    match place(s, base, tls, threads) {
        Ok(replayed) => {
            PLACED.store(true, Ordering::Release);
            tracing::info!(
                "recording threads: {threads} (index bytes {added:?} for the added ones), {replayed} setters reach each; async compute {}; added threads' lookups: {} (LARP_SUBRENDER_CACHE)",
                if larp_hle::parallelpair::asked() { "as LARP_PARALLEL_COMPUTE says" } else { "off" },
                if cache { "per-thread cache, 64 shards" } else { "one lock" }
            );
            waves::install(blake3_hex, base, s.run_phases);
        }
        Err(e) => tracing::warn!("recording threads: {e}; the title keeps its {BUILT}"),
    }
}

/// Whether the title's async compute stays, with room for a second context of each of `threads` ([`parallel`]).
fn parallel_compute(base: usize, threads: usize) -> Result<bool, String> {
    use larp_hle::parallelpair;
    if !parallelpair::asked() {
        return Ok(false);
    }
    // SAFETY: the table [`place`] goes by is for this exact image, mapped at `base`, and so are the places there; no title code runs yet.
    match unsafe { parallel::install(base, threads) } {
        Ok(()) => {
            parallelpair::placed(threads);
            Ok(true)
        }
        Err((false, why)) => {
            parallelpair::refused(&why);
            Ok(false)
        }
        Err((true, why)) => Err(format!("room for the async compute went in by half and could not be taken back: {why}")),
    }
}

/// Steps 3 to 5, the count last: with any of them missing the title keeps
/// its five threads.
fn place(s: &'static Subrender, base: usize, tls: u32, threads: usize) -> Result<usize, String> {
    // SAFETY (every call below): the table is for this exact image (its
    // hash), mapped at `base`; each patch compares the bytes it replaces,
    // each detour decodes the function it is placed in, and no title code
    // runs yet.
    let patch = |what: &str, rva: usize, old: &[u8], new: &[u8]| unsafe {
        larp_loader::patch(base + rva, old, new).map_err(|e| format!("{what} at title+{rva:#x} not patched: {e}"))
    };
    let ends = |starts: &[usize]| -> Result<Vec<(usize, usize)>, String> {
        let rvas: Vec<u32> = starts.iter().map(|&f| f as u32).collect();
        unsafe { larp_loader::function_ends(base, &rvas) }
            .iter()
            .zip(starts)
            .map(|(end, &start)| end.map(|end| (base + start, base + end as usize)).ok_or(format!("title+{start:#x} is no function of the image")))
            .collect()
    };
    let detour = |what: &str, rva: usize, hook: usize, original: &AtomicUsize| -> Result<(), String> {
        let (start, end) = ends(&[rva])?[0];
        unsafe { larp_loader::detour_found(start, end, hook, original) }.map_err(|e| format!("{what} at title+{rva:#x} not placed: {e}"))
    };
    let with_last = |site: &larp_game::subrender::Site, last: &[u8]| -> Vec<u8> {
        let mut new = site.old.to_vec();
        let at = new.len() - last.len();
        new[at..].copy_from_slice(last);
        new
    };

    // 3. The setters.
    larp_loader::replay_bytes(tls, s.flag_at, s.index_at);
    let dirty = LIVE.get().map_or(0, |live| live.homes[s.dirty_words]);
    larp_loader::replay_dirty(std::array::from_fn(|row| dirty + s.tables[s.dirty_words].rows[row]));
    let starts: Vec<usize> = s.replay.iter().map(|&(start, _)| start).collect();
    let functions: Vec<(usize, usize, u32)> = ends(&starts)?.iter().zip(s.replay).map(|(&(start, end), &(_, dirty))| (start, end, dirty)).collect();
    let failed = unsafe { larp_loader::replay_install(&functions) };
    if let Some((at, e)) = failed.first() {
        return Err(format!("{} of {} setters not detoured, the first at {at:#x}: {e}", failed.len(), s.replay.len()));
    }

    // 5. Arrays inside objects, and elements the title constructs.
    let p = &s.particles;
    let (arrays, size) = particle_arrays(s);
    patch("the particle manager's size", p.alloc.rva, p.alloc.old, &with_last(&p.alloc, &(size as u32).to_le_bytes()))?;
    patch("the particle manager's size", p.free.rva, p.free.old, &with_last(&p.free, &(size as u32).to_le_bytes()))?;
    detour("the particle manager's constructor", p.constructor, particles as *const () as usize, &PARTICLES)?;
    for &(rva, array) in p.uses {
        patch("a particle array's offset", rva, &(p.arrays[array].0 as u32).to_le_bytes(), &(arrays[array].0 as u32).to_le_bytes())?;
    }
    let q = &s.async_queue;
    let size = (async_queue_size(s) as u32).to_le_bytes();
    patch("the async queue's size", q.alloc.rva, q.alloc.old, &with_last(&q.alloc, &size))?;
    patch("the async queue's size", q.free.rva, q.free.old, &with_last(&q.free, &size))?;
    unsafe { larp_loader::call_site(base + q.construct.rva, &q.construct.bytes, async_queue as *const () as usize) }
        .map_err(|e| format!("the async queue's constructor call not replaced: {e}"))?;
    for (k, b) in s.built.iter().enumerate() {
        unsafe { larp_loader::call_after(base + b.call.rva, &b.call.bytes, built, k) }
            .map_err(|e| format!("the call at title+{:#x} not replaced: {e}", b.call.rva))?;
    }
    for (site, size) in s.grown {
        patch("an object's size", site.rva, site.old, &with_last(site, &size.to_le_bytes()))?;
    }
    detour("the slot viewports' maker", s.slot_viewports.create, viewports_create as *const () as usize, &VIEWPORTS_CREATE)?;
    detour("the slot viewports' refresh", s.slot_viewports.refresh, viewports_refresh as *const () as usize, &VIEWPORTS_REFRESH)?;
    detour("the reset of an array", s.reset.0, reset as *const () as usize, &RESET)?;

    // 4. Counted or encoded by thread.
    unsafe { larp_loader::call_stub(base + s.tag_index.rva, s.tag_index.old, &tag_stub(s)) }
        .map_err(|e| format!("the waiter's tag at title+{:#x} not patched: {e}", s.tag_index.rva))?;
    unsafe { larp_loader::call_stub(base + s.index_store.rva, s.index_store.old, &index_store_stub(s)) }
        .map_err(|e| format!("the index byte's store at title+{:#x} not patched: {e}", s.index_store.rva))?;
    // Every rank the table of ours has an entry for; the title fills as
    // many as it has threads and the rest stay 0, which is what a rank
    // without an entry gets.
    for bound in &s.rank_bounds {
        patch("a rank bound", bound.rva, bound.old, &with_last(bound, &[(BUILT + s.added.len() - 1) as u8]))?;
    }
    let routines: [unsafe extern "C" fn(); 6] = [
        larp_track_load_first,
        larp_track_store_first,
        larp_track_clear_second,
        larp_track_load_second,
        larp_track_store_second,
        larp_track_clear_first,
    ];
    for (site, routine) in s.track_slots.iter().zip(routines) {
        // `jmp [rip]` and the routine's address: the title's call of the
        // stub goes on into the routine, which returns to the title.
        let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
        stub.extend((routine as usize as u64).to_le_bytes());
        unsafe { larp_loader::call_stub(base + site.rva, site.old, &stub) }
            .map_err(|e| format!("a state record's slot at title+{:#x} not patched: {e}", site.rva))?;
    }
    let views: [unsafe extern "C" fn(); 2] = [larp_shadow_view_r12, larp_shadow_view_r15];
    for (site, routine) in s.shadow_views.iter().zip(views) {
        let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
        stub.extend((routine as usize as u64).to_le_bytes());
        unsafe { larp_loader::call_stub(base + site.rva, site.old, &stub) }
            .map_err(|e| format!("a shadow map's view at title+{:#x} not patched: {e}", site.rva))?;
    }
    unsafe { larp_loader::call_after(base + s.track_made.rva, &s.track_made.bytes, track_made, 0) }
        .map_err(|e| format!("the state record's clearing at title+{:#x} not replaced: {e}", s.track_made.rva))?;
    // (the mask's first byte; for more than eight threads, FAVELA 23/12, its taking and
    // giving back on 32 bits too; the bits past the byte are stored in `run_phases`)
    for (what, rva, old, new) in mask_rewrites(s, threads) {
        patch(what, rva, old, &new)?;
    }
    detour("frame_run_render_phases", s.run_phases, run_phases as *const () as usize, &RUN_PHASES)?;
    // FAVELA (30/12): off, or room made for it (`LARP_PARALLEL_COMPUTE`); where that cannot be had whole, off as ever.
    if !parallel_compute(base, threads)? {
        patch("async compute's switch", s.async_compute.rva, s.async_compute.old, &with_last(&s.async_compute, &[0]))?;
    }
    patch("the count", s.count.rva, s.count.old, &with_last(&s.count, &(threads as u32).to_le_bytes()))?;
    Ok(s.replay.len())
}

#[cfg(test)]
mod tests {
    // Port of larpcity/larp#2697 (DriifterSelf), GPL-3.0: the first three
    // tests are upstream's, adapted; the last covers our `=0` path.
    use super::*;

    #[test]
    fn track_cell_tls_returns_stable_pointers_and_observes_in_place_reset() {
        let entry = 0x1000_2040usize;
        let p1 = track_cell(entry, BUILT, 0);
        let p2 = track_cell(entry, BUILT, 0);
        assert_eq!(p1, p2);
        // SAFETY: `track_cell` gives a cell of a leaked record.
        unsafe { (*p1).store(0xDEAD_BEEF, Ordering::Relaxed) };
        track_made(entry, 0);
        assert_eq!(unsafe { (*p2).load(Ordering::Relaxed) }, 0);
        // Another kind and slot of the same record are other cells of it.
        let p3 = track_cell(entry, BUILT + 1, 1);
        assert_eq!(p3 as usize - p1 as usize, 3 * std::mem::size_of::<std::sync::atomic::AtomicU64>());

        // Another thread, with its own empty cache, finds the same cell.
        let other = std::thread::spawn(move || track_cell(entry, BUILT, 0) as usize).join().unwrap();
        assert_eq!(other, p1 as usize);
    }

    #[test]
    fn track_cell_tls_slot_collision_keeps_both_records_right() {
        // Two records in the same cache slot: each lookup still gives its own.
        let a = 0x2000_0000usize;
        let idx = hash_usize(a) & (TRACK_TLS_SIZE - 1);
        let b = (1..1_000_000usize).map(|k| a + k * 16).find(|&b| hash_usize(b) & (TRACK_TLS_SIZE - 1) == idx).unwrap();
        let pa = track_cell(a, BUILT, 0);
        let pb = track_cell(b, BUILT, 0);
        assert_ne!(pa, pb);
        assert_eq!(track_cell(a, BUILT, 0), pa);
        assert_eq!(track_cell(b, BUILT, 0), pb);
    }

    #[test]
    fn shadow_view_tls_copies_first_view_and_reuses_slot() {
        let mut first_view = [0u8; 32];
        for (i, b) in first_view.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(3);
        }
        let table = [first_view.as_ptr() as usize];
        let table_ptr = table.as_ptr() as usize;
        let row = &table_ptr as *const usize as usize;
        let v1 = shadow_view(row, 5 << 4, 0);
        let v2 = shadow_view(row, 5 << 4, 0);
        assert_eq!(v1, v2);
        // SAFETY: `shadow_view` gives a leaked 32-byte `View`.
        let copied = unsafe { std::slice::from_raw_parts(v1 as *const u8, 32) };
        assert_eq!(copied, &first_view);
        // Another thread byte is another view.
        assert_ne!(shadow_view(row, 6 << 4, 0), v1);
    }

    #[test]
    fn hash_usize_spreads_power_of_two_spaced_addresses_across_shards_and_tls() {
        let mut shards = std::collections::HashSet::new();
        let mut slots = std::collections::HashSet::new();
        for i in 0..64usize {
            let h = hash_usize(0x1_0000_0000usize + i * 4096);
            shards.insert(h & (SHARDS - 1));
            slots.insert(h & (TRACK_TLS_SIZE - 1));
        }
        assert!(shards.len() >= 32, "expected wide shard spread, got {}", shards.len());
        assert!(slots.len() >= 56, "expected wide TLS spread, got {}", slots.len());
    }

    #[test]
    fn cache_off_uses_one_lock_and_stable_cells() {
        for h in [0usize, 1, 63, 64, usize::MAX] {
            assert_eq!(shard(h, false), 0);
        }
        let entry = 0x3000_0040usize;
        let a = track_cell_slow(entry, false);
        let b = track_cell_slow(entry, false);
        assert!(std::ptr::eq(a, b));
        assert!(TRACK[0].read().unwrap().as_ref().is_some_and(|map| map.contains_key(&entry)));
        let key = (0x4000_0000usize, 6, 1);
        assert_eq!(shadow_view_slow(key, 12345, false), shadow_view_slow(key, 0, false));
        assert!(SHADOW_VIEWS[0].read().unwrap().as_ref().is_some_and(|map| map.contains_key(&key)));
    }
}

/// FAVELA (23/12): nine and ten recording threads.
#[cfg(test)]
mod ten_tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

    fn table() -> &'static Subrender {
        larp_game::hooks::hooks(BUILD).and_then(|h| h.subrender).expect("the build's table")
    }

    /// Eight where nothing is asked, with ten the most; nine and ten only by name.
    #[test]
    fn eight_unless_more_are_asked_for() {
        let same = |n: usize| n;
        assert_eq!(asked_of(None, USUAL, MOST, same), Some(8));
        assert_eq!(asked_of(None, USUAL, MOST, |n| n.min(6)), Some(6), "a processor of few cores");
        for (text, threads) in [("6", Some(6)), ("8", Some(8)), ("9", Some(9)), (" 10 ", Some(10)), ("5", None), ("4", None), ("11", None), ("ten", None)] {
            assert_eq!(asked_of(Some(text), USUAL, MOST, same), threads, "{text:?}");
        }
        // (the most the table's index bytes and the title's twelve context numbers give)
        let s = table();
        assert_eq!((BUILT + s.added.len().min(larp_loader::MAX_ADDED)).min(MOST), 10);
        assert!(1 + MOST <= 12, "the render thread's context and one for each thread");
    }

    /// With eight threads or fewer not a byte more of the title is rewritten than before;
    /// with nine or ten, the taking and the giving back of a slot too.
    #[test]
    fn the_mask_is_widened_only_past_eight() {
        let s = table();
        for threads in 6..=8 {
            let all = mask_rewrites(s, threads);
            assert_eq!(all.len(), 1, "{threads}");
            let (_, rva, old, new) = &all[0];
            assert_eq!((*rva, *old), (s.context_slots.rva, s.context_slots.old));
            assert_eq!(new[..new.len() - 1], old[..old.len() - 1]);
            assert_eq!(*new.last().unwrap(), ((1u32 << threads) - 1) as u8);
        }
        for threads in 9..=10 {
            let all = mask_rewrites(s, threads);
            assert_eq!(all.iter().map(|r| r.1).collect::<Vec<_>>(), [s.context_slots.rva, s.context_take.rva, s.context_give.rva]);
            assert_eq!(*all[0].3.last().unwrap(), 0xFF, "the byte the initialiser stores");
            assert_eq!((all[1].2, &all[1].3[..]), (s.context_take.old, s.context_take.new));
            assert_eq!((all[2].2, &all[2].3[..]), (s.context_give.old, s.context_give.new));
        }
        assert_eq!((slot_mask(8), slot_mask(9), slot_mask(10)), (0xFF, 0x1FF, 0x3FF));
    }

    /// A record has cells for the slots 5 to 9, two each and each its own; a record just
    /// cleared has all ten at zero.
    #[test]
    fn a_record_has_cells_for_ten_threads() {
        let entry = 0x5000_0080usize;
        let value = |slot: usize, kind: usize| 1 + (slot * 2 + kind) as u64;
        let mut cells = std::collections::HashSet::new();
        for slot in BUILT..MOST {
            for kind in 0..2 {
                let cell = track_cell(entry, slot, kind);
                // SAFETY: `track_cell` gives a cell of a leaked record.
                unsafe { (*cell).store(value(slot, kind), Ordering::Relaxed) };
                assert!(cells.insert(cell as usize), "slot {slot} kind {kind}");
            }
        }
        assert_eq!(cells.len(), CELLS);
        for slot in BUILT..MOST {
            for kind in 0..2 {
                // SAFETY: as above.
                assert_eq!(unsafe { (*track_cell(entry, slot, kind)).load(Ordering::Relaxed) }, value(slot, kind));
            }
        }
        track_made(entry, 0);
        for slot in BUILT..MOST {
            for kind in 0..2 {
                // SAFETY: as above.
                assert_eq!(unsafe { (*track_cell(entry, slot, kind)).load(Ordering::Relaxed) }, 0);
            }
        }
    }

    #[test]
    fn the_contexts_slots_and_numbers_are_each_their_own_or_it_is_said() {
        assert!(contexts_each_their_own(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]));
        assert!(contexts_each_their_own(&[4, 3, 2, 1, 0], &[11, 2, 7, 4, 5]), "in any order");
        assert!(
            !contexts_each_their_own(&[0, 1, 2, 3, 4, 5, 6, 7, -1, -1], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
            "two without a slot: the mask as a byte"
        );
        assert!(!contexts_each_their_own(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 8], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]), "a slot twice");
        assert!(!contexts_each_their_own(&[0, 1, 2, 3, 4], &[1, 2, 3, 4, 12]), "a number past the records' twelve");
        assert!(!contexts_each_their_own(&[0, 1, 2, 3, 5], &[1, 2, 3, 4, 5]), "a slot past the threads");
        assert!(!contexts_each_their_own(&[0, 1, 2, 3, 4], &[1, 2, 3, 4, 4]), "a number twice");
    }

    /// Where the page's word of 32 bits is.
    const WORD: usize = 0x800;

    /// A page that can be run and written, with a word of 32 bits in it for the title's code
    /// to take as its mask.
    struct Page(usize);

    impl Page {
        fn new() -> Self {
            use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
            // SAFETY: a page of our own.
            let page = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) };
            assert!(!page.is_null(), "a page to run");
            Page(page as usize)
        }

        fn word(&self) -> &AtomicU32 {
            // SAFETY: four aligned bytes of the page, which lives as long as `self`.
            unsafe { &*((self.0 + WORD) as *const AtomicU32) }
        }

        /// Puts `code` at `at` in the page, with each 32-bit displacement that ends an
        /// instruction at one of `ends` (bytes into `code`) aimed at the page's word.
        fn put(&self, at: usize, code: &[u8], ends: &[usize]) {
            let mut code = code.to_vec();
            for &end in ends {
                let rel = WORD as i32 - (at + end) as i32;
                code[end - 4..end].copy_from_slice(&rel.to_le_bytes());
            }
            // SAFETY: inside the page.
            unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), (self.0 + at) as *mut u8, code.len()) };
        }
    }

    impl Drop for Page {
        fn drop(&mut self) {
            // SAFETY: the page `new` made.
            unsafe { windows_sys::Win32::System::Memory::VirtualFree(self.0 as *mut _, 0, windows_sys::Win32::System::Memory::MEM_RELEASE) };
        }
    }

    /// The title's taking of a slot (`take`: the bytes of `context_take`, old or new) as a
    /// function at `at` in the page: the bytes, then a return with the slot in eax.
    fn taking(page: &Page, at: usize, take: &[u8]) -> extern "C" fn() -> i32 {
        let mut code = take.to_vec();
        code.push(0xC3);
        page.put(at, &code, &[6, 29]);
        // SAFETY: the code just put: it uses rcx, rdx, r8 and rax, and returns.
        unsafe { std::mem::transmute(page.0 + at) }
    }

    /// The title's giving back of a slot as a function at `at` in the page: `cmp ecx, -1; je
    /// (the return); mov eax, 1; shlx eax, eax, ecx` as the title has them before it, then the
    /// bytes of `context_give` (`give`, old or new), then the return.
    fn giving(page: &Page, at: usize, give: &[u8]) -> extern "C" fn(i32) {
        let mut code = vec![0x83, 0xF9, 0xFF, 0x74, 0x11, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC4, 0xE2, 0x71, 0xF7, 0xC0];
        code.extend_from_slice(give);
        code.push(0xC3);
        assert_eq!(code.len(), 23);
        page.put(at, &code, &[22]);
        // SAFETY: the code just put: it uses rcx and rax, and returns.
        unsafe { std::mem::transmute(page.0 + at) }
    }

    /// Whether this processor has what the title's two pieces of code use.
    fn runs_here() -> bool {
        std::arch::is_x86_feature_detected!("lzcnt") && std::arch::is_x86_feature_detected!("bmi2")
    }

    /// The widened taking gives the ten slots of a mask of ten bits, lowest first, then -1;
    /// the title's own, on a byte, does not see the bits past its eight.
    #[test]
    fn the_widened_taking_gives_ten_slots() {
        if !runs_here() {
            return;
        }
        let s = table();
        let page = Page::new();
        let wide = taking(&page, 0, s.context_take.new);
        let narrow = taking(&page, 0x100, s.context_take.old);
        page.word().store(slot_mask(10), Ordering::SeqCst);
        let got: Vec<i32> = (0..10).map(|_| wide()).collect();
        assert_eq!(got, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(page.word().load(Ordering::SeqCst), 0);
        assert_eq!(wide(), -1, "none left");
        assert_eq!(page.word().load(Ordering::SeqCst), 0);

        // The title's own: eight of a mask of eight, and nothing of the two bits past them.
        page.word().store(0xFF, Ordering::SeqCst);
        assert_eq!((0..8).map(|_| narrow()).collect::<Vec<i32>>(), [0, 1, 2, 3, 4, 5, 6, 7]);
        page.word().store(0x300, Ordering::SeqCst);
        assert_eq!(narrow(), -1, "the byte holds no bit");
        assert_eq!(page.word().load(Ordering::SeqCst), 0x300);
        // (and the widened one takes them)
        assert_eq!((wide(), wide(), wide()), (8, 9, -1));
    }

    /// Ten threads taking at once get the ten slots, each its own.
    #[test]
    fn ten_threads_take_ten_slots_at_once() {
        if !runs_here() {
            return;
        }
        let s = table();
        let page = Page::new();
        let wide = taking(&page, 0, s.context_take.new);
        for _ in 0..200 {
            page.word().store(slot_mask(10), Ordering::SeqCst);
            let start = std::sync::Barrier::new(10);
            let mut got: Vec<i32> = std::thread::scope(|scope| {
                let threads: Vec<_> = (0..10)
                    .map(|_| {
                        scope.spawn(|| {
                            start.wait();
                            wide()
                        })
                    })
                    .collect();
                threads.into_iter().map(|t| t.join().expect("a thread")).collect()
            });
            got.sort_unstable();
            assert_eq!(got, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
            assert_eq!(page.word().load(Ordering::SeqCst), 0);
        }
    }

    /// The widened giving back sets the bits of the slots 8 and 9, and nothing for -1; the
    /// title's own, on a byte, loses them.
    #[test]
    fn the_widened_giving_back_keeps_the_slots_past_eight() {
        if !runs_here() {
            return;
        }
        let s = table();
        let page = Page::new();
        let wide = giving(&page, 0, s.context_give.new);
        let narrow = giving(&page, 0x100, s.context_give.old);
        page.word().store(0, Ordering::SeqCst);
        wide(8);
        wide(9);
        assert_eq!(page.word().load(Ordering::SeqCst), 0x300);
        wide(-1);
        assert_eq!(page.word().load(Ordering::SeqCst), 0x300);
        wide(3);
        assert_eq!(page.word().load(Ordering::SeqCst), 0x308);
        // (a taking then a giving back come round)
        let take = taking(&page, 0x200, s.context_take.new);
        page.word().store(slot_mask(10), Ordering::SeqCst);
        let slots: Vec<i32> = (0..10).map(|_| take()).collect();
        for slot in slots {
            wide(slot);
        }
        assert_eq!(page.word().load(Ordering::SeqCst), slot_mask(10));

        page.word().store(0, Ordering::SeqCst);
        narrow(8);
        assert_eq!(page.word().load(Ordering::SeqCst), 0, "the byte takes no bit of the slot 8");
        narrow(3);
        assert_eq!(page.word().load(Ordering::SeqCst), 0x8);
    }
}
