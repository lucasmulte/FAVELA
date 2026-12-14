//! FAVELA: `LARP_PREP_ONLY=1`, the launcher's preparation of the shaders before the game is
//! opened (its button "Preparar o jogo agora", and JOGAR when the shaders are not ready).
//!
//! The launcher runs the engine as for a game, with the same program, cache and settings (so
//! the cache's keys are the same by construction), but with a data folder of its own that has
//! no saves and no storage of the player's (`LARP_DATA_DIR`, refused without one: code 7). The
//! title is held at its menu while the list of earlier runs is made, as ever; on a first
//! opening the start is pressed for it (`LARP_AUTO_START`, which lets this mode's cloaked window
//! through) and the batch its render phases create is made too, but only when the data copy has
//! a save to continue from (the developer's `LARP_PREP_SAVES=copia`): on the launcher's copy
//! without saves `LARP_AUTO_START` never presses (the screen could be a first-run or legal one),
//! and a second part ends with [`PART2_NEVER_BEGAN`] as soon as the first part's blobs are
//! written ([`no_save_to_continue`]: not waited for), left to the first game. Then, before the
//! world loads, the engine leaves with code 0
//! ([`exit_for`]: the opening reaches [`Stage::Handoff`]). Nothing is shown: no splash screen,
//! the title's window cloaked and never activated, no sound, no input (`larp-hle`).
//!
//! What the launcher sees: a small JSON file (`LARP_PREP_STATUS`, else
//! `preparo-status.json` beside the pipelines' list), written each second and at the end
//! ([`Status`]); a file `<status>.cancel` it creates ends the preparation (code 2) with what was
//! made kept. The codes ([`DONE`], [`CANCELLED`], ...) are the process's exit codes.
//!
//! The lines of proof are under `larp_gpu::host`, which the product's log filter shows:
//! `prep-only: on ...`, `prep-only: part 2 never began ...`, `prep-only: part 2 cannot begin
//! (no save in this data copy ...`, `prep-only: done code=...`; and from
//! `LARP_AUTO_START`: `prep-only: the title's window is cloaked and not in front; the start
//! screen's press does not wait for it`, `prep-only: no save in this data copy: ...`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::prep::{Reason, Stage};

/// Everything is prepared.
pub const DONE: i32 = 0;
/// The launcher asked to stop (`<status>.cancel`).
pub const CANCELLED: i32 = 2;
/// Something else went wrong.
pub const ERROR: i32 = 3;
/// The second part did not begin within `LARP_PREP_P2_WAIT_S` of the first's end.
pub const PART2_NEVER_BEGAN: i32 = 4;
/// The title came to play (it never should).
pub const PLAYED: i32 = 5;
/// No `LARP_DATA_DIR`: the player's own data would be used.
pub const NO_DATA_DIR: i32 = 7;

/// How long the second part may take to begin after the first, by default.
pub const P2_WAIT_DEFAULT: Duration = Duration::from_secs(180);
/// How long the list of earlier runs may take to be counted.
const BOOT_WAIT: Duration = Duration::from_secs(600);
/// The status file's name beside the pipelines' list, without `LARP_PREP_STATUS`.
const STATUS_FILE: &str = "preparo-status.json";
/// How long the blobs queued for the disk are waited for at the end: everything made, and
/// cancelled (the launcher ends the process 15 s after asking).
/// (Cancelled: within the launcher's 15 s with the watch's second and `blobs::end`'s 2 s.)
const FLUSH_DONE: Duration = Duration::from_secs(120);
const FLUSH_CANCELLED: Duration = Duration::from_secs(8);

/// Whether `value` (of `LARP_PREP_ONLY`) asks for it: `1` only.
pub fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Whether this run only prepares the shaders (`LARP_PREP_ONLY=1`), read once.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        // (First asked in `apps/larp`'s `main`, before any thread: about when the process began.)
        let _ = BEGAN_AT.set(std::time::SystemTime::now());
        asked(std::env::var("LARP_PREP_ONLY").ok().as_deref())
    })
}

