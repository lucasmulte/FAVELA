//! FAVELA s27-shader (22/12): what the zero guard of `v_mul_legacy_f32` costs on the card.
//!
//! The console's product gives +0 when either factor is 0, whatever the other is; the
//! translation says so with two compares, an `or` and a `select` around the `fmul`
//! (`Lower::legacy_mul`). This measures that form against others, with GPU timestamps, and
//! counts where each of the others gives another dword than it:
//!
//! - `H`: today's form.
//! - `P`: the plain product, the floor (inexact: an infinity or no number times 0, the zero's sign).
//! - `Z`: the product plus +0.0 (inexact: an infinity or no number times 0).
//! - `M`: each factor replaced by 0 where the other is 0, then the product: the shape some
//!   compilers know as the DX9 multiply (inexact: the zero's sign).
//! - `M0`: `M` plus +0.0.
//! - `U`: one compare, for a second factor known not to be 0 (exact there only).
//! - `A`: the product, then one compare of the product with 0 (`fcmp one`) and a `select` of the
//!   product or +0: `LARP_ZERO_RULE_ONCE`'s `depois` (inexact: a no-number factor with the other not 0
//!   gives +0 where `H` carries it on, and the zero's sign of an underflow; both count under
//!   "outra" and "sinal do zero" against `H`).
//!
//! The modules are built here, not translated, and written with no clean-up pass
//! (`with_shader_opt(0)`), so each form reaches the driver as spelled. No float operation has
//! a fast-math flag, as in the translation for NVIDIA. Four loads:
//!
//! - `latencia`: one chain, each product waits for the one before; few groups, so that a core
//!   has few waves to go to meanwhile.
//! - `vazao`: eight independent chains, the card full.
//! - `soma`: `vazao`, each product then added to a value of the thread's (`v_mad_legacy_f32` as
//!   `Lower::legacy_mad` writes it: the product in its form, then an `fadd`).
//! - `luz`: a colour by a legacy scalar, then a multiply-add, the card full.
//!
//! In the first three, every product takes a factor of its own, made with one `xor` of a value
//! read from a buffer and bits of the loop's counter: a factor that stayed the same over the
//! loop would have its compare moved out of it. That `xor` is in every form alike, so the
//! ratio to `P` is of product and factor together (it understates the guard's), and the
//! difference to `P` is the guard's alone.
//!
//! `P` is timed twice in every round, the second time as [`AGAIN`]: the same program, so what
//! the table shows between the two is the measurement's own error (the clock that moves within
//! a round included), and a form nearer to `P` than that is not told from it.
//!
//! Run (nothing else on the card):
//! `cargo test -p larp-shader --release guarda_na_placa -- --ignored --nocapture --test-threads=1`,
//! with `S27_BANCADA=<file.csv>` to keep the table, and every sample in `<file.csv>.amostras.csv`.
//! Not among `crate::sources()`. (Its card, its loop's count and its table of times serve
//! `align_bench` and `rows_bench` too.)
//! GPL-3.0-or-later (see LICENSE).

use std::cell::{Cell, RefCell};
use std::fmt::Write as _;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

use super::bitcode::{Attr, Bin, Cast, Term, V, pred};
use super::buffer_tests::gpu::{buffer, device};
use super::host::{GPU_TEST_LOCK, Host};
use super::shader::Shader;
use super::{HostShader, validator, with_shader_opt};
use crate::native::HwStage;

/// Root view slots: what the threads read, what they write, the loop's count.
pub(super) const DATA: u8 = 0;
const OUT: u8 = 1;
pub(super) const COUNT: u8 = 2;

/// Threads in a group.
pub(super) const GROUP: u32 = 64;
/// Records of the timed loads' input; a thread takes the one of its number modulo this.
const RECORDS: u32 = 4096;
/// Groups of the largest dispatch.
pub(super) const MOST_GROUPS: u32 = 16384;
/// Dwords in a record: 8 chain starts, 8 factors, then the light's 12 (and 4 unused).
const RECORD: u32 = 32;
const LIGHT_AT: u32 = 16;

/// What the slowest form's dispatch is made to take, in ms. A round (a warm-up and one
/// dispatch of each program) is one submission, so at most nine times this.
pub(super) const TARGET_MS: f64 = 20.0;
/// No dispatch may come near the 2 s after which the system resets the card.
pub(super) const MOST_MS: f64 = 200.0;
/// Timed rounds.
pub(super) const ROUNDS: usize = 21;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    H,
    P,
    Z,
    M,
    M0,
    U,
    A,
}

const FORMS: [Form; 7] = [Form::H, Form::P, Form::Z, Form::M, Form::M0, Form::U, Form::A];
/// Positions in [`FORMS`].
const AT_H: usize = 0;
const AT_P: usize = 1;
/// What is timed in a round: each form, then `P` again (the control).
pub(super) const TIMED: usize = FORMS.len() + 1;
const AGAIN: &str = "P'";

