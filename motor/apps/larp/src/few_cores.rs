//! `LARP_FEW_CORES`: what the layer chooses by itself on a processor with
//! six fast cores or fewer.
//!
//! The title's recording threads are eight here ([`crate::subrender`]) on
//! every processor, unless more or fewer are asked for. With fewer fast cores than that they wait for a
//! processor instead of recording, beside the title's own job threads,
//! some of which it runs at `THREAD_PRIORITY_HIGHEST` (its
//! `SetThreadPriority` calls, in our logs). So with the switch on:
//! - six recording threads instead of eight;
//! - those threads at `THREAD_PRIORITY_HIGHEST`, level with the title's.
//!
//! Fast cores are counted as cores, not as hardware threads, and only those
//! of the fastest class the frame's threads may run on
//! (`larp_hle::modules::placement::fast_cores`): a processor of eight fast
//! cores without a second hardware thread keeps its eight threads.
//!
//! What the user chose by hand stays: `LARP_SUBRENDER_WORKERS` set leaves
//! the count alone, `LARP_OPT_RECORD_PRIORITY` set leaves the priority
//! alone.
//!
//! By itself (22/12) only the count, and only with twelve usable hardware
//! threads or fewer: a hybrid of six fast cores and twenty threads (Core i5
//! 13600K) keeps its eight. The raised priority is asked for: it may take
//! the sound's time. UNTESTED on such a processor; `LARP_FEW_CORES=0` is as
//! before.
//!
//! The smaller count on small processors is an idea of skuza-oss/vodka
//! (8ae22b0, GPL-3.0-or-later), which takes half the hardware threads; the
//! rule and the code here are ours.

use std::sync::OnceLock;

/// The most fast cores a processor has for the choice to be made.
const FEW: usize = 6;

/// The recording threads on such a processor: the fewest this layer adds
/// to the title's five without giving its async compute back.
const WORKERS: usize = 6;

/// Which halves are asked for, or chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Halves {
    workers: bool,
    priority: bool,
}

/// `LARP_FEW_CORES`: `1`/`on` both halves, `workers` or `priority` one of
/// them (for a measurement), `0`/`off` none; `None` for unset, empty or
/// `auto`: [`by_itself`]; anything else none, with a warning.
fn parse(value: Option<&str>) -> Option<Halves> {
    let none = Halves::default();
    let v = value.map(str::trim).filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("auto"))?;
    Some(match v.to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => none,
        "1" | "on" | "true" | "yes" => Halves { workers: true, priority: true },
        "workers" => Halves { workers: true, priority: false },
        "priority" => Halves { workers: false, priority: true },
        _ => {
            tracing::warn!(target: "larp_gpu::host", value = v, "LARP_FEW_CORES: not 0, 1, auto, workers or priority; off");
            none
        }
    })
}

/// What is asked for with no word of the user's, on a processor of
/// `threads` usable hardware threads.
fn by_itself(threads: usize) -> Halves {
    Halves { workers: larp_core::processor::few(threads), priority: false }
}

/// What is done of `asked` on a processor of `fast` fast cores (`None`: the
/// host would not say), leaving what `by_hand` says the user set.
fn choose(asked: Halves, fast: Option<usize>, by_hand: Halves) -> Halves {
    let few = fast.is_some_and(|n| (1..=FEW).contains(&n));
    Halves { workers: few && asked.workers && !by_hand.workers, priority: few && asked.priority && !by_hand.priority }
}

/// The choice, made and logged once. After `placement::start`.
fn chosen() -> Halves {
    static CHOSEN: OnceLock<Halves> = OnceLock::new();
    *CHOSEN.get_or_init(|| {
        let said = parse(std::env::var("LARP_FEW_CORES").ok().as_deref());
        let asked = said.unwrap_or_else(|| {
            if larp_core::switch::pc_rules() { by_itself(larp_core::processor::usable()) } else { Halves::default() }
        });
        if asked == Halves::default() {
            return asked;
        }
        let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.to_string_lossy().trim().is_empty());
        let by_hand = Halves { workers: set("LARP_SUBRENDER_WORKERS"), priority: set("LARP_OPT_RECORD_PRIORITY") };
        let fast = larp_hle::modules::placement::fast_cores();
        let does = choose(asked, fast, by_hand);
        tracing::info!(
            target: "larp_gpu::host",
            fast_cores = ?fast,
            six_recording_threads = does.workers,
            recording_threads_raised = does.priority,
            count_set_by_hand = by_hand.workers,
            priority_set_by_hand = by_hand.priority,
            by_itself = said.is_none(),
            "few cores (LARP_FEW_CORES): the choice for this processor (made at {FEW} fast cores or fewer); UNTESTED on such a processor"
        );
        does
    })
}

