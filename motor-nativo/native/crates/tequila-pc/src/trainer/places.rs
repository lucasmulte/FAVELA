//! The five places the player keeps and goes back to: from one run to the next they are in `settings.ini`, under `[menu]`, by the name and in the
//! words of the FAVELA's other engine (`larp-hle` `mods_engine.rs`, GPL-3.0-or-later), so the ones kept there are here too.
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

pub(super) const PLACES: usize = 5;
/// The line they are kept in.
pub(crate) const KEY: &str = "mods_places";
const SECTION: &str = "menu";
/// Nothing of the map is as far out as this.
const FAR: f32 = 100_000.0;
/// Past this many metres the ground has to be waited for.
const NEAR: f32 = 80.0;

type Places = [Option<[f32; 3]>; PLACES];

struct Kept {
    places: Places,
    /// Which of them the player kept in this run: only these go over what the file has.
    mine: [bool; PLACES],
    /// The file they are kept in; none before the settings are read.
    file: Option<PathBuf>,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { places: [None; PLACES], mine: [false; PLACES], file: None });
/// How often a file that cannot be read when the game begins is tried again, and how many times.
const AGAIN: Duration = Duration::from_secs(2);
const TRIES: usize = 60;
/// The picks of the two rows: which place is kept, and which one is gone to.
pub(super) static KEEP_PICK: AtomicUsize = AtomicUsize::new(0);
pub(super) static GO_PICK: AtomicUsize = AtomicUsize::new(0);

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What both rows call place `at`: its number, and whether nothing is in it yet.
pub(super) fn name(at: usize) -> String {
    let at = at % PLACES;
    if kept().places[at].is_some() { (at + 1).to_string() } else { larp_core::i18n::format("trainer.place.empty", &[&(at + 1)]) }
}

/// Where the row "go" goes; none: nothing is kept there.
pub(super) fn picked() -> Option<[f32; 3]> {
    kept().places[GO_PICK.load(Ordering::Relaxed) % PLACES]
}

/// Whether going from `here` to `there` is too far for the ground there to be loaded already.
pub(super) fn is_far(here: [f32; 3], there: [f32; 3]) -> bool {
    here.iter().zip(there).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() > NEAR * NEAR
}

/// `place` goes where the row "keep" says, and to the file: on a thread of its own, since the title's waits for nobody's disk.
pub(super) fn keep(place: [f32; 3]) {
    let at = KEEP_PICK.load(Ordering::Relaxed) % PLACES;
    {
        let mut kept = kept();
        (kept.places[at], kept.mine[at]) = (Some(place), true);
    }
    write_later();
}

fn write_later() {
    static WRITES: Mutex<()> = Mutex::new(());
    let write = std::thread::Builder::new().name("favela-places".into()).spawn(|| {
        // (As they are by the time it is this one's turn: the last to write has the last.)
        let _one = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
        // (Another program may have the file for a moment, or change it between this one's look and its writing.)
        let tried = write_now().or_else(|_| {
            std::thread::sleep(Duration::from_millis(300));
            write_now()
        });
        if let Err(e) = tried.or_else(|_| {
            std::thread::sleep(Duration::from_secs(1));
            write_now()
        }) {
            this_run_only(&e);
        }
    });
    if let Err(e) = write {
        this_run_only(&e);
    }
}

fn this_run_only(e: &std::io::Error) {
    tracing::warn!("trainer: the places are kept for this run only: {e}");
    super::note("trainer.done.place_this_run".to_owned());
    // (Kept by a key while the game is played, nobody looks at the mods' rows.)
    crate::panels::brief(larp_core::i18n::text("trainer.done.place_this_run"));
}

/// (What the file has is read each time: until then it may have places that were never seen here, and writing would go over them.)
fn write_now() -> std::io::Result<()> {
    let file = kept().file.clone();
    let Some(file) = file else { return Ok(()) };
    take(in_file(&file)?);
    let line = text(&kept().places);
    write_to(&file, &line)
}

/// The places `file` has; an error: it is there and cannot be read now.
fn in_file(file: &Path) -> std::io::Result<Places> {
    let text = crate::settings::read(file)?;
    Ok(text.as_deref().and_then(line_of).map(parse).unwrap_or_default())
}

