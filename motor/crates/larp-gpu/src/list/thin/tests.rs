// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente gravacao fina (22/12/2026). Desenho e codigo nossos. Os da entrega tardia
// (`LARP_THIN_LATE`): frente cpu15 (23/12/2026).

use std::ptr::null;
use std::sync::Mutex;
use std::sync::atomic::AtomicU32;

use larp_core::processor::simulated;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

use super::line::Wait;
use super::*;
use crate::descriptor::{dsv_record, rtv_record};
use crate::draw::{IndexView, State, VertexView};
use crate::list::{
    ALLOCATOR_IIDS, Barrier, LIST_FUNCTIONS, LIST_IIDS, NEWER_LIST_FUNCTIONS, Rect, create_allocator,
    new_list, newer_slot,
};
use crate::object::{HRESULT, Object, S_OK, add_ref, release};
use crate::tablefill;

// ---- a task and its lists, with no card ----

/// Everything is written down, and made by the thread that wrote it.
static ALONE: Config =
    Config { tasks: Tasks::All, workers: 0, late: false, check: false, sets: Vec::new(), slow: 0 };

/// Everything is written down, and may be made after its task. (No thread of ours is made here.)
static LATE: Config =
    Config { tasks: Tasks::All, workers: 1, late: true, check: false, sets: Vec::new(), slow: 0 };

/// Room for a list no call is made into: of it `noted` alone is looked at.
fn paper() -> This {
    // SAFETY: a layout with a size. (Left: a few kilobytes.)
    let room = unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::new::<List>()) };
    room.cast_const().cast()
}

/// Runs `calls` as a recording task, and gives what stands written down behind them.
fn written(calls: impl FnOnce()) -> Box<Scope> {
    written_by(&ALONE, calls)
}

fn written_by(config: &'static Config, calls: impl FnOnce()) -> Box<Scope> {
    let scope = Box::into_raw(Box::new(Scope::new(config)));
    NOW.set(scope);
    calls();
    NOW.set(null_mut());
    // SAFETY: made above, and no call is being written.
    unsafe { Box::from_raw(scope) }
}

/// The title's call of the method in `$slot` of a newer title's list, by its number in an older
/// one's (from 140 on by its own), with what it answers and its arguments.
macro_rules! title {
    ($list:expr, $slot:literal $(-> $back:ty)? $(, $of:ty: $arg:expr)*) => {{
        let at = functions(true).0[if $slot < 140 { newer_slot($slot) } else { $slot }];
        // SAFETY: the method in that slot takes these.
        let method: extern "system" fn(This $(, $of)*) $(-> $back)? = unsafe { std::mem::transmute(at) };
        method($list $(, $arg)*)
    }};
}

/// The one call `calls` makes on a list, as it is written, and its chunk.
fn note(calls: impl FnOnce(This)) -> (Note, Chunk) {
    let list = paper();
    let mut scope = written(|| calls(list));
    assert_eq!((scope.open.len(), scope.calls), (1, 1));
    let chunk = std::mem::take(&mut scope.open[0].chunk);
    assert_eq!(chunk.notes.len(), 1);
    (chunk.notes[0], chunk)
}

// ---- the notes ----

#[test]
fn a_call_takes_three_words() {
    assert!(size_of::<Note>() <= 24);
}

#[test]
fn what_a_call_names_is_copied_as_it_was() {
    let mut chunk = Chunk::default();
    let (mut words, mut floats) = ([1u32, 2, 3], [0.5f32, -1.0, 2.0, 4.0]);
    // SAFETY: the arrays above, and null.
    let (kept, factor, none, nothing) = unsafe {
        (
            chunk.keep(words.as_ptr(), 3),
            chunk.keep(&raw const floats, 1),
            chunk.keep(null::<u32>(), 7),
            chunk.keep(words.as_ptr(), 0),
        )
    };
    let told = chunk.put(&[10, 20, 30, 40, 50]);
    words.fill(9);
    floats.fill(9.0);
    std::hint::black_box((&words, &floats));
    // SAFETY: kept as these types.
    unsafe {
        assert_eq!(chunk.slice::<u32>(kept), [1, 2, 3]);
        assert_eq!(chunk.slice::<[f32; 4]>(factor), [[0.5, -1.0, 2.0, 4.0]]);
        assert!(chunk.slice::<u32>(none).is_empty() && chunk.slice::<u32>(nothing).is_empty());
    }
    assert!(chunk.items::<u32>(none).is_null() && chunk.items::<u32>(nothing).is_null());
    assert_eq!(chunk.told::<5>(told), [10, 20, 30, 40, 50]);
}

#[test]
fn a_chunk_goes_with_its_work_or_its_length() {
    assert!(!numbered(0, 7).full() && numbered(0, 8).full());
    let mut chunk = Chunk::default();
    chunk.put(&[0; 4095]);
    assert!(!chunk.full());
    chunk.put(&[0]);
    assert!(chunk.full());
    assert_eq!(chunk.bytes(), 4096 * 8);
    chunk.clear();
    assert!(!chunk.full() && chunk.bytes() == 0);
}

#[test]
fn a_call_is_written_with_its_arguments() {
    let is = |calls: fn(This), expected: Note| assert_eq!(note(calls).0, expected);
    is(|l| title!(l, 12, u32: 3, u32: 2, u32: 1, u32: 4), Note::Draw([3, 2, 1, 4]));
    is(
        |l| title!(l, 13, u32: 6, u32: 2, u32: 1, i32: -5, u32: 4),
        Note::DrawIndexed([6, 2, 1, -5i32 as u32, 4]),
    );
    is(|l| title!(l, 14, u32: 8, u32: 4, u32: 2), Note::Dispatch([8, 4, 2]));
    is(|l| title!(l, 78, u32: 8, u32: 4, u32: 2, u32: 32), Note::DispatchX([8, 4, 2, 32]));
    is(|l| title!(l, 127, u32: 7, u32: 1, u32: 1), Note::Mesh([7, 1, 1]));
    is(|l| title!(l, 98, u32: 7, u64: 1, u64: 9, u64: 2), Note::MeshX { x: 7, indirect: 9 });
    is(
        |l| title!(l, 69, u64: 0x9000, u32: 5, u32: 1, u32: 2),
        Note::Write32 { address: 0x9000, value: 5 },
    );
    is(
        |l| title!(l, 70, u64: 0x9000, u64: 5, u32: 1, u32: 2),
        Note::Write64 { address: 0x9000, value: 5, flags: 2 },
    );
    is(|l| title!(l, 130, u32: 1, u32: 2, u64: 3, u64: 4), Note::SyncWait { flags: 1, control: 2 });
}