/// The recording threads to run where `LARP_SUBRENDER_WORKERS` does not
/// say, of `most` at most.
pub fn workers(most: usize) -> usize {
    if chosen().workers { most.min(WORKERS) } else { most }
}

/// Whether the recording threads are to be raised.
pub fn raises() -> bool {
    chosen().priority
}

/// Raises the recording threads `made`, of which there should be
/// `expected`; with any other number they are not known to be those, and
/// nothing is raised.
pub fn raise(made: &[u32], expected: usize) {
    if made.len() != expected {
        tracing::warn!(
            target: "larp_gpu::host",
            made = made.len(),
            expected,
            "few cores (LARP_FEW_CORES): the title's recording threads not told apart; none raised"
        );
        return;
    }
    let raised = made.iter().filter(|&&id| larp_hle::modules::placement::raise_to_highest(id)).count();
    tracing::info!(
        target: "larp_gpu::host",
        raised,
        of = made.len(),
        "few cores (LARP_FEW_CORES): recording threads raised to HIGHEST"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Halves = Halves { workers: false, priority: false };
    const BOTH: Halves = Halves { workers: true, priority: true };
    const COUNT: Halves = Halves { workers: true, priority: false };
    const RAISE: Halves = Halves { workers: false, priority: true };

    #[test]
    fn the_words_and_the_processors_own_choice() {
        for (value, halves) in [
            (None, None),
            (Some(""), None),
            (Some(" Auto "), None),
            (Some(" 0 "), Some(NONE)),
            (Some("OFF"), Some(NONE)),
            (Some("maybe"), Some(NONE)),
            (Some("1"), Some(BOTH)),
            (Some("On\r\n"), Some(BOTH)),
            (Some("workers"), Some(COUNT)),
            (Some("Priority"), Some(RAISE)),
        ] {
            assert_eq!(parse(value), halves, "{value:?}");
        }
    }

    /// The parts it is for, their neighbours, and the owner's PC.
    #[test]
    fn by_itself_only_the_count_and_only_on_few_threads() {
        use larp_core::processor::simulated;
        let does = |p: &larp_core::processor::Processor| {
            let fast = p.cores.iter().filter(|c| c.threads & p.fast() != 0).count();
            choose(by_itself(p.threads().count_ones() as usize), Some(fast), NONE)
        };
        for on in [simulated::ryzen_7600(), simulated::core_12400f(), simulated::core_12100f()] {
            assert_eq!(does(&on), COUNT, "{}", on.name);
        }
        for off in [
            simulated::core_13600k(),
            simulated::core_ultra_155h(),
            simulated::ryzen_9800x3d(),
            simulated::core_ultra_285k(),
            simulated::owner(),
        ] {
            assert_eq!(does(&off), NONE, "{}", off.name);
        }
    }

    #[test]
    fn only_six_fast_cores_or_fewer_get_the_choice() {
        for fast in 1..=6 {
            assert_eq!(choose(BOTH, Some(fast), NONE), BOTH, "{fast}");
        }
        for fast in [None, Some(0), Some(7), Some(8), Some(16)] {
            assert_eq!(choose(BOTH, fast, NONE), NONE, "{fast:?}");
        }
        assert_eq!(choose(NONE, Some(4), NONE), NONE);
        assert_eq!(choose(COUNT, Some(4), NONE), COUNT);
    }

    #[test]
    fn what_was_set_by_hand_stays() {
        assert_eq!(choose(BOTH, Some(6), COUNT), RAISE);
        assert_eq!(choose(BOTH, Some(6), RAISE), COUNT);
        assert_eq!(choose(BOTH, Some(6), BOTH), NONE);
    }
}