/// `places` with what the file has (`there`) in every one the player did not keep in this run.
fn join(places: &mut Places, mine: &[bool; PLACES], there: Places) {
    for ((place, mine), there) in places.iter_mut().zip(mine).zip(there) {
        if !mine && there.is_some() {
            *place = there;
        }
    }
}

fn take(there: Places) {
    let mut kept = kept();
    let mine = kept.mine;
    join(&mut kept.places, &mine, there);
}

/// The places the file beside `settings` has; one kept in this run is not replaced.
pub(super) fn load(settings: &Path) {
    let file = settings.with_file_name("settings.ini");
    kept().file = Some(file.clone());
    let Err(e) = in_file(&file).map(take) else { return };
    tracing::warn!("trainer: the places kept before are not read yet: {e}");
    let again = move || {
        for _ in 0..TRIES {
            std::thread::sleep(AGAIN);
            if in_file(&file).map(take).is_ok() {
                return;
            }
        }
        tracing::warn!("trainer: the places kept before cannot be read in this run");
    };
    if let Err(e) = std::thread::Builder::new().name("favela-places-again".into()).spawn(again) {
        tracing::warn!("trainer: the places kept before are not tried again: {e}");
    }
}

/// The whole value of [`KEY`]: a `;` in it parts two places, and begins no comment as it does for every other line.
fn line_of(text: &str) -> Option<&str> {
    let lines = text.trim_start_matches('\u{feff}').lines().filter_map(|line| line.split_once('='));
    lines.filter(|(key, _)| key.trim().eq_ignore_ascii_case(KEY)).map(|(_, value)| value.trim()).next_back()
}

/// `x,y,z` each, `-` for none, joined with `;`.
fn text(places: &Places) -> String {
    places.iter().map(|p| p.map_or_else(|| "-".to_owned(), |[x, y, z]| format!("{x:.2},{y:.2},{z:.2}"))).collect::<Vec<_>>().join(";")
}

/// What [`text`] wrote; one that cannot be read is none.
fn parse(text: &str) -> Places {
    let mut places = [None; PLACES];
    for (place, text) in places.iter_mut().zip(text.split(';')) {
        let number = |n: &str| n.trim().parse::<f32>().ok().filter(|n| n.is_finite() && n.abs() < FAR);
        *place = text.split(',').map(number).collect::<Option<Vec<f32>>>().and_then(|numbers| <[f32; 3]>::try_from(numbers).ok());
    }
    places
}

/// The places as an export has them: a `|` between two, since a `;` begins a comment there. None: nothing is kept.
pub(crate) fn shared() -> Option<String> {
    let kept = kept();
    kept.places.iter().any(Option::is_some).then(|| text(&kept.places).replace(';', "|"))
}

/// Whether `line` is what [`shared`] writes.
pub(crate) fn is_shared(line: &str) -> bool {
    line.split('|').count() == PLACES && line.split('|').zip(parse(&line.replace('|', ";"))).all(|(text, place)| place.is_some() || text.trim() == "-")
}

/// An export's places go where nothing is kept yet: what the player kept here stays.
pub(crate) fn take_shared(line: &str) {
    let there = parse(&line.replace('|', ";"));
    let mut kept = kept();
    let before = kept.places;
    for (place, there) in kept.places.iter_mut().zip(there) {
        *place = place.or(there);
    }
    if kept.places != before {
        drop(kept);
        write_later();
    }
}

