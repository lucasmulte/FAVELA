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
    // (`LARP_TEST_WAVE`: the host's widest waves, 32 as on NVIDIA; unset, none is set)
    if let Some(lanes) = std::env::var("LARP_TEST_WAVE").ok().and_then(|v| v.parse().ok()) {
        crate::emit::set_host_max_wave(lanes);
    }
    let dir = std::env::var("LARP_TEST_WALKS").expect("LARP_TEST_WALKS: a folder of containers");
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()).collect();
    files.sort();
    // (each translation validated where `dxil.dll` is)
    let mut validator =
        crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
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
            NOTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&crate::emit::by_hash::hash(&c));
            let said = match crate::emit::translate(&bytes) {
                Ok(s) => {
                    // (with the wave size the host is asked for: 64 on a host of 32-lane waves
                    // is a translation it refuses)
                    let (form, fit, wave) = crate::emit::last_form();
                    let wave = wave.map_or("any".to_string(), |w| w.to_string());
                    let valid = match validator.as_mut() {
                        Some(v) => match v.validate(&mut s.dxil.clone()) {
                            Ok(_) => ", valid".to_string(),
                            Err(e) => format!(", NOT VALID: {e}"),
                        },
                        None => String::new(),
                    };
                    format!("ok, {} bytes of DXIL{valid}, form: {form} [{fit:?}], host wave {wave}", s.dxil.len())
                }
                Err(e) => format!("NOT TRANSLATED: {e}"),
            };
            let noted = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&crate::emit::by_hash::hash(&c)).cloned();
            println!("{hash} {}: {said}{}", if on { "queries" } else { "walks" }, noted.map_or(String::new(), |n| format!(" | {n}")));
        }
    }
    trace_on_host(false);
}

/// The programs of `LARP_TEST_WALKS` whose hash holds one of `LARP_TEST_ONLY`, translated with
/// their walks as host queries as the game does on an NVIDIA card (waves of 32 lanes, native
/// 16-bit floats), each written to the folder `LARP_TEST_OUT` (`HASH.dxil`, and `HASH.ll`, our
/// listing) with its length and BLAKE3 printed: to compare a switch's translations with each
/// other and with an older commit's, byte by byte.
#[test]
#[ignore = "reads the title's shaders from LARP_TEST_WALKS"]
fn queries_of_a_folder_written_out() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name}"));
    let (dir, only, out) = (var("LARP_TEST_WALKS"), var("LARP_TEST_ONLY"), std::path::PathBuf::from(var("LARP_TEST_OUT")));
    std::fs::create_dir_all(&out).expect("the folder to write");
    crate::emit::set_host_max_wave(32);
    crate::emit::set_host_native_fp16(true);
    trace_on_host(true);
    let mut validator =
        crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
    for only in only.split(',') {
        let file = std::fs::read_dir(&dir).expect("the folder").flatten().map(|e| e.path());
        let Some(file) = file.into_iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().contains(only))) else {
            println!("{only}: no container");
            continue;
        };
        let bytes = std::fs::read(&file).expect("the container");
        let hash = crate::emit::by_hash::hash(&Container::parse(&bytes).expect("a container"));
        let start = std::time::Instant::now();
        let (r, got) = crate::emit::with_listing(|| crate::emit::translate(&bytes));
        let noted = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
        let shader = match r {
            Ok(s) => s,
            Err(e) => {
                println!("{hash:016x}: NOT TRANSLATED: {e} | {noted}");
                continue;
            }
        };
        std::fs::write(out.join(format!("{hash:016x}.dxil")), &shader.dxil).expect("written");
        let mut counts = String::new();
        if let Some((text, by_kind, blocks)) = got {
            counts = format!("{} instructions, {blocks} blocks", by_kind.values().sum::<usize>());
            std::fs::write(out.join(format!("{hash:016x}.ll")), text).expect("written");
        }
        let valid = match validator.as_mut().map(|v| v.validate(&mut shader.dxil.clone())) {
            Some(Ok(_)) => "valid".to_string(),
            Some(Err(e)) => format!("NOT VALID: {e}"),
            None => "no validator".to_string(),
        };
        println!(
            "{hash:016x}: {} bytes {} {valid}, {counts}, {} ms | {noted}",
            shader.dxil.len(),
            blake3::hash(&shader.dxil).to_hex(),
            start.elapsed().as_millis()
        );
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

