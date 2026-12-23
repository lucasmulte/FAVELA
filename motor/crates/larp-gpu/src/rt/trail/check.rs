// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente RT em trilho (22/12/2026). Desenho e codigo nossos.
//
//! `LARP_RT_TRAIL=check` (diagnostics, never for times): whether what a build description names
//! by a card address is, when the thread of ours reads it, what it was at the title's call.
//!
//! The thread's own reads of it are a packed index buffer's header and block records
//! (`crate::bvh::packed_indices`: they say how far the buffer reaches) and a quantised vertex
//! buffer's header; the rest goes up from title memory at the submission, as without the trail.
//! Looked at here ([`look`]) are those, and all the indices, and the vertices whose truth is
//! title memory (the skinned ones are the card's), and where the host copies of the two buffers
//! are. Three times: at the call; on the thread, behind its reads; and as the list is submitted
//! (which says of the title what the way without the trail takes for granted too).

use super::*;

/// `LARP_RT_TRAIL=check`.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| is_check(std::env::var("LARP_RT_TRAIL").ok().as_deref()))
}

pub(super) fn is_check(word: Option<&str>) -> bool {
    word.is_some_and(|w| w.trim().eq_ignore_ascii_case("check"))
}

/// The bytes of a range and their hash; the hash `None` where it could not be read whole.
type Bytes = (u64, Option<u64>);

/// What one geometry names, as it is now; each `None` where it names none such.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::rt) struct Look {
    /// The packed index buffer's header and block records.
    records: Option<Bytes>,
    /// All the indices.
    indices: Option<Bytes>,
    /// The quantised vertex buffer's header.
    header: Option<Bytes>,
    vertices: Option<Bytes>,
    /// The card addresses of the host copies of the index and of the vertex buffer.
    copies: [Option<u64>; 2],
}

/// A structure's geometries and their [`Look`]s of before.
pub(in crate::rt) struct Seen {
    pub(super) dest: u64,
    pub(super) geometries: Vec<Described>,
    pub(super) looks: Vec<Look>,
}

/// A hash of `bytes`: every step can be undone, so one word that differs always tells.
fn hash(bytes: &[u8]) -> u64 {
    let mut h = 0x9E37_79B9_7F4A_7C15 ^ bytes.len() as u64;
    let mut words = bytes.chunks_exact(8);
    let mut take = |w: u64| h = (h ^ w).wrapping_mul(0xD6E8_FEB8_6659_FD93).rotate_left(29);
    for w in &mut words {
        take(u64::from_le_bytes([w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]]));
    }
    take(words.remainder().iter().fold(1, |w, &b| w << 8 | u64::from(b)));
    h
}

/// The `len` bytes of title memory at `at` now.
fn bytes(at: u64, len: u64) -> Bytes {
    thread_local! {
        static ROOM: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    ROOM.with_borrow_mut(|room| {
        room.resize(len as usize, 0);
        let read = len == 0 || crate::host::read_build(at as *const u8, room);
        (len, read.then(|| hash(room)))
    })
}

/// What `g` names, now.
pub(super) fn look(g: &Described) -> Look {
    look_by(g, |at, len| crate::shadow::find(at, len).map(|c| (c.gpu(at), c.owned())))
}

/// [`look`], `copy` answering for the host copy of a range: its card address, and whether its
/// bytes are the card's alone.
fn look_by(g: &Described, copy: impl Fn(u64, u64) -> Option<(u64, bool)>) -> Look {
    use crate::pieces::{Reader, readable};
    let mut l = Look::default();
    match g.index_format {
        0 => {}
        53 => {
            let len = crate::bvh::packed_indices(g.ib);
            let at = readable(g.ib, 12, Reader::PackedIndices);
            let blocks = super::super::read::<u32>(at).map_or(0, |d| u64::from(d & 0x1FFFF));
            l.records = Some(bytes(at, 12 + 16 * blocks));
            l.indices = Some(bytes(at, len));
            l.copies[0] = copy(g.ib, len).map(|c| c.0);
        }
        f => {
            let len = u64::from(g.indices) * if f == 57 { 2 } else { 4 };
            l.indices = Some(bytes(g.ib, len));
            l.copies[0] = copy(g.ib, len).map(|c| c.0);
        }
    }
    if g.vertices > 0 {
        if g.vertex_format == 16 {
            l.header = Some(bytes(readable(g.vb.wrapping_sub(HEADER), HEADER, Reader::Header), HEADER));
        }
        let len = u64::from(g.vertices - 1) * g.stride + vertex_bytes(g.vertex_format);
        let there = copy(g.vb, len);
        l.copies[1] = there.map(|c| c.0);
        if !there.is_some_and(|c| c.1) {
            l.vertices = Some(bytes(g.vb, len));
        }
    }
    l
}

/// What of `now` is not as it was in `before`, with the bytes it is about (before, now).
fn changed(before: &Look, now: &Look) -> Option<(&'static str, u64, u64)> {
    let of = |what, a: &Option<Bytes>, b: &Option<Bytes>| {
        (a != b).then(|| (what, a.map_or(0, |a| a.0), b.map_or(0, |b| b.0)))
    };
    of("the packed indices' header and records", &before.records, &now.records)
        .or_else(|| of("the indices", &before.indices, &now.indices))
        .or_else(|| of("the vertices' header", &before.header, &now.header))
        .or_else(|| of("the vertices", &before.vertices, &now.vertices))
}

/// When a geometry is looked at again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum When {
    Thread,
    Submission,
}

