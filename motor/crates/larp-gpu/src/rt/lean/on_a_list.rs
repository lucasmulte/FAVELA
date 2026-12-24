// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente indice do RT (23/12/2026). Desenho e codigo nossos.

//! [`record`] and the old way's [`record_jobs`], whole, one beside the other, on the same updates
//! of the same structures:
//!
//! - on a list of no card's ([`Object`]), which writes down every call it gets and whose objects
//!   count who holds them: the calls, barriers among them, the records, what the list holds and
//!   the counts are the same, with memory for everything and without it for each thing;
//! - on a device of the test's own, Windows' software one or the card (both `--ignored`):
//!   structures are built, then updated the one way and the other, and what the device wrote is
//!   the same. With `LARP_D3D12_DEBUG=1` D3D12's debug layer finds nothing wrong with either. (One
//!   of them alone, then: the layer takes away every device made before it.)

use super::check::{Given, Kept, kept};
use super::tests::{some, standing};
use super::*;
use crate::rt::card_tests::buffer_on;
use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::AtomicU32;
use windows::core::{GUID, HRESULT, IUnknown_Vtbl};

// ---- the memory a test gives ----

/// What is asked for beside the buffers of [`take_rt_buffer`].
pub(in crate::rt) const TRANSFORMS: &str = "transforms";
pub(in crate::rt) const SIZES: &str = "compacted sizes";
/// And those.
const DECODED: &str = "ray tracing decoded inputs";
const SCRATCH: &str = "ray tracing scratch";

/// Memory for a recording: a buffer, its card address, where the CPU has it (null: nowhere), and
/// what the list holds instead of the buffer where it is of the pool.
pub(in crate::rt) struct Memory {
    pub(in crate::rt) buffer: ID3D12Resource,
    pub(in crate::rt) gpu: u64,
    pub(in crate::rt) data: *mut u8,
    pub(in crate::rt) pooled: Option<PooledRtBuffer>,
}

type Gives = Box<dyn FnMut(&'static str, u64) -> Option<Memory>>;

thread_local! {
    static GIVES: RefCell<Option<Gives>> = const { RefCell::new(None) };
    /// The calls the objects of no card's got on this thread.
    static SAID: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// `bytes` of memory for `what` as this thread's test gives them, none where it has none; `None`:
/// no test gives any, the host does.
pub(in crate::rt) fn memory(what: &'static str, bytes: u64) -> Option<Option<Memory>> {
    GIVES.with_borrow_mut(|gives| gives.as_mut().map(|gives| gives(what, bytes)))
}

/// `run` with the memory `gives`, and none given behind it, whatever comes of it.
fn given<R>(gives: Gives, run: impl FnOnce() -> R) -> R {
    struct Behind;
    impl Drop for Behind {
        fn drop(&mut self) {
            GIVES.set(None);
        }
    }
    GIVES.set(Some(gives));
    let _behind = Behind;
    run()
}

// ---- the two ways ----

/// One test at a time: what they count is the process's.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the two ways are to be the same: not where the environment has the old one record the
/// updates otherwise.
fn comparable() -> bool {
    let why = otherwise();
    if let Some(why) = why {
        println!("not compared: the updates are recorded otherwise, {why}");
    }
    why.is_none()
}

/// The updates of `batch` recorded on `l` the one way or the other: how many were left out, and
/// whether a pass of ours ran.
fn recorded(ready: &Ready, l: &HostList, batch: Batch, lean: bool) -> (u64, bool) {
    if lean {
        return record(ready, l, batch);
    }
    // (As [`hold::flush`] has it.)
    let mut jobs = batch.jobs();
    drop(batch);
    let all = jobs.len();
    hold::keep_standing(&mut jobs);
    ((all - jobs.len()) as u64, record_jobs(ready, l, jobs, false))
}

/// The recordings the lean way made, and those it left to the old one.
fn recordings() -> [u64; 2] {
    [RECORDINGS, RECORDED_OLD].map(|n| N[n].load(Ordering::Relaxed))
}

/// The layer's counts that a recording of updates moves. (Not [`C_UPDATE_RESIZED`], which the lean
/// way does not keep.)
fn counts() -> Vec<u64> {
    let builds = [C_UPDATES, C_BUILDS, C_UPDATE_WITHOUT, C_LARGER, C_SCRATCH_SHORT, C_NO_MEMORY];
    let passes = [C_TRANSFORMS, C_DECODED, C_POSITIONS, C_POSITION_VERTICES];
    let copies = [X_WRITTEN, X_IN_PLACE, X_TRIANGLES, X_REFUSED];
    let of = |all: &'static [AtomicU64], n: usize| all[n].load(Ordering::Relaxed);
    builds.into_iter().chain(passes).map(|n| of(&C, n)).chain(copies.map(|n| of(&POS, n))).collect()
}

/// By how much each count moved from `before` to `now`.
fn moved(before: &[u64], now: &[u64]) -> Vec<u64> {
    before.iter().zip(now).map(|(before, now)| now - before).collect()
}

// ---- a list of no card's ----

/// A D3D12 object of no card's: it counts who holds it, and says what it is asked ([`SAID`]).
#[repr(C)]
struct Object {
    _calls: *const c_void,
    holders: AtomicU32,
    gpu: u64,
    name: &'static str,
}

impl Object {
    /// One with the calls `calls`, held by nobody; there for good.
    fn new<T>(calls: &'static T, name: &'static str, gpu: u64) -> &'static Object {
        Box::leak(Box::new(Object { _calls: std::ptr::from_ref(calls).cast(), holders: AtomicU32::new(0), gpu, name }))
    }

    /// It, held once more, as an interface whose calls it has.
    fn hold<T: Interface>(&'static self) -> T {
        self.holders.fetch_add(1, Ordering::Relaxed);
        // SAFETY: an object there for good whose first word names its calls, those of a `T`; the
        // hold is the one just counted.
        unsafe { T::from_raw(std::ptr::from_ref(self).cast_mut().cast()) }
    }
}

/// The object at `this`.
fn object(this: *mut c_void) -> &'static Object {
    // SAFETY: every object of these tests is an [`Object`], there for good.
    unsafe { &*this.cast::<Object>() }
}

