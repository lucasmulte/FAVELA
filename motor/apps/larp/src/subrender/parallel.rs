// Ported from Darner (TrustNo1/Darner), request 1351, `native/crates/darner-pc/src/engine/parallel.rs`, GPL-3.0-or-later.
// Ours: every place is compared before the first is written, what was written is taken back where a later one fails, and the
// title's async work is turned on and off between frames ([`latched`]) with its contexts there from the start.
// The five places that ask once and keep the answer ([`MAKERS`]), and that what the title asks for is gathered up while it is off ([`turned`]):
// from PengVIn 0.3.3 (868b0c82), `crates/pengvin-game/src/recording_threads/passes.rs`, GPL-3.0-or-later.
//! The title's own asynchronous compute beside eight recording threads: `LARP_PARALLEL_COMPUTE=1` (`larp_gpu::parallelpair`).
//!
//! With it each recording thread has a second context, for the card's compute queues. The build counts on five such threads and the render
//! thread, so with more ([`super`]) it was turned off. What it has a fixed number of, and what is done about each:
//!
//! * **Rows of a texture's state record**: one for each context, twelve, an entry of eight bytes for each part of the texture in each. The size
//!   is worked out with one `lea r, [r + 2 r]` wherever it is needed (the allocation, the clearing, and five places that look for the clear
//!   value behind the rows): `[r + 4 r]` makes it twenty. The build's twelve stay the graphics contexts', the compute contexts get the ones
//!   behind them ([`context_made`]). So what else goes by twelve and is the graphics contexts' alone stays as it is: the arrays of what is drawn
//!   at once.
//! * **Six arrays by the row** which both kinds of context use, or may: moved to memory of ours, with room for all rows.
//! * **The record's twelve words at +0x50**, one for each context: the number of its list the texture was last noted in. A thirteenth would lie
//!   on the record's count. All six instructions that use them take a table of ours ([`WORDS`]).
//! * **The compute contexts' numbers**, a bit of a byte for each, six of them set: as many as there are threads. A context's number and five is
//!   its queue's number, which stands in the top byte of everything that is waited for: two places ask whether it is one of the six.
//!   From 11 on the build's numbers are its recording threads', and a place of a thread's own is worked out from them; for 5 to 10 that is none
//!   (-1). A compute context has none whatever its number ([`NO_PLACE`]).
//! * **By the queue's number**: what was sent last (moved), and the queue object's rings, six in a block of their own ([`queue_made`]).
//!
//! What passes need for async work is made (or not) while the title starts, by the mask as it is then. So where the switch may turn later, those
//! places get the answer they would have without a switch ([`made_for`]); what runs in a frame goes by the mask as ever.
use std::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, AtomicUsize, Ordering::*};

/// The build's rows, and those there are with this.
const BUILT_ROWS: usize = 12;
const ROWS: usize = 20;
/// The first compute queue's number.
const FIRST: u8 = 5;

/// `lea r, [r + 2 r]` of the rows' size: where its last byte is, that byte as it is and as it is to be.
const SIZES: [(usize, &[u8], &[u8]); 7] = [
    (0x48_D84C, &[0x8D, 0x04, 0x40], &[0x8D, 0x04, 0x80]),
    (0x48_D9B4, &[0x4B, 0x8D, 0x14, 0x40], &[0x4B, 0x8D, 0x14, 0x80]),
    (0x16_4EA3, &[0x48, 0x8D, 0x14, 0x52], &[0x48, 0x8D, 0x14, 0x92]),
    (0x193_E0A5, &[0x48, 0x8D, 0x0C, 0x49], &[0x48, 0x8D, 0x0C, 0x89]),
    (0x193_E0DA, &[0x48, 0x8D, 0x0C, 0x49], &[0x48, 0x8D, 0x0C, 0x89]),
    (0x50A_62BA, &[0x48, 0x8D, 0x0C, 0x49], &[0x48, 0x8D, 0x0C, 0x89]),
    (0x50A_6468, &[0x48, 0x8D, 0x0C, 0x49], &[0x48, 0x8D, 0x0C, 0x89]),
];

/// `lea ecx, [rax - 11]; cmp ecx, -7`: whether a queue's number is one of 5 to 10.
const CHECKS: [usize; 2] = [0x4DA_D00A, 0x4FB_0A5D];

/// An array of the build's: where it is, the length for all rows or queues, what fills it, and the 32-bit displacements of the
/// instructions that address it (each ends with its instruction).
struct Moved {
    rva: usize,
    len: usize,
    fill: u8,
    uses: &'static [usize],
}

