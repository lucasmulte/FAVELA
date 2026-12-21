//! FAVELA (15/12, for 0.6.18): how our own swap chain presents when the
//! launcher says so (`LARP_PRESENT_SYNC`): the sync interval a present
//! waits for, and whether it may tear.
//!
//! Until now every present of ours went at interval 0 with tearing where
//! the system allows it, and nothing the player picked reached this
//! engine: the old engine's `VICTORY_PRESENT_SYNC` has no reader here, and
//! neither has the title's own `sync_interval` setting. Unset keeps that,
//! exactly: the switch only ever narrows it. `0` is interval 0 without
//! tearing; `1`..=`4` waits that many vertical blanks, without tearing
//! (the launcher's VSync on and half rate are 1 and 2; it sends the
//! variable only to an engine whose VERSAO.txt says present_sync=1).
//! Read once: a run presents one way.
//!
//! XeSS frame generation's chain is Intel's and has its own switch
//! (`LARP_XEFG_VSYNC`, `crate::xefg::present_args`) and is not touched here.
//! With Streamline the same interval is passed to its chain (`host.rs`; not
//! tried in the game), and our own frame generator still presents at interval 0
//! (`crate::dlssfg`).

use std::sync::OnceLock;

use windows::Win32::Graphics::Dxgi::DXGI_PRESENT;

/// The sync interval `LARP_PRESENT_SYNC` asks for, read once.
pub(crate) fn sync() -> Option<u32> {
    static SYNC: OnceLock<Option<u32>> = OnceLock::new();
    *SYNC.get_or_init(|| sync_of(std::env::var("LARP_PRESENT_SYNC").ok().as_deref()))
}

/// [`sync`] of a value already read: `0`..=`4` names an interval; unset, an
/// empty value or a word out of range names none (with a warning: the run
/// then presents as every build before did).
fn sync_of(value: Option<&str>) -> Option<u32> {
    let value = value?.trim();
    if value.is_empty() {
        return None;
    }
    match value.parse::<u32>() {
        Ok(n) if n <= 4 => Some(n),
        _ => {
            tracing::warn!("LARP_PRESENT_SYNC: {value:?} is not 0..=4, read as unset");
            None
        }
    }
}

/// The sync interval and flags of a present on our own swap chain: what
/// [`sync`] asks (its interval, and no tearing), else ours as they were
/// (interval 0, `flags`).
pub(crate) fn present_args(flags: DXGI_PRESENT) -> (u32, DXGI_PRESENT) {
    present_args_of(sync(), flags)
}

fn present_args_of(sync: Option<u32>, flags: DXGI_PRESENT) -> (u32, DXGI_PRESENT) {
    match sync {
        Some(n) => (n, DXGI_PRESENT(0)),
        None => (0, flags),
    }
}

#[cfg(test)]
mod tests {
    use super::{present_args_of, sync_of};
    use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, DXGI_PRESENT_ALLOW_TEARING};

    #[test]
    fn unset_keeps_the_old_present() {
        assert_eq!(sync_of(None), None);
        assert_eq!(sync_of(Some("")), None);
        assert_eq!(sync_of(Some("  ")), None);
        assert_eq!(present_args_of(None, DXGI_PRESENT_ALLOW_TEARING), (0, DXGI_PRESENT_ALLOW_TEARING));
    }

    #[test]
    fn a_number_waits_and_never_tears() {
        assert_eq!(sync_of(Some("0")), Some(0));
        assert_eq!(sync_of(Some("1")), Some(1));
        assert_eq!(sync_of(Some(" 2 ")), Some(2));
        assert_eq!(sync_of(Some("4")), Some(4));
        assert_eq!(present_args_of(Some(1), DXGI_PRESENT_ALLOW_TEARING), (1, DXGI_PRESENT(0)));
        assert_eq!(present_args_of(Some(0), DXGI_PRESENT_ALLOW_TEARING), (0, DXGI_PRESENT(0)));
    }

    #[test]
    fn a_word_out_of_range_is_unset() {
        assert_eq!(sync_of(Some("5")), None);
        assert_eq!(sync_of(Some("-1")), None);
        assert_eq!(sync_of(Some("on")), None);
    }
}
