//! `LARP_SETTINGS_ADOPT=1` (off unless given; Motor FAVELA, 09/12/2026): an
//! option the player changes in the title's own menu is adopted, and written
//! to the settings file; and the file changed from outside while the title
//! runs (the launcher) is read again.
//!
//! Without the switch (as before): at every apply of the title's settings
//! our values are put into the block again, so a change made in the title's
//! menu to an option the file sets is undone at once, and one made to an
//! option the file leaves at `default` lasts the run and never reaches the
//! file.
//!
//! With it, our values are imposed at the title's first apply, at an apply
//! that a change of ours asked for (the F10 menu, the file read again), and
//! for the options a variable of the environment fixes, the ray options held
//! without the host's rays and the ones that only take effect at a start.
//! Otherwise a value in the block that is neither what the last apply left
//! there nor ours is the player's: it becomes the option's value for this
//! run and for the file.
//!
//! What is taken for the player's is kept narrow, since the title applies
//! settings of its own too (what it stored, more than once while it
//! starts; perhaps a session it loads):
//! * not before [`ARM`] from the first apply;
//! * only in an apply that comes [`QUIET`] or more after the one before (a
//!   player's confirmation is one apply; the title's own come in a row);
//! * not if more than [`MOST`] options differ at once (a whole stored block,
//!   not a row of a menu).
//!
//! The file is written by a thread of ours, never by the title's, with the
//! settings' state held as the F10 menu holds it when it writes: the keys
//! adopted are set in the file as it is on the disk then (every other line
//! stays: other comments, unknown keys, what the launcher wrote), through a
//! new file put in its place. The same thread reads the file once a second;
//! a text that differs from the last is acted on only when two looks in a
//! row read the same (a file being written is not taken half made), and is
//! never empty.
//!
//! (The writing goes through the file's lines as the F10 menu's does: line
//! ends become LF and a byte order mark is dropped. A change from outside
//! read once and not yet twice is lost if the F10 menu writes in between:
//! the menu writes the whole file from what it has.)
//!
//! Not known from here (the title was not run to write this): which applies
//! the title makes by itself once it runs: one that comes alone, late, and
//! differs from ours in few options cannot be told from the player's. So
//! `LARP_SETTINGS_ADOPT=watch` adopts nothing and writes nothing: the log
//! says of every apply what would have been adopted, for a run with the
//! player to be read before the switch is ever given as `1`. The log says
//! of every adoption what was adopted, and of every apply held back for
//! being too wide.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use larp_game::settings::{Page, SETTINGS, Setting, Target, When};

use super::{Pick, QUEUED, State, file};

/// What the switch says: nothing (as before), watching (the applies are
/// followed and what would be adopted is logged), or adopting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Off,
    Watch,
    On,
}

fn mode_of(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        Some("1") => Mode::On,
        Some("watch") => Mode::Watch,
        _ => Mode::Off,
    }
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| mode_of(std::env::var("LARP_SETTINGS_ADOPT").ok().as_deref()))
}

/// Whether the applies are followed at all (adopting or watching).
pub(super) fn on() -> bool {
    mode() != Mode::Off
}

/// Whether only the log says what would be adopted.
pub(super) fn watching() -> bool {
    mode() == Mode::Watch
}

/// From the title's first apply until a value in the block is taken for the
/// player's.
const ARM: Duration = Duration::from_secs(15);
/// An apply this long after the one before may be the player's.
const QUIET: Duration = Duration::from_secs(3);
/// More options than this differing in one apply are not the player's.
pub(super) const MOST: usize = 3;
/// How often the file is looked at.
const LOOK: Duration = Duration::from_secs(1);

/// A key adopted, to be written: the key, its text and its page.
pub(super) type Change = (&'static str, &'static str, Page);

#[derive(Default)]
struct Adopt {
    /// The title's first apply, and the last one in which nothing was
    /// adopted (the title's own, or ours: the player's presses in a row
    /// are not held against each other).
    first: Option<Instant>,
    latest: Option<Instant>,
    /// What a change of ours gave to the title and no apply showed yet: an
    /// option's place and the value. An apply that shows it is ours for
    /// that option, whenever it comes.
    ours: Vec<(usize, f64)>,
    /// What each option's field held when the last apply was done with (by
    /// the option's place in `SETTINGS`).
    last: Vec<Option<f64>>,
    /// Adopted and not written yet.
    dirty: Vec<Change>,
    /// The file's text as last read from or written to the disk and acted
    /// on.
    seen: Option<String>,
    /// A text read that differs from [`Adopt::seen`], not acted on yet.
    unsettled: Option<String>,
}

