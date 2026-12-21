//! FAVELA (19/12): the settings file and `bindings.ini` looked at once a
//! second while the title runs, so that what the launcher changes of the
//! keyboard, the mouse and the pad is in force at once: the menu's own
//! options (`menu::OWN_KEYS`), the few of the title's list in [`LIVE_KEYS`]
//! and the bindings. The other options of the file are `adopt`'s
//! (`LARP_SETTINGS_ADOPT`), or the next start's.

use std::time::{Duration, SystemTime};

use larp_game::settings::When;

use super::{State, file};

/// FAVELA (20/12): the options of the settings' list that are taken from the
/// file at once, whatever `LARP_SETTINGS_ADOPT` says: the launcher lets them
/// be changed with the title open (its `VERSAO.txt` line of the same name).
/// Each is the layer's own and takes effect at once (never in the title's
/// block); `adopt` may have taken the same change first, then it is no change.
const LIVE_KEYS: [&str; 2] = ["reflex_sleep_limit", "fps_counter"];

/// How often the files are looked at.
const LOOK: Duration = Duration::from_secs(1);

/// The file as the last look left it.
#[derive(Default)]
struct Seen {
    /// When it was last written, and its length, as last acted on.
    stamp: Option<(SystemTime, u64)>,
    /// Its text read once and not acted on yet: taken when read twice the
    /// same (a file being written is not taken half made).
    unsettled: Option<String>,
}

/// Starts the thread, once a run.
pub(super) fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let made = std::thread::Builder::new().name("larp: settings watch".into()).spawn(|| {
            let mut seen = Seen::default();
            loop {
                std::thread::sleep(LOOK);
                // (F9's view and the menu's changes reach the disk though the title stops
                // asking for its input: a run killed then keeps them.)
                super::save_due();
                look(&mut seen);
                crate::modules::gameinput::mnk::look_at_bindings();
            }
        });
        if let Err(e) = made {
            tracing::warn!("settings: no thread to watch the file ({e}): the launcher's changes wait for the next start");
        }
    });
}

