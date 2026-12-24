// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente gravacao fina (22/12/2026). Desenho e codigo nossos.
//
//! The methods of a list whose calls may be written down ([`functions`]), and the way back:
//! every [`Note`] made into its list by today's method of the same call ([`make`]). Nothing is
//! translated here in a second way.
//!
//! A method here writes its call down, with a copy of all that the call reads as it is made, or
//! leaves it to today's method (`super::call`). A method that is not here is today's own; it
//! comes into the list behind what was written before it (`super::before`, in the list's
//! accessors).

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

use super::notes::{Chunk, Note, Page};
use super::{before, call};
use crate::descriptor::{dsv_record, rtv_record};
use crate::draw::{IndexView, VertexView};
use crate::list::{self as today, Barrier, Rect, state};
use crate::object::{HRESULT, S_OK, Table, This};

/// `method(arguments) = today's, |page| how it is written down`, for the methods that answer
/// nothing. False of the last: it is not, and today's makes the call at once.
macro_rules! written {
    ($($name:ident($($arg:ident: $of:ty),*) = $today:path, |$page:ident| $write:expr;)*) => {$(
        extern "system" fn $name(this: This, $($arg: $of),*) {
            call(this, (), |$page| $write, || $today(this, $($arg),*))
        }
    )*};
}

