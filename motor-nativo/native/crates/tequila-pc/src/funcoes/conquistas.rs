//! Achievements: the title's own, read from its offline request to the
//! platform, and FAVELA's, counted here; written for the launcher and told
//! in the game by a notice of our own (`panels::trophy`).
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
//! - The platinum ([`PLATINUM`], 22/12), FAVELA's too: once, when every one
//!   of the title's is unlocked. Which those are is known ([`GAME_KNOWN`]),
//!   with what this PC has seen or named besides, so a list that is short
//!   gives none. It is its own: in no count, with no points, never on the
//!   platform's account. Once had it stays, whatever the title adds later.
//! - The launcher's contract (`docs/CONQUISTAS.md`, in the launcher): the
//!   whole state as JSON at `FAVELA_ACHIEVEMENTS_FILE`, written to a
//!   temporary file beside it and renamed over it, by one writer, only when
//!   it changed. Each entry may carry `progresso` (0 to 100), which the
//!   launcher's reader ignores until it shows it.
//!   An unlocked one says whether its notice was shown here (`avisada`): the
//!   launcher tells the others once the game is closed.
//! - The engine's own counters in `favela-motor-conquistas.json` beside it
//!   ([`keep`]), and the launcher's history there (`historico.json`), read
//!   only: what it unlocked itself or brought back from a cloud copy.
//! - A loaded save ([`Coming`], 20/12). Once in the world the title reports
//!   again, one a second, every achievement that save has. Those not known
//!   here (a save from another engine, a new PC) are written at once with
//!   `importada`, and told by one notice at the end, not by one each. The
//!   time they were unlocked is not in the save: `desbloqueadaEm` is when
//!   they came in, and a real time known later takes its place.
//! - Names. No official name, icon or text is part of the engine: an
//!   achievement with none is "Conquista #N" (its id). A local file the
//!   launcher may fill from the player's own account
//!   (`LARP_ACHIEVEMENT_NAMES`, id to title and description) is read if
//!   there; beside it the points (`pontos.json`) and the pictures
//!   (`icones/<id>.png`) the notice shows.
//! - Examples. `FAVELA_ACHIEVEMENT_NOTICE_TEST=3,favela.uma-hora` shows those
//!   notices when the game starts, marked as examples; with the game open,
//!   writing the ids to `aviso-teste.txt` beside the contract's file does it
//!   at once. Nothing is unlocked or written.
//!
//! All of it runs on a thread of its own: the title's threads only copy the
//! request (at most 1 MB) and send it.
//!
//! In this renderer the engine's own counter tells of each one ([`contou`]),
//! not a request to the network; names, points and secrets the player's files
//! lack are the ones of its own texts.

mod keep;

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::json::{self, Value, quote};
use keep::{Keeper, Mark, write_atomically};

/// A notice to show, as the worker makes it ([`mostra`] puts it on the picture).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Notice {
    /// The contract's id, or [`FROM_SAVE`]'s.
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) about: String,
    pub(crate) points: Option<u32>,
    /// The folder of the pictures and the picture's name in it.
    pub(crate) folder: Option<PathBuf>,
    pub(crate) picture: String,
    pub(crate) example: bool,
}

/// The most of a game event copied.
pub const MOST_COPIED: usize = 64 << 10;
/// The most of a request's body copied: cut, none of its achievements would
/// count (it was 64 KB; every achievement at once is about 8 KB).
pub const MOST_REQUEST: usize = 1 << 20;
/// Examples shown at most at once.
const MOST_EXAMPLES: usize = 10;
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
/// The launcher's history, beside it too.
const HISTORY_FILE: &str = "historico.json";
/// The title's points (id to number) and the folder of its pictures, beside
/// the names file.
const POINTS_FILE: &str = "pontos.json";
const PICTURES_FOLDER: &str = "icones";
/// The examples' variable and file (see the module's text).
pub const EXAMPLE_VARIABLE: &str = "FAVELA_ACHIEVEMENT_NOTICE_TEST";
const EXAMPLE_FILE: &str = "aviso-teste.txt";
/// The prefix of the title's achievements in the contract.
const GAME: &str = "jogo.";
/// The prefix of a notice's id that tells what a save brought: not an
/// achievement's, never in the contract.
const FROM_SAVE: &str = "importadas:";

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

/// Those the launcher may unlock by itself, with the game closed: the first
/// to have them tells it.
const LAUNCHERS: [&str; 3] = [COMMUNITY_BUILD, REPORT, PLATINUM];
/// The platinum: every one of the title's unlocked. In no list of FAVELA's.
pub const PLATINUM: &str = "favela.platina";
/// The numbers of the title's achievements, as the platform's service lists
/// them (read 22/12/2026: 54, 1000 points in all). Numbers alone, no name:
/// with them the total is known without an account, and a catalogue cut short
/// gives no platinum. Later ones are known when the title reports them or the
/// names file has them.
const GAME_KNOWN: std::ops::RangeInclusive<u32> = 1..=54;
/// The number the title has for its own "all of them", without points: not one
/// of those to unlock.
const GAME_ALL: &str = "1000";

/// Seconds of a run of 30 real frames or more for [`STEADY_30`].
const STEADY_SECONDS: u64 = 600;
/// The seconds its average is taken over.
const STEADY_OVER: usize = 10;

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
    /// It came with a save: `unlocked` is when it came in, not when it was
    /// earned.
    pub(crate) imported: bool,
}

impl Game {
    /// `self` and `other`, the same achievement known by two: the further; a
    /// time it was earned before one it came in, then the first.
    fn and(&self, other: &Game) -> Game {
        let (unlocked, imported) = match (&self.unlocked, &other.unlocked) {
            (Some(a), Some(b)) => {
                let of = if (other.imported, b) < (self.imported, a) { other } else { self };
                (of.unlocked.clone(), of.imported)
            }
            (Some(a), None) => (Some(a.clone()), self.imported),
            (None, b) => (b.clone(), b.is_some() && other.imported),
        };
        Game { percent: self.percent.max(other.percent), unlocked, imported }
    }
}

/// An unlocked one of the launcher's history.
#[derive(Clone, Debug, PartialEq)]
struct Known {
    /// The contract's id.
    id: String,
    when: String,
    imported: bool,
}

/// The seconds since 1970 of `when` (RFC 3339, with `Z` or an offset).
fn seconds_of(when: &str) -> Option<i64> {
    let number = |from: usize, to: usize| when.get(from..to)?.parse::<i64>().ok();
    let marks = when.get(4..5)? == "-" && when.get(7..8)? == "-" && when.get(13..14)? == ":" && when.get(16..17)? == ":";
    let (y, m, d) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    if !marks || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // (The days before a civil date, as [`civil`] the other way.)
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let zone = when.get(19..)?.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let away = match zone.as_bytes() {
        b"Z" | b"z" => 0,
        [sign @ (b'+' | b'-'), ..] => {
            let of = |r: std::ops::Range<usize>| zone.get(r)?.parse::<i64>().ok();
            (of(1..3)? * 3600 + of(4..6)? * 60) * if *sign == b'-' { -1 } else { 1 }
        }
        _ => return None,
    };
    Some(days * 86_400 + number(11, 13)? * 3600 + number(14, 16)? * 60 + number(17, 19)? - away)
}

/// Whether `when`, as the history writes it, is surely before `ours` (RFC
/// 3339, `Z`): only one in UTC is compared.
fn before(when: &str, ours: &str) -> bool {
    let utc = when.ends_with('Z') || when.ends_with("+00:00");
    utc && when.get(..19).zip(ours.get(..19)).is_some_and(|(a, b)| a < b)
}

/// From a save being read to the title telling how far that save is.
const READ_TO_TOLD: Duration = Duration::from_secs(120);
/// From that to its first achievement: 8 to 37 s in 218 runs' logs.
const TOLD_TO_FIRST: Duration = Duration::from_secs(90);
/// From one to the next: 14.2 s at most in those logs. Longer, it is over.
const BETWEEN_TWO: Duration = Duration::from_secs(20);
/// The event by which the title tells how far the loaded save is.
const HOW_FAR: &[u8] = b"HERO_STAT_1 ";

/// The achievements a loaded save brings, from when the title tells how far
/// it is until no more come.
#[derive(Debug)]
struct Coming {
    /// Over when nothing came until then.
    until: Instant,
    /// Reported not done yet in this: done later in it, it was earned now.
    partial: BTreeSet<String>,
    /// One that was already known came too: this save is not new here.
    known: bool,
    /// Those that came done and were not known.
    new: Vec<String>,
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
    /// The platinum, once had: when the last of the title's was unlocked.
    pub(crate) platinum: Option<Game>,
    pub(crate) seconds: u64,
    /// The local dates played on (YYYY-MM-DD).
    pub(crate) days: BTreeSet<String>,
    pub(crate) saves: u64,
    /// The contract's ids of those unlocked whose notice was shown.
    pub(crate) told: BTreeSet<String>,
    /// Seconds of 30 frames or more running (not kept).
    pub(crate) streak: u64,
    /// The frames of the last seconds of that run (not kept).
    pub(crate) last_frames: VecDeque<u64>,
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

    /// Whether the contract's `id` is unlocked, one of FAVELA's.
    fn has(&self, id: &str) -> bool {
        if id == PLATINUM { self.platinum.is_some() } else { self.favela.contains_key(id) }
    }

    /// The platinum, if every one of the title's is unlocked: those known to
    /// be ([`GAME_KNOWN`]), seen here or named. It is had when the last one
    /// was; if that one's real time is not known (it came with a save), the
    /// platinum's is not either.
    fn all_done(&self, names: &Names) -> Option<Game> {
        let done = |id: &str| self.game.get(id).filter(|g| g.unlocked.is_some());
        // (Short of it nearly always: said without looking each one up.)
        if self.game.values().filter(|g| g.unlocked.is_some()).count() < GAME_KNOWN.count() {
            return None;
        }
        let known = GAME_KNOWN.map(|n| n.to_string()).all(|id| done(&id).is_some());
        // (Of the names, those with a number, as the launcher counts them.)
        let named = names.0.keys().filter(|id| id.bytes().all(|c| c.is_ascii_digit()));
        let others = self.game.keys().chain(named).all(|id| id == GAME_ALL || done(id).is_some());
        if !known || !others {
            return None;
        }
        let when = |g: &Game| g.unlocked.as_deref().and_then(seconds_of);
        self.game.iter().filter(|(id, _)| *id != GAME_ALL).map(|(_, g)| g).max_by_key(|g| (when(g), g.imported)).cloned()
    }

