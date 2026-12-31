//! FAVELA: one state for the preparation of the pipelines before the game
//! is shown, and a small journal of it on disk.
//!
//! The opening has one or two parts ([`parts_for`]): the list of earlier
//! runs while the title is held at its menu, and on a first opening the
//! batch the title's render phases create once the start is pressed. Which
//! part is being prepared ([`Stage`]) moves only by events ([`Event`],
//! [`next`]), which come from the splash screen (`crate::splash`: the list
//! counted, the hold released, the phases built), from the detour of the
//! render phases (`phases_begin`, before the title creates them) and from
//! the title's end (`ending_begins`).
//!
//! The journal (`preparo-v1.txt` beside the pipelines' list, never in the
//! package) keeps counts, times and identities only: whether a second part
//! was ever seen, the part in progress if the last opening was cut short,
//! the program's and the driver's identity and the size of the list. With
//! it a first opening that was interrupted still has two parts (the list
//! is no longer empty then), and the screen can say why it loads
//! ([`Reason`]). A journal that is torn or of another version is none.
//!
//! The lines of proof are at info, under this module's target
//! (`larp_gpu::prep`), which the product's log filter (`info`) shows.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The kinds of pipeline counted apart (graphics, mesh, compute, quad mask
/// variant): their costs are kept for the time left (M4).
pub(crate) const KINDS: usize = 4;

/// The journal's version: another is read as none.
const VERSION: u32 = 1;

/// The journal's file, in the pipelines' folder.
const FILE: &str = "preparo-v1.txt";

/// How often the journal is written while a part is prepared.
const SAVE_EVERY: Duration = Duration::from_secs(10);

/// Which part of the opening is being prepared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    /// Before the list of earlier runs is queued.
    Boot,
    /// The list, the title held at its menu.
    Part1,
    /// The menu is the user's; the second part comes after the start.
    Between,
    /// The title's render phases: `counting` while the title still creates
    /// them (the screen is up, the count not known yet).
    Part2 { counting: bool },
    /// Everything is made; the game is shown at its next frames.
    Handoff,
    /// The game is shown.
    Playing,
}

/// Why this opening prepares what it does, as the screen says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    /// No list of earlier runs: the first opening of this cache.
    Cold,
    /// The last opening was cut short in the middle of a part.
    Resume,
    /// Another build of the program: the driver makes its cache again.
    NewBuild,
    /// Another driver.
    NewDriver,
    /// As the last time.
    Warm,
}

impl Reason {
    fn as_str(self) -> &'static str {
        match self {
            Reason::Cold => "cold",
            Reason::Resume => "resume",
            Reason::NewBuild => "newbuild",
            Reason::NewDriver => "newdriver",
            Reason::Warm => "warm",
        }
    }

    /// The text (an i18n key) the screen has for it.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Reason::Cold => "splash.reason_cold",
            Reason::Resume => "splash.reason_resume",
            Reason::NewBuild => "splash.reason_newbuild",
            Reason::NewDriver => "splash.reason_newdriver",
            Reason::Warm => "splash.loading",
        }
    }
}

/// What moves the [`Stage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    /// The list of earlier runs is queued, with this many pipelines.
    Listed(u64),
    /// The title has its input at its menu.
    HoldReleased,
    /// The screen of the second part is up before the title creates it.
    PhasesBegin,
    /// The title created its phases' pipelines: this many are queued.
    PhasesCounted(u64),
    /// The phases' pipelines are made; the title goes on.
    PhasesReleased,
    /// The game presented the frame it is shown with.
    GameFrame,
    /// The title is ending.
    Ending,
}

/// The stage after `e` in `s`, for an opening of `parts` parts.
pub(crate) fn next(s: Stage, e: Event, parts: u8) -> Stage {
    match (s, e) {
        (Stage::Boot, Event::Listed(_)) => Stage::Part1,
        (Stage::Boot | Stage::Part1, Event::HoldReleased) => {
            if parts >= 2 {
                Stage::Between
            } else {
                Stage::Handoff
            }
        }
        (Stage::Between, Event::PhasesBegin) if parts >= 2 => Stage::Part2 { counting: true },
        // FAVELA (20/12): the title reached its phases with the first part still
        // being made (`crate::splash::no_jogo`): one wait for both.
        (Stage::Part1, Event::PhasesBegin) if parts >= 2 => Stage::Part2 { counting: true },
        (Stage::Part1, Event::PhasesReleased) => Stage::Handoff,
        (Stage::Between | Stage::Part2 { .. }, Event::PhasesCounted(_)) if parts >= 2 => Stage::Part2 { counting: false },
        (Stage::Between | Stage::Part2 { .. }, Event::PhasesReleased) => Stage::Handoff,
        (Stage::Handoff, Event::GameFrame) => Stage::Playing,
        (s, _) => s,
    }
}

/// How many parts this opening has, from the journal `j` (none: no file,
/// or a torn one), the size of the list of earlier runs, and whether the
/// detour of the render phases is placed (without it no second part is
/// waited for, so there is none).
///
/// - No list: the first opening, two parts, whatever the journal says.
/// - No journal and a list: one who updates with a cache already made;
///   the phases were seen.
/// - A journal whose second part never ended: two parts, the first opening
///   was cut short (the list is no longer empty then). One cut short in its
///   second part has one: the title's creations of it are in the list.
pub(crate) fn parts_for(j: Option<&Journal>, listed: u64, hooked: bool) -> u8 {
    if !hooked {
        return 1;
    }
    if listed == 0 {
        return 2;
    }
    match j {
        None => 1,
        Some(j) if j.phases_seen || j.in_progress == Some(2) => 1,
        Some(_) => 2,
    }
}

/// Why this opening prepares what it does: from the journal `j`, this
/// program's and driver's identity, and the size of the list.
pub(crate) fn reason_from(j: Option<&Journal>, exe_id: &str, driver: &str, listed: u64) -> Reason {
    if let Some(j) = j {
        if j.in_progress.is_some() {
            return Reason::Resume;
        }
        if !j.exe_id.is_empty() && j.exe_id != exe_id {
            return Reason::NewBuild;
        }
        if !j.driver.is_empty() && !driver.is_empty() && j.driver != driver {
            return Reason::NewDriver;
        }
    }
    if listed == 0 { Reason::Cold } else { Reason::Warm }
}

/// The journal of the openings (`preparo-v1.txt`): `key=value` lines,
/// ending with `end=1` (a file without it is torn).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Journal {
    pub(crate) version: u32,
    /// A second part was made to its end once.
    pub(crate) phases_seen: bool,
    /// The part being prepared when the journal was last written: some
    /// when an opening was cut short.
    pub(crate) in_progress: Option<u8>,
    /// The program: its path, size and time.
    pub(crate) exe_id: String,
    /// The translator's sources.
    pub(crate) translator: String,
    /// The driver's, from the name of the folder of blobs.
    pub(crate) driver: String,
    /// The pipelines the list of earlier runs named.
    pub(crate) listed_last: u64,
    /// Each part's last count and milliseconds.
    pub(crate) last: [Option<(u64, u64)>; 2],
    /// The cost of a pipeline by kind, and the parallelism (M4).
    pub(crate) cost_ns: [f64; KINDS],
    pub(crate) par: f64,
    /// FAVELA: the settings the pipelines depend on, as the last opening had them
    /// (`host_rt=`, `console=`; optional keys, empty when a journal lacks them): the
    /// launcher's `prep-check` says a cache made with others is not ready ([`ready_from`]).
    pub(crate) host_rt: String,
    pub(crate) console: String,
}

impl Journal {
    pub(crate) const fn new() -> Journal {
        Journal {
            version: VERSION,
            phases_seen: false,
            in_progress: None,
            exe_id: String::new(),
            translator: String::new(),
            driver: String::new(),
            listed_last: 0,
            last: [None; 2],
            cost_ns: [0.0; KINDS],
            par: 0.0,
            host_rt: String::new(),
            console: String::new(),
        }
    }

    /// The journal's text.
    pub(crate) fn render(&self) -> String {
        let pair = |p: Option<(u64, u64)>| p.map_or_else(|| "-".to_owned(), |(n, ms)| format!("{n},{ms}"));
        let clean = |s: &str| s.replace(['\r', '\n'], " ");
        format!(
            "version={}\nphases_seen={}\nin_progress={}\nexe_id={}\ntranslator={}\ndriver={}\nlisted_last={}\nlast1={}\nlast2={}\ncost_ns={}\npar={}\nhost_rt={}\nconsole={}\nend=1\n",
            self.version,
            u8::from(self.phases_seen),
            self.in_progress.map_or_else(|| "-".to_owned(), |p| p.to_string()),
            clean(&self.exe_id),
            clean(&self.translator),
            clean(&self.driver),
            self.listed_last,
            pair(self.last[0]),
            pair(self.last[1]),
            self.cost_ns.iter().map(|c| format!("{c}")).collect::<Vec<_>>().join(","),
            self.par,
            clean(&self.host_rt),
            clean(&self.console),
        )
    }

    /// The journal in `text`; none if it is torn (a key missing, a value
    /// that does not read, no end) or of another version.
    pub(crate) fn parse(text: &str) -> Option<Journal> {
        let mut keys = std::collections::HashMap::new();
        for line in text.lines() {
            let (k, v) = line.split_once('=')?;
            keys.insert(k.trim(), v.trim());
        }
        if keys.get("end").copied() != Some("1") {
            return None;
        }
        let version: u32 = keys.get("version")?.parse().ok()?;
        if version != VERSION {
            return None;
        }
        let pair = |v: &str| -> Option<Option<(u64, u64)>> {
            if v == "-" {
                return Some(None);
            }
            let (n, ms) = v.split_once(',')?;
            Some(Some((n.parse().ok()?, ms.parse().ok()?)))
        };
        let costs: Vec<f64> = keys.get("cost_ns")?.split(',').map(|c| c.parse::<f64>().ok()).collect::<Option<_>>()?;
        let cost_ns: [f64; KINDS] = costs.try_into().ok()?;
        Some(Journal {
            version,
            phases_seen: match *keys.get("phases_seen")? {
                "1" => true,
                "0" => false,
                _ => return None,
            },
            in_progress: match *keys.get("in_progress")? {
                "-" => None,
                p => Some(p.parse().ok()?),
            },
            exe_id: (*keys.get("exe_id")?).to_owned(),
            translator: (*keys.get("translator")?).to_owned(),
            driver: (*keys.get("driver")?).to_owned(),
            listed_last: keys.get("listed_last")?.parse().ok()?,
            last: [pair(keys.get("last1")?)?, pair(keys.get("last2")?)?],
            cost_ns,
            par: keys.get("par")?.parse().ok()?,
            // (Optional: a journal of a build before them has none.)
            host_rt: keys.get("host_rt").map_or_else(String::new, |v| (*v).to_owned()),
            console: keys.get("console").map_or_else(String::new, |v| (*v).to_owned()),
        })
    }
}

/// The journal at `path`, if there is a whole one.
pub(crate) fn read_journal(path: &Path) -> Option<Journal> {
    Journal::parse(&std::fs::read_to_string(path).ok()?)
}

/// Writes `j` at `path`: to a temporary name beside it, renamed over it
/// when whole, so a file under its name is never torn.
pub(crate) fn write_journal(path: &Path, j: &Journal) -> std::io::Result<()> {
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, j.render())?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// This program's identity: its path, size and time.
fn exe_id() -> String {
    let Ok(exe) = std::env::current_exe() else { return String::new() };
    let (len, time) = std::fs::metadata(&exe).map_or((0, 0), |m| {
        let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        (m.len(), time)
    });
    format!("{}|{len}|{time}", exe.display())
}