/// FAVELA (23/12, `LARP_RT_WALKS_DECODED`): a literal that looks like a node test is none. The
/// title's G-buffer pixel 74d016634e50b80e begins with a `v_nop` of three words whose last,
/// 0xF399AEB7, passes for `image_bvh_intersect_ray` by the words alone; by its instructions the
/// program has no walk. A node test that is an instruction is one either way.
#[test]
fn a_literal_that_looks_like_a_node_test_is_none_by_the_instructions() {
    let code = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    let end: u32 = 0xBF81_0000;
    // (the three words that program begins with, then the end of a program)
    let looks = code(&[0xD580_E340, 0x03FF_5D75, 0xF399_AEB7, end]);
    let decoded = crate::gfx10::decode(&looks).expect("the v_nop and the end decode");
    assert_eq!(decoded.len(), 2, "one instruction of three words, and the end");
    assert!(walks_in(&looks, false), "by the words alone");
    assert!(!walks_in(&looks, true), "by the instructions");
    let ray: u32 = 0xF000_0000 | (230 & 127) << 18 | (230 >> 7);
    let nop: u32 = 0xBF80_0000;
    for by_instructions in [false, true] {
        assert!(walks_in(&code(&[nop, ray, 0, end]), by_instructions));
        assert!(!walks_in(&code(&[nop, nop, end]), by_instructions));
    }
    // (code that does not decode is taken by its words)
    let short = &code(&[ray, 0])[..7];
    assert!(crate::gfx10::decode(short).is_err());
    assert!(walks_in(short, true) && walks_in(short, false));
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
        view_at: ViewAt::Table,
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
    let base = Synthetic { kind: Kind::Committed, site: 0x305, spare: 10, fields: 20, load: None, regs: None };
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

/// A program of these words for a wave of 64 lanes, ended.
fn program64(words: &[u32]) -> Program {
    let end: u32 = 0xBF81_0000;
    let code: Vec<u8> = words.iter().chain([&end]).flat_map(|w| w.to_le_bytes()).collect();
    crate::ir::build(&code, true, 64).expect("a program")
}

/// SOP1 `<op> s<dst>, <src>` (`src` an operand code).
fn sop1(op: u32, dst: u32, src: u32) -> u32 {
    0xBE80_0000 | dst << 16 | op << 8 | src
}

/// SOP2 `<op> s<dst>, <a>, <b>`.
fn sop2(op: u32, dst: u32, a: u32, b: u32) -> u32 {
    0x8000_0000 | op << 23 | dst << 16 | b << 8 | a
}

/// The machine's runs of a wave64 program's mask instructions: EXEC is the pair, its high
/// dword held at 0 (lanes 32 to 63 are not the machine's); each 64-bit form writes both dwords,
/// a compare's high dword 0; what would set a lane past 31, or leave EXEC unknown, stops.
#[test]
fn a_wave64_machine_keeps_exec_a_pair() {
    use super::run::{Machine, Scene, TITLE, Word, word};
    const EXEC: usize = crate::ir::EXEC as usize;
    const VCC: usize = crate::ir::VCC as usize;
    let unknown = Word { v: 0x5A5A_5A5A, mark: TITLE };
    let p = program64(&[
        sop1(0x24, 2, 0),         // s_and_saveexec_b64 s[2:3], s[0:1]
        sop1(0x3A, 4, 0),         // s_andn2_wrexec_b64 s[4:5], s[0:1]
        sop2(0x13, 6, 0, 0xC1),   // s_xor_b64 s[6:7], s[0:1], -1
        sop2(0x0F, 10, 8, 126),   // s_and_b64 s[10:11], s[8:9], exec
        sop1(0x24, 12, 8),        // s_and_saveexec_b64 s[12:13], s[8:9]
        cmpx(0xD4, 5, 1),         // v_cmpx_gt_u32 exec, 5, v1
        0x7C00_0000 | 0xC4 << 17 | 1 << 9 | (128 + 5), // v_cmp_gt_u32 vcc, 5, v1
        // v_add_co_u32 v2, s[20:21], v1, -1
        0xD70F_0000 | 20 << 8 | 2,
        (256 + 1) | 0xC1 << 9,
        sop1(0x10, 14, 0),        // s_bcnt1_i32_b64 s14, s[0:1]
        sop1(0x14, 15, 0),        // s_ff1_i32_b64 s15, s[0:1]
        sop1(0x04, 126, 0),       // s_mov_b64 exec, s[0:1]
    ]);
    let insts: Vec<&Inst> = p.blocks.iter().flat_map(|b| &b.insts).collect();
    let names: Vec<&str> = insts.iter().map(|i| i.name()).collect();
    assert_eq!(
        names[..12],
        [
            "s_and_saveexec_b64",
            "s_andn2_wrexec_b64",
            "s_xor_b64",
            "s_and_b64",
            "s_and_saveexec_b64",
            "v_cmpx_gt_u32",
            "v_cmp_gt_u32",
            "v_add_co_u32",
            "s_bcnt1_i32_b64",
            "s_ff1_i32_b64",
            "s_mov_b64",
            "s_endpgm",
        ]
    );
    let scene = Scene::default();
    let fresh = || {
        let mut m = Machine::of(true);
        m.s[EXEC] = word(0b1010);
        m.s[0] = word(0b0110);
        m.s[1] = word(0);
        m
    };
    let mut m = fresh();
    assert_eq!(m.s[EXEC + 1], word(0), "a wave64 machine starts with EXEC's high dword 0");
    // The save: the old pair kept, the new one in EXEC, SCC whether a lane is left.
    m.step(insts[0], &scene).expect("s_and_saveexec_b64");
    assert_eq!((m.s[2], m.s[3]), (word(0b1010), word(0)));
    assert_eq!((m.s[EXEC], m.s[EXEC + 1]), (word(0b0010), word(0)));
    assert_eq!(m.scc, word(1));
    // The write: the new pair in both.
    m.step(insts[1], &scene).expect("s_andn2_wrexec_b64");
    assert_eq!((m.s[4], m.s[5], m.s[EXEC], m.s[EXEC + 1]), (word(0b0100), word(0), word(0b0100), word(0)));
    // An inline -1 is sign-extended: both dwords.
    m.step(insts[2], &scene).expect("s_xor_b64");
    assert_eq!((m.s[6], m.s[7]), (word(!0b0110), word(u32::MAX)));
    // Each dword of a bitwise form with its own mark: an unknown high dword leaves the low
    // one known (and ANDed with EXEC's known 0 high dword, is a known 0:
    // [`a_wave64_and_with_a_known_zero_is_zero`]).
    let mut m = fresh();
    (m.s[8], m.s[9]) = (word(0b0011), unknown);
    m.step(insts[3], &scene).expect("s_and_b64");
    assert_eq!((m.s[10], m.s[11]), (word(0b0010), word(0)));
    // ... but EXEC made from it stops the run.
    let stop = m.step(insts[4], &scene).expect_err("EXEC from a value of the title");
    assert!(stop.contains("EXEC from a value of the title"), "{stop}");
    // A compare into EXEC writes its high dword 0, whatever it held.
    let mut m = fresh();
    m.s[EXEC] = word(0b1110);
    for lane in 0..super::run::LANES {
        m.v[1][lane] = word(lane as u32 * 2);
    }
    m.s[EXEC + 1] = unknown;
    m.step(insts[5], &scene).expect("v_cmpx_gt_u32");
    // (5 > 2 * lane: lanes 1 and 2 of 1, 2 and 3)
    assert_eq!((m.s[EXEC], m.s[EXEC + 1]), (word(0b0110), word(0)));
    // And into VCC: the pair.
    (m.s[VCC], m.s[VCC + 1]) = (unknown, unknown);
    m.step(insts[6], &scene).expect("v_cmp_gt_u32");
    assert_eq!((m.s[VCC], m.s[VCC + 1]), (word(0b0110), word(0)));
    // A carry out into a pair: its high dword 0.
    (m.s[20], m.s[21]) = (unknown, unknown);
    m.step(insts[7], &scene).expect("v_add_co_u32");
    assert_eq!((m.s[20], m.s[21]), (word(0b0110), word(0)));
    // Counts of a pair's lanes, and its first lane.
    let mut m = fresh();
    m.s[1] = word(1);
    m.step(insts[8], &scene).expect("s_bcnt1_i32_b64");
    m.step(insts[9], &scene).expect("s_ff1_i32_b64");
    assert_eq!((m.s[14], m.scc, m.s[15]), (word(3), word(1), word(1)));
    // A lane past 31 in EXEC stops the run.
    let stop = m.step(insts[10], &scene).expect_err("lanes past 31");
    assert!(stop.contains("lanes past the 32"), "{stop}");
    // A wave32 machine has none of the wave64 forms (as before).
    let mut m = Machine::new();
    assert!(m.step(insts[0], &scene).is_err());
    assert!(m.step(insts[2], &scene).is_err());
}

/// A wave64 program's branches on EXEC and VCC test the pair: a lane set in the high dword
/// is a lane, an unknown high dword stops the run. A wave32 program's test the low dword.
#[test]
fn a_wave64_branch_tests_both_dwords() {
    use super::run::{Machine, Scene, TITLE, Word, word};
    const EXEC: usize = crate::ir::EXEC as usize;
    const VCC: usize = crate::ir::VCC as usize;
    // s_cbranch_<op> to 8; at 4 s_mov_b32 s30, 1; at 8 the end
    for (op, reg) in [(8, EXEC), (6, VCC)] {
        let words = [0xBF80_0000 | op << 16 | 1, sop1(0x03, 30, 129)];
        for wave64 in [false, true] {
            let p = if wave64 { program64(&words) } else { program(&words) };
            let [start, not_taken, end] = [0, 4, 8].map(|o| block_at(&p, o).expect("a block"));
            // (whether the branch is taken, and how the run ended)
            let taken = |lo: Word, hi: Word| {
                let mut m = Machine::of(wave64);
                m.s[EXEC] = word(1);
                (m.s[reg], m.s[reg + 1]) = (lo, hi);
                let (mut steps, mut on) = (100, false);
                let r = m.run(&p, &Scene::default(), (start, 0), end, None, &mut steps, &mut |_, at| on |= at.0 == not_taken);
                (!on, r.map(|_| ()).map_err(|s| s.why))
            };
            assert_eq!(taken(word(0), word(0)), (true, Ok(())), "{op} {wave64}");
            assert_eq!(taken(word(4), word(0)), (false, Ok(())), "{op} {wave64}");
            // The high dword: a lane of a wave64 program's (one past 31 in EXEC stops the run
            // at its next instruction); of a wave32 program's, nothing.
            let (high, ended) = taken(word(0), word(1));
            assert_eq!(high, !wave64, "{op} {wave64}");
            assert_eq!(ended.is_err(), wave64 && reg == EXEC, "{op} {wave64} {ended:?}");
            let unknown = taken(word(0), Word { v: 0, mark: TITLE });
            if wave64 {
                assert!(unknown.1.is_err_and(|s| s.contains("value of the title")), "{op}");
            } else {
                assert_eq!(unknown, (true, Ok(())), "{op}");
            }
        }
    }
}

/// EXEC at X of a wave64 program's walk: a pair the 64-bit forms carry (a save of EXEC, a copy
/// back), not one written by halves.
#[test]
fn a_wave64_walk_keeps_exec_by_pairs() {
    // at 4 (E): s_mov_b64 s[0:1], exec; s_and_saveexec_b64 s[2:3], s[4:5]; <between>;
    // <back>; s_cbranch_scc1 4; at X: s_mov_b32 s30, 1
    let walk = |between: u32, back: u32| {
        let first = sop1(0x03, 29, 129);
        let p = program64(&[first, sop1(0x04, 0, 126), sop1(0x24, 2, 4), between, back, 0xBF85_FFFB, sop1(0x03, 30, 129)]);
        let (e, x) = (block_at(&p, 4).expect("E"), block_at(&p, 24).expect("X"));
        let w: Vec<bool> = (0..p.blocks.len()).map(|b| b == e).collect();
        exec_kept(&p, &w, e, x)
    };
    let nothing = sop1(0x03, 31, 129);
    // (EXEC back from the saved pair, or from the copy)
    assert!(walk(nothing, sop1(0x04, 126, 2)));
    assert!(walk(nothing, sop1(0x04, 126, 0)));
    // (only its low dword back; the pair's high dword written over; another pair)
    assert!(!walk(nothing, sop1(0x03, 126, 2)));
    assert!(!walk(sop1(0x03, 3, 129), sop1(0x04, 126, 2)));
    assert!(!walk(nothing, sop1(0x04, 126, 4)));
}

/// A wave64 program's AND of a pair with a known 0 dword is a known 0 there, whatever the other
/// operand's dword holds, and so is an ANDN2 whose first operand's dword is a known 0; an ANDN2
/// by a known 0, or an OR with one, is not.
#[test]
fn a_wave64_and_with_a_known_zero_is_zero() {
    use super::run::{Machine, Scene, TITLE, Word, word};
    const EXEC: usize = crate::ir::EXEC as usize;
    let unknown = Word { v: 0x5A5A_5A5A, mark: TITLE };
    let p = program64(&[
        sop2(0x0F, 126, 126, 8), // s_and_b64 exec, exec, s[8:9]
        sop2(0x0F, 10, 8, 0),    // s_and_b64 s[10:11], s[8:9], s[0:1]
        sop2(0x15, 12, 0, 8),    // s_andn2_b64 s[12:13], s[0:1], s[8:9]
        sop2(0x15, 14, 8, 0),    // s_andn2_b64 s[14:15], s[8:9], s[0:1]
        sop2(0x11, 16, 8, 0),    // s_or_b64 s[16:17], s[8:9], s[0:1]
    ]);
    let insts: Vec<&Inst> = p.blocks.iter().flat_map(|b| &b.insts).collect();
    let names: Vec<&str> = insts.iter().map(|i| i.name()).collect();
    assert_eq!(names[..5], ["s_and_b64", "s_and_b64", "s_andn2_b64", "s_andn2_b64", "s_or_b64"]);
    let scene = Scene::default();
    let mut m = Machine::of(true);
    m.s[EXEC] = word(0b1010);
    (m.s[0], m.s[1]) = (word(0b0110), word(0));
    (m.s[8], m.s[9]) = (word(0b0011), unknown);
    // EXEC's high dword, a known 0, ANDed with an unknown one: still a known 0, the run goes on.
    m.step(insts[0], &scene).expect("s_and_b64 exec, exec, s[8:9]");
    assert_eq!((m.s[EXEC], m.s[EXEC + 1], m.scc), (word(0b0010), word(0), word(1)));
    // An AND with a known 0 on either side, an ANDN2 of a known 0: known 0s.
    m.step(insts[1], &scene).expect("s_and_b64");
    assert_eq!((m.s[10], m.s[11]), (word(0b0010), word(0)));
    m.step(insts[2], &scene).expect("s_andn2_b64");
    assert_eq!((m.s[12], m.s[13]), (word(0b0100), word(0)));
    // An ANDN2 of an unknown dword by a known 0, and an OR with one: the title's.
    m.step(insts[3], &scene).expect("s_andn2_b64");
    assert_eq!(m.s[14], word(0b0001));
    assert_eq!(m.s[15].mark, TITLE);
    m.step(insts[4], &scene).expect("s_or_b64");
    assert_eq!(m.s[16], word(0b0111));
    assert_eq!(m.s[17].mark, TITLE);
}

/// X's first instruction setting EXEC from a register: in a wave64 program a copy of a pair
/// (`s_mov_b64 exec, s[k:k+1]`), not a copy of one dword, and not one that reads EXEC's high
/// dword.
#[test]
fn a_wave64_exit_sets_exec_from_a_pair() {
    // at 4 (E): s_mov_b64 exec, s[4:5] (EXEC as E had it is lost); s_cbranch_scc1 4;
    // at 12 (X): <first>
    let kept = |first: u32, reads_high: bool| {
        let mut p = program64(&[sop1(0x03, 29, 129), sop1(0x04, 126, 4), 0xBF85_FFFE, first]);
        let (e, x) = (block_at(&p, 4).expect("E"), block_at(&p, 12).expect("X"));
        if reads_high {
            p.blocks[x].insts[0].reads.push((Reg::S(crate::ir::EXEC + 1), crate::ir::NONE));
        }
        let w: Vec<bool> = (0..p.blocks.len()).map(|b| b == e).collect();
        exec_kept(&p, &w, e, x)
    };
    assert!(kept(sop1(0x04, 126, 8), false));
    // (a copy of one dword; a copy that reads EXEC's high dword; no write of EXEC)
    assert!(!kept(sop1(0x03, 126, 8), false));
    assert!(!kept(sop1(0x04, 126, 8), true));
    assert!(!kept(sop1(0x03, 30, 129), false));
}

/// A lane read whose lane is the first of a mask ANDed with EXEC reads a lane in EXEC: in a
/// wave64 program by the pair's 64-bit forms too, unless EXEC's high dword is written between;
/// in a wave32 program by the 32-bit forms only (the high dword of the EXEC pair is no lane's
/// there).
#[test]
fn a_wave64_lane_read_of_the_first_running_lane() {
    // v_readlane_b32 s7, v1, s6 (VOP3 0x360)
    let read = [0xD760_0000 | 7, (256 + 1) | 6 << 9];
    // s_and_b64 s[2:3], exec, s[4:5]; s_ff1_i32_b64 s6, s[2:3]
    let (and64, ff1_64) = (sop2(0x0F, 2, 126, 4), sop1(0x14, 6, 2));
    // s_and_b32 s2, exec, s4; s_ff1_i32_b32 s6, s2
    let (and32, ff1_32) = (sop2(0x0E, 2, 126, 4), sop1(0x13, 6, 2));
    let running = |p: &Program| {
        let block = &p.blocks[0];
        let i = block.insts.iter().position(|i| i.name() == "v_readlane_b32").expect("the read");
        reads_running(p.wave64, block, i)
    };
    assert!(running(&program64(&[and64, ff1_64, read[0], read[1]])));
    assert!(!running(&program(&[and64, ff1_64, read[0], read[1]])));
    assert!(running(&program(&[and32, ff1_32, read[0], read[1]])));
    // (s_mov_b32 exec_hi, 1 between; a pair ANDed with another than EXEC)
    assert!(!running(&program64(&[and64, sop1(0x03, 127, 129), ff1_64, read[0], read[1]])));
    assert!(!running(&program64(&[sop2(0x0F, 2, 8, 4), ff1_64, read[0], read[1]])));
}

/// The high dword of a wave64 program's EXEC is what the runs hold at 0 ([`find`]); a wave32
/// program has none.
#[test]
fn a_wave64_exec_high_dword_is_held() {
    let words = [sop1(0x03, 30, 129)];
    let high = Reg::S(crate::ir::EXEC + 1);
    assert!(super::find::exec_high(&program64(&words), high));
    assert!(!super::find::exec_high(&program(&words), high));
    assert!(!super::find::exec_high(&program64(&words), Reg::S(crate::ir::EXEC)));
}

/// [`crate::emit::widen`] never takes a host ray query's loop head wave-wide: of the blocks it
/// would widen, the one with the query's proceed step is left out, whatever else they hold.
#[test]
fn widen_leaves_a_query_loop_head_per_lane() {
    // at 0: s_cbranch_scc1 8; at 4: s_mov_b32 s30, 1; at 8: s_mov_b32 s31, 1
    let mut p = program64(&[0xBF85_0001, sop1(0x03, 30, 129), sop1(0x03, 31, 129)]);
    assert!(!crate::emit::holds_queries(&p));
    let (head, other) = (block_at(&p, 0).expect("P"), block_at(&p, 4).expect("a block"));
    let proceed = Synthetic { kind: Kind::Proceed, site: 0, spare: 200, fields: 210, load: None, regs: None };
    p.blocks[head].insts.insert(0, proceed.inst(0, true));
    assert!(crate::emit::holds_queries(&p));
    assert_eq!(crate::emit::widenable(&p, vec![head, other]), vec![other]);
    assert!(crate::emit::widenable(&p, vec![head]).is_empty());
    // (another of the query's instructions does not keep its block per lane)
    let candidate = Synthetic { kind: Kind::Candidate, ..proceed };
    p.blocks[other].insts.insert(0, candidate.inst(4, true));
    assert_eq!(crate::emit::widenable(&p, vec![other, head]), vec![other]);
}

/// A site of our own on a synthetic console compute program of 64 threads, wave64 and a wave32
/// twin of the same words, registered as [`find`] would have found it, so that what comes after
/// (`plan`, `check_all`, `apply`, `loops_kept`, the lowering's forms) is the production path on a
/// host of 32-lane waves. No title code: the program, the rays and the scene are made by hand.
///
/// The program: each lane loads a ray by its console thread id (group * 64 + lane), sets its
/// outputs to sentinels, saves EXEC, runs a walk of one node test in a loop that narrows EXEC,
/// takes EXEC back at X and stores the thread id, the hit (by the committed-status test), the
/// committed t, the barycentrics, the hit kind, one more dword (per variant) and the lane at
/// the thread id. The walk itself never runs anywhere: it is replaced by a host ray query.
mod wave64 {
    use super::super::{Entry, FOUND, Meaning, NOTED, Site, Tmin, ViewAt, plan, trace_on_host};
    use super::{cmpx, sop1, sop2};
    use crate::Container;
    use crate::emit::{Fit, HostShader};

    /// The variants: V1 plain; V2 a first-lane read of the committed t after X (the console
    /// wave's lane, exchanged between the host waves); V3 an LDS write, a barrier and a read of
    /// the partner lane (lane ^ 32, in the other host wave); V4 EXEC patterns in lanes 32 to 63
    /// (40 to 47 off; all of 32 to 63 off; all of 0 to 31 off, by `v_cmpx` of the lane; and the
    /// pattern of [`EXEC_LO`] and [`EXEC_HI`] in both halves, by a compare into an SGPR pair and
    /// `s_and_saveexec_b64`). (EXEC written by its dwords from constants, `s_mov_b32 exec_hi, k`,
    /// does not lower, with the walks or with the queries: "a lane mask whose lanes depend on its
    /// own value is not supported".) V2 again with lanes 0 to 31 off (`FirstLaneLowOff`): the
    /// first running lane is 32, in the second host wave. V1, V2 and V3 again at a site whose
    /// query commits every candidate (`Every*`, [`Site::every`]): over the scene's non-opaque
    /// instances each lane's query takes 0 to 2 candidates, a loop of proceed and commit of its
    /// own in each lane before the exchange's or the shared memory's barriers.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub(super) enum Variant {
        Plain,
        FirstLane,
        Partner,
        HighSome,
        HighOff,
        LowOff,
        ByDwords,
        FirstLaneLowOff,
        Every,
        EveryFirstLane,
        EveryPartner,
    }

    pub(super) const VARIANTS: [Variant; 11] = [
        Variant::Plain,
        Variant::FirstLane,
        Variant::Partner,
        Variant::HighSome,
        Variant::HighOff,
        Variant::LowOff,
        Variant::ByDwords,
        Variant::FirstLaneLowOff,
        Variant::Every,
        Variant::EveryFirstLane,
        Variant::EveryPartner,
    ];

    /// [`Variant::ByDwords`]'s EXEC: lanes 3 and 31 off; of 32 to 63, 36 to 43, 48 to 51 and 60
    /// to 63 off.
    const EXEC_LO: u32 = 0x7FFF_FFF7;
    const EXEC_HI: u32 = 0x0FF0_F00F;

    impl Variant {
        /// Whether console lane `lane` (0 to 63) of a group runs past the variant's EXEC pattern.
        pub(super) fn enabled(self, lane: usize) -> bool {
            match self {
                Variant::HighSome => !(40..48).contains(&lane),
                Variant::HighOff => lane < 32,
                Variant::LowOff | Variant::FirstLaneLowOff => lane >= 32,
                Variant::ByDwords => (u64::from(EXEC_HI) << 32 | u64::from(EXEC_LO)) >> lane & 1 != 0,
                _ => true,
            }
        }

        /// Whether the program reads the first running lane's committed t after X.
        pub(super) fn first_lane(self) -> bool {
            matches!(self, Variant::FirstLane | Variant::FirstLaneLowOff | Variant::EveryFirstLane)
        }

        /// Whether the program reads the partner lane's hit through LDS after X.
        pub(super) fn partner(self) -> bool {
            matches!(self, Variant::Partner | Variant::EveryPartner)
        }

        /// Whether the site's query commits every candidate ([`Site::every`]).
        pub(super) fn every(self) -> bool {
            matches!(self, Variant::Every | Variant::EveryFirstLane | Variant::EveryPartner)
        }

        /// The variant of the same words at a site that commits the opaque hits only.
        fn opaque_twin(self) -> Variant {
            match self {
                Variant::Every => Variant::Plain,
                Variant::EveryFirstLane => Variant::FirstLane,
                Variant::EveryPartner => Variant::Partner,
                v => v,
            }
        }

        /// The first running console lane of a wave of 64.
        pub(super) fn first(self) -> usize {
            (0..64).find(|&l| self.enabled(l)).expect("a lane runs")
        }
    }

    // The registers. v0 the lane, v1 the console thread id, v2 its record's byte (32 a record,
    // and 32 a ray); s[8:11] the rays' view, s[12:15] the records', s[16:19] the structure view.
    const NODE: u8 = 8;
    /// t max, origin x y z, direction x y z (v10 to v16); v17 to v19 the inverse direction.
    const RAY: u8 = 10;
    const RESULT: u8 = 20;
    const HIT: u8 = 24;
    const T: u8 = 25;
    const BARY_I: u8 = 26;
    const BARY_J: u8 = 27;
    const KIND: u8 = 28;
    const EXTRA: u8 = 29;
    const STATUS: u8 = 30;
    const ONE: u8 = 31;
    const OUT: u8 = 40;
    /// The scalar pair EXEC is kept in from before E to X.
    const SAVED: u32 = 30;

    /// The outputs' values at E (t, bary I, bary J, hit kind, the variant's dword), which the
    /// query keeps where it misses.
    pub(super) const SENTINELS: [u32; 5] = [0xC0DE_0001, 0xC0DE_0002, 0xC0DE_0003, 0xC0DE_0004, 0xC0DE_0005];
    /// Dwords of a record, and of a ray.
    pub(super) const RECORD: usize = 8;

    const OUTPUTS: [(u8, Meaning); 5] = [
        (HIT, Meaning::Hit),
        (T, Meaning::CommittedTOrEntry),
        (BARY_I, Meaning::BaryI),
        (BARY_J, Meaning::BaryJ),
        (KIND, Meaning::HitKind),
    ];

    const WAIT: u32 = 0xBF8C_0000; // s_waitcnt 0
    const END: u32 = 0xBF81_0000; // s_endpgm

    /// SOPP `<op> simm16`.
    fn sopp(op: u32, simm: i16) -> u32 {
        0xBF80_0000 | op << 16 | u32::from(simm as u16)
    }

    /// `s_load_dwordx4 s[dst:dst+3], s[base:base+1], offset` (no SGPR offset).
    fn load_x4(dst: u32, base: u32, offset: u32) -> [u32; 2] {
        [0xF408_0000 | dst << 6 | base >> 1, 125 << 25 | offset]
    }

    /// VOP1 `<op> v<dst>, <src>` (`src` an operand code: 256 + n for v<n>).
    fn vop1(op: u32, dst: u8, src: u32) -> u32 {
        0x7E00_0000 | u32::from(dst) << 17 | op << 9 | src
    }

    /// VOP2 `<op> v<dst>, <src0>, v<src1>`.
    fn vop2(op: u32, dst: u8, src0: u32, src1: u8) -> u32 {
        op << 25 | u32::from(dst) << 17 | u32::from(src1) << 9 | src0
    }

    /// VOPC `<op> vcc, <src0>, v<src1>`.
    fn vopc(op: u32, src0: u32, src1: u8) -> u32 {
        0x7C00_0000 | op << 17 | u32::from(src1) << 9 | src0
    }

    /// MUBUF `<op> v<data>, v<addr>, s[rsrc:rsrc+3], 0 offen offset:<offset>`.
    fn mubuf(op: u32, data: u8, addr: u8, rsrc: u32, offset: u32) -> [u32; 2] {
        [0xE000_0000 | op << 18 | 1 << 12 | offset, 0x80 << 24 | (rsrc >> 2) << 16 | u32::from(data) << 8 | u32::from(addr)]
    }

    /// DS `<op> v<vdst>, v<addr>, v<data>` (offset 0).
    fn ds(op: u32, addr: u8, data: u8, vdst: u8) -> [u32; 2] {
        [0xD800_0000 | op << 18, u32::from(vdst) << 24 | u32::from(data) << 8 | u32::from(addr)]
    }

    /// `image_bvh64_intersect_ray v[data:data+3], v[addr:addr+11], s[rsrc:rsrc+3]` (MIMG 231,
    /// dmask 0xF, unorm, r128).
    fn bvh64(data: u8, addr: u8, rsrc: u32) -> [u32; 2] {
        [0xF000_0000 | (231 & 127) << 18 | 231 >> 7 | 0xF << 8 | 1 << 12 | 1 << 15, u32::from(addr) | u32::from(data) << 8 | (rsrc >> 2) << 16]
    }

    /// A variant's program: its words, and the offsets of E (the node test), X and the view load.
    pub(super) struct Words {
        pub words: Vec<u32>,
        pub entry: usize,
        pub exit: usize,
        pub view: usize,
    }

    pub(super) fn words(v: Variant, wave64: bool) -> Words {
        words_tmin(v, wave64, None, false)
    }

    /// The register [`words_tmin`] keeps t min in.
    pub(super) const TMIN: u8 = 35;

    /// The outputs of a site whose walk keeps the hit and its t alone ([`words_tmin`]'s
    /// `lean`): a site without `Committed`, whose query is `rayquery.rs` `ray_query` (not
    /// `full_query`, [`Site::full`]).
    const LEAN: [(u8, Meaning); 2] = [(HIT, Meaning::Hit), (T, Meaning::CommittedTOrEntry)];

    /// [`words`], and with `tmin` a t min in that register: loaded before E (the ray's last
    /// dword, which the program does not otherwise keep: a value the translation cannot know)
    /// and read in the walk by a `v_cmp_le_f32` of it and the candidate's t, at E + 12 (the
    /// triangle test the site names). With `lean`, the walk keeps the hit and its t alone
    /// (no barycentrics, no hit kind: [`LEAN`]'s outputs; after X those registers hold their
    /// values at E). Without `tmin` and `lean`, [`words`]' words.
    pub(super) fn words_tmin(v: Variant, wave64: bool, tmin: Option<u8>, lean: bool) -> Words {
        let mut w: Vec<u32> = Vec::new();
        let at = |w: &Vec<u32>| w.len() * 4;
        w.push(sop1(0x03, 20, 5)); // s_mov_b32 s20, s5 (the group's x)
        w.push(sop1(0x03, 5, 128)); // s_mov_b32 s5, 0 (the table's high address)
        w.extend(load_x4(8, 4, 0)); // the rays' view, at table byte 0
        w.extend(load_x4(12, 4, 32)); // the records', at byte 32
        let view = at(&w);
        w.extend(load_x4(16, 4, 64)); // the structure view, at byte 64
        match v {
            Variant::HighSome => {
                w.push(vop2(0x16, 3, 131, 0)); // v_lshrrev_b32 v3, 3, v0
                w.push(cmpx(0xD5, 5, 3)); // v_cmpx_ne_u32 exec, 5, v3 (lanes 40 to 47 off)
            }
            Variant::HighOff => w.push(cmpx(0xD4, 32, 0)), // v_cmpx_gt_u32 exec, 32, v0
            Variant::LowOff | Variant::FirstLaneLowOff => w.push(cmpx(0xD3, 32, 0)), // v_cmpx_le_u32 exec, 32, v0
            Variant::ByDwords => {
                // Each lane its bit of the pattern: v3 = (v0 < 32 ? EXEC_LO : EXEC_HI) >> (v0 & 31) & 1.
                w.extend([vop1(0x01, 6, 255), EXEC_LO]); // v_mov_b32 v6, EXEC_LO
                w.push(vopc(0xC4, 160, 0)); // v_cmp_gt_u32 vcc, 32, v0
                w.extend([vop2(0x01, 4, 255, 6), EXEC_HI]); // v_cndmask_b32 v4, EXEC_HI, v6, vcc
                w.push(vop2(0x1B, 7, 159, 0)); // v_and_b32 v7, 31, v0
                w.push(vop2(0x16, 3, 256 + 7, 4)); // v_lshrrev_b32 v3, v7, v4
                w.push(vop2(0x1B, 3, 129, 3)); // v_and_b32 v3, 1, v3
                // v_cmp_ne_u32 s[34:35], 0, v3 (VOP3; s34 in wave32): a lane mask, its high
                // dword lanes 32 to 63; then s_and_saveexec_b64 s[36:37], s[34:35]
                // (s_and_saveexec_b32 s36, s34).
                w.extend([0xD400_0000 | 0xC5 << 16 | 34, 128 | (256 + 3) << 9]);
                w.push(if wave64 { sop1(0x24, 36, 34) } else { sop1(0x3C, 36, 34) });
            }
            _ => {}
        }
        w.push(sop2(0x1E, 21, 20, 134)); // s_lshl_b32 s21, s20, 6
        w.push(vop2(0x25, 1, 21, 0)); // v_add_nc_u32 v1, s21, v0
        w.push(vop2(0x1A, 2, 133, 1)); // v_lshlrev_b32 v2, 5, v1
        w.push(WAIT);
        w.extend(mubuf(0x0E, RAY, 2, 8, 0)); // buffer_load_dwordx4 v[10:13]: t max, origin
        w.extend(mubuf(0x0E, RAY + 4, 2, 8, 16)); // buffer_load_dwordx4 v[14:17]: direction
        w.push(WAIT);
        for k in 0..3 {
            w.push(vop1(0x2A, RAY + 7 + k, 256 + u32::from(RAY + 4 + k))); // v_rcp_f32
        }
        // The node from the structure view (v_mov_b32 v8, s16; v_mov_b32 v9, s17).
        w.push(vop1(0x01, NODE, 16));
        w.push(vop1(0x01, NODE + 1, 17));
        // The outputs' values at E.
        w.push(vop1(0x01, HIT, 128));
        for (k, s) in SENTINELS.into_iter().enumerate() {
            w.push(vop1(0x01, T + k as u8, 255));
            w.push(s);
        }
        w.push(vop1(0x01, ONE, 129));
        if let Some(r) = tmin {
            w.extend(mubuf(0x0C, r, 2, 8, 28)); // buffer_load_dword v<r>: the ray's dword 7
            w.push(WAIT);
        }
        // EXEC kept: s_mov_b64 s[30:31], exec (s_mov_b32 s30, exec_lo).
        w.push(if wave64 { sop1(0x04, SAVED, 126) } else { sop1(0x03, SAVED, 126) });
        // E: the walk, a loop of one node test.
        let entry = at(&w);
        w.extend(bvh64(RESULT, NODE, 16));
        w.push(WAIT);
        if let Some(r) = tmin {
            w.push(vopc(0x03, 256 + u32::from(r), RESULT + 1)); // v_cmp_le_f32 vcc, v<r>, v21
        }
        for (dst, src) in [(HIT, 0), (T, 1), (BARY_I, 2), (BARY_J, 3), (KIND, 0), (NODE, 0), (NODE + 1, 1)] {
            if lean && matches!(dst, BARY_I | BARY_J | KIND) {
                continue;
            }
            w.push(vop1(0x01, dst, 256 + u32::from(RESULT + src)));
        }
        w.push(vopc(0xC2, 0xC1, RESULT)); // v_cmp_eq_u32 vcc, -1, v20
        // s_andn2_b64 exec, exec, vcc (s_andn2_b32 exec_lo, exec_lo, vcc_lo)
        w.push(sop2(if wave64 { 0x15 } else { 0x14 }, 126, 126, 106));
        let back = (entry as i64 - at(&w) as i64 - 4) / 4;
        w.push(sopp(9, back as i16)); // s_cbranch_execnz E
        // X: EXEC back.
        let exit = at(&w);
        w.push(if wave64 { sop1(0x04, 126, SAVED) } else { sop1(0x03, 126, SAVED) });
        w.push(vopc(0xC5, 128, HIT)); // v_cmp_ne_u32 vcc, 0, v24 (the committed-status test)
        w.push(vop2(0x01, STATUS, 128, ONE)); // v_cndmask_b32 v30, 0, v31, vcc
        match v {
            _ if v.first_lane() => {
                // s_ff1_i32_b64 s40, exec (b32: exec_lo); v_readlane_b32 s41, v25, s40
                w.push(sop1(if wave64 { 0x14 } else { 0x13 }, 40, 126));
                w.extend([0xD760_0000 | 41, (256 + u32::from(T)) | 40 << 9]);
                w.push(vop1(0x01, EXTRA, 41));
            }
            _ if v.partner() => {
                w.push(vop2(0x1A, 32, 130, 0)); // v_lshlrev_b32 v32, 2, v0
                w.extend(ds(0x0D, 32, STATUS, 0)); // ds_write_b32 v32, v30
                w.push(WAIT);
                w.push(sopp(0x0A, 0)); // s_barrier
                w.push(vop2(0x1D, 33, 160, 0)); // v_xor_b32 v33, 32, v0
                w.push(vop2(0x1A, 33, 130, 33)); // v_lshlrev_b32 v33, 2, v33
                w.extend(ds(0x36, 33, 0, EXTRA)); // ds_read_b32 v29, v33
                w.push(WAIT);
            }
            _ => {}
        }
        for (k, src) in [1, STATUS, T, BARY_I, BARY_J, KIND, EXTRA, 0].into_iter().enumerate() {
            w.push(vop1(0x01, OUT + k as u8, 256 + u32::from(src)));
        }
        w.extend(mubuf(0x1E, OUT, 2, 12, 0)); // buffer_store_dwordx4 v[40:43]
        w.extend(mubuf(0x1E, OUT + 4, 2, 12, 16)); // buffer_store_dwordx4 v[44:47]
        w.push(END);
        Words { words: w, entry, exit, view }
    }

    /// The program's `COMPUTE_PGM_RSRC2`: user SGPRs s0 to s4, the group's x after them (s5), and
    /// for the partner's variants 512 bytes of LDS.
    fn rsrc2(v: Variant) -> u32 {
        5 << 1 | 1 << 7 | u32::from(v.partner()) << 15
    }

    /// A console container of a compute program of `code` (after `page_boundary_input.rs`'s
    /// builder): 64 threads in x, wave64 or wave32, root constants in s0 to s3 and a descriptor
    /// table at s4 holding a raw buffer SRV at dword 0, a raw buffer UAV at dword 8 and the
    /// structure view (an SRV) at dword 16. `pad` zero bytes after the native code's blob, in
    /// the DXIL part: a container of another hash for the same program. With `heap`, the view
    /// heap's address (SM 6.6 dynamic resources) in s5 besides.
    pub(super) fn container(code: &[u32], wave64: bool, rsrc2: u32, vgprs: u16, pad: usize, heap: bool) -> Vec<u8> {
        container_used(code, wave64, rsrc2, vgprs, pad, heap, &USED)
    }

    /// The used resources of [`container`]'s table: kind (0 an SRV, 3 a UAV), dword, size in
    /// dwords.
    const USED: [(u8, u32, u8); 3] = [(0, 0, 4), (3, 8, 4), (0, 16, 4)];

    /// [`container`], its table's used resources `used` ([`USED`] there).
    pub(super) fn container_used(code: &[u32], wave64: bool, rsrc2: u32, vgprs: u16, pad: usize, heap: bool, used: &[(u8, u32, u8)]) -> Vec<u8> {
        let used: Vec<(u8, u32, u8, u32)> = used.iter().map(|&(kind, dword, dwords)| (kind, dword, dwords, 0)).collect();
        container_strides(code, wave64, rsrc2, vgprs, pad, heap, &used)
    }

    /// [`container_used`], each used resource with the bytes of its elements besides.
    fn container_strides(code: &[u32], wave64: bool, rsrc2: u32, vgprs: u16, pad: usize, heap: bool, used: &[(u8, u32, u8, u32)]) -> Vec<u8> {
        fn write_word(bytes: &mut [u8], at: usize, value: u32) {
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        fn write_qword(bytes: &mut [u8], at: usize, value: u64) {
            bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
        }
        const COMPUTE_RECORD: usize = 0x68;
        const STAGE_DATA: usize = COMPUTE_RECORD + 0x54;
        const ROOT_LAYOUT: usize = STAGE_DATA + 0x34;
        let params: &[(u32, u32, u8, u8)] = if heap {
            &[(0, 4, 0, 0), (3, 1, 4, 1), (5, 1, 5, 2)]
        } else {
            &[(0, 4, 0, 0), (3, 1, 4, 1)]
        };
        let used_at = ROOT_LAYOUT + params.len() * 20;
        let code_at = used_at + used.len() * 20;
        let mut payload = vec![0; code_at];
        write_qword(&mut payload, 0, 6);
        for slot in [0x08, 0x10, 0x18, 0x20, 0x28, 0x30, 0x48] {
            write_qword(&mut payload, slot, 0xDEAD_BEEF_DEAD_BEEF);
        }
        write_qword(&mut payload, 0x60, COMPUTE_RECORD as u64);
        write_qword(&mut payload, COMPUTE_RECORD, code_at as u64);
        write_qword(&mut payload, COMPUTE_RECORD + 8, (code.len() * 4) as u64);
        write_word(&mut payload, COMPUTE_RECORD + 0x14, if wave64 { 0 } else { 1 << 5 });
        write_qword(&mut payload, COMPUTE_RECORD + 0x28, ROOT_LAYOUT as u64);
        write_qword(&mut payload, COMPUTE_RECORD + 0x30, used_at as u64);
        write_word(&mut payload, COMPUTE_RECORD + 0x38, params.len() as u32);
        write_word(&mut payload, COMPUTE_RECORD + 0x3c, used.len() as u32);
        write_word(&mut payload, COMPUTE_RECORD + 0x50, u32::from(vgprs));
        write_word(&mut payload, STAGE_DATA + 0x24, rsrc2);
        for (axis, size) in [64, 1, 1].into_iter().enumerate() {
            write_word(&mut payload, STAGE_DATA + 0x28 + 4 * axis, size);
        }
        // The root layout: constants in s0 to s3 (user data 0, root slot 0); a table at s4 (user
        // data 4, root slot 1); the view heap at s5 (user data 5, root slot 2).
        for (k, &(root, sgprs, user_data, slot)) in params.iter().enumerate() {
            let at = ROOT_LAYOUT + 20 * k;
            write_word(&mut payload, at, root);
            write_word(&mut payload, at + 8, sgprs);
            payload[at + 16] = user_data;
            payload[at + 17] = slot;
        }
        // The used resources, all in the table.
        for (k, &(kind, dword, dwords, stride)) in used.iter().enumerate() {
            let at = used_at + 20 * k;
            payload[at] = kind;
            payload[at + 1] = 3;
            write_word(&mut payload, at + 4, dword);
            write_word(&mut payload, at + 12, stride);
            payload[at + 16] = dwords;
            payload[at + 17] = 4;
            payload[at + 18] = 1;
        }
        payload.extend(code.iter().flat_map(|word| word.to_le_bytes()));

        let mut fssm = b"FSSM".to_vec();
        fssm.extend(0x101_u32.to_le_bytes());
        fssm.extend((payload.len() as u64).to_le_bytes());
        fssm.extend(payload);
        let mut compressed = vec![0; zlib_rs::compress_bound(fssm.len())];
        let (packed, status) = zlib_rs::compress_slice(&mut compressed, &fssm, Default::default());
        assert_eq!(status, zlib_rs::ReturnCode::Ok);

        const DXIL_PART: usize = 36;
        const PART_DATA: usize = DXIL_PART + 8;
        const XDAT: usize = PART_DATA + 24;
        const NATIVE_BLOB: usize = XDAT + 24;

        let mut container = vec![0; NATIVE_BLOB];
        container[..4].copy_from_slice(b"DXBC");
        write_word(&mut container, 20, 1);
        write_word(&mut container, 28, 1);
        write_word(&mut container, 32, DXIL_PART as u32);
        container[DXIL_PART..DXIL_PART + 4].copy_from_slice(b"DXIL");
        write_word(&mut container, PART_DATA, 0x50066); // compute, SM 6.6
        container[PART_DATA + 8..PART_DATA + 12].copy_from_slice(b"DXIL");
        write_word(&mut container, PART_DATA + 12, 0x106);
        container[XDAT..XDAT + 4].copy_from_slice(b"XDAT");
        write_word(&mut container, XDAT + 4, 1);
        write_word(&mut container, XDAT + 8, 0x24);
        write_word(&mut container, XDAT + 12, 0x0d); // native code
        write_word(&mut container, XDAT + 16, (NATIVE_BLOB - PART_DATA) as u32);
        write_word(&mut container, XDAT + 20, (24 + packed.len()) as u32);
        container.extend(b"XBCH");
        container.extend(3_u32.to_le_bytes());
        container.extend((packed.len() as u64).to_le_bytes());
        container.extend((fssm.len() as u64).to_le_bytes());
        container.extend_from_slice(packed);
        container.extend(std::iter::repeat_n(0, pad));

        let size = container.len().next_multiple_of(4);
        container.resize(size, 0);
        write_word(&mut container, 24, size as u32);
        write_word(&mut container, DXIL_PART + 4, (size - PART_DATA) as u32);
        write_word(&mut container, PART_DATA + 4, ((size - PART_DATA) / 4) as u32);
        container
    }

    /// A variant's program (wave64, or its wave32 twin), as a container whose site is
    /// registered: its bytes and hash. A site that commits every candidate is on the same
    /// words as its opaque twin's, in a container of another hash (4 bytes of padding).
    pub(super) fn made(v: Variant, wave64: bool) -> (Vec<u8>, u64) {
        let w = words(v.opaque_twin(), wave64);
        let bytes = container(&w.words, wave64, rsrc2(v), 48, if v.every() { 4 } else { 0 }, false);
        let hash = registered(&bytes, &w, Tmin::Const(0.0), v.every(), &OUTPUTS);
        (bytes, hash)
    }

    /// [`Variant::Plain`]'s program at a site of t min `tmin` ([`words_tmin`]: a register's
    /// is [`TMIN`], its test the one at E + 12, whatever `tmin` says), as a container whose site
    /// is registered: its bytes and hash. `pad` as [`container`]'s: another hash for the same
    /// words (one per t min of the same words). With `lean`, the walk and the site of the hit
    /// and its t alone ([`LEAN`]).
    pub(super) fn made_tmin(tmin: Tmin, wave64: bool, pad: usize, lean: bool) -> (Vec<u8>, u64) {
        let reg = matches!(tmin, Tmin::Reg { .. }).then_some(TMIN);
        let w = words_tmin(Variant::Plain, wave64, reg, lean);
        let tmin = if reg.is_some() { Tmin::Reg { reg: TMIN, test: w.entry + 12 } } else { tmin };
        let bytes = container(&w.words, wave64, rsrc2(Variant::Plain), 48, pad, false);
        let hash = registered(&bytes, &w, tmin, false, if lean { &LEAN } else { &OUTPUTS });
        (bytes, hash)
    }

    /// The site of `w` in the container `bytes`, of t min `tmin` and outputs `outputs`,
    /// registered (once): the hash.
    fn registered(bytes: &[u8], w: &Words, tmin: Tmin, every: bool, outputs: &'static [(u8, Meaning)]) -> u64 {
        let c = Container::parse(bytes).expect("the container");
        let hash = crate::emit::by_hash::hash(&c);
        let mut all = FOUND.write().unwrap_or_else(|e| e.into_inner());
        if !all.iter().any(|e| e.hash == hash) {
            let site = Site {
                entry: w.entry,
                exit: w.exit,
                test: w.entry,
                bottom: None,
                ray: [RAY, RAY + 1, RAY + 2, RAY + 3, RAY + 4, RAY + 5, RAY + 6],
                view: w.view,
                same: w.view,
                view_at: ViewAt::Table,
                roots: &[],
                flags: 0,
                mask: 0xFF,
                flags_of: None,
                mask_of: None,
                tmin,
                outputs,
                loads: &[],
                body: None,
                pair: None,
                facing: None,
                every,
            };
            let entry: &'static Entry = Box::leak(Box::new(Entry { hash, sites: vec![site].leak() }));
            all.push(entry);
        }
        hash
    }

    /// Walks replaced by host ray queries for as long as it lives, one at a time, the switch
    /// put back as it was on drop. The switch is global ([`trace_on_host`]): another test that
    /// translates a program with a walk at the same time would see it, so these run best with
    /// `--test-threads=1`. The host's 32-lane waves are this thread's only ([`on_32`]).
    pub(super) struct OnHost32 {
        was: bool,
        _one: std::sync::MutexGuard<'static, ()>,
    }

    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    impl OnHost32 {
        pub(super) fn new() -> Self {
            let one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
            let was = super::super::on_host();
            trace_on_host(true);
            OnHost32 { was, _one: one }
        }
    }

    impl Drop for OnHost32 {
        fn drop(&mut self) {
            trace_on_host(self.was);
        }
    }

    /// For the life of the guard, [`crate::emit::sites::lod_host`] on this thread says `on`;
    /// what it said before comes back after (on a panic too).
    pub(super) struct LodHost(Option<bool>);

    impl LodHost {
        pub(super) fn new(on: bool) -> Self {
            LodHost(crate::emit::sites::TEST_RT_LOD_HOST.with(|c| c.replace(Some(on))))
        }
    }

    impl Drop for LodHost {
        fn drop(&mut self) {
            crate::emit::sites::TEST_RT_LOD_HOST.with(|c| c.set(self.0));
        }
    }

    /// `f` with the lowering's forms for a host of 32-lane waves, on this thread only
    /// ([`crate::emit::lower::with_forced_wave32`]: what `host_uses_wave32` reads besides the
    /// global host wave, which stays as it was).
    pub(super) fn on_32<R>(f: impl FnOnce() -> R) -> R {
        crate::emit::lower::with_forced_wave32(f)
    }

    /// A translation and what was said of it.
    pub(super) struct Translated {
        pub shader: HostShader,
        pub form: &'static str,
        pub fit: Fit,
        pub wave: Option<u32>,
        pub note: String,
    }

    /// The translation of a variant's program ([`OnHost32`] held) on a host of 32-lane waves.
    pub(super) fn translated(v: Variant, wave64: bool) -> Translated {
        let (bytes, hash) = made(v, wave64);
        NOTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&hash);
        let shader = on_32(|| crate::emit::translate(&bytes)).unwrap_or_else(|e| {
            let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
            panic!("{v:?} wave64 {wave64}: not translated: {e} | {note}")
        });
        let (form, fit, wave) = crate::emit::last_form();
        let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
        Translated { shader, form, fit, wave, note }
    }

    /// The DXIL of a site of t min `tmin` ([`made_tmin`]) on a host of 32-lane waves. A `lean`
    /// site's query is `ray_query`'s, another's `full_query`'s ([`Site::full`]).
    fn tmin_dxil(tmin: Tmin, wave64: bool, pad: usize, lean: bool) -> Vec<u8> {
        let (bytes, hash) = made_tmin(tmin, wave64, pad, lean);
        let full = FOUND.read().unwrap_or_else(|e| e.into_inner()).iter().find(|e| e.hash == hash).expect("registered").sites[0].full();
        assert_eq!(full, !lean, "t min {tmin:?} wave64 {wave64} lean {lean}: the query's form");
        NOTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&hash);
        let shader = on_32(|| crate::emit::translate(&bytes)).unwrap_or_else(|e| {
            let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
            panic!("t min {tmin:?} wave64 {wave64}: not translated: {e} | {note}")
        });
        let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
        assert!(note.starts_with("1 sites as host ray queries"), "t min {tmin:?} wave64 {wave64}: {note}");
        shader.dxil
    }

    /// For the life of the guard, [`crate::emit::sites::tmin_clamp_on`] on this thread says
    /// `on`; what it said before comes back after (on a panic too).
    struct TminClampOn(Option<bool>);

    impl TminClampOn {
        fn new(on: bool) -> Self {
            TminClampOn(crate::emit::sites::TEST_RT_TMIN_CLAMP.with(|c| c.replace(Some(on))))
        }
    }

    impl Drop for TminClampOn {
        fn drop(&mut self) {
            crate::emit::sites::TEST_RT_TMIN_CLAMP.with(|c| c.set(self.0));
        }
    }

    /// The DXIL of [`made_tmin`]'s sites before the clamp of t min (dcc4304, the same words, a
    /// host of 32-lane waves; the wave64 and wave32 programs alike): its length and BLAKE3.
    /// These pin the bytes, so a change of the lowering elsewhere moves them too: then capture
    /// them again at that change's parent (with `LARP_RT_TMIN_CLAMP` off), as these were.
    // (recaptured 13/12 for the translator batch: larpcity/larp #5478 passes and the rest)
    const TODAY_PLUS_ZERO: (usize, &str) = (3988, "0c9438629fdf48d3b3c62d5bb18053b38e8f0bb9adf2028de55d07d78ddf45a4");
    const TODAY_REGISTER: (usize, &str) = (4044, "6c57a61acea268aa0753efd082d3c58222a155dbed8fd48b90731f62815e4a83");
    const TODAY_NAN: (usize, &str) = (3968, "c74bc2616c9879830129e7835fc2e0d9df7e04f534b492028989c4d5cbcdc942");
    /// The same of the `lean` sites ([`LEAN`], `ray_query`'s form), captured likewise.
    const TODAY_LEAN_PLUS_ZERO: (usize, &str) = (3728, "df5cd9fe8fa9e41878a785cd9ab0091ce6be19eeda3cb07f978bbb1fb8d740c5");
    const TODAY_LEAN_REGISTER: (usize, &str) = (3784, "0edb9dd3ba29d929a18f56c7ca9d0267f62034fcb20d81e9bb2a23d9d7ea7841");
    /// The same DXIL with the list word read as a root constant (`LARP_LIST_WORD_ROOT`, on by default
    /// since the FAVELA pilha, 17/12): captured 17/12 12:30 (kelvaroq, wt\kel-pilha: pilha 28800bf + the test models) with the root constant on.
    const TODAY_T2_PLUS_ZERO: (usize, &str) = (3824, "a12214bb64882517e5d9604b9f0394075a8f037efcd96765c23f61f3d3eb2cba");
    const TODAY_T2_REGISTER: (usize, &str) = (3880, "1721642a52868cf3483ded9c97e877d1e1861da9c1f9f0785b34975a366c2c1b");
    const TODAY_T2_LEAN_PLUS_ZERO: (usize, &str) = (3560, "4348c0adae7bd479c1b3f3da92ff7eba29ad305c083c60359dd8730cc141e6fc");
    const TODAY_T2_LEAN_REGISTER: (usize, &str) = (3616, "25736270449383d8165b5f2cab9ef0579cbe57e09dfdd376caa87073c1185862");

    /// The pinned DXIL of the sites as the list word root constant leaves them: (+0, register, lean +0,
    /// lean register).
    fn today_set(t2: bool) -> [(usize, &'static str); 4] {
        if t2 {
            [TODAY_T2_PLUS_ZERO, TODAY_T2_REGISTER, TODAY_T2_LEAN_PLUS_ZERO, TODAY_T2_LEAN_REGISTER]
        } else {
            [TODAY_PLUS_ZERO, TODAY_REGISTER, TODAY_LEAN_PLUS_ZERO, TODAY_LEAN_REGISTER]
        }
    }

    /// Holds the list word root constant on or off on this thread ([`crate::emit::lower`]'s
    /// `TEST_LIST_WORD_ROOT`) and gives back the previous choice when dropped.
    struct ListWordRootOn(Option<bool>);
    impl ListWordRootOn {
        fn new(on: bool) -> Self {
            Self(crate::emit::lower::TEST_LIST_WORD_ROOT.with(|c| c.replace(Some(on))))
        }
    }
    impl Drop for ListWordRootOn {
        fn drop(&mut self) {
            crate::emit::lower::TEST_LIST_WORD_ROOT.with(|c| c.set(self.0));
        }
    }

    /// Holds `LARP_RQ_BRANCH` off on this thread (the pinned DXIL was taken without it; it is on by
    /// default in the FAVELA pilha) and gives back the previous choice when dropped.
    struct RqBranchOff(Option<bool>);
    impl RqBranchOff {
        fn new() -> Self {
            Self(crate::emit::lower::TEST_RQ_BRANCH.with(|c| c.replace(Some(false))))
        }
    }
    impl Drop for RqBranchOff {
        fn drop(&mut self) {
            crate::emit::lower::TEST_RQ_BRANCH.with(|c| c.set(self.0));
        }
    }

    fn length_and_hash(d: &[u8]) -> (usize, String) {
        (d.len(), blake3::hash(d).to_hex().to_string())
    }

    /// The candidate's triangle pointer and t in [`leaf_words`]' walk, and its decision register.
    const LEAF_CANDIDATE: u8 = 50;
    const LEAF_T: u8 = 51;
    const LEAF_DECISION: u8 = 52;

    /// A walk with a body as the sun's shadow walks have (wave32): of the records of a buffer of
    /// 88 bytes each (s[24:27], table byte 96) the body reads the words at 4, 0 and `told`, and
    /// takes the triangle, without a texture, where the first word's low three bits are 3 and the
    /// second has not bit 0x20. Its words, and the offsets of the body's first instruction and of
    /// the walk's after it. (The record's index is the lane's here: `rayquery.rs` `leaf_test`
    /// makes its own.) With `told` 84 it is the form that test takes, else another.
    fn leaf_words(told: u32) -> (Words, usize, usize) {
        let at = |w: &Vec<u32>| w.len() * 4;
        // MUBUF `buffer_load_dword v<data>, v<addr>, s[24:27], 0 idxen offset:<offset>`.
        let record = |data: u8, addr: u8, offset: u32| {
            [0xE000_0000 | 0x0C << 18 | 1 << 13 | offset, 0x80 << 24 | (24 >> 2) << 16 | u32::from(data) << 8 | u32::from(addr)]
        };
        let v = |r: u8| 256 + u32::from(r);
        let mut w: Vec<u32> = Vec::new();
        w.push(sop1(0x03, 20, 5)); // s_mov_b32 s20, s5 (the group's x)
        w.push(sop1(0x03, 5, 128)); // s_mov_b32 s5, 0 (the table's high address)
        w.extend(load_x4(8, 4, 0)); // the rays' view
        w.extend(load_x4(12, 4, 32)); // the answers'
        let view = at(&w);
        w.extend(load_x4(16, 4, 64)); // the structure view
        w.extend(load_x4(24, 4, 96)); // the materials' records
        w.push(sop2(0x1E, 21, 20, 134)); // s_lshl_b32 s21, s20, 6
        w.push(vop2(0x25, 1, 21, 0)); // v_add_nc_u32 v1, s21, v0
        w.push(vop2(0x1A, 2, 133, 1)); // v_lshlrev_b32 v2, 5, v1
        w.push(WAIT);
        w.extend(mubuf(0x0E, RAY, 2, 8, 0)); // buffer_load_dwordx4 v[10:13]: t max, origin
        w.extend(mubuf(0x0E, RAY + 4, 2, 8, 16)); // buffer_load_dwordx4 v[14:17]: direction
        w.push(WAIT);
        for k in 0..3 {
            w.push(vop1(0x2A, RAY + 7 + k, v(RAY + 4 + k))); // v_rcp_f32
        }
        w.push(vop1(0x01, NODE, 16));
        w.push(vop1(0x01, NODE + 1, 17));
        w.push(vop1(0x01, HIT, 128));
        for (k, s) in SENTINELS.into_iter().enumerate() {
            w.push(vop1(0x01, T + k as u8, 255));
            w.push(s);
        }
        w.push(vop1(0x01, ONE, 129));
        w.push(sop1(0x03, SAVED, 126)); // s_mov_b32 s30, exec_lo
        // E: the node test; the candidate's pointer and t; then the body, in a block of its own.
        let entry = at(&w);
        w.extend(bvh64(RESULT, NODE, 16));
        w.push(WAIT);
        w.push(vop1(0x01, LEAF_CANDIDATE, v(RESULT)));
        w.push(vop1(0x01, LEAF_T, v(RESULT + 1)));
        w.push(sopp(2, 0)); // s_branch to the next instruction
        // C.
        let c = at(&w);
        w.push(vop1(0x01, 57, 0xC1)); // v_mov_b32 v57, -1
        w.extend(record(53, 0, 4));
        w.extend(record(54, 0, 0));
        w.extend(record(55, 0, told));
        w.push(WAIT);
        w.push(vop2(0x1B, 53, 160, 53)); // v_and_b32 v53, 32, v53
        w.push(vop2(0x1B, 54, 135, 54)); // v_and_b32 v54, 7, v54
        w.push(vop2(0x1B, 55, 128, 55)); // v_and_b32 v55, 0, v55
        w.push(vop2(0x1C, 54, v(53), 54)); // v_or_b32 v54, v53, v54
        w.push(vop2(0x1C, 54, v(55), 54)); // v_or_b32 v54, v55, v54
        w.push(vopc(0xC2, 131, 54)); // v_cmp_eq_u32 vcc, 3, v54
        w.push(vop2(0x01, LEAF_DECISION, 128, 57)); // v_cndmask_b32 v52, 0, v57, vcc
        // J: the candidate committed where the decision is -1.
        let j = at(&w);
        w.push(vopc(0xC2, 0xC1, LEAF_DECISION)); // v_cmp_eq_u32 vcc, -1, v52
        w.push(vop2(0x01, HIT, v(HIT), LEAF_CANDIDATE)); // v_cndmask_b32 v24, v24, v50, vcc
        w.push(vop2(0x01, T, v(T), LEAF_T)); // v_cndmask_b32 v25, v25, v51, vcc
        w.push(vop1(0x01, NODE, v(RESULT)));
        w.push(vop1(0x01, NODE + 1, v(RESULT + 1)));
        w.push(vopc(0xC2, 0xC1, RESULT)); // v_cmp_eq_u32 vcc, -1, v20
        w.push(sop2(0x14, 126, 126, 106)); // s_andn2_b32 exec_lo, exec_lo, vcc_lo
        let back = (entry as i64 - at(&w) as i64 - 4) / 4;
        w.push(sopp(9, back as i16)); // s_cbranch_execnz E
        // X.
        let exit = at(&w);
        w.push(sop1(0x03, 126, SAVED)); // s_mov_b32 exec_lo, s30
        w.push(vopc(0xC5, 128, HIT)); // v_cmp_ne_u32 vcc, 0, v24
        w.push(vop2(0x01, STATUS, 128, ONE)); // v_cndmask_b32 v30, 0, v31, vcc
        for (k, src) in [1, STATUS, T, BARY_I, BARY_J, KIND, EXTRA, 0].into_iter().enumerate() {
            w.push(vop1(0x01, OUT + k as u8, v(src)));
        }
        w.extend(mubuf(0x1E, OUT, 2, 12, 0)); // buffer_store_dwordx4 v[40:43]
        w.extend(mubuf(0x1E, OUT + 4, 2, 12, 16)); // buffer_store_dwordx4 v[44:47]
        w.push(END);
        (Words { words: w, entry, exit, view }, c, j)
    }

    /// [`leaf_words`]' program as a container whose site is registered, its bytes and hash.
    fn made_leaf(told: u32) -> (Vec<u8>, u64) {
        let (w, c, j) = leaf_words(told);
        let used = [(0, 0, 4, 0), (3, 8, 4, 0), (0, 16, 4, 0), (0, 24, 4, 88)];
        let bytes = container_strides(&w.words, false, rsrc2(Variant::Plain), 64, 0, false, &used);
        let hash = crate::emit::by_hash::hash(&Container::parse(&bytes).expect("the container"));
        let mut all = FOUND.write().unwrap_or_else(|e| e.into_inner());
        if !all.iter().any(|e| e.hash == hash) {
            let body = super::super::Body {
                c,
                j,
                decision: LEAF_DECISION,
                commit: super::super::Commit::Eq(u32::MAX),
                candidates: &[(LEAF_CANDIDATE, Meaning::Hit), (LEAF_T, Meaning::T)],
                loads: &[],
                scalars: &[],
                own: &[],
            };
            let site = Site {
                entry: w.entry,
                exit: w.exit,
                test: w.entry,
                bottom: None,
                ray: [RAY, RAY + 1, RAY + 2, RAY + 3, RAY + 4, RAY + 5, RAY + 6],
                view: w.view,
                same: w.view,
                view_at: ViewAt::Table,
                roots: &[],
                flags: 0,
                mask: 0xFF,
                flags_of: None,
                mask_of: None,
                tmin: Tmin::Const(0.0),
                outputs: &LEAN,
                loads: &[],
                body: Some(body),
                pair: None,
                facing: None,
                every: false,
            };
            all.push(Box::leak(Box::new(Entry { hash, sites: vec![site].leak() })));
        }
        (bytes, hash)
    }

    /// The DXIL of [`made_leaf`]'s program on a host of 32-lane waves, its site replaced.
    fn leaf_dxil(told: u32) -> Vec<u8> {
        let (bytes, hash) = made_leaf(told);
        NOTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&hash);
        let shader = on_32(|| crate::emit::translate(&bytes));
        let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
        let shader = shader.unwrap_or_else(|e| panic!("records read at {told}: not translated: {e} | {note}"));
        assert!(note.starts_with("1 sites as host ray queries"), "records read at {told}: {note}");
        shader.dxil
    }

    /// For the life of the guard, `LARP_LEAF_SHADOW` on this thread is off (`None`), or on with
    /// one more program than the title's; what it was before comes back after (on a panic too).
    struct LeafShadow(Option<Option<u64>>);

    impl LeafShadow {
        fn new(on: Option<u64>) -> Self {
            LeafShadow(crate::emit::sites::TEST_LEAF_SHADOW.with(|c| c.replace(Some(on))))
        }
    }

    impl Drop for LeafShadow {
        fn drop(&mut self) {
            crate::emit::sites::TEST_LEAF_SHADOW.with(|c| c.set(self.0));
        }
    }

    /// The DXIL of [`leaf_words`]' programs before there was `LARP_LEAF_SHADOW` (cf3dbd8, a host
    /// of 32-lane waves): the list word root constant, the third word's byte, length and BLAKE3.
    /// They pin the bytes, as [`TODAY_PLUS_ZERO`] does: to be captured again, with the switch
    /// off, when the lowering changes elsewhere.
    const TODAY_LEAVES: [(bool, u32, usize, &str); 4] = [
        (false, 84, 4252, "14a6504cacd056b22e2893b0048f28638c4f12d2ca2dff7c32be3836e431bf7e"),
        (false, 80, 4252, "594834b530318df8af9515bf4f23ada77ffcf1deb3ba65cebaac1f11ebdb1fed"),
        (true, 84, 4044, "7794366d82e9cfd60cd34ef479972ae844ac67d2659c27c03792f6a570c5e3d6"),
        (true, 80, 4044, "2fd4c2d854185f946b3638f9d9c070cdace408dcbad3e511f206fd05c4acd04c"),
    ];

    /// The sun's leaves (`LARP_LEAF_SHADOW`): off, a walk of the sun's form translates to the very
    /// DXIL and key it did before the switch ([`TODAY_LEAVES`]); on, so does a program that is
    /// not listed, and a listed one whose body does not read the records so; a listed one of that
    /// form reads one texture, at the triangles its body took, has a key of its own, and
    /// validates where `dxil.dll` is.
    #[test]
    fn leaf_shadow_leaves_today_s_dxil_with_the_switch_off() {
        let _on = OnHost32::new();
        let _rq = RqBranchOff::new();
        let mut validator =
            crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
        println!("validator: {}", if validator.is_some() { "dxil.dll" } else { "none" });
        for (t2, told, length, blake3) in TODAY_LEAVES {
            let _t2 = ListWordRootOn::new(t2);
            let what = format!("records read at {told}, list word root {t2}");
            let (bytes, hash) = made_leaf(told);
            let with = |on: Option<u64>| {
                let _leaves = LeafShadow::new(on);
                let (dxil, listing) = crate::emit::with_listing(|| leaf_dxil(told));
                let samples = listing.map_or(0, |l| l.0.matches("dx.SampleLevel.").count());
                (dxil, samples, crate::emit::rules_for(&bytes))
            };
            let (off, none, key) = with(None);
            assert_eq!(length_and_hash(&off), (length, blake3.to_string()), "{what}: off");
            assert_eq!(none, 0, "{what}: off");
            let (other, _, other_key) = with(Some(!hash));
            assert_eq!((&other, other_key), (&off, key), "{what}: on, not listed");
            let (on, samples, on_key) = with(Some(hash));
            assert_ne!(on_key, key, "{what}: on, the key");
            println!("{what}: {} -> {} bytes, {samples} texture reads", off.len(), on.len());
            if told != 84 {
                assert_eq!(on, off, "{what}: on, a body of another form");
                continue;
            }
            assert_eq!(samples, 1, "{what}: on");
            assert_ne!(on, off, "{what}: on");
            if let Some(v) = validator.as_mut() {
                v.validate(&mut on.clone()).unwrap_or_else(|e| panic!("{what}, on: not valid: {e}"));
            }
        }
    }

    /// The switch reaches the four programs of the sun's shadows, by hash, and no other.
    #[test]
    fn leaf_shadow_is_of_the_sun_s_programs_alone() {
        let listed = |on: Option<u64>, hash: u64| {
            let _leaves = LeafShadow::new(on);
            crate::emit::sites::leaves_tested(hash)
        };
        let sun = [0x7ec122fc9eedf367, 0x693d1d787d4a22eb, 0xffd9788ba9fec033, 0xfb515ca95d694c18];
        // (a lamp's shadows, which have the test already)
        let lamp = 0x07c93bfb77fecebb;
        for hash in sun {
            assert!(listed(Some(0), hash) && !listed(None, hash), "{hash:016x}");
        }
        assert!(!listed(Some(0), lamp) && !listed(None, lamp));
    }

    /// The clamp of t min (`rayquery.rs` `TminClamp`, larpcity/larp 67f33f4, #3586): with
    /// `LARP_RT_TMIN_CLAMP` off, a site of a register's t min and one of a constant +0 translate
    /// to the very DXIL they did before it ([`TODAY_REGISTER`], [`TODAY_PLUS_ZERO`]), and a
    /// constant -0 or below +0 to a constant +0's; a constant NaN's changes (traced as +0, still
    /// not valid). With it on, the register's changes and the constants' do not. So too the
    /// `lean` sites, whose query is `ray_query`'s ([`TODAY_LEAN_REGISTER`],
    /// [`TODAY_LEAN_PLUS_ZERO`]). Every translation validates where `dxil.dll` is.
    #[test]
    fn tmin_clamp_leaves_today_s_dxil_with_the_switch_off() {
        let _on = OnHost32::new();
        let _rq = RqBranchOff::new();
        let mut validator =
            crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
        println!("validator: {}", if validator.is_some() { "dxil.dll" } else { "none" });
        let mut validate = |d: &[u8], what: &str| {
            if let Some(v) = validator.as_mut() {
                v.validate(&mut d.to_vec()).unwrap_or_else(|e| panic!("{what}: not valid: {e}"));
            }
        };
        let today = |(n, h): (usize, &str)| (n, h.to_string());
        let register = Tmin::Reg { reg: TMIN, test: 0 };
        for (t2, wave64) in [(false, false), (false, true), (true, false), (true, true)] {
            let _t2 = ListWordRootOn::new(t2);
            let [t_plus_zero, t_register, t_lean_plus_zero, t_lean_register] = today_set(t2);
            let at = |what: &str| format!("{what}, wave64 {wave64}, list word root {t2}");
            let off = TminClampOn::new(false);
            let plus_zero = tmin_dxil(Tmin::Const(0.0), wave64, 0, false);
            let reg_off = tmin_dxil(register, wave64, 0, false);
            // (every pinned value at once, to capture them again in one run)
            println!("{}: +0 {:?}, register {:?}, lean +0 {:?}, lean register {:?}", at("today"), length_and_hash(&plus_zero), length_and_hash(&reg_off),
                length_and_hash(&tmin_dxil(Tmin::Const(0.0), wave64, 0, true)), length_and_hash(&tmin_dxil(register, wave64, 0, true)));
            assert_eq!(length_and_hash(&plus_zero), today(t_plus_zero), "{}", at("+0, off"));
            assert_eq!(length_and_hash(&reg_off), today(t_register), "{}", at("a register, off"));
            for (f, pad) in [(-0.0f32, 20), (-1.0, 24), (f32::NEG_INFINITY, 32)] {
                let d = tmin_dxil(Tmin::Const(f), wave64, pad, false);
                assert_eq!(d, plus_zero, "{}", at(&format!("{f}, off: traced as +0")));
            }
            let nan = tmin_dxil(Tmin::Const(f32::NAN), wave64, 28, false);
            assert_ne!(length_and_hash(&nan), today(TODAY_NAN), "{}", at("NaN, off: traced as +0"));
            validate(&nan, &at("NaN"));
            // The query without `Committed` (`ray_query`), the same t mins.
            let lean_zero = tmin_dxil(Tmin::Const(0.0), wave64, 0, true);
            assert_eq!(length_and_hash(&lean_zero), today(t_lean_plus_zero), "{}", at("lean +0, off"));
            assert_ne!(lean_zero, plus_zero, "{}", at("lean +0: another form"));
            let lean_reg_off = tmin_dxil(register, wave64, 0, true);
            assert_eq!(length_and_hash(&lean_reg_off), today(t_lean_register), "{}", at("lean register, off"));
            for (f, pad) in [(-0.0f32, 20), (-1.0, 24), (f32::NEG_INFINITY, 32)] {
                let d = tmin_dxil(Tmin::Const(f), wave64, pad, true);
                assert_eq!(d, lean_zero, "{}", at(&format!("lean {f}, off: traced as +0")));
            }
            let lean_nan = tmin_dxil(Tmin::Const(f32::NAN), wave64, 28, true);
            validate(&lean_nan, &at("lean NaN"));
            drop(off);
            let _clamp = TminClampOn::new(true);
            assert_eq!(tmin_dxil(Tmin::Const(0.0), wave64, 0, false), plus_zero, "{}", at("+0, on"));
            assert_eq!(tmin_dxil(Tmin::Const(-0.0), wave64, 20, false), plus_zero, "{}", at("-0, on"));
            let reg_on = tmin_dxil(register, wave64, 0, false);
            // (the clamp's compares and select: more code)
            assert!(reg_on.len() > reg_off.len(), "{}", at("a register, on: clamped"));
            println!("{}: {} bytes of DXIL off, {} on", at("a register"), reg_off.len(), reg_on.len());
            assert_eq!(tmin_dxil(Tmin::Const(0.0), wave64, 0, true), lean_zero, "{}", at("lean +0, on"));
            assert_eq!(tmin_dxil(Tmin::Const(-0.0), wave64, 20, true), lean_zero, "{}", at("lean -0, on"));
            let lean_reg_on = tmin_dxil(register, wave64, 0, true);
            assert!(lean_reg_on.len() > lean_reg_off.len(), "{}", at("lean register, on: clamped"));
            println!("{}: {} bytes of DXIL off, {} on", at("a lean register"), lean_reg_off.len(), lean_reg_on.len());
            for (d, what) in [
                (&plus_zero, "+0"),
                (&reg_off, "a register, off"),
                (&reg_on, "a register, on"),
                (&lean_zero, "lean +0"),
                (&lean_reg_off, "lean register, off"),
                (&lean_reg_on, "lean register, on"),
            ] {
                validate(d, &at(what));
            }
        }
    }

    /// Each variant's words decode as written: the node test at E, EXEC back at X, the view
    /// load, and the 64-bit forms in the wave64 program only.
    /// `LARP_RQ_BRANCH` (`rayquery.rs`, frente Kelvaroq 16/12): off, the committed query and the
    /// `lean` one translate to the pinned DXIL of the test above; on, the committed one changes (its
    /// state read in a branch of its own) and both validate where `dxil.dll` is.
    #[test]
    fn rq_branch_leaves_today_s_dxil_off_and_validates_on() {
        let _on = OnHost32::new();
        let _clamp = TminClampOn::new(false);
        let mut validator =
            crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
        let today = |(n, h): (usize, &str)| (n, h.to_string());
        for (t2, wave64) in [(false, false), (false, true), (true, false), (true, true)] {
            let _t2 = ListWordRootOn::new(t2);
            let [t_plus_zero, _, t_lean_plus_zero, _] = today_set(t2);
            let at = |what: &str| format!("{what}, wave64 {wave64}, list word root {t2}");
            let prev = crate::emit::lower::TEST_RQ_BRANCH.with(|c| c.replace(Some(false)));
            let full_off = tmin_dxil(Tmin::Const(0.0), wave64, 0, false);
            let lean_off = tmin_dxil(Tmin::Const(0.0), wave64, 0, true);
            crate::emit::lower::TEST_RQ_BRANCH.with(|c| c.set(Some(true)));
            let full_on = tmin_dxil(Tmin::Const(0.0), wave64, 0, false);
            let lean_on = tmin_dxil(Tmin::Const(0.0), wave64, 0, true);
            crate::emit::lower::TEST_RQ_BRANCH.with(|c| c.set(prev));
            assert_eq!(length_and_hash(&full_off), today(t_plus_zero), "{}", at("committed, off"));
            assert_eq!(length_and_hash(&lean_off), today(t_lean_plus_zero), "{}", at("lean, off"));
            assert_ne!(full_on, full_off, "{}", at("committed, on: the reads in a branch"));
            // (the lean query reads only the committed t, and only where its site needs it)
            println!("{}: lean changed {}", at("rq_branch"), lean_on != lean_off);
            println!("{}: committed {} -> {} bytes, lean {} -> {} bytes", at("rq_branch"), full_off.len(), full_on.len(), lean_off.len(), lean_on.len());
            if let Some(v) = validator.as_mut() {
                for (d, what) in [(&full_on, "committed, on"), (&lean_on, "lean, on")] {
                    v.validate(&mut d.to_vec()).unwrap_or_else(|e| panic!("{}: not valid: {e}", at(what)));
                }
            }
        }
    }

    #[test]
    fn wave64_words_are_the_site() {
        for v in VARIANTS {
            for wave64 in [true, false] {
                let w = words(v, wave64);
                let code: Vec<u8> = w.words.iter().flat_map(|x| x.to_le_bytes()).collect();
                let p = crate::ir::build(&code, wave64, 48).expect("a program");
                let name = |o: usize| super::super::inst_at(&p, o).map(|(_, i)| i.name()).unwrap_or("none");
                assert_eq!(name(w.entry), "image_bvh64_intersect_ray", "{v:?} {wave64}");
                assert_eq!(name(w.exit), if wave64 { "s_mov_b64" } else { "s_mov_b32" }, "{v:?} {wave64}");
                assert_eq!(name(w.view), "s_load_dwordx4", "{v:?} {wave64}");
                assert!(super::super::block_at(&p, w.entry).is_some() && super::super::block_at(&p, w.exit).is_some(), "{v:?} {wave64}");
                let names: Vec<&str> = p.blocks.iter().flat_map(|b| &b.insts).map(|i| i.name()).collect();
                let want: &[&str] = match v {
                    Variant::FirstLaneLowOff => &["v_cmpx_le_u32", "s_ff1_i32_b64", "s_ff1_i32_b32", "v_readlane_b32"],
                    _ if v.first_lane() => &["s_ff1_i32_b64", "s_ff1_i32_b32", "v_readlane_b32"],
                    _ if v.partner() => &["ds_write_b32", "s_barrier", "ds_read_b32", "v_xor_b32"],
                    Variant::HighSome => &["v_lshrrev_b32", "v_cmpx_ne_u32"],
                    Variant::HighOff => &["v_cmpx_gt_u32"],
                    Variant::LowOff => &["v_cmpx_le_u32"],
                    Variant::ByDwords if wave64 => &["v_cmp_gt_u32", "v_cmp_ne_u32", "s_and_saveexec_b64"],
                    Variant::ByDwords => &["v_cmp_gt_u32", "v_cmp_ne_u32", "s_and_saveexec_b32"],
                    _ => &[],
                };
                for n in want.iter().filter(|n| !n.starts_with("s_ff1") || n.ends_with("b64") == wave64) {
                    assert!(names.contains(n), "{v:?} {wave64}: no {n} in {names:?}");
                }
                for n in ["v_add_nc_u32", "v_lshlrev_b32", "buffer_load_dwordx4", "buffer_store_dwordx4", "v_rcp_f32", "v_cndmask_b32", "s_cbranch_execnz", "s_lshl_b32"] {
                    assert!(names.contains(&n), "{v:?} {wave64}: no {n} in {names:?}");
                }
                let andn2 = if wave64 { "s_andn2_b64" } else { "s_andn2_b32" };
                assert!(names.contains(&andn2), "{v:?} {wave64}: {names:?}");
            }
        }
    }

    /// Every variant's site is planned, wave64 and wave32 twin alike, and translates as a host
    /// ray query in the plain form ("as is", exact), at no wave of 64 lanes on a host of 32-lane
    /// waves; the LDS variants' wave64 programs meet around their LDS accesses; the first-lane
    /// variants' wave64 programs ask for waves of 32; a site that commits every candidate is
    /// not translated as its opaque twin; the DXIL validates where `dxil.dll` is.
    #[test]
    fn wave64_sites_plan_and_translate_on_a_32_lane_host() {
        let _on = OnHost32::new();
        let mut validator =
            crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
        println!("validator: {}", if validator.is_some() { "dxil.dll" } else { "none" });
        let mut dxil_of: std::collections::HashMap<(Variant, bool), Vec<u8>> = std::collections::HashMap::new();
        for v in VARIANTS {
            for wave64 in [true, false] {
                let (bytes, hash) = made(v, wave64);
                let c = Container::parse(&bytes).expect("the container");
                let native = on_32(|| crate::emit::translated_program(&c)).expect("the program");
                assert_eq!(native.wave64, wave64);
                let p = on_32(|| crate::spill::build(&native)).expect("built");
                assert_eq!(p.wave64, wave64);
                match on_32(|| plan(hash, &native, &p)) {
                    Some(Ok(plan)) => assert_eq!(plan.len(), 1, "{v:?} wave64 {wave64}"),
                    Some(Err(e)) => panic!("{v:?} wave64 {wave64}: plan refused: {e}"),
                    None => panic!("{v:?} wave64 {wave64}: no plan"),
                }
                let t = translated(v, wave64);
                println!(
                    "{v:?} wave64 {wave64}: {} bytes of DXIL, form: {} [{:?}], host wave {:?}, LDS meetings {:?}, user data {:?}, SRVs {:?}, UAVs {:?} | {}",
                    t.shader.dxil.len(),
                    t.form,
                    t.fit,
                    t.wave,
                    t.shader.lds_meetings,
                    t.shader.user_data.iter().map(|u| (u.index, u.root, u.slot, u.dword)).collect::<Vec<_>>(),
                    t.shader.root_srvs,
                    t.shader.root_uavs,
                    t.note
                );
                assert!(t.note.starts_with("1 sites as host ray queries"), "{v:?} wave64 {wave64}: {}", t.note);
                assert_eq!(t.fit, Fit::Exact, "{v:?} wave64 {wave64}: form {}", t.form);
                // (not "local waves, the idiom", also exact, where each host wave has a first
                // lane of its own: only the card would tell)
                assert_eq!(t.form, "as is", "{v:?} wave64 {wave64}");
                assert_ne!(t.wave, Some(64), "{v:?} wave64 {wave64}: left at 64 lanes");
                assert!(t.shader.root_srvs.contains(&super::super::SLOT_RTAS), "{v:?} wave64 {wave64}: no structure bound");
                if wave64 && v.partner() {
                    assert!(t.shader.lds_meetings[0] > 0, "{v:?}: the host waves do not meet: {:?}", t.shader.lds_meetings);
                } else {
                    assert_eq!(t.shader.lds_meetings, [0, 0], "{v:?} wave64 {wave64}");
                }
                if wave64 && v.first_lane() {
                    assert_eq!(t.wave, Some(32), "{v:?}: a first-lane read of the console wave asks for waves of 32");
                }
                if v.every() {
                    let opaque = dxil_of.get(&(v.opaque_twin(), wave64)).expect("the opaque twin first");
                    assert_ne!(&t.shader.dxil, opaque, "{v:?} wave64 {wave64}: translated as its opaque twin");
                }
                dxil_of.insert((v, wave64), t.shader.dxil.clone());
                if let Some(validator) = validator.as_mut() {
                    let mut dxil = t.shader.dxil.clone();
                    validator.validate(&mut dxil).unwrap_or_else(|e| panic!("{v:?} wave64 {wave64}: DXIL: {e}"));
                }
            }
        }
    }

    /// FAVELA (`LARP_XCHG_BANKS`): every wave64 variant translates with its exchanges in two
    /// banks; the variants whose two host waves exchange leave second barriers out, the others
    /// are not touched, and with the switch off the bytes are those of before. The DXIL
    /// validates where `dxil.dll` is.
    #[test]
    fn wave64_exchanges_in_two_banks_on_a_32_lane_host() {
        let _on = OnHost32::new();
        let mut validator =
            crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
        let mut banked = 0;
        for v in VARIANTS {
            let _ = crate::emit::lower::take_banked();
            let off = crate::emit::with_xchg_banks(false, || translated(v, true));
            assert_eq!(crate::emit::lower::take_banked(), None, "{v:?}: banked with the switch off");
            let plain = translated(v, true);
            assert_eq!(off.shader.dxil, plain.shader.dxil, "{v:?}: the switch off changed the bytes");
            let on = crate::emit::with_xchg_banks(true, || translated(v, true));
            let done = crate::emit::lower::take_banked();
            println!("{v:?}: form {} | banks {done:?} | {} -> {} bytes", on.form, off.shader.dxil.len(), on.shader.dxil.len());
            assert_eq!(on.form, off.form, "{v:?}");
            match done {
                Some(Some(b)) => {
                    assert!(b.left_out <= b.exchanges && b.second <= b.exchanges, "{v:?}: {b:?}");
                    if b.left_out > 0 {
                        banked += 1;
                        assert_ne!(on.shader.dxil, off.shader.dxil, "{v:?}");
                    }
                }
                Some(None) => panic!("{v:?}: the exchanges were not as recorded"),
                None => assert_eq!(on.shader.dxil, off.shader.dxil, "{v:?}: no exchange, other bytes"),
            }
            if let Some(validator) = validator.as_mut() {
                let mut dxil = on.shader.dxil.clone();
                validator.validate(&mut dxil).unwrap_or_else(|e| panic!("{v:?} banked: DXIL: {e}"));
            }
        }
        assert!(banked > 0, "no variant left a barrier out");
    }

    /// One triangle level: a square of side 4 in z = 0 as two triangles, wound alike.
    pub(super) const TRIANGLES: [[[f32; 3]; 3]; 2] =
        [[[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]], [[4.0, 0.0, 0.0], [4.0, 4.0, 0.0], [0.0, 4.0, 0.0]]];

    /// An instance of the level: its object-to-world rows, mask and D3D12 instance flags.
    pub(super) struct Placed {
        pub rows: [f32; 12],
        pub mask: u32,
        pub flags: u32,
    }

    /// D3D12's instance flags: the front counter-clockwise; forced non-opaque.
    const FRONT_CCW: u32 = 2;
    const NON_OPAQUE: u32 = 8;

    /// Each at a z of its own, so that t says which was hit: at z 5; at z 8 over it and at z 10
    /// over that, both non-opaque (a query that commits only the opaque hits passes them, one
    /// that commits every candidate takes 0 to 2 of them as candidates, as the card's walk
    /// meets them: from above 1 or 2, from below 0 to 2; any other ray none); turned a
    /// quarter about z at x 10, z 3, counter-clockwise in front; at x 20, z 4 with mask 0
    /// (never hit).
    pub(super) const INSTANCES: [Placed; 5] = [
        Placed { rows: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 5.0], mask: 0xFF, flags: 0 },
        Placed { rows: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 8.0], mask: 0xFF, flags: NON_OPAQUE },
        Placed { rows: [0.0, -1.0, 0.0, 10.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 3.0], mask: 0xFF, flags: FRONT_CCW },
        Placed { rows: [1.0, 0.0, 0.0, 20.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 4.0], mask: 0x00, flags: 0 },
        Placed { rows: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 10.0], mask: 0xFF, flags: NON_OPAQUE },
    ];

    /// [`INSTANCES`], each `dz` higher in z: a scene where each ray that meets [`INSTANCES`]
    /// meets the same instance and triangle, at a t `dz` longer from below (shorter from above).
    pub(super) fn lifted(dz: f32) -> Vec<Placed> {
        INSTANCES
            .iter()
            .map(|p| {
                let mut rows = p.rows;
                rows[11] += dz;
                Placed { rows, mask: p.mask, flags: p.flags }
            })
            .collect()
    }

    /// The ray of console thread `g`, as the program loads it: t max, origin, direction, 0.
    /// Every point is well inside a triangle (off its edges and the square's diagonal).
    pub(super) fn ray(g: usize) -> [f32; RECORD] {
        const POINTS: [(f32, f32); 8] = [(0.5, 0.5), (1.0, 2.0), (2.0, 0.7), (3.5, 3.2), (3.0, 1.8), (1.6, 3.4), (0.8, 1.3), (2.9, 3.6)];
        let (x, y) = POINTS[(g / 6) % 8];
        let lift = (g % 3) as f32 * 0.25;
        let ([ox, oy, oz], dz, tmax) = match g % 6 {
            // from below: the instance at z 5
            0 => ([x, y, -lift], 1.0, 100.0),
            // from above: the one at z 8
            1 => ([x, y, 20.0 + lift], -1.0, 100.0),
            // the turned one
            2 => ([10.0 - y, x, -lift], 1.0, 100.0),
            // the one of mask 0: a miss
            3 => ([20.0 + x, y, 0.0], 1.0, 100.0),
            // short of the one at z 5: a miss
            4 => ([x, y, 0.0], 1.0, 4.0),
            // nothing there
            _ => ([50.0 + x, 50.0 + y, 0.0], 1.0, 100.0),
        };
        [tmax, ox, oy, oz, 0.0, 0.0, dz, 0.0]
    }

    /// The nearest hit of a ray (t min 0, flags 0, mask 0xFF) in the scene, in f64: t, the
    /// barycentrics, and whether the face is the front; of the opaque instances only, but for a
    /// query that commits `every` candidate.
    pub(super) fn reference(ray: &[f32; RECORD], every: bool) -> Option<(f64, f64, f64, bool)> {
        reference_in(ray, every, &INSTANCES)
    }

    /// [`reference`] in a scene of the instances `instances` (of [`TRIANGLES`]; none: every ray
    /// misses).
    pub(super) fn reference_in(ray: &[f32; RECORD], every: bool, instances: &[Placed]) -> Option<(f64, f64, f64, bool)> {
        let [tmax, ox, oy, oz, dx, dy, dz, _] = *ray;
        let o = [ox, oy, oz].map(f64::from);
        let d = [dx, dy, dz].map(f64::from);
        let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let mut best: Option<(f64, f64, f64, bool)> = None;
        for inst in instances {
            if inst.mask & 0xFF == 0 || inst.flags & NON_OPAQUE != 0 && !every {
                continue;
            }
            // (rows of a rotation and a translation: the inverse is the transpose)
            let r = inst.rows.map(f64::from);
            let m = [[r[0], r[1], r[2]], [r[4], r[5], r[6]], [r[8], r[9], r[10]]];
            let t3 = [r[3], r[7], r[11]];
            let inv = |v: [f64; 3]| -> [f64; 3] { [0, 1, 2].map(|c| (0..3).map(|row| m[row][c] * v[row]).sum()) };
            let oo = inv([o[0] - t3[0], o[1] - t3[1], o[2] - t3[2]]);
            let od = inv(d);
            for tri in &TRIANGLES {
                let v = tri.map(|c| c.map(f64::from));
                let e1 = [0, 1, 2].map(|i| v[1][i] - v[0][i]);
                let e2 = [0, 1, 2].map(|i| v[2][i] - v[0][i]);
                let pv = cross(od, e2);
                let det = dot(e1, pv);
                if det.abs() < 1e-12 {
                    continue;
                }
                let tv = [0, 1, 2].map(|i| oo[i] - v[0][i]);
                let u = dot(tv, pv) / det;
                let qv = cross(tv, e1);
                let w = dot(od, qv) / det;
                let t = dot(e2, qv) / det;
                if u < 0.0 || w < 0.0 || u + w > 1.0 || t < 0.0 || t > f64::from(tmax) {
                    continue;
                }
                // (as the card's step-1 test: the front where e1 x e2 faces the ray, turned round
                // by FRONT_COUNTERCLOCKWISE)
                let mut front = dot(od, cross(e1, e2)) < 0.0;
                if inst.flags & FRONT_CCW != 0 {
                    front = !front;
                }
                if best.is_none_or(|b| t < b.0) {
                    best = Some((t, u, w, front));
                }
            }
        }
        best
    }

    /// The rays reach every kind of answer, and the two halves of a wave differ where the
    /// cross-lane variants read them; a query that commits every candidate answers otherwise
    /// than one that commits the opaque hits only, in each half of every wave.
    #[test]
    fn wave64_rays_reach_every_answer() {
        // (EXEC by its dwords: lanes off and on in both halves)
        let on = |lanes: std::ops::Range<usize>, v: bool| lanes.clone().any(|l| Variant::ByDwords.enabled(l) == v);
        assert!(on(0..32, true) && on(0..32, false) && on(32..64, true) && on(32..64, false));
        // (the first running lane of each first-lane variant)
        assert_eq!([Variant::FirstLane, Variant::EveryFirstLane, Variant::FirstLaneLowOff].map(Variant::first), [0, 0, 32]);
        let of = |every: bool| -> Vec<_> { (0..256).map(|g| reference(&ray(g), every)).collect() };
        let (opaque, every) = (of(false), of(true));
        for (answers, all) in [(&opaque, false), (&every, true)] {
            let hits = answers.iter().filter(|a| a.is_some()).count();
            assert!(hits > 64 && hits < 192, "{hits} hits");
            assert!(answers.iter().flatten().any(|a| a.3) && answers.iter().flatten().any(|a| !a.3), "both faces");
            for group in 0..4 {
                let (a, b) = (answers[group * 64], answers[group * 64 + 32]);
                assert!(a.map(|a| a.0.to_bits()) != b.map(|b| b.0.to_bits()), "group {group}: lanes 0 and 32 alike");
                assert!((0..32).any(|l| answers[group * 64 + l].is_some() != answers[group * 64 + (l ^ 32)].is_some()));
            }
            // (t tells the instance: 5, 15 through the non-opaque ones or 10 at the nearest of
            // them, and 3, plus a lift of 0 to 0.5)
            let ts: &[f64] = if all { &[5.0, 10.0, 3.0] } else { &[5.0, 15.0, 3.0] };
            for (g, a) in answers.iter().enumerate() {
                if let Some((t, u, w, _)) = a {
                    assert!(ts.iter().any(|b| (t - b) >= 0.0 && (t - b) <= 0.5), "ray {g}: t {t} (every {all})");
                    assert!(*u > 0.05 && *w > 0.05 && u + w < 0.95, "ray {g}: near an edge ({u}, {w})");
                }
            }
        }
        for half in 0..8 {
            let t = |a: &Option<(f64, f64, f64, bool)>| a.map(|a| a.0.to_bits());
            assert!((half * 32..half * 32 + 32).any(|g| t(&opaque[g]) != t(&every[g])), "half {half}: every candidate alike");
        }
    }

    /// What console thread `g` stores (its dword 6 aside, which [`check`] takes from other
    /// records): `None` where it does not run.
    fn expected(v: Variant, g: usize) -> Option<([u32; RECORD], Option<(f64, f64, f64, bool)>)> {
        if !v.enabled(g % 64) {
            return None;
        }
        let hit = reference(&ray(g), v.every());
        let mut r = [g as u32, 0, SENTINELS[0], SENTINELS[1], SENTINELS[2], SENTINELS[3], SENTINELS[4], (g % 64) as u32];
        if let Some((t, u, w, front)) = hit {
            r[1] = 1;
            r[2] = (t as f32).to_bits();
            r[3] = (u as f32).to_bits();
            r[4] = (w as f32).to_bits();
            r[5] = if front { 0xFE } else { 0xFF };
        }
        Some((r, hit))
    }

    /// The records of one dispatch of `groups` groups against the reference: each console thread
    /// that runs wrote its own record (its thread id and lane: with 64 host lanes a group, each
    /// record exactly once) with the reference's hit or miss, t within 1e-5 relative, the
    /// barycentrics within 1e-5, the hit kind exact and the sentinels on a miss; the variant's
    /// cross-lane dword; every other record untouched.
    pub(super) fn check(v: Variant, groups: usize, got: &[u32], what: &str) {
        const UNTOUCHED: u32 = 0xCDCD_CDCD;
        let rec = |g: usize| &got[g * RECORD..(g + 1) * RECORD];
        for g in 0..got.len() / RECORD {
            let at = format!("{what}: {v:?}, {groups} groups, thread {g}");
            let r = rec(g);
            let Some((want, hit)) = (g < groups * 64).then(|| expected(v, g)).flatten() else {
                assert!(r.iter().all(|&d| d == UNTOUCHED), "{at}: a record no lane runs for was written: {r:x?}");
                continue;
            };
            assert_eq!([r[0], r[1], r[5], r[7]], [want[0], want[1], want[5], want[7]], "{at}: id, hit, kind, lane ({r:x?})");
            match hit {
                None => assert_eq!(r[2..5], want[2..5], "{at}: a miss keeps the values at E"),
                Some((t, u, w, _)) => {
                    let got_t = f64::from(f32::from_bits(r[2]));
                    assert!((got_t - t).abs() <= 1e-5 * t.abs().max(1.0), "{at}: t {got_t} for {t}");
                    for (k, b) in [(3, u), (4, w)] {
                        let got_b = f64::from(f32::from_bits(r[k]));
                        assert!((got_b - b).abs() <= 1e-5, "{at}: barycentric {} {got_b} for {b}", k - 3);
                    }
                }
            }
            let group = g / 64 * 64;
            match v {
                // (the first running console lane's committed t, in every lane of its wave)
                _ if v.first_lane() => assert_eq!(r[6], rec(group + v.first())[2], "{at}: the first lane's t"),
                // (the partner's hit, through LDS)
                _ if v.partner() => {
                    let partner = expected(v, g ^ 32).expect("every lane runs").0[1];
                    assert_eq!(r[6], partner, "{at}: the partner's hit");
                    assert_eq!(r[6], rec(g ^ 32)[1], "{at}: the partner's hit as it stored it");
                }
                _ => assert_eq!(r[6], SENTINELS[4], "{at}: the variant's dword"),
            }
        }
    }

    /// The card's run of each variant (`#[ignore]`: it needs a card; never a translation with
    /// the walks, whose loop over no structure would not end): the wave64 program, translated with
    /// its walk as a host ray query, on a hand-made scene, once with 1 group and once with 4,
    /// against the reference ([`check`]) and bit for bit against its wave32 twin on the same
    /// structure (but the first-lane read, which is each wave's: the first running lane of the
    /// 64 in the wave64 program, of each 32 in the twin). Every translation is validated by
    /// `dxil.dll` (which must be there) before the card is asked for anything.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires a D3D12 card with tier 1.1; no title"]
    fn wave64_sites_trace_on_the_card() {
        let _one = crate::emit::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut validator = crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref())
            .unwrap_or_else(|e| panic!("dxil.dll, to validate what goes to the driver: {e}"));
        let on = OnHost32::new();
        // The translations first, each the queries' (a walk is never dispatched).
        let mut shaders: Vec<(Variant, HostShader, HostShader)> = Vec::new();
        for v in VARIANTS {
            let [t64, t32] = [true, false].map(|wave64| {
                let t = translated(v, wave64);
                assert!(t.note.starts_with("1 sites as host ray queries"), "{v:?} wave64 {wave64}: {}", t.note);
                assert_eq!((t.form, t.fit), ("as is", Fit::Exact), "{v:?} wave64 {wave64}");
                assert_ne!(t.wave, Some(64), "{v:?} wave64 {wave64}");
                let mut dxil = t.shader.dxil.clone();
                validator.validate(&mut dxil).unwrap_or_else(|e| panic!("{v:?} wave64 {wave64}: DXIL: {e}"));
                println!("{v:?} wave64 {wave64}: form {}, host wave {:?}, LDS meetings {:?}", t.form, t.wave, t.shader.lds_meetings);
                t.shader
            });
            shaders.push((v, t64, t32));
        }
        drop(on);
        let host = crate::emit::buffer_tests::gpu::device(false).expect("a D3D12 card");
        let rays: Vec<f32> = (0..256).flat_map(ray).collect();
        let scene = card::Scene::new(&host.device).expect("the scene");
        for (v, s64, s32) in &shaders {
            for groups in [1usize, 4] {
                let got64 = card::dispatch(&host, s64, &scene, &rays, groups as u32).unwrap_or_else(|e| panic!("{v:?} wave64, {groups}: {e}"));
                let got32 = card::dispatch(&host, s32, &scene, &rays, groups as u32).unwrap_or_else(|e| panic!("{v:?} wave32, {groups}: {e}"));
                check(*v, groups, &got64, "wave64");
                for g in 0..got64.len() / RECORD {
                    let (a, b) = (&got64[g * RECORD..][..RECORD], &got32[g * RECORD..][..RECORD]);
                    if v.first_lane() && g < groups * 64 && v.enabled(g % 64) {
                        assert_eq!([&a[..6], &a[7..]], [&b[..6], &b[7..]], "{v:?}, {groups} groups, thread {g}: the twins");
                        // (the twin's first lane: each wave of 32's first running lane)
                        let half = g / 32 * 32;
                        let first = (half..half + 32).find(|&l| v.enabled(l % 64)).expect("g runs");
                        assert_eq!(b[6], got32[first * RECORD + 2], "{v:?}, {groups} groups, thread {g}: the twin's first lane");
                    } else {
                        assert_eq!(a, b, "{v:?}, {groups} groups, thread {g}: the twins");
                    }
                }
                println!("{v:?}, {groups} groups: as the reference and the twin");
            }
        }
    }

    /// What [`card::dispatch`] gives a translation's user-data dword `u`, or why it gives none.
    pub(super) fn user_value(u: &crate::emit::UserData) -> Result<u32, String> {
        use crate::native::RootType;
        match (u.root, u.slot) {
            // (the root constants, read by nothing; the table's list at byte 0)
            (RootType::Constants, 0) | (RootType::Table, 1) => Ok(0),
            // (the structure's dword the shader does not read; the first group; zero)
            (RootType::Other(k), _)
                if (super::super::USER_RTAS..super::super::USER_RTAS + 4).contains(&k)
                    || k == crate::emit::USER_GROUP_BASE
                    || k == crate::emit::USER_ZERO =>
            {
                Ok(0)
            }
            // (the structure view's address, which only the walk took as its node)
            (RootType::Other(k), 1) if (k == crate::emit::USER_VIEW_ADDRESS || k == crate::emit::USER_VIEW_ADDRESS + 1) && u.dword == 16 => {
                Ok(0)
            }
            // (a list word read as a root constant, `LARP_LIST_WORD_ROOT`: `card::dispatch_in` gives the
            // word its table's list holds, entry dword / 8, as `larp-gpu` `draw.rs` does; 0 here)
            (RootType::Other(k), _) if k == crate::emit::USER_LIST_WORD => Ok(0),
            other => Err(format!("unexpected user data {other:?} (dword {})", u.dword)),
        }
    }

    /// The card's side of [`wave64_sites_trace_on_the_card`].
    #[cfg(windows)]
    mod card {
        use super::{HostShader, RECORD};
        use crate::emit::host::Host;
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::*;
        use windows::core::Interface;

        fn buffer(device: &ID3D12Device, kind: D3D12_HEAP_TYPE, size: u64, state: D3D12_RESOURCE_STATES, uav: bool) -> Result<ID3D12Resource, String> {
            let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: size.max(256),
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: if uav { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS } else { D3D12_RESOURCE_FLAG_NONE },
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain descriptions, an out pointer of ours.
            unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }
                .map_err(|e| e.to_string())?;
            made.ok_or_else(|| "no buffer".to_owned())
        }

        /// An upload buffer holding `bytes`.
        fn upload(device: &ID3D12Device, bytes: &[u8]) -> Result<ID3D12Resource, String> {
            let b = buffer(device, D3D12_HEAP_TYPE_UPLOAD, bytes.len() as u64, D3D12_RESOURCE_STATE_GENERIC_READ, false)?;
            // SAFETY: a mapped upload buffer of at least that many bytes.
            unsafe {
                let mut at = std::ptr::null_mut();
                b.Map(0, None, Some(&mut at)).map_err(|e| e.to_string())?;
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast::<u8>(), bytes.len());
                b.Unmap(0, None);
            }
            Ok(b)
        }

        fn bytes_of<T: Copy>(v: &[T]) -> Vec<u8> {
            // SAFETY: plain numbers.
            unsafe { std::slice::from_raw_parts(v.as_ptr().cast::<u8>(), std::mem::size_of_val(v)) }.to_vec()
        }

        fn gpu(r: &ID3D12Resource) -> u64 {
            // SAFETY: a live buffer.
            unsafe { r.GetGPUVirtualAddress() }
        }

        fn transition(r: &ID3D12Resource, from: D3D12_RESOURCE_STATES, to: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
            D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                        // SAFETY: a borrowed pointer the barrier never releases.
                        pResource: unsafe { std::mem::transmute_copy(r) },
                        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                        StateBefore: from,
                        StateAfter: to,
                    }),
                },
            }
        }

        fn uav_barrier() -> D3D12_RESOURCE_BARRIER {
            D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: std::mem::ManuallyDrop::new(None) }),
                },
            }
        }

        /// Runs `list` (closed here) on a queue of its own and waits for it: at most 60 s, the
        /// device's removal said.
        fn run(device: &ID3D12Device, list: &ID3D12GraphicsCommandList) -> Result<(), String> {
            let e = |e: windows::core::Error| e.to_string();
            // SAFETY: live objects of ours; the caller keeps the list's resources until this returns.
            unsafe {
                list.Close().map_err(e)?;
                let queue: ID3D12CommandQueue = device
                    .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                    .map_err(e)?;
                queue.ExecuteCommandLists(&[Some(list.cast::<ID3D12CommandList>().map_err(e)?)]);
                let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(e)?;
                queue.Signal(&fence, 1).map_err(e)?;
                let start = std::time::Instant::now();
                while fence.GetCompletedValue() < 1 {
                    if let Err(err) = device.GetDeviceRemovedReason() {
                        return Err(format!("device removed: {err}"));
                    }
                    if start.elapsed().as_secs() > 60 {
                        return Err("the card did not finish in 60 s".to_owned());
                    }
                    std::thread::yield_now();
                }
                device.GetDeviceRemovedReason().map_err(|err| format!("device removed: {err}"))?;
            }
            Ok(())
        }

        fn new_list(device: &ID3D12Device) -> Result<(ID3D12CommandAllocator, ID3D12GraphicsCommandList), String> {
            let e = |e: windows::core::Error| e.to_string();
            // SAFETY: plain creation calls.
            unsafe {
                let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(e)?;
                let list: ID3D12GraphicsCommandList =
                    device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None::<&ID3D12PipelineState>).map_err(e)?;
                Ok((alloc, list))
            }
        }

        /// The scene's structures on the card ([`super::TRIANGLES`], [`super::INSTANCES`]).
        pub(super) struct Scene {
            pub top: ID3D12Resource,
            _keep: Vec<ID3D12Resource>,
        }

        impl Scene {
            pub(super) fn new(device: &ID3D12Device) -> Result<Scene, String> {
                Scene::of(device, &super::INSTANCES)
            }

            /// The structures of a scene of the instances `instances` of [`super::TRIANGLES`]'s
            /// level (none: an empty top level, which every ray misses).
            pub(super) fn of(device: &ID3D12Device, instances: &[super::Placed]) -> Result<Scene, String> {
                let e = |e: windows::core::Error| e.to_string();
                let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
                // SAFETY: a plain query into a struct of its size.
                unsafe {
                    device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS5, (&raw mut options).cast(), size_of_val(&options) as u32)
                }
                .map_err(e)?;
                if options.RaytracingTier.0 < D3D12_RAYTRACING_TIER_1_1.0 {
                    return Err("the card has no ray-tracing tier 1.1".to_owned());
                }
                let device5: ID3D12Device5 = device.cast().map_err(e)?;
                let corners: Vec<f32> = super::TRIANGLES.iter().flatten().flatten().copied().collect();
                let vb = upload(device, &bytes_of(&corners))?;
                let geometry = D3D12_RAYTRACING_GEOMETRY_DESC {
                    Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
                    Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
                    Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                        Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                            Transform3x4: 0,
                            IndexFormat: DXGI_FORMAT_UNKNOWN,
                            VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                            IndexCount: 0,
                            VertexCount: corners.len() as u32 / 3,
                            IndexBuffer: 0,
                            VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: gpu(&vb), StrideInBytes: 12 },
                        },
                    },
                };
                let geometries = [geometry];
                let (_alloc, list) = new_list(device)?;
                let list4: ID3D12GraphicsCommandList4 = list.cast().map_err(e)?;
                let mut keep = vec![vb];
                let mut build = |inputs: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS| -> Result<ID3D12Resource, String> {
                    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
                    // SAFETY: inputs whose arrays outlive the call.
                    unsafe { device5.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
                    let dest = buffer(
                        device,
                        D3D12_HEAP_TYPE_DEFAULT,
                        info.ResultDataMaxSizeInBytes,
                        D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
                        true,
                    )?;
                    let scratch = buffer(device, D3D12_HEAP_TYPE_DEFAULT, info.ScratchDataSizeInBytes, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, true)?;
                    let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                        DestAccelerationStructureData: gpu(&dest),
                        Inputs: inputs,
                        SourceAccelerationStructureData: 0,
                        ScratchAccelerationStructureData: gpu(&scratch),
                    };
                    // SAFETY: an open list; the buffers are kept until it has run.
                    unsafe {
                        list4.BuildRaytracingAccelerationStructure(&desc, None);
                        list4.ResourceBarrier(&[uav_barrier()]);
                    }
                    keep.push(scratch);
                    Ok(dest)
                };
                let bottom = build(D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
                    Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
                    Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_NONE,
                    NumDescs: 1,
                    DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
                    Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: geometries.as_ptr() },
                })?;
                // The instances as D3D12 takes them (64 bytes each).
                let mut descs: Vec<u32> = Vec::new();
                for (k, inst) in instances.iter().enumerate() {
                    descs.extend(inst.rows.map(f32::to_bits));
                    descs.push(k as u32 | inst.mask << 24);
                    descs.push(inst.flags << 24);
                    let at = gpu(&bottom);
                    descs.extend([at as u32, (at >> 32) as u32]);
                }
                let descs = upload(device, &bytes_of(&descs))?;
                let top = build(D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
                    Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
                    Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_NONE,
                    NumDescs: instances.len() as u32,
                    DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
                    Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: gpu(&descs) },
                })?;
                keep.push(descs);
                keep.push(bottom);
                run(device, &list)?;
                Ok(Scene { top, _keep: keep })
            }
        }

        /// A 2D texture of `size` × `size` `R32_FLOAT` texels with `levels` levels, every texel of
        /// level k `value(k)`, ready to be sampled.
        pub(super) fn levels_texture(device: &ID3D12Device, size: u32, levels: u16, value: impl Fn(u32) -> f32) -> Result<ID3D12Resource, String> {
            let e = |e: windows::core::Error| e.to_string();
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(size),
                Height: size,
                DepthOrArraySize: 1,
                MipLevels: levels,
                Format: DXGI_FORMAT_R32_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
                Flags: D3D12_RESOURCE_FLAG_NONE,
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain descriptions, an out pointer of ours.
            unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut made) }
                .map_err(e)?;
            let texture = made.ok_or_else(|| "no texture".to_owned())?;
            let n = usize::from(levels);
            let mut places = vec![D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); n];
            let mut rows = vec![0u32; n];
            let mut total = 0u64;
            // SAFETY: outputs for `levels` subresources.
            unsafe {
                device.GetCopyableFootprints(&desc, 0, u32::from(levels), 0, Some(places.as_mut_ptr()), Some(rows.as_mut_ptr()), None, Some(&mut total))
            };
            let mut bytes = vec![0u8; total as usize];
            for (k, place) in places.iter().enumerate() {
                let texel = value(k as u32).to_le_bytes();
                for row in 0..rows[k] as usize {
                    let at = place.Offset as usize + row * place.Footprint.RowPitch as usize;
                    for x in 0..place.Footprint.Width as usize {
                        bytes[at + 4 * x..at + 4 * x + 4].copy_from_slice(&texel);
                    }
                }
            }
            let up = upload(device, &bytes)?;
            let (_alloc, list) = new_list(device)?;
            // SAFETY: an open list; the texture and the upload buffer live until it has run.
            unsafe {
                for (k, place) in places.iter().enumerate() {
                    let to = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(&texture),
                        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: k as u32 },
                    };
                    let from = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(&up),
                        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *place },
                    };
                    list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                }
                list.ResourceBarrier(&[transition(&texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)]);
            }
            run(device, &list)?;
            drop(up);
            Ok(texture)
        }

        /// One dispatch of `groups` groups of `shader` against the scene, the rays in the raw view
        /// at heap slot 0 (table entry 0), the records' in the raw view at slot 1 (entry 1), each
        /// dword first 0xCDCDCDCD: the records of 256 threads. Bindings by the shader's slots:
        /// the structure at `t<SLOT_RTAS>`, the table's list at `t<SLOT_TABLES>`, zeros at every
        /// other root SRV and CBV, scratch at every root UAV; user data other than the table's,
        /// the root constants and the host's zeros is refused.
        pub(super) fn dispatch(host: &Host, shader: &HostShader, scene: &Scene, rays: &[f32], groups: u32) -> Result<Vec<u32>, String> {
            dispatch_with(host, shader, scene, rays, groups, None)
        }

        /// [`dispatch`], with `texture` (where there is one) as a 2D texture view at heap slot 2,
        /// the table's entry 3 (its dword 24).
        pub(super) fn dispatch_with(
            host: &Host,
            shader: &HostShader,
            scene: &Scene,
            rays: &[f32],
            groups: u32,
            texture: Option<&ID3D12Resource>,
        ) -> Result<Vec<u32>, String> {
            dispatch_in(host, shader, Some(&scene.top), rays, groups, texture, &PLAIN)
        }

        /// Where [`dispatch_in`] puts its views in its view heap of 16 slots, and what it gives
        /// the user data: the rays' raw view at slot `buffers[0]` (the table's entry 0, and every
        /// entry past 1 but a texture's), the records' at `buffers[1]` (entry 1); a structure view
        /// (`D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE`, as `larp-gpu` `rt::show`
        /// makes one) of each top level of `structures` at its slot; with a texture, its view at
        /// slot 2; the rays' view in every other slot. `user` is each user-data dword's value.
        pub(super) struct Placement<'a> {
            pub buffers: [usize; 2],
            pub structures: &'a [(usize, &'a ID3D12Resource)],
            pub user: fn(&crate::emit::UserData) -> Result<u32, String>,
        }

        /// [`dispatch`]'s placement: the rays at slot 0, the records at 1, no structure in the
        /// heap, the user data by [`super::user_value`].
        const PLAIN: Placement<'static> = Placement { buffers: [0, 1], structures: &[], user: super::user_value };

        /// [`dispatch_with`], the structure `top` (where there is one) at `t<SLOT_RTAS>` (a
        /// translation that binds that slot with none is refused) and the views placed by `place`.
        pub(super) fn dispatch_in(
            host: &Host,
            shader: &HostShader,
            top: Option<&ID3D12Resource>,
            rays: &[f32],
            groups: u32,
            texture: Option<&ID3D12Resource>,
            place: &Placement,
        ) -> Result<Vec<u32>, String> {
            let e = |e: windows::core::Error| e.to_string();
            let device = &host.device;
            let (root, pso) = host.compute_pipeline(shader)?;
            let records = 256 * RECORD;
            let bytes = (4 * records) as u64;
            let rays_up = upload(device, &bytes_of(rays))?;
            let untouched = upload(device, &vec![0xCDu8; bytes as usize])?;
            let out = buffer(device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_STATE_COPY_DEST, true)?;
            let back = buffer(device, D3D12_HEAP_TYPE_READBACK, bytes, D3D12_RESOURCE_STATE_COPY_DEST, false)?;
            // The table's list: entry k (byte 32 k of the table) is the view at heap slot
            // `place.buffers[k]` (`place.buffers[0]` past entry 1); with a texture, entry 3 is slot 2.
            let list_words: Vec<u32> = (0..1024u32)
                .map(|k| match k {
                    0 | 1 => place.buffers[k as usize] as u32,
                    3 if texture.is_some() => 2,
                    _ => place.buffers[0] as u32,
                })
                .collect();
            let table_list = upload(device, &bytes_of(&list_words))?;
            let zeros = upload(device, &[0u8; 1 << 16])?;
            let mut scratch: Vec<ID3D12Resource> = Vec::new();
            // SAFETY: D3D12 calls on live objects with valid descriptions; every resource the
            // list names lives until `run` has waited for it.
            unsafe {
                let heap: ID3D12DescriptorHeap = device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                        NumDescriptors: 16,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })
                    .map_err(e)?;
                let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
                let cpu = heap.GetCPUDescriptorHandleForHeapStart();
                let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV {
                            FirstElement: 0,
                            NumElements: rays.len() as u32,
                            StructureByteStride: 0,
                            Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                        },
                    },
                };
                let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV { FirstElement: 0, NumElements: records as u32, Flags: D3D12_BUFFER_UAV_FLAG_RAW, ..Default::default() },
                    },
                };
                let texel_view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_FLOAT,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: u32::MAX, PlaneSlice: 0, ResourceMinLODClamp: 0.0 },
                    },
                };
                let structure_view = |top: &ID3D12Resource| D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_UNKNOWN,
                    ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV { Location: gpu(top) },
                    },
                };
                for k in 0..16 {
                    let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + k * step };
                    let structure = place.structures.iter().find(|s| s.0 == k).map(|s| s.1);
                    match (texture, structure) {
                        _ if k == place.buffers[1] => device.CreateUnorderedAccessView(&out, None, Some(&uav), at),
                        _ if k == place.buffers[0] => device.CreateShaderResourceView(&rays_up, Some(&srv), at),
                        (Some(t), _) if k == 2 => device.CreateShaderResourceView(t, Some(&texel_view), at),
                        // (a structure view names no resource: its address is in the description)
                        (_, Some(top)) => device.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&structure_view(top)), at),
                        _ => device.CreateShaderResourceView(&rays_up, Some(&srv), at),
                    }
                }
                let (_alloc, list) = new_list(device)?;
                list.CopyBufferRegion(&out, 0, &untouched, 0, bytes);
                list.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
                list.SetDescriptorHeaps(&[Some(heap.clone())]);
                list.SetComputeRootSignature(&root);
                list.SetPipelineState(&pso);
                // Root views after the user data, by slot then kind, as `Host::root_signature_for`
                // declares them.
                let mut views: Vec<(u8, u8)> = shader
                    .root_cbvs
                    .iter()
                    .map(|&r| (r, 0))
                    .chain(shader.root_srvs.iter().map(|&r| (r, 1)))
                    .chain(shader.root_uavs.iter().map(|&r| (r, 2)))
                    .collect();
                views.sort_unstable();
                views.dedup();
                for (k, &(slot, kind)) in views.iter().enumerate() {
                    let param = 1 + k as u32;
                    match kind {
                        0 => list.SetComputeRootConstantBufferView(param, gpu(&zeros)),
                        1 if slot == crate::emit::sites::SLOT_RTAS => match top {
                            Some(top) => list.SetComputeRootShaderResourceView(param, gpu(top)),
                            None => return Err(format!("t{slot}, the structure slot, bound with no structure given")),
                        },
                        1 if crate::emit::sites::is_rtas_slot(slot) => return Err(format!("a second structure slot t{slot}")),
                        1 if slot == crate::emit::SLOT_TABLES => list.SetComputeRootShaderResourceView(param, gpu(&table_list)),
                        1 => list.SetComputeRootShaderResourceView(param, gpu(&zeros)),
                        _ => {
                            let b = buffer(device, D3D12_HEAP_TYPE_DEFAULT, 1 << 16, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, true)?;
                            list.SetComputeRootUnorderedAccessView(param, gpu(&b));
                            scratch.push(b);
                        }
                    }
                }
                let mut ud = vec![0u32; shader.user_data_dwords().max(1) as usize];
                for u in &shader.user_data {
                    // (a list word: the one the table's list above holds for entry dword / 8, as the host gives)
                    ud[u.index as usize] = if u.root == crate::native::RootType::Other(crate::emit::USER_LIST_WORD) {
                        (place.user)(u)?;
                        list_words.get((u.dword / 8) as usize).copied().unwrap_or(0)
                    } else {
                        (place.user)(u)?
                    };
                }
                list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
                list.Dispatch(groups, 1, 1);
                list.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                list.CopyResource(&back, &out);
                run(device, &list)?;
                let mut p = std::ptr::null_mut();
                back.Map(0, None, Some(&mut p)).map_err(e)?;
                let got = std::slice::from_raw_parts(p.cast::<u32>(), records).to_vec();
                back.Unmap(0, None);
                drop(scratch);
                Ok(got)
            }
        }
    }

    /// Structure views picked from the view heap ([`ViewAt::Heap`]) and reads across lanes of
    /// what a walk wrote ([`super::super::Lanes::covers`]), on wave32 programs of the plain
    /// variant's walk: the view loaded from the table's dword 16, from slot 3 of the view heap
    /// (`s_load_dwordx4 s[16:19], s[22:23], s26`, the heap's address copied into s22 and s26 =
    /// 96), or from the table at a byte the code computes (s26 = 64); before E, the structure's
    /// root loaded from the view's address (a root load the site lists) and the walk's first
    /// node taken from the view's first dwords (v8, v9), as the title's programs do.
    /// The forms of 09/12 on the same hand-made program (wave32 only): a walk some groups go
    /// round by a branch of the whole wave, with a literal 0 copied into the hit's register on
    /// that way (as a title does where it traces nothing), and after X a test of the pointer's
    /// kind (`& 7`, `4 >`) that narrows EXEC and branches; and a plain move that rewrites an
    /// output in some lanes only; and a flag register that marks lanes. The kind test reads the join of the walk's pointer and the
    /// copy of 0: [`super::super::super::hit_pointers`] takes both for a triangle's pointer.
    mod copies {
        use super::*;
        use crate::emit::sites::Plan;

        /// What the program does after X.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum After {
            /// The kind test of the hit's register, and under it the variant's dword set to [`MARK`].
            Kind,
            /// As [`After::Kind`], of a register that joins the hit with a copy of the literal 5
            /// (no triangle's pointer and no miss: refused).
            KindOfFive,
            /// The hit kind's register rewritten with [`MARK`] in lanes 0 to 15 only.
            Masked,
            /// A flag register: 0 in every lane, -1 in lanes 0 to 15, which also write a register
            /// the walk left (its node test's result); back under X's EXEC, a compare of the flag
            /// with -1, under which that register goes to the variant's dword.
            /// ([`super::super::super::flag_masks`]: the compare's mask is lanes 0 to 15 again.)
            Flag,
            /// As [`After::Flag`], the flag at first the lane's number and not a literal: any
            /// lane may then hold -1, and the read may see what the walk left (refused).
            FlagOfAny,
        }

        /// The register the way round the walk copies into the hit's.
        const ROUND: u8 = 34;
        const KIND_OF: u8 = 35;
        const FLAG: u8 = 36;
        const MARK: u32 = 42;

        struct Made {
            words: Vec<u32>,
            entry: usize,
            exit: usize,
            view: usize,
        }

        fn words(after: After) -> Made {
            let mut w: Vec<u32> = Vec::new();
            let at = |w: &Vec<u32>| w.len() * 4;
            w.push(sop1(0x03, 20, 5)); // s_mov_b32 s20, s5 (the group's x)
            w.push(sop1(0x03, 5, 128)); // s_mov_b32 s5, 0
            w.extend(load_x4(8, 4, 0));
            w.extend(load_x4(12, 4, 32));
            let view = at(&w);
            w.extend(load_x4(16, 4, 64));
            w.push(sop2(0x1E, 21, 20, 134)); // s_lshl_b32 s21, s20, 6
            w.push(vop2(0x25, 1, 21, 0)); // v_add_nc_u32 v1, s21, v0
            w.push(vop2(0x1A, 2, 133, 1)); // v_lshlrev_b32 v2, 5, v1
            w.push(WAIT);
            w.extend(mubuf(0x0E, RAY, 2, 8, 0));
            w.extend(mubuf(0x0E, RAY + 4, 2, 8, 16));
            w.push(WAIT);
            for k in 0..3 {
                w.push(vop1(0x2A, RAY + 7 + k, 256 + u32::from(RAY + 4 + k)));
            }
            w.push(vop1(0x01, NODE, 16));
            w.push(vop1(0x01, NODE + 1, 17));
            w.push(vop1(0x01, HIT, 128));
            for (k, s) in SENTINELS.into_iter().enumerate() {
                w.push(vop1(0x01, T + k as u8, 255));
                w.push(s);
            }
            w.push(vop1(0x01, ONE, 129));
            // v_mov_b32 v34, 0 (5: no pointer)
            w.push(vop1(0x01, ROUND, if after == After::KindOfFive { 133 } else { 128 }));
            w.push(sop1(0x03, SAVED, 126));
            // The groups of odd x go round the walk: s_and_b32 s22, s20, 1; s_cbranch_scc0 E;
            // v_mov_b32 v24, v34; s_branch X.
            w.push(sop2(0x0E, 22, 20, 129));
            w.push(sopp(4, 2));
            w.push(vop1(0x01, HIT, 256 + u32::from(ROUND)));
            let round = w.len();
            w.push(0);
            let entry = at(&w);
            w.extend(bvh64(RESULT, NODE, 16));
            w.push(WAIT);
            for (dst, src) in [(HIT, 0), (T, 1), (BARY_I, 2), (BARY_J, 3), (KIND, 0), (NODE, 0), (NODE + 1, 1)] {
                w.push(vop1(0x01, dst, 256 + u32::from(RESULT + src)));
            }
            w.push(vopc(0xC2, 0xC1, RESULT)); // v_cmp_eq_u32 vcc, -1, v20
            w.push(sop2(0x14, 126, 126, 106)); // s_andn2_b32 exec_lo, exec_lo, vcc_lo
            let back = (entry as i64 - at(&w) as i64 - 4) / 4;
            w.push(sopp(9, back as i16)); // s_cbranch_execnz E
            let exit = at(&w);
            w[round] = sopp(2, (w.len() - round - 1) as i16); // s_branch X
            w.push(sop1(0x03, 126, SAVED));
            w.push(vopc(0xC5, 128, HIT)); // the committed-status test
            w.push(vop2(0x01, STATUS, 128, ONE));
            match after {
                After::Kind | After::KindOfFive => {
                    w.push(vop2(0x1B, KIND_OF, 135, HIT)); // v_and_b32 v35, 7, v24
                    w.push(sop1(0x03, 32, 126)); // s_mov_b32 s32, exec_lo
                    w.push(cmpx(0xD4, 4, u32::from(KIND_OF))); // v_cmpx_gt_u32 exec_lo, 4, v35
                    w.push(sopp(8, 1)); // s_cbranch_execz past the move
                    w.push(vop1(0x01, EXTRA, 128 + MARK)); // v_mov_b32 v29, 42
                    w.push(sop1(0x03, 126, 32)); // s_mov_b32 exec_lo, s32
                }
                After::Masked => {
                    w.push(sop1(0x03, 32, 126));
                    w.push(cmpx(0xD4, 16, 0)); // v_cmpx_gt_u32 exec_lo, 16, v0
                    w.push(vop1(0x01, KIND, 128 + MARK)); // v_mov_b32 v28, 42
                    w.push(sop1(0x03, 126, 32));
                }
                After::Flag | After::FlagOfAny => {
                    // v_mov_b32 v36, 0 (or v0)
                    w.push(vop1(0x01, FLAG, if after == After::Flag { 128 } else { 256 }));
                    w.push(sop1(0x03, 32, 126));
                    w.push(cmpx(0xD4, 16, 0)); // v_cmpx_gt_u32 exec_lo, 16, v0
                    w.push(vop1(0x01, RESULT, 128 + MARK)); // v_mov_b32 v20, 42
                    w.push(vop1(0x01, FLAG, 0xC1)); // v_mov_b32 v36, -1
                    w.push(sop1(0x03, 126, 32));
                    w.push(cmpx(0xD2, 65, u32::from(FLAG))); // v_cmpx_eq_u32 exec_lo, -1, v36
                    w.push(vop1(0x01, EXTRA, 256 + u32::from(RESULT))); // v_mov_b32 v29, v20
                    w.push(sop1(0x03, 126, 32));
                }
            }
            for (k, src) in [1, STATUS, T, BARY_I, BARY_J, KIND, EXTRA, 0].into_iter().enumerate() {
                w.push(vop1(0x01, OUT + k as u8, 256 + u32::from(src)));
            }
            w.extend(mubuf(0x1E, OUT, 2, 12, 0));
            w.extend(mubuf(0x1E, OUT + 4, 2, 12, 16));
            w.push(END);
            Made { words: w, entry, exit, view }
        }

        /// A form's program as a container whose site is registered: its bytes and hash.
        fn made(after: After) -> (Vec<u8>, u64) {
            let m = words(after);
            let bytes = container(&m.words, false, 5 << 1 | 1 << 7, 48, 0, false);
            let c = Container::parse(&bytes).expect("the container");
            let hash = crate::emit::by_hash::hash(&c);
            let mut all = FOUND.write().unwrap_or_else(|e| e.into_inner());
            if !all.iter().any(|e| e.hash == hash) {
                let site = Site {
                    entry: m.entry,
                    exit: m.exit,
                    test: m.entry,
                    bottom: None,
                    ray: [RAY, RAY + 1, RAY + 2, RAY + 3, RAY + 4, RAY + 5, RAY + 6],
                    view: m.view,
                    same: m.view,
                    view_at: ViewAt::Table,
                    roots: &[],
                    flags: 0,
                    mask: 0xFF,
                    flags_of: None,
                    mask_of: None,
                    tmin: Tmin::Const(0.0),
                    outputs: &OUTPUTS,
                    loads: &[],
                    body: None,
                    pair: None,
                    facing: None,
                    every: false,
                };
                let entry: &'static Entry = Box::leak(Box::new(Entry { hash, sites: vec![site].leak() }));
                all.push(entry);
            }
            (bytes, hash)
        }

        /// What the plan says of a form's program ([`OnHost32`] held).
        fn planned(after: After) -> Result<Plan, String> {
            let (bytes, hash) = made(after);
            let c = Container::parse(&bytes).expect("the container");
            let native = crate::emit::translated_program(&c).expect("the program");
            let p = crate::spill::build(&native).expect("built");
            plan(hash, &native, &p).expect("a plan")
        }

        /// The translation of a form's program with its walk a host ray query ([`OnHost32`] held).
        fn translated(after: After) -> HostShader {
            let (bytes, hash) = made(after);
            NOTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&hash);
            let shader = on_32(|| crate::emit::translate(&bytes)).unwrap_or_else(|e| {
                let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
                panic!("{after:?}: not translated: {e} | {note}")
            });
            let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
            assert!(note.starts_with("1 sites as host ray queries"), "{after:?}: {note}");
            let (form, fit, _) = crate::emit::last_form();
            assert_eq!((form, fit), ("as is", Fit::Exact), "{after:?}");
            shader
        }

        /// The words decode as written: the node test at E, EXEC back at X, the way round.
        #[test]
        fn the_words_are_the_site() {
            for after in [After::Kind, After::KindOfFive, After::Masked, After::Flag, After::FlagOfAny] {
                let m = words(after);
                let code: Vec<u8> = m.words.iter().flat_map(|x| x.to_le_bytes()).collect();
                let p = crate::ir::build(&code, false, 48).expect("a program");
                let name = |o: usize| super::super::super::inst_at(&p, o).map(|(_, i)| i.name()).unwrap_or("none");
                assert_eq!(name(m.entry), "image_bvh64_intersect_ray", "{after:?}");
                assert_eq!(name(m.exit), "s_mov_b32", "{after:?}");
                assert_eq!(name(m.view), "s_load_dwordx4", "{after:?}");
                assert!(super::super::super::block_at(&p, m.entry).is_some() && super::super::super::block_at(&p, m.exit).is_some());
                let names: Vec<&str> = p.blocks.iter().flat_map(|b| &b.insts).map(|i| i.name()).collect();
                let want: &[&str] = match after {
                    After::Masked => &["s_and_b32", "s_cbranch_scc0", "s_branch", "v_cmpx_gt_u32"],
                    After::Flag | After::FlagOfAny => &["s_and_b32", "s_cbranch_scc0", "s_branch", "v_cmpx_gt_u32", "v_cmpx_eq_u32"],
                    _ => &["s_and_b32", "s_cbranch_scc0", "s_branch", "v_and_b32", "v_cmpx_gt_u32", "s_cbranch_execz"],
                };
                for n in want {
                    assert!(names.contains(n), "{after:?}: no {n} in {names:?}");
                }
                // (X joins the walk's way and the way round it)
                let x = super::super::super::block_at(&p, m.exit).expect("X");
                assert_eq!(p.blocks[x].preds.len(), 2, "{after:?}");
            }
        }

        /// A kind test of the join of the walk's pointer with a copy of a literal 0 is planned,
        /// and translates as a host ray query; of a join with a copy of 5 it is refused: the
        /// compare would choose by the pointer's value. A plain move over an output in some
        /// lanes plans and translates. The DXIL validates where `dxil.dll` is.
        #[test]
        fn a_kind_test_of_a_copy_plans_and_translates() {
            let _on = OnHost32::new();
            let mut validator =
                crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
            for after in [After::Kind, After::Masked, After::Flag] {
                let plan = planned(after).unwrap_or_else(|e| panic!("{after:?}: plan refused: {e}"));
                assert_eq!(plan.len(), 1, "{after:?}");
                let shader = translated(after);
                assert!(shader.root_srvs.contains(&super::super::super::SLOT_RTAS), "{after:?}: no structure bound");
                if let Some(validator) = validator.as_mut() {
                    let mut dxil = shader.dxil.clone();
                    validator.validate(&mut dxil).unwrap_or_else(|e| panic!("{after:?}: DXIL: {e}"));
                }
            }
            let e = planned(After::KindOfFive).expect_err("a kind test of what may be 5");
            assert!(e.contains("chooses other than between values"), "{e}");
            // (a flag that is not a literal in every lane proves nothing of the compare's mask)
            let e = planned(After::FlagOfAny).expect_err("a flag of any value");
            assert!(e.contains("live out: V(20)"), "{e}");
        }

        /// What console thread `g` stores.
        fn expected(after: After, g: usize) -> ([u32; RECORD], Option<(f64, f64, f64, bool)>) {
            let round = (g / 64) % 2 == 1;
            let hit = if round { None } else { reference(&ray(g), false) };
            let mut r = [g as u32, 0, SENTINELS[0], SENTINELS[1], SENTINELS[2], SENTINELS[3], SENTINELS[4], (g % 64) as u32];
            if let Some((t, u, w, front)) = hit {
                r[1] = 1;
                r[2] = (t as f32).to_bits();
                r[3] = (u as f32).to_bits();
                r[4] = (w as f32).to_bits();
                r[5] = if front { 0xFE } else { 0xFF };
            }
            match after {
                // (a triangle's pointer, or 0: the test holds in every lane)
                After::Kind | After::KindOfFive => r[6] = MARK,
                After::Masked if g % 64 < 16 => r[5] = MARK,
                After::Flag | After::FlagOfAny if g % 64 < 16 => r[6] = MARK,
                After::Masked | After::Flag | After::FlagOfAny => {}
            }
            (r, hit)
        }

        /// The records of a dispatch of `groups` groups against the reference: the groups of odd
        /// x went round the walk (a miss, the values at E), the others hold the reference's hit
        /// or miss; the form's dword or rewritten kind exact; every other record untouched.
        fn check(after: After, groups: usize, got: &[u32]) {
            const UNTOUCHED: u32 = 0xCDCD_CDCD;
            let mut hits = 0;
            for g in 0..got.len() / RECORD {
                let at = format!("{after:?}, {groups} groups, thread {g}");
                let r = &got[g * RECORD..(g + 1) * RECORD];
                if g >= groups * 64 {
                    assert!(r.iter().all(|&d| d == UNTOUCHED), "{at}: a record no lane runs for was written: {r:x?}");
                    continue;
                }
                let (want, hit) = expected(after, g);
                assert_eq!([r[0], r[1], r[5], r[6], r[7]], [want[0], want[1], want[5], want[6], want[7]], "{at}: id, hit, kind, dword, lane ({r:x?})");
                match hit {
                    None => assert_eq!(r[2..5], want[2..5], "{at}: a miss keeps the values at E"),
                    Some((t, u, w, _)) => {
                        hits += 1;
                        let got_t = f64::from(f32::from_bits(r[2]));
                        assert!((got_t - t).abs() <= 1e-5 * t.abs().max(1.0), "{at}: t {got_t} for {t}");
                        for (k, b) in [(3, u), (4, w)] {
                            let got_b = f64::from(f32::from_bits(r[k]));
                            assert!((got_b - b).abs() <= 1e-5, "{at}: barycentric {} {got_b} for {b}", k - 3);
                        }
                    }
                }
            }
            assert!(hits > 16, "{after:?}, {groups} groups: {hits} hits");
        }

        /// The card's run of the forms that plan (`#[ignore]`: it needs a card; never a
        /// translation with the walk): on the hand-made scene, with 1 group and with 4 (groups 1
        /// and 3 go round the walk), against the reference. Every translation is validated by
        /// `dxil.dll` (which must be there) before the card is asked for anything.
        #[cfg(windows)]
        #[test]
        #[ignore = "requires a D3D12 card with tier 1.1; no title"]
        fn copies_trace_on_the_card() {
            let _one = crate::emit::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut validator = crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref())
                .unwrap_or_else(|e| panic!("dxil.dll, to validate what goes to the driver: {e}"));
            let on = OnHost32::new();
            let shaders: Vec<(After, HostShader)> = [After::Kind, After::Masked, After::Flag]
                .into_iter()
                .map(|after| {
                    let shader = translated(after);
                    let mut dxil = shader.dxil.clone();
                    validator.validate(&mut dxil).unwrap_or_else(|e| panic!("{after:?}: DXIL: {e}"));
                    (after, shader)
                })
                .collect();
            drop(on);
            let host = crate::emit::buffer_tests::gpu::device(false).expect("a D3D12 card");
            let rays: Vec<f32> = (0..256).flat_map(ray).collect();
            let scene = card::Scene::new(&host.device).expect("the scene");
            for (after, shader) in &shaders {
                for groups in [1usize, 4] {
                    let got = card::dispatch(&host, shader, &scene, &rays, groups as u32).unwrap_or_else(|e| panic!("{after:?}, {groups}: {e}"));
                    check(*after, groups, &got);
                    println!("{after:?}, {groups} groups: as the reference");
                }
            }
        }
    }

    mod heap {
        use super::*;
        use crate::emit::sites::{Plan, SLOT_RTAS, USER_RTAS_HEAP};
        use crate::native::RootType;

        /// For the life of the guard, [`crate::emit::sites::heap_on`] on this thread says `on`.
        struct HeapOn;

        impl HeapOn {
            fn new(on: bool) -> Self {
                crate::emit::sites::TEST_RT_HEAP.with(|c| c.set(Some(on)));
                HeapOn
            }
        }

        impl Drop for HeapOn {
            fn drop(&mut self) {
                crate::emit::sites::TEST_RT_HEAP.with(|c| c.set(None));
            }
        }

        /// Where the structure view is loaded from.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum View {
            Table,
            Heap,
            TableComputed,
            /// From the view heap, 16 bytes past slot 3's start.
            HeapMidSlot,
            /// From the view heap, at a slot the code computes from the group:
            /// `FIRST_SLOT + 2 × group` (s26 = the group << 6, plus 32 × [`FIRST_SLOT`]).
            HeapByGroup,
        }

        /// The SGPR that holds the view's place.
        const PLACE: u32 = 26;

        /// A program's form: its view, whether after X it stores the view's first dword (in the
        /// variant's dword), words it runs after X before the stores, words its walk runs
        /// after the node test's result arrives, and words it runs just before it saves EXEC
        /// for the walk (EXEC at E is then what they leave).
        struct Form {
            view: View,
            data: bool,
            after: Vec<u32>,
            walk: Vec<u32>,
            before: Vec<u32>,
        }

        /// A form's words, the offsets of E, X, the view load and the root load, and those of the
        /// kept instructions that only take the view's dwords to the walk and the root.
        struct Made {
            words: Vec<u32>,
            entry: usize,
            exit: usize,
            view: usize,
            root: usize,
            chain: Vec<usize>,
        }

        /// `v_mov_b32 v<dst>, v<src> quad_perm:[1,0,3,2] bound_ctrl:1 fi:1` (DPP16): another
        /// lane's register.
        fn quad_mov(dst: u8, src: u8) -> [u32; 2] {
            [vop1(0x01, dst, 250), u32::from(src) | 0xB1 << 8 | 1 << 18 | 1 << 19 | 0xF << 24 | 0xF << 28]
        }

        fn words(f: &Form) -> Made {
            let mut w: Vec<u32> = Vec::new();
            let at = |w: &Vec<u32>| w.len() * 4;
            let mut chain = Vec::new();
            w.push(sop1(0x03, 20, 6)); // s_mov_b32 s20, s6 (the group's x, after six user SGPRs)
            w.push(sop1(0x03, 22, 5)); // s_mov_b32 s22, s5 (the view heap's address)
            w.push(sop1(0x03, 23, 128)); // s_mov_b32 s23, 0
            w.push(sop1(0x03, 5, 128)); // s_mov_b32 s5, 0 (the table's high address)
            w.extend(load_x4(8, 4, 0)); // the rays' view, at table byte 0
            w.extend(load_x4(12, 4, 32)); // the records', at byte 32
            match f.view {
                View::HeapByGroup => {
                    w.push(sop2(0x1E, PLACE, 20, 134)); // s_lshl_b32 s26, s20, 6
                    w.extend([sop2(0x00, PLACE, PLACE, 255), 32 * FIRST_SLOT]); // s_add_u32 s26, s26, 32 × FIRST_SLOT
                }
                _ => w.extend([sop1(0x03, PLACE, 255), if matches!(f.view, View::Heap | View::HeapMidSlot) { 96 } else { 64 }]), // s_mov_b32 s26, k
            }
            let view = at(&w);
            w.extend(match f.view {
                View::Table => load_x4(16, 4, 64),
                View::Heap | View::HeapByGroup => [0xF408_0000 | 16 << 6 | 22 >> 1, PLACE << 25],
                View::HeapMidSlot => [0xF408_0000 | 16 << 6 | 22 >> 1, PLACE << 25 | 16],
                View::TableComputed => [0xF408_0000 | 16 << 6 | 4 >> 1, PLACE << 25],
            });
            w.push(WAIT);
            // The root: s_mov_b32 s28, s16; s_and_b32 s29, s17, 0xFFFF; s_load_dword s40, s[28:29], 48.
            chain.push(at(&w));
            w.push(sop1(0x03, 28, 16));
            chain.push(at(&w));
            w.extend([sop2(0x0E, 29, 17, 255), 0xFFFF]);
            let root = at(&w);
            w.extend([0xF400_0000 | 40 << 6 | 28 >> 1, 125 << 25 | 48]);
            w.push(sop2(0x1E, 21, 20, 134)); // s_lshl_b32 s21, s20, 6
            w.push(vop2(0x25, 1, 21, 0)); // v_add_nc_u32 v1, s21, v0
            w.push(vop2(0x1A, 2, 133, 1)); // v_lshlrev_b32 v2, 5, v1
            w.push(WAIT);
            w.extend(mubuf(0x0E, RAY, 2, 8, 0));
            w.extend(mubuf(0x0E, RAY + 4, 2, 8, 16));
            w.push(WAIT);
            for k in 0..3 {
                w.push(vop1(0x2A, RAY + 7 + k, 256 + u32::from(RAY + 4 + k)));
            }
            for k in 0..2 {
                chain.push(at(&w));
                w.push(vop1(0x01, NODE + k, 16 + u32::from(k)));
            }
            w.push(vop1(0x01, HIT, 128));
            for (k, s) in SENTINELS.into_iter().enumerate() {
                w.push(vop1(0x01, T + k as u8, 255));
                w.push(s);
            }
            w.push(vop1(0x01, ONE, 129));
            w.extend(&f.before);
            w.push(sop1(0x03, SAVED, 126));
            let entry = at(&w);
            w.extend(bvh64(RESULT, NODE, 16));
            w.push(WAIT);
            w.extend(&f.walk);
            for (dst, src) in [(HIT, 0), (T, 1), (BARY_I, 2), (BARY_J, 3), (KIND, 0), (NODE, 0), (NODE + 1, 1)] {
                w.push(vop1(0x01, dst, 256 + u32::from(RESULT + src)));
            }
            w.push(vopc(0xC2, 0xC1, RESULT));
            w.push(sop2(0x14, 126, 126, 106));
            let back = (entry as i64 - at(&w) as i64 - 4) / 4;
            w.push(sopp(9, back as i16));
            let exit = at(&w);
            w.push(sop1(0x03, 126, SAVED));
            w.push(vopc(0xC5, 128, HIT));
            w.push(vop2(0x01, STATUS, 128, ONE));
            w.extend(&f.after);
            if f.data {
                w.push(vop1(0x01, EXTRA, 16)); // v_mov_b32 v29, s16
            }
            for (k, src) in [1, STATUS, T, BARY_I, BARY_J, KIND, EXTRA, 0].into_iter().enumerate() {
                w.push(vop1(0x01, OUT + k as u8, 256 + u32::from(src)));
            }
            w.extend(mubuf(0x1E, OUT, 2, 12, 0));
            w.extend(mubuf(0x1E, OUT + 4, 2, 12, 16));
            w.push(END);
            Made { words: w, entry, exit, view, root, chain }
        }

        /// A form's program as a container whose site is registered: its bytes, hash and words.
        fn made(f: &Form) -> (Vec<u8>, u64, Made) {
            made_with(f, None)
        }

        /// A second site of a form's program, after the first: its E, X and outputs (the
        /// first's ray and view; no root load).
        type Second = Option<(usize, usize, &'static [(u8, Meaning)])>;

        /// [`made`], with the [`Second`] site registered too where there is one.
        fn made_with(f: &Form, second: Second) -> (Vec<u8>, u64, Made) {
            made_listing(f, &OUTPUTS[..], second)
        }

        /// [`made_with`], the first site's outputs `first` (not [`OUTPUTS`]).
        fn made_listing(f: &Form, first: &'static [(u8, Meaning)], second: Second) -> (Vec<u8>, u64, Made) {
            made_wave(f, first, second, false)
        }

        /// A form's words as a wave64 program's ([`made_wave`]): the save of EXEC before E, its
        /// put back (at X, and in `after`) and the walk's narrowing of it take the pair (their
        /// 64-bit forms, of the same length); compares already write a pair there.
        fn wave64_of(words: &[u32]) -> Vec<u32> {
            words
                .iter()
                .map(|&x| match x {
                    _ if x == sop1(0x03, SAVED, 126) => sop1(0x04, SAVED, 126),
                    _ if x == sop1(0x03, 126, SAVED) => sop1(0x04, 126, SAVED),
                    _ if x == sop2(0x14, 126, 126, 106) => sop2(0x15, 126, 126, 106),
                    x => x,
                })
                .collect()
        }

        /// [`made_listing`], as a wave64 program ([`wave64_of`]) where `wave64` says so.
        fn made_wave(f: &Form, first: &'static [(u8, Meaning)], second: Second, wave64: bool) -> (Vec<u8>, u64, Made) {
            let mut m = words(f);
            if wave64 {
                m.words = wave64_of(&m.words);
            }
            let bytes = container(&m.words, wave64, 6 << 1 | 1 << 7, 48, 0, true);
            let c = Container::parse(&bytes).expect("the container");
            let hash = crate::emit::by_hash::hash(&c);
            let mut all = FOUND.write().unwrap_or_else(|e| e.into_inner());
            if !all.iter().any(|e| e.hash == hash) {
                let site = |entry: usize, exit: usize, roots: &'static [usize], outputs: &'static [(u8, Meaning)]| Site {
                    entry,
                    exit,
                    test: entry,
                    bottom: None,
                    ray: [RAY, RAY + 1, RAY + 2, RAY + 3, RAY + 4, RAY + 5, RAY + 6],
                    view: m.view,
                    same: m.view,
                    view_at: if f.view == View::Table { ViewAt::Table } else { ViewAt::Heap { index: PLACE as u8 } },
                    roots,
                    flags: 0,
                    mask: 0xFF,
                    flags_of: None,
                    mask_of: None,
                    tmin: Tmin::Const(0.0),
                    outputs,
                    loads: &[],
                    body: None,
                    pair: None,
                    facing: None,
                    every: false,
                };
                let mut sites = vec![site(m.entry, m.exit, vec![m.root].leak(), first)];
                sites.extend(second.map(|(entry, exit, outputs)| site(entry, exit, &[], outputs)));
                let entry: &'static Entry = Box::leak(Box::new(Entry { hash, sites: sites.leak() }));
                all.push(entry);
            }
            (bytes, hash, m)
        }

        /// What the plan says of a form's program ([`OnHost32`] held).
        fn planned(f: &Form) -> (Result<Plan, String>, Made) {
            planned_with(f, None)
        }

        /// [`planned`], with the [`Second`] site where there is one.
        fn planned_with(f: &Form, second: Second) -> (Result<Plan, String>, Made) {
            planned_of(made_with(f, second))
        }

        /// [`planned`], the first site's outputs `first`.
        fn planned_listing(f: &Form, first: &'static [(u8, Meaning)]) -> (Result<Plan, String>, Made) {
            planned_of(made_listing(f, first, None))
        }

        /// What the plan says of a made program.
        fn planned_of((bytes, hash, m): (Vec<u8>, u64, Made)) -> (Result<Plan, String>, Made) {
            let c = Container::parse(&bytes).expect("the container");
            let native = crate::emit::translated_program(&c).expect("the program");
            let p = crate::spill::build(&native).expect("built");
            (plan(hash, &native, &p).expect("a plan"), m)
        }

        fn form(view: View) -> Form {
            Form { view, data: false, after: Vec::new(), walk: Vec::new(), before: Vec::new() }
        }

        /// The view load says where it reads: a heap's (or a computed) place by its `soffset`
        /// SGPR, a fixed one by its offset alone.
        #[test]
        fn a_heap_view_is_told_by_its_soffset() {
            for (view, want) in [
                (View::Table, ViewAt::Table),
                (View::Heap, ViewAt::Heap { index: PLACE as u8 }),
                (View::HeapByGroup, ViewAt::Heap { index: PLACE as u8 }),
                (View::TableComputed, ViewAt::Heap { index: PLACE as u8 }),
            ] {
                let m = words(&form(view));
                let code: Vec<u8> = m.words.iter().flat_map(|x| x.to_le_bytes()).collect();
                let p = crate::ir::build(&code, false, 48).expect("a program");
                let (_, load) = super::super::super::inst_at(&p, m.view).expect("the view load");
                assert_eq!(load.name(), "s_load_dwordx4");
                assert_eq!(super::super::super::find::view_at(load), want, "{view:?}");
            }
        }

        /// A site whose view is picked from the view heap is planned with what only takes the
        /// view to the walk and the root dropped, and translates as a host ray query on a
        /// structure from the heap: no root structure slot, the user-data dword that tells the
        /// host so; its table twin binds the slot and drops nothing. The DXIL validates where
        /// `dxil.dll` is.
        #[test]
        fn a_heap_view_plans_and_translates() {
            let _on = OnHost32::new();
            let _heap = HeapOn::new(true);
            let mut validator =
                crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
            for view in [View::Heap, View::Table] {
                let f = form(view);
                let (plan, m) = planned(&f);
                let plan = plan.unwrap_or_else(|e| panic!("{view:?}: plan refused: {e}"));
                let mut chain = m.chain.clone();
                chain.sort_unstable();
                assert_eq!(plan.dead, if view == View::Heap { chain } else { Vec::new() }, "{view:?}");
                let (bytes, hash, _) = made(&f);
                NOTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&hash);
                let shader = on_32(|| crate::emit::translate(&bytes)).unwrap_or_else(|e| {
                    let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
                    panic!("{view:?}: not translated: {e} | {note}")
                });
                let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
                assert!(note.starts_with("1 sites as host ray queries"), "{view:?}: {note}");
                let heap = shader.user_data.iter().any(|u| u.root == RootType::Other(USER_RTAS_HEAP));
                assert_eq!(heap, view == View::Heap, "{view:?}: {:?}", shader.user_data);
                assert_eq!(shader.root_srvs.contains(&SLOT_RTAS), view == View::Table, "{view:?}: {:?}", shader.root_srvs);
                if let Some(validator) = validator.as_mut() {
                    let mut dxil = shader.dxil.clone();
                    validator.validate(&mut dxil).unwrap_or_else(|e| panic!("{view:?}: DXIL: {e}"));
                }
            }
        }

        /// With `LARP_RT_HEAP` off (`LARP_RT_HEAP=0`; on by default) a view picked from the heap
        /// is refused; its table twin plans as before.
        #[test]
        fn a_heap_view_is_refused_with_the_switch_off() {
            let _on = OnHost32::new();
            let _heap = HeapOn::new(false);
            let (plan, _) = planned(&form(View::Heap));
            let e = plan.expect_err("a heap view with the switch off");
            assert!(e.contains("LARP_RT_HEAP=0 turned it off"), "{e}");
            let (plan, _) = planned(&form(View::Table));
            plan.unwrap_or_else(|e| panic!("the table twin: {e}"));
        }

        /// A view picked from the heap whose dwords are also read as data is refused, and so are
        /// one at a place of a table the code computes and one past the start of a heap slot.
        #[test]
        fn a_heap_view_read_as_data_is_refused() {
            let _on = OnHost32::new();
            let _heap = HeapOn::new(true);
            let (plan, _) = planned(&Form { view: View::Heap, data: true, after: Vec::new(), walk: Vec::new(), before: Vec::new() });
            let e = plan.expect_err("a view read as data");
            assert!(e.contains("is read as data at"), "{e}");
            let (plan, _) = planned(&form(View::TableComputed));
            let e = plan.expect_err("a view at a computed place of a table");
            assert!(e.contains("a place of a table the code computes"), "{e}");
            let (plan, _) = planned(&form(View::HeapMidSlot));
            let e = plan.expect_err("a view past a slot's start");
            assert!(e.contains("not at the start of a slot"), "{e}");
        }

        /// A read across lanes after X of a register the walk wrote (not an output) is live out,
        /// unless every lane that ran the walk wrote the register first (a write after X under
        /// X's EXEC); a write in only some of those lanes ends nothing.
        #[test]
        fn a_covering_write_ends_a_read_across_lanes() {
            let _on = OnHost32::new();
            let zero = vop1(0x01, RESULT, 128); // v_mov_b32 v20, 0
            let quad = quad_mov(EXTRA, RESULT);
            let covered = Form { view: View::Table, data: false, after: [&[zero][..], &quad].concat(), walk: Vec::new(), before: Vec::new() };
            if let Err(e) = planned(&covered).0 {
                panic!("covered: plan refused: {e}");
            }
            let some = [cmpx(0xD4, 16, 0), zero, sop1(0x03, 126, SAVED)]; // only lanes 0 to 15
            for (what, after) in [("no write", quad.to_vec()), ("a write in some lanes", [&some[..], &quad].concat())] {
                let e = planned(&Form { view: View::Table, data: false, after, walk: Vec::new(), before: Vec::new() }).0.expect_err(what);
                assert!(e.contains("live out: V(20)") && e.contains("any lane"), "{what}: {e}");
            }
        }

        /// A sample whose level of detail its quad's other lanes give reads their coordinates
        /// whether they run it or not: after a write of the walk's registers in some lanes only,
        /// it reads in the others what the walk left, and is refused; a sample at level 0 reads
        /// its own lanes' only, and plans.
        #[test]
        fn an_implicit_level_sample_reads_across_lanes() {
            let _on = OnHost32::new();
            // image_sample[_lz] v[32:35], v[20:21], s[40:47], s[48:51] dmask:0xf dim:2D (MIMG 0x20, 0x27)
            let sample = |op: u32| [0xF000_0000 | op << 18 | 0xF << 8 | 1 << 3, u32::from(RESULT) | 32 << 8 | 10 << 16 | 12 << 21];
            let some = |op: u32| {
                [
                    &[cmpx(0xD4, 16, 0), vop1(0x01, RESULT, 128), vop1(0x01, RESULT + 1, 128)][..], // only lanes 0 to 15
                    &sample(op),
                    &[sop1(0x03, 126, SAVED)],
                ]
                .concat()
            };
            if let Err(e) = planned(&Form { view: View::Table, data: false, after: some(0x27), walk: Vec::new(), before: Vec::new() }).0 {
                panic!("a sample at level 0: plan refused: {e}");
            }
            let e = {
                let _lod = LodHost::new(false);
                planned(&Form { view: View::Table, data: false, after: some(0x20), walk: Vec::new(), before: Vec::new() }).0
            }
            .expect_err("a sample of implicit level");
            assert!(e.contains("live out: V(2") && e.contains("any lane"), "{e}");
            // (with LARP_RT_LOD_HOST the sample reads its own lanes only, as the host takes it)
            let host = {
                let _lod = LodHost::new(true);
                planned(&Form { view: View::Table, data: false, after: some(0x20), ..form(View::Table) }).0
            };
            if let Err(e) = host {
                panic!("a sample of implicit level with LARP_RT_LOD_HOST: plan refused: {e}");
            }
        }

        /// v36: the walk's count of its passes (0 before E, 1 more each pass).
        const COUNT: u8 = 36;

        /// [`OUTPUTS`] and the count, an output the query gives as 0 ([`Meaning::Zero`]).
        const COUNTED: [(u8, Meaning); 6] = [OUTPUTS[0], OUTPUTS[1], OUTPUTS[2], OUTPUTS[3], OUTPUTS[4], (COUNT, Meaning::Zero)];

        /// What the plan says of a walk that counts its passes in [`COUNT`] and runs `also` after
        /// its count's step, then runs `after`, with [`crate::emit::sites::lod_host`] `lod`.
        fn counted_by(also: &[u32], after: &[u32], lod: bool) -> Result<Plan, String> {
            let _lod = LodHost::new(lod);
            let f = Form {
                view: View::Table,
                data: false,
                after: after.to_vec(),
                walk: [&[vop2(0x25, COUNT, 129, COUNT)][..], also].concat(), // v_add_nc_u32 v36, 1, v36
                before: vec![vop1(0x01, COUNT, 128)],                         // v_mov_b32 v36, 0
            };
            planned_listing(&f, &COUNTED).0
        }

        /// `LARP_RT_HEAP` and `LARP_RT_LOD_HOST` are on unless their variable turns them off.
        #[test]
        fn the_switches_are_on_unless_turned_off() {
            for off in ["0", "off", " OFF ", "false", "no"] {
                assert!(!crate::emit::sites::switched_on(Some(off)), "{off:?}");
            }
            for on in [None, Some("1"), Some("on"), Some("yes"), Some("")] {
                assert!(crate::emit::sites::switched_on(on), "{on:?}");
            }
        }

        /// [`LodHost`] puts back what the switch said before it, nested or not.
        #[test]
        fn lod_host_guards_nest() {
            let now = || crate::emit::sites::TEST_RT_LOD_HOST.with(|c| c.get());
            assert_eq!(now(), None);
            {
                let _a = LodHost::new(true);
                {
                    let _b = LodHost::new(false);
                    assert_eq!(now(), Some(false));
                }
                assert_eq!(now(), Some(true));
            }
            assert_eq!(now(), None);
        }

        /// The walk's count, an output the query gives as 0, read across lanes after X (a DPP
        /// quad permutation, `fi:1`) where no write in every lane that ran the walk came first:
        /// refused, but with `LARP_RT_LOD_HOST`. Read in its own lane, or across lanes after such
        /// a write (under X's EXEC), it plans either way; so too where the walk also writes the
        /// count by lane (`v_writelane`, so maybe in a lane outside E's EXEC: afeea48b's v8),
        /// which the host writes in no lane it does not run.
        #[test]
        fn a_read_across_lanes_of_a_count_is_refused_but_with_lod_host() {
            let _on = OnHost32::new();
            let quad = quad_mov(EXTRA, COUNT);
            let own = [vop1(0x01, EXTRA, 256 + u32::from(COUNT))]; // v_mov_b32 v29, v36
            let write = vop1(0x01, COUNT, 256 + 1); // v_mov_b32 v36, v1
            let every = [&[write][..], &quad].concat();
            // (lanes 0 to 15 write it, then read their quad's)
            let some = [&[cmpx(0xD4, 16, 0), write][..], &quad, &[sop1(0x03, 126, SAVED)]].concat();
            // `v_writelane_b32 v36, 0, 12`
            let by_lane = [0xD400_0000 | 0x361 << 16 | u32::from(COUNT), 128 | 140 << 9];
            let mut wrong = Vec::new();
            for (what, also, after) in [
                ("a read in its own lane", &[][..], &own[..]),
                ("a read across lanes after a write in every lane", &[], &every),
                ("a read across lanes after a write in every lane, of a count the walk writes by lane", &by_lane, &every),
            ] {
                for lod in [false, true] {
                    if let Err(e) = counted_by(also, after, lod) {
                        wrong.push(format!("{what} (lod {lod}): refused: {e}"));
                    }
                }
            }
            for (what, also, after) in [
                ("a read across lanes", &[][..], &quad[..]),
                ("a read across lanes after a write in some lanes", &[], &some),
                ("a read across lanes, of a count the walk writes by lane", &by_lane, &quad),
                ("a read across lanes after a write in some lanes, of a count the walk writes by lane", &by_lane, &some),
            ] {
                match counted_by(also, after, false) {
                    Ok(_) => wrong.push(format!("{what}: planned")),
                    Err(e) if !(e.contains("live out: V(36), an output the query gives as 0") && e.contains("(in any lane)")) => {
                        wrong.push(format!("{what}: {e}"))
                    }
                    Err(_) => {}
                }
                if let Err(e) = counted_by(also, after, true) {
                    wrong.push(format!("{what} (lod true): refused: {e}"));
                }
            }
            assert!(wrong.is_empty(), "{wrong:#?}");
        }

        /// A write after X that may leave a lane EXEC holds unwritten ends no read across lanes:
        /// a DPP row shift without bound_ctrl (lane 0 of each row keeps its old value), a write
        /// of a register M0 picks (the IR lists every VGPR from the base up as written).
        #[test]
        fn a_partial_write_ends_no_read_across_lanes() {
            let _on = OnHost32::new();
            let quad = quad_mov(EXTRA, RESULT);
            // v_mov_b32 v20, v1 row_shr:1 row_mask:0xf bank_mask:0xf
            let shift = [vop1(0x01, RESULT, 250), 1 | 0x111 << 8 | 0xF << 24 | 0xF << 28];
            // s_mov_b32 m0, 1; v_movreld_b32 v20, 0 (v21)
            let picked = [sop1(0x03, 124, 129), vop1(0x42, RESULT, 128)];
            let wrong: Vec<String> = [("a row shift", &shift[..]), ("a register M0 picks", &picked[..])]
                .into_iter()
                .filter_map(|(what, first)| {
                    let after = [first, &quad].concat();
                    live_out_20(what, planned(&Form { view: View::Table, data: false, after, walk: Vec::new(), before: Vec::new() }).0)
                })
                .collect();
            assert!(wrong.is_empty(), "{wrong:?}");
        }

        /// Of a case that should be refused with V(20) live out in any lane: what went wrong.
        fn live_out_20(what: &str, plan: Result<Plan, String>) -> Option<String> {
            match plan {
                Ok(_) => Some(format!("{what}: planned")),
                Err(e) if !(e.contains("live out: V(20)") && e.contains("any lane")) => Some(format!("{what}: {e}")),
                Err(_) => None,
            }
        }

        /// A walk that may run in a lane outside EXEC at its E (a write under an EXEC the walk
        /// widens) lets no write after X end a read across lanes of what it writes; a walk that
        /// narrows EXEC and puts it back does, and so does one that writes the register by lane
        /// (`v_writelane`, maybe in a lane outside E's EXEC, which the host writes in neither
        /// translation), or another register (the title's walks keep their stacks so).
        #[test]
        fn a_walk_that_widens_exec_ends_nothing() {
            let _on = OnHost32::new();
            let zero = vop1(0x01, RESULT, 128); // v_mov_b32 v20, 0
            let after = [&[zero][..], &quad_mov(EXTRA, RESULT)].concat();
            let walked = |walk: Vec<u32>| planned(&Form { view: View::Table, data: false, after: after.clone(), walk, before: Vec::new() }).0;
            // `v_writelane_b32 v<dst>, 0, 12`
            let lane_write = |dst: u8| vec![0xD400_0000 | 0x361 << 16 | u32::from(dst), 128 | 140 << 9];
            // v_cmp_gt_u32 vcc_lo, 16, v0; s_and_saveexec_b32 s32, vcc_lo; v_mov_b32 v20, 0;
            // s_or_b32 exec_lo, exec_lo, s32
            let narrows = vec![vopc(0xC4, 144, 0), sop1(0x3C, 32, 106), zero, sop2(0x10, 126, 126, 32)];
            for (what, walk) in [("narrows", narrows), ("the register by lane", lane_write(RESULT)), ("another register by lane", lane_write(33))] {
                if let Err(e) = walked(walk) {
                    panic!("{what}: plan refused: {e}");
                }
            }
            // s_or_saveexec_b32 s32, -1; v_mov_b32 v20, 0; s_mov_b32 exec_lo, s32
            let widens = vec![sop1(0x3D, 32, 193), zero, sop1(0x03, 126, 32)];
            if let Some(wrong) = live_out_20("a wider EXEC", walked(widens)) {
                panic!("{wrong}");
            }
        }

        /// What a walk writes by lane (`v_writelane`) in a lane outside EXEC at its E (here lane
        /// 20, E's EXEC lanes 0 to 15) keeps no read across lanes after X by default, where a
        /// write after X in every lane of the walk ends it in those lanes: the host writes in no
        /// lane it does not run, in the queries as in the reference, so both read there what the
        /// lane held at E (the card's `DppOutside`). So the walk's count (an output the query
        /// gives as 0) and its scratch v20 (no output), read by a DPP move or v[20:21] by a sample
        /// of implicit level, plan with `LARP_RT_LOD_HOST` off. Where a lane of the walk may skip
        /// that write (no write, or one in lanes 0 to 7 only), what it left is read there: the
        /// count's reads and the sample are refused, and plan with the switch; a DPP move of the
        /// scratch is refused either way (the switch takes samples and the count only).
        #[test]
        fn what_a_walk_writes_by_lane_outside_exec_keeps_no_read() {
            let _on = OnHost32::new();
            // v_cmpx_gt_u32 exec_lo, 16, v0: E's EXEC lanes 0 to 15
            let narrow = cmpx(0xD4, 16, 0);
            // `v_writelane_b32 v<dst>, 0, 20`
            let by_lane = |dst: u8| [0xD400_0000 | 0x361 << 16 | u32::from(dst), 128 | 148 << 9];
            // (after X: lanes 0 to 7 run `writes` and `read`, then EXEC back to E's)
            let some = |writes: &[u32], read: &[u32]| [&[cmpx(0xD4, 8, 0)][..], writes, read, &[sop1(0x03, 126, SAVED)]].concat();
            let count = vop1(0x01, COUNT, 256 + 1); // v_mov_b32 v36, v1
            let both = [vop1(0x01, RESULT, 128), vop1(0x01, RESULT + 1, 128)]; // v_mov_b32 v20, 0; v_mov_b32 v21, 0
            let counted_of = |after: Vec<u32>, lod: bool| {
                let _lod = LodHost::new(lod);
                let f = Form {
                    view: View::Table,
                    data: false,
                    after,
                    walk: [&[vop2(0x25, COUNT, 129, COUNT)][..], &by_lane(COUNT)].concat(), // v_add_nc_u32 v36, 1, v36
                    before: vec![vop1(0x01, COUNT, 128), narrow],                            // v_mov_b32 v36, 0
                };
                planned_listing(&f, &COUNTED).0
            };
            let scratch_of = |after: Vec<u32>, lod: bool| {
                let _lod = LodHost::new(lod);
                planned(&Form { view: View::Table, data: false, after, walk: by_lane(RESULT).to_vec(), before: vec![narrow] }).0
            };
            let mut wrong = Vec::new();
            let mut plans = |what: &str, plan: Result<Plan, String>| {
                if let Err(e) = plan {
                    wrong.push(format!("{what}: refused: {e}"));
                }
            };
            for lod in [false, true] {
                plans(&format!("the count, a DPP move after a write in every lane (lod {lod})"), counted_of([&[count][..], &quad_mov(EXTRA, COUNT)].concat(), lod));
                plans(&format!("the scratch, a DPP move after a write in every lane (lod {lod})"), scratch_of([&[both[0]][..], &quad_mov(EXTRA, RESULT)].concat(), lod));
                plans(&format!("the scratch, a sample after a write in every lane (lod {lod})"), scratch_of([&both[..], &IMPLICIT].concat(), lod));
            }
            let lod_plans = [
                ("the count, a DPP move", counted_of(quad_mov(EXTRA, COUNT).to_vec(), true)),
                ("the count, a DPP move after a write in some lanes", counted_of(some(&[count], &quad_mov(EXTRA, COUNT)), true)),
                ("the scratch, a sample after a write in some lanes", scratch_of(some(&both, &IMPLICIT), true)),
            ];
            for (what, plan) in lod_plans {
                plans(&format!("{what} (lod true)"), plan);
            }
            let count_refusal = |e: &str| e.contains("live out: V(36), an output the query gives as 0") && e.contains("(in any lane)");
            let scratch_refusal = |e: &str| e.contains("live out: V(2") && e.contains("any lane");
            let refused = [
                ("the count, a DPP move", counted_of(quad_mov(EXTRA, COUNT).to_vec(), false), true),
                ("the count, a DPP move after a write in some lanes", counted_of(some(&[count], &quad_mov(EXTRA, COUNT)), false), true),
                ("the scratch, a sample after a write in some lanes", scratch_of(some(&both, &IMPLICIT), false), false),
                ("the scratch, a DPP move (lod false)", scratch_of(quad_mov(EXTRA, RESULT).to_vec(), false), false),
                ("the scratch, a DPP move (lod true)", scratch_of(quad_mov(EXTRA, RESULT).to_vec(), true), false),
            ];
            for (what, plan, of_count) in refused {
                match plan {
                    Ok(_) => wrong.push(format!("{what}: planned")),
                    Err(e) if !(if of_count { count_refusal(&e) } else { scratch_refusal(&e) }) => wrong.push(format!("{what}: {e}")),
                    Err(_) => {}
                }
            }
            assert!(wrong.is_empty(), "{wrong:#?}");
        }

        /// v33: a register the walks of [`by_lane_cases`] write by lane only.
        const LANE_REG: u8 = 33;

        /// `v_writelane_b32 v33, 0, <lane>`.
        fn lane_reg_write(lane: u32) -> [u32; 2] {
            [0xD400_0000 | 0x361 << 16 | u32::from(LANE_REG), 128 | (128 + lane) << 9]
        }

        /// Of the forms of [`by_lane_cases`]: what went wrong (planned where it should be
        /// refused with v33 live out in any lane, or the other way).
        fn by_lane_cases(cases: Vec<(String, Form, bool)>, wave64: bool) -> Vec<String> {
            cases
                .into_iter()
                .filter_map(|(what, f, plans)| match (planned_of(made_wave(&f, &OUTPUTS[..], None, wave64)).0, plans) {
                    (Ok(_), true) => None,
                    (Err(e), true) => Some(format!("{what}: refused: {e}")),
                    (Ok(_), false) => Some(format!("{what}: planned")),
                    (Err(e), false) if !(e.contains("live out: V(33)") && e.contains("any lane")) => Some(format!("{what}: {e}")),
                    (Err(_), false) => None,
                })
                .collect()
        }

        /// A lane the walk writes by lane (`v_writelane`) that is in E's EXEC is a lane of the
        /// walk, whether or not it is still in the walk's EXEC there (it leaves the walk's loop
        /// after its first pass, the write may come in a later one: the console writes it, the
        /// host in neither translation): a read across lanes after X of the register (v33, which
        /// the walk writes by lane 12 only) needs a write there in every lane of E's EXEC, in a
        /// wave32 program and in a wave64 one, of lane 40 too (the high dword). So: no write, or
        /// one in lanes 0 to 7 only, refused; one in every lane, planned. A lane outside E's EXEC
        /// (E's EXEC lanes 0 to 15) needs none, of the low dword or the high one.
        #[test]
        fn a_lane_written_by_lane_in_exec_at_e_needs_the_write() {
            let _on = OnHost32::new();
            let _lod = LodHost::new(false);
            let read = quad_mov(EXTRA, LANE_REG);
            let every = [&[vop1(0x01, LANE_REG, 128)][..], &read].concat(); // v_mov_b32 v33, 0
            let some = [&[cmpx(0xD4, 8, 0), vop1(0x01, LANE_REG, 128)][..], &read, &[sop1(0x03, 126, SAVED)]].concat();
            let narrow = cmpx(0xD4, 16, 0); // E's EXEC: lanes 0 to 15
            let form = |before: Vec<u32>, lane: u32, after: Vec<u32>| Form { view: View::Table, data: false, after, walk: lane_reg_write(lane).to_vec(), before };
            let mut wrong = Vec::new();
            for wave64 in [false, true] {
                let mut cases = Vec::new();
                let lanes: &[u32] = if wave64 { &[12, 40] } else { &[12] };
                for &lane in lanes {
                    cases.extend([
                        (format!("lane {lane} of E's EXEC, no write (wave64 {wave64})"), form(Vec::new(), lane, read.to_vec()), false),
                        (format!("lane {lane} of E's EXEC, a write in lanes 0 to 7 (wave64 {wave64})"), form(Vec::new(), lane, some.clone()), false),
                        (format!("lane {lane} of E's EXEC, a write in every lane (wave64 {wave64})"), form(Vec::new(), lane, every.clone()), true),
                    ]);
                }
                let outside: &[u32] = if wave64 { &[20, 40] } else { &[20] };
                for &lane in outside {
                    cases.extend([
                        (format!("lane {lane} outside E's EXEC, no write (wave64 {wave64})"), form(vec![narrow], lane, read.to_vec()), false),
                        (format!("lane {lane} outside E's EXEC, a write in every lane (wave64 {wave64})"), form(vec![narrow], lane, every.clone()), true),
                    ]);
                }
                wrong.extend(by_lane_cases(cases, wave64));
            }
            assert!(wrong.is_empty(), "{wrong:#?}");
        }

        /// E in a loop (on an SGPR, the same in every lane) whose passes narrow E's lanes: lanes 0
        /// to 15, then 0 to 7. The walk writes v33 by lane 12, a lane of the walk in the first
        /// pass and outside E's EXEC in the second, where it holds what the first pass's write
        /// after X left (in both translations: the host writes it in neither, the console writes
        /// the walk's value). Where E is in a per-lane branch of the loop (`v_cmp`, a save of EXEC
        /// ANDed with it, `s_cbranch_execz` past the arm), a write after X in the arm, in every
        /// lane of E's EXEC, ends a read across lanes of v33 in each pass: planned; with no write,
        /// refused. Where a `v_cmpx` in the loop narrows EXEC instead, the write is not proven
        /// to cover E's lanes (EXEC at E is made in the loop: [`Lanes::exec_covers`]' third
        /// condition), and the read is refused with the write too, conservatively: the same as
        /// with no write by lane at all.
        #[test]
        fn a_lane_of_an_earlier_pass_outside_exec_at_e_needs_no_more() {
            let _on = OnHost32::new();
            let _lod = LodHost::new(false);
            let read = quad_mov(EXTRA, LANE_REG);
            let write = vop1(0x01, LANE_REG, 128); // v_mov_b32 v33, 0
            // s_sub_u32 s50, s50, 8; s_cmp_lg_u32 s50, 0 (then s_cbranch_scc1 to the loop's head)
            let step = [sop2(0x01, 50, 50, 136), 0xBF07_0000 | 128 << 8 | 50];
            // `before` (its words up to the loop's head first) and `after` of a form whose `after`
            // and `before` have their branches' offsets: `jump(head, skip, branch)` the words of
            // `before` and `after` with branches from `before`'s end to `skip` (a place in `after`)
            // and from `branch` (`after`'s last word) back to `head` (a place in `before`).
            type Jump<'a> = &'a dyn Fn(i64, i64, i64) -> (Vec<u32>, Vec<u32>);
            let form = |walk: &[u32], jump: Jump, head_at: usize, skip_at: usize| {
                let f = |(before, after): (Vec<u32>, Vec<u32>)| Form { view: View::Table, data: false, after, walk: walk.to_vec(), before };
                let (before, after) = jump(0, 0, 0);
                let m = words(&f((before.clone(), after.clone())));
                // (`before` ends just before the save of EXEC at E; `after` starts three words
                // past X)
                let first = m.entry as i64 - 4 - 4 * before.len() as i64;
                let after_at = (m.exit + 12) as i64;
                f(jump(first + 4 * head_at as i64, after_at + 4 * skip_at as i64, after_at + 4 * (after.len() as i64 - 1)))
            };
            let mut cases = Vec::new();
            for (what, writes) in [("a write in every lane of E's EXEC", &[write][..]), ("no write", &[])] {
                // s_mov_b32 s50, 16; the head: v_cmp_gt_u32 vcc_lo, s50, v0; s_and_saveexec_b32
                // s52, vcc_lo; s_cbranch_execz to the arm's end; after X, the arm's end:
                // s_or_b32 exec_lo, exec_lo, s52
                let arm = |head: i64, skip: i64, branch: i64| {
                    let before = vec![sop1(0x03, 50, 128 + 16), vopc(0xC4, 50, 0), sop1(0x3C, 52, 106)];
                    // (the branch, two words past the head)
                    let execz = head + 8;
                    let before = [&before[..], &[sopp(8, ((skip - execz - 4) / 4) as i16)]].concat();
                    let after = [writes, &read, &[sop2(0x10, 126, 126, 52)], &step, &[sopp(5, ((head - branch - 4) / 4) as i16)]].concat();
                    (before, after)
                };
                cases.push((format!("in an arm, {what}"), form(&lane_reg_write(12), &arm, 1, writes.len() + read.len()), !writes.is_empty()));
            }
            // s_mov_b32 s50, 16; the head: v_cmpx_gt_u32 exec_lo, s50, v0
            let narrowed = |head: i64, _: i64, branch: i64| {
                let before = vec![sop1(0x03, 50, 128 + 16), vopc(0xD4, 50, 0)];
                let after = [&[write][..], &read, &step, &[sopp(5, ((head - branch - 4) / 4) as i16)]].concat();
                (before, after)
            };
            cases.push(("narrowed by a v_cmpx, a write in every lane of E's EXEC".to_string(), form(&lane_reg_write(12), &narrowed, 1, 0), false));
            // (the same, the walk writing v33 in its own lanes: v_mov_b32 v33, 0)
            cases.push(("narrowed by a v_cmpx, a write in every lane, of a register the walk writes in its own lanes".to_string(), form(&[write], &narrowed, 1, 0), false));
            let wrong = by_lane_cases(cases, false);
            assert!(wrong.is_empty(), "{wrong:#?}");
        }

        /// `image_sample v[32:35], v[20:21], s[40:47], s[48:51] dmask:0xf dim:2D` (MIMG 0x20): a
        /// sample whose level of detail its quad's other lanes give.
        const IMPLICIT: [u32; 2] = [0xF000_0000 | 0x20 << 18 | 0xF << 8 | 1 << 3, RESULT as u32 | 32 << 8 | 10 << 16 | 12 << 21];

        /// `s_cmp_eq_u32 s20, 0` (the group's x: the same in every lane).
        const SCALAR_TEST: u32 = 0xBF06_0000 | 128 << 8 | 20;

        /// Words after X: `before`, a branch (`branch`, then `s_cbranch_scc1` or, `vcc`,
        /// `s_cbranch_vccz`) over `writes` and an [`IMPLICIT`] sample of v[20:21] to the code after.
        fn branch_over(before: &[u32], branch: &[u32], vcc: bool, writes: &[u32]) -> Vec<u32> {
            let over = (writes.len() + IMPLICIT.len()) as i16;
            [before, branch, &[sopp(if vcc { 6 } else { 5 }, over)], writes, &IMPLICIT].concat()
        }

        /// v20 and v21 written whole: `v_mov_b32 v20, 0; v_mov_b32 v21, 0`.
        const BOTH: [u32; 2] = [0x7E00_0000 | (RESULT as u32) << 17 | 0x01 << 9 | 128, 0x7E00_0000 | (RESULT as u32 + 1) << 17 | 0x01 << 9 | 128];

        /// A branch the whole wave takes or not (on SCC of a compare of an SGPR; on VCC of a
        /// compare of an SGPR with a constant, ANDed with EXEC: the structuriser's per-lane atom
        /// of a scalar compare) before a write of v20 and v21 under the EXEC X put back, which
        /// an implicit-level sample then reads: every lane that ran the walk runs the write
        /// where the sample runs, and the write ends its read across lanes (`Lanes::exec_kept`:
        /// EXEC at the write is a copy of EXEC at E).
        #[test]
        fn a_wave_branch_before_a_covering_write_ends_a_read_across_lanes() {
            let _on = OnHost32::new();
            // (the sample a read across lanes: `LARP_RT_LOD_HOST` off, on by default)
            let _lod = LodHost::new(false);
            // v_cmp_ne_u32 vcc_lo, s20, 0 (VOP3); s_and_b32 vcc_lo, exec_lo, vcc_lo
            let by_vcc = [0xD400_0000 | 0xC5 << 16 | 106, 20 | 128 << 9, sop2(0x0E, 106, 126, 106)];
            for (what, branch, vcc) in [("on SCC", &[SCALAR_TEST][..], false), ("on a scalar compare's VCC", &by_vcc[..], true)] {
                let after = branch_over(&[], branch, vcc, &BOTH);
                if let Err(e) = planned(&Form { view: View::Table, data: false, after, walk: Vec::new(), before: Vec::new() }).0 {
                    panic!("{what}: plan refused: {e}");
                }
            }
        }

        /// The same branch, but the write runs where EXEC holds lanes 0 to 15 only: narrowed by a
        /// `v_cmpx` after the branch, or put back from a copy saved while it was so narrowed
        /// (`s_mov_b32 s52, exec_lo` past the `v_cmpx`, then EXEC put back from X's, then the
        /// branch, then `s_mov_b32 exec_lo, s52`). Lanes that ran the walk keep what it left in
        /// v20, which the sample reads in their quads: refused.
        #[test]
        fn a_narrowed_write_after_a_wave_branch_ends_nothing() {
            let _on = OnHost32::new();
            // (the sample a read across lanes: `LARP_RT_LOD_HOST` off, on by default)
            let _lod = LodHost::new(false);
            let lanes = cmpx(0xD4, 16, 0); // v_cmpx_gt_u32 exec_lo, 16, v0
            let back = sop1(0x03, 126, SAVED); // s_mov_b32 exec_lo, s30
            let narrowed = branch_over(&[], &[SCALAR_TEST], false, &[lanes, BOTH[0], BOTH[1], back]);
            let copy = [lanes, sop1(0x03, 52, 126), back];
            let restored = branch_over(&copy, &[SCALAR_TEST], false, &[sop1(0x03, 126, 52), BOTH[0], BOTH[1], back]);
            let wrong: Vec<String> = [("narrowed after the branch", narrowed), ("put back from a narrowed copy", restored)]
                .into_iter()
                .filter_map(|(what, after)| match planned(&Form { view: View::Table, data: false, after, walk: Vec::new(), before: Vec::new() }).0 {
                    Ok(_) => Some(format!("{what}: planned")),
                    Err(e) if !(e.contains("live out: V(2") && e.contains("any lane")) => Some(format!("{what}: {e}")),
                    Err(_) => None,
                })
                .collect();
            assert!(wrong.is_empty(), "{wrong:?}");
        }

        /// EXEC at E narrowed before it (a `v_cmpx`, lanes 0 to 15, saved in s52), and the write
        /// after the wave branch under that copy: every lane that ran the walk runs the write
        /// (`covering_mask`'s T: the narrowed EXEC). Not where EXEC at E is then widened again by
        /// an OR with the copy saved before the `v_cmpx` (s53): T, s52, is one of what EXEC at E
        /// is made of, but lanes 16 to 31 ran the walk and miss the write (rule 2: EXEC at E holds
        /// no lane T does not).
        #[test]
        fn a_write_ends_a_read_across_lanes_only_where_exec_at_e_is_within_its_exec() {
            let _on = OnHost32::new();
            // (the sample a read across lanes: `LARP_RT_LOD_HOST` off, on by default)
            let _lod = LodHost::new(false);
            let lanes = cmpx(0xD4, 16, 0); // v_cmpx_gt_u32 exec_lo, 16, v0
            let narrowed = vec![lanes, sop1(0x03, 52, 126)]; // s_mov_b32 s52, exec_lo
            // (s_mov_b32 s53, exec_lo first; s_or_b32 exec_lo, s52, s53 last)
            let widened = [&[sop1(0x03, 53, 126)][..], &narrowed[..], &[sop2(0x10, 126, 52, 53)][..]].concat();
            let after = branch_over(&[], &[SCALAR_TEST], false, &[sop1(0x03, 126, 52), BOTH[0], BOTH[1], sop1(0x03, 126, SAVED)]);
            let form = |before: Vec<u32>| Form { view: View::Table, data: false, after: after.clone(), walk: Vec::new(), before };
            if let Err(e) = planned(&form(narrowed)).0 {
                panic!("EXEC at E narrowed: plan refused: {e}");
            }
            match planned(&form(widened)).0 {
                Ok(_) => panic!("EXEC at E widened past the write's: planned"),
                Err(e) => assert!(e.contains("live out: V(2") && e.contains("any lane"), "{e}"),
            }
        }

        /// Words after X: a loop whose counter s50 runs from 0 by 1 until it equals `limit` (an
        /// operand code), each pass running `head`, then `mask` (which makes the mask s51) and
        /// `select` (which writes v20 from v1 where the mask says); then v29, which the program
        /// stores, takes v20. A [`LEAVE`] in `head` branches to that last move.
        fn counted_loop(limit: u32, head: &[u32], mask: &[u32], select: &[u32]) -> Vec<u32> {
            let mut w = vec![sop1(0x03, 50, 128)]; // s_mov_b32 s50, 0
            let top = w.len();
            w.extend(head);
            w.extend(mask);
            w.extend(select);
            w.push(sop2(0x02, 50, 50, 129)); // s_add_i32 s50, s50, 1
            w.push(0xBF06_0000 | limit << 8 | 50); // s_cmp_eq_u32 s50, <limit>
            let back = top as i64 - (w.len() as i64 + 1);
            w.push(sopp(4, back as i16)); // s_cbranch_scc0 (the loop's head)
            let out = w.len();
            for k in top..top + head.len() {
                if w[k] == LEAVE {
                    w[k] = sopp(8, (out - (k + 1)) as i16);
                }
            }
            w.push(vop1(0x01, EXTRA, 256 + u32::from(RESULT))); // v_mov_b32 v29, v20
            w
        }

        /// In the `head` of [`counted_loop`]: `s_cbranch_execz` to the code after the loop.
        const LEAVE: u32 = 0xBF88_0000;

        /// The same mask in every lane: EXEC in the pass whose counter is `pass`, 0 in the others
        /// (`s_cmp_eq_u32 s50, <pass>; s_cselect_b32 s51, exec_lo, 0`).
        fn uniform(pass: u32) -> Vec<u32> {
            vec![0xBF06_0000 | (128 + pass) << 8 | 50, sop2(0x0A, 51, 126, 128)]
        }

        /// `v_cndmask_b32 v20, v20, v1, s51` (VOP3).
        const SELECT: [u32; 2] = [0xD501_0000 | RESULT as u32, (256 + RESULT as u32) | (256 + 1) << 9 | 51 << 18];

        /// A loop that counts to a literal and writes v20 in one of its passes with a select whose
        /// mask that pass makes EXEC (0 in the others) leaves no value of the walk's in v20 after
        /// it, though each earlier pass reads v20 to keep it: the plan follows the loop pass by
        /// pass. The mask read directly (VOP3) or through a copy into VCC (VOP2).
        #[test]
        fn a_counted_loop_that_overwrites_a_stale_value_plans() {
            let _on = OnHost32::new();
            // s_mov_b32 vcc_lo, s51; v_cndmask_b32 v20, v20, v1, vcc_lo
            let by_vcc = [sop1(0x03, 106, 51), vop2(0x01, RESULT, 256 + u32::from(RESULT), 1)];
            for (what, pass, select) in [("VOP3, pass 2 of 4", 2, &SELECT[..]), ("VOP2 by VCC, pass 3 of 4", 3, &by_vcc[..])] {
                let after = counted_loop(128 + 4, &[], &uniform(pass), select);
                if let Err(e) = planned(&Form { view: View::Table, data: false, after, walk: Vec::new(), before: Vec::new() }).0 {
                    panic!("{what}: plan refused: {e}");
                }
            }
        }

        /// What the walk leaves in v20 is refused as live out where the loop may keep it: no pass
        /// overwrites it (the counter never equals 9 in 4 passes); the mask is a compare's, not
        /// the same in every lane; the loop makes more passes than the plan follows (20); its
        /// count is not a literal (s20); a pass stores v20 before the pass that overwrites it.
        /// And where the pass that overwrites it would plan but the loop is not followed so, or a
        /// pass reads it other than as a value to move: the mask's EXEC is narrowed by a `v_cmpx`
        /// and put back before the select, which then runs in lanes the mask holds not; a way out
        /// of the loop besides its back edge (`s_cbranch_execz`); a loop inside it; a read across
        /// lanes of a copy of v20 (DPP, `v_readlane_b32`).
        #[test]
        fn a_stale_value_a_counted_loop_may_keep_is_refused() {
            let _on = OnHost32::new();
            // v_cmp_gt_u32 s51, 16, v0 (VOP3): lanes 0 to 15
            let lanes = [0xD4C4_0000 | 51, (128 + 16) | 256 << 9];
            let store = mubuf(0x1C, RESULT, 2, 12, 28); // buffer_store_dword v20, v2, s[12:15], 0 offen offset:28
            // s_mov_b32 s52, exec_lo; v_cmpx_gt_u32 exec_lo, 16, v0; the mask; s_mov_b32 exec_lo, s52
            let narrowed = [&[sop1(0x03, 52, 126), cmpx(0xD4, 16, 0)][..], &uniform(2), &[sop1(0x03, 126, 52)]].concat();
            // s_mov_b32 s53, 0; s_add_i32 s53, s53, 1; s_cmp_eq_u32 s53, 2; s_cbranch_scc0 (back to the add)
            let inner = [sop1(0x03, 53, 128), sop2(0x02, 53, 53, 129), 0xBF06_0000 | 130 << 8 | 53, sopp(4, -3)];
            let copy = vop1(0x01, 33, 256 + u32::from(RESULT)); // v_mov_b32 v33, v20
            let dpp = [&[copy][..], &quad_mov(34, 33)].concat();
            // v_readlane_b32 s54, v33, 0
            let lane = [copy, 0xD400_0000 | 0x360 << 16 | 54, (256 + 33) | 128 << 9];
            let cases: [(&str, Vec<u32>); 10] = [
                ("no pass overwrites it", counted_loop(128 + 4, &[], &uniform(9), &SELECT)),
                ("a mask not the same in every lane", counted_loop(128 + 4, &[], &lanes, &SELECT)),
                ("more passes than followed", counted_loop(128 + 20, &[], &uniform(2), &SELECT)),
                ("a count not a literal", counted_loop(20, &[], &uniform(2), &SELECT)),
                ("a store of it", counted_loop(128 + 4, &store, &uniform(2), &SELECT)),
                ("a select under more lanes than the mask's EXEC", counted_loop(128 + 4, &[], &narrowed, &SELECT)),
                ("a way out besides the back edge", counted_loop(128 + 4, &[LEAVE], &uniform(2), &SELECT)),
                ("a loop inside", counted_loop(128 + 4, &inner, &uniform(2), &SELECT)),
                ("a DPP read of a copy", counted_loop(128 + 4, &dpp, &uniform(2), &SELECT)),
                ("a lane read of a copy", counted_loop(128 + 4, &lane, &uniform(2), &SELECT)),
            ];
            let wrong: Vec<String> = cases
                .into_iter()
                .filter_map(|(what, after)| match planned(&Form { view: View::Table, data: false, after, walk: Vec::new(), before: Vec::new() }).0 {
                    Ok(_) => Some(format!("{what}: planned")),
                    Err(e) if !e.contains("live out: V(20)") => Some(format!("{what}: {e}")),
                    Err(_) => None,
                })
                .collect();
            assert!(wrong.is_empty(), "{wrong:?}");
        }

        /// Words after X: `narrow` (which narrows EXEC, and may end in a branch that skips what
        /// follows up to EXEC put back), then v20 written from v1, `between`, and v20 read by
        /// `v_readfirstlane_b32`; EXEC put back; then a loop that overwrites v20 in every lane
        /// ([`counted_loop`]).
        fn first_lane(narrow: &[u32], between: &[u32]) -> Vec<u32> {
            let mut w = narrow.to_vec();
            w.push(vop1(0x01, RESULT, 256 + 1)); // v_mov_b32 v20, v1
            w.extend(between);
            w.push(vop1(0x02, 54, 256 + u32::from(RESULT))); // v_readfirstlane_b32 s54, v20
            w.push(sop1(0x03, 126, SAVED)); // s_mov_b32 exec_lo, s30
            w.extend(counted_loop(128 + 4, &[], &uniform(2), &SELECT));
            w
        }

        /// A first-lane read of v20 where EXEC holds a lane reads a lane that wrote v20 first; where
        /// EXEC may be empty it reads lane 0, which may hold what the walk left: refused unless an
        /// `s_cbranch_execz` skips the read where no lane runs. Not where a `v_cmpx` narrows EXEC
        /// again past the `s_cbranch_execz`, after the write (each lane that reaches the write in
        /// the per-lane form runs it, but the read may run with no lane), nor in the `v_cmpx`'s own
        /// block.
        #[test]
        fn a_first_lane_read_where_exec_may_be_empty_is_refused() {
            let _on = OnHost32::new();
            let lanes = cmpx(0xD4, 16, 0); // v_cmpx_gt_u32 exec_lo, 16, v0
            let skip = |n: i16| sopp(8, n); // s_cbranch_execz (to the s_mov_b32 exec_lo)
            if let Err(e) = planned(&Form { view: View::Table, data: false, after: first_lane(&[lanes, skip(2)], &[]), walk: Vec::new(), before: Vec::new() }).0 {
                panic!("past s_cbranch_execz: plan refused: {e}");
            }
            let again = cmpx(0xD3, 8, 0); // v_cmpx_le_u32 exec_lo, 8, v0
            let wrong: Vec<String> = [("narrowed again", first_lane(&[lanes, skip(3)], &[again])), ("in the v_cmpx's block", first_lane(&[lanes], &[]))]
                .into_iter()
                .filter_map(|(what, after)| match planned(&Form { view: View::Table, data: false, after, walk: Vec::new(), before: Vec::new() }).0 {
                    Ok(_) => Some(format!("{what}: planned")),
                    Err(e) if !e.contains("live out: V(20)") => Some(format!("{what}: {e}")),
                    Err(_) => None,
                })
                .collect();
            assert!(wrong.is_empty(), "{wrong:?}");
        }

        /// The outputs of the second site of [`second_walk`]: v54 its hit, v20 (where the first
        /// walk's node test leaves its result) its iteration count.
        const SECOND: [(u8, Meaning); 2] = [(54, Meaning::Hit), (RESULT, Meaning::Zero)];

        /// Words after X (from byte `start` on): `before`, then a second walk from the root (the
        /// first's, its node test's result in v50 to v53, its outputs [`SECOND`]), where `guarded`
        /// under EXEC narrowed to lanes 0 to 15 by a `v_cmpx` and put back after its X; then v29,
        /// which the program stores, takes v20. With the offsets of its E and X.
        fn second_walk(start: usize, guarded: bool, before: &[u32]) -> (Vec<u32>, usize, usize) {
            let mut w: Vec<u32> = before.to_vec();
            let at = |w: &Vec<u32>| start + w.len() * 4;
            w.push(vop1(0x01, NODE, 16)); // v_mov_b32 v8, s16
            w.push(vop1(0x01, NODE + 1, 17)); // v_mov_b32 v9, s17
            if guarded {
                w.push(sop1(0x03, 33, 126)); // s_mov_b32 s33, exec_lo
                w.push(cmpx(0xD4, 16, 0)); // v_cmpx_gt_u32 exec_lo, 16, v0
            }
            w.push(sop1(0x03, 32, 126)); // s_mov_b32 s32, exec_lo
            let entry = at(&w);
            w.extend(bvh64(50, NODE, 16));
            w.push(WAIT);
            for (dst, src) in [(54, 50u8), (RESULT, 51), (NODE, 50), (NODE + 1, 51)] {
                w.push(vop1(0x01, dst, 256 + u32::from(src)));
            }
            w.push(vopc(0xC2, 0xC1, 50));
            w.push(sop2(0x14, 126, 126, 106));
            let back = (entry as i64 - at(&w) as i64 - 4) / 4;
            w.push(sopp(9, back as i16));
            let exit = at(&w);
            w.push(sop1(0x03, 126, 32)); // s_mov_b32 exec_lo, s32
            if guarded {
                w.push(sop1(0x03, 126, 33)); // s_mov_b32 exec_lo, s33
            }
            w.push(vop1(0x01, EXTRA, 256 + u32::from(RESULT))); // v_mov_b32 v29, v20
            (w, entry, exit)
        }

        /// What the first walk leaves in v20 (no output of its site) reaches a second query whose
        /// v20 is an output it does not read at E. Where E is reached in every lane of EXEC the
        /// query writes v20 in each lane that reaches it, and the program plans; where a lane may
        /// reach E outside EXEC (a `v_cmpx` ahead of it), the query keeps there what v20 held,
        /// which is read after its X: refused. A copy of v20 into the second query's t max (v10)
        /// is refused too.
        #[test]
        fn a_stale_value_a_later_query_keeps_or_reads_is_refused() {
            let _on = OnHost32::new();
            // (the first site's X, and the three words after it before `after`)
            let start = words(&form(View::Table)).exit + 12;
            let two = |guarded: bool, before: &[u32]| {
                let (after, e, x) = second_walk(start, guarded, before);
                planned_with(&Form { view: View::Table, data: false, after, walk: Vec::new(), before: Vec::new() }, Some((e, x, &SECOND[..]))).0
            };
            if let Err(e) = two(false, &[]) {
                panic!("E reached in every lane of EXEC: plan refused: {e}");
            }
            let copy = [vop1(0x01, RAY, 256 + u32::from(RESULT))]; // v_mov_b32 v10, v20
            let wrong: Vec<String> = [("an output a guarded query keeps", two(true, &[])), ("a copy into its t max", two(false, &copy))]
                .into_iter()
                .filter_map(|(what, plan)| match plan {
                    Ok(_) => Some(format!("{what}: planned")),
                    Err(e) if !(e.contains("site 0") && e.contains("live out: V(20)")) => Some(format!("{what}: {e}")),
                    Err(_) => None,
                })
                .collect();
            assert!(wrong.is_empty(), "{wrong:?}");
        }

        /// The outputs of [`second_in_some_lanes`]' site: v54 its hit (not v20, which its walk
        /// writes too).
        const SECOND_HIT: [(u8, Meaning); 1] = [(54, Meaning::Hit)];

        /// Words after X (from byte `start` on): `ended`, then under EXEC narrowed to lanes 0 to
        /// 15 by a `v_cmpx` a second walk (as [`second_walk`]'s, its outputs [`SECOND_HIT`]) and,
        /// at its X, a write of v20 in those lanes (every lane of the second walk); then EXEC put
        /// back and v29 takes v20 of its quad's other lane (a read across lanes).
        /// With the offsets of its E and X. In a `wave64` program EXEC is saved and put back by
        /// pairs (s[32:33] at E, s[34:35] before the `v_cmpx`; s32 and s33 in a wave32 one).
        /// (fb515ca9's V25: site 3's X 0x6c10 in an ELSE arm, the THEN arm's lanes of site 0 skip
        /// it, 0x2db8 at site 0's X wrote V25 in all of them.)
        fn second_in_some_lanes(start: usize, ended: &[u32], wave64: bool) -> (Vec<u32>, usize, usize) {
            let mut w: Vec<u32> = ended.to_vec();
            let at = |w: &Vec<u32>| start + w.len() * 4;
            // (s_mov_b32, or s_mov_b64 of pairs)
            let mov = |dst: u32, src: u32| sop1(if wave64 { 0x04 } else { 0x03 }, dst, src);
            let outer = if wave64 { 34 } else { 33 };
            w.push(vop1(0x01, NODE, 16)); // v_mov_b32 v8, s16
            w.push(vop1(0x01, NODE + 1, 17)); // v_mov_b32 v9, s17
            w.push(mov(outer, 126)); // s_mov_b32 s33, exec_lo
            w.push(cmpx(0xD4, 16, 0)); // v_cmpx_gt_u32 exec_lo, 16, v0
            w.push(mov(32, 126)); // s_mov_b32 s32, exec_lo
            let entry = at(&w);
            w.extend(bvh64(50, NODE, 16));
            w.push(WAIT);
            for (dst, src) in [(54, 50u8), (RESULT, 51), (NODE, 50), (NODE + 1, 51)] {
                w.push(vop1(0x01, dst, 256 + u32::from(src)));
            }
            w.push(vopc(0xC2, 0xC1, 50));
            w.push(sop2(0x14, 126, 126, 106));
            let back = (entry as i64 - at(&w) as i64 - 4) / 4;
            w.push(sopp(9, back as i16));
            let exit = at(&w);
            w.push(mov(126, 32)); // s_mov_b32 exec_lo, s32
            w.push(vop1(0x01, RESULT, 128)); // v_mov_b32 v20, 0
            w.push(mov(126, outer)); // s_mov_b32 exec_lo, s33
            w.extend(quad_mov(EXTRA, RESULT));
            (w, entry, exit)
        }

        /// A write that runs in every lane of the later walk but not in every lane of the
        /// earlier one (both write v20) ends a read across lanes of v20 where every way from the
        /// earlier walk's X to it passes a write of v20 in every lane of that walk (under X's
        /// EXEC): planned, the first write in X's own block or in a block past a branch the whole
        /// wave takes (on SCC) over other code, and with the earlier walk in a loop (counted on an
        /// SGPR), the write in X's block in the loop or after the loop's exit. Not where no write
        /// comes first, where the first write runs in lanes 0 to 7 only, where a branch the whole
        /// wave takes may skip it; nor, with the earlier walk in a loop, where a write in some
        /// lanes and a read across lanes come after X in the loop before the write in every lane,
        /// or at the loop's head (before E) with the write in every lane after the loop: a way
        /// round the loop's back edge reaches the read without the write. Refused. In wave32 and
        /// wave64 programs alike.
        #[test]
        fn a_write_after_an_earlier_walk_is_not_asked_to_end_its_values_again() {
            let _on = OnHost32::new();
            let zero = vop1(0x01, RESULT, 128); // v_mov_b32 v20, 0
            // s_add_i32 s50, s50, 1; s_cmp_eq_u32 s50, 4 (then s_cbranch_scc0 to the loop's head)
            let step = [sop2(0x02, 50, 50, 129), 0xBF06_0000 | (128 + 4) << 8 | 50];
            // With `looped` (`at_head`, `inside`), the first walk in a loop (s50 set to 0 before
            // it): its head `at_head` just before the save of EXEC at E, and after X `inside`, the
            // step and the branch back. Then after the first walk's X (and the loop) `ended`, the
            // second walk and the read
            let two = |looped: Option<(&[u32], &[u32])>, ended: &[u32], wave64: bool| {
                let before = match looped {
                    Some((at_head, _)) => [&[sop1(0x03, 50, 128)][..], at_head].concat(), // s_mov_b32 s50, 0
                    None => Vec::new(),
                };
                let m = words(&Form { view: View::Table, data: false, after: Vec::new(), walk: Vec::new(), before: before.clone() });
                // (the first site's X, and the three words after it before `after`)
                let start = m.exit + 12;
                let ended = match looped {
                    Some((at_head, inside)) => {
                        let head = m.entry as i64 - 4 - 4 * at_head.len() as i64;
                        let branch = (start + 4 * (inside.len() + step.len())) as i64;
                        [inside, &step, &[sopp(4, ((head - branch - 4) / 4) as i16)], ended].concat()
                    }
                    None => ended.to_vec(),
                };
                let (after, e, x) = second_in_some_lanes(start, &ended, wave64);
                let f = Form { view: View::Table, data: false, after, walk: Vec::new(), before };
                planned_of(made_wave(&f, &OUTPUTS[..], Some((e, x, &SECOND_HIT[..])), wave64)).0
            };
            let mut wrong = Vec::new();
            for wave64 in [false, true] {
                let mov = |dst: u32, src: u32| sop1(if wave64 { 0x04 } else { 0x03 }, dst, src);
                // s_cmp_eq_u32 s20, 0; s_cbranch_scc1 (over the next word); v_mov_b32 v34, 0
                let over = [SCALAR_TEST, sopp(5, 1), vop1(0x01, 34, 128)];
                let past = [&over[..], &[zero]].concat();
                let planned: [(&str, Option<(&[u32], &[u32])>, &[u32]); 4] = [
                    ("in X's block", None, &[zero]),
                    ("past a wave branch", None, &past),
                    ("in X's block, the first walk in a loop", Some((&[], &[zero])), &[]),
                    ("after the loop the first walk is in", Some((&[], &[])), &[zero]),
                ];
                for (what, looped, ended) in planned {
                    if let Err(e) = two(looped, ended, wave64) {
                        wrong.push(format!("a first write {what} (wave64 {wave64}): refused: {e}"));
                    }
                }
                // s_mov_b32 s36, exec_lo; v_cmpx_gt_u32 exec_lo, 8, v0; v_mov_b32 v20, 0; s_mov_b32 exec_lo, s36
                let some = [mov(36, 126), cmpx(0xD4, 8, 0), zero, mov(126, 36)];
                // s_cmp_eq_u32 s20, 0; s_cbranch_scc1 (over the write); v_mov_b32 v20, 0
                let skipped = [SCALAR_TEST, sopp(5, 1), zero];
                // the write in some lanes, then a read across lanes
                let read = [&some[..], &quad_mov(EXTRA, RESULT)].concat();
                // (after X in the loop: `read`, then past a wave branch a write in every lane,
                // which reaches the read only around the loop)
                let late = [&read[..], &over, &[zero]].concat();
                let refused: [(&str, Option<(&[u32], &[u32])>, &[u32]); 5] = [
                    ("no write first", None, &[]),
                    ("a first write in some lanes", None, &some),
                    ("a first write a branch may skip", None, &skipped),
                    ("in the first walk's loop, a write in every lane after the read", Some((&[], &late)), &[]),
                    ("at the head of the first walk's loop, a write in every lane after the loop", Some((&read, &[])), &[zero]),
                ];
                for (what, looped, ended) in refused {
                    wrong.extend(live_out_20(&format!("{what} (wave64 {wave64})"), two(looped, ended, wave64)));
                }
            }
            assert!(wrong.is_empty(), "{wrong:#?}");
        }

        // ---- the card's run of structures picked from the view heap ----

        /// The view heap of [`heap_sites_trace_on_the_card`] has 16 slots: the rays' and the
        /// records' raw views at the last two (the table's entries 0 and 1), a structure view in
        /// every other one ([`scene_at`]), so that no slot a program may pick holds a view that
        /// is not a structure's.
        const CARD_SLOTS: usize = 16;
        const CARD_BUFFERS: [usize; 2] = [14, 15];
        /// [`View::HeapByGroup`]'s slot of group 0; group g's is `FIRST_SLOT + 2 g`, or
        /// [`EMPTY_SLOT`] at or past [`TITLE_END`].
        const FIRST_SLOT: u32 = 3;
        /// The end of the title's slots (a null slot in the host's heap) as the card test
        /// translates (`set_view_title_limit`): group 3's slot 9 lies past it. The heap's own
        /// limit is its last slot (`set_view_heap_limit`), as the host sets both.
        const TITLE_END: u32 = 8;
        /// The slot of the empty structure as the card test translates
        /// (`sites::set_empty_structure_slot`; in the host's heap a dynamic slot past the title's
        /// end, `descriptor/host.rs` `EMPTY_STRUCTURE_AT`): where an index at or past
        /// [`TITLE_END`] traces, an empty top level ([`scene_at`]).
        const EMPTY_SLOT: u32 = 12;

        /// What the top level in heap slot `slot` holds: [`lifted`] by `Some(dz)`, or nothing
        /// (`None`: an empty top level, as the host shows in a slot before the first build of
        /// the structure there has run, `larp-gpu` `rt::show`, and in the empty structure's
        /// slot). Slot 3 [`INSTANCES`], slot 5 lifted 1, slot 7 empty, slot 8 (the title's end,
        /// where the lowering's clamp would send an index past it) lifted 2, slot 12
        /// ([`EMPTY_SLOT`]) empty, every other slot lifted 5 (what a wrong slot would show:
        /// other answers than any slot the programs pick; slot 9 too, where group 3's index would
        /// read unclamped).
        fn scene_at(slot: usize) -> Option<f32> {
            match slot {
                3 => Some(0.0),
                5 => Some(1.0),
                7 => None,
                8 => Some(2.0),
                s if s == EMPTY_SLOT as usize => None,
                _ => Some(5.0),
            }
        }

        /// The instances of a scene of [`scene_at`].
        fn instances_of(scene: Option<f32>) -> Vec<Placed> {
            scene.map_or_else(Vec::new, lifted)
        }

        /// The slot a heap form's program picks in group `group`, as the lowering computes it:
        /// the view load's address (the heap's base taken as 0, plus its `soffset`) over 32, or
        /// [`EMPTY_SLOT`] at or past [`TITLE_END`].
        fn slot_of(view: View, group: usize) -> usize {
            match view {
                View::Heap => 3,
                View::HeapByGroup => match FIRST_SLOT + 2 * group as u32 {
                    s if s < TITLE_END => s as usize,
                    _ => EMPTY_SLOT as usize,
                },
                v => panic!("{v:?}: no slot of the heap"),
            }
        }

        /// What the card test gives a translation's user-data dword: 0 for the one that says a
        /// query traces a structure picked from the heap (the shader does not read it; the
        /// host's `draw.rs` gives 0), else as [`user_value`].
        fn heap_user_value(u: &crate::emit::UserData) -> Result<u32, String> {
            match u.root {
                RootType::Other(USER_RTAS_HEAP) => Ok(0),
                _ => user_value(u),
            }
        }

        /// The queries' translation of a form's program ([`OnHost32`] and [`HeapOn`] held),
        /// checked: planned with the chain dropped for a heap form (nothing for the table's),
        /// one site as a host ray query, exact; a heap form traces a structure from the heap
        /// (the user-data dword of [`USER_RTAS_HEAP`], no structure slot bound), the table form
        /// the one at `t<SLOT_RTAS>`; every user-data dword one the card test gives
        /// ([`heap_user_value`]); validated by `validator` where there is one.
        fn card_translation(view: View, validator: Option<&mut crate::emit::validator::Validator>) -> HostShader {
            let f = form(view);
            let (plan, m) = planned(&f);
            let plan = plan.unwrap_or_else(|e| panic!("{view:?}: plan refused: {e}"));
            let mut chain = m.chain.clone();
            chain.sort_unstable();
            assert_eq!(plan.dead, if view == View::Table { Vec::new() } else { chain }, "{view:?}");
            let (bytes, hash, _) = made(&f);
            NOTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&hash);
            let shader = on_32(|| crate::emit::translate(&bytes)).unwrap_or_else(|e| {
                let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
                panic!("{view:?}: not translated: {e} | {note}")
            });
            let (name, fit, wave) = crate::emit::last_form();
            let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
            assert!(note.starts_with("1 sites as host ray queries"), "{view:?}: {note}");
            assert_eq!(fit, Fit::Exact, "{view:?}: form {name}");
            let heap = view != View::Table;
            let marked = shader.user_data.iter().any(|u| u.root == RootType::Other(USER_RTAS_HEAP));
            assert_eq!(marked, heap, "{view:?}: {:?}", shader.user_data);
            assert_eq!(shader.root_srvs.contains(&SLOT_RTAS), !heap, "{view:?}: {:?}", shader.root_srvs);
            assert!(
                !shader.root_srvs.iter().any(|&s| s != SLOT_RTAS && crate::emit::sites::is_rtas_slot(s)),
                "{view:?}: {:?}",
                shader.root_srvs
            );
            for u in &shader.user_data {
                heap_user_value(u).unwrap_or_else(|e| panic!("{view:?}: {e}"));
            }
            println!(
                "{view:?}: {} bytes of DXIL, form {name} [{fit:?}], host wave {wave:?}, user data {:?}, SRVs {:?}, UAVs {:?} | {note}",
                shader.dxil.len(),
                shader.user_data.iter().map(|u| (u.index, u.root, u.slot, u.dword)).collect::<Vec<_>>(),
                shader.root_srvs,
                shader.root_uavs
            );
            if let Some(validator) = validator {
                let mut dxil = shader.dxil.clone();
                validator.validate(&mut dxil).unwrap_or_else(|e| panic!("{view:?}: DXIL: {e}"));
            }
            shader
        }

        /// The card test's programs plan and translate as it dispatches them
        /// ([`card_translation`]; `dxil.dll` where it is), and its heap is one it may dispatch
        /// them on: every slot a heap form's program picks in each of 4 groups, and every slot
        /// the by-group form's would read without the clamp, holds a structure view; an index
        /// past the title's end is met, and shows (the empty structure's slot holds another
        /// scene than the title's end, where the lowering's clamp would send it, and than the
        /// slot it would read unclamped); in each group, the scene of the slot picked answers
        /// some ray of the group otherwise than the scene of every other slot (a wrong pick
        /// shows), and misses some (and meets some, but in the empty ones).
        #[test]
        fn heap_sites_translate_for_the_card() {
            let _on = OnHost32::new();
            let _heap = HeapOn::new(true);
            let mut validator =
                crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
            println!("validator: {}", if validator.is_some() { "dxil.dll" } else { "none" });
            for view in [View::Heap, View::HeapByGroup, View::Table] {
                card_translation(view, validator.as_mut());
            }
            let structure = |slot: usize| slot < CARD_SLOTS && !CARD_BUFFERS.contains(&slot);
            for group in 0..4 {
                for view in [View::Heap, View::HeapByGroup] {
                    assert!(structure(slot_of(view, group)), "{view:?} group {group}: slot {}", slot_of(view, group));
                }
                let unclamped = (FIRST_SLOT + 2 * group as u32) as usize;
                assert!(structure(unclamped), "group {group}: slot {unclamped} unclamped");
            }
            let (end, empty, past) = (TITLE_END as usize, EMPTY_SLOT as usize, (FIRST_SLOT + 2 * 3) as usize);
            assert!(past >= end && empty > end && empty < CARD_SLOTS - 1, "the slots of the card's heap");
            assert_eq!(slot_of(View::HeapByGroup, 3), empty, "an index past the title's end is met");
            assert!(scene_at(empty) != scene_at(end) && scene_at(empty) != scene_at(past), "the empty slot shows");
            let bits = |a: Option<(f64, f64, f64, bool)>| a.map(|(t, u, w, front)| (t.to_bits(), u.to_bits(), w.to_bits(), front));
            let answer = |slot: usize, g: usize| reference_in(&ray(g), false, &instances_of(scene_at(slot)));
            for view in [View::Heap, View::HeapByGroup] {
                for group in 0..4 {
                    let slot = slot_of(view, group);
                    let rays = group * 64..group * 64 + 64;
                    assert!(rays.clone().any(|g| answer(slot, g).is_none()), "{view:?} group {group}: no miss");
                    if scene_at(slot).is_some() {
                        assert!(rays.clone().any(|g| answer(slot, g).is_some()), "{view:?} group {group}: no hit");
                    }
                    for other in (0..CARD_SLOTS).filter(|&s| structure(s) && scene_at(s) != scene_at(slot)) {
                        assert!(
                            rays.clone().any(|g| bits(answer(slot, g)) != bits(answer(other, g))),
                            "{view:?} group {group}: slot {slot} answers as slot {other}"
                        );
                    }
                }
            }
        }

        /// For the life of the guard the translator's limits of the view heap are `heap` and
        /// `title` ([`crate::emit::set_view_heap_limit`], [`crate::emit::set_view_title_limit`])
        /// and its empty structure's slot `empty` ([`crate::emit::sites::set_empty_structure_slot`]),
        /// as the host sets them from its heap; what they were comes back on drop (on a panic
        /// too). They are global: a test that translates meanwhile sees them (run the card test
        /// on its own).
        #[cfg(windows)]
        struct Limits([u32; 3]);

        #[cfg(windows)]
        impl Limits {
            fn new(heap: u32, title: u32, empty: u32) -> Self {
                let was = [
                    crate::emit::view_heap_limit(),
                    crate::emit::view_title_limit(),
                    crate::emit::sites::empty_structure_slot(),
                ];
                crate::emit::set_view_heap_limit(heap);
                crate::emit::set_view_title_limit(title);
                crate::emit::sites::set_empty_structure_slot(empty);
                Limits(was)
            }
        }

        #[cfg(windows)]
        impl Drop for Limits {
            fn drop(&mut self) {
                crate::emit::set_view_heap_limit(self.0[0]);
                crate::emit::set_view_title_limit(self.0[1]);
                crate::emit::sites::set_empty_structure_slot(self.0[2]);
            }
        }

        /// The card test's translations ([`heap_sites_trace_on_the_card`]): [`View::Heap`],
        /// [`View::HeapByGroup`] and [`View::Table`] translated as the host would (`LARP_RT_HEAP`
        /// on, the card heap's limits and empty structure's slot: [`Limits`]), each validated by
        /// `validator`. The title's end and the empty structure's slot are in the by-group
        /// translation: with the same limits it comes out the same, byte for byte; without the
        /// title's limit, or with another empty slot, it is another; with no empty slot told it is
        /// not translated as queries, refused for that (group 3 meeting the empty slot on the
        /// card, not slot 8 or 9, shows an index past the title's end traces there). The limits
        /// are global: run on its own.
        #[cfg(windows)]
        fn heap_card_translations(validator: &mut crate::emit::validator::Validator) -> Vec<(View, HostShader)> {
            // (the lock of `OnHost32` first and the limits last: they are set only while it is
            // held, and back as they were before it is let go; locals drop in reverse)
            let _on = OnHost32::new();
            let _heap = HeapOn::new(true);
            let _limits = Limits::new(CARD_SLOTS as u32 - 1, TITLE_END, EMPTY_SLOT);
            let shaders: Vec<(View, HostShader)> =
                [View::Heap, View::HeapByGroup, View::Table].into_iter().map(|v| (v, card_translation(v, Some(&mut *validator)))).collect();
            let by_group = &shaders.iter().find(|s| s.0 == View::HeapByGroup).expect("the by-group form").1;
            let again = card_translation(View::HeapByGroup, None);
            assert_eq!(by_group.dxil, again.dxil, "HeapByGroup: translated twice with the same limits, not the same");
            let unclamped = {
                let _limits = Limits::new(CARD_SLOTS as u32 - 1, 0, EMPTY_SLOT);
                card_translation(View::HeapByGroup, None)
            };
            assert_ne!(by_group.dxil, unclamped.dxil, "HeapByGroup: no clamp to the end of the title's slots");
            let moved = {
                let _limits = Limits::new(CARD_SLOTS as u32 - 1, TITLE_END, EMPTY_SLOT + 1);
                card_translation(View::HeapByGroup, None)
            };
            assert_ne!(by_group.dxil, moved.dxil, "HeapByGroup: the empty structure's slot not in the translation");
            let untold = {
                let _limits = Limits::new(CARD_SLOTS as u32 - 1, TITLE_END, 0);
                std::panic::catch_unwind(|| card_translation(View::HeapByGroup, None))
            };
            match untold {
                Ok(_) => panic!("HeapByGroup: translated as queries with no empty structure's slot told"),
                Err(payload) => {
                    let said = payload
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_default();
                    assert!(
                        said.contains("no slot of the host's empty structure told"),
                        "HeapByGroup with no empty structure's slot told: not refused for it: {said}"
                    );
                }
            }
            shaders
        }

        /// The card test's translations ([`heap_card_translations`]) with no card: what the card
        /// test validates before it asks the card for anything, `dxil.dll` (which must be there)
        /// validating each; and the by-group form translated and validated under the limits of
        /// the retail heap the host keeps (`descriptor/host.rs`: the heap's null slot 999,999,
        /// the title's end 606,782, the empty structure at 606,785), the compare and select of
        /// an index past the title's end with the host's numbers. (`#[ignore]`: it sets the
        /// translator's global limits, so run it on its own.)
        #[cfg(windows)]
        #[test]
        #[ignore = "sets the translator's global limits: run on its own (no card is asked)"]
        fn heap_sites_validate_as_the_host_translates() {
            let _one = crate::emit::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut validator = crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref())
                .unwrap_or_else(|e| panic!("dxil.dll, to validate the translations: {e}"));
            heap_card_translations(&mut validator);
            let _on = OnHost32::new();
            let _heap = HeapOn::new(true);
            let _limits = Limits::new(999_999, 606_782, 606_785);
            card_translation(View::HeapByGroup, Some(&mut validator));
        }

        /// The records of one dispatch of `groups` groups against the reference, group k's rays
        /// on the scene `scene(k)` ([`scene_at`]): each thread of the groups wrote its record
        /// (its thread id, hit, hit kind and lane exact; t within 1e-5 relative and the
        /// barycentrics within 1e-5 of the reference's hit; the values at E on a miss; the
        /// variant's dword its value at E); every other record untouched.
        #[cfg(windows)]
        fn check_scenes(got: &[u32], groups: usize, scene: impl Fn(usize) -> Option<f32>, what: &str) {
            const UNTOUCHED: u32 = 0xCDCD_CDCD;
            for g in 0..got.len() / RECORD {
                let r = &got[g * RECORD..][..RECORD];
                let at = format!("{what}, {groups} groups, thread {g}");
                if g >= groups * 64 {
                    assert!(r.iter().all(|&d| d == UNTOUCHED), "{at}: a record no lane runs for was written: {r:x?}");
                    continue;
                }
                let hit = reference_in(&ray(g), false, &instances_of(scene(g / 64)));
                let kind = hit.map_or(SENTINELS[3], |h| if h.3 { 0xFE } else { 0xFF });
                assert_eq!(
                    [r[0], r[1], r[5], r[6], r[7]],
                    [g as u32, u32::from(hit.is_some()), kind, SENTINELS[4], (g % 64) as u32],
                    "{at}: id, hit, kind, the variant's dword, lane ({r:x?})"
                );
                match hit {
                    None => assert_eq!(r[2..5], SENTINELS[..3], "{at}: a miss keeps the values at E"),
                    Some((t, u, w, _)) => {
                        let got_t = f64::from(f32::from_bits(r[2]));
                        assert!((got_t - t).abs() <= 1e-5 * t.abs().max(1.0), "{at}: t {got_t} for {t}");
                        for (k, b) in [(3, u), (4, w)] {
                            let got_b = f64::from(f32::from_bits(r[k]));
                            assert!((got_b - b).abs() <= 1e-5, "{at}: barycentric {} {got_b} for {b}", k - 3);
                        }
                    }
                }
            }
        }

        /// The card's run of structures picked from the view heap (`#[ignore]`: it needs a card;
        /// only the queries' translations are dispatched). The programs of [`View::Heap`] (slot 3
        /// in every group), [`View::HeapByGroup`] (group g slot 3 + 2 g: 3, 5, 7, and 9, past
        /// [`TITLE_END`], traced at [`EMPTY_SLOT`], an empty top level: all its rays miss) and
        /// their table twin [`View::Table`], translated as the host would (`LARP_RT_HEAP` on, the
        /// view heap's limits and empty structure's slot set to this heap's: [`Limits`]), each
        /// validated by `dxil.dll` (which must be there) before the card is asked for anything;
        /// a heap of 16 slots as `larp-gpu` keeps one ([`CARD_SLOTS`]): a structure view
        /// (`D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE`, made as `rt::show` makes
        /// it, with no resource) in each slot but the two of the rays and the records, of a top
        /// level of its own scene ([`scene_at`]: one of them empty), in the shader-visible view
        /// heap the program indexes directly. Once with 1 group and once with 4: the table twin
        /// on each scene (its structure at `t<SLOT_RTAS>`), and each heap form, against the f64
        /// reference on the scene of the slot each group picks ([`check_scenes`]), and the heap
        /// forms' records bit for bit those of the table twin on that scene.
        ///
        /// Not dispatched, by design: an index at a slot that holds no structure view. In the
        /// host's heap every slot the title did not write as a structure view, the null slot
        /// ending the title's slots (where the lowering's clamp sends an index past them, which
        /// a query does not read: it reads the empty structure's slot instead) and a slot made
        /// before the host's ray-tracing side was ready are null `Texture2D` views
        /// (`descriptor/host.rs` `fill_null`, `null_view`, `null_like` for a view of dimension
        /// 11); a query on one of them is undefined (a device removal or a hang, not a miss).
        /// The host drops a dispatch while no slot shows a structure (`rt::heap_structures`).
        #[cfg(windows)]
        #[test]
        #[ignore = "requires a D3D12 card with tier 1.1; no title"]
        fn heap_sites_trace_on_the_card() {
            use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
            let _one = crate::emit::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut validator = crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref())
                .unwrap_or_else(|e| panic!("dxil.dll, to validate what goes to the driver: {e}"));
            let shaders = heap_card_translations(&mut validator);
            let host = crate::emit::buffer_tests::gpu::device(false).expect("a D3D12 card");
            let rays: Vec<f32> = (0..256).flat_map(ray).collect();
            let slots: Vec<usize> = (0..CARD_SLOTS).filter(|s| !CARD_BUFFERS.contains(s)).collect();
            let mut kinds: Vec<Option<f32>> = Vec::new();
            for &s in &slots {
                if !kinds.contains(&scene_at(s)) {
                    kinds.push(scene_at(s));
                }
            }
            let scenes: Vec<(Option<f32>, card::Scene)> = kinds
                .iter()
                .map(|&k| (k, card::Scene::of(&host.device, &instances_of(k)).unwrap_or_else(|e| panic!("the scene {k:?}: {e}"))))
                .collect();
            let top_of = |k: Option<f32>| &scenes.iter().find(|s| s.0 == k).expect("a scene").1.top;
            let structures: Vec<(usize, &ID3D12Resource)> = slots.iter().map(|&s| (s, top_of(scene_at(s)))).collect();
            let place = card::Placement { buffers: CARD_BUFFERS, structures: &structures, user: heap_user_value };
            let table = &shaders.iter().find(|s| s.0 == View::Table).expect("the table twin").1;
            for groups in [1usize, 4] {
                let twins: Vec<(Option<f32>, Vec<u32>)> = scenes
                    .iter()
                    .map(|(k, s)| {
                        let got = card::dispatch_in(&host, table, Some(&s.top), &rays, groups as u32, None, &place)
                            .unwrap_or_else(|e| panic!("the table twin on {k:?}, {groups} groups: {e}"));
                        check_scenes(&got, groups, |_| *k, &format!("the table twin on {k:?}"));
                        (*k, got)
                    })
                    .collect();
                for (view, shader) in shaders.iter().filter(|s| s.0 != View::Table) {
                    let got = card::dispatch_in(&host, shader, None, &rays, groups as u32, None, &place)
                        .unwrap_or_else(|e| panic!("{view:?}, {groups} groups: {e}"));
                    check_scenes(&got, groups, |k| scene_at(slot_of(*view, k)), &format!("{view:?}"));
                    for g in 0..got.len() / RECORD {
                        let scene = scene_at(slot_of(*view, (g / 64).min(3)));
                        let twin = &twins.iter().find(|t| t.0 == scene).expect("the twin's run").1;
                        assert_eq!(
                            &got[g * RECORD..][..RECORD],
                            &twin[g * RECORD..][..RECORD],
                            "{view:?}, {groups} groups, thread {g}: the table twin on {scene:?}"
                        );
                    }
                    let picked: Vec<usize> = (0..groups).map(|k| slot_of(*view, k)).collect();
                    println!("{view:?}, {groups} groups: slots {picked:?}: as the reference and the table twin, bit for bit");
                }
            }
        }
    }

    /// Reads after X, by the lanes of a quad, of what a walk leaves, where a lane of the quad
    /// skipped its own write: wave32 programs (no title's data) of one walk whose node test meets
    /// an instance node (kind 6: a miss, no memory read) and whose lanes all leave after that one
    /// pass, counting it in [`COUNT`] (an output the query gives as 0, [`Meaning::Zero`]). After
    /// X each lane tests its bit of [`PASS_LO`] / [`PASS_HI`]; the lanes that pass write the
    /// registers the read takes and run it: a sample of implicit level of a texture whose levels
    /// differ, of coordinates in the walk's scratch v[20:21] ([`Read::SampleScratch`]) or in
    /// v[36:37], the count first ([`Read::SampleCount`]); a DPP quad permutation (`fi:1`) of the
    /// count ([`Read::DppCount`]). A lane that fails holds there what the walk left (on the
    /// console, and in the reference: the walks emulated on the host), and its quad's other
    /// lanes read it: their result is not defined by the title. And afeea48b's case
    /// ([`Read::DppOutside`]): lane [`OUTSIDE`] of each wave does not run the walk, which
    /// writes the count there by lane (`v_writelane`, [`BY_LANE`]); every lane of the walk
    /// writes it after X (no pass test) and reads its quad partner's: lane 4 reads lane 5's,
    /// the walk's spill on the console (a value the title leaves undefined), which neither the
    /// queries nor the reference can give (the host writes in no lane it does not run). That
    /// one plans without `LARP_RT_LOD_HOST`; the others only with it.
    ///
    /// The count steps by [`STEP`] (1.0's bits), so that as a coordinate it moves the level a
    /// sample takes: in [`Read::SampleCount`]'s mixed quads the failing lane holds (0, 0.25) in
    /// the queries and (1.0, 0.25) in the reference, its quad's lane 0 (0.25, 0.25); where the
    /// derivatives read it (16 texels against 48), the queries take level 4 (value 5.0), the
    /// reference level 6 (log2 48, near 5.6: value 7.0), neither on a boundary between levels.
    /// [`Read::SampleScratch`]'s scratch is (0, 0.25) at E for the same reason (where the query
    /// leaves it as it was). Every lane stores the count as it holds it at X
    /// ([`CAUGHT`]): 0 from the query, [`STEP`] from the reference, in every lane of the walk;
    /// that is checked, so the difference the undefined lanes may show is there.
    mod quad {
        use super::*;
        use crate::emit::sites::{Kind, Plan, Synthetic, apply, loops_kept, replay_blocks};
        use crate::gfx10::Fields;
        use crate::ir::Reg;
        use std::collections::BTreeMap;

        /// What reads what a walk leaves, after X.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(super) enum Read {
            SampleScratch,
            SampleCount,
            DppCount,
            DppOutside,
        }

        const READS: [Read; 4] = [Read::SampleScratch, Read::SampleCount, Read::DppCount, Read::DppOutside];

        /// The walk's count of its passes (0 before E, [`STEP`] more each pass), and the second
        /// coordinate after it (v37, [`QUARTER`] after X in every lane of the walk).
        const COUNT: u8 = 36;
        /// The count's step: 1.0's bits.
        const STEP: u32 = 0x3F80_0000;
        /// 0.25's bits.
        const QUARTER: u32 = 0x3E80_0000;
        /// The count as a lane of the walk holds it at X; [`CAUGHT_SENT`] in a lane outside it.
        const CAUGHT: u8 = EXTRA;
        const CAUGHT_SENT: u32 = 0xC0DE_0014;
        /// [`Read::DppOutside`]'s lane (of each wave of 32) that does not run the walk, which
        /// writes the count there by lane: `v_writelane_b32 v36, -1, 5`.
        const OUTSIDE: usize = 5;
        const BY_LANE: [u32; 2] = [0xD400_0000 | 0x361 << 16 | COUNT as u32, 193 | (128 + OUTSIDE as u32) << 9];
        /// The scalar EXEC is kept in from the start to the stores.
        const ALL: u32 = 31;
        /// 1 in a lane that passed its test, else 0.
        const PASSED: u8 = 5;
        /// The lane's coordinates, loaded before E (v38, v39).
        const COORDS: u8 = 38;
        /// The read's result (v32 to v35); [`SENT`] in a lane that does not run it.
        const READ_TO: u8 = 32;
        const SENT: [u32; 4] = [0xC0DE_0010, 0xC0DE_0011, 0xC0DE_0012, 0xC0DE_0013];
        /// The lanes of a group of 64 that pass their test: all but lane 5 (quad 1 mixed), 8 to 11
        /// (quad 2, none passes), 14 and 15 (quad 3 mixed), 33 (quad 8 mixed) and 62 (quad 15
        /// mixed).
        const PASS_LO: u32 = !(1 << 5 | 0xF << 8 | 3 << 14);
        const PASS_HI: u32 = !(1 << 1 | 1 << 30);
        /// The byte of the rays' view where the coordinates start (2 floats a thread), past the
        /// 256 rays.
        const COORDS_AT: u32 = 256 * RECORD as u32 * 4;
        /// The texture: `SIZE` × `SIZE` texels of level 0, `LEVELS` levels, level k all k + 1.
        const SIZE: u32 = 64;
        const LEVELS: u16 = 7;
        /// The sampler's words (`sampler.rs`): clamp in x, y and z; levels 0 to 15; point
        /// filters, the nearest level.
        const SAMPLER: [u32; 4] = [2 | 2 << 3 | 2 << 6, (15 * 256) << 12, 1 << 26, 0];

        /// [`USED`] and the texture, at the table's dword 24 (eight dwords).
        const SAMPLE_USED: [(u8, u32, u8); 4] = [(0, 0, 4), (3, 8, 4), (0, 16, 4), (0, 24, 8)];

        /// [`OUTPUTS`] and the count.
        const COUNTED: [(u8, Meaning); 6] = [OUTPUTS[0], OUTPUTS[1], OUTPUTS[2], OUTPUTS[3], OUTPUTS[4], (COUNT, Meaning::Zero)];

        impl Read {
            fn sample(self) -> bool {
                matches!(self, Read::SampleScratch | Read::SampleCount)
            }

            /// The first register the read takes.
            fn reg(self) -> u8 {
                if self == Read::SampleScratch { RESULT } else { COUNT }
            }

            /// A part of what the plan says without `LARP_RT_LOD_HOST` (`None`: it plans).
            fn refusal(self) -> Option<&'static str> {
                match self {
                    Read::SampleScratch => Some("live out: V(2"),
                    Read::SampleCount | Read::DppCount => Some("live out: V(36), an output the query gives as 0"),
                    Read::DppOutside => None,
                }
            }

            /// Whether lane `l` (0 to 63) of a group runs the walk.
            fn walks(self, l: usize) -> bool {
                self != Read::DppOutside || l % 32 != OUTSIDE
            }

            /// Whether lane `l` (0 to 63) of a group writes what the read takes and runs it:
            /// [`passes`], or with [`Read::DppOutside`] every lane of the walk.
            fn runs(self, l: usize) -> bool {
                if self == Read::DppOutside { self.walks(l) } else { passes(l) }
            }

            /// Whether the title defines what lane `l` reads, where it runs the read: its quad's
            /// four lanes wrote the registers a sample takes (derivatives, coarse or fine), its
            /// pair partner (`quad_perm [1,0,3,2]`) the one a DPP move takes.
            fn defined(self, l: usize) -> bool {
                match self {
                    Read::SampleScratch | Read::SampleCount => (l & !3..(l & !3) + 4).all(|m| self.runs(m)),
                    Read::DppCount | Read::DppOutside => self.runs(l ^ 1),
                }
            }
        }

        /// Whether lane `l` (0 to 63) of a group passes its test.
        pub(super) fn passes(l: usize) -> bool {
            (u64::from(PASS_HI) << 32 | u64::from(PASS_LO)) >> l & 1 != 0
        }

        /// The level the sample of console thread `g`'s quad reads: q % 5 in quad q of its group.
        fn level(g: usize) -> u32 {
            (g % 64 / 4 % 5) as u32
        }

        /// The coordinates of console thread `g`: the four lanes of its quad 2^level texels of
        /// level 0 apart in x and in y (lane 1 right of lane 0, lane 2 below it), all exact.
        pub(super) fn coords(g: usize) -> [f32; 2] {
            let s = (1u32 << level(g)) as f32 / SIZE as f32;
            [0.25 + (g & 1) as f32 * s, 0.25 + (g >> 1 & 1) as f32 * s]
        }

        /// The rays' view: the rays of 256 threads, then their coordinates.
        pub(super) fn rays() -> Vec<f32> {
            (0..256).flat_map(ray).chain((0..256).flat_map(coords)).collect()
        }

        /// `v_mov_b32 v<dst>, v<src> quad_perm:[1,0,3,2] bound_ctrl:1 fi:1` (DPP16).
        fn quad_mov(dst: u8, src: u8) -> [u32; 2] {
            [vop1(0x01, dst, 250), u32::from(src) | 0xB1 << 8 | 1 << 18 | 1 << 19 | 0xF << 24 | 0xF << 28]
        }

        /// A read's program (wave32): its words, and the offsets of E, X and the view load. Each
        /// thread stores its id, whether it ran the read, the read's four dwords, its lane and the
        /// count as it held it at X ([`CAUGHT`]).
        pub(super) fn words(r: Read) -> Words {
            let mut w: Vec<u32> = Vec::new();
            let at = |w: &Vec<u32>| w.len() * 4;
            w.push(sop1(0x03, 20, 5)); // s_mov_b32 s20, s5 (the group's x)
            w.push(sop1(0x03, 5, 128)); // s_mov_b32 s5, 0 (the table's high address)
            w.push(sop1(0x03, ALL, 126)); // s_mov_b32 s31, exec_lo
            w.extend(load_x4(8, 4, 0)); // the rays' view, at table byte 0
            w.extend(load_x4(12, 4, 32)); // the records', at byte 32
            let view = at(&w);
            w.extend(load_x4(16, 4, 64)); // the structure view, at byte 64
            if r.sample() {
                w.extend([0xF40C_0000 | 40 << 6 | 4 >> 1, 125 << 25 | 96]); // s_load_dwordx8 s[40:47], s[4:5], 96
                for (k, word) in SAMPLER.into_iter().enumerate() {
                    w.extend([sop1(0x03, 48 + k as u32, 255), word]); // s_mov_b32 s<48 + k>, word
                }
            }
            w.push(sop2(0x1E, 21, 20, 134)); // s_lshl_b32 s21, s20, 6
            w.push(vop2(0x25, 1, 21, 0)); // v_add_nc_u32 v1, s21, v0
            w.push(vop2(0x1A, 2, 133, 1)); // v_lshlrev_b32 v2, 5, v1
            w.push(vop2(0x1A, 4, 131, 1)); // v_lshlrev_b32 v4, 3, v1
            w.extend([vop2(0x25, 4, 255, 4), COORDS_AT]); // v_add_nc_u32 v4, COORDS_AT, v4
            w.push(WAIT);
            w.extend(mubuf(0x0E, RAY, 2, 8, 0)); // buffer_load_dwordx4 v[10:13]: t max, origin
            w.extend(mubuf(0x0E, RAY + 4, 2, 8, 16)); // buffer_load_dwordx4 v[14:17]: direction
            w.extend(mubuf(0x0D, COORDS, 4, 8, 0)); // buffer_load_dwordx2 v[38:39]: the coordinates
            w.push(WAIT);
            for k in 0..3 {
                w.push(vop1(0x2A, RAY + 7 + k, 256 + u32::from(RAY + 4 + k))); // v_rcp_f32
            }
            // The lane's bit of the pass mask: v3 = (v0 < 32 ? PASS_LO : PASS_HI) >> (v0 & 31) & 1.
            w.extend([vop1(0x01, 6, 255), PASS_LO]); // v_mov_b32 v6, PASS_LO
            w.push(vopc(0xC4, 160, 0)); // v_cmp_gt_u32 vcc, 32, v0
            w.extend([vop2(0x01, 7, 255, 6), PASS_HI]); // v_cndmask_b32 v7, PASS_HI, v6, vcc
            w.push(vop2(0x1B, 3, 159, 0)); // v_and_b32 v3, 31, v0
            w.push(vop2(0x16, 3, 256 + 3, 7)); // v_lshrrev_b32 v3, v3, v7
            w.push(vop2(0x1B, 3, 129, 3)); // v_and_b32 v3, 1, v3
            // The node, from the structure view's address (which the host gives as 0) made an
            // instance node (kind 6), which the node test answers with a miss: v_mov_b32 v8, 6;
            // v_or_b32 v8, s16, v8; v_mov_b32 v9, s17.
            w.push(vop1(0x01, NODE, 128 + 6));
            w.push(vop2(0x1C, NODE, 16, NODE));
            w.push(vop1(0x01, NODE + 1, 17));
            w.push(vop1(0x01, HIT, 128));
            for (k, s) in SENTINELS.into_iter().enumerate() {
                w.push(vop1(0x01, T + k as u8, 255));
                w.push(s);
            }
            w.push(vop1(0x01, ONE, 129));
            w.push(vop1(0x01, COUNT, 128)); // v_mov_b32 v36, 0
            // (what a lane that does not run the walk, or the read, stores)
            for (k, s) in SENT.into_iter().enumerate() {
                w.extend([vop1(0x01, READ_TO + k as u8, 255), s]);
            }
            w.push(vop1(0x01, PASSED, 128)); // v_mov_b32 v5, 0
            w.extend([vop1(0x01, CAUGHT, 255), CAUGHT_SENT]);
            if r == Read::SampleScratch {
                // (the scratch at E: (0, 0.25), off a boundary between levels where it stays so)
                w.push(vop1(0x01, RESULT, 128));
                w.extend([vop1(0x01, RESULT + 1, 255), QUARTER]);
            }
            if r == Read::DppOutside {
                w.push(vop2(0x1B, 6, 159, 0)); // v_and_b32 v6, 31, v0
                w.push(cmpx(0xD5, OUTSIDE as u32, 6)); // v_cmpx_ne_u32 exec_lo, 5, v6: E's EXEC
            }
            w.push(sop1(0x03, SAVED, 126)); // s_mov_b32 s30, exec_lo
            // E: the walk, one pass.
            let entry = at(&w);
            w.extend(bvh64(RESULT, NODE, 16));
            w.push(WAIT);
            w.extend([vop2(0x25, COUNT, 255, COUNT), STEP]); // v_add_nc_u32 v36, STEP, v36
            if r == Read::DppOutside {
                w.extend(BY_LANE);
            }
            for (dst, src) in [(HIT, 0), (T, 1), (BARY_I, 2), (BARY_J, 3), (KIND, 0), (NODE, 0), (NODE + 1, 1)] {
                w.push(vop1(0x01, dst, 256 + u32::from(RESULT + src)));
            }
            // (every lane leaves: v_cmp_eq_u32 vcc, v20, v20; whatever the node test gave)
            w.push(vopc(0xC2, 256 + u32::from(RESULT), RESULT));
            w.push(sop2(0x14, 126, 126, 106)); // s_andn2_b32 exec_lo, exec_lo, vcc_lo
            let back = (entry as i64 - at(&w) as i64 - 4) / 4;
            w.push(sopp(9, back as i16)); // s_cbranch_execnz E
            // X: EXEC back.
            let exit = at(&w);
            w.push(sop1(0x03, 126, SAVED));
            w.push(vop1(0x01, CAUGHT, 256 + u32::from(COUNT))); // v_mov_b32 v29, v36 (its own lane)
            w.extend([vop1(0x01, COUNT + 1, 255), QUARTER]); // v_mov_b32 v37, 0.25
            if r != Read::DppOutside {
                w.push(cmpx(0xD5, 0, 3)); // v_cmpx_ne_u32 exec_lo, 0, v3: the lanes that pass
            }
            w.push(vop1(0x01, PASSED, 129)); // v_mov_b32 v5, 1
            match r {
                Read::SampleScratch | Read::SampleCount => {
                    let to = r.reg();
                    w.push(vop1(0x01, to, 256 + u32::from(COORDS)));
                    w.push(vop1(0x01, to + 1, 256 + u32::from(COORDS + 1)));
                    // image_sample v[32:35], v[to:to+1], s[40:47], s[48:51] dmask:0xf dim:2D (MIMG 0x20)
                    w.extend([0xF000_0000 | 0x20 << 18 | 0xF << 8 | 1 << 3, u32::from(to) | u32::from(READ_TO) << 8 | 10 << 16 | 12 << 21]);
                    w.push(WAIT);
                }
                Read::DppCount | Read::DppOutside => {
                    w.push(vop1(0x01, COUNT, 256 + 1)); // v_mov_b32 v36, v1
                    w.extend(quad_mov(READ_TO, COUNT));
                }
            }
            w.push(sop1(0x03, 126, ALL)); // s_mov_b32 exec_lo, s31
            for (k, src) in [1, PASSED, READ_TO, READ_TO + 1, READ_TO + 2, READ_TO + 3, 0, CAUGHT].into_iter().enumerate() {
                w.push(vop1(0x01, OUT + k as u8, 256 + u32::from(src)));
            }
            w.extend(mubuf(0x1E, OUT, 2, 12, 0)); // buffer_store_dwordx4 v[40:43]
            w.extend(mubuf(0x1E, OUT + 4, 2, 12, 16)); // buffer_store_dwordx4 v[44:47]
            w.push(END);
            Words { words: w, entry, exit, view }
        }

        /// A read's program as a container whose site is registered: its bytes and hash. A
        /// sample's table holds the texture at dword 24 (entry 3).
        pub(super) fn made(r: Read) -> (Vec<u8>, u64) {
            made_words(&words(r), r.sample())
        }

        /// [`made`] of these words (with a sample's table where `sample`).
        pub(super) fn made_words(w: &Words, sample: bool) -> (Vec<u8>, u64) {
            let used: &[(u8, u32, u8)] = if sample { &SAMPLE_USED } else { &USED };
            let bytes = container_used(&w.words, false, 5 << 1 | 1 << 7, 48, 0, false, used);
            let c = Container::parse(&bytes).expect("the container");
            let hash = crate::emit::by_hash::hash(&c);
            let mut all = FOUND.write().unwrap_or_else(|e| e.into_inner());
            if !all.iter().any(|e| e.hash == hash) {
                let site = Site {
                    entry: w.entry,
                    exit: w.exit,
                    test: w.entry,
                    bottom: None,
                    ray: [RAY, RAY + 1, RAY + 2, RAY + 3, RAY + 4, RAY + 5, RAY + 6],
                    view: w.view,
                    same: w.view,
                    view_at: ViewAt::Table,
                    roots: &[],
                    flags: 0,
                    mask: 0xFF,
                    flags_of: None,
                    mask_of: None,
                    tmin: Tmin::Const(0.0),
                    outputs: &COUNTED,
                    loads: &[],
                    body: None,
                    pair: None,
                    facing: None,
                    every: false,
                };
                let entry: &'static Entry = Box::leak(Box::new(Entry { hash, sites: vec![site].leak() }));
                all.push(entry);
            }
            (bytes, hash)
        }

        /// A read's translations ([`OnHost32`] held): its walk as a host ray query, with
        /// `LARP_RT_LOD_HOST` where its plan is refused without it ([`Read::refusal`]; without it
        /// for [`Read::DppOutside`]), and its walk as it is (the reference: the node test emulated
        /// on the host). Each binds only what [`card::dispatch_with`] binds, and is validated by
        /// `validator` where there is one.
        fn translations(r: Read, mut validator: Option<&mut crate::emit::validator::Validator>) -> [HostShader; 2] {
            let _repair = RepairOn::new(false);
            let (bytes, hash) = made(r);
            let c = Container::parse(&bytes).expect("the container");
            let native = on_32(|| crate::emit::translated_program(&c)).expect("the program");
            let p = on_32(|| crate::spill::build(&native)).expect("built");
            for lod in [false, true] {
                let _lod = LodHost::new(lod);
                match (lod, r.refusal(), on_32(|| plan(hash, &native, &p))) {
                    (true, _, Some(Ok(_))) | (false, None, Some(Ok(_))) => {}
                    (false, Some(refusal), Some(Err(e))) if e.contains(refusal) && e.contains("any lane") => {}
                    (_, _, other) => panic!("{r:?}, LARP_RT_LOD_HOST {lod}: {:?}", other.map(|p| p.map(|_| "planned"))),
                }
            }
            let mut one = |queries: bool| -> HostShader {
                let what = if queries { "queries" } else { "walks" };
                let _lod = LodHost::new(r.refusal().is_some());
                trace_on_host(queries);
                NOTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&hash);
                let shader = on_32(|| crate::emit::translate(&bytes));
                trace_on_host(true);
                let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
                let shader = shader.unwrap_or_else(|e| panic!("{r:?} {what}: not translated: {e} | {note}"));
                let (form, fit, wave) = crate::emit::last_form();
                println!(
                    "{r:?} {what}: {} bytes of DXIL, form: {form} [{fit:?}], host wave {wave:?}, user data {:?}, SRVs {:?} | {note}",
                    shader.dxil.len(),
                    shader.user_data.iter().map(|u| (u.index, u.root, u.slot, u.dword)).collect::<Vec<_>>(),
                    shader.root_srvs
                );
                assert_eq!(note.starts_with("1 sites as host ray queries"), queries, "{r:?} {what}: {note}");
                assert_ne!(wave, Some(64), "{r:?} {what}: left at 64 lanes");
                assert_eq!(shader.root_srvs.contains(&crate::emit::sites::SLOT_RTAS), queries, "{r:?} {what}: {:?}", shader.root_srvs);
                for u in &shader.user_data {
                    user_value(u).unwrap_or_else(|e| panic!("{r:?} {what}: {e}"));
                }
                if let Some(v) = validator.as_mut() {
                    let mut dxil = shader.dxil.clone();
                    v.validate(&mut dxil).unwrap_or_else(|e| panic!("{r:?} {what}: DXIL: {e}"));
                }
                shader
            };
            [one(true), one(false)]
        }

        /// What console thread `g` stores where the title defines it (dword 7 as the reference
        /// stores it: [`caught`]), and whether it defines the read's dwords (2 to 5): not in a
        /// lane that ran the read where a lane it reads ([`Read::defined`]) did not write what
        /// it reads.
        fn expected(r: Read, g: usize) -> ([u32; RECORD], bool) {
            let l = g % 64;
            let mut want = [g as u32, u32::from(r.runs(l)), SENT[0], SENT[1], SENT[2], SENT[3], l as u32, caught(r, g, false)];
            if r.runs(l) {
                if r.sample() {
                    want[2..6].copy_from_slice(&[((level(g) + 1) as f32).to_bits(), 0, 0, 1f32.to_bits()]);
                } else {
                    want[2] = (g ^ 1) as u32;
                }
            }
            (want, !r.runs(l) || r.defined(l))
        }

        /// The count thread `g` holds at X, from the `queries` or from the reference: 0 from the
        /// query, one pass ([`STEP`]) from the walk, in a lane of the walk ([`CAUGHT_SENT`]
        /// outside it). Defined by the title in its own lane; it differs by the query.
        fn caught(r: Read, g: usize, queries: bool) -> u32 {
            match (r.walks(g % 64), queries) {
                (false, _) => CAUGHT_SENT,
                (true, true) => 0,
                (true, false) => STEP,
            }
        }

        /// Of one read's dispatch: the records whose read the title defines, those it does not,
        /// and of those how many differ between the queries and the reference, and how many
        /// differ from what a lane whose quad all wrote would hold, in the queries and in the
        /// reference; what differs, as (the queries', the reference's) dword 2 with how often.
        #[derive(Default)]
        struct Tally {
            defined: usize,
            undefined: usize,
            differ: usize,
            off_queries: usize,
            off_reference: usize,
            pairs: BTreeMap<(u32, u32), usize>,
            /// With the reads repaired ([`repaired`]): the records whose read differs from the
            /// reference's.
            differ_repair: Option<usize>,
        }

        /// The records of a dispatch of `groups` groups of a read's queries (`got`) and of its
        /// reference against [`expected`]: what the title defines must be the same in both and as
        /// expected, every record no thread runs for untouched (each fault in `wrong`); what it
        /// does not define is counted.
        fn compare(r: Read, groups: usize, got: &[u32], reference: &[u32], wrong: &mut Vec<String>) -> Tally {
            const UNTOUCHED: u32 = 0xCDCD_CDCD;
            let mut t = Tally::default();
            for g in 0..got.len() / RECORD {
                let (a, b) = (&got[g * RECORD..][..RECORD], &reference[g * RECORD..][..RECORD]);
                let at = format!("{r:?}, {groups} groups, thread {g}");
                if g >= groups * 64 {
                    if a.iter().chain(b).any(|&d| d != UNTOUCHED) {
                        wrong.push(format!("{at}: a record no thread runs for was written: {a:x?} {b:x?}"));
                    }
                    continue;
                }
                let (want, defined) = expected(r, g);
                for k in [0, 1, 6] {
                    if a[k] != want[k] || b[k] != want[k] {
                        wrong.push(format!("{at}: dword {k}: queries {:#x}, reference {:#x}, expected {:#x}", a[k], b[k], want[k]));
                    }
                }
                // (the count at X: the query's 0 and the walk's one pass, so the reads that take it
                // from another lane may tell them apart)
                if a[7] != caught(r, g, true) || b[7] != caught(r, g, false) {
                    wrong.push(format!(
                        "{at}: the count at X: queries {:#x}, reference {:#x}, expected {:#x} and {:#x}",
                        a[7],
                        b[7],
                        caught(r, g, true),
                        caught(r, g, false)
                    ));
                }
                if defined {
                    t.defined += 1;
                    if a[2..6] != want[2..6] || b[2..6] != want[2..6] {
                        wrong.push(format!("{at}: the read: queries {:x?}, reference {:x?}, expected {:x?}", &a[2..6], &b[2..6], &want[2..6]));
                    }
                } else {
                    t.undefined += 1;
                    if a[2..6] != b[2..6] {
                        t.differ += 1;
                        *t.pairs.entry((a[2], b[2])).or_default() += 1;
                    }
                    t.off_queries += usize::from(a[2..6] != want[2..6]);
                    t.off_reference += usize::from(b[2..6] != want[2..6]);
                }
            }
            t
        }

        /// Each read's program decodes as written; its plan is refused without
        /// `LARP_RT_LOD_HOST` and made with it (made either way for [`Read::DppOutside`]); its
        /// translations (queries, walks) are made, bind
        /// what the card's dispatch binds and validate where `dxil.dll` is. What the card test
        /// expects reaches every kind of lane: not run, defined at each level, undefined.
        #[test]
        fn quad_reads_plan_and_translate() {
            let _on = OnHost32::new();
            let mut validator =
                crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()).ok();
            println!("validator: {}", if validator.is_some() { "dxil.dll" } else { "none" });
            for r in READS {
                let w = words(r);
                let code: Vec<u8> = w.words.iter().flat_map(|x| x.to_le_bytes()).collect();
                let p = crate::ir::build(&code, false, 48).expect("a program");
                let name = |o: usize| super::super::super::inst_at(&p, o).map(|(_, i)| i.name()).unwrap_or("none");
                assert_eq!((name(w.entry), name(w.exit), name(w.view)), ("image_bvh64_intersect_ray", "s_mov_b32", "s_load_dwordx4"), "{r:?}");
                let names: Vec<&str> = p.blocks.iter().flat_map(|b| &b.insts).map(|i| i.name()).collect();
                let want: &[&str] = match r {
                    Read::SampleScratch | Read::SampleCount => &["s_load_dwordx8", "image_sample", "v_cmpx_ne_u32"],
                    Read::DppCount => &["v_cmpx_ne_u32"],
                    Read::DppOutside => &["v_cmpx_ne_u32", "v_writelane_b32"],
                };
                assert!(want.iter().all(|n| names.contains(n)), "{r:?}: {names:?}");
                let [queries, walks] = translations(r, validator.as_mut());
                assert_ne!(queries.dxil, walks.dxil, "{r:?}");
                if repairs(r) {
                    let fixed = repaired(r, validator.as_mut());
                    assert!(fixed.dxil != queries.dxil && fixed.dxil != walks.dxil, "{r:?}");
                    assert!(fixed.dxil.len() > queries.dxil.len(), "{r:?}: the copy of the walk is not in the repaired translation");
                }
            }
            // (per group of 64: lanes that run the read where the title defines it, where it does
            // not, lanes that do not run it; a DPP move reads its pair partner only)
            for (r, counts) in [(Read::SampleScratch, (44, 11, 9)), (Read::SampleCount, (44, 11, 9)), (Read::DppCount, (52, 3, 9)), (Read::DppOutside, (60, 2, 2))] {
                let all: Vec<_> = (0..64).map(|g| expected(r, g)).collect();
                let defined = all.iter().filter(|e| e.1 && e.0[1] == 1).count();
                let undefined = all.iter().filter(|e| !e.1).count();
                let skipped = all.iter().filter(|e| e.0[1] == 0).count();
                assert_eq!((defined, undefined, skipped), counts, "{r:?}");
            }
            let undefined = |r: Read| (0..64).filter(|&g| !expected(r, g).1).collect::<Vec<_>>();
            assert_eq!(undefined(Read::DppCount), [4, 32, 63]);
            assert_eq!(undefined(Read::DppOutside), [4, 36]);
            let levels: std::collections::BTreeSet<u32> = (0..64).filter(|&g| expected(Read::SampleScratch, g).1 && passes(g)).map(level).collect();
            assert_eq!(levels.into_iter().collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
            // (the coordinates of a quad are its level's texels apart, exactly)
            for q in 0..16 {
                let [c0, c1, c2] = [0, 1, 2].map(|p| coords(4 * q + p));
                let texels = (1u32 << level(4 * q)) as f32;
                assert_eq!(((c1[0] - c0[0]) * SIZE as f32, (c2[1] - c0[1]) * SIZE as f32, c1[1] - c0[1], c2[0] - c0[0]), (texels, texels, 0.0, 0.0));
            }
        }

        /// For the life of the guard, [`crate::emit::sites::repair_on`] on this thread says `on`;
        /// what it said before comes back after (on a panic too).
        pub(super) struct RepairOn(Option<bool>);

        impl RepairOn {
            pub(super) fn new(on: bool) -> Self {
                RepairOn(crate::emit::sites::TEST_RT_REPAIR.with(|c| c.replace(Some(on))))
            }
        }

        impl Drop for RepairOn {
            fn drop(&mut self) {
                crate::emit::sites::TEST_RT_REPAIR.with(|c| c.set(self.0));
            }
        }

        /// The reads whose plan repairs the count read across lanes ([`crate::emit::sites::repair_on`]).
        fn repairs(r: Read) -> bool {
            matches!(r, Read::SampleCount | Read::DppCount)
        }

        /// The offset of a read's program's read across lanes (the sample, the DPP move).
        fn read_at(w: &Words) -> usize {
            let code: Vec<u8> = w.words.iter().flat_map(|x| x.to_le_bytes()).collect();
            let p = crate::ir::build(&code, false, 48).expect("a program");
            let found: Vec<usize> = p
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
                .filter(|i| i.name().starts_with("image_sample") || matches!(&i.fields, Fields::Valu(v) if v.dpp.is_some()))
                .map(|i| i.machine.offset)
                .collect();
            assert_eq!(found.len(), 1, "{found:x?}");
            found[0]
        }

        /// The plan of these words (a sample's table where `sample`), with the repair switch as
        /// `repair` and `LARP_RT_LOD_HOST` off ([`OnHost32`] held).
        fn planned_words(w: &Words, sample: bool, repair: bool) -> Result<Plan, String> {
            let _lod = LodHost::new(false);
            let _repair = RepairOn::new(repair);
            let (bytes, hash) = made_words(w, sample);
            let c = Container::parse(&bytes).expect("the container");
            let native = on_32(|| crate::emit::translated_program(&c)).expect("the program");
            let p = on_32(|| crate::spill::build(&native)).expect("built");
            on_32(|| plan(hash, &native, &p)).expect("a program with a walk")
        }

        /// A read's translation with the reads of its count repaired by replay (`LARP_RT_REPAIR`
        /// on, `LARP_RT_LOD_HOST` off), validated by `validator` where there is one.
        fn repaired(r: Read, validator: Option<&mut crate::emit::validator::Validator>) -> HostShader {
            let _lod = LodHost::new(false);
            let _repair = RepairOn::new(true);
            let (bytes, hash) = made(r);
            trace_on_host(true);
            NOTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&hash);
            let shader = on_32(|| crate::emit::translate(&bytes));
            let note = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get(&hash).cloned().unwrap_or_default();
            let shader = shader.unwrap_or_else(|e| panic!("{r:?} repaired: not translated: {e} | {note}"));
            let (form, fit, wave) = crate::emit::last_form();
            println!("{r:?} repaired: {} bytes of DXIL, form: {form} [{fit:?}], host wave {wave:?}, SRVs {:?} | {note}", shader.dxil.len(), shader.root_srvs);
            assert_eq!(note, "1 sites as host ray queries, in place of the walks, 1 reads repaired by replay", "{r:?}");
            assert_ne!(wave, Some(64), "{r:?} repaired: left at 64 lanes");
            assert!(shader.root_srvs.contains(&crate::emit::sites::SLOT_RTAS), "{r:?} repaired: {:?}", shader.root_srvs);
            for u in &shader.user_data {
                user_value(u).unwrap_or_else(|e| panic!("{r:?} repaired: {e}"));
            }
            if let Some(v) = validator {
                let mut dxil = shader.dxil.clone();
                v.validate(&mut dxil).unwrap_or_else(|e| panic!("{r:?} repaired: DXIL: {e}"));
            }
            shader
        }

        /// The records of a dispatch of `groups` groups of a read's repaired translation
        /// (`got`) against its reference's: every dword the same in every thread, the read's
        /// where the title does not define it too, but dword 7, the count at X in its own lane,
        /// which stays the query's ([`caught`]: the repair is at the read, not at X). Each fault
        /// in `wrong`; the records whose read (dwords 2 to 5) differs, counted.
        fn compare_repaired(r: Read, groups: usize, got: &[u32], reference: &[u32], wrong: &mut Vec<String>) -> usize {
            let mut differ = 0;
            for g in 0..got.len() / RECORD {
                let (a, b) = (&got[g * RECORD..][..RECORD], &reference[g * RECORD..][..RECORD]);
                let at = format!("{r:?} repaired, {groups} groups, thread {g}");
                if g >= groups * 64 {
                    if a != b {
                        wrong.push(format!("{at}: a record no thread runs for: {a:x?} {b:x?}"));
                    }
                    continue;
                }
                if a[..7] != b[..7] {
                    wrong.push(format!("{at}: repaired {:x?}, reference {:x?}", &a[..7], &b[..7]));
                }
                differ += usize::from(a[2..6] != b[2..6]);
                if a[7] != caught(r, g, true) {
                    wrong.push(format!("{at}: the count at X {:#x}, the query's is {:#x}", a[7], caught(r, g, true)));
                }
            }
            differ
        }

        /// With `LARP_RT_REPAIR` the plans of the reads of the count across lanes repair them,
        /// each at its one read (a quad read); without it they are refused as before. The
        /// scratch's samples stay refused; a read of what a walk writes by lane outside E's EXEC
        /// plans with nothing to repair.
        #[test]
        fn quad_reads_plan_with_repair() {
            let _on = OnHost32::new();
            for r in READS {
                let w = words(r);
                let on = planned_words(&w, r.sample(), true);
                let off = planned_words(&w, r.sample(), false);
                match r {
                    Read::SampleCount | Read::DppCount => {
                        let plan = on.unwrap_or_else(|e| panic!("{r:?}: {e}"));
                        assert_eq!(plan.repairs.len(), 1, "{r:?}");
                        let fix = &plan.repairs[0];
                        assert_eq!((fix.k, fix.reg), (0, COUNT), "{r:?}");
                        let reads: Vec<(usize, crate::emit::sites::repair::Scope)> = fix.reads.iter().map(|rd| (rd.offset, rd.scope)).collect();
                        assert_eq!(reads, [(read_at(&w), crate::emit::sites::repair::Scope::Quad)], "{r:?}");
                        assert!(fix.inputs.contains(&crate::emit::sites::repair::Input::V(COUNT)), "{r:?}: {:?}", fix.inputs);
                        println!("{r:?}: inputs {:?}, shadow v{}, kept {:?}, work {:?}", fix.inputs, fix.shadow, fix.kept, fix.work);
                        let e = off.map(|_| "planned").unwrap_err();
                        assert!(e.contains(r.refusal().expect("refused")) && e.contains("any lane"), "{r:?}: {e}");
                    }
                    Read::SampleScratch => {
                        let e = on.map(|_| "planned").unwrap_err();
                        assert!(e.contains("live out: V(2"), "{e}");
                    }
                    Read::DppOutside => assert!(on.unwrap_or_else(|e| panic!("{r:?}: {e}")).repairs.is_empty()),
                }
            }
        }

        /// What keeps a read of the count from being repaired, each named: a store between X and
        /// the read (P2), a kept write of the count in one lane (the shadow could not follow it),
        /// a value made from the count read across lanes (P0), the read under a branch some lanes
        /// take (P5), an LDS write before E (P2), a walk that reads the time (P4); a kept write of
        /// the count made of it (an add into it, a copy of it back: its clear of the shadow would
        /// leave the walk's value unrepaired in those lanes), a read of LDS in the walk (not
        /// proved its own run's), a barrier in the walk
        /// of a group of two waves (the copy runs in the waves that need it only), E behind a
        /// branch some lanes take (P5: those keep no state for the copy). Without the switch each
        /// is refused as before. A store in the walk (outside a body) is refused before any plan.
        #[test]
        fn repair_preconditions_refuse() {
            let _on = OnHost32::new();
            let base = words(Read::DppCount);
            // (after X, the first instruction after `v_mov_b32 v5, 1`)
            let passed = vop1(0x01, PASSED, 129);
            let after = base.words.iter().skip(base.exit / 4).position(|&x| x == passed).expect("v_mov_b32 v5, 1") + base.exit / 4 + 1;
            let insert = |at: usize, what: &[u32]| {
                let mut w = Words { words: base.words.clone(), entry: base.entry, exit: base.exit, view: base.view };
                w.words.splice(at..at, what.iter().copied());
                if at * 4 <= w.entry {
                    w.entry += 4 * what.len();
                    w.exit += 4 * what.len();
                }
                w
            };
            let replace = |old: &[u32], new: &[u32]| {
                let mut w = Words { words: base.words.clone(), entry: base.entry, exit: base.exit, view: base.view };
                let at = w.words.windows(old.len()).position(|x| x == old).expect("the words to replace");
                w.words.splice(at..at + old.len(), new.iter().copied());
                w
            };
            let store = mubuf(0x1C, 1, 2, 12, 0x400);
            let mut copy_read = vec![vop1(0x01, 48, 256 + u32::from(COUNT))];
            copy_read.extend(quad_mov(49, 48));
            let cmpx_pass = cmpx(0xD5, 0, 3);
            let lds = ds(0x0D, 4, 1, 0);
            // (in the walk, in place of its copies of the node's two dwords: s_memtime s[60:61])
            let node = [vop1(0x01, NODE, 256 + u32::from(RESULT)), vop1(0x01, NODE + 1, 256 + u32::from(RESULT) + 1)];
            let memtime = [0xF400_0000 | 0x24 << 18 | 60 << 6, 125 << 25];
            // (the lanes that pass write the count from v1 before the read: in its place an add
            // into the count, or a copy of it back through v48)
            let count_of_v1 = vop1(0x01, COUNT, 256 + 1);
            let add_into = vop2(0x25, COUNT, 256 + 1, COUNT);
            let copy_back = [vop1(0x01, 48, 256 + u32::from(COUNT)), vop1(0x01, COUNT, 256 + 48)];
            // (in the walk, in place of the node's copies: a store, a read of LDS, a barrier)
            let lds_read = ds(0x36, 1, 0, 48);
            let barrier = [0xBF8A_0000, 0xBF80_0000]; // s_barrier; s_nop 0
            // (E behind a branch: v_cmp_gt_u32 vcc, 32, v0; s_and_saveexec_b32 s40, vcc_lo;
            // s_cbranch_execz X, where EXEC comes back from s30)
            let behind = [vopc(0xC4, 160, 0), sop1(0x3C, 40, 106), sopp(8, ((base.exit - base.entry) / 4) as i16)];
            let cases: Vec<(&str, Words)> = vec![
                ("P2: a store", insert(after, &store)),
                ("a kept write of the register that keeps lanes' old values", insert(after, &BY_LANE)),
                ("P0: a value made from the count is read across lanes", insert(after, &copy_read)),
                ("P5:", {
                    // (v_cmp_ne_u32 vcc, 0, v3; s_and_saveexec_b32 s40, vcc_lo; ...; s_cbranch_execz over the read)
                    let mut w = replace(&[cmpx_pass], &[vopc(0xC5, 128, 3), sop1(0x3C, 40, 106)]);
                    let at = w.words.iter().skip(w.exit / 4).position(|&x| x == passed).expect("v_mov_b32 v5, 1") + w.exit / 4 + 1;
                    w.words.insert(at, sopp(8, 3));
                    w
                }),
                ("P2: LDS the kept code writes before a read", insert(base.entry / 4 - 1, &lds)),
                ("P4:", replace(&node, &memtime)),
                ("a kept write of the register that keeps lanes' old values or makes its value of the count", replace(&[count_of_v1], &[add_into])),
                ("a kept write of the register that keeps lanes' old values or makes its value of the count", replace(&[count_of_v1], &copy_back)),
                ("P2: the walk reads LDS", replace(&node, &lds_read)),
                ("P4: a barrier in the walk", replace(&node, &barrier)),
                ("P5: E is in a block not every lane runs", insert(base.entry / 4, &behind)),
            ];
            for (want, w) in cases {
                let on = planned_words(&w, false, true).map(|p| p.repairs.len());
                let off = planned_words(&w, false, false).map(|p| p.repairs.len());
                println!("{want}: with the switch {on:?}; without {off:?}");
                assert!(on.as_ref().is_err_and(|e| e.contains(want) && e.contains("not repaired")), "{want}: {on:?}");
                assert!(off.is_err(), "{want}: planned without the switch");
            }
            // (a store in the walk outside a body is refused before any plan, switch or not:
            // what the repair's own check is for is a body's)
            let stored = replace(&node, &store);
            for on in [true, false] {
                let e = planned_words(&stored, false, on).map(|p| p.repairs.len());
                assert!(e.as_ref().is_err_and(|e| e.contains("side effects: the walk stores")), "a store in the walk: {e:?}");
            }
        }

        /// The substitution with a read repaired: one ask, one copy of the walk (its node test
        /// the only one left), one patch; the copy's registers all past the program's, or the
        /// fixed ones; the read's block run by every lane; the program structured.
        #[test]
        fn repair_edit_shape() {
            let _on = OnHost32::new();
            for r in [Read::SampleCount, Read::DppCount] {
                let _lod = LodHost::new(false);
                let _repair = RepairOn::new(true);
                let w = words(r);
                let (bytes, hash) = made(r);
                let c = Container::parse(&bytes).expect("the container");
                let native = on_32(|| crate::emit::translated_program(&c)).expect("the program");
                let p = on_32(|| crate::spill::build(&native)).expect("built");
                let plan = on_32(|| plan(hash, &native, &p)).expect("a walk").unwrap_or_else(|e| panic!("{r:?}: {e}"));
                let q = on_32(|| apply(&plan, &p)).unwrap_or_else(|e| panic!("{r:?}: {e}"));
                let kinds: Vec<Kind> = q.blocks.iter().flat_map(|b| &b.insts).filter_map(|i| Synthetic::of(&i.machine)).map(|s| s.kind).collect();
                let count = |k: Kind| kinds.iter().filter(|&&x| x == k).count();
                let fix = &plan.repairs[0];
                let v_inputs = fix.inputs.iter().filter(|i| matches!(i, crate::emit::sites::repair::Input::V(_))).count();
                assert_eq!((count(Kind::Query), count(Kind::Need), count(Kind::Patch), count(Kind::Keep)), (1, 1, 1, 2 * v_inputs), "{r:?}");
                let tests = q.blocks.iter().flat_map(|b| &b.insts).filter(|i| i.name().starts_with("image_bvh")).count();
                assert_eq!(tests, 1, "{r:?}");
                let replay = replay_blocks(&q);
                let (work, _, len) = fix.work.v[0];
                let mut copied = 0;
                for (b, block) in q.blocks.iter().enumerate().filter(|(b, _)| replay[*b]) {
                    for inst in block.insts.iter().filter(|i| Synthetic::of(&i.machine).is_none()) {
                        copied += 1;
                        for &(reg, _) in inst.reads.iter().chain(&inst.writes) {
                            let ok = match reg {
                                Reg::V(v) => (fix.work.v[0].1..fix.work.v[0].1 + len).contains(&v) || fix.kept.v.iter().any(|k| k.1 == v),
                                Reg::S(c) => c >= crate::ir::PARKED || [106, 107, 124, 125, 126, 127].contains(&c),
                                Reg::Scc => true,
                            };
                            assert!(ok, "{r:?}: block {b}: {} names {reg:?}", inst.name());
                        }
                    }
                }
                assert!(copied > 0, "{r:?}: no copy");
                let _ = work;
                // (the shadow made 1 right after the query, at E, in E's lanes; and cleared
                // after no repair step)
                let insts: Vec<&crate::ir::Inst> = q.blocks.iter().flat_map(|b| &b.insts).collect();
                let one = vop1(0x01, fix.shadow, 129);
                let query = insts.iter().position(|i| Synthetic::of(&i.machine).is_some_and(|s| s.kind == Kind::Query)).expect("the query");
                assert_eq!(insts[query + 1].machine.words, [one], "{r:?}: after the query: {}", insts[query + 1].name());
                let zero = vop1(0x01, fix.shadow, 128);
                let sets: Vec<u32> = insts.iter().filter(|i| i.writes.iter().any(|w| w.0 == Reg::V(fix.shadow)) && Synthetic::of(&i.machine).is_none()).map(|i| i.machine.words[0]).collect();
                assert_eq!(sets.iter().filter(|&&x| x == one).count(), 1, "{r:?}: {sets:x?}");
                for (j, i) in insts.iter().enumerate().skip(1) {
                    if i.machine.words.first() == Some(&zero) {
                        assert!(Synthetic::of(&insts[j - 1].machine).is_none_or(|s| s.regs.is_none()), "{r:?}: the shadow cleared after a repair step");
                    }
                }
                let st = crate::structure::structure(&q).unwrap_or_else(|e| panic!("{r:?}: {e}"));
                let all = crate::emit::lower::all_lane_blocks(&st).expect("no indirect exit");
                let read = read_at(&w);
                let (bq, _) = q
                    .blocks
                    .iter()
                    .enumerate()
                    .find_map(|(b, block)| block.insts.iter().position(|i| i.machine.offset == read && Synthetic::of(&i.machine).is_none() && i.name() != "s_cmp_lg_u32" && i.name() != "s_mov_b32" && i.name() != "s_cselect_b32" && i.name() != "s_cbranch_scc0").map(|i| (b, i)))
                    .expect("the read");
                assert!(all[bq], "{r:?}: the read's block is not every lane's");
                assert!(loops_kept(&native, &p, &q), "{r:?}");
            }
        }

        /// Which instructions clear a repair's shadow: a kept write of its register, not its own
        /// site's steps, not a repair's step (another repair's patch of the same register writes
        /// it only where that one's shadow is 1; its clear would end this one's in every lane
        /// the read runs in, two sites giving the register as their count).
        #[test]
        fn repair_shadow_clears() {
            use crate::emit::sites::repair::{clears, step};
            let r = Reg::V(COUNT);
            let code: Vec<u8> = [vop1(0x01, COUNT, 256 + 1), END].iter().flat_map(|x| x.to_le_bytes()).collect();
            let p = crate::ir::build(&code, false, 48).expect("a program");
            let kept = &p.blocks[0].insts[0];
            assert!(clears(kept, 7, r));
            assert!(!clears(kept, 7, Reg::V(COUNT + 1)));
            for kind in [Kind::Keep, Kind::Need, Kind::Patch] {
                let s = step(kind, 3, [COUNT, 200, 201], 0x100);
                assert!(!clears(&s, 7, r) && !clears(&s, 3, r), "{kind:?}");
            }
            let patch = step(Kind::Patch, 3, [COUNT, 200, 201], 0x100);
            assert!(patch.write(r).is_some(), "another repair's patch writes the register");
            let query = Synthetic { kind: Kind::Query, site: 7, spare: 0, fields: 0, load: None, regs: None }.inst(0x100, false);
            assert!(!clears(&query, 7, r));
        }

        /// The repair switch is in the key of a program with a walk.
        #[test]
        fn the_repair_switch_is_keyed() {
            let _on = OnHost32::new();
            let (bytes, _) = made(Read::DppCount);
            let key = |on: bool| {
                let _repair = RepairOn::new(on);
                crate::emit::rules_for(&bytes)
            };
            assert!(key(true) != key(false));
        }

        /// The card's run of each read (`#[ignore]`: it needs a card): its queries' translation
        /// (`LARP_RT_LOD_HOST` on, but for [`Read::DppOutside`], which plans without it) and its
        /// reference (the walks emulated on the host), once with
        /// 1 group and once with 4, on the scene of [`wave64_sites_trace_on_the_card`] and a
        /// texture of 7 levels (64 × 64 texels, level k all k + 1). The records the title defines
        /// must be bit for bit the same in both and as the CPU says ([`compare`]), and the count
        /// each lane holds at X must be the query's 0 and the walk's 1.0 ([`caught`]); those it
        /// does not are counted and printed, never a failure. Every translation is validated by
        /// `dxil.dll` (which must be there) before the card is asked for anything.
        ///
        /// What the printout says of the undefined lanes: where `differ` is 0 for a read, the
        /// queries give there what the reference gives (the switch costs nothing against it);
        /// where not, the pairs say what each gives. For [`Read::DppOutside`] both are expected
        /// alike (the host writes no lane it does not run, in either), and neither the console's.
        /// A read the repair fixes ([`repairs`]): its repaired translation must give what the
        /// reference gives in every lane ([`compare_repaired`]), and its queries must differ from
        /// the reference in some lane of some dispatch (else nothing shows the repair acts).
        #[cfg(windows)]
        #[test]
        #[ignore = "requires a D3D12 card with tier 1.1; no title"]
        fn quad_reads_on_the_card() {
            let _one = crate::emit::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut validator = crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref())
                .unwrap_or_else(|e| panic!("dxil.dll, to validate what goes to the driver: {e}"));
            let on = OnHost32::new();
            let shaders: Vec<(Read, [HostShader; 2], Option<HostShader>)> = READS
                .into_iter()
                .map(|r| {
                    let both = translations(r, Some(&mut validator));
                    (r, both, repairs(r).then(|| repaired(r, Some(&mut validator))))
                })
                .collect();
            drop(on);
            let host = crate::emit::buffer_tests::gpu::device(false).expect("a D3D12 card");
            let rays = rays();
            let scene = card::Scene::new(&host.device).expect("the scene");
            let texture = card::levels_texture(&host.device, SIZE, LEVELS, |k| (k + 1) as f32).expect("the texture");
            let mut wrong = Vec::new();
            let mut rows = Vec::new();
            for (r, [queries, walks], fixed) in &shaders {
                let texture = r.sample().then_some(&texture);
                for groups in [1usize, 4] {
                    let run = |s: &HostShader, what: &str| {
                        card::dispatch_with(&host, s, &scene, &rays, groups as u32, texture).unwrap_or_else(|e| panic!("{r:?} {what}, {groups} groups: {e}"))
                    };
                    let (got, reference) = (run(queries, "queries"), run(walks, "walks"));
                    let mut t = compare(*r, groups, &got, &reference, &mut wrong);
                    if let Some(fixed) = fixed {
                        let repaired = run(fixed, "repaired");
                        t.differ_repair = Some(compare_repaired(*r, groups, &repaired, &reference, &mut wrong));
                    }
                    rows.push((*r, groups, t));
                }
            }
            println!("read           groups  defined  undefined  differ  differ (repair)  off (queries)  off (reference)  dword 2 where they differ: (queries, reference) x count");
            for (r, groups, t) in &rows {
                let shown = |d: u32| if r.sample() { format!("{}", f32::from_bits(d)) } else { format!("{d:#x}") };
                let pairs: Vec<String> = t.pairs.iter().map(|(&(a, b), n)| format!("({}, {}) x{n}", shown(a), shown(b))).collect();
                println!(
                    "{:<14} {groups:>6}  {:>7}  {:>9}  {:>6}  {:>15}  {:>13}  {:>15}  {}",
                    format!("{r:?}"),
                    t.defined,
                    t.undefined,
                    t.differ,
                    t.differ_repair.map_or("-".to_string(), |d| d.to_string()),
                    t.off_queries,
                    t.off_reference,
                    pairs.join(", ")
                );
            }
            // (not vacuous: a repaired read whose queries give, in every lane, what the reference
            // gives shows nothing of the repair; the repaired translation, equal to the reference
            // everywhere, differs then from the queries in the lanes counted)
            for r in READS.into_iter().filter(|&r| repairs(r)) {
                if !rows.iter().any(|(x, _, t)| *x == r && t.differ > 0) {
                    wrong.push(format!("{r:?}: the queries give what the reference gives in every lane, in each dispatch: the repair is not shown to do anything"));
                }
            }
            assert!(wrong.is_empty(), "{} faults where the title defines the result: {wrong:#?}", wrong.len());
        }
    }
}

