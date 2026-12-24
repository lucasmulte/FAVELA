//! FAVELA s28-linha (23/12): what reading the title's heap by whole rows gives on the card
//! (`LARP_ROW_VIEWS`, [`super::bitcode::rows`]).
//!
//! The same reads of the same bytes, through the word of a table's list as the lowering takes it
//! apart, the word one that names a place in the heap:
//!
//! - `R`: raw reads, as today.
//! - `L`: `R` after the pass: behind a test of the word, whole rows on one side and `R` on the other.
//! - `S`: the rows alone, with no test: the most that `L` could give.
//! - `G`: raw reads as in `R`, through a root view of the heap and not one picked from the view heap:
//!   what a second way to the heap could give, one that asks no view and that nothing bounds.
//! - `G16`: `G`, saying what the reads begin on.
//!
//! And `R` and `L` with a word that names a view of its own, where `L` reads what `R` does and has
//! the test besides: its price.
//!
//! A step is what a program reads at once out of one record ([`SHAPES`]); the reads of a pass and
//! where they lie are those of [`super::align_bench`] (its loads: four that fill the card with
//! reads that need nothing of each other, two of reads in series, each waiting for the one before).
//! Every step has a word of its own as far as the program can tell, so `L` tests at every step.
//!
//! Before the times, the ends of the views: every shape in every form at rows across the end of the
//! heap's two views, past it, and before the first, and through views of their own with each shift
//! and one that shows nothing. If the card answers a row there by another rule than the raw view's
//! dwords, the pass is not exact and must stay off. Views of a few rows, of as many as the title's
//! heap has, and of as many as there may be ([`EDGE_SIZES`]).
//!
//! Run (nothing else on the card):
//! `cargo test -p larp-shader --release linha_na_placa -- --ignored --nocapture --test-threads=1`.
//! The tables go to the standard error, the same as lines of a CSV to the standard output. Some two
//! minutes; `linha_na_placa_bordas`, `_cheia`, `_serie`, `_ocupada` and `_vaga` are its parts.
//! `linha_igual_no_warp` runs the same programs on the processor, and times nothing.
//! Not among `crate::sources()`.
//! GPL-3.0-or-later (see LICENSE).

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::align_bench::{Load, RECORDS, by, moved, shift_of};
use super::bitcode::rows::Rowed;
use super::bitcode::{Attr, Bin, Term, V, pred};
use super::buffer_tests::gpu::device;
use super::guarda_bench::{
    Bench, COUNT, DATA, GROUP, MOST_MS, Random, TIMED, at_share, begin, finish, read, slowest,
};
use super::host::GPU_TEST_LOCK;
use super::shader::{CONSTANTS_IN_HEAP, CONSTANTS_REACH, SHIFT_IN_WORD, SHIFT_IN_WORD_AT, Shader, heap_view_slot, row_view_slot};
use super::{LAST_ROWED, validator, with_row_views};

/// What a program reads in one step.
struct Shape {
    name: &'static str,
    /// The byte of the step's first row that each read begins at, and its dwords.
    reads: &'static [(u32, u32)],
    /// The steps of a pass, each a row further on in the record.
    steps: u32,
}

const SHAPES: [Shape; 7] = [
    Shape { name: "4", reads: &[(0, 4)], steps: 4 },
    Shape { name: "3", reads: &[(0, 3)], steps: 4 },
    Shape { name: "2", reads: &[(0, 2)], steps: 4 },
    Shape { name: "1", reads: &[(0, 1)], steps: 4 },
    Shape { name: "1+1+1+1", reads: &[(0, 1), (4, 1), (8, 1), (12, 1)], steps: 4 },
    Shape { name: "4 entre duas", reads: &[(8, 4)], steps: 4 },
    Shape { name: "4+4+4", reads: &[(0, 4), (16, 4), (32, 4)], steps: 1 },
];

impl Shape {
    /// The dwords a step reads: which read, and the byte of the step each is at.
    fn dwords(&self) -> Vec<(usize, u32)> {
        let all = self.reads.iter().enumerate();
        all.flat_map(|(r, &(first, dwords))| (0..dwords).map(move |n| (r, first + 4 * n))).collect()
    }