const MOVED: [Moved; 7] = [
    // The number of the list a context last did it for, and what it was: 0x80 bytes each.
    Moved { rva: 0x75E_8F34, len: ROWS * 4, fill: 0, uses: &[0x4E3_D990, 0x4E3_DB64, 0x52A_0B16, 0x6B_622F, 0x4FA_2E1F] },
    Moved { rva: 0x75E_8F80, len: ROWS * 0x80, fill: 0, uses: &[0x4E3_D997, 0x4E3_DB6B, 0x52A_0B20, 0x6B_623C, 0x4FA_2E29] },
    // What was made of it then, 0x1E0 bytes each. (Behind the build's twelve lie pointers of its own.)
    Moved { rva: 0x75E_9580, len: ROWS * 0x1E0, fill: 0, uses: &[0x4E3_DAAA, 0x4E3_DC73, 0x52A_0F12, 0x6B_65CE, 0x4FA_31E9] },
    // What a context set aside to have it back later, 0x288 bytes each.
    Moved { rva: 0x766_3CF0, len: ROWS * 0x288, fill: 0, uses: &[0x53F_9FBA, 0x53F_A0AA] },
    // An object for each context, made at its first use, and what is to run when the context goes.
    Moved { rva: 0x75E_7EC0, len: ROWS * 8, fill: 0, uses: &[0x249_0D40, 0x4E6_B0A0] },
    Moved { rva: 0x75E_7F20, len: ROWS * 8, fill: 0, uses: &[0x249_0D5D, 0x4E6_B100] },
    // What was sent last to each queue. (The build fills its eleven with ones when it begins; nobody but these two looks at them.)
    Moved { rva: 0x75D_F050, len: 16 * 8, fill: 0xFF, uses: &[0x4FB_3B36, 0x9_4521] },
];

/// In what begins a compute context's list: the call that makes a thread's place of its number, and `mov eax, -1` for it.
const NO_PLACE: (usize, [u8; 5], [u8; 5]) = (0x555_E629, [0xE8, 0xB2, 0xBD, 0x92, 0xFF], [0xB8, 0xFF, 0xFF, 0xFF, 0xFF]);

/// `mov byte [numbers], 0x3F`: a bit for each compute context's number.
const NUMBERS: (usize, [u8; 7]) = (0x247_1140, [0xC6, 0x05, 0xCE, 0x6A, 0x17, 0x05, 0x3F]);
/// The call of `context_row(ctx)` in the constructor of a compute context, that function, and the word of rows nobody has.
const ROW_TAKEN: (usize, [u8; 5]) = (0x1BD_0875, [0xE8, 0x76, 0xD0, 0xF7, 0xFF]);
const TAKE_ROW: usize = 0x1B4_D8F0;
const FREE_ROWS: usize = 0x75E_7EB8;
/// In a context: its row.
const ROW: usize = 0x1_2190;

/// In the queue object: its rings' block, the number of the first, how many. A ring's length.
const RINGS: usize = 0x18;
const RINGS_FIRST: usize = 0x20;
const RINGS_COUNT: usize = 0x24;
const RING: usize = 0x210;
const BUILT_RINGS: u32 = 6;

/// The call that takes the async mask over for the frame just built (`latched = switch ? mask : 0`), that function, and the mask.
const LATCH: (usize, [u8; 5]) = (0x3D9_5E49, [0xE8, 0xE2, 0x36, 0x89, 0xFE]);
const LATCHES: usize = 0x262_9530;
const MASK: usize = 0x76B_8FE0;
/// Calls of "does this pass run async?" whose answer stays for good: where, the function it calls, its bit of the mask, and ours.
/// They set up the lighting, the particles, the fluid, and make and free what the rays use.
const MAKERS: [(usize, [u8; 5], usize, u32, extern "system" fn() -> u8); 5] = [
    (0x56F_EEEA, [0xE8, 0x51, 0x68, 0x0B, 0xFB], 0x7B_5740, 1, made_for::<1>),
    (0x577_9E44, [0xE8, 0x57, 0xCF, 0xF3, 0xFA], 0x6B_6DA0, 4, made_for::<4>),
    (0x577_9E4F, [0xE8, 0x8C, 0x42, 0xE6, 0xFB], 0x15D_E0E0, 8, made_for::<8>),
    (0x262_0A1C, [0xE8, 0x3F, 0x66, 0x0A, 0xFE], 0x6C_7060, 0x200, made_for::<0x200>),
    (0x262_1DB8, [0xE8, 0xA3, 0x52, 0x0A, 0xFE], 0x6C_7060, 0x200, made_for::<0x200>),
];
/// The title's byte that says its compute queues were made: what each of those calls returns where its bit is set.
const QUEUES_MADE: usize = 0xA94_3959;
/// The function the thread that draws ends a frame with: `push r15; push r14; push r13`.
const FRAME_ENDS: (usize, [u8; 6]) = (0x248_46D0, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55]);

