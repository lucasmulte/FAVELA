// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente RT em trilho (22/12/2026). Desenho e codigo nossos.
//
//! `LARP_RT_BUILD_REPEATS=1` (off unless given), measuring only: how many of the title's
//! structure updates have the description of the update before, and where the time of a build
//! call goes on the title's thread ([`timed`]).
//!
//! A description here is what the title gives ([`Seen::title`]: the build flags, the count and
//! the geometry descriptions, not where they lie), and beside it what the layer made of it
//! ([`Seen::host`]: with the host's addresses). Whether the vertices behind an address moved is
//! not told here (`LARP_RT_BUILD_CENSUS`).
//!
//! The comparison is outside of the times; the clock's own cost is taken off them ([`cost`]).

use super::*;
use std::time::Instant;

/// `LARP_RT_BUILD_REPEATS=1`.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_RT_BUILD_REPEATS");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_RT_BUILD_REPEATS=1: the title's structure updates are compared with the ones before and a build call's parts timed \
                 (measurement only)"
            );
        }
        on
    })
}

/// The parts of a build call: the whole, of it the descriptions, the sizes, the place, the
/// holding of the call; the recording of the structures (held calls': outside of the call).
pub(super) const WHOLE: usize = 0;
pub(super) const JOB: usize = 1;
pub(super) const SIZE: usize = 2;
pub(super) const PLACE: usize = 3;
pub(super) const HOLD: usize = 4;
pub(super) const RECORD: usize = 5;
/// The comparisons, inside of the whole: taken off it.
const COMPARE: usize = 6;
const PARTS: usize = 7;

/// Nanoseconds and times of each part since the last [`report`].
static T: [[AtomicU64; 2]; PARTS] = [const { [const { AtomicU64::new(0) }; 2] }; PARTS];

/// `f`, its time counted as `part`'s with the switch on.
#[inline]
pub(super) fn timed<R>(part: usize, f: impl FnOnce() -> R) -> R {
    if !on() {
        return f();
    }
    let from = Instant::now();
    let r = f();
    let ns = from.elapsed().as_nanos() as u64;
    T[part][0].fetch_add(ns, Ordering::Relaxed);
    T[part][1].fetch_add(1, Ordering::Relaxed);
    r
}

/// The nanoseconds a timing itself adds to what it times and to what holds it.
fn cost() -> (f64, f64) {
    static COST: OnceLock<(f64, f64)> = OnceLock::new();
    *COST.get_or_init(|| {
        const TIMES: u32 = 4096;
        let whole = Instant::now();
        let mut inside = 0u128;
        for _ in 0..TIMES {
            let from = Instant::now();
            inside += std::hint::black_box(from.elapsed()).as_nanos();
        }
        (inside as f64 / f64::from(TIMES), whole.elapsed().as_nanos() as f64 / f64::from(TIMES))
    })
}

/// The last two descriptions of a structure.
struct Seen {
    title: [Vec<u8>; 2],
    host: Vec<[u64; 10]>,
    transforms: Vec<[u32; 12]>,
    sizes: [u64; 3],
    range: u64,
    frame: u64,
}

/// What an update has in common with the one before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Same {
    /// The title's description, byte by byte; that of the one before the last.
    title: bool,
    title_two_ago: bool,
    /// All of it but the buffers' addresses.
    but_addresses: bool,
    /// The vertex buffers, the index buffers, the transforms' addresses.
    vertices: bool,
    indices: bool,
    transforms: bool,
}

/// The bytes of a geometry description that are an address: the transform's, the index
/// buffer's, the vertex buffer's.
const ADDRESSES: [std::ops::Range<usize>; 3] = [8..16, 32..40, 40..48];

/// Compares the description `now` (flags and count, then 56 bytes a geometry) with the last two.
fn compare(now: &[u8], last: &[Vec<u8>; 2]) -> Same {
    let mut s = Same { title: *now == *last[0], title_two_ago: *now == *last[1], ..Same::default() };
    if now.len() != last[0].len() || now.len() < 8 || now[..8] != last[0][..8] {
        return s;
    }
    let mut kinds = [true; 3];
    s.but_addresses = true;
    for (a, b) in now[8..].chunks_exact(56).zip(last[0][8..].chunks_exact(56)) {
        for (same, at) in kinds.iter_mut().zip(ADDRESSES) {
            *same &= a[at.clone()] == b[at];
        }
        s.but_addresses &= a[..8] == b[..8] && a[16..32] == b[16..32] && a[48..] == b[48..];
    }
    [s.transforms, s.indices, s.vertices] = kinds;
    s
}