#[test]
fn a_call_is_written_with_what_it_names() {
    let (at, chunk) = note(|l| {
        title!(l, 59, This: object(0), u32: 4, This: object(1), u64: 64, This: null(), u64: 8);
    });
    let Note::Indirect { max: 4, what } = at else { panic!("{at:?}") };
    assert_eq!(chunk.told::<5>(what), [object(0) as u64, object(1) as u64, 64, 0, 8]);
    assert_eq!(chunk.works, 1);

    let (at, chunk) = note(|l| title!(l, 15, This: null(), u64: 8, This: null(), u64: 16, u64: 64));
    let Note::CopyBuffer(what) = at else { panic!("{at:?}") };
    assert_eq!(chunk.told::<5>(what), [0, 8, 0, 16, 64]);
    assert_eq!(chunk.works, 0);

    let (at, chunk) = note(|l| title!(l, 32, u32: 2, *const This: [object(0), object(1)].as_ptr()));
    let Note::Heaps(heaps) = at else { panic!("{at:?}") };
    assert_eq!(chunk.words(heaps), [object(0) as u64, object(1) as u64]);

    let (at, chunk) = note(|l| {
        let barrier = Barrier { kind: 2, flags: 1, first: null(), second: 5, last: 6 };
        assert_eq!(title!(l, 26 -> u32, u32: 1, *const Barrier: &barrier), 0);
    });
    let Note::Barriers(barriers) = at else { panic!("{at:?}") };
    assert_eq!(barriers.count, 1);
    // SAFETY: a barrier's 32 bytes.
    assert_eq!(unsafe { *chunk.items::<[u64; 4]>(barriers) }, [2u64 | 1 << 32, 0, 5, 6]);
}

#[test]
fn a_clear_is_written_with_the_view_there_was() {
    let tagged = |tag: &[u8; 4]| [u64::from(u32::from_le_bytes(*tag)), 0, 11, 12, 13];
    let (mut target, mut depth) = (tagged(b"vRTV"), tagged(b"vDSV"));
    let (at, chunk) = note(|l| {
        let (colour, rect) = ([0.25, 0.5, 0.75, 1.0], Rect { left: 1, top: 2, right: 3, bottom: 4 });
        let view = target.as_ptr() as u64;
        title!(l, 52, u64: view, *const [f32; 4]: &colour, u32: 1, *const Rect: &rect);
    });
    let Note::ClearColour { what, rects } = at else { panic!("{at:?}") };
    let was = std::mem::take(&mut target);
    let (view, colour) = chunk.cleared(what);
    assert_eq!(view.map(|view| view.words()), Some(was));
    // SAFETY: four floats, and one rectangle's four numbers.
    unsafe {
        assert_eq!(*colour.as_ptr().cast::<[f32; 4]>(), [0.25, 0.5, 0.75, 1.0]);
        assert_eq!((rects.count, *chunk.items::<[i32; 4]>(rects)), (1, [1, 2, 3, 4]));
    }

    let (at, chunk) = note(|l| {
        let view = depth.as_ptr() as u64;
        title!(l, 51, u64: view, u32: 3, f32: 0.5, u8: 7, u32: 0, *const Rect: null());
    });
    let Note::ClearDepth { what, rects } = at else { panic!("{at:?}") };
    let was = std::mem::take(&mut depth);
    let (view, told) = chunk.cleared(what);
    assert_eq!(view.map(|view| view.words()), Some(was));
    assert_eq!(told, [3u64 | 7 << 32, u64::from(0.5f32.to_bits())]);
    assert!(chunk.items::<Rect>(rects).is_null());

    // (A handle that names no view: the call does nothing, and its note neither.)
    let (at, chunk) = note(|l| title!(l, 51, u64: 0, u32: 3, f32: 0.5, u8: 7, u32: 0, *const Rect: null()));
    let Note::ClearDepth { what, .. } = at else { panic!("{at:?}") };
    assert!(chunk.cleared(what).0.is_none());
}

/// A group as the title passes it: its kind and count, and where its records are.
fn group(kind: u32, records: &[u64], words: usize) -> [u64; 2] {
    [u64::from(kind) | ((records.len() / words) as u64) << 32, records.as_ptr() as u64]
}

#[test]
fn barrier_groups_stand_by_themselves() {
    use crate::barriers::{GROUP_BUFFER, GROUP_TEXTURE};
    let mut buffers: Vec<u64> = (1..=10).collect();
    // (The fourth word of a texture's record names it: none.)
    let mut texture: Vec<u64> = vec![11, 12, 13, 0, 15, 16, 17, 18];
    let mut groups = vec![group(GROUP_BUFFER, &buffers, 5), group(GROUP_TEXTURE, &texture, 8)];
    let (mut chunk, mut pins) = (Chunk::default(), Pins::default());
    let mut page = Page { chunk: &mut chunk, pins: &mut pins };
    // SAFETY: two groups with their records.
    assert!(unsafe { page.groups(groups.as_ptr().cast(), 2) });
    let (first, second) = (buffers.clone(), texture.clone());
    buffers.fill(0);
    texture.fill(0);
    groups.fill([0; 2]);
    std::hint::black_box((&buffers, &texture, &groups));

    let Some(&Note::Groups(told)) = chunk.notes.last() else { panic!("not written") };
    let kept = chunk.groups(told);
    let records = |group: [u64; 2], words: usize| {
        // SAFETY: the records the group names now, in the chunk.
        unsafe { std::slice::from_raw_parts(group[1] as *const u64, (group[0] >> 32) as usize * words) }
    };
    assert_eq!(kept.len(), 2);
    assert_eq!((kept[0][0] as u32, records(kept[0], 5)), (GROUP_BUFFER, &first[..]));
    assert_eq!((kept[1][0] as u32, records(kept[1], 8)), (GROUP_TEXTURE, &second[..]));
}

