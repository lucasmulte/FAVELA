use std::collections::HashMap;

use larp_shader::{ResourceType, RootType, UsedResource};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::*;
use crate::barriers::{ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, LAYOUT_UNORDERED_ACCESS, around, record_textures, state_layout};
use crate::object::This;

mod film;

fn of(vars: &[(&str, &str)]) -> (Set, Vec<&'static str>) {
    let vars: HashMap<_, _> = vars.iter().copied().collect();
    let mut wrong = Vec::new();
    let set = Set::of(|n| vars.get(n).map(|v| v.to_string()), &mut wrong);
    (set, wrong)
}

#[test]
fn the_defaults_are_the_tuned_values() {
    let (set, wrong) = of(&[]);
    assert!(wrong.is_empty());
    assert_eq!(set, Set::default());
    assert_eq!((set.shade, set.fill, set.miss), ([1.0, 1.5], Some([0.25, 0.4]), Some([2.0, 0.0])));
    assert_eq!((set.rays, set.every, set.most, set.sides), (Some([1.0, 1.5]), 1, 4.0, [1.0, 0.0]));
    // The same, as the old engine's launcher wrote them.
    let written = [
        ("LARP_AMBIENT_SHADE", "1,1.5"),
        ("LARP_AMBIENT_FILL", "0.25,0.4"),
        ("LARP_AMBIENT_MISS", "2"),
        ("LARP_AMBIENT_RT", "found,1.5"),
        ("LARP_AMBIENT_EVERY", "1"),
    ];
    assert_eq!(of(&written), (Set::default(), Vec::new()));
}

#[test]
fn the_variables_are_taken_or_said_wrong() {
    let one = |name, text| {
        let (set, wrong) = of(&[(name, text)]);
        assert!(wrong.is_empty(), "{name}={text}");
        set
    };
    assert_eq!(one("LARP_AMBIENT_SHADE", "0.5").shade, [0.5, 1.5]);
    assert_eq!(one("LARP_AMBIENT_SHADE", "0").shade, [0.0, 1.5]);
    assert_eq!(one("LARP_AMBIENT_FILL", "off").fill, None);
    assert_eq!(one("LARP_AMBIENT_FILL", "0.3").fill, Some([0.3, 0.5]));
    assert_eq!(one("LARP_AMBIENT_MISS", "0").miss, None);
    assert_eq!(one("LARP_AMBIENT_MISS", "0.5,3").miss, Some([1.0, 3.0]));
    assert_eq!(one("LARP_AMBIENT_RT", "off").rays, None);
    assert_eq!(one("LARP_AMBIENT_RT", "0.5,2").rays, Some([0.5, 2.0]));
    // The floor found by the stand-in is not lowered to the most.
    assert_eq!(one("LARP_AMBIENT_RT", "found,0.5").rays, Some([1.0, 1.0]));
    assert_eq!(one("LARP_AMBIENT_EVERY", "40").every, 8);
    assert_eq!(one("LARP_AMBIENT_NEAR", "0.15").near, 0.15);
    assert_eq!(one("LARP_AMBIENT_SIDES", "0").sides, [0.0, 0.0]);
    assert_eq!(one("LARP_AMBIENT_SIDES", "1,3").sides, [1.0, 1.0]);
    for (name, text) in [
        ("LARP_AMBIENT_SHADE", "much"),
        ("LARP_AMBIENT_NEAR", "0"),
        ("LARP_AMBIENT_FILL", "-1"),
        ("LARP_AMBIENT_FILL", "0.2,x"),
        ("LARP_AMBIENT_MISS", "NaN"),
        ("LARP_AMBIENT_RT", "2"),
        ("LARP_AMBIENT_RT", "found,0"),
        ("LARP_AMBIENT_EVERY", "-2"),
        ("LARP_AMBIENT_MOST", "inf"),
    ] {
        assert_eq!(of(&[(name, text)]), (Set::default(), vec![name]), "{name}={text}");
    }
}

#[test]
fn on_by_itself_only_without_the_rays() {
    let asked = |s: f32| s.to_bits();
    assert_eq!(in_effect(AUTO, false, true, None), Some((Form::StandIn, STRENGTH)));
    assert_eq!(in_effect(AUTO, true, true, None), Some((Form::Rays, STRENGTH)));
    assert_eq!(in_effect(asked(0.0), false, true, None), None);
    assert_eq!(in_effect(asked(1.0), false, false, None), Some((Form::StandIn, 1.0)));
    assert_eq!(in_effect(asked(1.0), true, true, None), Some((Form::Rays, 1.0)));
    assert_eq!(in_effect(asked(1.0), true, false, None), None);
    // The missed rays' sky is the title's only while the reflections meet things.
    assert!(holds_miss(Form::StandIn, false) && holds_miss(Form::Rays, true) && !holds_miss(Form::Rays, false));
}

/// FAVELA (18/12): `LARP_SEMRT_FIX` is on by default (test build 0.6.23),
/// `0`/`off` turns it off, and its values are taken only with it on.
#[test]
fn the_fix_without_rays_is_on_unless_turned_off() {
    assert_eq!(of(&[]).0.semrt, Some(SemRt::default()));
    let off = Set { semrt: None, ..Set::default() };
    assert_eq!(of(&[("LARP_SEMRT_FIX", "0")]), (off, Vec::new()));
    assert_eq!(of(&[("LARP_SEMRT_FIX", "off")]), (off, Vec::new()));
    // Its values alone tune it, as it is on by default.
    assert_eq!(of(&[("LARP_SEMRT_FLOOR", "0.5"), ("LARP_SEMRT_MOST", "3")]).0.semrt, Some(SemRt { floor: 0.5, most: 3.0, ..SemRt::default() }));
    let on = of(&[("LARP_SEMRT_FIX", "1")]);
    assert_eq!(on, (Set { semrt: Some(SemRt::default()), ..Set::default() }, Vec::new()));
    assert_eq!(of(&[("LARP_SEMRT_FIX", "on")]).0.semrt, Some(SemRt { least: 2.0, floor: 0.02, most: 4.0, open: Open::default() }));
    let tuned = of(&[
        ("LARP_SEMRT_FIX", "1"),
        ("LARP_SEMRT_LEAST", "9"),
        ("LARP_SEMRT_FLOOR", "0.1"),
        ("LARP_SEMRT_MOST", "0.5"),
    ]);
    assert_eq!(tuned.0.semrt, Some(SemRt { least: STRENGTH_MOST as f32, floor: 0.1, most: 1.0, open: Open::default() }));
    assert!(tuned.1.is_empty());
    for (name, text) in [("LARP_SEMRT_FIX", "maybe"), ("LARP_SEMRT_FLOOR", "-1"), ("LARP_SEMRT_MOST", "1,2")] {
        let (set, wrong) = of(&[("LARP_SEMRT_FIX", "1"), (name, text)]);
        assert_eq!(wrong, vec![name], "{name}={text}");
        // A word that is not taken leaves the fix on at its defaults.
        assert_eq!(set.semrt, Some(SemRt::default()), "{name}={text}");
    }
}

/// Without rays the fix holds the stand-in up, "off" too; with them it
/// changes nothing.
#[test]
fn the_fix_holds_the_stand_in_up_without_rays_only() {
    let asked = |s: f32| s.to_bits();
    let least = Some(SemRt::default().least);
    assert_eq!(in_effect(asked(0.0), false, true, least), Some((Form::StandIn, 2.0)));
    assert_eq!(in_effect(asked(0.6), false, true, least), Some((Form::StandIn, 2.0)));
    assert_eq!(in_effect(asked(3.0), false, true, least), Some((Form::StandIn, 3.0)));
    assert_eq!(in_effect(AUTO, false, true, least), Some((Form::StandIn, 2.0)));
    // With the rays: as without the fix, "off" off.
    for (a, band) in [(asked(0.0), true), (asked(1.0), true), (asked(1.0), false), (AUTO, true)] {
        assert_eq!(in_effect(a, true, band, least), in_effect(a, true, band, None));
    }
    assert_eq!(in_effect(asked(0.0), true, true, least), None);
    // A least of 0 is the old behaviour.
    assert_eq!(in_effect(asked(0.0), false, true, Some(0.0)), None);
    // The title's light counts for less without rays only.
    let fixed = Set { semrt: Some(SemRt { most: 2.0, ..SemRt::default() }), ..Set::default() };
    assert_eq!((most(&fixed, Form::StandIn), most(&fixed, Form::Rays)), (2.0, 4.0));
    assert_eq!(most(&Set::default(), Form::StandIn), 4.0);
    assert_eq!(most(&Set { semrt: Some(SemRt::default()), ..Set::default() }, Form::StandIn), 4.0);
    assert_eq!(most(&Set { most: 1.5, ..fixed }, Form::StandIn), 1.5);
}

