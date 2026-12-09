//! Achievements: the title's own, read from its offline request to the
//! platform, and FAVELA's, counted here; written for the launcher and told
//! in the game by a notice of our own (`crate::menu::toast`).
//!
//! FAVELA (09/12/2026), our own code (GPL-3.0-or-later, as the rest of the
//! engine).
//!
//! - The title. When it earns an achievement it asks for a network token for
//!   `achievements.xboxlive.com/.../update`, with the achievement's id and
//!   `percentComplete` in the body. The token is still refused (nothing goes
//!   to the network); the body is read here: 100 or more is an unlock (the
//!   time of the first is kept, repeated bursts change nothing), less is
//!   progress. Each distinct body and each distinct game event goes to the
//!   log once, at INFO.
//! - FAVELA's (`favela.*`), chosen by the user: first steps (first match,
//!   1 h, 10 h played), technology (ray tracing on the RT cores, DLSS or
//!   frame generation, 30 real frames a second for 10 minutes running),
//!   explorer (the engine's menu; a community build and a report, told by
//!   the launcher, are listed with their ids), faithful (7 different days,
//!   10 manual saves).
//! - The launcher's contract (`X:\favela\launcher\docs\CONQUISTAS.md`): the
//!   whole state as JSON at `FAVELA_ACHIEVEMENTS_FILE`, written to a
//!   temporary file beside it and renamed over it, by one writer, only when
//!   it changed. Each entry may carry `progresso` (0 to 100), which the
//!   launcher's reader ignores until it shows it.
//! - The engine's own counters in `favela-motor-conquistas.json` beside it.
//! - Names. No official name, icon or text is part of the engine: an
//!   achievement with none is "Conquista #N" (its id). A local file the
//!   launcher may fill from the player's own account
//!   (`LARP_ACHIEVEMENT_NAMES`, id to title and description) is read if
//!   there.
//!
//! All of it runs on a thread of its own: the title's threads only copy the
//! request (at most 64 KB) and send it.

pub(crate) mod json;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use json::{Value, quote};

/// The most of a request's body or of a game event copied.
pub const MOST_COPIED: usize = 64 << 10;
/// Distinct contents logged at most; past it they are only counted.
const MOST_LOGGED: usize = 4096;
/// The launcher reads at most 500 entries.
const MOST_ENTRIES: usize = 500;
/// The launcher's limits, in UTF-16 units as C# counts them.
const MOST_TITLE: usize = 120;
const MOST_ABOUT: usize = 400;
/// The engine's counters are written at most this often while nothing else
/// changes.
const COUNTERS_EVERY: u64 = 60;

/// The variable the launcher sets: the contract's file.
pub const FILE_VARIABLE: &str = "FAVELA_ACHIEVEMENTS_FILE";
/// The optional names file (id to title and description).
pub const NAMES_VARIABLE: &str = "LARP_ACHIEVEMENT_NAMES";
/// The engine's counters, beside the contract's file.
const ENGINE_FILE: &str = "favela-motor-conquistas.json";
/// The prefix of the title's achievements in the contract.
const GAME: &str = "jogo.";

/// FAVELA's achievements: id, the i18n key's stem, the launcher's category.
pub(crate) const FAVELA: [(&str, &str, &str); 11] = [
    (FIRST_MATCH, "first_match", "historia"),
    (ONE_HOUR, "one_hour", "historia"),
    (TEN_HOURS, "ten_hours", "historia"),
    (RT_CORES, "rt_cores", "desafio"),
    (UPSCALED, "upscaled", "desafio"),
    (STEADY_30, "steady_30", "desafio"),
    (MENU, "menu", "exploracao"),
    (COMMUNITY_BUILD, "community_build", "exploracao"),
    (REPORT, "report", "exploracao"),
    (SEVEN_DAYS, "seven_days", "colecao"),
    (TEN_SAVES, "ten_saves", "colecao"),
];
pub const FIRST_MATCH: &str = "favela.primeira-partida";
pub const ONE_HOUR: &str = "favela.uma-hora";
pub const TEN_HOURS: &str = "favela.dez-horas";
pub const RT_CORES: &str = "favela.rt-cores";
pub const UPSCALED: &str = "favela.dlss-ou-quadros";
pub const STEADY_30: &str = "favela.30-quadros-10-min";
pub const MENU: &str = "favela.menu-do-motor";
/// Told by the launcher: the engine lists it, never unlocks it.
pub const COMMUNITY_BUILD: &str = "favela.build-da-comunidade";
/// Told by the launcher: the engine lists it, never unlocks it.
pub const REPORT: &str = "favela.relatorio";
pub const SEVEN_DAYS: &str = "favela.sete-dias";
pub const TEN_SAVES: &str = "favela.dez-saves";

