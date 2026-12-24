// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente RT em trilho (22/12/2026). Desenho e codigo nossos.
//
//! `LARP_RT_TRAIL=1` (off unless given; needs `LARP_RT_BUILD_MERGE`, on): the title's updates
//! of bottom levels are noted at its call and made by a thread of ours, into a host list of
//! their own that the submission runs at the place of the call.
//!
//! The title makes some sixty build calls a frame into one list, one after another, each on
//! the thread whose turn it is, and 945 updates in them (the balcony, 22/12). For each the
//! layer read the description, found the host copies, asked the driver for the sizes and
//! recorded the passes and the build, on that thread, and the next call of the title's chain
//! waited for it. The call returns nothing: an update keeps the structure's address, size and
//! range and asks for no compacted size. So the title need not wait.
//!
//! **What the call copies** ([`read`]): what the console's builder reads on the CPU within the
//! call, and the title may write again as soon as it returns: the build descriptions, their
//! geometry descriptions, and the 48 bytes of each transform. What a description names by a
//! card address (vertices, indices with their headers and block records, scratch) the
//! console's card reads when the list runs, so the title leaves it as it is until then; the
//! thread is done with it before the list is submitted (`crate::list::settle`).
//!
//! **What is taken** ([`push`]): a call whose every structure is a bottom level updated in place
//! where one stands that takes it, with its copy of positions at hand, and asks for nothing.
//! Any other goes the old way, whole, after the batches that write one of its structures
//! ([`Line::still`]).
//!
//! **The place.** At the first call taken the title's list is cut, as at a wait for a value
//! (`crate::list::cut_for_trail`): the host list so far, the batch's list, a new host list the
//! title goes on in. The calls after it join the batch until the title records work
//! ([`hold::flush`] seals it, at the same points as builds held): so the batch runs behind all
//! recorded before its first call and ahead of all work after its last. The title's global
//! barriers between the calls stand in the new list, behind the builds, and are told to the
//! batch too, ahead of the builds of the calls after them ([`hold::passed`]).
//!
//! The thread records as the calls come, [`group`] structures at a time, each group as one call
//! of the title's is recorded: all at the seal would leave the submission, which comes soon
//! behind it, the whole recording to wait for; each call alone would leave the card sixty small
//! builds in a row (`LARP_RT_BUILD_MERGE`).
//!
//! **The layer's records.** One thread makes all batches in the order they were sealed, so the
//! updates of a structure keep theirs. A top level built meanwhile on a title thread reads of a
//! bottom level its name, address and copy of positions, which an update does not move. A full
//! build, a copy or a free of a structure with an update under way waits for its batch, or,
//! where that one still takes calls, goes while the thread makes nothing ([`Line::still`]).
//!
//! `LARP_RT_TRAIL=check` does the same and proves the one thing the above takes for granted
//! ([`check`]): not for times.

use super::hold::Taken;
use super::*;
use crate::barriers::Global;
use std::collections::HashSet;
use std::sync::{Condvar, MutexGuard, mpsc};
use std::time::Instant;

// ---- the line: batches made by one thread, in order ----

/// What a batch is made of and into (the tests make other things).
pub(crate) trait Maker: 'static {
    /// A call noted.
    type Call: Send;
    /// What the calls of a batch have become so far (the thread's own).
    type Work: Default;
    /// What the calls behind it wait for.
    type Barrier: Send;
    type Out: Send;
    fn add(work: &mut Self::Work, call: Self::Call);
    fn barrier(work: &mut Self::Work, barrier: Self::Barrier);
    fn finish(work: Self::Work) -> Option<Self::Out>;
}

/// One batch, for who submits it.
pub(crate) struct Batch<M: Maker> {
    id: u64,
    /// `None`: not made yet.
    out: Mutex<Option<Option<M::Out>>>,
    made: Condvar,
}

impl<M: Maker> Batch<M> {
    fn fill(&self, out: Option<M::Out>) {
        *self.out.lock().unwrap_or_else(|e| e.into_inner()) = Some(out);
        self.made.notify_all();
    }

    /// What the batch, sealed, has become, waited for; `None` where it became nothing, or was
    /// taken before.
    fn take(&self) -> Option<M::Out> {
        let mut out = self.out.lock().unwrap_or_else(|e| e.into_inner());
        while out.is_none() {
            out = self.made.wait(out).unwrap_or_else(|e| e.into_inner());
        }
        out.replace(None).flatten()
    }