written! {
    draw(vertices: u32, instances: u32, first: u32, first_instance: u32) = state::draw, |page|
        page.note(Note::Draw([vertices, instances, first, first_instance]));
    draw_indexed(indices: u32, instances: u32, first: u32, base: i32, first_instance: u32) = state::draw_indexed, |page|
        page.note(Note::DrawIndexed([indices, instances, first, base as u32, first_instance]));
    dispatch(x: u32, y: u32, z: u32) = state::dispatch, |page| page.note(Note::Dispatch([x, y, z]));
    dispatch_x(x: u32, y: u32, z: u32, flags: u32) = today::dispatch_x, |page|
        page.note(Note::DispatchX([x, y, z, flags]));
    dispatch_mesh(x: u32, y: u32, z: u32) = state::dispatch_mesh, |page| page.note(Note::Mesh([x, y, z]));
    // (Today's method reads neither the flags nor the payload.)
    dispatch_mesh_x(x: u32, flags: u64, indirect: u64, payload: u64) = state::dispatch_mesh_x, |page|
        page.note(Note::MeshX { x, indirect });
    execute_indirect(signature: This, max: u32, arguments: This, offset: u64, count: This, count_offset: u64)
        = today::execute_indirect, |page| {
            for object in [signature, arguments, count] {
                page.pin(object as usize);
            }
            let what = page.chunk.put(&[signature as u64, arguments as u64, offset, count as u64, count_offset]);
            page.note(Note::Indirect { max, what })
        };

    set_pipeline(pipeline: This) = today::set_pipeline, |page| {
        page.pin(pipeline as usize);
        page.note(Note::Pipeline(pipeline as usize))
    };
    heaps(count: u32, heaps: *const This) = state::heaps, |page| {
        // SAFETY: the title passes `count` heaps, or none.
        let all = unsafe { page.chunk.keep(heaps, count) };
        for i in 0..all.count as usize {
            let heap = page.chunk.words(all)[i];
            page.pin(heap as usize);
        }
        page.note(Note::Heaps(all))
    };
    compute_table(slot: u32, handle: u64) = state::compute_table, |page| table(page, true, slot, handle);
    graphics_table(slot: u32, handle: u64) = state::graphics_table, |page| table(page, false, slot, handle);
    compute_constant(slot: u32, value: u32, offset: u32) = state::compute_constant, |page|
        constants(page, true, slot, 1, &value, offset);
    graphics_constant(slot: u32, value: u32, offset: u32) = state::graphics_constant, |page|
        constants(page, false, slot, 1, &value, offset);
    compute_constants(slot: u32, count: u32, values: *const u32, offset: u32) = state::compute_constants, |page|
        constants(page, true, slot, count, values, offset);
    graphics_constants(slot: u32, count: u32, values: *const u32, offset: u32) = state::graphics_constants, |page|
        constants(page, false, slot, count, values, offset);
    compute_view(slot: u32, address: u64) = state::compute_view, |page| constant_view(page, true, slot, address);
    graphics_view(slot: u32, address: u64) = state::graphics_view, |page| constant_view(page, false, slot, address);
    compute_srv(slot: u32, address: u64) = state::compute_srv, |page| view(page, true, false, slot, address);
    graphics_srv(slot: u32, address: u64) = state::graphics_srv, |page| view(page, false, false, slot, address);
    compute_uav(slot: u32, address: u64) = state::compute_uav, |page| view(page, true, true, slot, address);
    graphics_uav(slot: u32, address: u64) = state::graphics_uav, |page| view(page, false, true, slot, address);

    index_buffer(view: *const IndexView) = state::index_buffer, |page| {
        // SAFETY: the title passes a view or null.
        let view = unsafe { page.chunk.keep(view, 1) };
        page.note(Note::Index(view))
    };
    vertex_buffers(start: u32, count: u32, views: *const VertexView) = state::vertex_buffers, |page| {
        if views.is_null() {
            page.note(Note::NoVertices { start, count })
        } else {
            // SAFETY: the title passes `count` views.
            let views = unsafe { page.chunk.keep(views, count) };
            page.note(Note::Vertices { start, views })
        }
    };
    topology(topology: u32) = state::topology, |page| page.note(Note::Topology(topology));
    viewports(count: u32, viewports: *const D3D12_VIEWPORT) = state::viewports, |page| {
        // SAFETY: the title passes `count` of them.
        let all = unsafe { page.chunk.keep(viewports, count) };
        page.note(Note::Viewports(all))
    };
    scissors(count: u32, rects: *const RECT) = state::scissors, |page| {
        // SAFETY: the title passes `count` of them.
        let all = unsafe { page.chunk.keep(rects, count) };
        page.note(Note::Scissors(all))
    };
    blend_factor(factor: *const [f32; 4]) = state::blend_factor, |page| {
        // SAFETY: the title passes four floats or null.
        let factor = unsafe { page.chunk.keep(factor, 1) };
        page.note(Note::Blend(factor))
    };
    stencil_ref(reference: u32) = state::stencil_ref, |page| page.note(Note::Stencil(reference));
    depth_bounds(min: f32, max: f32) = state::depth_bounds, |page|
        page.note(Note::DepthBounds([min.to_bits(), max.to_bits()]));
    quad_mask(mask: u64) = state::quad_mask, |page| page.note(Note::QuadMask(mask));

    // (The console reads what a target's handle names as it is set or cleared: `State::target_views`.)
    targets(count: u32, handles: *const u64, one_range: i32, depth: *const u64) = state::targets, |page| {
        // SAFETY: the title passes a handle or null.
        let depth = unsafe { depth.as_ref() }.copied().unwrap_or(0);
        state::target_handles(count, handles, one_range, |handles| {
            page.targets(handles, rtv_record, depth, dsv_record(depth))
        })
    };
    clear_rtv(handle: u64, colour: *const [f32; 4], count: u32, rects: *const Rect) = today::clear_rtv, |page| {
        // SAFETY: the title passes four floats (looked at first) and `count` rectangles or null.
        !colour.is_null() && unsafe { page.clear_colour(rtv_record(handle), colour, rects, count) }
    };
    clear_dsv(handle: u64, flags: u32, depth: f32, stencil: u8, count: u32, rects: *const Rect)
        = today::clear_dsv, |page| {
            // SAFETY: the title passes `count` rectangles or null.
            unsafe { page.clear_depth(dsv_record(handle), (flags, depth, stencil), rects, count) }
        };

    copy_buffer_region(dst: This, dst_offset: u64, src: This, src_offset: u64, len: u64)
        = today::copy_buffer_region, |page| {
            // (The bytes of any other buffer are copied when the list has been submitted.)
            if meets_object(dst, dst_offset, len) || meets_object(src, src_offset, len) {
                return false;
            }
            page.pin(dst as usize);
            page.pin(src as usize);
            let what = page.chunk.put(&[dst as u64, dst_offset, src as u64, src_offset, len]);
            page.note(Note::CopyBuffer(what))
        };
    barrier_groups(count: u32, groups: *const u8) = today::barrier_groups, |page| {
        // SAFETY: the title passes `count` groups with their records.
        count > 0 && unsafe { page.groups(groups, count) }
    };
    write32(address: u64, value: u32, flush: u32, flags: u32) = today::write32, |page|
        !crate::bufobj::meets(address as usize, 4) && page.note(Note::Write32 { address, value });
    write64(address: u64, value: u64, flush: u32, flags: u32) = today::write64, |page|
        !crate::bufobj::meets(address as usize, 8) && page.note(Note::Write64 { address, value, flags });
    // (Today's method reads neither the address nor the size.)
    sync_wait(flags: u32, control: u32, address: u64, size: u64) = today::sync_wait, |page|
        page.note(Note::SyncWait { flags, control });
}