static ADOPT: Mutex<Option<Adopt>> = Mutex::new(None);

/// (Taken after `super::STATE` where both are held, never before it.)
fn adopt() -> std::sync::MutexGuard<'static, Option<Adopt>> {
    ADOPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// What an apply does of one option.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Verdict {
    /// The block keeps what it has; it is the title's own value.
    Leave,
    /// Our value goes into the block.
    Impose(f64),
    /// What the block has is the player's choice.
    Adopt,
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-4
}

/// What an apply does of an option whose field holds `was`, held `last` at
/// the end of the apply before, and for which we have `want` (`None`: the
/// title's own). `adopting`: the switch is on and this apply may be the
/// player's; `ours`: this apply was asked for by a change of ours; `fixed`:
/// the option is never adopted (the environment, a held ray option, one
/// that waits for a start).
pub(super) fn decide(adopting: bool, ours: bool, fixed: bool, was: f64, last: Option<f64>, want: Option<f64>) -> Verdict {
    let changed = adopting && !ours && !fixed && last.is_some_and(|last| !same(was, last));
    match want {
        None if changed => Verdict::Adopt,
        Some(v) if changed && !same(was, v) => Verdict::Adopt,
        _ => unadopted(want),
    }
}

/// What an apply does of an option with nothing adopted: ours imposed, the
/// title's own left.
pub(super) fn unadopted(want: Option<f64>) -> Verdict {
    want.map_or(Verdict::Leave, Verdict::Impose)
}

/// The verdicts of one apply, with those that adopt taken back
/// ([`unadopted`], by each one's `want`) if they are more than [`MOST`]:
/// whether they were.
pub(super) fn narrowed(verdicts: &mut [(Verdict, Option<f64>)]) -> bool {
    let wide = verdicts.iter().filter(|v| v.0 == Verdict::Adopt).count() > MOST;
    if wide {
        for v in verdicts.iter_mut().filter(|v| v.0 == Verdict::Adopt) {
            v.0 = unadopted(v.1);
        }
    }
    wide
}

/// The choice of `def` whose number is `v`, if one is.
pub(super) fn choice_of(def: &Setting, v: f64) -> Option<usize> {
    def.choices.iter().position(|c| same(c.value, v))
}

/// Whether an apply `since_first` after the first and `since_latest` after
/// the one before may hold the player's changes.
fn may_adopt(since_first: Duration, since_latest: Option<Duration>) -> bool {
    since_first >= ARM && since_latest.is_some_and(|quiet| quiet >= QUIET)
}

/// An apply begins: whether values may be adopted in it, what a change of
/// ours gave and no apply showed yet, and what each option's field held at
/// the end of the apply before. Nothing but a flag with the switch off.
pub(super) fn begin() -> (bool, Vec<(usize, f64)>, Vec<Option<f64>>) {
    if !on() {
        return (false, Vec::new(), Vec::new());
    }
    let now = Instant::now();
    let mut guard = adopt();
    let a = guard.get_or_insert_with(Adopt::default);
    let first = *a.first.get_or_insert(now);
    let adopting = may_adopt(now - first, a.latest.map(|latest| now - latest));
    (adopting, a.ours.clone(), a.last.clone())
}

/// Whether option `index`, whose field holds `was`, shows what a change of
/// ours gave (`ours`: [`begin`]'s).
pub(super) fn is_ours(ours: &[(usize, f64)], index: usize, was: f64) -> bool {
    ours.iter().any(|(i, v)| *i == index && same(*v, was))
}

/// An apply ends: what each option's field holds now (`held`: an option's
/// place and its value), and what was adopted in it.
pub(super) fn end(held: &[(usize, f64)], adopted: Vec<Change>) {
    if !on() {
        return;
    }
    {
        let mut guard = adopt();
        let a = guard.get_or_insert_with(Adopt::default);
        // (An apply that adopted is the player's: the next press, soon
        // after, may be too.)
        if adopted.is_empty() {
            a.latest = Some(Instant::now());
        }
        // What of ours this apply showed is no longer awaited.
        a.ours.retain(|(index, value)| !held.iter().any(|(i, v)| i == index && same(*v, *value)));
        a.last.resize(SETTINGS.len(), None);
        for (index, value) in held {
            if let Some(slot) = a.last.get_mut(*index) {
                *slot = Some(*value);
            }
        }
        a.dirty.extend(adopted);
    }
    worker();
}