/// About when this process began (the mode first asked): a cancel file older than it is an
/// earlier run's; a newer one is the launcher's, asked while this one started.
static BEGAN_AT: OnceLock<std::time::SystemTime> = OnceLock::new();

/// Whether a cancel file written at `written` was left by an earlier run, this one having begun
/// at `began` (unknown times: it is, as before).
fn stale_cancel(written: Option<std::time::SystemTime>, began: Option<std::time::SystemTime>) -> bool {
    match (written, began) {
        (Some(written), Some(began)) => written < began,
        _ => true,
    }
}

/// `LARP_PREP_P2_WAIT_S`: seconds, more than 0; anything else is the default.
pub fn parse_p2_wait(value: Option<&str>) -> Duration {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&s| s > 0)
        .map_or(P2_WAIT_DEFAULT, Duration::from_secs)
}

/// The status file: `LARP_PREP_STATUS` when given, else beside the pipelines' list.
pub(crate) fn status_path(env: Option<&std::ffi::OsStr>, pipelines: Option<&Path>) -> Option<PathBuf> {
    match env.filter(|v| !v.is_empty()) {
        Some(path) => Some(PathBuf::from(path)),
        None => pipelines.map(|dir| dir.join(STATUS_FILE)),
    }
}

/// `path` with `suffix` after its whole name (`status.json` → `status.json.cancel`).
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// The exit a change of the opening's stage from `before` to `after` by `e` calls for: code 0
/// when everything is made (the stage reaches [`Stage::Handoff`]: the hold of a one-part
/// opening released, or the phases of a two-part one made, on the title's thread, so the world
/// never loads); code 5 if the game is shown all the same. None outside the mode.
pub(crate) fn exit_for(prep_only: bool, before: Stage, after: Stage, e: crate::prep::Event) -> Option<i32> {
    if !prep_only {
        return None;
    }
    if after == Stage::Handoff && before != Stage::Handoff {
        return Some(DONE);
    }
    if e == crate::prep::Event::GameFrame && after == Stage::Playing {
        return Some(PLAYED);
    }
    None
}

/// The exit the watch calls for, `stage` having lasted `stage_for`: code 4 when the second part
/// has not begun `p2_wait` after the first ended (the start not pressed, or the phases not
/// reached), or at once when it cannot begin (`cannot_begin`: the data copy holds no save to
/// continue from, so `LARP_AUTO_START` never presses, and the first part's blobs are written);
/// code 3 when the list was not counted in [`BOOT_WAIT`].
pub(crate) fn overdue(stage: Stage, stage_for: Duration, p2_wait: Duration, cannot_begin: bool) -> Option<i32> {
    match stage {
        Stage::Between if cannot_begin || stage_for >= p2_wait => Some(PART2_NEVER_BEGAN),
        Stage::Boot if stage_for >= BOOT_WAIT => Some(ERROR),
        _ => None,
    }
}

/// The data copy holds no save to continue from, as `LARP_AUTO_START` (`larp-hle`) last saw the
/// title's saves listed: the start screen is never pressed, so a second part cannot begin.
static NO_SAVE: AtomicBool = AtomicBool::new(false);

/// From `LARP_AUTO_START` (`larp-hle`), at each change of the title's saves as listed: `none`,
/// no save to continue from in this data copy (the launcher's, without saves). The second part
/// is then not waited for `LARP_PREP_P2_WAIT_S` ([`overdue`]): code 4 once the first part's
/// blobs are written, the second part left to the first game.
pub fn no_save_to_continue(none: bool) {
    NO_SAVE.store(none, Ordering::Release);
}

/// What the status file says the preparation does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Booting,
    Part1,
    Between,
    Part2Counting,
    Part2,
    Flushing,
    Done,
    Cancelled,
    Failed,
}

impl State {
    pub(crate) fn name(self) -> &'static str {
        match self {
            State::Booting => "booting",
            State::Part1 => "part1",
            State::Between => "between",
            State::Part2Counting => "part2_counting",
            State::Part2 => "part2",
            State::Flushing => "flushing",
            State::Done => "done",
            State::Cancelled => "cancelled",
            State::Failed => "failed",
        }
    }
}

