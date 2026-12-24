//! FAVELA s28-dicas (22/12): what a raw read of a row of 16 bytes costs on the card by what the
//! program says it begins on (`LARP_RAW_ALIGN`, [`super::bitcode::aligned`]).
//!
//! The same reads of the same bytes, spelled:
//!
//! - `R4`: as the lowering writes them, on some 4 bytes.
//! - `R16`: on some 16 bytes.
//! - `B16`: that, through a view said to begin on 16 bytes.
//! - `D`: `R4` after the pass: `B16` on one side of a test of the view's shift, `N4` on the other.
//! - `S16`: a structured view of 16-byte records, read whole.
//! - `T`: a typed view of four dwords.
//! - `N4`, not timed: `R4` through a view said to begin on 16 bytes.
//!
//! A pass of the loop reads four rows, each in a record of 64 bytes and moved by the view's shift,
//! which the program works out anew in every pass. The record:
//!
//! - `uniforme`: one for all the threads.
//! - `linear`: the one of the thread's number, beside its neighbours'.
//! - `perto`: any of 16 KiB.
//! - `longe`: any of 4 MiB.
//! - `serie`: any of 16 KiB, named by all four dwords of the row before.
//! - `serie_longe`: any of 1 MiB, named the same way.
//!
//! The first four fill the card with reads that need nothing of each other: how many it can do.
//! In the two in series every read waits for the one before it, on a card with little else to do:
//! how long one takes to come back. Fewer fetches a read show in the first four whether or not
//! they shorten that wait, and most of what the title's buffers cost is waiting.
//!
//! Each is timed with a shift of 0; `R4` and `D` with one of 4 too (the other forms would say
//! what is not so). `R4` is timed twice in every round: what the table shows between the two is
//! the measurement's own error.
//!
//! Before the times, the ends of the views: every kind of read the pass changes ([`SHAPES`]),
//! across the end of views that end within a row, in each form the pass gives it and with each
//! shift. If the card answers those by the row once something says what they begin on, and not by
//! the dword, the pass is not exact there and must stay off.
//!
//! Run (nothing else on the card):
//! `cargo test -p larp-shader --release alinha_na_placa -- --ignored --nocapture --test-threads=1`,
//! with `S28_BANCADA=<file.csv>` to keep the table. About a minute.
//! Not among `crate::sources()`. (`rows_bench` reads the same records, by rows.)
//! GPL-3.0-or-later (see LICENSE).

use std::fmt::Write as _;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::bitcode::{Attr, Bin, Term, V, pred};
use super::guarda_bench::{
    Bench, COUNT, GROUP, MOST_GROUPS, MOST_MS, ROUNDS, Random, TARGET_MS, TIMED, at_share, begin, finish, read,
    slowest,
};
use super::host::GPU_TEST_LOCK;
use super::shader::{SHIFT_IN_WORD_AT, Shader};
use super::{validator, with_raw_align};

/// Records of 64 bytes in the data (4 MiB), and in the parts of it that the near loads (16 KiB) and
/// the far one in series (1 MiB: more than a core keeps to itself) read.
pub(super) const RECORDS: u32 = 1 << 16;
const NEAR: u32 = 1 << 8;
const FAR_IN_SERIES: u32 = 1 << 14;

/// A read: its dwords, and what its offset is a multiple of while the view's shift is 0 (8 is 8
/// bytes into a row).
type Shape = (u32, u32);
/// What the timed programs read.
const ROW: Shape = (4, 16);
/// All that the pass changes.
const SHAPES: [Shape; 6] = [ROW, (4, 8), (3, 16), (3, 8), (2, 16), (2, 8)];
/// The shifts a view can have.
const SHIFTS: [u32; 4] = [0, 4, 8, 12];

/// The heap's slots: the views of the data, then one for each of [`EDGES`].
const RAW: u32 = 0;
const STRUCTURED: u32 = 1;
const TYPED: u32 = 2;
const EDGE: u32 = 3;
/// The dwords of the raw views whose end is read across, and the dword of the data they begin at.
const EDGES: [u32; 4] = [5, 6, 7, 8];
const EDGES_AT: u32 = 64;
/// An offset past every view, as a title's own arithmetic makes them below a buffer's start.
const PAST_ALL: u32 = 0xFFFF_FFC0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    R4,
    R16,
    B16,
    D,
    S16,
    T,
    N4,
}

