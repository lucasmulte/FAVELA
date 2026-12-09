//! Tests of [`super::find`] and of what [`super::plan`] says of the sites it finds.

use super::*;
use crate::Container;

/// Whether the runs print each instruction (`LARP_TEST_TRACE`).
pub(super) fn traced() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_TEST_TRACE").is_some())
}

/// Whether what is found, and what is not, is printed (`LARP_TEST_SHOW`).
pub(super) fn shown() -> bool {
    std::env::var_os("LARP_TEST_SHOW").is_some()
}

/// Every program with a walk among the containers of the folder `LARP_TEST_WALKS` names, with
/// what became of its sites: `cargo test -p larp-shader walks_of_a_folder -- --ignored --nocapture`.
#[test]
#[ignore = "reads the title's shaders from LARP_TEST_WALKS"]
fn walks_of_a_folder() {
    trace_on_host(true);
    let only = std::env::var("LARP_TEST_ONLY").unwrap_or_default();
    let show = shown();
    let dir = std::env::var("LARP_TEST_WALKS").expect("LARP_TEST_WALKS: a folder of containers");
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()).collect();
    files.sort();
    let (mut programs, mut planned, mut sites) = (0, 0, 0);
    for path in files {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(c) = Container::parse(&bytes) else { continue };
        let Ok(native) = crate::emit::translated_program(&c) else { continue };
        let hash = crate::emit::by_hash::hash(&c);
        if !walks(&native.code) || !format!("{hash:016x}").contains(&only) {
            continue;
        }
        programs += 1;
        let start = std::time::Instant::now();
        let said = match crate::spill::build(&native) {
            Err(e) => format!("not built: {e}"),
            Ok(p) => {
                let found = find::find(&p);
                let took = start.elapsed().as_millis();
                if show && let Ok(f) = &found {
                    for s in f {
                        println!("{s:x?}");
                    }
                }
                match found {
                    Err(e) => format!("NOT FOUND ({took} ms): {e}"),
                    Ok(f) => {
                        let n = f.len();
                        match plan(hash, &native, &p) {
                            None => "no walk".into(),
                            Some(Err(e)) => format!("REFUSED ({n} sites, {took} ms): {e}"),
                            Some(Ok(plan)) => {
                                planned += 1;
                                sites += plan.len();
                                let bodies = f.iter().filter(|s| s.body.is_some()).count();
                                format!("ok: {n} sites, {bodies} with a body ({took} ms, {} ms)", start.elapsed().as_millis())
                            }
                        }
                    }
                }
            }
        };
        println!("{hash:016x} {said}");
    }
    println!("{programs} programs with a walk, {planned} planned, {sites} sites");
}

/// Every program with a walk among the containers of `LARP_TEST_WALKS` whose hash holds
/// `LARP_TEST_ONLY`, translated whole with its walks as host queries where the plan lets
/// them be, and with its walks as they are: what each translation says.
#[test]
#[ignore = "reads the title's shaders from LARP_TEST_WALKS"]
fn translations_of_a_folder() {
    let only = std::env::var("LARP_TEST_ONLY").unwrap_or_default();
    let only: Vec<&str> = only.split(',').collect();
    let dir = std::env::var("LARP_TEST_WALKS").expect("LARP_TEST_WALKS: a folder of containers");
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()).collect();
    files.sort();
    for path in files {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(c) = Container::parse(&bytes) else { continue };
        let Ok(native) = crate::emit::translated_program(&c) else { continue };
        let hash = format!("{:016x}", crate::emit::by_hash::hash(&c));
        if !walks(&native.code) || !only.iter().any(|o| hash.contains(o)) {
            continue;
        }
        for on in [true, false] {
            trace_on_host(on);
            let said = match crate::emit::translate(&bytes) {
                Ok(s) => format!("ok, {} bytes of DXIL", s.dxil.len()),
                Err(e) => format!("NOT TRANSLATED: {e}"),
            };
            println!("{hash} {}: {said}", if on { "queries" } else { "walks" });
        }
    }
    trace_on_host(false);
}

/// What a kept translation is told by does not see the marked parts ([`crate::without_marked`]):
/// none is left in a source, and one line of each kind goes where it should.
#[test]
fn marked_parts_come_undone() {
    let source = "a\n//~ ray tracing\nnew\n//~ was\n//    old\n//\n//~ end\nb\n";
    assert_eq!(crate::without_marked(source), "a\n    old\n\nb\n");
    assert_eq!(crate::without_marked("a\r\n//~ ray tracing\r\nnew\r\n//~ end\r\nb\r\n"), "a\r\nb\r\n");
    assert_eq!(crate::without_marked("a\n// b\n"), "a\n// b\n");
    for source in crate::sources() {
        let plain = crate::without_marked(source);
        assert!(plain.lines().all(|l| !l.trim().starts_with("//~ ")), "a mark out of place");
    }
}