    fn is_made(&self) -> bool {
        self.out.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }
}

enum Msg<M: Maker> {
    Call(u64, M::Call),
    Barrier(u64, M::Barrier),
    Seal(Arc<Batch<M>>),
}

/// A batch with calls, not made yet.
struct Under {
    id: u64,
    /// What it writes.
    names: HashSet<u64>,
    sealed: bool,
}

/// The batches under way.
#[derive(Default)]
struct Ways {
    batches: Mutex<Vec<Under>>,
    left: Condvar,
    /// How many: asked with no lock.
    many: AtomicU64,
    /// Held by the thread while it makes something.
    making: Mutex<()>,
}

impl Ways {
    fn batches(&self) -> MutexGuard<'_, Vec<Under>> {
        self.batches.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn making(&self) -> MutexGuard<'_, ()> {
        self.making.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Batch `id` writes `names` too.
    fn writes(&self, id: u64, names: &[u64]) {
        let mut batches = self.batches();
        match batches.iter_mut().find(|b| b.id == id) {
            Some(b) => b.names.extend(names),
            None => batches.push(Under { id, names: names.iter().copied().collect(), sealed: false }),
        }
        self.many.store(batches.len() as u64, Ordering::Release);
    }

    fn sealed(&self, id: u64) {
        if let Some(b) = self.batches().iter_mut().find(|b| b.id == id) {
            b.sealed = true;
        }
    }

    fn done(&self, id: u64) {
        let mut batches = self.batches();
        batches.retain(|b| b.id != id);
        self.many.store(batches.len() as u64, Ordering::Release);
        self.left.notify_all();
    }
}

/// The thread and what waits for it.
pub(crate) struct Line<M: Maker> {
    to: mpsc::Sender<Msg<M>>,
    ways: Arc<Ways>,
    next: AtomicU64,
}

impl<M: Maker> Line<M> {
    /// `None` if no thread starts.
    fn start(name: &str) -> Option<Line<M>> {
        let (to, from) = mpsc::channel::<Msg<M>>();
        let ways = Arc::new(Ways::default());
        let its = ways.clone();
        std::thread::Builder::new().name(name.to_owned()).spawn(move || Self::run(&from, &its)).ok()?;
        Some(Line { to, ways, next: AtomicU64::new(1) })
    }

    fn run(from: &mpsc::Receiver<Msg<M>>, ways: &Ways) {
        use std::panic::{AssertUnwindSafe, catch_unwind};
        // (`None`: a call of the batch did not come through; the batch becomes nothing.)
        let mut works: HashMap<u64, Option<M::Work>> = HashMap::new();
        let take = |works: &mut HashMap<u64, Option<M::Work>>, id| works.remove(&id).unwrap_or_else(|| Some(M::Work::default()));
        for msg in from {
            match msg {
                Msg::Call(id, call) => {
                    let _making = ways.making();
                    let work = take(&mut works, id).and_then(|mut work| {
                        catch_unwind(AssertUnwindSafe(move || {
                            M::add(&mut work, call);
                            work
                        }))
                        .ok()
                    });
                    works.insert(id, work);
                }
                Msg::Barrier(id, barrier) => {
                    let mut work = take(&mut works, id);
                    if let Some(work) = work.as_mut() {
                        M::barrier(work, barrier);
                    }
                    works.insert(id, work);
                }
                Msg::Seal(batch) => {
                    let work = take(&mut works, batch.id);
                    let out = {
                        let _making = ways.making();
                        work.and_then(|work| catch_unwind(AssertUnwindSafe(move || M::finish(work))).ok().flatten())
                    };
                    batch.fill(out);
                    ways.done(batch.id);
                }
            }
        }
    }

    /// A batch that takes calls.
    fn open(&'static self) -> Open<M> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        Open {
            line: self,
            batch: Arc::new(Batch { id, out: Mutex::new(None), made: Condvar::new() }),
            names: HashSet::new(),
        }
    }

    /// For who is about to change what `hit` takes: waits until no batch sealed writes one, and
    /// where one that still takes calls does (on another list: nothing says when it is sealed,
    /// and what it has not made yet finds the change, as builds held do), what comes back keeps
    /// the thread from making anything until it is dropped. And whether it waited.
    fn still(&self, hit: impl Fn(u64) -> bool) -> (bool, Option<MutexGuard<'_, ()>>) {
        if self.ways.many.load(Ordering::Acquire) == 0 {
            return (false, None);
        }
        let mut waited = false;
        let mut batches = self.ways.batches();
        let hits = |b: &Under| b.names.iter().any(|&n| hit(n));
        while batches.iter().any(|b| b.sealed && hits(b)) {
            waited = true;
            batches = self.ways.left.wait(batches).unwrap_or_else(|e| e.into_inner());
        }
        let open = batches.iter().any(hits);
        drop(batches);
        (waited || open, open.then(|| self.ways.making()))
    }
}

