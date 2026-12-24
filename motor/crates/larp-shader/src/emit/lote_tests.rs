//! The translator switches of the 16/12 batch of fork ideas (`lower::lote`), each
//! against its translation with the switch off:
//!
//! - `LARP_LEGACY_DENOM_FLOOR`: the proof, on the CPU, that a legacy product's test of a
//!   quotient `k / d` with `|d| <= 2^e`, `e <= floor(log2 |k|) + 124`, is always false
//!   (special values, denormals, ±0, NaN and infinities, a stride over every float, the
//!   host flushing denormals or not, the quotient rounded or a few ULP off); then a
//!   synthetic program run on WARP with the switch off and on, every case bit for bit.
//! - `LARP_INLINE_SHIFTS`: a raw view read through a table, its shift 0, 4, 8 or 12 bytes,
//!   run on WARP with the shifts in the host's table (off) and in the table word (on), and
//!   with the host's table of shifts all wrong under the switch (it is not read).
//!
//! (Beside them, by the same means: `LARP_RAW_ALIGN`, `LARP_ROW_VIEWS`, `LARP_EARLY_READS`.)
//!
//! (`LARP_BVH_SAME_PAGE` and `LARP_MEMORY_FAST_FAULT` run in `tests/lote_memory.rs`,
//! which has the memory directory.) WARP only: no test here touches the card.

use super::lower::{self, lote};

/// The legacy product of the console as the translation computes it, with `full` both
/// factors tested (`select(a == 0 || b == 0, +0, a * b)`) or only `a`; `ftz`: the host
/// flushes denormal inputs and results.
fn legacy(a: f32, b: f32, full: bool, ftz: bool) -> f32 {
    let (a, b) = (flush(a, ftz), flush(b, ftz));
    let zero = a == 0.0 || (full && b == 0.0);
    if zero { 0.0 } else { flush(a * b, ftz) }
}

fn flush(x: f32, ftz: bool) -> f32 {
    if ftz && x != 0.0 && x.abs() < f32::MIN_POSITIVE { 0.0f32.copysign(x) } else { x }
}

/// Bits, with every NaN the same (no NaN's payload is kept by these forms).
fn bits(x: f32) -> u32 {
    if x.is_nan() { 0x7FC0_0000 } else { x.to_bits() }
}

/// A few special floats: zeros, the least and largest denormals, the least normal,
/// ones, large ones, infinities, a NaN.
const SPECIAL: [u32; 16] = [
    0x0000_0000, 0x8000_0000, 0x0000_0001, 0x8000_0001, 0x007F_FFFF, 0x0080_0000, 0x8080_0000, 0x3F80_0000,
    0xBF80_0000, 0x3F00_0000, 0x5380_0000, 0x7F7F_FFFF, 0xFF7F_FFFF, 0x7F80_0000, 0xFF80_0000, 0x7FC0_0000,
];

/// Every float bit pattern `step` apart, then the specials.
fn floats(step: u64) -> impl Iterator<Item = f32> {
    (0..=u64::from(u32::MAX)).step_by(step as usize).map(|b| f32::from_bits(b as u32)).chain(SPECIAL.map(f32::from_bits))
}

/// The quotient `k / d` as a host may give it: rounded, or `ulps` away (an approximate
/// reciprocal), flushed or not.
fn quotient(k: f32, d: f32, ulps: i32, ftz: bool) -> f32 {
    let q = flush(flush(k, ftz) / flush(d, ftz), ftz);
    if !q.is_finite() || q == 0.0 || ulps == 0 {
        return q;
    }
    flush(f32::from_bits((q.to_bits() as i32 + ulps) as u32), ftz)
}

#[test]
fn a_quotient_of_a_bounded_denominator_never_compares_equal_to_zero() {
    // (k, e): |d| <= 2^e with e at the switch's bound for k.
    let ks = [1.0f32, -1.0, 0.5, 3.0, -7.25, f32::MIN_POSITIVE, 1.0e30];
    let mut checked = 0u64;
    for &k in &ks {
        let e = k.abs().log2().floor() + 124.0;
        let bound = 2.0f64.powf(f64::from(e));
        for d in floats(4099).filter(|d| d.is_finite() && f64::from(d.abs()) <= bound) {
            for ftz in [false, true] {
                for ulps in [-3, 0, 3] {
                    let q = quotient(k, d, ulps, ftz);
                    assert!(flush(q, ftz) != 0.0, "k {k:e} d {d:e} ({:#x}) ftz {ftz} ulps {ulps}: q {q:e}", d.to_bits());
                    checked += 1;
                }
            }
        }
        // At the bound itself and just under.
        let top = bound.min(f64::from(f32::MAX)) as f32;
        for d in [top, -top, f32::from_bits(top.to_bits() - 1)] {
            for ftz in [false, true] {
                assert!(quotient(k, d, 3, ftz) != 0.0 && quotient(k, d, -3, ftz) != 0.0, "k {k:e} d {d:e}");
            }
        }
    }
    assert!(checked > 1_000_000, "{checked}");
}

#[test]
fn past_the_bound_a_quotient_can_be_zero() {
    // The bound is needed: 2^127 / 1 ... a denominator of 2^127 gives 2^-127 for k = 1, a
    // denormal a flushing host makes 0.
    let d = 2.0f32.powi(127);
    assert_eq!(flush(1.0 / d, true), 0.0);
    assert!(1.0f32.log2().floor() + 124.0 < 127.0);
}

