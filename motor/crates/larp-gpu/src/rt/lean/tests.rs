// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente indice do RT (23/12/2026). Desenho e codigo nossos.

use super::check::{Given, Tape, bases, compared};
use super::*;

/// Numbers made up from a seed.
struct Numbers(u64);

impl Numbers {
    fn of(seed: u64) -> Numbers {
        Numbers(0x2545_F491_4F6C_DD1D ^ (seed + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    fn under(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % most
    }

    fn yes(&mut self) -> bool {
        self.under(2) == 1
    }
}

/// The name of the structure `n`.
pub(in crate::rt) fn name(n: u64) -> u64 {
    0x7E57_0000_0000 + 0x1_0000 * n
}

/// Adds a geometry of one of the kinds the title gives, as [`Batch::geometry`] leaves it: its
/// triangles.
fn add(batch: &mut Batch, by: &mut Numbers) -> u64 {
    let (index_format, vertex_format) = ([53, 53, 57, 42, 0][by.under(5) as usize], [6, 16][by.under(2) as usize]);
    let raw = RawGeometry {
        kind: 0,
        flags: by.under(2) as u32,
        transform: by.under(2) * 0x5000,
        index_format,
        vertex_format,
        indices: 3 * (1 + by.under(9000) as u32),
        vertices: 3 * (1 + by.under(900) as u32),
        ib: 0x1000,
        vb: 0x2000,
        stride_word: if vertex_format == 16 { 8 } else { 12 + 4 * by.under(4) },
    };
    let mut desc = describe_raw(raw, 1).expect("one the host builds").desc;
    let (at, triangles) = (batch.geometries.len() as u32, triangles_of(&desc));
    let mut place = |on: u64| 0x3_0000_0000 + on * by.under(1 << 24);
    let (source, plain, header, vertices) = (place(4), place(4), place(8), place(4));
    // SAFETY: a triangle description.
    let t = unsafe { &mut desc.Anonymous.Triangles };
    (t.Transform3x4, t.IndexBuffer, t.VertexBuffer.StartAddress) = (0, 0, 0);
    match index_format {
        0 => {}
        53 => batch.decodes.push((at, (source & !15, source & 15), t.IndexCount / 3, by.yes(), 4 * by.under(9000) as u32)),
        _ => t.IndexBuffer = plain,
    }
    match vertex_format {
        16 => batch.positions.push((at, (header & !15, header & 15), t.VertexCount, 8)),
        _ => t.VertexBuffer.StartAddress = vertices,
    }
    if raw.transform != 0 {
        batch.transforms.push((at, raw.transform + 48 * u64::from(at), std::array::from_fn(|_| by.under(1 << 32) as u32)));
    }
    batch.geometries.push(desc);
    u64::from(triangles)
}

/// The updates of the structures `first` to `first + many`, made up: of one to three geometries of
/// every kind, some asking for a compacted size, each on a scratch of the title's that comes round.
pub(in crate::rt) fn some(first: u64, many: u64) -> Batch {
    let mut batch = Batch::default();
    for n in first..first + many {
        let by = &mut Numbers::of(n);
        let (at, geometries) = (batch.geometries.len() as u32, 1 + by.under(3) as u32);
        let triangles = (0..geometries).map(|_| add(&mut batch, by)).sum();
        let needs = 1 + by.under(700);
        batch.names.insert(name(n));
        batch.spans.push(None);
        batch.ones.push(One {
            dest: name(n),
            flags: 0x25 | by.under(2) as u32 * ALLOW_COMPACTION,
            first: at,
            many: geometries,
            block: 0,
            size: 4096 + 256 * n,
            copy: copy_bytes(u64::from(geometries), triangles),
            at: 16 * by.under(1 << 20),
            info: Info {
                ResultDataMaxSizeInBytes: 8192 + n,
                ScratchDataSizeInBytes: 5000 + n,
                UpdateScratchDataSizeInBytes: needs,
            },
            scratch: Some((0x9000_0000 + 256 * (n % 90), 1024)),
        });
    }
    batch
}

/// In what the updates of `batch` are not the jobs of `of`.
fn not_as(batch: &Batch, of: &[Job]) -> Option<(u64, &'static str)> {
    let jobs = batch.jobs();
    assert_eq!(jobs.len(), of.len());
    assert_eq!(batch.names.len(), of.len());
    assert!(of.iter().all(|j| batch.writes(j.dest)));
    jobs.iter().zip(of).find_map(|(a, b)| ahead::check::differs(a, b).map(|what| (b.dest, what)))
}

const AT: Bases =
    Bases { transforms: 0x6_0000_0100, decoded: 0x6_1000_0000, scratch: 0x6_2000_0000, sizes: Some(0x6_3000_0040), pool: 0x7_0000_0000 };

/// What [`record_jobs`], with [`place_transforms`] and [`write_copies`], gives the list for
/// updates in place, written out from those: `jobs`, and where in the pool each one's copy lies.
fn the_old_way(mut jobs: Vec<Job>, places: &[u64], at: &Bases) -> Vec<Given> {
    let mut given = Vec::new();
    let mut to = 0;
    for job in &mut jobs {
        for &(g, ..) in &job.transforms {
            job.geometries[g].Anonymous.Triangles.Transform3x4 = at.transforms + to;
            to += 48;
        }
    }
    let mut to = 0;
    for job in &mut jobs {
        for &(g, (source, bias), triangles, swap, bytes) in &job.decodes {
            // SAFETY: a triangle description.
            let t = unsafe { &mut job.geometries[g].Anonymous.Triangles };
            given.push(Given::Pass {
                constants: vec![triangles, u32::from(swap), bias as u32, t.VertexCount, bytes],
                from: vec![source],
                into: at.decoded + to,
                groups: triangles.div_ceil(2).div_ceil(64).max(1),
            });
            t.IndexBuffer = at.decoded + to;
            to += decoded_indices(triangles);
        }
    }
    for job in &mut jobs {
        for &(g, (source, bias), vertices, stride) in &job.positions {
            given.push(Given::Pass {
                constants: vec![vertices, stride, bias as u32, 0],
                from: vec![source],
                into: at.decoded + to,
                groups: vertices.div_ceil(64).max(1),
            });
            job.geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = at.decoded + to;
            to += (u64::from(vertices) * 12).next_multiple_of(256);
        }
    }
    let align = |a: u64| (a & !15, (a & 15) as u32);
    for (job, place) in jobs.iter().zip(places) {
        let mut first = 0;
        for (g, d) in job.geometries.iter().enumerate() {
            // SAFETY: a triangle description.
            let (triangles, t) = (triangles_of(d), unsafe { d.Anonymous.Triangles });
            let index_size = match t.IndexFormat {
                DXGI_FORMAT_R16_UINT => 2,
                DXGI_FORMAT_R32_UINT => 4,
                _ => 0,
            };
            let any = t.VertexBuffer.StartAddress;
            let (vb, vbias) = align(any);
            let (ib, ibias) = align(if index_size != 0 { t.IndexBuffer } else { any });
            let (tf, tbias) = align(if t.Transform3x4 != 0 { t.Transform3x4 } else { any });
            let groups = triangles.div_ceil(64).clamp(1, 65535);
            let mut constants = vec![triangles, first, g as u32, job.count, t.VertexFormat.0 as u32, t.VertexBuffer.StrideInBytes as u32];
            constants.extend([t.VertexCount, vbias, index_size, ibias, u32::from(t.Transform3x4 != 0), tbias, groups * 64, 0, 0, 0]);
            given.push(Given::Pass { constants, from: vec![vb, ib, tf], into: at.pool + place, groups });
            first += triangles;
        }
    }
    let (mut own, mut slot) = (0, 0);
    for job in &jobs {
        let scratch = job.scratch.map_or(at.scratch + own, |s| s.0);
        if job.scratch.is_none() {
            own += job.info.UpdateScratchDataSizeInBytes.max(1).next_multiple_of(256);
        }
        let size = at.sizes.filter(|_| job.flags & ALLOW_COMPACTION != 0).map(|s| s + 8 * slot);
        slot += u64::from(size.is_some());
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: job.dest,
            Inputs: host_inputs(false, job.flags, job.count, &job.geometries, 0),
            SourceAccelerationStructureData: job.dest,
            ScratchAccelerationStructureData: scratch,
        };
        given.push(Given::build(&desc, size));
    }
    given
}

/// Three calls held one behind another, on the title's scratch where none before has it.
fn held() -> Batch {
    let (mut held, mut taken) = (Batch::default(), Taken::default());
    let mut own = 0;
    for (first, many) in [(0, 40), (40, 1), (41, 160)] {
        let mut call = some(first, many);
        own += on_titles(&mut call, &mut taken);
        held.append(&mut call);
        assert!(call.is_empty() && call.names.is_empty() && call.geometries.is_empty());
    }
    assert!(own > 0 && own < 201, "{own}");
    assert_eq!(held.ones.iter().filter(|o| o.scratch.is_none()).count() as u64, own);
    held
}

#[test]
fn the_card_gets_what_the_old_way_gives_it() {
    let mut batch = held();
    let places: Vec<u64> = batch.ones.iter().map(|o| o.at).collect();
    let (jobs, sized) = (batch.jobs(), batch.ones.iter().filter(|o| o.sized()).count());
    assert!(!batch.decodes.is_empty() && !batch.positions.is_empty() && !batch.transforms.is_empty() && sized > 0);
    let (decodes, positions, geometries) = (batch.decodes.len(), batch.positions.len(), batch.geometries.len());
    let decoded = batch.decoded_bytes();
    let mut tape = Tape::default();
    let triangles = batch.give(&AT, &mut tape);
    let old = the_old_way(jobs, &places, &AT);
    assert_eq!(compared(&tape.given, &old), (0, None));
    assert_eq!(tape.given, old);
    // The parts, each behind the ones before.
    let copied = decodes + positions + geometries;
    assert_eq!(
        tape.parts,
        [
            (Part::Indices, 0),
            (Part::Positions, decodes),
            (Part::Copies, decodes + positions),
            (Part::Builds, copied),
            (Part::End, copied + batch.len())
        ]
    );
    assert_eq!(triangles, batch.geometries.iter().map(|g| u64::from(triangles_of(g))).sum::<u64>());
    // What was decoded ends where the buffer made for it does.
    let last = tape.given[..decodes + positions].iter().map(|g| match g {
        Given::Pass { constants, into, .. } if constants.len() == 5 => into + decoded_indices(constants[0]),
        Given::Pass { constants, into, .. } => into + decoded_positions(constants[0]),
        Given::Build { .. } => panic!("a build among the passes"),
    });
    assert_eq!(last.max(), Some(AT.decoded + decoded));
    // The check finds where the old way's buffers begin by what it gave.
    let own = batch.ones.iter().position(|o| o.scratch.is_none());
    assert_eq!(bases(&old, own, AT.pool), AT);
}

#[test]
fn without_a_buffer_for_the_sizes_none_is_asked() {
    let mut batch = some(0, 30);
    let (jobs, places): (_, Vec<u64>) = (batch.jobs(), batch.ones.iter().map(|o| o.at).collect());
    let at = Bases { sizes: None, ..AT };
    let mut tape = Tape::default();
    batch.give(&at, &mut tape);
    assert_eq!(tape.given, the_old_way(jobs, &places, &at));
    assert!(tape.given.iter().all(|g| !matches!(g, Given::Build { size: Some(_), .. })));
}

#[test]
fn the_check_tells_any_command_apart() {
    let mut batch = some(3, 12);
    let mut tape = Tape::default();
    batch.give(&AT, &mut tape);
    let given = tape.given;
    let builds = given.iter().position(|g| matches!(g, Given::Build { .. })).expect("builds");
    assert_eq!(compared(&given, &given), (0, None));
    let changed = |at: usize, change: &dyn Fn(&mut Given)| {
        let mut other = given.clone();
        change(&mut other[at]);
        let (n, said) = compared(&other, &given);
        assert_eq!(n, 1);
        said.expect("said")
    };
    let tells = |at: usize, what: &str, change: &dyn Fn(&mut Given)| {
        let said = changed(at, change);
        assert!(said.contains(what) && said.starts_with(&format!("command {at} of {}", given.len())), "{what}: {said}");
    };
    tells(0, "constants", &|g| if let Given::Pass { constants, .. } = g { constants[0] += 1 });
    tells(1, "reads", &|g| if let Given::Pass { from, .. } = g { from[0] += 16 });
    tells(2, "writes", &|g| if let Given::Pass { into, .. } = g { *into += 256 });
    tells(2, "groups", &|g| if let Given::Pass { groups, .. } = g { *groups += 1 });
    tells(builds + 1, "the structure built", &|g| if let Given::Build { from, .. } = g { *from += 256 });
    tells(builds + 1, "scratch", &|g| if let Given::Build { scratch, .. } = g { *scratch += 256 });
    tells(builds + 1, "inputs", &|g| if let Given::Build { inputs, .. } = g { inputs[1] ^= 4 });
    tells(builds + 1, "geometries", &|g| if let Given::Build { geometries, .. } = g { geometries[0][6] += 1 });
    tells(builds + 1, "size goes", &|g| if let Given::Build { size, .. } = g { *size = Some(1) });
    // One too few, one too many, two changed about.
    assert_eq!(compared(&given[1..], &given[1..given.len() - 1]).0, 1);
    assert!(compared(&given[..given.len() - 1], &given).1.expect("said").contains("commands for"));
    let mut other = given.clone();
    other.swap(builds - 1, builds);
    let (n, said) = compared(&other, &given);
    assert!(n == 2 && said.expect("said").contains("the order"));
}

#[test]
fn updates_of_calls_held_together_are_those_of_each() {
    let mut jobs = Vec::new();
    let mut batch = Batch::default();
    for (first, many) in [(0, 7), (7, 1), (8, 30)] {
        let mut call = some(first, many);
        jobs.extend(call.jobs());
        batch.append(&mut call);
    }
    assert_eq!(not_as(&batch, &jobs), None);
    assert!(!batch.writes(name(38)));
    // Those that go the old way after all are counted (other tests count theirs too).
    let counted = || N[AS_JOBS].load(Ordering::Relaxed);
    let before = counted();
    assert_eq!(some(0, 38).into_jobs().len(), 38);
    assert!(counted() >= before + 38);
    // The memory of a batch recorded is the next one's, with nothing in it.
    batch.back();
    let again = Batch::spare();
    assert!(again.is_empty() && again.names.is_empty() && again.jobs().is_empty() && again.blocks.is_empty() && again.spans.is_empty());
}

#[test]
fn an_update_left_out_takes_nothing_of_the_others_with_it() {
    let batch = held();
    for gone in [&[][..], &[0], &[200], &[0, 1, 5, 41, 42, 99, 200], &[40]] {
        let mut left = held();
        left.leave_out(gone);
        let jobs: Vec<Job> = batch.jobs().into_iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, j)| j).collect();
        assert_eq!(not_as(&left, &jobs), None, "{gone:?}");
        let at = |b: &Batch| b.ones.iter().map(|o| (o.dest, o.at, o.copy)).collect::<Vec<_>>();
        let of_all = at(&batch);
        assert_eq!(at(&left), of_all.iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, o)| *o).collect::<Vec<_>>());
    }
    let mut none = some(0, 3);
    none.leave_out(&[0, 1, 2]);
    assert!(none.is_empty() && none.geometries.is_empty() && none.decodes.is_empty() && none.names.is_empty());
}

