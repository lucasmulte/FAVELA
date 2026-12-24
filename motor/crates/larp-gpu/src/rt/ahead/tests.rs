// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente RT em paralelo (22/12/2026). Desenho e codigo nossos.

use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize};

/// Calls that become the square of their number.
struct Squares;

#[derive(Default)]
struct Number {
    n: u64,
    /// How long making it takes.
    turns: u32,
    /// It is made only once this is set.
    gate: Option<Arc<AtomicBool>>,
    /// The making falls this many times.
    falls: usize,
    /// How many times it was begun.
    begun: AtomicUsize,
    /// Where each writes itself as it is begun.
    order: Option<Arc<Mutex<Vec<u64>>>>,
}

impl Number {
    fn of(n: u64) -> Number {
        Number { n, ..Number::default() }
    }

    fn begun(&self) -> usize {
        self.begun.load(Ordering::Acquire)
    }
}

impl Make for Squares {
    type Note = Number;
    type Out = u64;

    fn make(note: &Number) -> u64 {
        if let Some(order) = &note.order {
            order.lock().unwrap_or_else(|e| e.into_inner()).push(note.n);
        }
        let times = note.begun.fetch_add(1, Ordering::AcqRel);
        assert!(times >= note.falls, "a call that does not come through");
        while note.gate.as_ref().is_some_and(|g| !g.load(Ordering::Acquire)) {
            std::thread::yield_now();
        }
        (0..note.turns).for_each(|_| std::hint::spin_loop());
        note.n * note.n
    }
}

fn crew(name: &str, many: usize) -> &'static Crew<Squares> {
    Crew::start(name, many, || {}).expect("a thread")
}

/// What `calls` became and whether each was waited for, and how many were made by who took them.
fn taken(calls: Calls<Squares>) -> (Vec<(u64, bool)>, usize) {
    let mut all = Vec::new();
    let here = calls.take(|_, out, waited| all.push((out, waited.is_some())));
    (all, here)
}

fn until(what: impl Fn() -> bool) {
    while !what() {
        std::thread::yield_now();
    }
}

#[test]
fn calls_come_in_the_titles_order_whatever_order_they_are_made_in() {
    let crew = crew("ahead-test-order", 3);
    for round in 0..20 {
        let mut calls = Calls::default();
        for n in 0..60 {
            // (Every seventh takes long: those behind it are over first.)
            let turns = if n % 7 == round % 7 { 20_000 } else { 50 };
            calls.add(&[n], crew.leave(Number { turns, ..Number::of(n) }));
        }
        assert_eq!(calls.structures(), 60);
        let mut all = Vec::new();
        calls.take(|note, out, _| {
            // Made once, by a thread or here.
            assert_eq!(note.begun(), 1);
            all.push((note.n, out));
        });
        // As one thread makes them, one after another.
        let one_by_one: Vec<(u64, u64)> = (0..60).map(|n| (n, Squares::make(&Number::of(n)))).collect();
        assert_eq!(all, one_by_one);
    }
}

#[test]
fn what_no_thread_has_begun_is_made_by_who_takes_it() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut calls = Calls::default();
    for n in 0..5 {
        calls.add(&[n], Arc::new(Ticket::new(Number { order: Some(order.clone()), ..Number::of(n) })));
    }
    assert_eq!(taken(calls), (vec![(0, false), (1, false), (4, false), (9, false), (16, false)], 5));
    // From the last on, away from the threads.
    assert_eq!(*order.lock().unwrap_or_else(|e| e.into_inner()), [4, 3, 2, 1, 0]);
}

#[test]
fn only_a_call_under_way_is_waited_for() {
    let crew = crew("ahead-test-wait", 1);
    let gate = Arc::new(AtomicBool::new(false));
    let first = crew.leave(Number { gate: Some(gate.clone()), ..Number::of(3) });
    until(|| first.note.begun() == 1);
    // The one thread stands at the first; the second is left, and made by who takes both.
    let second = crew.leave(Number::of(4));
    let mut calls = Calls::default();
    calls.add(&[3], first);
    calls.add(&[4], second.clone());
    let takes = std::thread::spawn(move || taken(calls));
    until(|| second.note.begun() == 1);
    std::thread::sleep(Duration::from_millis(30));
    assert!(!takes.is_finished());
    gate.store(true, Ordering::Release);
    let (all, here) = takes.join().expect("no panic");
    assert_eq!((all[0].0, all[1], here), (9, (16, false), 1));
    // The thread finds the second taken, and lets it be.
    let third = crew.leave(Number::of(5));
    until(|| third.note.begun() == 1);
    assert_eq!(second.note.begun(), 1);
}

