// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente corte (20/12/2026). Desenho e codigo nossos.
//
//! `LARP_RT_BUILD_CENSUS=1` (off unless given), measurement only: which
//! bottom levels the title updates, and which of those updates moved
//! nothing.
//!
//! The title's updates read vertices its shaders write on the card, so no
//! check of title memory can tell whether an update's input changed (the
//! census of 16/12: all of them unknown). The card can: the pass that copies
//! a bottom level's positions for the hits' corners writes them where the
//! update before left them, so with the census it reads what is there first
//! and, where a triangle differs, writes the update's number at the update's
//! place in a buffer the CPU reads ([`note`], the pass's `CENSUS` lines). An
//! update whose number is not there some frames later had the triangles of
//! the update before it, bit by bit.
//!
//! The reads cost the pass some time, so a run with it does not measure
//! milliseconds. The picture is the same.

use super::*;

/// `LARP_RT_BUILD_CENSUS=1`.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_RT_BUILD_CENSUS");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_RT_BUILD_CENSUS=1: the title's structure updates are compared on the card with the ones before (measurement only)"
            );
        }
        on
    })
}

/// The pass that writes the positions, with the comparison.
pub(super) fn source() -> String {
    format!("#define CENSUS 1\n{TRIANGLES}")
}

/// Its root: [`TRIANGLES_ROOT`] and the buffer of the updates that moved.
pub(super) const ROOT: RootShape = RootShape { constants: 16, srvs: 3, uavs: 2 };

/// Updates told apart at once: the buffer's dwords, taken in turn.
const PLACES: u32 = 1 << 16;

/// An update is read this many frames after it was recorded.
const FRAMES: u64 = 8;

/// One recorded update.
struct Update {
    number: u32,
    frame: u64,
    dest: u64,
    triangles: u64,
}

/// What is known of one structure since the last report.
#[derive(Default, Clone, Copy)]
struct Of {
    updates: u32,
    still: u32,
    triangles: u64,
}

struct Census {
    buffer: ID3D12Resource,
    gpu: u64,
    data: *const u32,
    next: u32,
    waiting: std::collections::VecDeque<Update>,
    /// Where each structure's positions were written last: an update is
    /// compared only with one of the same structure.
    written: HashMap<u64, u64>,
    /// Builds and updates with nothing of their own to compare with.
    first: u64,
}

// SAFETY: a D3D12 object and the mapping of its memory, held for the process's life.
unsafe impl Send for Census {}

static CENSUS: Mutex<Option<Census>> = Mutex::new(None);

/// Before the passes of `job`'s copy of positions into `range` are recorded
/// on `l`: the place and the number the pass gets. Binds the buffer. The number is 0
/// where there is no buffer, and the pass then writes to none (nothing is bound there).
pub(super) fn note(l: &HostList, job: &Job, range: &Range) -> (u32, u32) {
    if !on() {
        return (0, 0);
    }
    let mut c = CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    if c.is_none() {
        let Some((buffer, data)) =
            host().and_then(|h| h.shared_buffer(crate::hostmem::Pool::RayTracing, u64::from(PLACES) * 4))
        else {
            return (0, 0);
        };
        // SAFETY: the mapping of a buffer of that many bytes; a live buffer.
        let gpu = unsafe {
            std::ptr::write_bytes(data, 0, PLACES as usize * 4);
            buffer.GetGPUVirtualAddress()
        };
        *c = Some(Census {
            buffer,
            gpu,
            data: data.cast::<u32>().cast_const(),
            next: 0,
            waiting: Default::default(),
            written: Default::default(),
            first: 0,
        });
    }
    let Some(c) = c.as_mut() else { return (0, 0) };
    // (Number 0 is what the buffer holds before anything is written.)
    c.next = c.next.wrapping_add(1).max(1);
    let number = c.next;
    let again = c.written.insert(job.dest, range.at) == Some(range.at);
    if again && job.flags & 0x20 != 0 {
        wait(&mut c.waiting, Update { number, frame: crate::frame::current(), dest: job.dest, triangles: range.triangles });
    } else {
        c.first += 1;
    }
    l.keep(&c.buffer);
    // SAFETY: an open list with the pass's root signature set; the buffer lives for good.
    unsafe { l.list.SetComputeRootUnorderedAccessView(5, c.gpu) };
    (number % PLACES, number)
}

/// Adds `update` to those `waiting` for the report; the oldest goes where its place in the
/// buffer is another's by now (no report reads them without `LARP_CARD_TIMES`).
fn wait(waiting: &mut std::collections::VecDeque<Update>, update: Update) {
    if waiting.len() >= PLACES as usize {
        waiting.pop_front();
    }
    waiting.push_back(update);
}

