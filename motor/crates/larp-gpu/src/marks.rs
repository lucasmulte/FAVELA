//! FAVELA: where the card is in each list, for the report of a freeze
//! (`crate::stall`).
//!
//! The freezes of 2.4 to 2.7 s have the whole processor wait for one
//! submission of the graphics queue, and nothing on the processor's side says
//! what the card does. So each list tells: the card itself writes, as it
//! reaches them, the list's begin and each pipeline it goes over to
//! (`WriteBufferImmediate`, marker in: at the top of the pipe, nothing waits
//! for it) and, once all of the list is done, its end (marker out, one a
//! list). [`report`] then names the lists that were submitted and have not
//! ended: the one the card is in with the pipeline it last went over to, or
//! that it has not begun, so that it waits for a fence or for memory.
//!
//! The work of the pipeline named may be done: the card goes on to the next
//! one until a barrier stops it, so the slow one is the one named or one
//! shortly before it, behind the last barrier.
//!
//! `LARP_CARD_MARKS=0` leaves the marks out.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

/// The places for lists: a recording takes the next one, so one is taken
/// again only this many recordings later.
const PLACES: u64 = 1 << 15;
/// A place's dwords: where the card is, and whether the list ended.
const DWORDS: u64 = 2;
/// The first dword of a list that began and went over to no pipeline yet.
const BEGUN: u32 = 1;
const ENDED: u32 = 1;
/// Lists submitted that are remembered.
const SENT: usize = 4096;

struct Made {
    /// Kept: the card writes it.
    _buffer: ID3D12Resource,
    data: usize,
    gpu: u64,
}

// SAFETY: D3D12 objects are free-threaded; `data` is a persistent mapping.
unsafe impl Send for Made {}
// SAFETY: as above.
unsafe impl Sync for Made {}

static MADE: OnceLock<Option<Made>> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(0);
static NAMES: Mutex<Option<HashMap<u32, String>>> = Mutex::new(None);

struct Sent {
    place: u32,
    compute: bool,
    at: std::time::Instant,
}

static LATELY: Mutex<VecDeque<Sent>> = Mutex::new(VecDeque::new());

fn made() -> Option<&'static Made> {
    if let Some(made) = MADE.get() {
        return made.as_ref();
    }
    // Asked again as long as there is no host.
    let host = crate::host::host()?;
    MADE.get_or_init(|| {
        if std::env::var("LARP_CARD_MARKS").is_ok_and(|v| v.trim() == "0") {
            return None;
        }
        let bytes = PLACES * DWORDS * 4;
        let (buffer, data) = host.shared_buffer(crate::hostmem::Pool::Bind, bytes)?;
        crate::host::name(&buffer, || "where the card is in each list".into());
        // SAFETY: a live buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        Some(Made { _buffer: buffer, data: data as usize, gpu })
    })
    .as_ref()
}

/// The dword `which` of place `place`, as the processor sees it.
fn dword(made: &Made, place: u32, which: u64) -> &AtomicU32 {
    let at = (u64::from(place) % PLACES) * DWORDS + which;
    // SAFETY: inside the mapped buffer, aligned, and mapped for good.
    unsafe { &*((made.data + at as usize * 4) as *const AtomicU32) }
}

fn write(list: &ID3D12GraphicsCommandList7, gpu: u64, value: u32, mode: D3D12_WRITEBUFFERIMMEDIATE_MODE) {
    let what = D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: gpu, Value: value };
    // SAFETY: an open list; the address is a dword of our buffer, which
    // lives as long as the process.
    unsafe { list.WriteBufferImmediate(1, &what, Some(&mode)) };
}

/// The number a pipeline of this name is marked by, the name kept for the
/// report. Never 0 or [`BEGUN`].
pub(crate) fn number(name: &str) -> u32 {
    let hash = name.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    let number = hash.max(BEGUN + 1);
    NAMES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .entry(number)
        .or_insert_with(|| name.to_owned());
    number
}