/// The fill a bind takes is the calling thread's last (`crate::tablefill::noted`): it goes with
/// the note.
fn table(page: &mut Page, compute: bool, slot: u32, handle: u64) -> bool {
    let layout = crate::tablefill::noted(handle).unwrap_or(0);
    if layout == 0 {
        page.bind(handle);
    }
    page.note(Note::Table { compute, slot, handle, layout })
}

fn constants(page: &mut Page, compute: bool, slot: u32, count: u32, values: *const u32, offset: u32) -> bool {
    // SAFETY: the title passes `count` values, or none.
    let values = unsafe { page.chunk.keep(values, count) };
    page.note(Note::Constants { compute, slot, offset, values })
}

fn constant_view(page: &mut Page, compute: bool, slot: u32, address: u64) -> bool {
    #[cfg(feature = "diagnostics")]
    crate::writers::view(compute, slot, address, false);
    page.note(Note::View { compute, slot, address, size: 0 })
}

/// The size the engine's setter had for the view is the calling thread's too
/// (`crate::rootsize::bound`).
fn view(page: &mut Page, compute: bool, uav: bool, slot: u32, address: u64) -> bool {
    let size = state::root_size(compute, uav, slot, address);
    page.note(Note::View { compute, slot, address, size })
}

/// Whether `len` bytes at `offset` of a title buffer meet a buffer object: a copy of them is made
/// at once (it takes the object out of its class for every list after, `crate::bufobj`).
fn meets_object(buffer: This, offset: u64, len: u64) -> bool {
    crate::resource::buffer_bytes(buffer)
        .is_some_and(|(data, _)| crate::bufobj::meets((data as usize).saturating_add(offset as usize), len as usize))
}

extern "system" fn barrier(this: This, count: u32, barriers: *const Barrier) -> u32 {
    call(
        this,
        0,
        |page| {
            // SAFETY: the title passes `count` barriers.
            count > 0 && !barriers.is_null() && unsafe { page.barriers(barriers, count) }
        },
        || today::barrier(this, count, barriers),
    )
}

extern "system" fn close(this: This) -> HRESULT {
    call(this, S_OK, |page| page.note(Note::Close), || today::close(this))
}

extern "system" fn reset(this: This, allocator: This, pipeline: This) -> HRESULT {
    call(
        this,
        S_OK,
        |page| {
            if allocator.is_null() {
                return false;
            }
            // (The part of it that is the calling thread's.)
            today::resets(this);
            page.pin(pipeline as usize);
            page.note(Note::Reset(pipeline as usize))
        },
        || today::reset(this, allocator, pipeline),
    )
}

extern "system" fn reset_x(this: This, allocator: This, pipeline: This, _flags: u32) -> HRESULT {
    reset(this, allocator, pipeline)
}

// These look into the list before they come to an accessor of it.

extern "system" fn wait_value(this: This, address: u64, comparison: u32, reference: u32, mask: u32, flags: u32) {
    before(this);
    today::wait_value(this, address, comparison, reference, mask, flags);
}

extern "system" fn wait_value64(this: This, address: u64, comparison: u32, reference: u64, flags: u32) {
    before(this);
    today::wait_value64(this, address, comparison, reference, flags);
}