#[test]
fn a_call_that_falls_on_a_thread_is_made_by_who_takes_it() {
    let crew = crew("ahead-test-falls", 1);
    let bad = crew.leave(Number { falls: 1, ..Number::of(6) });
    until(|| bad.note.begun() == 1);
    let mut calls = Calls::default();
    calls.add(&[6], bad.clone());
    let (all, _) = taken(calls);
    assert_eq!(all.iter().map(|a| a.0).collect::<Vec<_>>(), [36]);
    assert_eq!(bad.note.begun(), 2);
    // And the thread goes on.
    let next = crew.leave(Number::of(7));
    until(|| matches!(*next.state(), State::Made(49)));
}

#[test]
fn a_list_reset_with_calls_left_holds_nobody() {
    let crew = crew("ahead-test-reset", 1);
    let gate = Arc::new(AtomicBool::new(false));
    let mut calls = Calls::default();
    calls.add(&[1], crew.leave(Number { gate: Some(gate.clone()), ..Number::of(1) }));
    calls.add(&[2], crew.leave(Number::of(2)));
    drop(calls);
    gate.store(true, Ordering::Release);
    let mut calls = Calls::default();
    calls.add(&[8], crew.leave(Number::of(8)));
    assert_eq!(taken(calls).0.iter().map(|a| a.0).collect::<Vec<_>>(), [64]);
}

#[test]
fn the_structures_of_the_calls_left_are_known_by_name() {
    let mut calls = Calls::<Squares>::default();
    assert!(calls.is_empty() && calls.structures() == 0 && !calls.writes(1));
    calls.add(&[1, 2], Arc::new(Ticket::new(Number::of(1))));
    calls.add(&[3], Arc::new(Ticket::new(Number::of(2))));
    assert!(!calls.is_empty() && calls.structures() == 3);
    assert!(calls.writes(1) && calls.writes(3) && !calls.writes(4));
}

#[test]
fn a_threads_own_copies_are_put_back() {
    // (No copy can be made without a card: an empty list stands for one, told by its room.)
    COPIES.set(Vec::with_capacity(17));
    {
        let _aside = Aside(COPIES.take());
        assert_eq!(COPIES.with_borrow(Vec::capacity), 0);
    }
    assert!(COPIES.with_borrow(Vec::capacity) >= 17);
    let fell: std::thread::Result<()> = std::panic::catch_unwind(|| {
        let _aside = Aside(COPIES.take());
        COPIES.set(Vec::with_capacity(3));
        panic!("a making that falls");
    });
    assert!(fell.is_err() && COPIES.with_borrow(Vec::capacity) >= 17);
}

#[test]
fn four_threads_unless_told() {
    assert_eq!(threads_of(None), 4);
    assert_eq!(threads_of(Some("")), 4);
    assert_eq!(threads_of(Some("?")), 4);
    assert_eq!(threads_of(Some(" 6 ")), 6);
    assert_eq!((threads_of(Some("0")), threads_of(Some("99"))), (1, 8));
}

#[test]
fn the_threads_go_over_the_recording_threads() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_NORMAL,
    };
    // SAFETY: a plain query of the calling thread's own handle.
    let now = || unsafe { GetThreadPriority(GetCurrentThread()) };
    let (before, after) = std::thread::spawn(move || {
        let before = now();
        settled();
        (before, now())
    })
    .join()
    .expect("no panic");
    assert_eq!((before, after), (THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_ABOVE_NORMAL));
}

#[test]
fn the_threads_keep_to_the_efficient_cores_where_there_are_enough() {
    use larp_core::processor::simulated;
    let owner = simulated::owner();
    assert_eq!(economical(Some(&owner), u64::MAX, false), owner.efficient());
    assert_eq!(economical(Some(&owner), u64::MAX, false).count_ones(), 16);
    // Never where someone chose the process's processors, or left it few of these.
    assert_eq!(economical(Some(&owner), u64::MAX, true), 0);
    assert_eq!(economical(Some(&owner), owner.fast(), false), 0);
    assert_eq!(economical(Some(&owner), 0b1_1111, false), 0, "three of them");
    // Nor where all cores are alike, or nothing is known of them.
    assert_eq!(economical(Some(&simulated::ryzen_9800x3d()), u64::MAX, false), 0);
    assert_eq!(economical(None, u64::MAX, false), 0);
}
