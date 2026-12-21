use super::judge::{DEAD_MS, FIRST_WAIT_MS, Meter, QUIET_MS, SLOW_MS, STOOD_MS, STUCK_MS, TELL_MS, UNHEARD_MS};
use super::*;

fn layout() -> &'static AudioOutput {
    &larp_game::hooks::hooks("b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93")
        .and_then(|h| h.audio_mix_unlock.as_ref())
        .expect("the build's entry")
        .output
}

/// The part of the title that loses its output and finds it again, as read in its code: one
/// step of its audio loop and one of its recovery thread, on an engine of its layout.
struct Title {
    engine: Vec<u32>,
    /// The image's data: only `boot_failed` of it.
    flag: Vec<u32>,
    o: AudioOutput,
    recover: bool,
    /// The semaphore the loop signals.
    signalled: bool,
    /// Playback devices Windows has now.
    present: u32,
}

impl Title {
    fn new(recover: bool) -> Title {
        let o = AudioOutput { boot_failed: 0, ..*layout() };
        let t = Title { engine: vec![0; 0x3_DE00 / 4], flag: vec![0], o, recover, signalled: false, present: 1 };
        t.set(o.done, 1);
        t.set(o.open, 1);
        t.devices(1);
        t
    }
    fn at(&self) -> usize {
        self.engine.as_ptr() as usize
    }
    fn base(&self) -> usize {
        self.flag.as_ptr() as usize
    }
    fn set(&self, field: usize, v: u8) {
        unsafe { byte(self.at() + field) }.store(v, Ordering::Relaxed);
    }
    fn devices(&self, n: u32) {
        unsafe { word(self.at() + self.o.devices) }.store(n, Ordering::Relaxed);
    }
    fn state(&self) -> State {
        unsafe { read_state(self.at(), &self.o) }
    }
    fn set_no_output(&self, on: bool) {
        if on {
            unsafe { mark_gave_up(self.base(), self.at(), &self.o, self.recover) };
        }
        self.set(self.o.no_output, on.into());
    }
    /// title+0x1E9_5040
    fn audio_loop(&mut self) {
        let s = self.state();
        if s.devices == 0 && !s.no_output {
            self.set_no_output(true);
        }
        if s.reopening {
            if s.done {
                self.set(self.o.asked, 0);
                self.set(self.o.reopening, 0);
            }
        } else if s.asked {
            self.signalled = true;
            self.set(self.o.reopening, 1);
            self.set(self.o.done, 0);
        }
    }
    /// One try of title+0x1DA_8740, up to its end when it works.
    fn recovery(&mut self) {
        if !self.signalled {
            return;
        }
        self.devices(self.present);
        self.set(self.o.open, (self.present > 0).into());
        if self.present == 0 {
            return;
        }
        self.signalled = false;
        self.set(self.o.done, 1);
        if unsafe { byte(self.base()) }.swap(0, Ordering::Relaxed) == 1 {
            self.set_no_output(false);
        }
    }
}

/// The monitor with the only active output goes; another device is there a moment later.
fn device_lost_and_back(title: &mut Title) {
    title.present = 0;
    assert!(unsafe { ask(title.base(), title.at(), &title.o, false) }, "the title's own notification");
    title.audio_loop();
    title.recovery();
    title.audio_loop();
    title.recovery();
    assert!(title.state().no_output);
    title.present = 1;
    title.recovery();
    title.audio_loop();
}

#[test]
fn without_the_mark_the_title_stays_silent_with_a_device() {
    let mut title = Title::new(false);
    device_lost_and_back(&mut title);
    let s = title.state();
    assert!(s.settled() && s.no_output, "the defect: {s:?}");
}

#[test]
fn the_title_leaves_its_silence_once_it_has_a_device() {
    let mut title = Title::new(true);
    device_lost_and_back(&mut title);
    let s = title.state();
    assert!(s.settled() && !s.no_output, "{s:?}");
    assert_eq!(title.flag, [0], "the mark is used up");
}