    /// The rows they lie in: of each, the dwords taken, a bit each.
    fn rows(&self) -> Vec<u32> {
        let mut rows = Vec::new();
        for (_, byte) in self.dwords() {
            let row = byte as usize / 16;
            rows.resize(rows.len().max(row + 1), 0);
            rows[row] |= 1 << (byte % 16 / 4);
        }
        rows
    }

    /// Whether the pass finds something to spare in a step.
    fn spares(&self) -> bool {
        self.dwords().len() > self.rows().len()
    }

    /// What the pass does in `steps` of them.
    fn rowed(&self, steps: u32) -> Rowed {
        let [reads, dwords, rows] = [self.reads.len(), self.dwords().len(), self.rows().len()].map(|n| steps * n as u32);
        if self.spares() { Rowed { reads, dwords, rows, tests: steps } } else { Rowed::default() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    R,
    L,
    S,
    G,
    G16,
}

impl Form {
    /// Whether it reads through the data's root view. (Never at the ends of the views: past them a
    /// root view reads whatever memory lies there.)
    fn by_root(self) -> bool {
        matches!(self, Form::G | Form::G16)
    }

    /// Whether it takes every word for a place in the heap.
    fn needs_a_place(self) -> bool {
        self == Form::S || self.by_root()
    }
}

/// The slot of the bytes in a view of their own; and of one that shows nothing.
fn own_slot() -> u32 {
    row_view_slot() + 1
}
fn null_slot() -> u32 {
    row_view_slot() + 2
}

/// The word of a place in the title's heap, `row` rows from its start.
fn place(row: u32) -> u32 {
    CONSTANTS_IN_HEAP | row
}

/// What a list's word names: its view, and what every offset through it is moved by.
#[derive(Clone, Copy)]
struct Listed {
    view: V,
    shift: V,
}

/// `word` taken apart as the lowering does (`Lower::in_heap`, `Lower::listed_shift`) and its clean-up
/// leaves it; for `S`, whose word names a place, the view of rows in the place of its own, and for `G`
/// the root view.
fn listed(s: &mut Shader, b: usize, word: V, form: Form) -> Listed {
    let slot = by(s, b, Bin::And, word, !SHIFT_IN_WORD);
    let zero = s.m.i32(0);
    let place = s.m.cmp(b, pred::SLT, word, zero);
    let view = if form == Form::S {
        let rows = s.m.i32(row_view_slot());
        s.heap_handle(b, rows, false, false, (12 | 4 << 8, 16))
    } else if form.by_root() {
        s.root_srv_handle(DATA)
    } else {
        let heap = s.m.i32(heap_view_slot());
        let picked = s.m.select(b, place, heap, slot);
        s.heap_handle(b, picked, false, false, (11, 0))
    };
    let begins = by(s, b, Bin::Shl, slot, 4);
    let packed = shift_of(s, b, word);
    let shift = s.m.select(b, place, begins, packed);
    Listed { view, shift }
}

/// The dwords of a step's reads, in order, the step's first row at byte `at` of what `of` is.
fn dwords_of(s: &mut Shader, b: usize, form: Form, of: Listed, at: V, shape: &Shape) -> Vec<V> {
    let mut out = Vec::new();
    let taken = shape.rows();
    let mut rows: Vec<Option<V>> = vec![None; taken.len()];
    for &(first, dwords) in shape.reads {
        let from = by(s, b, Bin::Add, at, first);
        let from = moved(s, b, from, of.shift);
        if form != Form::S {
            let align = if form == Form::G16 { 1 << (first | 16).trailing_zeros() } else { 4 };
            let r = s.raw_buffer_load_i32(b, of.view, from, (1u8 << dwords) - 1, align, false);
            out.extend((0..dwords).map(|n| s.m.extract(b, r, n)));
            continue;
        }
        // (bounded as a raw read's offset is, `Shader::op_inner`: the row after one that ends at 2^32
        // would be the first)
        let (i32t, most) = (s.t.i32, s.m.i32(0x7FFF_FFC0));
        let from = s.op(b, "binary.i32", Attr::ReadNone, i32t, 40, &[from, most]);
        let own = by(s, b, Bin::LShr, from, 4);
        for n in 0..dwords {
            let (row, lane) = ((first + 4 * n) / 16, (first + 4 * n) % 16 / 4);
            let r = match rows[row as usize] {
                Some(r) => r,
                None => {
                    // (of a read that goes on into the next row, that is the row after its own)
                    let record = if row == first / 16 { own } else { by(s, b, Bin::Add, own, 1) };
                    let mask = (1u8 << (u32::BITS - taken[row as usize].leading_zeros())) - 1;
                    let (ret, zero, mask, sixteen) = (s.t.res_ret_i32, s.m.i32(0), s.m.i8(mask), s.m.i32(16));
                    let r = s.op(b, "rawBufferLoad.i32", Attr::ReadOnly, ret, 139, &[of.view, record, zero, mask, sixteen]);
                    rows[row as usize] = Some(r);
                    r
                }
            };
            out.push(s.m.extract(b, r, lane));
        }
    }
    out
}

/// [`finish`], with the pass over `L` alone, whatever a test spares.
fn finish_as(s: Shader, b: usize, form: Form, id: V, x: V) -> Vec<u8> {
    LAST_ROWED.set(Rowed::default());
    with_row_views(if form == Form::L { "1,w1" } else { "0" }, || finish(s, b, id, x))
}

/// The timed program: the steps of `shape` in the records of `load`, in a loop of as many passes as
/// the count buffer's first dword says, through the word its second is.
fn timed_shader(load: Load, shape: &Shape, form: Form) -> Vec<u8> {
    let (mut s, id) = begin();
    let (e, i32t) = (s.entry, s.t.i32);
    let (count, zero) = (s.root_srv_handle(COUNT), s.m.i32(0));
    if form.by_root() {
        s.root_srv_handle(DATA);
    }
    let head = read(&mut s, count, zero, 0, 2);
    let (passes, word) = (head[0], head[1]);
    let (body, after) = (s.m.new_block(), s.m.new_block());
    s.m.terminate(e, Term::Br(body));
    let pass = s.m.phi(body, i32t);
    let sums: Vec<V> = (0..4).map(|_| s.m.phi(body, i32t)).collect();
    let record = load.record(&mut s, body, pass, id);
    let mut now = sums.clone();
    for n in 0..shape.steps {
        // (The passes stay below 2^26, so this is the word itself every time. The program cannot
        // know: neither that a test of it can leave the loop, nor that one does for all the steps.)
        let turn = by(&mut s, body, Bin::Add, pass, n);
        let none = by(&mut s, body, Bin::LShr, turn, 26);
        let word = s.m.bin(body, Bin::Xor, word, none);
        let of = listed(&mut s, body, word, form);
        let first = match record {
            Some(first) => first,
            None => load.named_by(&mut s, body, &now, id),
        };
        let at = by(&mut s, body, Bin::Add, first, 16 * n);
        for (k, dword) in dwords_of(&mut s, body, form, of, at, shape).into_iter().enumerate() {
            let sum = &mut now[(n as usize + k) % 4];
            *sum = s.m.bin(body, Bin::Add, *sum, dword);
        }
    }
    let next = by(&mut s, body, Bin::Add, pass, 1);
    let more = s.m.cmp(body, pred::IULT, next, passes);
    s.m.terminate(body, Term::CondBr(more, body, after));
    s.m.set_phi(pass, vec![(zero, e), (next, body)]);
    for (&phi, &again) in sums.iter().zip(&now) {
        s.m.set_phi(phi, vec![(zero, e), (again, body)]);
    }
    // Every dword read is in what is written, each sum times an odd number of its own.
    let mut x = now[0];
    for (&sum, odd) in now[1..].iter().zip([3, 5, 7]) {
        let sum = by(&mut s, after, Bin::Mul, sum, odd);
        x = s.m.bin(after, Bin::Add, x, sum);
    }
    finish_as(s, after, form, id, x)
}

/// The rows at the end of the heap's two views that hold data in the tests of their ends (the first of
/// it; the rows before them, 0).
const EDGE_ROWS: u32 = 64;
/// The rows those views show: these alone, as many as the title's heap has (182 MiB), and the most
/// there may be.
const EDGE_SIZES: [u32; 3] = [EDGE_ROWS, 0x0AE0_0000 / 16, (CONSTANTS_REACH / 16) as u32];
/// The dword of the data where the rows those tests read from begin ([`EDGE_AT`]), past the records.
const TABLE_AT: u32 = RECORDS * 16 + 4;
/// The rows a step is read at: within the views, across their end, past it, about where a byte's
/// number passes 2^31, and the last ones below 2^32 (records before the first).
const EDGE_AT: [u32; 24] = [
    0, 1, 2, 31, EDGE_ROWS - 4, EDGE_ROWS - 3, EDGE_ROWS - 2, EDGE_ROWS - 1, EDGE_ROWS, EDGE_ROWS + 1, 0x1000, 0x07FF_FFFA,
    0x07FF_FFFB, 0x07FF_FFFC, 0x07FF_FFFE, 0x07FF_FFFF, 0x0800_0000, 0x0800_0001, 0x0FFF_FFC0, 0x0FFF_FFFB, 0x0FFF_FFFC,
    0x0FFF_FFFD, 0x0FFF_FFFE, 0x0FFF_FFFF,
];

/// The words those tests read through where the views show `rows` rows: places (from the last ones
/// that hold data to past the heap's end), then a view of their own with each shift, and one that
/// shows nothing.
fn edge_words(rows: u32) -> Vec<u32> {
    let data = rows - EDGE_ROWS;
    let mut words = [data, data + 1, rows - 2, rows - 1, rows, (CONSTANTS_REACH / 16) as u32 - 1].map(place).to_vec();
    words.extend((0..4).map(|k| own_slot() | k << SHIFT_IN_WORD_AT));
    words.push(null_slot());
    words
}

/// One step of `shape` at each row of [`EDGE_AT`], through the word the count buffer's second dword
/// is: thread `t` takes the row at `t / 16`, and puts out the step's dword `t % 16`, or 0.
fn edge_shader(shape: &Shape, form: Form) -> Vec<u8> {
    let (mut s, id) = begin();
    let e = s.entry;
    let (count, data, zero) = (s.root_srv_handle(COUNT), s.root_srv_handle(DATA), s.m.i32(0));
    let word = read(&mut s, count, zero, 1, 1)[0];
    let at = by(&mut s, e, Bin::LShr, id, 4);
    let at = by(&mut s, e, Bin::Shl, at, 2);
    let at = by(&mut s, e, Bin::Add, at, 4 * TABLE_AT);
    let row = read(&mut s, data, at, 0, 1)[0];
    let first = by(&mut s, e, Bin::Shl, row, 4);
    let of = listed(&mut s, e, word, form);
    let dwords = dwords_of(&mut s, e, form, of, first, shape);
    let own = by(&mut s, e, Bin::And, id, 15);
    let mut x = zero;
    for (n, dword) in (0..).zip(dwords) {
        let n = s.m.i32(n);
        let is_own = s.m.cmp(e, pred::EQ, own, n);
        x = s.m.select(e, is_own, dword, x);
    }
    finish_as(s, e, form, id, x)
}

/// What the threads of [`edge_shader`] put out through `word`, of `data`, where the views show `rows`
/// rows.
fn edge_wanted(shape: &Shape, word: u32, data: &[u32], rows: u32) -> Vec<u32> {
    let (shift, end) = match word {
        w if w & CONSTANTS_IN_HEAP != 0 => (16 * (w & !CONSTANTS_IN_HEAP), 16 * rows),
        w if w == null_slot() => (0, 0),
        w => ((w >> SHIFT_IN_WORD_AT) * 4, 16 * rows),
    };
    let zeros = 16 * (rows - EDGE_ROWS);
    let dwords = shape.dwords();
    let threads = (EDGE_AT.len() as u32 * 16).next_multiple_of(GROUP);
    (0..threads)
        .map(|t| {
            let (Some(row), Some(&(read, byte))) = (EDGE_AT.get(t as usize / 16), dwords.get(t as usize % 16)) else {
                return 0;
            };
            let begins = shape.reads[read].0;
            // (moved, unless that passes 2^32; then bounded: `Lower::shifted`, `Shader::op_inner`)
            let from = (row << 4).wrapping_add(begins);
            let from = from.checked_add(shift).unwrap_or(from).min(0x7FFF_FFC0);
            let at = from + (byte - begins);
            if at < end && at >= zeros { data[(at - zeros) as usize / 4] } else { 0 }
        })
        .collect()
}

/// The data: records of any dwords (a row more than all of them, for reads that go on past the last),
/// then the table of [`EDGE_AT`].
fn data_words() -> Vec<u32> {
    let mut random = Random(0x0028_2312);
    let mut words: Vec<u32> = (0..TABLE_AT).map(|_| random.draw()).collect();
    words.extend(EDGE_AT);
    words
}

/// The heap the programs pick their views from: `rows` rows of `data` in the heap's two views and in
/// one of their own, and one that shows nothing.
fn views(bench: &Bench, data: &ID3D12Resource, rows: u32) -> ID3D12DescriptorHeap {
    let d = &bench.host.device;
    // SAFETY: D3D12 calls with valid descriptions: slots of the heap, views within the buffer.
    unsafe {
        let heap: ID3D12DescriptorHeap = d
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: null_slot() + 1,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .expect("CreateDescriptorHeap");
        let step = d.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        let start = heap.GetCPUDescriptorHandleForHeapStart().ptr;
        for slot in 0..=null_slot() {
            let by_rows = slot == row_view_slot();
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: if by_rows { DXGI_FORMAT_UNKNOWN } else { DXGI_FORMAT_R32_TYPELESS },
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: 0,
                        NumElements: if by_rows { rows } else { 4 * rows },
                        StructureByteStride: if by_rows { 16 } else { 0 },
                        Flags: if by_rows { D3D12_BUFFER_SRV_FLAG_NONE } else { D3D12_BUFFER_SRV_FLAG_RAW },
                    },
                },
            };
            let shown = [heap_view_slot(), row_view_slot(), own_slot()].contains(&slot).then_some(data);
            d.CreateShaderResourceView(shown, Some(&desc), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start + slot as usize * step });
        }
        heap
    }
}

