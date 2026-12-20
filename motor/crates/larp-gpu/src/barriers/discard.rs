// FAVELA (fa-lote-forks, 16/12/2026): ideia do OBERON-gg/miranda 4e9163476a
// (`MIRANDA_DISCARD_ZERO`, GPL-3.0); desenho e codigo nossos, adaptados ao
// `title_groups` deste motor.
//
//! `LARP_DISCARD_ZERO=1` (off unless given): a texture the title takes out of
//! the undefined layout with the discard flag, whole, into a layout that no
//! pass fills whole (unordered access, shader resource, common...), is set to
//! zero bits there.
//!
//! The title does that with textures it then writes only in part: on the
//! console the texels no pass wrote read as zero, while the host texture keeps
//! what it held (white 8x8 blocks on car glass on NVIDIA, as OBERON-gg/miranda
//! found: one pass writes part of a 1280x720 R11G11B10 texture discarded
//! straight into unordered access every frame).
//!
//! How: the title entry is recorded to COPY_DEST instead of its layout (from
//! UNDEFINED, with the discard flag: legal), the texture is copied whole from
//! a texture of its description that was never written (committed memory
//! starts zeroed; made without the target, depth and unordered-access flags,
//! so it has no compression state to initialise), and a second barrier takes
//! it from COPY_DEST to the title's layout, with the title's sync and access
//! after. Left as before: a range of the texture (zeroing the rest would lose
//! it), depth, multisample and buffer resources, and the layouts a pass or a
//! copy fills whole (render target, depth write, copy and resolve
//! destinations, the direct and compute queues' copy destinations).
//!
//! Proof: `LARP_DISCARD_ZERO=1: ...` at the start (target `larp_gpu::host`)
//! and one line per new texture description zeroed, with the counts by powers
//! of two.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC,
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_DIMENSION_TEXTURE3D, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
    D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COMMON, D3D12_TEXTURE_LAYOUT_UNKNOWN, ID3D12GraphicsCommandList,
    ID3D12Resource,
};

use windows::core::Interface;

use super::{ACCESS_COPY_DEST, LAYOUT_COPY_DEST, LAYOUT_UNDEFINED, SYNC_COPY, Texture};

/// `D3D12_TEXTURE_BARRIER_FLAG_DISCARD`.
const DISCARD: u32 = 1;

/// Layouts a pass, a copy or a resolve fills whole: render target, depth write, copy
/// destination, resolve destination, the direct queue's and the compute queue's copy
/// destinations.
const FILLED_WHOLE: [u32; 6] = [2, 4, 8, 10, 23, 29];

/// `LARP_DISCARD_ZERO=1`.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = asked(std::env::var_os("LARP_DISCARD_ZERO").as_deref());
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_DISCARD_ZERO=1: textures the title discards whole into a layout no pass fills whole are set to zero bits there (a copy from a zeroed texture of their description)"
            );
        }
        on
    })
}

fn asked(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| {
        let v = v.to_string_lossy();
        let v = v.trim();
        v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes")
    })
}

/// Whether a host texture barrier (after [`super::side`] and the compute list's
/// sanitising) is a discard from the undefined layout into a layout no pass fills whole.
pub(crate) fn candidate(t: &Texture) -> bool {
    t.layout[0] == LAYOUT_UNDEFINED
        && t.flags & DISCARD != 0
        && t.layout[1] != LAYOUT_UNDEFINED
        && !FILLED_WHOLE.contains(&t.layout[1])
}

/// Whether the range `sub` of a barrier names every subresource of a texture described by
/// `d` (the whole texture by index, or a range of all mips, slices and the first plane on:
/// a texture this takes is never depth, so it has one plane).
fn covers_all(sub: [u32; 6], d: &D3D12_RESOURCE_DESC) -> bool {
    let [index, mips, first_slice, slices, first_plane, planes] = sub;
    if mips == 0 {
        return index == u32::MAX || (index == 0 && d.MipLevels <= 1 && d.DepthOrArraySize <= 1);
    }
    let array = if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 1 } else { u32::from(d.DepthOrArraySize) };
    index == 0 && mips >= u32::from(d.MipLevels.max(1)) && first_slice == 0 && slices >= array && first_plane == 0 && planes >= 1
}