/// (The title writes into this memory with no call after it, and a view inside it is told by the
/// list's blocks.)
extern "system" fn allocate_upload(this: This, size: u32, alignment: u32) -> *mut u8 {
    before(this);
    today::allocate_upload(this, size, alignment)
}

extern "system" fn release(this: This) -> u32 {
    before(this);
    today::list_release(this)
}

// ---- the tables ----

/// The methods here, by their slots in older titles' lists (`list.rs` has all of them).
const METHODS: &[(usize, *const ())] = &[
    (2, release as *const ()),
    (9, close as *const ()),
    (10, reset as *const ()),
    (12, draw as *const ()),
    (13, draw_indexed as *const ()),
    (14, dispatch as *const ()),
    (15, copy_buffer_region as *const ()),
    (20, topology as *const ()),
    (21, viewports as *const ()),
    (22, scissors as *const ()),
    (23, blend_factor as *const ()),
    (24, stencil_ref as *const ()),
    (25, set_pipeline as *const ()),
    (26, barrier as *const ()),
    (32, heaps as *const ()),
    (35, compute_table as *const ()),
    (36, graphics_table as *const ()),
    (37, compute_constant as *const ()),
    (38, graphics_constant as *const ()),
    (39, compute_constants as *const ()),
    (40, graphics_constants as *const ()),
    (41, compute_view as *const ()),
    (42, graphics_view as *const ()),
    (43, compute_srv as *const ()),
    (44, graphics_srv as *const ()),
    (45, compute_uav as *const ()),
    (46, graphics_uav as *const ()),
    (47, index_buffer as *const ()),
    (48, vertex_buffers as *const ()),
    (50, targets as *const ()),
    (51, clear_dsv as *const ()),
    (52, clear_rtv as *const ()),
    (59, execute_indirect as *const ()),
    (68, depth_bounds as *const ()),
    (69, write32 as *const ()),
    (70, write64 as *const ()),
    (71, wait_value as *const ()),
    (72, wait_value64 as *const ()),
    (78, dispatch_x as *const ()),
    (98, dispatch_mesh_x as *const ()),
    (127, dispatch_mesh as *const ()),
    (130, sync_wait as *const ()),
    (137, reset_x as *const ()),
];

/// Those of newer titles' lists alone, by their slots there.
const NEWER_METHODS: &[(usize, *const ())] = &[
    (142, quad_mask as *const ()),
    (146, barrier_groups as *const ()),
    (148, allocate_upload as *const ()),
];

/// Today's table with the methods here in their slots.
const fn table_of(newer: bool) -> Table<160> {
    let mut f = today::list_table(newer);
    let mut i = 0;
    while i < METHODS.len() {
        let (slot, method) = METHODS[i];
        f[if newer { today::newer_slot(slot) } else { slot }] = method;
        i += 1;
    }
    let mut i = 0;
    while newer && i < NEWER_METHODS.len() {
        f[NEWER_METHODS[i].0] = NEWER_METHODS[i].1;
        i += 1;
    }
    Table(f)
}

static FUNCTIONS: Table<160> = table_of(false);
static NEWER_FUNCTIONS: Table<160> = table_of(true);

pub(super) fn functions(newer: bool) -> &'static Table<160> {
    if newer { &NEWER_FUNCTIONS } else { &FUNCTIONS }
}

// ---- the way back ----

