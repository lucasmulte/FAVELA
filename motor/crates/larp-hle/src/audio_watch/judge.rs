//! What the looks at the title's output mean: what to tell, and when to ask the title to open
//! it again. Pure.

/// Peaks under this are silence.
const SILENT: f32 = 1e-5;
/// The output is dead after this long without a pump, while it should have them.
pub(super) const DEAD_MS: u64 = 3_000;
/// The title's samples not heard by Windows for this long: its stream is dead.
pub(super) const UNHEARD_MS: u64 = 6_000;
/// Healthy but still in the mode without an output for this long: the mode is stuck.
pub(super) const STUCK_MS: u64 = 1_000;
/// The title's own silence is told after this long.
pub(super) const QUIET_MS: u64 = 20_000;
/// A reopening that is not over after this long is told.
pub(super) const SLOW_MS: u64 = 10_000;
/// Gaps are told at most this often.
pub(super) const TELL_MS: u64 = 10_000;
/// The wait after a reopening asked for, doubled each time up to the second.
pub(super) const FIRST_WAIT_MS: u64 = 5_000;
pub(super) const MOST_WAIT_MS: u64 = 60_000;
/// Looks further apart than this: the PC slept or the process stood still, its audio thread with
/// the watch. Less than [`DEAD_MS`], so that such a stop alone is never a dead output.
pub(super) const STOOD_MS: u64 = 2_000;
/// Without a reopening asked for this long, the next waits the first wait again.
const CALM_MS: u64 = 180_000;

/// The title's state of its output.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct State {
    /// In the mode without an output: the mixer writes zeros.
    pub no_output: bool,
    /// In a mode in which the output is not pumped by the usual loop.
    pub elsewhere: bool,
    /// The output is open.
    pub open: bool,
    /// Active playback devices at the last opening.
    pub devices: u32,
    /// A reopening is asked for and not begun.
    pub asked: bool,
    /// A reopening is going on (until its `done` is seen by the title's loop).
    pub reopening: bool,
    /// The last reopening is over.
    pub done: bool,
}

impl State {
    /// Open, with nothing going on.
    pub fn settled(&self) -> bool {
        self.open && self.devices > 0 && !self.asked && !self.reopening && self.done
    }
}

/// Windows' view of this process' sound on the title's device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Meter {
    pub peak: f32,
    /// Muted, or at volume 0, in Windows' volume mixer.
    pub muted: bool,
}

/// One look of the watch.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Look {
    /// Milliseconds.
    pub now: u64,
    pub state: State,
    /// The mode without an output is for want of a device.
    pub no_device: bool,
    /// Pumps so far; none yet: the output is not judged by them.
    pub pumps: u64,
    /// Gaps since the last look.
    pub late: u32,
    pub dry: u32,
    pub worst: u32,
    /// The samples' peak since the last look, and how many were not finite; `None` when not
    /// looked at since.
    pub samples: Option<(f32, u32)>,
    /// `None`: not read in this look, or no session of ours.
    pub meter: Option<Meter>,
    /// The default playback device is not the one the title has open (checked after changes).
    pub other_device: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Reason {
    StuckSilent,
    NoProgress,
    Unheard,
    OtherDevice,
}

