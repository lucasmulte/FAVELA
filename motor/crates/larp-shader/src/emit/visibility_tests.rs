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