    /// Takes in what `kept` has (the same achievements, kept by another run):
    /// of each the further, unlocked when it was first. The seconds and the
    /// saves are the caller's.
    fn take_in(&mut self, kept: &State) {
        for (id, k) in &kept.game {
            let entry = self.game.entry(id.clone()).or_default();
            *entry = entry.and(k);
        }
        for (id, when) in &kept.favela {
            let entry = self.favela.entry(id.clone()).or_insert_with(|| when.clone());
            if when < entry {
                entry.clone_from(when);
            }
        }
        self.platinum = match (&self.platinum, &kept.platinum) {
            (Some(ours), Some(theirs)) => Some(ours.and(theirs)),
            (ours, theirs) => ours.clone().or_else(|| theirs.clone()),
        };
        self.days.extend(kept.days.iter().cloned());
        self.told.extend(kept.told.iter().cloned());
    }

    /// Takes in one the launcher's history has unlocked; `told`: with nothing
    /// to show. Whether it was not known (or its real time was not: one that
    /// came with a save takes an earlier time from there).
    fn adopt(&mut self, Known { id, when, imported }: &Known, told: bool) -> bool {
        let imported = *imported;
        let new = match id.strip_prefix(GAME) {
            Some(raw) if !raw.is_empty() && raw.len() <= 100 => {
                let entry = self.game.entry(raw.to_owned()).or_default();
                let new = match &entry.unlocked {
                    None => true,
                    Some(ours) => entry.imported && !imported && before(when, ours),
                };
                if new {
                    *entry = Game { percent: 100, unlocked: Some(when.clone()), imported };
                }
                new
            }
            _ if id == PLATINUM => {
                let new = match &self.platinum {
                    None => true,
                    Some(ours) => ours.imported && !imported && ours.unlocked.as_deref().is_some_and(|ours| before(when, ours)),
                };
                if new {
                    self.platinum = Some(Game { percent: 100, unlocked: Some(when.clone()), imported });
                }
                new
            }
            _ => FAVELA.iter().any(|f| f.0 == id) && !self.favela.contains_key(id) && {
                self.favela.insert(id.clone(), when.clone());
                true
            },
        };
        if new && told {
            self.told.insert(id.to_owned());
        }
        new
    }

    /// Takes one second in, on `today` at `now`: FAVELA's achievements it
    /// unlocked.
    pub(crate) fn tick(&mut self, s: Second, today: &str, now: &str) -> Vec<&'static str> {
        let mut new = Vec::new();
        if !s.playing {
            // (Not a second of 30 frames: "running" ends here too.)
            self.streak = 0;
            self.last_frames.clear();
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
        // A game held at 30 gives 29 in one second and 31 in the next, not
        // always by turns: a second one or two short is made up by those
        // around it, the average of the last ones being 30 (two frames short
        // at most: where the seconds are cut). 29 every second is not 30.
        if self.last_frames.len() == STEADY_OVER {
            self.last_frames.pop_front();
        }
        self.last_frames.push_back(s.frames);
        let average = self.last_frames.iter().sum::<u64>() + 2 >= 30 * self.last_frames.len() as u64;
        if s.frames >= 30 || (s.frames >= 28 && average) {
            self.streak += 1;
        } else {
            self.streak = 0;
            self.last_frames.clear();
        }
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
                let imported = if g.imported { ", \"importada\": true" } else { "" };
                format!("{}: {{\"progresso\": {}, \"desbloqueadaEm\": {when}{imported}}}", quote(id), g.percent)
            })
            .collect();
        let favela: Vec<String> = self.favela.iter().map(|(id, when)| format!("{}: {}", quote(id), quote(when))).collect();
        let days: Vec<String> = self.days.iter().map(|d| quote(d)).collect();
        let told: Vec<String> = self.told.iter().map(|id| quote(id)).collect();
        let platinum = self.platinum.as_ref().and_then(|p| Some((p.unlocked.as_deref()?, p.imported))).map_or(String::new(), |(when, imported)| {
            format!("\"platina\": {{\"desbloqueadaEm\": {}, \"importada\": {imported}}}, ", quote(when))
        });
        format!(
            "{{\"versao\": 1, \"jogo\": {{{}}}, \"favela\": {{{}}}, {platinum}\"segundos\": {}, \"dias\": [{}], \"saves\": {}, \"avisadas\": [{}]}}\n",
            game.join(", "),
            favela.join(", "),
            self.seconds,
            days.join(", "),
            self.saves,
            told.join(", ")
        )
    }

    /// The engine's file read back; none if it is not one.
    pub(crate) fn from_engine(text: &str) -> Option<State> {
        let v = json::parse(text).filter(|v| v.get("versao").and_then(Value::as_f64) == Some(1.0))?;
        let mut s = State::default();
        if let Some(Value::Obj(game)) = v.get("jogo") {
            for (id, g) in game {
                let percent = g.get("progresso").and_then(Value::as_f64).unwrap_or(0.0).clamp(0.0, 100.0) as u8;
                let unlocked = g.get("desbloqueadaEm").and_then(Value::as_str).map(str::to_owned);
                let imported = unlocked.is_some() && g.get("importada").and_then(Value::as_bool) == Some(true);
                s.game.insert(id.clone(), Game { percent, unlocked, imported });
            }
        }
        if let Some(Value::Obj(favela)) = v.get("favela") {
            for (id, when) in favela {
                if let (Some(&(known, _, _)), Some(when)) = (FAVELA.iter().find(|f| f.0 == id), when.as_str()) {
                    s.favela.insert(known.to_owned(), when.to_owned());
                }
            }
        }
        if let Some(p) = v.get("platina")
            && let Some(when) = p.get("desbloqueadaEm").and_then(Value::as_str)
        {
            let imported = p.get("importada").and_then(Value::as_bool) == Some(true);
            s.platinum = Some(Game { percent: 100, unlocked: Some(when.to_owned()), imported });
        }
        s.seconds = v.get("segundos").and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as u64;
        if let Some(Value::Arr(days)) = v.get("dias") {
            s.days = days.iter().filter_map(Value::as_str).map(str::to_owned).collect();
        }
        s.saves = v.get("saves").and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as u64;
        s.told = match v.get("avisadas") {
            Some(Value::Arr(ids)) => ids.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
            // A file from before the list: all in it were told.
            _ => {
                let game = s.game.iter().filter(|(_, g)| g.unlocked.is_some()).map(|(id, _)| format!("{GAME}{id}"));
                game.chain(s.favela.keys().cloned()).collect()
            }
        };
        Some(s)
    }

    /// The launcher's file: FAVELA's achievements, the platinum once had, then
    /// the title's seen or named, each with a title (its name, else
    /// "Conquista #N").
    pub(crate) fn contract(&self, names: &Names, text: &dyn Fn(&str) -> String) -> String {
        let mut entries = Vec::new();
        for (id, stem, category) in FAVELA {
            let title = text(&format!("achievement.{stem}.title"));
            let about = text(&format!("achievement.{stem}.about"));
            let when = self.favela.get(id).map(String::as_str);
            entries.push(entry(id, Some(title.as_str()), Some(about.as_str()), Some(category), false, when, None, self.told.contains(id), false));
        }
        if let Some(p) = &self.platinum {
            let (title, about) = (text("achievement.platinum.title"), text("achievement.platinum.about"));
            let when = p.unlocked.as_deref();
            entries.push(entry(PLATINUM, Some(title.as_str()), Some(about.as_str()), None, false, when, None, self.told.contains(PLATINUM), p.imported));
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
            let id = format!("{GAME}{raw}");
            let told = self.told.contains(&id);
            let imported = game.is_some_and(|g| g.imported);
            entries.push(entry(&id, title.as_deref(), about.as_deref(), None, secret, when, percent, told, imported));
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

#[allow(clippy::too_many_arguments)]
fn entry(
    id: &str,
    title: Option<&str>,
    about: Option<&str>,
    category: Option<&str>,
    secret: bool,
    when: Option<&str>,
    percent: Option<u8>,
    told: bool,
    imported: bool,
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
    if when.is_some() {
        out.push_str(&format!(", \"avisada\": {told}"));
        if imported {
            out.push_str(", \"importada\": true");
        }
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
    /// The official points, from the file beside.
    pub(crate) points: Option<u32>,
}

/// The unlocked of the launcher's history.
fn unlocked_in(text: &str) -> Vec<Known> {
    let v = json::parse(text);
    let Some(Value::Arr(items)) = v.as_ref().and_then(|v| v.get("conquistas")) else { return Vec::new() };
    let one = |item: &Value| {
        let imported = item.get("importada").and_then(Value::as_bool) == Some(true);
        Some(Known { id: item.get("id")?.as_text()?, when: item.get("desbloqueadaEm")?.as_str()?.to_owned(), imported })
    };
    items.iter().filter_map(one).filter(|k| k.id.len() <= 128).collect()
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
            points: None,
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

    /// Takes in the points file, `{"<id>": number}`.
    fn with_points(&mut self, text: &str) {
        let Some(Value::Obj(members)) = json::parse(text) else { return };
        for (id, points) in &members {
            if let (Some(name), Some(points)) = (self.0.get_mut(id.as_str()), points.as_f64().filter(|p| (1.0..=10_000.0).contains(p))) {
                name.points = Some(points as u32);
            }
        }
    }
}

/// What the engine tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// The engine's menu was opened.
    MenuOpened,
    /// The player saved by hand (the saves' module tells it).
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

/// What the worker is sent.
enum Msg {
    Request(Vec<u8>),
    Event(Vec<u8>),
    Note(Note),
    /// The title read a save (`true`) or wrote one (`false`).
    Save(bool),
    Second(Second),
    /// The notice of this id of the contract's was shown.
    Told(String),
    /// Examples to show ([`EXAMPLE_VARIABLE`]).
    Example(String),
}

static SENDER: OnceLock<Mutex<Sender<Msg>>> = OnceLock::new();

/// The worker's sender, started on first use.
fn send(msg: Msg) {
    // Nothing is counted in a process that has no contract file (nor in the tests of others).
    if !ativa() {
        return;
    }
    let sender = SENDER.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("favela-achievements".into()).spawn(move || work(rx));
        Mutex::new(tx)
    });
    let _ = sender.lock().unwrap_or_else(|e| e.into_inner()).send(msg);
}

/// The title asked for a token for `url` with `body`: an achievements
/// request is copied (at most [`MOST_REQUEST`]) and read on the worker.
pub fn title_request(url: &str, body: &[u8]) {
    if is_achievements(url) {
        send(Msg::Request(body[..body.len().min(MOST_REQUEST)].to_vec()));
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

/// The title read one of the player's saves: what it loads next is that save.
pub fn save_read() {
    send(Msg::Save(true));
}

/// The title wrote one of the player's saves: what it tells next is of the
/// game being played.
pub fn save_written() {
    send(Msg::Save(false));
}

/// Whether the notice of `id` tells what a save brought.
pub(crate) fn from_save(id: &str) -> bool {
    id.starts_with(FROM_SAVE)
}

/// The notice of `id` (the contract's) was shown whole.
pub(crate) fn told(id: &str) {
    send(Msg::Told(id.to_owned()));
}

/// Whether the launcher asked for the file: then these notices are the only ones.
pub(crate) fn ativa() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::achievements::wanted() && std::env::var_os(FILE_VARIABLE).is_some_and(|v| !v.is_empty()))
}

/// The engine counted one of the title's: its number and its percent. (Said to the worker in the shape of the platform's own request, which it reads.)
pub(crate) fn contou(number: u32, percent: u32) {
    send(Msg::Request(format!("{{\"achievements\":[{{\"id\":\"{number}\",\"percentComplete\":\"{percent}\"}}]}}").into_bytes()));
}

/// Starts the seconds of play, once. Nothing here runs on a thread of the game's.
pub(crate) fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if !ativa() || STARTED.set(()).is_err() {
        return;
    }
    if let Some(ids) = std::env::var(EXAMPLE_VARIABLE).ok().filter(|v| !v.trim().is_empty()) {
        send(Msg::Example(ids));
    }
    let _ = std::thread::Builder::new().name("favela-achievements-clock".into()).spawn(|| {
        use crate::render::{figures, frames};
        let mut before = frames::now();
        let mut menu = false;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = frames::now();
            let made = now.saturating_sub(before);
            before = now;
            let playing = made > 0 && frames::world_drawn();
            if !menu && crate::panels::open() {
                menu = true;
                send(Msg::Note(Note::MenuOpened));
            }
            let (mut rt_cores, mut upscaled) = (false, false);
            if playing {
                let picture = figures::made([3840, 2160]);
                (rt_cores, upscaled) = (picture.rays, picture.upscaler.is_some() || frames::with_generated().is_some());
            }
            send(Msg::Second(Second { playing, frames: made, rt_cores, upscaled }));
        }
    });
}

