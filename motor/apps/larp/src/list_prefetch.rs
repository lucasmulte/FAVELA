//! FAVELA: a render list's next objects fetched while the current one is
//! worked on (`LARP_RT_LIST_PREFETCH`, on by default since 0.6.28; with `0`
//! not a byte of the title is changed).
//!
//! The function that walks a list's objects (+0x3261fd0,
//! `larp_game::list_prefetch`) takes about 5 ms of ray tracing's recording,
//! 2.3 ms of it in its own code, and most of that right after a load from an
//! object, or from what the object's model leads to: each object is
//! somewhere else in memory, so nothing foresees the next one. The list
//! does. The load of an entry's object becomes a call that does the same
//! load and then looks along the entries behind it:
//!
//! - 8 on: the lines of the object its first tests read;
//! - 4, 3, 2 and 1 on: one step each from the object's model to the byte the
//!   title tests at the end of that walk, so that each step finds the line
//!   the one before it asked for. For a skinned object also the start of
//!   its array of parts.
//!
//! It only reads and prefetches, and what it reads the title is about to
//! read itself:
//! - an entry, only below the list's count and with no null before it (the
//!   title ends at the first null);
//! - an object's frame, view and kind: the title reads the first of any
//!   entry it comes to, and all lie in every object;
//! - a model and what it leads to, only of an object whose frame, view and
//!   kind are the ones for which the title follows it with no other test
//!   (`KINDS_ASIDE` are left out), and past a null exactly where the title
//!   has no test for one;
//! - a skinned object's own fields, only of one of that kind.
//!
//! Any other address is only prefetched, which cannot fault. So a pointer
//! read here is wrong only if the title's own read, a few objects later on
//! the same thread, would be wrong too.
//!
//! The values `2` and `3` (23/12) add to that, at the two places where the
//! balcony's trace (taken without any of this) shows the walk and the
//! function that adds an instance waiting for memory besides the objects
//! (0.13 and 0.39 ms a frame of thread):
//!
//! - **`2`, the list's next instances.** A new instance (0x60 bytes at the
//!   end of the list's array) is written whole in its first line and then
//!   one field of its second is changed, which has to come from memory
//!   first. The lines of the next two instances are asked for writing at
//!   each object. No other place of the title is changed than with `1`; the
//!   routine then also puts back the five registers it works with, so it no
//!   longer rests on the title writing each of them before reading it.
//! - **`3`, also a skinned object's parts.** The loop over them reads a
//!   part (0x40 bytes, one after the other) only if the object's masks keep
//!   it, so the reads skip along the array. The first read of a kept part
//!   becomes a call that does that read, asks for the parts 4 and 8 on, and
//!   for the list's next instances again (a kept part adds one). No
//!   register is known to be free there, nor the flags: that routine keeps
//!   them all. (The parts are consecutive lines, which the processor
//!   follows by itself where few are passed over, and `1` already asks for
//!   an object's first two: what this adds may be little.)
//!
//! Both only prefetch, but for the list's count and array of instances,
//! which are read: the list is the walk's own (rsi, written once in the
//! whole function), and the title reads the same two fields a few
//! instructions on, when it adds the instance.
//!
//! A measured route that turns the switch inside its scenes
//! (`larp_gpu::alternate`) has the title call the routines through an entry
//! of their own (`..._turned`), which goes on to the routine, or does the
//! title's load and nothing else, as [`TURNED`] says.

use std::sync::atomic::AtomicU32;

use larp_game::list_prefetch as at;
use larp_hle::alternate::{self, Switch};

unsafe extern "C" {
    fn larp_list_prefetch();
    fn larp_list_prefetch_kept();
    fn larp_list_prefetch_part();
    fn larp_list_prefetch_turned();
    fn larp_list_prefetch_kept_turned();
    fn larp_list_prefetch_part_turned();
}

/// Whether the entries of a route that turns the switch go on to their
/// routines now (`alternate::follow` writes it).
static TURNED: AtomicU32 = AtomicU32::new(0);