static BASE: AtomicUsize = AtomicUsize::new(0);
static THREADS: AtomicUsize = AtomicUsize::new(0);
static MADE: AtomicU32 = AtomicU32::new(0);

/// For each texture (by the number at +0x12 of it) and row: the number of the context's list it was last noted in.
static WORDS: AtomicUsize = AtomicUsize::new(0);
const WORDS_EACH: usize = 32;

/// The instructions that use a record's words, and what does the same with [`WORDS`]. None of them hands flags on.
const WORD_USES: [(usize, [u8; 5], unsafe extern "C" fn()); 6] = [
    (0x4DB_D748, [0x41, 0x8B, 0x5C, 0xAD, 0x50], larp_word_load_first),
    (0x4DB_D7F2, [0x41, 0x89, 0x74, 0xAD, 0x50], larp_word_store_first),
    (0x4DB_E4EA, [0x47, 0x8B, 0x6C, 0xBE, 0x50], larp_word_load_second),
    (0x4DB_E584, [0x43, 0x89, 0x6C, 0xBE, 0x50], larp_word_store_second),
    (0x153_31EE, [0x41, 0x89, 0x54, 0x82, 0x50], larp_word_mark_r8),
    (0x153_3215, [0x41, 0x89, 0x54, 0x80, 0x50], larp_word_mark_r9),
];

unsafe extern "C" {
    fn larp_word_load_first();
    fn larp_word_store_first();
    fn larp_word_load_second();
    fn larp_word_store_second();
    fn larp_word_mark_r8();
    fn larp_word_mark_r9();
}

// Each keeps every register but the one the title's instruction loads. The texture, the row and the value are where the title's code has them there:
// first: r15, rbp, ebx or esi; second: rdi, r15, r13d or ebp; mark: the texture of the list's entry r8 or r9, rax, edx.
std::arch::global_asm!(
    "
    .globl larp_word_load_first
larp_word_load_first:
    push rax
    movzx eax, word ptr [r15 + 0x12]
    shl rax, 5
    add rax, rbp
    mov rbx, qword ptr [rip + {words}]
    mov ebx, dword ptr [rbx + rax*4]
    pop rax
    ret
    .globl larp_word_store_first
larp_word_store_first:
    push rax
    push rcx
    movzx eax, word ptr [r15 + 0x12]
    shl rax, 5
    add rax, rbp
    mov rcx, qword ptr [rip + {words}]
    mov dword ptr [rcx + rax*4], esi
    pop rcx
    pop rax
    ret
    .globl larp_word_load_second
larp_word_load_second:
    push rax
    movzx eax, word ptr [rdi + 0x12]
    shl rax, 5
    add rax, r15
    mov r13, qword ptr [rip + {words}]
    mov r13d, dword ptr [r13 + rax*4]
    pop rax
    ret
    .globl larp_word_store_second
larp_word_store_second:
    push rax
    push rcx
    movzx eax, word ptr [rdi + 0x12]
    shl rax, 5
    add rax, r15
    mov rcx, qword ptr [rip + {words}]
    mov dword ptr [rcx + rax*4], ebp
    pop rcx
    pop rax
    ret
    .globl larp_word_mark_r8
larp_word_mark_r8:
    push rax
    push rcx
    mov rcx, qword ptr [r8 + 8]
    movzx ecx, word ptr [rcx + 0x12]
    shl rcx, 5
    add rax, rcx
    mov rcx, qword ptr [rip + {words}]
    mov dword ptr [rcx + rax*4], edx
    pop rcx
    pop rax
    ret
    .globl larp_word_mark_r9
larp_word_mark_r9:
    push rax
    push rcx
    mov rcx, qword ptr [r9 + 8]
    movzx ecx, word ptr [rcx + 0x12]
    shl rcx, 5
    add rax, rcx
    mov rcx, qword ptr [rip + {words}]
    mov dword ptr [rcx + rax*4], edx
    pop rcx
    pop rax
    ret
    ",
    words = sym WORDS,
);

/// What was written over the title's code: where, what stands there now, and what stood there.
struct Written {
    at: usize,
    now: Vec<u8>,
    before: Vec<u8>,
}