const UPDATES: usize = 0;
const FIRST: usize = 1;
const TITLE: usize = 2;
const TWO_AGO: usize = 3;
const BUT_ADDRESSES: usize = 4;
const SAME_VERTICES: usize = 5;
const SAME_INDICES: usize = 6;
const SAME_TRANSFORMS: usize = 7;
const HOST: usize = 8;
const PLACED_WORDS: usize = 9;
const SIZES: usize = 10;
const RANGE: usize = 11;
const FRAME_BEFORE: usize = 12;
const GEOMETRIES: usize = 13;
const PACKED: usize = 14;
const OTHERS: usize = 15;

static N: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];

fn count(what: usize, n: u64) {
    N[what].fetch_add(n, Ordering::Relaxed);
}

static SEEN: Mutex<Option<HashMap<u64, Seen>>> = Mutex::new(None);

/// Every field of a triangle geometry description as the host builds it.
pub(super) fn words(g: &D3D12_RAYTRACING_GEOMETRY_DESC) -> [u64; 10] {
    // SAFETY: triangle descriptions (`geometry` makes only those).
    let t = unsafe { g.Anonymous.Triangles };
    [
        g.Type.0 as u64,
        g.Flags.0 as u64,
        t.Transform3x4,
        t.IndexFormat.0 as u64,
        t.VertexFormat.0 as u64,
        u64::from(t.IndexCount),
        u64::from(t.VertexCount),
        t.IndexBuffer,
        t.VertexBuffer.StartAddress,
        t.VertexBuffer.StrideInBytes,
    ]
}

/// The structure `job` of the title's build description at `d`, as it is about to be held or
/// recorded.
pub(super) fn note(d: u64, job: &Job) {
    if !on() {
        return;
    }
    timed(COMPARE, || {
        if job.top || job.flags & 0x20 == 0 {
            count(OTHERS, 1);
            return;
        }
        let mut now = Vec::new();
        let Some(at) = read::<u64>(d + 24) else { return };
        now.resize(job.geometries.len() * 56, 0);
        if !now.is_empty() && !crate::host::read_build(at as *const u8, &mut now) {
            return;
        }
        let mut title = Vec::with_capacity(8 + now.len());
        title.extend(job.flags.to_le_bytes());
        title.extend(job.count.to_le_bytes());
        title.extend(&now);
        let host: Vec<[u64; 10]> = job.geometries.iter().map(words).collect();
        let transforms: Vec<[u32; 12]> = job.transforms.iter().map(|t| t.2).collect();
        let sizes = [job.info.ResultDataMaxSizeInBytes, job.info.ScratchDataSizeInBytes, job.info.UpdateScratchDataSizeInBytes];
        let frame = crate::frame::current();
        count(UPDATES, 1);
        count(GEOMETRIES, job.geometries.len() as u64);
        count(PACKED, job.decodes.len() as u64);
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        let seen = seen.get_or_insert_with(HashMap::new);
        match seen.get_mut(&job.dest) {
            None => {
                count(FIRST, 1);
                seen.insert(job.dest, Seen { title: [title, Vec::new()], host, transforms, sizes, range: job.range, frame });
            }
            Some(s) => {
                let same = compare(&title, &s.title);
                for (what, yes) in [
                    (TITLE, same.title),
                    (TWO_AGO, same.title_two_ago && !same.title),
                    (BUT_ADDRESSES, same.but_addresses),
                    (SAME_VERTICES, same.vertices),
                    (SAME_INDICES, same.indices),
                    (SAME_TRANSFORMS, same.transforms),
                    (HOST, same.title && s.host == host),
                    (PLACED_WORDS, same.title && s.transforms == transforms),
                    (SIZES, s.sizes == sizes),
                    (RANGE, s.range == job.range),
                    (FRAME_BEFORE, s.frame + 1 >= frame),
                ] {
                    count(what, u64::from(yes));
                }
                s.title.swap(0, 1);
                s.title[0] = title;
                (s.host, s.transforms, s.sizes, s.range, s.frame) = (host, transforms, sizes, job.range, frame);
            }
        }
    });
}

/// How long between two reports.
const EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// After a build call of the title's: the report, every [`EVERY`].
pub(super) fn due() {
    if !on() {
        return;
    }
    static LAST: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
    let frame = crate::frame::current();
    let frames = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let Some((at, from)) = *last else {
            *last = Some((Instant::now(), frame));
            return;
        };
        // (The clock is asked once a frame.)
        if frame == from || at.elapsed() < EVERY {
            return;
        }
        *last = Some((Instant::now(), frame));
        (frame - from) as f64
    };
    report(frames, frame);
}