/// What is timed. (`R4` first: what the others are held against.)
const FORMS: [Form; 6] = [Form::R4, Form::R16, Form::B16, Form::D, Form::S16, Form::T];
const AGAIN: &str = "R4'";
/// What reads across the ends of the views. (`R4` first, as above.)
const EDGE_FORMS: [Form; 5] = [Form::R4, Form::N4, Form::D, Form::R16, Form::B16];

impl Form {
    /// Whether what it says is so only while the shift is 0.
    fn needs_no_shift(self) -> bool {
        matches!(self, Form::R16 | Form::B16 | Form::S16 | Form::T)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Load {
    Uniform,
    Linear,
    Near,
    Far,
    Series,
    SeriesFar,
}

pub(super) const LOADS: [Load; 6] =
    [Load::Uniform, Load::Linear, Load::Near, Load::Far, Load::Series, Load::SeriesFar];

impl Load {
    pub(super) fn name(self) -> &'static str {
        match self {
            Load::Uniform => "uniforme",
            Load::Linear => "linear",
            Load::Near => "perto",
            Load::Far => "longe",
            Load::Series => "serie",
            Load::SeriesFar => "serie_longe",
        }
    }

    /// The records it picks from.
    fn records(self) -> u32 {
        match self {
            Load::Uniform | Load::Linear | Load::Far => RECORDS,
            Load::Near | Load::Series => NEAR,
            Load::SeriesFar => FAR_IN_SERIES,
        }
    }

    pub(super) fn groups(self) -> u32 {
        match self {
            Load::Uniform | Load::Linear | Load::Near | Load::Far => MOST_GROUPS,
            // (128 waves of 32 lanes, fewer than the card has warp schedulers: a read waits for
            // its own bytes, not for its turn)
            Load::Series | Load::SeriesFar => 64,
        }
    }

    /// The byte that the record of pass `pass` of thread `id` is at, in block `b`; none in series,
    /// where what was read last names it ([`Load::named_by`]).
    pub(super) fn record(self, s: &mut Shader, b: usize, pass: V, id: V) -> Option<V> {
        if matches!(self, Load::Series | Load::SeriesFar) {
            return None;
        }
        let last = self.records() - 1;
        // Sixteen bits that go through all their values over the passes.
        let turn = by(s, b, Bin::Mul, pass, 0x9E37_79B1);
        let turn = by(s, b, Bin::LShr, turn, 16);
        let x = match self {
            Load::Uniform => turn,
            Load::Linear => {
                let x = s.m.bin(b, Bin::Add, turn, id);
                by(s, b, Bin::And, x, last)
            }
            _ => {
                let x = s.m.bin(b, Bin::Xor, turn, id);
                let x = by(s, b, Bin::Mul, x, 0x85EB_CA6B);
                let x = by(s, b, Bin::LShr, x, 15);
                by(s, b, Bin::And, x, last)
            }
        };
        Some(by(s, b, Bin::Shl, x, 6))
    }

    /// The byte of the record that `sums` of what thread `id` has read so far name.
    pub(super) fn named_by(self, s: &mut Shader, b: usize, sums: &[V], id: V) -> V {
        // (All of them, or the card goes on with one in hand; and the thread's number, so that no
        // two read the same rows.)
        let mut x = id;
        for &sum in sums {
            x = s.m.bin(b, Bin::Xor, x, sum);
        }
        let x = by(s, b, Bin::And, x, self.records() - 1);
        by(s, b, Bin::Shl, x, 6)
    }
}

/// The handle of the data's view that `form` reads through, or of the view at `slot`.
fn view(s: &mut Shader, form: Form, slot: Option<V>) -> V {
    let (own, props) = match form {
        Form::R4 | Form::R16 | Form::D => (RAW, (11, 0)),
        // (what the view begins on, as a power of 2: bits 8 to 11)
        Form::B16 | Form::N4 => (RAW, (11 | 4 << 8, 0)),
        Form::S16 => (STRUCTURED, (12 | 4 << 8, 16)),
        Form::T => (TYPED, (10, 0x405)),
    };
    let (e, own) = (s.entry, s.m.i32(own));
    s.heap_handle(e, slot.unwrap_or(own), false, false, props)
}

/// The dwords of a read of `shape` at byte `at` of `from`, in block `b`, as `form` spells it (`S16`
/// and `T`: a [`ROW`]).
fn dwords_at(s: &mut Shader, b: usize, form: Form, from: V, at: V, shape: Shape) -> Vec<V> {
    let (i32t, ret) = (s.t.i32, s.t.res_ret_i32);
    let (dwords, align) = shape;
    let mask = (1u8 << dwords) - 1;
    let r = match form {
        Form::R4 | Form::D | Form::N4 => s.raw_buffer_load_i32(b, from, at, mask, 4, false),
        Form::R16 | Form::B16 => s.raw_buffer_load_i32(b, from, at, mask, align, false),
        Form::S16 => {
            let (four, zero, all, sixteen) = (s.m.i32(4), s.m.i32(0), s.m.i8(15), s.m.i32(16));
            let record = s.m.bin(b, Bin::LShr, at, four);
            s.op(b, "rawBufferLoad.i32", Attr::ReadOnly, ret, 139, &[from, record, zero, all, sixteen])
        }
        Form::T => {
            let (four, none) = (s.m.i32(4), s.m.undef(i32t));
            let element = s.m.bin(b, Bin::LShr, at, four);
            s.op(b, "bufferLoad.i32", Attr::ReadOnly, ret, 68, &[from, element, none])
        }
    };
    (0..dwords).map(|n| s.m.extract(b, r, n)).collect()
}

/// `x <op> y` in block `b`, `y` a constant.
pub(super) fn by(s: &mut Shader, b: usize, op: Bin, x: V, y: u32) -> V {
    let y = s.m.i32(y);
    s.m.bin(b, op, x, y)
}

/// The shift that a list's `word` holds, taken out as the lowering does.
pub(super) fn shift_of(s: &mut Shader, b: usize, word: V) -> V {
    let x = by(s, b, Bin::LShr, word, SHIFT_IN_WORD_AT - 2);
    by(s, b, Bin::And, x, 12)
}

/// Byte `at` moved by `shift`, as the lowering moves it.
pub(super) fn moved(s: &mut Shader, b: usize, at: V, shift: V) -> V {
    let moved = s.m.bin(b, Bin::Add, at, shift);
    let past = s.m.cmp(b, pred::IULT, moved, shift);
    s.m.select(b, past, at, moved)
}

/// [`finish`], with the pass over `D` alone.
fn finish_as(s: Shader, b: usize, form: Form, id: V, x: V) -> Vec<u8> {
    with_raw_align(if form == Form::D { "1" } else { "0" }, || finish(s, b, id, x))
}

/// The timed program: the rows of `load` in a loop of as many passes as the count buffer's first
/// dword says, moved by the shift its second holds as a list's word does.
fn timed_shader(load: Load, form: Form) -> Vec<u8> {
    let (mut s, id) = begin();
    let (e, i32t) = (s.entry, s.t.i32);
    let (count, zero) = (s.root_srv_handle(COUNT), s.m.i32(0));
    let head = read(&mut s, count, zero, 0, 2);
    let (passes, word) = (head[0], head[1]);
    let from = view(&mut s, form, None);
    let (body, after) = (s.m.new_block(), s.m.new_block());
    s.m.terminate(e, Term::Br(body));
    let pass = s.m.phi(body, i32t);
    let sums: Vec<V> = (0..4).map(|_| s.m.phi(body, i32t)).collect();

    // The byte the pass's record is at; in series there is no such, each row names the next's.
    let record = load.record(&mut s, body, pass, id);
    // (The passes stay below 2^26, so the shift is the same in every one: the program cannot
    // know, and a test of it stays in the loop.)
    let x = by(&mut s, body, Bin::Shl, pass, 3);
    let x = s.m.bin(body, Bin::Xor, word, x);
    let shift = shift_of(&mut s, body, x);

    let mut now = sums.clone();
    for n in 0..4 {
        let first = match record {
            Some(first) => first,
            None => load.named_by(&mut s, body, &now, id),
        };
        let at = by(&mut s, body, Bin::Add, first, 16 * n);
        let at = moved(&mut s, body, at, shift);
        for (sum, dword) in now.iter_mut().zip(dwords_at(&mut s, body, form, from, at, ROW)) {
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
    // Every dword read is in what is written, each lane's times an odd number of its own.
    let mut x = now[0];
    for (&sum, odd) in now[1..].iter().zip([3, 5, 7]) {
        let sum = by(&mut s, after, Bin::Mul, sum, odd);
        x = s.m.bin(after, Bin::Add, x, sum);
    }
    finish_as(s, after, form, id, x)
}

/// Four reads of `shape`, a row apart, through the view whose slot the count buffer's third dword
/// is, moved by the shift its second holds. Each thread puts out the one dword that [`edge_dword`]
/// names, or 0. (Four, so that a test of the shift is worth making whatever the shape.)
fn edge_shader(form: Form, shape: Shape) -> Vec<u8> {
    let (mut s, id) = begin();
    let e = s.entry;
    let (count, zero) = (s.root_srv_handle(COUNT), s.m.i32(0));
    let head = read(&mut s, count, zero, 1, 2);
    let from = view(&mut s, form, Some(head[1]));
    let shift = shift_of(&mut s, e, head[0]);
    let row = by(&mut s, e, Bin::LShr, id, 4);
    let (last, past_all) = (s.m.i32(3), s.m.i32(PAST_ALL));
    let is_last = s.m.cmp(e, pred::EQ, row, last);
    let first = by(&mut s, e, Bin::Shl, row, 4);
    let first = s.m.select(e, is_last, past_all, first);
    let mut dwords = Vec::new();
    for n in 0..4 {
        let at = by(&mut s, e, Bin::Add, first, 16 * n + shape.1 % 16);
        let at = moved(&mut s, e, at, shift);
        dwords.extend((4 * n..).zip(dwords_at(&mut s, e, form, from, at, shape)));
    }
    let own = by(&mut s, e, Bin::And, id, 15);
    let mut x = zero;
    for (n, dword) in dwords {
        let n = s.m.i32(n);
        let is_own = s.m.cmp(e, pred::EQ, own, n);
        x = s.m.select(e, is_own, dword, x);
    }
    finish_as(s, e, form, id, x)
}

/// The dword of the view that thread `t` of [`edge_shader`] puts out, if the view has as many: from
/// row `t / 16` on, the read `t / 4 % 4`, its dword `t % 4`. The last sixteen threads read from
/// [`PAST_ALL`] on.
fn edge_dword(t: u32, shape: Shape, shift: u32) -> Option<u32> {
    let (dwords, align) = shape;
    let (row, read, lane) = (t >> 4, t >> 2 & 3, t & 3);
    (row < 3 && lane < dwords).then(|| 4 * (row + read) + (align % 16 + shift) / 4 + lane)
}

/// The heap the programs pick their views from: `data` (of `dwords` dwords) whole in its three
/// kinds of view, and the raw views of [`EDGES`].
fn views(bench: &Bench, data: &ID3D12Resource, dwords: u32) -> ID3D12DescriptorHeap {
    let d = &bench.host.device;
    // SAFETY: D3D12 calls with valid descriptions: slots of the heap, views within the buffer.
    unsafe {
        let heap: ID3D12DescriptorHeap = d
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: EDGE + EDGES.len() as u32,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .expect("CreateDescriptorHeap");
        let step = d.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        let start = heap.GetCPUDescriptorHandleForHeapStart().ptr;
        let make = |slot: u32, format: DXGI_FORMAT, stride: u32, first: u32, elements: u32| {
            let raw = format == DXGI_FORMAT_R32_TYPELESS;
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: u64::from(first),
                        NumElements: elements,
                        StructureByteStride: stride,
                        Flags: if raw { D3D12_BUFFER_SRV_FLAG_RAW } else { D3D12_BUFFER_SRV_FLAG_NONE },
                    },
                },
            };
            let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start + slot as usize * step };
            d.CreateShaderResourceView(data, Some(&desc), at);
        };
        make(RAW, DXGI_FORMAT_R32_TYPELESS, 0, 0, dwords);
        make(STRUCTURED, DXGI_FORMAT_UNKNOWN, 16, 0, dwords / 4);
        make(TYPED, DXGI_FORMAT_R32G32B32A32_UINT, 0, 0, dwords / 4);
        for (slot, n) in (EDGE..).zip(EDGES) {
            make(slot, DXGI_FORMAT_R32_TYPELESS, 0, EDGES_AT, n);
        }
        heap
    }
}

