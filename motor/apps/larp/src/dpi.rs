//! FAVELA: the process's DPI awareness, declared before any window is made,
//! with `LARP_DPI_AWARE=1` (a switch word; off by default).
//!
//! The idea and `declare` are larpcity/larp#2600 (BeegSchmooze, GPL-3.0;
//! closed for an unrelated branch mix-up, issue #2511), turned around into
//! an opt-in. A program that declares nothing is DPI-unaware: on a 4K
//! monitor at 150% Windows tells it 2560x1440 and stretches its windows, and
//! the game's swap chain of 3840x2160 is then composed by the desktop
//! (Composed Flip) instead of flipped on its own (iceboerg00/larp-amd#1169
//! measured Independent Flip and steady presents once the window was made
//! per-monitor aware). Per-monitor aware (v2), every window size, place and
//! cursor position is in physical pixels, as Windows' "Override high DPI
//! scaling behavior: Application" makes it. Not ported from #2600: the
//! framed window's size scaled by the system DPI and `WM_DPICHANGED` (moved
//! to a monitor of another scale, the window keeps its pixels). Since 23/12
//! `larp-hle`'s `lifecycle` makes the title's window larger by the screen's
//! scale itself, so that a framed one is as large as Windows showed it.
//!
//! The proof line is `larp_gpu::display_mode`'s, at the first display mode
//! applied: the window's awareness, its DPI, its rectangle and its monitor's.

/// `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`.
const PER_MONITOR_V2: isize = -4;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetProcessDpiAwarenessContext(context: isize) -> i32;
}

/// Whether `LARP_DPI_AWARE` asks for per-monitor awareness. Read once.
pub fn asked() -> bool {
    static ASKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| larp_core::switch::on("LARP_DPI_AWARE"))
}

/// First thing in `larp run`, before the host, the splash or the title
/// makes a window: per-monitor aware (v2) if [`asked`], else nothing.
pub fn declare() {
    if !asked() {
        return;
    }
    // SAFETY: a plain call with a documented constant.
    if unsafe { SetProcessDpiAwarenessContext(PER_MONITOR_V2) } != 0 {
        tracing::info!(target: "larp_gpu::host", "LARP_DPI_AWARE=1: the process is per-monitor DPI aware (v2); window sizes are physical pixels");
    } else {
        // Already declared (a compatibility override or a manifest), or a
        // Windows before 10 1703.
        tracing::info!(
            target: "larp_gpu::host",
            error = %std::io::Error::last_os_error(),
            "LARP_DPI_AWARE=1: the process's DPI awareness is not changed (declared already?)"
        );
    }
}

#[cfg(test)]
mod tests {
    //! A process's awareness is set once and for good, and the test harness
    //! runs every test of this program in one process, so each case runs in
    //! a process of its own: this test program again, running only
    //! [`probe`] (larpcity/larp#2600's tests, for the opt-in).

    use std::process::Command;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetThreadDpiAwarenessContext() -> isize;
        fn GetAwarenessFromDpiAwarenessContext(context: isize) -> i32;
    }

    /// Set in the child process only.
    const PROBE: &str = "LARP_DPI_TEST_PROBE";
    /// `DPI_AWARENESS_UNAWARE`.
    const UNAWARE: i32 = 0;
    /// `DPI_AWARENESS_PER_MONITOR_AWARE`.
    const PER_MONITOR: i32 = 2;

    /// In the child: declares, then says the awareness a new thread has (one
    /// that sets no context of its own has the process's). Elsewhere it does
    /// nothing.
    #[test]
    fn probe() {
        if std::env::var_os(PROBE).is_none() {
            return;
        }
        super::declare();
        let awareness = std::thread::spawn(|| {
            // SAFETY: inspects the current thread's context only.
            unsafe { GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()) }
        })
        .join()
        .unwrap();
        println!("awareness={awareness};");
    }

    /// The awareness [`probe`] reports in a new process, with
    /// `LARP_DPI_AWARE` given as `aware` (or not at all).
    fn awareness_in_a_new_process(aware: Option<&str>) -> i32 {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["dpi::tests::probe", "--exact", "--nocapture", "--test-threads=1"])
            .env(PROBE, "1")
            .env_remove("LARP_DPI_AWARE");
        if let Some(aware) = aware {
            command.env("LARP_DPI_AWARE", aware);
        }
        let out = command.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "the probe failed: {said}");
        said.split("awareness=")
            .nth(1)
            .and_then(|rest| rest.split(';').next())
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or_else(|| panic!("the probe ran but said nothing: {said}"))
    }

    #[test]
    fn by_default_the_process_stays_unaware() {
        assert_eq!(awareness_in_a_new_process(None), UNAWARE);
        assert_eq!(awareness_in_a_new_process(Some("0")), UNAWARE);
    }

    #[test]
    fn larp_dpi_aware_makes_a_new_thread_per_monitor_aware() {
        assert_eq!(awareness_in_a_new_process(Some("1")), PER_MONITOR);
    }
}