/// The bytes at `at`.
///
/// # Safety
/// `len` bytes of the mapped image.
unsafe fn bytes(at: usize, len: usize) -> Vec<u8> {
    // SAFETY: by contract.
    unsafe { std::slice::from_raw_parts(at as *const u8, len) }.to_vec()
}

/// Every plain change of the title's bytes for `threads` compute contexts but the moved arrays': where, as it is, as it is to be.
fn changes(threads: usize) -> Vec<(usize, Vec<u8>, Vec<u8>)> {
    let mut all: Vec<(usize, Vec<u8>, Vec<u8>)> = SIZES.iter().map(|&(rva, old, new)| (rva, old.to_vec(), new.to_vec())).collect();
    let (last, count) = (FIRST + threads as u8 - 1, threads as u8);
    for rva in CHECKS {
        all.push((rva, vec![0x8D, 0x48, 0xF5, 0x83, 0xF9, 0xF9], vec![0x8D, 0x48, (last + 1).wrapping_neg(), 0x83, 0xF9, (count + 1).wrapping_neg()]));
    }
    all.push((NO_PLACE.0, NO_PLACE.1.to_vec(), NO_PLACE.2.to_vec()));
    let mut numbers = NUMBERS.1.to_vec();
    numbers[6] = ((1u32 << threads) - 1) as u8;
    all.push((NUMBERS.0, NUMBERS.1.to_vec(), numbers));
    all
}

/// The instructions a call of ours goes over, as they are.
fn calls<'a>() -> impl Iterator<Item = (usize, &'a [u8])> {
    let words = WORD_USES.iter().map(|(rva, old, _)| (*rva, old.as_slice()));
    let makers = MAKERS.iter().map(|(rva, old, ..)| (*rva, old.as_slice()));
    words.chain(makers).chain([(ROW_TAKEN.0, ROW_TAKEN.1.as_slice()), (LATCH.0, LATCH.1.as_slice()), (FRAME_ENDS.0, FRAME_ENDS.1.as_slice())])
}

/// Makes room for `threads` compute contexts. On an error the image is as it was, and the title's switch is to be turned off as without this;
/// `Err((true, _))`: it is not as it was, for what was written could not be taken back.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize, threads: usize) -> Result<(), (bool, String)> {
    let mut written = Vec::new();
    // SAFETY: as this function's contract.
    let Err(why) = (unsafe { write(base, threads, &mut written) }) else {
        BASE.store(base, Relaxed);
        THREADS.store(threads, Relaxed);
        return Ok(());
    };
    let mut half = false;
    for w in written.iter().rev() {
        // SAFETY: bytes this wrote, back to what they were; no title code runs yet.
        half |= unsafe { larp_loader::patch(w.at, &w.now, &w.before) }.is_err();
    }
    Err((half, why))
}

/// # Safety
/// As [`install`].
unsafe fn write(base: usize, threads: usize, written: &mut Vec<Written>) -> Result<(), String> {
    if !(1..=8).contains(&threads) {
        return Err(format!("no room for {threads} compute contexts"));
    }
    let mut all = changes(threads);
    for m in &MOVED {
        let home = larp_loader::near_data(base + m.rva, m.len).map_err(|e| e.to_string())?;
        // SAFETY: that many bytes of ours.
        unsafe { std::ptr::write_bytes(home as *mut u8, m.fill, m.len) };
        for &at in m.uses {
            let to = |target: usize| i32::try_from(target as i64 - (base + at + 4) as i64).map(|d| d.to_le_bytes().to_vec());
            let (old, new) = (to(base + m.rva), to(home));
            all.push((at, old.map_err(|e| e.to_string())?, new.map_err(|_| format!("title+{at:#x} does not reach"))?));
        }
    }
    // Every place, before the first is written.
    for (rva, old) in all.iter().map(|(rva, old, _)| (*rva, old.as_slice())).chain(calls()) {
        // SAFETY: code of the image, by contract.
        if unsafe { bytes(base + rva, old.len()) } != old {
            return Err(format!("title+{rva:#x} is not what it should be"));
        }
    }
    // (Never freed; the system gives only the pages that are used.)
    WORDS.store(Box::leak(vec![0u32; (1 << 16) * WORDS_EACH].into_boxed_slice()).as_ptr() as usize, Release);
    let mut step = |rva: usize, before: &[u8], put: &dyn Fn(usize) -> Result<(), larp_loader::DetourError>| -> Result<(), String> {
        put(base + rva).map_err(|e| format!("title+{rva:#x}: {e}"))?;
        // SAFETY: the bytes just written.
        written.push(Written { at: base + rva, now: unsafe { bytes(base + rva, before.len()) }, before: before.to_vec() });
        Ok(())
    };
    // SAFETY (all): by contract, and the bytes were just compared.
    step(ROW_TAKEN.0, &ROW_TAKEN.1, &|at| unsafe { larp_loader::call_site(at, &ROW_TAKEN.1, context_made as *const () as usize) })?;
    step(LATCH.0, &LATCH.1, &|at| unsafe { larp_loader::call_site(at, &LATCH.1, latched as *const () as usize) })?;
    for (rva, old, _, _, ours) in MAKERS {
        step(rva, &old, &|at| unsafe { larp_loader::call_site(at, &old, ours as *const () as usize) })?;
    }
    for (rva, old, routine) in WORD_USES {
        // `jmp [rip]` and the routine's address: the title's call of the stub goes on into the routine, which returns to the title.
        let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
        stub.extend((routine as usize as u64).to_le_bytes());
        step(rva, &old, &|at| unsafe { larp_loader::call_stub(at, &old, &stub) })?;
    }
    for (rva, old, new) in &all {
        step(*rva, old, &|at| unsafe { larp_loader::patch(at, old, new) })?;
    }
    step(FRAME_ENDS.0, &FRAME_ENDS.1, &|at| unsafe { larp_loader::detour(at, &FRAME_ENDS.1, &[], frame_ends as *const () as usize, &O_FRAME_ENDS) })
}