#[test]
fn a_scratch_range_ends_where_the_next_begins() {
    let by = &mut Numbers::of(1);
    for _ in 0..100 {
        let all: Vec<u64> = (0..1 + by.under(40)).map(|_| 0x1000 + 256 * by.under(60)).collect();
        let mut rising = all.clone();
        rising.sort_unstable();
        let end = 0x1000 + 256 * by.under(70);
        for &at in &all {
            let left = end.saturating_sub(at);
            // ([`title_scratch`]'s words.)
            let old = all.iter().filter(|&&s| s > at).min().map_or(left, |&next| (next - at).min(left));
            assert_eq!(range_from(&rising, at, left), old);
        }
    }
}

#[test]
fn the_sizes_of_a_shape_are_asked_for_once() {
    let info = |n: u64| Info { ResultDataMaxSizeInBytes: n, ScratchDataSizeInBytes: n + 1, UpdateScratchDataSizeInBytes: n + 2 };
    let shape = |n: u64| [0x7E57_0001 | n << 40, 5, 6, 7];
    let words = |i: Info| [i.ResultDataMaxSizeInBytes, i.ScratchDataSizeInBytes, i.UpdateScratchDataSizeInBytes];
    for n in 0..50 {
        assert_eq!(words(sizes(&shape(n), || info(100 * n))), words(info(100 * n)));
    }
    for n in 0..50 {
        assert_eq!(words(sizes(&shape(n), || panic!("asked again"))), words(info(100 * n)));
    }
    // A longer one that begins as another is another.
    let longer = [&shape(1)[..], &[0, 0, 0]].concat();
    assert_eq!(words(sizes(&longer, || info(9))), words(info(9)));
}

