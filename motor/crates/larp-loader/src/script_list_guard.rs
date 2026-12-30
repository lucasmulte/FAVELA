//! Recovery for a script that reads an entry of a list that is not there (`+0x3de39f1`, build 1.0.2.1).
//!
//! The script interpreter answers 0 for an index past a list's end, but reads the length of a missing
//! (null) list all the same and faults at address 8. This answers 0 there too, in the entry's place on the
//! script's stack, and the interpreter goes on after the entry (`+0x3de82f7`). Every other exception goes on
//! to the ordinary crash diagnostics.
//!
//! On by default; `LARP_SCRIPT_LIST_GUARD=0` leaves it off (the caller reads the switch). Port of the list
//! part of vodka-continued's `crates/larp-loader/src/parachute_guard.rs`, itself from Darner e9f9f3601c
//! (trustno1-coder), GPL-3.0-or-later. The parachute part is not here.

use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, GetLastError, SetLastError};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

use crate::frame_batch_take::read;

const TITLE_HASH: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
/// `cmp edx, [rax + 8]; jae +0x11; imul edx, [rax + 16]`: list length read for an entry.
const LIST_RVA: usize = 0x3de_39f1;
const LIST_CODE: [u8; 9] = [0x3b, 0x50, 0x08, 0x73, 0x11, 0x0f, 0xaf, 0x50, 0x10];
/// Where the interpreter goes on after an entry: `add qword ptr [r13], -8; jmp`.
const AFTER_LIST_RVA: usize = 0x3de_82f7;
const AFTER_LIST_CODE: [u8; 10] = [0x49, 0x83, 0x45, 0, 0xf8, 0xe9, 0x24, 0x13, 0, 0];

const SLOT_BYTES: usize = size_of::<u64>();
/// The log names so many places of scripts.
const TOLD: usize = 64;

static LIST_BASE: AtomicUsize = AtomicUsize::new(0);

/// Enables recovery for reads of entries from a missing (null) script list on
/// Series X 1.0.2.1. Call before running title code with the original title hash
/// and mapped base.
pub fn enable_script_list_guard(hash: &str, base: usize) -> bool {
    let enabled = hash == TITLE_HASH && matches_list_image(base);
    LIST_BASE.store(if enabled { base } else { 0 }, Ordering::Relaxed);
    enabled
}

fn matches_list_image(base: usize) -> bool {
    base != 0
        && base.checked_add(LIST_RVA).and_then(read) == Some(LIST_CODE)
        && base.checked_add(AFTER_LIST_RVA).and_then(read) == Some(AFTER_LIST_CODE)
}

fn word(base: usize, offset: usize) -> Option<usize> {
    Some(usize::from_le_bytes(read(base.checked_add(offset)?)?))
}

pub(crate) fn recover(fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    let base = LIST_BASE.load(Ordering::Relaxed);
    if base == 0 {
        return false;
    }
    // SAFETY: plain read and write of the calling thread's own value, put back as the title left it.
    let last = unsafe { GetLastError() };
    let answered = recover_list(base, fault, ctx);
    // SAFETY: as above.
    unsafe { SetLastError(last) };
    answered
}

/// Answers `0` for an entry of a missing (null) list, in the entry's place on
/// the script's stack, matching the interpreter's out-of-range behavior.
fn recover_list(base: usize, fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    if fault.ExceptionCode != EXCEPTION_ACCESS_VIOLATION
        || fault.ExceptionFlags != 0
        || fault.NumberParameters != 2
        || fault.ExceptionInformation[..2] != [0, 8]
        || ctx.Rax != 0
        || base.checked_add(LIST_RVA) != Some(ctx.Rip as usize)
        || fault.ExceptionAddress as usize != ctx.Rip as usize
        || !matches_list_image(base)
    {
        return false;
    }
    // The stack's top lies two slots above the list slot, which already holds 0.
    let place = ctx.Rcx as usize;
    if word(ctx.R13 as usize, 0) != place.checked_add(2 * SLOT_BYTES) || word(place, 0) != Some(0) {
        return false;
    }
    let program = word(ctx.Rsp as usize, 0x50);
    let script = program.and_then(|p| read(p.checked_add(0x10)?)).map_or(0, u32::from_le_bytes);
    let at = program.and_then(|p| (ctx.Rsi as usize).checked_sub(word(p, 0xe8)?)).unwrap_or(0);
    ctx.Rip = (base + AFTER_LIST_RVA) as u64;
    static SEEN: std::sync::Mutex<Vec<(u32, usize)>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() < TOLD && !seen.contains(&(script, at)) {
        seen.push((script, at));
        tracing::warn!(
            target: "larp_gpu::host",
            "script {script:#010x}: entry {} read at {at:#x} of a missing list, answered 0 (LARP_SCRIPT_LIST_GUARD)",
            ctx.Rdx as u32
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_missing_script_list_entry_as_zero() {
        let gap = AFTER_LIST_RVA - LIST_RVA;
        let mut image = vec![0u8; gap + AFTER_LIST_CODE.len()];
        let base = (image.as_mut_ptr() as usize).wrapping_sub(LIST_RVA);
        image[..LIST_CODE.len()].copy_from_slice(&LIST_CODE);
        image[gap..].copy_from_slice(&AFTER_LIST_CODE);

        assert!(!enable_script_list_guard("other image", base));
        assert!(!enable_script_list_guard(TITLE_HASH, usize::MAX));
        assert!(matches_list_image(base));

        let mut stack = [7usize, 0, 3, 9];
        let top = [stack.as_ptr().wrapping_add(3) as usize];
        let mut program = [0usize; 30];
        program[0x10 / SLOT_BYTES] = 0x1234_5678;
        let mut rsp = [0usize; 12];
        rsp[0x50 / SLOT_BYTES] = program.as_ptr() as usize;

        // SAFETY: plain numbers, pointers and byte arrays.
        let (mut ctx, mut fault): (CONTEXT, EXCEPTION_RECORD) =
            unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        ctx.Rip = (base + LIST_RVA) as u64;
        ctx.Rsp = rsp.as_ptr() as u64;
        ctx.R13 = top.as_ptr() as u64;
        ctx.Rcx = stack.as_ptr().wrapping_add(1) as u64;
        ctx.Rdx = 3;
        fault.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
        fault.ExceptionAddress = ctx.Rip as *mut _;
        fault.NumberParameters = 2;

        // Wrong read address (0 instead of +8), nonzero rax, nonzero list slot,
        // mismatched image bytes, wrong exception flags: all left untouched.
        assert!(!recover_list(base, &fault, &mut ctx));
        fault.ExceptionInformation[1] = 8;
        fault.ExceptionFlags = 1;
        assert!(!recover_list(base, &fault, &mut ctx));
        fault.ExceptionFlags = 0;
        ctx.Rax = 8;
        assert!(!recover_list(base, &fault, &mut ctx));
        ctx.Rax = 0;
        stack[1] = 1;
        std::hint::black_box(&mut stack);
        assert!(!recover_list(base, &fault, &mut ctx));
        stack[1] = 0;
        std::hint::black_box(&mut stack);
        image[gap] ^= 1;
        assert!(!recover_list(base, &fault, &mut ctx));
        image[gap] ^= 1;
        assert_eq!(ctx.Rip as usize, base + LIST_RVA);

        assert!(enable_script_list_guard(TITLE_HASH, base));
        assert!(recover(&fault, &mut ctx));
        assert!(!enable_script_list_guard(TITLE_HASH, 0));
        assert_eq!((ctx.Rip as usize, stack), (base + AFTER_LIST_RVA, [7, 0, 3, 9]));
    }
}