fn named(resource: &Option<ID3D12Resource>) -> &'static str {
    resource.as_ref().map_or("all", |r| object(r.as_raw()).name)
}

fn say(what: String) {
    SAID.with_borrow_mut(|said| said.push(what));
}

unsafe extern "system" fn query(this: *mut c_void, _: *const GUID, out: *mut *mut c_void) -> HRESULT {
    object(this).holders.fetch_add(1, Ordering::Relaxed);
    // SAFETY: where the asker has the answer.
    unsafe { out.write(this) };
    HRESULT(0)
}

unsafe extern "system" fn add(this: *mut c_void) -> u32 {
    object(this).holders.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    object(this).holders.fetch_sub(1, Ordering::Relaxed).wrapping_sub(1)
}

unsafe extern "system" fn address(this: *mut c_void) -> u64 {
    object(this).gpu
}

/// Any call that no recording of updates makes.
unsafe extern "system" fn other(this: *mut c_void) -> usize {
    say(format!("another call of {}", object(this).name));
    0
}

unsafe extern "system" fn bind(_: *mut c_void, what: *mut c_void) {
    say(format!("bind {}", object(what).name));
}

unsafe extern "system" fn constants(_: *mut c_void, at: u32, n: u32, from: *const c_void, offset: u32) {
    // SAFETY: the caller's `n` constants.
    let all = unsafe { std::slice::from_raw_parts(from.cast::<u32>(), n as usize) };
    say(format!("constants at {at} from {offset}: {all:x?}"));
}

unsafe extern "system" fn reads(_: *mut c_void, at: u32, gpu: u64) {
    say(format!("{at} reads {gpu:#x}"));
}

unsafe extern "system" fn writes(_: *mut c_void, at: u32, gpu: u64) {
    say(format!("{at} writes {gpu:#x}"));
}

unsafe extern "system" fn dispatch(_: *mut c_void, x: u32, y: u32, z: u32) {
    say(format!("dispatch {x} {y} {z}"));
}

unsafe extern "system" fn barriers(_: *mut c_void, n: u32, all: *const D3D12_RESOURCE_BARRIER) {
    // SAFETY: the caller's `n` barriers, each of the kind it says, of live objects.
    let all = unsafe { std::slice::from_raw_parts(all, n as usize) };
    let said = all.iter().map(|b| match b.Type {
        D3D12_RESOURCE_BARRIER_TYPE_UAV => {
            // SAFETY: as above.
            let b: &D3D12_RESOURCE_UAV_BARRIER = unsafe { &b.Anonymous.UAV };
            format!("{} waited for", named(&b.pResource))
        }
        D3D12_RESOURCE_BARRIER_TYPE_TRANSITION => {
            // SAFETY: as above.
            let b: &D3D12_RESOURCE_TRANSITION_BARRIER = unsafe { &b.Anonymous.Transition };
            format!("{} from {:#x} to {:#x}", named(&b.pResource), b.StateBefore.0, b.StateAfter.0)
        }
        kind => format!("a barrier of kind {}", kind.0),
    });
    say(format!("barriers: {}", said.collect::<Vec<_>>().join("; ")));
}

unsafe extern "system" fn global_barriers(_: *mut c_void, n: u32, all: *const D3D12_BARRIER_GROUP) {
    // SAFETY: the caller's `n` groups, each of so many barriers of its kind.
    let groups = unsafe { std::slice::from_raw_parts(all, n as usize) };
    for g in groups {
        if g.Type == D3D12_BARRIER_TYPE_GLOBAL {
            // SAFETY: as above.
            let all = unsafe { std::slice::from_raw_parts(g.Anonymous.pGlobalBarriers, g.NumBarriers as usize) };
            say(format!("global barriers: {all:x?}"));
        } else {
            say(format!("{} barriers of kind {}", g.NumBarriers, g.Type.0));
        }
    }
}

unsafe extern "system" fn build(
    _: *mut c_void,
    desc: *const D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC,
    n: u32,
    asked: *const D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC,
) {
    // SAFETY: the caller's description, and `n` asks for what the card says of the structure.
    let (desc, asked) = unsafe { (&*desc, (n > 0).then(|| *asked)) };
    say(format!("{:x?} asks {n}, {:?}", Given::build(desc, asked.map(|a| a.DestBuffer)), asked.map(|a| a.InfoType.0)));
}

/// The calls of the objects, by what they are used as.
struct Calls {
    list: ID3D12GraphicsCommandList7_Vtbl,
    /// A buffer's, and of what is only bound.
    buffer: ID3D12Resource_Vtbl,
    device: ID3D12Device5_Vtbl,
}

/// A table of calls, each of them [`other`].
fn table<T>() -> T {
    let words = vec![other as *const () as usize; size_of::<T>() / size_of::<usize>()];
    // SAFETY: such a table is calls and nothing else, a word each.
    unsafe { words.as_ptr().cast::<T>().read() }
}

fn calls() -> &'static Calls {
    const HOLDS: IUnknown_Vtbl = IUnknown_Vtbl { QueryInterface: query, AddRef: add, Release: release };
    static ALL: OnceLock<Calls> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut list = table::<ID3D12GraphicsCommandList7_Vtbl>();
        list.Barrier = global_barriers;
        let fourth = &mut list.base__.base__.base__;
        fourth.BuildRaytracingAccelerationStructure = build;
        let first = &mut fourth.base__.base__.base__.base__;
        first.Dispatch = dispatch;
        first.SetPipelineState = bind;
        first.ResourceBarrier = barriers;
        first.SetComputeRootSignature = bind;
        first.SetComputeRoot32BitConstants = constants;
        first.SetComputeRootShaderResourceView = reads;
        first.SetComputeRootUnorderedAccessView = writes;
        first.base__.base__.base__.base__ = HOLDS;
        let mut buffer = table::<ID3D12Resource_Vtbl>();
        buffer.GetGPUVirtualAddress = address;
        buffer.base__.base__.base__.base__ = HOLDS;
        let mut device = table::<ID3D12Device5_Vtbl>();
        device.base__.base__.base__.base__.base__.base__.base__ = HOLDS;
        Calls { list, buffer, device }
    })
}