/// Makes the calls of `chunk`, in order, into the list `this`.
pub(super) fn make(this: This, chunk: &Chunk) {
    use crate::cpustages::{Stage, scope};
    let _zone = larp_tracy::zone!("thin lists: make");
    for note in &chunk.notes {
        match *note {
            Note::Reset(pipeline) => {
                let _cs = scope(Stage::LOther);
                today::begin(this, pipeline as This);
            }
            Note::Close => {
                today::close(this);
                super::made(this);
            }
            Note::Pipeline(pipeline) => today::set_pipeline(this, pipeline as This),
            Note::Heaps(heaps) => state::heaps(this, heaps.count, chunk.items(heaps)),
            Note::Table { compute, slot, handle, layout } => {
                // (The bind finds the fill as on the title's thread.)
                crate::tablefill::again(handle, layout);
                if compute {
                    state::compute_table(this, slot, handle);
                } else {
                    state::graphics_table(this, slot, handle);
                }
                crate::tablefill::lift();
            }
            Note::Constants { compute, slot, offset, values } => {
                if compute {
                    state::compute_constants(this, slot, values.count, chunk.items(values), offset);
                } else {
                    state::graphics_constants(this, slot, values.count, chunk.items(values), offset);
                }
            }
            Note::View { compute, slot, address, size } => {
                let _cs = scope(Stage::LView);
                today::with_state_quiet(this, |s| s.set_view(compute, slot, address, size));
            }
            Note::Index(view) => state::index_buffer(this, chunk.items(view)),
            Note::Vertices { start, views } => state::vertex_buffers(this, start, views.count, chunk.items(views)),
            Note::NoVertices { start, count } => state::vertex_buffers(this, start, count, std::ptr::null()),
            Note::Topology(topology) => state::topology(this, topology),
            Note::Viewports(viewports) => state::viewports(this, viewports.count, chunk.items(viewports)),
            Note::Scissors(rects) => state::scissors(this, rects.count, chunk.items(rects)),
            Note::Blend(factor) => state::blend_factor(this, chunk.items(factor)),
            Note::Stencil(reference) => state::stencil_ref(this, reference),
            Note::DepthBounds([min, max]) => state::depth_bounds(this, f32::from_bits(min), f32::from_bits(max)),
            Note::QuadMask(mask) => state::quad_mask(this, mask),
            Note::Targets { handles, views } => {
                let _cs = scope(Stage::LTargets);
                let (handles, views, depth, depth_view) = chunk.targets(handles, views);
                today::with_state(this, |list, s| s.set_targets_read(list, handles, views, depth, depth_view));
            }
            Note::ClearColour { what, rects } => {
                let (view, colour) = chunk.cleared(what);
                today::clear_rtv_of(this, || view, colour.as_ptr().cast(), rects.count, chunk.items(rects));
            }
            Note::ClearDepth { what, rects } => {
                let (view, told) = chunk.cleared(what);
                let (flags, stencil, depth) = (told[0] as u32, (told[0] >> 32) as u8, f32::from_bits(told[1] as u32));
                today::clear_dsv_of(this, || view, (flags, depth, stencil), rects.count, chunk.items(rects));
            }
            Note::Draw([vertices, instances, first, first_instance]) => {
                state::draw(this, vertices, instances, first, first_instance);
            }
            Note::DrawIndexed([indices, instances, first, base, first_instance]) => {
                state::draw_indexed(this, indices, instances, first, base as i32, first_instance);
            }
            Note::Dispatch([x, y, z]) => state::dispatch(this, x, y, z),
            Note::DispatchX([x, y, z, flags]) => today::dispatch_x(this, x, y, z, flags),
            Note::Mesh([x, y, z]) => state::dispatch_mesh(this, x, y, z),
            Note::MeshX { x, indirect } => state::dispatch_mesh_x(this, x, 0, indirect, 0),
            Note::Indirect { max, what } => {
                let [signature, arguments, offset, count, count_offset] = chunk.told::<5>(what);
                let (signature, arguments, count) = (signature as This, arguments as This, count as This);
                today::execute_indirect(this, signature, max, arguments, offset, count, count_offset);
            }
            Note::CopyBuffer(what) => {
                let [dst, dst_offset, src, src_offset, len] = chunk.told::<5>(what);
                today::copy_buffer_region(this, dst as This, dst_offset, src as This, src_offset, len);
            }
            Note::Barriers(barriers) => {
                today::barrier(this, barriers.count, chunk.items(barriers));
            }
            Note::Groups(groups) => {
                let groups = chunk.groups(groups);
                today::barrier_groups(this, groups.len() as u32, groups.as_ptr().cast());
            }
            Note::Write32 { address, value } => today::write32(this, address, value, 0, 0),
            Note::Write64 { address, value, flags } => today::write64(this, address, value, 0, flags),
            Note::SyncWait { flags, control } => today::sync_wait(this, flags, control, 0, 0),
        }
    }
}