/// The names of pipelines by their numbers ([`number`]), for a report.
pub(crate) fn names(numbers: &[u32]) -> Vec<String> {
    let names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    numbers
        .iter()
        .map(|n| names.as_ref().and_then(|names| names.get(n)).cloned().unwrap_or_else(|| format!("pipeline {n:#x}")))
        .collect()
}

/// A list was opened: the place its marks go to (`u32::MAX`: none).
pub(crate) fn begin(list: &ID3D12GraphicsCommandList7) -> u32 {
    let Some(made) = made() else { return u32::MAX };
    let place = (NEXT.fetch_add(1, Relaxed) % PLACES) as u32;
    dword(made, place, 0).store(0, Relaxed);
    dword(made, place, 1).store(0, Relaxed);
    write(list, made.gpu + u64::from(place) * DWORDS * 4, BEGUN, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN);
    place
}

/// `LARP_CARD_MARKS_EVERY=<n>` (FAVELA 13/12; 1, every pipeline, unless set):
/// a list's pipelines are marked one in `n` (0: none, the list's begin and
/// end alone). Each mark is a `WriteBufferImmediate` recorded at every
/// change of pipeline, thousands a frame, for the report of a freeze alone;
/// with `n` above 1 the pipeline named is within the `n` before the one the
/// card is in. For an A/B of what the marks cost (`LARP_CARD_MARKS=0` leaves
/// out the list's marks too).
fn every() -> u32 {
    static EVERY: OnceLock<u32> = OnceLock::new();
    *EVERY.get_or_init(|| {
        let every = every_from(std::env::var("LARP_CARD_MARKS_EVERY").ok().as_deref());
        if every != 1 {
            tracing::info!(
                target: "larp_gpu::host",
                "the card's marks: one pipeline in {every} of each list (0: the list's begin and end alone) (LARP_CARD_MARKS_EVERY)"
            );
        }
        every
    })
}

/// [`every`] from the variable's value.
fn every_from(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(1)
}

/// Whether a list's pipeline change number `turn` (from 0) is marked ([`every`]).
pub(crate) fn marks_turn(turn: u32) -> bool {
    turn_marked(turn, every())
}

fn turn_marked(turn: u32, every: u32) -> bool {
    every != 0 && turn % every == 0
}

/// The list goes over to the pipeline of `number` ([`number`]).
pub(crate) fn pipeline(list: &ID3D12GraphicsCommandList7, place: u32, number: u32) {
    if place == u32::MAX {
        return;
    }
    if let Some(made) = made() {
        write(list, made.gpu + u64::from(place) * DWORDS * 4, number, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN);
    }
}

/// The list is about to be closed.
pub(crate) fn end(list: &ID3D12GraphicsCommandList7, place: u32) {
    if place == u32::MAX {
        return;
    }
    if let Some(made) = made() {
        write(list, made.gpu + u64::from(place) * DWORDS * 4 + 4, ENDED, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT);
    }
}

/// The list is submitted, in the order of its queue.
pub(crate) fn sent(place: u32, compute: bool) {
    if place == u32::MAX {
        return;
    }
    let mut lately = LATELY.lock().unwrap_or_else(|e| e.into_inner());
    if lately.len() >= SENT {
        lately.pop_front();
    }
    lately.push_back(Sent { place, compute, at: std::time::Instant::now() });
}

/// What [`report`] says of a list by its two dwords.
fn state(now: u32, ended: u32, names: &HashMap<u32, String>) -> Option<String> {
    match (now, ended) {
        (_, 1..) => None,
        (0, _) => Some("not begun".into()),
        (BEGUN, _) => Some("begun, before its first pipeline".into()),
        (n, _) => Some(names.get(&n).map_or_else(|| format!("in pipeline {n:#x}"), |name| format!("in {name}"))),
    }
}

