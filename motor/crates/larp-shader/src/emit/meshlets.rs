//! The title's meshlet buffers cut into pieces, for the translations of
//! [`super::translate_meshlet_cut`] (`LARP_MESHLET_CUT`): each meshlet of up to 128 vertices and
//! 128 triangles as pieces of at most [`PIECE`] of each, which a mesh group of one host wave
//! draws at once, where a group of 128 lanes folds into four serial rounds.
//!
//! A buffer as every program of `super::meshcut` reads it (from the address arithmetic of the
//! programs themselves), in bytes:
//!
//! - 0: `n`, the meshlets; 4: `h`, the dwords of triangles; 8: a dword of the title's;
//! - `12 + 16 m`: meshlet `m`'s record: a dword with its vertices less one (bits 0 to 6), its
//!   triangles less one (7 to 13), bit 16 of its first vertex (14) and of its first triangle (15)
//!   and 16 bits of the title's; a dword with the low halves of its first vertex (low) and of its
//!   first triangle (high); two dwords of the title's;
//! - `12 + 16 n`: the triangles, a dword each: three vertices of the meshlet, 7 bits each, and 11
//!   bits of the title's;
//! - `12 + 16 n + 4 h`: the meshlets' vertices, 16 bits each.
//!
//! The pieces go out in the same form, in buffers of their own: buffer `k` has a record for each
//! meshlet of the title's, and the record of meshlet `m` is piece `k` of it. A draw is then its
//! own command once per buffer, whatever meshlets its groups pick (from a list the card made, or
//! by a group number the program takes modulo `n`): no number of the program's changes meaning,
//! and a command whose record the card wrote needs no other. Where a meshlet has no piece `k` its
//! record is one triangle whose corners are one vertex: nothing is drawn.
//!
//! The pieces of a meshlet, one after another, have its triangles in its own order, with their
//! corners in their own order (the first is the one flat attributes come from) and the title's
//! bits as they were. A draw of one group is so drawn triangle by triangle as before; one of more
//! has every group's first piece before any group's second, which only shows where the order of
//! two triangles does (blending, or two of the very same depth).
//!
//! No translation runs this file (`crate::aux_sources`).

/// The vertices and the triangles a piece has at most: what the translation for pieces declares.
pub const PIECE: usize = super::meshcut::PIECE as usize;

/// The most pieces of a meshlet [`cut`] can be asked for, and so the most buffers of a [`Cut`].
pub const MOST_PIECES: usize = 8;

const HEADER: usize = 12;
const RECORD: usize = 16;
/// The vertices a triangle's 7 bits name.
const CORNERS: usize = 128;
/// Where a triangle's dword holds its three corners, and what holds the title's bits.
const CORNER_BITS: [u32; 3] = [0, 7, 14];
const TITLE_BITS: u32 = !0x1f_ffff;
/// First vertices and first triangles have 17 bits.
const FAR: usize = 1 << 17;
/// A list of meshlets names 65,536 of them.
const MOST_MESHLETS: usize = 1 << 16;

/// Why a buffer is not cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Refusal {
    /// No meshlet in it, or more than a list can name: not a meshlet buffer.
    Meshlets,
    /// It ends before what its header and records say it holds.
    Short,
    /// A triangle names a vertex its meshlet does not have.
    Vertex,
    /// A meshlet makes more pieces than asked for.
    Pieces,
    /// A piece would begin past the 17 bits of the form.
    Far,
}

/// How many kinds of [`Refusal`] there are.
pub const REFUSALS: usize = 5;

/// A buffer cut into pieces ([`cut`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    /// The pieces' buffers one after another, each on 16 bytes.
    pub bytes: Vec<u8>,
    /// The byte each begins at: buffer `k` holds piece `k` of every meshlet.
    pub at: Vec<u32>,
    /// The title's meshlets, and the pieces they made.
    pub meshlets: u32,
    pub pieces: u32,
}

/// One piece: its first vertex and first triangle in [`Cutting`]'s, and how many.
#[derive(Clone, Copy)]
struct Piece {
    vertex: usize,
    vertices: usize,
    triangle: usize,
    triangles: usize,
}

/// The pieces of a buffer's meshlets as they are made.
#[derive(Default)]
struct Cutting {
    pieces: Vec<Piece>,
    /// Their triangles, with the piece's own vertices, and their vertices.
    triangles: Vec<u32>,
    vertices: Vec<u16>,
}