/// The translator's identity: a hash of its sources.
fn translator() -> String {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let mut hash = blake3::Hasher::new();
        for source in larp_shader::sources() {
            hash.update(source.as_bytes());
        }
        hash.finalize().to_hex()[..16].to_owned()
    })
    .clone()
}

/// FAVELA: the settings the pipelines depend on, for the journal ([`set_settings`]).
static SETTINGS: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

/// The settings the pipelines of this run depend on (from `apps/larp`, before the title
/// starts): the ray tracing asked for (`host_rt`'s word) and the console the title sees.
/// Written in the journal at the list's count, for the launcher's `prep-check`.
pub fn set_settings(host_rt: &str, console: &str) {
    *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = (host_rt.to_owned(), console.to_owned());
}

/// `host_rt`'s word for `mode`, as the journal keeps it.
pub fn rt_word(mode: crate::RtMode) -> &'static str {
    match mode {
        crate::RtMode::Off => "off",
        crate::RtMode::Emulated => "emulated",
        crate::RtMode::RtCores => "rt-cores",
    }
}

/// The console's word, as the journal keeps it.
pub fn console_word(console: crate::console::Console) -> &'static str {
    match console {
        crate::console::Console::SeriesX => "series-x",
        crate::console::Console::SeriesS => "series-s",
    }
}

/// The preparation now.
struct State {
    stage: Stage,
    parts: u8,
    reason: Reason,
    listed: u64,
    /// What the journal says now, written at each change.
    journal: Journal,
    /// What it said when this opening began.
    previous: Option<Journal>,
    part_began: Option<Instant>,
    phases_began: Option<Instant>,
    /// The phases began with the first part still being made: the two are one.
    joined: bool,
    saved: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State {
    stage: Stage::Boot,
    parts: 1,
    reason: Reason::Warm,
    listed: 0,
    journal: Journal::new(),
    previous: None,
    part_began: None,
    phases_began: None,
    joined: false,
    saved: None,
});

/// The detour of the render phases is placed.
static HOOKED: AtomicBool = AtomicBool::new(false);
/// From the detour's call until the phases' pipelines are made.
static IN_PHASES: AtomicBool = AtomicBool::new(false);
/// The title is ending (`larp-hle`'s lifecycle).
static ENDING: AtomicBool = AtomicBool::new(false);

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The journal's file, if the pipelines are kept on disk.
fn journal_path() -> Option<PathBuf> {
    crate::pipeline::cache_dir().map(|dir| dir.join(FILE))
}

fn save(s: &mut State) {
    s.saved = Some(Instant::now());
    let Some(path) = journal_path() else { return };
    if let Err(e) = write_journal(&path, &s.journal) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!(error = %e, path = %path.display(), "prep: the journal of the openings is not written"));
    }
}

/// The detour of the title's render phases is placed: a second part can be
/// waited for.
pub(crate) fn hooked() {
    HOOKED.store(true, Ordering::Relaxed);
}

/// The stage now.
pub(crate) fn stage() -> Stage {
    state().stage
}

/// How many parts this opening has (1 until the list is queued).
pub(crate) fn parts() -> u8 {
    state().parts
}

/// Why this opening prepares what it does.
pub(crate) fn reason() -> Reason {
    state().reason
}

/// The pipelines listed now that the last opening's list lacked; none
/// without a journal.
#[allow(dead_code)] // read by the screen's lines and the stall check (M3, M4)
pub(crate) fn new_since_last() -> Option<u64> {
    let s = state();
    s.previous.as_ref().map(|j| s.listed.saturating_sub(j.listed_last))
}

/// Whether the title's render phases are being built (from the detour's
/// call until their pipelines are made).
pub(crate) fn in_phases() -> bool {
    IN_PHASES.load(Ordering::Relaxed)
}

/// Whether the title is ending.
pub(crate) fn ending() -> bool {
    ENDING.load(Ordering::Acquire)
}

/// The count of a part the screen has, and since when the part runs.
fn part_count() -> u64 {
    crate::splash::total_now()
}

/// `e` happened: the stage moves, and the journal says so.
pub(crate) fn on(e: Event) {
    let mut s = state();
    let before = s.stage;
    // The phases are built whatever the stage (also without a list).
    if e == Event::PhasesReleased {
        IN_PHASES.store(false, Ordering::Relaxed);
    }
    // Nothing is known (nor written over the last journal) before the list.
    if before == Stage::Boot && !matches!(e, Event::Listed(_)) {
        if e == Event::Ending {
            ENDING.store(true, Ordering::Release);
        }
        return;
    }
    match e {
        Event::Listed(listed) => {
            if before != Stage::Boot {
                return;
            }
            let path = journal_path();
            let previous = path.as_deref().and_then(read_journal);
            let driver = crate::pipeline::blob_folder().unwrap_or_default();
            let exe = exe_id();
            let parts = parts_for(previous.as_ref(), listed, HOOKED.load(Ordering::Relaxed));
            let reason = reason_from(previous.as_ref(), &exe, &driver, listed);
            s.parts = parts;
            s.reason = reason;
            s.listed = listed;
            s.part_began = Some(Instant::now());
            let mut journal = previous.clone().unwrap_or_else(Journal::new);
            journal.version = VERSION;
            // One with a list and no journal updates with a cache made: the phases were seen.
            journal.phases_seen = match &previous {
                Some(j) => j.phases_seen && listed != 0,
                None => listed != 0,
            };
            journal.in_progress = Some(1);
            journal.exe_id = exe;
            journal.translator = translator();
            journal.driver = driver;
            journal.listed_last = listed;
            (journal.host_rt, journal.console) = SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).clone();
            s.journal = journal;
            eta_part_begins(previous.as_ref());
            tracing::info!(
                "prep: stage part=1 of={parts} reason={} listed={listed} journal={}",
                reason.as_str(),
                if previous.is_some() { "ok" } else { "none" }
            );
            s.previous = previous;
        }
        // (After one wait for both parts it says nothing new.)
        Event::HoldReleased if before != Stage::Part1 => {}
        Event::HoldReleased => {
            let ms = s.part_began.map_or(0, |t| t.elapsed().as_millis() as u64);
            s.journal.last[0] = Some((part_count(), ms));
            MADE_THIS_RUN[0].store(part_count(), Ordering::Relaxed);
            (s.journal.cost_ns, s.journal.par) = eta_for_journal();
            if s.parts < 2 {
                s.journal.in_progress = None;
            }
        }
        Event::PhasesBegin => {}
        Event::PhasesCounted(queued) => {
            let counted_ms = s.phases_began.map_or(0, |t| t.elapsed().as_millis() as u64);
            tracing::info!("prep: phases counted queued={queued} counted_ms={counted_ms}");
            // (In the game's loading screen the estimate had these in it already.)
            if !crate::splash::no_jogo() {
                eta_part_begins(None);
            }
        }
        Event::PhasesReleased => {
            let ms = s.phases_began.map_or(0, |t| t.elapsed().as_millis() as u64);
            if s.joined {
                // One count for both, in the first part's place; the second's
                // last one stays as it was.
                let ms = s.part_began.map_or(0, |t| t.elapsed().as_millis() as u64);
                s.joined = false;
                s.journal.last[0] = Some((part_count(), ms));
                MADE_THIS_RUN[0].store(part_count(), Ordering::Relaxed);
                (s.journal.cost_ns, s.journal.par) = eta_for_journal();
            } else if matches!(before, Stage::Between | Stage::Part2 { .. }) {
                s.journal.last[1] = Some((part_count(), ms));
                MADE_THIS_RUN[1].store(part_count(), Ordering::Relaxed);
                (s.journal.cost_ns, s.journal.par) = eta_for_journal();
            }
            s.journal.phases_seen = true;
            s.journal.in_progress = None;
        }
        Event::GameFrame => {}
        Event::Ending => {
            ENDING.store(true, Ordering::Release);
        }
    }
    let parts = s.parts;
    s.stage = next(before, e, parts);
    if s.stage != before {
        tracing::info!(from = ?before, to = ?s.stage, event = ?e, "prep: the stage changes");
    }
    // (Not at the game's frame: that comes on the thread that presents, and
    // the journal says nothing new then.)
    if (s.stage != before && e != Event::GameFrame) || matches!(e, Event::PhasesReleased | Event::Ending) {
        save(&mut s);
    }
    // FAVELA: the launcher's preparation leaves here once everything is made (`crate::prep_only`),
    // with this lock let go first.
    let exit = crate::prep_only::exit_for(crate::prep_only::on(), before, s.stage, e);
    drop(s);
    if let Some(code) = exit {
        crate::prep_only::finish(code);
    }
}

/// What each part of this run made (its count when it was let go), for `crate::prep_only`'s line.
static MADE_THIS_RUN: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// What each part of this run made.
pub(crate) fn made_this_run() -> [u64; 2] {
    std::array::from_fn(|i| MADE_THIS_RUN[i].load(Ordering::Relaxed))
}

/// The journal written now, as it is (`crate::prep_only`'s end): nothing before the list.
pub(crate) fn save_now() {
    let mut s = state();
    if s.stage != Stage::Boot {
        save(&mut s);
    }
}

/// Whether the detour of the render phases is placed.
pub(crate) fn is_hooked() -> bool {
    HOOKED.load(Ordering::Relaxed)
}

/// Called on the title's thread in the detour of the render phases, before
/// the title creates them: on an opening of two parts the screen of the
/// second part comes up now, with the count to come (`LARP_PREP_P2_EARLY=0`:
/// as before, only once the title has created them all).
pub(crate) fn phases_begin() {
    let no_jogo = crate::splash::no_jogo();
    {
        // (Never in the middle of the first part's end.)
        let _ending = crate::pipeline::hold_end();
        IN_PHASES.store(true, Ordering::Relaxed);
    }
    // The count of the phases from here; parked workers come back, the list is saved soon.
    crate::pipeline::phases_began();
    let (parts, stage) = {
        let mut s = state();
        s.phases_began = Some(Instant::now());
        s.joined = no_jogo && s.stage == Stage::Part1;
        if s.parts >= 2 && (s.stage == Stage::Between || s.joined) {
            s.journal.in_progress = Some(2);
            save(&mut s);
        }
        (s.parts, s.stage)
    };
    let screen = if no_jogo && (stage == Stage::Part1 || (parts >= 2 && stage == Stage::Between)) {
        // The progress goes on, or comes back, over the game's loading screen.
        if stage == Stage::Between {
            eta_part_begins(None);
        }
        on(Event::PhasesBegin);
        match (crate::splash::second_batch_counting(), stage) {
            (false, _) => "none",
            (true, Stage::Part1) => "joined",
            (true, _) => "counting",
        }
    } else if parts < 2 || stage != Stage::Between {
        "none"
    } else if crate::prep_only::on() {
        // The launcher's preparation: no screen, the second part begins all the same.
        on(Event::PhasesBegin);
        "prep_only"
    } else if !p2_early() {
        "off"
    } else if crate::splash::second_batch_counting() {
        on(Event::PhasesBegin);
        "counting"
    } else {
        "none"
    };
    let part = if parts >= 2 { "2" } else { "-" };
    tracing::info!("prep: phases begin part={part} of={parts} screen={screen}");
}

/// The title is ending (from `larp-hle`'s lifecycle, which this crate does
/// not see): nothing waits for the preparation any more.
pub(crate) fn ending_begins() {
    on(Event::Ending);
}

/// Called often by the screen's thread: the journal is written every
/// [`SAVE_EVERY`] while a part is prepared.
pub(crate) fn tick() {
    let mut s = state();
    if matches!(s.stage, Stage::Part1 | Stage::Part2 { .. }) && s.saved.is_none_or(|t| t.elapsed() >= SAVE_EVERY) {
        save(&mut s);
    }
}