/// The ends of the views, in each of `sizes`: how many of the dwords put out in each form are not what
/// `R` puts out, and how many not what they should be. `bench`'s heap is left one of theirs.
fn edges(bench: &mut Bench, data: &ID3D12Resource, words: &[u32], sizes: &[u32]) -> usize {
    // (Each with the buffer it shows, which a view does not keep.)
    let shown: Vec<(u32, ID3D12Resource, ID3D12DescriptorHeap)> = sizes
        .iter()
        .map(|&rows| {
            let bytes = |rows: u32| 16 * u64::from(rows);
            let of = bench.upload_at(&words[..4 * EDGE_ROWS as usize], bytes(rows - EDGE_ROWS), bytes(rows));
            let heap = views(bench, &of, rows);
            (rows, of, heap)
        })
        .collect();
    let asked_of: Vec<(usize, u32)> =
        shown.iter().enumerate().flat_map(|(n, of)| edge_words(of.0).into_iter().map(move |word| (n, word))).collect();
    let groups = (EDGE_AT.len() as u32 * 16).div_ceil(GROUP);
    let mut all_wrong = 0;
    for shape in &SHAPES {
        let mut today: Vec<Vec<u32>> = Vec::new();
        for form in [Form::R, Form::L, Form::S] {
            if form == Form::L && !shape.spares() {
                continue;
            }
            let pso = bench.pipeline(&edge_shader(shape, form));
            let (mut asked, mut changed, mut wrong) = (0, 0, 0);
            for (k, &(n, word)) in asked_of.iter().enumerate() {
                // (`S` reads no view but the heap's)
                if form == Form::S && word & CONSTANTS_IN_HEAP == 0 {
                    continue;
                }
                let (rows, _, heap) = &shown[n];
                bench.heap = heap.clone();
                bench.set_count([0, word, 0, 0]);
                let got = bench.outputs(&pso, data, groups);
                let want = edge_wanted(shape, word, words, *rows);
                let unlike = |other: &[u32]| got.iter().zip(other).filter(|(a, b)| a != b).count();
                asked += got.len();
                wrong += unlike(&want);
                if form == Form::R {
                    today.push(got);
                } else {
                    changed += unlike(&today[k]);
                }
            }
            all_wrong += changed + wrong;
            eprintln!("borda, {}, {form:?}: {changed} de {asked} diferentes da forma de hoje, {wrong} do esperado", shape.name);
        }
    }
    all_wrong
}