/// What [`Masks`] chases a program's lane masks by, found as [`Lanes::new`] finds it: the block
/// making each value, the place in it of the instruction making it, the natural loops (each
/// header's blocks by reverse-postorder index), each block's reverse-postorder index; and the
/// headers of the loops holding each block.
struct MaskParts {
    defs: HashMap<Value, usize>,
    at: HashMap<Value, usize>,
    loops: HashMap<usize, Vec<bool>>,
    index: Vec<usize>,
    within: Vec<Vec<usize>>,
}

impl MaskParts {
    fn masks<'m>(&'m self, p: &'m Program) -> Masks<'m> {
        Masks { p, defs: &self.defs, at: &self.at, loops: &self.loops, index: &self.index }
    }
}

fn mask_parts(p: &Program) -> MaskParts {
    let mut defs = HashMap::new();
    for (blk, block) in p.blocks.iter().enumerate() {
        defs.extend(block.phis.iter().map(|ph| (ph.value, blk)));
        defs.extend(block.insts.iter().flat_map(|i| i.writes.iter()).map(|w| (w.1, blk)));
    }
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; p.blocks.len()];
    for (i, &b) in order.iter().enumerate() {
        index[b] = i;
    }
    let mut loops: HashMap<usize, Vec<bool>> = HashMap::new();
    for &q in &order {
        for s in p.blocks[q].exit.successors() {
            if index[s] > index[q] {
                continue;
            }
            let set = loops.entry(s).or_insert_with(|| vec![false; order.len()]);
            set[index[s]] = true;
            let mut work = vec![q];
            while let Some(x) = work.pop() {
                if index[x] == usize::MAX || std::mem::replace(&mut set[index[x]], true) {
                    continue;
                }
                work.extend(p.blocks[x].preds.iter().copied());
            }
        }
    }
    let within = (0..p.blocks.len())
        .map(|blk| {
            let mut hs: Vec<usize> = loops.iter().filter(|(_, set)| index[blk] != usize::MAX && set[index[blk]]).map(|(&h, _)| h).collect();
            hs.sort_unstable();
            hs
        })
        .collect();
    MaskParts { defs, at: made_at(p), loops, index, within }
}

