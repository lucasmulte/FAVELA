// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente indice do RT (23/12/2026). Desenho e codigo nossos.
//
//! `LARP_RT_UPDATES_LEAN=check` (diagnostics, never for times): whether the card gets the same
//! from the title's updates made, held and recorded lean as it gets the old way.
//!
//! The old way does everything, so the picture is that of the switch off. Beside it:
//!
//! - each call is made lean as well ([`call`]), and its jobs and the host copies it reads are
//!   compared with the old way's, structure by structure ([`ahead::check::differs`]);
//! - it is held in a batch of its own, on the title's scratch by the same rule ([`Beside`]);
//! - where the builds held are recorded, what [`record_jobs`] gives the list is listened to: every
//!   pass, with its constants, what it reads and writes, and every build, with all of its
//!   description ([`Given`]). The batch then gives its own commands to a [`Tape`], from where the
//!   old way's buffers begin ([`bases`]), and the two are compared one by one;
//! - the records of the structures are looked at before and behind: whether an update changes in
//!   them what [`updated`] writes, and nothing else;
//! - a packed index buffer's length is read each time and compared with the one remembered.
//!
//! What is compared here is what the lean way would give: the list gets the old way's commands. Its
//! barriers are not among them; the same functions record those for both ([`wait_for_inputs`],
//! [`wait_before_builds`], [`wait_for_builds`]). The recording itself, barriers, holds and all, is
//! compared by the tests, on a list of no card's (`on_a_list.rs`).

use super::*;
use std::cell::Cell;

// ---- what the card is given ----

/// A command of a recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Given {
    Pass { constants: Vec<u32>, from: Vec<u64>, into: u64, groups: u32 },
    /// The structure written and the one read, its scratch, its inputs' kind, flags, count and
    /// layout, its geometries, where its compacted size goes.
    Build { into: u64, from: u64, scratch: u64, inputs: [u32; 4], geometries: Vec<[u64; 10]>, size: Option<u64> },
}

impl Given {
    pub(super) fn build(desc: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, size: Option<u64>) -> Given {
        let i = &desc.Inputs;
        let geometries = if i.Type == D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL && i.NumDescs > 0 {
            // SAFETY: a bottom level's inputs name so many descriptions, alive for the call.
            unsafe { std::slice::from_raw_parts(i.Anonymous.pGeometryDescs, i.NumDescs as usize) }.iter().map(repeats::words).collect()
        } else {
            Vec::new()
        };
        Given::Build {
            into: desc.DestAccelerationStructureData,
            from: desc.SourceAccelerationStructureData,
            scratch: desc.ScratchAccelerationStructureData,
            inputs: [i.Type.0 as u32, i.Flags.0 as u32, i.NumDescs, i.DescsLayout.0 as u32],
            geometries,
            size,
        }
    }
}

/// Keeps the commands of a recording instead of giving them to a list.
#[derive(Default)]
pub(super) struct Tape {
    pub(super) given: Vec<Given>,
    /// The parts begun, each behind so many commands.
    pub(super) parts: Vec<(Part, usize)>,
}

impl Card for Tape {
    fn begin(&mut self, part: Part) {
        self.parts.push((part, self.given.len()));
    }

    fn dispatch(&mut self, constants: &[u32], from: &[u64], into: u64, groups: u32) {
        self.given.push(Given::Pass { constants: constants.to_vec(), from: from.to_vec(), into, groups });
    }

    fn build(&mut self, desc: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, size: Option<u64>) {
        self.given.push(Given::build(desc, size));
    }
}

thread_local! {
    static LISTENS: Cell<bool> = const { Cell::new(false) };
    /// What [`record_jobs`] gives the list while this thread listens.
    static HEARD: RefCell<Vec<Given>> = const { RefCell::new(Vec::new()) };
    /// The call made lean beside the jobs about to be held.
    static MADE: RefCell<Option<Call>> = const { RefCell::new(None) };
}

/// Whether this thread's recording is listened to.
#[inline]
pub(in crate::rt) fn listens() -> bool {
    LISTENS.get()
}