/// The function at [`FRAME_ENDS`] as it was.
static O_FRAME_ENDS: AtomicUsize = AtomicUsize::new(0);

/// In place of the function the thread that draws ends a frame with.
extern "system" fn frame_ends() -> u64 {
    // SAFETY: what the detour left there: the title's function, which takes nothing.
    let original: extern "system" fn() -> u64 = unsafe { std::mem::transmute(O_FRAME_ENDS.load(Acquire)) };
    larp_hle::parallelpair::draw_ended();
    original()
}

/// Every bit the title has set in the mask of what runs async, for while ours is 0.
static KEPT: AtomicU32 = AtomicU32::new(0);

/// In place of the call that takes the mask of what runs async over for the threads that draw the frame just built. That frame was built by the
/// mask as it stood, so it is taken over first; from here on the next frame is built, by the one that is written now, and it is taken over
/// with that one. So a frame is built and drawn by one mask, whenever the switch turns, and the title's own switch (whether the threads have a
/// compute context at hand) never does.
extern "system" fn latched() {
    let base = BASE.load(Relaxed);
    // SAFETY: the function the title's call names, which takes nothing; its variable, aligned.
    unsafe {
        let latch: extern "system" fn() = std::mem::transmute(base + LATCHES);
        latch();
        turned(&*((base + MASK) as *const AtomicU32), &KEPT, larp_hle::parallelpair::on());
    }
}

/// `mask` for the next frame: the title's own with `on`, none without. The title sets the mask whole and later ors bits into it, never takes one
/// out: over our 0 it is those bits alone that stand there, and they come to the others.
fn turned(mask: &AtomicU32, kept: &AtomicU32, on: bool) {
    let now = mask.load(Relaxed);
    let all = kept.fetch_or(now, Relaxed) | now;
    let next = if on { all } else { 0 };
    if next != now {
        mask.store(next, Relaxed);
    }
}

/// In place of the calls [`MAKERS`]: whether the pass `BIT` may ever run async, whichever way the switch stands now.
extern "system" fn made_for<const BIT: u32>() -> u8 {
    let base = BASE.load(Relaxed);
    // SAFETY: two variables of the title's image, the mask aligned.
    unsafe { answer(BIT, &*((base + MASK) as *const AtomicU32), &KEPT, &*((base + QUEUES_MADE) as *const AtomicU8)) }
}

/// What the title's function returns for `bit` with the mask as the title made it.
fn answer(bit: u32, mask: &AtomicU32, kept: &AtomicU32, made: &AtomicU8) -> u8 {
    if (mask.load(Relaxed) | kept.load(Relaxed)) & bit == bit { made.load(Relaxed) } else { 0 }
}