/// The name of the timed program at `i`, and the form it is.
fn timed(i: usize) -> (String, usize) {
    if i < FORMS.len() { (format!("{:?}", FORMS[i]), i) } else { (AGAIN.to_owned(), AT_P) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Load {
    Latency,
    Throughput,
    Sum,
    Light,
}

const LOADS: [Load; 4] = [Load::Latency, Load::Throughput, Load::Sum, Load::Light];

impl Load {
    fn name(self) -> &'static str {
        match self {
            Load::Latency => "latencia",
            Load::Throughput => "vazao",
            Load::Sum => "soma",
            Load::Light => "luz",
        }
    }

    /// Legacy products of a thread in one pass of the loop.
    fn products(self) -> u32 {
        match self {
            Load::Latency | Load::Throughput | Load::Sum => 32,
            Load::Light => 12,
        }
    }

    fn groups(self) -> u32 {
        match self {
            // 128 waves of 32 lanes: fewer than the card has warp schedulers.
            Load::Latency => 64,
            // Many times what the card holds at once, so that the end of the dispatch, with
            // cores already idle, is a small part of it.
            Load::Throughput | Load::Sum | Load::Light => MOST_GROUPS,
        }
    }
}

/// The legacy product of `a` and `f` in block `b`, spelled as `form`. `U` takes `f` for the
/// factor that cannot be 0.
fn product(s: &mut Shader, b: usize, form: Form, a: V, f: V) -> V {
    let zero = s.m.f32(0);
    match form {
        Form::P => s.m.bin(b, Bin::Mul, a, f),
        Form::Z => {
            let m = s.m.bin(b, Bin::Mul, a, f);
            s.m.bin(b, Bin::Add, m, zero)
        }
        // (The order of `Lower::legacy_mul`: the product, the two compares, `or`, `select`.)
        Form::H => {
            let m = s.m.bin(b, Bin::Mul, a, f);
            let az = s.m.cmp(b, pred::OEQ, a, zero);
            let fz = s.m.cmp(b, pred::OEQ, f, zero);
            let z = s.m.bin(b, Bin::Or, az, fz);
            s.m.select(b, z, zero, m)
        }
        Form::M | Form::M0 => {
            let fz = s.m.cmp(b, pred::OEQ, f, zero);
            let a1 = s.m.select(b, fz, zero, a);
            let az = s.m.cmp(b, pred::OEQ, a, zero);
            let f1 = s.m.select(b, az, zero, f);
            let m = s.m.bin(b, Bin::Mul, a1, f1);
            if form == Form::M0 { s.m.bin(b, Bin::Add, m, zero) } else { m }
        }
        Form::U => {
            let m = s.m.bin(b, Bin::Mul, a, f);
            let az = s.m.cmp(b, pred::OEQ, a, zero);
            s.m.select(b, az, zero, m)
        }
        // (As `bitcode::zero_rule` writes it with `depois`.)
        Form::A => {
            let m = s.m.bin(b, Bin::Mul, a, f);
            let kept = s.m.cmp(b, pred::ONE, m, zero);
            s.m.select(b, kept, m, zero)
        }
    }
}

/// A compute shader of groups of [`GROUP`] threads, and the thread's number.
pub(super) fn begin() -> (Shader, V) {
    let mut s = Shader::new(false);
    s.threads = Some([GROUP, 1, 1]);
    let (e, x, i32t) = (s.entry, s.m.i32(0), s.t.i32);
    let id = s.op(e, "threadId.i32", Attr::ReadNone, i32t, 93, &[x]);
    (s, id)
}

/// `n` dwords (at most 4) of raw buffer `from` at byte `base` plus `4 * first`.
pub(super) fn read(s: &mut Shader, from: V, base: V, first: u32, n: u32) -> Vec<V> {
    let e = s.entry;
    let k = s.m.i32(4 * first);
    let at = s.m.bin(e, Bin::Add, base, k);
    let r = s.raw_buffer_load_i32(e, from, at, (1u8 << n) - 1, 4, true);
    (0..n).map(|i| s.m.extract(e, r, i)).collect()
}

fn as_float(s: &mut Shader, b: usize, x: V) -> V {
    let ty = s.t.f32;
    s.m.cast(b, Cast::Bitcast, x, ty)
}

fn as_int(s: &mut Shader, b: usize, x: V) -> V {
    let ty = s.t.i32;
    s.m.cast(b, Cast::Bitcast, x, ty)
}

/// Writes dword `x` at the thread's place in the output, ends the program in block `b` and
/// gives its container, checked by `dxil.dll` where there is one.
pub(super) fn finish(mut s: Shader, b: usize, id: V, x: V) -> Vec<u8> {
    let out = s.root_uav_handle(OUT);
    let (i32t, void) = (s.t.i32, s.t.void);
    let two = s.m.i32(2);
    let at = s.m.bin(b, Bin::Shl, id, two);
    let (iu, mask, align) = (s.m.undef(i32t), s.m.i8(1), s.m.i32(4));
    let args = [out, at, iu, x, iu, iu, iu, mask, align];
    s.op(b, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &args);
    s.m.terminate(b, Term::Ret);
    let dxil = with_shader_opt(0, || s.finish());
    if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
        let mut copy = dxil.clone();
        v.validate(&mut copy).expect("DXIL validation failed");
    }
    dxil
}