/// The title's calls whose updates are held together: the first structure of each, and how many.
const HELD: [(u64, u64); 3] = [(5000, 40), (5040, 1), (5041, 160)];

/// What a run meets.
#[derive(Clone, Copy, Default)]
struct Case {
    said: &'static str,
    /// There is no memory for this.
    without: &'static str,
    /// The decoded inputs and the scratch are of the pool.
    pooled: bool,
    /// Only the updates that read nothing decoded.
    plain: bool,
    /// Three structures go between the calls and the recording, and one takes no update any more.
    gone: bool,
    /// A structure's copy of positions is too small by then.
    moves: bool,
    /// The lean way leaves the recording to the old one.
    old: bool,
    /// The barriers, where they are said here.
    barriers: &'static [&'static str],
}

/// What a recording leaves behind.
#[derive(Debug, PartialEq)]
struct Left {
    /// How many updates it left out, and whether a pass of ours ran.
    said: (u64, bool),
    /// Of each structure's record what an update keeps, whether it takes updates and is
    /// compactable, and where its newest compacted size is written (the buffer, the slot, how
    /// many hold it).
    records: Vec<Option<(Kept, bool, bool, Option<(&'static str, u32, usize)>)>>,
    /// How many hold each object that is held.
    held: Vec<(&'static str, u32)>,
    /// How many hold each copy of positions, and the sizes of before.
    shared: Vec<usize>,
    /// The transforms the builds read.
    transforms: Option<Vec<u8>>,
    pipelines: std::collections::BTreeSet<String>,
    counted: Vec<u64>,
}

/// Structures that stand, and what a recording is made ready with, all of no card's.
struct Stage {
    objects: Vec<&'static Object>,
    ready: Ready,
    blocks: [&'static Object; 2],
    ones: Vec<One>,
    ranges: Vec<Arc<Range>>,
    /// Where the card wrote the sizes of the builds, and of updates before.
    built: Arc<PostBuild>,
    last: Arc<PostBuild>,
}

impl Stage {
    fn new() -> Stage {
        let mut objects = Vec::new();
        let mut new = |name: &'static str, gpu: u64| {
            let made = Object::new(&calls().buffer, name, gpu);
            objects.push(made);
            made
        };
        let blocks = ["a block", "another block"].map(|name| new(name, 0));
        let [decode, positions, triangles, copy, instances] = [
            ("the root of the decoding", "the decoding"),
            ("the root of the positions", "the positions"),
            ("the root of the copies", "the copies"),
            ("a root of no update", "a pass of no update"),
            ("a root of no update", "a pass of no update"),
        ]
        .map(|(root, pso)| Pass { root: new(root, 0).hold(), pso: new(pso, 0).hold() });
        let [empty, counts, pool, built, last]: [ID3D12Resource; 5] = [
            ("the empty top level", 0x5_0000_0000),
            ("the counters", 0x5_1000_0000),
            ("the pool", 0x7_0000_0000),
            ("the builds' sizes", 0),
            ("the last sizes", 0),
        ]
        .map(|(name, gpu)| new(name, gpu).hold());
        let ready = Ready {
            device: Object::new(&calls().device, "the device", 0).hold(),
            decode,
            positions,
            empty_gpu: begins(Some(&empty)),
            empty,
            _under_empty: None,
            counts_gpu: begins(Some(&counts)),
            counts,
            copies: Copies { gpu: begins(Some(&pool)), _pool: pool, bytes: 1 << 29, triangles, copy, instances },
        };
        let ones: Vec<One> = HELD.into_iter().flat_map(|(first, many)| some(first, many).ones).collect();
        // (Not where the updates have them until they are recorded.)
        let range = |o: &One| Arc::new(Range { at: 0x100_0000 + o.at, len: o.copy, triangles: 1, array: false, span: None });
        let ranges = ones.iter().map(range).collect();
        let sizes = |resource: ID3D12Resource, from: u64| {
            let words: Box<[u64]> = (from..).take(ones.len()).collect();
            Arc::new(PostBuild { resource, data: Box::leak(words).as_mut_ptr().cast() })
        };
        let (built, last) = (sizes(built, 0x1000), sizes(last, 0x2000));
        Stage { objects, ready, blocks, ones, ranges, built, last }
    }

    /// The record of each structure as builds and updates before left it.
    fn stand(&self) {
        let mut m = map();
        let m = m.get_or_insert_with(BTreeMap::new);
        for (i, (one, range)) in self.ones.iter().zip(&self.ranges).enumerate() {
            let mut s = standing(one, &self.blocks[usize::from(i % 7 >= 5)].hold());
            s.range = Some(range.clone());
            s.compacted = (i % 3 > 0).then(|| (self.built.clone(), i as u32));
            s.updated = (i % 2 > 0).then(|| (self.last.clone(), i as u32));
            m.insert(one.dest, s);
        }
    }

    /// The updates as they are held once the title's calls are made.
    fn held(&self, case: &Case) -> Batch {
        let (mut held, mut taken) = (Batch::default(), Taken::default());
        for (first, many) in HELD {
            let mut call = Call { batch: some(first, many), asked: vec![(0, 1); many as usize], ..Call::default() };
            // (What [`Call::places`] finds out.)
            call.batch.spans.clear();
            for one in &mut call.batch.ones {
                (one.at, one.size) = (0, 0);
            }
            assert_eq!(call.places(), Ok(()));
            if case.plain {
                let batch = &call.batch;
                let decoded = |one: &One| {
                    let of = one.geometries();
                    within(&batch.decodes, |d| d.0, &of).len() + within(&batch.positions, |p| p.0, &of).len() > 0
                };
                let gone: Vec<usize> = (0..batch.len()).filter(|&i| decoded(&batch.ones[i])).collect();
                call.batch.leave_out(&gone);
            }
            on_titles(&mut call.batch, &mut taken);
            held.append(&mut call.batch);
        }
        held
    }

    /// What happens to the records between the title's calls and the recording.
    fn meanwhile(&self, case: &Case) {
        let mut m = map();
        let m = m.as_mut().expect("the records");
        if case.gone {
            [2, 41, 200].iter().for_each(|&i: &usize| drop(m.remove(&self.ones[i].dest)));
            m.get_mut(&self.ones[70].dest).expect("a record").updatable = false;
        }
        if case.moves {
            let small = Range { at: 0, len: 8, triangles: 1, array: false, span: None };
            m.get_mut(&self.ones[70].dest).expect("a record").range = Some(Arc::new(small));
        }
    }

    fn shared(&self) -> Vec<usize> {
        self.ranges.iter().map(Arc::strong_count).chain([&self.built, &self.last].map(Arc::strong_count)).collect()
    }

    /// The updates of `case` recorded the one way or the other, on a list of their own: the calls
    /// it got, and what is left behind.
    fn run(&self, case: &Case, lean: bool) -> (Vec<String>, Left) {
        let held = |objects: &[&'static Object]| {
            let mut all: Vec<_> = objects.iter().map(|o| (o.name, o.holders.load(Ordering::Relaxed))).filter(|o| o.1 > 0).collect();
            all.sort_unstable();
            all
        };
        let before = (held(&self.objects), self.shared());
        self.stand();
        let batch = self.held(case);
        self.meanwhile(case);
        let asked: Rc<RefCell<Vec<(&'static Object, *mut u8, u64)>>> = Rc::default();
        let gives = {
            let (case, asked) = (*case, asked.clone());
            move |what: &'static str, bytes: u64| {
                if what == case.without {
                    return None;
                }
                let gpu = match what {
                    TRANSFORMS => 0x6_0000_0100,
                    DECODED => 0x6_1000_0000,
                    SCRATCH => 0x6_2000_0000,
                    _ => 0x6_3000_0040,
                };
                let made = Object::new(&calls().buffer, what, gpu);
                let data = match what {
                    TRANSFORMS | SIZES => Box::leak(vec![0u64; bytes.div_ceil(8) as usize].into_boxed_slice()).as_mut_ptr().cast(),
                    // (Nobody but a card writes there.)
                    _ => std::ptr::null_mut(),
                };
                asked.borrow_mut().push((made, data, bytes));
                let pooled = case.pooled && matches!(what, DECODED | SCRATCH);
                let pooled = pooled.then(|| PooledRtBuffer { resource: Some(made.hold()), cap: u64::MAX });
                Some(Memory { buffer: made.hold(), gpu, data, pooled })
            }
        };
        let list = Object::new(&calls().list, "the list", 0);
        let l = crate::host::Host::list_over(None, list.hold(), crate::allocators::DIRECT).expect("a host list");
        SAID.take();
        let (ways, counted) = (recordings(), counts());
        let said = given(Box::new(gives), || recorded(&self.ready, &l, batch, lean));
        let got = SAID.take();
        let counted = moved(&counted, &counts());
        assert_eq!(moved(&ways, &recordings()), [u64::from(lean && !case.old), u64::from(lean && case.old)], "{}", case.said);

        let asked = asked.take();
        let all: Vec<&'static Object> = self.objects.iter().copied().chain(asked.iter().map(|a| a.0)).chain([list]).collect();
        let record = |s: &Structure| {
            let updated = s.updated.as_ref().map(|(post, slot)| (object(post.resource.as_raw()).name, *slot, Arc::strong_count(post)));
            (kept(s), s.updatable, s.compactable, updated)
        };
        let records = {
            let m = map_read();
            let m = m.as_ref().expect("the records");
            self.ones.iter().map(|o| m.get(&o.dest).map(record)).collect()
        };
        // SAFETY: what was given for them, there for good.
        let bytes = |&(_, data, bytes): &(_, *mut u8, u64)| unsafe { std::slice::from_raw_parts(data, bytes as usize) }.to_vec();
        let transforms = asked.iter().rfind(|a| a.0.name == TRANSFORMS).map(bytes);
        let left = Left { said, records, held: held(&all), shared: self.shared(), transforms, pipelines: l.pipeline_names(), counted };
        // With the list and the records all that was held is given back.
        drop(l);
        if let Some(m) = map().as_mut() {
            self.ones.iter().for_each(|o| drop(m.remove(&o.dest)));
        }
        assert_eq!((held(&all), self.shared()), before, "{}: held for good", case.said);
        (got, left)
    }
}

#[test]
fn a_list_gets_and_holds_what_the_old_way_gives_it() {
    let _alone = alone();
    if !comparable() {
        return;
    }
    const PASSES: &str = "the counters waited for; the pool waited for; ray tracing decoded inputs from 0x8 to 0x40";
    let cases = [
        Case { said: "all there is", barriers: &[PASSES, "compacted sizes from 0x0 to 0x8", "all waited for"], ..Case::default() },
        Case {
            said: "buffers of the pool",
            pooled: true,
            barriers: &[PASSES, "ray tracing scratch from 0x0 to 0x8; compacted sizes from 0x0 to 0x8", "all waited for"],
            ..Case::default()
        },
        Case {
            said: "nothing decoded",
            plain: true,
            barriers: &["all waited for; compacted sizes from 0x0 to 0x8", "all waited for"],
            ..Case::default()
        },
        Case {
            said: "nothing decoded, the scratch of the pool",
            plain: true,
            pooled: true,
            barriers: &["all waited for; ray tracing scratch from 0x0 to 0x8; compacted sizes from 0x0 to 0x8", "all waited for"],
            ..Case::default()
        },
        Case { said: "no buffer for the sizes", without: SIZES, barriers: &[PASSES, "all waited for"], ..Case::default() },
        Case { said: "structures gone meanwhile", gone: true, ..Case::default() },
        Case { said: "no memory for the decoded inputs", without: DECODED, old: true, ..Case::default() },
        Case { said: "no scratch", without: SCRATCH, old: true, barriers: &[PASSES], ..Case::default() },
        Case { said: "no memory for the transforms", without: TRANSFORMS, old: true, ..Case::default() },
        Case { said: "a copy that does not stay", moves: true, old: true, ..Case::default() },
    ];
    let stage = Stage::new();
    for case in &cases {
        let ((old, was), (lean, is)) = (stage.run(case, false), stage.run(case, true));
        if let Some(i) = old.iter().zip(&lean).position(|(old, lean)| old != lean) {
            panic!("{}: call {i} of {}: {} for {}", case.said, old.len(), lean[i], old[i]);
        }
        assert_eq!(lean.len(), old.len(), "{}", case.said);
        assert_eq!(is, was, "{}", case.said);
        // And it is a recording of updates, with nothing in it that is not looked at here.
        let builds = old.iter().filter(|s| s.starts_with("Build")).count();
        println!("{}: {} calls, {builds} of them builds, {} updates left out", case.said, old.len(), was.said.0);
        assert_eq!(builds > 0, case.without != SCRATCH, "{}", case.said);
        assert_eq!(was.said, (if case.gone { 4 } else { 0 }, true), "{}", case.said);
        assert!(!old.iter().any(|s| s.starts_with("another call")), "{}", case.said);
        let barriers: Vec<&str> = old.iter().filter_map(|s| s.strip_prefix("barriers: ")).collect();
        assert!(rt_narrow_barriers() || case.barriers.is_empty() || barriers == case.barriers, "{}: {barriers:?}", case.said);
    }
}

// ---- on a device ----

const STRUCTURES: u32 = 12;
/// The bytes of the pool, of the block the structures stand in, of what the title has in memory,
/// and of the title's scratch for an update.
const POOL_BYTES: u64 = 1 << 20;
const BLOCK_BYTES: u64 = 16 << 20;
const TITLES_BYTES: u64 = 1 << 20;
const SCRATCH_BYTES: u64 = 1 << 16;

/// A device of the test's own, and the queue its lists run on.
struct Machine {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    sent: Cell<u64>,
}

impl Machine {
    /// Windows' software device, or the machine's fastest card; `None` where it does not trace
    /// rays as the layer needs it to.
    fn new(card: bool) -> Option<Machine> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIFactory6};
        // SAFETY: plain object creation and queries, out pointers of ours.
        unsafe {
            if crate::host::d3d12_debug_on() {
                let mut layer: Option<ID3D12Debug> = None;
                D3D12GetDebugInterface(&mut layer).expect("D3D12's debug layer");
                layer.expect("D3D12's debug layer").EnableDebugLayer();
            }
            let factory: IDXGIFactory6 = CreateDXGIFactory1().expect("DXGI");
            let adapter: IDXGIAdapter1 = if card {
                factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).expect("a card")
            } else {
                factory.EnumWarpAdapter().expect("a software device")
            };
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).expect("a D3D12 device");
            let device = device.expect("a D3D12 device");
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
            let size = size_of_val(&options) as u32;
            device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS5, (&raw mut options).cast(), size).expect("options 5");
            let name = adapter.GetDesc1().map(|d| String::from_utf16_lossy(&d.Description)).unwrap_or_default();
            println!("on {}: ray-tracing tier {}", name.trim_end_matches('\0'), options.RaytracingTier.0);
            if options.RaytracingTier.0 < D3D12_RAYTRACING_TIER_1_1.0 {
                return None;
            }
            let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).expect("a queue");
            let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence");
            Some(Machine { device, queue, fence, sent: Cell::new(0) })
        }
    }

    /// What `f` records on a list of the layer's, run to its end.
    fn run(&self, f: impl FnOnce(&HostList)) {
        // SAFETY: an open list of ours, closed, run and waited for before what it holds goes.
        unsafe {
            let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
            let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(kind).expect("an allocator");
            let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(0, kind, &allocator, None::<&ID3D12PipelineState>).expect("a list");
            let l = crate::host::Host::list_over(None, list, crate::allocators::DIRECT).expect("a host list");
            f(&l);
            l.list.Close().expect("the list closes");
            self.queue.ExecuteCommandLists(&[Some(l.list.cast::<ID3D12CommandList>().expect("a list"))]);
            self.sent.set(self.sent.get() + 1);
            self.queue.Signal(&self.fence, self.sent.get()).expect("a signal");
            self.fence.SetEventOnCompletion(self.sent.get(), Default::default()).expect("the list runs");
            self.device.GetDeviceRemovedReason().expect("the device is still there");
        }
    }

    /// The first `bytes` of `buffer`.
    fn read(&self, buffer: &ID3D12Resource, bytes: u64) -> Vec<u32> {
        let back = buffer_on(&self.device, D3D12_HEAP_TYPE_READBACK, bytes, D3D12_RESOURCE_STATE_COPY_DEST, false);
        // SAFETY: an open list and live buffers of so many bytes; the copy ran before the mapping
        // is read.
        unsafe {
            self.run(|l| l.list.CopyBufferRegion(&back, 0, buffer, 0, bytes));
            let mut data = std::ptr::null_mut();
            back.Map(0, None, Some(&mut data)).expect("mapped");
            std::slice::from_raw_parts(data.cast::<u32>(), bytes as usize / 4).to_vec()
        }
    }

    /// The errors D3D12's debug layer said since the last ask, by their numbers, and printed;
    /// none without the layer.
    fn complaints(&self) -> Vec<i32> {
        let Ok(queue) = self.device.cast::<ID3D12InfoQueue>() else { return Vec::new() };
        let mut all = Vec::new();
        // SAFETY: each message into memory of the size it says.
        unsafe {
            for i in 0..queue.GetNumStoredMessages() {
                let mut len = 0;
                let _ = queue.GetMessage(i, None, &mut len);
                let mut bytes = vec![0u64; len.div_ceil(8)];
                let message = bytes.as_mut_ptr().cast::<D3D12_MESSAGE>();
                if queue.GetMessage(i, Some(message), &mut len).is_ok()
                    && matches!((*message).Severity, D3D12_MESSAGE_SEVERITY_CORRUPTION | D3D12_MESSAGE_SEVERITY_ERROR)
                {
                    let text = std::slice::from_raw_parts((*message).pDescription, (*message).DescriptionByteLength);
                    println!("D3D12: {}", String::from_utf8_lossy(text).trim_end_matches('\0'));
                    all.push((*message).ID.0);
                }
            }
            queue.ClearStoredMessages();
        }
        all
    }
}