/// A change of ours is about to be given to the title's settings manager
/// (`given`: each option's place and the value put for it): the apply that
/// shows those values is ours.
pub(super) fn ours_coming(given: &[(usize, f64)]) {
    if on()
        && let Some(a) = adopt().as_mut()
    {
        a.ours.retain(|(index, _)| !given.iter().any(|(i, _)| i == index));
        a.ours.extend_from_slice(given);
    }
}

/// The manager took no change: no apply follows for `given`.
pub(super) fn ours_cancelled(given: &[(usize, f64)]) {
    if on()
        && let Some(a) = adopt().as_mut()
    {
        a.ours.retain(|(index, _)| !given.iter().any(|(i, _)| i == index));
    }
}

/// `disk` (the file's text) with `changes` set in it: every other line
/// stays as it is.
pub(super) fn merged(disk: &str, changes: &[Change]) -> String {
    let mut file = file::File::parse(disk);
    for (key, text, page) in changes {
        file.set(key, text, *page);
    }
    file.text()
}

/// The value of every option in `file` (by the option's place in
/// `SETTINGS`): the last line of its key, as the start reads it. `None`
/// where a line's value is none of the option's (it is left as it is).
pub(super) fn picks(file: &file::File) -> Vec<Option<Pick>> {
    let mut picks: Vec<Option<Pick>> = vec![Some(None); SETTINGS.len()];
    // FAVELA: the old borderless line read as `display_mode`, as `super::load` reads it (else the
    // first look would take the file's `default` for a change and undo the start's mode).
    let has_display_mode = file.entries().any(|e| e.key == larp_game::settings::DISPLAY_MODE_KEY);
    for e in file.entries() {
        let Some((key, value)) = super::legacy_entry(e.key, e.value, has_display_mode) else { continue };
        if let Some(i) = SETTINGS.iter().position(|s| s.key == key) {
            picks[i] = super::parse(&SETTINGS[i], value);
        }
    }
    picks
}

/// What a look does of the text it read (`disk`; `None`: the file is not
/// there), given the text last acted on, the one read and not acted on yet,
/// and whether something adopted waits to be written.
#[derive(Debug, PartialEq)]
pub(super) enum Look {
    /// Nothing to do.
    Rest,
    /// The text is not to be trusted yet (it differs from the last, and was
    /// not read twice; or it is empty): remembered, looked at again.
    Wait,
    /// The text is taken: what is adopted is set in it and written, and what
    /// differs in it from ours is taken from it.
    Take,
}

pub(super) fn look_of(disk: Option<&str>, seen: Option<&str>, unsettled: Option<&str>, dirty: bool) -> Look {
    match disk {
        // No file: what is adopted goes into a new one, from ours.
        None => {
            if dirty {
                Look::Take
            } else {
                Look::Rest
            }
        }
        Some(text) if text.trim().is_empty() => Look::Wait,
        Some(text) if seen == Some(text) => {
            if dirty {
                Look::Take
            } else {
                Look::Rest
            }
        }
        // The first look, or a text that differs: twice the same.
        Some(text) if unsettled == Some(text) => Look::Take,
        Some(_) => Look::Wait,
    }
}

/// The thread that writes what was adopted and reads the file again; made
/// at the first apply with the switch on.
fn worker() {
    static MADE: OnceLock<()> = OnceLock::new();
    MADE.get_or_init(|| {
        let made = std::thread::Builder::new().name("larp: settings file".into()).spawn(|| {
            loop {
                std::thread::sleep(LOOK);
                look();
            }
        });
        if let Err(e) = made {
            tracing::warn!("settings: no thread for the settings file ({e}): nothing adopted is written");
        }
    });
}