/// The value the last instruction of `p` that writes `r` writes.
fn written(p: &Program, r: Reg) -> Value {
    p.blocks.iter().flat_map(|b| b.insts.iter()).filter_map(|i| i.write(r)).last().expect("a write")
}

/// [`mask_holds`] and [`mask_within`] of a program's values, with a fresh budget.
fn holds(m: &Masks, v: Value, t: Value) -> bool {
    mask_holds(m, v, t, &mut Vec::new(), &mut 256)
}

fn within(m: &Masks, v: Value, t: Value) -> bool {
    mask_within(m, v, t, &mut Vec::new(), &mut 256)
}

/// A mask is within EXEC where it is an OR of two such (a compare's, an AND with a copy of
/// EXEC), an AND-NOT of EXEC's copy by anything; not an AND-NOT of anything by it, nor a
/// whole-quad mask of it. A mask holds EXEC where it is a copy, a whole-quad mask or an OR with
/// it; not an AND.
#[test]
fn a_mask_is_within_or_holds_exec_by_its_making() {
    let p = program(&[
        sop1(0x03, 40, 126),            // s_mov_b32 s40, exec_lo
        0xD4C4_0000 | 41,               // v_cmp_gt_u32 s41, 16, v0 (VOP3)
        (128 + 16) | 256 << 9,
        sop2(0x0E, 42, 40, 5),          // s_and_b32 s42, s40, s5
        sop2(0x10, 43, 41, 42),         // s_or_b32 s43, s41, s42
        sop2(0x14, 44, 40, 5),          // s_andn2_b32 s44, s40, s5
        sop2(0x14, 45, 5, 40),          // s_andn2_b32 s45, s5, s40
        sop1(0x09, 46, 40),             // s_wqm_b32 s46, s40
        sop2(0x10, 47, 5, 40),          // s_or_b32 s47, s5, s40
        sop2(0x0E, 48, 5, 40),          // s_and_b32 s48, s5, s40
    ]);
    let parts = mask_parts(&p);
    let m = parts.masks(&p);
    let exec = p.blocks[0].insts[0].read(Reg::S(EXEC)).expect("EXEC read");
    let s = |n: u8| written(&p, Reg::S(n));
    assert!(within(&m, s(40), exec) && holds(&m, s(40), exec), "a copy");
    assert!(within(&m, s(43), exec), "an OR of a compare and an AND");
    assert!(!within(&m, s(43), s(41)), "an OR is not within one of its operands");
    assert!(within(&m, s(44), exec), "an AND-NOT of EXEC's copy");
    assert!(!within(&m, s(45), exec), "an AND-NOT by EXEC's copy");
    assert!(holds(&m, s(46), exec) && !within(&m, s(46), exec), "a whole-quad mask");
    assert!(holds(&m, s(47), exec), "an OR with EXEC's copy");
    assert!(!holds(&m, s(48), exec), "an AND with EXEC's copy");
}