const UPDATES: usize = 0;
const GEOMETRIES: usize = 1;
const PACKED: usize = 2;
const CHANGED: usize = 3;
const MOVED: usize = 4;
const FAILED: usize = 5;
const UNREAD: usize = 6;
const LATE_CHANGED: usize = 7;
const LATE_MOVED: usize = 8;

/// Since the start.
static N: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];
/// The first difference on the thread, and at a submission.
static FIRST: Mutex<[Option<String>; 2]> = Mutex::new([None, None]);

fn count(what: usize, n: u64) {
    N[what].fetch_add(n, Ordering::Relaxed);
}

/// An update that failed on the thread.
pub(super) fn failed() {
    count(FAILED, 1);
}

/// Looks at `seen`'s geometries again and counts what is not as it was; as they are now.
pub(super) fn again(seen: Seen, when: When) -> Seen {
    let Seen { dest, geometries, looks } = seen;
    let now: Vec<Look> = geometries.iter().map(look).collect();
    let (changes, moves) = match when {
        When::Thread => (CHANGED, MOVED),
        When::Submission => (LATE_CHANGED, LATE_MOVED),
    };
    if when == When::Thread {
        count(UPDATES, 1);
        count(GEOMETRIES, geometries.len() as u64);
        count(PACKED, geometries.iter().filter(|g| g.index_format == 53).count() as u64);
        let unread = |l: &Look| [l.records, l.indices, l.header, l.vertices].iter().flatten().any(|b| b.1.is_none());
        count(UNREAD, now.iter().filter(|l| unread(l)).count() as u64);
    }
    for (i, ((g, before), now)) in geometries.iter().zip(&looks).zip(&now).enumerate() {
        let change = changed(before, now);
        let moved = before.copies != now.copies;
        if change.is_none() && !moved {
            continue;
        }
        count(changes, u64::from(change.is_some()));
        count(moves, u64::from(moved));
        let mut first = FIRST.lock().unwrap_or_else(|e| e.into_inner());
        let first = &mut first[usize::from(when == When::Submission)];
        if first.is_none() {
            let (what, was, is) = change.unwrap_or(("a host copy's place", 0, 0));
            let said = format!(
                "frame {} structure {dest:#x} geometry {i}: {what}, {was} bytes at the call, {is} now (index format {}, {} indices at \
                 {:#x}, vertex format {}, {} vertices at {:#x})",
                crate::frame::current(),
                g.index_format,
                g.indices,
                g.ib,
                g.vertex_format,
                g.vertices,
                g.vb,
            );
            tracing::warn!(target: "larp_gpu::host", ?when, "trail check: the first difference: {said}");
            *first = Some(said);
        }
    }
    Seen { dest, geometries, looks: now }
}

