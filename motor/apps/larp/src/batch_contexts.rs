//! `LARP_FRAME_BATCH_POOL` (by itself on a processor of few threads,
//! UNTESTED there): the title's pool of frame-job contexts made larger.
//!
//! The title makes three contexts for the batches of a frame's jobs. Where
//! few threads run them (a processor with few cores, or one the system
//! shares), all three can be out when a batch asks for one: the take then
//! stops at its own `int3` or, with `LARP_BATCH_TAKE_WAIT`, waits for one to
//! come back, a stall of the title's own thread. More contexts leave nothing
//! to wait for; each is about 38.5 KB of the PC's memory, and no job, order
//! or result changes.
//!
//! Adapted from skuza-oss/vodka 0.9.0 (`apps/larp/src/batch_contexts.rs`,
//! d0f2baa and 7ed0c86, from @notgoodatstocks' #4882), originally Vilocity
//! 85e8db98; GPL-3.0-or-later. There it is on everywhere; here unset is
//! `auto` (22/12), which takes it only on a processor of few threads. Only
//! the start's lookup of this one pool's size is redirected.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
/// The call that looks this pool's size up, its bytes, and the lookup.
const CALL: usize = 0x5ad_a160;
const ORIGINAL: [u8; 5] = [0xe8, 0xdb, 0x4d, 0x5f, 0xff];
const POOL_SIZE: usize = 0x50c_ef40;

/// `auto` takes the larger pool up to this many logical processors (8 cores
/// of two threads). An assumption, not a measurement.
const FEW_THREADS: usize = 16;

static LOOKUP: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pool {
    /// The title's own.
    Title,
    /// Four times the title's.
    Larger,
    /// This many, never fewer than the title's.
    Of(u32),
}

/// What `value` asks on a processor of `logical` threads (unset, as `auto`:
/// by them, where `rules`, `larp_core::switch::pc_rules`); none for a word
/// that names nothing (the title's pool).
fn asked(value: Option<&str>, logical: usize, rules: bool) -> Option<Pool> {
    let value = value.unwrap_or_default().trim().to_ascii_lowercase();
    match value.as_str() {
        "" if !rules => Some(Pool::Title),
        "0" | "off" | "false" | "no" => Some(Pool::Title),
        "1" | "on" | "true" | "yes" => Some(Pool::Larger),
        "" | "auto" => Some(if logical <= FEW_THREADS { Pool::Larger } else { Pool::Title }),
        n => n.parse::<u32>().ok().filter(|n| (3..=32).contains(n)).map(Pool::Of),
    }
}

fn pool() -> Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    *POOL.get_or_init(|| {
        let logical = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
        let value = std::env::var("LARP_FRAME_BATCH_POOL").ok();
        asked(value.as_deref(), logical, larp_core::switch::pc_rules()).unwrap_or_else(|| {
            tracing::warn!("LARP_FRAME_BATCH_POOL: {value:?} is not off, on, auto or 3..=32, read as off");
            Pool::Title
        })
    })
}

/// The contexts to make where the title asks for `count`: never fewer, and
/// none where the lookup found no pool.
fn contexts(count: u32, pool: Pool) -> u32 {
    match pool {
        Pool::Title => count,
        Pool::Larger => count.saturating_mul(4).min(4096).max(count),
        Pool::Of(_) if count == 0 => 0,
        Pool::Of(size) => count.max(size),
    }
}

extern "system" fn batch_count(table: usize, buckets: u32, pool_name: u32, default: u32) -> u32 {
    // SAFETY: `install` stored the lookup's address, of this signature, before the call was redirected.
    let lookup: extern "system" fn(usize, u32, u32, u32) -> u32 =
        unsafe { std::mem::transmute(LOOKUP.load(Ordering::Acquire)) };
    let original = lookup(table, buckets, pool_name, default);
    let made = contexts(original, pool());
    tracing::info!(target: "larp_gpu::host", original, made, "frame batch pool: contexts (LARP_FRAME_BATCH_POOL)");
    made
}

/// Redirects the lookup where the switch asks for it.
///
/// # Safety
/// The image of `hash` is mapped at `base` and none of its code has run.
pub(super) unsafe fn install(hash: &str, base: usize) {
    if pool() == Pool::Title {
        return;
    }
    if hash != BUILD {
        tracing::warn!(target: "larp_gpu::host", "frame batch pool: not for this title image (LARP_FRAME_BATCH_POOL)");
        return;
    }
    LOOKUP.store(base + POOL_SIZE, Ordering::Release);
    // SAFETY: a direct call of the mapped image, its bytes checked there; the hook has the lookup's
    // signature and lives as long as the process; nothing of the title runs yet.
    match unsafe { larp_loader::call_site(base + CALL, &ORIGINAL, batch_count as *const () as usize) } {
        Ok(()) => {
            tracing::info!(target: "larp_gpu::host", asked = ?pool(), "frame batch pool: the size's lookup is ours (LARP_FRAME_BATCH_POOL); UNTESTED on a processor of few threads");
        }
        Err(error) => {
            tracing::warn!(target: "larp_gpu::host", %error, "frame batch pool: left as the title's (LARP_FRAME_BATCH_POOL)");
        }
    }
}

#[cfg(test)]
mod batch_contexts_tests {
    use super::*;

    #[test]
    fn the_call_names_the_lookup() {
        assert_eq!(ORIGINAL[0], 0xe8);
        let displacement = i32::from_le_bytes(ORIGINAL[1..].try_into().unwrap());
        assert_eq!((CALL + 5).wrapping_add_signed(displacement as isize), POOL_SIZE);
    }

    #[test]
    fn unset_is_auto_which_is_for_few_threads() {
        for off in [Some("0"), Some(" off ")] {
            assert_eq!(asked(off, 8, true), Some(Pool::Title));
        }
        for auto in [None, Some(""), Some("auto"), Some("AUTO")] {
            assert_eq!(asked(auto, 12, true), Some(Pool::Larger), "{auto:?}");
            assert_eq!(asked(auto, 16, true), Some(Pool::Larger), "{auto:?}");
            // (24: the PC this project is measured on.)
            assert_eq!(asked(auto, 24, true), Some(Pool::Title), "{auto:?}");
        }
        // The PC's rules off: only what was asked.
        assert_eq!(asked(None, 12, false), Some(Pool::Title));
        assert_eq!(asked(Some("auto"), 12, false), Some(Pool::Larger));
        assert_eq!(asked(Some("1"), 24, true), Some(Pool::Larger));
        assert_eq!(asked(Some(" 6 "), 24, true), Some(Pool::Of(6)));
        for bad in ["2", "33", "-1", "many"] {
            assert_eq!(asked(Some(bad), 8, true), None);
        }
    }

    #[test]
    fn the_pool_never_shrinks_wraps_or_appears() {
        assert_eq!(contexts(3, Pool::Title), 3);
        assert_eq!(contexts(3, Pool::Larger), 12);
        for (count, expected) in [(0, 0), (1, 4), (1024, 4096), (1025, 4096), (5000, 5000), (u32::MAX, u32::MAX)] {
            assert_eq!(contexts(count, Pool::Larger), expected);
        }
        assert_eq!(contexts(3, Pool::Of(6)), 6);
        assert_eq!(contexts(40, Pool::Of(6)), 40);
        assert_eq!(contexts(0, Pool::Of(6)), 0);
    }
}