/// In place of the call that gives a compute context its row: that call, then the row goes back and it has one behind the build's.
extern "system" fn context_made(ctx: usize) -> usize {
    let base = BASE.load(Relaxed);
    // SAFETY: the function the title's call names, with its argument; the row it stored, and the word it took it from.
    unsafe {
        let take: extern "system" fn(usize) -> usize = std::mem::transmute(base + TAKE_ROW);
        let result = take(ctx);
        let (row, n) = ((ctx + ROW) as *mut u32, MADE.fetch_add(1, Relaxed));
        if (n as usize) < ROWS - BUILT_ROWS && row.read() < BUILT_ROWS as u32 {
            (*((base + FREE_ROWS) as *const AtomicU16)).fetch_or(1 << row.read(), AcqRel);
            row.write(BUILT_ROWS as u32 + n);
            tracing::info!("parallel compute: context {n} has row {}", BUILT_ROWS as u32 + n);
        } else {
            tracing::warn!("parallel compute: a context too many ({n}); it keeps row {}", row.read());
        }
        result
    }
}

/// Behind the constructor of the queue object (`this`): rings for all numbers. `allocate`: the title's own, for it frees them.
///
/// # Safety
/// `this` was just made and nobody else knows it.
pub(super) unsafe fn queue_made(this: usize, allocate: extern "system" fn(usize) -> usize) {
    // SAFETY: as this function's contract. (No threads: nobody asked for it.)
    unsafe { rings_for(THREADS.load(Relaxed) as u32, this, allocate) }
}