/// What the slowest form's dispatch is made to take, in ms, and the timed rounds.
const TARGET_MS: f64 = 12.0;
const ROUNDS: usize = 15;

/// The cores of the card this is about (an RTX 5090 Laptop), and the waves of 32 lanes that each has
/// in the loads in series with the card busy: about as many as wait for a read at once in the title's
/// draws, in its compute, and as its compute has in all.
const CORES: u32 = 82;
const BUSY: [u32; 3] = [2, 6, 14];

/// The table of one load and one shape, through `word`: each form's times, `R`'s twice (what they
/// differ by is the measurement's own error). `waves`: how many of them a core has, not the load's own
/// number of groups.
fn measure(
    bench: &Bench,
    data: &ID3D12Resource,
    random: &mut Random,
    (load, waves): (Load, Option<u32>),
    shape: &Shape,
    word: u32,
) {
    let in_heap = word & CONSTANTS_IN_HEAP != 0;
    let mut forms = vec![Form::R];
    forms.extend(shape.spares().then_some(Form::L));
    if in_heap {
        forms.extend([Form::S, Form::G, Form::G16]);
    }
    let mut names: Vec<String> = forms.iter().map(|f| format!("{f:?}")).collect();
    let mut psos: Vec<ID3D12PipelineState> =
        forms.iter().map(|&f| bench.pipeline(&timed_shader(load, shape, f))).collect();
    names.push("R'".to_owned());
    psos.push(psos[0].clone());
    assert!(psos.len() <= TIMED, "more programs than a round has timestamps for");

    let groups = waves.map_or(load.groups(), |n| (CORES * n * 32).div_ceil(GROUP));
    let called = waves.map_or(load.name().to_owned(), |n| format!("{}_{n}", load.name()));
    let set = |passes: u32| bench.set_count([passes, word, 0, 0]);
    let time = |order: &[usize]| {
        let ms = bench.round(&psos, order, data, groups);
        assert!(slowest(&ms) < MOST_MS, "a dispatch took {:.0} ms", slowest(&ms));
        ms
    };
    let in_order: Vec<usize> = (0..psos.len()).collect();
    // The passes that make the slowest form take the target: from few, by fours, then in proportion
    // (three times: the card's clock rises over the first ones).
    let mut passes = 4u32;
    set(passes);
    while slowest(&time(&in_order)) < TARGET_MS / 5.0 && passes < 1 << 22 {
        passes *= 4;
        set(passes);
    }
    for _ in 0..3 {
        let ms = slowest(&time(&in_order));
        passes = (f64::from(passes) * TARGET_MS / ms).clamp(1.0, f64::from(1u32 << 25)) as u32;
        set(passes);
    }
    // The same dwords read in every form.
    let want = bench.outputs(&psos[0], data, groups);
    assert!(want.iter().any(|&x| x != 0), "nothing was read");
    let unlike: Vec<usize> = psos
        .iter()
        .map(|pso| bench.outputs(pso, data, groups).iter().zip(&want).filter(|(a, b)| a != b).count())
        .collect();

    let mut times: Vec<Vec<f64>> = vec![Vec::new(); psos.len()];
    for _ in 0..ROUNDS {
        let mut order = in_order.clone();
        for i in (1..order.len()).rev() {
            order.swap(i, random.draw() as usize % (i + 1));
        }
        for (all, one) in times.iter_mut().zip(time(&order)) {
            all.push(one);
        }
    }
    let kind = if in_heap { "lugar" } else { "vaga" };
    eprintln!("\n{called}, leitura de {}, palavra de {kind}: {groups} grupos, {passes} passadas de {}", shape.name, shape.steps);
    eprintln!(
        "{:<3} {:>9} {:>9} {:>9} {:>10} {:>9} {:>13} {:>9}",
        "", "med ms", "p10", "p90", "ns/passo", "vezes R", "p10-p90", "saidas!="
    );
    for (i, name) in names.iter().enumerate() {
        // Against `R` in the same round, so a clock that moves between rounds goes out.
        let gains: Vec<f64> = times[0].iter().zip(&times[i]).map(|(r, ms)| r / ms.max(1.0e-9)).collect();
        let [median, low, high] = [0.5, 0.1, 0.9].map(|q| at_share(&times[i], q));
        let [gain, gain_low, gain_high] = [0.5, 0.1, 0.9].map(|q| at_share(&gains, q));
        // (one thread's: from one step to the next)
        let step = median * 1.0e6 / f64::from(passes) / f64::from(shape.steps);
        let (spread, differing) = (format!("{gain_low:.2}-{gain_high:.2}"), unlike[i]);
        eprintln!("{name:<3} {median:>9.3} {low:>9.3} {high:>9.3} {step:>10.2} {gain:>9.3} {spread:>13} {differing:>9}");
        println!(
            "csv;{called};{};{kind};{name};{passes};{ROUNDS};{median:.6};{low:.6};{high:.6};{step:.4};\
             {gain:.4};{gain_low:.4};{gain_high:.4};{differing}",
            shape.name
        );
    }
}