/// The loop read no devices, and entered the mode only after the recovery was over.
#[test]
fn a_mode_entered_after_the_recovery_is_left_by_another() {
    let mut title = Title::new(false);
    device_lost_and_back(&mut title);
    let mut judge = Judge::new(true);
    let look = |now| Look { now, state: title.state(), no_device: true, pumps: now / 10, ..Look::default() };
    assert!(judge.look(&look(1_000)).is_empty());
    assert_eq!(judge.look(&look(1_000 + STUCK_MS)), [Event::Reopen(Reason::StuckSilent)]);
    assert!(unsafe { ask(title.base(), title.at(), &title.o, true) });
    title.audio_loop();
    assert!(!unsafe { ask(title.base(), title.at(), &title.o, true) }, "not while it does");
    title.recovery();
    title.audio_loop();
    let s = title.state();
    assert!(s.settled() && !s.no_output, "{s:?}");
}

/// The mode the title enters when it is suspended, with its devices there, is not touched.
#[test]
fn the_suspended_mode_is_left_alone() {
    let title = Title::new(true);
    title.set_no_output(true);
    assert_eq!(title.flag, [0]);
    let mut judge = Judge::new(true);
    for now in (0..60_000).step_by(200) {
        assert!(judge.look(&Look { now, state: title.state(), pumps: 5, ..Look::default() }).is_empty());
    }
}

const PLAYING: State = State { no_output: false, elsewhere: false, open: true, devices: 1, asked: false, reopening: false, done: true };

/// A look every 200 ms over `times`, the changed one by `f`; the events with their times.
fn looks(judge: &mut Judge, times: std::ops::Range<u64>, f: impl Fn(&mut Look)) -> Vec<(u64, Event)> {
    let mut all = Vec::new();
    for now in times.step_by(200) {
        let mut l = Look {
            now,
            state: PLAYING,
            pumps: 1 + now / 10,
            samples: Some((0.1, 0)),
            meter: now.is_multiple_of(1_000).then_some(Meter { peak: 0.1, muted: false }),
            ..Look::default()
        };
        f(&mut l);
        all.extend(judge.look(&l).into_iter().map(|e| (now, e)));
    }
    all
}

#[test]
fn working_sound_is_not_spoken_of() {
    assert!(looks(&mut Judge::new(true), 0..600_000, |_| {}).is_empty());
}

#[test]
fn an_output_without_progress_is_opened_again_with_growing_waits() {
    let mut j = Judge::new(true);
    looks(&mut j, 0..10_000, |_| {});
    let e = looks(&mut j, 10_000..60_000, |l| l.pumps = 1_000);
    let at: Vec<u64> = e.iter().map(|(t, e)| (*t, assert_eq!(*e, Event::Reopen(Reason::NoProgress))).0).collect();
    assert_eq!(at[0], 10_000 + DEAD_MS);
    assert_eq!(at[1] - at[0], FIRST_WAIT_MS);
    assert!(at.windows(3).all(|w| w[2] - w[1] >= 2 * (w[1] - w[0])), "{at:?}");
    // Before the audio thread runs there are no pumps to miss, and off nothing is asked.
    assert!(looks(&mut Judge::new(true), 0..60_000, |l| (l.pumps, l.samples) = (0, None)).is_empty());
    let mut off = Judge::new(false);
    assert_eq!(looks(&mut off, 0..60_000, |l| l.pumps = 7), [(DEAD_MS, Event::Lost(Reason::NoProgress))]);
}

/// The PC slept: the first look after it may come before the first pump.
#[test]
fn a_stop_of_the_whole_process_is_no_dead_output() {
    let mut j = Judge::new(true);
    looks(&mut j, 0..10_000, |_| {});
    let woke = 10_000 + 3_600_000;
    assert!(looks(&mut j, woke..woke + 400, |l| l.pumps = 1 + 9_800 / 10).is_empty());
    assert!(looks(&mut j, woke + 400..woke + 60_000, |_| {}).is_empty());
    // An output that stays without pumps after it is still found.
    let again = woke + 60_000 + STOOD_MS;
    let e = looks(&mut j, again..again + DEAD_MS + 200, |l| l.pumps = 5);
    assert_eq!(e, [(again + DEAD_MS, Event::Reopen(Reason::NoProgress))]);
}