/// One look of the worker. With the settings' state held from the reading
/// to the writing, as the F10 menu holds it when it writes: no other writer
/// of ours comes in between.
fn look() {
    let mut guard = super::state();
    let Some(s) = guard.as_mut() else { return };
    // FAVELA (13/12): a file not read at the start gets the changes made since
    // put into it first (or stays as it is while it still cannot be read).
    if s.unread && super::write_file(s).is_err() {
        return;
    }
    // (The F10 menu's change of the last moments goes first: what is read
    // below takes the place of the state's file.)
    if super::menu::save_pending(s) {
        return;
    }
    // (Not UTF-8 is read as Windows-1252, as the start reads it.)
    let disk = match super::read_text(&s.path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        // (Held open by another program, or not text: looked at again.)
        Err(_) => return,
    };
    let (dirty, verdict, seen) = {
        let mut adopt = adopt();
        let Some(a) = adopt.as_mut() else { return };
        let verdict = look_of(disk.as_deref(), a.seen.as_deref(), a.unsettled.as_deref(), !a.dirty.is_empty());
        // (A text like the last one ends whatever was being waited for.)
        if disk.as_deref() == a.seen.as_deref() {
            a.unsettled = None;
        }
        match verdict {
            Look::Rest => return,
            Look::Wait => {
                a.unsettled = disk;
                return;
            }
            Look::Take => {}
        }
        a.unsettled = None;
        (std::mem::take(&mut a.dirty), verdict, a.seen.clone())
    };
    debug_assert_eq!(verdict, Look::Take);
    // What is adopted goes into the file as the option is NOW: the F10 menu
    // may have changed it again since (it writes the file itself then).
    // (A line that is no option, which a change of console set and a failed
    // writing gave back, is written as it was.)
    let dirty: Vec<Change> = dirty
        .into_iter()
        .map(|(key, text, page)| match s.opts.iter().find(|o| o.def.key == key) {
            Some(o) => (key, o.wanted.map_or("default", |i| o.def.choices[i].text), page),
            None => (key, text, page),
        })
        .collect();
    // What the file has that we do not, if the file changed (the first look,
    // or a change from outside; not for what is adopted, newer than the
    // file), then what is adopted into the file.
    let outside = disk.is_some() && disk != seen;
    let base = disk.unwrap_or_else(|| s.file.text());
    let mut dirty = dirty;
    let adopted = dirty.len();
    if outside {
        let keys: Vec<&str> = dirty.iter().map(|change| change.0).collect();
        // (What another console took along goes into the file as what is
        // adopted does.)
        let followed = read_again(s, &file::File::parse(&base), &keys);
        dirty.extend(followed);
    }
    let text = if dirty.is_empty() { base } else { merged(&base, &dirty) };
    if !dirty.is_empty() {
        static WARNED: AtomicBool = AtomicBool::new(false);
        match super::save(&s.path, &text) {
            Ok(()) => {
                let said = |changes: &[Change]| changes.iter().map(|(key, text, _)| format!("{key}={text}")).collect::<Vec<_>>().join(", ");
                let (from_menu, along) = dirty.split_at(adopted);
                let mut what = Vec::new();
                if !from_menu.is_empty() {
                    what.push(format!("adopted from the title's menu: {}", said(from_menu)));
                }
                if !along.is_empty() {
                    what.push(format!("taken along with the console read from the disk: {}", said(along)));
                }
                println!("settings       written to {}: {}", s.path.display(), what.join("; "));
                WARNED.store(false, Ordering::Relaxed);
            }
            Err(e) => {
                if !WARNED.swap(true, Ordering::Relaxed) {
                    tracing::warn!("settings: {} not written ({e}): what was adopted is tried again", s.path.display());
                }
                if let Some(a) = adopt().as_mut() {
                    a.dirty.splice(0..0, dirty);
                }
                return;
            }
        }
    }
    s.file = file::File::parse(&text);
    s.menu.synced = Some(s.file.text());
    // (The disk's text, read now: what was not read at the start is.)
    s.unread = false;
    if let Some(a) = adopt().as_mut() {
        a.seen = Some(text);
    }
}