/// The card, `data` on it, and the heap of all its rows.
fn card() -> (Bench, ID3D12Resource, Vec<u32>) {
    let mut bench = Bench::new();
    let adapter = bench.adapter();
    eprintln!("placa: {adapter}");
    // (The system's default adapter: on a laptop it can be the processor's.)
    assert!(adapter.contains("NVIDIA"), "the default adapter is {adapter}, not the card asked about");
    let words = data_words();
    let data = bench.upload(&words);
    bench.heap = views(&bench, &data, TABLE_AT / 4);
    println!(
        "csv;carga;leitura;palavra;forma;passadas;amostras;mediana_ms;p10_ms;p90_ms;ns_por_passo;\
         vezes_r;vezes_r_p10;vezes_r_p90;saidas_diferentes"
    );
    (bench, data, words)
}

/// Every program of the bench is a valid module (by `dxil.dll`, where there is one), and the pass
/// does in `L` what the shape says. No device is made.
#[test]
fn linha_os_modulos_sao_validos() {
    if let Err(why) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
        assert!(std::env::var_os("LARP_REQUIRE_DXIL").is_none_or(|v| v != "1"), "no validator: {why}");
        eprintln!("SEM dxil.dll ({why}): os modulos sao feitos, nao validados");
    }
    for shape in &SHAPES {
        let made = |form: Form, make: &dyn Fn(Form) -> Vec<u8>, steps: u32| {
            let dxil = make(form);
            let want = if form == Form::L { shape.rowed(steps) } else { Rowed::default() };
            assert_eq!(LAST_ROWED.get(), want, "{} as {form:?}", shape.name);
            dxil
        };
        for load in super::align_bench::LOADS {
            let make = |form| timed_shader(load, shape, form);
            let [r, l, s, g, _] =
                [Form::R, Form::L, Form::S, Form::G, Form::G16].map(|form| made(form, &make, shape.steps));
            assert!((l != r) == shape.spares() && s != r && s != l && g != r, "{load:?}, {}", shape.name);
        }
        let make = |form| edge_shader(shape, form);
        let [r, l, s] = [Form::R, Form::L, Form::S].map(|form| made(form, &make, 1));
        assert!((l != r) == shape.spares() && s != r && s != l, "{}", shape.name);
    }
}

