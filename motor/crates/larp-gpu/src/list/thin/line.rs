// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente gravacao fina (22/12/2026). Desenho e codigo nossos.
// Entrega tardia (`LARP_THIN_LATE`): frente cpu15 (23/12/2026), desenho e codigo nossos.
//
//! The line: what is written down of the title's lists stands here, a [`Stream`] for each list
//! of each task, until it is made.
//!
//! **Order.** The chunks of a stream are made one after the other, in the order they were sent,
//! by one thread at a time: whoever takes a stream has it to its end, and a stream that is had
//! is not taken. Different streams are made in any order, side by side: they are different
//! lists, and the order those run in on the card is the submission's.
//!
//! **Who waits, works** ([`Line::finish`]). A thread that needs streams made takes those nobody
//! has, the longest first, and waits only for those that others have. Of these, one that is far
//! from done on a slow core is asked for: its thread lets go of it at the end of the chunk in
//! hand, and the one that waits goes on with it.
//!
//! **A task that is through** ([`Line::leave`], `LARP_THIN_LATE`) leaves its streams here. Each
//! goes as it is made, and what the task kept for their calls with the last of them. What is not
//! made when its list is submitted the submission waits for, as any other thread does.

use std::cmp::Reverse;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::notes::{Chunk, Pins};
use crate::timeline::{self, What};

/// What a task has written down of one list and is not made yet.
struct Stream {
    owner: u64,
    list: usize,
    chunks: VecDeque<Chunk>,
    /// The work in `chunks`.
    works: u32,
    /// Who makes it now, with a chunk of it in hand.
    by: Option<By>,
    /// A thread that waits for it asks for it: no worker takes it, and the one that has it lets
    /// go at its chunk's end.
    asked: bool,
}

impl Stream {
    fn is(&self, owner: u64, list: usize) -> bool {
        self.owner == owner && self.list == list
    }

    fn done(&self) -> bool {
        self.by.is_none() && self.chunks.is_empty()
    }
}

/// Who makes a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// A thread of ours, on a slow core or not.
    Worker { slow: bool },
    /// A thread that waits for it.
    Waiter,
}

/// A task that is through, with streams that are not made ([`Line::leave`]).
struct Left {
    owner: u64,
    /// How many of them.
    streams: u32,
    /// What it kept for their calls.
    pins: Pins,
}

struct Inner {
    streams: Vec<Stream>,
    left: Vec<Left>,
    /// Workers with nothing to do, and threads that wait for a stream.
    idle: u32,
    waiting: u32,
    /// Emptied chunks, for their room.
    spare: Vec<Chunk>,
    /// The work the workers made, and the time of it ([`Line::worked`]).
    worked: (u64, Duration),
}

/// The most emptied chunks kept.
const SPARE: usize = 256;

impl Inner {
    /// Whether `s` may be taken.
    fn free(s: &Stream) -> bool {
        s.by.is_none() && !s.chunks.is_empty()
    }

    /// The stream with the most work left of those nobody has that `wanted` takes.
    fn longest(&self, wanted: impl Fn(&Stream) -> bool) -> Option<usize> {
        let streams = self.streams.iter().enumerate();
        let (at, _) = streams.filter(|(_, s)| Self::free(s) && wanted(s)).max_by_key(|(_, s)| s.works)?;
        Some(at)
    }

    /// The stream a worker takes: the longest that nobody has or asks for. `first`: of the task
    /// that began first, for the lists of a task that is through are waited for in the order the
    /// tasks were queued in.
    fn next(&self, first: bool) -> Option<usize> {
        if !first {
            return self.longest(|s| !s.asked);
        }
        let streams = self.streams.iter().enumerate();
        let free = streams.filter(|(_, s)| Self::free(s) && !s.asked);
        let (at, _) = free.max_by_key(|(_, s)| (Reverse(s.owner), s.works))?;
        Some(at)
    }

    /// Asks for the stream `wanted` takes that has the most left behind the chunk a slow core
    /// has in hand, unless one of them is asked for already.
    fn ask(&mut self, wanted: impl Fn(&Stream) -> bool) {
        if self.streams.iter().any(|s| s.asked && wanted(s)) {
            return;
        }
        let slow = |s: &Stream| s.by == Some(By::Worker { slow: true }) && !s.chunks.is_empty();
        if let Some(s) = self.streams.iter_mut().filter(|s| slow(s) && wanted(s)).max_by_key(|s| s.works) {
            s.asked = true;
        }
    }

    fn put_by(&mut self, mut chunk: Chunk) {
        if self.spare.len() < SPARE {
            chunk.clear();
            self.spare.push(chunk);
        }
    }

    /// The stream of `owner` for `list` is gone if it is made to its end and `owner` is through:
    /// what `owner` kept, where it was the last of its.
    fn settle(&mut self, owner: u64, list: usize) -> Option<Pins> {
        let task = self.left.iter().position(|left| left.owner == owner)?;
        let made = self.streams.iter().position(|s| s.is(owner, list) && s.done())?;
        self.streams.swap_remove(made);
        self.left[task].streams -= 1;
        (self.left[task].streams == 0).then(|| self.left.swap_remove(task).pins)
    }
}