/// A batch that takes calls; dropped, it is sealed: made, and waited for by who takes it.
pub(crate) struct Open<M: Maker> {
    line: &'static Line<M>,
    batch: Arc<Batch<M>>,
    names: HashSet<u64>,
}

impl<M: Maker> Open<M> {
    fn batch(&self) -> Arc<Batch<M>> {
        self.batch.clone()
    }

    /// Whether the batch writes one of `names`.
    fn writes(&self, names: &[u64]) -> bool {
        names.iter().any(|n| self.names.contains(n))
    }

    /// Whether a call that writes `names` may join: at most `most` names, none written already
    /// (a second update of a structure is made behind the first, in a batch of its own).
    fn takes(&self, names: &[u64], most: usize) -> bool {
        self.names.len() + names.len() <= most && !self.writes(names)
    }

    fn call(&mut self, names: &[u64], call: M::Call) {
        self.names.extend(names);
        self.line.ways.writes(self.batch.id, names);
        // (Refused only when the thread is gone; the seal then says so.)
        let _ = self.line.to.send(Msg::Call(self.batch.id, call));
    }

    /// The calls from here on wait for `barrier`.
    pub(super) fn barrier(&mut self, barrier: M::Barrier) {
        let _ = self.line.to.send(Msg::Barrier(self.batch.id, barrier));
    }
}

impl<M: Maker> Drop for Open<M> {
    fn drop(&mut self) {
        let ways = &self.line.ways;
        ways.sealed(self.batch.id);
        if self.line.to.send(Msg::Seal(self.batch.clone())).is_err() {
            // No thread: nobody waits for ever.
            self.batch.fill(None);
            ways.done(self.batch.id);
        }
    }
}

/// `parts` with each of `trails` put in at its place (how many of `parts` go before it,
/// rising).
pub(crate) fn woven<T>(parts: Vec<T>, trails: Vec<(usize, Option<T>)>) -> Vec<T> {
    let mut all = Vec::with_capacity(parts.len() + trails.len());
    let mut trails = trails.into_iter().peekable();
    for (i, part) in parts.into_iter().enumerate() {
        while let Some((_, trail)) = trails.next_if(|t| t.0 <= i) {
            all.extend(trail);
        }
        all.push(part);
    }
    all.extend(trails.filter_map(|t| t.1));
    all
}

// ---- the builds ----

/// The title's updates, made into a closed host list.
pub(crate) struct Updates;
pub(crate) type Trail = Open<Updates>;
pub(crate) type Part = Batch<Updates>;

/// A closed host list between threads, and what the thread saw of what it is made from
/// ([`check`]).
pub(crate) struct Made(HostList, Vec<check::Seen>);
// SAFETY: D3D12 objects are free-threaded; the list is closed and one thread has it at a time.
unsafe impl Send for Made {}

/// One update as the call left it.
pub(super) struct Update {
    pub(super) dest: u64,
    pub(super) flags: u32,
    /// The geometries, and each one's transform.
    pub(super) geometries: Vec<(Described, Option<[u32; 12]>)>,
    /// Its place in the title's scratch.
    pub(super) scratch: u64,
    /// What the geometries name, as it was at the call (`check` alone).
    looks: Vec<check::Look>,
}

/// Where a standing structure lies.
pub(super) struct Place {
    pub(super) block: ID3D12Resource,
    pub(super) span: Option<Arc<Span>>,
    pub(super) size: u64,
}

/// A call noted.
pub(crate) struct Call {
    updates: Vec<(Update, Place)>,
    /// The scratch addresses of all the call's descriptions.
    scratches: Vec<u64>,
    /// The kind of host list the title records into.
    kind: usize,
}
// SAFETY: D3D12 objects are free-threaded; the rest is plain data.
unsafe impl Send for Call {}