// `count * 0x60` is written as `count * 3 << 5`, and with `lea` alone where the flags are kept.
const _: () = assert!(at::INSTANCE_SIZE == 3 << 5);
// A part is a line: the part 4 on, whole, is the two lines from its start.
const _: () = assert!(at::PART_SIZE == 0x40);

// `larp_list_prefetch`, called in place of `mov rcx, [rdi + 8*r14]` and
// `mov [rsp + 0xa0], rcx`: the title's rsp is 8 above ours. Uses rax (the
// place), r8 (the entry), rdx (its object), r9 and r11, none of which the
// title reads again before it writes them, nor the flags; every other
// register is kept, r10 too.
//
// `larp_list_prefetch_kept` (the values 2 and 3) is the same walk with those
// five registers put back as they were, so it does not rest on that reading
// of every path of the title's (three of them were opened on 22/12, not
// all), and first asks for the list's next instances. The flags it leaves
// changed: the title's next instruction is a `test` (compared: the site at
// +0x326270b). Its slot of the title's stack is five pushes further.
//
// The `..._turned` ones, called in their place where a route turns the
// switch, ask [`TURNED`] and go on to them, or do the title's instructions
// alone. The first two change the flags, as what they go on to does; the
// part's asks with `jrcxz`, which changes none.
std::arch::global_asm!(
    "
    .macro larp_lp_next
    add eax, 1
    cmp eax, r15d
    je 99f
    add r8, {entry}
    cmp eax, ebp
    cmove r8, qword ptr [rsi + {late}]
    mov rdx, qword ptr [r8]
    test rdx, rdx
    je 99f
    .endm

    .macro larp_lp_meant
    cmp dword ptr [rdx + {frame}], r12d
    jne 5f
    cmp dword ptr [rdx + {view}], -1
    je 5f
    movzx r9d, byte ptr [rdx + {kind}]
    cmp r9d, 31
    ja 5f
    mov r11d, {aside}
    bt r11d, r9d
    jc 5f
    .endm

    .macro larp_lp_walk slot
    mov rcx, qword ptr [rdi + 8*r14]
    mov qword ptr [rsp + \\slot], rcx
    test rcx, rcx
    je 99f
    lea r8, [rdi + 8*r14]
    mov eax, r13d

    larp_lp_next
    larp_lp_meant
    mov r9, qword ptr [rdx + {model}]
    mov r9, qword ptr [r9 + {table}]
    test r9, r9
    je 5f
    mov r9, qword ptr [r9]
    mov r9, qword ptr [r9]
    test r9, r9
    je 5f
    prefetcht0 byte ptr [r9 + {table_flags}]
5:
    larp_lp_next
    larp_lp_meant
    mov r9, qword ptr [rdx + {model}]
    mov r9, qword ptr [r9 + {table}]
    test r9, r9
    je 5f
    mov r9, qword ptr [r9]
    prefetcht0 byte ptr [r9]
5:
    larp_lp_next
    larp_lp_meant
    cmp r9d, {skinned_a}
    je 3f
    cmp r9d, {skinned_b}
    jne 4f
3:
    test byte ptr [rdx + {parts_flags}], 0x10
    je 2f
    mov r11, qword ptr [rdx + {parts}]
    prefetcht0 byte ptr [r11]
    prefetcht0 byte ptr [r11 + 0x40]
    jmp 4f
2:
    mov r11, qword ptr [rdx + {shared}]
    prefetcht0 byte ptr [r11 + {shared_parts}]
4:
    mov r9, qword ptr [rdx + {model}]
    mov r9, qword ptr [r9 + {table}]
    test r9, r9
    je 5f
    prefetcht0 byte ptr [r9]
5:
    larp_lp_next
    larp_lp_meant
    cmp r9d, {skinned_a}
    je 3f
    cmp r9d, {skinned_b}
    jne 4f
3:
    prefetcht0 byte ptr [rdx + {shared}]
    prefetcht0 byte ptr [rdx + {parts}]
    prefetcht0 byte ptr [rdx + {parts_flags}]
4:
    mov r9, qword ptr [rdx + {model}]
    prefetcht0 byte ptr [r9 + {model_head}]
    prefetcht0 byte ptr [r9 + {table}]
5:
    larp_lp_next
    larp_lp_next
    larp_lp_next
    larp_lp_next
    prefetcht0 byte ptr [rdx + {model}]
    prefetcht0 byte ptr [rdx + {frame}]
    prefetcht0 byte ptr [rdx + {view}]
    prefetcht0 byte ptr [rdx + {bounds}]
    prefetcht0 byte ptr [rdx + {kind}]
    .endm

    .globl larp_list_prefetch
larp_list_prefetch:
    larp_lp_walk 0xa8
99:
    ret

    .globl larp_list_prefetch_kept
larp_list_prefetch_kept:
    push rax
    push rdx
    push r8
    push r9
    push r11
    mov eax, dword ptr [rsi + {count}]
    mov r9, qword ptr [rsi + {instances}]
    lea rax, [rax + 2*rax]
    shl rax, 5
    prefetchw byte ptr [r9 + rax]
    prefetchw byte ptr [r9 + rax + 0x40]
    prefetchw byte ptr [r9 + rax + 0x80]
    larp_lp_walk 0xd0
99:
    pop r11
    pop r9
    pop r8
    pop rdx
    pop rax
    ret

    .purgem larp_lp_next
    .purgem larp_lp_meant
    .purgem larp_lp_walk

    .globl larp_list_prefetch_part
larp_list_prefetch_part:
    vmovaps xmm0, xmmword ptr [rbp + 0x20]
    prefetcht0 byte ptr [rbp + {part_on}]
    prefetcht0 byte ptr [rbp + {part_on} + 0x3f]
    prefetcht0 byte ptr [rbp + {part_far}]
    push rax
    push rcx
    mov eax, dword ptr [rsi + {count}]
    mov rcx, qword ptr [rsi + {instances}]
    lea rax, [rax + 2*rax]
    lea rax, [rax + rax]
    lea rax, [rax + rax]
    lea rax, [rax + rax]
    lea rax, [rax + rax]
    lea rax, [rax + rax]
    prefetchw byte ptr [rcx + rax]
    prefetchw byte ptr [rcx + rax + 0x40]
    prefetchw byte ptr [rcx + rax + 0x80]
    pop rcx
    pop rax
    ret

    .globl larp_list_prefetch_turned
larp_list_prefetch_turned:
    cmp dword ptr [rip + {turned}], 0
    jne larp_list_prefetch
    mov rcx, qword ptr [rdi + 8*r14]
    mov qword ptr [rsp + 0xa8], rcx
    ret

    .globl larp_list_prefetch_kept_turned
larp_list_prefetch_kept_turned:
    cmp dword ptr [rip + {turned}], 0
    jne larp_list_prefetch_kept
    mov rcx, qword ptr [rdi + 8*r14]
    mov qword ptr [rsp + 0xa8], rcx
    ret

    .globl larp_list_prefetch_part_turned
larp_list_prefetch_part_turned:
    push rcx
    mov ecx, dword ptr [rip + {turned}]
    jrcxz 2f
    pop rcx
    jmp larp_list_prefetch_part
2:
    pop rcx
    vmovaps xmm0, xmmword ptr [rbp + 0x20]
    ret
    ",
    turned = sym TURNED,
    count = const at::INSTANCE_COUNT,
    instances = const at::INSTANCES,
    part_on = const 4 * at::PART_SIZE,
    part_far = const 8 * at::PART_SIZE,
    entry = const at::ENTRY_SIZE,
    late = const at::LATE_ENTRIES,
    model = const at::MODEL,
    frame = const at::FRAME,
    view = const at::VIEW,
    bounds = const at::BOUNDS,
    kind = const at::KIND,
    aside = const at::KINDS_ASIDE,
    skinned_a = const at::SKINNED[0],
    skinned_b = const at::SKINNED[1],
    parts = const at::PARTS,
    shared = const at::SHARED,
    shared_parts = const at::SHARED_PARTS,
    parts_flags = const at::PARTS_FLAGS,
    model_head = const at::MODEL_HEAD,
    table = const at::MODEL_TABLE,
    table_flags = const at::TABLE_FLAGS,
);