/// FAVELA's own words of the achievements (the same as its other engine has), by language.
fn textos() -> &'static BTreeMap<String, String> {
    static TEXTOS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    TEXTOS.get_or_init(|| textos_de(&super::idioma::do_jogador()))
}

fn textos_de(language: &str) -> BTreeMap<String, String> {
    let all = json::parse(include_str!("conquistas/textos.json"));
    let of = |name: &str| match all.as_ref().and_then(|all| all.get(name)) {
        Some(Value::Obj(texts)) => texts.iter().filter_map(|(key, text)| Some((key.clone(), text.as_str()?.to_owned()))).collect(),
        _ => BTreeMap::new(),
    };
    // (Any key a language lacks is in English.)
    let mut texts = of("en");
    texts.extend(of(language));
    texts
}

fn text_of(key: &str) -> String {
    textos().get(key).cloned().unwrap_or_else(|| key.to_owned())
}

/// Puts `notice` on the picture. The worker is told once it appears.
fn mostra(notice: Notice) {
    let Notice { id, title, about, points, example, folder, picture } = notice;
    let picture = folder.and_then(|folder| super::desenho::le(&folder, &picture));
    let heading = match id.as_str() {
        _ if example => text_of("achievement.example"),
        PLATINUM => text_of("achievement.platinum"),
        id if from_save(id) => text_of("achievement.from_save"),
        _ => text_of("achievement.unlocked"),
    };
    let rich = id == PLATINUM || points.is_some_and(|p| p >= 50);
    let (worth, unit) = points.map_or((String::new(), String::new()), |p| (p.to_string(), text_of("achievement.points")));
    crate::achievements::mostra(crate::panels::trophy::Notice { heading, name: title, about, worth, unit, rich, picture }, move || {
        if !example {
            told(&id);
        }
    });
}

/// The worker: reads, logs, keeps the state, writes the files and has the
/// notices shown.
fn work(rx: Receiver<Msg>) {
    let of = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
    let mut worker = Worker::new(of(FILE_VARIABLE), of(NAMES_VARIABLE));
    worker.complete_names();
    while let Ok(first) = rx.recv() {
        for notice in worker.round(std::iter::once(first).chain(std::iter::from_fn(|| rx.try_recv().ok()))) {
            mostra(notice);
        }
    }
}

struct Worker {
    /// The launcher's file.
    contract: Option<PathBuf>,
    keeper: Option<Keeper>,
    names_path: Option<PathBuf>,
    /// The launcher's history: what it unlocked itself, and what a cloud
    /// copy brought back.
    history_path: Option<PathBuf>,
    example_path: Option<PathBuf>,
    /// The folder of the pictures, beside the names.
    pictures: Option<PathBuf>,
    state: State,
    names: Names,
    /// [`Worker::complete_names`].
    own_names: bool,
    /// The names file and the points' beside it, as last read.
    names_seen: (Mark, Mark),
    /// The names file read as one (or there is none).
    names_whole: bool,
    history_seen: Mark,
    example_seen: Mark,
    logged: HashSet<[u8; 32]>,
    unlogged: u64,
    told_unlogged: u64,
    written_contract: String,
    written_seconds: u64,
    /// Something in the state is not yet in the engine's file.
    dirty: bool,
    /// When a save was last read, if nothing was written since.
    save_read: Option<Instant>,
    coming: Option<Coming>,
    /// The notices that tell more than their own id: that, and the contract's
    /// ids they tell.
    summaries: Vec<(String, Vec<String>)>,
    summaries_made: u32,
}

impl Worker {
    fn new(contract: Option<PathBuf>, names_path: Option<PathBuf>) -> Worker {
        let beside = |name: &str| contract.as_ref().map(|c| c.with_file_name(name));
        let (keeper, state) = match beside(ENGINE_FILE).map(Keeper::open) {
            Some((keeper, state)) => (Some(keeper), state),
            None => (None, State::default()),
        };
        let example_path = beside(EXAMPLE_FILE);
        let pictures = names_path.as_ref().map(|n| n.with_file_name(PICTURES_FOLDER)).or_else(|| beside(PICTURES_FOLDER));
        let mut worker = Worker {
            keeper,
            history_path: beside(HISTORY_FILE),
            // (One left from before is not an order to show it.)
            example_seen: example_path.as_deref().and_then(keep::mark),
            example_path,
            pictures,
            written_seconds: state.seconds,
            state,
            contract,
            names_path,
            names: Names::default(),
            own_names: false,
            names_seen: (None, None),
            names_whole: true,
            history_seen: None,
            logged: HashSet::new(),
            unlogged: 0,
            told_unlogged: 0,
            written_contract: String::new(),
            dirty: false,
            save_read: None,
            coming: None,
            summaries: Vec::new(),
            summaries_made: 0,
        };
        worker.read_names();
        // What the launcher has and the engine did not know (another PC's, a
        // cloud copy's, the launcher's own): known, and told already.
        worker.dirty = worker.read_history() > 0;
        tracing::info!(
            file = worker.contract.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            names = worker.names_path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            pictures = worker.pictures.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            platinum = worker.state.platinum.is_some(),
            unlocked = worker.state.favela.len() + worker.state.game.values().filter(|g| g.unlocked.is_some()).count(),
            "achievements: kept here ({FILE_VARIABLE}; {NAMES_VARIABLE}: names, optional)"
        );
        worker
    }

    /// The names the renderer's own texts have stand in for those the player's file lacks, from now on.
    fn complete_names(&mut self) {
        self.own_names = true;
        self.fill_names();
    }

    fn fill_names(&mut self) {
        if !self.own_names {
            return;
        }
        for (number, title, about, points, secret) in crate::achievements::nomes() {
            let name = self.names.0.entry(number.to_string()).or_insert_with(|| Name { secret, ..Name::default() });
            if name.title.is_none() {
                (name.title, name.about) = (Some(title), Some(about));
            }
            name.points.get_or_insert(points);
        }
    }

    /// The names file and the points, read again when either changes (the
    /// launcher writes the points after the names). What cannot be read now
    /// (busy, half way) keeps the names there were and is tried again.
    fn read_names(&mut self) {
        let Some(path) = &self.names_path else { return };
        let points_path = path.with_file_name(POINTS_FILE);
        let seen = (keep::mark(path), keep::mark(&points_path));
        if seen == self.names_seen {
            return;
        }
        let text = |path: &std::path::Path| match std::fs::read_to_string(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => None,
            read => Some(read.unwrap_or_default()),
        };
        let (Some(names), Some(points)) = (text(path), text(&points_path)) else { return };
        self.names_whole = seen.0.is_none() || json::parse(&names).is_some();
        self.names = Names::parse(&names);
        self.names.with_points(&points);
        self.names_seen = seen;
        self.fill_names();
        tracing::info!(named = self.names.0.len(), "achievements: names read");
    }