/// A loop header's join is within (or holds) a value made before the loop where what the back
/// edge brings is so given the join so (induction over the passes); not a value made in the
/// loop, which may differ from pass to pass.
#[test]
fn a_loop_join_is_within_only_a_value_made_before_the_loop() {
    let back: i16 = 4 - 11;
    let p = program(&[
        sop1(0x03, 40, 126),               // s_mov_b32 s40, exec_lo
        sop1(0x03, 44, 128),               // s_mov_b32 s44, 0
        sop1(0x03, 45, 40),                // s_mov_b32 s45, s40
        sop1(0x03, 41, 40),                // s_mov_b32 s41, s40
        sop1(0x03, 43, 126),               // (the loop) s_mov_b32 s43, exec_lo
        sop2(0x0E, 41, 41, 5),             // s_and_b32 s41, s41, s5
        sop2(0x0E, 44, 44, 43),            // s_and_b32 s44, s44, s43
        sop2(0x10, 45, 45, 5),             // s_or_b32 s45, s45, s5
        sop2(0x02, 50, 50, 129),           // s_add_i32 s50, s50, 1
        0xBF06_0000 | (128 + 4) << 8 | 50, // s_cmp_eq_u32 s50, 4
        0xBF84_0000 | u32::from(back as u16), // s_cbranch_scc0 (the loop)
    ]);
    let parts = mask_parts(&p);
    let m = parts.masks(&p);
    let head = super::block_at(&p, 16).expect("the loop's header");
    assert!(parts.loops.contains_key(&head), "a loop at {head}");
    let join = |n: u8| p.blocks[head].phis.iter().find(|ph| ph.reg == Reg::S(n)).expect("a join").value;
    let s = |n: u8| written(&p, Reg::S(n));
    let (before, inside) = (s(40), s(43));
    assert!(within(&m, join(41), before), "an AND each pass, of a value from before the loop");
    assert!(!within(&m, join(44), inside), "of a value made in the loop");
    assert!(within(&m, s(44), inside), "the AND itself, of the same pass's value");
    assert!(holds(&m, join(45), before), "an OR each pass, of a value from before the loop");
    assert!(!holds(&m, join(45), inside), "of a value made in the loop");
}