/// The old way's pass, given to a list that is listened to.
#[cold]
pub(in crate::rt) fn dispatched(constants: &[u32], from: &[u64], into: u64, groups: u32) {
    HEARD.with_borrow_mut(|h| h.push(Given::Pass { constants: constants.to_vec(), from: from.to_vec(), into, groups }));
}

/// The old way's build, as [`dispatched`].
#[cold]
pub(in crate::rt) fn built(desc: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, size: Option<u64>) {
    HEARD.with_borrow_mut(|h| h.push(Given::build(desc, size)));
}

/// In what the lean command `a` is not the old way's `b`.
fn differs(a: &Given, b: &Given) -> Option<&'static str> {
    match (a, b) {
        (a, b) if a == b => None,
        (Given::Pass { constants: a, from: f, .. }, Given::Pass { constants: b, from: g, .. }) => Some(match (a == b, f == g) {
            (false, _) => "a pass's constants",
            (_, false) => "what a pass reads",
            _ => "where a pass writes, or its groups",
        }),
        (
            Given::Build { into: a, from: f, scratch: s, inputs: i, geometries: d, .. },
            Given::Build { into: b, from: g, scratch: t, inputs: j, geometries: e, .. },
        ) => Some(match ((a, f) == (b, g), s == t, i == j, d == e) {
            (false, ..) => "the structure built",
            (_, false, ..) => "a build's scratch",
            (_, _, false, _) => "a build's inputs",
            (_, _, _, false) => "a build's geometries",
            _ => "where a build's size goes",
        }),
        _ => Some("the order of the passes and the builds"),
    }
}

/// How many of the lean commands `lean` are not the old way's `old`, in their order, and in what
/// the first of them.
pub(super) fn compared(lean: &[Given], old: &[Given]) -> (u64, Option<String>) {
    let mut found = lean.iter().zip(old).enumerate().filter_map(|(i, (a, b))| differs(a, b).map(|what| (i, what)));
    let first = found.next();
    let more = found.count() as u64 + lean.len().abs_diff(old.len()) as u64;
    let said = match first {
        Some((i, what)) => Some(format!("command {i} of {}: {what}: {:x?} for {:x?}", old.len(), lean[i], old[i])),
        None => (lean.len() != old.len()).then(|| format!("{} commands for {}", lean.len(), old.len())),
    };
    (more + u64::from(first.is_some()), said)
}

/// Where the buffers of a recording begin, by what the old way gave the list: each at the first
/// command that names it. `own`: which of the builds is the first on scratch of the layer's.
pub(super) fn bases(old: &[Given], own: Option<usize>, pool: u64) -> Bases {
    let builds = || {
        old.iter().filter_map(|g| match g {
            Given::Build { scratch, geometries, size, .. } => Some((*scratch, geometries, *size)),
            Given::Pass { .. } => None,
        })
    };
    let decoded = old.iter().find_map(|g| match g {
        Given::Pass { constants, into, .. } if constants.len() != TRIANGLES_ROOT.constants as usize => Some(*into),
        _ => None,
    });
    Bases {
        transforms: builds().flat_map(|b| b.1.iter().map(|words| words[2])).find(|&at| at != 0).unwrap_or(0),
        decoded: decoded.unwrap_or(0),
        scratch: own.and_then(|at| builds().nth(at)).map_or(0, |b| b.0),
        sizes: builds().find_map(|b| b.2),
        pool,
    }
}

// ---- beside the old way ----

/// The updates of the calls held the old way, made lean.
#[derive(Default)]
pub(in crate::rt) struct Beside {
    batch: Batch,
    taken: Taken,
    /// A call among them that is not made lean: with the switch on the old way records all.
    others: bool,
}