    /// The launcher's history, read again when it changes: how many it had
    /// that were not known here. The launcher's own are never marked as told:
    /// their notice is shown here if they come with the game open, else by
    /// the launcher, which may still have it waiting.
    fn read_history(&mut self) -> usize {
        let Some(path) = &self.history_path else { return 0 };
        let seen = keep::mark(path);
        if seen == self.history_seen {
            return 0;
        }
        let Ok(text) = std::fs::read_to_string(path) else { return 0 };
        self.history_seen = seen;
        let mut new = 0;
        for known in unlocked_in(&text) {
            let own = LAUNCHERS.contains(&known.id.as_str());
            new += usize::from(self.state.adopt(&known, !own));
        }
        new
    }

    /// Whether all that says how many there are and who has the platinum was
    /// read: the names, the launcher's history and the engine's own file. One
    /// that is there and could not be read now is not "nothing there".
    fn all_read(&self) -> bool {
        let as_seen = |path: &PathBuf, seen: Mark| match keep::mark(path) {
            None => seen.is_none() && !path.try_exists().unwrap_or(true),
            now => now == seen,
        };
        self.names_whole
            && self.names_path.as_ref().is_none_or(|p| as_seen(p, self.names_seen.0))
            && self.history_path.as_ref().is_none_or(|p| as_seen(p, self.history_seen))
            && self.keeper.as_ref().is_none_or(Keeper::was_read)
    }

    /// Takes `msgs` in and writes what changed; the notices to show.
    fn round(&mut self, msgs: impl Iterator<Item = Msg>) -> Vec<Notice> {
        self.round_at(msgs, Instant::now())
    }

    fn round_at(&mut self, msgs: impl Iterator<Item = Msg>, at: Instant) -> Vec<Notice> {
        // First what others wrote: a name, a picture's place or an unlock
        // known only after the messages would come too late for them.
        self.read_names();
        // (What another game wrote goes to the launcher's file; the engine's
        // has it already, and writing it back would have the two answer each
        // other every second.)
        let taken_in = self.keeper.as_mut().is_some_and(|k| k.refresh(&mut self.state));
        let mut unlocked: Vec<String> = Vec::new();
        let waiting = |s: &State| LAUNCHERS.into_iter().filter(|id| s.has(id) && !s.told.contains(*id)).collect::<Vec<_>>();
        let before = waiting(&self.state);
        self.dirty |= self.read_history() > 0;
        unlocked.extend(waiting(&self.state).into_iter().filter(|id| !before.contains(id)).map(str::to_owned));
        let mut last: Option<&str> = None;
        let mut examples: Vec<String> = Vec::new();
        // (A round comes every second at least: the clock's.)
        let mut notices: Vec<Notice> = Vec::new();
        if self.coming.as_ref().is_some_and(|c| at > c.until) {
            self.came(&mut unlocked, &mut notices);
        }
        for msg in msgs {
            match msg {
                Msg::Request(body) => {
                    self.log_once(&body, "achievements: the title's request (offline: the token stays refused)");
                    let text = String::from_utf8_lossy(&body);
                    if body.len() >= MOST_REQUEST || json::parse(&text).is_none() {
                        tracing::warn!(bytes = body.len(), "achievements: a request of the title's does not read: what it reports is not counted");
                    }
                    // (There is no event of the title's here that a save was loaded: the first report after one was read is the sign of it.)
                    if self.own_names && self.coming.is_none() && self.save_read.take().is_some_and(|read| at.saturating_duration_since(read) <= READ_TO_TOLD + TOLD_TO_FIRST) {
                        self.coming = Some(Coming { until: at + BETWEEN_TWO, partial: BTreeSet::new(), known: false, new: Vec::new() });
                        tracing::info!("achievements: a save was loaded: those it brings are told together");
                    }
                    let now = now();
                    for u in updates(&text) {
                        let before = self.state.game.get(&u.id).cloned();
                        let new = self.state.apply(&u, &now);
                        let mut with_save = false;
                        if let Some(coming) = &mut self.coming {
                            coming.until = at + BETWEEN_TWO;
                            if u.percent < 100 {
                                coming.partial.insert(u.id.clone());
                            } else if new.is_none() {
                                // (Not one that came in it before: said twice, it is not known.)
                                coming.known |= !coming.new.contains(&u.id) && !coming.partial.contains(&u.id);
                            } else if !coming.partial.contains(&u.id) {
                                coming.new.push(u.id.clone());
                                with_save = true;
                            }
                        }
                        if let Some(id) = new {
                            tracing::info!(id, at = now, with_save, "achievements: the title's unlocked");
                            if with_save {
                                self.state.game.entry(id).or_default().imported = true;
                            } else {
                                unlocked.push(format!("{GAME}{id}"));
                            }
                        }
                        self.dirty |= before.as_ref() != self.state.game.get(&u.id);
                    }
                }
                Msg::Event(event) => {
                    if event.starts_with(HOW_FAR) && self.save_read.take().is_some_and(|read| at.saturating_duration_since(read) <= READ_TO_TOLD) {
                        self.came(&mut unlocked, &mut notices);
                        self.coming = Some(Coming { until: at + TOLD_TO_FIRST, partial: BTreeSet::new(), known: false, new: Vec::new() });
                        tracing::info!("achievements: a save was loaded: those it brings are told together");
                    }
                    self.log_once(&event, "achievements: a game event (dropped, as before)");
                }
                Msg::Save(read) => self.save_read = read.then_some(at),
                Msg::Note(note) => {
                    let new = self.state.note(note, &now());
                    self.dirty |= !new.is_empty() || note == Note::ManualSave;
                    unlocked.extend(new.into_iter().map(str::to_owned));
                }
                Msg::Second(second) => {
                    let new = self.state.tick(second, &today(), &now());
                    self.dirty |= !new.is_empty();
                    unlocked.extend(new.into_iter().map(str::to_owned));
                }
                Msg::Told(id) => match self.summaries.iter().position(|s| s.0 == id) {
                    Some(i) => {
                        self.state.told.extend(self.summaries.swap_remove(i).1);
                        self.dirty = true;
                    }
                    None => self.dirty |= self.state.told.insert(id),
                },
                Msg::Example(ids) => examples.push(ids),
            }
        }
        // The platinum, after what completed it: the last one's own notice (or
        // the save's, once all it brings has come) goes first.
        if self.state.platinum.is_none()
            && self.coming.as_ref().is_none_or(|c| c.new.is_empty())
            && let Some(platinum) = self.state.all_done(&self.names)
            && self.all_read()
        {
            tracing::info!(at = platinum.unlocked, imported = platinum.imported, "achievements: every one of the title's is unlocked: FAVELA's platinum");
            self.state.platinum = Some(platinum);
            self.dirty = true;
            last = Some(PLATINUM);
        } else if let Some(ours) = self.state.platinum.as_ref().filter(|p| p.imported)
            && let Some(real) = self.state.all_done(&Names::default()).filter(|p| !p.imported)
            && real.unlocked.as_deref().and_then(seconds_of) < ours.unlocked.as_deref().and_then(seconds_of)
        {
            // The last one's own time, known by now (not a later achievement's).
            self.state.platinum = Some(real);
            self.dirty = true;
        }
        if let Some(path) = &self.example_path {
            let seen = keep::mark(path);
            if seen != self.example_seen {
                self.example_seen = seen;
                examples.extend(std::fs::read_to_string(path));
            }
        }
        if self.unlogged > 0 && self.unlogged.is_power_of_two() && std::mem::replace(&mut self.told_unlogged, self.unlogged) != self.unlogged {
            tracing::info!(unlogged = self.unlogged, "achievements: more distinct contents than logged");
        }
        self.write(taken_in);
        notices.extend(unlocked.iter().map(String::as_str).chain(last).map(|id| self.notice(id, false)));
        for ids in examples {
            let ids = ids.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).map(|id| id.trim_start_matches('\u{feff}')).filter(|id| !id.is_empty());
            notices.extend(ids.take(MOST_EXAMPLES).map(|id| {
                let id = if id.starts_with("favela.") || id.starts_with(GAME) { id.to_owned() } else { format!("{GAME}{id}") };
                self.notice(&id, true)
            }));
        }
        notices
    }

    /// The save's achievements have all come: one notice for those not known.
    /// A single one where others were known already is no save new here but an
    /// achievement just earned: told as any other (in `unlocked`).
    fn came(&mut self, unlocked: &mut Vec<String>, notices: &mut Vec<Notice>) {
        let Some(Coming { known, new, .. }) = self.coming.take() else { return };
        // (One whose real time was found meanwhile is told all the same.)
        let ids: Vec<String> = new.iter().map(|raw| format!("{GAME}{raw}")).filter(|id| !self.state.told.contains(id)).collect();
        match ids.as_slice() {
            [] => return,
            [one] if known => {
                if let Some(game) = one.strip_prefix(GAME).and_then(|raw| self.state.game.get_mut(raw)) {
                    game.imported = false;
                }
                self.dirty = true;
                unlocked.push(one.clone());
                return;
            }
            _ => {}
        }
        tracing::info!(count = ids.len(), "achievements: came with the save, told by one notice");
        self.summaries_made += 1;
        let id = format!("{FROM_SAVE}{}", self.summaries_made);
        notices.push(match ids.as_slice() {
            [one] => Notice { id: id.clone(), ..self.notice(one, false) },
            _ => Notice {
                id: id.clone(),
                title: text_of("achievement.from_save.title").replace("{0}", &ids.len().to_string()),
                about: text_of("achievement.from_save.about"),
                points: None,
                folder: None,
                picture: String::new(),
                example: false,
            },
        });
        self.summaries.push((id, ids));
    }

    /// Writes the launcher's file and the engine's, each if it changed; what
    /// was not written is tried again at the next round. `taken_in`: the state
    /// has something new that the engine's file has too.
    fn write(&mut self, taken_in: bool) {
        let counters_due = self.state.seconds >= self.written_seconds + COUNTERS_EVERY;
        if !(self.dirty || taken_in || counters_due || self.written_contract.is_empty()) {
            return;
        }
        let (Some(contract), Some(keeper)) = (&self.contract, &mut self.keeper) else { return };
        if self.dirty || counters_due {
            // (First: what another game wrote is in the state after it.)
            match keeper.save(&mut self.state) {
                Ok(()) => (self.written_seconds, self.dirty) = (self.state.seconds, false),
                Err(e) => {
                    self.dirty = true;
                    say_failed(&e, "achievements: the engine's counters not written; tried again");
                }
            }
        }
        let rendered = self.state.contract(&self.names, &text_of);
        if rendered != self.written_contract {
            match write_atomically(contract, &rendered) {
                Ok(()) => self.written_contract = rendered,
                Err(e) => {
                    self.dirty = true;
                    say_failed(&e, "achievements: the launcher's file not written; tried again");
                }
            }
        }
    }

    /// The notice of `id` (the contract's).
    fn notice(&self, id: &str, example: bool) -> Notice {
        let (title, about, points, picture) = match id.strip_prefix(GAME) {
            Some(raw) => {
                // (An example never gives a secret one's name or picture away.)
                let unlocked = self.state.game.get(raw).is_some_and(|g| g.unlocked.is_some());
                let name = self.names.0.get(raw).filter(|n| !example || !n.secret || unlocked);
                let title = name.and_then(|n| n.title.clone()).unwrap_or_else(|| format!("{} #{raw}", text_of("achievement.game.title")));
                let hidden = example && name.is_none();
                (title, name.and_then(|n| n.about.clone()).unwrap_or_default(), name.and_then(|n| n.points), if hidden { String::new() } else { raw.to_owned() })
            }
            None if id == PLATINUM => {
                let from_save = !example && self.state.platinum.as_ref().is_some_and(|p| p.imported);
                let about = if from_save { "achievement.platinum.about_from_save" } else { "achievement.platinum.about" };
                (text_of("achievement.platinum.title"), text_of(about), None, id.to_owned())
            }
            None => match FAVELA.iter().find(|f| f.0 == id) {
                Some((_, stem, _)) => (
                    text_of(&format!("achievement.{stem}.title")),
                    text_of(&format!("achievement.{stem}.about")),
                    None,
                    id.to_owned(),
                ),
                None => (id.to_owned(), String::new(), None, String::new()),
            },
        };
        Notice { id: id.to_owned(), title: cut(&title, MOST_TITLE), about: cut(&about, MOST_ABOUT), points, folder: self.pictures.clone(), picture, example }
    }

    /// Logs `bytes` once a run, at INFO (as text, whose account it is left
    /// out), the first [`MOST_LOGGED`] distinct ones; past them only counted.
    fn log_once(&mut self, bytes: &[u8], what: &str) {
        if self.logged.len() >= MOST_LOGGED {
            self.unlogged += 1;
            return;
        }
        if self.logged.insert(*blake3::hash(bytes).as_bytes()) {
            tracing::info!(content = %masked(&String::from_utf8_lossy(bytes)), "{what}");
        }
    }
}

