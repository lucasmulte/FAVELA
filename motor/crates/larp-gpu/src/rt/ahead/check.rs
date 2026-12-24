// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente RT em paralelo (22/12/2026). Desenho e codigo nossos.
//
//! `LARP_RT_AHEAD=check` (diagnostics, never for times): whether what the threads make of a call
//! of the title's is what its own thread makes of it at the call.
//!
//! Each call is noted and left to the threads as with `1`, and its jobs are made at the call as
//! well, as without the switch ([`at_call`]). Those are the ones recorded, so the picture is that
//! of the switch off. As the flush takes the threads' they are compared, structure by structure
//! ([`compared`]): every field of a bottom level's job that the recording reads ([`differs`]),
//! the order of the jobs, and the host copies they read, in their order. The scratch is compared
//! as the title gave it: who gets it in a batch is decided behind this, by the same rule for both
//! ([`hold::push`]).

use super::*;

/// `LARP_RT_AHEAD=check`.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| is_check(std::env::var("LARP_RT_AHEAD").ok().as_deref()))
}

pub(in crate::rt) fn is_check(word: Option<&str>) -> bool {
    word.is_some_and(|w| w.trim().eq_ignore_ascii_case("check"))
}

/// The jobs of the title's build call of `n` descriptions at `descs`, made here and now as without
/// the switch; `None`, counted, where they would not be held then.
pub(super) fn at_call(n: u64, descs: u64) -> Option<Jobs> {
    let jobs = call_jobs(made()?, n, descs as *const u8);
    let copies = COPIES.take();
    let held = hold::takes(&jobs);
    count(NOT_HELD, u64::from(!held));
    held.then_some(Jobs { jobs, copies })
}

/// In what the job `a`, made by a thread of ours, is not `b`, made at the call.
pub(in crate::rt) fn differs(a: &Job, b: &Job) -> Option<&'static str> {
    let words = |j: &Job| -> Vec<[u64; 10]> { j.geometries.iter().map(repeats::words).collect() };
    let sizes = |j: &Job| [j.info.ResultDataMaxSizeInBytes, j.info.ScratchDataSizeInBytes, j.info.UpdateScratchDataSizeInBytes];
    let block = |j: &Job| j.block.as_ref().map(|b| b.as_raw());
    let span = |j: &Job| j.span.as_ref().map(|(s, len)| (s.chunks(), *len));
    let same = [
        ("the structure, its flags or its count", (a.dest, a.top, a.flags, a.count) == (b.dest, b.top, b.flags, b.count)),
        ("the geometries", words(a) == words(b)),
        ("the packed indices", a.decodes == b.decodes),
        ("the quantised positions", a.positions == b.positions),
        ("the transforms", a.transforms == b.transforms),
        ("a geometry built empty", a.cleared == b.cleared),
        ("the sizes", sizes(a) == sizes(b)),
        ("the block", block(a) == block(b)),
        ("the span", span(a) == span(b)),
        // (A thread's is what the structure stands in, which the range must hold.)
        ("the title's range", a.range <= b.range),
        ("the scratch", a.scratch == b.scratch),
        ("the sizes asked", a.posts == b.posts),
    ];
    same.iter().find(|s| !s.1).map(|s| s.0)
}

/// Each difference between a call's jobs made by a thread of ours, `ahead`, and at the call,
/// `at_call`: the structure (0: the call) and what. `names`: the structures the call updates.
pub(super) fn differences(names: &[u64], ahead: &Jobs, at_call: &Jobs) -> Vec<(u64, &'static str)> {
    let mut all = Vec::new();
    for &name in names {
        let of = |jobs: &Jobs| jobs.jobs.iter().position(|j| j.dest == name);
        let what = match (of(ahead), of(at_call)) {
            (Some(a), Some(b)) => differs(&ahead.jobs[a], &at_call.jobs[b]),
            (None, None) => None,
            (Some(_), None) => Some("made by a thread and refused at the call"),
            (None, Some(_)) => Some("made at the call and refused on a thread"),
        };
        all.extend(what.map(|what| (name, what)));
    }
    let order = |jobs: &Jobs| -> Vec<u64> { jobs.jobs.iter().map(|j| j.dest).collect() };
    if all.is_empty() && order(ahead) != order(at_call) {
        all.push((0, "the order of the structures"));
    }
    let copies = |jobs: &Jobs| -> Vec<(usize, u64, u64)> {
        jobs.copies.iter().map(|(copy, at, len)| (Arc::as_ptr(copy) as usize, *at, *len)).collect()
    };
    if copies(ahead) != copies(at_call) {
        all.push((0, "the host copies"));
    }
    all
}