/// Whether the PC is kept from sleeping now: while a part is prepared
/// (`LARP_PREP_KEEP_AWAKE=0`: never).
pub(crate) fn keeps_awake() -> bool {
    keep_awake_switch() && matches!(stage(), Stage::Part1 | Stage::Part2 { .. })
}

fn switch_on(name: &str) -> bool {
    std::env::var(name).map_or(true, |v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "no"))
}

/// `LARP_PREP_P2_EARLY`: the second part's screen comes up before the title
/// creates it (default on: only what is seen changes).
fn p2_early() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_on("LARP_PREP_P2_EARLY"))
}

/// `LARP_PREP_KEEP_AWAKE` (default on).
fn keep_awake_switch() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_on("LARP_PREP_KEEP_AWAKE"))
}

// ---------------------------------------------------------------------------
// M3: what holds a part, the stall check, the memory gate, the late ledger.
// ---------------------------------------------------------------------------

/// The kinds of pipeline by their number ([`kind_of`]), as the lines of
/// proof name them.
pub(crate) const KIND_NAMES: [&str; KINDS] = ["graphics", "mesh", "compute", "quad"];

/// A pipeline's kind: a quad mask variant, a compute pipeline, one with a
/// mesh stage, or another graphics one.
pub(crate) fn kind_of(compute: bool, mesh: bool, quad: bool) -> u8 {
    if quad {
        3
    } else if compute {
        2
    } else if mesh {
        1
    } else {
        0
    }
}

/// How long the queue of the first part stays empty, with the list queued,
/// before the title gets its input: the menu's own batch is created within
/// 4 s of the first creation, far faster than the workers make it, so a
/// queue that long empty has no more coming before a button is pressed.
pub(crate) const PART1_EMPTY: Duration = Duration::from_secs(3);
/// The same at the end of the second part: late additions of the title's
/// phases are caught.
pub(crate) const PART2_EMPTY: Duration = Duration::from_millis(300);

/// What [`pode_liberar`] looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Estado {
    /// 1: the hold at the menu; 2: the title's render phases.
    pub(crate) part: u8,
    /// Queued and not yet made (`make::WAITING`).
    pub(crate) waiting: u64,
    /// Being made now, by workers and title threads.
    pub(crate) making: u64,
    /// The list of earlier runs is all queued.
    pub(crate) listed_queued: bool,
    /// Since when the queue is empty.
    pub(crate) empty_for: Duration,
    /// Queued and not made, by kind.
    pub(crate) left: [u64; KINDS],
    /// Walkers' pipelines made on title threads now.
    pub(crate) walkers_pending: u64,
}

/// Why a part is not let go yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Motivo {
    Waiting(u64),
    Making(u64),
    NotListed,
    NotEmptyLongEnough,
    Left(usize, u64),
    Walkers(u64),
}

impl std::fmt::Display for Motivo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Motivo::Waiting(n) => write!(f, "waiting={n}"),
            Motivo::Making(n) => write!(f, "making={n}"),
            Motivo::NotListed => write!(f, "list_not_queued"),
            Motivo::NotEmptyLongEnough => write!(f, "empty_too_short"),
            Motivo::Left(k, n) => write!(f, "left_{}={n}", KIND_NAMES[*k]),
            Motivo::Walkers(n) => write!(f, "walkers={n}"),
        }
    }
}

/// Whether the part `e.part` may let the title go on: nothing queued,
/// nothing being made, nothing of any kind left, no walker made on a title
/// thread, the queue empty for long enough ([`PART1_EMPTY`],
/// [`PART2_EMPTY`]) and the list all queued (in the second part too: it may
/// end both, `crate::splash::no_jogo`).
pub(crate) fn pode_liberar(e: &Estado) -> Result<(), Motivo> {
    if e.waiting > 0 {
        return Err(Motivo::Waiting(e.waiting));
    }
    if e.making > 0 {
        return Err(Motivo::Making(e.making));
    }
    if let Some((k, &n)) = e.left.iter().enumerate().find(|(_, n)| **n > 0) {
        return Err(Motivo::Left(k, n));
    }
    if e.walkers_pending > 0 {
        return Err(Motivo::Walkers(e.walkers_pending));
    }
    if !e.listed_queued {
        return Err(Motivo::NotListed);
    }
    let empty = if e.part == 1 { PART1_EMPTY } else { PART2_EMPTY };
    if e.empty_for < empty {
        return Err(Motivo::NotEmptyLongEnough);
    }
    Ok(())
}

/// No pipeline made for this long while one is being made: the screen says
/// a big shader takes its time, and the taskbar's button pauses.
pub(crate) const BIG_SHADER: Duration = Duration::from_secs(60);
/// No pipeline made for this long while one is being made: every thread's
/// stack is said once, and a warning. Nothing is let go for it.
pub(crate) const STALL: Duration = Duration::from_secs(600);
/// The count says more is queued than the queue holds, nobody making
/// anything, for this long: it leaked, and is set back to the truth.
pub(crate) const LEAK: Duration = Duration::from_secs(10);

/// What the stall check is given at a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) waiting: u64,
    pub(crate) making: u64,
    /// The pipelines the queue really holds (looked at only when nothing is
    /// being made and something is counted): `None` when not looked at.
    pub(crate) live: Option<u64>,
    /// Made since the start (`make::FINISHED`).
    pub(crate) finished: u64,
    pub(crate) ending: bool,
}

/// What the stall check carries between looks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StallState {
    last_finished: u64,
    since: Instant,
    big_said: bool,
    stall_said: bool,
    leak_since: Option<Instant>,
}

impl StallState {
    pub(crate) fn new(now: Instant) -> StallState {
        StallState { last_finished: 0, since: now, big_said: false, stall_said: false, leak_since: None }
    }

    /// Whether the screen says a big shader takes its time now.
    pub(crate) fn big_shader(&self) -> bool {
        self.big_said
    }

    /// Seconds since the last pipeline was made.
    pub(crate) fn still_s(&self, now: Instant) -> u64 {
        now.saturating_duration_since(self.since).as_secs()
    }
}

/// What a look of the stall check says to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StallDoes {
    /// Go on waiting.
    Wait,
    /// The title is ending: leave the wait now.
    Leave,
    /// A pipeline takes long ([`BIG_SHADER`]): said on the screen.
    BigShader,
    /// None made for [`STALL`] with one being made: said, once.
    Stalled,
    /// The count leaked: set it back to `resync_to`.
    Leaked { resync_to: u64 },
    /// `LARP_PREP_STALL_RELEASE_S` (diagnostics only): let go.
    Release,
}

/// The stall check, pure: from what it carries (`st`), the look `s` at
/// `now`, and `release_after` (`LARP_PREP_STALL_RELEASE_S`, none by
/// default). Nothing is let go while a pipeline is being made, however
/// long it takes (a giant shader on a slow PC); only the title's end
/// leaves at once, and a count that leaked (more counted than queued,
/// nothing being made, for [`LEAK`]) is set back to what the queue holds,
/// never to zero blindly.
pub(crate) fn stall_check(st: &mut StallState, s: Snapshot, now: Instant, release_after: Option<Duration>) -> StallDoes {
    if s.ending {
        return StallDoes::Leave;
    }
    if s.finished != st.last_finished || s.waiting == 0 {
        *st = StallState { last_finished: s.finished, since: now, big_said: false, stall_said: false, leak_since: None };
        return StallDoes::Wait;
    }
    let still = now.saturating_duration_since(st.since);
    match s.live {
        Some(live) if s.making == 0 && live < s.waiting => {
            let since = *st.leak_since.get_or_insert(now);
            if now.saturating_duration_since(since) >= LEAK {
                st.leak_since = None;
                st.since = now;
                return StallDoes::Leaked { resync_to: live };
            }
        }
        // (counted, and no leak; or one being made: the ten seconds begin again)
        Some(_) => st.leak_since = None,
        None if s.making > 0 => st.leak_since = None,
        // (not counted at this look: the queue is counted once a second)
        None => {}
    }
    if let Some(after) = release_after.filter(|a| !a.is_zero())
        && still >= after
    {
        return StallDoes::Release;
    }
    if s.making > 0 && still >= STALL && !st.stall_said {
        st.stall_said = true;
        return StallDoes::Stalled;
    }
    if s.making > 0 && still >= BIG_SHADER && !st.big_said {
        st.big_said = true;
        return StallDoes::BigShader;
    }
    StallDoes::Wait
}

/// `LARP_PREP_STALL_RELEASE_S`: seconds without a pipeline made after which
/// a part is let go anyway (default 0: never; for diagnostics only).
pub(crate) fn stall_release() -> Option<Duration> {
    static AFTER: std::sync::OnceLock<Option<Duration>> = std::sync::OnceLock::new();
    *AFTER.get_or_init(|| {
        std::env::var("LARP_PREP_STALL_RELEASE_S")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&s| s > 0)
            .map(Duration::from_secs)
    })
}

/// The fewest workers the memory gate leaves.
pub(crate) const GATE_MIN: usize = 2;
const GIB: u64 = 1 << 30;

/// The memory gate's next count of workers allowed, pure: from `allowed`
/// now, the most there are (`max`), the physical memory free and the
/// commit headroom. Below 2 GiB free or 4 GiB of headroom it halves (never
/// under [`GATE_MIN`]); above 3 GiB and 6 GiB it grows back by one per
/// sample; between, it stays. (Ported in spirit from skuza-oss/vodka
/// 5120b1b8, 79a6612b and 901ec6ca, GPL-3.0.)
pub(crate) fn memgate_next(allowed: usize, max: usize, avail_phys: u64, commit_headroom: u64) -> usize {
    let floor = GATE_MIN.min(max.max(1));
    let allowed = allowed.clamp(floor, max.max(floor));
    if avail_phys < 2 * GIB || commit_headroom < 4 * GIB {
        (allowed / 2).max(floor)
    } else if avail_phys > 3 * GIB && commit_headroom > 6 * GIB {
        (allowed + 1).min(max.max(floor))
    } else {
        allowed
    }
}

/// `LARP_MEMGATE` (default on: it acts only when memory runs short).
pub(crate) fn memgate_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_on("LARP_MEMGATE"))
}

/// The list's saves asked from the progress thread, at most one each
/// [`SaveSoon::GAP`].
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct SaveSoon {
    last: Option<Instant>,
}

impl SaveSoon {
    pub(crate) const GAP: Duration = Duration::from_secs(4);

    /// Whether a save asked at `now` goes.
    pub(crate) fn ask(&mut self, now: Instant) -> bool {
        if self.last.is_some_and(|l| now.saturating_duration_since(l) < Self::GAP) {
            return false;
        }
        self.last = Some(now);
        true
    }
}

/// Why a pipeline came late in play (the late ledger, `tardios.txt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Tardio {
    /// The title created one never seen before, after its phases.
    CriacaoNova,
    /// A draw asked for one made before for its blob only: loaded in play.
    DoBlob,
    /// The same, for one earlier runs drew with but past the budget of
    /// those kept (`LARP_KEEP_DRAWN`).
    DoBlobForaDoOrcamento,
    /// A draw asked for a quad mask variant not made yet, and never made before.
    VarianteNova,
    /// The same, for one made before for its blob only: loaded in play.
    VarianteDoDisco,
    /// A shader translated in play.
    TraducaoNova,
    /// A mesh draw left out while its pipeline is made.
    MeshOmitido,
    /// A draw or dispatch waited 250 ms or more.
    Espera250,
}

pub(crate) const TARDIOS: usize = 8;