/// What the variable's value asks for: 0 nothing, 1 the objects ahead, 2
/// also the list's next instances (and the routine's registers kept), 3
/// also a skinned object's parts ahead; `None` for a word it does not have.
fn asked(value: &str) -> Option<u8> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" | "false" | "no" => Some(0),
        "1" | "on" | "true" | "yes" => Some(1),
        "2" => Some(2),
        "3" => Some(3),
        _ => None,
    }
}

/// `jmp [rip]` and the routine's address, as `record_order`'s.
fn stub_to(routine: usize) -> Vec<u8> {
    let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
    stub.extend((routine as u64).to_le_bytes());
    stub
}

/// The routines the title is to call at an object's load and at a part's
/// first read: `more`: those of the values 2 and 3; `turned`: by the entries
/// a route turns.
fn routines(more: bool, turned: bool) -> [usize; 2] {
    let walk: unsafe extern "C" fn() = match (more, turned) {
        (false, false) => larp_list_prefetch,
        (true, false) => larp_list_prefetch_kept,
        (false, true) => larp_list_prefetch_turned,
        (true, true) => larp_list_prefetch_kept_turned,
    };
    let part: unsafe extern "C" fn() = if turned { larp_list_prefetch_part_turned } else { larp_list_prefetch_part };
    [walk, part].map(|routine| routine as *const () as usize)
}