/// Seconds of a run of 30 real frames or more for [`STEADY_30`].
const STEADY_SECONDS: u64 = 600;

/// One progress report of the title's: its id and how far, 0 to 100.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Update {
    pub(crate) id: String,
    pub(crate) percent: u8,
}

/// The achievements of a request's `body`: the members of its
/// `achievements` (or the body itself, if a list), each with an `id` and a
/// `percentComplete` (or `progress`), as a number or as text.
pub(crate) fn updates(body: &str) -> Vec<Update> {
    let Some(v) = json::parse(body) else { return Vec::new() };
    let list = match &v {
        Value::Arr(items) => items.as_slice(),
        v => match v.any(&["achievements", "Achievements"]) {
            Some(Value::Arr(items)) => items.as_slice(),
            _ => std::slice::from_ref(v),
        },
    };
    list.iter()
        .filter_map(|a| {
            let id = a.any(&["id", "Id", "achievementId"])?.as_text()?;
            let percent = a.any(&["percentComplete", "PercentComplete", "progress"])?.as_f64()?;
            (!id.trim().is_empty() && id.len() <= 100).then(|| Update { id: id.trim().to_owned(), percent: percent.clamp(0.0, 100.0) as u8 })
        })
        .collect()
}

/// Whether `url` is the platform's achievements service.
pub fn is_achievements(url: &str) -> bool {
    url.to_ascii_lowercase().contains("achievements.xboxlive.com")
}

/// One of the title's achievements as far as seen.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Game {
    pub(crate) percent: u8,
    /// When it was first reported done (UTC, RFC 3339).
    pub(crate) unlocked: Option<String>,
}

/// What a second of play saw.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Second {
    /// The game was shown and its frames went on.
    pub(crate) playing: bool,
    /// The title's frames in it.
    pub(crate) frames: u64,
    pub(crate) rt_cores: bool,
    pub(crate) upscaled: bool,
}

/// The achievements and the counters, as kept between runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct State {
    pub(crate) game: BTreeMap<String, Game>,
    /// FAVELA's unlocked: id to when.
    pub(crate) favela: BTreeMap<String, String>,
    pub(crate) seconds: u64,
    /// The local dates played on (YYYY-MM-DD).
    pub(crate) days: BTreeSet<String>,
    pub(crate) saves: u64,
    /// Seconds of 30 frames or more running (not kept).
    pub(crate) streak: u64,
}

impl State {
    /// Takes `u` in at `now`; the id if it was unlocked by it.
    pub(crate) fn apply(&mut self, u: &Update, now: &str) -> Option<String> {
        let entry = self.game.entry(u.id.clone()).or_default();
        if entry.unlocked.is_some() {
            return None;
        }
        entry.percent = entry.percent.max(u.percent.min(100));
        if u.percent >= 100 {
            entry.percent = 100;
            entry.unlocked = Some(now.to_owned());
            return Some(u.id.clone());
        }
        None
    }

    fn unlock(&mut self, id: &str, now: &str, new: &mut Vec<&'static str>) {
        if let Some(&(known, _, _)) = FAVELA.iter().find(|f| f.0 == id)
            && !self.favela.contains_key(known)
        {
            self.favela.insert(known.to_owned(), now.to_owned());
            new.push(known);
        }
    }

