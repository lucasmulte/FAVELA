//! FAVELA (20/12/2026): what the loading screen goes through while the
//! pipelines are made, as a game's own loading screen does: pictures that
//! give way to one another, each with a tip of its own. Here the pictures
//! that come with the program, the tips and the times; `screen::slides`
//! makes and shows them.
//!
//! The pictures are ours: drawn from shapes by `tools/telas-de-carga`, none
//! of any game's. The player's own come before them (`screen::slides`).

use std::time::Duration;

/// Our pictures, 2560 by 1440, by the name the log says.
pub(super) const OURS: [(&str, &[u8]); 3] = [
    ("entardecer", include_bytes!("telas/entardecer.png")),
    ("noite", include_bytes!("telas/noite.png")),
    ("litoral", include_bytes!("telas/litoral.png")),
];

/// How long a picture stays whole, and how long it takes to give way.
pub(super) const EACH: Duration = Duration::from_secs(14);
pub(super) const GIVES_WAY: Duration = Duration::from_millis(900);
/// The next one is made (on a thread of its own) from this long before.
pub(super) const AHEAD: Duration = Duration::from_secs(5);

/// The steps of giving way: each paints the whole picture again (and, on the
/// card, sends it whole), while every processor makes pipelines: no more
/// than the eye needs.
pub(super) const STEPS_SCREEN: u32 = 12;
pub(super) const STEPS_CARD: u32 = 6;

/// The tips (keys of the locales), in their order.
const TIPS: [&str; 7] = [
    "splash.tip.menu",
    "splash.tip.search",
    "splash.tip.preset",
    "splash.tip.perf",
    "splash.tip.mods",
    "splash.tip.mark",
    "splash.tip.cpu",
];

/// The tip of the `n`th picture shown; on a first opening (`cold`) the first
/// one says it is the only long one.
pub(super) fn tip(n: usize, cold: bool) -> &'static str {
    match (n, cold) {
        (0, true) => "splash.tip.once",
        (n, true) => TIPS[(n - 1) % TIPS.len()],
        (n, false) => TIPS[n % TIPS.len()],
    }
}

/// How far (0 to 256) the next picture is `since` the first one began to
/// give way, in `steps` steps; `calm` (reduced motion): at once.
pub(super) fn far(since: Duration, steps: u32, calm: bool) -> u32 {
    if calm || since >= GIVES_WAY {
        return 256;
    }
    let step = (since.as_secs_f32() / GIVES_WAY.as_secs_f32() * steps as f32).floor();
    let t = step / steps as f32;
    (t * t * (3.0 - 2.0 * t) * 256.0).round() as u32
}

/// `a` giving way to `b` (blue green red, a byte unused), `far` of 256.
pub(super) fn between(a: &[u32], b: &[u32], far: u32, out: &mut [u32]) {
    let keep = 256 - far;
    for ((&a, &b), o) in a.iter().zip(b).zip(out) {
        let rb = ((a & 0x00ff_00ff) * keep + (b & 0x00ff_00ff) * far) >> 8;
        let g = ((a & 0x0000_ff00) * keep + (b & 0x0000_ff00) * far) >> 8;
        *o = (rb & 0x00ff_00ff) | (g & 0x0000_ff00);
    }
}

/// `LARP_SPLASH_TELAS`: the pictures and the tips (the default), or `0`: the
/// one picture and no tip, as on 19/12.
pub(super) fn on(value: Option<&str>) -> bool {
    value.is_none_or(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "nao" | "no"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ours_are_pictures_of_a_whole_screen() {
        for (name, bytes) in OURS {
            let info = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().expect(name).info().size();
            assert_eq!(info, (2560, 1440), "{name}");
            assert!(bytes.len() < 1 << 20, "{name}: {} bytes in the program", bytes.len());
        }
    }

    #[test]
    fn one_gives_way_to_the_next_in_steps_and_whole_at_the_end() {
        let at = |ms: u64, steps: u32| far(Duration::from_millis(ms), steps, false);
        assert_eq!((at(0, 12), at(900, 12), at(5000, 12)), (0, 256, 256));
        let seen: std::collections::BTreeSet<u32> = (0..900).map(|ms| at(ms, STEPS_CARD)).collect();
        assert_eq!(seen.len(), STEPS_CARD as usize, "a paint for each step and no more: {seen:?}");
        assert_eq!(far(Duration::ZERO, 12, true), 256, "reduced motion: at once");
        let (a, b) = ([0x0010_80ff_u32, 0x00ff_ffff], [0x00f0_0001_u32, 0x00ff_ffff]);
        let mut out = [0u32; 2];
        between(&a, &b, 0, &mut out);
        assert_eq!(out, a);
        between(&a, &b, 256, &mut out);
        assert_eq!(out, b);
        between(&a, &b, 128, &mut out);
        assert_eq!(out, [0x0080_4080, 0x00ff_ffff]);
    }

    #[test]
    fn every_tip_comes_and_has_its_words_in_both_languages() {
        let [pt, en] = [include_str!("../../../../locales/pt-BR.json"), include_str!("../../../../locales/en.json")];
        assert_eq!(tip(0, true), "splash.tip.once");
        let cold: std::collections::BTreeSet<&str> = (0..8).map(|n| tip(n, true)).collect();
        let warm: std::collections::BTreeSet<&str> = (0..7).map(|n| tip(n, false)).collect();
        assert_eq!((cold.len(), warm.len()), (8, 7));
        assert!(!warm.contains("splash.tip.once"), "only a first opening is the long one");
        for key in cold.iter().chain(["splash.tip"].iter()) {
            assert!(pt.contains(&format!("\"{key}\":")) && en.contains(&format!("\"{key}\":")), "{key}");
        }
    }

    #[test]
    fn the_switch_reads_as_written() {
        assert!(on(None) && on(Some("1")));
        assert!(!on(Some("0")) && !on(Some(" Off ")));
    }
}