/// In a wave64 program each dword of EXEC is chased by itself: a pair saved by
/// `s_and_saveexec_b64` and put back by `s_mov_b64` is EXEC again in both; `exec_hi` put back
/// from a compare's high dword is within EXEC's but does not hold it; a whole-quad mask of a
/// pair holds each dword of it, and not the other.
#[test]
fn a_wave64_mask_is_chased_by_dwords() {
    let p = program64(&[
        0xD4C4_0000 | 40,       // v_cmp_gt_u32 s[40:41], 16, v0 (VOP3)
        (128 + 16) | 256 << 9,
        sop1(0x24, 42, 40),     // s_and_saveexec_b64 s[42:43], s[40:41]
        sop1(0x04, 126, 42),    // s_mov_b64 exec, s[42:43]
        sop1(0x0A, 44, 40),     // s_wqm_b64 s[44:45], s[40:41]
        sop1(0x03, 127, 41),    // s_mov_b32 exec_hi, s41
    ]);
    let parts = mask_parts(&p);
    let m = parts.masks(&p);
    let insts: Vec<&Inst> = p.blocks.iter().flat_map(|b| b.insts.iter()).collect();
    let named = |name: &str| *insts.iter().find(|i| i.name() == name).unwrap_or_else(|| panic!("{name}"));
    let save = named("s_and_saveexec_b64");
    let (lo, hi) = (save.read(Reg::S(EXEC)).expect("exec_lo"), save.read(Reg::S(EXEC + 1)).expect("exec_hi"));
    let put = named("s_mov_b64");
    let (lo3, hi3) = (put.write(Reg::S(EXEC)).expect("exec_lo"), put.write(Reg::S(EXEC + 1)).expect("exec_hi"));
    assert!(holds(&m, lo3, lo) && holds(&m, hi3, hi), "put back: holds");
    assert!(within(&m, lo3, lo) && within(&m, hi3, hi), "put back: within");
    assert!(!holds(&m, lo3, hi), "the other dword");
    let narrowed = save.write(Reg::S(EXEC)).expect("the saved EXEC");
    assert!(within(&m, narrowed, lo) && !holds(&m, narrowed, lo), "s_and_saveexec_b64's EXEC");
    let hi5 = named("s_mov_b32").write(Reg::S(EXEC + 1)).expect("exec_hi");
    assert!(within(&m, hi5, hi) && !holds(&m, hi5, hi), "exec_hi from a compare's high dword");
    let s = |n: u8| written(&p, Reg::S(n));
    assert!(holds(&m, s(44), s(40)) && holds(&m, s(45), s(41)), "a whole-quad mask, by dwords");
    assert!(!holds(&m, s(45), s(40)), "a whole-quad mask, of the other dword");
}