/// A buffer of `bytes` in memory the CPU has mapped, zeroed: for the card to read, or
/// (`written`) to write, as `Host::shared_buffer` makes it.
fn mapped(device: &ID3D12Device, bytes: u64, written: bool) -> (ID3D12Resource, *mut u8) {
    let (heap, state, flags) = if written {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        };
        (heap, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
    } else {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
        (heap, D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_RESOURCE_FLAG_NONE)
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let (mut made, mut data): (Option<ID3D12Resource>, _) = (None, std::ptr::null_mut());
    // SAFETY: plain descriptions, out pointers of ours; the mapping of so many bytes.
    unsafe {
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made).expect("a buffer");
        let made = made.expect("a buffer");
        made.Map(0, None, Some(&mut data)).expect("mapped");
        std::ptr::write_bytes(data.cast::<u8>(), 0, bytes as usize);
        (made, data.cast())
    }
}

/// [`Ready`] on `device`, nothing of the host's in it.
fn ready_on(device: &ID3D12Device) -> Ready {
    let pass_of = |what: &str, source: &str, root: &RootShape| pass(device, what, source, root).expect("a pass of ours");
    let buffer = |bytes: u64| buffer_on(device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_STATE_COMMON, true);
    let (decode, positions) = guarded_sources(true);
    let [empty, counts, pool] = [256, 4096, POOL_BYTES].map(buffer);
    Ready {
        device: device.cast().expect("ID3D12Device5"),
        decode: pass_of("packed indices", &decode, &DECODE_ROOT),
        positions: pass_of("quantised positions", &positions, &POSITIONS_ROOT),
        empty_gpu: begins(Some(&empty)),
        empty,
        _under_empty: None,
        counts_gpu: begins(Some(&counts)),
        counts,
        copies: Copies {
            gpu: begins(Some(&pool)),
            _pool: pool,
            bytes: POOL_BYTES,
            triangles: pass_of("triangle positions", TRIANGLES, &TRIANGLES_ROOT),
            copy: pass_of("copies of positions", COPY, &COPY_ROOT),
            instances: pass_of("instances with their copies", INSTANCES, &INSTANCES_ROOT),
        },
    }
}