#[test]
fn a_barrier_group_unlike_the_titles_is_left_to_todays_path() {
    use crate::barriers::{GROUP_BUFFER, MOST_GROUPS, MOST_RECORDS};
    let (good, many) = (vec![7u64; 5], vec![7u64; 5 * (MOST_RECORDS as usize + 1)]);
    let good = group(GROUP_BUFFER, &good, 5);
    let take = |groups: *const [u64; 2], count: usize| {
        let (mut chunk, mut pins) = (Chunk::default(), Pins::default());
        let mut page = Page { chunk: &mut chunk, pins: &mut pins };
        // SAFETY: `count` groups; the records of one that is refused are not read.
        let taken = unsafe { page.groups(groups.cast(), count as u32) };
        (taken, chunk.notes.len(), chunk.bytes())
    };
    assert!(take(&good, 1).0);
    let refused = [
        [3u64 | 1 << 32, good[1]],
        [u64::from(GROUP_BUFFER), good[1]],
        [u64::from(GROUP_BUFFER) | 1 << 32, 0],
        group(GROUP_BUFFER, &many, 5),
    ];
    for bad in refused {
        // (Nor is anything left of the good one before it.)
        assert_eq!(take([good, bad].as_ptr(), 2), (false, 0, 0), "{bad:x?}");
    }
    let too_many = vec![good; MOST_GROUPS as usize + 1];
    assert_eq!(take(too_many.as_ptr(), too_many.len()), (false, 0, 0));
    assert_eq!(take(null(), 1), (false, 0, 0));
}

// ---- the state they make ----

/// What a call does to the draw state by today's method, and the title's call.
type Setter = (fn(&mut State), fn(This));

/// A layout as the title's fills are given it: of a table of four slots, nothing told of them.
static LAYOUT: [u64; 4] = [0, 4, 0, 0];

fn layout() -> u64 {
    LAYOUT.as_ptr() as u64
}

fn index(address: u64, size: u32) -> IndexView {
    // SAFETY: its address, its size and its format, plain numbers.
    unsafe { std::mem::transmute::<[u64; 2], IndexView>([address, u64::from(size) | 57 << 32]) }
}

fn vertex(address: u64, size: u32) -> VertexView {
    // SAFETY: its address, its size and its stride, plain numbers.
    unsafe { std::mem::transmute::<[u64; 2], VertexView>([address, u64::from(size) | 16 << 32]) }
}

const VIEWPORT: D3D12_VIEWPORT =
    D3D12_VIEWPORT { TopLeftX: 1.0, TopLeftY: 2.0, Width: 64.0, Height: 32.0, MinDepth: 0.0, MaxDepth: 1.0 };
const RECTS: [RECT; 2] =
    [RECT { left: 1, top: 2, right: 3, bottom: 4 }, RECT { left: 5, top: 6, right: 7, bottom: 8 }];

/// The calls that name no object: each changes something of the state.
const SETTERS: &[Setter] = &[
    (|s| s.set_quad_mask(0xFFFF), |l| title!(l, 142, u64: 0xFFFF)),
    (
        |s| {
            tablefill::filled(0x1000, layout());
            s.set_table(true, 2, 0x1000);
        },
        |l| {
            tablefill::filled(0x1000, layout());
            title!(l, 35, u32: 2, u64: 0x1000);
            assert_eq!(tablefill::lift(), (0, 0), "the bind took the fill");
        },
    ),
    (|s| s.set_table(false, 1, 0x2000), |l| title!(l, 36, u32: 1, u64: 0x2000)),
    (
        |s| s.set_constants(true, 3, &[1, 2, 3], 4),
        |l| title!(l, 39, u32: 3, u32: 3, *const u32: [1, 2, 3].as_ptr(), u32: 4),
    ),
    (
        |s| s.set_constants(false, 4, &[7, 8], 0),
        |l| title!(l, 40, u32: 4, u32: 2, *const u32: [7, 8].as_ptr(), u32: 0),
    ),
    (|s| s.set_constants(true, 3, &[9], 5), |l| title!(l, 37, u32: 3, u32: 9, u32: 5)),
    (|s| s.set_constants(false, 4, &[10], 2), |l| title!(l, 38, u32: 4, u32: 10, u32: 2)),
    (|s| s.set_view(true, 5, 0x3000, 0), |l| title!(l, 41, u32: 5, u64: 0x3000)),
    (|s| s.set_view(false, 6, 0x3100, 0), |l| title!(l, 42, u32: 6, u64: 0x3100)),
    (|s| s.set_view(true, 7, 0x3200, 0), |l| title!(l, 43, u32: 7, u64: 0x3200)),
    (|s| s.set_view(false, 8, 0x3300, 0), |l| title!(l, 44, u32: 8, u64: 0x3300)),
    (|s| s.set_view(true, 9, 0x3400, 0), |l| title!(l, 45, u32: 9, u64: 0x3400)),
    (|s| s.set_view(false, 10, 0x3500, 0), |l| title!(l, 46, u32: 10, u64: 0x3500)),
    (
        |s| s.set_index_buffer(Some(&index(0x4000, 64))),
        |l| title!(l, 47, *const IndexView: &index(0x4000, 64)),
    ),
    (
        |s| s.set_vertex_buffers(1, &[vertex(0x5000, 96), vertex(0x6000, 48)]),
        |l| {
            let views = [vertex(0x5000, 96), vertex(0x6000, 48)];
            title!(l, 48, u32: 1, u32: 2, *const VertexView: views.as_ptr());
        },
    ),
    (
        |s| s.clear_vertex_buffers(2, 1),
        |l| title!(l, 48, u32: 2, u32: 1, *const VertexView: null()),
    ),
    (
        |s| {
            s.cache_topology(4);
        },
        |l| title!(l, 20, u32: 4),
    ),
    (
        |s| {
            s.cache_viewports(&[VIEWPORT]);
        },
        |l| title!(l, 21, u32: 1, *const D3D12_VIEWPORT: &VIEWPORT),
    ),
    (
        |s| {
            s.cache_scissors(&RECTS);
        },
        |l| title!(l, 22, u32: 2, *const RECT: RECTS.as_ptr()),
    ),
    (
        |s| {
            s.cache_blend_factor(Some(&[0.25, 0.5, 0.75, 1.0]));
        },
        |l| title!(l, 23, *const [f32; 4]: &[0.25, 0.5, 0.75, 1.0]),
    ),
    (
        |s| {
            s.cache_stencil_ref(7);
        },
        |l| title!(l, 24, u32: 7),
    ),
    (
        |s| {
            s.cache_depth_bounds(0.25, 0.75);
        },
        |l| title!(l, 68, f32: 0.25, f32: 0.75),
    ),
    (
        |s| {
            s.cache_blend_factor(None);
        },
        |l| title!(l, 23, *const [f32; 4]: null()),
    ),
];