/// The state from the opening's `stage`, whether the end is being written (`flushing`) and
/// the exit code once it is decided.
pub(crate) fn state_of(stage: Stage, flushing: bool, exit: Option<i32>) -> State {
    match exit {
        Some(DONE) => State::Done,
        Some(CANCELLED) => State::Cancelled,
        Some(_) => State::Failed,
        None if flushing => State::Flushing,
        None => match stage {
            Stage::Boot => State::Booting,
            Stage::Part1 => State::Part1,
            Stage::Between => State::Between,
            Stage::Part2 { counting: true } => State::Part2Counting,
            Stage::Part2 { counting: false } => State::Part2,
            Stage::Handoff | Stage::Playing => State::Flushing,
        },
    }
}

/// The second part as the status file says it: `not_hooked` (the detour of the render phases
/// is not placed: the opening has one part), `not_needed` (one part: the cache has it),
/// `done`, or `pending`.
pub(crate) fn part2_of(hooked: bool, stage: Stage, parts: u8) -> &'static str {
    if !hooked {
        "not_hooked"
    } else if stage == Stage::Boot {
        "pending"
    } else if parts < 2 {
        "not_needed"
    } else if matches!(stage, Stage::Handoff | Stage::Playing) {
        "done"
    } else {
        "pending"
    }
}

/// The part the launcher shows for `stage` in an opening of `parts`.
pub(crate) fn part_of(stage: Stage, parts: u8) -> u8 {
    match stage {
        Stage::Boot | Stage::Part1 => 1,
        _ if parts >= 2 => 2,
        _ => 1,
    }
}

/// The reason's word, as `prep-check` says it.
pub(crate) fn reason_word(r: Reason) -> &'static str {
    match r {
        Reason::Cold => "cold",
        Reason::Resume => "resume",
        Reason::NewBuild => "new_build",
        Reason::NewDriver => "new_driver",
        Reason::Warm => "warm",
    }
}

/// The status file's content.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Status {
    pub(crate) state: State,
    pub(crate) part: u8,
    pub(crate) of: u8,
    pub(crate) made: u64,
    /// None while it is counted.
    pub(crate) total: Option<u64>,
    pub(crate) eta_s: Option<u64>,
    pub(crate) elapsed_s: u64,
    pub(crate) reason: &'static str,
    pub(crate) cpu_limit: u8,
    pub(crate) workers: u64,
    pub(crate) part2: &'static str,
    pub(crate) line: String,
    pub(crate) exit_code: Option<i32>,
    pub(crate) error: Option<String>,
    pub(crate) updated_unix_ms: u64,
}

/// `s` as a JSON string, quotes included.
pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_opt<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| "null".to_owned(), |v| v.to_string())
}

impl Status {
    /// The JSON of the file: one line, UTF-8, no BOM.
    pub(crate) fn render(&self) -> String {
        format!(
            "{{\"v\":1,\"state\":{},\"part\":{},\"of\":{},\"made\":{},\"total\":{},\"eta_s\":{},\"elapsed_s\":{},\
             \"reason\":{},\"cpu_limit\":{},\"workers\":{},\"part2\":{},\"line\":{},\"exit_code\":{},\"error\":{},\
             \"updated_unix_ms\":{}}}\n",
            json_string(self.state.name()),
            self.part,
            self.of,
            self.made,
            json_opt(self.total),
            json_opt(self.eta_s),
            self.elapsed_s,
            json_string(self.reason),
            self.cpu_limit,
            self.workers,
            json_string(self.part2),
            json_string(&self.line),
            json_opt(self.exit_code),
            self.error.as_deref().map_or_else(|| "null".to_owned(), json_string),
            self.updated_unix_ms,
        )
    }
}

/// Writes `text` at `path`: to `<path>.tmp`, renamed over it when whole (the launcher reads
/// it while it is written; a rename refused while it reads is tried again).
pub(crate) fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = beside(path, ".tmp");
    std::fs::write(&tmp, text)?;
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(_) if tries < 5 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        }
    }
}