/// One product a thread, of the two dwords at eight times its number.
fn check_shader(form: Form) -> Vec<u8> {
    let (mut s, id) = begin();
    let e = s.entry;
    let data = s.root_srv_handle(DATA);
    let three = s.m.i32(3);
    let base = s.m.bin(e, Bin::Shl, id, three);
    let pair = read(&mut s, data, base, 0, 2);
    let a = as_float(&mut s, e, pair[0]);
    let f = as_float(&mut s, e, pair[1]);
    let x = product(&mut s, e, form, a, f);
    let x = as_int(&mut s, e, x);
    finish(s, e, id, x)
}

/// The timed program: the products of `load` in a loop of as many passes as the count buffer
/// says.
fn timed_shader(load: Load, form: Form) -> Vec<u8> {
    let (mut s, id) = begin();
    let e = s.entry;
    let (i32t, f32t) = (s.t.i32, s.t.f32);
    let data = s.root_srv_handle(DATA);
    let count = s.root_srv_handle(COUNT);
    // (Made here, in the entry block, though the last block uses it.)
    s.root_uav_handle(OUT);
    let zero = s.m.i32(0);
    let passes = read(&mut s, count, zero, 0, 1)[0];
    let (last, bytes) = (s.m.i32(RECORDS - 1), s.m.i32(4 * RECORD));
    let record = s.m.bin(e, Bin::And, id, last);
    let base = s.m.bin(e, Bin::Mul, record, bytes);

    // What the loop carries from pass to pass, and what it only reads.
    let mut carried: Vec<V> = Vec::new();
    let mut fixed: Vec<V> = Vec::new();
    match load {
        Load::Latency | Load::Throughput | Load::Sum => {
            let mut starts = read(&mut s, data, base, 0, 4);
            if load != Load::Latency {
                starts.extend(read(&mut s, data, base, 4, 4));
            } else {
                starts.truncate(1);
            }
            for x in starts {
                carried.push(as_float(&mut s, e, x));
            }
            // (Kept as integers: the factors are made of them.)
            fixed.extend(read(&mut s, data, base, 8, 4));
            fixed.extend(read(&mut s, data, base, 12, 4));
        }
        Load::Light => {
            for x in read(&mut s, data, base, LIGHT_AT, 4) {
                carried.push(as_float(&mut s, e, x));
            }
            for first in [4, 8] {
                for x in read(&mut s, data, base, LIGHT_AT + first, 4) {
                    fixed.push(as_float(&mut s, e, x));
                }
            }
        }
    }
    let (body, after) = (s.m.new_block(), s.m.new_block());
    s.m.terminate(e, Term::Br(body));
    let pass = s.m.phi(body, i32t);
    let phis: Vec<V> = carried.iter().map(|_| s.m.phi(body, f32t)).collect();
    let mut now = phis.clone();

    match load {
        Load::Latency | Load::Throughput | Load::Sum => {
            // Nine bits that go through all their values over the passes, and the top eight.
            let (golden, shift, one) = (s.m.i32(0x9E37_79B1), s.m.i32(23), s.m.i32(1));
            let t = s.m.bin(body, Bin::Mul, pass, golden);
            let t9 = s.m.bin(body, Bin::LShr, t, shift);
            let t8 = s.m.bin(body, Bin::LShr, t9, one);
            // Factor `j` in step `u`: even ones a little over 1, odd ones a little under, so
            // that a chain stays near where it starts however long the loop is ([`records`]).
            let factor = |s: &mut Shader, j: usize, u: usize| -> V {
                let step = [0u32, 0x05A, 0x0A7, 0x1C3][u];
                let (bits, step) = if j % 2 == 0 { (t8, step & 0xFF) } else { (t9, step) };
                let step = s.m.i32(step);
                let mix = s.m.bin(body, Bin::Xor, bits, step);
                let f = s.m.bin(body, Bin::Xor, fixed[j], mix);
                as_float(s, body, f)
            };
            if load == Load::Latency {
                // (32 products a pass, as in the other: the loop's own instructions, and a
                // driver that unrolls it in one form only, count for little.)
                for u in 0..4 {
                    for j in 0..8 {
                        let f = factor(&mut s, j, u);
                        now[0] = product(&mut s, body, form, now[0], f);
                    }
                }
            } else {
                let addend = as_float(&mut s, body, fixed[0]);
                for u in 0..4 {
                    for (c, x) in now.iter_mut().enumerate() {
                        let f = factor(&mut s, (c + u) % 8, u);
                        *x = product(&mut s, body, form, *x, f);
                        if load == Load::Sum {
                            // (added in one step and taken away in the next: the chain stays
                            // near where it starts)
                            let add = s.m.bin(body, if u % 2 == 0 { Bin::Add } else { Bin::Sub }, *x, addend);
                            *x = add;
                        }
                    }
                }
            }
        }
        // colour = (colour * scalar) * k + albedo; scalar = lit * m + n
        Load::Light => {
            let fmad = |s: &mut Shader, a: V, b: V, c: V| -> V {
                s.op(body, "tertiary.f32", Attr::ReadNone, f32t, 46, &[a, b, c])
            };
            for _ in 0..4 {
                let scalar = now[3];
                let mut lit = [scalar; 3];
                for c in 0..3 {
                    lit[c] = product(&mut s, body, form, now[c], scalar);
                    now[c] = fmad(&mut s, lit[c], fixed[3 + c], fixed[c]);
                }
                now[3] = fmad(&mut s, lit[0], fixed[6], fixed[7]);
            }
        }
    }

    let one = s.m.i32(1);
    let next = s.m.bin(body, Bin::Add, pass, one);
    let more = s.m.cmp(body, pred::IULT, next, passes);
    s.m.terminate(body, Term::CondBr(more, body, after));
    s.m.set_phi(pass, vec![(zero, e), (next, body)]);
    for ((&phi, &first), &again) in phis.iter().zip(&carried).zip(&now) {
        s.m.set_phi(phi, vec![(first, e), (again, body)]);
    }
    // Every chain is in what is written, so none can be left out.
    let mut x = as_int(&mut s, after, now[0]);
    for &v in &now[1..] {
        let v = as_int(&mut s, after, v);
        x = s.m.bin(after, Bin::Xor, x, v);
    }
    finish(s, after, id, x)
}