impl Cutting {
    /// The piece of what was added since vertex `vertex` and triangle `triangle`.
    fn close(&mut self, vertex: usize, triangle: usize) {
        self.pieces.push(Piece {
            vertex,
            vertices: self.vertices.len() - vertex,
            triangle,
            triangles: self.triangles.len() - triangle,
        });
    }

    /// The pieces of a meshlet with the triangles `triangles` over the vertices `vertices`: in
    /// their order, a new piece begun where the next triangle has no room in the last.
    fn meshlet(&mut self, triangles: impl Iterator<Item = u32>, vertices: &[u16]) -> Result<(), Refusal> {
        const NONE: u8 = u8::MAX;
        let mut own = [NONE; CORNERS];
        let (mut vertex, mut triangle) = (self.vertices.len(), self.triangles.len());
        for word in triangles {
            let corners = CORNER_BITS.map(|shift| (word >> shift) as usize % CORNERS);
            if corners.iter().any(|&c| c >= vertices.len()) {
                return Err(Refusal::Vertex);
            }
            // (a corner named twice is one vertex)
            let fresh = (0..3).filter(|&i| own[corners[i]] == NONE && !corners[..i].contains(&corners[i])).count();
            if self.triangles.len() - triangle == PIECE || self.vertices.len() - vertex + fresh > PIECE {
                self.close(vertex, triangle);
                (vertex, triangle) = (self.vertices.len(), self.triangles.len());
                own = [NONE; CORNERS];
            }
            let mut named = word & TITLE_BITS;
            for (c, shift) in corners.into_iter().zip(CORNER_BITS) {
                if own[c] == NONE {
                    own[c] = (self.vertices.len() - vertex) as u8;
                    self.vertices.push(vertices[c]);
                }
                named |= u32::from(own[c]) << shift;
            }
            self.triangles.push(named);
        }
        self.close(vertex, triangle);
        Ok(())
    }
}

/// The dword at byte `at` of `view`.
fn dword(view: &[u8], at: usize) -> Result<u32, Refusal> {
    let bytes = view.get(at..).and_then(|v| v.first_chunk::<4>()).ok_or(Refusal::Short)?;
    Ok(u32::from_le_bytes(*bytes))
}