#[test]
fn the_legacy_test_of_such_a_quotient_can_go() {
    // For every other factor `a` and denominator `d` in the bound: both factors tested,
    // and only `a`, give the same bits, flushing or not, rounded or not.
    let mut checked = 0u64;
    for &k in &[1.0f32, -2.0, 0.75] {
        let e = k.abs().log2().floor() + 124.0;
        let bound = 2.0f64.powf(f64::from(e));
        let ds: Vec<f32> = floats(1 << 19).filter(|d| d.is_finite() && f64::from(d.abs()) <= bound).collect();
        for a in floats(1 << 20) {
            for &d in &ds {
                for ftz in [false, true] {
                    for ulps in [-2, 0, 2] {
                        let q = quotient(k, d, ulps, ftz);
                        let (full, half) = (legacy(a, q, true, ftz), legacy(a, q, false, ftz));
                        assert_eq!(bits(full), bits(half), "a {a:e} k {k:e} d {d:e} ftz {ftz} ulps {ulps}");
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 10_000_000, "{checked}");
}

#[test]
fn the_switches_are_among_the_cache_keys() {
    for (_, name) in lote::NAMES {
        assert!(crate::SWITCHES.contains(&name), "{name}");
    }
    assert_eq!(lower::with_lote_switches(lote::INLINE_SHIFTS, lower::lote_switches), lote::INLINE_SHIFTS);
    assert_eq!(lower::with_lote_switches(0, lower::lote_switches), 0);
}

/// `LARP_MESH_COUNTS_FOLD` (FAVELA 17/12, kel-dobra) over the mesh containers of the folder
/// `LARP_TEST_MESH`, as on a host of 32-lane waves that is not AMD: each one translated with
/// the switch off (twice: the same bytes) and on. With the switch on a program either comes
/// out folded with its own counts or is made again with the maxima, and then its bytes are
/// those of the switch off. Every translation is validated where `dxil.dll` is. Says, per
/// program, which of the two it was. `LARP_TEST_MESH_LEAN=1`: the switch at `lean`.
#[test]
#[ignore = "reads the title's mesh shaders from LARP_TEST_MESH"]
fn mesh_counts_fold_of_a_folder() {
    use std::sync::atomic::Ordering::Relaxed;
    let dir = std::env::var("LARP_TEST_MESH").expect("LARP_TEST_MESH: a folder of mesh containers");
    crate::emit::set_host_max_wave(32);
    crate::emit::set_host_amd(false);
    let lean = std::env::var("LARP_TEST_MESH_LEAN").is_ok_and(|v| v == "1");
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()).collect();
    files.sort();
    let mut validator =
        crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
    let translated = |bytes: &[u8], on: bool| {
        lower::TEST_MESH_COUNTS_FOLD.set(Some(on));
        lower::TEST_MESH_COUNTS_LEAN.set(Some(on && lean));
        let made = crate::emit::translate(bytes);
        lower::TEST_MESH_COUNTS_LEAN.set(None);
        lower::TEST_MESH_COUNTS_FOLD.set(None);
        made
    };
    let (mut programs, mut folded, mut back, mut invalid) = (0u32, 0u32, 0u32, 0u32);
    for path in files {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(off) = translated(&bytes, false) else { continue };
        if off.stage != crate::native::HwStage::Ms {
            continue;
        }
        programs += 1;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let again = translated(&bytes, false).expect("translated once already");
        assert_eq!(off.dxil, again.dxil, "{name}: two translations with the switch off differ");
        let (folded_before, back_before) = (lower::MESH_COUNTS_FOLDED.load(Relaxed), lower::MESH_COUNTS_FOLD_BACK.load(Relaxed));
        let reads = || (crate::emit::bitcode::FOLD_LEAN_READS.load(Relaxed), crate::emit::bitcode::FOLD_LEAN_ONCE.load(Relaxed));
        let reads_before = reads();
        let on = translated(&bytes, true).unwrap_or_else(|e| panic!("{name}: not translated with the switch on: {e}"));
        let went_back = lower::MESH_COUNTS_FOLD_BACK.load(Relaxed) != back_before;
        let took = !went_back && lower::MESH_COUNTS_FOLDED.load(Relaxed) != folded_before;
        if took {
            folded += 1;
            assert_ne!(on.dxil, off.dxil, "{name}: folded with its own counts, and the bytes of the maxima");
        } else {
            back += u32::from(went_back);
            assert_eq!(on.dxil, off.dxil, "{name}: not folded with its own counts, and not the bytes of the switch off");
        }
        let mut valid = String::new();
        if let Some(v) = validator.as_mut() {
            for (what, shader) in [("off", &off), ("on", &on)] {
                match v.validate(&mut shader.dxil.clone()) {
                    Ok(_) => valid.push_str(&format!(", {what} valid")),
                    Err(e) => {
                        invalid += 1;
                        valid.push_str(&format!(", {what} NOT VALID: {e}"));
                    }
                }
            }
        }
        let said = if took {
            "folded with its own counts"
        } else if went_back {
            "made again with the maxima"
        } else {
            "not planned (the maxima)"
        };
        let (all, once) = (reads().0 - reads_before.0, reads().1 - reads_before.1);
        println!("{name}: {said}; {} bytes off, {} on; {once} of {all} reads once{valid}", off.dxil.len(), on.dxil.len());
    }
    println!("{programs} mesh programs: {folded} folded with their own counts, {back} made again with the maxima, {invalid} not valid");
    assert!(programs > 0, "no mesh program in the folder");
    assert_eq!(invalid, 0, "translations the validator refuses");
}

/// One way to translate the programs of [`constant_reads_of_a_folder`]: its name, the
/// [`lote`] switches on, whether the list words are root constants, the three switches of
/// the promoted table views, whether their vector loads go through the tables again
/// (`LARP_LANE_CONSTANTS_RAW`), whether their reads are made both ways (`LARP_READ_CHECK`), and
/// whether no table view may be promoted (`bare`: as a pipeline whose stages pass the root
/// signature's 64 dwords together takes its programs).
struct Arm {
    name: &'static str,
    mask: u8,
    words: bool,
    srv: bool,
    room: bool,
    chain: bool,
    lane: bool,
    check: bool,
    bare: bool,
}

const LISTS: u8 = lote::LIST_BLOCK | lote::INLINE_SHIFTS;
/// The translator as it is by default, the other ways' ground.
const HOJE: Arm = Arm {
    name: "hoje",
    mask: 0,
    words: true,
    srv: false,
    room: false,
    chain: false,
    lane: false,
    check: false,
    bare: false,
};
const ARMS: [Arm; 17] = [
    HOJE,
    Arm { name: "srv", srv: true, ..HOJE },
    Arm { name: "srv-room", srv: true, room: true, ..HOJE },
    Arm { name: "lists", mask: LISTS, ..HOJE },
    Arm { name: "lists-srv", mask: LISTS, srv: true, ..HOJE },
    Arm { name: "lists-srv-room", mask: LISTS, srv: true, room: true, ..HOJE },
    Arm { name: "chain", srv: true, chain: true, ..HOJE },
    Arm { name: "lists-chain-cbv", mask: LISTS, chain: true, ..HOJE },
    Arm { name: "lists-chain", mask: LISTS, srv: true, chain: true, ..HOJE },
    Arm { name: "lane", lane: true, ..HOJE },
    Arm { name: "lists-chain-lane", mask: LISTS, srv: true, chain: true, lane: true, ..HOJE },
    Arm { name: "check", check: true, ..HOJE },
    Arm { name: "lists-srv-room-check", mask: LISTS, srv: true, room: true, check: true, ..HOJE },
    Arm { name: "lists-chain-check", mask: LISTS, srv: true, chain: true, check: true, ..HOJE },
    Arm { name: "bare", bare: true, ..HOJE },
    Arm { name: "lists-bare", mask: LISTS, bare: true, ..HOJE },
    Arm { name: "lists-chain-bare", mask: LISTS, srv: true, chain: true, lane: true, bare: true, ..HOJE },
];

impl Arm {
    /// `container` translated this way.
    fn translate(&self, container: &[u8]) -> Result<crate::emit::HostShader, crate::ShaderError> {
        lower::TEST_LIST_WORD_ROOT.set(Some(self.words));
        lower::TEST_PROMOTE_SRV.set(Some(self.srv));
        lower::TEST_ROOM_EXACT.set(Some(self.room));
        lower::TEST_BY_CHAIN.set(Some(self.chain));
        lower::TEST_LANE_RAW.set(Some(self.lane));
        lower::TEST_READ_CHECK.set(Some(self.check));
        let made = lower::with_lote_switches(self.mask, || {
            let translate = || crate::emit::translate(container);
            if self.bare { lower::with_promotion_limit(0, translate) } else { translate() }
        });
        lower::TEST_READ_CHECK.set(None);
        lower::TEST_LANE_RAW.set(None);
        lower::TEST_BY_CHAIN.set(None);
        lower::TEST_ROOM_EXACT.set(None);
        lower::TEST_PROMOTE_SRV.set(None);
        lower::TEST_LIST_WORD_ROOT.set(None);
        made
    }
}

/// The title's programs of the folder `LARP_TEST_PROGRAMS` (`<hash>.<stage>.cdxil`; those named
/// one a line in the file `LARP_TEST_PROGRAMS_LIST`, or all), each translated as for an NVIDIA
/// card in the ways of [`ARMS`] (or those `LARP_TEST_ARMS` names, by commas) and validated where
/// `dxil.dll` is. With `LARP_TEST_PROGRAMS_OUT` each translation is written to
/// `<that>/<way>/<hash>.<stage>.dxil`, so that what is left to load, and how the loads hang on
/// each other, is counted from the bytes themselves; and a line a program to `<way>.csv`: the
/// stage's root signature dwords, its list words, its promoted views, its block's words. Fails
/// where one is not translated, is not valid, or keeps a word, a view or a block past its stage's
/// share of the root signature. While a file `LARP_TEST_PROGRAMS_HOLD` names (by commas) is there
/// no further translation is begun (a measurement on the same machine). `LARP_TEST_THREADS`
/// translate side by side (4).
#[test]
#[ignore = "reads the title's programs from LARP_TEST_PROGRAMS"]
fn constant_reads_of_a_folder() {
    use crate::RootType;
    use crate::emit::{PROMOTED_SRV, USER_LIST_WORD};
    use std::fmt::Write as _;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = std::path::PathBuf::from(std::env::var("LARP_TEST_PROGRAMS").expect("LARP_TEST_PROGRAMS: a folder of containers"));
    let out = std::env::var("LARP_TEST_PROGRAMS_OUT").ok().map(std::path::PathBuf::from);
    let named = std::env::var("LARP_TEST_ARMS").ok();
    let arms: Vec<&Arm> = ARMS.iter().filter(|a| named.as_ref().is_none_or(|n| n.split(',').any(|n| n == a.name))).collect();
    assert!(!arms.is_empty(), "LARP_TEST_ARMS names no way of ARMS");
    let mut names: Vec<String> = match std::env::var("LARP_TEST_PROGRAMS_LIST") {
        Ok(list) => std::fs::read_to_string(list).expect("the list").lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect(),
        Err(_) => std::fs::read_dir(&dir)
            .expect("the folder")
            .flatten()
            .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".cdxil").map(str::to_owned))
            .collect(),
    };
    names.sort();
    let hold: Vec<std::path::PathBuf> = std::env::var("LARP_TEST_PROGRAMS_HOLD")
        .map(|v| v.split(',').map(str::trim).filter(|f| !f.is_empty()).map(std::path::PathBuf::from).collect())
        .unwrap_or_default();
    let wait = || {
        while hold.iter().any(|f| f.exists()) {
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    };
    let threads = std::env::var("LARP_TEST_THREADS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(4usize).max(1);
    crate::emit::set_host_max_wave(32);
    crate::emit::set_host_amd(false);
    crate::emit::set_host_native_fp16(true);
    crate::emit::sites::trace_on_host(true);
    if let Some(out) = &out {
        for a in &arms {
            std::fs::create_dir_all(out.join(a.name)).expect("the folder of a way");
        }
    }
    // The largest programs first, each way a job of its own: one of them takes minutes a way.
    let mut jobs: Vec<(u64, &String, usize)> = Vec::new();
    for n in &names {
        let bytes = std::fs::metadata(dir.join(format!("{n}.cdxil"))).map_or(0, |m| m.len());
        jobs.extend((0..arms.len()).map(|a| (bytes, n, a)));
    }
    jobs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)).then(a.2.cmp(&b.2)));
    let next = AtomicUsize::new(0);
    let said: Vec<Mutex<Vec<String>>> = arms.iter().map(|_| Mutex::new(Vec::new())).collect();
    let bad = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let mut validator =
                    crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
                loop {
                    let Some(&(_, name, a)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                    let (a, said) = (arms[a], &said[a]);
                    wait();
                    let Ok(bytes) = std::fs::read(dir.join(format!("{name}.cdxil"))) else {
                        bad.lock().unwrap().push(format!("{name}: not in the folder"));
                        continue;
                    };
                    let shader = match a.translate(&bytes) {
                        Ok(s) => s,
                        Err(e) => {
                            bad.lock().unwrap().push(format!("{name} {}: {e}", a.name));
                            continue;
                        }
                    };
                    if let Some(v) = validator.as_mut()
                        && let Err(e) = v.validate(&mut shader.dxil.clone())
                    {
                        bad.lock().unwrap().push(format!("{name} {}: NOT VALID: {e}", a.name));
                    }
                    let words = shader.user_data.iter().filter(|u| u.root == RootType::Other(USER_LIST_WORD)).count();
                    if a.bare && !shader.promoted_cbvs.is_empty() {
                        bad.lock().unwrap().push(format!("{name} {}: promoted {:?}", a.name, shader.promoted_cbvs));
                    }
                    // (past its share of the root signature with nothing left that could go: the
                    // program's own dwords)
                    let ours = words + shader.promoted_cbvs.len() + shader.list_block.len();
                    if lower::promotion_room(shader.stage).is_some_and(|(_, cap)| shader.root_dwords() > cap) && ours > 0 {
                        bad.lock().unwrap().push(format!("{name} {}: {} root dwords, past its room", a.name, shader.root_dwords()));
                    }
                    let srvs = shader.promoted_cbvs.iter().filter(|p| p.2 & PROMOTED_SRV != 0).count();
                    let mut line = String::new();
                    let _ = write!(
                        line,
                        "{name};{};{words};{};{srvs};{}",
                        shader.root_dwords(),
                        shader.promoted_cbvs.len() - srvs,
                        shader.list_block.len(),
                    );
                    said.lock().unwrap().push(line);
                    if let Some(out) = &out {
                        std::fs::write(out.join(a.name).join(format!("{name}.dxil")), &shader.dxil).expect("a translation written");
                    }
                }
            });
        }
    });
    crate::emit::sites::trace_on_host(false);
    for (a, said) in arms.iter().zip(&said) {
        let mut lines = std::mem::take(&mut *said.lock().unwrap());
        lines.sort();
        let sum = |k: usize| lines.iter().filter_map(|l| l.split(';').nth(k)?.parse::<u64>().ok()).sum::<u64>();
        println!(
            "{}: {} programs, root dwords {}, list words {}, promoted {} constant and {} shader resource views, {} words of blocks",
            a.name,
            lines.len(),
            sum(1),
            sum(2),
            sum(3),
            sum(4),
            sum(5)
        );
        if let Some(out) = &out {
            let text = format!("program;root dwords;list words;constant views;shader resource views;block words\n{}\n", lines.join("\n"));
            std::fs::write(out.join(format!("{}.csv", a.name)), text).expect("the lines of a way");
        }
    }
    let bad = bad.into_inner().unwrap();
    for b in &bad {
        println!("{b}");
    }
    assert!(!names.is_empty(), "no program");
    assert!(bad.is_empty(), "{} translations failed", bad.len());
}