impl Tardio {
    pub(crate) const ALL: [Tardio; TARDIOS] = [
        Tardio::CriacaoNova,
        Tardio::DoBlob,
        Tardio::DoBlobForaDoOrcamento,
        Tardio::VarianteNova,
        Tardio::VarianteDoDisco,
        Tardio::TraducaoNova,
        Tardio::MeshOmitido,
        Tardio::Espera250,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Tardio::CriacaoNova => "criacao_nova",
            Tardio::DoBlob => "do_blob",
            Tardio::DoBlobForaDoOrcamento => "do_blob_fora_do_orcamento",
            Tardio::VarianteNova => "variante_nova",
            Tardio::VarianteDoDisco => "variante_do_disco",
            Tardio::TraducaoNova => "traducao_nova",
            Tardio::MeshOmitido => "mesh_omitido",
            Tardio::Espera250 => "espera_250",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Tardio> {
        Tardio::ALL.into_iter().find(|t| t.name() == name)
    }

    fn index(self) -> usize {
        Tardio::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }
}

/// Why the first ask in play of a pipeline is late, pure: one already made
/// (`ready`) is not; a quad mask variant made before for its blob only is
/// loaded from it, any other is a new variant; a pipeline made before for its
/// blob only is loaded from it (past the budget of those kept if earlier runs
/// drew with it); anything else is no late load (a creation of this run is
/// counted where the title creates it).
///
/// FAVELA (30/12): até aqui toda variante contava como nova, mesmo pronta: os 160 de uma partida não
/// provavam travada nenhuma.
pub(crate) fn motivo(quad_variant: bool, ready: bool, made_for_blob: bool, beyond_budget: bool) -> Option<Tardio> {
    match (quad_variant, made_for_blob, beyond_budget) {
        _ if ready => None,
        (true, true, _) => Some(Tardio::VarianteDoDisco),
        (true, false, _) => Some(Tardio::VarianteNova),
        (false, true, true) => Some(Tardio::DoBlobForaDoOrcamento),
        (false, true, false) => Some(Tardio::DoBlob),
        (false, false, _) => None,
    }
}

/// The ledger's file, beside the pipelines' list (never in the package).
pub(crate) const TARDIOS_FILE: &str = "tardios.txt";
/// The runs the ledger keeps.
pub(crate) const TARDIOS_RUNS: usize = 8;
/// The most keys a run writes to it.
const TARDIOS_KEYS: usize = 8192;

static TARDIO_COUNTS: [std::sync::atomic::AtomicU64; TARDIOS] = [const { std::sync::atomic::AtomicU64::new(0) }; TARDIOS];
static TARDIO_KEYS: Mutex<Vec<(Tardio, String)>> = Mutex::new(Vec::new());

/// A pipeline (`key`, if it has one) came late for `why`.
pub(crate) fn late(why: Tardio, key: Option<&str>) {
    TARDIO_COUNTS[why.index()].fetch_add(1, Ordering::Relaxed);
    if let Some(key) = key {
        let mut keys = TARDIO_KEYS.lock().unwrap_or_else(|e| e.into_inner());
        if keys.len() < TARDIOS_KEYS {
            keys.push((why, key.to_owned()));
        }
    }
}

/// The late ones counted so far, by [`Tardio::ALL`].
pub(crate) fn late_counts() -> [u64; TARDIOS] {
    std::array::from_fn(|i| TARDIO_COUNTS[i].load(Ordering::Relaxed))
}

/// The ledger's text with `block` (this run's lines, `why key` each) as the
/// newest of at most `keep` runs, after those of `old` (each behind a `#`
/// line). A line of `old` that does not read is dropped.
pub(crate) fn tardios_merge(old: &str, block: &[(Tardio, String)], keep: usize) -> String {
    let mut runs: Vec<Vec<&str>> = Vec::new();
    for line in old.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line == "#" {
            runs.push(Vec::new());
        } else if let (Some(run), Some((why, _))) = (runs.last_mut(), line.split_once(' ')) {
            if Tardio::from_name(why).is_some() {
                run.push(line);
            }
        }
    }
    let skip = runs.len().saturating_sub(keep.saturating_sub(1));
    let mut out = String::new();
    for run in runs.iter().skip(skip) {
        out.push_str("#\n");
        for line in run {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str("#\n");
    for (why, key) in block {
        out.push_str(why.name());
        out.push(' ');
        out.push_str(key);
        out.push('\n');
    }
    out
}

/// The keys late for `why` in the ledger's newest `runs` runs.
pub(crate) fn tardios_keys(text: &str, why: Tardio, runs: usize) -> std::collections::HashSet<String> {
    let mut blocks: Vec<Vec<(&str, &str)>> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line == "#" {
            blocks.push(Vec::new());
        } else if let (Some(b), Some(pair)) = (blocks.last_mut(), line.split_once(' ')) {
            b.push(pair);
        }
    }
    blocks
        .iter()
        .rev()
        .take(runs)
        .flatten()
        .filter(|(w, _)| *w == why.name())
        .map(|(_, k)| (*k).to_owned())
        .collect()
}

/// Writes the ledger: the runs before this one as the file had them at
/// the first write of this run, and this run's keys so far.
pub(crate) fn save_tardios() {
    static BEFORE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let Some(dir) = crate::pipeline::cache_dir() else { return };
    let path = dir.join(TARDIOS_FILE);
    let before = BEFORE.get_or_init(|| std::fs::read_to_string(&path).unwrap_or_default());
    let text = {
        let keys = TARDIO_KEYS.lock().unwrap_or_else(|e| e.into_inner());
        tardios_merge(before, &keys, TARDIOS_RUNS)
    };
    let tmp = path.with_extension("txt.tmp");
    let written = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!(error = %e, path = %path.display(), "prep: the ledger of late pipelines is not written"));
    }
}

// ---------------------------------------------------------------------------
// M4: the time left.
// ---------------------------------------------------------------------------

/// The time constant of the moving averages of the time left, in seconds.
pub(crate) const TAU_S: f64 = 20.0;

/// The time left of a part, from what each kind of pipeline costs and how
/// many are made at once (`par`, the ns of pipelines made per second of the
/// clock): `Σ left[k]·cost[k] / par`. The memory gate, the cores left to
/// the PC and a battery all show in `par` by themselves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Eta {
    pub(crate) cost_ns: [f64; KINDS],
    pub(crate) par: f64,
    sampled_s: f64,
    made: u64,
    seeded: bool,
}

impl Eta {
    pub(crate) const fn new() -> Eta {
        Eta { cost_ns: [0.0; KINDS], par: 0.0, sampled_s: 0.0, made: 0, seeded: false }
    }

    /// Begun from a journal's costs and parallelism (an opening after the
    /// first): an estimate at once.
    pub(crate) fn seeded(cost_ns: [f64; KINDS], par: f64) -> Eta {
        let usable = par > 0.0 && cost_ns.iter().any(|&c| c > 0.0);
        Eta { cost_ns, par: if usable { par } else { 0.0 }, sampled_s: 0.0, made: 0, seeded: usable }
    }

    /// `dt` seconds of the clock in which `kinds[k]` = (count, ns) were made.
    pub(crate) fn sample(&mut self, dt: f64, kinds: &[(u64, u64); KINDS]) {
        if dt <= 0.0 {
            return;
        }
        let a = 1.0 - (-dt / TAU_S).exp();
        let mut busy = 0.0;
        for (k, &(n, ns)) in kinds.iter().enumerate() {
            busy += ns as f64;
            if n > 0 {
                let c = ns as f64 / n as f64;
                self.cost_ns[k] = if self.cost_ns[k] <= 0.0 { c } else { self.cost_ns[k] + a * (c - self.cost_ns[k]) };
                self.made += n;
            }
        }
        let p = busy / dt;
        // The first samples set it (a mean, not a moving one, until a time
        // constant has gone by): a few seconds in, one long compile is not
        // a fifth of the rate.
        self.par = if self.seeded || self.sampled_s >= TAU_S {
            self.par + a * (p - self.par)
        } else {
            (self.par * self.sampled_s + p * dt) / (self.sampled_s + dt)
        };
        self.sampled_s += dt;
    }

    /// Whether there is an estimate: seeded, or 3 s of samples and 200 made.
    pub(crate) fn ready(&self) -> bool {
        self.seeded || (self.sampled_s >= 3.0 && self.made >= 200)
    }

    /// The seconds `left` (by kind) take; none before [`Eta::ready`]. A kind
    /// not seen yet costs the mean of those seen.
    pub(crate) fn seconds(&self, left: &[u64; KINDS]) -> Option<f64> {
        if !self.ready() || self.par <= 0.0 {
            return None;
        }
        let seen: Vec<f64> = self.cost_ns.iter().copied().filter(|&c| c > 0.0).collect();
        if seen.is_empty() {
            return None;
        }
        let mean = seen.iter().sum::<f64>() / seen.len() as f64;
        let ns: f64 = left.iter().zip(&self.cost_ns).map(|(&n, &c)| n as f64 * if c > 0.0 { c } else { mean }).sum();
        Some(ns / self.par)
    }
}

/// The time left as the screen shows it: it only goes down (with the
/// clock, or to a lower estimate); up only when the estimate stays over
/// it by more than a quarter for 5 s.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ShownEta {
    shown: Option<(f64, Instant)>,
    above_since: Option<Instant>,
}

impl ShownEta {
    pub(crate) const fn new() -> ShownEta {
        ShownEta { shown: None, above_since: None }
    }

    /// At `now`, with the estimate `computed` (seconds): what is shown.
    pub(crate) fn update(&mut self, now: Instant, computed: Option<f64>) -> Option<u64> {
        let decayed = self.shown.map(|(s, at)| (s - now.saturating_duration_since(at).as_secs_f64()).max(0.0));
        let next = match (decayed, computed) {
            (None, None) => return None,
            (Some(d), None) => d,
            (None, Some(c)) => c,
            (Some(d), Some(c)) if c <= d => {
                self.above_since = None;
                c
            }
            (Some(d), Some(c)) if c > d * 1.25 + 1.0 => {
                let since = *self.above_since.get_or_insert(now);
                if now.saturating_duration_since(since) >= Duration::from_secs(5) {
                    self.above_since = None;
                    c
                } else {
                    d
                }
            }
            (Some(d), Some(_)) => {
                self.above_since = None;
                d
            }
        };
        self.shown = Some((next, now));
        Some(next.ceil() as u64)
    }
}

/// Pipelines made by kind since the start, and their ns ([`made`]).
static MADE_N: [std::sync::atomic::AtomicU64; KINDS] = [const { std::sync::atomic::AtomicU64::new(0) }; KINDS];
static MADE_NS: [std::sync::atomic::AtomicU64; KINDS] = [const { std::sync::atomic::AtomicU64::new(0) }; KINDS];
/// What the screen shows of the time left, in seconds (`u64::MAX`: none).
static ETA_SHOWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// A pipeline of `kind` was made in `ns` (by a worker or a title thread).
pub(crate) fn made(kind: u8, ns: u64) {
    let k = usize::from(kind).min(KINDS - 1);
    MADE_N[k].fetch_add(1, Ordering::Relaxed);
    MADE_NS[k].fetch_add(ns, Ordering::Relaxed);
}

/// What the estimate carries between the progress thread's looks.
struct EtaState {
    eta: Eta,
    shown: ShownEta,
    last: Option<(Instant, [(u64, u64); KINDS])>,
    /// When the part's estimate began (its count known), and the remaining
    /// time it predicted 20 s later, at that moment.
    began: Option<Instant>,
    predicted: Option<(Instant, f64)>,
}

static ETA: Mutex<EtaState> =
    Mutex::new(EtaState { eta: Eta::new(), shown: ShownEta::new(), last: None, began: None, predicted: None });

fn eta_state() -> std::sync::MutexGuard<'static, EtaState> {
    ETA.lock().unwrap_or_else(|e| e.into_inner())
}

