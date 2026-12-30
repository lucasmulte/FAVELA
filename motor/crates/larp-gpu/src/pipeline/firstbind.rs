//! One thread at a time for a host pipeline's first bind (`LARP_PSO_FIRST_BIND_LOCK`, off
//! unless set).
//!
//! From vodka-continued's `crates/larp-gpu/src/pipeline/host.rs` (1f1b23a and 06f72da,
//! ClemEsBot1), over HombaGay420's lock (skuza-oss/vodka #2656), GPL-3.0-or-later.

use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};

/// Serializes the first `SetPipelineState` of each host PSO across threads
/// (#2624, #911).
///
/// With deferred lists several translation threads can bind the same new PSO
/// at the same moment. On NVIDIA drivers (seen on 621.24 and 621.47, RTX 3080
/// to RTX 5050) two such first binds have faulted together on one driver
/// object: `nvwgf2umx.dll` reads `0x444` from a null pointer, or the driver
/// fast-fails (0xC0000409) a moment later. D3D12 allows the overlap; the
/// driver presumably finishes per-PSO work on its first bind and does not
/// guard that against a second thread. One thread now binds first while the
/// others for that PSO wait; every later bind skips the lock after a single
/// acquire load. The locks are striped by PSO address so first
/// binds of different PSOs mostly still run in parallel.
///
/// On NVIDIA first binds of PSOs with a shader in common take turns too. The
/// fault at `0x444` kept coming with a lock per PSO (RTX 5060 and 5060 Ti with
/// DLSS frame generation, driver 621.47): such PSOs can share the driver's
/// object, which a lock by PSO address cannot see. That is the suspected
/// cause, the fault has not been reproduced here. One turn for all of them
/// cost a hitch of 100 ms where many new PSOs came at once.
///
/// FAVELA: off unless `LARP_PSO_FIRST_BIND_LOCK` asks for it (`1`: by shared
/// shaders on NVIDIA, each PSO alone elsewhere; `pso`: each PSO alone; `all`:
/// one turn for all), until its cost in a first drive through the city is
/// measured. No run of ours has shown the fault.
#[derive(Default)]
pub(crate) struct FirstBind(AtomicBool);

/// Lock stripes for [`FirstBind`]: a power of two.
const FIRST_BIND_STRIPES: usize = 256;

static FIRST_BIND_LOCKS: [Mutex<()>; FIRST_BIND_STRIPES] =
    [const { Mutex::new(()) }; FIRST_BIND_STRIPES];

/// Which first binds wait for each other.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FirstBindLock {
    Off,
    /// Those of one PSO.
    PerPso,
    /// Those of PSOs with a shader in common.
    Shaders,
    /// All of them.
    OneTurn,
}

impl FirstBindLock {
    /// The stripes to take, in the one order every thread takes them in.
    /// `shaders` is the pipeline's name, `[vertex <hash>, pixel <hash>]`.
    fn stripes(self, key: usize, shaders: &str) -> Vec<usize> {
        match self {
            Self::Off => Vec::new(),
            Self::PerPso => vec![first_bind_stripe(key)],
            Self::OneTurn => vec![0],
            Self::Shaders => {
                let mut stripes: Vec<usize> = shaders
                    .split(|c: char| !c.is_ascii_hexdigit())
                    .filter(|hash| hash.len() == 16)
                    .filter_map(|hash| u64::from_str_radix(hash, 16).ok())
                    .map(|hash| first_bind_stripe(hash as usize))
                    .collect();
                if stripes.is_empty() {
                    stripes.push(first_bind_stripe(key));
                }
                stripes.sort_unstable();
                stripes.dedup();
                stripes
            }
        }
    }
}

fn first_bind_lock() -> FirstBindLock {
    static LOCK: OnceLock<FirstBindLock> = OnceLock::new();
    *LOCK.get_or_init(|| {
        let lock = parse_first_bind_lock(
            std::env::var("LARP_PSO_FIRST_BIND_LOCK").ok().as_deref(),
            crate::amdgen::Vendor::of_host_now() == crate::amdgen::Vendor::Nvidia,
        );
        if lock != FirstBindLock::Off {
            tracing::info!(target: "larp_gpu::host", ?lock, "LARP_PSO_FIRST_BIND_LOCK: the first binds of pipelines take turns");
        }
        lock
    })
}