/// Every program of the bench is a valid module (by `dxil.dll`, where there is one), and each
/// form another program. No device is made.
#[test]
fn alinha_os_modulos_sao_validos() {
    if let Err(why) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
        assert!(std::env::var_os("LARP_REQUIRE_DXIL").is_none_or(|v| v != "1"), "no validator: {why}");
        eprintln!("SEM dxil.dll ({why}): os modulos sao feitos, nao validados");
    }
    for load in LOADS {
        let made: Vec<Vec<u8>> = FORMS.iter().map(|&f| timed_shader(load, f)).collect();
        for (i, a) in made.iter().enumerate() {
            assert!(!made[..i].contains(a), "{load:?}: {:?} is another form's program", FORMS[i]);
        }
    }
    for shape in SHAPES {
        // (`D` unlike `R4`: the pass put these reads behind a test)
        let made: Vec<Vec<u8>> = EDGE_FORMS.iter().map(|&f| edge_shader(f, shape)).collect();
        for (i, a) in made.iter().enumerate() {
            assert!(!made[..i].contains(a), "{shape:?}: {:?} is another form's program", EDGE_FORMS[i]);
        }
        // Some view ends after each of the read's dwords but the last.
        for inside in 1..shape.0 {
            let ends_there = |n: u32| (0..GROUP).step_by(4).any(|t| edge_dword(t, shape, 0) == Some(n - inside));
            assert!(EDGES.into_iter().any(ends_there), "{shape:?}: no view ends {inside} dwords into a read");
        }
    }
}