/// The title's build call of `n` descriptions at `descs`, whose `jobs` the old way made: made lean
/// as well, and compared.
pub(in crate::rt) fn call(ready: &Ready, n: u64, descs: u64, jobs: &[Job]) {
    if way() != Way::Check {
        return;
    }
    let mut call = Call::default();
    let made = call.make(ready, n, descs);
    count(CALLS, 1);
    let left = match made {
        Ok(()) => {
            count(UPDATES, call.batch.len() as u64);
            count(GEOMETRIES, call.batch.geometries.len() as u64);
            let what = COPIES.with_borrow(|copies| call_differs(&call, jobs, copies));
            if let Some((dest, what)) = what {
                different(1, || format!("structure {dest:#x}: {what}"));
            }
            MADE.replace(Some(call))
        }
        Err(why) => {
            super::count(OLD + why as usize, 1);
            MADE.take()
        }
    };
    if left.is_some() {
        different(1, || "a call made lean that the old way did not hold".to_owned());
    }
    due();
}

/// The first structure (0: the call) and in what the `call` made lean is not the `jobs` the old
/// way made of it, which read `copies`.
fn call_differs(call: &Call, jobs: &[Job], copies: &[HostCopy]) -> Option<(u64, &'static str)> {
    let own = call.batch.jobs();
    if own.len() != jobs.len() {
        return Some((0, "how many structures"));
    }
    let of = |copies: &[HostCopy]| -> Vec<(usize, u64, u64)> {
        copies.iter().map(|(copy, at, len)| (Arc::as_ptr(copy) as usize, *at, *len)).collect()
    };
    // (The scratch's copy, which the old way asks for once a structure, is only held by the list.)
    let scratch: Vec<usize> = call.scratch.iter().map(|(copy, ..)| Arc::as_ptr(copy) as usize).collect();
    let is_scratch = |c: &(usize, u64, u64)| scratch.contains(&c.0) && call.asked.iter().any(|a| a.0 == c.1);
    let mut old = of(copies);
    let all = old.len();
    old.retain(|c| !is_scratch(c));
    if of(&call.copies) != old {
        return Some((0, "the host copies"));
    }
    if all - old.len() != jobs.len() {
        return Some((0, "the scratch's host copies"));
    }
    own.iter().zip(jobs).find_map(|(a, b)| ahead::check::differs(a, b).map(|what| (b.dest, what)))
}

/// The old way holds the call last given to [`call`]: held beside.
pub(in crate::rt) fn held(beside: &mut Option<Box<Beside>>) {
    if way() != Way::Check {
        return;
    }
    let beside = beside.get_or_insert_default();
    match MADE.take() {
        Some(mut call) => {
            on_titles(&mut call.batch, &mut beside.taken);
            beside.batch.append(&mut call.batch);
        }
        None => beside.others = true,
    }
}

/// What an update leaves as it was in the record of its structure.
pub(super) type Kept = (usize, u64, u64, bool, bool, bool, usize, bool, bool, Option<(usize, u32)>, Option<(u64, u32, u32)>);

pub(super) fn kept(s: &Structure) -> Kept {
    (
        s.resource.as_raw() as usize,
        s.gpu,
        s.size,
        s.lease.is_some(),
        s.top,
        s.cleared,
        s.range.as_ref().map_or(0, |r| Arc::as_ptr(r) as usize),
        s.built_compactable,
        s.holds.is_some() || s.ranges.is_some(),
        s.compacted.as_ref().map(|(post, slot)| (Arc::as_ptr(post) as usize, *slot)),
        s.span.as_ref().map(|s| s.chunks()),
    )
}

fn records(batch: &Batch) -> Vec<Option<Kept>> {
    let m = map_read();
    batch.names().map(|name| m.as_ref().and_then(|m| m.get(&name)).map(kept)).collect()
}