/// The structures of a batch recorded together: once as many wait (`LARP_RT_TRAIL_GROUP`; 0:
/// all at the seal).
fn group() -> usize {
    static GROUP: OnceLock<usize> = OnceLock::new();
    *GROUP.get_or_init(|| group_of(std::env::var("LARP_RT_TRAIL_GROUP").ok().as_deref()))
}

fn group_of(word: Option<&str>) -> usize {
    match word.and_then(|w| w.trim().parse().ok()) {
        Some(0) => usize::MAX,
        Some(n) => n,
        None => 128,
    }
}

/// A batch so far: its list, once something was recorded in it, and what is not yet.
#[derive(Default)]
pub(crate) struct Work {
    list: Option<HostList>,
    /// The title's barriers since the last group, joined.
    barriers: Vec<Global>,
    jobs: Vec<Job>,
    copies: Vec<(Arc<crate::shadow::Shadow>, u64, u64)>,
    taken: Taken,
    kind: Option<usize>,
    /// ([`Made`])
    seen: Vec<check::Seen>,
}

impl Work {
    /// Records the calls since the last group as one, behind the barriers between them.
    /// Nothing without a host list: the structures stay as the update before left them.
    fn record(&mut self) {
        let Some(ready) = made() else { return };
        let started = Instant::now();
        if self.list.is_none() {
            let Some(list) = self.kind.and_then(crate::list::fresh_list) else { return };
            crate::cardzones::origin(&list, crate::cardzones::ORIGIN_WAIT);
            crate::cardzones::own(&list, crate::cardzones::START);
            self.list = Some(list);
        }
        let Some(list) = self.list.as_ref() else { return };
        for (copy, at, len) in self.copies.drain(..) {
            copy.refresh(list, at, len, Ask::sized(Who::RtRange, len));
        }
        if !self.barriers.is_empty() {
            list.noted_barrier();
            crate::barriers::record(&list.list7, &self.barriers, &[]);
            self.barriers.clear();
        }
        let mut jobs = std::mem::take(&mut self.jobs);
        let all = jobs.len();
        hold::keep_standing(&mut jobs);
        count(GONE, (all - jobs.len()) as u64);
        if !jobs.is_empty() {
            count(GROUPS, 1);
            repeats::timed(repeats::RECORD, || record_jobs(ready, list, jobs, false));
        }
        count(RECORD_NS, started.elapsed().as_nanos() as u64);
    }
}

impl Maker for Updates {
    type Call = Call;
    type Work = Work;
    type Barrier = Vec<Global>;
    type Out = Made;

    fn add(work: &mut Work, call: Call) {
        let started = Instant::now();
        work.kind = Some(call.kind);
        if let Some(ready) = made() {
            for (update, place) in call.updates {
                match prepared(ready, update, place, &call.scratches, &mut work.taken, &mut work.seen) {
                    Some(job) => work.jobs.push(job),
                    None => {
                        count(FAILED, 1);
                        check::failed();
                    }
                }
            }
        }
        work.copies.extend(COPIES.with(|c| std::mem::take(&mut *c.borrow_mut())));
        count(PREPARE_NS, started.elapsed().as_nanos() as u64);
        if work.jobs.len() >= group() {
            work.record();
        }
    }

    fn barrier(work: &mut Work, barrier: Vec<Global>) {
        for g in barrier {
            hold::join(&mut work.barriers, g);
        }
    }

    fn finish(mut work: Work) -> Option<Made> {
        // (Barriers left over have no build behind them: they stand in the title's list.)
        if !work.jobs.is_empty() {
            work.record();
        }
        let list = work.list.take()?;
        list.close();
        Some(Made(list, work.seen))
    }
}

/// `update` as the host builds it, in the place the standing structure has: [`super::job_of`],
/// the sizes, and the scratch (the layer's own when a build of the batch has the title's range
/// already).
fn prepared(
    ready: &Ready,
    update: Update,
    place: Place,
    scratches: &[u64],
    taken: &mut Taken,
    seen: &mut Vec<check::Seen>,
) -> Option<Job> {
    let Update { dest, flags, geometries, scratch, looks } = update;
    let header = Header { top: false, flags, count: geometries.len() as u32, descs: 0 };
    let job = job_of(dest, Ok(header), |i, _| Ok(geometries[i as usize]));
    // (Behind the thread's own reads: what changed before them is seen changed.)
    if !looks.is_empty() {
        let geometries: Vec<Described> = geometries.iter().map(|g| g.0).collect();
        seen.push(check::again(check::Seen { dest, geometries, looks }, check::When::Thread));
    }
    let mut job = job?;
    size_job(ready, &mut job);
    let titles = title_scratch(dest, scratch, scratches)?;
    job.scratch = taken.give(titles, job.info.UpdateScratchDataSizeInBytes, Taken::take);
    job.block = Some(place.block);
    job.span = place.span.map(|s| (s, place.size));
    // (The title's range is not asked for, whose entries are the title's code: the bytes the
    // structure stands in bound the update.)
    job.range = place.size;
    Some(job)
}