fn report(frames: f64, frame: u64) {
    let n: [u64; 16] = std::array::from_fn(|i| N[i].swap(0, Ordering::Relaxed));
    let alive = {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        seen.as_mut().map_or(0, |s| {
            s.retain(|_, v| v.frame + 600 > frame);
            s.len()
        })
    };
    let of = (n[UPDATES] - n[FIRST]).max(1) as f64;
    let part = |i: usize| 100.0 * n[i] as f64 / of;
    tracing::info!(
        target: "larp_gpu::host",
        "the title's structure updates against the ones before (LARP_RT_BUILD_REPEATS), per frame over {frames:.0} frames: {:.1} \
         updates ({:.2} first ones) of {alive} structures with {:.1} geometries ({:.1} of packed indices), {:.1} structures not \
         updated; of the updates with one before, in %: the title's description the same {:.1}, the same as two before and not the \
         last {:.1}, the same but for addresses {:.1}; vertex buffers the same {:.1}, index buffers {:.1}, transforms' addresses {:.1}; \
         the host's description the same {:.1}, the transforms' bytes {:.1}; the sizes the same {:.1}, the range {:.1}; updated the \
         frame before {:.1}",
        n[UPDATES] as f64 / frames,
        n[FIRST] as f64 / frames,
        n[GEOMETRIES] as f64 / frames,
        n[PACKED] as f64 / frames,
        n[OTHERS] as f64 / frames,
        part(TITLE),
        part(TWO_AGO),
        part(BUT_ADDRESSES),
        part(SAME_VERTICES),
        part(SAME_INDICES),
        part(SAME_TRANSFORMS),
        part(HOST),
        part(PLACED_WORDS),
        part(SIZES),
        part(RANGE),
        part(FRAME_BEFORE),
    );
    let t: [[u64; 2]; PARTS] = std::array::from_fn(|i| [T[i][0].swap(0, Ordering::Relaxed), T[i][1].swap(0, Ordering::Relaxed)]);
    let (inside, around) = cost();
    let ms = |i: usize| (t[i][0] as f64 - inside * t[i][1] as f64).max(0.0) / 1e6 / frames;
    // What the timings inside of the whole added to it.
    let added: u64 = [JOB, SIZE, PLACE, HOLD, COMPARE].iter().map(|&i| t[i][1]).sum();
    let whole = (ms(WHOLE) - ms(COMPARE) - (around - inside).max(0.0) * added as f64 / 1e6 / frames).max(0.0);
    tracing::info!(
        target: "larp_gpu::host",
        "the title's structure build calls on its threads (LARP_RT_BUILD_REPEATS), ms a frame over {frames:.0} frames: the calls \
         {whole:.3} in {:.1}, of them the descriptions {:.3}, the sizes {:.3}, the place {:.3} (the three {:.3}), the holding or \
         recording {:.3}; the recording of the structures {:.3} in {:.1}; the comparisons {:.3}, not in the calls; the clock's cost \
         taken off, {inside:.0} ns a time",
        t[WHOLE][1] as f64 / frames,
        ms(JOB),
        ms(SIZE),
        ms(PLACE),
        ms(JOB) + ms(SIZE) + ms(PLACE),
        ms(HOLD),
        ms(RECORD),
        t[RECORD][1] as f64 / frames,
        ms(COMPARE),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flags and count, then geometries of the given (transform, index buffer, vertex buffer,
    /// index count).
    fn description(geometries: &[(u64, u64, u64, u32)]) -> Vec<u8> {
        let mut b = vec![0x21, 0, 0, 0, geometries.len() as u8, 0, 0, 0];
        for &(transform, ib, vb, indices) in geometries {
            let at = b.len();
            b.resize(at + 56, 0);
            b[at + 8..at + 16].copy_from_slice(&transform.to_le_bytes());
            b[at + 24..at + 28].copy_from_slice(&indices.to_le_bytes());
            b[at + 32..at + 40].copy_from_slice(&ib.to_le_bytes());
            b[at + 40..at + 48].copy_from_slice(&vb.to_le_bytes());
        }
        b
    }

    #[test]
    fn an_update_is_compared_with_the_two_before() {
        let a = description(&[(0, 1, 2, 300), (0, 3, 4, 6)]);
        let b = description(&[(0, 1, 9, 300), (0, 3, 4, 6)]);
        // The same.
        let s = compare(&a, &[a.clone(), b.clone()]);
        assert_eq!(s, Same { title: true, title_two_ago: false, but_addresses: true, vertices: true, indices: true, transforms: true });
        // Two vertex buffers in turn.
        let s = compare(&a, &[b.clone(), a.clone()]);
        assert_eq!(s, Same { title: false, title_two_ago: true, but_addresses: true, vertices: false, indices: true, transforms: true });
        // A count that changed.
        let c = description(&[(0, 1, 2, 303), (0, 3, 4, 6)]);
        let s = compare(&c, &[a.clone(), Vec::new()]);
        assert!(!s.title && !s.but_addresses && s.vertices && s.indices && s.transforms);
        // A geometry less: nothing in common.
        assert_eq!(compare(&description(&[(0, 1, 2, 300)]), &[a, b]), Same::default());
    }

    #[test]
    fn the_clocks_cost_is_known() {
        let (inside, around) = cost();
        assert!(inside >= 0.0 && around >= inside, "{inside} {around}");
    }
}