/// What a wait for streams was ([`Line::finish`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Wait {
    /// Streams the waiting thread made, or the rest of them, and the time of it.
    pub(super) made: u32,
    pub(super) making: Duration,
    /// The time it stood.
    pub(super) standing: Duration,
}

pub(super) struct Line {
    /// Makes the calls of a chunk into its list.
    make: fn(usize, &Chunk),
    /// Lets go of what a task that is through kept for its calls, which are all made.
    gone: fn(Pins),
    inner: Mutex<Inner>,
    work: Condvar,
    done: Condvar,
    /// How many tasks stand in `left`, and where the persistent tables that calls of theirs bind
    /// begin and end, first to last (the end 0: there is none). Written under the lock.
    left: AtomicU32,
    tables: [AtomicU64; 2],
}

/// A list left with only part of its calls must not be submitted: a panic in one ends the
/// program, as in the title's own call.
struct Whole;

impl Drop for Whole {
    fn drop(&mut self) {
        if std::thread::panicking() {
            std::process::abort();
        }
    }
}

impl Line {
    pub(super) const fn new(make: fn(usize, &Chunk), gone: fn(Pins)) -> Self {
        Line {
            make,
            gone,
            inner: Mutex::new(Inner {
                streams: Vec::new(),
                left: Vec::new(),
                idle: 0,
                waiting: 0,
                spare: Vec::new(),
                worked: (0, Duration::ZERO),
            }),
            work: Condvar::new(),
            done: Condvar::new(),
            left: AtomicU32::new(0),
            tables: [const { AtomicU64::new(0) }; 2],
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `chunk` stands behind what `owner` has sent of `list`; an empty one comes back for the
    /// calls after it. `wake`: a worker with nothing to do begins with it.
    pub(super) fn send(&self, owner: u64, list: usize, chunk: Chunk, wake: bool) -> Chunk {
        let mut guard = self.lock();
        let inner = &mut *guard;
        let at = inner.streams.iter().position(|s| s.is(owner, list)).unwrap_or_else(|| {
            let (chunks, by) = (VecDeque::new(), None);
            inner.streams.push(Stream { owner, list, chunks, works: 0, by, asked: false });
            inner.streams.len() - 1
        });
        let stream = &mut inner.streams[at];
        stream.works += chunk.works;
        stream.chunks.push_back(chunk);
        let wake = wake && stream.by.is_none() && inner.idle > 0;
        let spare = inner.spare.pop().unwrap_or_default();
        drop(guard);
        if wake {
            timeline::mark(What::Wake, timeline::whose(self), 0);
            self.work.notify_one();
        }
        spare
    }

    /// An emptied chunk nobody needs now.
    pub(super) fn put_by(&self, chunk: Chunk) {
        self.lock().put_by(chunk);
    }

    /// `owner` is through and sends no more: its streams stand here until they are made, by
    /// whoever takes or needs them, and `pins`, what it kept for their calls, are let go of
    /// behind the last. How many are not made yet.
    pub(super) fn leave(&self, owner: u64, pins: Pins) -> u32 {
        let mut inner = self.lock();
        inner.streams.retain(|s| s.owner != owner || !s.done());
        let streams = inner.streams.iter().filter(|s| s.owner == owner).count() as u32;
        if streams == 0 {
            drop(inner);
            (self.gone)(pins);
            return 0;
        }
        inner.left.push(Left { owner, streams, pins });
        self.tell(&inner);
        streams
    }

    /// `left` and `tables` are as `inner` says.
    fn tell(&self, inner: &Inner) {
        let spans = || inner.left.iter().filter_map(|left| left.pins.span());
        self.tables[0].store(spans().map(|(start, _)| start).min().unwrap_or(0), Ordering::Release);
        self.tables[1].store(spans().map(|(_, end)| end).max().unwrap_or(0), Ordering::Release);
        self.left.store(inner.left.len() as u32, Ordering::Release);
    }

    /// Whether streams of a task that is through stand here.
    pub(super) fn any_left(&self) -> bool {
        self.left.load(Ordering::Acquire) != 0
    }

    /// The tasks that are through, with calls to be made still. (One load where there is none.)
    pub(super) fn left_owners(&self) -> Vec<u64> {
        if !self.any_left() {
            return Vec::new();
        }
        self.lock().left.iter().map(|left| left.owner).collect()
    }

    /// The tasks that are through, with calls to be made still that bind a persistent table
    /// which `len` bytes at `at` meet. (Two loads where there is none.)
    pub(super) fn left_binding(&self, at: u64, len: u64) -> Vec<u64> {
        let [start, end] = [0, 1].map(|i| self.tables[i].load(Ordering::Acquire));
        if at >= end || at.saturating_add(len) <= start {
            return Vec::new();
        }
        let inner = self.lock();
        inner.left.iter().filter(|left| left.pins.meets(at, len)).map(|left| left.owner).collect()
    }

    /// The life of a thread of ours: the longest stream nobody has, to its end, then the next;
    /// `first`: of the task that began first. `slow`: whether it is on a slow core now.
    pub(super) fn work(&self, first: bool, slow: impl Fn() -> bool) {
        let mut inner = self.lock();
        loop {
            if let Some(at) = inner.next(first) {
                let began = Instant::now();
                inner = self.make_to_the_end(inner, at, By::Worker { slow: slow() });
                inner.worked.1 += began.elapsed();
                continue;
            }
            inner.idle += 1;
            inner = self.work.wait(inner).unwrap_or_else(|e| e.into_inner());
            inner.idle -= 1;
        }
    }

    /// Makes stream `at`, which nobody has, until nothing of it is left; a worker, or until it
    /// is asked for.
    fn make_to_the_end<'a>(
        &'a self,
        mut inner: MutexGuard<'a, Inner>,
        at: usize,
        by: By,
    ) -> MutexGuard<'a, Inner> {
        let stream = &mut inner.streams[at];
        let (owner, list) = (stream.owner, stream.list);
        stream.by = Some(by);
        // (Whoever asked for it has it.)
        stream.asked &= by != By::Waiter;
        // (Looked up again each time: other streams come and go meanwhile. This one stands
        // while somebody has it.)
        while let Some(stream) = inner.streams.iter_mut().find(|s| s.is(owner, list)) {
            let next = if stream.asked { None } else { stream.chunks.pop_front() };
            let Some(chunk) = next else {
                stream.by = None;
                break;
            };
            stream.works -= chunk.works;
            drop(inner);
            let whole = Whole;
            (self.make)(list, &chunk);
            drop(whole);
            inner = self.lock();
            if by != By::Waiter {
                inner.worked.0 += u64::from(chunk.works);
            }
            inner.put_by(chunk);
        }
        let kept = inner.settle(owner, list);
        if kept.is_some() {
            self.tell(&inner);
        }
        if inner.waiting > 0 {
            self.done.notify_all();
        }
        if let Some(pins) = kept {
            // (With no lock held: an object may go with it.)
            drop(inner);
            (self.gone)(pins);
            inner = self.lock();
        }
        inner
    }

