//! Environment-variable feature flags for GPU CPU-overhead optimizations.
//! Every optimization defaults to ON; set `<FLAG>=0` or `<FLAG>=off` to
//! disable it for A/B testing without rebuilding.

use std::sync::OnceLock;

#[inline]
pub(crate) fn env_bool(cell: &OnceLock<bool>, var: &str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = std::env::var_os(var)
            .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"));
        tracing::info!(on, "perf: {label} ({var})");
        on
    })
}

/// Descriptor record stripes after skuza-oss/vodka 8a34cee8 / v0.7.7
/// (GPL-3.0, CREDITOS.md): 4096 hashed stripes and a parking reader
/// (`descriptor::read_record`), and 4096 hashed host-slot make stripes
/// (`descriptor::host`). Read once; readers and writers agree for the run.
#[inline]
pub(crate) fn vodka_stripes() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_VODKA_STRIPES", "vodka 4096 hashed descriptor stripes + parking reader")
}

/// Title-memory copies in place (`safecopy`) by SSE moves under 64 bytes
/// and AVX2 from 64 on, after skuza-oss/vodka 8a34cee8 B7 (GPL-3.0,
/// CREDITOS.md); off: one `rep movsb`.
#[inline]
pub(crate) fn vodka_safecopy() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_VODKA_SAFECOPY", "vodka B7 SSE/AVX2 in-place title copies")
}

#[inline]
pub(crate) fn fast_heap_tables() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_FAST_HEAP_TABLES", "fast heap table cache")
}

#[inline]
pub(crate) fn opt_copy_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_COPY_BATCH", "copy-upload batching & coalescing")
}

#[inline]
pub(crate) fn opt_view_mirror() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_VIEW_MIRROR", "descriptor view mirror fast path")
}

#[inline]
pub(crate) fn opt_list_reuse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_LIST_REUSE", "command-list reset/recycle fast path")
}

#[inline]
pub(crate) fn opt_release_held() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_OPT_RELEASE_HELD",
        "non-blocking release_held + bounded COM reaper",
    )
}

/// Whether a fixed-function call of the title's (topology, viewports,
/// scissors, blend factor, stencil ref, depth bounds) that sets what the host
/// list already has is skipped (larpcity/larp 54bf91a, #1557).
#[inline]
pub(crate) fn opt_fixed_state_dedup() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_FIXED_STATE_DEDUP", "fixed-function state dedup")
}

/// Whether the recorder that wins a frame's descriptor heap pass claims the
/// frame before it takes the pass's lock, so the other recording threads of
/// that frame do not wait on it for the whole pass (`draw::HeapPass`).
/// Port of larpcity/larp#5504 and #5664 (kdima8398-ctrl), GPL-3.0.
#[inline]
pub(crate) fn opt_heap_pass_claim() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_HEAP_PASS_CLAIM", "heap pass frame claimed before its lock")
}

/// Whether the descriptor heap pass leaves alone an untouched slot whose old
/// watch now meets a buffer the GPU took (`draw::Picks::defer_taken`).
/// Port of larpcity/larp#5071 (larping-clanker), GPL-3.0. A correctness fix:
/// on by default; `0` mirrors such slots as before.
#[inline]
pub(crate) fn heap_taken_defer() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_HEAP_TAKEN_DEFER", "heap pass leaves stale slots over GPU-taken buffers")
}

/// Whether the descriptor heap pass leaves out of the next pass the slots it
/// remade itself while it looked at them (`HostHeap::note_buffer`).
/// Port of larpcity/larp#2839 (TreXito), GPL-3.0.
#[inline]
pub(crate) fn opt_heap_pass_skip_echo() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_HEAP_PASS_SKIP_ECHO", "heap pass does not name its own slots again")
}

/// Whether `Host::mips_send` records the mip handles' uploads and card
/// copies in barrier waves, one `ResourceBarrier` for every texture the
/// next copies need moved, instead of one per op (larpcity/larp#4404).
#[inline]
pub(crate) fn opt_mips_waves() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_MIPS_WAVES", "mip handles' copies in barrier waves")
}

/// Whether the mip handles' host textures whose upload was detiled are
/// made ahead of their drain on one thread of their own, at most 256 and
/// 64 MiB waiting (larpcity/larp#3092); off: each is made by its drain.
#[inline]
pub(crate) fn opt_mips_ahead() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_MIPS_AHEAD", "mip handles' textures made ahead of their drain")
}