const CALLS: usize = 0;
const UPDATES: usize = 1;
const GEOMETRIES: usize = 2;
const DIFFERENT: usize = 3;
const REFUSED: usize = 4;
const NOT_HELD: usize = 5;

/// Since the start.
static N: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
/// The first difference.
static FIRST: Mutex<Option<String>> = Mutex::new(None);

fn count(what: usize, n: u64) {
    N[what].fetch_add(n, Ordering::Relaxed);
}

/// Counts the [`differences`] of a call.
pub(super) fn compared(names: &[u64], ahead: &Jobs, at_call: &Jobs) {
    let all = differences(names, ahead, at_call);
    count(CALLS, 1);
    count(UPDATES, names.len() as u64);
    count(GEOMETRIES, at_call.jobs.iter().map(|j| j.geometries.len() as u64).sum());
    count(DIFFERENT, all.len() as u64);
    count(REFUSED, (names.len() - at_call.jobs.len().min(names.len())) as u64);
    let Some((name, what)) = all.first() else { return };
    let mut first = FIRST.lock().unwrap_or_else(|e| e.into_inner());
    if first.is_none() {
        let said = format!("frame {} structure {name:#x}: {what}, {} in the call", crate::frame::current(), all.len());
        tracing::warn!(target: "larp_gpu::host", "ahead check: the first difference: {said}");
        *first = Some(said);
    }
}