#[test]
fn a_shape_is_all_of_a_geometry_but_where_it_lies() {
    let geometry = |change: &dyn Fn(&mut RawGeometry)| {
        let mut raw = RawGeometry {
            kind: 0,
            flags: 1,
            transform: 0x5000,
            index_format: 57,
            vertex_format: 6,
            indices: 30,
            vertices: 40,
            ib: 0x1000,
            vb: 0x2000,
            stride_word: 12,
        };
        change(&mut raw);
        describe_raw(raw, 0x100).expect("one the host builds").desc
    };
    let of = |change: &dyn Fn(&mut RawGeometry)| shape_of(&geometry(change), 0);
    let one = of(&|_| {});
    let others = [
        of(&|g| g.flags = 2),
        of(&|g| g.transform = 0),
        of(&|g| g.index_format = 42),
        of(&|g| g.index_format = 0),
        of(&|g| g.vertex_format = 10),
        of(&|g| g.indices = 33),
        of(&|g| g.vertices = 41),
        of(&|g| g.stride_word = 16),
    ];
    for (i, other) in others.iter().enumerate() {
        assert_ne!(*other, one, "{i}");
        assert!(others[..i].iter().all(|o| o != other), "{i}");
    }
    // Where: whether there is one, and no more; one set later is one.
    let mut g = geometry(&|_| {});
    // SAFETY: a triangle description.
    let t = unsafe { &mut g.Anonymous.Triangles };
    (t.IndexBuffer, t.VertexBuffer.StartAddress, t.Transform3x4) = (0x7_0000, 0x8_0000, 0x9_0000);
    assert_eq!(shape_of(&g, 0), one);
    // SAFETY: as above.
    let t = unsafe { &mut g.Anonymous.Triangles };
    (t.IndexBuffer, t.VertexBuffer.StartAddress, t.Transform3x4) = (0, 0, 0);
    assert_ne!(shape_of(&g, 0), one);
    assert_eq!(shape_of(&g, INDICES | VERTICES | TRANSFORM), one);
}