/// FAVELA (20/12): what is told apart under the open sky is off unless asked,
/// and with it off the program that raises the light is given nothing of it.
#[test]
fn the_open_sky_is_told_apart_only_when_asked() {
    let open = |vars: &[(&str, &str)]| {
        let (set, wrong) = of(vars);
        assert!(wrong.is_empty(), "{vars:?}: {wrong:?}");
        set.semrt.unwrap().open
    };
    let none = open(&[]);
    assert!(!none.any() && open_defines(&none).is_empty());
    assert_eq!(open(&[("LARP_SEMRT_ROOF", "0"), ("LARP_SEMRT_OPEN", "off"), ("LARP_SEMRT_SKY_MISS", "0")]), none);
    let tint = open(&[("LARP_SEMRT_SKY_TINT", "3")]);
    assert!(tint.tint == 1.0 && tint.parts() && !tint.covers() && !open_defines(&tint).contains("COVER_REACH"));
    let roof = open(&[("LARP_SEMRT_ROOF", "0.9,8")]);
    assert!(roof.roof == [0.9, 8.0] && roof.covers() && open_defines(&roof).contains("#define COVER_REACH 8.0"));
    let level = open(&[("LARP_SEMRT_OPEN", "1.3")]);
    assert!(level.level == Some(1.3) && level.covers() && open_defines(&level).contains("#define OPEN_LEVEL 1.3"));
    // The reflections' bound alone leaves the light's program as it was.
    let miss = open(&[("LARP_SEMRT_SKY_MISS", "8")]);
    assert!(miss.miss == Some(8.0) && miss.any() && open_defines(&miss).is_empty());
    assert_eq!(open(&[("LARP_SEMRT_OUTDOORS", "0.01,0.05")]).outdoors, [0.01, 0.05]);
    for (name, text) in [("LARP_SEMRT_OUTDOORS", "0.1,0.1"), ("LARP_SEMRT_OUTDOORS", "0.1"), ("LARP_SEMRT_SKY_TINT", "x")] {
        assert_eq!(of(&[(name, text)]), (Set::default(), vec![name]), "{name}={text}");
    }
    // Nothing of it without the fix.
    assert_eq!(of(&[("LARP_SEMRT_FIX", "0"), ("LARP_SEMRT_ROOF", "1")]).0.semrt, None);
}

/// `LARP_SEMRT_V2` is its parts set one by one, each with the last word; off
/// it is nothing, and the wide form's programs ask for what they are.
#[test]
fn the_recommended_set_is_its_parts() {
    let parts = [
        ("LARP_AMBIENT_DEPTH", "688"),
        ("LARP_AMBIENT_NEAR", "0.15"),
        ("LARP_AMBIENT_HALF", "title"),
        ("LARP_SEMRT_SKY_TINT", "1"),
        ("LARP_SEMRT_ROOF", "1"),
        ("LARP_SEMRT_SKY_MISS", "8"),
        ("LARP_SEMRT_BOUNCE", "1"),
        ("LARP_SEMRT_SKY_TRACE", "1"),
        ("LARP_SEMRT_STEADY", "8"),
    ];
    let (one, wrong) = of(&[("LARP_SEMRT_V2", "1")]);
    assert!(wrong.is_empty() && one.v2);
    assert_eq!((Set { v2: true, ..of(&parts).0 }, Vec::<&str>::new()), (one, wrong));
    assert_eq!(of(&[("LARP_SEMRT_V2", "0")]), (Set::default(), Vec::new()));
    let open = |vars: &[(&str, &str)]| of(vars).0.semrt.unwrap().open;
    assert_eq!(open(&[("LARP_SEMRT_V2", "1"), ("LARP_SEMRT_FIX", "1")]), Open::v2());
    let v2 = ("LARP_SEMRT_V2", "1");
    assert!(!open(&[v2, ("LARP_SEMRT_SKY_TRACE", "0")]).trace && open(&[v2, ("LARP_SEMRT_BOUNCE", "0")]).bounce.is_none());
    assert_eq!((open(&[v2, ("LARP_SEMRT_ROOF", "0.5")]).roof[0], open(&[v2, ("LARP_SEMRT_STEADY", "0")]).steady), (0.5, 0.0));
    assert!(!Open::default().wide() && Open::v2().wide());
    assert!(open_defines(&Open::v2()).contains("#define BOUNCE 1.0") && !open_defines(&Open::v2()).contains("COVER_REACH"));
    for (name, text) in [("LARP_SEMRT_V2", "2"), ("LARP_AMBIENT_HALF", "0"), ("LARP_SEMRT_SKY_TRACE", "yes"), ("LARP_SEMRT_BOUNCE", "x")] {
        assert_eq!(of(&[(name, text)]), (Set::default(), vec![name]), "{name}={text}");
    }
    // The rays' and the distances' textures: kinds of one number a texel.
    assert_eq!(ray_formats(42, 41), Some((DXGI_FORMAT(42), false, DXGI_FORMAT(41))));
    assert!(ray_formats(39, 54).is_some() && ray_formats(41, 39).is_some_and(|f| f.1) && ray_formats(28, 41).is_none());
}

/// FAVELA (20/12): the depth's place is the old one unless asked, the two
/// diagnoses are off, and neither gives the light's program anything.
#[test]
fn the_depths_place_and_the_diagnoses_are_asked_for() {
    let none = Set::default();
    assert!(none.depth == (0, 464) && !none.watched());
    assert_eq!(of(&[("LARP_AMBIENT_DEPTH", "688")]), (Set { depth: (0, 688), ..none }, Vec::new()));
    assert_eq!(of(&[("LARP_AMBIENT_DEPTH", "464")]), (none, Vec::new()));
    // Without the rays alone: their light's band stays as it was.
    let asked = of(&[("LARP_AMBIENT_DEPTH", "688")]).0;
    assert_eq!([Form::StandIn, Form::Rays].map(|f| asked.depth_place(f)), [DEPTH, STENCIL]);
    assert_eq!([Form::StandIn, Form::Rays].map(|f| none.depth_place(f)), [STENCIL; 2]);
    assert_eq!(of(&[("LARP_AMBIENT_TELL", "1")]), (Set { tell: true, ..none }, Vec::new()));
    assert_eq!(of(&[("LARP_AMBIENT_TELL", "0"), ("LARP_AMBIENT_PAINT", "off")]), (none, Vec::new()));
    assert_eq!(of(&[("LARP_AMBIENT_PAINT", "cover")]).0.paint, Some(Paint::Cover));
    assert_eq!(of(&[("LARP_AMBIENT_PAINT", "normal")]).0.paint, Some(Paint::Normal));
    for (name, text) in [("LARP_AMBIENT_DEPTH", "465"), ("LARP_AMBIENT_TELL", "yes"), ("LARP_AMBIENT_PAINT", "roof")] {
        assert_eq!(of(&[(name, text)]), (none, vec![name]), "{name}={text}");
    }
    assert!(!tells(0) && tells(8) && !tells(9) && tells(256) && !tells(257) && tells(512));
}

/// The views the title makes of its depth-stencil textures, as a log of the
/// game has them (19/12, RTOFF): the depth's is told from the stencil's.
#[test]
fn the_depths_view_is_told_from_the_stencils() {
    use crate::descriptor::View;
    let of = |words: [u32; 10], texture| DepthView::of(&View::Shader(1, Some(words)), DXGI_FORMAT(texture));
    let depth = of([21, 4, 5768, 0, 0, 1, 0, 0, 0, 0], 19);
    let stencil = of([22, 4, 5768, 0, 0, 1, 1, 0, 0, 0], 19);
    assert!(depth.is_depth() && (depth.format, depth.plane) == (21, Some(0)));
    assert!(!stencil.is_depth() && (stencil.format, stencil.plane) == (22, Some(1)));
    // The console's own numbers of the 24-bit ones (46 and 47).
    assert!(of([119, 4, 5768, 0, 0, 1, 0, 0, 0, 0], 44).is_depth());
    assert!(!of([120, 4, 5768, 0, 0, 1, 1, 0, 0, 0], 44).is_depth());
    // An array's plane is further on; another level, plane or channel is none.
    assert!(of([21, 5, 5768, 0, 0, 1, 0, 1, 0, 0], 19).is_depth() && !of([21, 5, 5768, 0, 0, 1, 0, 1, 1, 0], 19).is_depth());
    assert!(!of([21, 4, 5768, 0, 1, 1, 0, 0, 0, 0], 19).is_depth() && !of([21, 4, 5768, 0, 0, 1, 1, 0, 0, 0], 19).is_depth());
    assert!(!of([21, 4, 5769, 0, 0, 1, 0, 0, 0, 0], 19).is_depth());
    let mut placed = [0; 16];
    placed[..7].copy_from_slice(&[21, 4, 5768, 0, 0, 1, 0]);
    assert!(DepthView::of(&View::Placed(false, [0; 14], placed), DXGI_FORMAT(19)).is_depth());
    assert!(!DepthView::of(&View::Shader(1, None), DXGI_FORMAT(19)).is_depth());
}