    /// Takes one second in, on `today` at `now`: FAVELA's achievements it
    /// unlocked.
    pub(crate) fn tick(&mut self, s: Second, today: &str, now: &str) -> Vec<&'static str> {
        let mut new = Vec::new();
        if !s.playing {
            return new;
        }
        self.seconds += 1;
        self.unlock(FIRST_MATCH, now, &mut new);
        if self.seconds >= 3600 {
            self.unlock(ONE_HOUR, now, &mut new);
        }
        if self.seconds >= 36_000 {
            self.unlock(TEN_HOURS, now, &mut new);
        }
        if !today.is_empty() {
            self.days.insert(today.to_owned());
        }
        if self.days.len() >= 7 {
            self.unlock(SEVEN_DAYS, now, &mut new);
        }
        if s.rt_cores {
            self.unlock(RT_CORES, now, &mut new);
        }
        if s.upscaled {
            self.unlock(UPSCALED, now, &mut new);
        }
        self.streak = if s.frames >= 30 { self.streak + 1 } else { 0 };
        if self.streak >= STEADY_SECONDS {
            self.unlock(STEADY_30, now, &mut new);
        }
        new
    }

    /// A note from the engine: FAVELA's achievements it unlocked.
    pub(crate) fn note(&mut self, note: Note, now: &str) -> Vec<&'static str> {
        let mut new = Vec::new();
        match note {
            Note::MenuOpened => self.unlock(MENU, now, &mut new),
            Note::ManualSave => {
                self.saves += 1;
                if self.saves >= 10 {
                    self.unlock(TEN_SAVES, now, &mut new);
                }
            }
        }
        new
    }

    /// The engine's file.
    pub(crate) fn to_engine(&self) -> String {
        let game: Vec<String> = self
            .game
            .iter()
            .map(|(id, g)| {
                let when = g.unlocked.as_deref().map_or("null".to_owned(), quote);
                format!("{}: {{\"progresso\": {}, \"desbloqueadaEm\": {when}}}", quote(id), g.percent)
            })
            .collect();
        let favela: Vec<String> = self.favela.iter().map(|(id, when)| format!("{}: {}", quote(id), quote(when))).collect();
        let days: Vec<String> = self.days.iter().map(|d| quote(d)).collect();
        format!(
            "{{\"versao\": 1, \"jogo\": {{{}}}, \"favela\": {{{}}}, \"segundos\": {}, \"dias\": [{}], \"saves\": {}}}\n",
            game.join(", "),
            favela.join(", "),
            self.seconds,
            days.join(", "),
            self.saves
        )
    }

    /// The engine's file read back; the default if it is not one.
    pub(crate) fn from_engine(text: &str) -> State {
        let Some(v) = json::parse(text).filter(|v| v.get("versao").and_then(Value::as_f64) == Some(1.0)) else {
            return State::default();
        };
        let mut s = State::default();
        if let Some(Value::Obj(game)) = v.get("jogo") {
            for (id, g) in game {
                let percent = g.get("progresso").and_then(Value::as_f64).unwrap_or(0.0).clamp(0.0, 100.0) as u8;
                let unlocked = g.get("desbloqueadaEm").and_then(Value::as_str).map(str::to_owned);
                s.game.insert(id.clone(), Game { percent, unlocked });
            }
        }
        if let Some(Value::Obj(favela)) = v.get("favela") {
            for (id, when) in favela {
                if let (Some(&(known, _, _)), Some(when)) = (FAVELA.iter().find(|f| f.0 == id), when.as_str()) {
                    s.favela.insert(known.to_owned(), when.to_owned());
                }
            }
        }
        s.seconds = v.get("segundos").and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as u64;
        if let Some(Value::Arr(days)) = v.get("dias") {
            s.days = days.iter().filter_map(Value::as_str).map(str::to_owned).collect();
        }
        s.saves = v.get("saves").and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as u64;
        s
    }

    /// The launcher's file: FAVELA's achievements, then the title's seen or
    /// named, each with a title (its name, else "Conquista #N").
    pub(crate) fn contract(&self, names: &Names, text: &dyn Fn(&str) -> String) -> String {
        let mut entries = Vec::new();
        for (id, stem, category) in FAVELA {
            let title = text(&format!("achievement.{stem}.title"));
            let about = text(&format!("achievement.{stem}.about"));
            let when = self.favela.get(id).map(String::as_str);
            entries.push(entry(id, Some(title.as_str()), Some(about.as_str()), Some(category), false, when, None));
        }
        let mut ids: BTreeSet<&str> = self.game.keys().map(String::as_str).collect();
        ids.extend(names.0.keys().map(String::as_str));
        for raw in sorted_ids(ids) {
            if entries.len() >= MOST_ENTRIES {
                break;
            }
            let game = self.game.get(raw);
            let named = names.0.get(raw);
            let fallback = format!("{} #{raw}", text("achievement.game.title"));
            let title = named.and_then(|n| n.title.clone()).unwrap_or(fallback);
            let about = named.and_then(|n| n.about.clone());
            let secret = named.is_some_and(|n| n.secret);
            let when = game.and_then(|g| g.unlocked.as_deref());
            // A secret one not unlocked shows no name.
            let (title, about) = if secret && when.is_none() { (None, None) } else { (Some(title), about) };
            let percent = game.map(|g| g.percent);
            entries.push(entry(&format!("{GAME}{raw}"), title.as_deref(), about.as_deref(), None, secret, when, percent));
        }
        format!("{{\n  \"versao\": 1,\n  \"conquistas\": [\n    {}\n  ]\n}}\n", entries.join(",\n    "))
    }
}