/// The description the root signature is made by.
fn host_shader() -> HostShader {
    HostShader {
        stage: HwStage::Cs,
        dxil: Vec::new(),
        user_data: Vec::new(),
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: vec![DATA, COUNT],
        root_uavs: vec![OUT],
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        promoted_cbvs: Vec::new(),
        list_block: Vec::new(),
    }
}

/// A fixed sequence of numbers (xorshift): every run has the same input and orders.
pub(super) struct Random(pub(super) u32);

impl Random {
    pub(super) fn draw(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    /// A float from `low` up to `high`, as its dword.
    fn between(&mut self, low: f32, high: f32) -> u32 {
        let t = (self.draw() >> 8) as f32 / (1u32 << 24) as f32;
        (low + (high - low) * t).to_bits()
    }
}

/// The timed loads' input. The factors of the chains are within 2^-14 of 1 (over it by up to
/// 255 steps of 2^-23, under it by up to 512 of 2^-24: the two means cancel); the light's
/// colours stay between 0 and 1.5 and its scalar between 0.5 and 1. So nothing gets near an
/// infinity, a denormal or 0, and every form gives the same dwords.
fn records() -> Vec<u32> {
    let mut r = Random(0x2712_2026);
    let mut out = Vec::with_capacity((RECORDS * RECORD) as usize);
    for _ in 0..RECORDS {
        for _ in 0..8 {
            out.push(r.between(1.0, 2.0));
        }
        for j in 0..8 {
            let bits = r.draw() >> 16;
            out.push(if j % 2 == 0 { 0x3F80_0000 | (bits & 0xFF) } else { 0x3F7F_FE00 | (bits & 0x1FF) });
        }
        for _ in 0..3 {
            out.push(r.between(0.25, 1.0)); // the colour
        }
        out.push(r.between(0.5, 1.0)); // the scalar
        for _ in 0..3 {
            out.push(r.between(0.25, 0.75)); // albedo
        }
        for _ in 0..3 {
            out.push(r.between(0.25, 0.5)); // k
        }
        out.push(r.between(-0.25, -0.125)); // m
        out.push(r.between(0.9, 1.0)); // n
        out.extend([0; 4]);
    }
    out
}

/// The values whose every pair is multiplied by the check: zeros; infinities; no numbers,
/// quiet and signalling; denormals; the least and the greatest normals; 1 and 0.5; 2 and pi;
/// 255 and 1e-5; 1e-30 and 1e30; each of both signs.
const HARD: [u32; 34] = [
    0x0000_0000, 0x8000_0000, 0x7F80_0000, 0xFF80_0000, 0x7FC0_0000, 0xFFC0_0000, 0x7F80_0001, 0xFFA0_1234,
    0x0000_0001, 0x8000_0001, 0x0040_0000, 0x8040_0000, 0x007F_FFFF, 0x807F_FFFF, 0x0080_0000, 0x8080_0000,
    0x7F7F_FFFF, 0xFF7F_FFFF, 0x3F80_0000, 0xBF80_0000, 0x3F00_0000, 0xBF00_0000, 0x4000_0000, 0xC000_0000,
    0x4049_0FDB, 0xC049_0FDB, 0x437F_0000, 0xC37F_0000, 0x3727_C5AC, 0xB727_C5AC, 0x0DA2_4260, 0x8DA2_4260,
    0x7149_F2CA, 0xF149_F2CA,
];

/// How a form's dwords differ from `H`'s.
#[derive(Debug, Clone, Copy, Default)]
struct Differences {
    /// Both zeros, of the two signs.
    zero_sign: usize,
    /// Both no number, of other bits.
    nan_bits: usize,
    /// Anything else.
    other: usize,
}

impl Differences {
    fn add(&mut self, got: u32, want: u32) {
        if got == want {
            return;
        }
        if (got | want) & 0x7FFF_FFFF == 0 {
            self.zero_sign += 1;
        } else if f32::from_bits(got).is_nan() && f32::from_bits(want).is_nan() {
            self.nan_bits += 1;
        } else {
            self.other += 1;
        }
    }
}

pub(super) struct Bench {
    pub(super) host: Host,
    queue: ID3D12CommandQueue,
    frequency: f64,
    fence: ID3D12Fence,
    submitted: Cell<u64>,
    root: ID3D12RootSignature,
    pub(super) heap: ID3D12DescriptorHeap,
    queries: ID3D12QueryHeap,
    stamps: ID3D12Resource,
    /// The loop's count, in the card's memory ([`Bench::set_passes`]).
    count: RefCell<ID3D12Resource>,
    out: ID3D12Resource,
    back: ID3D12Resource,
}

/// Bytes of the output: a dword for each thread of the largest dispatch.
const OUT_BYTES: u64 = 4 * MOST_GROUPS as u64 * GROUP as u64;
/// Two timestamps a timed program.
const STAMPS: u32 = 2 * TIMED as u32;

/// Writes `words` at the start of the upload buffer `to`.
fn write(to: &ID3D12Resource, words: &[u32]) {
    // SAFETY: an upload buffer of at least that many dwords.
    unsafe {
        let mut p = std::ptr::null_mut();
        to.Map(0, None, Some(&mut p)).expect("Map");
        std::ptr::copy_nonoverlapping(words.as_ptr(), p.cast::<u32>(), words.len());
        to.Unmap(0, None);
    }
}

/// What the dispatches before wrote to `r` is done and seen before what follows.
fn wait_for_writes(list: &ID3D12GraphicsCommandList, r: &ID3D12Resource) {
    let barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                // SAFETY: a borrowed pointer the barrier never releases.
                pResource: unsafe { std::mem::transmute_copy(r) },
            }),
        },
    };
    // SAFETY: a live list and a barrier on a live resource.
    unsafe { list.ResourceBarrier(&[barrier]) };
}