/// The submitted lists the card has not ended, oldest first: at most three
/// of each queue, and how many there are.
pub(crate) fn report() -> String {
    let Some(made) = made() else { return "the card's lists are not marked".into() };
    let names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let none = HashMap::new();
    let names = names.as_ref().unwrap_or(&none);
    let lately = LATELY.lock().unwrap_or_else(|e| e.into_inner());
    let mut said: [Vec<String>; 2] = Default::default();
    let mut open = [0usize; 2];
    for s in lately.iter() {
        let (now, ended) = (dword(made, s.place, 0).load(Relaxed), dword(made, s.place, 1).load(Relaxed));
        let Some(state) = state(now, ended, names) else { continue };
        let queue = usize::from(s.compute);
        open[queue] += 1;
        if said[queue].len() < 3 {
            said[queue].push(format!("{state} (submitted {} ms ago)", s.at.elapsed().as_millis()));
        }
    }
    let queue = |q: usize, name: &str| match open[q] {
        0 => format!("{name} queue: every list has ended"),
        n => format!("{name} queue: {n} lists not ended: {}", said[q].join("; ")),
    };
    format!("{}; {}", queue(0, "graphics"), queue(1, "compute"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_not_begun_then_in_a_pipeline_then_gone() {
        let n = number("cs 0123456789abcdef");
        assert_eq!(n, number("cs 0123456789abcdef"));
        assert!(n > BEGUN && n != number("cs fedcba9876543210"));
        let names = NAMES.lock().unwrap();
        let names = names.as_ref().unwrap();
        assert_eq!(state(0, 0, names).as_deref(), Some("not begun"));
        assert_eq!(state(BEGUN, 0, names).as_deref(), Some("begun, before its first pipeline"));
        assert_eq!(state(n, 0, names).as_deref(), Some("in cs 0123456789abcdef"));
        assert_eq!(state(n, ENDED, names), None);
    }

    /// FAVELA 13/12: `LARP_CARD_MARKS_EVERY`: unset or bad is every
    /// pipeline; 0 none; 4 the first of each four.
    #[test]
    fn marks_every_n_pipelines() {
        assert_eq!(every_from(None), 1);
        assert_eq!(every_from(Some("x")), 1);
        assert_eq!(every_from(Some(" 4 ")), 4);
        assert!((0..5).all(|t| turn_marked(t, 1)));
        assert!((0..5).all(|t| !turn_marked(t, 0)));
        let marked: Vec<u32> = (0..9).filter(|&t| turn_marked(t, 4)).collect();
        assert_eq!(marked, [0, 4, 8]);
    }

    /// FAVELA 13/12: a list notes its pipelines by number and the reports
    /// read them back by name.
    #[test]
    fn pipelines_noted_by_number_are_named_back() {
        let a = number("ps the list's first");
        let b = number("[layer: a build]");
        assert_eq!(names(&[a, b]), ["ps the list's first", "[layer: a build]"]);
        assert_eq!(names(&[7]), ["pipeline 0x7"], "a number never named");
    }

    /// The card writes the marks in a list's order, and a list that waits for
    /// a fence is told as not begun.
    #[test]
    #[ignore = "requires a D3D12 card; no title"]
    fn the_card_marks_where_it_is() {
        let host = crate::host::host().expect("the host's device");
        let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() };
        // SAFETY: plain creations; what is submitted is kept to the end of the test, which waits for it.
        unsafe {
            let queue: ID3D12CommandQueue = host.device.CreateCommandQueue(&desc).unwrap();
            let gate: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let done: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let list = host.new_list().unwrap();
            let place = list.marks_place();
            assert_ne!(place, u32::MAX);
            pipeline(&list.list7, place, number("cs the slow one"));
            list.close();
            sent(place, false);
            queue.Wait(&gate, 1).unwrap();
            queue.ExecuteCommandLists(&[Some(list.list.clone().into())]);
            queue.Signal(&done, 1).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            let held = report();
            assert!(held.contains("graphics queue: 1 lists not ended: not begun"), "{held}");
            gate.Signal(1).unwrap();
            done.SetEventOnCompletion(1, Default::default()).unwrap();
            let made = made().unwrap();
            assert_eq!(dword(made, place, 0).load(Relaxed), number("cs the slow one"));
            let after = report();
            assert!(after.contains("graphics queue: every list has ended"), "{after}");
        }
    }
}