/// What the run keeps.
struct Run {
    status: PathBuf,
    cancel: PathBuf,
    began: Instant,
    p2_wait: Duration,
}

static RUN: OnceLock<Run> = OnceLock::new();
/// The end is being written.
static FLUSHING: AtomicBool = AtomicBool::new(false);
/// Someone is ending the run: the others wait to be ended with it.
static FINISHING: AtomicBool = AtomicBool::new(false);
/// The exit code once decided (`i32::MIN`: not yet).
static EXIT: AtomicI32 = AtomicI32::new(i32::MIN);
/// Why it failed, for the status file.
static ERROR_TEXT: Mutex<Option<String>> = Mutex::new(None);

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The status now.
fn snapshot(run: &Run) -> Status {
    let stage = crate::prep::stage();
    let parts = crate::prep::parts();
    let hooked = crate::prep::is_hooked();
    let exit = Some(EXIT.load(Ordering::Acquire)).filter(|&c| c != i32::MIN);
    let state = state_of(stage, FLUSHING.load(Ordering::Acquire), exit);
    let counted = !matches!(state, State::Booting | State::Between | State::Part2Counting);
    let (made, total) = if state == State::Between {
        (0, None)
    } else {
        let total = crate::splash::total_now();
        (crate::splash::made_now(), (counted && total > 0).then_some(total))
    };
    let eta_s = matches!(state, State::Part1 | State::Part2).then(crate::prep::eta_shown).flatten();
    let reason = if stage == Stage::Boot { "unknown" } else { reason_word(crate::prep::reason()) };
    let part = part_of(stage, parts);
    let line = match total {
        Some(total) => format!("prep: {} part {part} of {parts}: {made} of {total} made", state.name()),
        None => format!("prep: {} part {part} of {parts}: {made} made", state.name()),
    };
    Status {
        state,
        part,
        of: parts,
        made,
        total,
        eta_s,
        elapsed_s: run.began.elapsed().as_secs(),
        reason,
        cpu_limit: crate::prep::cpu_limit(),
        workers: crate::pipeline::workers_active() as u64,
        part2: part2_of(hooked, stage, parts),
        line,
        exit_code: exit,
        error: ERROR_TEXT.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        updated_unix_ms: now_unix_ms(),
    }
}

/// Writes the status file now.
fn write_status() {
    let Some(run) = RUN.get() else { return };
    let text = snapshot(run).render();
    if let Err(e) = write_atomic(&run.status, &text) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!(target: "larp_gpu::host", error = %e, path = %run.status.display(), "prep-only: the status file is not written"));
    }
}