/// A telling counts once its three parts are of one run.
#[test]
fn a_telling_is_whole_or_none() {
    let t = [[1.0, 1000.0, 0.0, 9.0], [1.0, 0.0, 0.0, 9.0], [0.0, 0.0, 0.0, 9.0]];
    assert!(Said::of(t).is_some_and(|s| s.run == 8 && s.blind()));
    assert_eq!(Said::of([[0.0; 4]; 3]), None);
    assert_eq!(Said::of([t[0], t[1], [0.0, 0.0, 0.0, 8.0]]), None);
}

#[test]
fn the_programs_by_their_names() {
    let named = |name: &str| role(format!("DXBC....{name}\0....").as_bytes());
    assert_eq!(named("indirect_diffuse_lightingCS_ScreenProbes_TemporalResolve_a911b49c_Wrapped"), Some(Role::Resolve));
    assert_eq!(named("tiled_lightingCS_CacheScreenSpaceRadiance_eed2fc35_Wrapped"), Some(Role::Radiance));
    assert_eq!(named("sr_tracingCS_RayMiss_de6b91a6_Wrapped"), Some(Role::Miss));
    assert_eq!(named("sr_tracingCS_RayMiss_Volumetrics_3c5d8c00_Wrapped"), None);
    assert_eq!(named("indirect_diffuse_lightingCS_ScreenProbe_RayMiss_80a88544_Wrapped"), None);
    assert_eq!(named("indirect_diffuse_lightingCS_ScreenProbes_TraceRays_RayBinning"), None);
    assert_eq!(role(b""), None);
    assert_eq!(role(b"CS_"), None);
    assert_eq!(role(b"CS_RCS_CacheScreenSpaceRadiance"), Some(Role::Radiance));
}

/// Every program of ours compiles, with nothing of the host's.
#[test]
fn the_passes_compile() {
    for (part, entry) in plain_programs().into_iter().chain(wide_programs()) {
        assert!(crate::host::compile(&format!("#define {part}\n{SOURCE}"), entry, s!("cs_5_1")).is_ok(), "{part}");
    }
}

/// With the wide form's variables off the programs are, byte for byte, those
/// of the source before it (`LARP_AMBIENT_BEFORE`: that `ambient.rs`).
#[test]
#[ignore = "reads the source before from LARP_AMBIENT_BEFORE"]
fn the_programs_are_the_same_with_it_off() {
    let before = std::fs::read_to_string(std::env::var("LARP_AMBIENT_BEFORE").expect("LARP_AMBIENT_BEFORE")).unwrap();
    let before = before.split("const SOURCE: &str = r#\"").nth(1).unwrap().split("\"#;").next().unwrap();
    let mut same = 0;
    for (part, entry) in plain_programs() {
        let [a, b] = [before, SOURCE]
            .map(|source| crate::host::compile(&format!("#define {part}\n{source}"), entry, s!("cs_5_1")).unwrap());
        assert!(a == b, "{part}");
        same += 1;
    }
    println!("{same} programs the same");
    assert!(open_defines(&Open::default()).is_empty());
}

/// The wide form's, as `LARP_SEMRT_V2` and its parts ask for them.
fn wide_programs() -> Vec<(String, windows::core::PCSTR)> {
    let open = Open::v2();
    let mut all = vec![("SMALL_KEEP".to_owned(), s!("small")), ("CAMERA".to_owned(), s!("camera"))];
    let trace = trace_defines(2.0, 0.0, &open);
    all.push((format!("{trace}\n#define RAYS_AS_FLOATS"), s!("trace_miss")));
    all.push((trace, s!("trace_miss")));
    all.extend(wide_found(&open).into_iter().map(|(part, entry, ..)| (part, entry)));
    let fill = "\n#define FILL_SHARE 0.25\n#define FILL_OPEN 0.4\n#define FLOOR_ABS 0.02\n#define FLOOR_OPEN 0.4";
    for open in [open, Open { tint: 0.0, level: Some(1.3), ..open }] {
        for more in ["", fill, "\n#define PAINT 1"] {
            all.push((format!("RAISE{more}{}", open_defines(&open)), s!("raise")));
        }
    }
    let mut all: Vec<_> = all.into_iter().map(|(part, entry)| (format!("WIDE\n#define {part}"), entry)).collect();
    all.push(("OUTSIDE\n#define OUT_FROM 0.02\n#define OUT_FULL 0.1\n#define OUT_FALL 0.005".to_owned(), s!("outside")));
    all.push(("TELL\n#define TELL_CAMERA".to_owned(), s!("tell")));
    all
}

/// The programs there were before the wide form.
fn plain_programs() -> Vec<(String, windows::core::PCSTR)> {
    let rays = "\n#define RAYS_LEAST 1.0\n#define RAYS_MOST 1.5";
    let fill = "\n#define FILL_SHARE 0.25\n#define FILL_OPEN 0.4";
    vec![
        ("KEEP".to_owned(), s!("keep")),
        ("KEEP".to_owned(), s!("mean")),
        ("PLACE".to_owned(), s!("place")),
        ("GATHER".to_owned(), s!("gather")),
        ("RAISE".to_owned(), s!("raise")),
        (format!("RAISE{fill}"), s!("raise")),
        (format!("RAISE{fill}{rays}"), s!("raise")),
        (format!("RAISE{fill}\n#define FLOOR_ABS 0.02\n#define FLOOR_OPEN 0.4"), s!("raise")),
        ("RAISE\n#define FLOOR_ABS 0.02\n#define FLOOR_OPEN 0.4".to_owned(), s!("raise")),
        (format!("RAISE{fill}{}", open_defines(&Open { tint: 1.0, ..Open::default() })), s!("raise")),
        (format!("RAISE{fill}{}", open_defines(&Open { roof: [1.0, 6.0], ..Open::default() })), s!("raise")),
        (format!("RAISE{fill}{}", open_defines(&Open { tint: 1.0, level: Some(1.3), ..Open::default() })), s!("raise")),
        ("OUTSIDE\n#define OUT_FROM 0.02\n#define OUT_FULL 0.1".to_owned(), s!("outside")),
        ("COVER_REACH 6.0".to_owned(), s!("cover")),
        ("COVER_REACH 6.0".to_owned(), s!("below")),
        ("TELL".to_owned(), s!("tell")),
        ("TELL".to_owned(), s!("say")),
        ("RAISE\n#define COVER_REACH 6.0\n#define PAINT 1".to_owned(), s!("raise")),
        (format!("RAISE{fill}{}\n#define PAINT 2", open_defines(&Open { tint: 1.0, roof: [1.0, 6.0], ..Open::default() })), s!("raise")),
        ("SKY_KEEP".to_owned(), s!("sky")),
        ("MISS_CAP 2.0\n#define MISS_FLOOR 0.0\n#define MISS_SKY 8.0".to_owned(), s!("bound_miss")),
        ("SIDE".to_owned(), s!("bound_side")),
        ("SIDE\n#define SIDE_FLOAT".to_owned(), s!("bound_side")),
        ("SIDE\n#define SIDE_SCRUB".to_owned(), s!("bound_side")),
        ("SIDE\n#define SIDE_SCRUB\n#define SIDE_FLOAT".to_owned(), s!("bound_side")),
        ("MISS_CAP 2.0\n#define MISS_FLOOR 0.0".to_owned(), s!("bound_miss")),
    ]
}

/// The channels (1 red, 2 green) a program's image reads take of the texture
/// at a place of a table: of each load of its eight words, the first image
/// instruction after it that names the registers they went to.
fn channels(program: &larp_shader::NativeProgram, (slot, at): (u8, u32)) -> u32 {
    let table = program.used.iter().find(|u| u.kind == ResourceType::Srv && (u.slot, u.table_offset_dwords) == (slot, at)).unwrap();
    let code = larp_shader::gfx10::decode(&program.code).unwrap();
    let mut out = 0;
    for (i, load) in code.iter().enumerate() {
        // S_LOAD_DWORDX8 from the table's register, by a constant offset.
        let w = &load.words;
        if w[0] >> 18 != 0xf40c_0000 >> 18 || w[1] != 0xfa00_0000 | (at * 4) || (w[0] & 0x3f) * 2 != u32::from(table.user_data) {
            continue;
        }
        let to = w[0] >> 6 & 0x7f;
        let read = code[i + 1..].iter().find(|r| r.words[0] >> 26 == 0x3c && (r.words[1] >> 16 & 0x1f) * 4 == to);
        out |= read.map_or(0, |r| r.words[0] >> 8 & 0xf);
    }
    out
}