/// `LARP_ROW_VIEWS` over the title's programs of the folder `LARP_TEST_PROGRAMS`
/// (`<hash>.<stage>.cdxil`; those named one a line in the file `LARP_TEST_PROGRAMS_LIST`, or all),
/// each translated as for an NVIDIA card with `LARP_LIST_BLOCK` and `LARP_INLINE_SHIFTS`: without the
/// switch, then with tests that spare so many fetches or more (`LARP_TEST_WORTHS`, by commas; 2
/// alone if unset), and validated where `dxil.dll` is. With `LARP_TEST_PROGRAMS_OUT` each translation
/// is written to `<that>/w<n>/<hash>.<stage>.dxil` (`w0` without the switch), and to `<that>/rows.csv`
/// a line a program and number: the program, the number, the bytes of the translation, and the
/// reads, the dwords, the rows and the tests of [`crate::emit::row_views_done`]. While the file
/// `LARP_TEST_PROGRAMS_HOLD` names is there no further translation is begun (a measurement on the
/// same machine).
#[test]
#[ignore = "reads the title's programs from LARP_TEST_PROGRAMS"]
fn row_views_of_a_folder() {
    use crate::emit::{LAST_ROWED, bitcode::rows::Rowed, validator::Validator, with_row_views};
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = PathBuf::from(std::env::var("LARP_TEST_PROGRAMS").expect("LARP_TEST_PROGRAMS: a folder of containers"));
    let out = std::env::var("LARP_TEST_PROGRAMS_OUT").ok().map(PathBuf::from);
    let hold = std::env::var("LARP_TEST_PROGRAMS_HOLD").ok().map(PathBuf::from);
    let mut worths = vec![0u32];
    let asked = std::env::var("LARP_TEST_WORTHS").unwrap_or_else(|_| "2".to_owned());
    worths.extend(asked.split(',').map(|n| n.trim().parse::<u32>().expect("LARP_TEST_WORTHS: numbers")));
    let names: Vec<String> = match std::env::var("LARP_TEST_PROGRAMS_LIST") {
        Ok(list) => std::fs::read_to_string(list).expect("the list").split_whitespace().map(str::to_owned).collect(),
        Err(_) => std::fs::read_dir(&dir)
            .expect("the folder")
            .flatten()
            .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".cdxil").map(str::to_owned))
            .collect(),
    };
    crate::emit::set_host_max_wave(32);
    crate::emit::set_host_amd(false);
    crate::emit::set_host_native_fp16(true);
    for n in &worths {
        if let Some(out) = &out {
            std::fs::create_dir_all(out.join(format!("w{n}"))).expect("the folder of a number");
        }
    }
    // The largest programs first, each number a job of its own.
    let mut jobs: Vec<(u64, &String, u32)> = Vec::new();
    for name in &names {
        let bytes = std::fs::metadata(dir.join(format!("{name}.cdxil"))).map_or(0, |m| m.len());
        jobs.extend(worths.iter().map(|&n| (bytes, name, n)));
    }
    jobs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)).then(a.2.cmp(&b.2)));
    let (next, said, bad) = (AtomicUsize::new(0), Mutex::new(Vec::new()), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
                while let Some(&(_, name, worth)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    while hold.as_ref().is_some_and(|f| f.exists()) {
                        std::thread::sleep(std::time::Duration::from_secs(5));
                    }
                    let Ok(bytes) = std::fs::read(dir.join(format!("{name}.cdxil"))) else {
                        bad.lock().unwrap().push(format!("{name}: not in the folder"));
                        continue;
                    };
                    LAST_ROWED.set(Rowed::default());
                    let switch = if worth == 0 { "0".to_owned() } else { format!("1,w{worth}") };
                    let mask = lote::LIST_BLOCK | lote::INLINE_SHIFTS;
                    lower::TEST_LIST_WORD_ROOT.set(Some(true));
                    let made = with_row_views(&switch, || lower::with_lote_switches(mask, || crate::emit::translate(&bytes)));
                    lower::TEST_LIST_WORD_ROOT.set(None);
                    let shader = match made {
                        Ok(shader) => shader,
                        Err(e) => {
                            bad.lock().unwrap().push(format!("{name}, {switch}: {e}"));
                            continue;
                        }
                    };
                    if let Some(v) = validator.as_mut()
                        && let Err(e) = v.validate(&mut shader.dxil.clone())
                    {
                        bad.lock().unwrap().push(format!("{name}, {switch}: NOT VALID: {e}"));
                    }
                    if let Some(out) = &out {
                        let to = out.join(format!("w{worth}")).join(format!("{name}.dxil"));
                        std::fs::write(to, &shader.dxil).expect("a translation written");
                    }
                    said.lock().unwrap().push((name, worth, shader.dxil.len(), LAST_ROWED.get()));
                }
            });
        }
    });
    let mut said = said.into_inner().unwrap();
    said.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let mut lines = String::from("program,worth,bytes,reads,dwords,rows,tests\n");
    for (name, worth, bytes, Rowed { reads, dwords, rows, tests }) in &said {
        lines.push_str(&format!("{name},{worth},{bytes},{reads},{dwords},{rows},{tests}\n"));
    }
    for &n in &worths {
        let of = || said.iter().filter(move |x| x.1 == n);
        let sum = |f: fn(&Rowed) -> u32| of().map(|x| u64::from(f(&x.3))).sum::<u64>();
        println!(
            "w{n}: {} programs of {} bytes, {} with a test; {} reads of {} dwords by {} rows, {} tests",
            of().count(),
            of().map(|x| x.2 as u64).sum::<u64>(),
            of().filter(|x| x.3.tests > 0).count(),
            sum(|r| r.reads),
            sum(|r| r.dwords),
            sum(|r| r.rows),
            sum(|r| r.tests),
        );
    }
    if let Some(out) = &out {
        std::fs::write(out.join("rows.csv"), lines).expect("the lines written");
    }
    let bad = bad.into_inner().unwrap();
    for b in &bad {
        println!("{b}");
    }
    assert!(!names.is_empty(), "no program");
    assert!(bad.is_empty(), "{} translations failed", bad.len());
}