impl Bench {
    pub(super) fn new() -> Self {
        Self::on(device(false).expect("a hardware SM 6.6 device"))
    }

    pub(super) fn on(host: Host) -> Self {
        // (One root signature for every shader here: they read and write the same slots.)
        let root = host
            .root_signature_for(&[(&host_shader(), D3D12_SHADER_VISIBILITY_ALL)])
            .expect("root signature");
        let d = host.device.clone();
        // SAFETY: D3D12 calls with valid descriptions and out pointers.
        unsafe {
            let queue: ID3D12CommandQueue = d
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    ..Default::default()
                })
                .expect("CreateCommandQueue");
            let frequency = queue.GetTimestampFrequency().expect("GetTimestampFrequency") as f64;
            let fence: ID3D12Fence = d.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("CreateFence");
            let heap: ID3D12DescriptorHeap = d
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 1,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .expect("CreateDescriptorHeap");
            let mut queries: Option<ID3D12QueryHeap> = None;
            d.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: STAMPS, NodeMask: 0 },
                &mut queries,
            )
            .expect("CreateQueryHeap");
            let stamps = buffer(&d, 8 * u64::from(STAMPS), D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let count = buffer(&d, 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            // (A buffer goes from the common state to the one a list first uses it in, and
            // back when the list ends: no transition is needed between the lists here.)
            let out = buffer(&d, OUT_BYTES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            let back = buffer(&d, OUT_BYTES, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            Bench {
                host,
                queue,
                frequency,
                fence,
                submitted: Cell::new(0),
                root,
                heap,
                queries: queries.expect("a query heap"),
                stamps,
                count: RefCell::new(count),
                out,
                back,
            }
        }
    }

    /// The card's name.
    pub(super) fn adapter(&self) -> String {
        // SAFETY: plain DXGI calls.
        let desc = unsafe {
            CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
                .and_then(|f| f.EnumAdapterByLuid::<IDXGIAdapter1>(self.host.device.GetAdapterLuid()))
                .and_then(|a| a.GetDesc1())
        };
        match desc {
            Ok(d) => String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_owned(),
            Err(_) => "?".to_owned(),
        }
    }

    pub(super) fn pipeline(&self, dxil: &[u8]) -> ID3D12PipelineState {
        self.host.compute_pipeline_with(&self.root, dxil).expect("compute pipeline")
    }

    /// Records a list, runs it and waits for its end.
    fn submit(&self, record: impl FnOnce(&ID3D12GraphicsCommandList)) {
        let d = &self.host.device;
        // SAFETY: live objects; what the list uses outlives the wait below.
        unsafe {
            let alloc: ID3D12CommandAllocator =
                d.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("CreateCommandAllocator");
            let list: ID3D12GraphicsCommandList =
                d.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).expect("CreateCommandList");
            record(&list);
            list.Close().expect("Close");
            self.queue.ExecuteCommandLists(&[Some(list.cast().expect("a command list"))]);
            let mark = self.submitted.get() + 1;
            self.submitted.set(mark);
            self.queue.Signal(&self.fence, mark).expect("Signal");
            let start = std::time::Instant::now();
            while self.fence.GetCompletedValue() < mark {
                d.GetDeviceRemovedReason().expect("device removed");
                assert!(start.elapsed().as_secs() < 60, "the dispatches did not complete");
                std::thread::yield_now();
            }
            // (A removed device completes every fence.)
            d.GetDeviceRemovedReason().expect("device removed");
        }
    }

    /// `words` in the card's memory.
    pub(super) fn upload(&self, words: &[u32]) -> ID3D12Resource {
        self.upload_at(words, 0, 4 * words.len() as u64)
    }

    /// `words` in the card's memory, at byte `at` of a buffer of `all` bytes, the others 0 (as a
    /// buffer made so begins).
    pub(super) fn upload_at(&self, words: &[u32], at: u64, all: u64) -> ID3D12Resource {
        let bytes = 4 * words.len() as u64;
        assert!(at + bytes <= all);
        let from = buffer(&self.host.device, bytes, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
        write(&from, words);
        let to = buffer(&self.host.device, all, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
        // SAFETY: a live list; both buffers hold that many bytes there.
        self.submit(|list| unsafe { list.CopyBufferRegion(&to, at, &from, 0, bytes) });
        to
    }

    /// The passes of the loop, from the next dispatch on.
    fn set_passes(&self, passes: u32) {
        self.set_count([passes; 4]);
    }

    /// What the count buffer holds, the passes first, from the next dispatch on. (In the card's
    /// memory: every thread reads it, and from an upload buffer each read would go over the bus.)
    pub(super) fn set_count(&self, words: [u32; 4]) {
        let made = self.upload(&words);
        // (The one before is let go here: `submit` waited for every list that used it.)
        *self.count.borrow_mut() = made;
    }

    /// The root state of every dispatch.
    fn bind(&self, list: &ID3D12GraphicsCommandList, data: &ID3D12Resource) {
        // SAFETY: a live list; the parameters are the root signature's: the constant (which
        // no shader here reads), then the views by slot.
        unsafe {
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetComputeRoot32BitConstant(0, 0, 0);
            list.SetComputeRootShaderResourceView(1 + u32::from(DATA), data.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(1 + u32::from(OUT), self.out.GetGPUVirtualAddress());
            list.SetComputeRootShaderResourceView(1 + u32::from(COUNT), self.count.borrow().GetGPUVirtualAddress());
        }
    }

    /// What the threads of one dispatch of `pso` write.
    pub(super) fn outputs(&self, pso: &ID3D12PipelineState, data: &ID3D12Resource, groups: u32) -> Vec<u32> {
        let n = (groups * GROUP) as usize;
        // SAFETY: a live list; the output holds a dword for each thread.
        self.submit(|list| unsafe {
            self.bind(list, data);
            list.SetPipelineState(pso);
            list.Dispatch(groups, 1, 1);
        });
        // SAFETY: as above, and the read-back buffer is as long.
        self.submit(|list| unsafe { list.CopyBufferRegion(&self.back, 0, &self.out, 0, 4 * n as u64) });
        // SAFETY: the buffer holds the dwords just copied.
        unsafe {
            let mut p = std::ptr::null_mut();
            self.back.Map(0, None, Some(&mut p)).expect("Map");
            let words = std::slice::from_raw_parts(p.cast::<u32>(), n).to_vec();
            self.back.Unmap(0, None);
            words
        }
    }

    /// One submission: the first of `order` untimed, then each of `order` between two
    /// timestamps. The milliseconds, by place in `psos`.
    pub(super) fn round(&self, psos: &[ID3D12PipelineState], order: &[usize], data: &ID3D12Resource, groups: u32) -> Vec<f64> {
        // SAFETY: a live list, queries within the heap, a read-back buffer that holds them.
        self.submit(|list| unsafe {
            self.bind(list, data);
            list.SetPipelineState(&psos[order[0]]);
            list.Dispatch(groups, 1, 1);
            wait_for_writes(list, &self.out);
            for (k, &f) in order.iter().enumerate() {
                let at = 2 * k as u32;
                list.SetPipelineState(&psos[f]);
                list.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, at);
                list.Dispatch(groups, 1, 1);
                wait_for_writes(list, &self.out);
                list.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, at + 1);
            }
            let n = 2 * order.len() as u32;
            list.ResolveQueryData(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, n, &self.stamps, 0);
        });
        let mut ms = vec![0.0; psos.len()];
        // SAFETY: the buffer holds the timestamps just resolved.
        unsafe {
            let mut p = std::ptr::null_mut();
            self.stamps.Map(0, None, Some(&mut p)).expect("Map");
            let ticks = std::slice::from_raw_parts(p.cast::<u64>(), 2 * order.len());
            for (k, &f) in order.iter().enumerate() {
                let (from, to) = (ticks[2 * k], ticks[2 * k + 1]);
                assert!(from != 0 && to > from, "timestamps {from} and {to}");
                ms[f] = (to - from) as f64 * 1000.0 / self.frequency;
            }
            self.stamps.Unmap(0, None);
        }
        ms
    }
}

/// The value at `share` (0 to 1) of `values` in order, the nearest one.
pub(super) fn at_share(values: &[f64], share: f64) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * share).round() as usize]
}