/// Whether a texture of description `d` may be zeroed by a whole copy (2D or 3D, one
/// sample, not depth).
fn zeroable(d: &D3D12_RESOURCE_DESC) -> bool {
    d.SampleDesc.Count <= 1
        && d.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL.0 == 0
        && matches!(d.Dimension, D3D12_RESOURCE_DIMENSION_TEXTURE2D | D3D12_RESOURCE_DIMENSION_TEXTURE3D)
}

/// Description key of a zeroed texture (width, height, depth or slices, mips, format,
/// dimension).
type Key = (u64, u32, u16, u16, i32, i32);

/// The zeroed textures, by description: never written, read in the common layout.
static ZEROS: Mutex<Option<HashMap<Key, ID3D12Resource>>> = Mutex::new(None);
/// Zeroings by description, for the proof lines.
static SEEN: Mutex<Option<HashMap<Key, u64>>> = Mutex::new(None);
/// All zeroings, and candidates left (a range, a depth or multisample texture, or the
/// zeroed texture could not be made).
static ZEROED: AtomicU64 = AtomicU64::new(0);
static LEFT: AtomicU64 = AtomicU64::new(0);

/// The never-written texture of `d`'s description, made at the first ask.
fn source(d: &D3D12_RESOURCE_DESC) -> Option<ID3D12Resource> {
    let key = (d.Width, d.Height, d.DepthOrArraySize, d.MipLevels, d.Format.0, d.Dimension.0);
    let mut zeros = ZEROS.lock().unwrap_or_else(|e| e.into_inner());
    let zeros = zeros.get_or_insert_with(HashMap::new);
    if let Some(z) = zeros.get(&key) {
        return Some(z.clone());
    }
    let host = crate::host::host()?;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut desc = *d;
    desc.Layout = D3D12_TEXTURE_LAYOUT_UNKNOWN;
    desc.Flags = D3D12_RESOURCE_FLAG_NONE;
    desc.Alignment = 0;
    let mut out: Option<ID3D12Resource> = None;
    // SAFETY: plain creation. A committed resource's memory starts zeroed (no
    // D3D12_HEAP_FLAG_CREATE_NOT_ZEROED), and with no target or unordered-access flag
    // the texture has no compression state to initialise.
    let made = unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut out) };
    let out = out.filter(|_| made.is_ok())?;
    crate::hostmem::committed(crate::hostmem::Pool::Textures, &heap, &out);
    zeros.insert(key, out.clone());
    Some(out)
}

/// One discard the caller found ([`candidate`]): its barrier is turned to COPY_DEST, and
/// the barrier that takes it on to the title's layout after the copy is given back with
/// the texture to copy from. `None`: left as it was (counted).
pub(crate) fn split(t: &mut Texture) -> Option<(Texture, ID3D12Resource, ID3D12Resource)> {
    // SAFETY: the barrier borrows a live host texture (the caller holds it).
    let texture = unsafe { ID3D12Resource::from_raw_borrowed(&t.resource) }?.clone();
    // SAFETY: a live texture.
    let d = unsafe { texture.GetDesc() };
    if !zeroable(&d) || !covers_all(t.sub, &d) {
        LEFT.fetch_add(1, Relaxed);
        return None;
    }
    let Some(zero) = source(&d) else {
        LEFT.fetch_add(1, Relaxed);
        return None;
    };
    let then = Texture {
        sync: [SYNC_COPY, t.sync[1]],
        access: [ACCESS_COPY_DEST, t.access[1]],
        layout: [LAYOUT_COPY_DEST, t.layout[1]],
        resource: t.resource,
        sub: t.sub,
        flags: 0,
    };
    t.sync[1] = SYNC_COPY;
    t.access[1] = ACCESS_COPY_DEST;
    t.layout[1] = LAYOUT_COPY_DEST;
    noted(&d, then.layout[1]);
    Some((then, texture, zero))
}

/// Records the copies of the zeroings `zeroed` gave by [`split`] (their textures in
/// COPY_DEST), then the barriers to the title's layouts.
pub(crate) fn record(list: &crate::host::HostList, zeroed: &[(Texture, ID3D12Resource, ID3D12Resource)]) {
    crate::cardzones::own(list, "layer: discarded textures zeroed");
    let cl: &ID3D12GraphicsCommandList = &list.list;
    for (_, texture, zero) in zeroed {
        // SAFETY: an open list; two live textures of one description, the destination in
        // COPY_DEST, the source never written and in the common layout.
        unsafe { cl.CopyResource(texture, zero) };
    }
    let thens: Vec<Texture> = zeroed.iter().map(|z| z.0).collect();
    super::record(&list.list7, &[], &thens);
}