/// The node tests are found in a program's words.
#[test]
fn a_walk_is_told_by_its_node_tests() {
    // image_bvh_intersect_ray (MIMG opcode 230: its low 7 bits in 18-24, the high one in bit 0).
    let ray: u32 = 0xF000_0000 | (230 & 127) << 18 | (230 >> 7);
    let nop: u32 = 0xBF80_0000;
    let end: u32 = 0xBF81_0000;
    let code = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    assert!(walks(&code(&[nop, ray, 0, end])));
    assert!(!walks(&code(&[nop, nop, end])));
    // (opcode 229 is another image instruction)
    assert!(!walks(&code(&[(ray & !(127 << 18)) | (229 & 127) << 18, 0, end])));
}

/// The key of a program without a walk does not depend on the rays, and that of one with a walk
/// does: `LARP_TEST_WALKS` as for [`walks_of_a_folder`].
#[test]
#[ignore = "reads the title's shaders from LARP_TEST_WALKS"]
fn keys_of_a_folder() {
    let dir = std::env::var("LARP_TEST_WALKS").expect("LARP_TEST_WALKS: a folder of containers");
    let (mut same, mut apart) = (0, 0);
    for path in std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()) {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        trace_on_host(false);
        let off = crate::emit::rules_for(&bytes);
        trace_on_host(true);
        let on = crate::emit::rules_for(&bytes);
        assert_eq!(off == on, !walker(&bytes), "{}", path.display());
        if off == on { same += 1 } else { apart += 1 }
    }
    println!("{same} keys alike with and without rays, {apart} apart");
}

/// A site of no program, with `pair` as its next one.
fn blank(pair: Option<usize>) -> Site {
    Site {
        entry: 0,
        exit: 0,
        test: 0,
        bottom: None,
        ray: [0; 7],
        view: 0,
        same: 0,
        roots: &[],
        flags: 0,
        mask: 0xFF,
        flags_of: None,
        mask_of: None,
        tmin: Tmin::Const(0.0),
        outputs: &[(1, Meaning::Hit)],
        loads: &[],
        body: None,
        pair,
        facing: None,
        every: false,
    }
}

/// Sites whose hits are read together lead round to the first again, or are refused.
#[test]
fn a_ring_closes() {
    let sites = [blank(Some(2)), blank(None), blank(Some(3)), blank(Some(0))];
    assert_eq!(ring(&sites, 0), Some(vec![0, 2, 3]));
    assert_eq!(ring(&sites, 3), Some(vec![3, 0, 2]));
    assert_eq!(ring(&sites, 1), Some(vec![1]));
    // One that names a site which names none, one past the end, and one led into a ring it is
    // not of.
    assert_eq!(ring(&[blank(Some(1)), blank(None)], 0), None);
    assert_eq!(ring(&[blank(Some(7))], 0), None);
    assert_eq!(ring(&[blank(Some(1)), blank(Some(2)), blank(Some(1))], 0), None);
}

/// A query that commits one facing takes every triangle as a candidate, and only such a query
/// gives the nearest of the others.
#[test]
fn one_facing_is_checked() {
    let others: &[(u8, Meaning)] = &[(1, Meaning::Hit), (2, Meaning::NearestOther)];
    let site = |flags: u32, facing: Option<bool>| Site { flags, facing, outputs: others, ..blank(None) };
    assert!(meanings_check(&site(FORCE_NON_OPAQUE, Some(false))).is_ok());
    assert!(site(FORCE_NON_OPAQUE, Some(false)).full());
    assert!(meanings_check(&site(0, Some(false))).is_err());
    assert!(meanings_check(&site(FORCE_NON_OPAQUE, None)).is_err());
    assert!(!blank(None).full());
    assert!(Site { every: true, ..blank(None) }.full());
}

/// A program of these words (wave32), ended.
fn program(words: &[u32]) -> Program {
    let end: u32 = 0xBF81_0000;
    let code: Vec<u8> = words.iter().chain([&end]).flat_map(|w| w.to_le_bytes()).collect();
    crate::ir::build(&code, false, 64).expect("a program")
}

/// `v_and_b32 v<dst>, 7, v<src>` (VOP2 27, the constant 7 as code 135).
fn and_7(dst: u32, src: u32) -> u32 {
    27 << 25 | dst << 17 | src << 9 | 135
}

/// `v_cmpx_<op> exec_lo, k, v<src>` (VOPC, `k` an inline constant 0 to 64).
fn cmpx(op: u32, k: u32, src: u32) -> u32 {
    0x7C00_0000 | op << 17 | src << 9 | (128 + k)
}