#[test]
fn sound_windows_stops_hearing_is_opened_again_once() {
    let mut j = Judge::new(true);
    looks(&mut j, 0..10_000, |_| {});
    let deaf = |l: &mut Look| l.meter = l.meter.map(|m| Meter { peak: 0.0, ..m });
    let e = looks(&mut j, 10_000..200_000, deaf);
    // The new output was never heard: its meter is not trusted, so nothing more is asked.
    assert_eq!(e, [(10_000 + UNHEARD_MS, Event::Reopen(Reason::Unheard))]);
    // Never heard at all, muted by the player, or silent by the title's own doing: left alone.
    assert!(looks(&mut Judge::new(true), 0..100_000, deaf).is_empty());
    let mut j = Judge::new(true);
    looks(&mut j, 0..10_000, |_| {});
    let e = looks(&mut j, 10_000..100_000, |l| l.meter = l.meter.map(|_| Meter { peak: 0.0, muted: true }));
    assert_eq!(e, [(10_000, Event::Muted)]);
}

#[test]
fn the_titles_own_silence_is_told_not_mended() {
    let mut j = Judge::new(true);
    looks(&mut j, 0..10_000, |_| {});
    let e = looks(&mut j, 10_000..100_000, |l| {
        l.samples = Some((0.0, 0));
        l.meter = l.meter.map(|m| Meter { peak: 0.0, ..m });
    });
    assert_eq!(e, [(10_000 + QUIET_MS, Event::Quiet)]);
    assert_eq!(looks(&mut j, 100_000..110_000, |_| {}), [(100_000, Event::QuietOver { ms: 90_000 })]);
}

#[test]
fn samples_that_are_not_finite_are_told_once() {
    let mut j = Judge::new(true);
    let e = looks(&mut j, 0..30_000, |l| if l.now < 10_000 { l.samples = Some((0.1, 4)) });
    assert_eq!(e, [(0, Event::NotFinite { samples: 4 }), (9_800 + DEAD_MS, Event::FiniteAgain)]);
}

#[test]
fn gaps_are_told_together_and_only_when_there_are() {
    let mut j = Judge::new(true);
    let e = looks(&mut j, 0..40_000, |l| if l.now < 12_000 { (l.late, l.worst) = (1, 40 + l.now as u32 / 1_000) });
    let late: u32 = e.iter().map(|(_, e)| if let Event::Gaps { late, .. } = e { *late } else { panic!("{e:?}") }).sum();
    assert_eq!((e.len(), late), (3, 60));
    assert_eq!(e[1].0, TELL_MS);
}

#[test]
fn reopenings_of_the_titles_own_are_told() {
    let mut j = Judge::new(true);
    let e = looks(&mut j, 0..60_000, |l| {
        if (5_000..20_000).contains(&l.now) {
            l.state = State { open: false, devices: 0, reopening: true, done: false, ..PLAYING };
            l.pumps = 500;
        }
    });
    assert_eq!(e, [(5_000 + SLOW_MS, Event::SlowReopening { ms: SLOW_MS, devices: 0 }), (20_000, Event::Reopened { ms: 15_000 })]);
}

#[test]
fn another_default_device_is_opened() {
    let mut j = Judge::new(true);
    let e = looks(&mut j, 0..20_000, |l| l.other_device = l.now == 5_000);
    assert_eq!(e, [(5_000, Event::Reopen(Reason::OtherDevice))]);
    let mut c = DeviceCheck::default();
    assert!(!c.due(1_000_000, 0, true), "nothing without a change");
    assert!(!c.due(1_000_000, 2, true), "not at once");
    assert!(!c.due(1_002_000, 2, false), "not while the title opens it");
    assert!(c.due(1_003_000, 2, true));
    c.compared(1_003_000, true);
    assert!(!c.due(9_000_000, 2, true));
    let mut now = 9_000_000;
    let mut compared = 0;
    for _ in 0..1_000 {
        now += 200;
        if c.due(now, 3, true) {
            c.compared(now, false);
            compared += 1;
        }
    }
    assert_eq!(compared, 3, "a few tries for one change");
}

#[test]
fn the_look_at_samples_tells_peak_and_bad_ones() {
    let s = |v: &[f32]| v.iter().map(|f| AtomicU32::new(f.to_bits())).collect::<Vec<_>>();
    assert_eq!(look_at(&s(&[0.0, -0.5, 0.25])), (0.5, 0));
    assert_eq!(look_at(&s(&[f32::NAN, f32::NEG_INFINITY, 0.25])), (0.25, 2));
    assert_eq!(look_at(&s(&[-0.0])), (0.0, 0));
}