/// Ids in the order a person reads them: numbers by their value, then the
/// rest by their text.
fn sorted_ids<'a>(ids: BTreeSet<&'a str>) -> Vec<&'a str> {
    let mut ids: Vec<&str> = ids.into_iter().collect();
    ids.sort_by_key(|id| (id.parse::<u64>().map_or(u64::MAX, |n| n), *id));
    ids
}

/// `text` cut to `most` UTF-16 units, as C# counts a string's length.
fn cut(text: &str, most: usize) -> String {
    let mut units = 0;
    text.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= most
        })
        .collect()
}

fn entry(
    id: &str,
    title: Option<&str>,
    about: Option<&str>,
    category: Option<&str>,
    secret: bool,
    when: Option<&str>,
    percent: Option<u8>,
) -> String {
    let opt = |s: Option<String>| s.map_or("null".to_owned(), |s| quote(&s));
    let mut out = format!(
        "{{\"id\": {}, \"titulo\": {}, \"descricao\": {}, \"secreta\": {secret}, \"desbloqueadaEm\": {}",
        quote(id),
        opt(title.map(|t| cut(t, MOST_TITLE))),
        opt(about.map(|a| cut(a, MOST_ABOUT))),
        opt(when.map(str::to_owned)),
    );
    if let Some(category) = category {
        out.push_str(&format!(", \"categoria\": {}", quote(category)));
    }
    if let Some(percent) = percent {
        out.push_str(&format!(", \"progresso\": {percent}"));
    }
    out.push('}');
    out
}

/// A name the player's own names file gives.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Name {
    pub(crate) title: Option<String>,
    pub(crate) about: Option<String>,
    pub(crate) secret: bool,
}

/// The names file: the title's raw id to its name.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Names(pub(crate) BTreeMap<String, Name>);

impl Names {
    /// Either `{"<id>": {"titulo", "descricao", "secreta"}}` or the
    /// contract's shape, `{"conquistas": [{"id", ...}]}`; ids with or without
    /// the `jogo.` prefix, English keys too.
    pub(crate) fn parse(text: &str) -> Names {
        let Some(v) = json::parse(text) else { return Names::default() };
        let one = |v: &Value| Name {
            title: v.any(&["titulo", "title", "name"]).and_then(Value::as_str).map(str::to_owned),
            about: v.any(&["descricao", "description"]).and_then(Value::as_str).map(str::to_owned),
            secret: v.any(&["secreta", "secret"]).and_then(Value::as_bool).unwrap_or(false),
        };
        let raw = |id: &str| id.strip_prefix(GAME).unwrap_or(id).trim().to_owned();
        let mut names = BTreeMap::new();
        match v.get("conquistas") {
            Some(Value::Arr(items)) => {
                for item in items {
                    if let Some(id) = item.get("id").and_then(Value::as_text) {
                        names.insert(raw(&id), one(item));
                    }
                }
            }
            _ => {
                if let Value::Obj(members) = &v {
                    for (id, item) in members {
                        if matches!(item, Value::Obj(_)) && !id.starts_with("favela.") {
                            names.insert(raw(id), one(item));
                        }
                    }
                }
            }
        }
        names.retain(|id, _| !id.is_empty() && id.len() <= 100);
        Names(names)
    }