/// The three forms give the same dwords on WARP, at the ends of the views too, and those that are
/// there.
#[test]
fn linha_igual_no_warp() {
    let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut bench = Bench::on(device(true).expect("WARP with SM 6.6"));
    let words = data_words();
    let data = bench.upload(&words);
    // (No view of the most rows: the processor's memory is the machine's.)
    assert_eq!(edges(&mut bench, &data, &words, &EDGE_SIZES[..2]), 0, "dwords unlike today's, or unlike the data");
    bench.heap = views(&bench, &data, TABLE_AT / 4);
    for load in [Load::Linear, Load::Near, Load::Series] {
        for shape in &SHAPES {
            let run = |form: Form, word: u32| {
                let pso = bench.pipeline(&timed_shader(load, shape, form));
                bench.set_count([3, word, 0, 0]);
                bench.outputs(&pso, &data, 2)
            };
            let today = run(Form::R, place(0));
            assert!(today.iter().any(|&x| x != today[0]), "{load:?}, {}: every thread read the same", shape.name);
            for form in [Form::R, Form::L, Form::S, Form::G, Form::G16] {
                for word in [place(0), own_slot()] {
                    if word == place(0) || !form.needs_a_place() {
                        assert!(run(form, word) == today, "{load:?}, {} as {form:?} through {word:#x}", shape.name);
                    }
                }
            }
        }
    }
}