/// The line of the totals, with the trail's.
pub(super) fn report(frame: u64) {
    if !on() {
        return;
    }
    static FROM: OnceLock<u64> = OnceLock::new();
    let frames = frame - *FROM.get_or_init(|| frame);
    let n: [u64; 9] = std::array::from_fn(|i| N[i].load(Ordering::Relaxed));
    let first = FIRST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let said = |f: &Option<String>| f.clone().unwrap_or_else(|| "none".to_owned());
    tracing::info!(
        target: "larp_gpu::host",
        "trail check: frames={frames} updates={} geometries={} packed={} changed_at_thread={} moved_at_thread={} failed={} unread={} \
         changed_at_submission={} moved_at_submission={}; per frame {:.4} on the thread; the first on the thread: {}; the first at a \
         submission: {}",
        n[UPDATES],
        n[GEOMETRIES],
        n[PACKED],
        n[CHANGED],
        n[MOVED],
        n[FAILED],
        n[UNREAD],
        n[LATE_CHANGED],
        n[LATE_MOVED],
        (n[CHANGED] + n[MOVED]) as f64 / frames.max(1) as f64,
        said(&first[0]),
        said(&first[1]),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(index_format: u32, indices: u32, ib: u64, vertex_format: u32, vb: u64) -> Described {
        let raw = RawGeometry {
            kind: 0,
            flags: 1,
            transform: 0,
            index_format,
            vertex_format,
            indices,
            vertices: 4,
            ib,
            vb,
            stride_word: if vertex_format == 16 { 8 } else { 12 },
        };
        describe_raw(raw, 1).unwrap_or_else(|_| panic!("taken"))
    }

    /// The bytes of title memory (a copy of the title's at the same place each time).
    fn now(g: &Described) -> Look {
        look_by(g, |at, _| Some((at + 0x1000, false)))
    }

    #[test]
    fn the_word_of_the_check() {
        assert!(is_check(Some(" Check ")));
        assert!(!is_check(Some("1")) && !is_check(Some("")) && !is_check(None));
    }

    #[test]
    fn a_hash_tells_one_byte_wherever_it_is() {
        let mut b: Vec<u8> = (0..61).collect();
        let h = hash(&b);
        assert_eq!(h, hash(&b.clone()));
        for i in 0..b.len() {
            b[i] ^= 1;
            assert_ne!(h, hash(&b), "byte {i}");
            b[i] ^= 1;
        }
        assert_ne!(hash(&[0; 8]), hash(&[0; 16]));
        assert_ne!(hash(&[]), hash(&[0]));
    }

    #[test]
    fn plain_indices_and_vertices_written_again_are_told() {
        let mut indices: Vec<u16> = vec![0, 1, 2, 2, 1, 3];
        let mut vertices = vec![1.0f32; 12];
        let g = geometry(57, 6, indices.as_ptr() as u64, 6, vertices.as_ptr() as u64);
        let before = now(&g);
        assert_eq!((before.indices.map(|b| b.0), before.vertices.map(|b| b.0)), (Some(12), Some(48)));
        assert!(before.records.is_none() && before.header.is_none());
        assert_eq!(changed(&before, &now(&g)), None);
        indices[5] = 0;
        assert_eq!(changed(&before, &now(&g)), Some(("the indices", 12, 12)));
        indices[5] = 3;
        assert_eq!(changed(&before, &now(&g)), None);
        vertices[11] = 2.0;
        assert_eq!(changed(&before, &now(&g)), Some(("the vertices", 48, 48)));
        // The card's own vertices are not title memory's to change.
        let of_card = |g: &Described| look_by(g, |at, _| Some((at, at == g.vb)));
        assert!(of_card(&g).vertices.is_none() && of_card(&g).indices.is_some());
    }

    #[test]
    fn packed_indices_that_reach_further_and_a_vertex_header_are_told() {
        // One block record, two triangles; its indices at 2 x 8 bytes behind the triangles.
        let mut buffer = vec![0u32; 2048];
        (buffer[0], buffer[1], buffer[4]) = (1, 2, 8);
        let mut positions = vec![7u32; 8 + 8];
        let vb = unsafe { positions.as_ptr().add(8) } as u64;
        let g = geometry(53, 6, buffer.as_ptr() as u64, 16, vb);
        let before = now(&g);
        assert_eq!(before.records.map(|b| b.0), Some(12 + 16));
        assert_eq!(before.indices.map(|b| b.0), Some(12 + 16 + 4 * 2 + 2 * 8 + 256 + 4));
        assert_eq!(before.header.map(|b| b.0), Some(HEADER));
        assert!(before.indices.is_some_and(|b| b.1.is_some()));
        assert_eq!(changed(&before, &now(&g)), None);
        // An index, behind the records: the thread does not read it, the card does.
        buffer[10] = 9;
        assert_eq!(changed(&before, &now(&g)).map(|c| c.0), Some("the indices"));
        buffer[10] = 0;
        // A record: the buffer reaches further than at the call.
        buffer[4] = 100;
        let further = now(&g);
        assert_eq!(changed(&before, &further), Some(("the packed indices' header and records", 28, 28)));
        assert!(further.indices.map(|b| b.0) > before.indices.map(|b| b.0));
        buffer[4] = 8;
        positions[0] = 8;
        assert_eq!(changed(&before, &now(&g)), Some(("the vertices' header", 32, 32)));
    }

    #[test]
    fn a_host_copy_made_again_elsewhere_is_no_change_of_bytes() {
        let indices: Vec<u16> = vec![0, 1, 2, 2, 1, 3];
        let vertices = vec![1.0f32; 12];
        let g = geometry(57, 6, indices.as_ptr() as u64, 6, vertices.as_ptr() as u64);
        let (a, b) = (now(&g), look_by(&g, |at, _| Some((at + 0x2000, false))));
        assert_eq!(changed(&a, &b), None);
        assert_ne!(a.copies, b.copies);
        assert_ne!(a.copies, look_by(&g, |_, _| None).copies);
    }
}