/// The line of the totals, with the report's.
pub(super) fn report(frame: u64) {
    if !on() {
        return;
    }
    static FROM: OnceLock<u64> = OnceLock::new();
    let frames = frame - *FROM.get_or_init(|| frame);
    let n: [u64; 6] = std::array::from_fn(|i| N[i].load(Ordering::Relaxed));
    let first = FIRST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    tracing::info!(
        target: "larp_gpu::host",
        "ahead check: frames={frames} calls={} updates={} geometries={} different={} refused={} not_held={}; the first: {}",
        n[CALLS],
        n[UPDATES],
        n[GEOMETRIES],
        n[DIFFERENT],
        n[REFUSED],
        n[NOT_HELD],
        first.unwrap_or_else(|| "none".to_owned()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An update of the structure at `dest`, with no geometry: its fields set by hand.
    fn job(dest: u64) -> Job {
        let header = Header { top: false, flags: 0x21, count: 0, descs: 0 };
        let Some(mut job) = job_of(dest, Ok(header), |_, _| Err(Refusal::Unreadable)) else { panic!("nothing to refuse") };
        job.range = 4096;
        job.scratch = Some((0x9000, 256));
        job.info.UpdateScratchDataSizeInBytes = 200;
        job
    }

    fn geometry(index_buffer: u64, vertices: u32) -> D3D12_RAYTRACING_GEOMETRY_DESC {
        let raw = RawGeometry {
            kind: 0,
            flags: 1,
            transform: 0,
            index_format: 57,
            vertex_format: 6,
            indices: 6,
            vertices,
            ib: index_buffer,
            vb: 0x2000,
            stride_word: 12,
        };
        let mut d = describe_raw(raw, 1).unwrap_or_else(|_| panic!("taken")).desc;
        d.Anonymous.Triangles.IndexBuffer = index_buffer;
        d
    }

    #[test]
    fn the_word_of_the_check() {
        assert!(is_check(Some(" Check ")));
        assert!(!is_check(Some("1")) && !is_check(Some("")) && !is_check(None));
    }

    #[test]
    fn every_field_the_recording_reads_is_told_apart() {
        let made = || {
            let mut j = job(0x100);
            j.count = 1;
            j.geometries.push(geometry(0x1000, 4));
            j.decodes.push((0, (0x40, 4), 2, false, 512));
            j.positions.push((0, (0x80, 8), 4, 8));
            j.transforms.push((0, 0x3000, [7; 12]));
            j
        };
        assert_eq!(differs(&made(), &made()), None);
        let changed = |change: &dyn Fn(&mut Job)| {
            let mut j = made();
            change(&mut j);
            // Whichever of the two it is in.
            let (a, b) = (differs(&j, &made()), differs(&made(), &j));
            assert_eq!(a, b);
            a
        };
        assert_eq!(changed(&|j| j.dest += 256), Some("the structure, its flags or its count"));
        assert_eq!(changed(&|j| j.flags = 0x20), Some("the structure, its flags or its count"));
        assert_eq!(changed(&|j| j.count = 2), Some("the structure, its flags or its count"));
        assert_eq!(changed(&|j| j.geometries[0] = geometry(0x1002, 4)), Some("the geometries"));
        assert_eq!(changed(&|j| j.geometries[0] = geometry(0x1000, 5)), Some("the geometries"));
        assert_eq!(changed(&|j| j.geometries.push(geometry(0x1000, 4))), Some("the geometries"));
        assert_eq!(changed(&|j| j.decodes[0].4 = 516), Some("the packed indices"));
        assert_eq!(changed(&|j| j.positions[0].1.0 = 0x90), Some("the quantised positions"));
        assert_eq!(changed(&|j| j.transforms[0].2[11] = 8), Some("the transforms"));
        assert_eq!(changed(&|j| j.cleared = true), Some("a geometry built empty"));
        assert_eq!(changed(&|j| j.info.ResultDataMaxSizeInBytes = 1), Some("the sizes"));
        assert_eq!(changed(&|j| j.info.UpdateScratchDataSizeInBytes += 1), Some("the sizes"));
        assert_eq!(changed(&|j| j.scratch = Some((0x9100, 256))), Some("the scratch"));
        assert_eq!(changed(&|j| j.scratch = Some((0x9000, 512))), Some("the scratch"));
        assert_eq!(changed(&|j| j.posts.push(1)), Some("the sizes asked"));
    }

    #[test]
    fn the_range_of_a_thread_is_what_the_structure_stands_in() {
        let (mut a, b) = (job(0x100), job(0x100));
        a.range = 4000;
        assert_eq!(differs(&a, &b), None, "the title gave it more");
        assert_eq!(differs(&b, &a), Some("the title's range"), "and never less");
    }

    #[test]
    fn a_call_is_compared_structure_by_structure_and_in_its_order() {
        let of = |dests: &[u64]| Jobs { jobs: dests.iter().map(|&d| job(d)).collect(), copies: Vec::new() };
        let names = [0x100, 0x200, 0x300];
        assert!(differences(&names, &of(&names), &of(&names)).is_empty());
        // Refused by both, for the same reason.
        assert!(differences(&names, &of(&names[..2]), &of(&names[..2])).is_empty());
        assert_eq!(differences(&names, &of(&names[..2]), &of(&names)), [(0x300, "made at the call and refused on a thread")]);
        assert_eq!(differences(&names, &of(&names), &of(&names[1..])), [(0x100, "made by a thread and refused at the call")]);
        assert_eq!(differences(&names, &of(&[0x200, 0x100, 0x300]), &of(&names)), [(0, "the order of the structures")]);
        let mut other = of(&names);
        other.jobs[1].flags = 0x25;
        other.jobs[2].range = 8192;
        assert_eq!(
            differences(&names, &other, &of(&names)),
            [(0x200, "the structure, its flags or its count"), (0x300, "the title's range")]
        );
    }
}