pub(super) fn slowest(ms: &[f64]) -> f64 {
    ms.iter().copied().fold(0.0, f64::max)
}

/// Each form's differences from `H` over the pairs of [`HARD`] (for `U`, over those whose
/// second factor the card cannot take for 0), then `U`'s over the pairs left out.
fn check_forms(bench: &Bench) -> (Vec<Differences>, Differences) {
    let mut pairs: Vec<[u32; 2]> = Vec::new();
    for a in HARD {
        for f in HARD {
            pairs.push([a, f]);
        }
    }
    let real = pairs.len();
    pairs.resize(real.next_multiple_of(GROUP as usize), [0x3F80_0000; 2]);
    let data = bench.upload(&pairs.concat());
    let groups = pairs.len() as u32 / GROUP;
    let got: Vec<Vec<u32>> = FORMS
        .iter()
        .map(|&form| bench.outputs(&bench.pipeline(&check_shader(form)), &data, groups))
        .collect();

    // `H` is what it is taken for, or the counts say nothing: +0 for a zero factor, the
    // product where nothing is special.
    let normal = |x: f32| x.is_normal() && x.abs() > 1.0e-37;
    for (&[a, f], &h) in pairs[..real].iter().zip(&got[AT_H]) {
        if a & 0x7FFF_FFFF == 0 || f & 0x7FFF_FFFF == 0 {
            assert_eq!(h, 0, "H of {a:#010x} and {f:#010x}");
        }
        let (x, y) = (f32::from_bits(a), f32::from_bits(f));
        if normal(x) && normal(y) && normal(x * y) {
            assert_eq!(h, (x * y).to_bits(), "H of {a:#010x} and {f:#010x}");
        }
    }
    let mut inside = vec![Differences::default(); FORMS.len()];
    let mut outside = Differences::default();
    for (i, form) in FORMS.iter().enumerate() {
        for k in 0..real {
            let not_zero = pairs[k][1] & 0x7F80_0000 != 0;
            let into = if *form == Form::U && !not_zero { &mut outside } else { &mut inside[i] };
            into.add(got[i][k], got[AT_H][k]);
        }
    }
    eprintln!("{real} pares de valores dificeis, contra H:");
    (inside, outside)
}