/// The meshlet buffer `view`, the bytes a program's view of it shows, cut into as many buffers
/// as its most cut meshlet has pieces, at most `most` ([`MOST_PIECES`]).
pub fn cut(view: &[u8], most: usize) -> Result<Cut, Refusal> {
    let most = most.min(MOST_PIECES);
    let (n, h) = (dword(view, 0)? as usize, dword(view, 4)? as usize);
    let title = dword(view, 8)?;
    if n == 0 || n > MOST_MESHLETS {
        return Err(Refusal::Meshlets);
    }
    let first_triangle = HEADER + RECORD * n;
    let first_vertex = first_triangle + 4 * h;
    if first_vertex > view.len() {
        return Err(Refusal::Short);
    }
    let mut c = Cutting::default();
    // Each meshlet's first piece and its two record dwords, and its first vertex.
    let mut meshlets = Vec::with_capacity(n);
    for m in 0..n {
        let at = HEADER + RECORD * m;
        let (counts, firsts) = (dword(view, at)?, dword(view, at + 4)?);
        let vertices = (counts & 0x7f) as usize + 1;
        let triangles = (counts >> 7 & 0x7f) as usize + 1;
        let vertex = (firsts & 0xffff | (counts >> 14 & 1) << 16) as usize;
        let triangle = (firsts >> 16 | (counts >> 15 & 1) << 16) as usize;
        if triangle + triangles > h {
            return Err(Refusal::Short);
        }
        let from = first_vertex + 2 * vertex;
        let list: Vec<u16> = view
            .get(from..from + 2 * vertices)
            .ok_or(Refusal::Short)?
            .chunks_exact(2)
            .map(|v| u16::from_le_bytes([v[0], v[1]]))
            .collect();
        let words = view[first_triangle + 4 * triangle..first_triangle + 4 * (triangle + triangles)]
            .chunks_exact(4)
            .map(|t| u32::from_le_bytes([t[0], t[1], t[2], t[3]]));
        let first = c.pieces.len();
        c.meshlet(words, &list)?;
        if c.pieces.len() - first > most {
            return Err(Refusal::Pieces);
        }
        meshlets.push((first, list[0], [counts & 0xffff_0000, dword(view, at + 8)?, dword(view, at + 12)?]));
    }
    let of = |m: usize| meshlets[m].0..meshlets.get(m + 1).map_or(c.pieces.len(), |next| next.0);
    let buffers = (0..n).map(|m| of(m).len()).max().unwrap_or(0);
    let mut out = Cut {
        bytes: Vec::new(),
        at: Vec::with_capacity(buffers),
        meshlets: n as u32,
        pieces: c.pieces.len() as u32,
    };
    for k in 0..buffers {
        let mut records: Vec<u8> = Vec::with_capacity(RECORD * n);
        let (mut triangles, mut vertices): (Vec<u32>, Vec<u16>) = Default::default();
        // The triangle of the meshlets with no piece here, three times their one vertex.
        let mut nothing = None;
        for (m, &(first, any, [counts, r2, r3])) in meshlets.iter().enumerate() {
            let vertex = vertices.len();
            let (triangle, piece) = match c.pieces.get(first + k).filter(|_| k < of(m).len()) {
                Some(p) => {
                    let triangle = triangles.len();
                    triangles.extend_from_slice(&c.triangles[p.triangle..p.triangle + p.triangles]);
                    vertices.extend_from_slice(&c.vertices[p.vertex..p.vertex + p.vertices]);
                    (triangle, (p.vertices, p.triangles))
                }
                None => {
                    let triangle = *nothing.get_or_insert_with(|| {
                        triangles.push(0);
                        triangles.len() - 1
                    });
                    vertices.push(any);
                    (triangle, (1, 1))
                }
            };
            if vertex >= FAR || triangle >= FAR {
                return Err(Refusal::Far);
            }
            let counts = counts
                | (piece.0 as u32 - 1)
                | (piece.1 as u32 - 1) << 7
                | (vertex as u32 >> 16) << 14
                | (triangle as u32 >> 16) << 15;
            let firsts = vertex as u32 & 0xffff | (triangle as u32 & 0xffff) << 16;
            for word in [counts, firsts, r2, r3] {
                records.extend_from_slice(&word.to_le_bytes());
            }
        }
        out.at.push(u32::try_from(out.bytes.len()).map_err(|_| Refusal::Far)?);
        for word in [n as u32, triangles.len() as u32, title] {
            out.bytes.extend_from_slice(&word.to_le_bytes());
        }
        out.bytes.extend_from_slice(&records);
        out.bytes.extend(triangles.iter().flat_map(|t| t.to_le_bytes()));
        out.bytes.extend(vertices.iter().flat_map(|v| v.to_le_bytes()));
        out.bytes.resize(out.bytes.len().next_multiple_of(16), 0);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A triangle as a program of the title's sees it: the vertices its corners name in the
    /// meshlet's list, and the dword's own bits.
    type Seen = ([u16; 3], u32);

    struct Numbers(u64);

    impl Numbers {
        fn below(&mut self, most: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % most
        }
    }

    /// A meshlet of the title's: its vertices, its triangles, and its record's own bits.
    #[derive(Clone)]
    struct Meshlet {
        vertices: Vec<u16>,
        triangles: Vec<[u8; 3]>,
        own: [u32; 3],
    }

    /// A buffer of the title's with `meshlets`, `room` bytes past them (of a view longer than it).
    fn buffer(meshlets: &[Meshlet], room: usize) -> Vec<u8> {
        let (mut records, mut triangles, mut vertices) = (Vec::<u32>::new(), Vec::<u32>::new(), Vec::<u16>::new());
        for (m, one) in meshlets.iter().enumerate() {
            let (v, t) = (vertices.len() as u32, triangles.len() as u32);
            records.push(
                (one.own[0] & 0xffff_0000)
                    | (one.vertices.len() as u32 - 1)
                    | (one.triangles.len() as u32 - 1) << 7
                    | (v >> 16) << 14
                    | (t >> 16) << 15,
            );
            records.push(v & 0xffff | (t & 0xffff) << 16);
            records.extend([one.own[1], one.own[2]]);
            vertices.extend(&one.vertices);
            triangles.extend(one.triangles.iter().enumerate().map(|(i, c)| {
                u32::from(c[0]) | u32::from(c[1]) << 7 | u32::from(c[2]) << 14 | ((m * 131 + i) as u32) << 21
            }));
        }
        let head = [meshlets.len() as u32, triangles.len() as u32, 0x1234_5678];
        let mut out: Vec<u8> = head.iter().chain(&records).chain(&triangles).flat_map(|w| w.to_le_bytes()).collect();
        out.extend(vertices.iter().flat_map(|v| v.to_le_bytes()));
        out.resize(out.len().next_multiple_of(4) + room, 0);
        out
    }

    /// What a program reads of meshlet `m` of `view`: its counts, its record's own bits, and its
    /// triangles. The addresses are those of the title's programs, not [`cut`]'s.
    fn read(view: &[u8], m: u32) -> ((u32, u32), [u32; 3], Vec<Seen>) {
        let at = |byte: u32| u32::from_le_bytes(view[byte as usize..byte as usize + 4].try_into().unwrap());
        let (n, h) = (at(0), at(4));
        assert!(m < n);
        let record = 12 + 16 * m;
        let (a, b) = (at(record), at(record + 4));
        let (verts, tris) = ((a & 0x7f) + 1, (a >> 7 & 0x7f) + 1);
        let (voff, poff) = (b & 0xffff | (a & 0x4000) << 2, b >> 16 | (a & 0x8000) << 1);
        let base = ((n << 4) & 0x1f_fff0) + 12;
        let vertex = |v: u32| {
            assert!(v < verts, "a corner past the meshlet's vertices");
            let byte = 2 * v + 2 * voff + base + 4 * h;
            (at(byte & 0x7fff_fffc) >> (8 * (byte & 2))) as u16
        };
        let triangles = (0..tris)
            .map(|t| {
                let word = at(4 * (poff + t) + base);
                ([0, 7, 14].map(|s| vertex(word >> s & 0x7f)), word >> 21)
            })
            .collect();
        ((verts, tris), [a & 0xffff_0000, at(record + 8), at(record + 12)], triangles)
    }

    /// A meshlet of `triangles` triangles whose corners lie within `reach` of where a walk over
    /// the `vertices` is (a strip, near enough), or anywhere (`reach` 0).
    fn meshlet(r: &mut Numbers, vertices: usize, triangles: usize, reach: usize) -> Meshlet {
        let corner = |r: &mut Numbers, t: usize| {
            let near = t * vertices / triangles;
            let c = if reach == 0 { r.below(vertices) } else { near + r.below(reach) };
            c.min(vertices - 1) as u8
        };
        Meshlet {
            vertices: (0..vertices).map(|_| r.below(1 << 16) as u16).collect(),
            triangles: (0..triangles).map(|t| [corner(r, t), corner(r, t), corner(r, t)]).collect(),
            own: std::array::from_fn(|_| r.below(1 << 31) as u32 * 2 + 1),
        }
    }

    /// The pieces of each meshlet, one after another, are its triangles in their order, corner by
    /// corner; none is past what a piece holds; the buffers hold nothing else.
    fn check(title: &[u8], done: &Cut) {
        let n = u32::from_le_bytes(title[..4].try_into().unwrap());
        assert_eq!(done.meshlets, n);
        assert!(done.at.iter().all(|at| at % 16 == 0));
        let of = |k: usize| {
            let end = done.at.get(k + 1).map_or(done.bytes.len(), |&at| at as usize);
            &done.bytes[done.at[k] as usize..end]
        };
        let mut pieces = 0;
        for m in 0..n {
            let (_, own, want) = read(title, m);
            let mut got: Vec<Seen> = Vec::new();
            for k in 0..done.at.len() {
                let ((verts, tris), own_here, mut here) = read(of(k), m);
                assert!(verts as usize <= PIECE && tris as usize <= PIECE, "meshlet {m}, piece {k}: {verts} {tris}");
                assert_eq!(own, own_here, "meshlet {m}, piece {k}: the title's bits");
                assert_eq!(&of(k)[8..12], &title[8..12]);
                if got.len() == want.len() {
                    // (no piece `k` of it: one vertex, of the meshlet's own)
                    assert_eq!((verts, tris), (1, 1), "meshlet {m}, piece {k}");
                    let (corners, bits) = here.remove(0);
                    assert_eq!((corners, bits), ([corners[0]; 3], 0));
                    continue;
                }
                pieces += 1;
                got.extend(here);
            }
            assert_eq!(got, want, "meshlet {m}");
        }
        assert_eq!(done.pieces, pieces);
    }

    #[test]
    fn the_pieces_have_the_triangles_in_their_order() {
        let mut r = Numbers(0x1234_5678_9abc_def1);
        let (mut cut_ones, mut refused, mut whole) = (0, 0, 0);
        for round in 0..400 {
            let n = 1 + r.below(30);
            // (now and then none is past a piece)
            let most = if round % 10 == 3 { PIECE } else { CORNERS };
            let meshlets: Vec<Meshlet> = (0..n)
                .map(|_| {
                    let (vertices, triangles) = (1 + r.below(most), 1 + r.below(most));
                    // (corners from anywhere make a piece of every tenth triangle)
                    let reach = if round % 8 == 0 { 0 } else { 3 + r.below(12) };
                    meshlet(&mut r, vertices, triangles, reach)
                })
                .collect();
            let title = buffer(&meshlets, 4 * r.below(5));
            match cut(&title, MOST_PIECES) {
                Ok(done) => {
                    cut_ones += 1;
                    whole += usize::from(done.at.len() == 1);
                    check(&title, &done);
                    // (fewer are refused, as many are not)
                    let k = done.at.len();
                    assert_eq!(cut(&title, k).as_ref(), Ok(&done));
                    if k > 1 {
                        assert_eq!(cut(&title, k - 1), Err(Refusal::Pieces));
                    }
                }
                Err(Refusal::Pieces) => refused += 1,
                Err(why) => panic!("round {round}: {why:?}"),
            }
        }
        assert!(cut_ones > 250 && refused > 20 && whole >= 40, "{cut_ones} cut, {refused} refused, {whole} whole");
    }

    /// A full strip is cut where a piece's vertices end, a grid where its triangles do.
    #[test]
    fn strips_end_by_vertices_and_grids_by_triangles() {
        let strip = Meshlet {
            vertices: (0..128u16).map(|v| v * 3).collect(),
            triangles: (0..126u8).map(|t| [t, t + 1, t + 2]).collect(),
            own: [0; 3],
        };
        let title = buffer(&[strip], 0);
        let done = cut(&title, MOST_PIECES).unwrap();
        check(&title, &done);
        // (30 triangles to 32 vertices)
        assert_eq!((done.at.len(), done.pieces), (5, 5));
        // (two rows of quads: 32 triangles to 27 vertices)
        let grid = Meshlet {
            vertices: (0..81u16).collect(),
            triangles: (0..64u8)
                .flat_map(|q| {
                    let v = q / 8 * 9 + q % 8;
                    [[v, v + 1, v + 9], [v + 1, v + 10, v + 9]]
                })
                .collect(),
            own: [0; 3],
        };
        let title = buffer(&[grid], 0);
        let done = cut(&title, MOST_PIECES).unwrap();
        check(&title, &done);
        assert_eq!((done.at.len(), done.pieces), (4, 4));
    }

    /// Small meshlets stay whole, one buffer with room for a piece each: the form that only
    /// declares fewer vertices.
    #[test]
    fn a_small_meshlet_is_one_piece() {
        let mut r = Numbers(77);
        let meshlets: Vec<Meshlet> = (0..9).map(|_| meshlet(&mut r, 32, 32, 6)).collect();
        let title = buffer(&meshlets, 0);
        let done = cut(&title, 1).unwrap();
        assert_eq!((done.at.len(), done.pieces), (1, 9));
        check(&title, &done);
    }

    /// Vertices and triangles past the low 16 bits of their first ones.
    #[test]
    fn far_ones_keep_their_seventeenth_bit() {
        let mut r = Numbers(5);
        let meshlets: Vec<Meshlet> = (0..700).map(|_| meshlet(&mut r, 100, 128, 5)).collect();
        let title = buffer(&meshlets, 0);
        assert!(700 * 100 > 1 << 16);
        let done = cut(&title, MOST_PIECES).unwrap();
        check(&title, &done);
    }

    /// Whatever does not hold together is refused, and never read past.
    #[test]
    fn what_is_no_meshlet_buffer_is_refused() {
        let mut r = Numbers(9);
        let meshlets: Vec<Meshlet> = (0..6).map(|_| meshlet(&mut r, 50, 60, 6)).collect();
        let title = buffer(&meshlets, 0);
        for len in 0..title.len() {
            assert_eq!(cut(&title[..len], 8), Err(Refusal::Short), "{len} of {} bytes", title.len());
        }
        let with = |at: usize, word: u32| {
            let mut other = title.clone();
            other[at..at + 4].copy_from_slice(&word.to_le_bytes());
            cut(&other, 8)
        };
        assert_eq!(with(0, 0), Err(Refusal::Meshlets));
        assert_eq!(with(0, 0x1_0001), Err(Refusal::Meshlets));
        assert_eq!(with(0, u32::MAX), Err(Refusal::Meshlets));
        assert_eq!(with(4, u32::MAX), Err(Refusal::Short));
        // (corner 50 of a meshlet of 50)
        assert_eq!(with(12 + 16 * 6, 50 << 7), Err(Refusal::Vertex));
        // (a first triangle past them all)
        assert_eq!(with(12 + 4, 0xffff_0000), Err(Refusal::Short));
        assert!(with(8, 7).is_ok());
    }

    /// The programs of `super::super::meshcut` whose containers are in the folder
    /// `LARP_TEST_MESH` (`<hash>.mesh.cdxil`), translated for pieces and validated, their
    /// containers and bindings written to `LARP_TEST_OUT`, with title buffers of made-up meshlets
    /// (`buffer-<n>.bin`) and their pieces as [`cut`] makes them (`buffer-<n>-<k>.bin`): for a
    /// comparison outside of both translations' triangles. `LARP_TEST_ONLY=<text>`: the programs
    /// whose hash holds it.
    #[test]
    #[ignore = "reads the title's mesh shaders from LARP_TEST_MESH"]
    fn the_pieces_of_a_folder() {
        use crate::emit::{meshcut, validator::Validator};
        let dir = std::env::var("LARP_TEST_MESH").expect("LARP_TEST_MESH: a folder of mesh containers");
        let out = std::env::var("LARP_TEST_OUT").expect("LARP_TEST_OUT: a folder for what is made");
        let only = std::env::var("LARP_TEST_ONLY").unwrap_or_default();
        crate::emit::set_host_max_wave(32);
        crate::emit::set_host_amd(false);
        // (the limits a run of the title had, so that a translation is a kept one's bytes)
        crate::emit::set_view_heap_limit(0xf_423f);
        crate::emit::set_view_title_limit(0x9_423e);
        std::fs::create_dir_all(&out).expect("the folder for what is made");
        let mut validator = Validator::load(Validator::default_path().as_deref()).expect("dxil.dll");
        let (mut made, mut wrong) = (0, Vec::new());
        for hash in meshcut::programs() {
            let name = format!("{hash:016x}");
            let Ok(bytes) = std::fs::read(format!("{dir}/{name}.mesh.cdxil")) else { continue };
            if !name.contains(&only) {
                continue;
            }
            let shader = match crate::emit::translate_meshlet_cut(&bytes) {
                Ok(shader) => shader,
                Err(e) => {
                    wrong.push(format!("{name}: {e}"));
                    continue;
                }
            };
            made += 1;
            if let Err(e) = validator.validate(&mut shader.dxil.clone()) {
                wrong.push(format!("{name}: not valid: {e}"));
            }
            std::fs::write(format!("{out}/{name}.cut.dxil"), &shader.dxil).unwrap();
            let mut said = format!("root_srvs {:?}\nroot_cbvs {:?}\nroot_uavs {:?}\n", shader.root_srvs, shader.root_cbvs, shader.root_uavs);
            said.push_str(&format!("promoted {:?}\nlist_block {:?}\n", shader.promoted_cbvs, shader.list_block));
            for u in &shader.user_data {
                said.push_str(&format!("user {} slot {} root {:?} dword {}\n", u.index, u.slot, u.root, u.dword));
            }
            std::fs::write(format!("{out}/{name}.cut.txt"), said).unwrap();
        }
        let mut r = Numbers(0xfeed_beef_1234_5679);
        for n in 0..6 {
            let meshlets: Vec<Meshlet> = (0..5)
                .map(|m| {
                    let (vertices, triangles) = [(128, 128), (90, 124), (64, 98), (31, 30), (3, 1)][(n + m) % 5];
                    meshlet(&mut r, vertices, triangles, 8)
                })
                .collect();
            let title = buffer(&meshlets, 0);
            let done = cut(&title, MOST_PIECES).expect("strips");
            check(&title, &done);
            std::fs::write(format!("{out}/buffer-{n}.bin"), &title).unwrap();
            for (k, &at) in done.at.iter().enumerate() {
                let end = done.at.get(k + 1).map_or(done.bytes.len(), |&at| at as usize);
                std::fs::write(format!("{out}/buffer-{n}-{k}.bin"), &done.bytes[at as usize..end]).unwrap();
            }
        }
        println!("{made} programs translated for pieces, {} wrong", wrong.len());
        for w in &wrong {
            println!("WRONG {w}");
        }
        assert!(made > 0, "no program of the table in the folder");
        assert!(wrong.is_empty(), "{} wrong", wrong.len());
    }
}