/// A part's estimate begins now (its count is known): what was shown goes.
fn eta_part_begins(seed: Option<&Journal>) {
    let mut e = eta_state();
    if let Some(j) = seed
        && !e.eta.ready()
    {
        e.eta = Eta::seeded(j.cost_ns, j.par);
    }
    e.shown = ShownEta::new();
    e.began = Some(Instant::now());
    e.predicted = None;
    ETA_SHOWN.store(u64::MAX, Ordering::Relaxed);
}

/// The progress thread's look (four a second): the costs are sampled, and
/// the time left of `left` (by kind) is what the screen shows, unless the
/// second part is still counting (`counting`) or no part is prepared.
pub(crate) fn eta_tick(left: [u64; KINDS], counting: bool) -> Option<u64> {
    let now = Instant::now();
    let totals: [(u64, u64); KINDS] =
        std::array::from_fn(|k| (MADE_N[k].load(Ordering::Relaxed), MADE_NS[k].load(Ordering::Relaxed)));
    let preparing = match stage() {
        Stage::Part1 | Stage::Part2 { counting: false } => true,
        // (FAVELA 20/12: foreseen while it counts, `crate::splash::por_vir`.)
        Stage::Part2 { counting: true } => !counting && crate::splash::no_jogo(),
        _ => false,
    };
    let mut e = eta_state();
    if let Some((at, before)) = e.last {
        let deltas: [(u64, u64); KINDS] =
            std::array::from_fn(|k| (totals[k].0.saturating_sub(before[k].0), totals[k].1.saturating_sub(before[k].1)));
        if preparing {
            e.eta.sample(now.saturating_duration_since(at).as_secs_f64(), &deltas);
        }
    }
    e.last = Some((now, totals));
    if counting || !preparing {
        ETA_SHOWN.store(u64::MAX, Ordering::Relaxed);
        return None;
    }
    let computed = e.eta.seconds(&left);
    let shown = e.shown.update(now, computed);
    if e.predicted.is_none()
        && let (Some(began), Some(c)) = (e.began, computed)
        && now.saturating_duration_since(began) >= Duration::from_secs(20)
    {
        e.predicted = Some((now, c));
    }
    ETA_SHOWN.store(shown.unwrap_or(u64::MAX), Ordering::Relaxed);
    shown
}

// FAVELA (13/12): the user's limit on the processor while the shaders are prepared
// (`prep_cpu_limit` in the settings file, the F10 tab Desempenho, the launcher, and the
// splash screen's button). It bounds how many pipeline workers take work
// (`pipeline::make`'s `parks`): the others park at their next pipeline.

/// The limits offered, in percent of the logical processors (the button goes round them).
pub const CPU_LIMITS: [u8; 4] = [50, 80, 90, 100];

/// The limit now, in percent (100: every worker, as before).
static CPU_LIMIT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(100);

/// What writes a limit the user chose on the splash screen to the settings file
/// (`larp_hle::settings`, [`on_cpu_limit_chosen`]).
static CPU_LIMIT_SAVE: std::sync::OnceLock<fn(u8)> = std::sync::OnceLock::new();

/// The limit now, in percent.
pub fn cpu_limit() -> u8 {
    CPU_LIMIT.load(Ordering::Relaxed)
}

/// `pct` as one of [`CPU_LIMITS`]: the nearest at or above it (100 past them, 50 below).
pub fn cpu_limit_of(pct: u32) -> u8 {
    CPU_LIMITS.iter().copied().find(|&l| u32::from(l) >= pct).unwrap_or(100)
}

/// How many workers may make pipelines at `pct` percent of `logical` processors: that share
/// of the processors, rounded, never below 2; at 100, no bound (`usize::MAX`).
pub fn cpu_workers(pct: u8, logical: usize) -> usize {
    if pct >= 100 {
        return usize::MAX;
    }
    ((logical * usize::from(pct) + 50) / 100).max(2)
}

/// The limit after `pct` when the button is pressed (`up`: the next, round to 50 after 100)
/// or the left arrow is (`!up`: the one before, 100 before 50).
pub fn cpu_limit_next(pct: u8, up: bool) -> u8 {
    let at = CPU_LIMITS.iter().position(|&l| l == cpu_limit_of(u32::from(pct))).unwrap_or(CPU_LIMITS.len() - 1);
    let n = CPU_LIMITS.len();
    CPU_LIMITS[if up { (at + 1) % n } else { (at + n - 1) % n }]
}

/// The limit becomes `pct` (from the settings file or the F10 menu): the workers follow at
/// once ([`crate::pipeline::cpu_limit_changed`]). Not written anywhere.
pub fn set_cpu_limit(pct: u32) {
    let new = cpu_limit_of(pct);
    let old = CPU_LIMIT.swap(new, Ordering::Relaxed);
    if old != new {
        crate::pipeline::cpu_limit_changed(old, new);
    }
}

/// The user chose `pct` on the splash screen: as [`set_cpu_limit`], and written to the
/// settings file for the next openings.
pub(crate) fn choose_cpu_limit(pct: u8) {
    set_cpu_limit(u32::from(pct));
    if let Some(save) = CPU_LIMIT_SAVE.get() {
        save(cpu_limit());
    }
}

/// `save` writes a limit chosen on the splash screen to the settings file.
pub fn on_cpu_limit_chosen(save: fn(u8)) {
    let _ = CPU_LIMIT_SAVE.set(save);
}

/// The workers that make pipelines went from `old` to `new` in number: the estimate of the
/// time left follows at once (its rate in that ratio), and what the screen shows with it,
/// up as well as down.
pub(crate) fn eta_rescale(old: usize, new: usize) {
    if old == 0 || new == 0 || old == new {
        return;
    }
    let mut e = eta_state();
    e.eta.par *= new as f64 / old as f64;
    e.shown = ShownEta::new();
}

/// The time left the screen shows, in seconds.
pub(crate) fn eta_shown() -> Option<u64> {
    let s = ETA_SHOWN.load(Ordering::Relaxed);
    (s != u64::MAX).then_some(s)
}

/// How far the estimate made 20 s into the part was from what it took,
/// in percent of what it took from then (none: no estimate was made).
pub(crate) fn eta_err_pct() -> Option<f64> {
    let e = eta_state();
    let (at, predicted) = e.predicted?;
    let took = at.elapsed().as_secs_f64();
    (took > 0.5).then(|| ((predicted - took).abs() / took * 100.0).min(9999.0))
}

/// The costs and parallelism now, for the journal.
fn eta_for_journal() -> ([f64; KINDS], f64) {
    let e = eta_state();
    (e.eta.cost_ns, e.eta.par)
}

// ---------------------------------------------------------------------------
// What the screen says beside the count.
// ---------------------------------------------------------------------------

/// What the screen may say beside the count, most urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Notice {
    BigShader = 1,
    SlowMemory = 2,
    OnBattery = 4,
}

static NOTICES: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// `n` is said (`on`) or no more.
pub(crate) fn set_notice(n: Notice, on: bool) {
    if on {
        NOTICES.fetch_or(n as u8, Ordering::Relaxed);
    } else {
        NOTICES.fetch_and(!(n as u8), Ordering::Relaxed);
    }
}

/// Whether `n` is said now.
pub(crate) fn notice(n: Notice) -> bool {
    NOTICES.load(Ordering::Relaxed) & n as u8 != 0
}

/// The text (an i18n key) of the most urgent notice said now, if any.
pub(crate) fn notice_key() -> Option<&'static str> {
    [(Notice::BigShader, "splash.big_shader"), (Notice::SlowMemory, "splash.slow_memory"), (Notice::OnBattery, "splash.on_battery")]
        .into_iter()
        .find(|(n, _)| notice(*n))
        .map(|(_, key)| key)
}

/// The line the screen has above the count (an i18n key and a number for
/// it, if it takes one), pure: a notice first, else why this opening loads
/// (with, on a first opening's first part, that a second part follows the
/// start), else what is new since the last opening.
pub(crate) fn note_line(notices: u8, reason: Reason, part: u8, parts: u8, new_since: Option<u64>) -> Option<(&'static str, Option<u64>)> {
    for n in [Notice::BigShader, Notice::SlowMemory, Notice::OnBattery] {
        if notices & n as u8 != 0 {
            let key = match n {
                Notice::BigShader => "splash.big_shader",
                Notice::SlowMemory => "splash.slow_memory",
                Notice::OnBattery => "splash.on_battery",
            };
            return Some((key, None));
        }
    }
    if part == 1 && parts >= 2 && reason == Reason::Cold {
        return Some(("splash.part2_next", None));
    }
    match reason {
        Reason::Warm => new_since.filter(|&n| n > 0).map(|n| ("splash.new_since_last", Some(n))),
        r => Some((r.key(), None)),
    }
}

/// [`note_line`] now, for the screen in `part`.
pub(crate) fn note_now(part: u8) -> Option<(&'static str, Option<u64>)> {
    let (reason, parts, new_since) = {
        let s = state();
        if s.stage == Stage::Boot {
            return None;
        }
        (s.reason, s.parts, s.previous.as_ref().map(|j| s.listed.saturating_sub(j.listed_last)))
    };
    note_line(NOTICES.load(Ordering::Relaxed), reason, part, parts, new_since)
}

/// Seconds since the part being prepared began (the list counted, or the
/// phases begun).
pub(crate) fn part_seconds() -> f64 {
    let s = state();
    let began = match s.stage {
        Stage::Part2 { .. } | Stage::Handoff if s.phases_began.is_some() => s.phases_began,
        _ => s.part_began,
    };
    began.map_or(0.0, |t| t.elapsed().as_secs_f64())
}

/// When the phases began, if they did.
pub(crate) fn phases_began_at() -> Option<Instant> {
    state().phases_began
}

/// The reason's name for the lines of proof.
pub(crate) fn reason_name() -> &'static str {
    reason().as_str()
}

// ---------------------------------------------------------------------------
// FAVELA: `prep-check`, whether the next opening finds everything made (the launcher's
// "Pronto", `crate::prep_only`).
// ---------------------------------------------------------------------------

/// The lists of the title's creations (`pipeline::created`'s files): without them the next
/// opening has nothing to make before the title creates it.
const LIST_FILES: [&str; 2] = ["created-pipelines.bin", "created-shaders.bin"];

/// Why the next opening is ready or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckReason {
    /// As the last opening, which had everything: ready.
    Warm,
    /// No journal and no list: never prepared.
    Cold,
    /// The last opening was cut short, or its second part never made.
    Resume,
    /// Another build of the program or of the translator (or a list from before the journal).
    NewBuild,
    /// Another card or driver.
    NewDriver,
    /// Other settings the pipelines depend on (`host_rt`, the console), or not known.
    Settings,
    /// A journal, but the lists are gone.
    NoList,
}

impl CheckReason {
    pub fn as_str(self) -> &'static str {
        match self {
            CheckReason::Warm => "warm",
            CheckReason::Cold => "cold",
            CheckReason::Resume => "resume",
            CheckReason::NewBuild => "new_build",
            CheckReason::NewDriver => "new_driver",
            CheckReason::Settings => "settings",
            CheckReason::NoList => "no_list",
        }
    }
}