/// Those a list begins with.
const BEGIN: &[Setter] = &[
    (
        |s| s.reset(object(0)),
        |l| assert_eq!(title!(l, 10 -> HRESULT, This: object(0), This: object(0)), S_OK),
    ),
    (|s| s.set_pipeline(object(1)), |l| title!(l, 25, This: object(1))),
];

/// Two render target views and a depth view in the title's memory, each in its slot's 128 bytes.
static VIEWS: [[AtomicU64; 16]; 3] = [const { [const { AtomicU64::new(0) }; 16] }; 3];

fn view_slot(i: usize) -> u64 {
    VIEWS[i].as_ptr() as u64
}

/// The title writes the views there, or something else.
fn write_views(there: bool) {
    for (slot, tag) in VIEWS.iter().zip([b"vRTV", b"vRTV", b"vDSV"]) {
        slot[0].store(if there { u64::from(u32::from_le_bytes(*tag)) } else { 0 }, Ordering::Relaxed);
    }
}

/// The targets, which are the views there as they are set.
const TARGETS: &[Setter] = &[(
    |s| {
        write_views(true);
        let handles = [view_slot(0), view_slot(1)];
        let depth = view_slot(2);
        s.keep_targets(&handles, handles.map(rtv_record).into_iter(), depth, dsv_record(depth));
    },
    |l| {
        write_views(true);
        // (One range: the second handle follows the first.)
        title!(l, 50, u32: 2, *const u64: &view_slot(0), i32: 1, *const u64: &view_slot(2));
        write_views(false);
    },
)];

#[test]
fn the_notes_make_the_state_the_calls_made() {
    let (mut today, mut dry) = (State::default(), State::default());
    let (list, mut at) = (paper(), 0);
    let scope = written(|| {
        for (direct, call) in BEGIN.iter().chain(SETTERS).chain(TARGETS) {
            let before = today.set_by_title();
            direct(&mut today);
            call(list);
            // SAFETY: the scope of `written`; no call is being written.
            let scope = unsafe { &*NOW.get() };
            let chunk = &scope.open[0].chunk;
            assert_eq!(chunk.notes.len(), at + 1, "call {at}: a note");
            check::apply(&mut dry, chunk, &chunk.notes[at]);
            assert_eq!(dry.set_by_title(), today.set_by_title(), "call {at}: {:?}", chunk.notes[at]);
            assert_ne!(today.set_by_title(), before, "call {at} changes nothing that is compared");
            at += 1;
        }
    });
    assert_eq!(scope.calls, at as u64);
    // (Views that went into the state as they were: none is there now.)
    assert!(rtv_record(view_slot(0)).is_none());
    assert_eq!(dry.copy_of_set().set_by_title(), dry.set_by_title());
}

// ---- from when on ----

/// Before the gate opens a call is made at once and leaves nothing behind; from then on every one
/// is written down, in the middle of a list too, and the gate is not asked again.
#[test]
fn nothing_is_written_down_before_the_gate_opens() {
    let asked = std::rc::Rc::new(Cell::new(0));
    let gate = {
        let asked = asked.clone();
        move || {
            asked.set(asked.get() + 1);
            asked.get() == 3
        }
    };
    let list = paper();
    let mut scope = Scope::new(&ALONE);
    scope.gate = Some(Box::new(gate));
    let scope = Box::into_raw(Box::new(scope));
    NOW.set(scope);
    // (What each answers: 1 made at once, 0 written down.)
    let made: Vec<i32> =
        (0..5).map(|n| call(list, 0, |page| page.note(Note::Topology(n)), || 1)).collect();
    NOW.set(null_mut());
    // SAFETY: made above, and no call is being written.
    let scope = unsafe { Box::from_raw(scope) };
    assert_eq!(made, [1, 1, 0, 0, 0]);
    assert_eq!((asked.get(), scope.calls, scope.open.len()), (3, 3, 1));
    assert_eq!(scope.open[0].chunk.notes, [2, 3, 4].map(Note::Topology));
    assert!(scope.gate.is_none());
}

// ---- what is kept for them ----

/// An object of which the references alone are looked at. (Apart: each has a place of its own in
/// what was named last.)
#[repr(align(64))]
struct Apart(Object);

static COUNTED: Table<3> = Table([null(), add_ref as *const (), release as *const ()]);

/// Two objects nobody counts.
fn object(i: usize) -> This {
    static OBJECTS: [Apart; 2] = [Apart(Object::new(&COUNTED)), Apart(Object::new(&COUNTED))];
    &raw const OBJECTS[i].0
}

#[test]
fn an_object_is_there_until_the_calls_that_name_it_are_made() {
    static OBJECTS: [Apart; 3] =
        [Apart(Object::new(&COUNTED)), Apart(Object::new(&COUNTED)), Apart(Object::new(&COUNTED))];
    let [held, gone, nobodys] = OBJECTS.each_ref().map(|apart| &raw const apart.0);
    assert_eq!((add_ref(held), add_ref(gone)), (1, 1));
    let (mut chunk, mut pins) = (Chunk::default(), Pins::default());
    let mut page = Page { chunk: &mut chunk, pins: &mut pins };
    for object in [held, gone, nobodys, held, null()] {
        page.pin(object as usize);
    }
    // The title lets go of one that calls still name: it is there by ours.
    assert_eq!(release(gone), 1);
    assert_eq!(pins.let_go(), (2, 1));
    assert_eq!(pins.let_go(), (0, 0));
    assert_eq!((add_ref(held), add_ref(gone), add_ref(nobodys)), (2, 1, 1));
}