/// # Safety
/// As [`queue_made`].
unsafe fn rings_for(threads: u32, this: usize, allocate: extern "system" fn(usize) -> usize) {
    if threads <= BUILT_RINGS {
        return;
    }
    // SAFETY: the object as its constructor left it; the new block is as long as is written.
    unsafe {
        let (rings, count) = ((this + RINGS) as *mut usize, (this + RINGS_COUNT) as *mut u32);
        if ((this + RINGS_FIRST) as *const u8).read() != FIRST || count.read() != BUILT_RINGS {
            // (Without its ring an added thread's async work would go past the five there are: none is built.)
            larp_hle::parallelpair::broke("the compute queue's rings are not what they should be");
            let base = BASE.load(Relaxed);
            if base != 0 {
                turned(&*((base + MASK) as *const AtomicU32), &KEPT, false);
            }
            return;
        }
        let (old, new) = (rings.read(), allocate(threads as usize * RING));
        for n in 0..threads as usize {
            // (All are alike when they are new.)
            std::ptr::copy_nonoverlapping((old + n.min(BUILT_RINGS as usize - 1) * RING) as *const u8, (new + n * RING) as *mut u8, RING);
        }
        rings.write(new);
        count.write(threads);
        tracing::info!("parallel compute: {threads} rings");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the processor makes of `lea ecx, [rax - a]; cmp ecx, b; ja`.
    fn taken(number: u8, a: u8, b: u8) -> bool {
        u32::from(number).wrapping_add_signed(i32::from(a as i8)) > i32::from(b as i8) as u32
    }

    #[test]
    fn the_checks_take_just_the_queues_there_are() {
        assert!((0..=255).all(|n| taken(n, 0xF5, 0xF9) == (5..=10).contains(&n)), "the build's");
        for threads in 1..=8u8 {
            let last = FIRST + threads - 1;
            assert!((0..=255).all(|n| taken(n, (last + 1).wrapping_neg(), (threads + 1).wrapping_neg()) == (FIRST..=last).contains(&n)), "{threads}");
        }
    }

    #[test]
    fn the_sizes_are_those_of_twenty_rows() {
        for (_, old, new) in SIZES {
            let (o, n) = (old[old.len() - 1], new[new.len() - 1]);
            assert_eq!(old[..old.len() - 1], new[..new.len() - 1]);
            // The same register twice, and only the factor is another: 2 before, 4 now.
            assert_eq!((o >> 6, n >> 6, o & 0x3F, o & 7), (1, 2, n & 0x3F, o >> 3 & 7));
        }
        assert_eq!((3 * 32 / 8, 5 * 32 / 8), (BUILT_ROWS, ROWS));
        assert_eq!(BUILT_ROWS * 8, 0x60);
    }

    #[test]
    fn the_replaced_call_names_the_function_called() {
        let (at, old) = ROW_TAKEN;
        assert_eq!((at + 5).wrapping_add_signed(i32::from_le_bytes(old[1..].try_into().unwrap()) as isize), TAKE_ROW);
        let (at, old, _) = NO_PLACE;
        assert_eq!((at + 5).wrapping_add_signed(i32::from_le_bytes(old[1..].try_into().unwrap()) as isize), 0x4E8_A3E0);
        let (at, old) = LATCH;
        assert_eq!((at + 5).wrapping_add_signed(i32::from_le_bytes(old[1..].try_into().unwrap()) as isize), LATCHES);
        for (at, old, target, bit, _) in MAKERS {
            assert_eq!((at + 5).wrapping_add_signed(i32::from_le_bytes(old[1..].try_into().unwrap()) as isize), target);
            assert!(bit.is_power_of_two() && 0xDE4F & bit != 0, "{bit:#x} is one the title sets");
        }
    }

    /// A run that begins with it off and turns it on later: what is made at the start is made for both, as with the title's own mask.
    #[test]
    fn what_is_made_once_is_made_for_both_sides() {
        let (mask, kept, made) = (AtomicU32::new(0xDE4F), AtomicU32::new(0), AtomicU8::new(1));
        assert_eq!(answer(1, &mask, &kept, &made), 1, "before the first frame");
        turned(&mask, &kept, false);
        assert_eq!(mask.load(Relaxed), 0);
        for (_, _, _, bit, _) in MAKERS {
            assert_eq!(answer(bit, &mask, &kept, &made), 1, "{bit:#x}");
        }
        assert_eq!(answer(0x20, &mask, &kept, &made), 0, "a pass the title never runs async");
        made.store(0, Relaxed);
        assert_eq!(answer(1, &mask, &kept, &made), 0, "no compute queues");
    }

    /// The title ors 0x42 into the mask while it starts: with ours at 0 that must not be taken for the whole of it.
    #[test]
    fn a_bit_set_while_it_is_off_comes_to_the_others() {
        let (mask, kept) = (AtomicU32::new(0x9E0D), AtomicU32::new(0));
        turned(&mask, &kept, false);
        mask.fetch_or(0x42, Relaxed);
        turned(&mask, &kept, false);
        assert_eq!(mask.load(Relaxed), 0);
        turned(&mask, &kept, true);
        assert_eq!(mask.load(Relaxed), 0x9E4F);
        mask.fetch_or(0x100, Relaxed);
        turned(&mask, &kept, true);
        assert_eq!(mask.load(Relaxed), 0x9F4F);
    }

    /// The title's hand-over of a frame, `turned` behind it: each frame is drawn by the mask it was built by, on both ways of the switch.
    #[test]
    fn a_frame_is_drawn_by_the_mask_it_was_built_by() {
        let (mask, kept, mut drawn) = (AtomicU32::new(0xDE4F), AtomicU32::new(0), Vec::new());
        let turns = [true, false, false, true, true, false];
        let mut built = Vec::new();
        for on in turns {
            built.push(mask.load(Relaxed));
            drawn.push(mask.load(Relaxed));
            turned(&mask, &kept, on);
        }
        assert_eq!(built, drawn);
        assert_eq!(built, [0xDE4F, 0xDE4F, 0, 0, 0xDE4F, 0xDE4F], "a turn counts from the frame built next");
        assert_eq!((mask.load(Relaxed), kept.load(Relaxed)), (0, 0xDE4F));
        // Off before the title has made its mask: nothing is made up.
        let (mask, kept) = (AtomicU32::new(0), AtomicU32::new(0));
        turned(&mask, &kept, true);
        assert_eq!(mask.load(Relaxed), 0);
    }

    #[test]
    fn no_place_is_written_twice() {
        let mut all: Vec<(usize, usize)> = changes(8).iter().map(|(rva, old, _)| (*rva, old.len())).chain(calls().map(|(rva, old)| (rva, old.len()))).collect();
        all.extend(MOVED.iter().flat_map(|m| m.uses.iter().map(|&at| (at, 4))));
        all.sort_unstable();
        assert!(all.windows(2).all(|w| w[0].0 + w[0].1 <= w[1].0), "{all:x?}");
        assert!(changes(8).iter().all(|(_, old, new)| old.len() == new.len() && old != new));
    }

    /// Nine or none are not made room for, and then nothing at all is touched (the address is nobody's).
    #[test]
    fn only_as_many_as_there_is_room_for() {
        for threads in [0, 9, 10] {
            // SAFETY: it ends before it looks at the image.
            assert!(matches!(unsafe { install(0x1000, threads) }, Err((false, _))), "{threads}");
        }
    }

    /// The places against the title's image, where one is at hand: `LARP_TITLE_IMAGE` names its file.
    #[test]
    #[ignore = "needs the title's image (LARP_TITLE_IMAGE)"]
    fn every_place_is_in_the_titles_image() {
        let file = std::fs::read(std::env::var_os("LARP_TITLE_IMAGE").expect("LARP_TITLE_IMAGE")).unwrap();
        let long = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let half = |at: usize| usize::from(u16::from_le_bytes(file[at..at + 2].try_into().unwrap()));
        let pe = long(0x3c);
        let sections = pe + 24 + half(pe + 20);
        let is = |rva: usize, len: usize| {
            let at = (0..half(pe + 6))
                .map(|i| sections + 40 * i)
                .find_map(|s| rva.checked_sub(long(s + 12)).filter(|&off| off < long(s + 16)).map(|off| long(s + 20) + off))
                .unwrap();
            &file[at..at + len]
        };
        for (rva, old, _) in changes(8) {
            assert_eq!(is(rva, old.len()), old, "{rva:#x}");
        }
        for (rva, old) in calls() {
            assert_eq!(is(rva, old.len()), old, "{rva:#x}");
        }
        for m in &MOVED {
            for &at in m.uses {
                let old = (m.rva as i64 - (at + 4) as i64) as i32;
                assert_eq!(is(at, 4), old.to_le_bytes(), "{at:#x}");
            }
        }
    }

    #[test]
    fn a_texture_has_a_word_for_each_row() {
        let table = Box::leak(vec![0u32; 3 * WORDS_EACH].into_boxed_slice());
        let mut texture = [0u16; 16];
        texture[9] = 2;
        let entry = [0usize, texture.as_ptr() as usize];
        WORDS.store(table.as_mut_ptr() as usize, Relaxed);
        // SAFETY: the registers are as the routines say, the memory is this test's; they keep all else.
        unsafe {
            let (kept_a, kept_c): (u64, u64);
            std::arch::asm!("call {f}", f = sym larp_word_mark_r8, inout("rax") 19u64 => kept_a, inout("rcx") 5u64 => kept_c, in("rdx") 77u64, in("r8") entry.as_ptr());
            assert_eq!((kept_a, kept_c), (19, 5));
            std::arch::asm!("call {f}", f = sym larp_word_mark_r9, in("rax") 12u64, in("rcx") 5u64, in("rdx") 78u64, in("r9") entry.as_ptr());
            let read: u64;
            std::arch::asm!("call {f}", f = sym larp_word_load_second, in("rdi") texture.as_ptr(), in("r15") 19u64, out("r13") read);
            assert_eq!(read, 77);
            let read: u64;
            std::arch::asm!("push rbx", "push rbp", "mov rbp, 12", "call {f}", "mov {o}, rbx", "pop rbp", "pop rbx", f = sym larp_word_load_first, o = out(reg) read, in("r15") texture.as_ptr());
            assert_eq!(read, 78);
            std::arch::asm!("push rsi", "push rbp", "mov rbp, 3", "mov esi, 79", "call {f}", "pop rbp", "pop rsi", f = sym larp_word_store_first, in("r15") texture.as_ptr());
            std::arch::asm!("push rbp", "mov ebp, 80", "call {f}", "pop rbp", f = sym larp_word_store_second, in("rdi") texture.as_ptr(), in("r15") 4u64);
        }
        let set: Vec<_> = table.iter().enumerate().filter(|(_, v)| **v != 0).map(|(i, v)| (i - 2 * WORDS_EACH, *v)).collect();
        assert_eq!(set, [(3, 79), (4, 80), (12, 78), (19, 77)]);
        assert!(ROWS <= WORDS_EACH);
    }

    #[test]
    fn a_queue_gets_rings_for_all_threads() {
        extern "system" fn allocate(size: usize) -> usize {
            Box::leak(vec![0u64; size.div_ceil(8)].into_boxed_slice()).as_ptr() as usize
        }
        let old = allocate(6 * RING);
        let this = allocate(0x40);
        // SAFETY: blocks of this test.
        unsafe {
            for n in 0..6 { ((old + n * RING + 0x200) as *mut u64).write(7) }
            ((this + RINGS) as *mut usize).write(old);
            ((this + RINGS_FIRST) as *mut u8).write(FIRST);
            ((this + RINGS_COUNT) as *mut u32).write(6);
            rings_for(0, this, allocate);
            assert_eq!(((this + RINGS) as *const usize).read(), old, "nobody asked for it");
            rings_for(8, this, allocate);
            let new = ((this + RINGS) as *const usize).read();
            assert!(new != old && ((this + RINGS_COUNT) as *const u32).read() == 8);
            assert!((0..8).all(|n| ((new + n * RING + 0x200) as *const u64).read() == 7));
        }
    }
}
