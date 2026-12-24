use super::*;

/// Where a call of five bytes at `rva` goes.
fn callee(site: &CallSite) -> usize {
    assert_eq!(site.bytes[0], 0xE8);
    let rel = i32::from_le_bytes([site.bytes[1], site.bytes[2], site.bytes[3], site.bytes[4]]);
    (site.rva + 5).wrapping_add_signed(rel as isize)
}

#[test]
fn each_call_names_the_function_its_hook_stands_in_for() {
    assert_eq!(callee(&SITE_CLOSE), QUEUE_LOCK);
    assert_eq!(callee(&SITE_TAKE), QUEUE_LOCK);
    assert_eq!(callee(&SITE_WAKE), SET_EVENT);
    assert_eq!(callee(&SITE_WAIT), WAIT_EVENT);
    assert_eq!(callee(&SITE_RUN), RUN_TASK);
}

#[test]
fn compared_code_does_not_cover_a_call_that_is_replaced() {
    let sites = [SITE_CLOSE, SITE_WAKE, SITE_WAIT, SITE_TAKE, SITE_RUN];
    for code in TAKE_CODE.iter().chain(&CLOSE_CODE).chain(&YIELD_CODE).chain(&behind::RECORD_CODE) {
        for site in &sites {
            let apart = site.rva + 5 <= code.rva || code.rva + code.bytes.len() <= site.rva;
            assert!(apart, "{} and the call at {:#x}", code.what, site.rva);
        }
    }
    // The yield returns right behind the call in the phase's start.
    let start = &YIELD_CODE[0];
    let call = YIELD_RETURN - 5 - start.rva;
    assert_eq!(start.bytes[call], 0xE8);
}

#[test]
fn the_words_used_are_in_no_array_that_is_moved() {
    let table = larp_game::hooks::hooks(BUILD).and_then(|h| h.subrender).expect("the build has a table");
    assert_eq!(table.run_phases, RUN_PHASES);
    for (rva, len) in [(COUNT, 4), (WOKEN, 4)] {
        for t in table.tables {
            assert!(rva + len <= t.rva || t.rva + t.len <= rva, "{rva:#x} is in the array at {:#x}", t.rva);
        }
    }
}

#[test]
fn each_kept_wake_is_made_once_and_in_order() {
    let wakes = Wakes::new();
    for event in 1..=8 {
        assert!(wakes.keep(event));
    }
    let mut set = Vec::new();
    wakes.make(|event| set.push(event));
    wakes.make(|event| set.push(event));
    assert_eq!(set, [1, 2, 3, 4, 5, 6, 7, 8]);
    for event in 0..16 {
        assert!(wakes.keep(event));
    }
    assert!(!wakes.keep(17), "full: the caller sets it at once");
}

#[test]
fn other_code_places_nothing() {
    // Two pages of code of ours, one of its bytes other than what was read.
    let mut image = vec![0u8; 64];
    image[8..13].copy_from_slice(&[0xE8, 1, 2, 3, 4]);
    image[20..25].copy_from_slice(&[0xE8, 9, 9, 9, 9]);
    let base = image.as_ptr() as usize;
    let sites = [
        (CallSite { rva: 8, bytes: [0xE8, 1, 2, 3, 4] }, 0x1000),
        (CallSite { rva: 20, bytes: [0xE8, 9, 9, 9, 8] }, 0x1000),
    ];
    let before = image.clone();
    // SAFETY: the bytes are only compared: the second call is other code.
    let placed = unsafe { place(base, &sites) };
    assert!(placed.unwrap_err().contains("0x14"));
    assert_eq!(image, before);
    let code = [Code { what: "code", rva: 8, bytes: &[0xE8, 1] }, Code { what: "other", rva: 20, bytes: &[0xE9] }];
    // SAFETY: inside `image`.
    unsafe {
        assert!(as_read(base, &code[..1]).is_ok());
        assert!(as_read(base, &code).unwrap_err().contains("other"));
    }
}

#[test]
fn the_report_has_the_longest_tasks_first() {
    let row = |number: u64, runs, ran_us, last| Row {
        key: number << 32 | 0x10,
        runs,
        taken_us: 5_800 * runs,
        waited_us: 0,
        ran_us,
        lists_us: ran_us / 4,
        fast_ns: ran_us * 750,
        seen_ns: ran_us * 1000,
        last,
    };
    // Ten short runs add up to more than one long one, and come second.
    let rows = longest(vec![row(1, 20, 40_000, 0), row(78, 2, 36_000, 2)]);
    let text = table(&rows, 2);
    assert_eq!(
        text,
        " | 78:0x10 n=1.00 taken=5.80 waited=0.00 ran=18.00 lists=4.50 last=100% | 1:0x10 n=10.00 taken=5.80 waited=0.00 ran=2.00 lists=0.50 last=0%"
    );
    // (Two threads, of 60 and 16 ms over the two frames.)
    let cores = on_fast(&rows, &[(45_000_000, 60_000_000), (0, 16_000_000)], 2);
    assert_eq!(cores.unwrap(), " | 78:0x10 fast=75% | 1:0x10 fast=75% | threads 30.00ms:75% 8.00ms:0%");
    assert_eq!(on_fast(&rows, &[], 2), None, "no thread was looked at");
}