/// Begins the mode (from `apps/larp`, before the title starts): the status file, and the thread
/// that writes it each second, saves the journal (`crate::prep::tick`; no splash screen does it
/// here), looks for the launcher's cancel and for a part that never comes.
pub fn start() {
    if !on() || RUN.get().is_some() {
        return;
    }
    let env = std::env::var_os("LARP_PREP_STATUS");
    let Some(status) = status_path(env.as_deref(), crate::pipeline::cache_dir().map(PathBuf::as_path)) else {
        tracing::warn!(target: "larp_gpu::host", "prep-only: no status file (no LARP_PREP_STATUS and no pipelines' folder)");
        return;
    };
    let cancel = beside(&status, ".cancel");
    // One left by an earlier run would end this one at once; one the launcher wrote while this
    // process started (a cancel asked at once) is kept, and ends it at the first look.
    let written = std::fs::metadata(&cancel).and_then(|m| m.modified()).ok();
    if stale_cancel(written, BEGAN_AT.get().copied()) {
        let _ = std::fs::remove_file(&cancel);
    }
    let p2_wait = parse_p2_wait(std::env::var("LARP_PREP_P2_WAIT_S").ok().as_deref());
    let data = std::env::var_os("LARP_DATA_DIR").map(|d| PathBuf::from(d).display().to_string()).unwrap_or_default();
    tracing::info!(
        target: "larp_gpu::host",
        "prep-only: on status={} cpu_limit={} data={data} part2_wait_s={}",
        status.display(),
        crate::prep::cpu_limit(),
        p2_wait.as_secs()
    );
    if RUN.set(Run { status, cancel, began: Instant::now(), p2_wait }).is_err() {
        return;
    }
    write_status();
    let spawned = std::thread::Builder::new().name("larp-prep-only".into()).spawn(|| {
        larp_tracy::thread_name("larp-prep-only");
        let Some(run) = RUN.get() else { return };
        let mut seen = (crate::prep::stage(), Instant::now());
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if FINISHING.load(Ordering::Acquire) {
                continue;
            }
            if run.cancel.exists() {
                tracing::info!(target: "larp_gpu::host", "prep-only: the launcher asked to stop");
                finish(CANCELLED);
            }
            let stage = crate::prep::stage();
            if stage != seen.0 {
                seen = (stage, Instant::now());
            }
            // No save to continue from: no press will come; once the first part's blobs are on
            // the disk (an exit other than 0 waits for them only some seconds), nothing is left.
            let cannot_begin = NO_SAVE.load(Ordering::Acquire) && crate::pipeline::blob_writes_queued() == 0;
            match overdue(stage, seen.1.elapsed(), run.p2_wait, cannot_begin) {
                Some(PART2_NEVER_BEGAN) if cannot_begin => {
                    tracing::info!(
                        target: "larp_gpu::host",
                        "prep-only: part 2 cannot begin (no save in this data copy: the start is never pressed); left to the first game waited_s={}",
                        seen.1.elapsed().as_secs()
                    );
                    fail(PART2_NEVER_BEGAN, "part 2 cannot begin: no save in this data copy");
                }
                Some(PART2_NEVER_BEGAN) => {
                    tracing::warn!(
                        target: "larp_gpu::host",
                        "prep-only: part 2 never began (start not pressed or phases not hooked) waited_s={}",
                        seen.1.elapsed().as_secs()
                    );
                    fail(PART2_NEVER_BEGAN, "part 2 never began");
                }
                Some(code) => {
                    tracing::warn!(target: "larp_gpu::host", "prep-only: the list of earlier runs was never counted waited_s={}", seen.1.elapsed().as_secs());
                    fail(code, "the list was never counted");
                }
                None => {}
            }
            crate::prep::tick();
            write_status();
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(target: "larp_gpu::host", error = %e, "prep-only: no thread for the status file");
    }
}

/// Ends the run with `code`, saying `why` in the status file.
pub fn fail(code: i32, why: &str) -> ! {
    *ERROR_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = Some(why.to_owned());
    finish(code)
}

/// Ends the run with `code`, once: what is made is written (the blobs still queued, the
/// list of the title's creations, the journal: in progress when cut short, on purpose, so the
/// next opening resumes), the status file says the end, and the process ends at once (the
/// title is not waited for). Never called with the preparation's lock held.
pub fn finish(code: i32) -> ! {
    if FINISHING.swap(true, Ordering::AcqRel) {
        // Another thread ends the run; this one is ended with it.
        loop {
            std::thread::park();
        }
    }
    FLUSHING.store(true, Ordering::Release);
    write_status();
    crate::pipeline::save_pipeline_cache();
    let limit = if code == DONE { FLUSH_DONE } else { FLUSH_CANCELLED };
    let began = Instant::now();
    let mut written = began;
    while crate::pipeline::blob_writes_queued() > 0 && began.elapsed() < limit {
        std::thread::sleep(Duration::from_millis(100));
        if written.elapsed() >= Duration::from_secs(1) {
            written = Instant::now();
            write_status();
        }
    }
    crate::prep::save_now();
    EXIT.store(code, Ordering::Release);
    write_status();
    let [part1, part2] = crate::prep::made_this_run();
    tracing::info!(
        target: "larp_gpu::host",
        "prep-only: done code={code} part1_made={part1} part2_made={part2} s={} blobs_not_written={}",
        RUN.get().map_or(0, |r| r.began.elapsed().as_secs()),
        crate::pipeline::blob_writes_queued()
    );
    terminate(code)
}

/// Ends the process with `code` now: no exit functions of the title's, as the console ends it.
fn terminate(code: i32) -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    #[cfg(windows)]
    // SAFETY: ends this process.
    unsafe {
        windows_sys::Win32::System::Threading::TerminateProcess(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            code as u32,
        );
    }
    std::process::exit(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prep::Event;

    /// A flat JSON object's values, enough to read back what [`Status::render`] writes.
    #[derive(Debug, Clone, PartialEq)]
    enum V {
        Str(String),
        Num(f64),
        Null,
    }

    fn parse_flat(text: &str) -> Option<std::collections::HashMap<String, V>> {
        let mut out = std::collections::HashMap::new();
        let mut chars = text.trim().chars().peekable();
        let string = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| -> Option<String> {
            if chars.next()? != '"' {
                return None;
            }
            let mut s = String::new();
            loop {
                match chars.next()? {
                    '"' => return Some(s),
                    '\\' => match chars.next()? {
                        'n' => s.push('\n'),
                        'r' => s.push('\r'),
                        't' => s.push('\t'),
                        'u' => {
                            let hex: String = (0..4).filter_map(|_| chars.next()).collect();
                            s.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                        }
                        c => s.push(c),
                    },
                    c => s.push(c),
                }
            }
        };
        if chars.next()? != '{' {
            return None;
        }
        loop {
            let key = string(&mut chars)?;
            if chars.next()? != ':' {
                return None;
            }
            let value = match *chars.peek()? {
                '"' => V::Str(string(&mut chars)?),
                'n' => {
                    let word: String = (0..4).filter_map(|_| chars.next()).collect();
                    (word == "null").then_some(V::Null)?
                }
                _ => {
                    let mut n = String::new();
                    while let Some(&c) = chars.peek() {
                        if c == ',' || c == '}' {
                            break;
                        }
                        n.push(c);
                        chars.next();
                    }
                    V::Num(n.parse().ok()?)
                }
            };
            out.insert(key, value);
            match chars.next()? {
                ',' => continue,
                '}' => return Some(out),
                _ => return None,
            }
        }
    }

    fn status() -> Status {
        Status {
            state: State::Part1,
            part: 1,
            of: 2,
            made: 31_250,
            total: Some(60_621),
            eta_s: Some(158),
            elapsed_s: 171,
            reason: "cold",
            cpu_limit: 80,
            workers: 12,
            part2: "pending",
            line: "prep: part 1 \"quoted\" C:\\cache\n".into(),
            exit_code: None,
            error: None,
            updated_unix_ms: 1_765_612_345_678,
        }
    }

    #[test]
    fn the_status_file_is_one_line_of_json_that_reads_back() {
        let text = status().render();
        assert_eq!(text.matches('\n').count(), 1, "{text}");
        assert!(text.ends_with("}\n"));
        assert!(!text.starts_with('\u{feff}'));
        let v = parse_flat(&text).expect("reads back");
        assert_eq!(v["v"], V::Num(1.0));
        assert_eq!(v["state"], V::Str("part1".into()));
        assert_eq!(v["made"], V::Num(31_250.0));
        assert_eq!(v["total"], V::Num(60_621.0));
        assert_eq!(v["eta_s"], V::Num(158.0));
        assert_eq!(v["cpu_limit"], V::Num(80.0));
        assert_eq!(v["part2"], V::Str("pending".into()));
        assert_eq!(v["line"], V::Str("prep: part 1 \"quoted\" C:\\cache\n".into()));
        assert_eq!(v["exit_code"], V::Null);
        assert_eq!(v["error"], V::Null);
        assert_eq!(v["updated_unix_ms"], V::Num(1_765_612_345_678.0));
        // Counting, and at the end.
        let mut s = status();
        s.state = State::Failed;
        s.total = None;
        s.eta_s = None;
        s.exit_code = Some(PART2_NEVER_BEGAN);
        s.error = Some("part 2 never began".into());
        let v = parse_flat(&s.render()).expect("reads back");
        assert_eq!(v["state"], V::Str("failed".into()));
        assert_eq!(v["total"], V::Null);
        assert_eq!(v["exit_code"], V::Num(4.0));
        assert_eq!(v["error"], V::Str("part 2 never began".into()));
        assert_eq!(json_string("\u{1}"), "\"\\u0001\"");
    }

    #[test]
    fn the_status_file_is_written_whole_and_replaced() {
        let dir = std::env::temp_dir().join(format!("larp-prep-only-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("status.json");
        write_atomic(&path, &status().render()).unwrap();
        let mut s = status();
        s.state = State::Done;
        s.exit_code = Some(DONE);
        write_atomic(&path, &s.render()).unwrap();
        let v = parse_flat(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["state"], V::Str("done".into()));
        assert_eq!(v["exit_code"], V::Num(0.0));
        assert!(!beside(&path, ".tmp").exists(), "no temporary file left");
        assert_eq!(beside(&path, ".cancel"), dir.join("status.json.cancel"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_status_file_has_its_place() {
        let dir = Path::new("C:/cache/pipelines");
        assert_eq!(status_path(None, Some(dir)), Some(dir.join("preparo-status.json")));
        assert_eq!(status_path(Some(std::ffi::OsStr::new("")), Some(dir)), Some(dir.join("preparo-status.json")));
        assert_eq!(status_path(Some(std::ffi::OsStr::new("D:/t/status.json")), Some(dir)), Some(PathBuf::from("D:/t/status.json")));
        assert_eq!(status_path(None, None), None);
    }

    #[test]
    fn a_cancel_asked_while_the_run_starts_is_kept() {
        let began = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        assert!(stale_cancel(Some(began - Duration::from_secs(5)), Some(began)), "an earlier run's");
        assert!(!stale_cancel(Some(began + Duration::from_millis(300)), Some(began)), "the launcher's, asked at once");
        assert!(stale_cancel(Some(began), None));
        assert!(stale_cancel(None, Some(began)));
    }

    #[test]
    fn the_mode_is_asked_with_one_only() {
        assert!(asked(Some("1")));
        assert!(asked(Some(" 1 ")));
        assert!(!asked(Some("0")));
        assert!(!asked(Some("yes")));
        assert!(!asked(None));
    }

    #[test]
    fn the_wait_for_part_two_reads_seconds() {
        assert_eq!(parse_p2_wait(None), Duration::from_secs(180));
        assert_eq!(parse_p2_wait(Some("240")), Duration::from_secs(240));
        assert_eq!(parse_p2_wait(Some(" 30 ")), Duration::from_secs(30));
        assert_eq!(parse_p2_wait(Some("0")), Duration::from_secs(180));
        assert_eq!(parse_p2_wait(Some("-5")), Duration::from_secs(180));
        assert_eq!(parse_p2_wait(Some("three")), Duration::from_secs(180));
    }

    /// The exit comes once everything is made, before the world loads, and only in the mode.
    #[test]
    fn the_run_leaves_when_the_opening_is_made() {
        let p2 = Stage::Part2 { counting: false };
        // Two parts: the hold released goes on to the second part; its phases made leave.
        assert_eq!(exit_for(true, Stage::Part1, Stage::Between, Event::HoldReleased), None);
        assert_eq!(exit_for(true, Stage::Between, Stage::Part2 { counting: true }, Event::PhasesBegin), None);
        assert_eq!(exit_for(true, p2, Stage::Handoff, Event::PhasesReleased), Some(DONE));
        // One part (a warm cache, or the phases not hooked): the hold released leaves.
        assert_eq!(exit_for(true, Stage::Part1, Stage::Handoff, Event::HoldReleased), Some(DONE));
        // Once only.
        assert_eq!(exit_for(true, Stage::Handoff, Stage::Handoff, Event::PhasesReleased), None);
        // The game shown all the same.
        assert_eq!(exit_for(true, Stage::Handoff, Stage::Playing, Event::GameFrame), Some(PLAYED));
        // A frame in the first part changes nothing.
        assert_eq!(exit_for(true, Stage::Between, Stage::Between, Event::GameFrame), None);
        // Outside the mode, never.
        assert_eq!(exit_for(false, Stage::Part1, Stage::Handoff, Event::HoldReleased), None);
        assert_eq!(exit_for(false, Stage::Handoff, Stage::Playing, Event::GameFrame), None);
        // With the stage machine: a cold opening leaves at the phases' end.
        let mut s = Stage::Boot;
        let mut left = None;
        for e in [Event::Listed(0), Event::HoldReleased, Event::PhasesBegin, Event::PhasesCounted(22_826), Event::PhasesReleased] {
            let before = s;
            s = crate::prep::next(s, e, 2);
            if let Some(code) = exit_for(true, before, s, e) {
                left = Some((code, e));
                break;
            }
        }
        assert_eq!(left, Some((DONE, Event::PhasesReleased)));
    }

    #[test]
    fn a_part_that_never_comes_ends_the_run() {
        let wait = Duration::from_secs(180);
        assert_eq!(overdue(Stage::Between, Duration::from_secs(179), wait, false), None);
        assert_eq!(overdue(Stage::Between, Duration::from_secs(180), wait, false), Some(PART2_NEVER_BEGAN));
        assert_eq!(overdue(Stage::Part1, Duration::from_secs(5000), wait, false), None, "a slow first part is waited for");
        assert_eq!(overdue(Stage::Part2 { counting: false }, Duration::from_secs(5000), wait, false), None);
        assert_eq!(overdue(Stage::Boot, Duration::from_secs(599), wait, false), None);
        assert_eq!(overdue(Stage::Boot, Duration::from_secs(600), wait, false), Some(ERROR));
        // No save in the data copy (no press will come): the second part is not waited for, but
        // only between the parts; the first part and a second one begun are never cut.
        assert_eq!(overdue(Stage::Between, Duration::ZERO, wait, true), Some(PART2_NEVER_BEGAN));
        assert_eq!(overdue(Stage::Part1, Duration::from_secs(1), wait, true), None);
        assert_eq!(overdue(Stage::Part2 { counting: true }, Duration::from_secs(1), wait, true), None);
        assert_eq!(overdue(Stage::Boot, Duration::from_secs(1), wait, true), None);
    }

    #[test]
    fn the_states_and_parts_the_launcher_sees() {
        assert_eq!(state_of(Stage::Boot, false, None), State::Booting);
        assert_eq!(state_of(Stage::Part1, false, None), State::Part1);
        assert_eq!(state_of(Stage::Between, false, None), State::Between);
        assert_eq!(state_of(Stage::Part2 { counting: true }, false, None), State::Part2Counting);
        assert_eq!(state_of(Stage::Part2 { counting: false }, false, None), State::Part2);
        assert_eq!(state_of(Stage::Handoff, false, None), State::Flushing);
        assert_eq!(state_of(Stage::Part1, true, None), State::Flushing);
        assert_eq!(state_of(Stage::Handoff, true, Some(DONE)), State::Done);
        assert_eq!(state_of(Stage::Part1, true, Some(CANCELLED)), State::Cancelled);
        assert_eq!(state_of(Stage::Between, true, Some(PART2_NEVER_BEGAN)), State::Failed);
        assert_eq!(part2_of(false, Stage::Part1, 1), "not_hooked");
        assert_eq!(part2_of(true, Stage::Boot, 1), "pending");
        assert_eq!(part2_of(true, Stage::Part1, 1), "not_needed");
        assert_eq!(part2_of(true, Stage::Part1, 2), "pending");
        assert_eq!(part2_of(true, Stage::Handoff, 2), "done");
        assert_eq!(part_of(Stage::Part1, 2), 1);
        assert_eq!(part_of(Stage::Between, 2), 2);
        assert_eq!(part_of(Stage::Handoff, 1), 1);
        assert_eq!(reason_word(Reason::NewBuild), "new_build");
        assert_eq!(reason_word(Reason::NewDriver), "new_driver");
    }
}