    /// The title an unlocked `raw` id is told by.
    fn title_of(&self, raw: &str, text: &dyn Fn(&str) -> String) -> String {
        self.0.get(raw).and_then(|n| n.title.clone()).unwrap_or_else(|| format!("{} #{raw}", text("achievement.game.title")))
    }
}

/// What the engine tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// The engine's menu was opened.
    MenuOpened,
    /// The player saved by hand (no caller yet: the saves' module is not
    /// this change's).
    ManualSave,
}

/// Days since 1970-01-01 to a civil date (proleptic Gregorian).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `seconds` since 1970 as UTC RFC 3339, e.g. `2026-12-09T18:14:00Z`.
pub(crate) fn rfc3339(seconds: u64) -> String {
    let (y, m, d) = civil((seconds / 86_400) as i64);
    let s = seconds % 86_400;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

fn now() -> String {
    rfc3339(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

/// Today's local date (the player's days), else the UTC one.
fn today() -> String {
    #[cfg(windows)]
    {
        // SAFETY: fills the structure given.
        let t = unsafe {
            let mut t = std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>();
            windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
            t
        };
        if t.wYear != 0 {
            return format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay);
        }
    }
    now()[..10].to_owned()
}

/// Writes `text` to a file beside `path`, then renames it over `path`.
pub(crate) fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(name);
    let written = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// What the worker is sent.
enum Msg {
    Request(Vec<u8>),
    Event(Vec<u8>),
    Note(Note),
    Second(Second),
}

static SENDER: OnceLock<Mutex<Sender<Msg>>> = OnceLock::new();

/// The worker's sender, started on first use.
fn send(msg: Msg) {
    let sender = SENDER.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("favela-achievements".into()).spawn(move || work(rx));
        Mutex::new(tx)
    });
    let _ = sender.lock().unwrap_or_else(|e| e.into_inner()).send(msg);
}

/// The title asked for a token for `url` with `body`: an achievements
/// request is copied (at most [`MOST_COPIED`]) and read on the worker.
pub fn title_request(url: &str, body: &[u8]) {
    if is_achievements(url) {
        send(Msg::Request(body[..body.len().min(MOST_COPIED)].to_vec()));
    }
}

/// The title wrote a game event: its name, dimensions and measurements,
/// copied (at most [`MOST_COPIED`] in all) and logged once on the worker.
pub fn title_event(name: &str, dimensions: &str, measurements: &str) {
    let mut text = format!("{name} dimensions={dimensions} measurements={measurements}");
    if text.len() > MOST_COPIED {
        let mut end = MOST_COPIED;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    send(Msg::Event(text.into_bytes()));
}

/// The engine tells `note`.
pub fn note(note: Note) {
    send(Msg::Note(note));
}

/// Starts the seconds of play, once: from when the title has its input.
pub(crate) fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    let _ = std::thread::Builder::new().name("favela-achievements-clock".into()).spawn(|| {
        let mut frames = crate::frame::current();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = crate::frame::current();
            let made = now.saturating_sub(frames);
            frames = now;
            let playing = made > 0 && !crate::splash::covering();
            let upscaled = crate::dlss::on() || crate::dlssfg::running().is_some();
            send(Msg::Second(Second { playing, frames: made, rt_cores: crate::rt::asked(), upscaled }));
        }
    });
}

fn text_of(key: &str) -> String {
    larp_core::i18n::text(key).to_owned()
}