/// Whether to install the title's native fence wait detour on supported
/// builds (larpcity/larp 25234f6, #4477).
pub fn opt_fence_wait() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_FENCE_WAIT", "title fence wait")
}

/// FAVELA: unlike the flags above this one is OFF unless asked for
/// (`LARP_OPT_SKIP_UNTOUCHED_LISTS=1`): a list left out of its submission
/// that held work the layer did not note would lose that work.
#[inline]
pub(crate) fn opt_skip_untouched_lists() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let var = "LARP_OPT_SKIP_UNTOUCHED_LISTS";
        let on = larp_core::switch::on(var);
        tracing::info!(on, "perf: skip submitting untouched title command lists ({var})");
        on
    })
}

/// Whether a buffer object's uploaded copy (`crate::shadow`'s
/// `Shadow::uploaded_copy`) is a piece of one of the layer's card heaps
/// (`crate::heaps`) instead of a committed buffer of its own. Port of
/// larpcity/larp#5119 (the upstream change has no switch; this one is
/// FAVELA's, to go back: `LARP_PLACED_UPLOADED_COPIES=0`).
#[inline]
pub(crate) fn placed_uploaded_copies() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_PLACED_UPLOADED_COPIES", "buffer objects' uploaded copies placed in card heaps")
}

/// `LARP_HEAP_DIRECT` (opt-in): the fed graphics heap's card buffer is
/// made in GPU_UPLOAD memory the CPU maps, and the title's announced
/// writes are written into it where they lie instead of going up through
/// the copy queue (`crate::heapfeed`, `crate::shadow::fed_copy`). Design
/// after vodka-rdna#79 / larpcity/larp#5707 (GPL-3.0), as PLANO-0616's P3.
#[inline]
pub(crate) fn heap_direct() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_HEAP_DIRECT");
        tracing::info!(on, "perf: fed heap written directly in GPU_UPLOAD memory (LARP_HEAP_DIRECT)");
        on
    })
}

/// `LARP_OBJECT_DIRECT` (opt-in): a buffer object's uploaded copy is made
/// in GPU_UPLOAD memory the CPU maps, and a closed write lock's bytes are
/// written into it where they lie instead of going up through the copy
/// queue (`crate::shadow::uploaded_copy`). PLANO-0616's P3, with
/// [`heap_direct`].
#[inline]
pub(crate) fn object_direct() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_OBJECT_DIRECT");
        tracing::info!(on, "perf: buffer objects written directly in GPU_UPLOAD memory (LARP_OBJECT_DIRECT)");
        on
    })
}

/// `LARP_FEED_EARLY` (opt-in): the fed heap's copies queued so far are
/// sent (and the copy fence signalled) right after a submission's
/// preparing, ahead of the refresh work it sets up, instead of after it
/// (`crate::host::submit_held`). The "send early" part of larpcity/larp
/// #6200, as PLANO-0616's P3. Each submission decides for itself, so a route
/// may alternate it (`crate::alternate`).
#[inline]
pub(crate) fn feed_early() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let said = || {
        let on = larp_core::switch::on("LARP_FEED_EARLY");
        tracing::info!(on, "perf: fed heap copies sent ahead of the preparing (LARP_FEED_EARLY)");
        on
    };
    crate::alternate::held(crate::alternate::Switch::FeedEarly).unwrap_or_else(|| *ON.get_or_init(said))
}

/// `LARP_COPY_SEND_EARLY` (opt-in): a submission's batched copies
/// (`crate::host::small_and_heap_send`) are sent and the copy fence
/// signalled right after its preparing, and again at the usual place for
/// what the preparing itself queued (PLANO-0616's P1). Each submission
/// decides for itself, so a route may alternate it (`crate::alternate`).
#[inline]
pub(crate) fn copy_send_early() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let said = || {
        let on = larp_core::switch::on("LARP_COPY_SEND_EARLY");
        tracing::info!(on, "perf: batched copies sent ahead of the preparing (LARP_COPY_SEND_EARLY)");
        on
    };
    crate::alternate::held(crate::alternate::Switch::CopySendEarly).unwrap_or_else(|| *ON.get_or_init(said))
}

/// `LARP_PREP_LAZY_SIG` (opt-in, FAVELA 22/12, RE do preparo): an indirect
/// execution asks for the signature of a dispatch in parts only when it is
/// one (a dispatch with a group base and no bound of its own); off: asked
/// at every indirect execution, draws included, and dropped. Same commands.
#[inline]
pub(crate) fn prep_lazy_sig() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_PREP_LAZY_SIG");
        tracing::info!(
            target: "larp_gpu::host",
            on,
            "perf: the signature of a dispatch in parts asked for only when one is made (LARP_PREP_LAZY_SIG)"
        );
        on
    })
}