/// The file as it is on the disk (`file`): every option whose value differs
/// from ours is changed as the F10 menu changes one, but for the writing,
/// its note of a restart and its drawing. Not the keys in `but` (adopted
/// since, and not in the file yet), and not what the environment fixes
/// (only the file's value is noted, as the menu refuses those).
///
/// If the console changed and no quality option with it (a console written
/// alone: by hand, or a launcher that does not carry the preset; the
/// launcher of 09/12 writes the preset's lines with the console), the
/// graphics preset follows it as in the F10 menu: the lines that sets are
/// given back, to be written into the file. Only when adopting
/// (`LARP_SETTINGS_ADOPT=1`): watching writes nothing, and what the
/// launcher (which watches) wrote stays as it wrote it.
fn read_again(s: &mut State, file: &file::File, but: &[&str]) -> Vec<Change> {
    let was_series_s = super::api::series_s(s);
    let quality = larp_game::profiles::quality_keys();
    let mut quality_changed = false;
    let live = s.live;
    let mut taken = Vec::new();
    let mut upscaler = false;
    for (o, pick) in s.opts.iter_mut().zip(picks(file)) {
        let Some(pick) = pick else { continue };
        if o.wanted == pick || but.contains(&o.def.key) {
            continue;
        }
        let was = o.text(o.wanted);
        o.wanted = pick;
        let when = if o.env.is_some() {
            "fixed by the environment in this run"
        } else {
            match o.when(live) {
                When::Now | When::Reset if !o.def.target.in_block() => {
                    o.running = pick;
                    super::ours_from(o.def.target, pick.map(|i| o.def.choices[i].value), larp_gpu::DisplayFrom::Watch);
                    "at once, by the layer"
                }
                When::Now | When::Reset => {
                    o.queued = Some(pick);
                    QUEUED.store(true, Ordering::Release);
                    "at once"
                }
                When::Start(_) => "at the next start",
            }
        };
        upscaler |= o.def.target == Target::Upscaler && o.env.is_none();
        quality_changed |= quality.contains(&o.def.key);
        taken.push(format!("{} {} -> {} ({when})", o.def.key, was, o.text(pick)));
    }
    // (Watching writes nothing: the launcher, which watches, writes the
    // preset's lines with the console itself.)
    let (followed, set) = if watching() || quality_changed || super::api::series_s(s) == was_series_s {
        (larp_game::profiles::Follow::Same, Vec::new())
    } else {
        // The file's own lines (`profile`, the custom kept) as the disk has
        // them, not as they were: what came from outside with the console
        // is what is followed. (`look` takes the file from the disk after
        // this anyway.)
        s.file = file.clone();
        super::api::follow_console_in(s, was_series_s)
    };
    // (As the F10 menu does: another upscaler asks the title's TAA again.)
    if upscaler
        && live
        && let Some(taa) = s.opts.iter_mut().find(|o| o.def.key == "taa")
        && taa.wanted.is_none()
        && taa.running.is_none()
        && taa.env.is_none()
    {
        taa.queued = Some(None);
        QUEUED.store(true, Ordering::Release);
    }
    if !taken.is_empty() {
        println!("settings       {} changed on the disk: {}{}", s.path.display(), taken.join(", "), super::api::follow_said(followed));
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_the_switch_or_before_the_start_is_over_ours_is_imposed_as_ever() {
        // (adopting false.)
        assert_eq!(decide(false, false, false, 2.0, Some(1.0), Some(1.0)), Verdict::Impose(1.0));
        assert_eq!(decide(false, false, false, 2.0, Some(1.0), None), Verdict::Leave);
        assert_eq!(decide(false, false, false, 2.0, None, Some(1.0)), Verdict::Impose(1.0));
    }

    #[test]
    fn the_first_apply_has_nothing_before_it_and_imposes() {
        assert_eq!(decide(true, false, false, 2.0, None, Some(1.0)), Verdict::Impose(1.0));
        assert_eq!(decide(true, false, false, 2.0, None, None), Verdict::Leave);
    }

    #[test]
    fn a_value_the_last_apply_did_not_leave_is_the_player_s() {
        // The file says 1, the last apply left 1, the block now has 2.
        assert_eq!(decide(true, false, false, 2.0, Some(1.0), Some(1.0)), Verdict::Adopt);
        // An option at `default`: the title had 0, the player made it 3.
        assert_eq!(decide(true, false, false, 3.0, Some(0.0), None), Verdict::Adopt);
    }

    #[test]
    fn what_did_not_change_is_not_adopted() {
        assert_eq!(decide(true, false, false, 1.0, Some(1.0), Some(1.0)), Verdict::Impose(1.0));
        assert_eq!(decide(true, false, false, 0.0, Some(0.0), None), Verdict::Leave);
        // The block came back with our own value though the apply before left another.
        assert_eq!(decide(true, false, false, 1.0, Some(2.0), Some(1.0)), Verdict::Impose(1.0));
    }

    #[test]
    fn an_apply_of_ours_imposes_and_adopts_nothing() {
        // A change back to `default` puts the title's own value into the block:
        // not the player's.
        assert_eq!(decide(true, true, false, 0.0, Some(2.0), None), Verdict::Leave);
        assert_eq!(decide(true, true, false, 3.0, Some(2.0), Some(1.0)), Verdict::Impose(1.0));
    }

    #[test]
    fn a_fixed_option_is_never_adopted() {
        assert_eq!(decide(true, false, true, 3.0, Some(2.0), Some(1.0)), Verdict::Impose(1.0));
        assert_eq!(decide(true, false, true, 3.0, Some(2.0), None), Verdict::Leave);
    }

    #[test]
    fn the_switch_is_off_unless_it_says_one_or_watch() {
        assert_eq!(mode_of(None), Mode::Off);
        assert_eq!(mode_of(Some("0")), Mode::Off);
        assert_eq!(mode_of(Some("true")), Mode::Off);
        assert_eq!(mode_of(Some(" 1 ")), Mode::On);
        assert_eq!(mode_of(Some("watch")), Mode::Watch);
    }

    #[test]
    fn a_field_that_shows_what_we_gave_is_ours_whenever_it_comes() {
        let ours = [(3usize, 2.0), (7, 0.5)];
        assert!(is_ours(&ours, 3, 2.0));
        assert!(is_ours(&ours, 7, 0.500_01));
        assert!(!is_ours(&ours, 3, 1.0), "another value: the player's");
        assert!(!is_ours(&ours, 4, 2.0), "another option");
        assert!(!is_ours(&[], 3, 2.0));
    }

    #[test]
    fn an_apply_may_be_the_player_s_only_late_and_alone() {
        let s = Duration::from_secs;
        assert!(!may_adopt(s(0), None), "the first apply");
        assert!(!may_adopt(s(14), Some(s(10))), "while the title starts");
        assert!(!may_adopt(s(60), Some(s(1))), "in a row of applies");
        assert!(!may_adopt(s(60), None));
        assert!(may_adopt(s(15), Some(s(3))));
        assert!(may_adopt(s(600), Some(s(120))));
    }

    #[test]
    fn many_options_differing_at_once_are_not_a_row_of_a_menu() {
        let adopt = (Verdict::Adopt, Some(1.0));
        let mut few = vec![adopt; MOST];
        few.push((Verdict::Impose(2.0), Some(2.0)));
        assert!(!narrowed(&mut few));
        assert_eq!(few.iter().filter(|v| v.0 == Verdict::Adopt).count(), MOST);
        let mut many = vec![adopt; MOST + 1];
        many[0].1 = None;
        many.push((Verdict::Leave, None));
        assert!(narrowed(&mut many));
        assert_eq!(many[0].0, Verdict::Leave, "one at `default` is the title's own again");
        assert!(many[1..=MOST].iter().all(|v| v.0 == Verdict::Impose(1.0)), "ours is imposed again");
        assert_eq!(many[MOST + 1].0, Verdict::Leave);
    }

    #[test]
    fn a_value_is_a_choice_by_its_number_or_none() {
        let def = SETTINGS.iter().find(|s| s.choices.len() > 1).expect("an option with choices");
        for (i, c) in def.choices.iter().enumerate() {
            // (The first choice of that number: two may share one.)
            let found = choice_of(def, c.value).expect("its own number");
            assert!(found <= i && same(def.choices[found].value, c.value), "{}", def.key);
        }
        assert_eq!(choice_of(def, 123_456.789), None);
    }

    /// An option whose field is in the title's block (one that can be adopted).
    fn in_block() -> &'static Setting {
        SETTINGS.iter().find(|s| s.target.in_block() && !s.choices.is_empty()).expect("an option of the block")
    }

    #[test]
    fn what_is_adopted_is_set_in_the_file_as_it_is_and_the_other_lines_stay() {
        let def = in_block();
        let disk = format!("; a comment of the player's\n[picture]\n{} = default\nlauncher_only = 7\n\n[layer]\nconsole = series-s\n", def.key);
        let text = merged(&disk, &[(def.key, def.choices[0].text, def.page)]);
        assert!(text.contains("; a comment of the player's\n"));
        assert!(text.contains("launcher_only = 7\n"), "a key we do not know");
        assert!(text.contains("console = series-s\n"), "a key of the launcher's");
        assert!(text.contains(&format!("{} = {}\n", def.key, def.choices[0].text)));
        assert_eq!(text.matches(&format!("{} =", def.key)).count(), 1, "its one line is replaced");
        // Nothing adopted: the file is as it was.
        assert_eq!(merged(&disk, &[]), disk);
    }

    #[test]
    fn a_key_the_file_lacks_goes_into_its_section() {
        let def = in_block();
        let text = merged("[layer]\nconsole = default\n", &[(def.key, "default", def.page)]);
        assert!(text.contains(&format!("[{}]\n{} = default\n", file::section(def.page), def.key)));
        assert!(text.starts_with("[layer]\nconsole = default\n"));
    }

    #[test]
    fn the_file_read_again_gives_each_option_its_last_line_and_default_where_it_has_none() {
        let (at, def) = SETTINGS.iter().enumerate().find(|(_, s)| s.choices.len() > 1).expect("an option with choices");
        let first = def.choices[0].text;
        let text = format!("{} = default\n{} = {first}\nunknown = 3\n", def.key, def.key);
        let picks = picks(&file::File::parse(&text));
        assert_eq!(picks.len(), SETTINGS.len());
        assert_eq!(picks[at], Some(Some(choice_of_text(def, first))), "the last line of the key");
        assert!(picks.iter().enumerate().all(|(i, p)| i == at || *p == Some(None)), "no line: default");
        // A value that is none of the option's leaves it as it is.
        let bad = format!("{} = surely-not-a-value-of-it\n", def.key);
        assert_eq!(super::picks(&file::File::parse(&bad))[at], None);
    }

    /// FAVELA: a file with only the old `borderless` line reads again as the start read it.
    #[test]
    fn the_old_borderless_line_reads_again_as_the_display_mode() {
        use larp_game::settings::DISPLAY_MODE_KEY;
        let (at, def) = SETTINGS.iter().enumerate().find(|(_, s)| s.key == DISPLAY_MODE_KEY).expect("the display mode's option");
        let windowed = def.choices.iter().position(|c| c.text == "windowed").expect("windowed");
        let borderless = def.choices.iter().position(|c| c.text == "borderless").expect("borderless");
        assert_eq!(picks(&file::File::parse("borderless = off\n"))[at], Some(Some(windowed)));
        assert_eq!(picks(&file::File::parse("borderless = on\n"))[at], Some(Some(borderless)));
        // With a `display_mode` line, the old one is not read.
        assert_eq!(picks(&file::File::parse("display_mode = borderless\nborderless = off\n"))[at], Some(Some(borderless)));
    }

    /// The choice the start reads for `text` (the first of that text).
    fn choice_of_text(def: &Setting, text: &str) -> usize {
        def.choices.iter().position(|c| c.text.eq_ignore_ascii_case(text)).expect("a choice")
    }

    #[test]
    fn a_text_that_differs_is_taken_only_when_read_twice_and_never_empty() {
        let (old, new) = ("a = 1\n", "a = 2\n");
        // Nothing changed.
        assert_eq!(look_of(Some(old), Some(old), None, false), Look::Rest);
        // Something adopted: written into the file as it is.
        assert_eq!(look_of(Some(old), Some(old), None, true), Look::Take);
        // The file changed: once is not enough, with or without something to write.
        assert_eq!(look_of(Some(new), Some(old), None, false), Look::Wait);
        assert_eq!(look_of(Some(new), Some(old), None, true), Look::Wait);
        assert_eq!(look_of(Some(new), Some(old), Some("a = "), false), Look::Wait, "still being written");
        assert_eq!(look_of(Some(new), Some(old), Some(new), false), Look::Take);
        assert_eq!(look_of(Some(new), Some(old), Some(new), true), Look::Take);
        // The first look reads twice as well.
        assert_eq!(look_of(Some(old), None, None, false), Look::Wait);
        assert_eq!(look_of(Some(old), None, Some(old), false), Look::Take);
        // An empty file is one being written.
        assert_eq!(look_of(Some(""), Some(old), Some(""), true), Look::Wait);
        assert_eq!(look_of(Some(" \n"), Some(old), Some(" \n"), false), Look::Wait);
        // No file: nothing, unless something is to be written.
        assert_eq!(look_of(None, Some(old), None, false), Look::Rest);
        assert_eq!(look_of(None, Some(old), None, true), Look::Take);
    }
}