/// What the title has in memory that the builds read: dwords, each lot behind the one before.
struct Titles {
    gpu: u64,
    data: *mut u8,
    used: u64,
    _buffer: ID3D12Resource,
}

impl Titles {
    /// Puts `words` there, `past` dwords behind a multiple of 16 bytes: the address they have.
    fn put(&mut self, words: &[u32], past: u32) -> u64 {
        let at = self.used.next_multiple_of(16) + 4 * u64::from(past);
        self.used = at + 4 * words.len() as u64;
        assert!(self.used <= TITLES_BYTES);
        // SAFETY: mapped memory of so many bytes; no list reads what is not put there yet.
        unsafe { std::ptr::copy_nonoverlapping(words.as_ptr().cast::<u8>(), self.data.add(at as usize), 4 * words.len()) };
        self.gpu + at
    }
}

/// 16-bit numbers, two a dword.
fn halves(all: impl Iterator<Item = u32>) -> Vec<u32> {
    let all: Vec<u32> = all.collect();
    all.chunks(2).map(|two| two[0] | two.get(1).map_or(0, |high| high << 16)).collect()
}

/// Adds the geometry `k` to `batch` as [`Batch::geometry`] does: a strip of triangles of one of the
/// kinds the title gives, its bytes put in `titles`, its corners `by` to the side. The bits of what
/// is set in it later ([`shape_of`]), and its triangles.
fn strip(batch: &mut Batch, titles: &mut Titles, k: u32, by: f32) -> (u64, u64) {
    let (index_format, vertex_format) = ([0, 57, 42, 53][k as usize % 4], [6, 16][k as usize / 4 % 2]);
    let (indexed, quantised, triangles) = (index_format != 0, vertex_format == 16, 1 + (7 * k) % 100);
    let vertices = if indexed { triangles + 2 } else { 3 * triangles };
    let stride = if quantised { 8 } else { 12 + 4 * (k % 2) };
    let raw = RawGeometry {
        kind: 0,
        flags: k % 2,
        transform: u64::from(k.is_multiple_of(3)),
        index_format,
        vertex_format,
        indices: 3 * triangles,
        vertices,
        ib: 1,
        vb: 1,
        stride_word: u64::from(stride),
    };
    let mut desc = describe_raw(raw, 1).expect("one the host builds").desc;
    // The corners go up and down along x: as floats, or doubled behind a header that halves them.
    let mut words = Vec::new();
    if quantised {
        words.extend([by.to_bits(), 0, (k as f32).to_bits(), 2]);
        words.extend([0.5f32.to_bits(), 0.5f32.to_bits(), 0.5f32.to_bits(), 0]);
    }
    for v in 0..vertices {
        let corner = if indexed { v } else { v / 3 + v % 3 };
        let (x, y) = (corner / 2, corner % 2);
        if quantised {
            words.extend([((2 * x) << 8) | (2 * y), 0]);
        } else {
            words.extend([x as f32 + by, y as f32, k as f32].map(f32::to_bits));
            words.resize(words.len() + stride as usize / 4 - 3, 0);
        }
    }
    let vb = titles.put(&words, k % 4);
    let corners = |t: u32| [t, t + 1, t + 2];
    let words = match index_format {
        57 => halves((0..triangles).flat_map(corners)),
        42 => (0..triangles).flat_map(corners).collect(),
        53 => {
            // One block, whose indices are the vertices' numbers.
            let mut words = vec![1, triangles, 0, 0, 0, 0, 0];
            words.extend((0..triangles).map(corners).map(|[a, b, c]| (c << 14) | (b << 7) | a));
            words.extend(halves(0..vertices));
            words
        }
        _ => Vec::new(),
    };
    let ib = titles.put(&words, (k + 1) % 4);
    let (at, mut later) = (batch.geometries.len() as u32, 0);
    // SAFETY: a triangle description.
    let t = unsafe { &mut desc.Anonymous.Triangles };
    (t.Transform3x4, t.IndexBuffer, t.VertexBuffer.StartAddress) = (0, 0, 0);
    if index_format == 53 {
        batch.decodes.push((at, (ib & !15, ib & 15), triangles, k % 8 == 7, 4 * words.len() as u32));
        later |= INDICES;
    } else if indexed {
        t.IndexBuffer = ib;
    }
    if quantised {
        batch.positions.push((at, (vb & !15, vb & 15), vertices, stride));
        later |= VERTICES;
    } else {
        t.VertexBuffer.StartAddress = vb;
    }
    if raw.transform != 0 {
        // Twice as large in x and y, and half a step to the side.
        let place = [2.0f32, 0.0, 0.0, 0.5, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        batch.transforms.push((at, 0, place.map(f32::to_bits)));
        later |= TRANSFORM;
    }
    batch.geometries.push(desc);
    (later, u64::from(triangles))
}

/// Updates of structures that stand one behind another in `block`, their corners `by` to the side:
/// some ask for a compacted size, every third is on scratch of the layer's, the others on the
/// title's at `scratch`.
fn updates(ready: &Ready, titles: &mut Titles, block: &ID3D12Resource, scratch: u64, by: f32) -> Batch {
    let mut batch = Batch { blocks: vec![block.clone()], ..Batch::default() };
    let (mut dest, mut at, mut k) = (begins(Some(block)), 0, 0);
    for i in 0..STRUCTURES {
        let (first, many, flags) = (batch.geometries.len(), 1 + i % 3, 0x25 | (i % 2 * ALLOW_COMPACTION));
        let mut shape = vec![u64::from(flags & !0x20) | u64::from(many) << 32];
        let mut triangles = 0;
        for _ in 0..many {
            let (later, n) = strip(&mut batch, titles, k, by);
            shape.extend(batch.geometries.last().map_or([0; 3], |g| shape_of(g, later)));
            triangles += n;
            k += 1;
        }
        let info = driver_sizes(ready, flags, &batch.geometries[first..], &shape);
        assert!(info.ResultDataMaxSizeInBytes > 0 && info.UpdateScratchDataSizeInBytes <= SCRATCH_BYTES, "{info:?}");
        let one = One {
            dest,
            flags,
            first: first as u32,
            many,
            block: 0,
            size: info.ResultDataMaxSizeInBytes,
            copy: copy_bytes(u64::from(many), triangles),
            at,
            info,
            scratch: (!i.is_multiple_of(3)).then(|| (scratch + SCRATCH_BYTES * u64::from(i), SCRATCH_BYTES)),
        };
        batch.names.insert(dest);
        batch.spans.push(None);
        dest = (dest + one.size).next_multiple_of(256);
        at = (at + one.copy).next_multiple_of(16);
        batch.ones.push(one);
    }
    assert!(dest <= begins(Some(block)) + BLOCK_BYTES && at <= POOL_BYTES);
    batch
}

/// What the updates of a run left: the bytes of the pool, each structure's compacted sizes (its
/// update's, its build's) as the device wrote them, and what D3D12's debug layer said.
struct Wrote {
    pool: Vec<u32>,
    sizes: Vec<Option<[u64; 2]>>,
    said: Vec<i32>,
}

impl Wrote {
    fn is(&self, other: &Wrote, what: &str) {
        let differs = self.pool.iter().zip(&other.pool).position(|(a, b)| a != b);
        assert_eq!(differs.map(|i| (4 * i, self.pool[i], other.pool[i])), None, "{what}: the copies of positions");
        assert_eq!(self.sizes, other.sizes, "{what}: the compacted sizes");
        assert_eq!(self.said, other.said, "{what}: what D3D12 says");
    }
}

/// Structures on a device: as they are built, and as they are updated.
struct Scene {
    machine: Machine,
    ready: Ready,
    block: ID3D12Resource,
    built: Batch,
    moved: Batch,
    _titles: Titles,
    _scratch: ID3D12Resource,
}

impl Scene {
    fn new(machine: Machine) -> Scene {
        let device = &machine.device;
        let ready = ready_on(device);
        let block = buffer_on(device, D3D12_HEAP_TYPE_DEFAULT, BLOCK_BYTES, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE, true);
        let scratch = SCRATCH_BYTES * u64::from(STRUCTURES);
        let scratch = buffer_on(device, D3D12_HEAP_TYPE_DEFAULT, scratch, D3D12_RESOURCE_STATE_COMMON, true);
        let (buffer, data) = mapped(device, TITLES_BYTES, false);
        let mut titles = Titles { gpu: begins(Some(&buffer)), data, used: 0, _buffer: buffer };
        let mut updates = |by: f32| updates(&ready, &mut titles, &block, begins(Some(&scratch)), by);
        let (built, moved) = (updates(0.0), updates(8.0));
        // The sizes asked for by the shape are those the old way asks for.
        for (one, mut job) in built.ones.iter().zip(built.jobs()) {
            job.info = Info::default();
            size_job(&ready, &mut job);
            assert_eq!(job.info, one.info);
        }
        assert!(!built.decodes.is_empty() && !built.positions.is_empty() && !built.transforms.is_empty());
        Scene { machine, ready, block, built, moved, _titles: titles, _scratch: scratch }
    }

    /// The structures built, then updated the one way or the other, the decoded inputs and the
    /// scratch `pooled` and no memory for `without`.
    fn run(&self, lean: bool, pooled: bool, without: &'static str) -> Wrote {
        let records = |f: &mut dyn FnMut(&mut BTreeMap<u64, Structure>, &One)| {
            let mut m = map();
            let m = m.get_or_insert_with(BTreeMap::new);
            self.built.ones.iter().for_each(|one| f(m, one));
        };
        records(&mut |m, one| drop(m.insert(one.dest, standing(one, &self.block))));
        // (Memory the host's own keep until the list has run: only its address goes to the list.)
        let kept: Rc<RefCell<Vec<ID3D12Resource>>> = Rc::default();
        let gives = |without: &'static str| -> Gives {
            let (device, kept) = (self.machine.device.clone(), kept.clone());
            Box::new(move |what, bytes| {
                if what == without {
                    return None;
                }
                let (buffer, data) = match what {
                    TRANSFORMS | SIZES => mapped(&device, bytes, what == SIZES),
                    _ => (buffer_on(&device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_STATE_COMMON, true), std::ptr::null_mut()),
                };
                if what == TRANSFORMS {
                    kept.borrow_mut().push(buffer.clone());
                }
                let pooled = pooled && matches!(what, DECODED | SCRATCH);
                let pooled = pooled.then(|| PooledRtBuffer { resource: Some(buffer.clone()), cap: u64::MAX });
                Some(Memory { gpu: begins(Some(&buffer)), buffer, data, pooled })
            })
        };
        self.machine.run(|l| {
            let mut jobs = self.built.jobs();
            for job in &mut jobs {
                (job.flags, job.scratch) = (job.flags & !0x20, None);
            }
            given(gives(""), || record_jobs(&self.ready, l, jobs, false));
        });
        self.machine.run(|l| {
            given(gives(without), || recorded(&self.ready, l, self.moved.clone(), lean));
        });
        let pool = self.machine.read(&self.ready.copies._pool, POOL_BYTES);
        let mut sizes = Vec::new();
        records(&mut |m, one| {
            let s = m.remove(&one.dest);
            sizes.push(s.map(|s| [&s.updated, &s.compacted].map(|q| q.as_ref().map_or(0, Structure::qword))));
        });
        Wrote { pool, sizes, said: self.machine.complaints() }
    }
}