/// Sums the updates of `done` (the structure, its triangles, whether a
/// triangle moved) by structure.
fn by_structure(done: impl Iterator<Item = (u64, u64, bool)>) -> HashMap<u64, Of> {
    let mut all: HashMap<u64, Of> = HashMap::new();
    for (dest, triangles, moved) in done {
        let of = all.entry(dest).or_default();
        of.updates += 1;
        of.still += u32::from(!moved);
        of.triangles = triangles;
    }
    all
}

/// Behind the report of the card's time.
pub(crate) fn report(frames: f64) {
    if !on() {
        return;
    }
    let (done, first) = {
        let mut c = CENSUS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(c) = c.as_mut() else { return };
        let now = crate::frame::current();
        let ready = c.waiting.iter().take_while(|u| u.frame + FRAMES <= now).count();
        // (A place taken again since holds another update's number.)
        let lost = c.next.saturating_sub(PLACES);
        let data = c.data;
        let done: Vec<(u64, u64, bool)> = c
            .waiting
            .drain(..ready)
            .filter(|u| u.number > lost)
            .map(|u| {
                // SAFETY: inside the mapping of `PLACES` dwords; the card writes it, so volatile.
                let there = unsafe { std::ptr::read_volatile(data.add((u.number % PLACES) as usize)) };
                (u.dest, u.triangles, there == u.number)
            })
            .collect();
        (done, std::mem::take(&mut c.first))
    };
    if done.is_empty() {
        return;
    }
    let (updates, triangles) = (done.len() as f64, done.iter().map(|d| d.1).sum::<u64>() as f64);
    let still = done.iter().filter(|d| !d.2).count() as f64;
    let still_triangles = done.iter().filter(|d| !d.2).map(|d| d.1).sum::<u64>() as f64;
    let all = by_structure(done.into_iter());
    let never = all.values().filter(|o| o.still == o.updates).count();
    let mut heavy: Vec<(u64, Of)> = all.iter().map(|(&d, &o)| (d, o)).collect();
    heavy.sort_by_key(|(d, o)| (std::cmp::Reverse(o.triangles * u64::from(o.updates)), *d));
    let heavy: Vec<String> = heavy
        .iter()
        .take(24)
        .map(|(d, o)| format!("{d:#x} {} triangles, {} of {} still", o.triangles, o.still, o.updates))
        .collect();
    tracing::info!(
        target: "larp_gpu::host",
        "the title's structure updates compared on the card (LARP_RT_BUILD_CENSUS), per frame over {frames:.0} frames: {:.1} \
         updates of {:.0} triangles, of them with no triangle moved since the update before {:.1} of {:.0} triangles; {} \
         structures updated, {never} of them never moved; {:.1} more copies with nothing of their own before them; the \
         heaviest: {}",
        updates / frames,
        triangles / frames,
        still / frames,
        still_triangles / frames,
        all.len(),
        first as f64 / frames,
        heavy.join("; ")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_are_summed_by_structure() {
        let all = by_structure([(1, 10, true), (1, 10, false), (2, 5, false), (2, 5, false)].into_iter());
        assert_eq!((all[&1].updates, all[&1].still), (2, 1));
        assert_eq!((all[&2].updates, all[&2].still, all[&2].triangles), (2, 2, 5));
    }

    #[test]
    fn updates_no_report_reads_do_not_pile_up() {
        let mut waiting = Default::default();
        for number in 1..=PLACES + 3 {
            wait(&mut waiting, Update { number, frame: 0, dest: 1, triangles: 1 });
        }
        assert_eq!(waiting.len(), PLACES as usize);
        assert_eq!(waiting.front().map(|u| u.number), Some(4));
    }

    #[test]
    fn without_a_number_the_pass_writes_to_no_buffer() {
        let source = source();
        let store = source.lines().find(|l| l.contains("moved.Store(")).expect("the comparison");
        assert!(store.trim_start().starts_with("if (unused1 != 0u && ("), "{store}");
    }

    #[test]
    fn the_pass_compiles_with_and_without_the_comparison() {
        for source in [TRIANGLES.to_owned(), source()] {
            let mut code: Option<ID3DBlob> = None;
            let mut errors: Option<ID3DBlob> = None;
            // SAFETY: the source and names live through the call; out pointers ours.
            let r = unsafe {
                D3DCompile(source.as_ptr().cast(), source.len(), PCSTR::null(), None, None, s!("main"), s!("cs_5_1"), 0, 0, &mut code, Some(&mut errors))
            };
            assert!(r.is_ok() && code.is_some(), "{r:?}");
        }
    }
}