/// Why a call goes the old way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// A description not readable.
    Unreadable,
    /// A top level, a full build, one that asks for a size, of no geometry or of a layout the
    /// layer does not build.
    Other,
    /// A geometry the layer refuses, or with a transform it builds empty for.
    Geometry,
    /// A structure named twice.
    Twice,
    /// No structure stands there that takes the update in place.
    Standing,
    /// Not a list of ours, or no list for the title to go on in.
    List,
}
pub(super) const WHYS: usize = 6;

fn dword(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn qword(b: &[u8], at: usize) -> u64 {
    u64::from(dword(b, at)) | u64::from(dword(b, at + 4)) << 32
}

/// `len` bytes of the title's at `at`, all of `into`.
pub(super) fn bytes(at: u64, len: usize, into: &mut Vec<u8>) -> Result<(), Why> {
    into.resize(len, 0);
    (at != 0 && crate::host::read_build(at as *const u8, into)).then_some(()).ok_or(Why::Unreadable)
}

/// The update a build description asks for.
pub(super) struct Asked {
    pub(super) dest: u64,
    pub(super) flags: u32,
    /// Its geometry descriptions: how many, and where.
    pub(super) many: u32,
    pub(super) geometries: u64,
    /// Its place in the title's scratch.
    pub(super) scratch: u64,
}

/// The update the 80 bytes of the build description `d` ask for.
pub(super) fn asked(d: &[u8]) -> Result<Asked, Why> {
    let (dest, kind, flags, many, layout) = (qword(d, 0), dword(d, 8), dword(d, 12) & 0x3F, dword(d, 16), dword(d, 20));
    let asks = dword(d, 0x30);
    if dest == 0 || kind == 0 || flags & 0x20 == 0 || many == 0 || many > MOST_GEOMETRIES || layout != 0 || asks != 0 {
        return Err(Why::Other);
    }
    Ok(Asked { dest, flags, many, geometries: qword(d, 24), scratch: qword(d, 0x28) })
}

/// The 56 bytes of the geometry description `g` in host form, with the bytes of its transform.
pub(super) fn described(g: &[u8]) -> Result<(Described, Option<[u32; 12]>), Why> {
    let g = RawGeometry {
        kind: dword(g, 0),
        flags: dword(g, 4),
        transform: qword(g, 8),
        index_format: dword(g, 16),
        vertex_format: dword(g, 20),
        indices: dword(g, 24),
        vertices: dword(g, 28),
        ib: qword(g, 32),
        vb: qword(g, 40),
        stride_word: qword(g, 48),
    };
    // (1, not null: [`triangles_of`] looks at whether there is a vertex buffer. The
    // addresses are set by [`geometry`].)
    let g = if geometry_sanitize() { describe_raw(g, 1) } else { describe_raw_unsanitized(g, 1) }.map_err(|_| Why::Geometry)?;
    let placed = match g.transform {
        0 => None,
        at => Some(super::read::<[u32; 12]>(at).ok_or(Why::Unreadable)?),
    };
    if placed.is_some_and(|words| !transform_finite(&words)) {
        return Err(Why::Geometry);
    }
    Ok((g, placed))
}

/// The updates of the title's build call of `n` descriptions at `descs`, copied out of its
/// memory (nothing here points back there but what the card reads), and the call's scratch
/// addresses. ([`ahead`] notes its calls by this too.)
pub(super) fn read(n: u64, descs: u64) -> Result<(Vec<Update>, Vec<u64>), Why> {
    if n == 0 {
        return Err(Why::Other);
    }
    let (mut all, mut raw) = (Vec::new(), Vec::new());
    bytes(descs, n as usize * 80, &mut all)?;
    let scratches: Vec<u64> = all.chunks_exact(80).map(|d| qword(d, 0x28)).collect();
    let mut updates: Vec<Update> = Vec::with_capacity(n as usize);
    for d in all.chunks_exact(80) {
        let Asked { dest, flags, many, geometries: at, scratch } = asked(d)?;
        if updates.iter().any(|u| u.dest == dest) {
            return Err(Why::Twice);
        }
        bytes(at, many as usize * 56, &mut raw)?;
        let geometries = raw.chunks_exact(56).map(described).collect::<Result<Vec<_>, Why>>()?;
        updates.push(Update { dest, flags, geometries, scratch, looks: Vec::new() });
    }
    Ok((updates, scratches))
}

/// What a structure must be for an update of it to be noted: a bottom level that takes updates
/// at its name in a block, none of its geometries built empty, and a copy of positions that
/// holds the update's (`copy`: its bytes; then the bytes and triangles it must hold), so that
/// the update moves nothing a top level reads.
pub(super) fn stands(
    top: bool,
    updatable: bool,
    at_name: bool,
    cleared: bool,
    copy: Option<u64>,
    (len, triangles): (u64, u64),
) -> bool {
    !top && updatable && at_name && !cleared && (triangles == 0 || copy.is_some_and(|c| c >= len))
}

/// Where the structures of `updates` stand, all of them or none.
pub(super) fn places(updates: &[Update]) -> Option<Vec<Place>> {
    let m = map_read();
    let m = m.as_ref()?;
    updates
        .iter()
        .map(|u| {
            let s = m.get(&u.dest)?;
            let copy = copy_len(u.geometries.iter().map(|g| &g.0.desc));
            stands(s.top, s.updatable, s.gpu == u.dest && s.lease.is_none(), s.cleared, s.range.as_ref().map(|r| r.len), copy)
                .then(|| Place { block: s.resource.clone(), span: s.span.clone(), size: s.size })
        })
        .collect()
}

/// `LARP_RT_TRAIL`: the thread, if the switch is on and it started.
fn line() -> Option<&'static Line<Updates>> {
    static LINE: OnceLock<Option<Line<Updates>>> = OnceLock::new();
    LINE.get_or_init(|| {
        if !check::on() && !larp_core::switch::on("LARP_RT_TRAIL") {
            return None;
        }
        let line = if hold::on() { Line::start("larp-rt-trail") } else { None };
        tracing::info!(
            target: "larp_gpu::host",
            on = line.is_some(),
            merge = hold::on(),
            group = group(),
            check = check::on(),
            "LARP_RT_TRAIL=1: the title's updates of standing bottom levels are noted at its call and made by a thread of ours, in a \
             list run at the call's place (needs LARP_RT_BUILD_MERGE)"
        );
        line
    })
    .as_ref()
}