#[test]
fn a_write_meets_the_persistent_tables_the_calls_bind() {
    let mut pins = Pins::default();
    pins.bind(0x1000, || Some(0x1100));
    pins.bind(0x5000, || None);
    let writes = [(0xFE0, 32), (0xFE0, 33), (0x10E0, 32), (0x1100, 32), (0x5000, 32)];
    let meets = |pins: &Pins| writes.map(|(at, len)| pins.meets(at, len));
    assert_eq!(meets(&pins), [false, true, true, false, false]);
    // (A list the task goes on with has it bound still.)
    pins.let_go();
    assert_eq!(meets(&pins), [false, true, true, false, false]);
    assert_eq!(pins.span(), Some((0x1000, 0x1100)));
    pins.bind(0x800, || Some(0x820));
    assert_eq!((pins.span(), Pins::default().span()), (Some((0x800, 0x1100)), None));
}

// ---- the order ----

/// A chunk of `works` draws that say `n`.
fn numbered(n: u32, works: u32) -> Chunk {
    let (mut chunk, mut pins) = (Chunk::default(), Pins::default());
    let mut page = Page { chunk: &mut chunk, pins: &mut pins };
    for _ in 0..works {
        page.note(Note::Draw([n, 0, 0, 0]));
    }
    chunk
}

fn number(chunk: &Chunk) -> u32 {
    match chunk.notes[0] {
        Note::Draw([n, ..]) => n,
        other => unreachable!("{other:?}"),
    }
}

#[test]
fn a_closed_list_is_whole_in_the_line() {
    let (closed, open) = (paper(), paper());
    let draw = |n: u32| Note::Draw([n, 1, 0, 0]);
    let scope = written(|| {
        for n in 0..20 {
            title!(closed, 12, u32: n, u32: 1, u32: 0, u32: 0);
            title!(open, 12, u32: 100 + n, u32: 1, u32: 0, u32: 0);
        }
        assert_eq!(title!(closed, 9 -> HRESULT), S_OK);
    });
    assert_eq!(scope.open.iter().map(|o| o.list).collect::<Vec<_>>(), [open as usize]);
    let line = the_line().take(scope.id);
    let of = |list: This| -> Vec<Note> {
        line.iter().filter(|(l, _)| *l == list as usize).flat_map(|(_, chunk)| chunk.notes.clone()).collect()
    };
    let whole: Vec<Note> = (0..20).map(draw).chain([Note::Close]).collect();
    assert_eq!(of(closed), whole);
    // Of the other the rest is the task's still.
    let mut rest = of(open);
    assert_eq!(rest.len(), 16);
    rest.extend(&scope.open[0].chunk.notes);
    assert_eq!(rest, (100..120).map(draw).collect::<Vec<_>>());
    // Neither is made: whoever goes into one waits.
    assert_eq!([closed, open].map(|list| noted(list).load(Ordering::Relaxed)), [1, 1]);
}

/// Another thread goes into a list only once nothing written of it is left to be made: what stands
/// in the line it makes itself, though the task that wrote it goes on and nobody else makes any;
/// what does not, it waits for, however late it comes.
#[test]
fn a_list_another_task_wrote_is_not_gone_into_before_it_is_made() {
    static OVER: AtomicBool = AtomicBool::new(false);
    fn make(list: usize, chunk: &Chunk) {
        if chunk.notes.last() == Some(&Note::Close) {
            made(list as This);
        }
    }
    let line = Line::new(make, |_| ());
    let (closed, open) = (paper(), paper());
    for list in [closed, open] {
        noted(list).store(1, Ordering::Relaxed);
    }
    let mut end = Chunk::default();
    end.notes.push(Note::Close);
    line.send(1, closed as usize, numbered(0, 3), false);
    line.send(1, closed as usize, end, false);
    line.send(1, open as usize, numbered(1, 3), false);
    wait_for(&line, closed, Duration::ZERO);
    assert_eq!([closed, open].map(|list| noted(list).load(Ordering::Relaxed)), [0, 1]);

    let there = open as usize;
    let task = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        OVER.store(true, Ordering::Release);
        made(there as This);
    });
    // (Said to take long from the first millisecond on.)
    wait_for(&line, open, Duration::from_millis(1));
    assert!(OVER.load(Ordering::Acquire));
    assert!(line.is_empty());
    task.join().unwrap();
}

#[test]
fn who_waits_makes_what_nobody_has_the_longest_first() {
    static MADE: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
    fn make(list: usize, chunk: &Chunk) {
        MADE.lock().unwrap().push((list, number(chunk)));
    }
    let line = Line::new(make, |_| ());
    line.send(1, 10, numbered(0, 1), true);
    line.send(1, 20, numbered(1, 3), true);
    line.send(2, 10, numbered(2, 9), true);
    line.send(1, 10, numbered(3, 1), true);
    let wait = line.finish(true, |owner, _| owner == 1);
    assert_eq!((wait.made, wait.standing), (2, Duration::ZERO));
    assert_eq!(*MADE.lock().unwrap(), [(20, 1), (10, 0), (10, 3)]);
    // The other task's stands, until its list is asked for.
    assert!(!line.is_empty());
    assert_eq!(line.finish(true, |_, list| list == 20), Wait::default());
    assert_eq!(line.finish(true, |_, list| list == 10).made, 1);
    assert_eq!(MADE.lock().unwrap().last(), Some(&(10, 2)));
    assert!(line.is_empty());
}

#[test]
fn every_list_is_made_in_its_order_whoever_makes_it() {
    const LISTS: usize = 5;
    const CHUNKS: u32 = 40;
    /// How many chunks of each list are made; whether one is being made; what was out of order.
    static NEXT: [AtomicU32; LISTS] = [const { AtomicU32::new(0) }; LISTS];
    static BUSY: [AtomicBool; LISTS] = [const { AtomicBool::new(false) }; LISTS];
    static WRONG: AtomicU32 = AtomicU32::new(0);
    fn make(list: usize, chunk: &Chunk) {
        let alone = !BUSY[list].swap(true, Ordering::AcqRel);
        let next = NEXT[list].fetch_add(1, Ordering::AcqRel);
        if !alone || next != number(chunk) {
            WRONG.fetch_add(1, Ordering::Relaxed);
        }
        BUSY[list].store(false, Ordering::Release);
    }
    static LINE: Line = Line::new(make, |_| ());
    for _ in 0..3 {
        std::thread::spawn(|| LINE.work(false, || true));
    }
    for round in 1..=20u64 {
        for next in &NEXT {
            next.store(0, Ordering::Release);
        }
        for chunk in 0..CHUNKS {
            for list in 0..LISTS {
                LINE.send(round, list, numbered(chunk, 1 + list as u32), true);
            }
        }
        LINE.finish(round % 2 == 0, |owner, _| owner == round);
        assert_eq!(NEXT.each_ref().map(|next| next.load(Ordering::Acquire)), [CHUNKS; LISTS]);
    }
    assert_eq!(WRONG.load(Ordering::Relaxed), 0);
    assert!(LINE.is_empty());
}