/// Says `e` with `what`, each once a minute at most (a disk that fails would
/// say it every second).
fn say_failed(e: &std::io::Error, what: &'static str) {
    static LAST: Mutex<BTreeMap<&'static str, std::time::Instant>> = Mutex::new(BTreeMap::new());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.get(what).is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
        last.insert(what, std::time::Instant::now());
        tracing::warn!(error = %e, "{what}");
    }
}

/// `text` with the values of the members that say whose account it is (the
/// title's user id, gamertag) as "***": the log may go in a report.
fn masked(text: &str) -> String {
    const WHOSE: [&str; 4] = ["\"userid\"", "\"xuid\"", "\"gamertag\"", "\"modernGamertag\""];
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some((from, key)) =
        WHOSE.iter().filter_map(|k| lower[at..].find(&k.to_ascii_lowercase()).map(|f| (at + f, k.len()))).min_by_key(|f| f.0)
    {
        let after = from + key;
        let rest = &text[after..];
        let value = rest.trim_start_matches([' ', '\t', '\r', '\n', ':']);
        let begins = after + (rest.len() - value.len());
        let size = match value.strip_prefix('"') {
            Some(words) => words.find('"').map_or(value.len(), |end| end + 2),
            None => value.find([',', '}', ']']).unwrap_or(value.len()),
        };
        out.push_str(&text[at..begins]);
        out.push_str("\"***\"");
        at = begins + size;
    }
    out.push_str(&text[at..]);
    out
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
        assert_eq!(s.game["1"], Game { percent: 40, ..Game::default() });
        // Progress never goes back.
        assert_eq!(s.apply(&Update { id: "1".into(), percent: 10 }, NOW), None);
        assert_eq!(s.game["1"].percent, 40);
        assert_eq!(s.apply(&Update { id: "1".into(), percent: 100 }, NOW), Some("1".into()));
        // A burst of the same: nothing new, the first time kept.
        for _ in 0..5 {
            assert_eq!(s.apply(&Update { id: "1".into(), percent: 100 }, LATER), None);
        }
        assert_eq!(s.game["1"], Game { percent: 100, unlocked: Some(NOW.into()), imported: false });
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
        s.tick(second(27), "d", NOW);
        let mut got = Vec::new();
        for _ in 0..600 {
            got.extend(s.tick(second(30), "d", NOW));
        }
        assert_eq!(got, vec![STEADY_30]);
        // So does one with nothing shown (a stop of a whole second, a load).
        let mut s = State::default();
        (0..599).for_each(|_| drop(s.tick(second(30), "d", NOW)));
        s.tick(Second { playing: false, ..second(0) }, "d", NOW);
        assert_eq!((s.streak, s.last_frames.len()), (0, 0));
    }

    /// A game held at 30, counted a second at a time, gives 29 and 31, by
    /// turns or two together (at 59.94 Hz, 29 once in half a minute): it never
    /// unlocked. 29 every second is not 30, nor is 29 every other one.
    #[test]
    fn trinta_presos_com_a_contagem_que_oscila_desbloqueiam() {
        let run = |frames: &[u64]| {
            let mut s = State::default();
            (0..700).flat_map(|n| s.tick(second(frames[n % frames.len()]), "d", NOW)).any(|id| id == STEADY_30)
        };
        let at_59_94: Vec<u64> = (0..33).map(|n| if n == 20 { 29 } else { 30 }).collect();
        assert!(run(&[29, 31]) && run(&[31, 29, 29, 31]) && run(&at_59_94) && run(&[30]) && run(&[60]) && run(&[28, 32]));
        assert!(!run(&[29]) && !run(&[30, 29]) && !run(&[27, 33]) && !run(&[28, 30]) && !run(&[30, 30, 30, 15]));
        // Seconds well over do not pay for a slow one.
        assert!(!run(&[90, 90, 90, 27]));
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
        let back = State::from_engine(&s.to_engine()).unwrap();
        assert_eq!(back, State { streak: 0, last_frames: VecDeque::new(), ..s.clone() });
        assert!(!s.to_engine().contains("platina"));
        s.platinum = Some(Game { percent: 100, unlocked: Some(NOW.into()), imported: true });
        assert_eq!(State::from_engine(&s.to_engine()).unwrap().platinum, s.platinum);
        assert_eq!(State::from_engine("{\"versao\": 2}"), None);
        assert_eq!(State::from_engine("lixo"), None);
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
        assert_eq!(a.0.get("5"), Some(&Name { title: Some("Five".into()), about: Some("d".into()), secret: false, points: None }));
        assert_eq!(a.0.len(), 1, "FAVELA's own are not renamed");
        let b = Names::parse(r#"{"versao": 1, "conquistas": [{"id": 9, "titulo": "Nove", "secreta": true}]}"#);
        assert_eq!(b.0.get("9"), Some(&Name { title: Some("Nove".into()), about: None, secret: true, points: None }));
        assert_eq!(Names::parse("lixo"), Names::default());
    }

    #[test]
    fn dates_are_utc_rfc_3339() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_796_840_040), "2026-12-09T18:14:00Z");
        // And back, in the forms the history has them.
        for at in [0, 951_782_400, 951_868_799, 1_796_840_040, 4_102_444_800] {
            assert_eq!(seconds_of(&rfc3339(at)), Some(at as i64));
        }
        assert_eq!(seconds_of("2026-12-09T15:14:00.1234567-03:00"), Some(1_796_840_040));
        assert_eq!(seconds_of("2026-12-09T18:14:00+00:00"), Some(1_796_840_040));
        for no in ["", "x", "2026-12-09", "2026-12-09T18:14:00", "2026-13-09T18:14:00Z", "ação ação ação ação"] {
            assert_eq!(seconds_of(no), None, "{no}");
        }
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

    /// A folder of its own, empty.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("favela-conquistas-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn request(id: &str, percent: u32) -> Msg {
        Msg::Request(format!(r#"{{"userId":"2533","achievements":[{{"id":"{id}","percentComplete":{percent}}}]}}"#).into_bytes())
    }

    fn worker(dir: &Path) -> Worker {
        Worker::new(Some(dir.join("estado-jogo.json")), Some(dir.join("nomes.json")))
    }

    fn kept(dir: &Path) -> State {
        State::from_engine(&std::fs::read_to_string(dir.join(ENGINE_FILE)).unwrap()).unwrap()
    }

    /// The cause of the picture missing in the game: the notice was a title
    /// alone. It has the id, the picture's place, what it was for and the
    /// points; and the very first message has its name (the names used to be
    /// read after it).
    #[test]
    fn o_aviso_leva_a_arte_e_o_nome_desde_a_primeira_mensagem() {
        let dir = folder("aviso");
        std::fs::write(dir.join("nomes.json"), r#"{"3": {"titulo": "Nome três", "descricao": "Fez três.", "secreta": true}}"#).unwrap();
        std::fs::write(dir.join(POINTS_FILE), r#"{"3": 20, "4": 5}"#).unwrap();
        let mut w = worker(&dir);
        let got = w.round(vec![request("3", 100), Msg::Note(Note::MenuOpened)].into_iter());
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].id.as_str(), got[0].title.as_str(), got[0].about.as_str()), ("jogo.3", "Nome três", "Fez três."));
        assert_eq!((got[0].points, got[0].picture.as_str(), got[0].example), (Some(20), "3", false));
        assert_eq!(got[0].folder.as_deref(), Some(dir.join(PICTURES_FOLDER).as_path()));
        assert_eq!((got[1].id.as_str(), got[1].picture.as_str()), (MENU, MENU));
        // Told once, and told again by nobody: the same, later and in another run.
        assert!(w.round(vec![request("3", 100)].into_iter()).is_empty());
        assert!(worker(&dir).round(vec![request("3", 100)].into_iter()).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The launcher knows which were told in the game.
    #[test]
    fn o_lancador_sabe_o_que_ja_foi_avisado() {
        let dir = folder("avisada");
        let mut w = worker(&dir);
        w.round(vec![request("3", 100)].into_iter());
        let told = || {
            let v = json::parse(&std::fs::read_to_string(dir.join("estado-jogo.json")).unwrap()).unwrap();
            let Some(Value::Arr(items)) = v.get("conquistas") else { panic!() };
            items.iter().find(|i| i.get("id").and_then(Value::as_str) == Some("jogo.3")).unwrap().get("avisada").and_then(Value::as_bool)
        };
        assert_eq!(told(), Some(false));
        w.round(vec![Msg::Told("jogo.3".into())].into_iter());
        assert_eq!(told(), Some(true));
        drop(w);
        assert!(kept(&dir).told.contains("jogo.3"));
        // A file of before has no such list: all in it were told.
        let old = State::from_engine(r#"{"versao": 1, "jogo": {"7": {"progresso": 100, "desbloqueadaEm": "x"}}, "favela": {"favela.uma-hora": "y"}}"#).unwrap();
        assert!(old.told.contains("jogo.7") && old.told.contains(ONE_HOUR));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The examples: no unlock, nothing written, a secret one not given away.
    #[test]
    fn o_exemplo_nao_desbloqueia_nem_grava() {
        let dir = folder("exemplo");
        std::fs::write(dir.join("nomes.json"), r#"{"3": {"titulo": "Três"}, "9": {"titulo": "Segredo", "secreta": true}}"#).unwrap();
        let mut w = worker(&dir);
        w.round(std::iter::empty());
        let files = || {
            let mut all: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).map(|p| (p.clone(), std::fs::read(p).unwrap())).collect();
            all.sort();
            all
        };
        let (before, state) = (files(), w.state.clone());
        let got = w.round(vec![Msg::Example("3, favela.uma-hora 9;999".into())].into_iter());
        let seen: Vec<_> = got.iter().map(|n| (n.id.as_str(), n.picture.as_str(), n.example)).collect();
        assert_eq!(seen, vec![("jogo.3", "3", true), (ONE_HOUR, ONE_HOUR, true), ("jogo.9", "", true), ("jogo.999", "", true)]);
        assert!(!got[2].title.contains("Segredo"));
        assert_eq!((files(), &w.state), (before, &state));
        // The file beside, while the game is open; one left from before, no.
        std::fs::write(dir.join(EXAMPLE_FILE), "3").unwrap();
        assert_eq!(w.round(std::iter::empty()).len(), 1);
        assert!(w.round(std::iter::empty()).is_empty(), "once");
        assert!(worker(&dir).round(std::iter::empty()).is_empty());
        assert_eq!(w.state, state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A damaged file is put aside and the copy of before it used; without
    /// either, what is there is never written over as if it were nothing.
    #[test]
    fn arquivo_estragado_nao_apaga_o_progresso() {
        let dir = folder("estragado");
        let mut w = worker(&dir);
        w.round(vec![request("3", 100)].into_iter());
        w.round(vec![request("4", 60)].into_iter());
        drop(w);
        std::fs::write(dir.join(ENGINE_FILE), "{\"versao\": 1, \"jogo").unwrap();
        let mut w = worker(&dir);
        assert!(w.state.game["3"].unlocked.is_some(), "from the copy");
        assert!(w.round(vec![request("3", 100)].into_iter()).is_empty(), "not told again");
        w.round(vec![request("5", 10)].into_iter());
        assert!(kept(&dir).game["3"].unlocked.is_some());
        let aside = std::fs::read_dir(&dir).unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().contains(".corrompido-")).count();
        assert_eq!(aside, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file that cannot be read now (locked by another program) is not
    /// written over: once it can, both are in it.
    #[cfg(windows)]
    #[test]
    fn arquivo_preso_nao_e_gravado_por_cima() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = folder("preso");
        let mut w = worker(&dir);
        w.round(vec![request("3", 100)].into_iter());
        drop(w);
        let held = std::fs::File::options().read(true).share_mode(0).open(dir.join(ENGINE_FILE)).unwrap();
        let mut w = worker(&dir);
        assert!(w.state.game.is_empty());
        w.round(vec![request("8", 100)].into_iter());
        assert!(w.dirty, "to be tried again");
        drop(held);
        w.round(std::iter::empty());
        assert!(!w.dirty);
        let s = kept(&dir);
        assert!(s.game["3"].unlocked.is_some() && s.game["8"].unlocked.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two games at once: what each unlocked, its hours and its saves are all
    /// in the file (the last to write used to win).
    #[test]
    fn dois_jogos_ao_mesmo_tempo_somam() {
        let dir = folder("dois");
        let (mut a, mut b) = (worker(&dir), worker(&dir));
        let play = |n: usize| (0..n).map(|_| Msg::Second(second(60))).collect::<Vec<_>>();
        a.round(play(100).into_iter().chain([request("3", 100), Msg::Note(Note::ManualSave)]));
        b.round(play(70).into_iter().chain([request("4", 100), Msg::Note(Note::ManualSave)]));
        // What the other unlocked is not told again here.
        assert!(a.round(vec![request("4", 100)].into_iter()).is_empty());
        a.round(play(30).into_iter().chain([Msg::Note(Note::ManualSave)]));
        let s = kept(&dir);
        assert!(s.game["3"].unlocked.is_some() && s.game["4"].unlocked.is_some());
        assert_eq!((s.seconds, s.saves), (200, 3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The launcher's history: what it had at the start is known and quiet
    /// (a new PC with a cloud copy); one of the launcher's own unlocked with
    /// the game open is told here, once.
    #[test]
    fn o_historico_do_lancador_e_conhecido() {
        let dir = folder("historico");
        let history = |items: &str| std::fs::write(dir.join(HISTORY_FILE), format!(r#"{{"versao":1,"conquistas":[{items}]}}"#)).unwrap();
        let three = r#"{"id":"jogo.3","titulo":"x","desbloqueadaEm":"2026-12-01T10:00:00+00:00"},{"id":"jogo.4","desbloqueadaEm":null}"#;
        history(three);
        let mut w = worker(&dir);
        assert!(w.round(vec![request("3", 100), request("4", 100)].into_iter()).iter().map(|n| n.id.as_str()).eq(["jogo.4"]));
        history(&format!(r#"{three},{{"id":"{REPORT}","desbloqueadaEm":"2026-12-20T10:00:00+00:00"}},{{"id":"jogo.5","desbloqueadaEm":"2026-12-20T10:00:00Z"}}"#));
        assert!(w.round(std::iter::empty()).iter().map(|n| n.id.as_str()).eq([REPORT]));
        assert!(w.round(std::iter::empty()).is_empty());
        let s = kept(&dir);
        assert!(s.told.contains("jogo.5") && !s.told.contains(REPORT));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One of the launcher's own unlocked just before the game started, its
    /// notice still waiting in the launcher: known and quiet here, and never
    /// marked as shown (the launcher would drop it and nobody would tell it).
    #[test]
    fn a_do_lancador_de_antes_do_jogo_fica_para_ele_avisar() {
        let dir = folder("antes-do-jogo");
        std::fs::write(dir.join(HISTORY_FILE), format!(r#"{{"versao":1,"conquistas":[{{"id":"{REPORT}","desbloqueadaEm":"2026-12-20T10:00:00Z"}}]}}"#)).unwrap();
        let mut w = worker(&dir);
        assert!(w.round(std::iter::empty()).is_empty());
        assert!(!kept(&dir).told.contains(REPORT));
        let contract = std::fs::read_to_string(dir.join("estado-jogo.json")).unwrap();
        let line = contract.lines().find(|l| l.contains(REPORT)).unwrap();
        assert!(line.contains("\"avisada\": false"), "{line}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A save loaded at `at`: the title read it and told how far it is.
    fn loads(w: &mut Worker, at: Instant) -> Vec<Notice> {
        w.round_at(vec![Msg::Save(true), Msg::Event(b"HERO_STAT_1 dimensions={} measurements={\"CompletionPercent\":34.65}".to_vec())].into_iter(), at)
    }

    fn said(dir: &Path, id: &str, member: &str) -> Option<bool> {
        let v = json::parse(&std::fs::read_to_string(dir.join("estado-jogo.json")).unwrap()).unwrap();
        let Some(Value::Arr(items)) = v.get("conquistas") else { panic!() };
        items.iter().find(|i| i.get("id").and_then(Value::as_str) == Some(id)).unwrap().get(member).and_then(Value::as_bool)
    }

    /// A save of another engine's: its 20 done and 12 going come one a second,
    /// with one wait of 14 s: all in the file at once, one notice at the end.
    #[test]
    fn as_do_save_importado_dao_um_aviso_so() {
        let dir = folder("importadas");
        let mut w = worker(&dir);
        let start = Instant::now();
        let after = |s: u64| start + Duration::from_secs(s);
        assert!(loads(&mut w, start).is_empty());
        let mut at = 37;
        for id in 1..=32 {
            let percent = if id <= 20 { 100 } else { 30 };
            assert!(w.round_at(vec![request(&id.to_string(), percent), Msg::Second(Second::default())].into_iter(), after(at)).is_empty(), "{id}");
            if id <= 20 {
                assert_eq!((said(&dir, &format!("jogo.{id}"), "importada"), said(&dir, &format!("jogo.{id}"), "avisada")), (Some(true), Some(false)), "written at once");
            }
            at += if id == 10 { 14 } else { 1 };
        }
        assert!(w.round_at(std::iter::empty(), after(at + 18)).is_empty());
        let got = w.round_at(std::iter::empty(), after(at + 20));
        assert_eq!(got.len(), 1);
        assert!(from_save(&got[0].id) && got[0].title.contains("20") && !got[0].example, "{:?}", got[0]);
        assert_eq!(kept(&dir).game.values().filter(|g| g.imported && g.unlocked.is_some()).count(), 20);
        // Shown: all of them told, and nothing that is no achievement kept.
        w.round_at(vec![Msg::Told(got[0].id.clone())].into_iter(), after(at + 30));
        let s = kept(&dir);
        assert_eq!(s.told.len(), 20);
        assert!(s.told.contains("jogo.20") && s.told.iter().all(|id| !from_save(id)));
        // One earned afterwards: at once, by itself.
        let got = w.round_at(vec![request("40", 100)].into_iter(), after(at + 40));
        assert_eq!(got.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["jogo.40"]);
        assert_eq!(said(&dir, "jogo.40", "importada"), None);
        // The next run, the same save: nothing to say.
        drop(w);
        let mut w = worker(&dir);
        loads(&mut w, start);
        assert!((1..=20).all(|id| w.round_at(vec![request(&id.to_string(), 100)].into_iter(), after(10)).is_empty()));
        assert!(w.round_at(std::iter::empty(), after(60)).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The game closed before the notice: they are in the file, not told, for
    /// the launcher.
    #[test]
    fn fechar_no_meio_nao_perde_nenhuma() {
        let dir = folder("importadas-meio");
        let mut w = worker(&dir);
        let start = Instant::now();
        loads(&mut w, start);
        w.round_at(vec![request("1", 100), request("2", 100)].into_iter(), start);
        drop(w);
        let s = kept(&dir);
        assert!(["1", "2"].iter().all(|id| s.game[*id].imported && s.game[*id].unlocked.is_some()) && s.told.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What is earned is told at once and is no import: in a new game, after
    /// a save of one's own, done while its going was just told, too late.
    #[test]
    fn a_ganha_jogando_continua_avisando_sozinha() {
        let dir = folder("ganhas");
        let mut w = worker(&dir);
        let start = Instant::now();
        let after = |s: u64| start + Duration::from_secs(s);
        let far = || Msg::Event(b"HERO_STAT_1 dimensions={}".to_vec());
        let ids = |got: Vec<Notice>| got.into_iter().map(|n| n.id).collect::<Vec<_>>();
        // A new game: no save read.
        assert_eq!(ids(w.round_at(vec![far(), request("1", 100)].into_iter(), start)), ["jogo.1"]);
        // The game saved by itself after it read: what it tells is of now.
        assert_eq!(ids(w.round_at(vec![Msg::Save(true), Msg::Save(false), far(), request("2", 100)].into_iter(), start)), ["jogo.2"]);
        // A save loaded; one in it at 60 %, then done.
        loads(&mut w, start);
        assert_eq!(ids(w.round_at(vec![request("3", 60), request("3", 100)].into_iter(), after(10))), ["jogo.3"]);
        // Nothing within the time: over.
        loads(&mut w, after(100));
        assert_eq!(ids(w.round_at(vec![request("4", 100)].into_iter(), after(191))), ["jogo.4"]);
        // One's own save, all known but one: that was earned now.
        loads(&mut w, after(200));
        assert!(w.round_at(vec![request("1", 100), request("2", 100), request("5", 100)].into_iter(), after(210)).is_empty());
        assert_eq!(ids(w.round_at(std::iter::empty(), after(231))), ["jogo.5"]);
        assert!(w.state.game.values().all(|g| !g.imported));
        assert_eq!(said(&dir, "jogo.5", "importada"), None);
        assert!(!kept(&dir).game["5"].imported);
        // A save with a single one, nothing known: from the save, by its name.
        drop(w);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("nomes.json"), r#"{"1": {"titulo": "Nome um"}}"#).unwrap();
        let mut w = worker(&dir);
        loads(&mut w, start);
        w.round_at(vec![request("1", 100)].into_iter(), after(10));
        let got = w.round_at(std::iter::empty(), after(31));
        assert!(got.len() == 1 && from_save(&got[0].id) && got[0].title == "Nome um" && got[0].picture == "1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A list the launcher brought from the other engine: quiet, its times
    /// kept; a real time found later takes the place of the import's.
    #[test]
    fn a_data_de_verdade_vence_a_da_importacao() {
        let dir = folder("data-importada");
        let history = |items: &str| std::fs::write(dir.join(HISTORY_FILE), format!(r#"{{"versao":1,"conquistas":[{items}]}}"#)).unwrap();
        history(r#"{"id":"jogo.1","desbloqueadaEm":"2026-11-20T10:00:00+00:00"},{"id":"jogo.2","desbloqueadaEm":"2026-12-20T10:00:00Z","importada":true}"#);
        let mut w = worker(&dir);
        let start = Instant::now();
        loads(&mut w, start);
        w.round_at(["1", "2", "3", "4"].map(|id| request(id, 100)).into_iter(), start);
        let got = w.round_at(std::iter::empty(), start + Duration::from_secs(21));
        assert!(got.len() == 1 && got[0].title.contains('2'), "only 3 and 4");
        assert_eq!(w.state.game["1"], Game { percent: 100, unlocked: Some("2026-11-20T10:00:00+00:00".into()), imported: false });
        assert!(w.state.game["2"].imported && w.state.game["3"].imported);
        // The launcher's copy of ours, without the member, changes nothing.
        let ours = w.state.game["3"].unlocked.clone().unwrap();
        history(&format!(r#"{{"id":"jogo.3","desbloqueadaEm":"{ours}"}},{{"id":"jogo.4","desbloqueadaEm":"2026-12-01T00:00:00Z"}}"#));
        w.round(std::iter::empty());
        assert!(w.state.game["3"].imported);
        assert_eq!(w.state.game["4"], Game { percent: 100, unlocked: Some("2026-12-01T00:00:00Z".into()), imported: false });
        assert_eq!(kept(&dir).game["4"], w.state.game["4"], "and it stays");
        assert!(before("2026-12-01T00:00:00Z", NOW) && !before("2026-12-01T00:00:00-03:00", NOW) && !before(NOW, NOW));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The names file busy for a moment (the launcher writing it, an
    /// antivirus) does not leave the rest of the run with "Conquista #N"; the
    /// points, written after the names, are taken in too.
    #[cfg(windows)]
    #[test]
    fn nomes_ocupados_nao_se_perdem_e_os_pontos_chegam_depois() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = folder("nomes-ocupados");
        let names = dir.join("nomes.json");
        std::fs::write(&names, r#"{"3": {"titulo": "Nome"}}"#).unwrap();
        let mut w = worker(&dir);
        std::fs::write(&names, r#"{"3": {"titulo": "Nome novo"}}"#).unwrap();
        let held = std::fs::File::options().read(true).share_mode(0).open(&names).unwrap();
        w.round(std::iter::empty());
        assert_eq!(w.notice("jogo.3", false).title, "Nome", "kept while the file is busy");
        drop(held);
        w.round(std::iter::empty());
        assert_eq!(w.notice("jogo.3", false).title, "Nome novo");
        std::fs::write(dir.join(POINTS_FILE), r#"{"3": 20}"#).unwrap();
        w.round(std::iter::empty());
        assert_eq!(w.notice("jogo.3", false).points, Some(20));
        // Removed by the player: they go.
        std::fs::remove_file(&names).unwrap();
        w.round(std::iter::empty());
        assert!(w.names.0.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What another game wrote is taken in and passed to the launcher's file,
    /// not written back to the engine's (two open games would answer each
    /// other's writing every second).
    #[test]
    fn o_que_o_outro_jogo_gravou_nao_e_regravado() {
        let dir = folder("eco");
        let (mut a, mut b) = (worker(&dir), worker(&dir));
        a.round(std::iter::empty());
        b.round(std::iter::empty());
        a.round(vec![request("3", 100), Msg::Second(second(60))].into_iter());
        let wrote = std::fs::read(dir.join(ENGINE_FILE)).unwrap();
        b.round(vec![Msg::Second(second(60))].into_iter());
        assert!(b.state.game["3"].unlocked.is_some() && b.written_contract.contains("jogo.3"));
        assert!(std::fs::read(dir.join(ENGINE_FILE)).unwrap() == wrote, "nothing of its own to write yet");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The history with `ids` of the title's unlocked, all but the last on
    /// the day before; `more` as it is.
    fn all_but(dir: &Path, ids: std::ops::RangeInclusive<u32>, more: &str) {
        let items: Vec<String> = ids.map(|id| format!(r#"{{"id":"jogo.{id}","desbloqueadaEm":"2026-12-08T10:00:{:02}+00:00"}}"#, id % 60)).collect();
        std::fs::write(dir.join(HISTORY_FILE), format!(r#"{{"versao":1,"conquistas":[{}{more}]}}"#, items.join(","))).unwrap();
    }

    fn ids(got: &[Notice]) -> Vec<&str> {
        got.iter().map(|n| n.id.as_str()).collect()
    }

    /// The last of the title's: its notice, then the platinum's, once; in the
    /// launcher's file with its time, and never again: the same report, the
    /// next run, another save.
    #[test]
    fn a_platina_sai_uma_vez_depois_da_ultima() {
        let dir = folder("platina");
        all_but(&dir, 1..=53, "");
        let mut w = worker(&dir);
        assert!(w.round(std::iter::empty()).is_empty(), "one is missing");
        assert!(w.round(vec![request("54", 99)].into_iter()).is_empty());
        assert!(!std::fs::read_to_string(dir.join("estado-jogo.json")).unwrap().contains(PLATINUM), "nothing of it before");
        let got = w.round(vec![request("54", 100)].into_iter());
        assert_eq!(ids(&got), ["jogo.54", PLATINUM]);
        assert_eq!((got[1].picture.as_str(), got[1].points, got[1].example), (PLATINUM, None, false));
        assert_eq!(w.state.platinum.as_ref().unwrap().unlocked, w.state.game["54"].unlocked);
        assert_eq!((said(&dir, PLATINUM, "avisada"), said(&dir, PLATINUM, "importada")), (Some(false), None));
        w.round(vec![Msg::Told(PLATINUM.into())].into_iter());
        assert_eq!(said(&dir, PLATINUM, "avisada"), Some(true));
        assert!(w.round(vec![request("54", 100), request("1", 100)].into_iter()).is_empty());
        drop(w);
        let mut w = worker(&dir);
        assert!(w.round(vec![request("54", 100)].into_iter()).is_empty(), "the next run");
        assert_eq!(kept(&dir).platinum, w.state.platinum);
        assert!(!w.state.favela.contains_key(PLATINUM), "in no count of FAVELA's");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Who had them all before this version: at the first opening, with the
    /// time of the last one; the title's own number for it is not asked for.
    #[test]
    fn quem_ja_tinha_tudo_ganha_na_primeira_abertura() {
        let dir = folder("platina-antiga");
        std::fs::write(dir.join("nomes.json"), r#"{"1": {"titulo": "Um"}, "1000": {"titulo": "A do jogo"}}"#).unwrap();
        all_but(&dir, 1..=54, "");
        let mut w = worker(&dir);
        assert_eq!(ids(&w.round(std::iter::empty())), [PLATINUM]);
        let p = w.state.platinum.clone().unwrap();
        assert_eq!((p.unlocked.as_deref(), p.imported), (Some("2026-12-08T10:00:54+00:00"), false));
        assert!(w.round(std::iter::empty()).is_empty());
        // The title's own, reported later, is told as any other, by itself.
        assert_eq!(ids(&w.round(vec![request("1000", 100)].into_iter())), ["jogo.1000"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Never with a list that is not whole: all of a short catalogue, all of
    /// those seen, or one more that the title or the catalogue has.
    #[test]
    fn lista_incompleta_nao_da_platina() {
        let dir = folder("platina-incompleta");
        let mut w = worker(&dir);
        assert_eq!(ids(&w.round(vec![request("1", 100)].into_iter())), ["jogo.1"], "1 of 1 seen");
        std::fs::write(dir.join("nomes.json"), r#"{"1": {"titulo": "Um"}, "2": {"titulo": "Dois"}}"#).unwrap();
        assert_eq!(ids(&w.round(vec![request("2", 100)].into_iter())), ["jogo.2"], "2 of a catalogue cut at 2");
        drop(w);
        // 54 done, none of them the 9th: the title's own does not stand for it.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        all_but(&dir, 1..=8, &(10..=54).map(|id| format!(r#",{{"id":"jogo.{id}","desbloqueadaEm":"2026-12-08T10:00:00Z"}}"#)).collect::<String>());
        let mut w = worker(&dir);
        assert_eq!(ids(&w.round(vec![request("1000", 100)].into_iter())), ["jogo.1000"]);
        assert!(w.state.platinum.is_none());
        // The 9th done, but there is a 55th by now: seen going, then named.
        assert_eq!(ids(&w.round(vec![request("55", 10), request("9", 100)].into_iter())), ["jogo.9"]);
        std::fs::write(dir.join("nomes.json"), r#"{"56": {"titulo": "Nova"}}"#).unwrap();
        assert_eq!(ids(&w.round(vec![request("55", 100)].into_iter())), ["jogo.55"]);
        assert_eq!(ids(&w.round(vec![request("56", 100)].into_iter())), ["jogo.56", PLATINUM]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The names are there and do not read as such (cut in the middle): how
    /// many there are is not known, so nothing is given until they do. Nor
    /// while the history is not the one read: the launcher may have given it.
    #[test]
    fn com_um_arquivo_que_nao_abriu_a_platina_espera() {
        let dir = folder("platina-espera");
        std::fs::write(dir.join("nomes.json"), r#"{"55": {"titulo": "No"#).unwrap();
        all_but(&dir, 1..=54, "");
        let mut w = worker(&dir);
        assert!(w.round(std::iter::empty()).is_empty() && w.state.platinum.is_none());
        w.names_whole = true;
        assert!(w.all_read());
        w.history_seen = None;
        assert!(!w.all_read());
        std::fs::write(dir.join("nomes.json"), r#"{"54": {"titulo": "A última de todas"}, "x": {}}"#).unwrap();
        assert_eq!(ids(&w.round(std::iter::empty())), [PLATINUM]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The save's had no time; the achievements' own come later, in the
    /// history: the platinum takes the last one's, with no other notice.
    #[test]
    fn a_platina_importada_ganha_a_data_quando_ela_chega() {
        let dir = folder("platina-data");
        let mut w = worker(&dir);
        let start = Instant::now();
        loads(&mut w, start);
        for id in 1..=54u64 {
            w.round_at(vec![request(&id.to_string(), 100)].into_iter(), start + Duration::from_secs(id));
        }
        assert_eq!(w.round_at(std::iter::empty(), start + Duration::from_secs(80)).len(), 2);
        assert!(w.state.platinum.as_ref().unwrap().imported);
        all_but(&dir, 1..=54, "");
        assert!(w.round_at(std::iter::empty(), start + Duration::from_secs(81)).is_empty());
        let real = Some(Game { percent: 100, unlocked: Some("2026-12-08T10:00:54+00:00".into()), imported: false });
        assert_eq!((&w.state.platinum, &kept(&dir).platinum), (&real, &real));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The title's list grows after it was had: it stays, and there is no
    /// second one when the new are done.
    #[test]
    fn conquistas_novas_nao_tiram_a_platina() {
        let dir = folder("platina-novas");
        all_but(&dir, 1..=54, "");
        let mut w = worker(&dir);
        assert_eq!(ids(&w.round(std::iter::empty())), [PLATINUM]);
        let had = w.state.platinum.clone();
        std::fs::write(dir.join("nomes.json"), r#"{"55": {"titulo": "Nova"}}"#).unwrap();
        assert!(w.round(vec![request("55", 40)].into_iter()).is_empty());
        assert_eq!((&w.state.platinum, said(&dir, PLATINUM, "avisada")), (&had, Some(false)));
        assert_eq!(ids(&w.round(vec![request("55", 100)].into_iter())), ["jogo.55"]);
        assert_eq!(w.state.platinum, had);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A save with all of them, from another engine: the save's notice, then
    /// the platinum's, marked as come with it. Its real time, found later in
    /// the history, takes that one's place, with no other notice.
    #[test]
    fn a_platina_de_um_save_importado_e_marcada() {
        let dir = folder("platina-importada");
        let mut w = worker(&dir);
        let start = Instant::now();
        loads(&mut w, start);
        for id in 1..=54u64 {
            assert!(w.round_at(vec![request(&id.to_string(), 100)].into_iter(), start + Duration::from_secs(id)).is_empty(), "not before the save's notice");
        }
        let got = w.round_at(std::iter::empty(), start + Duration::from_secs(80));
        assert!(got.len() == 2 && from_save(&got[0].id) && got[1].id == PLATINUM, "{got:?}");
        assert_ne!(got[1].about, w.notice(PLATINUM, true).about, "it says where it came from");
        assert!(w.state.platinum.as_ref().unwrap().imported);
        assert_eq!(said(&dir, PLATINUM, "importada"), Some(true));
        std::fs::write(dir.join(HISTORY_FILE), format!(r#"{{"versao":1,"conquistas":[{{"id":"{PLATINUM}","desbloqueadaEm":"2026-12-01T00:00:00Z"}}]}}"#)).unwrap();
        assert!(w.round_at(std::iter::empty(), start + Duration::from_secs(81)).is_empty());
        assert_eq!(kept(&dir).platinum, Some(Game { percent: 100, unlocked: Some("2026-12-01T00:00:00Z".into()), imported: false }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The launcher (or a cloud copy on a new PC) had it: known, quiet here
    /// and not marked as shown; without the rest of the list too.
    #[test]
    fn a_platina_do_lancador_nao_sai_de_novo_no_jogo() {
        let dir = folder("platina-do-lancador");
        all_but(&dir, 1..=54, &format!(r#",{{"id":"{PLATINUM}","desbloqueadaEm":"2026-12-08T10:00:54+00:00"}}"#));
        let mut w = worker(&dir);
        assert!(w.round(vec![request("54", 100)].into_iter()).is_empty());
        assert_eq!(said(&dir, PLATINUM, "avisada"), Some(false), "the launcher may still have it waiting");
        // Two games at once: one platinum, the first's.
        let mut other = State { platinum: Some(Game { percent: 100, unlocked: Some(LATER.into()), imported: true }), ..State::default() };
        other.take_in(&w.state);
        assert_eq!(other.platinum, w.state.platinum);
        w.state.take_in(&State::default());
        assert!(w.state.platinum.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Operator's proof: the platinum's notice as an example, nothing
    /// unlocked nor written.
    #[test]
    fn o_exemplo_da_platina_nao_desbloqueia() {
        let dir = folder("platina-exemplo");
        let mut w = worker(&dir);
        let got = w.round(vec![Msg::Example(PLATINUM.into())].into_iter());
        assert!(ids(&got) == [PLATINUM] && got[0].example && got[0].picture == PLATINUM);
        w.round(vec![Msg::Second(second(60))].into_iter());
        assert!(w.state.platinum.is_none() && !std::fs::read_to_string(dir.join(ENGINE_FILE)).unwrap().contains("platina"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_conta_nao_vai_para_o_log() {
        let text = r#"{"userId" : "2533274","titleId":20,"xuid":123,"achievements":[{"id":"3"}],"Gamertag":"Fulano"} ação"#;
        assert_eq!(masked(text), r#"{"userId" : "***","titleId":20,"xuid":"***","achievements":[{"id":"3"}],"Gamertag":"***"} ação"#);
        assert_eq!(masked("sem nada"), "sem nada");
        assert_eq!(masked(r#"{"userId":"cortado"#), r#"{"userId":"***""#);
    }
}