/// Whether the title's updates go to that thread.
pub(super) fn on() -> bool {
    line().is_some()
}

/// The most structures of a batch: past it the list is cut again.
const MOST: usize = 4096;

/// Keeps the thread from making anything ([`Line::still`]).
pub(super) type Still = Option<MutexGuard<'static, ()>>;

/// The title's build call of `n` descriptions at `descs` on its list `list`: noted, or (`Err`)
/// to go the old way while what comes back is held, with no batch under way that writes one of
/// its structures.
pub(super) fn push(list: usize, n: u64, descs: u64) -> Result<(), Still> {
    let Some(line) = line() else { return Err(None) };
    let started = Instant::now();
    count(CALLS, 1);
    let noted = note(line, list, n, descs).map_err(|why| {
        count(OLD + why as usize, 1);
        let names: Vec<u64> = (0..n).filter_map(|i| super::read::<u64>(descs + i * 80)).collect();
        // A batch open on this list that writes one of them is sealed first.
        let this = list as crate::object::This;
        if crate::list::with_recording_quiet(this, |l, _| l.waits().builds.trail_is(|open| open.writes(&names))) == Some(true) {
            hold::before(list);
        }
        before(|name| names.contains(&name))
    });
    count(CALL_NS, started.elapsed().as_nanos() as u64);
    due();
    noted
}