/// `LARP_HEAP_WATCH_INDEX` (opt-in, FAVELA 23/12): the pass over the buffer
/// views shaders pick by index finds the watched ranges a change of host
/// copies meets in an index by where they begin (`crate::draw`'s
/// `WatchIndex`); off: it asks every one of them at every pass. The same
/// slots are named.
#[inline]
pub(crate) fn heap_watch_index() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_HEAP_WATCH_INDEX");
        tracing::info!(
            target: "larp_gpu::host",
            on,
            "perf: the heap pass finds the ranges a change of host copies meets in an index by where they begin (LARP_HEAP_WATCH_INDEX)"
        );
        on
    })
}

/// `LARP_HEAP_HOLD_ONCE` (opt-in, FAVELA 23/12): the pass over the buffer
/// views shaders pick by index holds for the title's list all the copies it
/// has only to hold by one count, not by a hold of each at every pass
/// (`crate::draw`'s `PassCopies`). The same copies are held, for as long.
/// Not in a diagnostics build, which counts the holds one by one.
#[inline]
pub(crate) fn heap_hold_once() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = larp_core::switch::on("LARP_HEAP_HOLD_ONCE");
        let on = asked && !cfg!(feature = "diagnostics");
        tracing::info!(
            target: "larp_gpu::host",
            on,
            asked,
            "perf: the heap pass holds the copies it has only to hold by one count (LARP_HEAP_HOLD_ONCE)"
        );
        on
    })
}

/// `LARP_OPT_RECORD_PRIORITY` (opt-in, unlike the flags above; port of
/// larpcity/larp#6004, GPL-3.0): 1 (`1` or `on`) raises the title's
/// recording threads to `THREAD_PRIORITY_HIGHEST` (`crate::list`'s
/// `recording_priority`); 2 (`ab`) switches that at every frame-rate line,
/// for a measurement in one run; 0 (unset or anything else) leaves them as
/// the title made them. Read once, at the first reset of a title list.
pub(crate) fn opt_record_priority() -> u8 {
    #[cfg(windows)]
    {
        *RECORD_PRIORITY.get_or_init(|| {
            let mode = record_priority_mode(std::env::var("LARP_OPT_RECORD_PRIORITY").ok().as_deref());
            tracing::info!(
                target: "larp_gpu::host",
                mode,
                "perf: title recording threads at HIGHEST priority (LARP_OPT_RECORD_PRIORITY; 0 off, 1 on, 2 ab)"
            );
            mode
        })
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// [`opt_record_priority`]'s mode, read once.
#[cfg(windows)]
static RECORD_PRIORITY: OnceLock<u8> = OnceLock::new();

/// [`opt_record_priority`]'s mode if it has been read, else 0, without
/// reading it: the report line says nothing before the title records.
pub(crate) fn record_priority_if_read() -> u8 {
    #[cfg(windows)]
    {
        RECORD_PRIORITY.get().copied().unwrap_or(0)
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// The mode a value of `LARP_OPT_RECORD_PRIORITY` asks for: `0`/`off` 0,
/// `1`/`on` 1, `ab` 2 (case-insensitive, padding ignored); unset or empty
/// is 0, and any other spelling warns and is 0.
#[cfg(any(windows, test))]
fn record_priority_mode(value: Option<&str>) -> u8 {
    let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return 0;
    };
    match v.to_ascii_lowercase().as_str() {
        "0" | "off" => 0,
        "1" | "on" => 1,
        "ab" => 2,
        _ => {
            tracing::warn!(target: "larp_gpu::host", value = v, "LARP_OPT_RECORD_PRIORITY: not 0, off, 1, on or ab; off");
            0
        }
    }
}

#[cfg(test)]
mod record_priority_tests {
    #[test]
    fn record_priority_is_opt_in() {
        use super::record_priority_mode;
        for (v, mode) in [
            (None, 0),
            (Some(""), 0),
            (Some("0"), 0),
            (Some("off"), 0),
            (Some("yes"), 0),
            (Some("1"), 1),
            (Some(" on "), 1),
            (Some("ON"), 1),
            (Some("ab"), 2),
            (Some("AB\r\n"), 2),
        ] {
            assert_eq!(record_priority_mode(v), mode, "{v:?}");
        }
    }
}