/// Every shader of the bench is a valid module (by `dxil.dll`, where there is one), and each
/// form another program. No device is made.
#[test]
fn guarda_os_modulos_sao_validos() {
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
    for form in FORMS {
        check_shader(form);
    }
}

/// The table: see the top of the file.
#[test]
#[ignore = "requires D3D12 and the card to itself; no title"]
fn guarda_na_placa() {
    let _one = GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bench = Bench::new();
    let adapter = bench.adapter();
    eprintln!("placa: {adapter}");
    // (The system's default adapter: on a laptop it can be the processor's.)
    assert!(adapter.contains("NVIDIA"), "the default adapter is {adapter}, not the card asked about");

    let (exact, outside) = check_forms(&bench);
    eprintln!("{:<4} {:>14} {:>14} {:>8}", "", "sinal do zero", "bits do NaN", "outra");
    for (form, d) in FORMS.iter().zip(&exact) {
        let note = if *form == Form::U { "  (2o fator nem zero nem denormal)" } else { "" };
        eprintln!("{:<4} {:>14} {:>14} {:>8}{note}", format!("{form:?}"), d.zero_sign, d.nan_bits, d.other);
    }
    eprintln!(
        "{:<4} {:>14} {:>14} {:>8}  (2o fator zero ou denormal: fora do dominio de U)",
        "U", outside.zero_sign, outside.nan_bits, outside.other
    );

    let mut csv = String::from(
        "placa,cenario,forma,grupos,passadas,mults_por_thread,amostras,mediana_ms,p10_ms,p90_ms,\
         ns_por_mult,ns_por_passo,ns_por_passo_acima_de_p,razao_p,razao_p_p10,razao_p_p90,\
         dif_sinal_zero,dif_bits_nan,dif_outra,saidas_diferentes\n",
    );
    let data = bench.upload(&records());
    let mut samples = String::from("cenario,rodada,posicao,forma,ms\n");
    let in_order: Vec<usize> = (0..TIMED).collect();
    let mut random = Random(0x0005_1290);
    for load in LOADS {
        let groups = load.groups();
        let mut psos: Vec<ID3D12PipelineState> =
            FORMS.iter().map(|&f| bench.pipeline(&timed_shader(load, f))).collect();
        psos.push(psos[AT_P].clone());

        // The passes that make the slowest form take the target: from few, by fours.
        let mut passes = 64u32;
        loop {
            bench.set_passes(passes);
            let ms = slowest(&bench.round(&psos, &in_order, &data, groups));
            assert!(ms < MOST_MS, "a dispatch took {ms:.0} ms");
            if ms >= TARGET_MS / 5.0 || passes >= 1 << 24 {
                break;
            }
            passes *= 4;
        }
        // (Three times: the card's clock rises over the first ones.)
        for _ in 0..3 {
            let ms = slowest(&bench.round(&psos, &in_order, &data, groups));
            assert!(ms < MOST_MS, "a dispatch took {ms:.0} ms");
            let scaled = f64::from(passes) * TARGET_MS / ms;
            passes = scaled.clamp(1.0, f64::from(1u32 << 26)) as u32;
            bench.set_passes(passes);
        }

        // The same work in every form: the same dwords out (no factor is ever 0).
        let want = bench.outputs(&psos[AT_H], &data, groups);
        assert!(want.iter().any(|&x| x != want[0]), "every thread wrote the same dword");
        if load == Load::Latency {
            let near = |x: u32| (0.01..100.0).contains(&f32::from_bits(x));
            assert!(want.iter().all(|&x| near(x)), "a chain left its range");
        }
        let unlike: Vec<usize> = psos
            .iter()
            .map(|pso| bench.outputs(pso, &data, groups).iter().zip(&want).filter(|(a, b)| a != b).count())
            .collect();

        let mut times: Vec<Vec<f64>> = vec![Vec::new(); TIMED];
        for round in 0..ROUNDS {
            let mut order = in_order.clone();
            for i in (1..order.len()).rev() {
                let k = random.draw() as usize % (i + 1);
                order.swap(i, k);
            }
            let ms = bench.round(&psos, &order, &data, groups);
            assert!(slowest(&ms) < MOST_MS, "a dispatch took {:.0} ms", slowest(&ms));
            for (place, &i) in order.iter().enumerate() {
                writeln!(samples, "{},{round},{place},{},{:.6}", load.name(), timed(i).0, ms[i]).expect("a string");
            }
            for (all, one) in times.iter_mut().zip(ms) {
                all.push(one);
            }
        }

        let products = f64::from(passes) * f64::from(load.products());
        let threads = f64::from(groups * GROUP);
        eprintln!(
            "\n{}: {groups} grupos de {GROUP}, {passes} passadas de {} mults, {ROUNDS} amostras",
            load.name(),
            load.products()
        );
        eprintln!(
            "{:<4} {:>9} {:>9} {:>9} {:>12} {:>9} {:>10} {:>8} {:>15} {:>9}",
            "", "med ms", "p10", "p90", "ns/mult", "ns/passo", "acima de P", "razao P", "p10-p90", "saidas!="
        );
        for i in 0..TIMED {
            let (name, form) = timed(i);
            // Against `P` in the same round, so a clock that moves between rounds goes out.
            let ratios: Vec<f64> = times[i].iter().zip(&times[AT_P]).map(|(a, p)| a / p.max(1.0e-9)).collect();
            let overs: Vec<f64> = times[i].iter().zip(&times[AT_P]).map(|(a, p)| a - p).collect();
            let [median, low, high] = [0.5, 0.1, 0.9].map(|q| at_share(&times[i], q));
            let [ratio, ratio_low, ratio_high] = [0.5, 0.1, 0.9].map(|q| at_share(&ratios, q));
            // `ns/mult`: over every product of every thread. `ns/passo`: over one thread's,
            // the time a thread sees from one product to the next.
            let step = median * 1.0e6 / products;
            let each = step / threads;
            let over = at_share(&overs, 0.5) * 1.0e6 / products;
            let spread = format!("{ratio_low:.3}-{ratio_high:.3}");
            let differing = unlike[i];
            eprintln!(
                "{name:<4} {median:>9.3} {low:>9.3} {high:>9.3} {each:>12.4e} {step:>9.4} {over:>10.4} \
                 {ratio:>8.3} {spread:>15} {differing:>9}"
            );
            let (card, load_name) = (adapter.replace(',', " "), load.name());
            let Differences { zero_sign, nan_bits, other } = exact[form];
            writeln!(
                csv,
                "{card},{load_name},{name},{groups},{passes},{products:.0},{ROUNDS},{median:.6},{low:.6},{high:.6},\
                 {each:.6e},{step:.6},{over:.6},{ratio:.4},{ratio_low:.4},{ratio_high:.4},\
                 {zero_sign},{nan_bits},{other},{differing}"
            )
            .expect("a string");
        }
        // (after each load, so that a run cut short keeps what it has)
        if let Some(path) = std::env::var_os("S27_BANCADA") {
            std::fs::write(&path, &csv).expect("S27_BANCADA");
            let mut beside = path.clone();
            beside.push(".amostras.csv");
            std::fs::write(&beside, &samples).expect("S27_BANCADA");
            eprintln!("\nCSV: {}", path.to_string_lossy());
        }
    }
}