#[test]
fn wakes_are_held_only_if_every_empty_entry_has_room() {
    assert!(may_hold(8, 8, 31));
    assert!(may_hold(8, 8, 120));
    assert!(!may_hold(8, 8, 121), "the loop would find the ring full with no one to empty it");
    assert!(!may_hold(0, 0, 1));
    assert!(!may_hold(7, 8, 31), "one was set at once");
}

#[test]
fn a_kind_keeps_its_place_and_a_crowded_one_has_none() {
    let kinds: Vec<Kind> = (0..4).map(|_| Kind::new()).collect();
    let at = kind_at(&kinds, 7).unwrap();
    assert_eq!(kind_at(&kinds, 7), Some(at));
    let mut places: Vec<usize> = [7, 8, 9, 10].iter().map(|&key| kind_at(&kinds, key).unwrap()).collect();
    places.sort_unstable();
    assert_eq!(places, [0, 1, 2, 3]);
    assert_eq!(kind_at(&kinds, 11), None);
    assert_eq!(kind_at(&kinds, 0), None);
}

#[test]
fn a_task_is_read_as_the_title_lays_it_out() {
    #[repr(C)]
    struct Phase {
        semaphore: usize,
        function: usize,
        argument: usize,
        word: u32,
        number: u32,
    }
    let base = 0x1_4000_0000usize;
    let phase = Phase { semaphore: 0, function: base + 0x93_CD10, argument: 0, word: 0, number: 78 };
    let task = [&raw const phase as usize, 0];
    // SAFETY: laid out as the title's.
    unsafe {
        assert_eq!(key_of(task.as_ptr() as usize, base), Some(78 << 32 | 0x93_CD10));
        assert_eq!(key_of(&raw const task[1] as usize, base), None);
        assert_eq!(key_of(0, base), None);
    }
}

#[test]
fn a_function_that_only_jumps_is_known_by_the_code_it_jumps_to() {
    // As the light task's, posted as +0x15b4aa0 with its code at +0x15b4ab0.
    let ahead = [0xE9u8, 0x0B, 0, 0, 0];
    let back = [0xE9u8, 0xF0, 0xFF, 0xFF, 0xFF];
    let code = [0x48u8, 0x8B, 0x0D, 0xE1, 0x27];
    let [ahead, back, code] = [&ahead, &back, &code].map(|bytes| bytes.as_ptr() as usize);
    // SAFETY: five bytes each.
    let bodies = unsafe { [body_of(ahead), body_of(back), body_of(code)] };
    assert_eq!(bodies, [ahead + 0x10, back - 0xB, code]);
}

#[test]
fn the_long_tasks_are_known_by_what_the_title_posts() {
    // Each function as it is posted, and how its code begins: the ray tracing's reads a word
    // before its jump, the light's and the third are only one.
    let posted: [(u32, [u8; 5]); 3] = [
        (0x93_CD10, [0x48, 0x8B, 0x0D, 0xE1, 0x27]),
        (0x15B_4AA0, [0xE9, 0x0B, 0, 0, 0]),
        (0x125_8AD0, [0xE9, 0x0B, 0, 0, 0]),
    ];
    let known = posted.each_ref().map(|(rva, code)| {
        let at = code.as_ptr() as usize;
        // SAFETY: five bytes.
        let body = unsafe { body_of(at) };
        rva.wrapping_add(body.wrapping_sub(at) as u32)
    });
    assert_eq!(known, larp_hle::recordcores::LONG);
}

#[test]
fn a_switch_places_only_the_calls_it_needs() {
    let sites = |asked: Asked| asked.sites().iter().map(|(site, _)| site.rva).collect::<Vec<_>>();
    assert!(sites(Asked::default()).is_empty());
    assert!(Asked::default().code().is_empty());
    let yields = Asked { skip_yield: true, ..Asked::default() };
    assert_eq!(sites(yields), [SITE_RUN.rva]);
    let times = Asked { times: true, ..Asked::default() };
    assert_eq!(sites(times), [SITE_RUN.rva, SITE_TAKE.rva]);
    let wakes = Asked { hold_wakes: true, ..Asked::default() };
    assert_eq!(sites(wakes), [SITE_CLOSE.rva, SITE_WAKE.rva, SITE_WAIT.rva]);
    let thin = Asked { thin: true, ..Asked::default() };
    assert_eq!(sites(thin), [SITE_RUN.rva]);
    let cores = Asked { cores: true, ..Asked::default() };
    assert_eq!(sites(cores), [SITE_RUN.rva]);
    assert_eq!((thin.code().len(), wakes.code().len(), times.code().len(), cores.code().len()), (3, 1, 1, 3));
    let kept = Asked { kept: true, ..Asked::default() };
    assert_eq!(sites(kept), sites(times));
    assert_eq!(kept.code().len(), 1);
    let behind = Asked { behind: true, ..Asked::default() };
    assert_eq!((sites(behind), behind.code().len()), (vec![SITE_RUN.rva], 2));
}

#[test]
fn the_part_in_list_calls_is_a_share_of_the_run() {
    assert_eq!(share(1000, (50, 100), (250, 500)), 500);
    assert_eq!(share(1000, (0, 0), (0, 400)), 0);
    assert_eq!(share(1000, (0, 7), (9, 7)), 1000, "no more than the run, and no division by zero");
    assert_eq!(share(1000, (u64::MAX - 9, u64::MAX - 19), (0, 20)), 250, "the counters may wrap");
}