fn note(line: &'static Line<Updates>, list: usize, n: u64, descs: u64) -> Result<(), Why> {
    let this = list as crate::object::This;
    let (mut updates, scratches) = read(n, descs)?;
    let places = places(&updates).ok_or(Why::Standing)?;
    if check::on() {
        for u in &mut updates {
            u.looks = u.geometries.iter().map(|g| check::look(&g.0)).collect();
        }
    }
    let names: Vec<u64> = updates.iter().map(|u| u.dest).collect();
    let joins = crate::list::with_recording_quiet(this, |l, _| l.waits().builds.trail_is(|open| open.takes(&names, MOST))).ok_or(Why::List)?;
    if !joins {
        let open = line.open();
        // (What the list held is recorded in the part before; a batch open on it is sealed.)
        if !crate::list::cut_for_trail(this, open.batch()) {
            return Err(Why::List);
        }
        count(CUTS, 1);
        crate::list::with_recording_quiet(this, |l, _| l.waits().builds.trail_opened(open));
    }
    count(UPDATES, updates.len() as u64);
    crate::list::with_recording_quiet(this, |l, _| {
        let call = Call { updates: updates.into_iter().zip(places).collect(), scratches, kind: l.alloc_kind() };
        l.waits().builds.with_trail(|open| open.call(&names, call));
        l.waits().keep();
    });
    Ok(())
}

/// Before the title does anything else with the structures `hit` takes (a full build, a copy, a
/// free): the batches under way that write one are waited for, or kept still while what comes
/// back is held.
#[must_use]
pub(super) fn before(hit: impl Fn(u64) -> bool) -> Still {
    let (waited, still) = line()?.still(hit);
    if waited {
        count(WAITED_TITLE, 1);
    }
    still
}

/// The host list of `part`, for its submission.
pub(crate) fn submitted(part: &Part) -> Option<HostList> {
    let made = if part.is_made() {
        part.take()
    } else {
        let started = Instant::now();
        let made = part.take();
        count(WAITED_SUBMIT, 1);
        count(WAITED_NS, started.elapsed().as_nanos() as u64);
        made
    };
    made.map(|Made(list, seen)| {
        for s in seen {
            check::again(s, check::When::Submission);
        }
        list
    })
}

pub(super) mod check;

const CALLS: usize = 0;
const UPDATES: usize = 1;
const CUTS: usize = 2;
const FAILED: usize = 3;
const GONE: usize = 4;
const WAITED_TITLE: usize = 5;
const WAITED_SUBMIT: usize = 6;
const WAITED_NS: usize = 7;
const CALL_NS: usize = 8;
const PREPARE_NS: usize = 9;
const RECORD_NS: usize = 10;
const GROUPS: usize = 11;
/// Calls the old way, by [`Why`].
const OLD: usize = 12;

/// Since the last report.
static N: [AtomicU64; OLD + WHYS] = [const { AtomicU64::new(0) }; OLD + WHYS];

fn count(what: usize, n: u64) {
    N[what].fetch_add(n, Ordering::Relaxed);
}

/// The report, every five seconds of build calls.
fn due() {
    static LAST: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
    let frame = crate::frame::current();
    let frames = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let Some((at, from)) = *last else {
            *last = Some((Instant::now(), frame));
            return;
        };
        if frame == from || at.elapsed().as_secs() < 5 {
            return;
        }
        *last = Some((Instant::now(), frame));
        (frame - from) as f64
    };
    let n: [f64; OLD + WHYS] = std::array::from_fn(|i| N[i].swap(0, Ordering::Relaxed) as f64 / frames);
    let old = &n[OLD..];
    tracing::info!(
        target: "larp_gpu::host",
        "the title's structure updates on a thread of ours (LARP_RT_TRAIL), per frame over {frames:.0} frames: {:.1} build calls, {:.1} \
         updates noted in {:.2} batches, recorded in {:.1} groups; calls the old way: {:.2} unreadable, {:.2} not updates, {:.2} a geometry, {:.2} one named \
         twice, {:.2} none standing, {:.2} no list; {:.3} updates that failed on the thread, {:.3} of structures gone; ms: the title's \
         calls {:.3}, the thread preparing {:.3}, recording {:.3}; the submission waited {:.2} times, {:.3} ms; the title waited {:.2} \
         times",
        n[CALLS],
        n[UPDATES],
        n[CUTS],
        n[GROUPS],
        old[0],
        old[1],
        old[2],
        old[3],
        old[4],
        old[5],
        n[FAILED],
        n[GONE],
        n[CALL_NS] / 1e6,
        n[PREPARE_NS] / 1e6,
        n[RECORD_NS] / 1e6,
        n[WAITED_SUBMIT],
        n[WAITED_NS] / 1e6,
        n[WAITED_TITLE],
    );
    check::report(frame);
}

#[cfg(test)]
mod tests;