/// Off unset, empty or with `0`, `off`, `false` or `no`, else as `pso` or `all`
/// ask, and by shared shaders on NVIDIA alone.
fn parse_first_bind_lock(raw: Option<&str>, nvidia: bool) -> FirstBindLock {
    let raw = raw.map_or("", str::trim);
    if ["", "0", "off", "false", "no"].iter().any(|off| raw.eq_ignore_ascii_case(off)) {
        FirstBindLock::Off
    } else if raw.eq_ignore_ascii_case("all") {
        FirstBindLock::OneTurn
    } else if nvidia && !raw.eq_ignore_ascii_case("pso") {
        FirstBindLock::Shaders
    } else {
        FirstBindLock::PerPso
    }
}

/// The stripe for the object at `key`: its low bits are alignment, so mix
/// the address before taking the stripe.
fn first_bind_stripe(key: usize) -> usize {
    let mixed = (key as u64 >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed >> 56) as usize & (FIRST_BIND_STRIPES - 1)
}

impl FirstBind {
    /// Runs `bind` for the object at `key`, made of `shaders`: under its
    /// stripes' locks until a first bind of it has returned, then without any.
    pub(crate) fn run<R>(&self, key: usize, shaders: &str, bind: impl FnOnce() -> R) -> R {
        self.run_with(first_bind_lock, key, shaders, bind)
    }

    /// [`FirstBind::run`], with the lock that `lock` names, which is asked
    /// only while no first bind has returned.
    #[inline]
    fn run_with<R>(
        &self, lock: impl FnOnce() -> FirstBindLock, key: usize, shaders: &str, bind: impl FnOnce() -> R,
    ) -> R {
        // Acquire: whatever the finished first bind did happens before ours.
        if self.0.load(std::sync::atomic::Ordering::Acquire) {
            return bind();
        }
        match lock() {
            FirstBindLock::Off => bind(),
            lock => self.run_locked(&lock.stripes(key, shaders), bind),
        }
    }

    #[cold]
    #[inline(never)]
    fn run_locked<R>(&self, stripes: &[usize], bind: impl FnOnce() -> R) -> R {
        // `SetPipelineState` returns nothing and does not call back into the
        // layer, so a poisoned stripe guards nothing broken.
        let _held: Vec<_> =
            stripes.iter().map(|&s| FIRST_BIND_LOCKS[s].lock().unwrap_or_else(|e| e.into_inner())).collect();
        let result = bind();
        self.0.store(true, std::sync::atomic::Ordering::Release);
        result
    }

    #[cfg(test)]
    fn done(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_bind_lock_is_off_unless_asked_for_and_by_shaders_on_nvidia() {
        use FirstBindLock::*;
        for raw in [Some("1"), Some("on"), Some(" yes ")] {
            assert_eq!(parse_first_bind_lock(raw, true), Shaders, "{raw:?}");
            assert_eq!(parse_first_bind_lock(raw, false), PerPso, "{raw:?}");
        }
        assert_eq!(parse_first_bind_lock(Some(" PSO\r"), true), PerPso);
        assert_eq!(parse_first_bind_lock(Some("All"), true), OneTurn);
        for raw in [None, Some(""), Some("  "), Some("0"), Some(" off\r"), Some("FALSE"), Some("No")] {
            for nvidia in [false, true] {
                assert_eq!(parse_first_bind_lock(raw, nvidia), Off, "{raw:?}");
            }
        }
    }

    #[test]
    fn psos_with_a_shader_in_common_share_a_stripe_and_others_do_not() {
        let lock = |shaders| FirstBindLock::Shaders.stripes(0x7ff0_1234_5670, shaders);
        let both = lock("[vertex 7affbd5bbaa830f3, pixel 7c649c422f6208e4]");
        assert_eq!(both.len(), 2);
        assert!(both.is_sorted(), "one order for all threads: {both:?}");
        assert!(lock("[vertex 9d0d11bffca13720, pixel 7c649c422f6208e4]").iter().any(|s| both.contains(s)));
        assert!(lock("[compute 9bdd33d77fb8ca0f]").iter().all(|s| !both.contains(s)));
        assert_eq!(lock("a name without one"), [first_bind_stripe(0x7ff0_1234_5670)]);
    }

    #[test]
    fn first_binds_of_different_psos_with_one_shader_never_overlap() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let names = [
            "[vertex 7affbd5bbaa830f3, pixel 7c649c422f6208e4]",
            "[vertex 9d0d11bffca13720, pixel 7c649c422f6208e4]",
        ];
        let (running, most, start) = (AtomicUsize::new(0), AtomicUsize::new(0), std::sync::Barrier::new(8));
        std::thread::scope(|scope| {
            for i in 0..8 {
                let (running, most, start) = (&running, &most, &start);
                scope.spawn(move || {
                    let first = FirstBind::default();
                    start.wait();
                    first.run_with(|| FirstBindLock::Shaders, 0x7ff0_1234_5670 + i * 0x100, names[i % 2], || {
                        most.fetch_max(running.fetch_add(1, SeqCst) + 1, SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(2));
                        running.fetch_sub(1, SeqCst);
                    });
                    assert!(first.done());
                });
            }
        });
        assert_eq!(most.into_inner(), 1);
    }