/// The title's programs, from the folder `LARP_AMBIENT_PROGRAMS` names (their
/// containers, as `*.cdxil`), use a view at every place looked at here, and
/// the resolves read the depth's in red and the stencil's in green alone.
#[test]
#[ignore = "reads the title's programs from LARP_AMBIENT_PROGRAMS"]
fn the_titles_programs_use_the_places() {
    use larp_shader::{Container, FourCC, HwStage};
    let folder = std::env::var("LARP_AMBIENT_PROGRAMS").expect("LARP_AMBIENT_PROGRAMS");
    let mut found = [0; 3];
    for file in std::fs::read_dir(folder).unwrap().flatten() {
        let bytes = std::fs::read(file.path()).unwrap();
        let Some(role) = role(&bytes) else { continue };
        let name = file.file_name();
        let c = Container::parse(&bytes).unwrap();
        let programs = larp_shader::native_programs(c.part(FourCC::DXIL).unwrap().data).unwrap();
        let program = programs.iter().find(|p| p.stage == HwStage::Cs).unwrap();
        let used = &program.used;
        let has = |kind, (slot, at): (u8, u32)| {
            used.iter().any(|u| u.kind == kind && u.root == RootType::Table && (u.slot, u.table_offset_dwords) == (slot, at))
        };
        let places: Vec<(bool, u32)> = match role {
            Role::Resolve => {
                assert_eq!((channels(program, DEPTH), channels(program, STENCIL)), (1, 2), "{name:?}");
                let mut p = vec![(has(ResourceType::Uav, LIGHT), LIGHT.1), (has(ResourceType::Srv, DEPTH), DEPTH.1)];
                p.push((has(ResourceType::Srv, STENCIL), STENCIL.1));
                p.push((has(ResourceType::Uav, LIGHT_PACKED), LIGHT_PACKED.1));
                p.extend(SIDES.map(|s| (has(ResourceType::Uav, (LIGHT.0, s)), s)));
                p
            }
            Role::Radiance => vec![(has(ResourceType::Uav, RADIANCE), RADIANCE.1)],
            Role::Miss => vec![(has(ResourceType::Uav, MISS), MISS.1)],
        };
        println!("{role:?} {name:?}: {places:?}");
        found[role as usize] += 1;
        // (The first, and the depth: without them nothing runs.)
        assert!(places.iter().take(2).all(|p| p.0), "{name:?}");
    }
    assert!(found.iter().all(|&n| n > 0), "{found:?}");
}

// ----- On the card -----

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
fn luma(c: [f32; 3]) -> f32 {
    c.iter().zip(LUMA).map(|(c, l)| c * l).sum()
}
/// R9G9B9E5, as the format's specification has it.
fn packed(c: [f32; 3]) -> u32 {
    let top = c.into_iter().fold(0.0f32, f32::max).max(1e-9);
    let mut e = (top.log2().floor() as i32 + 16).clamp(0, 31);
    if (top * 2f32.powi(24 - e)).round() >= 512.0 {
        e += 1;
    }
    let m = c.map(|v| (v * 2f32.powi(24 - e)).round() as u32);
    m[0] | m[1] << 9 | m[2] << 18 | (e as u32) << 27
}
fn unpacked(v: u32) -> [f32; 3] {
    [v & 511, v >> 9 & 511, v >> 18 & 511].map(|m| m as f32 * 2f32.powi((v >> 27) as i32 - 24))
}
fn half(v: f32) -> u16 {
    if v.is_nan() {
        return 0x7e00;
    }
    if v < 6.2e-5 {
        return (v * 2f32.powi(24)).round() as u16;
    }
    (((v.to_bits() >> 23) - 112) << 10 | (v.to_bits() >> 13 & 0x3ff)) as u16
}
fn unhalf(v: u16) -> f32 {
    let (e, m) = (i32::from(v >> 10 & 31), f32::from(v & 0x3ff));
    if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) }
}
/// R11G11B10: halves without sign, cut to 6, 6 and 5 bits of mantissa.
fn r11(c: [f32; 3]) -> u32 {
    let [r, g, b] = c.map(|v| u32::from(half(v)));
    r >> 4 | (g >> 4) << 11 | (b >> 5) << 22
}
fn unr11(v: u32) -> [f32; 3] {
    [(v & 0x7ff) << 4, (v >> 11 & 0x7ff) << 4, (v >> 22) << 5].map(|h| unhalf(h as u16))
}
fn near(a: f32, b: f32, share: f32) -> bool {
    (a - b).abs() <= share * b.abs().max(1e-3)
}

/// A texture of the title's, made as the title makes one.
fn texture(size: [u32; 2], format: DXGI_FORMAT, state: D3D12_RESOURCE_STATES) -> This {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut out: This = std::ptr::null_mut();
    let hr = crate::resource::create_committed(
        std::ptr::null_mut(),
        (&raw const heap).cast(),
        0,
        (&raw const desc).cast(),
        state.0 as u32,
        std::ptr::null(),
        &crate::resource::PAGEABLE_IIDS[0],
        &mut out,
    );
    assert!(hr == 0 && !out.is_null(), "{hr:#x}");
    out
}

fn host_of(this: This) -> &'static ID3D12Resource {
    crate::resource::host_resource(this).expect("a host copy")
}

/// Records the fill of `this`, in `layout`, with `texel(x, y)`'s bytes.
fn fill<const N: usize>(list: &HostList, this: This, layout: u32, texel: impl Fn(u32, u32) -> [u8; N]) {
    let device = &host().unwrap().device;
    let to = host_of(this);
    let mut place = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut total = 0;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
    unsafe {
        device.GetCopyableFootprints(&to.GetDesc(), 0, 1, 0, Some(&mut place), None, None, Some(&mut total));
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: total,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_GENERIC_READ, None, &mut buffer)
            .unwrap();
        let buffer = buffer.unwrap();
        let mut data = std::ptr::null_mut();
        buffer.Map(0, None, Some(&mut data)).unwrap();
        let f = place.Footprint;
        for y in 0..f.Height {
            let row = data.cast::<u8>().add((y * f.RowPitch) as usize);
            for x in 0..f.Width {
                row.add(x as usize * N).cast::<[u8; N]>().write_unaligned(texel(x, y));
            }
        }
        buffer.Unmap(0, None);
        let [there, back] = around(to, [0; 6], layout, ACCESS_COPY_DEST);
        record_textures(&list.list, &[there]);
        let dst = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(to),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let src = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&buffer),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: place },
        };
        list.list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
        record_textures(&list.list, &[back]);
        list.keep(&buffer);
    }
}

type Read = (ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT);

fn read(list: &HostList, this: This) -> Read {
    let from = host_of(this);
    let [there, back] = around(from, [0; 6], LAYOUT_UNORDERED_ACCESS, ACCESS_COPY_SOURCE);
    record_textures(&list.list, &[there]);
    let read = crate::capture::read_back(&host().unwrap().device, &list.list, from).unwrap();
    record_textures(&list.list, &[back]);
    read
}

fn texel<const N: usize>((buffer, place): &Read, x: u32, y: u32) -> [u8; N] {
    let mut data = std::ptr::null_mut();
    unsafe {
        buffer.Map(0, None, Some(&mut data)).unwrap();
        data.cast::<u8>().add((y * place.Footprint.RowPitch) as usize + x as usize * N).cast::<[u8; N]>().read_unaligned()
    }
}

fn floats(v: [f32; 4]) -> [u8; 8] {
    let h = v.map(half);
    let mut out = [0; 8];
    for (to, h) in out.chunks_mut(2).zip(h) {
        to.copy_from_slice(&h.to_le_bytes());
    }
    out
}
fn unfloats(v: [u8; 8]) -> [f32; 4] {
    std::array::from_fn(|i| unhalf(u16::from_le_bytes([v[2 * i], v[2 * i + 1]])))
}