/// Puts the prefetches into the loop in the image at `base` unless
/// `LARP_RT_LIST_PREFETCH` says no and no route may turn them, if we have
/// the table for this build. Call before the title runs.
pub fn install(blake3_hex: &str, base: usize) {
    const VAR: &str = "LARP_RT_LIST_PREFETCH";
    const WITHOUT: &str = "the title walks its render lists as it did";
    let turned = alternate::listed(Switch::RtListPrefetch);
    // On unless a value says otherwise (since 0.6.28).
    let value = std::env::var_os(VAR).unwrap_or_else(|| "1".into());
    let value = value.to_string_lossy();
    let said = asked(&value);
    let level = match said {
        // (A route turns what the variable names, the first without it.)
        Some(0) if turned => 1,
        Some(0) => {
            tracing::info!("list prefetch: off ({VAR}={value})");
            return;
        }
        Some(level) => level,
        None => {
            tracing::warn!("list prefetch: {VAR}={value} is none of 3, 2, 1 and 0; {WITHOUT}");
            return;
        }
    };
    let more = level >= 2;
    let Some(table) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.list_prefetch) else {
        tracing::warn!("hook: none for this build (list prefetch); {WITHOUT}");
        return;
    };
    let rest: &[_] = if more { table.checked_more } else { &[] };
    for site in table.checked.iter().chain(rest) {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`.
        let found = unsafe { std::slice::from_raw_parts((base + site.rva) as *const u8, site.old.len()) };
        if found != site.old {
            tracing::warn!("list prefetch: the code at title+{:#x} is not the build's; {WITHOUT}", site.rva);
            return;
        }
    }
    let [walk, part] = routines(more, turned);
    // SAFETY: as above; the bytes replaced are compared, two instructions no
    // branch enters past their start; the routine does what they did and
    // keeps what the title needs after them; no title code runs yet.
    if let Err(e) = unsafe { larp_loader::call_stub(base + table.load.rva, table.load.old, &stub_to(walk)) } {
        tracing::warn!("list prefetch: the load at title+{:#x} not replaced: {e}; {WITHOUT}", table.load.rva);
        return;
    }
    if turned {
        alternate::follow(Switch::RtListPrefetch, &TURNED, said != Some(0));
        tracing::info!("list prefetch: turned by the route's scenes (LARP_BENCH_ALTERNA)");
    }
    if !more {
        tracing::info!("list prefetch: on ({VAR}), objects 8 entries ahead, their models from 4 ahead, at title+{:#x}", table.load.rva);
        return;
    }
    const KEPT: &str = "the list's next two instances asked for writing, the routine's registers kept";
    if level < 3 {
        tracing::info!(
            "list prefetch: on ({VAR}=2), objects 8 entries ahead, their models from 4 ahead, at title+{:#x}; {KEPT}",
            table.load.rva
        );
        return;
    }
    // SAFETY: as above; the bytes replaced are compared, one instruction that
    // the one branch to it (compared too) enters at its start; the routine
    // does what it did and keeps every register and the flags.
    let part = unsafe { larp_loader::call_stub(base + table.part.rva, table.part.old, &stub_to(part)) };
    match part {
        Ok(()) => tracing::info!(
            "list prefetch: on ({VAR}=3), objects 8 entries ahead, their models from 4 ahead, at title+{:#x}; {KEPT}; a skinned \
             object's parts 4 and 8 ahead at title+{:#x}",
            table.load.rva,
            table.part.rva
        ),
        Err(e) => tracing::warn!(
            "list prefetch: on ({VAR}=3) as with 2 at title+{:#x}; a part's first read at title+{:#x} not replaced: {e}; the \
             parts are read as they were",
            table.load.rva,
            table.part.rva
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title's registers at the load, then what the routine gives back.
    #[repr(C)]
    #[derive(Default)]
    #[allow(dead_code)] // read by the probe
    struct Regs {
        rsi: usize,
        rdi: usize,
        r12: usize,
        r13: usize,
        r14: usize,
        r15: usize,
        rbp: usize,
        rcx: usize,
        saved: usize,
        r10: usize,
        /// The routine called: [`larp_list_prefetch`] or [`larp_list_prefetch_kept`].
        routine: usize,
        /// The five registers the walk works with: as given, then as left.
        rax: usize,
        rdx: usize,
        r8: usize,
        r9: usize,
        r11: usize,
    }

    /// The title's registers at a part's first read, then what the routine
    /// gives back; `flags` both ways (the arithmetic ones).
    #[repr(C)]
    #[derive(Default)]
    #[allow(dead_code)] // read by the probe
    struct PartRegs {
        rbp: usize,
        rsi: usize,
        rax: usize,
        rcx: usize,
        flags: usize,
        xmm0: [u8; 16],
        /// The routine called: [`larp_list_prefetch_part`], or its entry for a route.
        routine: usize,
    }

    unsafe extern "C" {
        fn larp_list_prefetch_probe(regs: *mut Regs);
        fn larp_list_prefetch_part_probe(regs: *mut PartRegs);
    }

    std::arch::global_asm!(
        "
    .globl larp_list_prefetch_probe
larp_list_prefetch_probe:
    push rbx
    push rbp
    push rsi
    push rdi
    push r12
    push r13
    push r14
    push r15
    sub rsp, 0xc8
    mov qword ptr [rsp + 0xc0], rcx
    mov rax, qword ptr [rcx + 80]
    mov qword ptr [rsp + 0xb8], rax
    mov rax, rcx
    mov rsi, qword ptr [rax]
    mov rdi, qword ptr [rax + 8]
    mov r12, qword ptr [rax + 16]
    mov r13, qword ptr [rax + 24]
    mov r14, qword ptr [rax + 32]
    mov r15, qword ptr [rax + 40]
    mov rbp, qword ptr [rax + 48]
    mov rdx, qword ptr [rax + 96]
    mov r8, qword ptr [rax + 104]
    mov r9, qword ptr [rax + 112]
    mov r11, qword ptr [rax + 120]
    mov rax, qword ptr [rax + 88]
    xor r10d, r10d
    call qword ptr [rsp + 0xb8]
    mov rbx, qword ptr [rsp + 0xc0]
    mov qword ptr [rbx + 56], rcx
    mov qword ptr [rbx + 88], rax
    mov qword ptr [rbx + 96], rdx
    mov qword ptr [rbx + 104], r8
    mov qword ptr [rbx + 112], r9
    mov qword ptr [rbx + 120], r11
    mov rdx, qword ptr [rsp + 0xa0]
    mov qword ptr [rbx + 64], rdx
    mov qword ptr [rbx + 72], r10
    add rsp, 0xc8
    pop r15
    pop r14
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbp
    pop rbx
    ret

    .globl larp_list_prefetch_part_probe
larp_list_prefetch_part_probe:
    push rbx
    push rbp
    push rsi
    mov rbx, rcx
    mov rbp, qword ptr [rbx]
    mov rsi, qword ptr [rbx + 8]
    mov rax, qword ptr [rbx + 16]
    mov rcx, qword ptr [rbx + 24]
    vpxor xmm0, xmm0, xmm0
    push qword ptr [rbx + 32]
    popfq
    call qword ptr [rbx + 56]
    pushfq
    pop qword ptr [rbx + 32]
    mov qword ptr [rbx + 16], rax
    mov qword ptr [rbx + 24], rcx
    vmovups xmmword ptr [rbx + 40], xmm0
    pop rsi
    pop rbp
    pop rbx
    ret
        "
    );

    /// No memory is there: a read of it ends the test.
    const NOWHERE: usize = 0x10;
    const NOW: u32 = 77;

    type Object = Box<[usize; 0x80]>;

    fn put(object: &mut Object, offset: usize, value: u32) {
        let word = &mut object[offset / 8];
        let shift = offset % 8 * 8;
        *word = *word & !(0xFFFF_FFFF << shift) | (value as usize) << shift;
    }

    fn object(kind: u32, frame: u32, view: u32, model: usize) -> Object {
        let mut object: Object = Box::new([NOWHERE; 0x80]);
        object[at::MODEL / 8] = model;
        put(&mut object, at::FRAME, frame);
        put(&mut object, at::VIEW, view);
        put(&mut object, at::KIND, kind);
        object
    }

    /// What the five registers hold when the routine is called.
    const GIVEN: [usize; 5] = [0x1111_0000_0000_0001, 0x2222_0000_0000_0002, 0x3333_0000_0000_0003, 0x4444_0000_0000_0004, 0x5555_0000_0000_0005];

    /// Goes through the list as the title does, by both routines (the one
    /// that also asks for the list's next instances gives the same, and
    /// leaves the five registers as they were), and returns the objects it
    /// was given.
    fn walk(early: &[usize], late: &[usize], count: usize) -> Vec<usize> {
        let plain = walk_by(larp_list_prefetch as *const () as usize, false, early, late, count);
        let kept = walk_by(larp_list_prefetch_kept as *const () as usize, true, early, late, count);
        assert_eq!(plain, kept);
        plain
    }

    fn walk_by(routine: usize, keeps: bool, early: &[usize], late: &[usize], count: usize) -> Vec<usize> {
        let entries = |objects: &[usize]| objects.iter().flat_map(|&o| [o, 0, 0]).collect::<Vec<usize>>();
        let (first, second) = (entries(early), entries(late));
        let mut list = [NOWHERE; 0x20];
        list[at::EARLY_ENTRIES / 8] = first.as_ptr() as usize;
        list[at::LATE_ENTRIES / 8] = second.as_ptr() as usize;
        // Three instances there, in an array that has room for eight.
        let instances = [0u8; 8 * at::INSTANCE_SIZE];
        list[at::INSTANCES / 8] = instances.as_ptr() as usize;
        list[at::INSTANCE_COUNT / 8] = 3 << 32 | 8;
        let mut seen = Vec::new();
        for place in 0..count {
            let (array, index) = if place < early.len() { (&first, place) } else { (&second, place - early.len()) };
            let mut regs = Regs {
                rsi: list.as_ptr() as usize,
                rdi: array.as_ptr() as usize,
                r12: NOW as usize,
                r13: place,
                r14: 3 * index,
                r15: count,
                rbp: early.len(),
                routine,
                rax: GIVEN[0],
                rdx: GIVEN[1],
                r8: GIVEN[2],
                r9: GIVEN[3],
                r11: GIVEN[4],
                ..Default::default()
            };
            // SAFETY: the routine's registers as the title sets them, on a
            // list laid out as the title's.
            unsafe { larp_list_prefetch_probe(&mut regs) };
            assert_eq!(regs.rcx, regs.saved);
            assert_eq!(regs.r10, 0);
            if keeps {
                assert_eq!([regs.rax, regs.rdx, regs.r8, regs.r9, regs.r11], GIVEN, "place {place}");
            }
            if regs.rcx == 0 {
                break;
            }
            seen.push(regs.rcx);
        }
        seen
    }

    #[test]
    fn the_variable_is_a_switch() {
        assert_eq!(asked(" 1 "), Some(1));
        assert_eq!(asked("On"), Some(1));
        for off in ["", "0", "off", "false", " no"] {
            assert_eq!(asked(off), Some(0), "{off:?}");
        }
        assert_eq!(asked(" 2"), Some(2));
        assert_eq!(asked("3"), Some(3));
        assert_eq!(asked("8"), None);
        assert_eq!(asked("4"), None);
    }

    /// The routine that keeps the registers asks for the instances of
    /// whatever list it is given, one with no array or a count past any
    /// array included: nothing of them is read, so nothing can fault.
    #[test]
    fn the_lists_instances_are_only_asked_for() {
        let object = object(4, NOW, 0, NOWHERE);
        let entries = [object.as_ptr() as usize, 0, 0];
        for (count, array) in [(0usize, 0usize), (7, NOWHERE), (0xFFFF_FFFF, NOWHERE)] {
            let mut list = [NOWHERE; 0x20];
            list[at::EARLY_ENTRIES / 8] = entries.as_ptr() as usize;
            list[at::LATE_ENTRIES / 8] = entries.as_ptr() as usize;
            list[at::INSTANCES / 8] = array;
            list[at::INSTANCE_COUNT / 8] = count << 32 | 8;
            let mut regs = Regs {
                rsi: list.as_ptr() as usize,
                rdi: entries.as_ptr() as usize,
                r12: NOW as usize,
                r15: 1,
                rbp: 1,
                routine: larp_list_prefetch_kept as *const () as usize,
                ..Default::default()
            };
            // SAFETY: as in `walk_by`: one entry, the list's only one.
            unsafe { larp_list_prefetch_probe(&mut regs) };
            assert_eq!(regs.rcx, object.as_ptr() as usize);
            assert_eq!(regs.rcx, regs.saved);
            assert_eq!([regs.rax, regs.rdx, regs.r8, regs.r9, regs.r11], [0; 5]);
        }
    }

    /// The arithmetic flags: carry, parity, adjust, zero, sign, overflow.
    const FLAGS: usize = 0x8D5;

    /// A part's first read gives the title what it read, and every register
    /// and flag it may still need is as it was, whatever the list's count.
    #[test]
    fn a_parts_first_read_is_the_titles_and_nothing_else_changes() {
        part_by(larp_list_prefetch_part as *const () as usize);
    }

    fn part_by(routine: usize) {
        #[repr(C, align(64))]
        struct Parts([u8; 12 * at::PART_SIZE]);
        let mut parts = Parts([0; 12 * at::PART_SIZE]);
        for (i, byte) in parts.0.iter_mut().enumerate() {
            *byte = (i * 7 + 3) as u8;
        }
        let instances = [0u8; 8 * at::INSTANCE_SIZE];
        for (count, array) in [(0usize, 0usize), (3, instances.as_ptr() as usize), (0xFFFF_FFFF, NOWHERE)] {
            let mut list = [NOWHERE; 0x20];
            list[at::INSTANCES / 8] = array;
            list[at::INSTANCE_COUNT / 8] = count << 32 | 8;
            for part in [0, 5, 11] {
                for flags in [0, FLAGS] {
                    let at_part = parts.0.as_ptr() as usize + part * at::PART_SIZE;
                    let mut regs = PartRegs {
                        rbp: at_part,
                        rsi: list.as_ptr() as usize,
                        rax: 0x1122_3344_5566_7788,
                        rcx: 0x99AA_BBCC_DDEE_FF00,
                        // (bit 1 is always set; the interrupt flag stays the thread's)
                        flags: flags | 0x202,
                        xmm0: [0; 16],
                        routine,
                    };
                    // SAFETY: the routine's registers as the title sets them:
                    // rbp a part of an aligned array, rsi a list.
                    unsafe { larp_list_prefetch_part_probe(&mut regs) };
                    let start = part * at::PART_SIZE + 0x20;
                    assert_eq!(regs.xmm0, parts.0[start..start + 16], "part {part}");
                    assert_eq!(regs.rax, 0x1122_3344_5566_7788);
                    assert_eq!(regs.rcx, 0x99AA_BBCC_DDEE_FF00);
                    assert_eq!(regs.flags & FLAGS, flags, "part {part}, count {count:#x}");
                }
            }
        }
    }

    /// Every object comes back in its order over both arrays, whichever is
    /// empty, and nothing the title would not read is read.
    #[test]
    fn the_title_gets_its_objects_and_only_what_it_reads_is_read() {
        let last = [0usize; 8];
        let first = [last.as_ptr() as usize];
        let table = [first.as_ptr() as usize];
        let mut whole = [NOWHERE; 16];
        whole[at::MODEL_TABLE / 8] = table.as_ptr() as usize;
        let mut bare = [NOWHERE; 16];
        bare[at::MODEL_TABLE / 8] = 0;
        let nothing = [0usize];
        let to_nothing = [nothing.as_ptr() as usize];
        let mut ends = [NOWHERE; 16];
        ends[at::MODEL_TABLE / 8] = to_nothing.as_ptr() as usize;

        let mut objects = Vec::new();
        for kind in 0..40 {
            let followed = kind < 32 && at::KINDS_ASIDE >> kind & 1 == 0;
            // Another frame's, one with no view, and the kinds left aside:
            // their models are not to be read.
            objects.push(object(kind, NOW - 1, 0, NOWHERE));
            objects.push(object(kind, NOW, u32::MAX, NOWHERE));
            for model in [&whole, &bare, &ends] {
                objects.push(object(kind, NOW, 3, if followed { model.as_ptr() as usize } else { NOWHERE }));
            }
        }
        // Both places of a skinned object's parts.
        for flags in [0, 0x1000] {
            let mut skinned = object(at::SKINNED[0], NOW, 3, whole.as_ptr() as usize);
            put(&mut skinned, at::PARTS_FLAGS - 1, flags);
            objects.push(skinned);
        }
        let all: Vec<usize> = objects.iter().map(|o| o.as_ptr() as usize).collect();
        for split in [0, 1, 5, 9, all.len() - 1, all.len()] {
            let (early, late) = all.split_at(split);
            assert_eq!(walk(early, late, all.len()), all, "{split}");
        }
    }

    /// What the title calls where a route turns the switch is the routine
    /// while it is on, and the title's own instructions while it is off.
    #[test]
    fn a_turned_entry_is_the_routine_or_what_the_title_had() {
        use std::sync::atomic::Ordering::Relaxed;
        assert_eq!(routines(false, false)[0], larp_list_prefetch as *const () as usize);
        assert_eq!(routines(true, false), [larp_list_prefetch_kept as *const () as usize, larp_list_prefetch_part as *const () as usize]);
        let model = [0usize; 16];
        let good = object(4, NOW, 0, model.as_ptr() as usize);
        let good = good.as_ptr() as usize;
        for more in [false, true] {
            let [walk, part] = routines(more, true);
            TURNED.store(1, Relaxed);
            assert_eq!(walk_by(walk, more, &[good, good, 0, NOWHERE], &[NOWHERE], 5), [good, good]);
            part_by(part);
            // (Off, no object behind the one loaded is looked at: here there is none to look
            // at; and no register but the one loaded changes.)
            TURNED.store(0, Relaxed);
            assert_eq!(walk_by(walk, true, &[good, NOWHERE], &[good, NOWHERE], 4), [good, NOWHERE, good, NOWHERE]);
            part_by(part);
        }
    }

    #[test]
    fn nothing_is_read_past_a_null_or_the_count() {
        let model = [0usize; 16];
        let good = object(4, NOW, 0, model.as_ptr() as usize);
        let good = good.as_ptr() as usize;
        assert_eq!(walk(&[good, good, 0, NOWHERE], &[NOWHERE], 5), [good, good]);
        assert_eq!(walk(&[good], &[good, 0, NOWHERE], 4), [good, good]);
        // Within the count, but not beyond it.
        assert_eq!(walk(&[good], &[good, NOWHERE, NOWHERE], 2), [good, good]);
        assert_eq!(walk(&[], &[good, NOWHERE], 1), [good]);
    }
}