    #[test]
    fn first_bind_stripes_spread_aligned_addresses() {
        let used: std::collections::HashSet<usize> =
            (0..256usize).map(|i| first_bind_stripe(0x1_2340_0000 + i * 0x100)).collect();
        assert!(used.iter().all(|&s| s < FIRST_BIND_STRIPES));
        assert!(used.len() > FIRST_BIND_STRIPES / 2, "{} stripes used", used.len());
    }

    #[test]
    fn first_binds_of_one_pso_never_overlap_and_later_binds_skip_the_lock() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        use std::sync::mpsc::channel;
        let key = 0x7ff0_1234_5670;
        let stripe = &FIRST_BIND_LOCKS[first_bind_stripe(key)];
        let (first, finished) = (&FirstBind::default(), &AtomicBool::new(false));
        std::thread::scope(|scope| {
            let (entered, is_in) = channel();
            let (let_go, go) = channel::<()>();
            scope.spawn(move || {
                first.run_with(|| FirstBindLock::PerPso, key, "", || {
                    entered.send(()).unwrap();
                    go.recv().unwrap();
                    finished.store(true, SeqCst);
                });
            });
            is_in.recv().unwrap();
            // The first bind is held open: it runs under its stripe, and
            // none has returned, so the others below have to take that too.
            assert!(stripe.try_lock().is_err(), "the first bind runs without its lock");
            assert!(!first.done(), "done before it returned");
            let (asked, asking) = channel();
            let others: Vec<_> = (0..7)
                .map(|_| {
                    let asked = asked.clone();
                    scope.spawn(move || {
                        // `lock` is asked on the way to the lock alone.
                        let lock = || {
                            asked.send(()).unwrap();
                            FirstBindLock::PerPso
                        };
                        first.run_with(lock, key, "", || finished.load(SeqCst))
                    })
                })
                .collect();
            for _ in &others {
                asking.recv().unwrap();
            }
            // All seven saw no bind done and are on the locked path.
            let_go.send(()).unwrap();
            for other in others {
                assert!(other.join().unwrap(), "a bind ran beside the first");
            }
        });
        assert!(first.done());
        // Once a bind has finished, others run side by side, even while the
        // stripe is held (here by this thread), and do not ask for the policy.
        let _held = stripe.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(first.run_with(|| unreachable!(), key, "", || 7), 7);
    }

    #[test]
    fn a_first_bind_with_the_lock_turned_off_takes_none() {
        let key = 0x7ff0_1234_5670;
        let first = FirstBind::default();
        let _held = FIRST_BIND_LOCKS[first_bind_stripe(key)].lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(first.run_with(|| FirstBindLock::Off, key, "", || 7), 7);
        assert!(!first.done(), "nothing is noted of it");
    }
}