#[test]
fn a_packed_length_is_read_again_only_once_its_bytes_may_have_changed() {
    let ib = 0x7E57_0000;
    assert_eq!(remembered(ib, Some(1), || 0), 0);
    assert_eq!(remembered(ib, Some(1), || 500), 500, "what could not be read is not known");
    assert_eq!(remembered(ib, Some(1), || panic!("read again")), 500);
    assert_eq!(remembered(ib, Some(2), || 600), 600);
    assert_eq!(remembered(ib, Some(2), || panic!("read again")), 600);
    // Not in a piece: title memory, which may be written at any time.
    assert_eq!(remembered(ib, None, || 700), 700);
    assert_eq!(remembered(ib, None, || 800), 800);
    assert_eq!(remembered(ib, Some(2), || panic!("read again")), 600);
}

#[test]
fn only_a_way_nothing_else_takes_is_lean() {
    assert_eq!(way_of(true, false, true), Way::Lean);
    assert_eq!(way_of(false, true, true), Way::Check);
    assert_eq!(way_of(false, false, true), Way::Old);
    for (asked, check) in [(true, false), (false, true), (false, false)] {
        assert_eq!(way_of(asked, check, false), Way::Old);
    }
}

/// An object that only counts for nothing who holds it.
fn resource() -> ID3D12Resource {
    use std::ffi::c_void;
    use windows::core::{GUID, HRESULT, IUnknown_Vtbl};
    unsafe extern "system" fn asked(_: *mut c_void, _: *const GUID, _: *mut *mut c_void) -> HRESULT {
        HRESULT(0x8000_4002_u32 as i32)
    }
    unsafe extern "system" fn held(_: *mut c_void) -> u32 {
        1
    }
    static CALLS: IUnknown_Vtbl = IUnknown_Vtbl { QueryInterface: asked, AddRef: held, Release: held };
    let object: &'static &'static IUnknown_Vtbl = Box::leak(Box::new(&CALLS));
    // SAFETY: an object whose first word names its calls, alive for good; the tests make none of
    // the resource's own.
    unsafe { ID3D12Resource::from_raw(std::ptr::from_ref(object).cast_mut().cast()) }
}