fn noted(d: &D3D12_RESOURCE_DESC, layout: u32) {
    let n = ZEROED.fetch_add(1, Relaxed) + 1;
    let key = (d.Width, d.Height, d.DepthOrArraySize, d.MipLevels, d.Format.0, d.Dimension.0);
    let first = {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        let e = seen.get_or_insert_with(HashMap::new).entry(key).or_insert(0);
        *e += 1;
        *e == 1
    };
    if first {
        tracing::info!(
            target: "larp_gpu::host",
            format = d.Format.0,
            width = d.Width,
            height = d.Height,
            depth_or_slices = d.DepthOrArraySize,
            mips = d.MipLevels,
            flags = d.Flags.0,
            layout_after = layout,
            "LARP_DISCARD_ZERO: a new description of texture zeroed at its discard"
        );
    }
    if n.is_power_of_two() && n >= 64 {
        let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows: Vec<_> = seen.iter().flat_map(|m| m.iter()).map(|(k, v)| (*k, *v)).collect();
        drop(seen);
        rows.sort_by_key(|r| std::cmp::Reverse(r.1));
        let rows: Vec<String> = rows.iter().take(16).map(|((w, h, s, m, f, _), c)| format!("f{f} {w}x{h}x{s} m{m} n{c}")).collect();
        tracing::info!(target: "larp_gpu::host", zeroed = n, left = LEFT.load(Relaxed), top = ?rows, "LARP_DISCARD_ZERO: textures zeroed so far");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(dimension: windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DIMENSION, depth: u16, mips: u16) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC { Dimension: dimension, DepthOrArraySize: depth, MipLevels: mips, ..Default::default() }
    }

    #[test]
    fn discard_zero_covers_all_subresources_only() {
        let d = desc(D3D12_RESOURCE_DIMENSION_TEXTURE2D, 1, 1);
        assert!(covers_all(super::super::WHOLE, &d));
        assert!(covers_all([0, 0, 0, 0, 0, 0], &d));
        assert!(covers_all([0, 1, 0, 1, 0, 1], &d));
        let d = desc(D3D12_RESOURCE_DIMENSION_TEXTURE2D, 6, 4);
        assert!(covers_all(super::super::WHOLE, &d));
        assert!(covers_all([0, 4, 0, 6, 0, 1], &d));
        assert!(!covers_all([0, 3, 0, 6, 0, 1], &d));
        assert!(!covers_all([0, 4, 1, 5, 0, 1], &d));
        assert!(!covers_all([2, 0, 0, 0, 0, 0], &d));
        assert!(!covers_all([0, 0, 0, 0, 0, 0], &d));
        let d = desc(D3D12_RESOURCE_DIMENSION_TEXTURE3D, 32, 1);
        assert!(covers_all([0, 1, 0, 1, 0, 1], &d));
    }

    #[test]
    fn discard_zero_takes_only_discards_from_undefined_into_partly_written_layouts() {
        let t = |before: u32, after: u32, flags: u32| Texture {
            sync: [0, 0],
            access: [0, 0],
            layout: [before, after],
            resource: std::ptr::null_mut(),
            sub: super::super::WHOLE,
            flags,
        };
        // Unordered access, generic read (the host's shader resource), common: taken.
        assert!(candidate(&t(LAYOUT_UNDEFINED, 3, DISCARD)));
        assert!(candidate(&t(LAYOUT_UNDEFINED, 1, DISCARD)));
        assert!(candidate(&t(LAYOUT_UNDEFINED, 0, DISCARD)));
        // No discard flag, not from undefined, or into a layout a pass fills whole: left.
        assert!(!candidate(&t(LAYOUT_UNDEFINED, 3, 0)));
        assert!(!candidate(&t(0, 3, DISCARD)));
        for l in FILLED_WHOLE {
            assert!(!candidate(&t(LAYOUT_UNDEFINED, l, DISCARD)));
        }
        assert!(!candidate(&t(LAYOUT_UNDEFINED, LAYOUT_UNDEFINED, DISCARD)));
    }

    #[test]
    fn discard_zero_switch_values() {
        assert!(asked(Some(std::ffi::OsStr::new("1"))));
        assert!(asked(Some(std::ffi::OsStr::new("on"))));
        assert!(!asked(Some(std::ffi::OsStr::new("0"))));
        assert!(!asked(None));
    }
}