    /// What the workers made since this was last asked: the work, and the time of it.
    pub(super) fn worked(&self) -> (u64, Duration) {
        std::mem::take(&mut self.lock().worked)
    }

    /// The streams `wanted` takes (by owner and list) are made and gone as this returns. `fast`:
    /// the calling thread is on a fast core, so it may ask for one a slow core has.
    pub(super) fn finish(&self, fast: bool, wanted: impl Fn(u64, usize) -> bool) -> Wait {
        let mine = |s: &Stream| wanted(s.owner, s.list);
        let _kept = timeline::span(What::WorkerWait, timeline::whose(self), 0);
        let mut wait = Wait::default();
        let mut inner = self.lock();
        loop {
            if let Some(at) = inner.longest(mine) {
                let began = Instant::now();
                inner = self.make_to_the_end(inner, at, By::Waiter);
                wait.made += 1;
                wait.making += began.elapsed();
                continue;
            }
            if inner.streams.iter().all(|s| !mine(s) || s.done()) {
                break;
            }
            if fast {
                inner.ask(mine);
            }
            let began = Instant::now();
            inner.waiting += 1;
            inner = self.done.wait(inner).unwrap_or_else(|e| e.into_inner());
            inner.waiting -= 1;
            wait.standing += began.elapsed();
        }
        // (Those of a task that is through went as they were made.)
        inner.streams.retain(|s| !mine(s));
        wait
    }
}

#[cfg(test)]
impl Line {
    /// Whether nothing stands here.
    pub(super) fn is_empty(&self) -> bool {
        self.lock().streams.is_empty()
    }

    /// Whether a thread waits for one that has what it needs.
    pub(super) fn is_waited_for(&self) -> bool {
        self.lock().waiting > 0
    }

    /// What `owner` sent and nobody has made, taken off: each chunk with its list, in order.
    pub(super) fn take(&self, owner: u64) -> Vec<(usize, Chunk)> {
        let mut taken = Vec::new();
        let mut inner = self.lock();
        for s in inner.streams.iter_mut().filter(|s| s.owner == owner) {
            let list = s.list;
            taken.extend(s.chunks.drain(..).map(|chunk| (list, chunk)));
        }
        inner.streams.retain(|s| s.owner != owner);
        inner.left.retain(|left| left.owner != owner);
        self.tell(&inner);
        taken
    }

    /// Who makes the list a worker would take next (`first` as in [`Line::work`]).
    pub(super) fn next(&self, first: bool) -> Option<(u64, usize)> {
        let inner = self.lock();
        inner.next(first).map(|at| (inner.streams[at].owner, inner.streams[at].list))
    }
}