/// The debug layer's errors since the last ask, if it is on
/// (`LARP_D3D12_DEBUG=1`, where Windows has it).
fn complaints() -> Option<Vec<String>> {
    let queue = host().unwrap().device.cast::<ID3D12InfoQueue>().ok()?;
    let mut out = Vec::new();
    unsafe {
        for i in 0..queue.GetNumStoredMessages() {
            let mut len = 0;
            let _ = queue.GetMessage(i, None, &mut len);
            let mut bytes = vec![0u64; len.div_ceil(8)];
            let message = bytes.as_mut_ptr().cast::<D3D12_MESSAGE>();
            if queue.GetMessage(i, Some(message), &mut len).is_ok()
                && matches!((*message).Severity, D3D12_MESSAGE_SEVERITY_CORRUPTION | D3D12_MESSAGE_SEVERITY_ERROR)
            {
                let text = std::slice::from_raw_parts((*message).pDescription, (*message).DescriptionByteLength);
                out.push(String::from_utf8_lossy(text).into_owned());
            }
        }
        queue.ClearStoredMessages();
    }
    Some(out)
}

/// The passes on this machine's card, on made-up textures of the title's
/// found through its tables as after its dispatches: what is dark is raised to
/// the estimate, what is far over it is bounded, what is between is kept, the
/// other lights follow the first, a crease is darker than open ground and not
/// black, the missed rays are held; then the form with the rays; then on the
/// compute queue. Prints the card's time.
#[test]
#[ignore = "requires a D3D12 card; no title"]
fn the_light_is_raised_and_bounded_on_the_card() {
    const SIZE: [u32; 2] = [2560, 1440];
    const HALF: [u32; 2] = [1280, 720];
    let host = host().expect("the host's device");
    let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let light = texture(SIZE, DXGI_FORMAT_R32_UINT, uav);
    let leaves = texture(SIZE, DXGI_FORMAT_R16G16B16A16_FLOAT, uav);
    let skin = texture(SIZE, DXGI_FORMAT_R11G11B10_FLOAT, uav);
    let unused = texture(SIZE, DXGI_FORMAT_R32_UINT, uav);
    let depth = texture(SIZE, DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
    let small = texture(HALF, DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
    let radiance = texture(HALF, DXGI_FORMAT_R11G11B10_FLOAT, uav);
    let sky = texture(HALF, DXGI_FORMAT_R11G11B10_FLOAT, uav);

    // The title's view heap, its first table at 0 (depth), its second at 64.
    let desc: [u32; 4] = [0, 4096, 1, 0];
    let (mut heap, mut padded): (This, [[u32; 4]; 3]) = (std::ptr::null_mut(), [[0; 4]; 3]);
    padded[0] = desc;
    let hr = crate::descriptor::create_heap(
        std::ptr::null_mut(),
        padded.as_ptr().cast(),
        &crate::resource::PAGEABLE_IIDS[0],
        &mut heap,
    );
    assert!(hr == 0 && !heap.is_null());
    let start = crate::descriptor::heap(heap).start_for_test();
    let tables = [start, start + 64 * 32];
    let srv = |this: This, (slot, at): (u8, u32)| {
        // R32_FLOAT, a 2D texture, the default mapping, all levels.
        let view: [u32; 10] = [41, 4, 0x1688, 0, 0, 1, 0, 0, 0, 0];
        crate::descriptor::create_srv(std::ptr::null_mut(), this, &view, tables[usize::from(slot)] + u64::from(at) * 4);
    };
    let uav = |this: This, (slot, at): (u8, u32), format: DXGI_FORMAT| {
        let view: [u32; 10] = [format.0 as u32, 4, 0, 0, 0, 0, 0, 0, 0, 0];
        let at = tables[usize::from(slot)] + u64::from(at) * 4;
        crate::descriptor::create_uav(std::ptr::null_mut(), this, std::ptr::null_mut(), &view, at);
    };
    let used: Vec<UsedResource> = [(ResourceType::Srv, STENCIL), (ResourceType::Uav, LIGHT), (ResourceType::Uav, LIGHT_PACKED)]
        .into_iter()
        .chain([RADIANCE, MISS].map(|at| (ResourceType::Uav, at)))
        .chain(SIDES.map(|at| (ResourceType::Uav, (LIGHT.0, at))))
        .map(|(kind, (slot, at))| UsedResource {
            kind,
            root: RootType::Table,
            table_offset_dwords: at,
            lower_bound: 0,
            stride: 0,
            dwords: 8,
            user_data: 0,
            slot,
        })
        .collect();
    srv(depth, STENCIL);
    uav(light, LIGHT, DXGI_FORMAT_R32_UINT);
    // The packed place shows another texture: 152 and 160 are then not written.
    uav(unused, LIGHT_PACKED, DXGI_FORMAT_R32_UINT);
    uav(unused, (1, 152), DXGI_FORMAT_R32_UINT);
    uav(leaves, (1, 200), DXGI_FORMAT_R16G16B16A16_FLOAT);
    uav(leaves, (1, 192), DXGI_FORMAT_R16G16B16A16_FLOAT);
    uav(skin, (1, 168), DXGI_FORMAT_R11G11B10_FLOAT);
    uav(radiance, RADIANCE, DXGI_FORMAT_R11G11B10_FLOAT);
    uav(sky, MISS, DXGI_FORMAT_R11G11B10_FLOAT);

    let mut state = Box::<crate::draw::State>::default();
    state.set_heaps(&[heap]);
    state.set_table(true, 0, tables[0]);
    state.set_table(true, 1, tables[1]);
    let begin = |list: &HostList| {
        let heap = &crate::descriptor::heap(heap).host().unwrap().heap;
        unsafe { list.list.SetDescriptorHeaps(&[Some(heap.clone())]) };
        list.keep(heap);
    };
    let wall = |x: u32| x >= 2000;
    let fills = |list: &HostList| {
        // Ten metres away, with a box half a metre deep from column 2000 on.
        fill(list, depth, state_layout(0x40), |x, _| (0.1 / if wall(x) { 9.5f32 } else { 10.0 }).to_le_bytes());
        // Nothing; a block of other memory; what can be true.
        fill(list, light, LAYOUT_UNORDERED_ACCESS, |x, _| {
            packed(match x {
                0..512 => [0.0; 3],
                512..1024 => [300.0, 0.0, 300.0],
                1024..1536 => [2.6; 3],
                _ => [0.0; 3],
            })
            .to_le_bytes()
        });
        // Neon, no number, nothing.
        fill(list, leaves, LAYOUT_UNORDERED_ACCESS, |_, y| {
            floats(match y {
                0..400 => [90.0, 1.0, 90.0, 0.5],
                400..800 => [f32::NAN, 1.0, 1.0, 0.5],
                _ => [0.0, 0.0, 0.0, 0.5],
            })
        });
        fill(list, skin, LAYOUT_UNORDERED_ACCESS, |_, _| r11([0.5, 0.25, 0.25]).to_le_bytes());
        fill(list, unused, LAYOUT_UNORDERED_ACCESS, |_, _| 0xdead_beefu32.to_le_bytes());
        fill(list, radiance, LAYOUT_UNORDERED_ACCESS, |_, _| r11([1.0; 3]).to_le_bytes());
        // The sun in a quarter of the missed rays, a sky somewhat brighter than
        // what is seen in the next, a dim one in the rest.
        fill(list, sky, LAYOUT_UNORDERED_ACCESS, |x, _| {
            r11(match x {
                0..320 => [4000.0, 3000.0, 2000.0],
                320..640 => [2.0, 3.0, 6.0],
                _ => [0.5; 3],
            })
            .to_le_bytes()
        });
    };

    // No depth of the light's size: nothing is found, so nothing would run.
    {
        let list = host.new_list().unwrap();
        begin(&list);
        srv(small, STENCIL);
        assert!(state.ambient_views(&list, &used, Role::Resolve, Form::StandIn).is_none());
        srv(depth, STENCIL);
        // The light in another format: the same.
        uav(leaves, LIGHT, DXGI_FORMAT_R16G16B16A16_FLOAT);
        assert!(state.ambient_views(&list, &used, Role::Resolve, Form::StandIn).is_none());
        uav(light, LIGHT, DXGI_FORMAT_R32_UINT);
        assert!(state.ambient_views(&list, &[], Role::Resolve, Form::StandIn).is_none());
        list.close();
        host.execute(&[&list]);
    }

    assert_eq!(wanted(Role::Resolve), Some((Form::StandIn, STRENGTH)));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !ready(Role::Radiance) {
        assert!(PASS.get().is_none() && std::time::Instant::now() < until, "the passes were not made");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!ready(Role::Resolve), "nothing is kept yet");

    let stamps: ID3D12QueryHeap = unsafe {
        let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 4, NodeMask: 0 };
        let mut heap = None;
        host.device.CreateQueryHeap(&desc, &mut heap).unwrap();
        heap.unwrap()
    };
    let buffer = || unsafe {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: 32,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        host.device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut made)
            .unwrap();
        made.unwrap()
    };
    // A queue of the test's own for each kind of list, waited for.
    let send = |list: &HostList, kind: D3D12_COMMAND_LIST_TYPE| -> f64 {
        list.close();
        unsafe {
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() };
            let queue: ID3D12CommandQueue = host.device.CreateCommandQueue(&desc).unwrap();
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.ExecuteCommandLists(&[Some(list.list.clone().into())]);
            queue.Signal(&fence, 1).unwrap();
            fence.SetEventOnCompletion(1, Default::default()).unwrap();
            host.device.GetDeviceRemovedReason().unwrap();
            queue.GetTimestampFrequency().unwrap() as f64
        }
    };
    let all = |state: &mut crate::draw::State, list: &HostList, form: Form| {
        for (i, role) in [Role::Radiance, Role::Resolve, Role::Miss].into_iter().enumerate() {
            unsafe { list.list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, i as u32) };
            let views = state.ambient_views(list, &used, role, form).unwrap_or_else(|| panic!("{role:?}"));
            if role == Role::Resolve {
                // The leaves once, the skin; not the packed ones.
                assert_eq!(views.sides.map(|s| s.map(|s| s.1)), [Some(true), Some(true), None, None, None]);
            }
            assert!(after(list, role, (form, STRENGTH), &views), "{role:?}");
        }
        unsafe { list.list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 3) };
    };

    for (form, kind, alloc) in [
        (Form::StandIn, D3D12_COMMAND_LIST_TYPE_DIRECT, crate::allocators::DIRECT),
        (Form::Rays, D3D12_COMMAND_LIST_TYPE_DIRECT, crate::allocators::DIRECT),
        (Form::StandIn, D3D12_COMMAND_LIST_TYPE_COMPUTE, crate::allocators::COMPUTE),
    ] {
        // (The fills and the reads on the graphics queue, as the title's.)
        let list = host.new_list().unwrap();
        fills(&list);
        send(&list, D3D12_COMMAND_LIST_TYPE_DIRECT);
        let list = host.new_list_of(alloc).unwrap();
        begin(&list);
        all(&mut state, &list, form);
        send(&list, kind);
        let list = host.new_list().unwrap();
        let [light, leaves, skin, unused, sky] = [light, leaves, skin, unused, sky].map(|t| read(&list, t));
        send(&list, D3D12_COMMAND_LIST_TYPE_DIRECT);
        let lit = |x, y| unpacked(u32::from_le_bytes(texel(&light, x, y)));
        // The light around is 1 everywhere: the estimate is the strength.
        let found = STRENGTH;
        let (dark, block, real) = (lit(256, 700), lit(768, 700), lit(1280, 700));
        let (open, crease, at_wall) = (luma(lit(1700, 700)), luma(lit(1998, 700)), luma(lit(2300, 700)));
        println!("{form:?} on {kind:?}: dark {dark:?}, block {block:?}, real {real:?}, open {open}, crease {crease}, wall {at_wall}");
        assert!(near(luma(dark), found, 0.02) && near(open, found, 0.02) && near(at_wall, found, 0.05));
        // The colour is the constant's, warm and no hue of its own.
        assert!(dark[0] > dark[2] && dark[2] > 0.85 * dark[0]);
        // Beside the box the ground is darker, and never under the floor.
        assert!(crease < 0.9 * open && crease >= 0.98 * 0.25 * 0.4 * found, "{crease}");
        let leaf = |x, y| unfloats(texel(&leaves, x, y));
        match form {
            Form::StandIn => {
                assert!(near(luma(block), 4.0 * found, 0.02) && near(block[0], block[1], 0.05), "{block:?}");
                assert!(near(luma(real), 2.6, 0.02), "{real:?}");
                // As bright as the first light at most, of its colour; the
                // number that is none is gone; nothing stays nothing.
                let (neon, none, dark) = (leaf(256, 200), leaf(256, 600), leaf(256, 1000));
                assert!(near(luma([neon[0], neon[1], neon[2]]), found, 0.03) && near(neon[0], neon[1], 0.05), "{neon:?}");
                assert_eq!((neon[3], none, dark), (0.5, [0.0, 0.0, 0.0, 0.5], [0.0, 0.0, 0.0, 0.5]));
                let skin = unr11(u32::from_le_bytes(texel(&skin, 256, 700)));
                assert!(near(luma(skin), luma([0.5, 0.25, 0.25]), 0.06) && near(skin[0], skin[1], 0.06), "{skin:?}");
            }
            Form::Rays => {
                // Dimmed in its own colour; the other lights as the rays left
                // them but for what is no number.
                assert!(near(luma(block), 1.5 * found, 0.03) && block[1] == 0.0, "{block:?}");
                assert!(near(luma(real), 1.5 * found, 0.02), "{real:?}");
                assert_eq!((leaf(256, 200), leaf(256, 600)), ([90.0, 1.0, 90.0, 0.5], [0.0, 0.0, 0.0, 0.5]));
            }
        }
        // What is not this dispatch's is not touched.
        assert_eq!(u32::from_le_bytes(texel(&unused, 256, 700)), 0xdead_beef);
        let [sun, bright, dim] = [100, 500, 1000].map(|x| unr11(u32::from_le_bytes(texel(&sky, x, 300))));
        // Far above the bound: the mean of what is seen, in its colour.
        assert!(sun.iter().all(|c| near(*c, 1.0, 0.06)), "{sun:?}");
        // A little above it: held to it in its own colour.
        assert!(near(luma(bright), 2.0, 0.06) && bright[2] > bright[1] && bright[1] > bright[0], "{bright:?}");
        assert_eq!(dim, [0.5; 3]);
    }

    // The card's time, the middle of 41 lists of each form.
    for form in [Form::StandIn, Form::Rays] {
        let mut times: [Vec<f64>; 3] = Default::default();
        for _ in 0..41 {
            let list = host.new_list().unwrap();
            begin(&list);
            all(&mut state, &list, form);
            let back = buffer();
            unsafe { list.list.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 4, &back, 0) };
            let frequency = send(&list, D3D12_COMMAND_LIST_TYPE_DIRECT);
            let mut data = std::ptr::null_mut();
            let t = unsafe {
                back.Map(0, None, Some(&mut data)).unwrap();
                data.cast::<[u64; 4]>().read_unaligned()
            };
            for (i, times) in times.iter_mut().enumerate() {
                times.push((t[i + 1] - t[i]) as f64 / frequency * 1e6);
            }
        }
        let [kept, raised, missed] = times.map(|mut t| {
            t.sort_by(f64::total_cmp);
            t[t.len() / 2]
        });
        println!("{form:?} at {SIZE:?}, card time in microseconds: kept {kept:.0}, resolve {raised:.0}, miss {missed:.0}");
    }
    match complaints() {
        Some(said) => assert!(said.is_empty(), "the debug layer: {said:#?}"),
        None => println!("(without the debug layer)"),
    }
}