/// The other makings, each of EXEC's copy (s40) and of s5 (any mask): a select holds (or is
/// within) EXEC only where both its operands do, -1 holds it and 0 is within it. The EXEC of a
/// save that ORs is held and not within, of one that XORs (with a mask within) or ANDs within
/// and not held; that of `s_andn1_saveexec` (the old's lanes) within, of `s_andn2_saveexec`
/// (the source's) not; `s_andn1_wrexec` within, its EXEC and its copy, `s_andn2_wrexec` not.
/// What any save keeps is the old EXEC.
#[test]
fn a_select_and_the_saves_of_exec_keep_their_operands() {
    let p = program(&[
        sop1(0x03, 40, 126),   // s_mov_b32 s40, exec_lo
        sop2(0x14, 44, 40, 5), // s_andn2_b32 s44, s40, s5
        sop2(0x10, 47, 5, 40), // s_or_b32 s47, s5, s40
        sop2(0x0A, 49, 40, 5), // s_cselect_b32 s49, s40, s5
        sop2(0x0A, 50, 40, 47), // s_cselect_b32 s50, s40, s47
        sop2(0x0A, 51, 44, 128), // s_cselect_b32 s51, s44, 0
        sop2(0x10, 52, 5, 193), // s_or_b32 s52, s5, -1
        sop2(0x0E, 53, 5, 128), // s_and_b32 s53, s5, 0
        sop1(0x3D, 54, 5),     // s_or_saveexec_b32 s54, s5
        sop1(0x03, 126, 40),   // s_mov_b32 exec_lo, s40
        sop1(0x3E, 55, 44),    // s_xor_saveexec_b32 s55, s44
        sop1(0x03, 126, 40),
        sop1(0x3C, 56, 5),     // s_and_saveexec_b32 s56, s5
        sop1(0x03, 126, 40),
        sop1(0x44, 57, 5),     // s_andn1_saveexec_b32 s57, s5
        sop1(0x03, 126, 40),
        sop1(0x3F, 58, 5),     // s_andn2_saveexec_b32 s58, s5
        sop1(0x03, 126, 40),
        sop1(0x46, 59, 5),     // s_andn1_wrexec_b32 s59, s5
        sop1(0x03, 126, 40),
        sop1(0x47, 60, 5),     // s_andn2_wrexec_b32 s60, s5
        sop1(0x03, 126, 40),
    ]);
    let parts = mask_parts(&p);
    let m = parts.masks(&p);
    let exec = p.blocks[0].insts[0].read(Reg::S(EXEC)).expect("EXEC read");
    let s = |n: u8| written(&p, Reg::S(n));
    let insts: Vec<&Inst> = p.blocks.iter().flat_map(|b| b.insts.iter()).collect();
    let set = |name: &str| {
        let inst = *insts.iter().find(|i| i.name() == name).unwrap_or_else(|| panic!("{name}"));
        inst.write(Reg::S(EXEC)).unwrap_or_else(|| panic!("{name}: EXEC"))
    };
    assert!(!holds(&m, s(49), exec) && !within(&m, s(49), exec), "a select of EXEC and anything");
    assert!(holds(&m, s(50), exec) && !within(&m, s(50), exec), "a select of two that hold it");
    assert!(within(&m, s(51), exec) && !holds(&m, s(51), exec), "a select of one within it and 0");
    assert!(holds(&m, s(52), exec), "an OR with -1");
    assert!(within(&m, s(53), exec), "an AND with 0");
    let or = set("s_or_saveexec_b32");
    assert!(holds(&m, or, exec) && !within(&m, or, exec), "s_or_saveexec's EXEC");
    let xor = set("s_xor_saveexec_b32");
    assert!(within(&m, xor, exec) && !holds(&m, xor, exec), "s_xor_saveexec's EXEC, of a mask within");
    let and = set("s_and_saveexec_b32");
    assert!(within(&m, and, exec) && !holds(&m, and, exec), "s_and_saveexec's EXEC");
    assert!(within(&m, set("s_andn1_saveexec_b32"), exec), "s_andn1_saveexec's EXEC: the old's lanes");
    assert!(!within(&m, set("s_andn2_saveexec_b32"), exec), "s_andn2_saveexec's EXEC: the source's lanes");
    let (n1, n2) = (set("s_andn1_wrexec_b32"), set("s_andn2_wrexec_b32"));
    assert!(within(&m, n1, exec) && within(&m, s(59), exec) && !holds(&m, s(59), exec), "s_andn1_wrexec");
    assert!(!within(&m, n2, exec) && !within(&m, s(60), exec), "s_andn2_wrexec");
    for n in [54, 55, 56, 57, 58] {
        assert!(holds(&m, s(n), exec) && within(&m, s(n), exec), "what a save keeps (s{n})");
    }
}

