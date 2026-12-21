//! The particle visibility program `CS_Visibility` (`369cbe906ea72764`) on a host of 32-lane
//! waves: the split-wave hazard check of the VODKA v0.7.1 port (`LARP_SPLIT_PAIRS`, on) runs
//! it as lane pairs, the exact form, and the paired program passes the DXIL validator.
//!
//! The container is the title's and is not in the repository: the test reads it from the file
//! `LARP_VISIBILITY_CDXIL` and passes without it (and without `dxil.dll` it skips the
//! validation).

#[test]
fn visibility_runs_as_lane_pairs_on_a_host_of_32_lane_waves() {
    let Some(path) = std::env::var_os("LARP_VISIBILITY_CDXIL") else { return };
    let bytes = std::fs::read(path).expect("read the container");
    super::set_host_max_wave(32);
    let r = super::translate(&bytes);
    let taken = super::split_pairs_taken();
    let (form, fit, wave) = super::last_form();
    super::set_host_max_wave(0);
    eprintln!("369cbe906ea72764: form {form:?} {fit:?} wave {wave:?}, split pairs {taken:?}");
    let shader = r.expect("CS_Visibility translates");
    assert_eq!(taken, Some(("multiple returning LDS counter atomics", "run as lane pairs")));
    assert_eq!((form, fit, wave), ("lane pairs (split-wave hazard)", super::Fit::Exact, Some(32)));
    if let Ok(mut v) = super::validator::Validator::load(super::validator::Validator::default_path().as_deref()) {
        let mut copy = shader.dxil.clone();
        v.validate(&mut copy).expect("the paired CS_Visibility passes the DXIL validator");
    }
}

/// The sun shadow programs under each of their switches (`by_hash::ShadowSwitches`), as a host
/// of 32-lane waves takes them: the form each ends in, the DXIL validated. The containers are
/// the title's and are not in the repository: read from the folder `LARP_SHADOW_CORPUS` (names
/// ending in `.<hash>.cdxil`); the test passes without it.
#[test]
fn shadow_programs_translate_under_each_switch() {
    use super::by_hash::{ShadowSwitches, TILE_FLAGS, SHADOW_PAIRS, with_shadow_switches};
    let Some(dir) = std::env::var_os("LARP_SHADOW_CORPUS") else { return };
    let mut validator = super::validator::Validator::load(super::validator::Validator::default_path().as_deref())
        .expect("dxil.dll, to validate the translations");
    let files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    let read = |h: u64| {
        let end = format!(".{h:016x}.cdxil");
        let path = files.iter().find(|p| p.to_string_lossy().ends_with(&end)).unwrap_or_else(|| panic!("no {end}"));
        std::fs::read(path).unwrap()
    };
    let off = ShadowSwitches { pairs: false, wavewide: false, loops_open: false, classifier_uint: 3 };
    let forms = [
        ("off", off),
        ("pairs", ShadowSwitches { pairs: true, ..off }),
        ("wavewide", ShadowSwitches { wavewide: true, ..off }),
        ("loops_open", ShadowSwitches { loops_open: true, ..off }),
        ("uint 0", ShadowSwitches { classifier_uint: 0, ..off }),
        ("uint 12", ShadowSwitches { classifier_uint: 12, ..off }),
        ("loops_open, uint 12", ShadowSwitches { loops_open: true, classifier_uint: 12, ..off }),
    ];
    let mut all: Vec<u64> = SHADOW_PAIRS.into_iter().chain(TILE_FLAGS).collect();
    all.sort_unstable();
    all.dedup();
    super::set_host_max_wave(32);
    let mut failed = Vec::new();
    for h in all {
        let bytes = read(h);
        let mut base = None;
        for (name, set) in forms {
            let (key, r) = with_shadow_switches(set, || (super::rules_for(&bytes), super::translate(&bytes)));
            let split = super::split_pairs_taken();
            let (form, fit, wave) = super::last_form();
            let shader = match r {
                Ok(shader) => shader,
                Err(e) => {
                    failed.push(format!("{h:016x} {name}: {e}"));
                    continue;
                }
            };
            let mut copy = shader.dxil.clone();
            let valid = validator.validate(&mut copy);
            let made = (key, shader.dxil);
            let (first_key, first) = base.get_or_insert_with(|| made.clone());
            let changed = *first != made.1;
            eprintln!(
                "{h:016x} {name:20} {form} {fit:?} wave {wave:?} split {split:?} dxil {} changed {changed} key {} valid {}",
                made.1.len(),
                *first_key != made.0,
                valid.is_ok()
            );
            // a translation that differs is never served for the other's key
            if changed && *first_key == made.0 {
                failed.push(format!("{h:016x} {name}: another translation under the same key"));
            }
            if let Err(e) = valid {
                failed.push(format!("{h:016x} {name}: {e}"));
            }
        }
    }
    super::set_host_max_wave(0);
    assert!(failed.is_empty(), "{failed:#?}");
}