// ----- On Windows' software device: no card -----

/// The passes without rays on a porch made of planes: a floor 1.6 m under the
/// eye, a roof 1.2 m over it with a beam every two metres, a wall on the
/// right, the open yard and the sky on the left. The title's light is the same
/// on every point, as its rays that meet no roof leave it. `shot` says how it
/// is taken. For each point of `at` (shares of the picture) the light left
/// there; and what `LARP_AMBIENT_TELL` said, with it on.
fn shoot(vars: &[(&str, &str)], yard: bool, shot: Shot, at: &[[f32; 2]]) -> (Vec<[f32; 3]>, Option<Said>) {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
    #[allow(non_snake_case)]
    let ([W, H], near, tall) = (shot.size, shot.near, shot.half_height);
    let (set, wrong) = of(vars);
    assert!(wrong.is_empty(), "{wrong:?}");
    // How far (z) the ray through a share of the picture goes, and whether it
    // ends in the sky.
    let depth = |u: f32, v: f32| -> f32 {
        let (x, y) = ((u * 2.0 - 1.0) * tall * W as f32 / H as f32, (1.0 - v * 2.0) * tall);
        let mut z = 1000.0f32;
        let mut meets = |t: f32, there: bool| if t > 0.0 && there { z = z.min(t) };
        meets(-1.6 / y, true);
        let under = |t: f32| !yard || x * t > -1.2;
        meets(1.2 / y, under(1.2 / y));
        for beam in 1..15 {
            let t = beam as f32 * 2.0;
            meets(t, (0.9..1.2).contains(&(y * t)) && under(t));
        }
        meets(1.8 / x, true);
        if !yard {
            meets(-1.2 / x, true);
            meets(30.0, true);
        }
        z
    };
    // SAFETY: a device of the test's own with live resources, waited for.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1().unwrap();
        let adapter: IDXGIAdapter1 = factory.EnumWarpAdapter().unwrap();
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).unwrap();
        let device = device.unwrap();
        let made = |kind, desc: &D3D12_RESOURCE_DESC, state| {
            let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
            let mut out: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut out).unwrap();
            out.unwrap()
        };
        let bytes = |size: u64, flags| D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: flags,
            ..Default::default()
        };
        let pass = make(&device, &set, |size| {
            let desc = bytes(size, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            Some(made(D3D12_HEAP_TYPE_DEFAULT, &desc, D3D12_RESOURCE_STATE_COMMON))
        }, |size| {
            // (As `Host::shared_buffer` makes it.)
            let heap = D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            };
            let desc = bytes(size, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            let mut out: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut out).unwrap();
            let (out, mut data) = (out.unwrap(), std::ptr::null_mut());
            out.Map(0, None, Some(&mut data)).unwrap();
            Some((out, data.cast()))
        })
        .unwrap();
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
        let heap: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 4,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .unwrap();
        let step = u64::from(device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV));
        list.SetDescriptorHeaps(&[Some(heap.clone())]);
        let pitch = (W * 4).next_multiple_of(256);
        let place = |format| D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: W, Height: H, Depth: 1, RowPitch: pitch },
        };
        let whole = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(r),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let laid = |r: &ID3D12Resource, format| D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(r),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: place(format) },
        };
        let turn = |r: &ID3D12Resource, from, to| {
            list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                        pResource: std::mem::transmute_copy(r),
                        // (Both planes of a depth-stencil texture.)
                        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                        StateBefore: from,
                        StateAfter: to,
                    }),
                },
            }]);
        };
        let mut kept = Vec::new();
        let mut texture = |at: u64, format: DXGI_FORMAT, texel: &dyn Fn(f32, f32) -> u32| -> ID3D12Resource {
            let up = made(D3D12_HEAP_TYPE_UPLOAD, &bytes(u64::from(pitch * H), D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut data = std::ptr::null_mut();
            up.Map(0, None, Some(&mut data)).unwrap();
            for y in 0..H {
                for x in 0..W {
                    let v = texel((x as f32 + 0.5) / W as f32, (y as f32 + 0.5) / H as f32);
                    data.cast::<u8>().add((y * pitch + x * 4) as usize).cast::<u32>().write(v);
                }
            }
            up.Unmap(0, None);
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(W),
                Height: H,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            let to = made(D3D12_HEAP_TYPE_DEFAULT, &desc, D3D12_RESOURCE_STATE_COPY_DEST);
            list.CopyTextureRegion(&whole(&to), 0, 0, 0, &laid(&up, format), None);
            let cpu = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + (at * step) as usize };
            if at == 0 {
                device.CreateShaderResourceView(&to, None, cpu);
                turn(&to, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
            } else {
                device.CreateUnorderedAccessView(&to, None::<&ID3D12Resource>, None, cpu);
                turn(&to, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            }
            kept.push(up);
            to
        };
        let held = |u: f32, v: f32| (near / if depth(u, v) > 999.0 { f32::INFINITY } else { depth(u, v) }).to_bits();
        let mut _depth: Option<ID3D12Resource> = None;
        if shot.view == 0 {
            _depth = Some(texture(0, DXGI_FORMAT_R32_FLOAT, &held));
        }
        let mut stencils = Vec::new();
        if shot.view != 0 {
            // The title's own: one R32G8X24 texture with a depth and a stencil
            // plane, shown as the title's view of the one or the other.
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(W),
                Height: H,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R32G8X24_TYPELESS,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
                ..Default::default()
            };
            let to = made(D3D12_HEAP_TYPE_DEFAULT, &desc, D3D12_RESOURCE_STATE_COPY_DEST);
            let mut places = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); 2];
            let mut total = 0;
            device.GetCopyableFootprints(&desc, 0, 2, 0, Some(places.as_mut_ptr()), None, None, Some(&mut total));
            let up = made(D3D12_HEAP_TYPE_UPLOAD, &bytes(total, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut data = std::ptr::null_mut();
            up.Map(0, None, Some(&mut data)).unwrap();
            for (plane, place) in places.iter().enumerate() {
                let row = |y: u32| data.cast::<u8>().add((place.Offset + u64::from(y * place.Footprint.RowPitch)) as usize);
                for (y, x) in (0..H).flat_map(|y| (0..W).map(move |x| (y, x))) {
                    if plane == 0 {
                        row(y).cast::<u32>().add(x as usize).write(held((x as f32 + 0.5) / W as f32, (y as f32 + 0.5) / H as f32));
                    } else {
                        // (A material's class and its other bits.)
                        row(y).add(x as usize).write(0x43);
                    }
                }
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&up),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *place },
                };
                let onto = D3D12_TEXTURE_COPY_LOCATION {
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: plane as u32 },
                    ..whole(&to)
                };
                list.CopyTextureRegion(&onto, 0, 0, 0, &from, None);
            }
            let words: [u32; 10] = [shot.view, 4, 5768, 0, 0, 1, u32::from(shot.view == 22), 0, 0, 0];
            assert_eq!(DepthView::of(&crate::descriptor::View::Shader(1, Some(words)), desc.Format).is_depth(), shot.view == 21);
            let view = words.as_ptr().cast::<D3D12_SHADER_RESOURCE_VIEW_DESC>().read_unaligned();
            device.CreateShaderResourceView(&to, Some(&view), heap.GetCPUDescriptorHandleForHeapStart());
            turn(&to, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
            stencils.extend([to, up]);
        }
        // The title's light: one, whatever is overhead.
        let light = texture(1, DXGI_FORMAT_R32_UINT, &|_, _| packed([1.0; 3]));
        // What is seen sends out little, the sky more; the missed rays' is blue.
        let _seen = texture(2, DXGI_FORMAT_R11G11B10_FLOAT, &|u, v| r11(if depth(u, v) > 999.0 { [0.4; 3] } else { [0.1; 3] }));
        let _sky = texture(3, DXGI_FORMAT_R11G11B10_FLOAT, &|_, _| r11([0.8, 1.0, 1.4]));
        let handle = |at: u64| D3D12_GPU_DESCRIPTOR_HANDLE { ptr: heap.GetGPUDescriptorHandleForHeapStart().ptr + at * step };
        let level = set.semrt.unwrap().least;
        for (role, at) in [(Role::Radiance, 2), (Role::Miss, 3), (Role::Resolve, 1)] {
            let views = Views { image: handle(at), depth: handle(0), size: [W, H], sides: [None; SIDES.len()], rays: None };
            record(&list, &pass, &set, role, (Form::StandIn, level), 0, &views);
        }
        turn(&light, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
        let back = made(D3D12_HEAP_TYPE_READBACK, &bytes(u64::from(pitch * H), D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_COPY_DEST);
        list.CopyTextureRegion(&laid(&back, DXGI_FORMAT_R32_UINT), 0, 0, 0, &whole(&light), None);
        if set.tell {
            // A later run of the resolve, one that is told.
            turn(&light, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let views = Views { image: handle(1), depth: handle(0), size: [W, H], sides: [None; SIDES.len()], rays: None };
            record(&list, &pass, &set, Role::Resolve, (Form::StandIn, level), 8, &views);
            assert_eq!(pass.tell.as_ref().unwrap().read(), None);
        }
        list.Close().unwrap();
        queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        queue.Signal(&fence, 1).unwrap();
        // (With no event the call itself waits.)
        fence.SetEventOnCompletion(1, Default::default()).unwrap();
        device.GetDeviceRemovedReason().unwrap();
        let mut data = std::ptr::null_mut();
        back.Map(0, None, Some(&mut data)).unwrap();
        let said = pass.tell.as_ref().map(|t| t.read().unwrap());
        let lights = at.iter()
            .map(|[u, v]| {
                // (The mean of a small square: the creases are noisy.)
                let (cx, cy) = ((u * W as f32) as u32, (v * H as f32) as u32);
                let mut sum = [0.0; 3];
                for (x, y) in (cx - 3..=cx + 3).flat_map(|x| (cy - 3..=cy + 3).map(move |y| (x, y))) {
                    let c = unpacked(data.cast::<u8>().add((y * pitch + x * 4) as usize).cast::<u32>().read());
                    sum = std::array::from_fn(|i| sum[i] + c[i] / 49.0);
                }
                sum
            })
            .collect();
        (lights, said)
    }
}

/// How the porch's picture is taken.
#[derive(Clone, Copy)]
struct Shot {
    size: [u32; 2],
    /// The near plane in metres and the tangent of half the view's height.
    near: f32,
    half_height: f32,
    /// The format of the view the passes are given: 0 a plain R32_FLOAT
    /// texture; else the title's view of its depth-stencil texture, 21 of the
    /// depth or 22 of the stencil.
    view: u32,
}

/// [`shoot`] small, with the depth in a texture of its own.
fn porch(vars: &[(&str, &str)], yard: bool, near: f32, at: &[[f32; 2]]) -> Vec<[f32; 3]> {
    shoot(vars, yard, Shot { size: [640, 360], near, half_height: 0.45, view: 0 }, at).0
}

/// FAVELA (20/12): as the game has it on the porch measured (High without rays:
/// 2224x1248, an R32G8X24 texture, near plane 0.15 m, 60 degrees): given the
/// stencil's view, as the passes were, every point is read as 1000 m away and
/// the roof does nothing at any near plane or reach, which is what p20
/// measured; given the depth's, what is overhead is found and the near plane
/// counts.
#[test]
fn the_stencils_view_hides_the_roof_and_the_depths_shows_it() {
    const AT: [[f32; 2]; 4] = [[0.5, 0.85], [0.6, 0.21], [0.6, 0.1], [0.08, 0.9]];
    let game = |view| Shot { size: [2224, 1248], near: 0.15, half_height: 0.577, view };
    let lit = |view, vars: &[(&str, &str)]| {
        let mut all = vec![("LARP_AMBIENT_TELL", "1")];
        all.extend(vars);
        let (lights, said) = shoot(&all, true, game(view), &AT);
        let said = said.unwrap();
        println!("view {view} {vars:?}: {:?} {said:?}", lights.iter().map(|&c| luma(c)).collect::<Vec<_>>());
        (lights.into_iter().map(luma).collect::<Vec<_>>(), said)
    };
    const NEAR: (&str, &str) = ("LARP_AMBIENT_NEAR", "0.15");
    // The defect: blind, outdoors whole, nothing covered, whatever is asked.
    let (off, blind) = lit(22, &[NEAR]);
    assert!(blind.blind() && blind.outdoors == 1.0 && blind.most == 0.0, "{blind:?}");
    for vars in [
        &[("LARP_SEMRT_ROOF", "1"), NEAR][..],
        &[("LARP_SEMRT_ROOF", "1"), ("LARP_AMBIENT_NEAR", "0.01")],
        &[("LARP_SEMRT_ROOF", "1"), ("LARP_AMBIENT_NEAR", "1")],
        &[("LARP_SEMRT_ROOF", "1,64"), NEAR],
    ] {
        let (roof, said) = lit(22, vars);
        assert!(said.blind() && roof.iter().zip(&off).all(|(a, b)| near(*a, *b, 0.01)), "{vars:?}: {roof:?} {off:?}");
    }
    // The depth's view.
    let (off, seen) = lit(21, &[NEAR]);
    assert!(!seen.blind() && seen.blank > 0.02 && seen.covered > 0.3 && seen.nearest > 0.9 && seen.nearest < 4.0, "{seen:?}");
    let (roof, with) = lit(21, &[("LARP_SEMRT_ROOF", "1"), NEAR]);
    assert!(with.covered == seen.covered, "telling needs no roof asked for");
    assert!(roof[0] < 0.75 * off[0] && roof[1] < 0.75 * off[1], "{roof:?} {off:?}");
    // The control: the near plane changes what is found.
    let (_, wrong) = lit(21, &[("LARP_SEMRT_ROOF", "1"), ("LARP_AMBIENT_NEAR", "1")]);
    assert!((wrong.covered - with.covered).abs() > 0.1, "{wrong:?} {with:?}");
}

/// FAVELA (20/12): the picture painted: red under the roof, green in the
/// yard, blue everywhere with the stencil's view; the normals' up is green.
#[test]
fn the_cover_found_is_painted() {
    const AT: [[f32; 2]; 3] = [[0.5, 0.85], [0.02, 0.6], [0.6, 0.1]];
    let paint = |what, view| {
        let shot = Shot { size: [640, 360], near: 0.15, half_height: 0.45, view };
        shoot(&[("LARP_AMBIENT_PAINT", what), ("LARP_AMBIENT_NEAR", "0.15")], true, shot, &AT).0
    };
    let cover = paint("cover", 21);
    println!("cover {cover:?}");
    assert!(cover[0][0] > 2.0 * cover[0][1] && cover[1][1] > 2.0 * cover[1][0] && cover.iter().all(|c| c[2] < 0.01));
    let normal = paint("normal", 21);
    println!("normal {normal:?}");
    assert!(normal[0][1] > 1.8 * normal[0][0] && normal[2][1] < 0.2 * normal[2][0], "the floor faces up, the roof down");
    for what in ["cover", "normal"] {
        assert!(paint(what, 22).iter().all(|c| c[2] > 0.0 && c[0] == 0.0 && c[1] == 0.0), "{what}");
    }
}

/// FAVELA (20/12): on the porch the roof takes the sky's light from the floor
/// and the beams, not from the yard; what is left on the floor, which faces
/// the sky at the side, still has some of its colour (the arm measured has
/// both on: the roof must not take the colour's correction away with the
/// light); a room without sky stays as it was.
#[test]
fn a_porch_is_told_from_the_yard_and_from_a_room() {
    // The floor under the roof, a beam's side, the roof itself, the yard.
    const AT: [[f32; 2]; 4] = [[0.5, 0.85], [0.6, 0.21], [0.6, 0.1], [0.08, 0.9]];
    let blue = |c: [f32; 3]| c[2] / c[0];
    let [off, tint, roof, both] = [
        &[][..],
        &[("LARP_SEMRT_SKY_TINT", "1")],
        &[("LARP_SEMRT_ROOF", "1")],
        &[("LARP_SEMRT_SKY_TINT", "1"), ("LARP_SEMRT_ROOF", "1")],
    ]
    .map(|vars| porch(vars, true, 0.1, &AT));
    for (name, arm) in [("off", &off), ("tint", &tint), ("roof", &roof), ("both", &both)] {
        println!("{name}: {:?}", arm.iter().map(|&c| (luma(c), blue(c))).collect::<Vec<_>>());
    }
    for i in 0..AT.len() {
        assert!(near(blue(off[i]), 0.94, 0.02) && near(luma(tint[i]), luma(off[i]), 0.02));
        assert!(near(luma(both[i]), luma(roof[i]), 0.02), "the colour changes no brightness");
    }
    assert!(luma(roof[0]) < 0.75 * luma(off[0]) && luma(roof[1]) < 0.75 * luma(off[1]), "the roof shades what is under it");
    // (A metre and a half from the roof's edge: it loses a third.)
    assert!(luma(roof[3]) > 0.6 * luma(off[3]), "the yard keeps most of its sky");
    assert!(blue(tint[0]) > 1.15 && blue(both[0]) > 1.1, "the floor is no longer yellow, under the roof either");
    assert!(blue(both[1]) < blue(tint[1]) && blue(both[3]) > 1.15, "a beam sees less of the sky than the yard");
    assert!(blue(both[2]) < blue(both[1]) && blue(both[1]) < blue(both[0]), "what faces down sees the ground");
    let vars = [("LARP_SEMRT_SKY_TINT", "1"), ("LARP_SEMRT_ROOF", "1"), ("LARP_SEMRT_OPEN", "1.3")];
    for (with, without) in porch(&vars, false, 0.1, &AT).into_iter().zip(porch(&[], false, 0.1, &AT)) {
        assert!(near(luma(with), luma(without), 0.01) && near(blue(with), blue(without), 0.01), "a room: {with:?} {without:?}");
    }
    // With the near plane ten times off what is overhead is taken for ten
    // times as near or as far, and the roof does next to nothing; the right
    // one brings it back.
    for real in [1.0, 0.01] {
        let text = real.to_string();
        let [off, wrong, right] = [
            &[][..],
            &[("LARP_SEMRT_ROOF", "1")],
            &[("LARP_SEMRT_ROOF", "1"), ("LARP_AMBIENT_NEAR", text.as_str())],
        ]
        .map(|vars| luma(porch(vars, true, real, &AT)[0]));
        println!("near {real}: off {off}, at 0.1 {wrong}, right {right}");
        assert!(wrong > 0.9 * off && near(right, luma(roof[0]), 0.1), "near {real}");
    }
}