#[cfg(windows)]
mod warp {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::Interface;

    use super::super::buffer_tests::gpu::{buffer, device, run, transition};
    use super::super::host::Host;
    use super::super::{HostShader, SLOT_LIST_BLOCK, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES, lower, validator};
    use super::lote;
    use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
    use crate::{io, ir, resource, structure};

    const END: u32 = 0xBF81_0000;
    const WAIT: u32 = 0xBF8C_0000;
    const LITERAL: u32 = 255;

    /// VOP1 `<op> v<dst>, <src>` (`src` an operand code: 256 + n for v<n>).
    fn vop1(op: u32, dst: u32, src: u32) -> u32 {
        0x7E00_0000 | dst << 17 | op << 9 | src
    }

    /// VOP2 `<op> v<dst>, <src0>, v<src1>`.
    fn vop2(op: u32, dst: u32, src0: u32, src1: u32) -> u32 {
        op << 25 | dst << 17 | src1 << 9 | src0
    }

    /// VOP3 `<op> v<dst>, <src0>, <src1>` with `abs` the operands' absolute-value bits.
    fn vop3(op: u32, dst: u32, src0: u32, src1: u32, abs: u32) -> [u32; 2] {
        [0xD400_0000 | op << 16 | abs << 8 | dst, src0 | src1 << 9]
    }

    /// SOP1 `s_mov_b32 s<dst>, <src>`.
    fn s_mov(dst: u32, src: u32) -> u32 {
        0xBE80_0300 | dst << 16 | src
    }

    /// `s_load_dwordx4 s[dst:dst+3], s[base:base+1], offset`.
    fn load_x4(dst: u32, base: u32, offset: u32) -> [u32; 2] {
        [0xF408_0000 | dst << 6 | base >> 1, 125 << 25 | offset]
    }

    /// MUBUF `<op> v<data>, v<addr>, s[rsrc:rsrc+3], 0` (`offen`: the address is the byte offset).
    fn mubuf(op: u32, data: u32, addr: u32, rsrc: u32, offen: bool) -> [u32; 2] {
        [0xE000_0000 | op << 18 | u32::from(offen) << 12, 0x80 << 24 | (rsrc >> 2) << 16 | data << 8 | addr]
    }

    fn v(n: u32) -> u32 {
        256 + n
    }