/// When the file was last written, and its length.
fn stamp_of(path: &std::path::Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn look(seen: &mut Seen) {
    let Some(path) = super::state().as_ref().map(|s| s.path.clone()) else { return };
    let Some(stamp) = stamp_of(&path) else { return };
    if seen.stamp == Some(stamp) {
        return;
    }
    let Ok(text) = super::read_text(&path) else { return };
    if text.trim().is_empty() || seen.unsettled.as_ref() != Some(&text) {
        seen.unsettled = Some(text);
        return;
    }
    let mut guard = super::state();
    let Some(s) = guard.as_mut() else { return };
    // (A change of the menu's waits to be written: that writing keeps what
    // the disk has, and the next look sees it.)
    if s.unread || super::menu::save_pending(s) {
        return;
    }
    // (Written since it was read, by the menu or the launcher: what was read
    // is old and would undo the change until the next look.)
    if stamp_of(&path) != Some(stamp) {
        return;
    }
    let disk = super::file::File::parse(&text);
    let mut changed = options_from_outside(s, &disk);
    changed.extend(super::menu::own_from_outside(s, &disk));
    s.menu.synced = Some(disk.text());
    s.file = disk;
    drop(guard);
    *seen = Seen { stamp: Some(stamp), unsettled: None };
    if !changed.is_empty() {
        tracing::info!(target: "larp_gpu::host", "settings: {} changed on the disk, in force now: {}", path.display(), changed.join(", "));
    }
}

/// FAVELA (20/12): the options of [`LIVE_KEYS`] the file now has otherwise,
/// each set at once as the F10 menu sets it; returns what changed, to be
/// said. One that a variable of the environment fixes keeps that value in
/// this run: only what the file says is noted, as the menu shows it.
fn options_from_outside(s: &mut State, disk: &file::File) -> Vec<String> {
    let mut changed = Vec::new();
    for key in LIVE_KEYS {
        let live = s.live;
        let Some(o) = s.opts.iter_mut().find(|o| o.def.key == key) else { continue };
        let line = disk.entries().filter(|e| e.key == key).last();
        let pick = line.and_then(|e| {
            super::parse(o.def, e.value).unwrap_or_else(|| {
                tracing::warn!("settings: {key} = {} is none of {}; the default is used", e.value, file::values(o.def));
                None
            })
        });
        if o.wanted == pick {
            continue;
        }
        let was = o.text(o.wanted);
        o.wanted = pick;
        let now = o.text(pick);
        if o.env.is_some() {
            changed.push(format!("{key} {was} -> {now} (in the file alone: {} fixes it in this run)", o.def.env.unwrap_or_default()));
            continue;
        }
        if o.def.target.in_block() || !matches!(o.when(live), When::Now) {
            changed.push(format!("{key} {was} -> {now} (at the next start)"));
            continue;
        }
        o.running = pick;
        super::ours_from(o.def.target, pick.map(|i| o.def.choices[i].value), larp_gpu::DisplayFrom::Watch);
        changed.push(format!("{key} {was} -> {now}"));
    }
    if !changed.is_empty() {
        super::menu::show_if_open(s);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_game::settings::SETTINGS;

    const KEY: &str = "reflex_sleep_limit";

    /// The file's value, this run's, and whether the layer holds a limit (its
    /// status line is empty with none).
    fn now() -> (Option<&'static str>, Option<&'static str>, bool) {
        let guard = super::super::state();
        let o = guard.as_ref().unwrap().opts.iter().find(|o| o.def.key == KEY).unwrap();
        let word = |pick: super::super::Pick| pick.map(|i| o.def.choices[i].text);
        (word(o.wanted), word(o.running), !larp_gpu::reflex::sleep_limit_status().is_empty())
    }

    #[test]
    fn each_live_key_is_an_option_taken_at_once() {
        for key in LIVE_KEYS {
            let def = SETTINGS.iter().find(|d| d.key == key).expect(key);
            assert!(matches!(def.when, When::Now) && !def.target.in_block(), "{key}");
        }
    }

    /// 20/12: the launcher changes `reflex_sleep_limit` with the title open:
    /// taken at once, never lost to the menu's writing nor the menu's to it,
    /// and the variable of the environment still counts.
    #[test]
    fn limite_do_reflex_mudado_por_fora() {
        let _globals = super::super::test_globals();
        let path = std::env::temp_dir().join(format!("larp-vigia-reflex-{}.ini", std::process::id()));
        let write = |text: &str| std::fs::write(&path, text).unwrap();
        let first = "; mine\n[picture]\nreflex = on\n";
        write(first);
        let opts = SETTINGS
            .iter()
            .map(|def| super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
            .collect();
        let mut s = State { path: path.clone(), file: file::File::parse(first), opts, menu: Default::default(), manager: None, live: true, applied: true, unread: false };
        s.menu.synced = Some(s.file.text());
        let before = super::super::state().replace(s);
        larp_gpu::reflex::set_sleep_limit(0.0);
        let mut seen = Seen::default();
        let mut looks = |n: u32| (0..n).for_each(|_| look(&mut seen));

        looks(2);
        assert_eq!(now(), (None, None, false), "no line: off");
        // The launcher's line: taken once read twice the same.
        write("; mine\n[picture]\nreflex = on\nreflex_sleep_limit = 15ms\n");
        looks(1);
        assert_eq!(now(), (None, None, false), "read once");
        looks(1);
        assert_eq!(now(), (Some("15ms"), Some("15ms"), true));
        write("; mine\n[picture]\nreflex = on\nreflex_sleep_limit = auto\n");
        looks(2);
        assert_eq!(now(), (Some("auto"), Some("auto"), true));

        // The menu sets it, and before its writing the launcher writes another
        // option: the menu's is not undone, and the launcher's stays.
        {
            let mut guard = super::super::state();
            let s = guard.as_mut().unwrap();
            let o = s.opts.iter_mut().find(|o| o.def.key == KEY).unwrap();
            let off = o.def.choices.iter().position(|c| c.text == "off");
            (o.wanted, o.running) = (off, off);
            let def = o.def;
            s.file.set(KEY, "off", def.page);
            larp_gpu::reflex::set_sleep_limit(0.0);
            super::super::menu::save_later(s, std::time::Instant::now());
        }
        write("; mine\n[picture]\nreflex = boost\nreflex_sleep_limit = auto\n[menu]\nmods_calm = off\n");
        looks(3);
        assert_eq!(now(), (Some("off"), Some("off"), false), "the menu's waits to be written");
        super::super::menu::save_now(super::super::state().as_mut().unwrap());
        let text = std::fs::read_to_string(&path).unwrap();
        for line in ["; mine", "reflex = boost", "reflex_sleep_limit = off", "mods_calm = off"] {
            assert!(text.contains(line), "{line} in:\n{text}");
        }
        looks(2);
        assert_eq!(now(), (Some("off"), Some("off"), false));

        // The launcher sets it, and the menu writes another line before the
        // next look: the launcher's stays, and is taken.
        write(&text.replace("reflex_sleep_limit = off", "reflex_sleep_limit = 15ms"));
        {
            let mut guard = super::super::state();
            let s = guard.as_mut().unwrap();
            s.file.set_in("mods_calm", "on", file::MENU_SECTION);
            super::super::menu::save_later(s, std::time::Instant::now());
            super::super::menu::save_now(s);
        }
        looks(2);
        assert_eq!(now(), (Some("15ms"), Some("15ms"), true));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("reflex_sleep_limit = 15ms") && text.contains("mods_calm = on"), "{text}");

        // A value it does not take, and no line any more: off.
        write("[picture]\nreflex_sleep_limit = 40ms\n");
        looks(2);
        assert_eq!(now(), (None, None, false));

        // Fixed by the environment: what the file says is noted, this run keeps the variable's.
        super::super::state().as_mut().unwrap().opts.iter_mut().find(|o| o.def.key == KEY).unwrap().env = Some(("off".to_owned(), 0.0));
        write("[picture]\nreflex_sleep_limit = auto\n");
        looks(2);
        assert_eq!(now(), (Some("auto"), None, false), "the variable counts");

        *super::super::state() = before;
        let _ = std::fs::remove_file(&path);
    }

    /// 20/12: F9 goes round the four views, each is written to the file with
    /// nothing else of it touched, and the next start opens in it; a line
    /// changed from outside is taken at once, and no line is none.
    #[test]
    fn o_f9_da_a_volta_e_o_modo_fica_gravado() {
        use larp_gpu::overlay::perf;
        let _globals = super::super::test_globals();
        let path = std::env::temp_dir().join(format!("larp-vigia-fps-{}.ini", std::process::id()));
        let read = || std::fs::read_to_string(&path).unwrap();
        let fresh = |text: &str| {
            let opts = SETTINGS
                .iter()
                .map(|def| super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
                .collect();
            let mut s = State { path: path.clone(), file: file::File::parse(text), opts, menu: Default::default(), manager: None, live: true, applied: true, unread: false };
            s.menu.synced = Some(s.file.text());
            s
        };
        // What the next start shows of the file as it is.
        let next_start = |text: &str| {
            let def = SETTINGS.iter().find(|d| d.key == "fps_counter").unwrap();
            let line = file::File::parse(text).entries().filter(|e| e.key == "fps_counter").last().map(|e| e.value.to_owned());
            let pick = line.and_then(|v| super::super::parse(def, &v)).flatten();
            super::super::ours_from(def.target, pick.map(|i| def.choices[i].value), larp_gpu::DisplayFrom::Startup);
            perf::view()
        };
        let first = "; mine\n[picture]\nreflex = on\n";
        std::fs::write(&path, first).unwrap();
        let before = super::super::state().replace(fresh(first));
        assert_eq!(next_start(first), 0, "from the factory: none");

        for (n, word) in [(1, "simple"), (2, "detailed"), (3, "full"), (0, "off"), (1, "simple")] {
            assert_eq!(super::super::next_fps_view(), word);
            assert_eq!(perf::view(), n, "{word}");
            // (The launcher writes another line before the writing.)
            std::fs::write(&path, read().replace("reflex = on", "reflex = boost")).unwrap();
            super::super::menu::save_now(super::super::state().as_mut().unwrap());
            let text = read();
            assert!(text.contains(&format!("fps_counter = {word}")) && text.contains("; mine") && text.contains("reflex = boost"), "{text}");
            assert_eq!(text.matches("fps_counter").count(), 1, "{text}");
            assert_eq!(next_start(&text), n, "the next start opens in {word}");
        }

        // From outside, with the title open (the launcher, a proof without a keyboard).
        let mut seen = Seen::default();
        for (word, n) in [("full", 3), ("small", 1), ("detailed", 2), ("off", 0), ("simple", 1)] {
            std::fs::write(&path, format!("[picture]\nfps_counter = {word}\n")).unwrap();
            look(&mut seen);
            look(&mut seen);
            assert_eq!(perf::view(), n, "{word}");
        }
        // F9 goes on from there.
        assert_eq!(super::super::next_fps_view(), "detailed");
        super::super::menu::save_now(super::super::state().as_mut().unwrap());
        std::fs::write(&path, "[picture]\nreflex = on\n").unwrap();
        look(&mut seen);
        look(&mut seen);
        assert_eq!(perf::view(), 0, "no line: none");

        *super::super::state() = before;
        let _ = std::fs::remove_file(&path);
    }
}