/// T is the narrowed EXEC at E (a `v_cmpx`'s) where the write's EXEC is a copy of it; there is
/// none where EXEC at E is that ORed with the copy saved before the `v_cmpx` (s53), though the
/// write's EXEC (s52) holds a value EXEC at E is made of (rule 2).
#[test]
fn a_covering_mask_holds_every_value_entering_e() {
    let p = program(&[
        sop1(0x03, 53, 126),    // s_mov_b32 s53, exec_lo
        cmpx(0xD4, 16, 0),      // v_cmpx_gt_u32 exec_lo, 16, v0
        sop1(0x03, 52, 126),    // s_mov_b32 s52, exec_lo
        sop2(0x10, 126, 52, 53), // s_or_b32 exec_lo, s52, s53
        sop1(0x03, 126, 52),    // s_mov_b32 exec_lo, s52
    ]);
    let parts = mask_parts(&p);
    let m = parts.masks(&p);
    let insts = &p.blocks[0].insts;
    let (narrowed, widened, here) = (insts[1].write(Reg::S(EXEC)), insts[3].write(Reg::S(EXEC)), insts[4].write(Reg::S(EXEC)));
    let (narrowed, widened, here) = (narrowed.expect("v_cmpx"), widened.expect("s_or"), here.expect("s_mov"));
    assert_eq!(covering_mask(&m, &parts.within, 0, 0, here, &[narrowed]), Some(narrowed));
    let s52 = written(&p, Reg::S(52));
    assert!(holds(&m, here, s52) && mask_reach(&m, widened, false).contains(&s52), "s52 a candidate by rules 1 and 3");
    assert_eq!(covering_mask(&m, &parts.within, 0, 0, here, &[widened]), None);
    assert_eq!(covering_mask(&m, &parts.within, 0, 0, here, &[narrowed, widened]), None);
}

/// T is made where no loop holding E or the write holds it (rule 3): the narrowed EXEC saved
/// before a loop (s43) and put back in it is T for E and a write in the loop; saved in the
/// loop, in each pass from that pass's `v_cmpx`, it is none, though it meets rules 1 and 2 (a
/// lane of an earlier pass's T may have run the walk and miss this pass's write).
#[test]
fn a_covering_mask_is_made_outside_the_loops_around_e_and_the_write() {
    // (the loop from word `head` to the branch back, word `last`: to word last + 1 + simm)
    let looped = |words: &[u32], head: i16| {
        let last = words.len() as i16 + 3;
        let tail = [
            sop1(0x03, 126, 40),                  // s_mov_b32 exec_lo, s40
            sop2(0x02, 50, 50, 129),              // s_add_i32 s50, s50, 1
            0xBF06_0000 | (128 + 4) << 8 | 50,    // s_cmp_eq_u32 s50, 4
            0xBF84_0000 | u32::from((head - last - 1) as u16), // s_cbranch_scc0 (the loop)
        ];
        program(&[words, &tail[..]].concat())
    };
    let narrow = [sop1(0x03, 40, 126), cmpx(0xD4, 16, 0), sop1(0x03, 43, 126)]; // s40 = exec; v_cmpx; s43 = exec
    let put = sop1(0x03, 126, 43); // s_mov_b32 exec_lo, s43
    let restore = sop1(0x03, 126, 40);
    for (what, words, head, outside) in [
        ("saved before the loop", vec![narrow[0], narrow[1], narrow[2], restore, put], 4, true),
        ("saved in the loop", vec![narrow[0], narrow[1], narrow[2], put], 1, false),
    ] {
        let p = looped(&words, head);
        let parts = mask_parts(&p);
        let m = parts.masks(&p);
        let blk = super::block_at(&p, 4 * head as usize).expect("the loop's header");
        assert!(parts.loops.contains_key(&blk), "{what}: a loop at {blk}");
        let here = p.blocks[blk].insts.iter().find(|i| i.read(Reg::S(43)).is_some()).and_then(|i| i.write(Reg::S(EXEC)));
        let (here, t) = (here.expect("EXEC put back"), written(&p, Reg::S(43)));
        assert!(holds(&m, here, t) && within(&m, t, t), "{what}: rules 1 and 2");
        let kept = covering_mask(&m, &parts.within, blk, blk, here, &[t]);
        assert_eq!(kept, outside.then_some(t), "{what}");
    }
}

/// The room of a program's lane conditions ([`room_for`]): as before below [`MANY_WALKS`] walks
/// (or with either limit 0); from it on, the nodes the megabytes asked hold, for the seconds
/// asked.
#[test]
fn room_is_by_walks() {
    let usual = Room { nodes: 1 << 24, time: None };
    for walks in [0, 1, 12, 18, 35] {
        assert_eq!(room_for(walks, 60, 4096), usual, "{walks} walks");
    }
    assert_eq!(room_for(36, 0, 4096), usual, "no time");
    assert_eq!(room_for(36, 60, 0), usual, "no memory");
    for walks in [36, 37, 72] {
        let room = room_for(walks, 60, 4096);
        assert_eq!(room.time, Some(std::time::Duration::from_secs(60)), "{walks} walks");
        assert_eq!(room.nodes as u64, (4096 << 20) / NODE_BYTES, "{walks} walks");
    }
    // (4 GB holds fb515ca9's find, some 23M nodes)
    assert!(room_for(36, 60, 4096).nodes > 23 << 20);
    // (the nodes follow the memory asked, up to what a node's index holds, and never below the
    // room every program has)
    assert_eq!(room_for(36, 1, 3000).nodes as u64, (3000 << 20) / NODE_BYTES);
    assert_eq!(room_for(36, 1, 3000).time, Some(std::time::Duration::from_secs(1)));
    assert_eq!(room_for(36, 60, 1024).nodes, NODES, "less memory than the usual room");
    assert_eq!(room_for(36, 60, 2048).nodes, NODES);
    assert_eq!(room_for(36, 60, u64::MAX).nodes, u32::MAX as usize);
}

/// A room's deadline ([`deadline`]): none without a time or past what an instant holds; from
/// the start of the [`plan`] being made on this thread ([`Begun`]), else from now.
#[test]
fn a_deadline_is_from_the_plan() {
    use std::time::{Duration, Instant};
    let room = |time| Room { nodes: NODES, time };
    assert_eq!(deadline(room(None)), None);
    assert_eq!(deadline(room(Some(Duration::from_secs(u64::MAX)))), None, "past what an instant holds");
    let before = Instant::now();
    // (by the clock: the tests run without `LARP_RT_LANES_CLOCK`)
    let crate::structure::Deadline::Clock(at) = deadline(room(Some(Duration::from_secs(60)))).unwrap() else {
        panic!("a deadline of the clock");
    };
    assert!(at >= before + Duration::from_secs(60));

    assert_eq!(BEGUN.get(), None);
    {
        let begun = Begun::now();
        let start = BEGUN.get().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        // (both tables of one plan, made at different times, share it)
        let first = deadline(room(Some(Duration::from_secs(60))));
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(deadline(room(Some(Duration::from_secs(60)))), first);
        assert_eq!(first, Some(crate::structure::Deadline::Clock(start.0 + Duration::from_secs(60))));
        // (and of the thread's own time where that is asked: from what the thread had run then)
        if let Some(ran) = start.1 {
            let of_thread = deadline_from(start, Duration::from_secs(60), true);
            assert_eq!(of_thread, Some(crate::structure::Deadline::Thread(ran + Duration::from_secs(60))));
        }
        {
            // (a plan within one keeps its own start, and gives the outer one back)
            let _inner = Begun::now();
            assert_ne!(BEGUN.get(), Some(start));
        }
        assert_eq!(BEGUN.get(), Some(start));
        drop(begun);
    }
    assert_eq!(BEGUN.get(), None);
}
