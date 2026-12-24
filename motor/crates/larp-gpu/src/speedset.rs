//! FAVELA (24/12): the speed work measured as one set, on from the start of a run
//! (`LARP_SPEED_SET`; 0.6.30).
//!
//! Each of these switches was written off by default and measured with the others: 4K, everything
//! at Ultra, ray tracing at Ultra, no generated frames. Here they are set as variables before
//! anything reads a switch, where the player (or the launcher) has not set them: a switch keeps its
//! own meaning and its own way back, and the shader cache keys them as ever.
//!
//! What the processor does ([`PROCESSOR`]) is any PC's. What changes the programs the card runs, or
//! how its memory is filled ([`CARD`]), was measured on NVIDIA's cards alone and is set for those.
//! `LARP_SPEED_SET=0` sets nothing, `processor` the first list, `1` both on any card.

/// The processor's side: when and how the frame's lists, copies and structures are made.
const PROCESSOR: [(&str, &str); 20] = [
    ("LARP_BUILD_READS_DIRECT", "1"),
    ("LARP_RT_LIST_PREFETCH", "1"),
    ("LARP_UPLOAD_COPY_ASIDE", "1"),
    ("LARP_FEED_NO_ZERO", "1"),
    ("LARP_FEED_AHEAD", "1"),
    ("LARP_TAKEN_GAP", "1"),
    ("LARP_BORROW_COPIES", "1"),
    ("LARP_PIECES_STRIPES", "1"),
    ("LARP_SHAPE_HASH_WIDE", "1"),
    ("LARP_THIN_TASKS", "light"),
    ("LARP_LIST_STEADY", "1"),
    ("LARP_LIST_ONE_READ", "1"),
    ("LARP_FEED_COPY_ASIDE", "1"),
    ("LARP_PATCH_CLZERO", "1"),
    ("LARP_RT_AHEAD", "1"),
    ("LARP_THIN_LATE", "1"),
    ("LARP_HEAP_WATCH_INDEX", "1"),
    ("LARP_HEAP_HOLD_ONCE", "1"),
    ("LARP_FEED_LANES", "1"),
    ("LARP_FEED_LANES_AHEAD", "1"),
];

/// The card's side: the forms of the title's programs, and the uploads.
const CARD: [(&str, &str); 24] = [
    ("LARP_NATIVE_FP16", "1"),
    ("LARP_NATIVE_FP16_SAFE", "1"),
    ("LARP_NVIDIA_FLOAT", "1"),
    ("LARP_LIST_WORD_ROOT", "1"),
    ("LARP_INLINE_SHIFTS", "1"),
    ("LARP_LIST_BLOCK", "desenhos"),
    ("LARP_MESH_COUNTS_FOLD", "lean"),
    ("LARP_SHADER_OPT", "17023"),
    ("LARP_ZERO_RULE_ONCE", "todos"),
    ("LARP_EARLY_READS", "padrao"),
    ("LARP_TEX_UPLOAD_CARD", "1"),
    ("LARP_TWIN_HOLD", "1"),
    ("LARP_COPY_BACK_HOP", "1"),
    ("LARP_FINITE_SOURCES", "todos,n2,dois"),
    ("LARP_MESHLET_CUT", "1"),
    ("LARP_GI_ULTRA_OWN", "8cb27ccf2d50c606,6bb493a39685ddcc"),
    ("LARP_TUNED_PROGRAMS", "padrao"),
    ("LARP_SHORT_RECIPES", "norm,rtz"),
    ("LARP_FIRST_LANE_ONCE", "1"),
    ("LARP_EARLY_READS_MESH", "padrao"),
    ("LARP_MASK_BY_PATH", "1"),
    ("LARP_PS_KILL", "7"),
    ("LARP_PS_HALVES", "3"),
    ("LARP_SPLIT_BY_SIZE", "1"),
];

/// Which lists a run gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lists {
    processor: bool,
    card: bool,
}

/// What `LARP_SPEED_SET` says; `nvidia` is asked only where it is not said.
fn lists(asked: Option<&str>, nvidia: impl FnOnce() -> bool) -> Lists {
    match asked.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => Lists { processor: false, card: false },
        Some("processor") => Lists { processor: true, card: false },
        Some("1" | "on" | "true" | "yes") => Lists { processor: true, card: true },
        _ => Lists { processor: true, card: nvidia() },
    }
}

/// What to set, of what `set` does not say is set already.
fn picked(lists: Lists, set: impl Fn(&str) -> bool) -> Vec<(&'static str, &'static str)> {
    let processor = PROCESSOR.iter().filter(|_| lists.processor);
    let card = CARD.iter().filter(|_| lists.card);
    processor.chain(card).copied().filter(|&(var, _)| !set(var)).collect()
}

/// The start of `larp run`, before its threads and before anything reads a switch. Returns the
/// variables set, for the log.
pub fn begin() -> Vec<(&'static str, &'static str)> {
    let nvidia = || crate::cardpick::first().is_some_and(|d| crate::cardpick::real_ids(&d).0 == crate::amdgen::VENDOR_NVIDIA);
    let lists = lists(std::env::var("LARP_SPEED_SET").ok().as_deref(), nvidia);
    let picked = picked(lists, |var| std::env::var_os(var).is_some());
    for &(var, value) in &picked {
        // SAFETY (edition 2024 wording): called once at the start of `larp run`, before the
        // title's threads and the host's workers exist.
        #[allow(unused_unsafe)]
        unsafe {
            std::env::set_var(var, value);
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cards_list_is_nvidias_unless_asked() {
        let of = |asked, nvidia| lists(asked, || nvidia);
        let (none, processor, both) =
            (Lists { processor: false, card: false }, Lists { processor: true, card: false }, Lists { processor: true, card: true });
        assert_eq!(of(None, true), both);
        assert_eq!(of(None, false), processor);
        assert_eq!(of(Some(""), false), processor);
        assert_eq!(of(Some(" 1 "), false), both);
        assert_eq!(of(Some("Processor"), true), processor);
        assert_eq!(of(Some("0"), true), none);
    }

    #[test]
    fn what_is_set_already_stays() {
        let all = picked(Lists { processor: true, card: true }, |_| false);
        assert_eq!(all.len(), PROCESSOR.len() + CARD.len());
        let left = picked(Lists { processor: true, card: true }, |var| var == "LARP_FEED_AHEAD");
        assert_eq!(left.len(), all.len() - 1);
        assert!(!left.iter().any(|&(var, _)| var == "LARP_FEED_AHEAD"));
        assert!(picked(Lists { processor: false, card: false }, |_| false).is_empty());
    }

    /// Each switch once, and each with its line in the documentation.
    #[test]
    fn every_switch_is_documented_once() {
        let docs = include_str!("../../../docs/environment-variables.md");
        let mut seen = std::collections::BTreeSet::new();
        for (var, _) in PROCESSOR.into_iter().chain(CARD) {
            assert!(seen.insert(var), "{var} twice");
            assert!(docs.contains(&format!("`{var}`")), "{var}");
        }
    }
}
