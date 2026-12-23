//! FAVELA (22/12): a thread of low priority holds a lock the title's frame
//! needs at normal priority (`LARP_STREAM_LOCK_BOOST=1`, off by default).
//!
//! The streamed textures' handles (`crate::mips`) and the storage scheduler
//! (`larp_hle` dstorage) are locks three kinds of thread take: the storage
//! workers, which run below normal; the title's streaming loader, which the
//! title runs at idle; and the threads a frame waits for, the submitting one
//! at every submission. A lock of Rust's lends the holder nothing: where the
//! game keeps every core busy, as it does while it drives through the city, a
//! low thread put off its core inside the lock stays off it for as long as the
//! others want it, and the submitting thread stands there with it. So whoever
//! holds one of these is at normal priority while it does, and goes back to
//! its own after. Only the lock's few microseconds: the reading, the
//! decompression and the detiling stay below normal, as they were.
//!
//! Same picture: no work is added, left out or put in another order.

use std::sync::OnceLock;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_STREAM_LOCK_BOOST");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_STREAM_LOCK_BOOST=1: a thread below normal priority holds the streaming locks at normal"
            );
        }
        on
    })
}

/// The priority the thread goes back to when this is dropped, if it was
/// raised. Taken before the lock and dropped after it.
#[must_use]
pub struct Boost(Option<i32>);

impl Boost {
    /// Nothing raised.
    pub const fn none() -> Boost {
        Boost(None)
    }
}

/// This thread at normal priority until what this returns is dropped, if it
/// is below that now and the switch is on.
pub fn hold() -> Boost {
    if on() { raise() } else { Boost(None) }
}

#[cfg(windows)]
fn raise() -> Boost {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_NORMAL,
    };
    // SAFETY: plain calls on the calling thread's own handle.
    unsafe {
        let own = GetThreadPriority(GetCurrentThread());
        // (Its error value is above every priority.)
        if own < THREAD_PRIORITY_NORMAL && SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL) != 0 {
            Boost(Some(own))
        } else {
            Boost(None)
        }
    }
}

#[cfg(not(windows))]
fn raise() -> Boost {
    Boost(None)
}

impl Drop for Boost {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(own) = self.0 {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
            // SAFETY: as in `raise`.
            unsafe { SetThreadPriority(GetCurrentThread(), own) };
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, SetThreadPriority};

    fn now() -> i32 {
        // SAFETY: a plain query.
        unsafe { GetThreadPriority(GetCurrentThread()) }
    }

    /// Below normal (the storage workers) and idle (the title's loader) go
    /// up while they hold, and back to their own.
    #[test]
    fn a_low_thread_is_at_normal_only_while_it_holds() {
        for own in [-1, -2, -15] {
            std::thread::spawn(move || {
                // SAFETY: the test's own thread.
                unsafe { SetThreadPriority(GetCurrentThread(), own) };
                {
                    let _boost = raise();
                    assert_eq!(now(), 0);
                    // One inside another raises nothing and gives nothing back.
                    drop(raise());
                    assert_eq!(now(), 0);
                }
                assert_eq!(now(), own);
            })
            .join()
            .unwrap();
        }
    }

    #[test]
    fn a_thread_at_normal_or_above_is_left_alone() {
        for own in [0, 1, 2] {
            std::thread::spawn(move || {
                // SAFETY: the test's own thread.
                unsafe { SetThreadPriority(GetCurrentThread(), own) };
                let boost = raise();
                assert_eq!((now(), boost.0), (own, None));
            })
            .join()
            .unwrap();
        }
    }
}