/// The ends of the views on the card: see the top of the file.
#[test]
#[ignore = "requires D3D12 and the card to itself; no title"]
fn linha_na_placa_bordas() {
    let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (mut bench, data, words) = card();
    let wrong = edges(&mut bench, &data, &words, &EDGE_SIZES);
    eprintln!("borda: {}", if wrong == 0 { "igual em todas as formas" } else { "DIFERENTE: LARP_ROW_VIEWS tem de ficar desligada" });
    println!("csv;bordas;todas;todas;todas;0;0;0;0;0;0;0;0;0;{wrong}");
    assert_eq!(wrong, 0, "the card does not end the two views alike");
}

/// The times of reads that need nothing of each other, the card full.
#[test]
#[ignore = "requires D3D12 and the card to itself; no title"]
fn linha_na_placa_cheia() {
    let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (bench, data, _) = card();
    let mut random = Random(0x0028_2313);
    for load in [Load::Uniform, Load::Linear, Load::Near, Load::Far] {
        for shape in &SHAPES {
            measure(&bench, &data, &mut random, (load, None), shape, place(0));
        }
    }
}

/// The times of steps that wait for the one before, on a card with little else to do.
#[test]
#[ignore = "requires D3D12 and the card to itself; no title"]
fn linha_na_placa_serie() {
    let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (bench, data, _) = card();
    let mut random = Random(0x0028_2314);
    for load in [Load::Series, Load::SeriesFar] {
        for shape in &SHAPES {
            measure(&bench, &data, &mut random, (load, None), shape, place(0));
        }
    }
}

/// The same with the card as busy with such steps as with the title's: what a fetch less is worth
/// where each also waits for its turn.
#[test]
#[ignore = "requires D3D12 and the card to itself; no title"]
fn linha_na_placa_ocupada() {
    let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (bench, data, _) = card();
    let mut random = Random(0x0028_2316);
    for load in [Load::Series, Load::SeriesFar] {
        for waves in BUSY {
            for shape in SHAPES.iter().filter(|s| ["4", "2", "1+1+1+1", "4+4+4"].contains(&s.name)) {
                measure(&bench, &data, &mut random, (load, Some(waves)), shape, place(0));
            }
        }
    }
}

/// The price of the test where the word names a view of its own.
#[test]
#[ignore = "requires D3D12 and the card to itself; no title"]
fn linha_na_placa_vaga() {
    let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (bench, data, _) = card();
    let mut random = Random(0x0028_2315);
    for load in [Load::Uniform, Load::Near, Load::Series] {
        for shape in SHAPES.iter().filter(|s| ["4", "2", "4+4+4"].contains(&s.name)) {
            measure(&bench, &data, &mut random, (load, None), shape, own_slot());
        }
    }
}
