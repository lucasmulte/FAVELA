//! Queue of objects waiting for submissions to finish ([`super::RETIRED_RELEASE`]).
//! ([`super::RETIRED`] waits in two stages here and stays a plain list.)
//!
//! From Darner's `crates/darner-gpu/src/host/retirement.rs` (497e8ac6, Jesper-Andersson),
//! a port of PR #274 (MystifiedSky), GPL-3.0-or-later: entries are kept by the
//! submission number they wait for, so a drain visits only the entries it
//! releases instead of walking and partitioning the whole queue under the
//! lock. Objects wait many submissions, so the queues are long.

use std::collections::BTreeMap;

pub(super) struct RetirementQueue<T> {
    waiting: BTreeMap<u64, Vec<T>>,
    len: usize,
}

impl<T> RetirementQueue<T> {
    pub(super) const fn new() -> Self {
        Self { waiting: BTreeMap::new(), len: 0 }
    }

    pub(super) fn push(&mut self, at: u64, object: T) {
        self.waiting.entry(at).or_default().push(object);
        self.len += 1;
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Move entries waiting for `finished` or earlier to `done` without
    /// dropping their objects here: by submission number, and in arrival
    /// order within one.
    pub(super) fn select_ready(&mut self, finished: u64, done: &mut Vec<(u64, T)>) {
        while let Some(first) = self.waiting.first_entry() {
            if *first.key() > finished {
                break;
            }
            let (at, objects) = first.remove_entry();
            self.len -= objects.len();
            done.extend(objects.into_iter().map(|object| (at, object)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RetirementQueue;
    use std::sync::{Arc, Mutex};

    /// Records the order objects are dropped in.
    struct Note(char, Arc<Mutex<Vec<char>>>);
    impl Drop for Note {
        fn drop(&mut self) {
            self.1.lock().unwrap().push(self.0);
        }
    }

    #[test]
    fn releases_only_after_their_fence_by_number_then_arrival() {
        let mut q = RetirementQueue::new();
        let mut done = Vec::new();
        q.select_ready(0, &mut done);
        for (at, c) in [(120, 'a'), (100, 'b'), (140, 'c'), (110, 'd'), (130, 'e'), (110, 'f')] {
            q.push(at, c);
        }
        q.select_ready(99, &mut done);
        assert!(done.is_empty());
        assert_eq!(q.len(), 6);
        q.select_ready(110, &mut done);
        assert_eq!(done, vec![(100, 'b'), (110, 'd'), (110, 'f')]);
        assert_eq!(q.len(), 3);
        // A number behind ones already waiting is released as soon as it may be.
        q.push(111, 'g');
        q.select_ready(120, &mut done);
        assert_eq!(&done[3..], &[(111, 'g'), (120, 'a')]);
        q.select_ready(140, &mut done);
        assert_eq!(&done[5..], &[(130, 'e'), (140, 'c')]);
        assert!(q.is_empty());
    }

    #[test]
    fn objects_are_not_dropped_by_selection() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut q = RetirementQueue::new();
        q.push(2, Note('b', log.clone()));
        q.push(1, Note('a', log.clone()));
        q.push(9, Note('z', log.clone()));
        let mut done = Vec::new();
        q.select_ready(2, &mut done);
        assert!(log.lock().unwrap().is_empty(), "dropped under the lock");
        drop(done);
        assert_eq!(*log.lock().unwrap(), vec!['a', 'b']);
        assert_eq!(q.len(), 1);
    }
}