/// The two ways on a device: Windows' software one, or the card.
fn the_same_on(card: bool) {
    let _alone = alone();
    if !comparable() {
        return;
    }
    let Some(machine) = Machine::new(card) else {
        assert!(!card, "the card has no ray-tracing tier 1.1");
        println!("not compared: the software device has no ray-tracing tier 1.1");
        return;
    };
    let scene = Scene::new(machine);
    let ways = recordings();
    let old = scene.run(false, false, "");
    assert!(old.said.is_empty(), "D3D12 has nothing to say: {:?}", old.said);
    scene.run(false, false, "").is(&old, "the old way twice");
    // The updates did their work: each copy of positions moved from where its build had it, the
    // first to where its corners are (placed by its transform), and the sizes asked for came.
    let still = scene.run(false, false, SCRATCH);
    assert!(still.sizes.iter().all(Option::is_none), "none is updated without scratch");
    for one in &scene.built.ones {
        let copy = one.at as usize / 4..(one.at + one.copy) as usize / 4;
        assert_ne!(old.pool[copy.clone()], still.pool[copy], "{:#x}", one.dest);
    }
    let corners = [16.5f32, 0.0, 0.0, 16.5, 2.0, 0.0, 18.5, 0.0, 0.0].map(f32::to_bits);
    assert_eq!((&old.pool[..3], &old.pool[3..12]), (&[1, 0, 1][..], &corners[..]));
    for (one, sizes) in scene.built.ones.iter().zip(&old.sizes) {
        let sizes = sizes.expect("a record");
        assert!(sizes.iter().all(|&n| (n > 0) == one.sized() && n <= one.size), "{sizes:?} of {}", one.size);
    }
    assert_eq!(recordings(), ways);
    // The lean way: with all there is, with buffers of the pool, and without memory for one thing.
    scene.run(true, false, "").is(&old, "the lean way");
    scene.run(true, true, "").is(&scene.run(false, true, ""), "buffers of the pool");
    scene.run(true, false, SIZES).is(&scene.run(false, false, SIZES), "no buffer for the sizes");
    assert_eq!(moved(&ways, &recordings()), [3, 0]);
    for without in [DECODED, SCRATCH, TRANSFORMS] {
        scene.run(true, false, without).is(&scene.run(false, false, without), without);
    }
    assert_eq!(moved(&ways, &recordings()), [3, 3]);
}

// (Asked for, as the card's: a fault in the system's own device would end every other test with it.)
#[test]
#[ignore = "runs Windows' software device; no card, no title"]
fn a_device_writes_what_the_old_way_has_it_write() {
    the_same_on(false);
}

#[test]
#[ignore = "requires a D3D12 card with tier 1.1; no title"]
fn the_card_writes_what_the_old_way_has_it_write() {
    the_same_on(true);
}