/// The record of a structure an update of `one` stands on.
pub(super) fn standing(one: &One, resource: &ID3D12Resource) -> Structure {
    Structure {
        resource: resource.clone(),
        gpu: one.dest,
        size: one.size,
        lease: None,
        span: None,
        top: false,
        updatable: true,
        cleared: false,
        holds: None,
        range: Some(Arc::new(Range { at: one.at, len: one.copy, triangles: 1, array: false, span: None })),
        ranges: None,
        compactable: false,
        built_compactable: true,
        compacted: None,
        updated: None,
    }
}

#[test]
fn an_update_finds_where_its_structure_stands_and_writes_three_fields_of_its_record() {
    let (one, other) = (resource(), resource());
    let lies = |i: usize| if i % 7 < 5 { &one } else { &other };
    // (The structures of this test: taken out again at its end.)
    let of = |f: &mut dyn FnMut(&mut BTreeMap<u64, Structure>)| f(map().get_or_insert_with(BTreeMap::new));
    let updates = some(1000, 150);
    let names: Vec<u64> = updates.names().collect();
    of(&mut |m| {
        for (i, o) in updates.ones.iter().enumerate() {
            m.insert(o.dest, standing(o, lies(i)));
        }
    });
    let placed = || {
        let mut call = Call { batch: some(1000, 150), asked: vec![(0, 1); 150], ..Call::default() };
        assert_eq!(call.places(), Ok(()));
        assert_eq!(call.batch.blocks.len(), 2);
        call.batch
    };
    // Behind an update in the second of their buffers.
    let mut batch = some(2000, 1);
    batch.blocks.push(other.clone());
    batch.append(&mut placed());
    assert_eq!(batch.blocks.len(), 2);
    let blocks: Vec<_> = batch.jobs().iter().map(|j| j.block.as_ref().map(|b| b.as_raw())).collect();
    assert_eq!(blocks[0], Some(other.as_raw()));
    assert!(blocks[1..].iter().enumerate().all(|(i, b)| *b == Some(lies(i).as_raw())));
    let mut batch = placed();
    assert!(batch.ones.iter().enumerate().all(|(i, o)| batch.blocks[o.block as usize].as_raw() == lies(i).as_raw()));

    // Two are gone and one takes no update by the time they are recorded.
    of(&mut |m| {
        m.remove(&names[2]);
        m.remove(&names[149]);
        m.get_mut(&names[70]).expect("there").updatable = false;
    });
    let flags: Vec<u32> = batch.ones.iter().map(|o| o.flags).collect();
    let mut seen = Vec::new();
    let copies = batch.stand(true, |s, flags, size| {
        updated(s, flags, None);
        seen.push((s.gpu, flags, size));
    });
    let copies = copies.unwrap_or_else(|_| panic!("each stays where it is"));
    let left: Vec<usize> = (0..150).filter(|i| ![2, 70, 149].contains(i)).collect();
    assert_eq!(batch.names().collect::<Vec<_>>(), left.iter().map(|&i| names[i]).collect::<Vec<_>>());
    assert_eq!(copies.iter().map(|r| r.at).collect::<Vec<_>>(), batch.ones.iter().map(|o| o.at).collect::<Vec<_>>());
    // Those with a size have the slots in their order.
    let mut slot = 0;
    for (&i, (gpu, its, size)) in left.iter().zip(&seen) {
        assert_eq!((*gpu, *its), (names[i], flags[i]));
        let sized = flags[i] & ALLOW_COMPACTION != 0;
        assert_eq!(*size, sized.then_some(slot));
        slot += u32::from(sized);
    }
    of(&mut |m| {
        for &i in &left {
            let s = m.get(&names[i]).expect("there");
            assert!(s.updatable && s.updated.is_none() && s.built_compactable && s.gpu == names[i]);
            assert_eq!(s.compactable, flags[i] & ALLOW_COMPACTION != 0);
        }
    });
    // A copy of positions too small for the update would move: none of them is recorded lean.
    let mut small = some(1000, 1);
    small.ones[0].copy += 1;
    assert!(small.stand(true, |_, _, _| panic!("not this one")).is_err());
    // And what does not stand sends the call the old way.
    let ends: [&dyn Fn(&mut Structure); 6] = [
        &|s| s.top = true,
        &|s| s.updatable = false,
        &|s| s.gpu += 256,
        &|s| s.cleared = true,
        &|s| s.range = None,
        &|s| s.range = Some(Arc::new(Range { at: 0, len: 8, triangles: 1, array: false, span: None })),
    ];
    let places = |triangles: u64| {
        let mut call = Call { batch: some(1000, 1), asked: vec![(0, triangles)], ..Call::default() };
        call.places()
    };
    assert_eq!((places(1), places(0)), (Ok(()), Err(Why::Standing)));
    for (i, end) in ends.iter().enumerate() {
        of(&mut |m| {
            let mut s = standing(&some(1000, 1).ones[0], &one);
            end(&mut s);
            m.insert(names[0], s);
        });
        assert_eq!(places(1), Err(Why::Standing), "{i}");
    }
    of(&mut |m| names.iter().for_each(|n| drop(m.remove(n))));
    assert_eq!(places(1), Err(Why::Standing));
}
