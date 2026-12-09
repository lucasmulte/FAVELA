//! The rules by hash of the tiled shadow programs, read from their data files as
//! `emit::by_hash` reads them (`include!`).
//!
//! Here, not in `src/emit/by_hash.rs`: that file is among the translator's sources
//! (`larp_shader::sources`), and a test added to it would change the key of every kept
//! translation. The data files are not.

/// The names the entries of `WHOLE` give their rule by (`by_hash::Rule`, which is the
/// crate's own).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    WaveWide,
    LanePairs,
    ConsoleBranches,
    WaveWideMade,
    LocalWaves,
}

const WHOLE: &[(u64, Rule)] = include!("../src/emit/by_hash/whole.rs");
const STRIPPED_GONE: &[u64] = include!("../src/emit/by_hash/stripped_gone.rs");

/// The tiled shadow variants with no code that moves values between lanes: on a host of
/// 32-lane waves, in lane pairs before any other form (`by_hash::rule_of` is `WHOLE`'s
/// first entry for the hash). Each also stays in `STRIPPED_GONE`: `emit_forms` goes on to
/// the stripped forms when lane pairs refuse a program, and those keep their marks only
/// for the programs that list names.
///
/// Only these: the form of the other tiled shadow programs is not this test's to decide.
#[test]
fn tiled_shadows_without_cross_lane_code_are_lane_pairs() {
    let programs: [(u64, &str); 11] = [
        (0x804b342cb4b9d1e9, "CS_ShadowRenderTiledMiscCB"),
        (0x65de113e23fa4fdd, "CS_ShadowRenderTiledMisc"),
        (0x466ec41d3f9d24c0, "CS_ShadowRenderTiledMiscPPPC"),
        (0x56f3bf2d9388e5a7, "CS_ShadowRenderTiledMiscCBPPPC"),
        (0x31d703207b51549a, "CS_ShadowRenderTiledMiscAlpha"),
        (0x240cb516c1af0bc3, "CS_ShadowRenderTiledMiscHair"),
        (0x1d44a723bdebbf27, "CS_ShadowRenderTiledMiscHairAlpha"),
        (0xb4b0427232707598, "CS_ShadowRenderTiledMiscHairPPPC"),
        (0xabd7a22106898c66, "CS_ShadowRenderTiledMiscHairAlphaPPPC"),
        (0xab5455fc6abb804f, "CS_ShadowRenderTiledCascadesAlpha"),
        (0xd7db57731ada919b, "CS_ShadowRenderTiledCascadesAlphaPPPC"),
    ];
    for (hash, name) in programs {
        let rule = WHOLE.iter().find(|e| e.0 == hash).map(|e| e.1);
        assert_eq!(rule, Some(Rule::LanePairs), "{name} ({hash:016x})");
        assert!(
            STRIPPED_GONE.contains(&hash),
            "{name} ({hash:016x}): its stripped form would lose its marks"
        );
    }
}

/// Ported from larpcity/larp 2fb7dd3 (#432, GPL-3.0-or-later; `by_hash::tiled_shadow_tests`
/// there), adapted for FAVELA on 2026-12-09. The six tiled shadow programs with code that moves
/// values between lanes have no rule (lane pairs drew dark tile-sized blocks for them on
/// 32-lane hosts), and a stripped form of any of the nine the fork's test names keeps its
/// marks.
#[test]
fn tiled_shadows_with_cross_lane_code_have_no_rule_and_keep_their_marks() {
    let without_rule: [(u64, &str); 6] = [
        (0xf133e35efed2a48a, "CS_ShadowRenderTiledCascadesAlphaCBPPPC"),
        (0x20b78ee12ecdb57d, "CS_ShadowRenderTiledCascadesCBPPPC"),
        (0xce79e9eba7ae0348, "CS_ShadowRenderTiledCascadesPPPC"),
        (0xfa0bd10a35bfef3c, "CS_ShadowRenderTiledMiscAlphaPPPC"),
        (0x922e1d0ee1e19a85, "CS_ShadowRenderTiledCascadesAlphaCB"),
        (0xbe6ce5d849d51127, "CS_ShadowRenderTiledCascadesCB"),
    ];
    for (hash, name) in without_rule {
        assert!(WHOLE.iter().all(|e| e.0 != hash), "{name} ({hash:016x}) has a rule");
    }
    let marked = [0xd7db57731ada919b, 0xb4b0427232707598, 0xabd7a22106898c66];
    for hash in without_rule.iter().map(|e| e.0).chain(marked) {
        assert!(STRIPPED_GONE.contains(&hash), "{hash:#018x}");
    }
}