#[test]
fn a_slow_core_hands_the_rest_of_a_list_over() {
    static MADE: Mutex<Vec<(u32, std::thread::ThreadId)>> = Mutex::new(Vec::new());
    static BEGUN: AtomicBool = AtomicBool::new(false);
    /// The first chunk takes until somebody waits.
    fn make(_: usize, chunk: &Chunk) {
        if number(chunk) == 0 {
            BEGUN.store(true, Ordering::Release);
            while !LINE.is_waited_for() {
                std::thread::yield_now();
            }
        }
        MADE.lock().unwrap().push((number(chunk), std::thread::current().id()));
    }
    static LINE: Line = Line::new(make, |_| ());
    std::thread::spawn(|| LINE.work(false, || true));
    let me = std::thread::current().id();
    for fast in [true, false] {
        BEGUN.store(false, Ordering::Release);
        for n in 0..4 {
            LINE.send(1, 1, numbered(n, 2), true);
        }
        while !BEGUN.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        let wait = LINE.finish(fast, |owner, _| owner == 1);
        let made = std::mem::take(&mut *MADE.lock().unwrap());
        // In order, by the one that began it, or from the second on by the one that asked.
        assert_eq!(made.iter().map(|m| m.0).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!(made.iter().map(|m| m.1 == me).collect::<Vec<_>>(), [false, fast, fast, fast]);
        assert_eq!(wait.made, u32::from(fast));
        // What is told of the worker is what it made: two draws a chunk.
        let (works, time) = LINE.worked();
        assert_eq!(works, if fast { 2 } else { 8 });
        assert!(time > Duration::ZERO && LINE.worked() == (0, Duration::ZERO));
    }
}

// ---- after the task ----

/// A task that has closed its lists ends with them as they are; with one open, or without the
/// switch, all is to be made as it ends.
#[test]
fn a_task_ends_with_its_lists_closed_and_not_made() {
    let draw = |list: This| title!(list, 12, u32: 3, u32: 1, u32: 0, u32: 0);
    let close = |list: This| assert_eq!(title!(list, 9 -> HRESULT), S_OK);
    let (first, second) = (paper(), paper());
    let mut scope = written_by(&LATE, || {
        for list in [first, second] {
            draw(list);
            close(list);
        }
    });
    assert!(scope.leave() && !scope.written);
    assert!(the_line().any_left());
    let made: Vec<_> = the_line().take(scope.id).into_iter().map(|(list, chunk)| (list, chunk.notes)).collect();
    let whole = || vec![Note::Draw([3, 1, 0, 0]), Note::Close];
    assert_eq!(made, [(first as usize, whole()), (second as usize, whole())]);
    // (Not made: whoever goes into one waits.)
    assert_eq!([first, second].map(|list| noted(list).load(Ordering::Relaxed)), [1, 1]);

    let (closed, open) = (paper(), paper());
    let mut scope = written_by(&LATE, || {
        draw(closed);
        close(closed);
        draw(open);
    });
    assert!(!scope.leave() && scope.written);
    assert_eq!((scope.open.len(), the_line().take(scope.id).len()), (1, 1));

    let list = paper();
    let mut scope = written(|| {
        draw(list);
        close(list);
    });
    assert!(!scope.leave() && scope.written);
    assert_eq!(the_line().take(scope.id).len(), 1);
    // One that wrote nothing leaves nothing.
    assert!(written_by(&LATE, || ()).leave());
}

#[test]
fn a_task_that_is_through_goes_with_the_last_of_its_lists() {
    static MADE: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
    /// How many calls had been made as each task's objects were let go of.
    static GONE: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    fn make(list: usize, chunk: &Chunk) {
        MADE.lock().unwrap().push((list, number(chunk)));
    }
    let line = Line::new(make, |_| GONE.lock().unwrap().push(MADE.lock().unwrap().len()));
    // Of a task whose lists are all made nothing stands.
    line.send(7, 70, numbered(0, 1), true);
    assert_eq!(line.finish(true, |_, list| list == 70).made, 1);
    assert_eq!((line.leave(7, Pins::default()), line.any_left()), (0, false));
    assert_eq!(*GONE.lock().unwrap(), [1]);

    for (list, n, works) in [(10, 1, 1), (20, 2, 3), (10, 3, 1)] {
        line.send(1, list, numbered(n, works), true);
    }
    assert_eq!((line.leave(1, Pins::default()), line.any_left()), (2, true));
    // One list is submitted: it alone is made, in its order.
    let wait = line.finish(true, |_, list| list == 10);
    assert_eq!((wait.made, wait.standing), (1, Duration::ZERO));
    assert_eq!(MADE.lock().unwrap()[1..], [(10, 1), (10, 3)]);
    assert!(line.any_left() && !line.is_empty() && GONE.lock().unwrap().len() == 1);
    // Then the other, and with it what the task kept.
    assert_eq!(line.finish(true, |_, list| list == 20).made, 1);
    assert!(!line.any_left() && line.is_empty());
    assert_eq!(*GONE.lock().unwrap(), [1, 4]);
    assert_eq!(line.finish(true, |_, _| true), Wait::default());
}

/// Nobody needs to ask for them: a thread of ours makes what a task has left, and lets go of what
/// it kept.
#[test]
fn a_thread_of_ours_makes_what_a_task_has_left() {
    static MADE: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    static GONE: AtomicU32 = AtomicU32::new(0);
    static ENDED: AtomicBool = AtomicBool::new(false);
    /// The first call is under way until the task has ended.
    fn make(_: usize, chunk: &Chunk) {
        while !ENDED.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        MADE.lock().unwrap().push(number(chunk));
    }
    static LINE: Line = Line::new(make, |_| {
        GONE.fetch_add(1, Ordering::Release);
    });
    std::thread::spawn(|| LINE.work(true, || true));
    for n in 0..6 {
        LINE.send(1, 1 + n as usize % 2, numbered(n, 1), true);
    }
    assert_eq!(LINE.leave(1, Pins::default()), 2);
    ENDED.store(true, Ordering::Release);
    while GONE.load(Ordering::Acquire) == 0 {
        std::thread::yield_now();
    }
    assert!(LINE.is_empty() && !LINE.any_left());
    let made = MADE.lock().unwrap();
    // Each list in its order.
    for list in 0..2 {
        let of: Vec<u32> = made.iter().copied().filter(|n| n % 2 == list).collect();
        assert_eq!(of, [list, list + 2, list + 4]);
    }
}

#[test]
fn the_task_that_began_first_is_made_first() {
    let line = Line::new(|_, _| (), |_| ());
    line.send(5, 10, numbered(0, 9), true);
    line.send(4, 20, numbered(1, 1), true);
    line.send(4, 30, numbered(2, 3), true);
    assert_eq!(line.next(true), Some((4, 30)));
    // (Where every task's lists are made as it ends: the longest.)
    assert_eq!(line.next(false), Some((5, 10)));
    line.finish(true, |owner, _| owner == 4);
    assert_eq!(line.next(true), Some((5, 10)));
}

#[test]
fn a_write_into_a_table_finds_the_tasks_that_are_through_and_bind_it() {
    let line = Line::new(|_, _| (), |_| ());
    let binds = |table: u64| {
        let mut pins = Pins::default();
        pins.bind(table, || Some(table + 0x100));
        pins
    };
    let writes = [(0x10E0, 32), (0x5000, 8), (0x3000, 8), (0x1000, 0x4001), (0x5100, 8)];
    let found = || writes.map(|(at, len)| line.left_binding(at, len));
    assert!(found().iter().all(Vec::is_empty));
    for (owner, table) in [(1, 0x1000), (2, 0x5000)] {
        line.send(owner, owner as usize, numbered(0, 1), true);
        assert_eq!(line.leave(owner, binds(table)), 1);
    }
    assert_eq!(found(), [vec![1], vec![2], vec![], vec![1, 2], vec![]]);
    // As its calls are made the table is the title's to write.
    line.finish(true, |owner, _| owner == 1);
    assert_eq!(found(), [vec![], vec![2], vec![], vec![2], vec![]]);
    line.finish(true, |owner, _| owner == 2);
    assert!(found().iter().all(Vec::is_empty));
}

/// Memory is given back behind tasks that have left lists: those are made while the layer still
/// knows the buffers they name. The lists of a task that goes on are not asked for.
#[test]
fn memory_goes_behind_what_the_tasks_that_are_through_have_left() {
    /// The buffers the layer knows, each by the number of the list that names it.
    static KNOWN: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    /// Each list made, and whether its buffer was known then.
    static MADE: Mutex<Vec<(usize, bool)>> = Mutex::new(Vec::new());
    fn make(list: usize, _: &Chunk) {
        let known = KNOWN.lock().unwrap().contains(&list);
        MADE.lock().unwrap().push((list, known));
    }
    let made = || {
        let mut made = std::mem::take(&mut *MADE.lock().unwrap());
        made.sort();
        made
    };
    let line = Line::new(make, |_| ());
    // As the title's releases do it: the wait, then the buffer is let go of.
    let release = |buffer: usize| {
        let wait = make_left(&line, || true);
        KNOWN.lock().unwrap().retain(|&known| known != buffer);
        wait.map(|wait| wait.made)
    };
    KNOWN.lock().unwrap().extend([10, 20, 30, 40]);
    for (owner, list) in [(1, 10), (1, 20), (2, 30)] {
        line.send(owner, list, numbered(0, 1), true);
    }
    assert_eq!((release(40), made()), (None, vec![]), "no task is through");
    assert_eq!(line.leave(1, Pins::default()), 2);
    assert_eq!((release(10), made()), (Some(2), vec![(10, true), (20, true)]));
    assert!(!line.any_left() && !line.is_empty());
    assert_eq!((release(20), made()), (None, vec![]), "nothing is left to wait for");
    assert_eq!(line.leave(2, Pins::default()), 1);
    assert_eq!((release(30), made()), (Some(1), vec![(30, true)]));
    assert!(line.is_empty());
}

/// Every way in which the title gives memory back comes to [`released`] before the layer lets go
/// of anything there, and before a lock the making of a list may take.
#[test]
fn every_way_memory_is_given_back_waits_first() {
    let ways = [
        (include_str!("../../pieces.rs"), "pub fn ended(", "held()"),
        (include_str!("../../wcheap.rs"), "pub fn buffer_releasing(", "released_borrowed("),
        (include_str!("../../wcheap.rs"), "pub fn released(", "uploadaside::settle("),
        (include_str!("../../streamed.rs"), "pub fn released(", "texevents::released("),
        (include_str!("../../mips.rs"), "pub fn release(", "with_mips("),
        (include_str!("../../pager.rs"), "pub unsafe fn free_map(", "Locked::take("),
        (include_str!("../../resource.rs"), "fn resource_release(", "release_boxed::<Resource>("),
    ];
    for (source, way, goes) in ways {
        let body = &source[source.find(way).expect(way)..];
        let body = &body[..body.find("\n}").expect(way)];
        let waits = body.find("crate::list::thin::released();").expect(way);
        assert!(waits < body.find(goes).expect(goes), "{way}");
    }
}

/// `LARP_THIN_CHECK=1` with `LARP_THIN_LATE=1`: what a list's calls named is looked at again as the
/// list is submitted, once.
#[test]
fn what_a_list_names_is_looked_at_as_it_is_submitted() {
    static BYTES: [AtomicU64; 2] = [const { AtomicU64::new(7) }; 2];
    let looks = || BYTES.each_ref().map(|word| check::look_at(word.as_ptr() as u64, 8)).to_vec();
    let begun = |begins: bool| {
        let (mut chunk, mut pins) = (Chunk::default(), Pins::default());
        let mut page = Page { chunk: &mut chunk, pins: &mut pins };
        page.note(if begins { Note::Reset(0) } else { Note::Close });
        chunk
    };
    let (one, other) = (paper(), paper());
    let submitted = |list: This| {
        let counts = || [C::LookedLate, C::ChangedLate].map(|what| COUNT[what as usize].load(Ordering::Relaxed));
        let [looked, changed] = counts();
        check::submitted(&[list]);
        let now = counts();
        [now[0] - looked, now[1] - changed]
    };
    check::stand(one as usize, &begun(true), looks());
    check::stand(other as usize, &begun(true), looks());
    BYTES[1].store(8, Ordering::Relaxed);
    assert_eq!(submitted(one), [2, 1]);
    assert_eq!(submitted(one), [0, 0]);
    // A list that begins again leaves what it had; the rest of one adds to it.
    check::stand(other as usize, &begun(true), looks());
    check::stand(other as usize, &begun(false), looks());
    assert_eq!(submitted(other), [4, 0]);
}

// ---- the switches and the tables ----

#[test]
fn the_switch_names_tasks() {
    let light = || Some(Tasks::These(vec![LIGHT]));
    assert_eq!(parse_tasks(None), None);
    for off in ["", " ", "0", "off", "FALSE", "no"] {
        assert_eq!(parse_tasks(Some(off)), None, "{off}");
    }
    for on in ["light", " Light ", "1", "on", "+0x15b4ab0", "15B4AB0"] {
        assert_eq!(parse_tasks(Some(on)), light(), "{on}");
    }
    // By what the title posts, or by the code that jumps to.
    let posted = 0x15B_4AA0;
    assert_eq!(parse_tasks(Some("0x15b4aa0")), Some(Tasks::These(vec![posted])));
    for named in [posted, LIGHT] {
        assert!(Tasks::These(vec![named]).names(posted, LIGHT));
        assert!(!Tasks::These(vec![named]).names(0x93_CD10, 0x93_CD10));
    }
    assert_eq!(parse_tasks(Some("light, +0x2482660")), Some(Tasks::These(vec![LIGHT, 0x248_2660])));
    let more = [LIGHT, THIRD].into_iter().chain(LONE).collect();
    assert_eq!(parse_tasks(Some("light, Third,lone")), Some(Tasks::These(more)));
    assert_eq!(parse_tasks(Some("light,all")), Some(Tasks::All));
    // (What it does not know is left out.)
    assert_eq!(parse_tasks(Some("lights,0x0")), None);
    assert_eq!(parse_tasks(Some("lights,light")), light());
    assert!(Tasks::All.names(1, 1));
}

#[test]
fn the_threads_and_their_cores() {
    let workers = [None, Some("0"), Some(" 6 "), Some("99"), Some("many")].map(parse_workers);
    assert_eq!(workers, [WORKERS, 0, 6, MOST_WORKERS, WORKERS]);
    assert!(parse_cores(None) && parse_cores(Some("e")) && !parse_cores(Some(" ANY ")));
    assert_eq!(slow_cores(Some(&simulated::owner())), 0x3F_C3FC);
    assert_eq!(slow_cores(Some(&simulated::core_14900k())), 0xFFFF_0000);
    assert_eq!(slow_cores(Some(&simulated::ryzen_9800x3d())), 0);
    assert_eq!(slow_cores(None), 0);
}

#[test]
fn only_these_methods_are_not_todays() {
    let mut slots: Vec<usize> = vec![2, 9, 10, 26, 32, 50, 51, 52, 59, 78, 98, 127, 130, 137];
    slots.extend((12..=15).chain(20..=25).chain(35..=48).chain(68..=72));
    for newer in [false, true] {
        let today = if newer { &NEWER_LIST_FUNCTIONS } else { &LIST_FUNCTIONS };
        let mut expected: Vec<usize> =
            slots.iter().map(|&slot| if newer { newer_slot(slot) } else { slot }).collect();
        if newer {
            expected.extend([142, 146, 148]);
        }
        expected.sort_unstable();
        let differ: Vec<usize> =
            (0..160).filter(|&slot| functions(newer).0[slot] != today.0[slot]).collect();
        assert_eq!(differ, expected);
        assert!(ours(functions(newer).0.as_ptr().cast()) && !ours(today.0.as_ptr().cast()));
    }
}

// ---- on a card ----

#[test]
#[ignore = "requires a D3D12 adapter"]
fn a_list_written_down_ends_as_one_recorded_at_once() {
    const DIRECT: u32 = 0;
    let mut allocator = null();
    assert_eq!(create_allocator(null(), DIRECT, &ALLOCATOR_IIDS[0], &mut allocator), S_OK);
    // (`thin`: how many calls the gate has made at once before the first is written down, and
    // whether the last of the list is made after the task.)
    let recorded = |thin: Option<(u32, bool)>| {
        let mut list = null();
        assert_eq!(new_list(DIRECT, allocator, null(), &LIST_IIDS[0], &mut list), S_OK);
        assert!(crate::list::host_list(list).is_some());
        // (Lists are made open.)
        assert_eq!(title!(list, 9 -> HRESULT), S_OK);
        let task = thin.map(|(mut left, late)| {
            let mut scope = Scope::new(if late { &LATE } else { &ALONE });
            scope.gate = Some(Box::new(move || {
                let open = left == 0;
                left = left.saturating_sub(1);
                open
            }));
            let mine = Box::into_raw(Box::new(scope));
            NOW.set(mine);
            Task { mine, outer: null_mut() }
        });
        // Twice: a list begun again in one task is made to its end first.
        for _ in 0..2 {
            assert_eq!(title!(list, 10 -> HRESULT, This: allocator, This: null()), S_OK);
            for (_, call) in SETTERS {
                call(list);
            }
            assert_eq!(title!(list, 9 -> HRESULT), S_OK);
        }
        drop(task);
        assert!(NOW.get().is_null());
        let left = u32::from(thin.is_some_and(|(_, late)| late));
        assert_eq!(noted(list).load(Ordering::Acquire), left);
        assert_eq!(the_line().finish(true, |_, l| l == list as usize).made, left);
        assert_eq!(noted(list).load(Ordering::Acquire), 0);
        // SAFETY: a list of ours that nothing records into.
        let state = unsafe { &*(&*list.cast::<List>()).state.get() }.set_by_title();
        assert_eq!(title!(list, 2 -> u32), 0);
        state
    };
    let today = recorded(None);
    for late in [false, true] {
        assert_eq!(recorded(Some((0, late))), today);
        // From the middle of the list on.
        assert_eq!(recorded(Some((7, late))), today);
    }
}
