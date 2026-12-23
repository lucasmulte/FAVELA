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

use larp_game::list_prefetch as at;

unsafe extern "C" {
    fn larp_list_prefetch();
}

// Called in place of `mov rcx, [rdi + 8*r14]` and `mov [rsp + 0xa0], rcx`:
// the title's rsp is 8 above ours. Uses rax (the place), r8 (the entry), rdx
// (its object), r9 and r11, none of which the title reads again before it
// writes them, nor the flags; every other register is kept, r10 too.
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

    .globl larp_list_prefetch
larp_list_prefetch:
    mov rcx, qword ptr [rdi + 8*r14]
    mov qword ptr [rsp + 0xa8], rcx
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
99:
    ret

    .purgem larp_lp_next
    .purgem larp_lp_meant
    ",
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

/// What the variable's value asks for; `None` for a word it does not have.
fn asked(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" | "false" | "no" => Some(false),
        "1" | "on" | "true" | "yes" => Some(true),
        _ => None,
    }
}

/// Puts the prefetches into the loop in the image at `base` unless
/// `LARP_RT_LIST_PREFETCH` says no, if we have the table for this build.
/// Call before the title runs.
pub fn install(blake3_hex: &str, base: usize) {
    const VAR: &str = "LARP_RT_LIST_PREFETCH";
    const WITHOUT: &str = "the title walks its render lists as it did";
    // On unless a value says otherwise (since 0.6.28).
    let value = std::env::var_os(VAR).unwrap_or_else(|| "1".into());
    let value = value.to_string_lossy();
    match asked(&value) {
        Some(true) => {}
        Some(false) => {
            tracing::info!("list prefetch: off ({VAR}={value})");
            return;
        }
        None => {
            tracing::warn!("list prefetch: {VAR}={value} is neither 1 nor 0; {WITHOUT}");
            return;
        }
    }
    let Some(table) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.list_prefetch) else {
        tracing::warn!("hook: none for this build (list prefetch); {WITHOUT}");
        return;
    };
    for site in table.checked {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`.
        let found = unsafe { std::slice::from_raw_parts((base + site.rva) as *const u8, site.old.len()) };
        if found != site.old {
            tracing::warn!("list prefetch: the code at title+{:#x} is not the build's; {WITHOUT}", site.rva);
            return;
        }
    }
    // `jmp [rip]` and the routine's address, as `record_order`'s.
    let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
    stub.extend((larp_list_prefetch as *const () as usize as u64).to_le_bytes());
    // SAFETY: as above; the bytes replaced are compared, two instructions no
    // branch enters past their start; the routine does what they did and
    // keeps what the title needs after them; no title code runs yet.
    if let Err(e) = unsafe { larp_loader::call_stub(base + table.load.rva, table.load.old, &stub) } {
        tracing::warn!("list prefetch: the load at title+{:#x} not replaced: {e}; {WITHOUT}", table.load.rva);
        return;
    }
    tracing::info!("list prefetch: on ({VAR}), objects 8 entries ahead, their models from 4 ahead, at title+{:#x}", table.load.rva);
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
    }

    unsafe extern "C" {
        fn larp_list_prefetch_probe(regs: *mut Regs);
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
    mov rax, rcx
    mov rsi, qword ptr [rax]
    mov rdi, qword ptr [rax + 8]
    mov r12, qword ptr [rax + 16]
    mov r13, qword ptr [rax + 24]
    mov r14, qword ptr [rax + 32]
    mov r15, qword ptr [rax + 40]
    mov rbp, qword ptr [rax + 48]
    xor r10d, r10d
    call larp_list_prefetch
    mov rax, qword ptr [rsp + 0xc0]
    mov qword ptr [rax + 56], rcx
    mov rdx, qword ptr [rsp + 0xa0]
    mov qword ptr [rax + 64], rdx
    mov qword ptr [rax + 72], r10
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

    /// Goes through the list as the title does and returns the objects it
    /// was given.
    fn walk(early: &[usize], late: &[usize], count: usize) -> Vec<usize> {
        let entries = |objects: &[usize]| objects.iter().flat_map(|&o| [o, 0, 0]).collect::<Vec<usize>>();
        let (first, second) = (entries(early), entries(late));
        let mut list = [NOWHERE; 0x20];
        list[at::EARLY_ENTRIES / 8] = first.as_ptr() as usize;
        list[at::LATE_ENTRIES / 8] = second.as_ptr() as usize;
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
                ..Default::default()
            };
            // SAFETY: the routine's registers as the title sets them, on a
            // list laid out as the title's.
            unsafe { larp_list_prefetch_probe(&mut regs) };
            assert_eq!(regs.rcx, regs.saved);
            assert_eq!(regs.r10, 0);
            if regs.rcx == 0 {
                break;
            }
            seen.push(regs.rcx);
        }
        seen
    }

    #[test]
    fn the_variable_is_a_switch() {
        assert_eq!(asked(" 1 "), Some(true));
        assert_eq!(asked("On"), Some(true));
        for off in ["", "0", "off", "false", " no"] {
            assert_eq!(asked(off), Some(false), "{off:?}");
        }
        assert_eq!(asked("8"), None);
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