/// The worker: reads, logs, keeps the state and writes the files.
fn work(rx: Receiver<Msg>) {
    let contract = std::env::var_os(FILE_VARIABLE).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
    let engine = contract.as_ref().map(|c| c.with_file_name(ENGINE_FILE));
    let names_path = std::env::var_os(NAMES_VARIABLE).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
    let mut state = engine.as_deref().and_then(|e| std::fs::read_to_string(e).ok()).map_or_else(State::default, |t| State::from_engine(&t));
    let mut names = Names::default();
    let mut names_seen: Option<SystemTime> = None;
    let mut logged: HashSet<[u8; 32]> = HashSet::new();
    let mut unlogged = 0u64;
    let mut told_unlogged = 0u64;
    let mut written_contract = String::new();
    let mut written_seconds = state.seconds;
    tracing::info!(
        file = contract.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
        names = names_path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
        unlocked = state.favela.len() + state.game.values().filter(|g| g.unlocked.is_some()).count(),
        "achievements: kept here ({FILE_VARIABLE}; {NAMES_VARIABLE}: names, optional)"
    );
    while let Ok(first) = rx.recv() {
        let mut unlocked: Vec<String> = Vec::new();
        let mut changed = false;
        for msg in std::iter::once(first).chain(std::iter::from_fn(|| rx.try_recv().ok())) {
            match msg {
                Msg::Request(body) => {
                    log_once(&mut logged, &mut unlogged, &body, "achievements: the title's request (offline: the token stays refused)");
                    let text = String::from_utf8_lossy(&body);
                    let now = now();
                    for u in updates(&text) {
                        let before = state.game.get(&u.id).cloned();
                        if let Some(id) = state.apply(&u, &now) {
                            unlocked.push(names.title_of(&id, &text_of));
                            tracing::info!(id, at = now, "achievements: the title's unlocked");
                        }
                        changed |= before.as_ref() != state.game.get(&u.id);
                    }
                }
                Msg::Event(event) => {
                    log_once(&mut logged, &mut unlogged, &event, "achievements: a game event (dropped, as before)");
                }
                Msg::Note(note) => {
                    let new = state.note(note, &now());
                    changed |= !new.is_empty() || note == Note::ManualSave;
                    unlocked.extend(new.into_iter().map(|id| favela_title(id)));
                }
                Msg::Second(second) => {
                    let new = state.tick(second, &today(), &now());
                    changed |= !new.is_empty();
                    unlocked.extend(new.into_iter().map(|id| favela_title(id)));
                }
            }
        }
        // The names file, read again when it changes.
        if let Some(path) = &names_path {
            let seen = std::fs::metadata(path).and_then(|m| m.modified()).ok();
            if seen != names_seen {
                names_seen = seen;
                names = std::fs::read_to_string(path).map_or_else(|_| Names::default(), |t| Names::parse(&t));
                tracing::info!(named = names.0.len(), "achievements: names read");
            }
        }
        for title in &unlocked {
            crate::menu::toast::push(title.clone());
        }
        if unlogged > 0 && unlogged.is_power_of_two() && std::mem::replace(&mut told_unlogged, unlogged) != unlogged {
            tracing::info!(unlogged, "achievements: more distinct contents than logged");
        }
        let counters_due = state.seconds >= written_seconds + COUNTERS_EVERY;
        if let (Some(contract), Some(engine)) = (&contract, &engine)
            && (changed || counters_due || written_contract.is_empty())
        {
            let rendered = state.contract(&names, &text_of);
            if rendered != written_contract {
                match write_atomically(contract, &rendered) {
                    Ok(()) => written_contract = rendered,
                    Err(e) => tracing::warn!(error = %e, "achievements: the launcher's file not written"),
                }
            }
            if changed || counters_due {
                match write_atomically(engine, &state.to_engine()) {
                    Ok(()) => written_seconds = state.seconds,
                    Err(e) => tracing::warn!(error = %e, "achievements: the engine's counters not written"),
                }
            }
        }
    }
}

/// Logs `bytes` once a run, at INFO (as text), the first [`MOST_LOGGED`]
/// distinct ones; past them only counted.
fn log_once(logged: &mut HashSet<[u8; 32]>, unlogged: &mut u64, bytes: &[u8], what: &str) {
    if logged.len() >= MOST_LOGGED {
        *unlogged += 1;
        return;
    }
    if logged.insert(*blake3::hash(bytes).as_bytes()) {
        tracing::info!(content = %String::from_utf8_lossy(bytes), "{what}");
    }
}