/// The line goes into `file`. (It is the launcher's: where there is none, only this section is begun.)
fn write_to(file: &Path, line: &str) -> std::io::Result<()> {
    match std::fs::OpenOptions::new().write(true).create_new(true).open(file) {
        Ok(mut new) => new.write_all(format!("[{SECTION}]\n").as_bytes())?,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    crate::settings::keep_line_of(file, KEY, line, SECTION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_are_read_as_the_other_engine_wrote_them() {
        let line = "10.50,-20.25,3.00;-;-1.00,2.00,300.00;-;-";
        let places = parse(line);
        assert_eq!(places, [Some([10.5, -20.25, 3.0]), None, Some([-1.0, 2.0, 300.0]), None, None]);
        assert_eq!(text(&places), line);
        // Nothing yet, less than five, more than five, and what is no place.
        for nothing in ["", "default", "-;-;-;-;-", "1,2;1,2,3,4;a,b,c;1,2,inf;1,2,999999"] {
            assert_eq!(parse(nothing), [None; PLACES], "{nothing}");
        }
        assert_eq!(parse("1,2,3")[0], Some([1.0, 2.0, 3.0]));
        assert_eq!(parse("1,2,3;1,2,3;1,2,3;1,2,3;1,2,3;9,9,9"), [Some([1.0, 2.0, 3.0]); PLACES]);
    }

    #[test]
    fn a_line_is_read_whole_and_written_beside_the_others() {
        let folder = std::env::temp_dir().join(format!("favela-places-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("settings.ini");
        let places = [Some([1.0, 2.0, 3.0]), Some([4.0, 5.0, 6.0]), None, None, Some([7.0, 8.0, 9.0])];
        // Without a file only this section is begun; with one the other lines stay, and the place is the same line again.
        write_to(&file, &text(&places)).unwrap();
        assert_eq!(line_of(&std::fs::read_to_string(&file).unwrap()).map(parse), Some(places));
        std::fs::write(&file, "[picture]\nreflex = on ; mine\n[menu]\nmenu_chord = y+up\nmods_places = default\n").unwrap();
        write_to(&file, &text(&places)).unwrap();
        write_to(&file, &text(&places)).unwrap();
        let now = std::fs::read_to_string(&file).unwrap();
        assert!(now.contains("reflex = on ; mine") && now.contains("menu_chord = y+up") && now.matches(KEY).count() == 1, "{now}");
        assert_eq!(line_of(&now).map(parse), Some(places));
        assert_eq!(line_of("; mods_places = 1,2,3\nother = 1\n"), None);
        // An old Windows program's letters do not hide the places; what is there and is no text is an error, never "nothing kept".
        std::fs::write(&file, [b"[menu]\n; opc\xe3o\nmods_places = ".as_slice(), text(&places).as_bytes(), b"\n"].concat()).unwrap();
        assert_eq!(in_file(&file).unwrap(), places);
        std::fs::write(&file, b"mods_places = 1,2,3\0\n").unwrap();
        assert!(in_file(&file).is_err());
        assert_eq!(in_file(&folder.join("none.ini")).unwrap(), [None; PLACES]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_exports_places_fill_the_free_ones_only() {
        assert!(is_shared("10.50,-20.25,3.00|-|-|-|1.00,2.00,3.00") && is_shared("-|-|-|-|-"));
        for not_one in ["default", "", "1,2,3", "1,2|-|-|-|-", "1,2,3;-;-;-;-", "-|-|-|-|-|-", "a,b,c|-|-|-|-"] {
            assert!(!is_shared(not_one), "{not_one}");
        }
        // (No other test keeps one, and no file is known here: nothing is written.)
        assert_eq!(shared(), None);
        kept().places[1] = Some([4.0, 5.0, 6.0]);
        take_shared("1,2,3|7,8,9|-|-|-");
        assert_eq!(shared().as_deref(), Some("1.00,2.00,3.00|4.00,5.00,6.00|-|-|-"));
        kept().places = [None; PLACES];
    }

    /// Whatever was in here before the file could be read (nothing, or an export's), what the file has is not lost: only the player's own goes over it.
    #[test]
    fn only_a_place_of_this_run_goes_over_the_files() {
        let (a, b, c) = (Some([1.0; 3]), Some([2.0; 3]), Some([3.0; 3]));
        let mut places = [a, a, None, a, None];
        join(&mut places, &[true, false, false, false, false], [b, b, c, None, None]);
        assert_eq!(places, [a, b, c, a, None]);
        // Kept here in this run and since then changed there: the player's own stays, and the next look changes nothing more.
        join(&mut places, &[true, false, false, false, false], [c, None, None, None, None]);
        assert_eq!(places, [a, b, c, a, None]);
    }

    #[test]
    fn only_a_far_place_waits_for_its_ground() {
        assert!(!is_far([0.0; 3], [50.0, 50.0, 0.0]) && is_far([0.0; 3], [100.0, 0.0, 0.0]) && is_far([0.0; 3], [0.0, 0.0, 500.0]));
    }
}