impl Reason {
    pub fn words(self) -> &'static str {
        match self {
            Reason::StuckSilent => "it has a device again but stayed in its mode without sound",
            Reason::NoProgress => "it stopped taking samples",
            Reason::Unheard => "its sound does not reach Windows",
            Reason::OtherDevice => "the default playback device is another one",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Event {
    Reopen(Reason),
    /// Lost, with the recovery off.
    Lost(Reason),
    Reopened { ms: u64 },
    SlowReopening { ms: u64, devices: u32 },
    NotTaken,
    Gaps { late: u32, dry: u32, worst: u32 },
    Quiet,
    QuietOver { ms: u64 },
    NotFinite { samples: u32 },
    FiniteAgain,
    Muted,
}

impl Event {
    /// The event's line in the log ([`Event::Reopen`]'s is written by who asks).
    pub fn tell(self) {
        match self {
            Event::Reopen(_) => {}
            Event::Lost(r) => {
                tracing::warn!(target: "larp_gpu::host", "audio: the title's sound output is lost: {} (LARP_AUDIO_RECOVER is off)", r.words())
            }
            Event::Reopened { ms } => tracing::info!(target: "larp_gpu::host", ms, "audio: the title opened its sound output again"),
            Event::SlowReopening { ms, devices } => tracing::warn!(
                target: "larp_gpu::host",
                ms,
                devices,
                "audio: the title is still trying to open a sound output (no playback device, or one that refuses)"
            ),
            Event::NotTaken => {
                tracing::warn!(target: "larp_gpu::host", "audio: the title's audio thread does not answer a request to open the output again")
            }
            Event::Gaps { late, dry, worst } => tracing::info!(
                target: "larp_gpu::host",
                late,
                dry,
                longest_ms = worst,
                "audio: gaps in the title's sound since the last such line (late: the output got its samples late; dry: the mixer had none)"
            ),
            Event::Quiet => tracing::info!(target: "larp_gpu::host", "audio: the title itself has given only silence for 20 s"),
            Event::QuietOver { ms } => tracing::info!(target: "larp_gpu::host", ms, "audio: the title gives sound again"),
            Event::NotFinite { samples } => {
                tracing::warn!(target: "larp_gpu::host", samples, "audio: the title's mix has NaN or infinite samples")
            }
            Event::FiniteAgain => tracing::info!(target: "larp_gpu::host", "audio: the title's mix has only finite samples again"),
            Event::Muted => {
                tracing::info!(target: "larp_gpu::host", "audio: the game is muted, or at volume 0, in Windows' volume mixer")
            }
        }
    }
}

#[derive(Debug)]
pub(super) struct Judge {
    recover: bool,
    /// The last look.
    looked: Option<u64>,
    /// The pumps at the last progress (or when none was due), and when.
    pumps: (u64, u64),
    stuck_since: Option<u64>,
    reopening_since: Option<u64>,
    slow_told: bool,
    asked_since: Option<u64>,
    not_taken_told: bool,
    /// Windows' meter moved since the output was opened: it can be trusted when it stops.
    heard: bool,
    unheard_since: Option<u64>,
    muted_told: bool,
    lost: Option<Reason>,
    quiet_since: Option<u64>,
    quiet_told: bool,
    /// Samples that are not finite were seen, last at.
    bad: Option<u64>,
    gaps: (u32, u32, u32),
    gaps_told: Option<u64>,
    wait: u64,
    asked_at: Option<u64>,
}

impl Judge {
    pub fn new(recover: bool) -> Judge {
        Judge {
            recover,
            looked: None,
            pumps: (0, 0),
            stuck_since: None,
            reopening_since: None,
            slow_told: false,
            asked_since: None,
            not_taken_told: false,
            heard: false,
            unheard_since: None,
            muted_told: false,
            lost: None,
            quiet_since: None,
            quiet_told: false,
            bad: None,
            gaps: (0, 0, 0),
            gaps_told: None,
            wait: FIRST_WAIT_MS,
            asked_at: None,
        }
    }

    pub fn look(&mut self, l: &Look) -> Vec<Event> {
        let mut events = Vec::new();
        if self.looked.replace(l.now).is_some_and(|at| l.now - at > STOOD_MS) {
            self.forget(l);
        }
        self.reopenings(l, &mut events);
        self.samples(l, &mut events);
        self.meter(l, &mut events);
        let lost = self.lost(l);
        if let Some(reason) = lost {
            if !self.recover {
                if self.lost != lost {
                    events.push(Event::Lost(reason));
                }
            } else if self.asked_at.is_none_or(|at| l.now - at >= self.wait) {
                self.wait = match self.asked_at {
                    Some(at) if l.now - at < CALM_MS => (self.wait * 2).min(MOST_WAIT_MS),
                    _ => FIRST_WAIT_MS,
                };
                self.asked_at = Some(l.now);
                self.forget(l);
                events.push(Event::Reopen(reason));
            }
        }
        self.lost = lost;
        self.gaps = (self.gaps.0 + l.late, self.gaps.1 + l.dry, self.gaps.2.max(l.worst));
        let (late, dry, worst) = self.gaps;
        if late + dry > 0 && self.gaps_told.is_none_or(|at| l.now - at >= TELL_MS) {
            events.push(Event::Gaps { late, dry, worst });
            self.gaps = (0, 0, 0);
            self.gaps_told = Some(l.now);
        }
        events
    }

    /// What was seen of the output as it was does not count for a new one.
    fn forget(&mut self, l: &Look) {
        self.pumps = (l.pumps, l.now);
        (self.stuck_since, self.unheard_since, self.heard) = (None, None, false);
    }

    fn reopenings(&mut self, l: &Look, events: &mut Vec<Event>) {
        let s = &l.state;
        if s.reopening {
            let since = *self.reopening_since.get_or_insert(l.now);
            if !s.done && !self.slow_told && l.now - since >= SLOW_MS {
                self.slow_told = true;
                events.push(Event::SlowReopening { ms: l.now - since, devices: s.devices });
            }
            self.forget(l);
        } else if let Some(since) = self.reopening_since.take() {
            self.slow_told = false;
            self.forget(l);
            events.push(Event::Reopened { ms: l.now - since });
        }
        if s.asked && !s.reopening && !s.elsewhere {
            let since = *self.asked_since.get_or_insert(l.now);
            if !self.not_taken_told && l.now - since >= DEAD_MS {
                self.not_taken_told = true;
                events.push(Event::NotTaken);
            }
        } else {
            (self.asked_since, self.not_taken_told) = (None, false);
        }
    }

    fn samples(&mut self, l: &Look, events: &mut Vec<Event>) {
        let Some((peak, bad)) = l.samples else { return };
        if bad > 0 {
            if self.bad.replace(l.now).is_none() {
                events.push(Event::NotFinite { samples: bad });
            }
        } else if self.bad.is_some_and(|at| l.now - at >= DEAD_MS) {
            self.bad = None;
            events.push(Event::FiniteAgain);
        }
        if peak > SILENT {
            if let Some(since) = self.quiet_since.take()
                && std::mem::take(&mut self.quiet_told)
            {
                events.push(Event::QuietOver { ms: l.now - since });
            }
        } else {
            self.unheard_since = None;
            if l.now - *self.quiet_since.get_or_insert(l.now) >= QUIET_MS && !self.quiet_told {
                self.quiet_told = true;
                events.push(Event::Quiet);
            }
        }
    }

    fn meter(&mut self, l: &Look, events: &mut Vec<Event>) {
        let Some(m) = l.meter else { return };
        // Only compared with samples of the title's that are known to be loud enough.
        let sounding = l.pumps > 0 && self.quiet_since.is_none();
        if m.muted {
            self.unheard_since = None;
            if sounding && !std::mem::replace(&mut self.muted_told, true) {
                events.push(Event::Muted);
            }
        } else if m.peak > 0.0 {
            (self.heard, self.unheard_since, self.muted_told) = (true, None, false);
        } else if sounding {
            self.unheard_since.get_or_insert(l.now);
        }
    }

    fn lost(&mut self, l: &Look) -> Option<Reason> {
        let s = &l.state;
        let playing = s.settled() && !s.no_output && !s.elsewhere;
        if !playing || l.pumps == 0 || l.pumps != self.pumps.0 {
            self.pumps = (l.pumps, l.now);
        }
        if s.settled() && s.no_output && l.no_device {
            if l.now - *self.stuck_since.get_or_insert(l.now) >= STUCK_MS {
                return Some(Reason::StuckSilent);
            }
        } else {
            self.stuck_since = None;
        }
        if !playing {
            self.unheard_since = None;
            return None;
        }
        if l.now - self.pumps.1 >= DEAD_MS {
            return Some(Reason::NoProgress);
        }
        if l.other_device {
            return Some(Reason::OtherDevice);
        }
        (self.heard && self.unheard_since.is_some_and(|at| l.now - at >= UNHEARD_MS)).then_some(Reason::Unheard)
    }
}

/// When to compare the default device with the title's, after Windows tells of changes.
#[derive(Debug, Default)]
pub(super) struct DeviceCheck {
    seen: u32,
    at: Option<u64>,
    tries: u32,
}

impl DeviceCheck {
    /// Whether to compare now: some time after the last change, once the title is settled.
    pub fn due(&mut self, now: u64, changes: u32, settled: bool) -> bool {
        if changes != self.seen {
            (self.seen, self.at, self.tries) = (changes, Some(now + 1_500), 3);
        }
        self.at.is_some_and(|at| now >= at) && settled
    }

    /// The comparison said `same`; if not, another follows the reopening, a few times.
    pub fn compared(&mut self, now: u64, same: bool) {
        self.tries = self.tries.saturating_sub(1);
        self.at = (!same && self.tries > 0).then_some(now + 2 * FIRST_WAIT_MS);
    }
}