/// The table: see the top of the file.
#[test]
#[ignore = "requires D3D12 and the card to itself; no title"]
fn alinha_na_placa() {
    let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut bench = Bench::new();
    let adapter = bench.adapter();
    eprintln!("placa: {adapter}");
    // (The system's default adapter: on a laptop it can be the processor's.)
    assert!(adapter.contains("NVIDIA"), "the default adapter is {adapter}, not the card asked about");

    let mut random = Random(0x0028_1222);
    // (One row more than the records: the last of them moved by a shift stays inside.)
    let words: Vec<u32> = (0..RECORDS * 16 + 4).map(|_| random.draw()).collect();
    let data = bench.upload(&words);
    bench.heap = views(&bench, &data, words.len() as u32);

    // Across the end of a view, dword by dword: the data inside it, 0 outside.
    let word = |shift: u32| shift << (SHIFT_IN_WORD_AT - 2);
    let mut edge_alike = true;
    for shape in SHAPES {
        let mut today: Vec<u32> = Vec::new();
        for form in EDGE_FORMS {
            let pso = bench.pipeline(&edge_shader(form, shape));
            let (mut got, mut want): (Vec<u32>, Vec<u32>) = (Vec::new(), Vec::new());
            // (0 first: what the forms that need it put out is held against the start of `today`)
            for &shift in &SHIFTS[..if form.needs_no_shift() { 1 } else { SHIFTS.len() }] {
                for (slot, n) in (EDGE..).zip(EDGES) {
                    bench.set_count([0, word(shift), slot, 0]);
                    got.extend(bench.outputs(&pso, &data, 1));
                    want.extend((0..GROUP).map(|t| {
                        edge_dword(t, shape, shift).filter(|&at| at < n).map_or(0, |at| words[(EDGES_AT + at) as usize])
                    }));
                }
            }
            if form == EDGE_FORMS[0] {
                today.clone_from(&got);
            }
            let unlike = |other: &[u32]| got.iter().zip(other).filter(|(a, b)| a != b).count();
            let (changed, wrong) = (unlike(&today), unlike(&want));
            edge_alike &= changed == 0;
            let ((dwords, align), all) = (shape, got.len());
            eprintln!("borda, {dwords} dwords em {align}, {form:?}: {changed} de {all} diferentes da forma de hoje, {wrong} do esperado");
        }
    }
    eprintln!(
        "borda: {}",
        if edge_alike { "igual em todas as formas" } else { "DIFERENTE da forma de hoje: LARP_RAW_ALIGN tem de ficar desligada" }
    );

    let mut csv = String::from(
        "placa,carga,deslocamento,forma,passadas,amostras,mediana_ms,p10_ms,p90_ms,\
         vezes_r4,vezes_r4_p10,vezes_r4_p90,saidas_diferentes,borda_igual\n",
    );
    for load in LOADS {
        let groups = load.groups();
        let made: Vec<ID3D12PipelineState> = FORMS.iter().map(|&f| bench.pipeline(&timed_shader(load, f))).collect();
        for shift in [0u32, 4] {
            let mut names: Vec<String> = Vec::new();
            let mut psos: Vec<ID3D12PipelineState> = Vec::new();
            for (form, pso) in FORMS.iter().zip(&made) {
                if shift == 0 || !form.needs_no_shift() {
                    names.push(format!("{form:?}"));
                    psos.push(pso.clone());
                }
            }
            names.push(AGAIN.to_owned());
            psos.push(made[0].clone());
            assert!(psos.len() <= TIMED, "more programs than a round has timestamps for");

            let set = |passes: u32| bench.set_count([passes, word(shift), 0, 0]);
            let time = |order: &[usize]| {
                let ms = bench.round(&psos, order, &data, groups);
                assert!(slowest(&ms) < MOST_MS, "a dispatch took {:.0} ms", slowest(&ms));
                ms
            };
            let in_order: Vec<usize> = (0..psos.len()).collect();
            // The passes that make the slowest form take the target: from few, by fours, then in
            // proportion (three times: the card's clock rises over the first ones).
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
            let want = bench.outputs(&psos[0], &data, groups);
            assert!(want.iter().any(|&x| x != 0), "nothing was read");
            let unlike: Vec<usize> = psos
                .iter()
                .map(|pso| bench.outputs(pso, &data, groups).iter().zip(&want).filter(|(a, b)| a != b).count())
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
            eprintln!("\n{}, deslocamento {shift}: {groups} grupos de {GROUP}, {passes} passadas de 4 linhas", load.name());
            eprintln!(
                "{:<5} {:>9} {:>9} {:>9} {:>10} {:>13} {:>9}",
                "", "med ms", "p10", "p90", "vezes R4", "p10-p90", "saidas!="
            );
            for (i, name) in names.iter().enumerate() {
                // Against `R4` in the same round, so a clock that moves between rounds goes out.
                let gains: Vec<f64> = times[0].iter().zip(&times[i]).map(|(r4, ms)| r4 / ms.max(1.0e-9)).collect();
                let [median, low, high] = [0.5, 0.1, 0.9].map(|q| at_share(&times[i], q));
                let [gain, gain_low, gain_high] = [0.5, 0.1, 0.9].map(|q| at_share(&gains, q));
                let (spread, differing) = (format!("{gain_low:.2}-{gain_high:.2}"), unlike[i]);
                eprintln!("{name:<5} {median:>9.3} {low:>9.3} {high:>9.3} {gain:>10.3} {spread:>13} {differing:>9}");
                writeln!(
                    csv,
                    "{},{},{shift},{name},{passes},{ROUNDS},{median:.6},{low:.6},{high:.6},\
                     {gain:.4},{gain_low:.4},{gain_high:.4},{differing},{edge_alike}",
                    adapter.replace(',', " "),
                    load.name()
                )
                .expect("a string");
            }
            // (after each load, so that a run cut short keeps what it has)
            if let Some(path) = std::env::var_os("S28_BANCADA") {
                std::fs::write(&path, &csv).expect("S28_BANCADA");
            }
        }
    }
}