/// [`record_jobs`] of the `jobs` held on `l`, with `beside` what was made of them lean.
pub(in crate::rt) fn recorded(ready: &Ready, l: &HostList, jobs: Vec<Job>, beside: Beside) -> bool {
    let Beside { mut batch, others, .. } = beside;
    count(RECORDINGS, 1);
    // (A structure gone since the call is in the one and not in the other.)
    if others || !batch.names().eq(jobs.iter().map(|j| j.dest)) {
        count(NOT_COMPARED, 1);
        return record_jobs(ready, l, jobs, false);
    }
    let before = records(&batch);
    HEARD.set(Vec::new());
    LISTENS.set(true);
    let passes = record_jobs(ready, l, jobs, false);
    LISTENS.set(false);
    let old = HEARD.take();
    let behind = records(&batch);
    let sizes = old.iter().any(|g| matches!(g, Given::Build { size: Some(_), .. }));
    let mut written = 0;
    let stands = batch.stand(sizes, |s, flags, size| {
        let lean = (flags & 0x1 != 0, flags & ALLOW_COMPACTION != 0, size);
        written += u64::from((s.updatable, s.compactable, s.updated.as_ref().map(|u| u.1)) != lean);
    });
    if stands.is_err() || batch.len() != before.len() || before.iter().any(Option::is_none) {
        // (The title took one's memory back just now, on another thread.)
        count(NOT_COMPARED, 1);
        return passes;
    }
    let changed = before.iter().zip(&behind).filter(|(a, b)| a != b).count() as u64;
    different(changed, || "an update that changed more of its structure's record".to_owned());
    different(written, || "what an update writes in its structure's record".to_owned());
    let mut tape = Tape::default();
    let own = batch.ones.iter().position(|o| o.scratch.is_none());
    batch.give(&bases(&old, own, ready.copies.gpu), &mut tape);
    count(COMMANDS, old.len() as u64);
    let (n, said) = compared(&tape.given, &old);
    different(n, || said.unwrap_or_default());
    passes
}

/// The length of the packed index buffer at `ib` as `read` has it, compared with the one
/// remembered ([`remembered`]).
pub(super) fn packed(ib: u64, now: Option<u32>, read: impl Fn() -> u64) -> u64 {
    let known = remembered(ib, now, &read);
    let len = read();
    count(PACKED, 1);
    // (What is written between the two reads is no difference.)
    if len != known && crate::pieces::bytes_as_of(ib) == now {
        different(1, || format!("the packed index buffer at {ib:#x}: {known} bytes remembered of {len}"));
    }
    len
}

// ---- the counts ----

const CALLS: usize = 0;
const UPDATES: usize = 1;
const GEOMETRIES: usize = 2;
const RECORDINGS: usize = 3;
const NOT_COMPARED: usize = 4;
const COMMANDS: usize = 5;
const PACKED: usize = 6;
const DIFFERENT: usize = 7;

/// Since the start.
static N: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
/// The first difference.
static FIRST: Mutex<Option<String>> = Mutex::new(None);

fn count(what: usize, n: u64) {
    N[what].fetch_add(n, Ordering::Relaxed);
}

/// Counts `n` differences; the first of all is said, as `what` has it.
fn different(n: u64, what: impl FnOnce() -> String) {
    if n == 0 {
        return;
    }
    count(DIFFERENT, n);
    let mut first = FIRST.lock().unwrap_or_else(|e| e.into_inner());
    if first.is_none() {
        let said = format!("frame {}: {}", crate::frame::current(), what());
        tracing::warn!(target: "larp_gpu::host", "lean check: the first difference: {said}");
        *first = Some(said);
    }
}

/// The line of the totals, with the report's.
pub(super) fn report(frame: u64) {
    if way() != Way::Check {
        return;
    }
    static FROM: OnceLock<u64> = OnceLock::new();
    let frames = frame - *FROM.get_or_init(|| frame);
    let n: [u64; 8] = std::array::from_fn(|i| N[i].load(Ordering::Relaxed));
    let first = FIRST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    tracing::info!(
        target: "larp_gpu::host",
        "lean check: frames={frames} calls={} updates={} geometries={} recordings={} not_compared={} commands={} packed={} different={}; \
         the first: {}",
        n[CALLS],
        n[UPDATES],
        n[GEOMETRIES],
        n[RECORDINGS],
        n[NOT_COMPARED],
        n[COMMANDS],
        n[PACKED],
        n[DIFFERENT],
        first.unwrap_or_else(|| "none".to_owned()),
    );
}