    /// A compute program of `code` (one thread): root constants in s0 to s3 and a view
    /// table at s4 whose entry 0 is a raw UAV and entry 1 (dword 8), if `second`, a raw
    /// SRV; translated with the batch's switches `mask`, validated by `dxil.dll`.
    fn translate(code: &[u32], second: bool, mask: u8) -> HostShader {
        let table = |kind, table_offset_dwords| UsedResource {
            kind,
            root: RootType::Table,
            table_offset_dwords,
            lower_bound: 0,
            stride: 0,
            dwords: 4,
            user_data: 4,
            slot: 1,
        };
        let mut used = vec![table(ResourceType::Uav, 0)];
        if second {
            used.push(table(ResourceType::Srv, 8));
        }
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
            vgprs: 16,
            layout: vec![
                RootParam { root: RootType::Constants, table_offset_dwords: 0, sgprs: 4, base_register: 0, user_data: 0, slot: 0 },
                RootParam { root: RootType::Table, table_offset_dwords: 0, sgprs: 1, base_register: 0, user_data: 4, slot: 1 },
            ],
            used,
            io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [1, 1, 1] }),
            code: code.iter().flat_map(|w| w.to_le_bytes()).collect(),
        };
        lower::with_lote_switches(mask, || {
            let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
            let st = structure::structure(&p).expect("structure");
            let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
            let io = io::raise(&p, &native).expect("io::raise");
            let l = lower::lower(&lower::Parts {
                native: &native,
                p: &p,
                st: &st,
                io: &io,
                res: &res,
                inputs: Vec::new(),
                outputs: Vec::new(),
                prims: Vec::new(),
                mesh_stride: 0,
            })
            .expect("lower");
            let shader = HostShader {
                stage: HwStage::Cs,
                dxil: l.dxil,
                user_data: l.user_data,
                static_samplers: Vec::new(),
                samplers: l.samplers,
                root_cbvs: l.root_cbvs,
                root_srvs: l.root_srvs,
                root_uavs: l.root_uavs,
                root_indexed_views: res.root_indexed_views.clone(),
                half_views: l.half_views,
                half_accesses: l.half_accesses,
                lds_meetings: l.lds_meetings,
                constant_reads: l.constant_reads,
                slot_views: l.slot_views,
                promoted_cbvs: l.promoted_cbvs,
                list_block: l.list_block,
            };
            if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
                let mut copy = shader.dxil.clone();
                v.validate(&mut copy).expect("DXIL validation failed");
            }
            shader
        })
    }

    fn warp() -> Host {
        device(true).expect("WARP with SM 6.6")
    }

    /// The legacy product of `v1` and the reciprocal of `|v1| + |v2| + |v3|` (or, with
    /// `squares`, of `v1² + v2² + v3²`), each input clamped to ±2^40 first (bounded, as
    /// the switch needs: a NaN gives -2^40), stored from `v0`.
    fn normal_code(squares: bool) -> Vec<u32> {
        let mut w = vec![s_mov(5, 0x80)];
        w.extend(load_x4(8, 4, 0));
        for i in 0..4 {
            w.push(vop1(0x01, i + 1, i)); // v_mov_b32 v<i+1>, s<i>
        }
        for r in 1..=3 {
            w.extend([vop2(0x10, r, LITERAL, r), (-(2.0f32.powi(40))).to_bits()]); // v_max_f32
            w.extend([vop2(0x0F, r, LITERAL, r), 2.0f32.powi(40).to_bits()]); // v_min_f32
        }
        if squares {
            w.push(vop2(0x08, 5, v(1), 1)); // v_mul_f32 v5, v1, v1
            w.push(vop2(0x1F, 5, v(2), 2)); // v_mac_f32 v5, v2, v2
            w.push(vop2(0x1F, 5, v(3), 3)); // v_mac_f32 v5, v3, v3
        } else {
            w.extend(vop3(0x103, 5, v(1), v(2), 0b011)); // v_add_f32 v5, |v1|, |v2|
            w.extend(vop3(0x103, 5, v(5), v(3), 0b010)); // v_add_f32 v5, v5, |v3|
        }
        w.push(vop1(0x2A, 6, v(5))); // v_rcp_f32 v6, v5
        w.push(vop2(0x07, 0, v(1), 6)); // v_mul_legacy_f32 v0, v1, v6
        w.extend(mubuf(0x1C, 0, 0, 8, false)); // buffer_store_dword v0
        w.push(END);
        w
    }

    #[test]
    fn legacy_denominator_floor_is_bit_exact_on_warp() {
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = warp();
        let values: Vec<u32> = super::SPECIAL
            .iter()
            .copied()
            .chain([0x3E80_0000, 0xC0A0_0000, 0x5380_0001, 0xD400_0000, 0x0040_0000, 0x1E3C_E508, 0x2000_0000])
            .collect();
        let mut cases = Vec::new();
        for &x in &values {
            for &y in &values {
                for &z in values.iter().step_by(3) {
                    cases.push([x, y, z, 0]);
                }
            }
        }
        for squares in [false, true] {
            let code = normal_code(squares);
            let off = translate(&code, false, 0);
            let before = lower::lote_counts()[1];
            let on = translate(&code, false, lote::LEGACY_DENOM_FLOOR);
            let fired = lower::lote_counts()[1] - before;
            assert!(fired >= 1, "squares {squares}: the switch left the guard");
            assert_ne!(off.dxil, on.dxil, "squares {squares}");
            let a = run(&host, &off, &cases, None).expect("off");
            let b = run(&host, &on, &cases, None).expect("on");
            for ((case, a), b) in cases.iter().zip(&a).zip(&b) {
                assert_eq!(a, b, "squares {squares} case {case:#x?}");
            }
            eprintln!("LARP_LEGACY_DENOM_FLOOR squares={squares}: {} cases equal on WARP, {fired} guard(s) narrowed", cases.len());
        }
    }

    /// Reads the dword at console byte `s0` of the raw SRV at table entry 1 and stores it at
    /// byte 0 of the raw UAV at entry 0.
    fn raw_read_code() -> Vec<u32> {
        let mut w = vec![s_mov(5, 0x80)];
        w.extend(load_x4(8, 4, 0));
        w.extend(load_x4(12, 4, 32));
        w.push(vop1(0x01, 1, 0)); // v_mov_b32 v1, s0
        w.push(WAIT);
        w.extend(mubuf(0x0C, 0, 1, 12, true)); // buffer_load_dword v0, v1, s[12:15] offen
        w.push(WAIT);
        w.extend(mubuf(0x1C, 0, 0, 8, false)); // buffer_store_dword v0, s[8:11]
        w.push(END);
        w
    }

    /// Reads `dwords` dwords (2 to 4) from byte `first` on of each of the rows `s0`, `s0 + 1` and
    /// `s0 + 2` (16 bytes each) of the raw SRV at table entry 1, and stores the first plus 2, 4, 8 and
    /// so on times the others at byte 0 of the raw UAV at entry 0. (Three rows: enough for a test of
    /// the view's shift to be worth making whatever `dwords` is.)
    fn rows_read_code(dwords: u32, first: u32) -> Vec<u32> {
        three_reads_code(dwords, [first, first + 16, first + 32])
    }

    /// The same of three reads of `dwords` dwords (1 to 4), from each of `bytes` on of row `s0`.
    fn three_reads_code(dwords: u32, bytes: [u32; 3]) -> Vec<u32> {
        let mut w = vec![s_mov(5, 0x80)];
        w.extend(load_x4(8, 4, 0));
        w.extend(load_x4(12, 4, 32));
        w.push(vop1(0x01, 1, 0)); // v_mov_b32 v1, s0
        w.push(vop2(0x1A, 1, 0x84, 1)); // v_lshlrev_b32 v1, 4, v1
        w.push(WAIT);
        let op = [0x0C, 0x0D, 0x0F, 0x0E][dwords as usize - 1]; // buffer_load_dword, x2, x3, x4
        for (n, byte) in (0..).zip(bytes) {
            // v[4 + dwords * n ..], v1, s[12:15] offen offset:<byte>
            let [word, rest] = mubuf(op, 4 + dwords * n, 1, 12, true);
            w.extend([word | byte, rest]);
        }
        w.push(WAIT);
        for i in 1..3 * dwords {
            w.push(vop2(0x1A, 4 + i, 0x80 + i, 4 + i)); // v_lshlrev_b32 v<4+i>, i, v<4+i>
            w.push(vop2(0x25, 4, v(4 + i), 4)); // v_add_nc_u32 v4, v<4+i>, v4
        }
        w.extend(mubuf(0x1C, 4, 0, 8, false)); // buffer_store_dword v4, s[8:11]
        w.push(END);
        w
    }

    /// The source's dwords: dword `i` is `0xA0000000 + i`.
    const SOURCE_DWORDS: u32 = 1024;
    /// The console view's first byte in the source, by shift: 256 + shift (the host's raw
    /// view begins 16-aligned, at byte 256, `shift` bytes before it).
    fn view_start(shift: u32) -> u32 {
        256 + shift
    }

    /// [`translate`] with the table entries' list words read as root constants
    /// (`LARP_LIST_WORD_ROOT`) or not, `words`, for this thread only.
    fn translate_list_words(code: &[u32], mask: u8, words: bool) -> HostShader {
        lower::TEST_LIST_WORD_ROOT.set(Some(words));
        let shader = std::panic::catch_unwind(|| translate(code, true, mask));
        lower::TEST_LIST_WORD_ROOT.set(None);
        shader.unwrap_or_else(|e| std::panic::resume_unwind(e))
    }

    /// [`raw_read_code`], and one more raw SRV whose table place the program computes: the
    /// entry 1 plus the bytes in s1 (32: entry 2), as they are or, `lane`, taken back from
    /// the first lane of a vector register; the sum of the two dwords read is stored.
    fn computed_place_code(lane: bool) -> Vec<u32> {
        let mut w = vec![s_mov(5, 0x80)];
        w.extend(load_x4(8, 4, 0));
        w.extend(load_x4(12, 4, 32));
        w.push(vop1(0x01, 1, 0)); // v_mov_b32 v1, s0
        let place = if lane {
            w.push(vop1(0x01, 3, 1)); // v_mov_b32 v3, s1
            w.push(vop1(0x02, 2, v(3))); // v_readfirstlane_b32 s2, v3
            2
        } else {
            1
        };
        // s_load_dwordx4 s[16:19], s[4:5], 32 + s<place>
        w.extend([0xF408_0000 | 16 << 6 | 4 >> 1, place << 25 | 32]);
        w.push(WAIT);
        w.extend(mubuf(0x0C, 0, 1, 12, true)); // buffer_load_dword v0, v1, s[12:15] offen
        w.extend(mubuf(0x0C, 2, 1, 16, true)); // buffer_load_dword v2, v1, s[16:19] offen
        w.push(WAIT);
        w.push(vop2(0x25, 0, v(2), 0)); // v_add_nc_u32 v0, v2, v0
        w.extend(mubuf(0x1C, 0, 0, 8, false)); // buffer_store_dword v0, s[8:11]
        w.push(END);
        w
    }

    /// `buffer_load_dword v<data>, s[12:15], <offset>`.
    fn load_at(data: u32, offset: u32) -> [u32; 2] {
        let [first, second] = mubuf(0x0C, data, 0, 12, false);
        [first | offset, second]
    }

    /// The dword at console byte `s0` of the raw SRV at table entry 1; where that one is odd, plus
    /// the dword at byte 16, read in a branch; plus the dword at byte 32, read after it. The sum is
    /// stored at byte 0 of the raw UAV at entry 0.
    fn branch_read_code() -> Vec<u32> {
        let mut w = vec![s_mov(5, 0x80)];
        w.extend(load_x4(8, 4, 0));
        w.extend(load_x4(12, 4, 32));
        w.push(vop1(0x01, 1, 0)); // v_mov_b32 v1, s0
        w.push(WAIT);
        w.extend(mubuf(0x0C, 0, 1, 12, true)); // buffer_load_dword v0, v1, s[12:15] offen
        w.push(WAIT);
        w.push(vop2(0x1B, 2, 0x81, 0)); // v_and_b32 v2, 1, v0
        w.extend(vop3(0xC2, 16, 0x81, v(2), 0)); // v_cmp_eq_u32_e64 s16, 1, v2
        w.push(0xBE80_0000 | 17 << 16 | 0x3C << 8 | 16); // s_and_saveexec_b32 s17, s16
        let skip = w.len();
        w.push(0); // s_cbranch_execz -> join
        w.extend(load_at(2, 16)); // buffer_load_dword v2, s[12:15], 16
        w.push(WAIT);
        w.push(vop2(0x25, 0, v(2), 0)); // v_add_nc_u32 v0, v2, v0
        let join = w.len();
        w[skip] = 0xBF80_0000 | 8 << 16 | (join - skip - 1) as u32;
        w.push(0x8000_0000 | 0x10 << 23 | 126 << 16 | 17 << 8 | 126); // s_or_b32 exec_lo, exec_lo, s17
        w.extend(load_at(3, 32)); // buffer_load_dword v3, s[12:15], 32
        w.push(WAIT);
        w.push(vop2(0x25, 0, v(3), 0)); // v_add_nc_u32 v0, v3, v0
        w.extend(mubuf(0x1C, 0, 0, 8, false)); // buffer_store_dword v0, s[8:11]
        w.push(END);
        w
    }

    /// Where the cases' lists begin in their buffer: the fourth lies across its 64 KiB, its
    /// entry 0 below and entry 1 past them.
    const LISTS_AT: u32 = (1 << 16) - 4 - 3 * 64;

    /// Runs `shader` (of [`raw_read_code`], [`computed_place_code`] or [`branch_read_code`]) for each case
    /// `(shift, offset)`: the table's list names, at entry 1, heap slot `1 + shift / 4`, a raw SRV of the source that
    /// begins `shift` bytes before the console's view; with `packed`, that word carries
    /// the shift in bits 29-30 and `shifts` is the host's table of shifts by slot (both runs: `shifts[slot]`).
    fn run_raw(host: &Host, shader: &HostShader, cases: &[(u32, u32)], packed: bool, shifts: [u32; 5]) -> Vec<u32> {
        let word = |shift: u32| {
            let slot = 1 + shift / 4;
            if packed { slot | (shift / 4) << super::super::SHIFT_IN_WORD_AT } else { slot }
        };
        let cases: Vec<(u32, u32)> = cases.iter().map(|&(shift, offset)| (word(shift), offset)).collect();
        let views = [0, 4, 8, 12].map(|shift| (1 + shift / 4, source_view(false, (view_start(shift) - shift) / 4, 128)));
        run_words(host, shader, &cases, &shifts, &views)
    }

    /// A raw view of the source: `many` dwords of it from dword `first` on; or, by `rows`, one of
    /// structures of 16 bytes: `many` of them from the one at `first` on.
    fn source_view(rows: bool, first: u32, many: u32) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
        D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: if rows { DXGI_FORMAT_UNKNOWN } else { DXGI_FORMAT_R32_TYPELESS },
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV {
                    FirstElement: u64::from(first),
                    NumElements: many,
                    StructureByteStride: if rows { 16 } else { 0 },
                    Flags: if rows { D3D12_BUFFER_SRV_FLAG_NONE } else { D3D12_BUFFER_SRV_FLAG_RAW },
                },
            },
        }
    }

    /// Runs `shader` for each case `(word, s0)`: `word` is what the table's list holds at entry 1.
    /// The heap has the target at slot 0 and `views` of the source at theirs (below 16); `shifts` is
    /// the host's table of shifts by slot.
    fn run_words(
        host: &Host,
        shader: &HostShader,
        cases: &[(u32, u32)],
        shifts: &[u32],
        views: &[(u32, D3D12_SHADER_RESOURCE_VIEW_DESC)],
    ) -> Vec<u32> {
        let source_views = views;
        let (root, pso) = host.compute_pipeline(shader).expect("pipeline");
        let device = &host.device;
        let n = cases.len() as u64;
        // SAFETY: D3D12 calls on live objects; everything outlives the wait below.
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .unwrap();
            let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
            let target = buffer(device, 256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let back = buffer(device, 4 * n, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let zeros = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            let upload = |words: &[u32], bytes: u64| {
                let b = buffer(device, bytes, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                let mut p = std::ptr::null_mut();
                b.Map(0, None, Some(&mut p)).unwrap();
                std::ptr::write_bytes(p.cast::<u8>(), 0, bytes as usize);
                std::ptr::copy_nonoverlapping(words.as_ptr(), p.cast::<u32>(), words.len());
                b.Unmap(0, None);
                b
            };
            let source = upload(&(0..SOURCE_DWORDS).map(|i| 0xA000_0000 + i).collect::<Vec<_>>(), 4 * u64::from(SOURCE_DWORDS));
            // A list of 16 dwords per case: entry 0 the target (slot 0), entry 1 the view.
            let mut list_words = vec![0u32; 16 * cases.len()];
            for (c, &(word, _)) in cases.iter().enumerate() {
                // (entry 2, which only a computed place reaches: the view without a shift)
                list_words[16 * c + 2] = 1;
                list_words[16 * c + 1] = word;
            }
            let mut placed = vec![0u32; LISTS_AT as usize / 4];
            placed.extend(&list_words);
            let lists = upload(&placed, (4 * placed.len() as u64).next_multiple_of(256));
            // A block of list words per case, on 256 bytes (`LARP_LIST_BLOCK`), as
            // `larp-gpu`'s `State::list_block` writes it.
            let block_step = (shader.list_block.len() * 4).next_multiple_of(256).max(256);
            let mut blocks = vec![0u32; block_step / 4 * cases.len()];
            for c in 0..cases.len() {
                for (k, &(slot, entry)) in shader.list_block.iter().enumerate() {
                    assert_eq!(slot, 1);
                    blocks[block_step / 4 * c + k] = list_words[16 * c + entry as usize];
                }
            }
            let blocks = upload(&blocks, (block_step * cases.len()) as u64);
            let block_param = shader.list_block.first().map(|_| {
                assert!(shader.root_cbvs.contains(&SLOT_LIST_BLOCK));
                1 + shader.root_cbvs.iter().filter(|&&r| r < SLOT_LIST_BLOCK).count() as u32
                    + shader.root_srvs.iter().chain(&shader.root_uavs).filter(|&&r| r < SLOT_LIST_BLOCK).count() as u32
            });
            let shift_table = upload(shifts, 1 << 16);
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 16,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .unwrap();
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let cpu = heap.GetCPUDescriptorHandleForHeapStart();
            let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV { FirstElement: 0, NumElements: 64, Flags: D3D12_BUFFER_UAV_FLAG_RAW, ..Default::default() },
                },
            };
            device.CreateUnorderedAccessView(&target, None, Some(&uav), cpu);
            for (slot, view) in source_views {
                assert!((1..16).contains(slot), "slot {slot}");
                let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + *slot as usize * step };
                device.CreateShaderResourceView(&source, Some(view), at);
            }
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            list.SetComputeRootSignature(&root);
            list.SetPipelineState(&pso);
            let mut views: Vec<(u8, u8)> = shader
                .root_cbvs
                .iter()
                .map(|&r| (r, 0))
                .chain(shader.root_srvs.iter().map(|&r| (r, 1)))
                .chain(shader.root_uavs.iter().map(|&r| (r, 2)))
                .collect();
            views.sort_unstable();
            views.dedup();
            let mut scratch = Vec::new();
            for (k, &(slot, kind)) in views.iter().enumerate() {
                let param = 1 + k as u32;
                match kind {
                    0 => list.SetComputeRootConstantBufferView(param, zeros.GetGPUVirtualAddress()),
                    1 if slot == SLOT_TABLES => list.SetComputeRootShaderResourceView(param, lists.GetGPUVirtualAddress()),
                    1 if slot == SLOT_SHIFTS => list.SetComputeRootShaderResourceView(param, shift_table.GetGPUVirtualAddress()),
                    1 if slot == SLOT_STRIDES => list.SetComputeRootShaderResourceView(param, zeros.GetGPUVirtualAddress()),
                    1 => list.SetComputeRootShaderResourceView(param, zeros.GetGPUVirtualAddress()),
                    _ => {
                        let b = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                        list.SetComputeRootUnorderedAccessView(param, b.GetGPUVirtualAddress());
                        scratch.push(b);
                    }
                }
            }
            let dwords = shader.user_data_dwords().max(1) as usize;
            for (i, &(_, offset)) in cases.iter().enumerate() {
                let mut ud = vec![0u32; dwords];
                for u in &shader.user_data {
                    ud[u.index as usize] = match (u.root, u.slot) {
                        // (s1: the bytes a computed place adds, `computed_place_code`)
                        (RootType::Constants, 0) => [offset, 32, 0, 0][u.dword as usize],
                        // The list's byte offset times 8.
                        (RootType::Table, 1) => (LISTS_AT + 64 * i as u32) * 8,
                        (RootType::Other(crate::emit::USER_ZERO), 0) => 0,
                        // (a list word read as a root constant, `LARP_LIST_WORD_ROOT` on by default:
                        // the word this case's list holds at entry `dword / 8`, as the host's bind
                        // gives it, `larp-gpu` `State::list_word`; past the list's words, 0)
                        (RootType::Other(crate::emit::USER_LIST_WORD), _) => {
                            list_words.get(16 * i + (u.dword / 8) as usize).copied().unwrap_or(0)
                        }
                        other => panic!("unexpected user data {other:?}"),
                    };
                }
                list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
                if let Some(param) = block_param {
                    list.SetComputeRootConstantBufferView(param, blocks.GetGPUVirtualAddress() + (block_step * i) as u64);
                }
                list.Dispatch(1, 1, 1);
                list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                list.CopyBufferRegion(&back, 4 * i as u64, &target, 0, 4);
                list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
            }
            list.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.Signal(&fence, 1).unwrap();
            let start = std::time::Instant::now();
            while fence.GetCompletedValue() < 1 {
                device.GetDeviceRemovedReason().unwrap();
                assert!(start.elapsed().as_secs() < 120, "the dispatches did not complete");
                std::thread::yield_now();
            }
            let mut p = std::ptr::null_mut();
            back.Map(0, None, Some(&mut p)).unwrap();
            let out = std::slice::from_raw_parts(p.cast::<u32>(), cases.len()).to_vec();
            back.Unmap(0, None);
            drop(scratch);
            out
        }
    }

    #[test]
    fn inline_shifts_read_the_same_bytes_on_warp() {
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = warp();
        let code = raw_read_code();
        let off = translate(&code, true, 0);
        let before = lower::lote_counts()[0];
        let on = translate(&code, true, lote::INLINE_SHIFTS);
        assert!(lower::lote_counts()[0] > before, "no shift taken from the word");
        assert!(off.root_srvs.contains(&SLOT_SHIFTS), "{:?}", off.root_srvs);
        assert!(!on.root_srvs.contains(&SLOT_SHIFTS), "the table of shifts still read: {:?}", on.root_srvs);
        let mut cases = Vec::new();
        for shift in [0, 4, 8, 12] {
            // In the view, at its end, and offsets whose sum with the shift passes 2^32
            // (outside the console's view and the host's: zero).
            for offset in [0, 4, 8, 12, 16, 60, 252, 400, 0xFFFF_FFFC, 0xFFFF_FFF4, 0xFFFF_FFF0] {
                cases.push((shift, offset));
            }
        }
        let good = [0, 0, 4, 8, 12];
        let wrong = [0, 12, 8, 4, 0];
        let a = run_raw(&host, &off, &cases, false, good);
        let b = run_raw(&host, &on, &cases, true, good);
        let c = run_raw(&host, &on, &cases, true, wrong);
        for (i, &(shift, offset)) in cases.iter().enumerate() {
            let byte = u64::from(view_start(shift)) + u64::from(offset);
            let expected = if offset < 0x8000_0000 && byte < 4 * 128 + u64::from(view_start(shift) - shift) {
                0xA000_0000 + (byte / 4) as u32
            } else {
                a[i]
            };
            assert_eq!(a[i], expected, "off: shift {shift} offset {offset:#x}");
            assert_eq!(b[i], a[i], "on: shift {shift} offset {offset:#x}");
            assert_eq!(c[i], a[i], "on, host table of shifts wrong: shift {shift} offset {offset:#x}");
        }
        eprintln!("LARP_INLINE_SHIFTS: {} cases equal on WARP (shifts 0, 4, 8, 12; t253 not read)", cases.len());
    }

    /// `LARP_RAW_ALIGN`: reads of two, three and four dwords that say what they begin on (16 bytes,
    /// or 8) where the view's shift is 0, and stay as they were where it is not, give the same bytes,
    /// in the view, across its end and past it, with the shift from the host's table or out of the
    /// list's word.
    #[test]
    fn a_read_that_says_it_is_a_row_reads_the_same_bytes_on_warp() {
        use super::super::{raw_align_done, with_raw_align};
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = warp();
        let mut cases = Vec::new();
        for shift in [0, 4, 8, 12] {
            for row in [0, 1, 2, 15, 27, 28, 29, 30, 31, 32, 0x07FF_FFFF, 0x0FFF_FFFD, 0x0FFF_FFFF] {
                cases.push((shift, row));
            }
        }
        let shifts = [0, 0, 4, 8, 12];
        for (dwords, first) in [(4, 0), (4, 8), (3, 0), (3, 8), (2, 0), (2, 8)] {
            let code = rows_read_code(dwords, first);
            for (mask, packed) in [(0, false), (lote::INLINE_SHIFTS, true)] {
                let what = format!("{dwords} dwords from byte {first}, packed {packed}");
                let off = with_raw_align("0", || translate(&code, true, mask));
                let before = raw_align_done();
                let on = with_raw_align("1", || translate(&code, true, mask));
                let made: Vec<u64> = raw_align_done().iter().zip(before).map(|(now, was)| now - was).collect();
                assert!(made[0] > 0 && made[2] > 0 && made[3] > 0, "{what}: no read behind a test of the shift: {made:?}");
                assert!(on.dxil != off.dxil, "{what}: the same program");
                let a = run_raw(&host, &off, &cases, packed, shifts);
                let b = run_raw(&host, &on, &cases, packed, shifts);
                for (i, &(shift, row)) in cases.iter().enumerate() {
                    // (up to here all three reads lie in the view whatever its shift)
                    if row <= 27 {
                        let at = 0xA000_0000u32 + (view_start(shift) + 16 * row + first) / 4;
                        let sum = (0..3 * dwords).fold(0u32, |sum, n| sum.wrapping_add((at + 4 * (n / dwords) + n % dwords) << n));
                        assert_eq!(a[i], sum, "off, {what}: shift {shift} row {row:#x}");
                    }
                    assert_eq!(b[i], a[i], "on, {what}: shift {shift} row {row:#x}");
                }
            }
        }
        eprintln!("LARP_RAW_ALIGN: {} cases of 6 kinds of read equal on WARP (shifts 0, 4, 8, 12, from the table and from the word)", cases.len());
    }

    /// `LARP_ROW_VIEWS`: reads made of whole rows where the list's word names a place in the title's
    /// heap, and left as they were where it names a view of its own, give the same bytes: in the heap,
    /// across its end, past it, and of the records before the first. With `LARP_RAW_ALIGN` too, which
    /// takes the reads after it and has more to say of those left as they were.
    #[test]
    fn reads_of_whole_rows_give_the_same_bytes_on_warp() {
        use super::super::shader::{CONSTANTS_IN_HEAP, CONSTANTS_REACH, SHIFT_IN_WORD_AT, heap_view_slot, row_view_slot};
        use super::super::{LAST_ROWED, bitcode::rows::Rowed, with_raw_align, with_row_views};
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = warp();
        // The title's heap in its two views, which end before the source does; past them a view of
        // its own for each shift.
        let (heap_rows, own) = (SOURCE_DWORDS / 4 - 16, row_view_slot() + 1);
        let mut views =
            vec![(heap_view_slot(), source_view(false, 0, 4 * heap_rows)), (row_view_slot(), source_view(true, 0, heap_rows))];
        let places = [0, 1, 16, heap_rows - 3, heap_rows - 1, heap_rows, (CONSTANTS_REACH / 16) as u32 - 1];
        let mut words = places.map(|row| CONSTANTS_IN_HEAP | row).to_vec();
        for k in 0..4 {
            views.push((own + k, source_view(false, 64, 128)));
            words.push((own + k) | k << SHIFT_IN_WORD_AT);
        }
        let mut cases = Vec::new();
        for word in words {
            for row in [0, 1, 2, 15, 28, 29, 30, 31, 32, 0x07FF_FFFF, 0x0800_0001, 0x0FFF_FFFD, 0x0FFF_FFFE, 0x0FFF_FFFF] {
                cases.push((word, row));
            }
        }
        // (what is read: the dwords of each of three reads, and the byte of the row each begins at; the
        // reads that are left of them when the pass runs, and the rows they lie in)
        let shapes = [
            (4, [0, 16, 32], 3, 3),
            (3, [0, 16, 32], 3, 3),
            (2, [8, 24, 40], 3, 3),
            // Across the ends of rows. (A read that begins before the view is outside it whole, and
            // these offsets may be such: each second row is the read's own.)
            (4, [8, 24, 40], 3, 6),
            (3, [12, 28, 44], 3, 6),
            // Parts of one row: dwords one after the other are one read before the pass sees them
            // (`Module::coalesce_loads`), and from the last to the first they stay three.
            (1, [0, 4, 8], 1, 1),
            (1, [4, 8, 12], 1, 1),
            (1, [8, 4, 0], 3, 1),
            // And of two.
            (2, [4, 8, 12], 3, 2),
        ];
        let forms = [(lote::INLINE_SHIFTS, false), (lote::INLINE_SHIFTS, true), (lote::LIST_BLOCK | lote::INLINE_SHIFTS, false)];
        for (dwords, bytes, reads, rows) in shapes {
            let code = three_reads_code(dwords, bytes);
            for (mask, root) in forms {
                let what = format!("{dwords} dwords from each of bytes {bytes:?} on, switches {mask:#x}, root words {root}");
                let off = with_row_views("0", || translate_list_words(&code, mask, root));
                let by_rows = |align: &str| {
                    LAST_ROWED.set(Rowed::default());
                    let on = with_raw_align(align, || with_row_views("1", || translate_list_words(&code, mask, root)));
                    assert_eq!(LAST_ROWED.get(), Rowed { reads, dwords: 3 * dwords, rows, tests: 1 }, "{what}, align {align}");
                    on
                };
                let (on, both) = (by_rows("0"), by_rows("1"));
                assert!(on.dxil != off.dxil, "{what}: the same program");
                // (whole rows, from their first byte: the ones left as they were have that to say)
                assert!(both.dxil != on.dxil || (dwords, bytes[0]) != (4, 0), "{what}: nothing said of the reads");
                let [a, b, c] = [&off, &on, &both].map(|made| run_words(&host, made, &cases, &[0; 16], &views));
                for (i, &(word, row)) in cases.iter().enumerate() {
                    // The first byte of the source that is read, and where the view ends in it.
                    let (begins, end) = if word & CONSTANTS_IN_HEAP != 0 {
                        (u64::from(word & !CONSTANTS_IN_HEAP) * 16, 16 * u64::from(heap_rows))
                    } else {
                        (u64::from(256 + (word >> SHIFT_IN_WORD_AT) * 4), 256 + 4 * 128)
                    };
                    if row < 0x0800_0000 {
                        let dword = |n: u32| {
                            let at = begins + 16 * u64::from(row) + u64::from(bytes[(n / dwords) as usize] + 4 * (n % dwords));
                            if at < end { 0xA000_0000 + (at / 4) as u32 } else { 0 }
                        };
                        let sum = (0..3 * dwords).fold(0u32, |sum, n| sum.wrapping_add(dword(n) << n));
                        assert_eq!(a[i], sum, "off, {what}: word {word:#x} row {row:#x}");
                    }
                    assert_eq!(b[i], a[i], "on, {what}: word {word:#x} row {row:#x}");
                    assert_eq!(c[i], a[i], "with LARP_RAW_ALIGN, {what}: word {word:#x} row {row:#x}");
                }
            }
        }
        eprintln!("LARP_ROW_VIEWS: {} cases of {} kinds of read equal on WARP", cases.len(), shapes.len());
    }

    /// `LARP_LIST_WORD_ROOT` with `LARP_INLINE_SHIFTS`: the raw view's word read as a root
    /// constant, given by the host as the list holds it (the shift in bits 29-30), reads
    /// the same bytes as both switches off, as the list word alone, and as the shifts
    /// alone; with the host's table of shifts wrong, too (t253 not read).
    #[test]
    fn list_words_as_root_constants_carry_inline_shifts_on_warp() {
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = warp();
        let code = raw_read_code();
        let off = translate_list_words(&code, 0, false);
        let words = translate_list_words(&code, 0, true);
        let both = translate_list_words(&code, lote::INLINE_SHIFTS, true);
        let is_word = |u: &&crate::emit::UserData| u.root == RootType::Other(crate::emit::USER_LIST_WORD);
        for (name, s) in [("list words", &words), ("both", &both)] {
            assert!(s.user_data.iter().filter(is_word).any(|u| u.dword == 8), "{name}: entry 1 not a root constant: {:?}", s.user_data);
        }
        assert!(off.user_data.iter().filter(is_word).next().is_none());
        assert!(words.root_srvs.contains(&SLOT_SHIFTS), "{:?}", words.root_srvs);
        assert!(!both.root_srvs.contains(&SLOT_SHIFTS), "both: the table of shifts still read: {:?}", both.root_srvs);
        let mut cases = Vec::new();
        for shift in [0, 4, 8, 12] {
            for offset in [0, 4, 8, 12, 16, 60, 252, 400, 0xFFFF_FFFC, 0xFFFF_FFF4, 0xFFFF_FFF0] {
                cases.push((shift, offset));
            }
        }
        let good = [0, 0, 4, 8, 12];
        let wrong = [0, 12, 8, 4, 0];
        let a = run_raw(&host, &off, &cases, false, good);
        let b = run_raw(&host, &words, &cases, false, good);
        let c = run_raw(&host, &both, &cases, true, good);
        let d = run_raw(&host, &both, &cases, true, wrong);
        for (i, &(shift, offset)) in cases.iter().enumerate() {
            assert_eq!(b[i], a[i], "list words: shift {shift} offset {offset:#x}");
            assert_eq!(c[i], a[i], "both: shift {shift} offset {offset:#x}");
            assert_eq!(d[i], a[i], "both, host table of shifts wrong: shift {shift} offset {offset:#x}");
        }
        // The word given without its shift (the host before this change) reads other bytes.
        let unpacked = run_raw(&host, &both, &cases, false, good);
        assert!(cases.iter().zip(&unpacked).zip(&a).any(|((&(s, _), u), a)| s != 0 && u != a), "the shift did not matter");
        eprintln!("LARP_LIST_WORD_ROOT + LARP_INLINE_SHIFTS: {} cases equal on WARP (shifts 0, 4, 8, 12)", cases.len());
    }

    /// `LARP_EARLY_READS`: with the reads of a branch and of the code after it taken up to where
    /// the read the branch waits for is, the program gives the same bytes, however far the pass
    /// goes and wherever the list words and the shifts come from.
    #[test]
    fn reads_taken_up_out_of_a_branch_read_the_same_bytes_on_warp() {
        use super::super::bitcode::opt::{EARLY, EARLY_LANES, EARLY_UNIFORM, thread_early_done};
        use super::super::with_early_reads;
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = warp();
        let code = branch_read_code();
        let mut cases = Vec::new();
        for shift in [0, 4, 8, 12] {
            // In the view (an even dword first, or an odd one), and outside it.
            for offset in [0, 4, 8, 60, 252, 0xFFFF_FFFC, 0xFFFF_FFF0] {
                cases.push((shift, offset));
            }
        }
        let good = [0, 0, 4, 8, 12];
        let forms = [
            (0, false),
            (0, true),
            (lote::INLINE_SHIFTS, true),
            (lote::LIST_BLOCK | lote::INLINE_SHIFTS, false),
        ];
        for (mask, words) in forms {
            let packed = mask & lote::INLINE_SHIFTS != 0;
            let off = with_early_reads(0, || translate_list_words(&code, mask, words));
            let want = run_raw(&host, &off, &cases, packed, good);
            let mut odd = 0;
            for (i, &(shift, offset)) in cases.iter().enumerate() {
                if offset >= 256 {
                    continue;
                }
                let dword = |byte: u32| 0xA000_0000 + (view_start(shift) + byte) / 4;
                let first = dword(offset);
                odd += first & 1;
                let inside = if first & 1 == 1 { dword(16) } else { 0 };
                let sum = first.wrapping_add(inside).wrapping_add(dword(32));
                assert_eq!(want[i], sum, "off, {mask} {words}: shift {shift} offset {offset:#x}");
            }
            assert_eq!(odd, 10, "half of the 20 cases go each way");
            for passes in [EARLY, EARLY | EARLY_UNIFORM, EARLY | EARLY_UNIFORM | EARLY_LANES] {
                let before = thread_early_done();
                let on = with_early_reads(passes, || translate_list_words(&code, mask, words));
                let after = thread_early_done();
                let [programs, anyway, guessed, with]: [u64; 4] = std::array::from_fn(|n| after[n] - before[n]);
                eprintln!("LARP_EARLY_READS {passes}, {mask} {words}: {anyway} made anyway, {guessed} guessed, {with} with them");
                assert!(programs > 0, "{passes}, {mask} {words}: nothing went up");
                assert!(anyway > 0 && (guessed > 0) == (passes != EARLY), "{passes}, {mask} {words}: {anyway} {guessed}");
                assert_ne!(on.dxil, off.dxil, "{passes}, {mask} {words}");
                let got = run_raw(&host, &on, &cases, packed, good);
                for (i, case) in cases.iter().enumerate() {
                    assert_eq!(got[i], want[i], "{passes}, {mask} {words}: {case:#x?}");
                }
            }
        }
    }

    /// `LARP_LIST_BLOCK`: the views' words read from the block of constants give the same
    /// bytes as the lists do, alone and with the shifts in the words, wherever the lists lie
    /// (one across the 64 KiB a constant view may show: the block is its own copy, on its
    /// own 256 bytes); neither the lists nor the table of shifts are read.
    #[test]
    fn a_block_of_list_words_reads_the_same_bytes_on_warp() {
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = warp();
        let code = raw_read_code();
        let off = translate_list_words(&code, 0, false);
        let block = translate_list_words(&code, lote::LIST_BLOCK, false);
        let both = translate_list_words(&code, lote::LIST_BLOCK | lote::INLINE_SHIFTS, false);
        assert!(off.list_block.is_empty() && !off.root_cbvs.contains(&SLOT_LIST_BLOCK));
        for (name, s) in [("block", &block), ("both", &both)] {
            let mut entries = s.list_block.clone();
            entries.sort_unstable();
            assert_eq!(entries, [(1, 0), (1, 1)], "{name}");
            assert!(!s.root_srvs.contains(&SLOT_TABLES), "{name}: the lists still read: {:?}", s.root_srvs);
        }
        assert!(!both.root_srvs.contains(&SLOT_SHIFTS), "{:?}", both.root_srvs);
        let mut cases = Vec::new();
        for shift in [0, 4, 8, 12] {
            for offset in [0, 4, 8, 12, 16, 60, 252, 400, 0xFFFF_FFFC, 0xFFFF_FFF4, 0xFFFF_FFF0] {
                cases.push((shift, offset));
            }
        }
        // (the case whose list lies across 64 KiB is one of them)
        assert!((0..cases.len() as u32).any(|i| LISTS_AT + 64 * i < 1 << 16 && LISTS_AT + 64 * i + 4 >= 1 << 16));
        let good = [0, 0, 4, 8, 12];
        let a = run_raw(&host, &off, &cases, false, good);
        let b = run_raw(&host, &block, &cases, false, good);
        let c = run_raw(&host, &both, &cases, true, good);
        for (i, &(shift, offset)) in cases.iter().enumerate() {
            if offset < 256 {
                assert_eq!(a[i], 0xA000_0000 + (view_start(shift) + offset) / 4, "off: shift {shift} offset {offset:#x}");
            }
            assert_eq!(b[i], a[i], "block: shift {shift} offset {offset:#x}");
            assert_eq!(c[i], a[i], "both: shift {shift} offset {offset:#x}");
        }
        eprintln!("LARP_LIST_BLOCK: {} cases equal on WARP, alone and with LARP_INLINE_SHIFTS", cases.len());
    }

    /// A table place the program computes, from a root constant or from a lane, is no word
    /// of the block: it is read from the lists as before, beside the fixed ones, and finds
    /// the same view.
    #[test]
    fn a_computed_table_place_still_reads_the_lists_on_warp() {
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = warp();
        let cases: Vec<(u32, u32)> = [0, 4, 8, 12].into_iter().flat_map(|s| [0, 4, 60, 252].map(|o| (s, o))).collect();
        let good = [0, 0, 4, 8, 12];
        for lane in [false, true] {
            let code = computed_place_code(lane);
            let off = translate_list_words(&code, 0, false);
            let on = translate_list_words(&code, lote::LIST_BLOCK | lote::INLINE_SHIFTS, false);
            let mut entries = on.list_block.clone();
            entries.sort_unstable();
            assert_eq!(entries, [(1, 0), (1, 1)], "lane {lane}: a computed place in the block, or a fixed one out of it");
            assert!(on.root_srvs.contains(&SLOT_TABLES), "lane {lane}: {:?}", on.root_srvs);
            let a = run_raw(&host, &off, &cases, false, good);
            let b = run_raw(&host, &on, &cases, true, good);
            for (i, &(shift, offset)) in cases.iter().enumerate() {
                let read = |shift| 0xA000_0000u32 + (view_start(shift) + offset) / 4;
                assert_eq!(a[i], read(shift).wrapping_add(read(0)), "lane {lane} off: shift {shift} offset {offset:#x}");
                assert_eq!(b[i], a[i], "lane {lane} on: shift {shift} offset {offset:#x}");
            }
        }
    }
}