/// Whether the next opening finds everything made, and why, pure: from the journal `j`, this
/// program's, translator's and driver's identity, the settings now, and whether the lists are
/// there. Ready only when the last opening ended whole with its second part seen, by this
/// program and translator, on this driver, with these settings, and the lists are there.
pub(crate) fn ready_from(
    j: Option<&Journal>,
    exe_id: &str,
    translator: &str,
    driver: &str,
    host_rt: &str,
    console: &str,
    list_exists: bool,
) -> (bool, CheckReason) {
    let Some(j) = j else {
        return (false, if list_exists { CheckReason::NewBuild } else { CheckReason::Cold });
    };
    if j.in_progress.is_some() {
        return (false, CheckReason::Resume);
    }
    if !list_exists {
        return (false, CheckReason::NoList);
    }
    if !j.phases_seen {
        return (false, CheckReason::Resume);
    }
    if j.exe_id != exe_id || j.translator != translator {
        return (false, CheckReason::NewBuild);
    }
    if driver.is_empty() || j.driver != driver {
        return (false, CheckReason::NewDriver);
    }
    if j.host_rt.is_empty() || j.host_rt != host_rt || j.console.is_empty() || j.console != console {
        return (false, CheckReason::Settings);
    }
    (true, CheckReason::Warm)
}

/// The seconds the next preparation takes, pure: ready, the last first part's; everything to
/// make again (another build, driver or settings), from the costs in the journal; else the
/// last two parts' times; else from the costs; else 600.
pub(crate) fn eta_from(j: Option<&Journal>, ready: bool, reason: CheckReason) -> u64 {
    const UNKNOWN: u64 = 600;
    let Some(j) = j else { return UNKNOWN };
    let secs = |p: Option<(u64, u64)>| p.map(|(_, ms)| ms.div_ceil(1000));
    if ready {
        return secs(j.last[0]).unwrap_or(0);
    }
    let seen: Vec<f64> = j.cost_ns.iter().copied().filter(|&c| c > 0.0).collect();
    let model = (j.par > 0.0 && !seen.is_empty() && j.listed_last > 0).then(|| {
        let mean = seen.iter().sum::<f64>() / seen.len() as f64;
        (j.listed_last as f64 * mean / j.par).ceil() as u64
    });
    let everything = matches!(reason, CheckReason::NewBuild | CheckReason::NewDriver | CheckReason::Settings);
    if everything && let Some(m) = model {
        return m.max(1);
    }
    match (secs(j.last[0]), secs(j.last[1])) {
        (Some(a), Some(b)) => a + b,
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => model.unwrap_or(UNKNOWN),
    }
}

/// What `prep-check` says.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckReport {
    pub ready: bool,
    pub reason: CheckReason,
    pub listed_last: u64,
    pub eta_s: u64,
    pub translator: String,
    pub driver: String,
    pub journal: PathBuf,
}

impl CheckReport {
    /// Its one line of JSON.
    pub fn json(&self) -> String {
        use crate::prep_only::json_string;
        format!(
            "{{\"v\":1,\"ready\":{},\"reason\":{},\"listed_last\":{},\"eta_s\":{},\"translator\":{},\"driver\":{},\"journal\":{}}}",
            self.ready,
            json_string(self.reason.as_str()),
            self.listed_last,
            self.eta_s,
            json_string(&self.translator),
            json_string(&self.driver),
            json_string(&self.journal.display().to_string()),
        )
    }
}

/// Whether the next opening finds everything made, for the pipelines kept in `pipelines`
/// and the settings now (`host_rt`'s and the console's words, [`rt_word`],
/// [`console_word`]). The driver's folder of blobs is the host device's
/// (`crate::host::blob_folder_probe`: a device is made, no window, nothing run).
pub fn check(pipelines: &Path, host_rt: &str, console: &str) -> Result<CheckReport, String> {
    let driver = crate::host::blob_folder_probe()
        .ok_or_else(|| "no host device: the driver's folder of blobs is not known".to_owned())?;
    let path = pipelines.join(FILE);
    let journal = read_journal(&path);
    let list_exists = LIST_FILES.iter().all(|f| pipelines.join(f).is_file());
    let translator = translator();
    let (ready, reason) = ready_from(journal.as_ref(), &exe_id(), &translator, &driver, host_rt, console, list_exists);
    Ok(CheckReport {
        ready,
        reason,
        listed_last: journal.as_ref().map_or(0, |j| j.listed_last),
        eta_s: eta_from(journal.as_ref(), ready, reason),
        translator,
        driver,
        journal: path,
    })
}

#[cfg(test)]
mod tests {

    /// FAVELA 13/12: the user's limit on the processor in workers, its values and the
    /// button's round.
    #[test]
    fn cpu_limit_workers_values_and_round() {
        assert_eq!(cpu_workers(100, 24), usize::MAX);
        assert_eq!(cpu_workers(50, 24), 12);
        assert_eq!(cpu_workers(50, 3), 2, "never below 2");
        assert_eq!(cpu_workers(80, 10), 8);
        assert_eq!(cpu_workers(90, 32), 29);
        assert_eq!(cpu_limit_of(0), 50);
        assert_eq!(cpu_limit_of(75), 80);
        assert_eq!(cpu_limit_of(90), 90);
        assert_eq!(cpu_limit_of(250), 100);
        assert_eq!(cpu_limit_next(100, true), 50);
        assert_eq!(cpu_limit_next(50, true), 80);
        assert_eq!(cpu_limit_next(50, false), 100);
        assert_eq!(cpu_limit_next(90, false), 80);
    }

    /// The estimate's rate follows the workers at once, and what is shown with it.
    #[test]
    fn the_estimate_follows_the_workers() {
        let mut e = eta_state();
        let before = e.eta.par;
        e.eta.par = 8.0;
        drop(e);
        eta_rescale(12, 6);
        let mut e = eta_state();
        assert!((e.eta.par - 4.0).abs() < 1e-9);
        e.eta.par = before;
    }
    use super::*;

    fn walk(parts: u8, events: &[Event]) -> Vec<Stage> {
        let mut s = Stage::Boot;
        events
            .iter()
            .map(|&e| {
                s = next(s, e, parts);
                s
            })
            .collect()
    }

    #[test]
    fn prep_next_cold_two_parts() {
        let stages = walk(
            2,
            &[Event::Listed(0), Event::HoldReleased, Event::PhasesBegin, Event::PhasesCounted(21_579), Event::PhasesReleased, Event::GameFrame],
        );
        assert_eq!(
            stages,
            [Stage::Part1, Stage::Between, Stage::Part2 { counting: true }, Stage::Part2 { counting: false }, Stage::Handoff, Stage::Playing]
        );
        // Without the early screen: the count opens the second part.
        let stages = walk(2, &[Event::Listed(0), Event::HoldReleased, Event::PhasesCounted(21_579), Event::PhasesReleased]);
        assert_eq!(stages[2], Stage::Part2 { counting: false });
        assert_eq!(stages[3], Stage::Handoff);
        // A game frame in the second part does not end it.
        assert_eq!(next(Stage::Part2 { counting: true }, Event::GameFrame, 2), Stage::Part2 { counting: true });
    }

    /// FAVELA 20/12: the title reaches its phases with the first part still
    /// being made: one wait for both, and the game is shown after it.
    #[test]
    fn prep_next_the_phases_begin_in_the_first_part() {
        let joined = [Event::Listed(0), Event::PhasesBegin, Event::PhasesCounted(22_850), Event::PhasesReleased, Event::HoldReleased, Event::GameFrame];
        let after = [Stage::Handoff, Stage::Handoff, Stage::Playing];
        let stages = walk(2, &joined);
        assert_eq!(stages[..3], [Stage::Part1, Stage::Part2 { counting: true }, Stage::Part2 { counting: false }]);
        assert_eq!(stages[3..], after);
        // A warm opening with some of its list left: no second part, the same end.
        let stages = walk(1, &joined);
        assert_eq!(stages[..3], [Stage::Part1; 3]);
        assert_eq!(stages[3..], after);
    }

    #[test]
    fn prep_next_warm_one_part_never_opens_part2() {
        let stages = walk(
            1,
            &[Event::Listed(88_593), Event::HoldReleased, Event::GameFrame, Event::PhasesBegin, Event::PhasesCounted(30), Event::PhasesReleased],
        );
        assert_eq!(stages, [Stage::Part1, Stage::Handoff, Stage::Playing, Stage::Playing, Stage::Playing, Stage::Playing]);
        assert!(!stages.iter().any(|s| matches!(s, Stage::Part2 { .. })));
        // Even from Between, one part never has a second.
        assert_eq!(next(Stage::Between, Event::PhasesBegin, 1), Stage::Between);
        assert_eq!(next(Stage::Between, Event::PhasesCounted(9), 1), Stage::Between);
    }

    fn journal(phases_seen: bool, in_progress: Option<u8>) -> Journal {
        Journal { phases_seen, in_progress, exe_id: "a|1|2".into(), driver: "blobs-x".into(), listed_last: 60_621, ..Journal::new() }
    }

    #[test]
    fn prep_next_resume_says_one_of_two() {
        // Cut short in its first part: the list is there, the phases never seen.
        let j = journal(false, Some(1));
        assert_eq!(parts_for(Some(&j), 31_000, true), 2);
        assert_eq!(reason_from(Some(&j), "a|1|2", "blobs-x", 31_000), Reason::Resume);
        assert_eq!(walk(2, &[Event::Listed(31_000)]), [Stage::Part1]);
        // Cut short in its second part: one part.
        let j = journal(false, Some(2));
        assert_eq!(parts_for(Some(&j), 80_000, true), 1);
        assert_eq!(reason_from(Some(&j), "a|1|2", "blobs-x", 80_000), Reason::Resume);
    }

    #[test]
    fn parts_for_migration_no_journal_listed_means_seen() {
        assert_eq!(parts_for(None, 0, true), 2);
        assert_eq!(parts_for(None, 88_593, true), 1);
        assert_eq!(parts_for(Some(&journal(true, None)), 88_593, true), 1);
        assert_eq!(parts_for(Some(&journal(false, None)), 88_593, true), 2);
        // A list gone (the cache emptied): two parts whatever the journal says.
        assert_eq!(parts_for(Some(&journal(true, None)), 0, true), 2);
        // Without the detour of the phases, no second part is waited for.
        assert_eq!(parts_for(None, 0, false), 1);
        assert_eq!(parts_for(Some(&journal(false, Some(1))), 50, false), 1);
    }

    #[test]
    fn reason_from_identity() {
        let j = journal(true, None);
        assert_eq!(reason_from(None, "a|1|2", "blobs-x", 0), Reason::Cold);
        assert_eq!(reason_from(None, "a|1|2", "blobs-x", 10), Reason::Warm);
        assert_eq!(reason_from(Some(&j), "a|1|2", "blobs-x", 10), Reason::Warm);
        assert_eq!(reason_from(Some(&j), "a|1|3", "blobs-x", 10), Reason::NewBuild);
        assert_eq!(reason_from(Some(&j), "a|1|2", "blobs-y", 10), Reason::NewDriver);
        // A driver not known now (no device yet) is no change.
        assert_eq!(reason_from(Some(&j), "a|1|2", "", 10), Reason::Warm);
        // The list emptied with the same program: cold.
        assert_eq!(reason_from(Some(&j), "a|1|2", "blobs-x", 0), Reason::Cold);
        // Cut short comes first.
        assert_eq!(reason_from(Some(&journal(true, Some(1))), "other", "other", 0), Reason::Resume);
    }

    #[test]
    fn journal_torn_or_other_version_is_none() {
        let mut j = journal(true, Some(2));
        j.last = [Some((60_621, 414_000)), None];
        j.cost_ns = [1.5, 2.0, 0.0, 3.25];
        j.par = 17.6;
        j.translator = "abc".into();
        let text = j.render();
        assert_eq!(Journal::parse(&text), Some(j.clone()));
        // Torn anywhere: none.
        for cut in [0, 1, text.len() / 3, text.len() / 2, text.len() - 7] {
            assert_eq!(Journal::parse(&text[..cut]), None, "cut at {cut}");
        }
        // Another version: none.
        assert_eq!(Journal::parse(&text.replace("version=1", "version=2")), None);
        // A value that does not read: none.
        assert_eq!(Journal::parse(&text.replace("phases_seen=1", "phases_seen=yes")), None);
        assert_eq!(Journal::parse(&text.replace("cost_ns=1.5,2,0,3.25", "cost_ns=1.5,2")), None);
        assert_eq!(Journal::parse("garbage"), None);
        assert_eq!(Journal::parse(""), None);
    }