/// A compare of a triangle pointer's kind with a constant holds the same for every kind a
/// triangle has (0 to 3, and the query's 1 and 0 are among them), or it is no kind test.
#[test]
fn a_kind_test_holds_for_every_triangle() {
    // (VOPC: gt_u32 0xD4, eq_u32 0xD2, lt_u32 0xD1; the constant first: `k > kind`...)
    for (op, k, expected) in [(0xD4, 4, Some(true)), (0xD4, 2, None), (0xD2, 6, Some(false)), (0xD1, 9, Some(false)), (0xD1, 1, None)] {
        let p = program(&[and_7(36, 32), cmpx(op, k, 36)]);
        let insts = &p.blocks[0].insts;
        let (and, cmp) = (&insts[0], &insts[1]);
        let pointer = and.read(Reg::V(32)).expect("the pointer read");
        let def: HashMap<Value, (usize, usize)> = [(and.writes[0].1, (0, 0))].into();
        let hits: HashSet<Value> = [pointer].into();
        assert_eq!(kind_test(&p, cmp, &def, &hits), expected, "{op:#x} {k}");
        // (of a value that is no triangle's pointer: no kind test)
        assert_eq!(kind_test(&p, cmp, &def, &HashSet::new()), None);
    }
}

/// A load of the committed hit's of more than one dword is a synthetic instruction that
/// names its field and its registers, and reads the field registers it takes.
#[test]
fn a_load_of_the_hit_says_what_it_reads() {
    let base = Synthetic { kind: Kind::Committed, site: 0x305, spare: 10, fields: 20, load: None };
    for (field, dst, reads, writes) in [
        (Field::Vertex(2), 40u8, vec![22u8, 23, 24], vec![40u8, 41, 42]),
        (Field::ObjectToWorld(1), 50, vec![29, 30, 31, 32], vec![50, 51, 52, 53]),
    ] {
        let s = Synthetic { kind: Kind::Load, load: Some((field, dst)), ..base };
        let back = Synthetic::of(&s.machine(0x120)).expect("a synthetic instruction");
        assert_eq!((back.kind, back.site, back.spare, back.fields, back.load), (s.kind, s.site, s.spare, s.fields, s.load));
        assert_eq!(s.load_reads(), reads.into_iter().map(Reg::V).collect::<Vec<_>>());
        assert_eq!(s.load_writes(), writes.into_iter().map(Reg::V).collect::<Vec<_>>());
    }
    // (the other kinds as they were: six words, no load)
    let back = Synthetic::of(&base.machine(0x40)).expect("a synthetic instruction");
    assert!(back.kind == Kind::Committed && back.load.is_none());
    assert_eq!(base.machine(0x40).words.len(), 6);
    // (a load without its field, or a field on another kind, is none of ours)
    let mut words = Synthetic { kind: Kind::Load, load: Some((Field::Vertex(0), 8)), ..base }.machine(0).words;
    words.truncate(6);
    assert!(Synthetic::of(&Instruction { words, ..base.machine(0) }).is_none());
    let mut words = base.machine(0).words;
    words.extend([0, 8]);
    assert!(Synthetic::of(&Instruction { words, ..base.machine(0) }).is_none());
}

/// The constant words of the host's structures replace their loads as literals, and a corner
/// replaces its load with a synthetic load of the hit's.
#[test]
fn a_field_load_becomes_what_the_query_gives() {
    // global_load_dword v24, v[24:25], off / global_load_dwordx3 v[37:39], v[34:35], off
    let p = program(&[0xDC30_8000, 0x187D_0018, 0xDC3C_8000, 0x257D_0022]);
    let site: &'static Site = Box::leak(Box::new(blank(None)));
    let planned = Planned { ordinal: 0, site, spare: 60, fields: 70, e: 0, x: 0, body: None, vcc: None };
    let offsets: Vec<usize> = p.blocks[0].insts.iter().map(|i| i.machine.offset).collect();
    for (field, name, literal) in
        [(Field::TriangleWord60, "v_mov_b32", Some(0x0404_0404)), (Field::BlasHeader60, "v_mov_b32", Some(0x00FF_FFFF))]
    {
        let mut blocks = p.blocks.clone();
        replace_field(&mut blocks, &planned, offsets[0], field, false, false, 64).expect("replaced");
        let inst = &blocks[0].insts[0];
        assert_eq!(inst.name(), name);
        assert_eq!(inst.writes[0].0, Reg::V(24));
        assert_eq!(inst.machine.words.get(1).copied(), literal);
    }
    let mut blocks = p.blocks.clone();
    replace_field(&mut blocks, &planned, offsets[1], Field::Vertex(1), false, false, 64).expect("replaced");
    let s = Synthetic::of(&blocks[0].insts[1].machine).expect("a synthetic load");
    assert_eq!((s.kind, s.load, s.fields), (Kind::Load, Some((Field::Vertex(1), 37)), 70));
    assert_eq!(s.load_writes(), [Reg::V(37), Reg::V(38), Reg::V(39)]);
    // (a body's corner: the query's candidate gives none)
    let mut blocks = p.blocks.clone();
    assert!(replace_field(&mut blocks, &planned, offsets[1], Field::Vertex(1), true, false, 64).is_err());
}

/// The program of the card's test of the queries ([`probe`]) is DXIL the validator takes,
/// where there is one.
#[test]
fn the_probe_validates() {
    let mut dxil = probe(4096);
    assert!(!dxil.is_empty());
    if let Ok(mut v) = crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()) {
        v.validate(&mut dxil).expect("the probe validates");
    }
}