fn favela_title(id: &str) -> String {
    FAVELA.iter().find(|f| f.0 == id).map_or_else(|| id.to_owned(), |(_, stem, _)| text_of(&format!("achievement.{stem}.title")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-09T18:14:00Z";
    const LATER: &str = "2026-12-10T08:00:00Z";

    fn plain(key: &str) -> String {
        key.to_owned()
    }

    #[test]
    fn the_titles_request_is_read_with_numbers_as_text_or_not() {
        let body = r#"{"action":"progressUpdate","serviceConfigId":"00000000-0000-0000-0000-00007952987a","titleId":2035458170,
            "userId":"0","achievements":[{"id":"12","percentComplete":"100"},{"id":7,"percentComplete":40},{"percentComplete":"5"}]}"#;
        assert_eq!(updates(body), vec![Update { id: "12".into(), percent: 100 }, Update { id: "7".into(), percent: 40 }]);
        assert_eq!(updates(r#"[{"id":"3","percentComplete":"250"}]"#), vec![Update { id: "3".into(), percent: 100 }]);
        assert!(updates("not json").is_empty() && updates("{}").is_empty());
        assert!(is_achievements("https://achievements.xboxlive.com/users/xuid(0)/achievements/00000000-0000-0000-0000-00007952987a/update"));
        assert!(!is_achievements("https://userpresence.xboxlive.com/x"));
    }

    #[test]
    fn a_hundred_unlocks_once_and_keeps_the_first_time() {
        let mut s = State::default();
        assert_eq!(s.apply(&Update { id: "1".into(), percent: 40 }, NOW), None);
        assert_eq!(s.game["1"], Game { percent: 40, unlocked: None });
        // Progress never goes back.
        assert_eq!(s.apply(&Update { id: "1".into(), percent: 10 }, NOW), None);
        assert_eq!(s.game["1"].percent, 40);
        assert_eq!(s.apply(&Update { id: "1".into(), percent: 100 }, NOW), Some("1".into()));
        // A burst of the same: nothing new, the first time kept.
        for _ in 0..5 {
            assert_eq!(s.apply(&Update { id: "1".into(), percent: 100 }, LATER), None);
        }
        assert_eq!(s.game["1"], Game { percent: 100, unlocked: Some(NOW.into()) });
    }

    fn second(frames: u64) -> Second {
        Second { playing: true, frames, rt_cores: false, upscaled: false }
    }

    #[test]
    fn favelas_first_steps_and_hours_count_only_play() {
        let mut s = State::default();
        assert!(s.tick(Second { playing: false, ..second(60) }, "2026-12-09", NOW).is_empty());
        assert_eq!(s.seconds, 0);
        assert_eq!(s.tick(second(60), "2026-12-09", NOW), vec![FIRST_MATCH]);
        let mut all = Vec::new();
        for _ in 1..36_000 {
            all.extend(s.tick(second(10), "2026-12-09", NOW));
        }
        assert_eq!(all, vec![ONE_HOUR, TEN_HOURS]);
        assert_eq!(s.favela.len(), 3);
    }

    #[test]
    fn thirty_frames_for_ten_minutes_running() {
        let mut s = State::default();
        for _ in 0..599 {
            s.tick(second(31), "d", NOW);
        }
        // One slow second starts it again.
        s.tick(second(29), "d", NOW);
        let mut got = Vec::new();
        for _ in 0..600 {
            got.extend(s.tick(second(30), "d", NOW));
        }
        assert_eq!(got, vec![STEADY_30]);
    }

    #[test]
    fn seven_days_technology_menu_and_saves() {
        let mut s = State::default();
        let mut got = Vec::new();
        for day in 1..=7 {
            got.extend(s.tick(second(1), &format!("2026-12-{day:02}"), NOW));
        }
        assert!(got.contains(&SEVEN_DAYS));
        assert_eq!(s.tick(Second { rt_cores: true, upscaled: true, ..second(1) }, "x", NOW), vec![RT_CORES, UPSCALED]);
        assert_eq!(s.note(Note::MenuOpened, NOW), vec![MENU]);
        assert!(s.note(Note::MenuOpened, LATER).is_empty());
        let saves: Vec<_> = (0..10).flat_map(|_| s.note(Note::ManualSave, NOW)).collect();
        assert_eq!(saves, vec![TEN_SAVES]);
    }

    #[test]
    fn the_engines_file_reads_back_the_same() {
        let mut s = State::default();
        s.apply(&Update { id: "4".into(), percent: 100 }, NOW);
        s.apply(&Update { id: "x\"y".into(), percent: 20 }, NOW);
        s.tick(second(60), "2026-12-09", NOW);
        s.note(Note::ManualSave, NOW);
        let back = State::from_engine(&s.to_engine());
        assert_eq!(back, State { streak: 0, ..s });
        assert_eq!(State::from_engine("{\"versao\": 2}"), State::default());
        assert_eq!(State::from_engine("lixo"), State::default());
    }

    #[test]
    fn the_launchers_file_follows_its_contract() {
        let mut s = State::default();
        s.apply(&Update { id: "12".into(), percent: 100 }, NOW);
        s.apply(&Update { id: "3".into(), percent: 55 }, NOW);
        s.note(Note::MenuOpened, NOW);
        let names = Names::parse(r#"{"12": {"titulo": "Nome da conta"}, "40": {"titulo": "Oculta", "secreta": true}}"#);
        let text = s.contract(&names, &plain);
        let v = json::parse(&text).expect("JSON");
        assert_eq!(v.get("versao").and_then(Value::as_f64), Some(1.0));
        let Some(Value::Arr(items)) = v.get("conquistas") else { panic!("{text}") };
        assert_eq!(items.len(), FAVELA.len() + 3);
        let by = |id: &str| items.iter().find(|i| i.get("id").and_then(Value::as_str) == Some(id)).unwrap();
        // Unlocked ones always carry a title; numbers in order; progress kept.
        assert_eq!(by("jogo.12").get("titulo").and_then(Value::as_str), Some("Nome da conta"));
        assert_eq!(by("jogo.12").get("desbloqueadaEm").and_then(Value::as_str), Some(NOW));
        assert_eq!(by("jogo.3").get("titulo").and_then(Value::as_str), Some("achievement.game.title #3"));
        assert_eq!(by("jogo.3").get("progresso").and_then(Value::as_f64), Some(55.0));
        assert_eq!(by("jogo.3").get("desbloqueadaEm"), Some(&Value::Null));
        assert_eq!(by("jogo.40").get("titulo"), Some(&Value::Null), "a secret one locked shows no name");
        assert_eq!(by(MENU).get("categoria").and_then(Value::as_str), Some("exploracao"));
        assert!(by(MENU).get("desbloqueadaEm").and_then(Value::as_str).is_some());
        assert_eq!(by(COMMUNITY_BUILD).get("desbloqueadaEm"), Some(&Value::Null));
        let ids: Vec<_> = items.iter().filter_map(|i| i.get("id").and_then(Value::as_str)).collect();
        let game: Vec<_> = ids.iter().filter(|i| i.starts_with("jogo.")).copied().collect();
        assert_eq!(game, vec!["jogo.3", "jogo.12", "jogo.40"]);
        // Every id distinct and at most 128 long, as the launcher checks.
        assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len());
        assert!(ids.iter().all(|i| !i.is_empty() && i.len() <= 128));
    }

    #[test]
    fn long_names_are_cut_as_the_launcher_counts() {
        let long = "é".repeat(200);
        assert_eq!(cut(&long, MOST_TITLE).chars().count(), 120);
        assert_eq!(cut(&"😀".repeat(100), MOST_TITLE).chars().count(), 60);
        assert_eq!(cut("curto", MOST_TITLE), "curto");
    }

    #[test]
    fn the_names_file_takes_both_shapes() {
        let a = Names::parse(r#"{"jogo.5": {"title": "Five", "description": "d"}, "favela.menu-do-motor": {"titulo": "x"}}"#);
        assert_eq!(a.0.get("5"), Some(&Name { title: Some("Five".into()), about: Some("d".into()), secret: false }));
        assert_eq!(a.0.len(), 1, "FAVELA's own are not renamed");
        let b = Names::parse(r#"{"versao": 1, "conquistas": [{"id": 9, "titulo": "Nove", "secreta": true}]}"#);
        assert_eq!(b.0.get("9"), Some(&Name { title: Some("Nove".into()), about: None, secret: true }));
        assert_eq!(Names::parse("lixo"), Names::default());
    }

    #[test]
    fn dates_are_utc_rfc_3339() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_796_840_040), "2026-12-09T18:14:00Z");
    }

    #[test]
    fn a_file_is_replaced_whole() {
        let dir = std::env::temp_dir().join(format!("favela-conquistas-teste-{}", std::process::id()));
        let file = dir.join("sub").join("estado-jogo.json");
        write_atomically(&file, "um").unwrap();
        write_atomically(&file, "dois").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "dois");
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "no temporary file left");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