    #[test]
    fn journal_atomic_write() {
        let dir = std::env::temp_dir().join(format!("larp-prep-journal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let mut j = journal(false, Some(1));
        write_journal(&path, &j).unwrap();
        assert_eq!(read_journal(&path), Some(j.clone()));
        // Written again over it: the new one, and no temporary left.
        j.in_progress = None;
        j.phases_seen = true;
        write_journal(&path, &j).unwrap();
        assert_eq!(read_journal(&path), Some(j));
        assert!(!path.with_extension("txt.tmp").exists());
        // A torn temporary beside it (a kill mid-write) leaves the journal whole.
        std::fs::write(path.with_extension("txt.tmp"), "version=1\nphases").unwrap();
        assert!(read_journal(&path).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn snap(waiting: u64, making: u64, live: Option<u64>, finished: u64) -> Snapshot {
        Snapshot { waiting, making, live, finished, ending: false }
    }

    #[test]
    fn stall_check_never_releases_while_making() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let mut st = StallState::new(t0);
        // Something made at the start, then nothing for hours with one being made.
        assert_eq!(stall_check(&mut st, snap(5, 1, None, 10), t0, None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(5, 1, None, 10), s(59), None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(5, 1, None, 10), s(60), None), StallDoes::BigShader);
        assert!(st.big_shader());
        assert_eq!(stall_check(&mut st, snap(5, 1, None, 10), s(61), None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(5, 1, None, 10), s(600), None), StallDoes::Stalled);
        for h in [1, 2, 5, 24] {
            let r = stall_check(&mut st, snap(5, 1, Some(4), 10), s(h * 3600), None);
            assert_ne!(r, StallDoes::Release);
            assert!(!matches!(r, StallDoes::Leaked { .. }), "never resynced while one is being made");
        }
        // One made: the clock starts again, the notice goes.
        assert_eq!(stall_check(&mut st, snap(4, 1, None, 11), s(90_000), None), StallDoes::Wait);
        assert!(!st.big_shader());
        // Only the diagnostics switch lets go by time.
        assert_eq!(stall_check(&mut st, snap(4, 1, None, 11), s(90_030), Some(Duration::from_secs(30))), StallDoes::Release);
        // A zero switch is none: 100 s without one made is the big shader's notice.
        assert_eq!(stall_check(&mut st, snap(4, 1, None, 11), s(90_100), Some(Duration::ZERO)), StallDoes::BigShader);
    }

    #[test]
    fn stall_check_leak_resyncs_to_truth() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let mut st = StallState::new(t0);
        // (the first look takes what was made so far)
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(3), 100), t0, None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(3), 100), s(1), None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(3), 100), s(10), None), StallDoes::Wait);
        // Ten seconds of more counted than queued, nothing being made: back to what is queued, not to zero.
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(3), 100), s(11), None), StallDoes::Leaked { resync_to: 3 });
        // A look between that does not see it (one being made) starts the ten seconds again.
        let mut st = StallState::new(t0);
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(3), 100), t0, None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(3), 100), s(1), None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(7, 1, None, 100), s(5), None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(3), 100), s(12), None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(3), 100), s(21), None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(3), 100), s(22), None), StallDoes::Leaked { resync_to: 3 });
        // As many queued as counted is no leak (the workers are only slow to come).
        let mut st = StallState::new(t0);
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(7), 100), t0, None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(7), 100), s(30), None), StallDoes::Wait);
        // Looks between the countings (once a second) keep the ten seconds going.
        let mut st = StallState::new(t0);
        assert_eq!(stall_check(&mut st, snap(7, 0, None, 100), t0, None), StallDoes::Wait);
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(3), 100), s(1), None), StallDoes::Wait);
        for n in 2..11 {
            assert_eq!(stall_check(&mut st, snap(7, 0, None, 100), s(n), None), StallDoes::Wait, "{n}");
        }
        assert_eq!(stall_check(&mut st, snap(7, 0, Some(3), 100), s(11), None), StallDoes::Leaked { resync_to: 3 });
    }

    #[test]
    fn stall_check_exits_on_ending() {
        let t0 = Instant::now();
        let mut st = StallState::new(t0);
        let mut s = snap(21_000, 18, None, 5);
        s.ending = true;
        assert_eq!(stall_check(&mut st, s, t0, None), StallDoes::Leave);
    }

    fn estado(part: u8) -> Estado {
        Estado {
            part,
            waiting: 0,
            making: 0,
            listed_queued: true,
            empty_for: Duration::from_secs(10),
            left: [0; KINDS],
            walkers_pending: 0,
        }
    }

    #[test]
    fn pode_liberar_each_kind_blocks() {
        assert_eq!(pode_liberar(&estado(1)), Ok(()));
        assert_eq!(pode_liberar(&estado(2)), Ok(()));
        for k in 0..KINDS {
            let mut e = estado(1);
            e.left[k] = 1;
            assert_eq!(pode_liberar(&e), Err(Motivo::Left(k, 1)), "{}", KIND_NAMES[k]);
        }
        let mut e = estado(2);
        e.waiting = 3;
        assert_eq!(pode_liberar(&e), Err(Motivo::Waiting(3)));
        let mut e = estado(2);
        e.making = 1;
        assert_eq!(pode_liberar(&e), Err(Motivo::Making(1)));
        let mut e = estado(1);
        e.walkers_pending = 2;
        assert_eq!(pode_liberar(&e), Err(Motivo::Walkers(2)));
        let mut e = estado(1);
        e.listed_queued = false;
        assert_eq!(pode_liberar(&e), Err(Motivo::NotListed));
        // The second part waits for the list too (one wait may be for both).
        let mut e = estado(2);
        e.listed_queued = false;
        assert_eq!(pode_liberar(&e), Err(Motivo::NotListed));
        assert_eq!(Motivo::Left(1, 4).to_string(), "left_mesh=4");
    }

    #[test]
    fn pode_liberar_part2_debounce() {
        let mut e = estado(2);
        e.empty_for = Duration::from_millis(299);
        assert_eq!(pode_liberar(&e), Err(Motivo::NotEmptyLongEnough));
        e.empty_for = PART2_EMPTY;
        assert_eq!(pode_liberar(&e), Ok(()));
        let mut e = estado(1);
        e.empty_for = Duration::from_millis(2999);
        assert_eq!(pode_liberar(&e), Err(Motivo::NotEmptyLongEnough));
        e.empty_for = PART1_EMPTY;
        assert_eq!(pode_liberar(&e), Ok(()));
    }

    #[test]
    fn memgate_hysteresis_min_two() {
        let g = GIB;
        // Plenty: grows back by one to the most, never past it.
        assert_eq!(memgate_next(18, 18, 40 * g, 60 * g), 18);
        assert_eq!(memgate_next(9, 18, 40 * g, 60 * g), 10);
        // Short of physical memory or commit: halves, never under two.
        assert_eq!(memgate_next(18, 18, g, 60 * g), 9);
        assert_eq!(memgate_next(18, 18, 40 * g, 3 * g), 9);
        assert_eq!(memgate_next(3, 18, g, 60 * g), 2);
        assert_eq!(memgate_next(2, 18, g, g), 2);
        // Between the floor and the way back: stays.
        assert_eq!(memgate_next(9, 18, 5 * g / 2, 60 * g), 9);
        assert_eq!(memgate_next(9, 18, 40 * g, 5 * g), 9);
        // One worker only: one.
        assert_eq!(memgate_next(1, 1, g, g), 1);
        // A walk down and back up.
        let mut a = 16;
        for _ in 0..5 {
            a = memgate_next(a, 16, g, 60 * g);
        }
        assert_eq!(a, 2);
        for _ in 0..20 {
            a = memgate_next(a, 16, 8 * g, 60 * g);
        }
        assert_eq!(a, 16);
    }

    #[test]
    fn save_soon_rate_limited() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut s = SaveSoon::default();
        assert!(s.ask(t0));
        assert!(!s.ask(ms(1000)));
        assert!(!s.ask(ms(3999)));
        assert!(s.ask(ms(4000)));
        assert!(!s.ask(ms(4001)));
        assert!(s.ask(ms(60_000)));
    }

    #[test]
    fn motivo_table() {
        assert_eq!(motivo(true, false, false, false), Some(Tardio::VarianteNova));
        assert_eq!(motivo(true, false, true, true), Some(Tardio::VarianteDoDisco));
        assert_eq!(motivo(true, false, true, false), Some(Tardio::VarianteDoDisco));
        assert_eq!(motivo(false, false, true, false), Some(Tardio::DoBlob));
        assert_eq!(motivo(false, false, true, true), Some(Tardio::DoBlobForaDoOrcamento));
        assert_eq!(motivo(false, false, false, true), None);
        assert_eq!(motivo(false, false, false, false), None);
        // Pronta não é atrasada, seja o que for.
        for n in 0..8 {
            assert_eq!(motivo(n & 1 != 0, true, n & 2 != 0, n & 4 != 0), None);
        }
        for t in Tardio::ALL {
            assert_eq!(Tardio::from_name(t.name()), Some(t));
        }
        assert_eq!(Tardio::from_name("nada"), None);
    }

    #[test]
    fn tardios_roundtrip_keeps_last_8() {
        let mut text = String::new();
        for run in 0..12 {
            let block = vec![(Tardio::DoBlob, format!("k{run}a")), (Tardio::MeshOmitido, format!("k{run}b"))];
            text = tardios_merge(&text, &block, TARDIOS_RUNS);
        }
        assert_eq!(text.lines().filter(|l| *l == "#").count(), TARDIOS_RUNS);
        assert!(!text.contains("k3a") && text.contains("k4a") && text.contains("k11b"));
        // The newest run alone, or the newest two.
        assert_eq!(tardios_keys(&text, Tardio::DoBlob, 1), ["k11a".to_owned()].into_iter().collect());
        assert_eq!(tardios_keys(&text, Tardio::MeshOmitido, 2).len(), 2);
        // A run written again in the same play replaces itself (`save_tardios` merges onto what was there before it).
        let before = text.clone();
        let again = tardios_merge(&before, &[(Tardio::CriacaoNova, "z".into())], TARDIOS_RUNS);
        assert_eq!(again.lines().filter(|l| *l == "#").count(), TARDIOS_RUNS);
        // Lines that do not read are dropped; an empty run keeps its place.
        let torn = "#\ndo_blob a\nnonsense\n#\n#\nmesh_omitido b\nespera_250";
        let merged = tardios_merge(torn, &[], 8);
        assert_eq!(merged, "#\ndo_blob a\n#\n#\nmesh_omitido b\n#\n");
    }

    #[test]
    fn note_line_says_a_notice_then_why() {
        let big = Notice::BigShader as u8;
        let mem = Notice::SlowMemory as u8;
        let bat = Notice::OnBattery as u8;
        assert_eq!(note_line(big | mem, Reason::Cold, 1, 2, None), Some(("splash.big_shader", None)));
        assert_eq!(note_line(mem | bat, Reason::Warm, 1, 1, None), Some(("splash.slow_memory", None)));
        assert_eq!(note_line(bat, Reason::Warm, 1, 1, None), Some(("splash.on_battery", None)));
        assert_eq!(note_line(0, Reason::Cold, 1, 2, None), Some(("splash.part2_next", None)));
        assert_eq!(note_line(0, Reason::Cold, 2, 2, None), Some(("splash.reason_cold", None)));
        assert_eq!(note_line(0, Reason::Resume, 1, 2, Some(9)), Some(("splash.reason_resume", None)));
        assert_eq!(note_line(0, Reason::Warm, 1, 1, Some(0)), None);
        assert_eq!(note_line(0, Reason::Warm, 1, 1, Some(312)), Some(("splash.new_since_last", Some(312))));
    }

    /// A first opening's part on 18 workers: graphics pipelines for some
    /// 138 s with a few mesh ones among them, then 47 s of mesh ones; costs
    /// vary by a third about their mean. Sampled four times a second as
    /// the progress thread does.
    fn cold_trace(workers: f64, pause_from: Option<(f64, f64)>) -> Vec<(f64, f64, f64)> {
        let cg = 138.0 * 18.0 / 57_000.0;
        let cm = 0.047;
        let mut items: Vec<(usize, f64)> = Vec::new();
        for i in 0..57_000usize {
            let wobble = 1.0 + 0.33 * (((i * 7919) % 101) as f64 / 50.0 - 1.0);
            items.push((0, cg * wobble));
            if i % 95 == 0 {
                items.push((1, cm * wobble));
            }
        }
        for i in 0..18_000usize {
            let wobble = 1.0 + 0.33 * (((i * 104_729) % 97) as f64 / 48.0 - 1.0);
            items.push((1, cm * wobble));
        }
        let dt = 0.25;
        let mut eta = Eta::new();
        let mut next = 0usize;
        let mut carry = 0.0;
        let mut t = 0.0;
        let mut estimates = Vec::new();
        let left_of = |from: usize| {
            let mut left = [0u64; KINDS];
            for (k, _) in &items[from..] {
                left[*k] += 1;
            }
            left
        };
        while next < items.len() {
            let w = match pause_from {
                Some((at, share)) if t >= at => workers * share,
                _ => workers,
            };
            carry += w * dt;
            let mut kinds = [(0u64, 0u64); KINDS];
            while next < items.len() && carry >= items[next].1 {
                carry -= items[next].1;
                kinds[items[next].0].0 += 1;
                kinds[items[next].0].1 += (items[next].1 * 1e9) as u64;
                next += 1;
            }
            eta.sample(dt, &kinds);
            t += dt;
            if (t * 4.0).round() as u64 % 4 == 0 {
                estimates.push((t, eta.seconds(&left_of(next)).unwrap_or(f64::NAN), 0.0));
            }
        }
        let total = t;
        estimates.into_iter().map(|(at, e, _)| (at, e, total - at)).collect()
    }

    #[test]
    fn eta_cold_trace_138_then_mesh_47_err_le_20pct_after_20s() {
        let trace = cold_trace(18.0, None);
        let total = trace.last().map(|(t, _, left)| t + left).unwrap();
        assert!((170.0..200.0).contains(&total), "{total}");
        for &(t, estimate, truth) in &trace {
            if t >= 20.0 && truth >= 10.0 {
                let err = (estimate - truth).abs() / truth;
                assert!(err <= 0.20, "at {t} s: {estimate:.0} s estimated, {truth:.0} s true ({:.0} %)", err * 100.0);
            }
        }
    }

    #[test]
    fn eta_par_drop_raises_estimate() {
        // The memory gate halves the workers at 60 s: the estimate follows.
        let trace = cold_trace(18.0, Some((60.0, 0.5)));
        let at = |want: f64| trace.iter().find(|(t, _, _)| *t >= want).copied().unwrap();
        let (_, before, _) = at(59.0);
        let (_, after, truth) = at(120.0);
        assert!(after > before * 0.9, "{before} then {after}");
        assert!((after - truth).abs() / truth <= 0.25, "{after} against {truth}");
    }

    #[test]
    fn eta_never_rises_25pct_within_5s() {
        let t0 = Instant::now();
        let s = |n: f64| t0 + Duration::from_secs_f64(n);
        let mut shown = ShownEta::new();
        assert_eq!(shown.update(t0, None), None);
        assert_eq!(shown.update(t0, Some(100.0)), Some(100));
        // With the clock, down; a lower estimate, lower.
        assert_eq!(shown.update(s(1.0), Some(99.5)), Some(99));
        assert_eq!(shown.update(s(2.0), Some(80.0)), Some(80));
        // A little higher: stays on its way down.
        assert_eq!(shown.update(s(3.0), Some(85.0)), Some(79));
        // Much higher for under 5 s: still down.
        assert_eq!(shown.update(s(4.0), Some(150.0)), Some(78));
        assert_eq!(shown.update(s(8.9), Some(150.0)), Some(74));
        // For 5 s: up to it.
        assert_eq!(shown.update(s(9.0), Some(150.0)), Some(150));
        // Never under zero.
        assert_eq!(shown.update(s(400.0), None), Some(0));
    }

    #[test]
    fn eta_seed_from_journal() {
        let mut j = Journal::new();
        j.cost_ns = [43e6, 47e6, 900e6, 30e6];
        j.par = 18e9;
        let e = Eta::seeded(j.cost_ns, j.par);
        assert!(e.ready());
        let s = e.seconds(&[18_000, 1_000, 0, 0]).unwrap();
        assert!((s - (18_000.0 * 43e6 + 1_000.0 * 47e6) / 18e9).abs() < 1e-6, "{s}");
        // A journal without costs seeds nothing.
        let e = Eta::seeded([0.0; KINDS], 0.0);
        assert!(!e.ready());
        assert_eq!(e.seconds(&[10, 0, 0, 0]), None);
        // Unseeded: none until 3 s and 200 made.
        let mut e = Eta::new();
        e.sample(1.0, &[(150, 150 * 40_000_000), (0, 0), (0, 0), (0, 0)]);
        assert!(!e.ready());
        e.sample(2.0, &[(100, 100 * 40_000_000), (0, 0), (0, 0), (0, 0)]);
        assert!(e.ready());
        // A kind not seen costs the mean of those seen.
        assert!(e.seconds(&[0, 10, 0, 0]).unwrap() > 0.0);
    }

    #[test]
    fn panic_is_unwind() {
        // A worker's panic is caught and its pipeline answered (`make::workers`);
        // with `panic = "abort"` the queue would never hear of it.
        assert!(cfg!(panic = "unwind"));
    }

    /// FAVELA: the settings the pipelines depend on are optional keys of the journal: one of a
    /// build before them reads, with none.
    #[test]
    fn journal_with_and_without_the_settings() {
        let mut j = journal(true, None);
        j.host_rt = "rt-cores".into();
        j.console = "series-x".into();
        let text = j.render();
        assert!(text.contains("host_rt=rt-cores\n") && text.contains("console=series-x\n"), "{text}");
        assert_eq!(Journal::parse(&text), Some(j.clone()));
        let old: String = text.lines().filter(|l| !l.starts_with("host_rt=") && !l.starts_with("console=")).map(|l| format!("{l}\n")).collect();
        let read = Journal::parse(&old).expect("a journal without them still reads");
        assert_eq!(read.host_rt, "");
        assert_eq!(read.console, "");
        assert_eq!(read.listed_last, j.listed_last);
    }

    fn warm_journal() -> Journal {
        let mut j = journal(true, None);
        j.translator = "t16".into();
        j.host_rt = "rt-cores".into();
        j.console = "series-x".into();
        j.listed_last = 83_498;
        j
    }

    /// FAVELA: `prep-check`'s answer, every reason.
    #[test]
    fn ready_only_when_everything_matches() {
        let check = |j: Option<&Journal>, list: bool| ready_from(j, "a|1|2", "t16", "blobs-x", "rt-cores", "series-x", list);
        let warm = warm_journal();
        assert_eq!(check(Some(&warm), true), (true, CheckReason::Warm));
        // Never prepared; a list from before the journal.
        assert_eq!(check(None, false), (false, CheckReason::Cold));
        assert_eq!(check(None, true), (false, CheckReason::NewBuild));
        // Cut short, in either part; the second part never made.
        assert_eq!(check(Some(&Journal { in_progress: Some(1), ..warm.clone() }), true), (false, CheckReason::Resume));
        assert_eq!(check(Some(&Journal { in_progress: Some(2), ..warm.clone() }), true), (false, CheckReason::Resume));
        assert_eq!(check(Some(&Journal { phases_seen: false, ..warm.clone() }), true), (false, CheckReason::Resume));
        // The lists gone.
        assert_eq!(check(Some(&warm), false), (false, CheckReason::NoList));
        // Another program or translator.
        assert_eq!(check(Some(&Journal { exe_id: "b|1|2".into(), ..warm.clone() }), true), (false, CheckReason::NewBuild));
        assert_eq!(check(Some(&Journal { translator: "u16".into(), ..warm.clone() }), true), (false, CheckReason::NewBuild));
        // Another driver, or none known.
        assert_eq!(check(Some(&Journal { driver: "blobs-y".into(), ..warm.clone() }), true), (false, CheckReason::NewDriver));
        assert_eq!(ready_from(Some(&warm), "a|1|2", "t16", "", "rt-cores", "series-x", true), (false, CheckReason::NewDriver));
        // Other settings, or a journal without them.
        assert_eq!(check(Some(&Journal { host_rt: "off".into(), ..warm.clone() }), true), (false, CheckReason::Settings));
        assert_eq!(check(Some(&Journal { console: "series-s".into(), ..warm.clone() }), true), (false, CheckReason::Settings));
        assert_eq!(check(Some(&Journal { host_rt: String::new(), ..warm.clone() }), true), (false, CheckReason::Settings));
        assert_eq!(CheckReason::NoList.as_str(), "no_list");
        assert_eq!(CheckReason::NewDriver.as_str(), "new_driver");
    }

    #[test]
    fn the_time_a_preparation_takes() {
        assert_eq!(eta_from(None, false, CheckReason::Cold), 600);
        let mut j = warm_journal();
        j.last = [Some((83_498, 6_400)), Some((22_826, 261_000))];
        // Ready: the opening's own time.
        assert_eq!(eta_from(Some(&j), true, CheckReason::Warm), 7);
        // Cut short: the two parts' times.
        assert_eq!(eta_from(Some(&j), false, CheckReason::Resume), 7 + 261);
        // Everything again: from the costs (83,498 at a mean of 100 ms, 12 s of work a second).
        j.cost_ns = [1e8, 1e8, 0.0, 0.0];
        j.par = 12e9;
        assert_eq!(eta_from(Some(&j), false, CheckReason::NewDriver), 696);
        // No times: the costs; none either: 600.
        j.last = [None, None];
        assert_eq!(eta_from(Some(&j), false, CheckReason::Resume), 696);
        j.par = 0.0;
        assert_eq!(eta_from(Some(&j), false, CheckReason::Resume), 600);
    }

    #[test]
    fn the_check_says_one_line_of_json() {
        let report = CheckReport {
            ready: false,
            reason: CheckReason::Cold,
            listed_last: 0,
            eta_s: 600,
            translator: "0123456789abcdef".into(),
            driver: "blobs-windows-v1-x-plain".into(),
            journal: PathBuf::from("C:\\cache\\pipelines\\preparo-v1.txt"),
        };
        assert_eq!(
            report.json(),
            "{\"v\":1,\"ready\":false,\"reason\":\"cold\",\"listed_last\":0,\"eta_s\":600,\"translator\":\"0123456789abcdef\",\
             \"driver\":\"blobs-windows-v1-x-plain\",\"journal\":\"C:\\\\cache\\\\pipelines\\\\preparo-v1.txt\"}"
        );
    }

    #[test]
    fn the_settings_words() {
        assert_eq!(rt_word(crate::RtMode::RtCores), "rt-cores");
        assert_eq!(rt_word(crate::RtMode::Off), "off");
        assert_eq!(console_word(crate::console::Console::SeriesS), "series-s");
    }
}
